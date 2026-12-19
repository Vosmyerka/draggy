//! Gate-free "Free Dragy / Roll" engine.
//!
//! Works on ANY road (straight or curvy) without placing any gates:
//! - Standing launch: stops (<= 0.15 m/s) -> launches -> automatically clocks 0-60 MPH, 0-100 KM/H,
//!   60ft, 1/8 mile, 1/4 mile (402.336m), max speed & elevation delta, finishing at 402.336m.
//! - Independent roll-on detector: clocks 40-80 MPH and 60-100 KM/H even while already moving!

use serde::{Deserialize, Serialize};

use crate::protocol::DragMetrics;
use crate::telemetry::TelemetrySnapshot;

const STOP_THRESHOLD_MPS: f32 = 0.15;
const KPH_60_MPS: f32 = 60.0 / 3.6;
const KPH_100_MPS: f32 = 100.0 / 3.6;
const MPH_40_MPS: f32 = 40.0 / 2.236_936_3;
const MPH_60_MPS: f32 = 60.0 / 2.236_936_3;
const MPH_80_MPS: f32 = 80.0 / 2.236_936_3;
const SIXTY_FT_M: f64 = 18.288;
const EIGHTH_MILE_M: f64 = 201.168;
const QUARTER_MILE_M: f64 = 402.336;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreeDragyState {
    Ready,
    Staged,
    Running,
    Finished,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FreeDragyEvent {
    Staged,
    Started,
    MetricsUpdated(DragMetrics),
    RunFinished(DragMetrics),
}

pub struct FreeDragyEngine {
    state: FreeDragyState,
    prev: Option<TelemetrySnapshot>,
    t_start_ns: Option<u64>,
    start_y: f64,
    distance_m: f64,
    zero_to_100_kph_ms: Option<u64>,
    zero_to_60_mph_ms: Option<u64>,
    sixty_ft_ms: Option<u64>,
    eighth_mile_ms: Option<u64>,
    eighth_mile_trap_kph: Option<f32>,
    quarter_mile_ms: Option<u64>,
    quarter_mile_trap_kph: Option<f32>,
    max_speed_kph: f32,
    // Independent roll-on trackers (work even without stopping!)
    roll_60_start_ns: Option<u64>,
    roll_60_100_kph_ms: Option<u64>,
    roll_40_start_ns: Option<u64>,
    roll_40_80_mph_ms: Option<u64>,
}

impl FreeDragyEngine {
    pub fn new() -> Self {
        Self {
            state: FreeDragyState::Ready,
            prev: None,
            t_start_ns: None,
            start_y: 0.0,
            distance_m: 0.0,
            zero_to_100_kph_ms: None,
            zero_to_60_mph_ms: None,
            sixty_ft_ms: None,
            eighth_mile_ms: None,
            eighth_mile_trap_kph: None,
            quarter_mile_ms: None,
            quarter_mile_trap_kph: None,
            max_speed_kph: 0.0,
            roll_60_start_ns: None,
            roll_60_100_kph_ms: None,
            roll_40_start_ns: None,
            roll_40_80_mph_ms: None,
        }
    }

    pub fn state(&self) -> FreeDragyState {
        self.state
    }

    pub fn reset(&mut self) {
        self.state = FreeDragyState::Ready;
        self.t_start_ns = None;
        self.distance_m = 0.0;
        self.zero_to_100_kph_ms = None;
        self.zero_to_60_mph_ms = None;
        self.sixty_ft_ms = None;
        self.eighth_mile_ms = None;
        self.eighth_mile_trap_kph = None;
        self.quarter_mile_ms = None;
        self.quarter_mile_trap_kph = None;
        self.max_speed_kph = 0.0;
        self.roll_60_start_ns = None;
        self.roll_60_100_kph_ms = None;
        self.roll_40_start_ns = None;
        self.roll_40_80_mph_ms = None;
    }

    pub fn elapsed_ms(&self, now_ns: u64) -> u64 {
        self.t_start_ns
            .map(|s| now_ns.saturating_sub(s) / 1_000_000)
            .unwrap_or(0)
    }

    fn current_metrics(&self, now_ns: u64, curr_y: f64) -> DragMetrics {
        let total_ms = self
            .quarter_mile_ms
            .unwrap_or_else(|| self.elapsed_ms(now_ns));
        DragMetrics {
            total_ms,
            reaction_ms: None,
            zero_to_100_kph_ms: self.zero_to_100_kph_ms,
            zero_to_60_mph_ms: self.zero_to_60_mph_ms,
            sixty_ft_ms: self.sixty_ft_ms,
            eighth_mile_ms: self.eighth_mile_ms,
            eighth_mile_trap_kph: self.eighth_mile_trap_kph,
            quarter_mile_ms: self.quarter_mile_ms,
            quarter_mile_trap_kph: self.quarter_mile_trap_kph,
            roll_60_100_kph_ms: self.roll_60_100_kph_ms,
            roll_40_80_mph_ms: self.roll_40_80_mph_ms,
            max_speed_kph: self.max_speed_kph,
            elevation_delta_m: (curr_y - self.start_y) as f32,
        }
    }

    fn interpolate_speed(&self, target_mps: f32, curr: &TelemetrySnapshot) -> u64 {
        if let Some(prev) = self.prev {
            let dv = curr.speed_mps - prev.speed_mps;
            if dv.abs() > 1e-6 {
                let alpha = ((target_mps - prev.speed_mps) / dv).clamp(0.0, 1.0) as f64;
                let dt_ns = curr.t_mono_ns.saturating_sub(prev.t_mono_ns) as f64;
                return prev.t_mono_ns + (dt_ns * alpha).round() as u64;
            }
        }
        curr.t_mono_ns
    }

    pub fn update(&mut self, snap: &TelemetrySnapshot) -> Vec<FreeDragyEvent> {
        let mut events = Vec::new();
        if !snap.sdk_active || snap.game_paused {
            self.prev = Some(*snap);
            return events;
        }

        let mut metrics_changed = false;

        // 1. Always-on Roll-On detectors (60-100 km/h and 40-80 mph) — works while rolling on any road!
        if let Some(prev) = self.prev {
            if prev.speed_mps < KPH_60_MPS && snap.speed_mps >= KPH_60_MPS {
                self.roll_60_start_ns = Some(self.interpolate_speed(KPH_60_MPS, snap));
            } else if snap.speed_mps < KPH_60_MPS * 0.9 {
                self.roll_60_start_ns = None;
            }
            if let Some(t60) = self.roll_60_start_ns {
                if snap.speed_mps >= KPH_100_MPS {
                    let t100 = self.interpolate_speed(KPH_100_MPS, snap);
                    self.roll_60_100_kph_ms = Some(t100.saturating_sub(t60) / 1_000_000);
                    self.roll_60_start_ns = None;
                    metrics_changed = true;
                }
            }

            if prev.speed_mps < MPH_40_MPS && snap.speed_mps >= MPH_40_MPS {
                self.roll_40_start_ns = Some(self.interpolate_speed(MPH_40_MPS, snap));
            } else if snap.speed_mps < MPH_40_MPS * 0.9 {
                self.roll_40_start_ns = None;
            }
            if let Some(t40) = self.roll_40_start_ns {
                if snap.speed_mps >= MPH_80_MPS {
                    let t80 = self.interpolate_speed(MPH_80_MPS, snap);
                    self.roll_40_80_mph_ms = Some(t80.saturating_sub(t40) / 1_000_000);
                    self.roll_40_start_ns = None;
                    metrics_changed = true;
                }
            }
        }

        // 2. Standing launch & distance state machine (0-60 / 0-100 / 60ft / 1/8 mi / 1/4 mi)
        match self.state {
            FreeDragyState::Ready | FreeDragyState::Finished => {
                self.max_speed_kph = self.max_speed_kph.max(snap.speed_kph());
                if snap.speed_mps.abs() <= STOP_THRESHOLD_MPS {
                    self.state = FreeDragyState::Staged;
                    events.push(FreeDragyEvent::Staged);
                }
            }
            FreeDragyState::Staged => {
                if snap.speed_mps > STOP_THRESHOLD_MPS {
                    let t_start = self.interpolate_speed(STOP_THRESHOLD_MPS, snap);
                    self.state = FreeDragyState::Running;
                    self.t_start_ns = Some(t_start);
                    self.start_y = snap.pos_y;
                    self.distance_m = 0.0;
                    self.zero_to_100_kph_ms = None;
                    self.zero_to_60_mph_ms = None;
                    self.sixty_ft_ms = None;
                    self.eighth_mile_ms = None;
                    self.eighth_mile_trap_kph = None;
                    self.quarter_mile_ms = None;
                    self.quarter_mile_trap_kph = None;
                    self.max_speed_kph = snap.speed_kph();
                    events.push(FreeDragyEvent::Started);
                }
            }
            FreeDragyState::Running => {
                let t_start = self.t_start_ns.unwrap_or(snap.t_mono_ns);
                self.max_speed_kph = self.max_speed_kph.max(snap.speed_kph());

                if self.zero_to_100_kph_ms.is_none() && snap.speed_mps >= KPH_100_MPS {
                    let t_hit = self.interpolate_speed(KPH_100_MPS, snap);
                    self.zero_to_100_kph_ms = Some(t_hit.saturating_sub(t_start) / 1_000_000);
                    metrics_changed = true;
                }
                if self.zero_to_60_mph_ms.is_none() && snap.speed_mps >= MPH_60_MPS {
                    let t_hit = self.interpolate_speed(MPH_60_MPS, snap);
                    self.zero_to_60_mph_ms = Some(t_hit.saturating_sub(t_start) / 1_000_000);
                    metrics_changed = true;
                }

                if let Some(prev) = self.prev {
                    let step_m = prev.pos_xz().distance(snap.pos_xz());
                    let prev_dist = self.distance_m;
                    self.distance_m += step_m;
                    if step_m > 1e-6 {
                        let dt_ns = snap.t_mono_ns.saturating_sub(prev.t_mono_ns) as f64;
                        if self.sixty_ft_ms.is_none() && self.distance_m >= SIXTY_FT_M {
                            let alpha = ((SIXTY_FT_M - prev_dist) / step_m).clamp(0.0, 1.0);
                            let t_hit = prev.t_mono_ns + (dt_ns * alpha).round() as u64;
                            self.sixty_ft_ms = Some(t_hit.saturating_sub(t_start) / 1_000_000);
                            metrics_changed = true;
                        }
                        if self.eighth_mile_ms.is_none() && self.distance_m >= EIGHTH_MILE_M {
                            let alpha = ((EIGHTH_MILE_M - prev_dist) / step_m).clamp(0.0, 1.0);
                            let t_hit = prev.t_mono_ns + (dt_ns * alpha).round() as u64;
                            let trap_mps =
                                prev.speed_mps + (snap.speed_mps - prev.speed_mps) * (alpha as f32);
                            self.eighth_mile_ms = Some(t_hit.saturating_sub(t_start) / 1_000_000);
                            self.eighth_mile_trap_kph = Some(trap_mps * 3.6);
                            metrics_changed = true;
                        }
                        if self.quarter_mile_ms.is_none() && self.distance_m >= QUARTER_MILE_M {
                            let alpha = ((QUARTER_MILE_M - prev_dist) / step_m).clamp(0.0, 1.0);
                            let t_hit = prev.t_mono_ns + (dt_ns * alpha).round() as u64;
                            let trap_mps =
                                prev.speed_mps + (snap.speed_mps - prev.speed_mps) * (alpha as f32);
                            self.quarter_mile_ms = Some(t_hit.saturating_sub(t_start) / 1_000_000);
                            self.quarter_mile_trap_kph = Some(trap_mps * 3.6);
                            self.state = FreeDragyState::Finished;
                            let m = self.current_metrics(t_hit, snap.pos_y);
                            events.push(FreeDragyEvent::RunFinished(m));
                            self.prev = Some(*snap);
                            return events;
                        }
                    }
                }

                // If player stops early after aborting a run
                if snap.speed_mps.abs() <= STOP_THRESHOLD_MPS && self.distance_m > 10.0 {
                    self.state = FreeDragyState::Staged;
                    events.push(FreeDragyEvent::Staged);
                }
            }
        }

        if metrics_changed {
            events.push(FreeDragyEvent::MetricsUpdated(
                self.current_metrics(snap.t_mono_ns, snap.pos_y),
            ));
        }

        self.prev = Some(*snap);
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockDragGenerator;
    use crate::telemetry::TelemetrySource;

    #[test]
    fn free_dragy_measures_standing_and_roll_without_gates() {
        let mut eng = FreeDragyEngine::new();
        let mut mock = MockDragGenerator::new(120, 4.0, 50.0);
        let mut finished = None;
        for _ in 0..3000 {
            let snap = mock.sample().unwrap();
            for ev in eng.update(&snap) {
                if let FreeDragyEvent::RunFinished(m) = ev {
                    finished = Some(m);
                }
            }
            if finished.is_some() {
                break;
            }
        }
        let m = finished.expect("free dragy must finish at 402.3m");
        assert!(m.sixty_ft_ms.is_some());
        assert!(m.eighth_mile_ms.is_some());
        assert!(m.quarter_mile_ms.is_some());
        assert!(m.zero_to_60_mph_ms.is_some());
        assert!(m.zero_to_100_kph_ms.is_some());
        assert!(m.roll_40_80_mph_ms.is_some());
        assert!(m.roll_60_100_kph_ms.is_some());
    }
}
