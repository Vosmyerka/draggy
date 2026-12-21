use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use flate2::read::DeflateDecoder;
use serde::{Deserialize, Serialize};

const SCS_PLUGIN_ZIP_URL: &str =
    "https://github.com/RenCloud/scs-sdk-plugin/releases/download/V.1.12.1/release_v_1_12_1.zip";
const DRAGGY_PLUGIN_DLL_NAME: &str = "draggy-scs-telemetry.dll";

#[derive(Debug, Clone, Serialize)]
pub struct GameInstallStatus {
    pub game: &'static str,
    pub game_dir: Option<String>,
    pub plugins_dir: Option<String>,
    pub dll_installed: bool,
    pub dll_path: Option<String>,
    pub source: &'static str, // "manual" | "registry" | "steam_vdf" | "not_found"
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SavedPaths {
    paths: HashMap<String, String>,
}

fn load_custom_paths() -> HashMap<String, String> {
    std::fs::read_to_string(crate::paths::game_paths_path())
        .ok()
        .and_then(|s| serde_json::from_str::<SavedPaths>(&s).ok())
        .map(|sp| sp.paths)
        .unwrap_or_default()
}

pub fn save_custom_path(game: &str, dir: &str) -> Result<String, String> {
    let trimmed = dir.trim().trim_matches('"');
    if trimmed.is_empty() {
        let mut map = load_custom_paths();
        map.remove(game);
        let json = serde_json::to_string_pretty(&SavedPaths { paths: map })
            .map_err(|e| e.to_string())?;
        std::fs::write(crate::paths::game_paths_path(), json).map_err(|e| e.to_string())?;
        return Ok(format!("Ручной путь для {} сброшен (используется автопоиск)", game));
    }

    let path = PathBuf::from(trimmed);
    if !path.exists() {
        return Err(format!("Папка не существует: {}", trimmed));
    }
    let bin_x64 = path.join("bin").join("win_x64");
    if !bin_x64.exists() {
        return Err(format!(
            "В указанной папке не найдена подпапка bin\\win_x64 (укажите корневую папку игры, например E:\\Program\\Steam\\steamapps\\common\\American Truck Simulator)"
        ));
    }

    let mut map = load_custom_paths();
    map.insert(game.to_string(), trimmed.to_string());
    let json = serde_json::to_string_pretty(&SavedPaths { paths: map })
        .map_err(|e| e.to_string())?;
    std::fs::write(crate::paths::game_paths_path(), json).map_err(|e| e.to_string())?;
    Ok(format!("Путь для {} сохранён: {}", game, trimmed))
}

#[cfg(windows)]
fn registry_game_install_location(steam_app_id: &str) -> Option<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let subkey = format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App {}",
        steam_app_id
    );
    if let Ok(key) = hklm.open_subkey_with_flags(&subkey, KEY_READ | KEY_WOW64_64KEY) {
        if let Ok(loc) = key.get_value::<String, _>("InstallLocation") {
            let p = PathBuf::from(loc.trim());
            if p.join("bin").join("win_x64").exists() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn registry_game_install_location(_steam_app_id: &str) -> Option<PathBuf> {
    None
}

#[cfg(windows)]
fn registry_steam_roots() -> Vec<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};

    let mut roots = Vec::new();
    let mut push_unique = |raw: String| {
        let p = PathBuf::from(raw.trim().replace('/', "\\"));
        if p.exists() && !roots.contains(&p) {
            roots.push(p);
        }
    };

    if let Ok(hkcu_steam) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam") {
        if let Ok(v) = hkcu_steam.get_value::<String, _>("SteamPath") {
            push_unique(v);
        }
        if let Ok(v) = hkcu_steam.get_value::<String, _>("SteamExe") {
            if let Some(parent) = Path::new(&v).parent() {
                push_unique(parent.to_string_lossy().to_string());
            }
        }
    }

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for (sub, flags) in [
        (r"SOFTWARE\WOW6432Node\Valve\Steam", KEY_READ | KEY_WOW64_32KEY),
        (r"SOFTWARE\Valve\Steam", KEY_READ | KEY_WOW64_64KEY),
    ] {
        if let Ok(k) = hklm.open_subkey_with_flags(sub, flags) {
            if let Ok(v) = k.get_value::<String, _>("InstallPath") {
                push_unique(v);
            }
        }
    }

    roots
}

#[cfg(not(windows))]
fn registry_steam_roots() -> Vec<PathBuf> {
    Vec::new()
}

/// Parse Steam `config\loginusers.vdf` and return the active account's `PersonaName`.
/// Prefers the entry with `"MostRecent" "1"`, falling back to the highest `"Timestamp"`.
fn parse_loginusers_vdf(content: &str) -> Option<String> {
    let mut best_recent: Option<String> = None;
    let mut best_ts: (u64, Option<String>) = (0, None);

    let mut depth: i32 = 0;
    let mut cur_persona: Option<String> = None;
    let mut cur_recent = false;
    let mut cur_ts: u64 = 0;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line == "{" {
            depth += 1;
            if depth == 2 {
                cur_persona = None;
                cur_recent = false;
                cur_ts = 0;
            }
            continue;
        }
        if line == "}" {
            if depth == 2 {
                if let Some(name) = cur_persona.take().filter(|s| !s.trim().is_empty()) {
                    if cur_recent {
                        best_recent = Some(name);
                    } else if cur_ts >= best_ts.0 {
                        best_ts = (cur_ts, Some(name));
                    }
                }
            }
            depth = (depth - 1).max(0);
            continue;
        }
        if depth == 2 {
            // Parse `"Key"   "Value"`
            let mut parts = Vec::new();
            let mut in_quotes = false;
            let mut escaped = false;
            let mut cur = String::new();
            for ch in line.chars() {
                if escaped {
                    cur.push(ch);
                    escaped = false;
                    continue;
                }
                if ch == '\\' && in_quotes {
                    escaped = true;
                    continue;
                }
                if ch == '"' {
                    if in_quotes {
                        parts.push(std::mem::take(&mut cur));
                        in_quotes = false;
                    } else {
                        in_quotes = true;
                    }
                } else if in_quotes {
                    cur.push(ch);
                }
            }
            if parts.len() >= 2 {
                match parts[0].to_ascii_lowercase().as_str() {
                    "personaname" => {
                        let trimmed = parts[1].trim();
                        if !trimmed.is_empty() {
                            cur_persona = Some(trimmed.to_string());
                        }
                    }
                    "mostrecent" => {
                        cur_recent = parts[1].trim() == "1";
                    }
                    "timestamp" => {
                        cur_ts = parts[1].trim().parse::<u64>().unwrap_or(0);
                    }
                    _ => {}
                }
            }
        }
    }

    best_recent.or(best_ts.1)
}

/// Detect the local Steam user's display nickname (`PersonaName`) from `loginusers.vdf`
/// or Windows Registry (`HKCU\Software\Valve\Steam\LastGameNameUsed`).
pub fn detect_steam_nickname() -> Option<String> {
    let mut roots = registry_steam_roots();
    for fallback in [
        r"C:\Program Files (x86)\Steam",
        r"C:\Program Files\Steam",
        r"D:\Steam",
        r"E:\Steam",
    ] {
        let p = PathBuf::from(fallback);
        if p.exists() && !roots.contains(&p) {
            roots.push(p);
        }
    }

    for root in roots {
        let vdf = root.join("config").join("loginusers.vdf");
        if let Ok(content) = std::fs::read_to_string(&vdf) {
            if let Some(name) = parse_loginusers_vdf(&content) {
                return Some(name);
            }
        }
    }

    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        if let Ok(hkcu_steam) =
            RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam")
        {
            if let Ok(name) = hkcu_steam.get_value::<String, _>("LastGameNameUsed") {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }

    None
}

/// Discover Steam library roots via Windows Registry + `libraryfolders.vdf` + common drive paths.
fn discover_steam_libraries() -> Vec<PathBuf> {
    let mut roots = registry_steam_roots();

    let fallback_steam = [
        r"C:\Program Files (x86)\Steam",
        r"C:\Program Files\Steam",
        r"D:\Steam",
        r"D:\SteamLibrary",
        r"E:\Steam",
        r"E:\SteamLibrary",
        r"E:\Program\Steam",
        r"F:\SteamLibrary",
    ];
    for s in fallback_steam {
        let p = PathBuf::from(s);
        if p.exists() && !roots.contains(&p) {
            roots.push(p);
        }
    }

    // Parse `steamapps/libraryfolders.vdf` from every known Steam root to find secondary drives
    let initial_roots = roots.clone();
    for base in &initial_roots {
        let vdf = base.join("steamapps").join("libraryfolders.vdf");
        if let Ok(content) = std::fs::read_to_string(&vdf) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("\"path\"") {
                    if let Some(val) = trimmed.split('"').nth(3) {
                        let clean = val.replace("\\\\", "\\");
                        let p = PathBuf::from(clean);
                        if p.exists() && !roots.contains(&p) {
                            roots.push(p);
                        }
                    }
                }
            }
        }
    }
    roots
}

fn find_game_dir(game: &str, steam_app_id: &str, folder_name: &str) -> (Option<PathBuf>, &'static str) {
    // 1. User's manual override takes highest priority
    let custom = load_custom_paths();
    if let Some(manual) = custom.get(game) {
        let p = PathBuf::from(manual);
        if p.join("bin").join("win_x64").exists() {
            return (Some(p), "manual");
        }
    }

    // 2. Direct Windows Registry Steam App Uninstall entry (most reliable across drives!)
    if let Some(p) = registry_game_install_location(steam_app_id) {
        return (Some(p), "registry");
    }

    // 3. Steam library folders (from Registry SteamPath + libraryfolders.vdf)
    for lib in discover_steam_libraries() {
        let candidate = lib.join("steamapps").join("common").join(folder_name);
        if candidate.join("bin").join("win_x64").exists() {
            return (Some(candidate), "steam_vdf");
        }
    }

    (None, "not_found")
}

fn inspect_game(game: &'static str, steam_app_id: &str, folder_name: &str) -> GameInstallStatus {
    let (dir_opt, source) = find_game_dir(game, steam_app_id, folder_name);
    if let Some(dir) = dir_opt {
        let plugins_dir = dir.join("bin").join("win_x64").join("plugins");
        let draggy_dll = plugins_dir.join(DRAGGY_PLUGIN_DLL_NAME);
        let legacy_dll = plugins_dir.join("scs-telemetry.dll");
        let (installed, dll_path) = if draggy_dll.exists() {
            (true, Some(draggy_dll.to_string_lossy().to_string()))
        } else if legacy_dll.exists() {
            (true, Some(legacy_dll.to_string_lossy().to_string()))
        } else {
            (false, Some(draggy_dll.to_string_lossy().to_string()))
        };
        GameInstallStatus {
            game,
            game_dir: Some(dir.to_string_lossy().to_string()),
            plugins_dir: Some(plugins_dir.to_string_lossy().to_string()),
            dll_installed: installed,
            dll_path,
            source,
        }
    } else {
        GameInstallStatus {
            game,
            game_dir: None,
            plugins_dir: None,
            dll_installed: false,
            dll_path: None,
            source: "not_found",
        }
    }
}

pub fn check_all_games() -> Vec<GameInstallStatus> {
    vec![
        inspect_game("ATS", "270880", "American Truck Simulator"),
        inspect_game("ETS2", "227300", "Euro Truck Simulator 2"),
    ]
}

/// Download & install `scs-telemetry.dll` into `<game>/bin/win_x64/plugins/scs-telemetry.dll`.
pub async fn install_for_game(game: &str, custom_dir: Option<String>) -> Result<String, String> {
    if let Some(dir) = custom_dir {
        if !dir.trim().is_empty() {
            save_custom_path(game, &dir)?;
        }
    }

    let (app_id, folder) = match game {
        "ATS" => ("270880", "American Truck Simulator"),
        "ETS2" => ("227300", "Euro Truck Simulator 2"),
        other => return Err(format!("Неизвестная игра: {}", other)),
    };

    let (game_dir_opt, _) = find_game_dir(game, app_id, folder);
    let game_dir = game_dir_opt.ok_or_else(|| {
        format!(
            "Папка установки {} не найдена. Укажите путь вручную (например, E:\\Program\\Steam\\steamapps\\common\\{})",
            folder, folder
        )
    })?;

    let plugins_dir = game_dir.join("bin").join("win_x64").join("plugins");
    std::fs::create_dir_all(&plugins_dir)
        .map_err(|e| format!("Не удалось создать папку plugins: {}", e))?;

    let target = plugins_dir.join(DRAGGY_PLUGIN_DLL_NAME);
    download_dll(&target).await?;

    Ok(format!(
        "{} установлен в {}",
        DRAGGY_PLUGIN_DLL_NAME,
        target.to_string_lossy()
    ))
}

async fn download_dll(target: &Path) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .user_agent("DRAGGY-Telemetry-Installer/0.1")
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .get(SCS_PLUGIN_ZIP_URL)
        .send()
        .await
        .map_err(|e| format!("Ошибка загрузки архива scs-sdk-plugin: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub вернул HTTP {} при скачивании scs-sdk-plugin",
            resp.status()
        ));
    }

    let zip_bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    let dll_bytes = extract_win64_dll_from_zip(&zip_bytes)?;
    if dll_bytes.len() < 10_000 || &dll_bytes[0..2] != b"MZ" {
        return Err("Извлечённый scs-telemetry.dll повреждён".into());
    }

    std::fs::write(target, &dll_bytes)
        .map_err(|e| format!("Не удалось записать DLL: {}", e))?;
    Ok(())
}

/// Extract `.../Win64/scs-telemetry.dll` from a standard ZIP archive using Central Directory headers.
fn extract_win64_dll_from_zip(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 22 {
        return Err("Архив ZIP слишком мал".into());
    }
    // Locate End of Central Directory (PK\x05\x06)
    let min_pos = data.len().saturating_sub(65_557);
    let mut eocd_pos = None;
    for i in (min_pos..=data.len() - 22).rev() {
        if &data[i..i + 4] == b"PK\x05\x06" {
            eocd_pos = Some(i);
            break;
        }
    }
    let eocd = eocd_pos.ok_or_else(|| "Не найдена сигнатура EOCD в ZIP-архиве".to_string())?;
    let cd_size = u32::from_le_bytes(data[eocd + 12..eocd + 16].try_into().unwrap()) as usize;
    let cd_offset = u32::from_le_bytes(data[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&end| end <= data.len())
        .ok_or_else(|| "Некорректный смещение Central Directory в ZIP".to_string())?;

    let mut pos = cd_offset;
    while pos + 46 <= cd_end {
        if &data[pos..pos + 4] != b"PK\x01\x02" {
            break;
        }
        let method = u16::from_le_bytes(data[pos + 10..pos + 12].try_into().unwrap());
        let comp_size = u32::from_le_bytes(data[pos + 20..pos + 24].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes(data[pos + 28..pos + 30].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(data[pos + 30..pos + 32].try_into().unwrap()) as usize;
        let comment_len = u16::from_le_bytes(data[pos + 32..pos + 34].try_into().unwrap()) as usize;
        let local_offset = u32::from_le_bytes(data[pos + 42..pos + 46].try_into().unwrap()) as usize;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        if name_end > cd_end {
            break;
        }
        let name = std::str::from_utf8(&data[name_start..name_end]).unwrap_or("");
        let name_lower = name.to_ascii_lowercase();

        if name_lower.ends_with("win64/scs-telemetry.dll") {
            if local_offset + 30 > data.len() || &data[local_offset..local_offset + 4] != b"PK\x03\x04" {
                return Err("Повреждён локальный заголовок ZIP для scs-telemetry.dll".into());
            }
            let l_name_len = u16::from_le_bytes(data[local_offset + 26..local_offset + 28].try_into().unwrap()) as usize;
            let l_extra_len = u16::from_le_bytes(data[local_offset + 28..local_offset + 30].try_into().unwrap()) as usize;
            let payload_start = local_offset + 30 + l_name_len + l_extra_len;
            let payload_end = payload_start + comp_size;
            if payload_end > data.len() {
                return Err("Повреждён размер файла в ZIP".into());
            }
            let payload = &data[payload_start..payload_end];
            return match method {
                0 => Ok(payload.to_vec()),
                8 => {
                    let mut decoder = DeflateDecoder::new(payload);
                    let mut out = Vec::new();
                    decoder
                        .read_to_end(&mut out)
                        .map_err(|e| format!("Ошибка распаковки DEFLATE: {}", e))?;
                    Ok(out)
                }
                other => Err(format!("Неподдерживаемый метод сжатия ZIP: {}", other)),
            };
        }

        pos = name_end + extra_len + comment_len;
    }

    Err("В архиве не найден файл Win64/scs-telemetry.dll".into())
}
