use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Vec2 {
    pub x: f64,
    pub z: f64,
}

impl Vec2 {
    #[inline]
    pub const fn new(x: f64, z: f64) -> Self {
        Self { x, z }
    }

    #[inline]
    pub fn sub(self, other: Self) -> Self {
        Self {
            x: self.x - other.x,
            z: self.z - other.z,
        }
    }

    #[inline]
    pub fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            z: self.z + other.z,
        }
    }

    #[inline]
    pub fn scale(self, s: f64) -> Self {
        Self {
            x: self.x * s,
            z: self.z * s,
        }
    }

    #[inline]
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.z * other.z
    }

    /// 2D scalar cross product (z-component of 3D cross product).
    #[inline]
    pub fn cross(self, other: Self) -> f64 {
        self.x * other.z - self.z * other.x
    }

    #[inline]
    pub fn length_sq(self) -> f64 {
        self.x * self.x + self.z * self.z
    }

    #[inline]
    pub fn length(self) -> f64 {
        self.length_sq().sqrt()
    }

    #[inline]
    pub fn distance(self, other: Self) -> f64 {
        self.sub(other).length()
    }

    #[inline]
    pub fn normalized(self) -> Self {
        let len = self.length();
        if len > 1e-12 {
            Self {
                x: self.x / len,
                z: self.z / len,
            }
        } else {
            Self::new(0.0, 0.0)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum GameKind {
    Ats,
    Ets2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaceMode {
    Drag,
    Circuit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartType {
    /// Automatic start when speed exceeds trigger_speed_mps inside start_zone (Dragy style).
    AutoRollout,
    /// Synchronized standing start via countdown lights (false-start checked).
    Standing,
    /// Rolling start: timer starts when crossing gate 0 at speed.
    Rolling,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateKind {
    StartFinish,
    Checkpoint,
    Sector,
    Finish,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gate2D {
    pub index: u16,
    pub kind: GateKind,
    pub name: String,
    pub a: Vec2,
    pub b: Vec2,
    /// Unit vector pointing in the valid forward direction of travel across the gate.
    pub normal: Vec2,
}

impl Gate2D {
    /// Construct a gate perpendicular to the truck's forward direction at `(x, z)` with total `width_m`.
    /// `forward` is the unit direction of travel (becomes `normal`).
    pub fn from_center_and_forward(
        index: u16,
        kind: GateKind,
        name: impl Into<String>,
        center: Vec2,
        forward: Vec2,
        width_m: f64,
    ) -> Self {
        let normal = forward.normalized();
        // Right-hand perpendicular to `normal` in (X, Z) plane
        let right = Vec2::new(-normal.z, normal.x);
        let half = width_m * 0.5;
        Self {
            index,
            kind,
            name: name.into(),
            a: center.sub(right.scale(half)),
            b: center.add(right.scale(half)),
            normal,
        }
    }

    #[inline]
    pub fn center(&self) -> Vec2 {
        Vec2::new((self.a.x + self.b.x) * 0.5, (self.a.z + self.b.z) * 0.5)
    }

    #[inline]
    pub fn width(&self) -> f64 {
        self.a.distance(self.b)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartZone {
    pub center: Vec2,
    pub radius_m: f64,
    pub trigger_speed_mps: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Regulations {
    #[serde(default)]
    pub require_trailer: bool,
    #[serde(default)]
    pub min_cargo_mass_kg: Option<f32>,
    #[serde(default)]
    pub max_cargo_mass_kg: Option<f32>,
    #[serde(default = "default_max_damage")]
    pub max_damage_pct: f32,
    #[serde(default)]
    pub allow_f7_repair: bool,
    /// Maximum plausible teleport jump per tick in meters (default 35 m).
    #[serde(default = "default_teleport_threshold")]
    pub teleport_threshold_m: f64,
}

fn default_max_damage() -> f32 {
    100.0
}

fn default_teleport_threshold() -> f64 {
    35.0
}

impl Default for Regulations {
    fn default() -> Self {
        Self {
            require_trailer: false,
            min_cargo_mass_kg: None,
            max_cargo_mass_kg: None,
            max_damage_pct: 100.0,
            allow_f7_repair: false,
            teleport_threshold_m: 35.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackConfig {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub game: GameKind,
    pub mode: RaceMode,
    pub laps: u16,
    pub start_type: StartType,
    #[serde(default)]
    pub start_zone: Option<StartZone>,
    pub gates: Vec<Gate2D>,
    #[serde(default)]
    pub regulations: Regulations,
}

impl TrackConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("track name cannot be empty".into());
        }
        match self.mode {
            RaceMode::Drag => {
                if self.gates.is_empty() {
                    return Err("drag track requires at least 1 finish gate".into());
                }
            }
            RaceMode::Circuit => {
                if self.gates.len() < 2 {
                    return Err(
                        "circuit track requires at least 2 gates (Start/Finish + 1 checkpoint)"
                            .into(),
                    );
                }
                if self.laps == 0 {
                    return Err("circuit track requires laps >= 1".into());
                }
            }
        }
        for (i, gate) in self.gates.iter().enumerate() {
            if gate.index as usize != i {
                return Err(format!(
                    "gate at position {} has mismatched index {}",
                    i, gate.index
                ));
            }
            if gate.width() < 1.0 {
                return Err(format!("gate {} width must be >= 1.0m", gate.index));
            }
            if gate.normal.length() < 0.5 {
                return Err(format!("gate {} has zero normal vector", gate.index));
            }
        }
        Ok(())
    }
}
