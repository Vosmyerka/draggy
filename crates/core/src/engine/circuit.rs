use serde::{Deserialize, Serialize};

use crate::engine::anticheat::AntiCheatMonitor;
use crate::geometry::{check_gate_crossing, distance_point_to_segment};
use crate::protocol::ViolationKind;
use crate::telemetry::TelemetrySnapshot;
use crate::track::{StartType, TrackConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CircuitState {
    Idle,
    Countdown,
    WaitingForStartLine,
    Racing,
    Finished,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CircuitEvent {
    RaceStarted {
        t_start_ns: u64,
    },
    FalseStart {
        speed_mps: f32,
    },
    GateCrossed {
        lap: u16,
        gate_idx: u16,
        race_time_ms: u64,
        sector_ms: u64,
        delta_ms: Option<i64>,
        is_best_sector: bool,
        speed_kph: f32,
        gear: i32,
    },
    LapCompleted {
        lap: u16,
        lap_time_ms: u64,
        is_personal_best: bool,
        lap_valid: bool,
    },
    RaceFinished {
        total_ms: u64,
        best_lap_ms: Option<u64>,
        valid: bool,
    },
    Violation {
        kind: ViolationKind,
        lap: u16,
        details: String,
    },
}

pub struct CircuitEngine {
    track: TrackConfig,
    state: CircuitState,
    anticheat: AntiCheatMonitor,
    prev: Option<TelemetrySnapshot>,
    green_light_ns: Option<u64>,
    race_start_ns: Option<u64>,
    lap_start_ns: u64,
    last_gate_ns: u64,
    /// Current lap (1-indexed once racing).
    current_lap: u16,
    /// Next expected gate index in `track.gates` (0 = Start/Finish).
    expected_gate_idx: usize,
    best_lap_ms: Option<u64>,
    best_sectors_ms: Vec<Option<u64>>,
    current_lap_valid: bool,
    race_valid: bool,
    false_started: bool,
    multiplayer_locked: bool,
}

impl CircuitEngine {
    pub fn new(track: TrackConfig) -> Self {
        let gate_count = track.gates.len();
        let anticheat = AntiCheatMonitor::new(track.regulations.clone());
        let initial_state = match track.start_type {
            StartType::Rolling => CircuitState::WaitingForStartLine,
            _ => CircuitState::Idle,
        };
        Self {
            track,
            state: initial_state,
            anticheat,
            prev: None,
            green_light_ns: None,
            race_start_ns: None,
            lap_start_ns: 0,
            last_gate_ns: 0,
            current_lap: 0,
            expected_gate_idx: 0,
            best_lap_ms: None,
            best_sectors_ms: vec![None; gate_count],
            current_lap_valid: true,
            race_valid: true,
            false_started: false,
            multiplayer_locked: false,
        }
    }

    pub fn set_multiplayer_locked(&mut self, locked: bool) {
        self.multiplayer_locked = locked;
        if locked && matches!(self.state, CircuitState::WaitingForStartLine) {
            self.state = CircuitState::Idle;
        }
    }

    pub fn is_in_start_zone(&self, snap: &TelemetrySnapshot) -> bool {
        if !snap.sdk_active {
            return false;
        }
        let stopped = snap.speed_mps.abs() <= 0.5;
        if let Some(gate0) = self.track.gates.first() {
            distance_point_to_segment(snap.pos_xz(), gate0.a, gate0.b) <= 45.0 && stopped
        } else {
            stopped
        }
    }

    pub fn state(&self) -> CircuitState {
        self.state
    }

    pub fn current_lap(&self) -> u16 {
        self.current_lap
    }

    /// Last crossed gate index (for Live Timing progress reports).
    pub fn last_crossed_gate_idx(&self) -> u16 {
        let n = self.track.gates.len();
        if n == 0 {
            return 0;
        }
        ((self.expected_gate_idx + n - 1) % n) as u16
    }

    pub fn dist_to_next_gate_m(&self, snap: &TelemetrySnapshot) -> f32 {
        if let Some(gate) = self.track.gates.get(self.expected_gate_idx) {
            distance_point_to_segment(snap.pos_xz(), gate.a, gate.b) as f32
        } else {
            0.0
        }
    }

    pub fn best_lap_ms(&self) -> Option<u64> {
        self.best_lap_ms
    }

    pub fn best_sectors_ms(&self) -> &[Option<u64>] {
        &self.best_sectors_ms
    }

    pub fn current_lap_elapsed_ms(&self, now_ns: u64) -> u64 {
        if self.state == CircuitState::Racing && self.lap_start_ns > 0 {
            now_ns.saturating_sub(self.lap_start_ns) / 1_000_000
        } else {
            0
        }
    }

    pub fn reset(&mut self) {
        let gate_count = self.track.gates.len();
        self.state = if self.multiplayer_locked {
            CircuitState::Idle
        } else {
            match self.track.start_type {
                StartType::Rolling => CircuitState::WaitingForStartLine,
                _ => CircuitState::Idle,
            }
        };
        self.anticheat.reset();
        self.prev = None;
        self.green_light_ns = None;
        self.race_start_ns = None;
        self.lap_start_ns = 0;
        self.last_gate_ns = 0;
        self.current_lap = 0;
        self.expected_gate_idx = 0;
        self.best_lap_ms = None;
        self.best_sectors_ms = vec![None; gate_count];
        self.current_lap_valid = true;
        self.race_valid = true;
        self.false_started = false;
    }

    /// Start synchronized standing countdown (green light fires at `green_light_ns`).
    pub fn arm_countdown(&mut self, green_light_ns: u64) {
        self.reset();
        self.green_light_ns = Some(green_light_ns);
        self.state = CircuitState::Countdown;
    }

    /// Arm rolling start (timer starts when crossing Gate 0 in the forward direction).
    pub fn arm_rolling_start(&mut self) {
        self.reset();
        self.state = CircuitState::WaitingForStartLine;
    }

    pub fn update(&mut self, snap: &TelemetrySnapshot) -> Vec<CircuitEvent> {
        let mut events = Vec::new();
        if !snap.sdk_active || snap.game_paused || self.track.gates.len() < 2 {
            self.prev = Some(*snap);
            return events;
        }

        match self.state {
            CircuitState::Idle | CircuitState::Finished => {}

            CircuitState::Countdown => {
                if let Some(green_ns) = self.green_light_ns {
                    if snap.t_mono_ns < green_ns {
                        if snap.speed_mps > 0.1 && !self.false_started {
                            self.false_started = true;
                            self.current_lap_valid = false;
                            self.race_valid = false;
                            events.push(CircuitEvent::FalseStart {
                                speed_mps: snap.speed_mps,
                            });
                            events.push(CircuitEvent::Violation {
                                kind: ViolationKind::FalseStart,
                                lap: 1,
                                details: format!(
                                    "moved at {:.2} m/s before green light",
                                    snap.speed_mps
                                ),
                            });
                        }
                    } else {
                        self.state = CircuitState::Racing;
                        self.race_start_ns = Some(green_ns);
                        self.lap_start_ns = green_ns;
                        self.last_gate_ns = green_ns;
                        self.current_lap = 1;
                        self.expected_gate_idx = 1; // Gate 0 is the start grid/line
                        events.push(CircuitEvent::RaceStarted {
                            t_start_ns: green_ns,
                        });
                    }
                }
            }

            CircuitState::WaitingForStartLine => {
                if let Some(prev) = self.prev {
                    let gate0 = &self.track.gates[0];
                    if let Some(cross) = check_gate_crossing(
                        prev.pos_xz(),
                        prev.t_mono_ns,
                        prev.speed_mps,
                        snap.pos_xz(),
                        snap.t_mono_ns,
                        snap.speed_mps,
                        gate0,
                    ) {
                        self.state = CircuitState::Racing;
                        self.race_start_ns = Some(cross.t_cross_ns);
                        self.lap_start_ns = cross.t_cross_ns;
                        self.last_gate_ns = cross.t_cross_ns;
                        self.current_lap = 1;
                        self.expected_gate_idx = 1;
                        events.push(CircuitEvent::RaceStarted {
                            t_start_ns: cross.t_cross_ns,
                        });
                    }
                }
            }

            CircuitState::Racing => {
                // Anti-cheat frame checks
                for v in self.anticheat.check_frame(snap) {
                    self.current_lap_valid = false;
                    self.race_valid = false;
                    events.push(CircuitEvent::Violation {
                        kind: v.kind,
                        lap: self.current_lap,
                        details: v.details,
                    });
                }

                if let Some(prev) = self.prev {
                    let expected_gate = self.track.gates[self.expected_gate_idx].clone();
                    if let Some(cross) = check_gate_crossing(
                        prev.pos_xz(),
                        prev.t_mono_ns,
                        prev.speed_mps,
                        snap.pos_xz(),
                        snap.t_mono_ns,
                        snap.speed_mps,
                        &expected_gate,
                    ) {
                        let race_start = self.race_start_ns.unwrap_or(cross.t_cross_ns);
                        let race_time_ms = cross.t_cross_ns.saturating_sub(race_start) / 1_000_000;
                        let sector_ms =
                            cross.t_cross_ns.saturating_sub(self.last_gate_ns) / 1_000_000;
                        self.last_gate_ns = cross.t_cross_ns;

                        let prev_best_sector = self.best_sectors_ms[self.expected_gate_idx];
                        let delta_ms = prev_best_sector.map(|pb| sector_ms as i64 - pb as i64);

                        let is_best_sector = match prev_best_sector {
                            None => {
                                if self.current_lap_valid {
                                    self.best_sectors_ms[self.expected_gate_idx] = Some(sector_ms);
                                    true
                                } else {
                                    false
                                }
                            }
                            Some(pb) if self.current_lap_valid && sector_ms < pb => {
                                self.best_sectors_ms[self.expected_gate_idx] = Some(sector_ms);
                                true
                            }
                            _ => false,
                        };

                        events.push(CircuitEvent::GateCrossed {
                            lap: self.current_lap,
                            gate_idx: expected_gate.index,
                            race_time_ms,
                            sector_ms,
                            delta_ms,
                            is_best_sector,
                            speed_kph: cross.speed_mps * 3.6,
                            gear: snap.gear,
                        });

                        if self.expected_gate_idx == 0 {
                            // Completed a full lap!
                            let lap_time_ms =
                                cross.t_cross_ns.saturating_sub(self.lap_start_ns) / 1_000_000;
                            self.lap_start_ns = cross.t_cross_ns;

                            let is_pb = if self.current_lap_valid {
                                match self.best_lap_ms {
                                    None => {
                                        self.best_lap_ms = Some(lap_time_ms);
                                        true
                                    }
                                    Some(pb) if lap_time_ms < pb => {
                                        self.best_lap_ms = Some(lap_time_ms);
                                        true
                                    }
                                    _ => false,
                                }
                            } else {
                                false
                            };

                            events.push(CircuitEvent::LapCompleted {
                                lap: self.current_lap,
                                lap_time_ms,
                                is_personal_best: is_pb,
                                lap_valid: self.current_lap_valid,
                            });

                            if self.current_lap >= self.track.laps {
                                self.state = CircuitState::Finished;
                                events.push(CircuitEvent::RaceFinished {
                                    total_ms: race_time_ms,
                                    best_lap_ms: self.best_lap_ms,
                                    valid: self.race_valid && self.anticheat.is_valid(),
                                });
                            } else {
                                self.current_lap += 1;
                                self.current_lap_valid = true;
                                self.expected_gate_idx = 1;
                            }
                        } else {
                            self.expected_gate_idx =
                                (self.expected_gate_idx + 1) % self.track.gates.len();
                        }
                    } else {
                        // Shortcut detection: did the driver cross a LATER gate while skipping expected_gate_idx?
                        for (idx, gate) in self.track.gates.iter().enumerate() {
                            if idx == self.expected_gate_idx {
                                continue;
                            }
                            // After a standing start behind Gate 0 (Start/Finish), crossing Gate 0 on Lap 1
                            // while heading toward Gate 1 is normal launch movement, NOT a shortcut!
                            if idx == 0 && self.current_lap == 1 && self.expected_gate_idx == 1 {
                                continue;
                            }
                            if check_gate_crossing(
                                prev.pos_xz(),
                                prev.t_mono_ns,
                                prev.speed_mps,
                                snap.pos_xz(),
                                snap.t_mono_ns,
                                snap.speed_mps,
                                gate,
                            )
                            .is_some()
                            {
                                if self.current_lap_valid {
                                    self.current_lap_valid = false;
                                    events.push(CircuitEvent::Violation {
                                        kind: ViolationKind::ShortcutMissedGate,
                                        lap: self.current_lap,
                                        details: format!(
                                            "crossed gate {} before expected gate {}",
                                            idx, self.expected_gate_idx
                                        ),
                                    });
                                }
                                break;
                            }
                        }
                    }
                }
            }
        }

        self.prev = Some(*snap);
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockCircuitGenerator;
    use crate::telemetry::TelemetrySource;
    use crate::track::{GameKind, Gate2D, GateKind, RaceMode, Regulations, Vec2};

    fn oval_track(laps: u16) -> TrackConfig {
        TrackConfig {
            schema_version: 1,
            id: "test-oval".into(),
            name: "Test Oval".into(),
            game: GameKind::Ats,
            mode: RaceMode::Circuit,
            laps,
            start_type: StartType::Rolling,
            start_zone: None,
            gates: vec![
                Gate2D {
                    index: 0,
                    kind: GateKind::StartFinish,
                    name: "SF".into(),
                    a: Vec2::new(185.0, 0.0),
                    b: Vec2::new(215.0, 0.0),
                    normal: Vec2::new(0.0, 1.0),
                },
                Gate2D {
                    index: 1,
                    kind: GateKind::Sector,
                    name: "S1".into(),
                    a: Vec2::new(0.0, 185.0),
                    b: Vec2::new(0.0, 215.0),
                    normal: Vec2::new(-1.0, 0.0),
                },
                Gate2D {
                    index: 2,
                    kind: GateKind::Sector,
                    name: "S2".into(),
                    a: Vec2::new(-215.0, 0.0),
                    b: Vec2::new(-185.0, 0.0),
                    normal: Vec2::new(0.0, -1.0),
                },
                Gate2D {
                    index: 3,
                    kind: GateKind::Sector,
                    name: "S3".into(),
                    a: Vec2::new(0.0, -215.0),
                    b: Vec2::new(0.0, -185.0),
                    normal: Vec2::new(1.0, 0.0),
                },
            ],
            regulations: Regulations::default(),
        }
    }

    #[test]
    fn circuit_completes_2_laps_with_accurate_lap_time() {
        // Circumference = 2 * pi * 200m = 1256.637m; at 40 m/s -> lap time = 31.416 s
        let mut engine = CircuitEngine::new(oval_track(2));
        let mut mock = MockCircuitGenerator::new(Vec2::new(0.0, 0.0), 200.0, 40.0, 60);

        let mut lap_times = Vec::new();
        let mut finished = None;

        for _ in 0..5000 {
            let snap = mock.sample().unwrap();
            for ev in engine.update(&snap) {
                match ev {
                    CircuitEvent::LapCompleted { lap_time_ms, lap_valid, .. } => {
                        assert!(lap_valid);
                        lap_times.push(lap_time_ms);
                    }
                    CircuitEvent::RaceFinished { total_ms, best_lap_ms, valid } => {
                        finished = Some((total_ms, best_lap_ms, valid));
                    }
                    _ => {}
                }
            }
            if finished.is_some() {
                break;
            }
        }

        assert_eq!(lap_times.len(), 2);
        for lt in &lap_times {
            assert!((*lt as i64 - 31_416).abs() < 30, "lap_time_ms={}", lt);
        }
        let (total_ms, best_lap, valid) = finished.expect("race must finish");
        assert!(valid);
        assert!(best_lap.is_some());
        assert!((total_ms as i64 - 62_832).abs() < 60, "total_ms={}", total_ms);
    }

    #[test]
    fn circuit_detects_shortcut_when_skipping_gate_1() {
        let mut engine = CircuitEngine::new(oval_track(1));
        let mut s = TelemetrySnapshot {
            sdk_active: true,
            speed_mps: 30.0,
            pos_x: 200.0,
            pos_z: -5.0,
            t_mono_ns: 1_000_000_000,
            ..Default::default()
        };
        engine.update(&s);

        // Cross Start/Finish (gate 0)
        s.pos_z = 5.0;
        s.t_mono_ns = 1_100_000_000;
        let evs = engine.update(&s);
        assert!(evs.iter().any(|e| matches!(e, CircuitEvent::RaceStarted { .. })));

        // Cut across directly to Gate 2 (skipping Gate 1!)
        s.pos_x = -200.0;
        s.pos_z = 5.0;
        s.t_mono_ns = 10_000_000_000;
        engine.update(&s);

        s.pos_z = -5.0;
        s.t_mono_ns = 10_100_000_000;
        let evs = engine.update(&s);
        assert!(evs.iter().any(|e| matches!(
            e,
            CircuitEvent::Violation {
                kind: ViolationKind::ShortcutMissedGate,
                ..
            }
        )));
    }

    #[test]
    fn standing_start_crossing_gate_0_after_green_is_valid() {
        let mut track = oval_track(1);
        track.start_type = StartType::Standing;
        let mut engine = CircuitEngine::new(track);
        engine.arm_countdown(1_000_000_000);

        // Parked slightly behind Gate 0 (z = -2.0) before green
        let mut s = TelemetrySnapshot {
            sdk_active: true,
            speed_mps: 0.0,
            pos_x: 200.0,
            pos_z: -2.0,
            t_mono_ns: 900_000_000,
            ..Default::default()
        };
        engine.update(&s);

        // Green light at 1.0s -> race starts
        s.t_mono_ns = 1_000_000_000;
        let evs = engine.update(&s);
        assert!(evs.iter().any(|e| matches!(e, CircuitEvent::RaceStarted { .. })));

        // Truck accelerates across Gate 0 (z = -2.0 -> +2.0) — MUST NOT trigger ShortcutMissedGate!
        s.speed_mps = 15.0;
        s.pos_z = 2.0;
        s.t_mono_ns = 1_500_000_000;
        let evs = engine.update(&s);
        assert!(
            !evs.iter().any(|e| matches!(e, CircuitEvent::Violation { .. })),
            "crossing Gate 0 after standing start must not be a violation: {:?}",
            evs
        );
    }
}
