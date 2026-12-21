import type { FinalEntry, TrailPoint } from './types';
import { formatMs } from './types';
import { tr, type Lang } from './i18n';

function speedColor(t: number): string {
  const c = Math.max(0, Math.min(1, t));
  let r = 0, g = 0, b = 0;
  if (c < 0.33) {
    const k = c / 0.33;
    r = Math.round(56 + (34 - 56) * k);
    g = Math.round(189 + (197 - 189) * k);
    b = Math.round(248 + (94 - 248) * k);
  } else if (c < 0.66) {
    const k = (c - 0.33) / 0.33;
    r = Math.round(34 + (245 - 34) * k);
    g = Math.round(197 + (158 - 197) * k);
    b = Math.round(94 + (11 - 94) * k);
  } else {
    const k = (c - 0.66) / 0.34;
    r = Math.round(245 + (239 - 245) * k);
    g = Math.round(158 + (68 - 158) * k);
    b = Math.round(11 + (68 - 11) * k);
  }
  return `rgb(${r},${g},${b})`;
}

function drawRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.arcTo(x + w, y, x + w, y + h, r);
  ctx.arcTo(x + w, y + h, x, y + h, r);
  ctx.arcTo(x, y + h, x, y, r);
  ctx.arcTo(x, y, x + w, y, r);
  ctx.closePath();
}

export function exportDragyResultCardPng(opts: {
  trackName: string;
  roomCode: string;
  finishedAt: string;
  entry: FinalEntry;
  useMph: boolean;
  lang?: Lang;
}) {
  const { trackName, roomCode, finishedAt, entry, useMph, lang = 'ru' } = opts;
  const W = 960;
  const H = 560;
  const canvas = document.createElement('canvas');
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  // Background gradient
  const bg = ctx.createLinearGradient(0, 0, W, H);
  bg.addColorStop(0, '#09090b');
  bg.addColorStop(1, '#18181b');
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, W, H);

  // Subtle border
  drawRoundedRect(ctx, 16, 16, W - 32, H - 32, 24);
  ctx.strokeStyle = 'rgba(245, 158, 11, 0.35)';
  ctx.lineWidth = 2;
  ctx.stroke();

  // Brand badge
  drawRoundedRect(ctx, 42, 40, 44, 44, 12);
  ctx.fillStyle = '#f59e0b';
  ctx.fill();
  ctx.fillStyle = '#09090b';
  ctx.font = '900 26px "Segoe UI", sans-serif';
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText('D', 64, 63);

  // Header text
  ctx.textAlign = 'left';
  ctx.textBaseline = 'alphabetic';
  ctx.fillStyle = '#fbbf24';
  ctx.font = '900 22px "Segoe UI", sans-serif';
  ctx.fillText('DRAGGY', 100, 60);
  ctx.fillStyle = '#a1a1aa';
  ctx.font = '600 13px "Segoe UI", sans-serif';
  ctx.fillText(`${trackName}  ·  ${roomCode}  ·  ${finishedAt.slice(0, 16).replace('T', ' ')}`, 100, 80);

  // Valid / Invalid badge
  const badgeText = entry.valid ? '✓ VALID RUN' : '⚠ INVALID';
  ctx.font = '800 13px "Segoe UI", sans-serif';
  const bw = ctx.measureText(badgeText).width + 26;
  drawRoundedRect(ctx, W - 42 - bw, 44, bw, 30, 10);
  ctx.fillStyle = entry.valid ? 'rgba(16,185,129,0.2)' : 'rgba(239,68,68,0.2)';
  ctx.fill();
  ctx.strokeStyle = entry.valid ? 'rgba(16,185,129,0.5)' : 'rgba(239,68,68,0.5)';
  ctx.lineWidth = 1.5;
  ctx.stroke();
  ctx.fillStyle = entry.valid ? '#34d399' : '#f87171';
  ctx.textAlign = 'center';
  ctx.fillText(badgeText, W - 42 - bw / 2, 64);

  // Driver & Vehicle
  ctx.textAlign = 'left';
  ctx.fillStyle = '#f4f4f5';
  ctx.font = '800 28px "Segoe UI", sans-serif';
  ctx.fillText(entry.name, 42, 134);
  if (entry.vehicle_name) {
    ctx.fillStyle = '#7dd3fc';
    ctx.font = '600 16px "Segoe UI", sans-serif';
    ctx.fillText(entry.vehicle_name, 42, 160);
  }

  // Hero Time
  ctx.fillStyle = '#34d399';
  ctx.font = '900 58px "Segoe UI", monospace';
  const heroTime = formatMs(entry.total_ms ?? entry.best_lap_ms);
  ctx.fillText(heroTime, 42, 232);

  // Metrics Grid (left column)
  const dm = entry.drag_metrics;
  const spdUnit = useMph ? 'MPH' : 'KM/H';
  const conv = (kph: number) => (useMph ? kph * 0.621371 : kph);

  const stats: Array<[string, string]> = [];
  if (entry.best_lap_ms != null) stats.push([tr(lang, 'Лучший круг', 'Best Lap'), formatMs(entry.best_lap_ms)]);
  if (dm) {
    if (dm.zero_to_60_mph_ms != null) stats.push(['0–60 MPH', formatMs(dm.zero_to_60_mph_ms)]);
    if (dm.zero_to_100_kph_ms != null) stats.push(['0–100 KM/H', formatMs(dm.zero_to_100_kph_ms)]);
    if (dm.zero_to_100_mph_ms != null) stats.push(['0–100 MPH', formatMs(dm.zero_to_100_mph_ms)]);
    if (dm.sixty_ft_ms != null) stats.push(['60 ft', formatMs(dm.sixty_ft_ms)]);
    if (dm.eighth_mile_ms != null) {
      const trap = dm.eighth_mile_trap_kph != null ? ` @ ${conv(dm.eighth_mile_trap_kph).toFixed(0)}` : '';
      stats.push(['1/8 mi', `${formatMs(dm.eighth_mile_ms)}${trap}`]);
    }
    if (dm.quarter_mile_ms != null) {
      const trap = dm.quarter_mile_trap_kph != null ? ` @ ${conv(dm.quarter_mile_trap_kph).toFixed(0)}` : '';
      stats.push(['1/4 mi', `${formatMs(dm.quarter_mile_ms)}${trap}`]);
    }
    if (dm.half_mile_ms != null) stats.push(['1/2 mi', formatMs(dm.half_mile_ms)]);
    if (dm.km_1_ms != null) stats.push(['1 km', formatMs(dm.km_1_ms)]);
    if (dm.roll_40_80_mph_ms != null) stats.push(['40–80 MPH', formatMs(dm.roll_40_80_mph_ms)]);
    if (dm.roll_60_100_kph_ms != null) stats.push(['60–100 KM/H', formatMs(dm.roll_60_100_kph_ms)]);
    if (dm.roll_100_200_kph_ms != null) stats.push(['100–200 KM/H', formatMs(dm.roll_100_200_kph_ms)]);
    if (dm.roll_60_130_mph_ms != null) stats.push(['60–130 MPH', formatMs(dm.roll_60_130_mph_ms)]);
    if (dm.brake_60_0_mph_ms != null) {
      stats.push(['60–0 MPH', `${formatMs(dm.brake_60_0_mph_ms)} (${(dm.brake_60_0_mph_m ?? 0).toFixed(1)}${tr(lang, 'м', 'm')})`]);
    }
    if (dm.brake_100_0_kph_ms != null) {
      stats.push(['100–0 KM/H', `${formatMs(dm.brake_100_0_kph_ms)} (${(dm.brake_100_0_kph_m ?? 0).toFixed(1)}${tr(lang, 'м', 'm')})`]);
    }
    stats.push([tr(lang, 'Макс. скорость', 'Max Speed'), `${conv(dm.max_speed_kph).toFixed(1)} ${spdUnit}`]);
    stats.push([tr(lang, 'Уклон ΔY', 'Elevation ΔY'), `${dm.elevation_delta_m >= 0 ? '+' : ''}${dm.elevation_delta_m.toFixed(1)} ${tr(lang, 'м', 'm')}`]);
  } else if (entry.trail && entry.trail.length > 0) {
    const maxKph = Math.max(...entry.trail.map((p) => p.speed_kph));
    stats.push([tr(lang, 'Макс. скорость', 'Max Speed'), `${conv(maxKph).toFixed(1)} ${spdUnit}`]);
    stats.push([tr(lang, 'Точек трека', 'Trail Points'), `${entry.trail.length}`]);
  }

  const cols = 2;
  const cellW = 215;
  const cellH = 54;
  stats.slice(0, 8).forEach(([label, val], idx) => {
    const col = idx % cols;
    const row = Math.floor(idx / cols);
    const x = 42 + col * (cellW + 12);
    const y = 260 + row * (cellH + 10);
    drawRoundedRect(ctx, x, y, cellW, cellH, 12);
    ctx.fillStyle = 'rgba(39,39,42,0.75)';
    ctx.fill();
    ctx.fillStyle = '#a1a1aa';
    ctx.font = '600 11px "Segoe UI", sans-serif';
    ctx.fillText(label.toUpperCase(), x + 14, y + 20);
    ctx.fillStyle = '#f4f4f5';
    ctx.font = '800 18px "Segoe UI", monospace';
    ctx.fillText(val, x + 14, y + 43);
  });

  // Right Panel: Speed-Gradient Trail Map
  const mapX = 505;
  const mapY = 110;
  const mapW = 415;
  const mapH = 408;
  drawRoundedRect(ctx, mapX, mapY, mapW, mapH, 18);
  ctx.fillStyle = 'rgba(9,9,11,0.85)';
  ctx.fill();
  ctx.strokeStyle = 'rgba(255,255,255,0.1)';
  ctx.lineWidth = 1.5;
  ctx.stroke();

  const trail: TrailPoint[] = entry.trail ?? [];
  if (trail.length >= 2) {
    let minX = Infinity, maxX = -Infinity, minZ = Infinity, maxZ = -Infinity;
    let minS = Infinity, maxS = -Infinity;
    for (const p of trail) {
      if (p.x < minX) minX = p.x;
      if (p.x > maxX) maxX = p.x;
      if (p.z < minZ) minZ = p.z;
      if (p.z > maxZ) maxZ = p.z;
      if (p.speed_kph < minS) minS = p.speed_kph;
      if (p.speed_kph > maxS) maxS = p.speed_kph;
    }
    const span = Math.max(maxX - minX, maxZ - minZ, 20);
    const pad = 42;
    const drawW = mapW - pad * 2;
    const drawH = mapH - pad * 2 - 28;
    const scale = Math.min(drawW, drawH) / span;
    const cx = (minX + maxX) / 2;
    const cz = (minZ + maxZ) / 2;
    const mx = (x: number) => mapX + mapW / 2 + (x - cx) * scale;
    const mz = (z: number) => mapY + (mapH - 28) / 2 + (z - cz) * scale;

    ctx.lineCap = 'round';
    ctx.lineWidth = 5;
    const sSpan = Math.max(maxS - minS, 1);
    for (let i = 1; i < trail.length; i++) {
      const a = trail[i - 1];
      const b = trail[i];
      const t = ((a.speed_kph + b.speed_kph) * 0.5 - minS) / sSpan;
      ctx.strokeStyle = speedColor(t);
      ctx.beginPath();
      ctx.moveTo(mx(a.x), mz(a.z));
      ctx.lineTo(mx(b.x), mz(b.z));
      ctx.stroke();
    }

    // Start (S) & Finish (F) dots
    const first = trail[0];
    const last = trail[trail.length - 1];
    ctx.fillStyle = '#22c55e';
    ctx.beginPath();
    ctx.arc(mx(first.x), mz(first.z), 8, 0, Math.PI * 2);
    ctx.fill();
    ctx.fillStyle = '#ef4444';
    ctx.beginPath();
    ctx.arc(mx(last.x), mz(last.z), 8, 0, Math.PI * 2);
    ctx.fill();

    // Legend bar
    const lgX = mapX + 64;
    const lgY = mapY + mapH - 26;
    const lgW = mapW - 128;
    const lgGrad = ctx.createLinearGradient(lgX, 0, lgX + lgW, 0);
    lgGrad.addColorStop(0, '#38bdf8');
    lgGrad.addColorStop(0.35, '#22c55e');
    lgGrad.addColorStop(0.7, '#f59e0b');
    lgGrad.addColorStop(1, '#ef4444');
    drawRoundedRect(ctx, lgX, lgY, lgW, 8, 4);
    ctx.fillStyle = lgGrad;
    ctx.fill();
    ctx.fillStyle = '#a1a1aa';
    ctx.font = '700 11px "Segoe UI", monospace';
    ctx.textAlign = 'right';
    ctx.fillText(`${Math.round(conv(minS))}`, lgX - 8, lgY + 8);
    ctx.textAlign = 'left';
    ctx.fillText(`${Math.round(conv(maxS))} ${spdUnit}`, lgX + lgW + 8, lgY + 8);
  } else {
    ctx.fillStyle = '#52525b';
    ctx.font = '600 14px "Segoe UI", sans-serif';
    ctx.textAlign = 'center';
    ctx.fillText(tr(lang, 'Трек маршрута отсутствует', 'No route trail available'), mapX + mapW / 2, mapY + mapH / 2);
  }

  // Trigger download
  const url = canvas.toDataURL('image/png');
  const a = document.createElement('a');
  const safeName = `${trackName}-${entry.name}`.replace(/[^a-zA-Z0-9а-яА-Я_-]+/g, '_');
  a.href = url;
  a.download = `DRAGGY_${safeName}.png`;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
}
