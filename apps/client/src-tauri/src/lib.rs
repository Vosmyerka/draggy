mod native_hud;
mod obs_server;
mod p2p;
mod paths;
mod plugin_installer;
mod state;
mod updater;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use draggy_core::{
    ClientMsg, DriverRole, DriverStatus, FalseStartPolicy, GameId, GameKind, Gate2D, GateKind,
    RaceMode, Regulations, StartType, StartZone, TrackConfig, TrackRecorder, TrailPoint,
};
use draggy_server::db::{Database, RaceHistoryRecord};
use draggy_server::{ServerConfig, start_server};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, State, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use crate::plugin_installer::GameInstallStatus;
use crate::state::{
    AppSettings, ClientRuntime, HudSnapshot, HudWidgetLayout, ObsOverlayLayout,
    TelemetrySourceChoice, connect_ws_room, make_demo_track, spawn_telemetry_thread,
};

fn load_app_settings() -> AppSettings {
    std::fs::read_to_string(paths::settings_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn persist_app_settings(settings: &AppSettings) {
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = std::fs::write(paths::settings_path(), json);
    }
}

fn load_widgets_layout() -> Option<HudWidgetLayout> {
    std::fs::read_to_string(paths::widgets_layout_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}

fn persist_widgets_layout(layout: &HudWidgetLayout) {
    if let Ok(json) = serde_json::to_string_pretty(layout) {
        let _ = std::fs::write(paths::widgets_layout_path(), json);
    }
}

pub(crate) fn persist_widgets_layout_pub(layout: &HudWidgetLayout) {
    persist_widgets_layout(layout);
}

pub(crate) fn default_layout_for_primary_monitor() -> HudWidgetLayout {
    let mut layout = HudWidgetLayout::default();
    #[cfg(windows)]
    let (w, h) = unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
        };
        (
            (GetSystemMetrics(SM_CXSCREEN) as f32).max(800.0),
            (GetSystemMetrics(SM_CYSCREEN) as f32).max(600.0),
        )
    };
    #[cfg(not(windows))]
    let (w, h) = (1920.0_f32, 1080.0_f32);

    layout.speedometer.x = (w - 290.0).max(20.0);
    layout.speedometer.y = (h - 210.0).max(20.0);
    layout.minimap.x = (w - 460.0).max(20.0);
    layout.minimap.y = (h - 180.0).max(20.0);
    layout.standings.x = 24.0;
    layout.standings.y = 24.0;
    layout.lights.x = (w * 0.5 - 110.0).max(20.0);
    layout.lights.y = 28.0;
    layout.speed_board.x = 24.0;
    layout.speed_board.y = 280.0;
    layout
}

fn load_obs_layout() -> ObsOverlayLayout {
    std::fs::read_to_string(paths::obs_layout_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn persist_obs_layout(layout: &ObsOverlayLayout) {
    if let Ok(json) = serde_json::to_string_pretty(layout) {
        let _ = std::fs::write(paths::obs_layout_path(), json);
    }
}

fn parse_driver_role(raw: Option<&str>) -> DriverRole {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("spectator") => DriverRole::Spectator,
        Some("judge") => DriverRole::Judge,
        _ => DriverRole::Racer,
    }
}

#[tauri::command]
fn get_data_dir() -> String {
    paths::data_dir().to_string_lossy().to_string()
}

#[tauri::command]
fn open_data_dir() -> Result<(), String> {
    let dir = paths::data_dir();
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(&dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

struct AppStateWrapper(Arc<Mutex<ClientRuntime>>);

#[tauri::command]
fn subscribe_hud(state: State<'_, AppStateWrapper>, on_event: Channel<HudSnapshot>) {
    let mut rt = state.0.lock().unwrap();
    let _ = on_event.send(rt.hud.clone());
    rt.hud_channels.push(on_event);
}

#[tauri::command]
fn get_logs(state: State<'_, AppStateWrapper>) -> Vec<String> {
    let rt = state.0.lock().unwrap();
    rt.logs.iter().cloned().collect()
}

#[tauri::command]
async fn check_for_updates(
    state: State<'_, AppStateWrapper>,
    repo: String,
) -> Result<updater::UpdateInfo, String> {
    state
        .0
        .lock()
        .unwrap()
        .log("INFO", format!("Проверка обновлений GitHub: {}", repo));
    let res = updater::check_github_release(&repo).await;
    match &res {
        Ok(info) => state.0.lock().unwrap().log(
            "INFO",
            format!(
                "Обновления: текущая v{}, последняя v{} (есть обновление: {})",
                info.current_version, info.latest_version, info.has_update
            ),
        ),
        Err(e) => state.0.lock().unwrap().log("WARN", format!("Проверка обновлений: {}", e)),
    }
    res
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    state: State<'_, AppStateWrapper>,
    download_url: String,
) -> Result<(), String> {
    state
        .0
        .lock()
        .unwrap()
        .log("INFO", format!("Скачивание обновления: {}", download_url));
    updater::download_and_schedule_replace(&download_url).await?;
    {
        let mut rt = state.0.lock().unwrap();
        rt.log("INFO", "Обновление скачано — перезапуск DRAGGY...");
        if let Some(srv) = rt.local_server.take() {
            srv.shutdown();
        }
        if let Some(ws) = rt.ws_abort.take() {
            ws.abort();
        }
    }
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn get_settings() -> AppSettings {
    load_app_settings()
}

#[tauri::command]
fn get_steam_nickname() -> Option<String> {
    plugin_installer::detect_steam_nickname()
}

fn parse_key_code(token: &str) -> Option<Code> {
    match token.trim().to_ascii_uppercase().as_str() {
        "F1" => Some(Code::F1),
        "F2" => Some(Code::F2),
        "F3" => Some(Code::F3),
        "F4" => Some(Code::F4),
        "F5" => Some(Code::F5),
        "F6" => Some(Code::F6),
        "F7" => Some(Code::F7),
        "F8" => Some(Code::F8),
        "F9" => Some(Code::F9),
        "F10" => Some(Code::F10),
        "F11" => Some(Code::F11),
        "F12" => Some(Code::F12),
        "A" | "KEYA" => Some(Code::KeyA),
        "B" | "KEYB" => Some(Code::KeyB),
        "C" | "KEYC" => Some(Code::KeyC),
        "D" | "KEYD" => Some(Code::KeyD),
        "E" | "KEYE" => Some(Code::KeyE),
        "F" | "KEYF" => Some(Code::KeyF),
        "G" | "KEYG" => Some(Code::KeyG),
        "H" | "KEYH" => Some(Code::KeyH),
        "I" | "KEYI" => Some(Code::KeyI),
        "J" | "KEYJ" => Some(Code::KeyJ),
        "K" | "KEYK" => Some(Code::KeyK),
        "L" | "KEYL" => Some(Code::KeyL),
        "M" | "KEYM" => Some(Code::KeyM),
        "N" | "KEYN" => Some(Code::KeyN),
        "O" | "KEYO" => Some(Code::KeyO),
        "P" | "KEYP" => Some(Code::KeyP),
        "Q" | "KEYQ" => Some(Code::KeyQ),
        "R" | "KEYR" => Some(Code::KeyR),
        "S" | "KEYS" => Some(Code::KeyS),
        "T" | "KEYT" => Some(Code::KeyT),
        "U" | "KEYU" => Some(Code::KeyU),
        "V" | "KEYV" => Some(Code::KeyV),
        "W" | "KEYW" => Some(Code::KeyW),
        "X" | "KEYX" => Some(Code::KeyX),
        "Y" | "KEYY" => Some(Code::KeyY),
        "Z" | "KEYZ" => Some(Code::KeyZ),
        "0" | "DIGIT0" => Some(Code::Digit0),
        "1" | "DIGIT1" => Some(Code::Digit1),
        "2" | "DIGIT2" => Some(Code::Digit2),
        "3" | "DIGIT3" => Some(Code::Digit3),
        "4" | "DIGIT4" => Some(Code::Digit4),
        "5" | "DIGIT5" => Some(Code::Digit5),
        "6" | "DIGIT6" => Some(Code::Digit6),
        "7" | "DIGIT7" => Some(Code::Digit7),
        "8" | "DIGIT8" => Some(Code::Digit8),
        "9" | "DIGIT9" => Some(Code::Digit9),
        "NUMPAD0" | "NUM0" => Some(Code::Numpad0),
        "NUMPAD1" | "NUM1" => Some(Code::Numpad1),
        "NUMPAD2" | "NUM2" => Some(Code::Numpad2),
        "NUMPAD3" | "NUM3" => Some(Code::Numpad3),
        "NUMPAD4" | "NUM4" => Some(Code::Numpad4),
        "NUMPAD5" | "NUM5" => Some(Code::Numpad5),
        "NUMPAD6" | "NUM6" => Some(Code::Numpad6),
        "NUMPAD7" | "NUM7" => Some(Code::Numpad7),
        "NUMPAD8" | "NUM8" => Some(Code::Numpad8),
        "NUMPAD9" | "NUM9" => Some(Code::Numpad9),
        "NUMPADADD" | "NUM+" => Some(Code::NumpadAdd),
        "NUMPADSUBTRACT" | "NUM-" => Some(Code::NumpadSubtract),
        "NUMPADMULTIPLY" | "NUM*" => Some(Code::NumpadMultiply),
        "NUMPADDIVIDE" | "NUM/" => Some(Code::NumpadDivide),
        "NUMPADDECIMAL" | "NUM." => Some(Code::NumpadDecimal),
        "INSERT" => Some(Code::Insert),
        "DELETE" => Some(Code::Delete),
        "HOME" => Some(Code::Home),
        "END" => Some(Code::End),
        "PAGEUP" => Some(Code::PageUp),
        "PAGEDOWN" => Some(Code::PageDown),
        "BACKQUOTE" | "`" | "~" => Some(Code::Backquote),
        "MINUS" | "-" => Some(Code::Minus),
        "EQUAL" | "=" => Some(Code::Equal),
        "BRACKETLEFT" | "[" => Some(Code::BracketLeft),
        "BRACKETRIGHT" | "]" => Some(Code::BracketRight),
        "BACKSLASH" | "\\" => Some(Code::Backslash),
        "SEMICOLON" | ";" => Some(Code::Semicolon),
        "QUOTE" | "'" => Some(Code::Quote),
        "COMMA" | "," => Some(Code::Comma),
        "PERIOD" | "." => Some(Code::Period),
        "SLASH" | "/" => Some(Code::Slash),
        "SPACE" => Some(Code::Space),
        "TAB" => Some(Code::Tab),
        "PAUSE" => Some(Code::Pause),
        "SCROLLLOCK" => Some(Code::ScrollLock),
        "ARROWUP" | "UP" => Some(Code::ArrowUp),
        "ARROWDOWN" | "DOWN" => Some(Code::ArrowDown),
        "ARROWLEFT" | "LEFT" => Some(Code::ArrowLeft),
        "ARROWRIGHT" | "RIGHT" => Some(Code::ArrowRight),
        _ => None,
    }
}

/// Parse any user shortcut string like `"F9"`, `"Numpad0"`, `"Ctrl+H"`, `"Alt+Shift+R"`.
/// Empty string returns `None` (unbound).
fn parse_user_shortcut(raw: &str) -> Option<Shortcut> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut mods = Modifiers::empty();
    let mut key: Option<Code> = None;
    for part in trimmed.split('+') {
        let p = part.trim();
        match p.to_ascii_uppercase().as_str() {
            "CTRL" | "CONTROL" => mods |= Modifiers::CONTROL,
            "ALT" => mods |= Modifiers::ALT,
            "SHIFT" => mods |= Modifiers::SHIFT,
            "SUPER" | "WIN" | "META" => mods |= Modifiers::SUPER,
            _ => {
                if let Some(c) = parse_key_code(p) {
                    key = Some(c);
                }
            }
        }
    }
    let code = key?;
    let mods_opt = if mods.is_empty() { None } else { Some(mods) };
    Some(Shortcut::new(mods_opt, code))
}

fn register_user_hotkeys(
    app: &AppHandle,
    hud_key: &str,
    toggle_hud_key: &str,
    gate_key: &str,
    lights_key: &str,
    reset_key: &str,
) {
    let _ = app.global_shortcut().unregister_all();
    let mut seen: Vec<Shortcut> = Vec::new();
    for raw in [hud_key, toggle_hud_key, gate_key, lights_key, reset_key] {
        if let Some(sc) = parse_user_shortcut(raw) {
            if !seen.contains(&sc) {
                seen.push(sc);
                let _ = app.global_shortcut().register(sc);
            }
        }
    }
}

#[tauri::command]
fn save_settings(
    app: AppHandle,
    state: State<'_, AppStateWrapper>,
    mut settings: AppSettings,
) -> AppSettings {
    if settings.client_id.trim().len() < 8 {
        let existing = state.0.lock().unwrap().client_id.clone();
        if existing.len() >= 8 {
            settings.client_id = existing;
        }
    }
    persist_app_settings(&settings);
    register_user_hotkeys(
        &app,
        &settings.hotkey_hud,
        &settings.hotkey_toggle_hud,
        &settings.hotkey_gate,
        &settings.hotkey_lights,
        &settings.hotkey_reset,
    );
    let mut rt = state.0.lock().unwrap();
    rt.hud.speed_unit = settings.speed_unit.clone();
    rt.hud.language = settings.language.clone();
    rt.hud.hud_scale = settings.hud_scale.clamp(0.7, 1.5);
    rt.hud.hud_opacity = settings.hud_opacity.clamp(0.35, 1.0);
    rt.hud.hud_blur = settings.hud_blur;
    rt.hud.hud_compact = settings.hud_compact;
    rt.hud.minimap_rotate = settings.minimap_rotate;
    rt.hud.hud_shift_lights = settings.hud_shift_lights;
    rt.hud.auto_hide_hud = settings.auto_hide_hud;
    rt.hud.sound_enabled = settings.sound_enabled;
    rt.hud.sound_volume = settings.sound_volume.clamp(0.0, 1.0);
    rt.hud.lights_style = settings.lights_style.clone();
    rt.discord_webhook = settings.discord_webhook.trim().to_string();
    rt.hotkey_hud_code = settings.hotkey_hud.clone();
    rt.hotkey_toggle_hud_code = settings.hotkey_toggle_hud.clone();
    rt.hotkey_gate_code = settings.hotkey_gate.clone();
    rt.hotkey_lights_code = settings.hotkey_lights.clone();
    rt.hotkey_reset_code = settings.hotkey_reset.clone();
    if !settings.driver_name.trim().is_empty() {
        rt.local_driver_name = settings.driver_name.trim().to_string();
    }
    let scale_pct = rt.hud.hud_scale * 100.0;
    rt.log(
        "INFO",
        format!(
            "Настройки сохранены (ед: {}, масштаб: {:.0}%, хоткеи: {}/{}/{}/{}/{})",
            settings.speed_unit,
            scale_pct,
            settings.hotkey_lights,
            settings.hotkey_reset,
            settings.hotkey_toggle_hud,
            settings.hotkey_hud,
            settings.hotkey_gate
        ),
    );
    rt.push_hud();
    settings
}

#[tauri::command]
fn set_driver_name(state: State<'_, AppStateWrapper>, name: String) {
    let trimmed = name.trim();
    if !trimmed.is_empty() {
        let mut rt = state.0.lock().unwrap();
        rt.local_driver_name = trimmed.to_string();
    }
}

#[tauri::command]
fn save_widget_layout(state: State<'_, AppStateWrapper>, layout: HudWidgetLayout) {
    persist_widgets_layout(&layout);
    let mut rt = state.0.lock().unwrap();
    rt.hud.widget_layout = layout;
    rt.push_hud();
}

#[tauri::command]
fn save_obs_layout(state: State<'_, AppStateWrapper>, layout: ObsOverlayLayout) {
    persist_obs_layout(&layout);
    let mut rt = state.0.lock().unwrap();
    rt.hud.obs_layout = layout;
    rt.push_hud();
}

#[tauri::command]
fn reset_obs_layout(state: State<'_, AppStateWrapper>) -> ObsOverlayLayout {
    let layout = ObsOverlayLayout::default();
    persist_obs_layout(&layout);
    let mut rt = state.0.lock().unwrap();
    rt.hud.obs_layout = layout.clone();
    rt.log("INFO", "Раскладка OBS-оверлея сброшена по умолчанию");
    rt.push_hud();
    layout
}

#[tauri::command]
fn reset_widget_layout(_app: AppHandle, state: State<'_, AppStateWrapper>) -> HudWidgetLayout {
    let layout = default_layout_for_primary_monitor();
    persist_widgets_layout(&layout);
    let mut rt = state.0.lock().unwrap();
    rt.hud.widget_layout = layout.clone();
    rt.log("INFO", "Позиции всех виджетов HUD сброшены по умолчанию");
    rt.push_hud();
    layout
}

#[tauri::command]
fn clear_logs(state: State<'_, AppStateWrapper>) {
    let mut rt = state.0.lock().unwrap();
    rt.logs.clear();
    let _ = std::fs::write(paths::log_path(), "");
    rt.log("INFO", "Логи очищены");
}

#[tauri::command]
async fn start_local_server(
    state: State<'_, AppStateWrapper>,
    port: u16,
) -> Result<String, String> {
    let bind_addr: SocketAddr = format!("0.0.0.0:{}", port)
        .parse()
        .map_err(|e| format!("invalid port: {}", e))?;
    let discord_webhook = {
        let s = load_app_settings();
        let w = s.discord_webhook.trim().to_string();
        if w.is_empty() { None } else { Some(w) }
    };
    let handle = start_server(ServerConfig {
        bind_addr,
        db_path: state::local_db_path(),
        discord_webhook,
    })
    .await
    .map_err(|e| {
        state.0.lock().unwrap().log("ERROR", format!("Ошибка локального сервера: {}", e));
        e
    })?;

    let addr_str = format!("127.0.0.1:{}", handle.local_addr.port());
    let mut rt = state.0.lock().unwrap();
    if let Some(prev) = rt.local_server.take() {
        prev.shutdown();
    }
    rt.local_server = Some(handle);
    rt.log("INFO", format!("Локальный сервер запущен на {}", addr_str));
    Ok(addr_str)
}

#[tauri::command]
fn stop_local_server(state: State<'_, AppStateWrapper>) {
    let mut rt = state.0.lock().unwrap();
    if let Some(p2p) = rt.p2p_host.take() {
        p2p.shutdown();
        rt.hud.p2p_invite_code = None;
    }
    if let Some(srv) = rt.local_server.take() {
        srv.shutdown();
        rt.log("INFO", "Локальный сервер остановлен");
    }
    rt.push_hud();
}

/// Start an embedded local server + iroh P2P host tunnel and auto-connect the host as room Admin!
#[tauri::command]
async fn start_p2p_room(
    state: State<'_, AppStateWrapper>,
    room_code: String,
    driver_name: String,
    truck_label: String,
    password: Option<String>,
    role: Option<String>,
) -> Result<String, String> {
    let code = if room_code.trim().is_empty() {
        "DRAG01".to_string()
    } else {
        room_code.trim().to_uppercase()
    };

    // Persist profile
    let mut settings = load_app_settings();
    if !driver_name.trim().is_empty() {
        settings.driver_name = driver_name.trim().to_string();
    }
    if !truck_label.trim().is_empty() {
        settings.truck_label = truck_label.trim().to_string();
    }
    settings.room_code = code.clone();
    persist_app_settings(&settings);

    let discord_webhook = {
        let w = settings.discord_webhook.trim().to_string();
        if w.is_empty() { None } else { Some(w) }
    };

    // 1. Start embedded draggy-server on a random free loopback port (no port conflicts ever!)
    let srv_handle = start_server(ServerConfig {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        db_path: state::local_db_path(),
        discord_webhook,
    })
    .await
    .map_err(|e| format!("Не удалось запустить локальный сервер для P2P: {}", e))?;
    let local_addr = srv_handle.local_addr;

    // 2. Start iroh P2P host forwarding QUIC streams -> local_addr
    let p2p_handle = match p2p::start_p2p_host(local_addr, code.clone()).await {
        Ok(h) => h,
        Err(e) => {
            srv_handle.shutdown();
            return Err(e);
        }
    };
    let invite_code = p2p_handle.invite_code.clone();

    {
        let mut rt = state.0.lock().unwrap();
        if let Some(prev) = rt.p2p_host.take() {
            prev.shutdown();
        }
        if let Some(prev) = rt.p2p_guest.take() {
            prev.shutdown();
        }
        if let Some(prev) = rt.local_server.take() {
            prev.shutdown();
        }
        rt.local_server = Some(srv_handle);
        rt.p2p_host = Some(p2p_handle);
        rt.hud.p2p_invite_code = Some(invite_code.clone());
        rt.local_driver_name = settings.driver_name.clone();
        rt.log(
            "INFO",
            format!("P2P-комната {} запущена (iroh, локальный порт {})", code, local_addr.port()),
        );
        rt.push_hud();
    }

    // 3. Connect host's own client to local_addr so host is Admin
    let ws_url = format!("ws://127.0.0.1:{}/ws", local_addr.port());
    connect_ws_room(
        state.0.clone(),
        ws_url,
        code,
        settings.driver_name,
        settings.truck_label,
        password,
        parse_driver_role(role.as_deref()),
    )
    .await?;

    Ok(invite_code)
}

/// Join a friend's P2P room using their `DRAGGY-P2P:...` invite code (zero Radmin/VPN needed!).
#[tauri::command]
async fn join_p2p_room(
    state: State<'_, AppStateWrapper>,
    invite_code: String,
    driver_name: String,
    truck_label: String,
    password: Option<String>,
    role: Option<String>,
) -> Result<String, String> {
    let mut settings = load_app_settings();
    if !driver_name.trim().is_empty() {
        settings.driver_name = driver_name.trim().to_string();
    }
    if !truck_label.trim().is_empty() {
        settings.truck_label = truck_label.trim().to_string();
    }
    persist_app_settings(&settings);

    {
        let mut rt = state.0.lock().unwrap();
        rt.local_driver_name = settings.driver_name.clone();
        rt.log("INFO", "Подключение к P2P-комнате через iroh...");
    }

    let guest = p2p::start_p2p_guest_tunnel(&invite_code).await.map_err(|e| {
        state.0.lock().unwrap().log("ERROR", &e);
        e
    })?;
    let ws_url = guest.local_ws_url.clone();
    let room_code = guest.room_code.clone();

    {
        let mut rt = state.0.lock().unwrap();
        if let Some(prev) = rt.p2p_guest.take() {
            prev.shutdown();
        }
        if let Some(prev) = rt.p2p_host.take() {
            prev.shutdown();
            rt.hud.p2p_invite_code = None;
        }
        rt.p2p_guest = Some(guest);
    }

    connect_ws_room(
        state.0.clone(),
        ws_url,
        room_code.clone(),
        settings.driver_name,
        settings.truck_label,
        password,
        parse_driver_role(role.as_deref()),
    )
    .await
    .map_err(|e| {
        state.0.lock().unwrap().log("ERROR", format!("Ошибка WS поверх P2P: {}", e));
        e
    })?;

    Ok(room_code)
}

#[tauri::command]
async fn connect_room(
    state: State<'_, AppStateWrapper>,
    server_url: String,
    room_code: String,
    driver_name: String,
    truck_label: String,
    password: Option<String>,
    role: Option<String>,
) -> Result<(), String> {
    // Auto-persist VPS URL, driver profile, and room code so user never has to re-enter on restart
    let mut settings = load_app_settings();
    if !server_url.trim().is_empty() {
        settings.vps_server_url = server_url.trim().to_string();
    }
    if !driver_name.trim().is_empty() {
        settings.driver_name = driver_name.trim().to_string();
    }
    if !truck_label.trim().is_empty() {
        settings.truck_label = truck_label.trim().to_string();
    }
    if !room_code.trim().is_empty() {
        settings.room_code = room_code.trim().to_uppercase();
    }
    persist_app_settings(&settings);

    {
        let mut rt = state.0.lock().unwrap();
        rt.local_driver_name = settings.driver_name.clone();
        rt.log(
            "INFO",
            format!(
                "Подключение к {} (комната {}, пилот {})",
                server_url, room_code, driver_name
            ),
        );
    }
    let res = connect_ws_room(
        state.0.clone(),
        server_url,
        room_code,
        driver_name,
        truck_label,
        password,
        parse_driver_role(role.as_deref()),
    )
    .await;
    if let Err(ref e) = res {
        state.0.lock().unwrap().log("ERROR", format!("Ошибка подключения WS: {}", e));
    }
    res
}

#[tauri::command]
fn disconnect_room(state: State<'_, AppStateWrapper>) {
    let mut rt = state.0.lock().unwrap();
    if let Some(handle) = rt.ws_abort.take() {
        handle.abort();
    }
    if let Some(p2p) = rt.p2p_host.take() {
        p2p.shutdown();
    }
    if let Some(p2p) = rt.p2p_guest.take() {
        p2p.shutdown();
    }
    rt.hud.p2p_invite_code = None;
    rt.ws_out_tx = None;
    rt.hud.room_code = None;
    rt.hud.host_id = None;
    rt.hud.my_driver_id = None;
    rt.hud.is_host = false;
    rt.hud.is_judge = false;
    rt.hud.my_selected_for_race = true;
    rt.hud.my_penalty_ms = 0;
    rt.hud.my_status = "lobby".into();
    rt.hud.ws_reconnecting = false;
    rt.hud.announcement_text = None;
    rt.hud.standings.clear();
    rt.hud.drivers.clear();
    rt.set_engine_mp_locked(false);
    rt.log("INFO", "Отключено от комнаты");
    rt.push_hud();
}

#[tauri::command]
fn set_ready(state: State<'_, AppStateWrapper>, ready: bool) {
    let rt = state.0.lock().unwrap();
    rt.send_ws(ClientMsg::SetReady { ready });
}

#[tauri::command]
fn delete_saved_track(state: State<'_, AppStateWrapper>, track_id: String) -> Result<(), String> {
    let safe_id = paths::safe_track_filename(&track_id);
    let candidates = [
        paths::tracks_dir().join(format!("{}.json", safe_id)),
        paths::tracks_dir().join(format!("{}.json", track_id)),
        PathBuf::from(format!("tracks/{}.json", safe_id)),
        PathBuf::from(format!("tracks/{}.json", track_id)),
        PathBuf::from(format!("../../../tracks/{}.json", track_id)),
    ];
    let mut deleted = false;
    for path in candidates {
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
            deleted = true;
        }
    }
    if deleted {
        state
            .0
            .lock()
            .unwrap()
            .log("INFO", format!("Трасса {} удалена", track_id));
        Ok(())
    } else {
        Err("Файл трассы не найден".into())
    }
}

#[tauri::command]
fn save_edited_track(
    state: State<'_, AppStateWrapper>,
    mut track: TrackConfig,
) -> Result<TrackConfig, String> {
    // Re-index gates sequentially 0..N-1 after any inserts/deletes/reorders
    for (i, gate) in track.gates.iter_mut().enumerate() {
        gate.index = i as u16;
    }
    track.validate()?;
    let json = serde_json::to_string_pretty(&track).map_err(|e| e.to_string())?;
    let safe_id = paths::safe_track_filename(&track.id);
    let file_path = paths::tracks_dir().join(format!("{}.json", safe_id));
    std::fs::write(&file_path, json).map_err(|e| format!("Ошибка записи трассы: {}", e))?;

    let mut rt = state.0.lock().unwrap();
    rt.log(
        "INFO",
        format!(
            "Трасса «{}» обновлена и сохранена ({} ворот)",
            track.name,
            track.gates.len()
        ),
    );
    rt.set_track(track.clone());
    if rt.hud.is_host {
        rt.send_ws(ClientMsg::HostSetTrack {
            track: track.clone(),
        });
    }
    rt.push_hud();
    Ok(track)
}

#[tauri::command]
fn import_track_json(
    state: State<'_, AppStateWrapper>,
    json: String,
) -> Result<TrackConfig, String> {
    use base64::Engine as _;
    let trimmed = json.trim();
    if trimmed.is_empty() {
        return Err("Вставьте код DRAGGY1:... или содержимое JSON-файла трассы".into());
    }
    let decoded_json = if let Some(rest) = trimmed.strip_prefix("DRAGGY1:") {
        let compact: String = rest.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(compact.as_bytes())
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(compact.as_bytes()))
            .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(compact.as_bytes()))
            .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(compact.as_bytes()))
            .map_err(|e| format!("Некорректный код трассы DRAGGY1: {}", e))?;
        String::from_utf8(bytes)
            .map_err(|e| format!("Некорректная кодировка UTF-8 в коде трассы: {}", e))?
    } else {
        trimmed.to_string()
    };

    let mut track: TrackConfig = serde_json::from_str(&decoded_json)
        .map_err(|e| format!("Некорректный JSON трассы: {}", e))?;
    if track.id.trim().is_empty() || track.id.starts_with("ats-demo-") {
        let slug: String = track
            .name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .collect();
        track.id = format!("imported-{}", slug.trim_matches('-'));
    }
    for (i, gate) in track.gates.iter_mut().enumerate() {
        gate.index = i as u16;
    }
    track.validate()?;
    let pretty = serde_json::to_string_pretty(&track).map_err(|e| e.to_string())?;
    let safe_id = paths::safe_track_filename(&track.id);
    let file_path = paths::tracks_dir().join(format!("{}.json", safe_id));
    std::fs::write(&file_path, pretty)
        .map_err(|e| format!("Не удалось сохранить файл трассы ({}): {}", file_path.display(), e))?;
    let mut rt = state.0.lock().unwrap();
    rt.log(
        "INFO",
        format!("Импортирована трасса «{}» -> {}", track.name, file_path.display()),
    );
    rt.set_track(track.clone());
    if rt.hud.is_host {
        rt.send_ws(ClientMsg::HostSetTrack {
            track: track.clone(),
        });
    }
    rt.push_hud();
    Ok(track)
}

fn ws_url_to_http_history(ws_url: &str) -> Option<String> {
    let trimmed = ws_url.trim().trim_end_matches('/');
    let base = trimmed.strip_suffix("/ws").unwrap_or(trimmed);
    if let Some(rest) = base.strip_prefix("wss://") {
        Some(format!("https://{}/api/history", rest))
    } else if let Some(rest) = base.strip_prefix("ws://") {
        Some(format!("http://{}/api/history", rest))
    } else {
        None
    }
}

fn merge_history_record(combined: &mut Vec<RaceHistoryRecord>, item: RaceHistoryRecord) {
    if let Some(existing) = combined.iter_mut().find(|local| {
        local.room_code == item.room_code
            && local.track_id == item.track_id
            && local.finished_at.get(..16) == item.finished_at.get(..16)
    }) {
        // Prefer the record with more drivers (e.g. full multiplayer protocol over solo fallback),
        // or if equal, preserve whichever has breadcrumb trail points.
        let item_has_trail = item.results.iter().any(|r| !r.trail.is_empty());
        let existing_has_trail = existing.results.iter().any(|r| !r.trail.is_empty());
        if item.results.len() > existing.results.len()
            || (item.results.len() == existing.results.len() && item_has_trail && !existing_has_trail)
        {
            *existing = item;
        }
    } else {
        combined.push(item);
    }
}

#[tauri::command]
async fn get_race_history() -> Result<Vec<RaceHistoryRecord>, String> {
    let mut combined: Vec<RaceHistoryRecord> = Vec::new();
    let exe_db = state::local_db_path();
    if let Ok(db) = Database::open(&exe_db) {
        for item in db.list_race_history(50).await.unwrap_or_default() {
            merge_history_record(&mut combined, item);
        }
    }
    // Also check legacy relative `draggy_local.db` if CWD differs from exe directory
    let cwd_db = PathBuf::from("draggy_local.db");
    if cwd_db.exists() && cwd_db != exe_db {
        if let Ok(db) = Database::open(&cwd_db) {
            for item in db.list_race_history(50).await.unwrap_or_default() {
                merge_history_record(&mut combined, item);
            }
        }
    }

    // Also pull history from configured VPS server (if not localhost) so VPS races show up too
    let settings = load_app_settings();
    let url = settings.vps_server_url.trim();
    if !url.is_empty() && !url.contains("127.0.0.1") && !url.contains("localhost") {
        if let Some(http_url) = ws_url_to_http_history(url) {
            if let Ok(client) = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(3))
                .build()
            {
                if let Ok(resp) = client.get(&http_url).send().await {
                    if let Ok(remote) = resp.json::<Vec<RaceHistoryRecord>>().await {
                        for item in remote {
                            merge_history_record(&mut combined, item);
                        }
                    }
                }
            }
        }
    }

    combined.sort_by(|a, b| b.finished_at.cmp(&a.finished_at));
    combined.truncate(50);
    Ok(combined)
}

#[tauri::command]
async fn delete_race_history_item(id: i64) -> Result<(), String> {
    let db = Database::open(&state::local_db_path()).map_err(|e| e.to_string())?;
    db.delete_race_history(id).await
}

#[tauri::command]
async fn clear_invalid_history() -> Result<usize, String> {
    let db = Database::open(&state::local_db_path()).map_err(|e| e.to_string())?;
    db.delete_invalid_race_history().await
}

#[tauri::command]
fn set_spectator_mode(state: State<'_, AppStateWrapper>, spectator: bool) {
    let mut rt = state.0.lock().unwrap();
    rt.hud.spectator_mode = spectator;
    rt.hud.my_role = if spectator { "spectator" } else { "racer" }.into();
    rt.log(
        "INFO",
        if spectator {
            "Включён режим наблюдателя (не участвует в заезде)"
        } else {
            "Роль изменена на «Гонщик»"
        },
    );
    rt.send_ws(ClientMsg::SetSpectator { spectator });
    rt.push_hud();
}

#[tauri::command]
fn host_set_driver_role(
    state: State<'_, AppStateWrapper>,
    target_driver_id: String,
    role: String,
) -> Result<(), String> {
    let parsed = parse_driver_role(Some(&role));
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_none() || !rt.hud.is_host {
        return Err("Только админ комнаты может менять роли участников".into());
    }
    rt.log(
        "INFO",
        format!("Админ назначил роль {} участнику {}", parsed.as_str(), target_driver_id),
    );
    rt.send_ws(ClientMsg::HostSetRole {
        target_driver_id,
        role: parsed,
    });
    Ok(())
}

#[tauri::command]
fn transfer_admin(state: State<'_, AppStateWrapper>, target_driver_id: String) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_none() || !rt.hud.is_host {
        return Err("Только админ комнаты может передать права".into());
    }
    rt.log("INFO", format!("Передача прав админа пилоту {}", target_driver_id));
    rt.send_ws(ClientMsg::HostTransferAdmin { target_driver_id });
    Ok(())
}

#[tauri::command]
fn kick_driver(state: State<'_, AppStateWrapper>, target_driver_id: String) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_none() || !rt.hud.is_host {
        return Err("Только админ комнаты может кикать участников".into());
    }
    rt.log("INFO", format!("Кик участника {}", target_driver_id));
    rt.send_ws(ClientMsg::HostKickDriver { target_driver_id });
    Ok(())
}

#[tauri::command]
fn set_telemetry_source(state: State<'_, AppStateWrapper>, mode: String) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    rt.log("INFO", format!("Переключение источника телеметрии: {}", mode));
    match mode.as_str() {
        "drag" => {
            rt.pending_source = Some(TelemetrySourceChoice::MockDrag);
            let track = make_demo_track("drag");
            rt.set_track(track.clone());
            rt.send_ws(ClientMsg::HostSetTrack { track });
        }
        "circuit" => {
            rt.pending_source = Some(TelemetrySourceChoice::MockCircuit);
            let track = make_demo_track("circuit");
            rt.set_track(track.clone());
            rt.send_ws(ClientMsg::HostSetTrack { track });
        }
        _ => {
            rt.pending_source = Some(TelemetrySourceChoice::Scs);
        }
    }
    rt.push_hud();
    Ok(())
}

/// Create a Drag track strictly ahead of the truck's current live position & heading.
#[tauri::command]
fn create_drag_ahead(
    state: State<'_, AppStateWrapper>,
    distance_m: f64,
    gate_width_m: f64,
) -> Result<TrackConfig, String> {
    let dist = distance_m.clamp(50.0, 20_000.0);
    let width = gate_width_m.clamp(6.0, 120.0);

    let mut rt = state.0.lock().unwrap();
    let snap = rt.latest_snap;
    if !snap.sdk_active {
        return Err("Нет данных телеметрии из игры (запустите ATS/ETS2 или Mock-режим)".into());
    }

    let start_pos = snap.pos_xz();
    let forward = snap.forward_xz().normalized();
    if forward.length() < 0.5 {
        return Err("Не удалось определить курс грузовика".into());
    }
    let finish_center = start_pos.add(forward.scale(dist));
    let finish_gate = Gate2D::from_center_and_forward(
        0,
        GateKind::Finish,
        format!("Finish ({:.0}м)", dist),
        finish_center,
        forward,
        width,
    );

    let game = match snap.game {
        GameId::Ets2 => GameKind::Ets2,
        _ => GameKind::Ats,
    };

    let track = TrackConfig {
        schema_version: 1,
        id: format!("drag-ahead-{:.0}m", dist),
        name: format!("Quick Drag {:.0}м", dist),
        game,
        mode: RaceMode::Drag,
        laps: 1,
        start_type: StartType::AutoRollout,
        start_zone: Some(StartZone {
            center: start_pos,
            radius_m: 15.0,
            trigger_speed_mps: 0.1,
        }),
        gates: vec![finish_gate],
        regulations: Regulations::default(),
    };

    rt.log(
        "INFO",
        format!(
            "Создан Drag {:.0}м прямо перед игроком: старт ({:.1}, {:.1}) -> финиш ({:.1}, {:.1})",
            dist, start_pos.x, start_pos.z, finish_center.x, finish_center.z
        ),
    );
    rt.set_track(track.clone());
    rt.send_ws(ClientMsg::HostSetTrack {
        track: track.clone(),
    });
    rt.push_hud();
    Ok(track)
}

#[tauri::command]
fn start_free_dragy(state: State<'_, AppStateWrapper>, distance_m: Option<f64>) {
    let mut rt = state.0.lock().unwrap();
    let dist = distance_m.unwrap_or(402.336);
    rt.start_free_dragy_with_distance(dist);
    rt.log(
        "INFO",
        format!("Включён свободный режим Free Dragy / Roll ({:.0}м)", dist),
    );
    rt.push_hud();
}

#[tauri::command]
fn load_demo_track(state: State<'_, AppStateWrapper>, kind: String) -> Result<(), String> {
    let track = make_demo_track(&kind);
    let mut rt = state.0.lock().unwrap();
    rt.log("INFO", format!("Загружена демо-трасса: {}", track.name));
    rt.set_track(track.clone());
    rt.send_ws(ClientMsg::HostSetTrack { track });
    rt.push_hud();
    Ok(())
}

fn do_reset_race(runtime: &Arc<Mutex<ClientRuntime>>) -> Result<(), String> {
    let mut rt = runtime.lock().unwrap();
    // If user is in Free Dragy / Roll mode, always keep Free Dragy active and just reset its counters!
    if matches!(rt.engine, state::ActiveEngine::FreeDragy(_)) {
        rt.start_free_dragy();
        rt.log("INFO", "Free Dragy / Roll сброшен — готов к новому замеру");
        rt.push_hud();
        return Ok(());
    }
    if rt.ws_out_tx.is_some() {
        if !rt.hud.is_judge {
            return Err("Только судья комнаты может сбросить заезд для всех".into());
        }
        rt.log("INFO", "Отправлен общий сброс заезда всем участникам комнаты");
        rt.send_ws(ClientMsg::HostResetRace);
        // Also reset host locally right away so timer/lights stop instantaneously
        if let Some(track) = rt.active_track.clone() {
            rt.set_track(track);
        } else {
            rt.countdown = None;
            rt.hud.lights_active = 0;
            rt.hud.elapsed_ms = 0;
            rt.hud.race_state = "idle".into();
            rt.hud.gate_splits.clear();
            rt.hud.final_results.clear();
            rt.reset_ghost_run();
        }
        rt.push_hud();
        return Ok(());
    }
    let track = rt
        .active_track
        .clone()
        .ok_or_else(|| "Сначала выберите или разметьте трассу".to_string())?;
    rt.set_track(track.clone());
    rt.log("INFO", format!("Соло-заезд сброшен и готов к старту: {}", track.name));
    rt.push_hud();
    Ok(())
}

#[tauri::command]
fn reset_local_race(state: State<'_, AppStateWrapper>) -> Result<(), String> {
    do_reset_race(&state.0)
}

#[tauri::command]
fn list_saved_tracks() -> Vec<TrackConfig> {
    let mut tracks = Vec::new();
    let dirs = [
        paths::tracks_dir(),
        PathBuf::from("tracks"),
        PathBuf::from("../../../tracks"),
    ];
    for dir in dirs {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("json") {
                    if let Ok(content) = std::fs::read_to_string(&p) {
                        if let Ok(cfg) = serde_json::from_str::<TrackConfig>(&content) {
                            if !tracks.iter().any(|t: &TrackConfig| t.id == cfg.id) {
                                tracks.push(cfg);
                            }
                        }
                    }
                }
            }
        }
    }
    tracks.sort_by(|a, b| a.name.cmp(&b.name));
    tracks
}

#[tauri::command]
fn load_saved_track(state: State<'_, AppStateWrapper>, track: TrackConfig) -> Result<(), String> {
    track.validate()?;
    let mut rt = state.0.lock().unwrap();
    rt.log("INFO", format!("Загружена трасса: {} ({} ворот)", track.name, track.gates.len()));
    rt.set_track(track.clone());
    rt.send_ws(ClientMsg::HostSetTrack { track });
    rt.push_hud();
    Ok(())
}

#[tauri::command]
fn set_track_laps(state: State<'_, AppStateWrapper>, laps: u16) -> Result<u16, String> {
    let clamped = laps.clamp(1, 999);
    let mut rt = state.0.lock().unwrap();
    let mut track = rt
        .active_track
        .clone()
        .ok_or_else(|| "Сначала выберите или разметьте трассу".to_string())?;
    track.laps = clamped;
    rt.log(
        "INFO",
        format!("Количество кругов для «{}» изменено на {}", track.name, clamped),
    );
    rt.set_track(track.clone());
    rt.send_ws(ClientMsg::HostSetTrack { track });
    rt.push_hud();
    Ok(clamped)
}

fn do_start_countdown(runtime: &Arc<Mutex<ClientRuntime>>, delay_ms: u32) -> Result<(), String> {
    let mut rt = runtime.lock().unwrap();
    if matches!(rt.engine, state::ActiveEngine::FreeDragy(_)) {
        return Ok(());
    }
    if rt.ws_out_tx.is_some() {
        if !rt.hud.is_judge {
            return Err("Только судья комнаты может запускать светофор".into());
        }
        rt.log("INFO", format!("Судья запустил светофор для всех ({} мс)", delay_ms));
        rt.send_ws(ClientMsg::HostStartCountdown { delay_ms });
    } else {
        rt.log("INFO", format!("Соло светофор ({} мс)", delay_ms));
        let step = delay_ms / 5;
        rt.arm_countdown(delay_ms, [0, step, step * 2, step * 3, step * 4]);
        rt.push_hud();
    }
    Ok(())
}

#[tauri::command]
fn host_start_countdown(state: State<'_, AppStateWrapper>, delay_ms: u32) -> Result<(), String> {
    do_start_countdown(&state.0, delay_ms)
}

#[tauri::command]
fn judge_start_rolling(state: State<'_, AppStateWrapper>) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_none() || !rt.hud.is_judge {
        return Err("Только судья комнаты может открыть старт с хода".into());
    }
    rt.log("INFO", "Судья открыл старт с хода");
    rt.send_ws(ClientMsg::JudgeStartRolling);
    Ok(())
}

#[tauri::command]
fn judge_finish_race(state: State<'_, AppStateWrapper>) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_none() || !rt.hud.is_judge {
        return Err("Только судья комнаты может завершить заезд".into());
    }
    rt.log("INFO", "Судья принудительно завершил заезд");
    rt.send_ws(ClientMsg::JudgeFinishRace);
    Ok(())
}

#[tauri::command]
fn judge_set_driver_status(
    state: State<'_, AppStateWrapper>,
    target_driver_id: String,
    status: String,
) -> Result<(), String> {
    let parsed = match status.trim().to_ascii_lowercase().as_str() {
        "dsq" => DriverStatus::Dsq,
        "dnf" => DriverStatus::Dnf,
        "running" => DriverStatus::Running,
        "finished" => DriverStatus::Finished,
        "ready" => DriverStatus::Ready,
        _ => DriverStatus::Lobby,
    };
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_none() || !rt.hud.is_judge {
        return Err("Только судья комнаты может менять статус участника".into());
    }
    rt.log("INFO", format!("Судья выставил статус {:?} участнику {}", parsed, target_driver_id));
    rt.send_ws(ClientMsg::JudgeSetDriverStatus {
        target_driver_id,
        status: parsed,
    });
    Ok(())
}

#[tauri::command]
fn judge_add_penalty(
    state: State<'_, AppStateWrapper>,
    target_driver_id: String,
    penalty_ms: u64,
) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_none() || !rt.hud.is_judge {
        return Err("Только судья комнаты может назначать штрафы".into());
    }
    rt.log("INFO", format!("Судья назначил штраф {} мс участнику {}", penalty_ms, target_driver_id));
    rt.send_ws(ClientMsg::JudgeAddPenalty {
        target_driver_id,
        penalty_ms,
    });
    Ok(())
}

#[tauri::command]
fn judge_set_selected_drivers(
    state: State<'_, AppStateWrapper>,
    driver_ids: Vec<String>,
) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_none() || !rt.hud.is_judge {
        return Err("Только судья комнаты может выбирать участников заезда".into());
    }
    rt.log("INFO", format!("Судья обновил список участников заезда ({} выбрано)", driver_ids.len()));
    rt.send_ws(ClientMsg::JudgeSetSelectedDrivers { driver_ids });
    Ok(())
}

#[tauri::command]
fn judge_set_room_race_config(
    state: State<'_, AppStateWrapper>,
    false_start_policy: FalseStartPolicy,
    dnf_timeout_sec: u16,
) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_none() || !rt.hud.is_judge {
        return Err("Только судья комнаты может менять регламент старта".into());
    }
    rt.log(
        "INFO",
        format!(
            "Судья обновил регламент: фальстарт={:?}, авто-DNF={}с",
            false_start_policy, dnf_timeout_sec
        ),
    );
    rt.send_ws(ClientMsg::JudgeSetRoomRaceConfig {
        false_start_policy,
        dnf_timeout_sec,
    });
    Ok(())
}

#[tauri::command]
fn judge_announce(
    state: State<'_, AppStateWrapper>,
    text: String,
    kind: String,
) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_none() || !rt.hud.is_judge {
        return Err("Только судья комнаты может отправлять объявления".into());
    }
    rt.log("INFO", format!("Объявление судьи: {}", text));
    rt.send_ws(ClientMsg::JudgeAnnounce { text, kind });
    Ok(())
}

#[tauri::command]
fn set_custom_ghost(
    state: State<'_, AppStateWrapper>,
    track_id: Option<String>,
    trail: Vec<TrailPoint>,
    total_ms: u64,
    label: String,
) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    let key = track_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| rt.active_ghost_key());
    rt.set_custom_ghost(key, &trail, total_ms, label.clone())?;
    rt.log("INFO", format!("Загружен пользовательский Призрак (Ghost): {}", label));
    rt.push_hud();
    Ok(())
}

#[tauri::command]
fn host_update_regulations(
    state: State<'_, AppStateWrapper>,
    regulations: Regulations,
) -> Result<TrackConfig, String> {
    let mut rt = state.0.lock().unwrap();
    if rt.ws_out_tx.is_some() && !rt.hud.is_host {
        return Err("Только админ комнаты может менять регламент трассы".into());
    }
    let mut track = rt
        .active_track
        .clone()
        .ok_or_else(|| "Сначала выберите трассу для комнаты".to_string())?;
    track.regulations = regulations;
    rt.log("INFO", format!("Регламент трассы «{}» обновлён", track.name));
    rt.set_track(track.clone());
    if rt.ws_out_tx.is_some() {
        rt.send_ws(ClientMsg::HostSetTrack {
            track: track.clone(),
        });
    }
    rt.push_hud();
    Ok(track)
}

fn do_toggle_overlay_visible(app: &AppHandle, runtime: &Arc<Mutex<ClientRuntime>>) -> bool {
    let mut rt = runtime.lock().unwrap();
    rt.overlay_visible = !rt.overlay_visible;
    if let Some(win) = app.get_webview_window("overlay") {
        if rt.overlay_visible {
            let _ = win.show();
        } else {
            let _ = win.hide();
        }
    }
    rt.overlay_visible
}

#[tauri::command]
fn toggle_overlay_visible(app: AppHandle, state: State<'_, AppStateWrapper>) -> bool {
    do_toggle_overlay_visible(&app, &state.0)
}

fn apply_overlay_edit_mode(app: &AppHandle, runtime: &Arc<Mutex<ClientRuntime>>) {
    let edit_mode = {
        let mut rt = runtime.lock().unwrap();
        rt.hud.overlay_edit_mode = !rt.hud.overlay_edit_mode;
        rt.hud.overlay_edit_mode
    };
    if let Some(win) = app.get_webview_window("overlay") {
        let _ = win.set_ignore_cursor_events(!edit_mode);
        if edit_mode {
            let _ = win.set_focus();
        }
    }
    runtime.lock().unwrap().push_hud();
}

#[tauri::command]
fn toggle_overlay_edit_mode(app: AppHandle, state: State<'_, AppStateWrapper>) {
    apply_overlay_edit_mode(&app, &state.0);
}

#[tauri::command]
fn recorder_start(
    state: State<'_, AppStateWrapper>,
    name: String,
    game: String,
    mode: String,
    laps: u16,
    gate_width_m: f64,
) -> Result<(), String> {
    let game_kind = if game == "ETS2" {
        GameKind::Ets2
    } else {
        GameKind::Ats
    };
    let race_mode = if mode == "drag" {
        RaceMode::Drag
    } else {
        RaceMode::Circuit
    };
    let id = format!(
        "custom-{}",
        name.to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .collect::<String>()
    );
    let mut rt = state.0.lock().unwrap();
    rt.recorder = Some(TrackRecorder::new(
        id,
        name.clone(),
        game_kind,
        race_mode,
        laps,
        gate_width_m,
    ));
    rt.hud.recorder_active = true;
    rt.hud.recorder_gate_count = 0;
    rt.hud.map_gates.clear();
    rt.hud.map_start_zone = None;
    rt.hud.track_mode = Some(mode.clone());
    rt.log(
        "INFO",
        format!(
            "Track Recorder запущен: «{}» (режим: {}, ширина: {}м)",
            name, mode, gate_width_m
        ),
    );
    rt.push_hud();
    Ok(())
}

#[tauri::command]
fn recorder_set_start_zone(state: State<'_, AppStateWrapper>, radius_m: f64) -> Result<(), String> {
    let mut rt = state.0.lock().unwrap();
    let snap = rt.latest_snap;
    let sz = {
        let rec = rt
            .recorder
            .as_mut()
            .ok_or_else(|| "Track Recorder не запущен — нажмите «Начать разметку»".to_string())?;
        rec.set_start_zone(&snap, radius_m);
        rec.start_zone().cloned()
    };
    rt.hud.map_start_zone = sz;
    rt.log(
        "INFO",
        format!(
            "Стартовая зона Drag записана: X={:.1}, Z={:.1}, R={:.0}м",
            snap.pos_x, snap.pos_z, radius_m
        ),
    );
    rt.push_hud();
    Ok(())
}

fn do_recorder_add_gate(runtime: &Arc<Mutex<ClientRuntime>>) -> Result<usize, String> {
    let mut rt = runtime.lock().unwrap();
    let snap = rt.latest_snap;
    let (count, gates_clone, pos_x, pos_z) = {
        let rec = rt
            .recorder
            .as_mut()
            .ok_or_else(|| "Track Recorder не запущен — нажмите «Начать разметку»".to_string())?;
        rec.add_gate(&snap, None, None);
        (rec.gates().len(), rec.gates().to_vec(), snap.pos_x, snap.pos_z)
    };
    rt.hud.recorder_gate_count = count;
    rt.hud.map_gates = gates_clone;
    rt.log(
        "INFO",
        format!("Ворота #{} добавлены (X={:.1}, Z={:.1})", count, pos_x, pos_z),
    );
    rt.push_hud();
    Ok(count)
}

#[tauri::command]
fn recorder_add_gate(state: State<'_, AppStateWrapper>) -> Result<usize, String> {
    do_recorder_add_gate(&state.0)
}

#[tauri::command]
fn recorder_undo(state: State<'_, AppStateWrapper>) -> Result<usize, String> {
    let mut rt = state.0.lock().unwrap();
    let (count, gates_clone) = {
        let rec = rt
            .recorder
            .as_mut()
            .ok_or_else(|| "Track Recorder не запущен".to_string())?;
        rec.undo_last_gate();
        (rec.gates().len(), rec.gates().to_vec())
    };
    rt.hud.recorder_gate_count = count;
    rt.hud.map_gates = gates_clone;
    rt.log("INFO", format!("Отменены последние ворота (осталось: {})", count));
    rt.push_hud();
    Ok(count)
}

#[tauri::command]
fn recorder_cancel(state: State<'_, AppStateWrapper>) {
    let mut rt = state.0.lock().unwrap();
    rt.recorder = None;
    rt.hud.recorder_active = false;
    rt.hud.recorder_gate_count = 0;
    let (gates, sz) = match &rt.active_track {
        Some(t) => (t.gates.clone(), t.start_zone.clone()),
        None => (Vec::new(), None),
    };
    rt.hud.map_gates = gates;
    rt.hud.map_start_zone = sz;
    rt.log("INFO", "Разметка трассы отменена");
    rt.push_hud();
}

#[tauri::command]
fn recorder_finish(state: State<'_, AppStateWrapper>) -> Result<TrackConfig, String> {
    let mut rt = state.0.lock().unwrap();
    let rec_clone = rt
        .recorder
        .as_ref()
        .ok_or_else(|| "Track Recorder не запущен — нажмите «Начать разметку»".to_string())?
        .clone();

    // Validate on a clone FIRST so the recorder is NOT lost if e.g. circuit has < 2 gates!
    let track = rec_clone.build(Regulations::default()).map_err(|e| {
        let msg = if e.contains("at least 2 gates") {
            "Для кольцевой трассы нужно минимум 2 ворот (Старт/Финиш + хотя бы 1 чекпоинт). Поставьте ещё ворота!".to_string()
        } else if e.contains("at least 1 finish gate") {
            "Для драг-трассы нужны хотя бы 1 финишные ворота!".to_string()
        } else {
            e
        };
        rt.log("WARN", format!("Ошибка завершения разметки: {}", msg));
        msg
    })?;

    // Validation succeeded — now consume recorder and activate track
    rt.recorder = None;
    rt.hud.recorder_active = false;
    rt.hud.recorder_gate_count = 0;
    rt.log(
        "INFO",
        format!(
            "Трасса «{}» сохранена ({} ворот)",
            track.name,
            track.gates.len()
        ),
    );
    // Save track JSON to `Documents\DRAGGY\tracks\<id>.json` automatically
    if let Ok(json) = serde_json::to_string_pretty(&track) {
        let safe_id = paths::safe_track_filename(&track.id);
        let file_path = paths::tracks_dir().join(format!("{}.json", safe_id));
        let _ = std::fs::write(&file_path, json);
        rt.log("INFO", format!("Файл трассы сохранён: {}", file_path.display()));
    }

    rt.set_track(track.clone());
    rt.send_ws(ClientMsg::HostSetTrack {
        track: track.clone(),
    });
    rt.push_hud();
    Ok(track)
}

#[tauri::command]
fn check_scs_plugins(state: State<'_, AppStateWrapper>) -> Vec<GameInstallStatus> {
    let res = plugin_installer::check_all_games();
    let mut rt = state.0.lock().unwrap();
    for item in &res {
        rt.log(
            "INFO",
            format!(
                "Проверка {}: dir={:?}, dll_installed={} ({})",
                item.game, item.game_dir, item.dll_installed, item.source
            ),
        );
    }
    res
}

#[tauri::command]
fn set_custom_game_dir(
    state: State<'_, AppStateWrapper>,
    game: String,
    path: String,
) -> Result<String, String> {
    let res = plugin_installer::save_custom_path(&game, &path);
    match &res {
        Ok(m) => state.0.lock().unwrap().log("INFO", m),
        Err(e) => state.0.lock().unwrap().log("ERROR", e),
    }
    res
}

#[tauri::command]
async fn install_scs_plugin(
    state: State<'_, AppStateWrapper>,
    game: String,
    custom_dir: Option<String>,
) -> Result<String, String> {
    state
        .0
        .lock()
        .unwrap()
        .log("INFO", format!("Установка scs-telemetry.dll для {}", game));
    let res = plugin_installer::install_for_game(&game, custom_dir).await;
    match &res {
        Ok(m) => state.0.lock().unwrap().log("INFO", m),
        Err(e) => state.0.lock().unwrap().log("ERROR", e),
    }
    res
}

/// Configure WebView2 browser flags before the Tauri runtime initializes.
/// Must be called on the main thread from `main()` before `run()`.
pub fn prepare_webview2_env() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
        };
        unsafe {
            let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        }
        paths::migrate_legacy_files_if_needed();
        if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none() {
            let args = "--no-proxy-server --host-resolver-rules=\"MAP *.localhost 127.0.0.1\"";
            // SAFETY: called on the main thread at process startup before worker threads spawn.
            unsafe {
                std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", args);
            }
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Ensure Documents\DRAGGY exists and copy any legacy files from next to .exe on first run
    paths::migrate_legacy_files_if_needed();
    let runtime = Arc::new(Mutex::new(ClientRuntime::new()));
    // Load saved user settings on startup (and auto-fill Steam nickname & persistent client_id if missing)
    {
        let mut settings = load_app_settings();
        let mut settings_dirty = false;
        if settings.driver_name.trim().is_empty() || settings.driver_name.trim() == "Racer" {
            if let Some(steam_nick) = plugin_installer::detect_steam_nickname() {
                settings.driver_name = steam_nick;
                settings_dirty = true;
            }
        }
        if settings.client_id.trim().len() < 8 {
            // Generate a persistent deterministic-length client ID for seamless reconnects
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let pid = std::process::id() as u128;
            settings.client_id = format!("drg-{:016x}-{:08x}", nanos as u64, (pid ^ (nanos >> 64)) as u32);
            settings_dirty = true;
        }
        if settings_dirty {
            persist_app_settings(&settings);
        }
        let obs_layout = load_obs_layout();
        let mut rt = runtime.lock().unwrap();
        rt.client_id = settings.client_id;
        rt.hud.speed_unit = settings.speed_unit;
        rt.hud.language = settings.language;
        rt.hud.obs_layout = obs_layout;
        rt.hud.hud_scale = settings.hud_scale.clamp(0.7, 1.5);
        rt.hud.hud_opacity = settings.hud_opacity.clamp(0.35, 1.0);
        rt.hud.hud_blur = settings.hud_blur;
        rt.hud.hud_compact = settings.hud_compact;
        rt.hud.minimap_rotate = settings.minimap_rotate;
        rt.hud.hud_shift_lights = settings.hud_shift_lights;
        rt.hud.auto_hide_hud = settings.auto_hide_hud;
        rt.hud.sound_enabled = settings.sound_enabled;
        rt.hud.sound_volume = settings.sound_volume.clamp(0.0, 1.0);
        rt.hud.lights_style = settings.lights_style;
        rt.local_driver_name = settings.driver_name;
        rt.discord_webhook = settings.discord_webhook;
        rt.hotkey_hud_code = settings.hotkey_hud;
        rt.hotkey_toggle_hud_code = settings.hotkey_toggle_hud;
        rt.hotkey_gate_code = settings.hotkey_gate;
        rt.hotkey_lights_code = settings.hotkey_lights;
        rt.hotkey_reset_code = settings.hotkey_reset;
        if let Some(layout) = load_widgets_layout() {
            rt.hud.widget_layout = layout;
            rt.log("INFO", "Восстановлены сохранённые позиции виджетов HUD");
        } else {
            rt.hud.widget_layout = default_layout_for_primary_monitor();
        }
    }
    spawn_telemetry_thread(runtime.clone());
    obs_server::spawn_obs_server(runtime.clone());
    native_hud::spawn_native_hud(runtime.clone());

    let runtime_for_shortcut = runtime.clone();
    let runtime_for_setup = runtime.clone();

    tauri::Builder::default()
        .manage(AppStateWrapper(runtime))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let (hud_sc, toggle_hud_sc, gate_sc, lights_sc, reset_sc, rec_active) = {
                            let rt = runtime_for_shortcut.lock().unwrap();
                            (
                                parse_user_shortcut(&rt.hotkey_hud_code),
                                parse_user_shortcut(&rt.hotkey_toggle_hud_code),
                                parse_user_shortcut(&rt.hotkey_gate_code),
                                parse_user_shortcut(&rt.hotkey_lights_code),
                                parse_user_shortcut(&rt.hotkey_reset_code),
                                rt.recorder.is_some(),
                            )
                        };
                        if hud_sc.as_ref() == Some(shortcut) {
                            apply_overlay_edit_mode(app, &runtime_for_shortcut);
                        } else if toggle_hud_sc.as_ref() == Some(shortcut) {
                            do_toggle_overlay_visible(app, &runtime_for_shortcut);
                        } else if gate_sc.as_ref() == Some(shortcut) && rec_active {
                            let _ = do_recorder_add_gate(&runtime_for_shortcut);
                        } else if lights_sc.as_ref() == Some(shortcut) {
                            let _ = do_start_countdown(&runtime_for_shortcut, 5000);
                        } else if reset_sc.as_ref() == Some(shortcut) {
                            let _ = do_reset_race(&runtime_for_shortcut);
                        }
                    }
                })
                .build(),
        )
        .setup(move |app| {
            // When the main window is closed, shut down local server & exit the whole app (closing HUD overlay too!)
            if let Some(main_win) = app.get_webview_window("main") {
                let app_handle = app.handle().clone();
                let rt_close = runtime_for_setup.clone();
                main_win.on_window_event(move |ev| {
                    if matches!(ev, WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed) {
                        if let Ok(mut rt) = rt_close.lock() {
                            if let Some(p2p) = rt.p2p_host.take() {
                                p2p.shutdown();
                            }
                            if let Some(p2p) = rt.p2p_guest.take() {
                                p2p.shutdown();
                            }
                            if let Some(srv) = rt.local_server.take() {
                                srv.shutdown();
                            }
                            if let Some(ws) = rt.ws_abort.take() {
                                ws.abort();
                            }
                        }
                        app_handle.exit(0);
                    }
                });
            }

            // Size overlay to full primary monitor so individual HUD widgets can be placed anywhere on screen
            if let Some(overlay) = app.get_webview_window("overlay") {
                let _ = overlay.set_ignore_cursor_events(true);

                if let Ok(Some(monitor)) = overlay.primary_monitor() {
                    let pos = *monitor.position();
                    let size = *monitor.size();
                    let _ = overlay.set_position(PhysicalPosition::new(pos.x, pos.y));
                    let _ = overlay.set_size(PhysicalSize::new(size.width, size.height));
                }

                // Restore saved per-widget positions, or compute responsive defaults for current monitor
                let loaded = load_widgets_layout();
                let mut rt = runtime_for_setup.lock().unwrap();
                if let Some(layout) = loaded {
                    rt.hud.widget_layout = layout;
                    rt.log("INFO", "Восстановлены сохранённые позиции виджетов HUD");
                } else if let Ok(size) = overlay.inner_size() {
                    let scale = overlay.scale_factor().unwrap_or(1.0) as f32;
                    let w = (size.width as f32 / scale).max(800.0);
                    let h = (size.height as f32 / scale).max(600.0);
                    rt.hud.widget_layout.speedometer.x = (w - 280.0).max(20.0);
                    rt.hud.widget_layout.speedometer.y = (h - 200.0).max(20.0);
                    rt.hud.widget_layout.minimap.x = (w - 440.0).max(20.0);
                    rt.hud.widget_layout.minimap.y = (h - 170.0).max(20.0);
                    rt.hud.widget_layout.standings.x = 24.0;
                    rt.hud.widget_layout.standings.y = 24.0;
                    rt.hud.widget_layout.lights.x = (w * 0.5 - 120.0).max(20.0);
                    rt.hud.widget_layout.lights.y = 28.0;
                }
            }

            // Register user-configured global hotkeys
            let (hk_hud, hk_toggle_hud, hk_gate, hk_lights, hk_reset) = {
                let rt = runtime_for_setup.lock().unwrap();
                (
                    rt.hotkey_hud_code.clone(),
                    rt.hotkey_toggle_hud_code.clone(),
                    rt.hotkey_gate_code.clone(),
                    rt.hotkey_lights_code.clone(),
                    rt.hotkey_reset_code.clone(),
                )
            };
            register_user_hotkeys(
                app.handle(),
                &hk_hud,
                &hk_toggle_hud,
                &hk_gate,
                &hk_lights,
                &hk_reset,
            );
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            subscribe_hud,
            get_logs,
            clear_logs,
            get_data_dir,
            open_data_dir,
            get_settings,
            save_settings,
            get_steam_nickname,
            check_for_updates,
            install_update,
            set_driver_name,
            save_widget_layout,
            reset_widget_layout,
            save_obs_layout,
            reset_obs_layout,
            start_local_server,
            stop_local_server,
            start_p2p_room,
            join_p2p_room,
            connect_room,
            disconnect_room,
            set_ready,
            set_spectator_mode,
            host_set_driver_role,
            transfer_admin,
            kick_driver,
            delete_saved_track,
            save_edited_track,
            import_track_json,
            get_race_history,
            delete_race_history_item,
            clear_invalid_history,
            set_telemetry_source,
            create_drag_ahead,
            start_free_dragy,
            load_demo_track,
            reset_local_race,
            list_saved_tracks,
            load_saved_track,
            set_track_laps,
            host_start_countdown,
            judge_start_rolling,
            judge_finish_race,
            judge_set_driver_status,
            judge_add_penalty,
            judge_set_selected_drivers,
            judge_set_room_race_config,
            judge_announce,
            set_custom_ghost,
            host_update_regulations,
            toggle_overlay_visible,
            toggle_overlay_edit_mode,
            recorder_start,
            recorder_set_start_zone,
            recorder_add_gate,
            recorder_undo,
            recorder_cancel,
            recorder_finish,
            check_scs_plugins,
            set_custom_game_dir,
            install_scs_plugin,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DRAGGY Tauri application");
}
