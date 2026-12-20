//! Zero-config P2P multiplayer tunnel built on `iroh` (QUIC + UDP Hole Punching + automatic Relay fallback).
//!
//! Works without Radmin VPN, Hamachi, port forwarding, or an external VPS:
//! - Host runs the embedded `draggy-server` locally and exposes it over an `iroh::Endpoint`.
//! - Host shares a single `DRAGGY-P2P:...` invite code containing their `EndpointAddr` + `room_code`.
//! - Guests paste the invite code, dial the host via `iroh`, and bridge a local loopback TCP port
//!   to the QUIC stream — reusing 100% of DRAGGY's existing WebSocket room protocol!

use std::net::SocketAddr;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use iroh::endpoint::presets;
use iroh::{Endpoint, EndpointAddr};
use serde::{Deserialize, Serialize};
use tokio::net::{TcpListener, TcpStream};

pub const DRAGGY_P2P_ALPN: &[u8] = b"draggy/ws/1";
pub const P2P_PREFIX: &str = "DRAGGY-P2P:";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct P2pInvite {
    addr: EndpointAddr,
    room_code: String,
}

pub struct P2pHostHandle {
    pub invite_code: String,
    endpoint: Endpoint,
    task: tokio::task::JoinHandle<()>,
}

impl P2pHostHandle {
    pub fn shutdown(self) {
        self.task.abort();
        let ep = self.endpoint;
        tokio::spawn(async move {
            ep.close().await;
        });
    }
}

pub struct P2pGuestHandle {
    pub local_ws_url: String,
    pub room_code: String,
    endpoint: Endpoint,
    task: tokio::task::JoinHandle<()>,
}

impl P2pGuestHandle {
    pub fn shutdown(self) {
        self.task.abort();
        let ep = self.endpoint;
        tokio::spawn(async move {
            ep.close().await;
        });
    }
}

fn encode_invite(invite: &P2pInvite) -> Result<String, String> {
    let json = serde_json::to_vec(invite).map_err(|e| format!("Ошибка кодирования приглашения: {}", e))?;
    Ok(format!("{}{}", P2P_PREFIX, URL_SAFE_NO_PAD.encode(json)))
}

fn decode_invite(raw: &str) -> Result<P2pInvite, String> {
    let trimmed = raw.trim();
    let payload = trimmed
        .strip_prefix(P2P_PREFIX)
        .ok_or_else(|| "Неверный код P2P-приглашения (должен начинаться с DRAGGY-P2P:)".to_string())?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload.trim())
        .map_err(|e| format!("Повреждённый код P2P-приглашения: {}", e))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| format!("Не удалось разобрать код P2P-приглашения: {}", e))
}

/// Start an `iroh` P2P host endpoint that forwards incoming QUIC bi-streams to the local `draggy-server`.
pub async fn start_p2p_host(
    local_server_addr: SocketAddr,
    room_code: String,
) -> Result<P2pHostHandle, String> {
    let endpoint = Endpoint::builder(presets::N0)
        .alpns(vec![DRAGGY_P2P_ALPN.to_vec()])
        .bind()
        .await
        .map_err(|e| format!("Не удалось запустить P2P-узел iroh: {}", e))?;

    // Wait up to 8s for relay / NAT discovery so the invite code includes the relay URL
    let _ = tokio::time::timeout(Duration::from_secs(8), endpoint.online()).await;

    let addr = endpoint.addr();
    let invite_code = encode_invite(&P2pInvite {
        addr,
        room_code: room_code.clone(),
    })?;

    let ep_accept = endpoint.clone();
    let task = tokio::spawn(async move {
        while let Some(incoming) = ep_accept.accept().await {
            tokio::spawn(async move {
                let Ok(conn) = incoming.await else {
                    return;
                };
                loop {
                    let Ok((mut send, mut recv)) = conn.accept_bi().await else {
                        break;
                    };
                    tokio::spawn(async move {
                        let Ok(tcp) = TcpStream::connect(local_server_addr).await else {
                            let _ = send.finish();
                            return;
                        };
                        let _ = tcp.set_nodelay(true);
                        let (mut tcp_r, mut tcp_w) = tcp.into_split();
                        let c2s = async {
                            let res = tokio::io::copy(&mut recv, &mut tcp_w).await;
                            let _ = tokio::io::AsyncWriteExt::shutdown(&mut tcp_w).await;
                            res
                        };
                        let s2c = async {
                            let res = tokio::io::copy(&mut tcp_r, &mut send).await;
                            let _ = send.finish();
                            res
                        };
                        let _ = tokio::join!(c2s, s2c);
                    });
                }
            });
        }
    });

    Ok(P2pHostHandle {
        invite_code,
        endpoint,
        task,
    })
}

/// Dial a P2P host by `DRAGGY-P2P:...` invite code and expose a local loopback WebSocket URL.
pub async fn start_p2p_guest_tunnel(invite_code: &str) -> Result<P2pGuestHandle, String> {
    let invite = decode_invite(invite_code)?;

    let endpoint = Endpoint::bind(presets::N0)
        .await
        .map_err(|e| format!("Не удалось запустить P2P-клиент iroh: {}", e))?;

    let conn = tokio::time::timeout(
        Duration::from_secs(15),
        endpoint.connect(invite.addr, DRAGGY_P2P_ALPN),
    )
    .await
    .map_err(|_| "Таймаут подключения к P2P-хосту (15с) — проверьте, что хост онлайн".to_string())?
    .map_err(|e| format!("Не удалось подключиться к P2P-хосту: {}", e))?;

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Не удалось открыть локальный порт для P2P-туннеля: {}", e))?;
    let local_port = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .port();
    let local_ws_url = format!("ws://127.0.0.1:{}/ws", local_port);

    let task = tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let conn_clone = conn.clone();
            tokio::spawn(async move {
                let _ = tcp.set_nodelay(true);
                let Ok((mut send, mut recv)) = conn_clone.open_bi().await else {
                    return;
                };
                let (mut tcp_r, mut tcp_w) = tcp.into_split();
                let l2r = async {
                    let res = tokio::io::copy(&mut tcp_r, &mut send).await;
                    let _ = send.finish();
                    res
                };
                let r2l = async {
                    let res = tokio::io::copy(&mut recv, &mut tcp_w).await;
                    let _ = tokio::io::AsyncWriteExt::shutdown(&mut tcp_w).await;
                    res
                };
                let _ = tokio::join!(l2r, r2l);
            });
        }
    });

    Ok(P2pGuestHandle {
        local_ws_url,
        room_code: invite.room_code,
        endpoint,
        task,
    })
}
