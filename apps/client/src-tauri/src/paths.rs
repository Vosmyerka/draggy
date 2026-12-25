//! Unified user data directory for DRAGGY (`Documents\DRAGGY`).
//!
//! Stores:
//! - `draggy.log`
//! - `draggy_local.db`
//! - `draggy_settings.json`
//! - `draggy_widgets_layout.json`
//! - `draggy_game_paths.json`
//! - `tracks/*.json`

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

#[cfg(windows)]
fn known_documents_dir() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};

    unsafe {
        let mut raw_ptr: *mut u16 = null_mut();
        let hr = SHGetKnownFolderPath(&FOLDERID_Documents, 0, null_mut(), &mut raw_ptr);
        if hr == 0 && !raw_ptr.is_null() {
            let mut len = 0usize;
            while *raw_ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(raw_ptr, len);
            let path = PathBuf::from(OsString::from_wide(slice));
            CoTaskMemFree(raw_ptr as *const std::ffi::c_void);
            if !path.as_os_str().is_empty() {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(windows)]
fn resolve_documents_candidates() -> Vec<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let mut out = Vec::new();
    // 1. Official Windows Known Folder API (matches "Documents / Документы" in Explorer)
    if let Some(p) = known_documents_dir() {
        out.push(p);
    }
    // 2. Classic %USERPROFILE%\Documents (even if OneDrive redirected or Documents wasn't created yet)
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(profile).join("Documents");
        if !out.contains(&p) {
            out.push(p);
        }
    }
    // 3. Registry fallback
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders",
    ) {
        if let Ok(personal) = key.get_value::<String, _>("Personal") {
            let p = PathBuf::from(personal.trim());
            if !personal.trim().is_empty() && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

#[cfg(not(windows))]
fn resolve_documents_candidates() -> Vec<PathBuf> {
    std::env::var("HOME")
        .ok()
        .map(|h| vec![PathBuf::from(h).join("Documents")])
        .unwrap_or_default()
}

/// Returns the unified DRAGGY data folder (`Documents\DRAGGY`), creating it if needed.
pub fn data_dir() -> PathBuf {
    let dir = DATA_DIR
        .get_or_init(|| {
            for docs in resolve_documents_candidates() {
                let candidate = docs.join("DRAGGY");
                if std::fs::create_dir_all(candidate.join("tracks")).is_ok() {
                    return candidate;
                }
            }
            let fallback = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("DRAGGY_data")))
                .unwrap_or_else(|| PathBuf::from("DRAGGY_data"));
            let _ = std::fs::create_dir_all(fallback.join("tracks"));
            fallback
        })
        .clone();
    // Always re-ensure directories exist in case user deleted the folder while app was running
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join("tracks"));
    dir
}

/// Sanitize a track ID into a valid Windows/POSIX filename stem.
pub fn safe_track_filename(track_id: &str) -> String {
    let cleaned: String = track_id
        .trim()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == ' ');
    if trimmed.is_empty() {
        "track".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn tracks_dir() -> PathBuf {
    let dir = data_dir().join("tracks");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn db_path() -> PathBuf {
    data_dir().join("draggy_local.db")
}

pub fn log_path() -> PathBuf {
    data_dir().join("draggy.log")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("draggy_settings.json")
}

pub fn widgets_layout_path() -> PathBuf {
    data_dir().join("draggy_widgets_layout.json")
}

pub fn obs_layout_path() -> PathBuf {
    data_dir().join("draggy_obs_layout.json")
}

pub fn game_paths_path() -> PathBuf {
    data_dir().join("draggy_game_paths.json")
}

pub fn ghosts_path() -> PathBuf {
    data_dir().join("ghosts.json")
}

fn copy_if_missing(src: &Path, dst: &Path) {
    if src.exists() && !dst.exists() && src != dst {
        let _ = std::fs::copy(src, dst);
    }
}

/// Non-destructively copy any legacy config/DB/tracks from next to the `.exe` or CWD
/// into `Documents\DRAGGY` on first run so existing users keep all their data.
pub fn migrate_legacy_files_if_needed() {
    let target = data_dir();
    let target_tracks = tracks_dir();

    let mut legacy_roots: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            legacy_roots.push(parent.to_path_buf());
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        if !legacy_roots.contains(&cwd) {
            legacy_roots.push(cwd);
        }
    }

    let files = [
        "draggy_settings.json",
        "draggy_widgets_layout.json",
        "draggy_game_paths.json",
        "draggy_local.db",
    ];

    for root in &legacy_roots {
        if root == &target {
            continue;
        }
        for name in files {
            copy_if_missing(&root.join(name), &target.join(name));
        }
        let legacy_tracks = root.join("tracks");
        if legacy_tracks.is_dir() && legacy_tracks != target_tracks {
            if let Ok(entries) = std::fs::read_dir(&legacy_tracks) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("json") {
                        if let Some(fname) = p.file_name() {
                            copy_if_missing(&p, &target_tracks.join(fname));
                        }
                    }
                }
            }
        }
    }
}
