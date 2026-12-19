use crate::telemetry::TelemetrySnapshot;
use crate::track::{
    GameKind, Gate2D, GateKind, RaceMode, Regulations, StartType, StartZone, TrackConfig,
};

/// Organizer tool for recording track gates live while driving a reconnaissance lap in ATS/ETS2.
#[derive(Debug, Clone)]
pub struct TrackRecorder {
    id: String,
    name: String,
    game: GameKind,
    mode: RaceMode,
    laps: u16,
    start_type: StartType,
    default_gate_width_m: f64,
    start_zone: Option<StartZone>,
    gates: Vec<Gate2D>,
}

impl TrackRecorder {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        game: GameKind,
        mode: RaceMode,
        laps: u16,
        default_gate_width_m: f64,
    ) -> Self {
        let start_type = match mode {
            RaceMode::Drag => StartType::AutoRollout,
            RaceMode::Circuit => StartType::Rolling,
        };
        Self {
            id: id.into(),
            name: name.into(),
            game,
            mode,
            laps: laps.max(1),
            start_type,
            default_gate_width_m: default_gate_width_m.max(4.0),
            start_zone: None,
            gates: Vec::new(),
        }
    }

    /// Record the current truck pose as the Drag start zone.
    pub fn set_start_zone(&mut self, snap: &TelemetrySnapshot, radius_m: f64) {
        self.start_zone = Some(StartZone {
            center: snap.pos_xz(),
            radius_m: radius_m.max(3.0),
            trigger_speed_mps: 0.1,
        });
    }

    /// Drop a perpendicular 2D gate at the truck's current `(X, Z)` and heading.
    pub fn add_gate(
        &mut self,
        snap: &TelemetrySnapshot,
        name: Option<String>,
        width_override_m: Option<f64>,
    ) -> Gate2D {
        let idx = self.gates.len() as u16;
        let kind = match (self.mode, idx) {
            (RaceMode::Circuit, 0) => GateKind::StartFinish,
            (RaceMode::Circuit, _) => GateKind::Sector,
            (RaceMode::Drag, _) => GateKind::Checkpoint,
        };
        let label = name.unwrap_or_else(|| match kind {
            GateKind::StartFinish => "Start / Finish".into(),
            GateKind::Sector => format!("Sector {}", idx),
            GateKind::Checkpoint => format!("Gate {}", idx + 1),
            GateKind::Finish => "Finish".into(),
        });
        let width = width_override_m.unwrap_or(self.default_gate_width_m);
        let gate = Gate2D::from_center_and_forward(
            idx,
            kind,
            label,
            snap.pos_xz(),
            snap.forward_xz(),
            width,
        );
        self.gates.push(gate.clone());
        gate
    }

    pub fn undo_last_gate(&mut self) -> Option<Gate2D> {
        self.gates.pop()
    }

    pub fn gates(&self) -> &[Gate2D] {
        &self.gates
    }

    pub fn start_zone(&self) -> Option<&StartZone> {
        self.start_zone.as_ref()
    }

    /// Finalize into a validated `TrackConfig`.
    pub fn build(mut self, regulations: Regulations) -> Result<TrackConfig, String> {
        if self.mode == RaceMode::Drag {
            if let Some(last) = self.gates.last_mut() {
                last.kind = GateKind::Finish;
                if last.name.starts_with("Gate ") {
                    last.name = "Finish".into();
                }
            }
        }
        let cfg = TrackConfig {
            schema_version: 1,
            id: self.id,
            name: self.name,
            game: self.game,
            mode: self.mode,
            laps: self.laps,
            start_type: self.start_type,
            start_zone: self.start_zone,
            gates: self.gates,
            regulations,
        };
        cfg.validate()?;
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorder_builds_valid_circuit_from_truck_poses() {
        let mut rec = TrackRecorder::new(
            "rec-1",
            "Highway Loop",
            GameKind::Ats,
            RaceMode::Circuit,
            3,
            30.0,
        );
        let s1 = TelemetrySnapshot {
            pos_x: 100.0,
            pos_z: 200.0,
            heading_rad: 0.0, // North (-Z)
            ..Default::default()
        };
        let s2 = TelemetrySnapshot {
            pos_x: 100.0,
            pos_z: -200.0,
            heading_rad: std::f32::consts::PI, // South (+Z)
            ..Default::default()
        };

        let g0 = rec.add_gate(&s1, None, None);
        assert!((g0.width() - 30.0).abs() < 1e-6);
        assert!((g0.normal.z - (-1.0)).abs() < 1e-6);
        rec.add_gate(&s2, None, None);

        let track = rec.build(Regulations::default()).expect("valid circuit");
        assert_eq!(track.gates.len(), 2);
        assert_eq!(track.gates[0].kind, GateKind::StartFinish);
    }
}
