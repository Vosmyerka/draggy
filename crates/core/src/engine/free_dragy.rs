//! Gate-free "Free Dragy / Roll & Braking" engine.
//!
//! Works on ANY road (straight or curvy) without placing any gates:
//! - Standing launch: stops (<= 0.15 m/s) -> launches -> automatically clocks 0-60 MPH, 0-100 KM/H,
//!   0-100 MPH, 60ft, 1/8 mi, 1/4 mi, 1/2 mi, 1 km, max speed & elevation delta, finishing at `target_distance_m`.
//! - Independent roll-on detectors: 40-80 MPH, 60-100 KM/H, 100-200 KM/H, 60-130 MPH while moving.
//! - Independent braking detectors: 100-0 KM/H and 60-0 MPH (time + stopping distance in meters).

use serde::{Deserialize, Serialize};

use crate::protocol::DragMetrics;
use crate::telemetry::TelemetrySnapshot;

const STOP_THRESHOLD_MPS: f32 = 0.15;
const KPH_60_MPS: f32 = 60.0 / 3.6;
const KPH_100_MPS: f32 = 100.0 / 3.6;
const KPH_200_MPS: f32 = 200.0 / 3.6;
const MPH_40_MPS: f32 = 40.0 / 2.236_936_3;
const MPH_60_MPS: f32 = 60.0 / 2.236_936_3;
const MPH_80_MPS: f32 = 80.0 / 2.236_936_3;
const MPH_100_MPS: f32 = 100.0 / 2.236_936_3;
const MPH_130_MPS: f32 = 130.0 / 2.236_936_3;
const SIXTY_FT_M: f64 = 18.288;
const EIGHTH_MILE_M: f64 = 201.168;
const QUARTER_MILE_M: f64 = 402.336;
const HALF_MILE_M: f64 = 804.672;
const KM_1_M: f64 = 1000.0;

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
    RollFinished {
        label: String,
        time_ms: u64,
        metrics: DragMetrics,
    },
    RunFinished(DragMetrics),
}

pub struct FreeDragyEngine {
    state: FreeDragyState,
    target_distance_m: f64,
    prev: Option<TelemetrySnapshot>,
    t_start_ns: Option<u64>,
    finish_time_ms: Option<u64>,
    start_y: f64,
    distance_m: f64,
    zero_to_100_kph_ms: Option<u64>,
    zero_to_60_mph_ms: Option<u64>,
    zero_to_100_mph_ms: Option<u64>,
    sixty_ft_ms: Option<u64>,
    eighth_mile_ms: Option<u64>,
    eighth_mile_trap_kph: Option<f32>,
    quarter_mile_ms: Option<u64>,
    quarter_mile_trap_kph: Option<f32>,
    half_mile_ms: Option<u64>,
    half_mile_trap_kph: Option<f32>,
    km_1_ms: Option<u64>,
    km_1_trap_kph: Option<f32>,
    max_speed_kph: f32,
    // Independent roll-on trackers (work even without stopping!)
    roll_60_start_ns: Option<u64>,
    roll_60_100_kph_ms: Option<u64>,
    roll_40_start_ns: Option<u64>,
    roll_40_80_mph_ms: Option<u64>,
    roll_100_200_start_ns: Option<u64>,
    roll_100_200_kph_ms: Option<u64>,
    roll_60_130_start_ns: Option<u64>,
    roll_60_130_mph_ms: Option<u64>,
    // Independent braking trackers (100-0 km/h and 60-0 mph)
    brake_100_start_ns: Option<u64>,
    brake_100_dist_m: f64,
    brake_100_0_kph_ms: Option<u64>,
    brake_100_0_kph_m: Option<f32>,
    brake_60_start_ns: Option<u64>,
    brake_60_dist_m: f64,
    brake_60_0_mph_ms: Option<u64>,
    brake_60_0_mph_m: Option<f32>,
    last_roll_ms: Option<u64>,
}

impl FreeDragyEngine {
    pub fn new() -> Self {
        Self::with_target_distance(QUARTER_MILE_M)
    }

    pub fn with_target_distance(target_distance_m: f64) -> Self {
        Self {
            state: FreeDragyState::Ready,
            target_distance_m: target_distance_m.clamp(100.0, 5000.0),
            prev: None,
            t_start_ns: None,
            finish_time_ms: None,
            start_y: 0.0,
            distance_m: 0.0,
            zero_to_100_kph_ms: None,
            zero_to_60_mph_ms: None,
            zero_to_100_mph_ms: None,
            sixty_ft_ms: None,
            eighth_mile_ms: None,
            eighth_mile_trap_kph: None,
            quarter_mile_ms: None,
            quarter_mile_trap_kph: None,
            half_mile_ms: None,
            half_mile_trap_kph: None,
            km_1_ms: None,
            km_1_trap_kph: None,
            max_speed_kph: 0.0,
            roll_60_start_ns: None,
            roll_60_100_kph_ms: None,
            roll_40_start_ns: None,
            roll_40_80_mph_ms: None,
            roll_100_200_start_ns: None,
            roll_100_200_kph_ms: None,
            roll_60_130_start_ns: None,
            roll_60_130_mph_ms: None,
            brake_100_start_ns: None,
            brake_100_dist_m: 0.0,
            brake_100_0_kph_ms: None,
            brake_100_0_kph_m: None,
            brake_60_start_ns: None,
            brake_60_dist_m: 0.0,
            brake_60_0_mph_ms: None,
            brake_60_0_mph_m: None,
            last_roll_ms: None,
        }
    }

    pub fn state(&self) -> FreeDragyState {
        self.state
    }

    pub fn target_distance_m(&self) -> f64 {
        self.target_distance_m
    }

    pub fn distance_m(&self) -> f64 {
        self.distance_m
    }

    /// Human-readable live status for HUD/UI (distinguishes standing vs active roll-on / braking).
    pub fn status_label(&self) -> &'static str {
        match self.state {
            FreeDragyState::Running => "running",
            FreeDragyState::Finished => {
                if self.brake_60_start_ns.is_some() || self.brake_100_start_ns.is_some() {
                    "braking test..."
                } else if self.roll_60_130_start_ns.is_some() {
                    "roll 60-130 mph..."
                } else if self.roll_100_200_start_ns.is_some() {
                    "roll 100-200 km/h..."
                } else if self.roll_40_start_ns.is_some() {
                    "roll 40-80 mph..."
                } else if self.roll_60_start_ns.is_some() {
                    "roll 60-100 km/h..."
                } else {
                    "finished"
                }
            }
            FreeDragyState::Staged => "staged — газ!",
            FreeDragyState::Ready => {
                if self.brake_60_start_ns.is_some() || self.brake_100_start_ns.is_some() {
                    "braking test..."
                } else if self.roll_60_130_start_ns.is_some() {
                    "roll 60-130 mph..."
                } else if self.roll_100_200_start_ns.is_some() {
                    "roll 100-200 km/h..."
                } else if self.roll_40_start_ns.is_some() {
                    "roll 40-80 mph..."
                } else if self.roll_60_start_ns.is_some() {
                    "roll 60-100 km/h..."
                } else {
                    "ready (0 или roll)"
                }
            }
        }
    }

    pub fn reset(&mut self) {
        let target = self.target_distance_m;
        *self = Self::with_target_distance(target);
    }

    pub fn elapsed_ms(&self, now_ns: u64) -> u64 {
        match self.state {
            FreeDragyState::Running => self
                .t_start_ns
                .map(|s| now_ns.saturating_sub(s) / 1_000_000)
                .unwrap_or(0),
            FreeDragyState::Finished => self.finish_time_ms.or(self.quarter_mile_ms).unwrap_or(0),
            FreeDragyState::Staged => 0,
            FreeDragyState::Ready => {
                let active_aux = self
                    .roll_60_130_start_ns
                    .or(self.roll_100_200_start_ns)
                    .or(self.roll_40_start_ns)
                    .or(self.roll_60_start_ns);
                if let Some(rs) = active_aux {
                    now_ns.saturating_sub(rs) / 1_000_000
                } else {
                    self.last_roll_ms.unwrap_or(0)
                }
            }
        }
    }

    fn current_metrics(&self, now_ns: u64, curr_y: f64) -> DragMetrics {
        let total_ms = self
            .finish_time_ms
            .or(self.quarter_mile_ms)
            .unwrap_or_else(|| self.elapsed_ms(now_ns));
        DragMetrics {
            total_ms,
            reaction_ms: None,
            zero_to_100_kph_ms: self.zero_to_100_kph_ms,
            zero_to_60_mph_ms: self.zero_to_60_mph_ms,
            zero_to_100_mph_ms: self.zero_to_100_mph_ms,
            sixty_ft_ms: self.sixty_ft_ms,
            eighth_mile_ms: self.eighth_mile_ms,
            eighth_mile_trap_kph: self.eighth_mile_trap_kph,
            quarter_mile_ms: self.quarter_mile_ms,
            quarter_mile_trap_kph: self.quarter_mile_trap_kph,
            half_mile_ms: self.half_mile_ms,
            half_mile_trap_kph: self.half_mile_trap_kph,
            km_1_ms: self.km_1_ms,
            km_1_trap_kph: self.km_1_trap_kph,
            roll_60_100_kph_ms: self.roll_60_100_kph_ms,
            roll_40_80_mph_ms: self.roll_40_80_mph_ms,
            roll_100_200_kph_ms: self.roll_100_200_kph_ms,
            roll_60_130_mph_ms: self.roll_60_130_mph_ms,
            brake_100_0_kph_ms: self.brake_100_0_kph_ms,
            brake_100_0_kph_m: self.brake_100_0_kph_m,
            brake_60_0_mph_ms: self.brake_60_0_mph_ms,
            brake_60_0_mph_m: self.brake_60_0_mph_m,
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

        // 1. Always-on Roll-On & Braking detectors
        if let Some(prev) = self.prev {
            let step_m = prev.pos_xz().distance(snap.pos_xz());

            // 60-100 KM/H roll
            if prev.speed_mps < KPH_60_MPS && snap.speed_mps >= KPH_60_MPS {
                self.roll_60_start_ns = Some(self.interpolate_speed(KPH_60_MPS, snap));
            } else if snap.speed_mps < KPH_60_MPS * 0.9 {
                self.roll_60_start_ns = None;
            }
            if let Some(t60) = self.roll_60_start_ns {
                if snap.speed_mps >= KPH_100_MPS {
                    let t100 = self.interpolate_speed(KPH_100_MPS, snap);
                    let dt_ms = t100.saturating_sub(t60) / 1_000_000;
                    self.roll_60_100_kph_ms = Some(dt_ms);
                    self.roll_60_start_ns = None;
                    self.last_roll_ms = Some(dt_ms);
                    metrics_changed = true;
                    if !matches!(self.state, FreeDragyState::Running) {
                        events.push(FreeDragyEvent::RollFinished {
                            label: "Roll 60–100 KM/H".into(),
                            time_ms: dt_ms,
                            metrics: self.current_metrics(t100, snap.pos_y),
                        });
                    }
                }
            }

            // 40-80 MPH roll
            if prev.speed_mps < MPH_40_MPS && snap.speed_mps >= MPH_40_MPS {
                self.roll_40_start_ns = Some(self.interpolate_speed(MPH_40_MPS, snap));
            } else if snap.speed_mps < MPH_40_MPS * 0.9 {
                self.roll_40_start_ns = None;
            }
            if let Some(t40) = self.roll_40_start_ns {
                if snap.speed_mps >= MPH_80_MPS {
                    let t80 = self.interpolate_speed(MPH_80_MPS, snap);
                    let dt_ms = t80.saturating_sub(t40) / 1_000_000;
                    self.roll_40_80_mph_ms = Some(dt_ms);
                    self.roll_40_start_ns = None;
                    self.last_roll_ms = Some(dt_ms);
                    metrics_changed = true;
                    if !matches!(self.state, FreeDragyState::Running) {
                        events.push(FreeDragyEvent::RollFinished {
                            label: "Roll 40–80 MPH".into(),
                            time_ms: dt_ms,
                            metrics: self.current_metrics(t80, snap.pos_y),
                        });
                    }
                }
            }

            // 100-200 KM/H roll
            if prev.speed_mps < KPH_100_MPS && snap.speed_mps >= KPH_100_MPS {
                self.roll_100_200_start_ns = Some(self.interpolate_speed(KPH_100_MPS, snap));
            } else if snap.speed_mps < KPH_100_MPS * 0.9 {
                self.roll_100_200_start_ns = None;
            }
            if let Some(t100) = self.roll_100_200_start_ns {
                if snap.speed_mps >= KPH_200_MPS {
                    let t200 = self.interpolate_speed(KPH_200_MPS, snap);
                    let dt_ms = t200.saturating_sub(t100) / 1_000_000;
                    self.roll_100_200_kph_ms = Some(dt_ms);
                    self.roll_100_200_start_ns = None;
                    self.last_roll_ms = Some(dt_ms);
                    metrics_changed = true;
                    if !matches!(self.state, FreeDragyState::Running) {
                        events.push(FreeDragyEvent::RollFinished {
                            label: "Roll 100–200 KM/H".into(),
                            time_ms: dt_ms,
                            metrics: self.current_metrics(t200, snap.pos_y),
                        });
                    }
                }
            }

            // 60-130 MPH roll
            if prev.speed_mps < MPH_60_MPS && snap.speed_mps >= MPH_60_MPS {
                self.roll_60_130_start_ns = Some(self.interpolate_speed(MPH_60_MPS, snap));
            } else if snap.speed_mps < MPH_60_MPS * 0.9 {
                self.roll_60_130_start_ns = None;
            }
            if let Some(t60) = self.roll_60_130_start_ns {
                if snap.speed_mps >= MPH_130_MPS {
                    let t130 = self.interpolate_speed(MPH_130_MPS, snap);
                    let dt_ms = t130.saturating_sub(t60) / 1_000_000;
                    self.roll_60_130_mph_ms = Some(dt_ms);
                    self.roll_60_130_start_ns = None;
                    self.last_roll_ms = Some(dt_ms);
                    metrics_changed = true;
                    if !matches!(self.state, FreeDragyState::Running) {
                        events.push(FreeDragyEvent::RollFinished {
                            label: "Roll 60–130 MPH".into(),
                            time_ms: dt_ms,
                            metrics: self.current_metrics(t130, snap.pos_y),
                        });
                    }
                }
            }

            // Braking 100-0 KM/H (starts when decelerating through 100 km/h)
            if prev.speed_mps >= KPH_100_MPS && snap.speed_mps < KPH_100_MPS {
                self.brake_100_start_ns = Some(self.interpolate_speed(KPH_100_MPS, snap));
                self.brake_100_dist_m = 0.0;
            } else if let Some(tb) = self.brake_100_start_ns {
                if snap.speed_mps > prev.speed_mps + 1.0 {
                    // Accelerated again — abort braking test
                    self.brake_100_start_ns = None;
                } else {
                    self.brake_100_dist_m += step_m;
                    if snap.speed_mps <= STOP_THRESHOLD_MPS {
                        let dt_ms = snap.t_mono_ns.saturating_sub(tb) / 1_000_000;
                        // Only accept realistic braking (<= 15s)
                        if dt_ms > 500 && dt_ms <= 15_000 {
                            self.brake_100_0_kph_ms = Some(dt_ms);
                            self.brake_100_0_kph_m = Some(self.brake_100_dist_m as f32);
                            metrics_changed = true;
                            events.push(FreeDragyEvent::RollFinished {
                                label: format!("Brake 100–0 KM/H ({:.1}м)", self.brake_100_dist_m),
                                time_ms: dt_ms,
                                metrics: self.current_metrics(snap.t_mono_ns, snap.pos_y),
                            });
                        }
                        self.brake_100_start_ns = None;
                    }
                }
            }

            // Braking 60-0 MPH (starts when decelerating through 60 mph)
            if prev.speed_mps >= MPH_60_MPS && snap.speed_mps < MPH_60_MPS {
                self.brake_60_start_ns = Some(self.interpolate_speed(MPH_60_MPS, snap));
                self.brake_60_dist_m = 0.0;
            } else if let Some(tb) = self.brake_60_start_ns {
                if snap.speed_mps > prev.speed_mps + 1.0 {
                    self.brake_60_start_ns = None;
                } else {
                    self.brake_60_dist_m += step_m;
                    if snap.speed_mps <= STOP_THRESHOLD_MPS {
                        let dt_ms = snap.t_mono_ns.saturating_sub(tb) / 1_000_000;
                        if dt_ms > 500 && dt_ms <= 15_000 {
                            self.brake_60_0_mph_ms = Some(dt_ms);
                            self.brake_60_0_mph_m = Some(self.brake_60_dist_m as f32);
                            metrics_changed = true;
                            events.push(FreeDragyEvent::RollFinished {
                                label: format!("Brake 60–0 MPH ({:.1}м)", self.brake_60_dist_m),
                                time_ms: dt_ms,
                                metrics: self.current_metrics(snap.t_mono_ns, snap.pos_y),
                            });
                        }
                        self.brake_60_start_ns = None;
                    }
                }
            }
        }

        // 2. Standing launch & distance state machine (0-60 / 0-100 / 60ft / 1/8 / 1/4 / 1/2 / 1km)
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
                    self.finish_time_ms = None;
                    self.start_y = snap.pos_y;
                    self.distance_m = 0.0;
                    self.zero_to_100_kph_ms = None;
                    self.zero_to_60_mph_ms = None;
                    self.zero_to_100_mph_ms = None;
                    self.sixty_ft_ms = None;
                    self.eighth_mile_ms = None;
                    self.eighth_mile_trap_kph = None;
                    self.quarter_mile_ms = None;
                    self.quarter_mile_trap_kph = None;
                    self.half_mile_ms = None;
                    self.half_mile_trap_kph = None;
                    self.km_1_ms = None;
                    self.km_1_trap_kph = None;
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
                if self.zero_to_100_mph_ms.is_none() && snap.speed_mps >= MPH_100_MPS {
                    let t_hit = self.interpolate_speed(MPH_100_MPS, snap);
                    self.zero_to_100_mph_ms = Some(t_hit.saturating_sub(t_start) / 1_000_000);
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
                            metrics_changed = true;
                        }
                        if self.half_mile_ms.is_none() && self.distance_m >= HALF_MILE_M {
                            let alpha = ((HALF_MILE_M - prev_dist) / step_m).clamp(0.0, 1.0);
                            let t_hit = prev.t_mono_ns + (dt_ns * alpha).round() as u64;
                            let trap_mps =
                                prev.speed_mps + (snap.speed_mps - prev.speed_mps) * (alpha as f32);
                            self.half_mile_ms = Some(t_hit.saturating_sub(t_start) / 1_000_000);
                            self.half_mile_trap_kph = Some(trap_mps * 3.6);
                            metrics_changed = true;
                        }
                        if self.km_1_ms.is_none() && self.distance_m >= KM_1_M {
                            let alpha = ((KM_1_M - prev_dist) / step_m).clamp(0.0, 1.0);
                            let t_hit = prev.t_mono_ns + (dt_ns * alpha).round() as u64;
                            let trap_mps =
                                prev.speed_mps + (snap.speed_mps - prev.speed_mps) * (alpha as f32);
                            self.km_1_ms = Some(t_hit.saturating_sub(t_start) / 1_000_000);
                            self.km_1_trap_kph = Some(trap_mps * 3.6);
                            metrics_changed = true;
                        }

                        if self.distance_m >= self.target_distance_m {
                            let alpha =
                                ((self.target_distance_m - prev_dist) / step_m).clamp(0.0, 1.0);
                            let t_hit = prev.t_mono_ns + (dt_ns * alpha).round() as u64;
                            let total_ms = t_hit.saturating_sub(t_start) / 1_000_000;
                            self.finish_time_ms = Some(total_ms);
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
        // Timer must stay frozen at quarter_mile_ms even as time advances after finish!
        let frozen = eng.elapsed_ms(u64::MAX / 2);
        assert_eq!(Some(frozen), m.quarter_mile_ms);
    }
}
