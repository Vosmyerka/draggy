<script lang="ts">
  import type { FinalEntry, TrailPoint } from './types';
  import { formatMs } from './types';
  import { tr, type Lang } from './i18n';
  import TrailMap from './TrailMap.svelte';

  export interface CompareRunItem {
    id: string;
    trackName: string;
    finishedAt: string;
    entry: FinalEntry;
  }

  let {
    runA,
    runB = null,
    useMph = false,
    lang = 'ru',
  }: {
    runA: CompareRunItem;
    runB?: CompareRunItem | null;
    useMph?: boolean;
    lang?: Lang;
  } = $props();

  const isCompare = $derived(runB != null);
  const unit = $derived(useMph ? 'MPH' : 'KM/H');
  const conv = (kph: number) => (useMph ? kph * 0.621371 : kph);

  interface SpeedDistPoint {
    dist: number;
    speed: number;
    gear: number;
    rpmPct: number;
    throttlePct: number;
    brakePct: number;
  }

  interface GearShiftMarker {
    dist: number;
    fromGear: number;
    toGear: number;
  }

  interface GearStatRow {
    gear: number;
    distM: number;
    pct: number;
    minSpeed: number;
    maxSpeed: number;
  }

  function buildSpeedDist(trail: TrailPoint[]): SpeedDistPoint[] {
    const out: SpeedDistPoint[] = [];
    let d = 0;
    for (let i = 0; i < trail.length; i++) {
      if (i > 0) {
        d += Math.hypot(trail[i].x - trail[i - 1].x, trail[i].z - trail[i - 1].z);
      }
      out.push({
        dist: d,
        speed: conv(trail[i].speed_kph),
        gear: trail[i].gear ?? 0,
        rpmPct: trail[i].rpm_pct ?? 0,
        throttlePct: trail[i].throttle_pct ?? 0,
        brakePct: trail[i].brake_pct ?? 0,
      });
    }
    return out;
  }

  function extractGearShifts(pts: SpeedDistPoint[]): GearShiftMarker[] {
    const shifts: GearShiftMarker[] = [];
    let prevGear = 0;
    let lastShiftDist = -1e9;
    for (const p of pts) {
      if (p.gear <= 0) continue;
      if (prevGear === 0) {
        prevGear = p.gear;
        continue;
      }
      if (p.gear !== prevGear && p.dist - lastShiftDist >= 2) {
        shifts.push({ dist: p.dist, fromGear: prevGear, toGear: p.gear });
        lastShiftDist = p.dist;
        prevGear = p.gear;
      }
    }
    return shifts;
  }

  function computeGearStats(pts: SpeedDistPoint[]): GearStatRow[] {
    if (pts.length < 2) return [];
    const totalDist = Math.max(1, pts[pts.length - 1].dist);
    const map = new Map<number, { distM: number; minSpeed: number; maxSpeed: number }>();
    for (let i = 0; i < pts.length; i++) {
      const p = pts[i];
      if (p.gear <= 0) continue;
      const seg = i > 0 ? Math.max(0, p.dist - pts[i - 1].dist) : 0;
      const prev = map.get(p.gear);
      if (!prev) {
        map.set(p.gear, { distM: seg, minSpeed: p.speed, maxSpeed: p.speed });
      } else {
        prev.distM += seg;
        if (p.speed < prev.minSpeed) prev.minSpeed = p.speed;
        if (p.speed > prev.maxSpeed) prev.maxSpeed = p.speed;
      }
    }
    return Array.from(map.entries())
      .sort((a, b) => a[0] - b[0])
      .map(([gear, st]) => ({
        gear,
        distM: st.distM,
        pct: Math.min(100, (st.distM / totalDist) * 100),
        minSpeed: st.minSpeed,
        maxSpeed: st.maxSpeed,
      }));
  }

  function computeAvgSpeed(pts: SpeedDistPoint[], totalMs: number | null): number {
    if (pts.length >= 2 && totalMs && totalMs > 0) {
      const distM = pts[pts.length - 1].dist;
      const avgKph = (distM / (totalMs / 1000)) * 3.6;
      return conv(avgKph);
    }
    if (pts.length > 0) {
      return pts.reduce((acc, p) => acc + p.speed, 0) / pts.length;
    }
    return 0;
  }

  function sampleAtDist(pts: SpeedDistPoint[], dist: number): SpeedDistPoint | null {
    if (pts.length === 0) return null;
    if (dist <= pts[0].dist) return pts[0];
    if (dist >= pts[pts.length - 1].dist) return pts[pts.length - 1];
    let lo = 0;
    let hi = pts.length - 1;
    while (lo + 1 < hi) {
      const mid = (lo + hi) >> 1;
      if (pts[mid].dist <= dist) lo = mid;
      else hi = mid;
    }
    const p0 = pts[lo];
    const p1 = pts[hi];
    const span = Math.max(1e-6, p1.dist - p0.dist);
    const t = (dist - p0.dist) / span;
    return {
      dist,
      speed: p0.speed + (p1.speed - p0.speed) * t,
      gear: t < 0.5 ? p0.gear : p1.gear,
      rpmPct: p0.rpmPct + (p1.rpmPct - p0.rpmPct) * t,
      throttlePct: p0.throttlePct + (p1.throttlePct - p0.throttlePct) * t,
      brakePct: p0.brakePct + (p1.brakePct - p0.brakePct) * t,
    };
  }

  const sdA = $derived(buildSpeedDist(runA.entry.trail ?? []));
  const sdB = $derived(runB ? buildSpeedDist(runB.entry.trail ?? []) : []);
  const hasPedalsOrRpm = $derived(
    sdA.some((p) => p.rpmPct > 0 || p.throttlePct > 0 || p.brakePct > 0) ||
      sdB.some((p) => p.rpmPct > 0 || p.throttlePct > 0 || p.brakePct > 0),
  );
  const shiftsA = $derived(extractGearShifts(sdA));
  const shiftsB = $derived(extractGearShifts(sdB));
  const gearStatsA = $derived(computeGearStats(sdA));
  const gearStatsB = $derived(computeGearStats(sdB));

  const distA = $derived(sdA.length ? sdA[sdA.length - 1].dist : 0);
  const distB = $derived(sdB.length ? sdB[sdB.length - 1].dist : 0);

  const maxDist = $derived(Math.max(distA || 100, distB || 100, 50));
  const maxSpeed = $derived(
    Math.max(
      ...sdA.map((p) => p.speed),
      ...sdB.map((p) => p.speed),
      40,
    ),
  );

  let zoom = $state(1);
  let panStart = $state(0);
  let showShiftsA = $state(true);
  let showShiftsB = $state(true);
  let hoverDist = $state<number | null>(null);
  let panning = $state<{ startClientX: number; origPanStart: number } | null>(null);
  let svgEl = $state<SVGSVGElement | null>(null);

  $effect(() => {
    void runA.id;
    void runB?.id;
    zoom = 1;
    panStart = 0;
    hoverDist = null;
  });

  const viewSpan = $derived(maxDist / zoom);
  const viewStart = $derived(Math.max(0, Math.min(maxDist - viewSpan, panStart)));
  const viewEnd = $derived(viewStart + viewSpan);

  const CW = 600;
  const CH = 230;
  const CPAD_L = 38;
  const CPAD_R = 14;
  const CPAD_T = 22;
  const CPAD_B = 34;
  const PLOT_W = CW - CPAD_L - CPAD_R;
  const PLOT_H = CH - CPAD_T - CPAD_B;

  function distToX(d: number): number {
    return CPAD_L + ((d - viewStart) / Math.max(1e-6, viewSpan)) * PLOT_W;
  }

  function speedToY(s: number): number {
    return CPAD_T + PLOT_H - (s / Math.max(1e-6, maxSpeed)) * PLOT_H;
  }

  function toChartPath(pts: SpeedDistPoint[]): string {
    if (pts.length < 2) return '';
    return pts
      .map((p, i) => `${i === 0 ? 'M' : 'L'}${distToX(p.dist).toFixed(1)},${speedToY(p.speed).toFixed(1)}`)
      .join(' ');
  }

  function toPctPath(pts: SpeedDistPoint[], pick: (p: SpeedDistPoint) => number, h: number): string {
    if (pts.length < 2) return '';
    return pts
      .map((p, i) => {
        const y = 8 + (h - 16) * (1 - Math.max(0, Math.min(100, pick(p))) / 100);
        return `${i === 0 ? 'M' : 'L'}${distToX(p.dist).toFixed(1)},${y.toFixed(1)}`;
      })
      .join(' ');
  }

  function setZoomAt(nextZoom: number, anchorDist: number) {
    const clamped = Math.max(1, Math.min(12, nextZoom));
    const newSpan = maxDist / clamped;
    const anchorFrac = (anchorDist - viewStart) / Math.max(1e-6, viewSpan);
    const nextStart = anchorDist - anchorFrac * newSpan;
    zoom = clamped;
    panStart = Math.max(0, Math.min(maxDist - newSpan, nextStart));
  }

  function clientXToDist(clientX: number): number {
    if (!svgEl) return viewStart + viewSpan * 0.5;
    const rect = svgEl.getBoundingClientRect();
    const svgX = ((clientX - rect.left) / Math.max(1, rect.width)) * CW;
    const frac = Math.max(0, Math.min(1, (svgX - CPAD_L) / PLOT_W));
    return viewStart + frac * viewSpan;
  }

  function onChartWheel(e: WheelEvent) {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.3 : 1 / 1.3;
    const anchor = clientXToDist(e.clientX);
    setZoomAt(zoom * factor, anchor);
  }

  function onChartPointerDown(e: PointerEvent) {
    if (zoom <= 1.01) return;
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    panning = { startClientX: e.clientX, origPanStart: viewStart };
  }

  function onChartPointerMove(e: PointerEvent) {
    if (panning && svgEl) {
      const rect = svgEl.getBoundingClientRect();
      const dxSvg = ((e.clientX - panning.startClientX) / Math.max(1, rect.width)) * CW;
      const dxDist = (dxSvg / PLOT_W) * viewSpan;
      panStart = Math.max(0, Math.min(maxDist - viewSpan, panning.origPanStart - dxDist));
    }
    hoverDist = clientXToDist(e.clientX);
  }

  function onChartPointerUp() {
    panning = null;
  }

  const hoverA = $derived(hoverDist != null ? sampleAtDist(sdA, hoverDist) : null);
  const hoverB = $derived(isCompare && hoverDist != null ? sampleAtDist(sdB, hoverDist) : null);

  const mapBounds = $derived.by(() => {
    const all = [...(runA.entry.trail ?? []), ...(runB?.entry.trail ?? [])];
    if (all.length < 2) return null;
    let minX = Infinity, maxX = -Infinity, minZ = Infinity, maxZ = -Infinity;
    for (const p of all) {
      if (p.x < minX) minX = p.x;
      if (p.x > maxX) maxX = p.x;
      if (p.z < minZ) minZ = p.z;
      if (p.z > maxZ) maxZ = p.z;
    }
    const span = Math.max(maxX - minX, maxZ - minZ, 20);
    return { cx: (minX + maxX) / 2, cz: (minZ + maxZ) / 2, span };
  });

  const MW = 320;
  const MH = 220;
  function toMapPath(trail: TrailPoint[]): string {
    if (!mapBounds || trail.length < 2) return '';
    const scale = Math.min(MW - 44, MH - 44) / mapBounds.span;
    return trail
      .map((p, i) => {
        const x = MW / 2 + (p.x - mapBounds.cx) * scale;
        const y = MH / 2 + (p.z - mapBounds.cz) * scale;
        return `${i === 0 ? 'M' : 'L'}${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(' ');
  }

  const timeA = $derived(runA.entry.total_ms ?? runA.entry.best_lap_ms ?? null);
  const timeB = $derived(runB ? (runB.entry.total_ms ?? runB.entry.best_lap_ms ?? null) : null);
  const deltaMs = $derived(timeA != null && timeB != null ? timeA - timeB : null);

  const peakA = $derived(
    sdA.length
      ? Math.max(...sdA.map((p) => p.speed))
      : runA.entry.drag_metrics
        ? conv(runA.entry.drag_metrics.max_speed_kph)
        : 0,
  );
  const peakB = $derived(
    runB
      ? sdB.length
        ? Math.max(...sdB.map((p) => p.speed))
        : runB.entry.drag_metrics
          ? conv(runB.entry.drag_metrics.max_speed_kph)
          : 0
      : 0,
  );

  const avgA = $derived(computeAvgSpeed(sdA, timeA));
  const avgB = $derived(runB ? computeAvgSpeed(sdB, timeB) : 0);
  const topGearA = $derived(sdA.reduce((m, p) => Math.max(m, p.gear), 0));
  const topGearB = $derived(sdB.reduce((m, p) => Math.max(m, p.gear), 0));

  const metricRows = $derived.by(() => {
    const dmA = runA.entry.drag_metrics;
    const dmB = runB?.entry.drag_metrics;
    const rows: Array<{
      label: string;
      a: string;
      b: string;
      delta: string;
      aFaster?: boolean | null;
    }> = [];

    const addMsRow = (label: string, vA?: number | null, vB?: number | null) => {
      if (vA == null && vB == null) return;
      const d = isCompare && vA != null && vB != null ? vA - vB : null;
      rows.push({
        label,
        a: formatMs(vA),
        b: formatMs(vB),
        delta: d != null ? `${d <= 0 ? '-' : '+'}${(Math.abs(d) / 1000).toFixed(3)}s` : '—',
        aFaster: d != null ? d <= 0 : null,
      });
    };

    const addNumRow = (
      label: string,
      vA: number | null | undefined,
      vB: number | null | undefined,
      suffix: string,
      higherBetter = true,
      digits = 1,
    ) => {
      if (vA == null && vB == null) return;
      const d = isCompare && vA != null && vB != null ? vA - vB : null;
      rows.push({
        label,
        a: vA != null ? `${vA.toFixed(digits)}${suffix}` : '—',
        b: vB != null ? `${vB.toFixed(digits)}${suffix}` : '—',
        delta: d != null ? `${d >= 0 ? '+' : ''}${d.toFixed(digits)}${suffix}` : '—',
        aFaster: d != null ? (higherBetter ? d >= 0 : d <= 0) : null,
      });
    };

    addMsRow(tr(lang, 'Итоговое время', 'Total Time'), timeA, timeB);
    addMsRow(tr(lang, 'Лучший круг', 'Best Lap'), runA.entry.best_lap_ms, runB?.entry.best_lap_ms);
    addMsRow(tr(lang, 'Реакция', 'Reaction Time'), dmA?.reaction_ms, dmB?.reaction_ms);

    // Acceleration splits
    addMsRow(
      useMph ? '0–60 MPH' : '0–100 KM/H',
      useMph ? dmA?.zero_to_60_mph_ms : dmA?.zero_to_100_kph_ms,
      useMph ? dmB?.zero_to_60_mph_ms : dmB?.zero_to_100_kph_ms,
    );
    addMsRow('0–100 MPH', dmA?.zero_to_100_mph_ms, dmB?.zero_to_100_mph_ms);
    addMsRow('60 ft (18.3m)', dmA?.sixty_ft_ms, dmB?.sixty_ft_ms);
    addMsRow('1/8 mi (201m)', dmA?.eighth_mile_ms, dmB?.eighth_mile_ms);
    addNumRow(
      `1/8 mi Trap (${unit})`,
      dmA?.eighth_mile_trap_kph != null ? conv(dmA.eighth_mile_trap_kph) : null,
      dmB?.eighth_mile_trap_kph != null ? conv(dmB.eighth_mile_trap_kph) : null,
      ` ${unit}`,
    );
    addMsRow('1/4 mi (402m)', dmA?.quarter_mile_ms, dmB?.quarter_mile_ms);
    addNumRow(
      `1/4 mi Trap (${unit})`,
      dmA?.quarter_mile_trap_kph != null ? conv(dmA.quarter_mile_trap_kph) : null,
      dmB?.quarter_mile_trap_kph != null ? conv(dmB.quarter_mile_trap_kph) : null,
      ` ${unit}`,
    );
    addMsRow('1/2 mi (804m)', dmA?.half_mile_ms, dmB?.half_mile_ms);
    addNumRow(
      `1/2 mi Trap (${unit})`,
      dmA?.half_mile_trap_kph != null ? conv(dmA.half_mile_trap_kph) : null,
      dmB?.half_mile_trap_kph != null ? conv(dmB.half_mile_trap_kph) : null,
      ` ${unit}`,
    );
    addMsRow('1 km (1000m)', dmA?.km_1_ms, dmB?.km_1_ms);
    addNumRow(
      `1 km Trap (${unit})`,
      dmA?.km_1_trap_kph != null ? conv(dmA.km_1_trap_kph) : null,
      dmB?.km_1_trap_kph != null ? conv(dmB.km_1_trap_kph) : null,
      ` ${unit}`,
    );

    // Roll-on splits
    addMsRow(
      useMph ? 'Roll 40–80 MPH' : 'Roll 60–100 KM/H',
      useMph ? dmA?.roll_40_80_mph_ms : dmA?.roll_60_100_kph_ms,
      useMph ? dmB?.roll_40_80_mph_ms : dmB?.roll_60_100_kph_ms,
    );
    addMsRow(
      useMph ? 'Roll 60–130 MPH' : 'Roll 100–200 KM/H',
      useMph ? dmA?.roll_60_130_mph_ms : dmA?.roll_100_200_kph_ms,
      useMph ? dmB?.roll_60_130_mph_ms : dmB?.roll_100_200_kph_ms,
    );

    // Braking splits
    addMsRow(
      useMph ? tr(lang, 'Торможение 60–0 (время)', 'Brake 60–0 (time)') : tr(lang, 'Торможение 100–0 (время)', 'Brake 100–0 (time)'),
      useMph ? dmA?.brake_60_0_mph_ms : dmA?.brake_100_0_kph_ms,
      useMph ? dmB?.brake_60_0_mph_ms : dmB?.brake_100_0_kph_ms,
    );
    addNumRow(
      useMph ? tr(lang, 'Торможение 60–0 (путь)', 'Brake 60–0 (dist)') : tr(lang, 'Торможение 100–0 (путь)', 'Brake 100–0 (dist)'),
      useMph ? dmA?.brake_60_0_mph_m : dmA?.brake_100_0_kph_m,
      useMph ? dmB?.brake_60_0_mph_m : dmB?.brake_100_0_kph_m,
      tr(lang, ' м', ' m'),
      false,
    );

    // Speed, Distance, Elevation, Gears
    addNumRow(
      tr(lang, `Макс. скорость (${unit})`, `Max Speed (${unit})`),
      peakA > 0 ? peakA : null,
      peakB > 0 ? peakB : null,
      '',
    );
    addNumRow(
      tr(lang, `Средняя скорость (${unit})`, `Avg Speed (${unit})`),
      avgA > 0 ? avgA : null,
      avgB > 0 ? avgB : null,
      '',
    );
    addNumRow(
      tr(lang, 'Пройденная дистанция', 'Distance Covered'),
      distA > 0 ? distA : null,
      distB > 0 ? distB : null,
      tr(lang, ' м', ' m'),
      true,
      0,
    );
    addNumRow(
      tr(lang, 'Перепад высоты ΔY', 'Elevation ΔY'),
      dmA?.elevation_delta_m,
      dmB?.elevation_delta_m,
      tr(lang, ' м', ' m'),
      true,
      1,
    );
    if (shiftsA.length > 0 || shiftsB.length > 0) {
      addNumRow(
        tr(lang, 'Переключений передач', 'Gear Shifts'),
        shiftsA.length,
        isCompare ? shiftsB.length : null,
        '',
        false,
        0,
      );
    }
    if (topGearA > 0 || topGearB > 0) {
      addNumRow(
        tr(lang, 'Макс. передача', 'Top Gear'),
        topGearA > 0 ? topGearA : null,
        isCompare && topGearB > 0 ? topGearB : null,
        '',
        true,
        0,
      );
    }
    if ((runA.entry.penalty_ms ?? 0) > 0 || (runB?.entry.penalty_ms ?? 0) > 0) {
      addMsRow(
        tr(lang, 'Штрафное время', 'Penalty Time'),
        runA.entry.penalty_ms ?? 0,
        isCompare ? (runB?.entry.penalty_ms ?? 0) : null,
      );
    }

    return rows;
  });
</script>

<div class="p-4 rounded-2xl bg-zinc-900/80 border border-zinc-800 space-y-4 text-xs">
  <!-- Header -->
  <div class="flex flex-wrap items-center justify-between gap-3">
    <div class="flex flex-wrap items-center gap-4">
      <div class="flex items-center gap-2">
        <span class="w-3 h-3 rounded-full bg-amber-400"></span>
        <div>
          <div class="font-bold text-amber-400">
            {isCompare ? 'A: ' : ''}{runA.entry.name}
            {#if !runA.entry.valid}
              <span class="ml-1 px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-300 text-[10px]">⚠️ INVALID</span>
            {/if}
            {#if runA.entry.false_start}
              <span class="ml-1 px-1.5 py-0.5 rounded bg-red-600 text-white text-[10px] font-black">🚨 FS</span>
            {/if}
          </div>
          <div class="text-[10px] text-zinc-400">
            {runA.trackName} {runA.entry.vehicle_name ? `· ${runA.entry.vehicle_name}` : ''} · {formatMs(timeA)} · max {peakA.toFixed(1)} {unit}
          </div>
        </div>
      </div>

      {#if runB}
        <div class="flex items-center gap-2">
          <span class="w-3 h-3 rounded-full bg-sky-400"></span>
          <div>
            <div class="font-bold text-sky-400">
              B: {runB.entry.name}
              {#if !runB.entry.valid}
                <span class="ml-1 px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-300 text-[10px]">⚠️ INVALID</span>
              {/if}
              {#if runB.entry.false_start}
                <span class="ml-1 px-1.5 py-0.5 rounded bg-red-600 text-white text-[10px] font-black">🚨 FS</span>
              {/if}
            </div>
            <div class="text-[10px] text-zinc-400">
              {runB.trackName} {runB.entry.vehicle_name ? `· ${runB.entry.vehicle_name}` : ''} · {formatMs(timeB)} · max {peakB.toFixed(1)} {unit}
            </div>
          </div>
        </div>
      {/if}
    </div>

    {#if isCompare && deltaMs != null}
      <div class="px-3 py-1.5 rounded-xl font-mono font-bold {deltaMs <= 0 ? 'bg-emerald-500/15 text-emerald-400' : 'bg-red-500/15 text-red-400'}">
        A vs B: {deltaMs <= 0 ? '-' : '+'}{(Math.abs(deltaMs) / 1000).toFixed(3)}s
      </div>
    {:else}
      <div class="text-[11px] text-zinc-500 font-mono">
        {runA.finishedAt.slice(0, 16).replace('T', ' ')}
      </div>
    {/if}
  </div>

  <!-- Quick Summary KPI Cards (especially great in single-run mode!) -->
  <div class="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-6 gap-2 tabular-nums">
    <div class="p-2.5 rounded-xl bg-zinc-950 border border-zinc-800">
      <div class="text-[10px] text-zinc-500 uppercase">{tr(lang, 'Время', 'Time')}</div>
      <div class="text-base font-black text-emerald-400 font-mono">{formatMs(timeA)}</div>
    </div>
    <div class="p-2.5 rounded-xl bg-zinc-950 border border-zinc-800">
      <div class="text-[10px] text-zinc-500 uppercase">{tr(lang, 'Макс.', 'Max')} {unit}</div>
      <div class="text-base font-black text-amber-400 font-mono">{peakA > 0 ? peakA.toFixed(1) : '—'}</div>
    </div>
    <div class="p-2.5 rounded-xl bg-zinc-950 border border-zinc-800">
      <div class="text-[10px] text-zinc-500 uppercase">{tr(lang, 'Средняя', 'Avg')} {unit}</div>
      <div class="text-base font-black text-sky-400 font-mono">{avgA > 0 ? avgA.toFixed(1) : '—'}</div>
    </div>
    <div class="p-2.5 rounded-xl bg-zinc-950 border border-zinc-800">
      <div class="text-[10px] text-zinc-500 uppercase">{tr(lang, 'Дистанция', 'Distance')}</div>
      <div class="text-base font-black text-zinc-100 font-mono">{distA > 0 ? `${Math.round(distA)}${tr(lang, 'м', 'm')}` : '—'}</div>
    </div>
    <div class="p-2.5 rounded-xl bg-zinc-950 border border-zinc-800">
      <div class="text-[10px] text-zinc-500 uppercase">{tr(lang, 'Переключения', 'Shifts')}</div>
      <div class="text-base font-black text-purple-300 font-mono">{shiftsA.length} {topGearA > 0 ? `(G${topGearA})` : ''}</div>
    </div>
    <div class="p-2.5 rounded-xl bg-zinc-950 border border-zinc-800">
      <div class="text-[10px] text-zinc-500 uppercase">{tr(lang, 'Статус', 'Status')}</div>
      <div class="text-sm font-black uppercase {runA.entry.valid ? 'text-emerald-400' : 'text-red-400'}">
        {runA.entry.status} {runA.entry.valid ? '✓' : '⚠️'}
      </div>
    </div>
  </div>

  {#if !runA.entry.valid && (runA.entry.invalid_reasons?.length ?? 0) > 0}
    <div class="px-3 py-2 rounded-xl bg-amber-500/10 border border-amber-500/30 text-amber-300 text-[11px]">
      <strong>{tr(lang, 'Причины невалида (A):', 'Invalid reasons (A):')}</strong> {runA.entry.invalid_reasons?.join('; ')}
    </div>
  {/if}

  <div class="grid grid-cols-1 lg:grid-cols-5 gap-4 items-start">
    <!-- Speed vs Distance Chart with Zoom, Pan & Gear Shift Lines -->
    <div class="lg:col-span-3 p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="text-[10px] text-zinc-400 uppercase">
          {tr(lang, `График: Скорость (${unit}) vs Дистанция (м)`, `Chart: Speed (${unit}) vs Distance (m)`)}
        </div>
        <div class="flex flex-wrap items-center gap-1 text-[10px]">
          {#if shiftsA.length > 0}
            <button
              onclick={() => (showShiftsA = !showShiftsA)}
              class="px-2 py-0.5 rounded border cursor-pointer font-semibold {showShiftsA
                ? 'bg-amber-500/20 border-amber-500/50 text-amber-300'
                : 'bg-zinc-900 border-zinc-800 text-zinc-500'}"
              title={tr(lang, 'Показать переключения передач', 'Toggle Gear Shifts')}
            >
              ⚙ {isCompare ? 'A ' : ''}({shiftsA.length})
            </button>
          {/if}
          {#if isCompare && shiftsB.length > 0}
            <button
              onclick={() => (showShiftsB = !showShiftsB)}
              class="px-2 py-0.5 rounded border cursor-pointer font-semibold {showShiftsB
                ? 'bg-sky-500/20 border-sky-500/50 text-sky-300'
                : 'bg-zinc-900 border-zinc-800 text-zinc-500'}"
              title={tr(lang, 'Показать переключения передач игрока B', 'Toggle Gear Shifts for B')}
            >
              ⚙ B ({shiftsB.length})
            </button>
          {/if}
          <button
            onclick={() => setZoomAt(zoom / 1.5, viewStart + viewSpan * 0.5)}
            disabled={zoom <= 1.01}
            class="px-2 py-0.5 rounded bg-zinc-900 border border-zinc-700 hover:bg-zinc-800 text-zinc-200 disabled:opacity-35 cursor-pointer font-bold"
          >
            −
          </button>
          <button
            onclick={() => {
              zoom = 1;
              panStart = 0;
            }}
            class="px-2 py-0.5 rounded bg-zinc-900 border border-zinc-700 hover:bg-zinc-800 text-zinc-300 cursor-pointer font-mono"
          >
            {zoom.toFixed(1)}×
          </button>
          <button
            onclick={() => setZoomAt(zoom * 1.5, viewStart + viewSpan * 0.5)}
            disabled={zoom >= 11.9}
            class="px-2 py-0.5 rounded bg-zinc-900 border border-zinc-700 hover:bg-zinc-800 text-zinc-200 disabled:opacity-35 cursor-pointer font-bold"
          >
            +
          </button>
        </div>
      </div>

      {#if sdA.length < 2 && sdB.length < 2}
        <div class="h-44 flex items-center justify-center text-zinc-500">
          {tr(lang, 'Нет точек маршрута для построения графика', 'No trail points to plot chart')}
        </div>
      {:else}
        <svg
          bind:this={svgEl}
          viewBox="0 0 {CW} {CH}"
          class="w-full h-auto select-none {zoom > 1.01 ? 'cursor-grab active:cursor-grabbing' : 'cursor-crosshair'}"
          onwheel={onChartWheel}
          onpointerdown={onChartPointerDown}
          onpointermove={onChartPointerMove}
          onpointerup={onChartPointerUp}
          onpointerleave={() => {
            panning = null;
            hoverDist = null;
          }}
        >
          <defs>
            <clipPath id="compare-chart-clip">
              <rect x={CPAD_L} y={CPAD_T} width={PLOT_W} height={PLOT_H} />
            </clipPath>
          </defs>

          {#each [0, 0.25, 0.5, 0.75, 1] as frac}
            <line
              x1={CPAD_L}
              y1={CPAD_T + PLOT_H - frac * PLOT_H}
              x2={CW - CPAD_R}
              y2={CPAD_T + PLOT_H - frac * PLOT_H}
              stroke="rgba(255,255,255,0.06)"
              stroke-width="1"
            />
            <text
              x={CPAD_L - 6}
              y={CPAD_T + PLOT_H + 3 - frac * PLOT_H}
              fill="#71717a"
              font-size="9"
              text-anchor="end"
              font-family="monospace"
            >
              {Math.round(maxSpeed * frac)}
            </text>
          {/each}

          {#each [0, 0.25, 0.5, 0.75, 1] as frac}
            <text
              x={CPAD_L + frac * PLOT_W}
              y={CH - 6}
              fill="#71717a"
              font-size="9"
              text-anchor="middle"
              font-family="monospace"
            >
              {Math.round(viewStart + frac * viewSpan)}{tr(lang, 'м', 'm')}
            </text>
          {/each}

          <g clip-path="url(#compare-chart-clip)">
            {#if showShiftsA}
              {#each shiftsA as sh}
                {#if sh.dist >= viewStart && sh.dist <= viewEnd}
                  <line
                    x1={distToX(sh.dist)}
                    y1={CPAD_T}
                    x2={distToX(sh.dist)}
                    y2={CPAD_T + PLOT_H}
                    stroke="rgba(251, 191, 36, 0.45)"
                    stroke-width="1.2"
                    stroke-dasharray="4 3"
                  />
                {/if}
              {/each}
            {/if}

            {#if isCompare && showShiftsB}
              {#each shiftsB as sh}
                {#if sh.dist >= viewStart && sh.dist <= viewEnd}
                  <line
                    x1={distToX(sh.dist)}
                    y1={CPAD_T}
                    x2={distToX(sh.dist)}
                    y2={CPAD_T + PLOT_H}
                    stroke="rgba(56, 189, 248, 0.45)"
                    stroke-width="1.2"
                    stroke-dasharray="2 3"
                  />
                {/if}
              {/each}
            {/if}

            {#if sdA.length >= 2}
              <path d={toChartPath(sdA)} fill="none" stroke="#fbbf24" stroke-width="2.3" />
            {/if}
            {#if isCompare && sdB.length >= 2}
              <path d={toChartPath(sdB)} fill="none" stroke="#38bdf8" stroke-width="2.2" stroke-dasharray="5 3" />
            {/if}

            {#if hoverDist != null && hoverDist >= viewStart && hoverDist <= viewEnd}
              <line
                x1={distToX(hoverDist)}
                y1={CPAD_T}
                x2={distToX(hoverDist)}
                y2={CPAD_T + PLOT_H}
                stroke="rgba(255,255,255,0.35)"
                stroke-width="1"
              />
              {#if hoverA}
                <circle cx={distToX(hoverDist)} cy={speedToY(hoverA.speed)} r="3.5" fill="#fbbf24" stroke="#09090b" stroke-width="1.2" />
              {/if}
              {#if hoverB}
                <circle cx={distToX(hoverDist)} cy={speedToY(hoverB.speed)} r="3.5" fill="#38bdf8" stroke="#09090b" stroke-width="1.2" />
              {/if}
            {/if}
          </g>

          {#if showShiftsA}
            {#each shiftsA as sh}
              {#if sh.dist >= viewStart && sh.dist <= viewEnd}
                <text
                  x={distToX(sh.dist)}
                  y={CPAD_T + PLOT_H + 12}
                  fill="#fbbf24"
                  font-size="8.5"
                  font-weight="700"
                  text-anchor="middle"
                  font-family="monospace"
                >
                  G{sh.toGear}
                </text>
              {/if}
            {/each}
          {/if}
          {#if isCompare && showShiftsB}
            {#each shiftsB as sh}
              {#if sh.dist >= viewStart && sh.dist <= viewEnd}
                <text
                  x={distToX(sh.dist)}
                  y={CPAD_T - 6}
                  fill="#38bdf8"
                  font-size="8.5"
                  font-weight="700"
                  text-anchor="middle"
                  font-family="monospace"
                >
                  G{sh.toGear}
                </text>
              {/if}
            {/each}
          {/if}
        </svg>

        <div class="flex flex-wrap items-center justify-between gap-2 text-[10px] font-mono text-zinc-400 px-1">
          {#if hoverDist != null && (hoverA || hoverB)}
            <div class="flex flex-wrap items-center gap-3">
              <span class="text-zinc-300">{Math.round(hoverDist)}{tr(lang, 'м', 'm')}</span>
              {#if hoverA}
                <span class="text-amber-300">
                  {isCompare ? 'A: ' : ''}{hoverA.speed.toFixed(1)} {unit}{hoverA.gear > 0 ? ` · G${hoverA.gear}` : ''}{hoverA.rpmPct > 0 ? ` · ${Math.round(hoverA.rpmPct)}%RPM` : ''}{hoverA.throttlePct > 0 || hoverA.brakePct > 0 ? ` · T${Math.round(hoverA.throttlePct)}% B${Math.round(hoverA.brakePct)}%` : ''}
                </span>
              {/if}
              {#if hoverB}
                <span class="text-sky-300">
                  B: {hoverB.speed.toFixed(1)} {unit}{hoverB.gear > 0 ? ` · G${hoverB.gear}` : ''}{hoverB.rpmPct > 0 ? ` · ${Math.round(hoverB.rpmPct)}%RPM` : ''}
                </span>
              {/if}
              {#if hoverA && hoverB}
                {@const dSpd = hoverA.speed - hoverB.speed}
                <span class={dSpd >= 0 ? 'text-emerald-400' : 'text-red-400'}>
                  Δ {dSpd >= 0 ? '+' : ''}{dSpd.toFixed(1)} {unit}
                </span>
              {/if}
            </div>
          {:else}
            <span class="text-zinc-500">
              {tr(lang, 'Колёсико мыши — масштаб · перетаскивание — сдвиг · линии G — переключения передач', 'Scroll wheel to zoom · drag to pan · G lines = gear shifts')}
            </span>
          {/if}
        </div>

        <!-- Synchronized Throttle / Brake / RPM Telemetry Strip -->
        {#if hasPedalsOrRpm}
          <div class="pt-1.5 border-t border-zinc-800/80 space-y-1">
            <div class="flex items-center justify-between text-[9px] font-mono text-zinc-500">
              <span>{tr(lang, 'ПЕДАЛИ И ОБОРОТЫ (0–100%)', 'PEDALS & RPM (0–100%)')}</span>
              <span class="flex items-center gap-2">
                <span class="text-emerald-400">■ {tr(lang, 'Газ', 'Throttle')}</span>
                <span class="text-red-400">■ {tr(lang, 'Тормоз', 'Brake')}</span>
                <span class="text-amber-400">■ RPM</span>
              </span>
            </div>
            <svg viewBox="0 0 {CW} 84" class="w-full h-auto select-none">
              <defs>
                <clipPath id="pedal-chart-clip">
                  <rect x={CPAD_L} y="4" width={PLOT_W} height="76" />
                </clipPath>
              </defs>
              {#each [0, 50, 100] as pct}
                <line
                  x1={CPAD_L}
                  y1={8 + 68 * (1 - pct / 100)}
                  x2={CW - CPAD_R}
                  y2={8 + 68 * (1 - pct / 100)}
                  stroke="rgba(255,255,255,0.05)"
                />
                <text x={CPAD_L - 6} y={11 + 68 * (1 - pct / 100)} fill="#71717a" font-size="8" text-anchor="end" font-family="monospace">
                  {pct}%
                </text>
              {/each}
              <g clip-path="url(#pedal-chart-clip)">
                {#if sdA.length >= 2}
                  <path d={toPctPath(sdA, (p) => p.throttlePct, 84)} fill="none" stroke="#34d399" stroke-width="1.8" />
                  <path d={toPctPath(sdA, (p) => p.brakePct, 84)} fill="none" stroke="#ef4444" stroke-width="1.8" />
                  <path d={toPctPath(sdA, (p) => p.rpmPct, 84)} fill="none" stroke="#fbbf24" stroke-width="1.3" stroke-opacity="0.75" />
                {/if}
                {#if isCompare && sdB.length >= 2}
                  <path d={toPctPath(sdB, (p) => p.throttlePct, 84)} fill="none" stroke="#34d399" stroke-width="1.4" stroke-dasharray="4 3" stroke-opacity="0.75" />
                  <path d={toPctPath(sdB, (p) => p.brakePct, 84)} fill="none" stroke="#ef4444" stroke-width="1.4" stroke-dasharray="4 3" stroke-opacity="0.75" />
                {/if}
                {#if hoverDist != null && hoverDist >= viewStart && hoverDist <= viewEnd}
                  <line x1={distToX(hoverDist)} y1="4" x2={distToX(hoverDist)} y2="80" stroke="rgba(255,255,255,0.35)" stroke-width="1" />
                {/if}
              </g>
            </svg>
          </div>
        {/if}
      {/if}
    </div>

    <!-- Trajectory Map -->
    <div class="lg:col-span-2 p-3 rounded-xl bg-zinc-950 border border-zinc-800">
      <div class="text-[10px] text-zinc-400 uppercase mb-1">
        {isCompare ? tr(lang, 'Наложение траекторий (A · B)', 'Trajectory Overlay (A · B)') : tr(lang, 'Карта скорости и траектории', 'Speed & Trajectory Map')}
      </div>
      {#if !isCompare && (runA.entry.trail?.length ?? 0) >= 2}
        <div class="flex justify-center">
          <TrailMap
            trail={runA.entry.trail ?? []}
            speedUnit={useMph ? 'mph' : 'kph'}
            width={300}
            height={210}
          />
        </div>
      {:else if !mapBounds}
        <div class="h-44 flex items-center justify-center text-zinc-500">{tr(lang, 'Нет данных траектории', 'No trajectory data')}</div>
      {:else}
        <svg viewBox="0 0 {MW} {MH}" class="w-full h-auto">
          <path d={toMapPath(runA.entry.trail ?? [])} fill="none" stroke="#fbbf24" stroke-width="3" stroke-linecap="round" stroke-opacity="0.9" />
          {#if runB}
            <path d={toMapPath(runB.entry.trail ?? [])} fill="none" stroke="#38bdf8" stroke-width="2.2" stroke-linecap="round" stroke-dasharray="5 3" stroke-opacity="0.9" />
          {/if}
        </svg>
      {/if}
    </div>
  </div>

  <!-- Full Telemetry Metrics Table -->
  {#if metricRows.length > 0}
    <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 overflow-x-auto">
      <div class="text-[10px] text-zinc-400 uppercase mb-2 font-bold">
        {tr(lang, 'Полная статистика и показатели', 'Full Telemetry & Performance Metrics')}
      </div>
      <table class="w-full text-xs tabular-nums">
        <thead class="text-zinc-500 border-b border-zinc-800">
          <tr class="text-left">
            <th class="py-1.5 pr-3">{tr(lang, 'Показатель', 'Metric')}</th>
            <th class="pr-3 text-amber-400">{isCompare ? `A: ${runA.entry.name}` : runA.entry.name}</th>
            {#if runB}
              <th class="pr-3 text-sky-400">B: {runB.entry.name}</th>
              <th class="text-right">{tr(lang, 'Разница (A vs B)', 'Delta (A vs B)')}</th>
            {/if}
          </tr>
        </thead>
        <tbody>
          {#each metricRows as row}
            <tr class="border-b border-zinc-800/50 last:border-b-0">
              <td class="py-1.5 pr-3 text-zinc-400">{row.label}</td>
              <td class="pr-3 font-mono font-bold text-zinc-100">{row.a}</td>
              {#if runB}
                <td class="pr-3 font-mono font-bold text-zinc-100">{row.b}</td>
                <td
                  class="text-right font-mono font-bold {row.aFaster == null
                    ? 'text-zinc-500'
                    : row.aFaster
                      ? 'text-emerald-400'
                      : 'text-red-400'}"
                >
                  {row.delta}
                </td>
              {/if}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}

  <!-- Per-Gear Breakdown -->
  {#if gearStatsA.length > 0 || (isCompare && gearStatsB.length > 0)}
    <div class="grid grid-cols-1 {isCompare && gearStatsB.length > 0 ? 'md:grid-cols-2' : ''} gap-3">
      {#if gearStatsA.length > 0}
        <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2">
          <div class="text-[10px] font-bold uppercase text-amber-400">
            ⚙️ {tr(lang, 'Использование передач', 'Gear Usage Breakdown')} {isCompare ? `(A: ${runA.entry.name})` : ''}
          </div>
          <div class="space-y-1.5 tabular-nums">
            {#each gearStatsA as g}
              <div class="space-y-0.5">
                <div class="flex items-center justify-between text-[11px] font-mono">
                  <span class="font-bold text-amber-300">G{g.gear}</span>
                  <span class="text-zinc-400">{g.minSpeed.toFixed(0)} → <strong class="text-zinc-100">{g.maxSpeed.toFixed(0)}</strong> {unit}</span>
                  <span class="text-zinc-300">{Math.round(g.distM)}{tr(lang, 'м', 'm')} ({g.pct.toFixed(0)}%)</span>
                </div>
                <div class="h-1.5 w-full bg-zinc-900 rounded-full overflow-hidden">
                  <div class="h-full bg-amber-400/80" style="width: {g.pct.toFixed(1)}%"></div>
                </div>
              </div>
            {/each}
          </div>
        </div>
      {/if}

      {#if isCompare && runB && gearStatsB.length > 0}
        <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2">
          <div class="text-[10px] font-bold uppercase text-sky-400">
            ⚙️ {tr(lang, 'Использование передач', 'Gear Usage Breakdown')} (B: {runB.entry.name})
          </div>
          <div class="space-y-1.5 tabular-nums">
            {#each gearStatsB as g}
              <div class="space-y-0.5">
                <div class="flex items-center justify-between text-[11px] font-mono">
                  <span class="font-bold text-sky-300">G{g.gear}</span>
                  <span class="text-zinc-400">{g.minSpeed.toFixed(0)} → <strong class="text-zinc-100">{g.maxSpeed.toFixed(0)}</strong> {unit}</span>
                  <span class="text-zinc-300">{Math.round(g.distM)}{tr(lang, 'м', 'm')} ({g.pct.toFixed(0)}%)</span>
                </div>
                <div class="h-1.5 w-full bg-zinc-900 rounded-full overflow-hidden">
                  <div class="h-full bg-sky-400/80" style="width: {g.pct.toFixed(1)}%"></div>
                </div>
              </div>
            {/each}
          </div>
        </div>
      {/if}
    </div>
  {/if}
</div>
