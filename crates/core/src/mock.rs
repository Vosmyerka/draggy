//! Synthetic telemetry generators and trace playback for testing DRAGGY without launching ATS/ETS2.

use crate::telemetry::{GameId, TelemetryError, TelemetrySnapshot, TelemetrySource};
use crate::track::Vec2;

/// Generates a realistic straight-line drag run along +X with configurable acceleration,
/// top speed, sample rate, and optional elevation gradient.
pub struct MockDragGenerator {
    pub dt_ns: u64,
    pub accel_mps2: f32,
    pub max_speed_mps: f32,
    pub elevation_slope: f64,
    pub cargo_mass_kg: f32,
    pub truck_id_hash: u64,
    pub start_delay_frames: u32,
    frame: u32,
    t_ns: u64,
    pos_x: f64,
    pos_y: f64,
    pos_z: f64,
    speed_mps: f32,
}

impl MockDragGenerator {
    pub fn new(hz: u32, accel_mps2: f32, max_speed_mps: f32) -> Self {
        Self {
            dt_ns: 1_000_000_000 / hz.max(1) as u64,
            accel_mps2,
            max_speed_mps,
            elevation_slope: 0.0,
            cargo_mass_kg: 0.0,
            truck_id_hash: 0xDEAD_BEEF_CAFE_0001,
            start_delay_frames: 10,
            frame: 0,
            t_ns: 0,
            pos_x: 0.0,
            pos_y: 100.0,
            pos_z: 0.0,
            speed_mps: 0.0,
        }
    }

    pub fn with_start_pos(mut self, x: f64, y: f64, z: f64) -> Self {
        self.pos_x = x;
        self.pos_y = y;
        self.pos_z = z;
        self
    }

    pub fn with_elevation_slope(mut self, slope: f64) -> Self {
        self.elevation_slope = slope;
        self
    }
}

impl TelemetrySource for MockDragGenerator {
    fn sample(&mut self) -> Result<TelemetrySnapshot, TelemetryError> {
        let dt_s = self.dt_ns as f64 / 1_000_000_000.0;
        if self.frame >= self.start_delay_frames {
            let new_speed = (self.speed_mps + self.accel_mps2 * dt_s as f32).min(self.max_speed_mps);
            let avg_speed = 0.5 * (self.speed_mps + new_speed);
            let dx = avg_speed as f64 * dt_s;
            self.pos_x += dx;
            self.pos_y += dx * self.elevation_slope;
            self.speed_mps = new_speed;
        }
        self.t_ns += self.dt_ns;
        self.frame += 1;

        Ok(TelemetrySnapshot {
            t_mono_ns: self.t_ns,
            scs_time_us: self.t_ns / 1_000,
            sdk_active: true,
            game_paused: false,
            game: GameId::Ats,
            pos_x: self.pos_x,
            pos_y: self.pos_y,
            pos_z: self.pos_z,
            // Moving along +X in SCS coordinates: forward_xz = (-sin(h), -cos(h)) = (1, 0) => h = -PI/2
            heading_rad: -std::f32::consts::FRAC_PI_2,
            speed_mps: self.speed_mps,
            accel_mps2: if self.speed_mps < self.max_speed_mps && self.frame > self.start_delay_frames {
                self.accel_mps2
            } else {
                0.0
            },
            rpm: 650.0 + (self.speed_mps / self.max_speed_mps.max(1.0)) * 1400.0,
            rpm_max: 2200.0,
            gear: (1 + (self.speed_mps / 3.5) as i32).min(12),
            throttle: if self.frame > self.start_delay_frames { 1.0 } else { 0.0 },
            brake: 0.0,
            truck_id_hash: self.truck_id_hash,
            trailer_attached: self.cargo_mass_kg > 0.0,
            cargo_mass_kg: self.cargo_mass_kg,
            wear_max: 0.0,
        })
    }

    fn source_name(&self) -> &'static str {
        "Mock Drag Generator"
    }
}

/// Generates circular lap telemetry around `center` with `radius_m` at constant `speed_mps`.
/// Moves counter-clockwise in (X, Z): angle increases with time.
pub struct MockCircuitGenerator {
    pub center: Vec2,
    pub radius_m: f64,
    pub speed_mps: f32,
    pub dt_ns: u64,
    pub truck_id_hash: u64,
    angle_rad: f64,
    t_ns: u64,
}

impl MockCircuitGenerator {
    pub fn new(center: Vec2, radius_m: f64, speed_mps: f32, hz: u32) -> Self {
        Self {
            center,
            radius_m,
            speed_mps,
            dt_ns: 1_000_000_000 / hz.max(1) as u64,
            truck_id_hash: 0xDEAD_BEEF_CAFE_0002,
            // Start slightly behind angle 0 so the first lap crosses Start/Finish cleanly
            angle_rad: -0.05,
            t_ns: 0,
        }
    }
}

impl TelemetrySource for MockCircuitGenerator {
    fn sample(&mut self) -> Result<TelemetrySnapshot, TelemetryError> {
        let dt_s = self.dt_ns as f64 / 1_000_000_000.0;
        let omega = self.speed_mps as f64 / self.radius_m.max(1.0);
        self.angle_rad += omega * dt_s;
        self.t_ns += self.dt_ns;

        let pos_x = self.center.x + self.radius_m * self.angle_rad.cos();
        let pos_z = self.center.z + self.radius_m * self.angle_rad.sin();
        // Tangent vector = (-sin(a), cos(a))
        let tx = -self.angle_rad.sin();
        let tz = self.angle_rad.cos();
        // forward_xz(h) = (-sin(h), -cos(h)) => h = atan2(-tx, -tz)
        let heading_rad = (-tx).atan2(-tz) as f32;

        Ok(TelemetrySnapshot {
            t_mono_ns: self.t_ns,
            scs_time_us: self.t_ns / 1_000,
            sdk_active: true,
            game_paused: false,
            game: GameId::Ats,
            pos_x,
            pos_y: 50.0,
            pos_z,
            heading_rad,
            speed_mps: self.speed_mps,
            accel_mps2: 0.0,
            rpm: 1500.0,
            rpm_max: 2200.0,
            gear: 10,
            throttle: 0.85,
            brake: 0.0,
            truck_id_hash: self.truck_id_hash,
            trailer_attached: false,
            cargo_mass_kg: 0.0,
            wear_max: 0.0,
        })
    }

    fn source_name(&self) -> &'static str {
        "Mock Circuit Generator"
    }
}

/// Replays a pre-recorded list of `TelemetrySnapshot` frames (for deterministic tests & replay).
pub struct ReplayTelemetrySource {
    frames: Vec<TelemetrySnapshot>,
    cursor: usize,
}

impl ReplayTelemetrySource {
    pub fn new(frames: Vec<TelemetrySnapshot>) -> Self {
        Self { frames, cursor: 0 }
    }
}

impl TelemetrySource for ReplayTelemetrySource {
    fn sample(&mut self) -> Result<TelemetrySnapshot, TelemetryError> {
        if self.cursor >= self.frames.len() {
            return Err(TelemetryError::EndOfStream);
        }
        let frame = self.frames[self.cursor];
        self.cursor += 1;
        Ok(frame)
    }

    fn source_name(&self) -> &'static str {
        "Replay Telemetry Source"
    }
}
