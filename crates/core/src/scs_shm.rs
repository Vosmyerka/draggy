//! Zero-copy reader for RenCloud `scs-sdk-plugin` Windows Shared Memory (`Local\SCSTelemetry`).
//!
//! Layout follows `scs-telemetry-common.hpp` (PLUGIN_REVISION 12, 32 KiB shared memory block).
//! Performs torn-read validation by checking `scs_time_us` before and after reading fields.

use std::time::Instant;

use crate::telemetry::{GameId, TelemetryError, TelemetrySnapshot, TelemetrySource, fnv1a_cstr};

/// Total mapped size of `Local\SCSTelemetry` (32 KiB).
pub const SCS_SHM_SIZE: usize = 32 * 1024;

/// Byte offsets inside `scsTelemetryMap_t` (RenCloud/scs-sdk-plugin v1.12+).
#[allow(dead_code)]
mod offsets {
    // Zone 1 (0..40)
    pub const SDK_ACTIVE: usize = 0;
    pub const PAUSED: usize = 4;
    pub const TIME: usize = 8; // u64 microseconds

    // Zone 2 (40..500) - u32s
    pub const PLUGIN_REVISION: usize = 40;
    pub const GAME: usize = 52; // 1 = ETS2, 2 = ATS

    // Zone 3 (500..700) - i32s
    pub const GEAR: usize = 504;

    // Zone 4 (700..1500) - f32s
    pub const ENGINE_RPM_MAX: usize = 740;
    pub const CARGO_MASS: usize = 748;
    pub const SPEED: usize = 948;
    pub const ENGINE_RPM: usize = 952;
    pub const USER_THROTTLE: usize = 960;
    pub const USER_BRAKE: usize = 964;
    pub const GAME_THROTTLE: usize = 976;
    pub const GAME_BRAKE: usize = 980;
    pub const WEAR_ENGINE: usize = 1036;
    pub const WEAR_TRANSMISSION: usize = 1040;
    pub const WEAR_CABIN: usize = 1044;
    pub const WEAR_CHASSIS: usize = 1048;
    pub const WEAR_WHEELS: usize = 1052;

    // Zone 6 (1640..2000) - f32 vectors
    pub const LV_ACCEL_Z: usize = 1888;
    pub const ACCEL_Z: usize = 1912;

    // Zone 8 (2200..2300) - f64 world placement
    pub const COORD_X: usize = 2200;
    pub const COORD_Y: usize = 2208;
    pub const COORD_Z: usize = 2216;
    pub const ROT_X: usize = 2224; // heading in turns [0..1)

    // Zone 9 (2300..4000) - fixed 64-byte C strings
    pub const TRUCK_BRAND_ID: usize = 2300;
    pub const TRUCK_BRAND: usize = 2364;
    pub const TRUCK_ID: usize = 2428;
    pub const TRUCK_NAME: usize = 2492;
    pub const STRING_SIZE: usize = 64;

    // Zone 14 (6000+) - trailer[0] block: bool attached is inside first zone of scsTrailer_t
    pub const TRAILER0_ATTACHED: usize = 6000 + 19;
}

#[inline]
unsafe fn read_u8(base: *const u8, offset: usize) -> u8 {
    unsafe { std::ptr::read_volatile(base.add(offset)) }
}

#[inline]
unsafe fn read_u32(base: *const u8, offset: usize) -> u32 {
    unsafe { std::ptr::read_unaligned(base.add(offset) as *const u32) }
}

#[inline]
unsafe fn read_i32(base: *const u8, offset: usize) -> i32 {
    unsafe { std::ptr::read_unaligned(base.add(offset) as *const i32) }
}

#[inline]
unsafe fn read_u64(base: *const u8, offset: usize) -> u64 {
    unsafe { std::ptr::read_volatile(base.add(offset) as *const u64) }
}

#[inline]
unsafe fn read_f32(base: *const u8, offset: usize) -> f32 {
    unsafe { std::ptr::read_unaligned(base.add(offset) as *const f32) }
}

#[inline]
unsafe fn read_f64(base: *const u8, offset: usize) -> f64 {
    unsafe { std::ptr::read_unaligned(base.add(offset) as *const f64) }
}

fn read_cstr(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).trim().to_string()
}

/// Extract human-readable vehicle label (`Brand Model`, works for trucks and Road Trip DLC cars)
/// from a 32 KiB `scsTelemetryMap_t` buffer. Called only when `truck_id_hash` changes (zero hot-path allocs).
pub fn parse_scs_vehicle_name(buf: &[u8]) -> Option<String> {
    if buf.len() < SCS_SHM_SIZE {
        return None;
    }
    let brand = read_cstr(&buf[offsets::TRUCK_BRAND..offsets::TRUCK_BRAND + offsets::STRING_SIZE]);
    let name = read_cstr(&buf[offsets::TRUCK_NAME..offsets::TRUCK_NAME + offsets::STRING_SIZE]);
    match (brand.is_empty(), name.is_empty()) {
        (true, true) => None,
        (false, true) => Some(brand),
        (true, false) => Some(name),
        (false, false) => {
            if name.to_lowercase().starts_with(&brand.to_lowercase()) {
                Some(name)
            } else {
                Some(format!("{} {}", brand, name))
            }
        }
    }
}

/// Parse a `TelemetrySnapshot` directly from a 32 KiB `scsTelemetryMap_t` buffer.
/// Exposed as a safe helper so it can also be unit-tested with synthetic buffers.
pub fn parse_scs_buffer(buf: &[u8], t_mono_ns: u64) -> Result<TelemetrySnapshot, TelemetryError> {
    if buf.len() < SCS_SHM_SIZE {
        return Err(TelemetryError::Platform(format!(
            "buffer too small: {} < {}",
            buf.len(),
            SCS_SHM_SIZE
        )));
    }
    let ptr = buf.as_ptr();
    // SAFETY: length >= SCS_SHM_SIZE is verified above; all offsets are < 6100 < 32768.
    unsafe {
        let time_before = read_u64(ptr, offsets::TIME);
        let sdk_active = read_u8(ptr, offsets::SDK_ACTIVE) != 0;
        let game_paused = read_u8(ptr, offsets::PAUSED) != 0;
        let game = match read_u32(ptr, offsets::GAME) {
            1 => GameId::Ets2,
            2 => GameId::Ats,
            _ => GameId::Unknown,
        };
        let gear = read_i32(ptr, offsets::GEAR);
        let rpm_max = read_f32(ptr, offsets::ENGINE_RPM_MAX);
        let cargo_mass_kg = read_f32(ptr, offsets::CARGO_MASS);
        let speed_mps = read_f32(ptr, offsets::SPEED);
        let rpm = read_f32(ptr, offsets::ENGINE_RPM);
        let throttle = read_f32(ptr, offsets::GAME_THROTTLE)
            .max(read_f32(ptr, offsets::USER_THROTTLE))
            .clamp(0.0, 1.0);
        let brake = read_f32(ptr, offsets::GAME_BRAKE)
            .max(read_f32(ptr, offsets::USER_BRAKE))
            .clamp(0.0, 1.0);

        let wear_max = read_f32(ptr, offsets::WEAR_ENGINE)
            .max(read_f32(ptr, offsets::WEAR_TRANSMISSION))
            .max(read_f32(ptr, offsets::WEAR_CABIN))
            .max(read_f32(ptr, offsets::WEAR_CHASSIS))
            .max(read_f32(ptr, offsets::WEAR_WHEELS));

        // SCS local Z points backwards, so negate for forward longitudinal acceleration.
        let accel_mps2 = -read_f32(ptr, offsets::LV_ACCEL_Z);

        let pos_x = read_f64(ptr, offsets::COORD_X);
        let pos_y = read_f64(ptr, offsets::COORD_Y);
        let pos_z = read_f64(ptr, offsets::COORD_Z);
        let rot_x_turns = read_f64(ptr, offsets::ROT_X);
        let heading_rad = (rot_x_turns * std::f64::consts::TAU) as f32;

        let brand_slice =
            std::slice::from_raw_parts(ptr.add(offsets::TRUCK_BRAND_ID), offsets::STRING_SIZE);
        let id_slice = std::slice::from_raw_parts(ptr.add(offsets::TRUCK_ID), offsets::STRING_SIZE);
        let truck_id_hash = fnv1a_cstr(brand_slice) ^ fnv1a_cstr(id_slice).rotate_left(17);

        let trailer_attached =
            read_u8(ptr, offsets::TRAILER0_ATTACHED) != 0 || cargo_mass_kg > 1.0;

        let time_after = read_u64(ptr, offsets::TIME);
        if time_before != time_after {
            return Err(TelemetryError::TornRead);
        }

        Ok(TelemetrySnapshot {
            t_mono_ns,
            scs_time_us: time_after,
            sdk_active,
            game_paused,
            game,
            pos_x,
            pos_y,
            pos_z,
            heading_rad,
            speed_mps,
            accel_mps2,
            rpm,
            rpm_max,
            gear,
            throttle,
            brake,
            truck_id_hash,
            trailer_attached,
            cargo_mass_kg,
            wear_max,
        })
    }
}

#[cfg(windows)]
pub struct ScsSharedMemorySource {
    epoch: Instant,
    handle: windows_sys::Win32::Foundation::HANDLE,
    view: *const u8,
}

#[cfg(windows)]
unsafe impl Send for ScsSharedMemorySource {}

#[cfg(windows)]
impl ScsSharedMemorySource {
    pub fn new(epoch: Instant) -> Self {
        Self {
            epoch,
            handle: std::ptr::null_mut(),
            view: std::ptr::null(),
        }
    }

    pub fn read_vehicle_name(&mut self) -> Option<String> {
        if self.ensure_mapped().is_err() {
            return None;
        }
        let buf = unsafe { std::slice::from_raw_parts(self.view, SCS_SHM_SIZE) };
        parse_scs_vehicle_name(buf)
    }

    fn ensure_mapped(&mut self) -> Result<(), TelemetryError> {
        if !self.view.is_null() {
            return Ok(());
        }
        use windows_sys::Win32::System::Memory::{
            FILE_MAP_READ, MapViewOfFile, OpenFileMappingW,
        };

        let name: Vec<u16> = "Local\\SCSTelemetry\0".encode_utf16().collect();
        let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(TelemetryError::NotConnected);
        }

        let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, SCS_SHM_SIZE) };
        if view.Value.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(handle);
            }
            return Err(TelemetryError::Platform(
                "MapViewOfFile failed for Local\\SCSTelemetry".into(),
            ));
        }

        self.handle = handle;
        self.view = view.Value as *const u8;
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for ScsSharedMemorySource {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};

        if !self.view.is_null() {
            unsafe {
                UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.view as *mut _,
                });
            }
            self.view = std::ptr::null();
        }
        if !self.handle.is_null() {
            unsafe {
                CloseHandle(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}

#[cfg(windows)]
impl TelemetrySource for ScsSharedMemorySource {
    fn sample(&mut self) -> Result<TelemetrySnapshot, TelemetryError> {
        self.ensure_mapped()?;
        let buf = unsafe { std::slice::from_raw_parts(self.view, SCS_SHM_SIZE) };
        // Retry up to 3 times if we catch the plugin mid-write
        for _ in 0..3 {
            let t_mono_ns = self.epoch.elapsed().as_nanos() as u64;
            match parse_scs_buffer(buf, t_mono_ns) {
                Ok(snap) => return Ok(snap),
                Err(TelemetryError::TornRead) => std::hint::spin_loop(),
                Err(e) => return Err(e),
            }
        }
        Err(TelemetryError::TornRead)
    }

    fn source_name(&self) -> &'static str {
        "SCS Shared Memory (Local\\SCSTelemetry)"
    }

    fn vehicle_name(&mut self) -> Option<String> {
        self.read_vehicle_name()
    }
}

#[cfg(not(windows))]
pub struct ScsSharedMemorySource;

#[cfg(not(windows))]
impl ScsSharedMemorySource {
    pub fn new(_epoch: Instant) -> Self {
        Self
    }

    pub fn read_vehicle_name(&mut self) -> Option<String> {
        None
    }
}

#[cfg(not(windows))]
impl TelemetrySource for ScsSharedMemorySource {
    fn sample(&mut self) -> Result<TelemetrySnapshot, TelemetryError> {
        Err(TelemetryError::NotConnected)
    }

    fn source_name(&self) -> &'static str {
        "SCS Shared Memory (unsupported on non-Windows)"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synthetic_scs_shared_memory_buffer() {
        let mut buf = vec![0u8; SCS_SHM_SIZE];
        buf[offsets::SDK_ACTIVE] = 1;
        buf[offsets::PAUSED] = 0;
        buf[offsets::TIME..offsets::TIME + 8].copy_from_slice(&123_456_u64.to_le_bytes());
        buf[offsets::GAME..offsets::GAME + 4].copy_from_slice(&2_u32.to_le_bytes()); // ATS
        buf[offsets::GEAR..offsets::GEAR + 4].copy_from_slice(&6_i32.to_le_bytes());
        buf[offsets::SPEED..offsets::SPEED + 4].copy_from_slice(&27.777_f32.to_le_bytes());
        buf[offsets::ENGINE_RPM..offsets::ENGINE_RPM + 4].copy_from_slice(&1550.0_f32.to_le_bytes());
        buf[offsets::CARGO_MASS..offsets::CARGO_MASS + 4]
            .copy_from_slice(&18_000.0_f32.to_le_bytes());
        buf[offsets::COORD_X..offsets::COORD_X + 8].copy_from_slice(&(-104200.5_f64).to_le_bytes());
        buf[offsets::COORD_Y..offsets::COORD_Y + 8].copy_from_slice(&(120.25_f64).to_le_bytes());
        buf[offsets::COORD_Z..offsets::COORD_Z + 8].copy_from_slice(&(4410.0_f64).to_le_bytes());
        buf[offsets::ROT_X..offsets::ROT_X + 8].copy_from_slice(&(0.25_f64).to_le_bytes());
        buf[offsets::TRUCK_BRAND_ID..offsets::TRUCK_BRAND_ID + 7].copy_from_slice(b"kenwort");

        let snap = parse_scs_buffer(&buf, 999_000).expect("valid buffer");
        assert!(snap.sdk_active);
        assert!(!snap.game_paused);
        assert_eq!(snap.game, GameId::Ats);
        assert_eq!(snap.gear, 6);
        assert!((snap.speed_kph() - 100.0).abs() < 0.05);
        assert!((snap.pos_x - (-104200.5)).abs() < 1e-9);
        assert!((snap.pos_y - 120.25).abs() < 1e-9);
        assert!(snap.trailer_attached);
        assert_ne!(snap.truck_id_hash, 0);
    }
}
