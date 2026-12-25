use serde::{Deserialize, Serialize};

use crate::engine::anticheat::AntiCheatMonitor;
use crate::geometry::{check_gate_crossing, distance_point_to_segment};
use crate::protocol::{DragMetrics, ViolationKind};
use crate::telemetry::TelemetrySnapshot;
use crate::track::{StartType, TrackConfig};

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
pub enum DragState {
    Idle,
    /// Waiting inside start_zone (AutoRollout) or holding for green light (Standing).
    Staged,
    /// Countdown lights running (Standing start).
    Countdown,
    Running,
    Finished,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DragEvent {
    Staged,
    Started {
        t_start_ns: u64,
        reaction_ms: Option<u64>,
    },
    FalseStart {
        speed_mps: f32,
    },
    GateCrossed {
        gate_idx: u16,
        race_time_ms: u64,
        split_ms: u64,
        speed_kph: f32,
        gear: i32,
    },
    Finished {
        metrics: DragMetrics,
        valid: bool,
    },
    Violation {
        kind: ViolationKind,
        details: String,
    },
}

pub struct DragEngine {
    track: TrackConfig,
    state: DragState,
    anticheat: AntiCheatMonitor,
    prev: Option<TelemetrySnapshot>,
    green_light_ns: Option<u64>,
    t_start_ns: Option<u64>,
    finish_time_ms: Option<u64>,
    reaction_ms: Option<u64>,
    start_y: f64,
    distance_traveled_m: f64,
    next_gate_idx: usize,
    last_split_ns: u64,
    zero_to_100_kph_ms: Option<u64>,
    zero_to_60_mph_ms: Option<u64>,
    sixty_ft_ms: Option<u64>,
    eighth_mile_ms: Option<u64>,
    eighth_mile_trap_kph: Option<f32>,
    quarter_mile_ms: Option<u64>,
    quarter_mile_trap_kph: Option<f32>,
    t_60_kph_ns: Option<u64>,
    roll_60_100_kph_ms: Option<u64>,
    t_40_mph_ns: Option<u64>,
    roll_40_80_mph_ms: Option<u64>,
    max_speed_kph: f32,
    false_started: bool,
    multiplayer_locked: bool,
}

impl DragEngine {
    pub fn new(track: TrackConfig) -> Self {
        let anticheat = AntiCheatMonitor::new(track.regulations.clone());
        Self {
            track,
            state: DragState::Idle,
            anticheat,
            prev: None,
            green_light_ns: None,
            t_start_ns: None,
            finish_time_ms: None,
            reaction_ms: None,
            start_y: 0.0,
            distance_traveled_m: 0.0,
            next_gate_idx: 0,
            last_split_ns: 0,
            zero_to_100_kph_ms: None,
            zero_to_60_mph_ms: None,
            sixty_ft_ms: None,
            eighth_mile_ms: None,
            eighth_mile_trap_kph: None,
            quarter_mile_ms: None,
            quarter_mile_trap_kph: None,
            t_60_kph_ns: None,
            roll_60_100_kph_ms: None,
            t_40_mph_ns: None,
            roll_40_80_mph_ms: None,
            max_speed_kph: 0.0,
            false_started: false,
            multiplayer_locked: false,
        }
    }

    pub fn set_multiplayer_locked(&mut self, locked: bool) {
        self.multiplayer_locked = locked;
        if locked && matches!(self.state, DragState::Staged) {
            self.state = DragState::Idle;
        }
    }

    pub fn arm_rolling_start(&mut self) {
        self.reset();
        self.state = DragState::Staged;
    }

    pub fn is_in_start_zone(&self, snap: &TelemetrySnapshot) -> bool {
        if !snap.sdk_active {
            return false;
        }
        let stopped = snap.speed_mps.abs() <= 0.5;
        if let Some(zone) = &self.track.start_zone {
            snap.pos_xz().distance(zone.center) <= zone.radius_m && stopped
        } else {
            stopped
        }
    }

    pub fn state(&self) -> DragState {
        self.state
    }

    pub fn reset(&mut self) {
        self.state = DragState::Idle;
        self.anticheat.reset();
        self.prev = None;
        self.green_light_ns = None;
        self.t_start_ns = None;
        self.finish_time_ms = None;
        self.reaction_ms = None;
        self.distance_traveled_m = 0.0;
        self.next_gate_idx = 0;
        self.last_split_ns = 0;
        self.zero_to_100_kph_ms = None;
        self.zero_to_60_mph_ms = None;
        self.sixty_ft_ms = None;
        self.eighth_mile_ms = None;
        self.eighth_mile_trap_kph = None;
        self.quarter_mile_ms = None;
        self.quarter_mile_trap_kph = None;
        self.t_60_kph_ns = None;
        self.roll_60_100_kph_ms = None;
        self.t_40_mph_ns = None;
        self.roll_40_80_mph_ms = None;
        self.max_speed_kph = 0.0;
        self.false_started = false;
    }

    /// Arm synchronized standing countdown: green light will fire at `green_light_ns`.
    pub fn arm_countdown(&mut self, green_light_ns: u64) {
        self.reset();
        self.green_light_ns = Some(green_light_ns);
        self.state = DragState::Countdown;
    }

    pub fn elapsed_ms(&self, now_ns: u64) -> u64 {
        match self.state {
            DragState::Finished => self.finish_time_ms.unwrap_or(0),
            DragState::Running => self
                .t_start_ns
                .map(|s| now_ns.saturating_sub(s) / 1_000_000)
                .unwrap_or(0),
            DragState::Idle | DragState::Staged | DragState::Countdown => 0,
        }
    }

    pub fn dist_to_next_gate_m(&self, snap: &TelemetrySnapshot) -> f32 {
        if let Some(gate) = self.track.gates.get(self.next_gate_idx) {
            distance_point_to_segment(snap.pos_xz(), gate.a, gate.b) as f32
        } else {
            0.0
        }
    }

    pub fn next_gate_idx(&self) -> u16 {
        self.next_gate_idx as u16
    }

    pub fn update(&mut self, snap: &TelemetrySnapshot) -> Vec<DragEvent> {
        let mut events = Vec::new();
        if !snap.sdk_active || snap.game_paused {
            self.prev = Some(*snap);
            return events;
        }

        let trigger_speed = self
            .track
            .start_zone
            .as_ref()
            .map(|z| z.trigger_speed_mps)
            .unwrap_or(0.1);

        match self.state {
            DragState::Idle => {
                if self.multiplayer_locked {
                    // In multiplayer, only Judge/Admin countdown or rolling start can launch the timer
                    self.prev = Some(*snap);
                    return events;
                }
                match self.track.start_type {
                    StartType::AutoRollout => {
                        if let Some(zone) = &self.track.start_zone {
                            if snap.pos_xz().distance(zone.center) <= zone.radius_m
                                && snap.speed_mps.abs() <= trigger_speed
                            {
                                self.state = DragState::Staged;
                                events.push(DragEvent::Staged);
                            }
                        } else if snap.speed_mps.abs() <= trigger_speed {
                            self.state = DragState::Staged;
                            events.push(DragEvent::Staged);
                        }
                    }
                    StartType::Rolling => {
                        // Start when crossing gate 0
                        if let (Some(prev), Some(gate0)) = (self.prev, self.track.gates.first()) {
                            if let Some(cross) = check_gate_crossing(
                                prev.pos_xz(),
                                prev.t_mono_ns,
                                prev.speed_mps,
                                snap.pos_xz(),
                                snap.t_mono_ns,
                                snap.speed_mps,
                                gate0,
                            ) {
                                self.begin_run(cross.t_cross_ns, snap.pos_y, None);
                                self.next_gate_idx = 1;
                                events.push(DragEvent::Started {
                                    t_start_ns: cross.t_cross_ns,
                                    reaction_ms: None,
                                });
                            }
                        }
                    }
                    StartType::Standing => {}
                }
            }

            DragState::Staged => {
                // AutoRollout: launch when forward speed exceeds trigger_speed
                if snap.speed_mps > trigger_speed {
                    let t_start = self.interpolate_speed_crossing(trigger_speed, snap);
                    self.begin_run(t_start, snap.pos_y, None);
                    events.push(DragEvent::Started {
                        t_start_ns: t_start,
                        reaction_ms: None,
                    });
                }
            }

            DragState::Countdown => {
                if let Some(green_ns) = self.green_light_ns {
                    if snap.t_mono_ns < green_ns {
                        if snap.speed_mps > trigger_speed && !self.false_started {
                            self.false_started = true;
                            events.push(DragEvent::FalseStart {
                                speed_mps: snap.speed_mps,
                            });
                            events.push(DragEvent::Violation {
                                kind: ViolationKind::FalseStart,
                                details: format!(
                                    "moved at {:.2} m/s before green light",
                                    snap.speed_mps
                                ),
                            });
                        }
                    } else if snap.speed_mps > trigger_speed {
                        let t_move = self.interpolate_speed_crossing(trigger_speed, snap);
                        let reaction_ms = t_move.saturating_sub(green_ns) / 1_000_000;
                        // Net run time starts when truck launches (like Dragy), reaction tracked separately
                        self.begin_run(t_move, snap.pos_y, Some(reaction_ms));
                        events.push(DragEvent::Started {
                            t_start_ns: t_move,
                            reaction_ms: Some(reaction_ms),
                        });
                    }
                }
            }

            DragState::Running => {
                let t_start = self.t_start_ns.unwrap_or(snap.t_mono_ns);
                self.max_speed_kph = self.max_speed_kph.max(snap.speed_kph());

                // Anti-cheat checks
                for v in self.anticheat.check_frame(snap) {
                    events.push(DragEvent::Violation {
                        kind: v.kind,
                        details: v.details,
                    });
                }

                // Interpolated 0-100 km/h, 0-60 mph, and roll-on splits (60-100 km/h, 40-80 mph)
                if self.t_60_kph_ns.is_none() && snap.speed_mps >= KPH_60_MPS {
                    self.t_60_kph_ns = Some(self.interpolate_speed_crossing(KPH_60_MPS, snap));
                }
                if self.zero_to_100_kph_ms.is_none() && snap.speed_mps >= KPH_100_MPS {
                    let t_cross = self.interpolate_speed_crossing(KPH_100_MPS, snap);
                    self.zero_to_100_kph_ms = Some(t_cross.saturating_sub(t_start) / 1_000_000);
                    if let Some(t60) = self.t_60_kph_ns {
                        self.roll_60_100_kph_ms = Some(t_cross.saturating_sub(t60) / 1_000_000);
                    }
                }
                if self.t_40_mph_ns.is_none() && snap.speed_mps >= MPH_40_MPS {
                    self.t_40_mph_ns = Some(self.interpolate_speed_crossing(MPH_40_MPS, snap));
                }
                if self.zero_to_60_mph_ms.is_none() && snap.speed_mps >= MPH_60_MPS {
                    let t_cross = self.interpolate_speed_crossing(MPH_60_MPS, snap);
                    self.zero_to_60_mph_ms = Some(t_cross.saturating_sub(t_start) / 1_000_000);
                }
                if self.roll_40_80_mph_ms.is_none() && snap.speed_mps >= MPH_80_MPS {
                    if let Some(t40) = self.t_40_mph_ns {
                        let t_cross = self.interpolate_speed_crossing(MPH_80_MPS, snap);
                        self.roll_40_80_mph_ms = Some(t_cross.saturating_sub(t40) / 1_000_000);
                    }
                }

                // Distance splits: 60ft (18.288m), 1/8 mile (201.168m), 1/4 mile (402.336m)
                if let Some(prev) = self.prev {
                    let step_m = prev.pos_xz().distance(snap.pos_xz());
                    let prev_dist = self.distance_traveled_m;
                    self.distance_traveled_m += step_m;
                    if step_m > 1e-6 {
                        let dt_ns = snap.t_mono_ns.saturating_sub(prev.t_mono_ns) as f64;
                        if self.sixty_ft_ms.is_none() && self.distance_traveled_m >= SIXTY_FT_M {
                            let alpha = ((SIXTY_FT_M - prev_dist) / step_m).clamp(0.0, 1.0);
                            let t_hit = prev.t_mono_ns + (dt_ns * alpha).round() as u64;
                            self.sixty_ft_ms = Some(t_hit.saturating_sub(t_start) / 1_000_000);
                        }
                        if self.eighth_mile_ms.is_none() && self.distance_traveled_m >= EIGHTH_MILE_M {
                            let alpha = ((EIGHTH_MILE_M - prev_dist) / step_m).clamp(0.0, 1.0);
                            let t_hit = prev.t_mono_ns + (dt_ns * alpha).round() as u64;
                            let trap_mps = prev.speed_mps + (snap.speed_mps - prev.speed_mps) * (alpha as f32);
                            self.eighth_mile_ms = Some(t_hit.saturating_sub(t_start) / 1_000_000);
                            self.eighth_mile_trap_kph = Some(trap_mps * 3.6);
                        }
                        if self.quarter_mile_ms.is_none() && self.distance_traveled_m >= QUARTER_MILE_M {
                            let alpha = ((QUARTER_MILE_M - prev_dist) / step_m).clamp(0.0, 1.0);
                            let t_qm = prev.t_mono_ns + (dt_ns * alpha).round() as u64;
                            let trap_mps = prev.speed_mps + (snap.speed_mps - prev.speed_mps) * (alpha as f32);
                            self.quarter_mile_ms = Some(t_qm.saturating_sub(t_start) / 1_000_000);
                            self.quarter_mile_trap_kph = Some(trap_mps * 3.6);
                        }
                    }

                    // Check sequential gates up to finish
                    if let Some(gate) = self.track.gates.get(self.next_gate_idx).cloned() {
                        if let Some(cross) = check_gate_crossing(
                            prev.pos_xz(),
                            prev.t_mono_ns,
                            prev.speed_mps,
                            snap.pos_xz(),
                            snap.t_mono_ns,
                            snap.speed_mps,
                            &gate,
                        ) {
                            let race_time_ms = cross.t_cross_ns.saturating_sub(t_start) / 1_000_000;
                            let split_ms =
                                cross.t_cross_ns.saturating_sub(self.last_split_ns) / 1_000_000;
                            self.last_split_ns = cross.t_cross_ns;
                            self.next_gate_idx += 1;

                            events.push(DragEvent::GateCrossed {
                                gate_idx: gate.index,
                                race_time_ms,
                                split_ms,
                                speed_kph: cross.speed_mps * 3.6,
                                gear: snap.gear,
                            });

                            if self.next_gate_idx >= self.track.gates.len() {
                                self.state = DragState::Finished;
                                self.finish_time_ms = Some(race_time_ms);
                                let metrics = DragMetrics {
                                    total_ms: race_time_ms,
                                    reaction_ms: self.reaction_ms,
                                    zero_to_100_kph_ms: self.zero_to_100_kph_ms,
                                    zero_to_60_mph_ms: self.zero_to_60_mph_ms,
                                    zero_to_100_mph_ms: None,
                                    sixty_ft_ms: self.sixty_ft_ms,
                                    eighth_mile_ms: self.eighth_mile_ms,
                                    eighth_mile_trap_kph: self.eighth_mile_trap_kph,
                                    quarter_mile_ms: self.quarter_mile_ms,
                                    quarter_mile_trap_kph: self.quarter_mile_trap_kph,
                                    half_mile_ms: None,
                                    half_mile_trap_kph: None,
                                    km_1_ms: None,
                                    km_1_trap_kph: None,
                                    roll_60_100_kph_ms: self.roll_60_100_kph_ms,
                                    roll_40_80_mph_ms: self.roll_40_80_mph_ms,
                                    roll_100_200_kph_ms: None,
                                    roll_60_130_mph_ms: None,
                                    brake_100_0_kph_ms: None,
                                    brake_100_0_kph_m: None,
                                    brake_60_0_mph_ms: None,
                                    brake_60_0_mph_m: None,
                                    max_speed_kph: self.max_speed_kph,
                                    elevation_delta_m: (snap.pos_y - self.start_y) as f32,
                                };
                                let valid = self.anticheat.is_valid() && !self.false_started;
                                events.push(DragEvent::Finished { metrics, valid });
                            }
                        }
                    }
                }
            }

            DragState::Finished => {}
        }

        self.prev = Some(*snap);
        events
    }

    fn begin_run(&mut self, t_start_ns: u64, start_y: f64, reaction_ms: Option<u64>) {
        self.state = DragState::Running;
        self.t_start_ns = Some(t_start_ns);
        self.finish_time_ms = None;
        self.last_split_ns = t_start_ns;
        self.start_y = start_y;
        self.reaction_ms = reaction_ms;
        self.distance_traveled_m = 0.0;
    }

    fn interpolate_speed_crossing(&self, target_mps: f32, curr: &TelemetrySnapshot) -> u64 {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockDragGenerator;
    use crate::telemetry::TelemetrySource;
    use crate::track::{GameKind, Gate2D, GateKind, RaceMode, Regulations, StartZone, Vec2};

    fn demo_drag_track() -> TrackConfig {
        TrackConfig {
            schema_version: 1,
            id: "test-drag".into(),
            name: "Test 402m".into(),
            game: GameKind::Ats,
            mode: RaceMode::Drag,
            laps: 1,
            start_type: StartType::AutoRollout,
            start_zone: Some(StartZone {
                center: Vec2::new(0.0, 0.0),
                radius_m: 15.0,
                trigger_speed_mps: 0.1,
            }),
            gates: vec![Gate2D {
                index: 0,
                kind: GateKind::Finish,
                name: "402m".into(),
                a: Vec2::new(402.336, -15.0),
                b: Vec2::new(402.336, 15.0),
                normal: Vec2::new(1.0, 0.0),
            }],
            regulations: Regulations::default(),
        }
    }

    #[test]
    fn drag_engine_measures_quarter_mile_and_0_to_100() {
        let mut engine = DragEngine::new(demo_drag_track());
        // Constant 4.0 m/s^2 acceleration up to 50 m/s (180 km/h) at 120 Hz
        // Physics: t(402.336m) = sqrt(2 * 402.336 / 4.0) = 14.183 s
        //          t(0-100 km/h) = 27.778 / 4.0 = 6.944 s
        let mut mock = MockDragGenerator::new(120, 4.0, 50.0).with_elevation_slope(0.02);

        let mut finished = None;
        for _ in 0..3000 {
            let snap = mock.sample().unwrap();
            for ev in engine.update(&snap) {
                if let DragEvent::Finished { metrics, valid } = ev {
                    finished = Some((metrics, valid));
                }
            }
            if finished.is_some() {
                break;
            }
        }

        let (metrics, valid) = finished.expect("drag run must finish");
        assert!(valid);
        // Exact physics: accelerates to 50 m/s in 12.5s (312.5m), then 89.836m at 50 m/s (1.7967s)
        // minus 0.025s rollout (0.1 m/s) => 14.272 s!
        assert!((metrics.total_ms as i64 - 14_272).abs() < 15, "total_ms={}", metrics.total_ms);
        let z100 = metrics.zero_to_100_kph_ms.expect("0-100 recorded");
        assert!((z100 as i64 - 6_920).abs() < 50, "z100={}", z100);
        assert!(metrics.zero_to_60_mph_ms.is_some());
        assert!(metrics.elevation_delta_m > 7.5 && metrics.elevation_delta_m < 8.5);
    }

    #[test]
    fn standing_start_detects_false_start() {
        let mut track = demo_drag_track();
        track.start_type = StartType::Standing;
        let mut engine = DragEngine::new(track);
        engine.arm_countdown(5_000_000_000); // green at 5s

        let mut mock = MockDragGenerator::new(60, 3.0, 40.0);
        mock.start_delay_frames = 5; // moves well before 5s!

        let mut saw_false_start = false;
        for _ in 0..100 {
            let snap = mock.sample().unwrap();
            for ev in engine.update(&snap) {
                if matches!(ev, DragEvent::FalseStart { .. }) {
                    saw_false_start = true;
                }
            }
        }
        assert!(saw_false_start);
    }
}
