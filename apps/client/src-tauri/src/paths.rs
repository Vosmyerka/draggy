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
fn resolve_documents_dir() -> Option<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    // Respect custom / OneDrive redirected Documents folder from Windows Registry
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders",
    ) {
        if let Ok(personal) = key.get_value::<String, _>("Personal") {
            let p = PathBuf::from(personal.trim());
            if !personal.trim().is_empty() && p.exists() {
                return Some(p);
            }
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let docs = PathBuf::from(profile).join("Documents");
        if docs.exists() {
            return Some(docs);
        }
    }
    None
}

#[cfg(not(windows))]
fn resolve_documents_dir() -> Option<PathBuf> {
    std::env::var("HOME")
        .ok()
        .map(|h| PathBuf::from(h).join("Documents"))
}

/// Returns the unified DRAGGY data folder (`Documents\DRAGGY`), creating it if needed.
pub fn data_dir() -> PathBuf {
    DATA_DIR
        .get_or_init(|| {
            let dir = resolve_documents_dir()
                .map(|d| d.join("DRAGGY"))
                .unwrap_or_else(|| {
                    std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().map(|d| d.join("DRAGGY_data")))
                        .unwrap_or_else(|| PathBuf::from("DRAGGY_data"))
                });
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::create_dir_all(dir.join("tracks"));
            dir
        })
        .clone()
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
