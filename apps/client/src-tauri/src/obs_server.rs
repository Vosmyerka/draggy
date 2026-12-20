//! Lightweight local HTTP server for OBS Browser Source (`http://127.0.0.1:7789/obs`).
//!
//! Serves:
//! - `GET /obs`     -> Transparent, auto-updating HTML/CSS/JS broadcast overlay (Speed, Timer, Ghost Delta, Lights, Standings)
//! - `GET /api/hud` -> Live `HudSnapshot` JSON (with CORS headers)

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::state::ClientRuntime;

pub const OBS_PORT: u16 = 7789;

const OBS_HTML: &str = r#"<!doctype html>
<html lang="ru">
<head>
<meta charset="utf-8" />
<title>DRAGGY OBS Overlay</title>
<style>
  * { box-sizing: border-box; margin: 0; padding: 0; }
  html, body {
    width: 100vw; height: 100vh; overflow: hidden;
    background: transparent;
    font-family: 'Segoe UI', system-ui, -apple-system, sans-serif;
    color: #f4f4f5;
  }
  .pod {
    position: fixed; right: 28px; bottom: 28px;
    width: 290px; padding: 14px 16px; border-radius: 16px;
    background: rgba(9, 9, 11, 0.84);
    border: 1px solid rgba(255, 255, 255, 0.12);
    backdrop-filter: blur(8px);
    box-shadow: 0 12px 32px rgba(0,0,0,0.45);
  }
  .row { display: flex; align-items: baseline; justify-content: space-between; }
  .spd { font-size: 46px; font-weight: 900; color: #fbbf24; font-variant-numeric: tabular-nums; line-height: 1; }
  .unit { font-size: 11px; color: #a1a1aa; text-transform: uppercase; letter-spacing: 0.08em; }
  .timer { font-size: 26px; font-weight: 900; color: #34d399; font-variant-numeric: tabular-nums; text-align: right; }
  .state { font-size: 10px; color: #a1a1aa; text-transform: uppercase; text-align: right; margin-top: 2px; }
  .delta {
    margin-top: 8px; padding: 4px 10px; border-radius: 8px;
    font-size: 14px; font-weight: 800; text-align: center; font-variant-numeric: tabular-nums;
    display: none;
  }
  .delta.fast { display: block; background: rgba(16, 185, 129, 0.22); color: #34d399; border: 1px solid rgba(16,185,129,0.4); }
  .delta.slow { display: block; background: rgba(239, 68, 68, 0.22); color: #f87171; border: 1px solid rgba(239,68,68,0.4); }
  .rpm-bar { margin-top: 10px; height: 5px; border-radius: 4px; background: #27272a; overflow: hidden; }
  .rpm-fill { height: 100%; background: linear-gradient(90deg, #10b981, #f59e0b, #ef4444); width: 0%; transition: width 60ms linear; }
  .metrics { margin-top: 8px; display: flex; flex-wrap: wrap; gap: 6px; font-size: 11px; color: #d4d4d8; font-variant-numeric: tabular-nums; }
  .pill { background: rgba(39,39,42,0.85); padding: 2px 7px; border-radius: 6px; }
  .standings {
    position: fixed; left: 28px; top: 28px; width: 290px;
    padding: 12px 14px; border-radius: 14px;
    background: rgba(9, 9, 11, 0.84);
    border: 1px solid rgba(255,255,255,0.12);
    display: none;
  }
  .standings h3 { font-size: 11px; text-transform: uppercase; letter-spacing: 0.08em; color: #fbbf24; margin-bottom: 8px; }
  .st-row { display: flex; justify-content: space-between; font-size: 12px; padding: 3px 0; border-bottom: 1px solid rgba(255,255,255,0.06); }
  .st-row:last-child { border-bottom: none; }
  .lights {
    position: fixed; top: 28px; left: 50%; transform: translateX(-50%);
    display: none; gap: 10px; padding: 10px 18px; border-radius: 14px;
    background: rgba(9, 9, 11, 0.9); border: 1px solid rgba(255,255,255,0.15);
  }
  .lamp { width: 26px; height: 26px; border-radius: 50%; background: #27272a; }
  .lamp.red { background: #ef4444; box-shadow: 0 0 18px #ef4444; }
  .lamp.green { background: #10b981; box-shadow: 0 0 18px #10b981; }
</style>
</head>
<body>
  <div id="lights" class="lights">
    <div class="lamp"></div><div class="lamp"></div><div class="lamp"></div><div class="lamp"></div><div class="lamp"></div>
  </div>
  <div id="standings" class="standings">
    <h3 id="trackTitle">DRAGGY LIVE</h3>
    <div id="stBody"></div>
  </div>
  <div class="pod">
    <div class="row">
      <div>
        <div id="spd" class="spd">0</div>
        <div id="unit" class="unit">KM/H · G0</div>
      </div>
      <div>
        <div id="timer" class="timer">0.000</div>
        <div id="state" class="state">IDLE</div>
      </div>
    </div>
    <div id="delta" class="delta"></div>
    <div class="rpm-bar"><div id="rpmFill" class="rpm-fill"></div></div>
    <div id="metrics" class="metrics"></div>
  </div>
<script>
function fmtMs(ms) {
  if (ms == null) return '--.--';
  const totalSec = ms / 1000;
  if (totalSec < 60) return totalSec.toFixed(3);
  const m = Math.floor(totalSec / 60);
  const s = (totalSec - m * 60).toFixed(3).padStart(6, '0');
  return `${m}:${s}`;
}
async function poll() {
  try {
    const r = await fetch('/api/hud', { cache: 'no-store' });
    const h = await r.json();
    const useMph = h.speed_unit === 'mph' || (h.speed_unit === 'auto' && h.game === 'ATS');
    const spdVal = useMph ? h.speed_kph * 0.621371 : h.speed_kph;
    const unit = useMph ? 'MPH' : 'KM/H';
    document.getElementById('spd').textContent = Math.round(spdVal);
    document.getElementById('unit').textContent = `${unit} · G${h.gear}${h.detected_vehicle ? ' · ' + h.detected_vehicle : ''}`;
    document.getElementById('timer').textContent = fmtMs(h.elapsed_ms);
    document.getElementById('state').textContent = h.race_state || 'IDLE';
    const pct = Math.min(100, Math.max(0, (h.rpm / Math.max(1000, h.rpm_max)) * 100));
    document.getElementById('rpmFill').style.width = pct.toFixed(1) + '%';

    const dEl = document.getElementById('delta');
    if (h.ghost_delta_ms != null) {
      const sign = h.ghost_delta_ms <= 0 ? '-' : '+';
      dEl.textContent = `GHOST ${sign}${(Math.abs(h.ghost_delta_ms) / 1000).toFixed(3)}s`;
      dEl.className = 'delta ' + (h.ghost_delta_ms <= 0 ? 'fast' : 'slow');
    } else {
      dEl.className = 'delta';
    }

    const mEl = document.getElementById('metrics');
    const dm = h.drag_metrics;
    const pills = [];
    if (dm) {
      if (dm.zero_to_60_mph_ms != null) pills.push(`0-60: ${(dm.zero_to_60_mph_ms/1000).toFixed(2)}s`);
      if (dm.zero_to_100_kph_ms != null) pills.push(`0-100: ${(dm.zero_to_100_kph_ms/1000).toFixed(2)}s`);
      if (dm.quarter_mile_ms != null) pills.push(`1/4mi: ${(dm.quarter_mile_ms/1000).toFixed(2)}s`);
      if (dm.roll_40_80_mph_ms != null) pills.push(`40-80: ${(dm.roll_40_80_mph_ms/1000).toFixed(2)}s`);
      if (dm.roll_60_100_kph_ms != null) pills.push(`60-100: ${(dm.roll_60_100_kph_ms/1000).toFixed(2)}s`);
    }
    mEl.innerHTML = pills.map(p => `<span class="pill">${p}</span>`).join('');

    const lEl = document.getElementById('lights');
    if (h.lights_active > 0) {
      lEl.style.display = 'flex';
      const lamps = lEl.querySelectorAll('.lamp');
      lamps.forEach((lamp, idx) => {
        if (h.lights_active === 6) lamp.className = 'lamp green';
        else if (idx < h.lights_active) lamp.className = 'lamp red';
        else lamp.className = 'lamp';
      });
    } else {
      lEl.style.display = 'none';
    }

    const sEl = document.getElementById('standings');
    if (h.standings && h.standings.length > 0) {
      sEl.style.display = 'block';
      document.getElementById('trackTitle').textContent = (h.track_name || 'DRAGGY') + (h.room_code ? ` · ${h.room_code}` : '');
      document.getElementById('stBody').innerHTML = h.standings.slice(0, 8).map(r => {
        const gap = r.position === 1 ? 'LEADER' : (r.gap_to_leader_ms != null ? `+${(r.gap_to_leader_ms/1000).toFixed(2)}s` : `L${r.lap}`);
        return `<div class="st-row"><span><b>P${r.position}</b> ${r.name}</span><span style="color:#a1a1aa">${gap}</span></div>`;
      }).join('');
    } else {
      sEl.style.display = 'none';
    }
  } catch (_) {}
}
setInterval(poll, 70);
poll();
</script>
</body>
</html>"#;

/// Spawn a lightweight localhost HTTP server on port 7789 for OBS Browser Source.
pub fn spawn_obs_server(runtime: Arc<Mutex<ClientRuntime>>) {
    std::thread::Builder::new()
        .name("draggy-obs-http".into())
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(async move {
                let addr = format!("127.0.0.1:{}", OBS_PORT);
                let Ok(listener) = TcpListener::bind(&addr).await else {
                    if let Ok(mut guard) = runtime.lock() {
                        guard.log(
                            "WARN",
                            format!("OBS оверлей: порт {} занят, сервер не запущен", OBS_PORT),
                        );
                    }
                    return;
                };
                if let Ok(mut guard) = runtime.lock() {
                    guard.log(
                        "INFO",
                        format!("OBS Browser Source готов: http://127.0.0.1:{}/obs", OBS_PORT),
                    );
                }

                loop {
                    let Ok((mut socket, _)) = listener.accept().await else {
                        continue;
                    };
                    let rt_clone = runtime.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        let Ok(n) = socket.read(&mut buf).await else {
                            return;
                        };
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/");

                        let (status, content_type, body) = match path {
                            "/api/hud" => {
                                let json = {
                                    let guard = rt_clone.lock().unwrap();
                                    serde_json::to_string(&guard.hud)
                                        .unwrap_or_else(|_| "{}".into())
                                };
                                ("200 OK", "application/json; charset=utf-8", json)
                            }
                            "/" | "/obs" => (
                                "200 OK",
                                "text/html; charset=utf-8",
                                OBS_HTML.to_string(),
                            ),
                            _ => ("404 Not Found", "text/plain; charset=utf-8", "Not Found".into()),
                        };

                        let resp = format!(
                            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{}",
                            status,
                            content_type,
                            body.len(),
                            body
                        );
                        let _ = socket.write_all(resp.as_bytes()).await;
                    });
                }
            });
        })
        .ok();
}
