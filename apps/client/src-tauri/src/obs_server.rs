//! Lightweight local HTTP server for OBS Browser Source (`http://127.0.0.1:7789/obs`).
//!
//! Serves:
//! - `GET /obs`     -> Transparent, auto-updating modular HTML/CSS/JS broadcast overlay
//!                     driven in real time by `hud.obs_layout` (configurable in DRAGGY "HUD & OBS").
//! - `GET /api/hud` -> Live `HudSnapshot` JSON (includes `obs_layout`, with CORS headers)

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::state::ClientRuntime;

pub const OBS_PORT: u16 = 7789;

const OBS_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>DRAGGY OBS Stream Overlay</title>
<style>
  * { box-sizing: border-box; margin: 0; padding: 0; }
  html, body {
    width: 100vw; height: 100vh; overflow: hidden;
    background: transparent;
    font-family: 'Segoe UI', system-ui, -apple-system, sans-serif;
    color: #f4f4f5;
  }
  #stage {
    position: relative;
    width: 1920px;
    height: 1080px;
    transform-origin: top left;
  }
  .w-box {
    position: absolute;
    transform-origin: top left;
  }
  .card {
    background: rgba(9, 9, 11, 0.86);
    border: 1px solid rgba(255, 255, 255, 0.12);
    backdrop-filter: blur(8px);
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.45);
    border-radius: 16px;
  }
  /* Speedometer pod */
  .pod { width: 300px; padding: 14px 16px; }
  .row { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; }
  .spd { font-size: 46px; font-weight: 900; color: #fbbf24; font-variant-numeric: tabular-nums; line-height: 1; }
  .unit { font-size: 11px; color: #a1a1aa; text-transform: uppercase; letter-spacing: 0.08em; margin-top: 3px; }
  .timer { font-size: 26px; font-weight: 900; color: #34d399; font-variant-numeric: tabular-nums; text-align: right; }
  .state { font-size: 10px; color: #a1a1aa; text-transform: uppercase; text-align: right; margin-top: 2px; }
  .delta {
    margin-top: 8px; padding: 4px 10px; border-radius: 8px;
    font-size: 13px; font-weight: 800; text-align: center; font-variant-numeric: tabular-nums;
  }
  .delta.fast { background: rgba(16, 185, 129, 0.22); color: #34d399; border: 1px solid rgba(16, 185, 129, 0.4); }
  .delta.slow { background: rgba(239, 68, 68, 0.22); color: #f87171; border: 1px solid rgba(239, 68, 68, 0.4); }
  .rpm-bar { margin-top: 10px; height: 6px; border-radius: 4px; background: #27272a; overflow: hidden; }
  .rpm-fill { height: 100%; background: linear-gradient(90deg, #10b981, #f59e0b, #ef4444); width: 0%; transition: width 60ms linear; }
  .metrics { margin-top: 8px; display: flex; flex-wrap: wrap; gap: 6px; font-size: 11px; color: #d4d4d8; font-variant-numeric: tabular-nums; }
  .pill { background: rgba(39, 39, 42, 0.85); padding: 2px 7px; border-radius: 6px; }

  /* Standings */
  .standings { width: 310px; padding: 12px 14px; }
  .hdr {
    display: flex; align-items: center; justify-content: space-between;
    font-size: 11px; font-weight: 800; text-transform: uppercase; letter-spacing: 0.08em;
    color: #fbbf24; margin-bottom: 8px; padding-bottom: 6px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }
  .st-row {
    display: flex; justify-content: space-between; align-items: center;
    font-size: 13px; padding: 4px 6px; border-radius: 7px;
    margin-bottom: 3px; background: rgba(24, 24, 27, 0.65);
    font-variant-numeric: tabular-nums;
  }
  .st-row:last-child { margin-bottom: 0; }
  .pos { display: inline-block; width: 22px; font-weight: 900; color: #a1a1aa; }
  .pos.p1 { color: #fbbf24; }

  /* Streamer Speed Leaderboard */
  .speed-board { width: 350px; padding: 12px 14px; }
  .sb-row {
    margin-bottom: 6px; padding: 6px 8px; border-radius: 9px;
    background: rgba(24, 24, 27, 0.72);
    border: 1px solid rgba(255, 255, 255, 0.06);
  }
  .sb-row:last-child { margin-bottom: 0; }
  .sb-top { display: flex; justify-content: space-between; align-items: baseline; gap: 8px; font-variant-numeric: tabular-nums; }
  .sb-name { font-size: 13px; font-weight: 700; color: #f4f4f5; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sb-spd { font-size: 16px; font-weight: 900; color: #38bdf8; white-space: nowrap; }
  .sb-spd small { font-size: 10px; font-weight: 700; color: #94a3b8; margin-left: 2px; }
  .sb-bar { margin-top: 4px; height: 4px; border-radius: 3px; background: #27272a; overflow: hidden; }
  .sb-bar-fill { height: 100%; border-radius: 3px; background: linear-gradient(90deg, #0ea5e9, #34d399, #fbbf24); transition: width 120ms linear; }
  .sb-empty { font-size: 12px; color: #71717a; text-align: center; padding: 10px 4px; }

  /* Start Lights (F1 & Drag Tree) */
  .lights { display: flex; align-items: center; gap: 10px; padding: 12px 18px; }
  .lamp { width: 28px; height: 28px; border-radius: 50%; background: #27272a; border: 2px solid #3f3f46; }
  .lamp.red { background: #ef4444; border-color: #fca5a5; box-shadow: 0 0 18px #ef4444; }
  .lamp.amber { background: #fbbf24; border-color: #fde68a; box-shadow: 0 0 16px #fbbf24; }
  .lamp.green { background: #10b981; border-color: #6ee7b7; box-shadow: 0 0 18px #10b981; }
  .tree { display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 12px 16px; }
  .tree-stage { font-size: 10px; font-weight: 800; letter-spacing: 0.14em; color: #fcd34d; }
  .tree-row { display: flex; gap: 14px; }
  .tree .lamp { width: 22px; height: 22px; }
  .foul { margin-top: 6px; text-align: center; background: #dc2626; color: #fff; font-weight: 900; font-size: 12px; padding: 3px 10px; border-radius: 8px; }
  .st-row { border-left: 3px solid #34d399; }
  .st-row.p1 { border-left-color: #fbbf24; }
  .st-row.p2 { border-left-color: #cbd5e1; }
  .st-row.p3 { border-left-color: #d97706; }
  .st-row.dsq { border-left-color: #ef4444; }
  .st-row.dnf { border-left-color: #f59e0b; }
  .st-badge { font-size: 10px; font-weight: 900; padding: 1px 6px; border-radius: 5px; color: #fff; margin-left: 4px; }
  .st-badge.red { background: #dc2626; }
  .st-badge.amber { background: #d97706; }
  /* Judge Announcement Banner */
  .announce-wrap {
    position: absolute; top: 82px; left: 50%; transform: translateX(-50%);
    min-width: 340px; max-width: 760px; padding: 12px 20px 16px;
    border-radius: 14px; font-size: 17px; font-weight: 900;
    display: flex; align-items: center; gap: 12px;
    box-shadow: 0 10px 30px rgba(0,0,0,0.55); overflow: hidden;
  }
  .announce-wrap.info { background: rgba(8,47,73,0.95); border: 2px solid #38bdf8; color: #f0f9ff; }
  .announce-wrap.warn { background: rgba(69,26,3,0.95); border: 2px solid #fbbf24; color: #fef3c7; }
  .announce-wrap.red_flag { background: rgba(69,10,10,0.95); border: 2px solid #f87171; color: #ffffff; }
  .announce-ico {
    width: 26px; height: 26px; border-radius: 50%; display: flex; align-items: center; justify-content: center;
    font-size: 15px; font-weight: 900; color: #09090b; flex-shrink: 0;
  }
  .announce-bar { position: absolute; left: 10px; right: 10px; bottom: 5px; height: 4px; border-radius: 2px; background: rgba(255,255,255,0.18); overflow: hidden; }
  .announce-bar-fill { height: 100%; transition: width 80ms linear; }

  /* Drag Metrics Card */
  .drag-card { width: 300px; padding: 12px 14px; }
  .dm-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; font-variant-numeric: tabular-nums; }
  .dm-cell { background: rgba(24, 24, 27, 0.8); padding: 6px 8px; border-radius: 8px; }
  .dm-lbl { font-size: 10px; color: #a1a1aa; text-transform: uppercase; }
  .dm-val { font-size: 15px; font-weight: 800; color: #f4f4f5; margin-top: 1px; }

  /* Broadcast Header */
  .race-hdr {
    display: flex; align-items: center; gap: 14px;
    padding: 10px 18px; white-space: nowrap;
  }
  .badge { padding: 3px 8px; border-radius: 6px; font-size: 11px; font-weight: 800; text-transform: uppercase; background: rgba(251, 191, 36, 0.2); color: #fbbf24; }
  .rh-title { font-size: 15px; font-weight: 900; color: #f4f4f5; }
  .rh-meta { font-size: 12px; color: #a1a1aa; font-variant-numeric: tabular-nums; }
</style>
</head>
<body>
  <div id="stage"></div>
<script>
function resolveLang(pref) {
  if (pref === 'ru' || pref === 'en') return pref;
  const nav = (navigator.language || 'en').toLowerCase();
  return nav.startsWith('ru') ? 'ru' : 'en';
}
function esc(s) {
  return String(s ?? '').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
}
function fmtMs(ms) {
  if (ms == null) return '--.--';
  const totalSec = ms / 1000;
  if (totalSec < 60) return totalSec.toFixed(3);
  const m = Math.floor(totalSec / 60);
  const s = (totalSec - m * 60).toFixed(3).padStart(6, '0');
  return `${m}:${s}`;
}
function resizeStage(cw, ch) {
  const stage = document.getElementById('stage');
  const scaleX = window.innerWidth / cw;
  const scaleY = window.innerHeight / ch;
  const sc = Math.min(scaleX, scaleY);
  stage.style.width = cw + 'px';
  stage.style.height = ch + 'px';
  stage.style.transform = `scale(${sc})`;
}
function renderWidget(w, h, lang) {
  const useMph = h.speed_unit === 'mph' || (h.speed_unit === 'auto' && h.game === 'ATS');
  const unit = useMph ? 'MPH' : 'KM/H';
  const toUnit = (kph) => useMph ? (kph || 0) * 0.621371 : (kph || 0);
  const maxBarSpd = useMph ? 130 : 210;

  if (w.kind === 'lights') {
    if (!(h.lights_active > 0 || h.false_start)) return '';
    const foul = h.false_start ? `<div class="foul">${lang === 'ru' ? 'ФАЛЬСТАРТ!' : 'FALSE START!'}</div>` : '';
    if (h.lights_style === 'drag_tree') {
      const s1 = h.lights_active !== 6 && h.lights_active >= 1;
      const s2 = h.lights_active !== 6 && h.lights_active >= 3;
      const s3 = h.lights_active !== 6 && h.lights_active >= 5;
      const grn = h.lights_active === 6 && !h.false_start;
      const red = Boolean(h.false_start);
      return `<div class="card tree">
        <div class="tree-stage">STAGE</div>
        <div class="tree-row"><div class="lamp ${s1?'amber':''}"></div><div class="lamp ${s1?'amber':''}"></div></div>
        <div class="tree-row"><div class="lamp ${s2?'amber':''}"></div><div class="lamp ${s2?'amber':''}"></div></div>
        <div class="tree-row"><div class="lamp ${s3?'amber':''}"></div><div class="lamp ${s3?'amber':''}"></div></div>
        <div class="tree-row"><div class="lamp ${grn?'green':''}"></div><div class="lamp ${red?'red':''}"></div></div>
      </div>${foul}`;
    }
    const lamps = [0,1,2,3,4].map(idx => {
      let cls = 'lamp';
      if (h.lights_active === 6) cls = 'lamp green';
      else if (idx < h.lights_active) cls = 'lamp red';
      return `<div class="${cls}"></div>`;
    }).join('');
    return `<div class="card lights">${lamps}</div>${foul}`;
  }

  if (w.kind === 'standings') {
    const rows = (h.standings || []).slice(0, 10);
    const title = esc((h.track_name || 'DRAGGY LIVE') + (h.room_code ? ' · ' + h.room_code : ''));
    const body = rows.length > 0
      ? rows.map(r => {
          const stLow = String(r.status || '').toLowerCase();
          const rowCls = stLow === 'dsq' ? 'dsq' : stLow === 'dnf' ? 'dnf' : r.position === 1 ? 'p1' : r.position === 2 ? 'p2' : r.position === 3 ? 'p3' : '';
          let rightHtml = '';
          if (stLow === 'dsq') rightHtml = '<span class="st-badge red">DSQ</span>';
          else if (stLow === 'dnf') rightHtml = '<span class="st-badge amber">DNF</span>';
          else {
            const pen = (r.penalty_ms || 0) > 0 ? `<span class="st-badge amber">+${Math.round(r.penalty_ms/1000)}s</span>` : '';
            const gap = r.position === 1
              ? (lang === 'ru' ? 'ЛИДЕР' : 'LEADER')
              : (r.gap_to_leader_ms != null ? `+${(r.gap_to_leader_ms/1000).toFixed(2)}s` : `L${r.lap}`);
            rightHtml = `<span style="color:${r.position===1?'#fcd34d':'#a1a1aa'}">${gap}</span>${pen}`;
          }
          return `<div class="st-row ${rowCls}"><span><span class="pos ${r.position===1?'p1':''}">P${r.position}</span>${esc(r.name)}</span><span>${rightHtml}</span></div>`;
        }).join('')
      : `<div class="sb-empty">${lang === 'ru' ? 'Ожидание участников...' : 'Waiting for racers...'}</div>`;
    return `<div class="card standings"><div class="hdr"><span>${title}</span><span>${lang === 'ru' ? 'КРУГ' : 'LAP'} ${h.current_lap || 1}/${h.total_laps || 1}</span></div>${body}</div>`;
  }

  if (w.kind === 'speed_board') {
    const rows = (h.standings || []).slice(0, 12);
    const title = lang === 'ru' ? 'СКОРОСТЬ УЧАСТНИКОВ' : 'LIVE SPEED BOARD';
    const body = rows.length > 0
      ? rows.map(r => {
          const val = Math.round(toUnit(r.speed_kph));
          const pct = Math.min(100, Math.max(0, (val / maxBarSpd) * 100));
          return `<div class="sb-row">
            <div class="sb-top">
              <span class="sb-name"><span class="pos ${r.position===1?'p1':''}">P${r.position}</span>${esc(r.name)}</span>
              <span class="sb-spd">${val}<small>${unit}</small></span>
            </div>
            <div class="sb-bar"><div class="sb-bar-fill" style="width:${pct.toFixed(1)}%"></div></div>
          </div>`;
        }).join('')
      : `<div class="sb-empty">${lang === 'ru' ? 'Нет активных гонщиков в комнате' : 'No active racers in room'}</div>`;
    return `<div class="card speed-board"><div class="hdr"><span>⚡ ${title}</span><span>${h.room_code ? esc(h.room_code) : 'LIVE'}</span></div>${body}</div>`;
  }

  if (w.kind === 'drag_metrics') {
    const dm = h.drag_metrics;
    const title = lang === 'ru' ? 'ЗАМЕРЫ DRAGY' : 'DRAGY METRICS';
    if (!dm) {
      return `<div class="card drag-card"><div class="hdr"><span>🏁 ${title}</span></div><div class="sb-empty">${lang === 'ru' ? 'Старт для замера...' : 'Waiting for run...'}</div></div>`;
    }
    const zLbl = useMph ? '0–60 MPH' : '0–100 KM/H';
    const zVal = fmtMs(useMph ? dm.zero_to_60_mph_ms : dm.zero_to_100_kph_ms);
    const rLbl = useMph ? '40–80 MPH' : '60–100 KM/H';
    const rVal = fmtMs(useMph ? dm.roll_40_80_mph_ms : dm.roll_60_100_kph_ms);
    const maxV = toUnit(dm.max_speed_kph).toFixed(1);
    return `<div class="card drag-card">
      <div class="hdr"><span>🏁 ${title}</span><span>${fmtMs(dm.total_ms)}</span></div>
      <div class="dm-grid">
        <div class="dm-cell"><div class="dm-lbl">${zLbl}</div><div class="dm-val">${zVal}</div></div>
        <div class="dm-cell"><div class="dm-lbl">${rLbl}</div><div class="dm-val" style="color:#38bdf8">${rVal}</div></div>
        <div class="dm-cell"><div class="dm-lbl">1/4 MI (402m)</div><div class="dm-val" style="color:#fbbf24">${fmtMs(dm.quarter_mile_ms)}</div></div>
        <div class="dm-cell"><div class="dm-lbl">MAX ${unit}</div><div class="dm-val">${maxV}</div></div>
      </div>
    </div>`;
  }

  if (w.kind === 'race_header') {
    const racersCount = (h.drivers || []).filter(d => !d.spectator).length;
    const phaseMap = {
      lobby: lang === 'ru' ? 'ЛОББИ' : 'LOBBY',
      countdown: lang === 'ru' ? 'СТАРТ' : 'COUNTDOWN',
      racing: lang === 'ru' ? 'ГОНКА' : 'RACING',
      finished: lang === 'ru' ? 'ФИНИШ' : 'FINISHED',
    };
    const phase = phaseMap[h.room_phase] || (h.room_phase || 'LIVE').toUpperCase();
    return `<div class="card race-hdr">
      <span class="badge">${phase}</span>
      <span class="rh-title">${esc(h.track_name || 'DRAGGY LIVE')}</span>
      <span class="rh-meta">${h.room_code ? '#' + esc(h.room_code) + ' · ' : ''}${racersCount} ${lang === 'ru' ? 'гонщ.' : 'racers'}</span>
    </div>`;
  }

  // Default: speedometer
  const spdVal = Math.round(toUnit(h.speed_kph));
  const pct = Math.min(100, Math.max(0, (h.rpm / Math.max(1000, h.rpm_max)) * 100));
  let deltaHtml = '';
  if (h.ghost_delta_ms != null) {
    const sign = h.ghost_delta_ms <= 0 ? '-' : '+';
    deltaHtml = `<div class="delta ${h.ghost_delta_ms <= 0 ? 'fast' : 'slow'}">GHOST ${sign}${(Math.abs(h.ghost_delta_ms)/1000).toFixed(3)}s</div>`;
  }
  const pills = [];
  const dm = h.drag_metrics;
  if (dm) {
    if (dm.zero_to_60_mph_ms != null) pills.push(`0-60: ${(dm.zero_to_60_mph_ms/1000).toFixed(2)}s`);
    if (dm.zero_to_100_kph_ms != null) pills.push(`0-100: ${(dm.zero_to_100_kph_ms/1000).toFixed(2)}s`);
    if (dm.quarter_mile_ms != null) pills.push(`1/4mi: ${(dm.quarter_mile_ms/1000).toFixed(2)}s`);
  }
  const pillsHtml = pills.length ? `<div class="metrics">${pills.map(p => `<span class="pill">${p}</span>`).join('')}</div>` : '';
  return `<div class="card pod">
    <div class="row">
      <div>
        <div class="spd">${spdVal}</div>
        <div class="unit">${unit} · G${h.gear}${h.detected_vehicle ? ' · ' + esc(h.detected_vehicle) : ''}</div>
      </div>
      <div>
        <div class="timer">${fmtMs(h.elapsed_ms)}</div>
        <div class="state">${esc(h.race_state || 'IDLE')}</div>
      </div>
    </div>
    ${deltaHtml}
    <div class="rpm-bar"><div class="rpm-fill" style="width:${pct.toFixed(1)}%"></div></div>
    ${pillsHtml}
  </div>`;
}

let lastCw = 1920, lastCh = 1080;
window.addEventListener('resize', () => resizeStage(lastCw, lastCh));

async function poll() {
  try {
    const r = await fetch('/api/hud', { cache: 'no-store' });
    const h = await r.json();
    const layout = h.obs_layout || { canvas_width: 1920, canvas_height: 1080, opacity: 0.9, widgets: [] };
    lastCw = layout.canvas_width || 1920;
    lastCh = layout.canvas_height || 1080;
    resizeStage(lastCw, lastCh);
    const lang = resolveLang(h.language);
    const opacity = layout.opacity != null ? layout.opacity : 0.9;
    const stage = document.getElementById('stage');
    const html = (layout.widgets || [])
      .filter(w => w.visible !== false)
      .map(w => {
        const inner = renderWidget(w, h, lang);
        if (!inner) return '';
        const sc = w.scale || 1;
        return `<div class="w-box" style="left:${Math.round(w.x)}px;top:${Math.round(w.y)}px;transform:scale(${sc});opacity:${opacity}">${inner}</div>`;
      })
      .join('');
    const announceHtml = h.announcement_text
      ? (() => {
          const k = h.announcement_kind === 'red_flag' ? 'red_flag' : h.announcement_kind === 'warn' ? 'warn' : 'info';
          const accent = k === 'red_flag' ? '#ef4444' : k === 'warn' ? '#fbbf24' : '#38bdf8';
          const ico = k === 'info' ? 'i' : '!';
          const pct = Math.max(0, Math.min(100, (h.announcement_progress ?? 1) * 100));
          return `<div class="announce-wrap ${k}">
            <div class="announce-ico" style="background:${accent}">${ico}</div>
            <div>${esc(h.announcement_text)}</div>
            <div class="announce-bar"><div class="announce-bar-fill" style="width:${pct.toFixed(1)}%;background:${accent}"></div></div>
          </div>`;
        })()
      : '';
    stage.innerHTML = html + announceHtml;
  } catch (_) {}
}
setInterval(poll, 80);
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
                        let clean_path = path.split('?').next().unwrap_or("/");

                        let (status, content_type, body) = match clean_path {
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
