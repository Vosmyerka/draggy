use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum GameId {
    #[default]
    Unknown,
    Ets2,
    Ats,
}

/// Compact, Copy-able telemetry frame polled at 60-120 Hz.
/// Contains zero heap allocations so the telemetry thread never allocates or triggers allocator locks.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    /// Local monotonic timestamp in nanoseconds (from process start).
    pub t_mono_ns: u64,
    /// Raw SCS simulation timestamp in microseconds (used for torn-read detection & game time).
    pub scs_time_us: u64,
    pub sdk_active: bool,
    pub game_paused: bool,
    pub game: GameId,
    /// World coordinates in meters (SCS Prism3D: X = East/West, Y = altitude, Z = North/South).
    pub pos_x: f64,
    pub pos_y: f64,
    pub pos_z: f64,
    /// Heading in radians (converted from SCS rotationX turns [0..1)).
    pub heading_rad: f32,
    /// Signed longitudinal speed in m/s (positive = forward).
    pub speed_mps: f32,
    /// Forward/longitudinal acceleration in m/s^2.
    pub accel_mps2: f32,
    pub rpm: f32,
    pub rpm_max: f32,
    pub gear: i32,
    /// Normalized throttle pedal input in [0.0, 1.0].
    #[serde(default)]
    pub throttle: f32,
    /// Normalized brake pedal input in [0.0, 1.0].
    #[serde(default)]
    pub brake: f32,
    /// FNV-1a 64-bit hash of `truck_brand_id + truck_id` for zero-alloc truck-swap detection.
    pub truck_id_hash: u64,
    pub trailer_attached: bool,
    pub cargo_mass_kg: f32,
    /// Maximum wear across engine, transmission, cabin, chassis, wheels in [0.0, 1.0].
    pub wear_max: f32,
}

impl TelemetrySnapshot {
    #[inline]
    pub fn speed_kph(&self) -> f32 {
        self.speed_mps * 3.6
    }

    #[inline]
    pub fn speed_mph(&self) -> f32 {
        self.speed_mps * 2.236_936_3
    }

    #[inline]
    pub fn pos_xz(&self) -> crate::track::Vec2 {
        crate::track::Vec2::new(self.pos_x, self.pos_z)
    }

    /// Forward unit vector in the (X, Z) plane from SCS `heading_rad`.
    /// In SCS Prism3D, rotationX = 0 points North (-Z), 0.25 points West (-X).
    #[inline]
    pub fn forward_xz(&self) -> crate::track::Vec2 {
        let h = self.heading_rad as f64;
        crate::track::Vec2::new(-h.sin(), -h.cos())
    }
}

#[derive(Debug, Error)]
pub enum TelemetryError {
    #[error("shared memory not available (is ATS/ETS2 running with scs-sdk-plugin?)")]
    NotConnected,
    #[error("torn read detected while sampling shared memory")]
    TornRead,
    #[error("platform error: {0}")]
    Platform(String),
    #[error("end of mock telemetry stream")]
    EndOfStream,
}

pub trait TelemetrySource: Send {
    /// Attempt to sample the latest frame. Implementations should be non-blocking.
    fn sample(&mut self) -> Result<TelemetrySnapshot, TelemetryError>;

    /// Human-readable source name for diagnostics/UI.
    fn source_name(&self) -> &'static str;

    /// Optional human-readable vehicle name (`Brand Model`) read from game telemetry.
    fn vehicle_name(&mut self) -> Option<String> {
        None
    }
}

/// Fast FNV-1a 64-bit hash for fixed C-string buffers from shared memory.
#[inline]
pub fn fnv1a_cstr(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &b in bytes {
        if b == 0 {
            break;
        }
        hash ^= b as u64;
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}
