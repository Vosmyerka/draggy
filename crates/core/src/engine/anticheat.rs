use crate::protocol::ViolationKind;
use crate::telemetry::TelemetrySnapshot;
use crate::track::Regulations;

#[derive(Debug, Clone, PartialEq)]
pub struct AntiCheatViolation {
    pub kind: ViolationKind,
    pub details: String,
}

/// Stateful per-run anti-cheat validator.
#[derive(Debug, Clone)]
pub struct AntiCheatMonitor {
    regulations: Regulations,
    initial_truck_hash: Option<u64>,
    prev_pos: Option<(f64, f64)>,
    prev_t_ns: Option<u64>,
    flagged_teleport: bool,
    flagged_truck_swap: bool,
    flagged_cargo: bool,
    flagged_damage: bool,
}

impl AntiCheatMonitor {
    pub fn new(regulations: Regulations) -> Self {
        Self {
            regulations,
            initial_truck_hash: None,
            prev_pos: None,
            prev_t_ns: None,
            flagged_teleport: false,
            flagged_truck_swap: false,
            flagged_cargo: false,
            flagged_damage: false,
        }
    }

    pub fn reset(&mut self) {
        self.initial_truck_hash = None;
        self.prev_pos = None;
        self.prev_t_ns = None;
        self.flagged_teleport = false;
        self.flagged_truck_swap = false;
        self.flagged_cargo = false;
        self.flagged_damage = false;
    }

    /// Validate a single telemetry frame during an active run.
    /// Returns any newly detected violations (each violation kind is emitted at most once per run).
    pub fn check_frame(&mut self, snap: &TelemetrySnapshot) -> Vec<AntiCheatViolation> {
        let mut violations = Vec::new();

        // 1. Truck swap detection
        if snap.truck_id_hash != 0 {
            match self.initial_truck_hash {
                None => self.initial_truck_hash = Some(snap.truck_id_hash),
                Some(initial) if initial != snap.truck_id_hash && !self.flagged_truck_swap => {
                    self.flagged_truck_swap = true;
                    violations.push(AntiCheatViolation {
                        kind: ViolationKind::TruckSwapped,
                        details: "truck configuration changed during active run".into(),
                    });
                }
                _ => {}
            }
        }

        // 2. Teleport / F7 repair jump detection
        if !self.regulations.allow_f7_repair && !self.flagged_teleport {
            if let (Some((px, pz)), Some(pt)) = (self.prev_pos, self.prev_t_ns) {
                let dx = snap.pos_x - px;
                let dz = snap.pos_z - pz;
                let dist = (dx * dx + dz * dz).sqrt();
                let dt_s = snap.t_mono_ns.saturating_sub(pt) as f64 / 1_000_000_000.0;
                // Allow plausible high-speed travel (up to 90 m/s = 324 km/h) plus threshold margin
                let max_allowed = self.regulations.teleport_threshold_m + dt_s * 90.0;
                if dist > max_allowed {
                    self.flagged_teleport = true;
                    violations.push(AntiCheatViolation {
                        kind: ViolationKind::TeleportOrF7,
                        details: format!(
                            "position jumped {:.1}m in {:.3}s (max allowed {:.1}m)",
                            dist, dt_s, max_allowed
                        ),
                    });
                }
            }
        }
        self.prev_pos = Some((snap.pos_x, snap.pos_z));
        self.prev_t_ns = Some(snap.t_mono_ns);

        // 3. Cargo & trailer regulations
        if !self.flagged_cargo {
            if self.regulations.require_trailer && !snap.trailer_attached {
                self.flagged_cargo = true;
                violations.push(AntiCheatViolation {
                    kind: ViolationKind::CargoRegulation,
                    details: "trailer is required by track regulations".into(),
                });
            } else if let Some(min_kg) = self.regulations.min_cargo_mass_kg {
                if snap.cargo_mass_kg < min_kg {
                    self.flagged_cargo = true;
                    violations.push(AntiCheatViolation {
                        kind: ViolationKind::CargoRegulation,
                        details: format!(
                            "cargo mass {:.0} kg is below minimum {:.0} kg",
                            snap.cargo_mass_kg, min_kg
                        ),
                    });
                }
            } else if let Some(max_kg) = self.regulations.max_cargo_mass_kg {
                if snap.cargo_mass_kg > max_kg {
                    self.flagged_cargo = true;
                    violations.push(AntiCheatViolation {
                        kind: ViolationKind::CargoRegulation,
                        details: format!(
                            "cargo mass {:.0} kg exceeds maximum {:.0} kg",
                            snap.cargo_mass_kg, max_kg
                        ),
                    });
                }
            }
        }

        // 4. Damage regulation
        if !self.flagged_damage && snap.wear_max * 100.0 > self.regulations.max_damage_pct {
            self.flagged_damage = true;
            violations.push(AntiCheatViolation {
                kind: ViolationKind::ExcessiveDamage,
                details: format!(
                    "truck damage {:.1}% exceeds limit {:.1}%",
                    snap.wear_max * 100.0,
                    self.regulations.max_damage_pct
                ),
            });
        }

        violations
    }

    pub fn is_valid(&self) -> bool {
        !self.flagged_teleport
            && !self.flagged_truck_swap
            && !self.flagged_cargo
            && !self.flagged_damage
    }
}
