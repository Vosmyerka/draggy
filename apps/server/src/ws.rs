use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse;
use draggy_core::{
    ClientMsg, DriverRole, DriverStatus, FalseStartPolicy, PROTOCOL_VERSION, RoomPhase, ServerMsg,
    ViolationKind,
};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::discord::post_results_to_discord;
use crate::state::{AppState, RoomState, now_unix_ms};
use crate::timing::DriverLiveState;

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(socket: WebSocket, state: AppState) {
    let mut driver_id = Uuid::new_v4().to_string();
    let (mut ws_tx, mut ws_rx) = socket.split();

    let (direct_tx, mut direct_rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    let mut current_room: Option<Arc<RwLock<RoomState>>> = None;
    let mut room_rx: Option<tokio::sync::broadcast::Receiver<Arc<String>>> = None;

    // Dedicated writer task or select loop
    loop {
        tokio::select! {
            // 1. Direct message to this client (Welcome, Pong, Error)
            Some(msg_json) = direct_rx.recv() => {
                if ws_tx.send(Message::Text(msg_json.into())).await.is_err() {
                    break;
                }
            }
            // 2. Room broadcast message
            Ok(bcast_json) = async {
                match &mut room_rx {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                if ws_tx.send(Message::Text((*bcast_json).clone().into())).await.is_err() {
                    break;
                }
            }
            // 3. Incoming WebSocket message from client
            maybe_msg = ws_rx.next() => {
                let Some(Ok(msg)) = maybe_msg else {
                    break;
                };
                let text = match msg {
                    Message::Text(t) => t.to_string(),
                    Message::Close(_) => break,
                    Message::Ping(p) => {
                        let _ = ws_tx.send(Message::Pong(p)).await;
                        continue;
                    }
                    _ => continue,
                };

                let parsed: ClientMsg = match serde_json::from_str(&text) {
                    Ok(m) => m,
                    Err(e) => {
                        send_direct(&direct_tx, &ServerMsg::Error {
                            message: format!("invalid message: {}", e),
                        });
                        continue;
                    }
                };

                match parsed {
                    ClientMsg::Ping { client_t_ms } => {
                        send_direct(&direct_tx, &ServerMsg::Pong {
                            client_t_ms,
                            server_t_ms: now_unix_ms(),
                        });
                    }

                    ClientMsg::JoinRoom {
                        room_code,
                        driver_name,
                        truck_label,
                        password,
                        role,
                        client_id,
                        protocol_version: _,
                    } => {
                        let clean_pw = password
                            .map(|p| p.trim().to_string())
                            .filter(|p| !p.is_empty());

                        if let Some(cid) = client_id.map(|s| s.trim().to_string()).filter(|s| s.len() >= 8 && s.len() <= 64) {
                            driver_id = cid;
                        }

                        let room = state.get_or_create_room(&room_code, &driver_id).await;
                        let is_host;
                        {
                            let mut r = room.write().await;
                            if r.drivers.is_empty() {
                                // New or empty room: creator becomes Admin and sets optional password
                                r.host_id = driver_id.clone();
                                r.password = clean_pw;
                            } else if let Some(required_pw) = &r.password {
                                if clean_pw.as_deref() != Some(required_pw.as_str()) {
                                    send_direct(&direct_tx, &ServerMsg::Error {
                                        message: "Неверный пароль комнаты".into(),
                                    });
                                    continue;
                                }
                            }

                            // Leave previous room if any (only after password check passed!)
                            drop(r);
                            if let Some(prev_room) = current_room.take() {
                                leave_room(&prev_room, &driver_id, false).await;
                            }

                            let mut r = room.write().await;
                            is_host = r.host_id == driver_id;
                            r.disconnected_at_ms.remove(&driver_id);

                            if let Some(existing) = r.drivers.get_mut(&driver_id) {
                                // Reconnected within grace period: preserve role, status, race progress & trail!
                                existing.name = driver_name;
                                existing.truck_label = truck_label;
                            } else {
                                // Only room creator/admin can join directly as Judge; regular users clamp Judge -> Spectator
                                let effective_role = if !is_host && role == DriverRole::Judge {
                                    DriverRole::Spectator
                                } else {
                                    role
                                };
                                let mut live = DriverLiveState::new(driver_id.clone(), driver_name, truck_label);
                                live.role = effective_role;
                                live.spectator = effective_role.is_non_racer();
                                r.drivers.insert(driver_id.clone(), live);
                            }
                            r.direct_senders.insert(driver_id.clone(), direct_tx.clone());
                            room_rx = Some(r.tx.subscribe());
                            send_direct(&direct_tx, &ServerMsg::Welcome {
                                driver_id: driver_id.clone(),
                                is_host,
                                protocol_version: PROTOCOL_VERSION,
                            });
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            r.broadcast_standings();
                        }
                        current_room = Some(room);
                    }

                    ClientMsg::SetReady { ready } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if let Some(d) = r.drivers.get_mut(&driver_id) {
                                if !d.role.is_non_racer() {
                                    d.ready = ready;
                                    d.status = if ready { DriverStatus::Ready } else { DriverStatus::Lobby };
                                }
                            }
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                        }
                    }

                    ClientMsg::SetSpectator { spectator } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if let Some(d) = r.drivers.get_mut(&driver_id) {
                                // Regular users toggle between Racer and Spectator (cannot self-promote to Judge)
                                let next_role = if spectator {
                                    if d.role == DriverRole::Judge {
                                        DriverRole::Judge
                                    } else {
                                        DriverRole::Spectator
                                    }
                                } else {
                                    DriverRole::Racer
                                };
                                d.role = next_role;
                                d.spectator = next_role.is_non_racer();
                                if d.spectator {
                                    d.ready = false;
                                    d.status = DriverStatus::Lobby;
                                }
                            }
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            r.broadcast_standings();
                        }
                    }

                    ClientMsg::HostSetRole { target_driver_id, role } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if r.host_id != driver_id {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "Только админ комнаты может менять роли участников".into(),
                                });
                                continue;
                            }
                            if let Some(d) = r.drivers.get_mut(&target_driver_id) {
                                d.role = role;
                                d.spectator = role.is_non_racer();
                                if d.spectator {
                                    d.ready = false;
                                    d.status = DriverStatus::Lobby;
                                }
                            }
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            r.broadcast_standings();
                        }
                    }

                    ClientMsg::HostTransferAdmin { target_driver_id } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if r.host_id != driver_id {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "только админ комнаты может передать права".into(),
                                });
                                continue;
                            }
                            if r.drivers.contains_key(&target_driver_id) {
                                r.host_id = target_driver_id;
                                let snapshot = r.room_state_msg();
                                r.broadcast(&snapshot);
                            }
                        }
                    }

                    ClientMsg::HostKickDriver { target_driver_id } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if r.host_id != driver_id {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "только админ комнаты может кикать участников".into(),
                                });
                                continue;
                            }
                            if target_driver_id == driver_id {
                                continue;
                            }
                            r.drivers.remove(&target_driver_id);
                            if let Some(tx) = r.direct_senders.remove(&target_driver_id) {
                                send_direct(&tx, &ServerMsg::Kicked {
                                    reason: "Вас исключил админ комнаты".into(),
                                });
                            }
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            r.broadcast_standings();
                        }
                    }

                    ClientMsg::HostSetTrack { track } => {
                        if let Some(room) = &current_room {
                            if let Err(err) = track.validate() {
                                send_direct(&direct_tx, &ServerMsg::Error { message: err });
                                continue;
                            }
                            let mut r = room.write().await;
                            if r.host_id != driver_id {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "only room host can set track".into(),
                                });
                                continue;
                            }
                            r.track = Some(track.clone());
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            drop(r);

                            // Save track asynchronously off the hot path
                            let db = state.db.clone();
                            tokio::spawn(async move {
                                let _ = db.save_track(track).await;
                            });
                        }
                    }

                    ClientMsg::HostStartCountdown { delay_ms } => {
                        if let Some(room) = &current_room {
                            let delay = delay_ms.clamp(1_000, 15_000);
                            let mut r = room.write().await;
                            if !r.is_effective_judge(&driver_id) {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "Только судья комнаты может запускать светофор".into(),
                                });
                                continue;
                            }
                            r.phase = RoomPhase::Countdown;
                            r.race_epoch += 1;
                            r.dnf_timer_started = false;
                            let my_epoch = r.race_epoch;
                            for d in r.drivers.values_mut() {
                                d.reset_for_race();
                            }
                            let step = delay / 5;
                            let seq = [0, step, step * 2, step * 3, step * 4];
                            r.broadcast(&ServerMsg::CountdownStart {
                                start_in_ms: delay,
                                lights_sequence_ms: seq,
                            });
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            r.broadcast_standings();
                            drop(r);

                            // Transition phase to Racing after countdown finishes (only if not reset!)
                            let room_clone = room.clone();
                            tokio::spawn(async move {
                                tokio::time::sleep(Duration::from_millis(delay as u64)).await;
                                let mut r = room_clone.write().await;
                                if r.phase == RoomPhase::Countdown && r.race_epoch == my_epoch {
                                    r.phase = RoomPhase::Racing;
                                    let snapshot = r.room_state_msg();
                                    r.broadcast(&snapshot);
                                }
                            });
                        }
                    }

                    ClientMsg::JudgeStartRolling => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if !r.is_effective_judge(&driver_id) {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "Только судья комнаты может открыть старт с хода".into(),
                                });
                                continue;
                            }
                            r.phase = RoomPhase::Racing;
                            r.race_epoch += 1;
                            r.dnf_timer_started = false;
                            for d in r.drivers.values_mut() {
                                d.reset_for_race();
                            }
                            r.broadcast(&ServerMsg::RollingStartOpen);
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            r.broadcast_standings();
                        }
                    }

                    ClientMsg::JudgeFinishRace => {
                        if let Some(room) = &current_room {
                            let payload = {
                                let mut r = room.write().await;
                                if !r.is_effective_judge(&driver_id) {
                                    send_direct(&direct_tx, &ServerMsg::Error {
                                        message: "Только судья комнаты может завершить заезд".into(),
                                    });
                                    continue;
                                }
                                finalize_room_race_locked(&mut r, true)
                            };
                            spawn_persist_final(&state, payload);
                        }
                    }

                    ClientMsg::JudgeSetDriverStatus { target_driver_id, status } => {
                        if let Some(room) = &current_room {
                            let payload = {
                                let mut r = room.write().await;
                                if !r.is_effective_judge(&driver_id) {
                                    send_direct(&direct_tx, &ServerMsg::Error {
                                        message: "Только судья комнаты может менять статус гонщика".into(),
                                    });
                                    continue;
                                }
                                let mut direct_notice: Option<(String, String)> = None;
                                if let Some(d) = r.drivers.get_mut(&target_driver_id) {
                                    d.status = status;
                                    if matches!(status, DriverStatus::Dsq) {
                                        d.valid = false;
                                        let reason = "DSQ (решение судьи)".to_string();
                                        if !d.invalid_reasons.contains(&reason) {
                                            d.invalid_reasons.push(reason);
                                        }
                                        direct_notice = Some((
                                            "ВЫ ДИСКВАЛИФИЦИРОВАНЫ (DSQ) решением судьи!".into(),
                                            "red_flag".into(),
                                        ));
                                    } else if matches!(status, DriverStatus::Dnf) {
                                        let reason = "DNF (решение судьи)".to_string();
                                        if !d.invalid_reasons.contains(&reason) {
                                            d.invalid_reasons.push(reason);
                                        }
                                        direct_notice = Some((
                                            "Ваш заезд завершён: DNF (решение судьи)".into(),
                                            "warn".into(),
                                        ));
                                    }
                                }
                                if let (Some((text, kind)), Some(tx)) =
                                    (direct_notice, r.direct_senders.get(&target_driver_id))
                                {
                                    send_direct(tx, &ServerMsg::Announcement { text, kind });
                                }
                                let snapshot = r.room_state_msg();
                                r.broadcast(&snapshot);
                                r.broadcast_standings();
                                if matches!(r.phase, RoomPhase::Racing) && r.all_finished() {
                                    finalize_room_race_locked(&mut r, false)
                                } else {
                                    None
                                }
                            };
                            spawn_persist_final(&state, payload);
                        }
                    }

                    ClientMsg::JudgeAddPenalty { target_driver_id, penalty_ms } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if !r.is_effective_judge(&driver_id) {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "Только судья комнаты может назначать штрафы".into(),
                                });
                                continue;
                            }
                            let mut direct_notice: Option<(String, String)> = None;
                            if let Some(d) = r.drivers.get_mut(&target_driver_id) {
                                if penalty_ms == 0 {
                                    d.penalty_ms = 0;
                                    direct_notice = Some((
                                        "Судья снял ваш штраф".into(),
                                        "info".into(),
                                    ));
                                } else {
                                    d.penalty_ms = d.penalty_ms.saturating_add(penalty_ms);
                                    let added_s = (penalty_ms as f64) / 1000.0;
                                    let total_s = (d.penalty_ms as f64) / 1000.0;
                                    direct_notice = Some((
                                        format!("ШТРАФ +{:.1}с от судьи (всего: +{:.1}с)", added_s, total_s),
                                        "warn".into(),
                                    ));
                                }
                            }
                            if let (Some((text, kind)), Some(tx)) =
                                (direct_notice, r.direct_senders.get(&target_driver_id))
                            {
                                send_direct(tx, &ServerMsg::Announcement { text, kind });
                            }
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            r.broadcast_standings();
                        }
                    }

                    ClientMsg::JudgeSetSelectedDrivers { driver_ids } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if !r.is_effective_judge(&driver_id) {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "Только судья комнаты может выбирать участников заезда".into(),
                                });
                                continue;
                            }
                            for d in r.drivers.values_mut() {
                                if d.role.is_non_racer() {
                                    d.selected_for_race = false;
                                } else {
                                    d.selected_for_race = driver_ids.is_empty()
                                        || driver_ids.iter().any(|id| id == &d.driver_id);
                                }
                            }
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            r.broadcast_standings();
                        }
                    }

                    ClientMsg::JudgeSetRoomRaceConfig { false_start_policy, dnf_timeout_sec } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if !r.is_effective_judge(&driver_id) {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "Только судья комнаты может менять регламент старта".into(),
                                });
                                continue;
                            }
                            r.false_start_policy = false_start_policy;
                            r.dnf_timeout_sec = dnf_timeout_sec.min(600);
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                        }
                    }

                    ClientMsg::JudgeAnnounce { text, kind } => {
                        if let Some(room) = &current_room {
                            let r = room.read().await;
                            if !r.is_effective_judge(&driver_id) {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "Только судья комнаты может отправлять объявления".into(),
                                });
                                continue;
                            }
                            let clean = text.trim();
                            if !clean.is_empty() {
                                r.broadcast(&ServerMsg::Announcement {
                                    text: clean.chars().take(160).collect(),
                                    kind,
                                });
                            }
                        }
                    }

                    ClientMsg::HostResetRace => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if !r.is_effective_judge(&driver_id) {
                                send_direct(&direct_tx, &ServerMsg::Error {
                                    message: "Только судья комнаты может сбросить заезд".into(),
                                });
                                continue;
                            }
                            r.phase = RoomPhase::Lobby;
                            r.race_epoch += 1;
                            r.dnf_timer_started = false;
                            for d in r.drivers.values_mut() {
                                d.reset_for_race();
                                d.ready = false;
                                d.status = DriverStatus::Lobby;
                            }
                            r.broadcast(&ServerMsg::RaceReset);
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            r.broadcast_standings();
                        }
                    }

                    ClientMsg::Progress {
                        lap,
                        gate_idx,
                        dist_to_next_m,
                        speed_kph,
                        pos_x,
                        pos_z,
                        heading_rad,
                        gear,
                        elapsed_ms,
                        in_start_zone,
                    } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            let race_active = matches!(r.phase, RoomPhase::Countdown | RoomPhase::Racing);
                            if let Some(d) = r.drivers.get_mut(&driver_id) {
                                d.pos_x = pos_x;
                                d.pos_z = pos_z;
                                d.heading_rad = heading_rad;
                                d.speed_kph = speed_kph;
                                d.gear = gear;
                                d.in_start_zone = in_start_zone;
                                if race_active && d.selected_for_race && !d.role.is_non_racer() {
                                    d.elapsed_ms = elapsed_ms;
                                    if d.status == DriverStatus::Running || d.status == DriverStatus::Ready {
                                        d.status = DriverStatus::Running;
                                        d.lap = lap;
                                        d.gate_idx = gate_idx;
                                        d.dist_to_next_m = dist_to_next_m;
                                        // Record fallback live trail at 4 Hz in case client doesn't send high-res trail
                                        if d.trail.len() < 600 && (pos_x != 0.0 || pos_z != 0.0) {
                                            let push_pt = match d.trail.last() {
                                                None => true,
                                                Some(last) => {
                                                    let dx = pos_x - last.x;
                                                    let dz = pos_z - last.z;
                                                    dx * dx + dz * dz >= 9.0 || (gear > 0 && gear != last.gear)
                                                }
                                            };
                                            if push_pt {
                                                d.trail.push(draggy_core::TrailPoint {
                                                    x: pos_x,
                                                    z: pos_z,
                                                    speed_kph: speed_kph.max(0.0),
                                                    gear,
                                                    rpm_pct: 0,
                                                    throttle_pct: 0,
                                                    brake_pct: 0,
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                            // Throttled ~4 Hz broadcast of live standings + room state so Judge panel & HUD see live speeds/staging
                            let now_ms = now_unix_ms();
                            if now_ms.saturating_sub(r.last_live_broadcast_ms) >= 250 {
                                r.last_live_broadcast_ms = now_ms;
                                r.broadcast_standings();
                                let snapshot = r.room_state_msg();
                                r.broadcast(&snapshot);
                            }
                        }
                    }

                    ClientMsg::GateCrossed { lap, gate_idx, race_time_ms, split_ms, speed_kph, gear } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if !matches!(r.phase, RoomPhase::Countdown | RoomPhase::Racing) {
                                continue;
                            }
                            let gate_name = r
                                .track
                                .as_ref()
                                .and_then(|t| t.gates.get(gate_idx as usize))
                                .map(|g| g.name.clone())
                                .unwrap_or_else(|| format!("Gate {}", gate_idx));
                            let mut driver_name = String::new();
                            if let Some(d) = r.drivers.get_mut(&driver_id) {
                                if d.role.is_non_racer() || !d.selected_for_race {
                                    continue;
                                }
                                driver_name = d.name.clone();
                                d.status = DriverStatus::Running;
                                d.lap = lap;
                                d.gate_idx = gate_idx;
                                d.speed_kph = speed_kph;
                                d.gear = gear;
                                d.elapsed_ms = race_time_ms;
                                d.gate_times.insert((lap, gate_idx), race_time_ms);
                                d.last_crossed_key = Some((lap, gate_idx));
                                if gate_idx == 0 && split_ms > 0 {
                                    d.last_lap_ms = Some(split_ms);
                                    if d.valid && d.best_lap_ms.map(|b| split_ms < b).unwrap_or(true) {
                                        d.best_lap_ms = Some(split_ms);
                                    }
                                }
                            }
                            if !driver_name.is_empty() {
                                r.broadcast(&ServerMsg::GateSplit {
                                    record: draggy_core::GateSplitRecord {
                                        driver_id: driver_id.clone(),
                                        driver_name,
                                        lap,
                                        gate_idx,
                                        gate_name,
                                        race_time_ms,
                                        split_ms,
                                        speed_kph,
                                        gear,
                                    },
                                });
                            }
                            r.broadcast_standings();
                        }
                    }

                    ClientMsg::RaceFinished {
                        total_ms,
                        best_lap_ms,
                        drag_metrics,
                        valid,
                        mut trail,
                        best_sectors_ms,
                    } => {
                        if let Some(room) = &current_room {
                            let mut finalize_payload = None;
                            let mut spawn_dnf_timer: Option<(u64, u16)> = None;
                            {
                                let mut r = room.write().await;
                                if !matches!(r.phase, RoomPhase::Countdown | RoomPhase::Racing) {
                                    continue;
                                }
                                if let Some(d) = r.drivers.get_mut(&driver_id) {
                                    if d.role.is_non_racer() || !d.selected_for_race {
                                        continue;
                                    }
                                    d.status = DriverStatus::Finished;
                                    d.total_ms = Some(total_ms);
                                    d.elapsed_ms = total_ms;
                                    if best_lap_ms.is_some() {
                                        d.best_lap_ms = best_lap_ms;
                                    }
                                    if !best_sectors_ms.is_empty() {
                                        d.best_sectors_ms = best_sectors_ms;
                                    }
                                    d.drag_metrics = drag_metrics;
                                    d.valid = d.valid && valid;
                                    if !trail.is_empty() {
                                        trail.truncate(600);
                                        d.trail = trail;
                                    }
                                }
                                r.broadcast_standings();

                                if r.all_finished() {
                                    finalize_payload = finalize_room_race_locked(&mut r, false);
                                } else if r.dnf_timeout_sec > 0 && !r.dnf_timer_started {
                                    r.dnf_timer_started = true;
                                    spawn_dnf_timer = Some((r.race_epoch, r.dnf_timeout_sec));
                                    r.broadcast(&ServerMsg::Announcement {
                                        text: format!(
                                            "Лидер финишировал! Осталось {} сек до авто-DNF",
                                            r.dnf_timeout_sec
                                        ),
                                        kind: "info".into(),
                                    });
                                }
                            }

                            spawn_persist_final(&state, finalize_payload);

                            if let Some((epoch, secs)) = spawn_dnf_timer {
                                let room_clone = room.clone();
                                let state_clone = state.clone();
                                tokio::spawn(async move {
                                    tokio::time::sleep(Duration::from_secs(secs as u64)).await;
                                    let payload = {
                                        let mut r = room_clone.write().await;
                                        if r.race_epoch == epoch && r.phase == RoomPhase::Racing {
                                            finalize_room_race_locked(&mut r, true)
                                        } else {
                                            None
                                        }
                                    };
                                    spawn_persist_final(&state_clone, payload);
                                });
                            }
                        }
                    }

                    ClientMsg::Violation { kind, lap, details } => {
                        if let Some(room) = &current_room {
                            let mut r = room.write().await;
                            if !matches!(r.phase, RoomPhase::Countdown | RoomPhase::Racing) {
                                continue;
                            }
                            let policy = r.false_start_policy;
                            let mut trigger_auto_restart = false;
                            let mut offender_name = String::new();
                            if let Some(d) = r.drivers.get_mut(&driver_id) {
                                if d.role.is_non_racer() || !d.selected_for_race {
                                    continue;
                                }
                                offender_name = d.name.clone();
                                if matches!(kind, ViolationKind::FalseStart) {
                                    d.false_start = true;
                                    let reason = format!("FalseStart: {}", details);
                                    if !d.invalid_reasons.contains(&reason) {
                                        d.invalid_reasons.push(reason);
                                    }
                                    match policy {
                                        FalseStartPolicy::WarnOnly => {
                                            d.valid = false;
                                        }
                                        FalseStartPolicy::TimePenalty { seconds } => {
                                            d.penalty_ms = d.penalty_ms.saturating_add((seconds as u64) * 1000);
                                        }
                                        FalseStartPolicy::Dsq => {
                                            d.valid = false;
                                            d.status = DriverStatus::Dsq;
                                        }
                                        FalseStartPolicy::AutoRestart => {
                                            d.valid = false;
                                            trigger_auto_restart = true;
                                        }
                                    }
                                } else {
                                    d.valid = false;
                                    let reason = format!("{:?} (круг {}): {}", kind, lap, details);
                                    if !d.invalid_reasons.contains(&reason) {
                                        d.invalid_reasons.push(reason);
                                    }
                                    if matches!(kind, ViolationKind::TeleportOrF7 | ViolationKind::TruckSwapped) {
                                        d.status = DriverStatus::Dsq;
                                    }
                                }
                            }
                            if trigger_auto_restart {
                                r.phase = RoomPhase::Lobby;
                                r.race_epoch += 1;
                                r.dnf_timer_started = false;
                                for d in r.drivers.values_mut() {
                                    d.reset_for_race();
                                    d.ready = false;
                                    d.status = DriverStatus::Lobby;
                                }
                                r.broadcast(&ServerMsg::Announcement {
                                    text: format!("КРАСНЫЙ ФЛАГ: Фальстарт ({}) — рестарт!", offender_name),
                                    kind: "red_flag".into(),
                                });
                                r.broadcast(&ServerMsg::RaceReset);
                            }
                            let snapshot = r.room_state_msg();
                            r.broadcast(&snapshot);
                            r.broadcast_standings();
                        }
                    }
                }
            }
        }
    }

    if let Some(room) = current_room {
        leave_room(&room, &driver_id, true).await;
    }
}

async fn leave_room(room: &Arc<RwLock<RoomState>>, driver_id: &str, allow_grace: bool) {
    let mut r = room.write().await;
    r.direct_senders.remove(driver_id);

    // If race is active or driver may reconnect shortly, keep their DriverLiveState for 60s
    let has_other_connected = !r.direct_senders.is_empty();
    if allow_grace && has_other_connected && r.drivers.contains_key(driver_id) {
        let ts = now_unix_ms();
        r.disconnected_at_ms.insert(driver_id.to_string(), ts);
        let room_clone = room.clone();
        let did = driver_id.to_string();
        drop(r);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let mut r = room_clone.write().await;
            if r.disconnected_at_ms.get(&did) == Some(&ts) {
                r.disconnected_at_ms.remove(&did);
                r.drivers.remove(&did);
                if r.host_id == did {
                    if let Some(next_host) = r.direct_senders.keys().next().cloned() {
                        r.host_id = next_host;
                    }
                }
                let snapshot = r.room_state_msg();
                r.broadcast(&snapshot);
                r.broadcast_standings();
            }
        });
        return;
    }

    r.disconnected_at_ms.remove(driver_id);
    r.drivers.remove(driver_id);
    if r.host_id == driver_id {
        if let Some(next_host) = r.direct_senders.keys().next().cloned() {
            r.host_id = next_host;
        }
    }
    let snapshot = r.room_state_msg();
    r.broadcast(&snapshot);
    r.broadcast_standings();
}

fn send_direct(tx: &tokio::sync::mpsc::UnboundedSender<String>, msg: &ServerMsg) {
    if let Ok(json) = serde_json::to_string(msg) {
        let _ = tx.send(json);
    }
}

type FinalizePayload = (String, String, String, Vec<draggy_core::FinalEntry>);

fn finalize_room_race_locked(r: &mut RoomState, mark_unfinished_dnf: bool) -> Option<FinalizePayload> {
    if mark_unfinished_dnf {
        for d in r.drivers.values_mut() {
            if !d.role.is_non_racer()
                && d.selected_for_race
                && matches!(d.status, DriverStatus::Running | DriverStatus::Ready | DriverStatus::Lobby)
            {
                d.status = DriverStatus::Dnf;
            }
        }
    }
    r.phase = RoomPhase::Finished;
    r.dnf_timer_started = false;
    let results = r.final_results();
    r.broadcast(&ServerMsg::FinalResults {
        results: results.clone(),
    });
    let snapshot = r.room_state_msg();
    r.broadcast(&snapshot);
    r.broadcast_standings();

    let has_any_time = results
        .iter()
        .any(|e| e.total_ms.is_some() || e.best_lap_ms.is_some() || e.drag_metrics.is_some());
    if results.is_empty() || !has_any_time {
        return None;
    }
    let (track_id, track_name) = r
        .track
        .as_ref()
        .map(|t| (t.id.clone(), t.name.clone()))
        .unwrap_or_else(|| ("unknown".into(), "Unnamed Track".into()));
    Some((r.room_code.clone(), track_id, track_name, results))
}

fn spawn_persist_final(state: &AppState, payload: Option<FinalizePayload>) {
    let Some((room_code, track_id, track_name, results)) = payload else {
        return;
    };
    let db = state.db.clone();
    let webhook = state.discord_webhook.clone();
    tokio::spawn(async move {
        let _ = db
            .save_race_results(
                room_code.clone(),
                track_id,
                track_name.clone(),
                results.clone(),
            )
            .await;
        if let Some(url) = webhook {
            let _ = post_results_to_discord(&url, &track_name, &room_code, &results).await;
        }
    });
}
