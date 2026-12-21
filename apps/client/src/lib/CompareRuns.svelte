<script lang="ts">
  import type { FinalEntry, TrailPoint } from './types';
  import { formatMs } from './types';
  import { tr, type Lang } from './i18n';

  export interface CompareRunItem {
    id: string;
    trackName: string;
    finishedAt: string;
    entry: FinalEntry;
  }

  let {
    runA,
    runB,
    useMph = false,
    lang = 'ru',
  }: {
    runA: CompareRunItem;
    runB: CompareRunItem;
    useMph?: boolean;
    lang?: Lang;
  } = $props();

  const unit = $derived(useMph ? 'MPH' : 'KM/H');
  const conv = (kph: number) => (useMph ? kph * 0.621371 : kph);

  interface SpeedDistPoint {
    dist: number;
    speed: number;
    gear: number;
  }

  interface GearShiftMarker {
    dist: number;
    fromGear: number;
    toGear: number;
  }

  function buildSpeedDist(trail: TrailPoint[]): SpeedDistPoint[] {
    const out: SpeedDistPoint[] = [];
    let d = 0;
    for (let i = 0; i < trail.length; i++) {
      if (i > 0) {
        d += Math.hypot(trail[i].x - trail[i - 1].x, trail[i].z - trail[i - 1].z);
      }
      out.push({ dist: d, speed: conv(trail[i].speed_kph), gear: trail[i].gear ?? 0 });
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
      if (p.gear !== prevGear && p.dist - lastShiftDist >= 4) {
        shifts.push({ dist: p.dist, fromGear: prevGear, toGear: p.gear });
        lastShiftDist = p.dist;
        prevGear = p.gear;
      }
    }
    return shifts;
  }

  function sampleAtDist(pts: SpeedDistPoint[], dist: number): SpeedDistPoint | null {
    if (pts.length === 0) return null;
    if (dist <= pts[0].dist) return pts[0];
    if (dist >= pts[pts.length - 1].dist) return pts[pts.length - 1];
    // Binary search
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
    };
  }

  const sdA = $derived(buildSpeedDist(runA.entry.trail ?? []));
  const sdB = $derived(buildSpeedDist(runB.entry.trail ?? []));
  const shiftsA = $derived(extractGearShifts(sdA));
  const shiftsB = $derived(extractGearShifts(sdB));

  const maxDist = $derived(
    Math.max(
      sdA.length ? sdA[sdA.length - 1].dist : 100,
      sdB.length ? sdB[sdB.length - 1].dist : 100,
      50,
    ),
  );
  const maxSpeed = $derived(
    Math.max(
      ...sdA.map((p) => p.speed),
      ...sdB.map((p) => p.speed),
      40,
    ),
  );

  // Interactive Zoom & Pan state (distance window [viewStart, viewEnd])
  let zoom = $state(1);
  let panStart = $state(0);
  let showShiftsA = $state(true);
  let showShiftsB = $state(true);
  let hoverDist = $state<number | null>(null);
  let panning = $state<{ startClientX: number; origPanStart: number } | null>(null);
  let svgEl = $state<SVGSVGElement | null>(null);

  // Reset zoom when runs change
  $effect(() => {
    void runA.id;
    void runB.id;
    zoom = 1;
    panStart = 0;
    hoverDist = null;
  });

  const viewSpan = $derived(maxDist / zoom);
  const viewStart = $derived(Math.max(0, Math.min(maxDist - viewSpan, panStart)));
  const viewEnd = $derived(viewStart + viewSpan);

  // SVG Speed vs Distance chart dimensions
  const CW = 600;
  const CH = 225;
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
  const hoverB = $derived(hoverDist != null ? sampleAtDist(sdB, hoverDist) : null);

  // Combined Map Bounds
  const mapBounds = $derived.by(() => {
    const all = [...(runA.entry.trail ?? []), ...(runB.entry.trail ?? [])];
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
  const timeB = $derived(runB.entry.total_ms ?? runB.entry.best_lap_ms ?? null);
  const deltaMs = $derived(timeA != null && timeB != null ? timeA - timeB : null);
  const peakA = $derived(
    sdA.length
      ? Math.max(...sdA.map((p) => p.speed))
      : runA.entry.drag_metrics
        ? conv(runA.entry.drag_metrics.max_speed_kph)
        : 0,
  );
  const peakB = $derived(
    sdB.length
      ? Math.max(...sdB.map((p) => p.speed))
      : runB.entry.drag_metrics
        ? conv(runB.entry.drag_metrics.max_speed_kph)
        : 0,
  );

  const metricRows = $derived.by(() => {
    const dmA = runA.entry.drag_metrics;
    const dmB = runB.entry.drag_metrics;
    const rows: Array<{
      label: string;
      a: string;
      b: string;
      delta: string;
      aFaster?: boolean | null;
    }> = [];

    const addMsRow = (label: string, vA?: number | null, vB?: number | null) => {
      if (vA == null && vB == null) return;
      const d = vA != null && vB != null ? vA - vB : null;
      rows.push({
        label,
        a: formatMs(vA),
        b: formatMs(vB),
        delta: d != null ? `${d <= 0 ? '-' : '+'}${(Math.abs(d) / 1000).toFixed(3)}s` : '—',
        aFaster: d != null ? d <= 0 : null,
      });
    };

    addMsRow(tr(lang, 'Итоговое время', 'Total Time'), timeA, timeB);
    addMsRow(
      useMph ? '0–60 MPH' : '0–100 KM/H',
      useMph ? dmA?.zero_to_60_mph_ms : dmA?.zero_to_100_kph_ms,
      useMph ? dmB?.zero_to_60_mph_ms : dmB?.zero_to_100_kph_ms,
    );
    addMsRow('60 ft', dmA?.sixty_ft_ms, dmB?.sixty_ft_ms);
    addMsRow('1/8 mi', dmA?.eighth_mile_ms, dmB?.eighth_mile_ms);
    addMsRow('1/4 mi (402m)', dmA?.quarter_mile_ms, dmB?.quarter_mile_ms);
    addMsRow(tr(lang, 'Реакция', 'Reaction'), dmA?.reaction_ms, dmB?.reaction_ms);
    addMsRow(tr(lang, 'Лучший круг', 'Best Lap'), runA.entry.best_lap_ms, runB.entry.best_lap_ms);

    if (peakA > 0 || peakB > 0) {
      const ds = peakA - peakB;
      rows.push({
        label: tr(lang, `Макс. скорость (${unit})`, `Max Speed (${unit})`),
        a: peakA > 0 ? `${peakA.toFixed(1)}` : '—',
        b: peakB > 0 ? `${peakB.toFixed(1)}` : '—',
        delta: peakA > 0 && peakB > 0 ? `${ds >= 0 ? '+' : ''}${ds.toFixed(1)}` : '—',
        aFaster: peakA > 0 && peakB > 0 ? ds >= 0 : null,
      });
    }
    return rows;
  });
</script>

<div class="p-4 rounded-2xl bg-zinc-900/80 border border-zinc-800 space-y-4 text-xs">
  <div class="flex flex-wrap items-center justify-between gap-3">
    <div class="flex items-center gap-4">
      <div class="flex items-center gap-2">
        <span class="w-3 h-3 rounded-full bg-amber-400"></span>
        <div>
          <div class="font-bold text-amber-400">A: {runA.entry.name}</div>
          <div class="text-[10px] text-zinc-400">
            {runA.trackName} {runA.entry.vehicle_name ? `· ${runA.entry.vehicle_name}` : ''} · {formatMs(timeA)} · max {peakA.toFixed(0)} {unit}
          </div>
        </div>
      </div>
      <div class="flex items-center gap-2">
        <span class="w-3 h-3 rounded-full bg-sky-400"></span>
        <div>
          <div class="font-bold text-sky-400">B: {runB.entry.name}</div>
          <div class="text-[10px] text-zinc-400">
            {runB.trackName} {runB.entry.vehicle_name ? `· ${runB.entry.vehicle_name}` : ''} · {formatMs(timeB)} · max {peakB.toFixed(0)} {unit}
          </div>
        </div>
      </div>
    </div>

    {#if deltaMs != null}
      <div class="px-3 py-1.5 rounded-xl font-mono font-bold {deltaMs <= 0 ? 'bg-emerald-500/15 text-emerald-400' : 'bg-red-500/15 text-red-400'}">
        A vs B: {deltaMs <= 0 ? '-' : '+'}{(Math.abs(deltaMs) / 1000).toFixed(3)}s
      </div>
    {/if}
  </div>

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
              title={tr(lang, 'Показать переключения передач игрока A', 'Toggle Gear Shifts for A')}
            >
              ⚙ A ({shiftsA.length})
            </button>
          {/if}
          {#if shiftsB.length > 0}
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
            title={tr(lang, 'Отдалить', 'Zoom out')}
          >
            −
          </button>
          <button
            onclick={() => {
              zoom = 1;
              panStart = 0;
            }}
            class="px-2 py-0.5 rounded bg-zinc-900 border border-zinc-700 hover:bg-zinc-800 text-zinc-300 cursor-pointer font-mono"
            title={tr(lang, 'Сбросить масштаб', 'Reset zoom')}
          >
            {zoom.toFixed(1)}×
          </button>
          <button
            onclick={() => setZoomAt(zoom * 1.5, viewStart + viewSpan * 0.5)}
            disabled={zoom >= 11.9}
            class="px-2 py-0.5 rounded bg-zinc-900 border border-zinc-700 hover:bg-zinc-800 text-zinc-200 disabled:opacity-35 cursor-pointer font-bold"
            title={tr(lang, 'Приблизить (или колёсиком мыши)', 'Zoom in (or scroll wheel)')}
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

          <!-- Horizontal grid lines -->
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

          <!-- Distance axis labels (adapts dynamically to zoomed range) -->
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

          <!-- Clipped curves & gear shift vertical lines -->
          <g clip-path="url(#compare-chart-clip)">
            <!-- Gear shift vertical dashed lines for A (amber) -->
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

            <!-- Gear shift vertical dashed lines for B (sky) -->
            {#if showShiftsB}
              {#each shiftsB as sh}
                {#if sh.dist >= viewStart && sh.dist <= viewEnd}
                  <line
                    x1={distToX(sh.dist)}
                    y1={CPAD_T}
                    x2={distToX(sh.dist)}
                    y2={CPAD_T + PLOT_H}
                    stroke="rgba(56, 189, 248, 0.42)"
                    stroke-width="1.2"
                    stroke-dasharray="2 3"
                  />
                {/if}
              {/each}
            {/if}

            {#if sdA.length >= 2}
              <path d={toChartPath(sdA)} fill="none" stroke="#fbbf24" stroke-width="2.3" />
            {/if}
            {#if sdB.length >= 2}
              <path d={toChartPath(sdB)} fill="none" stroke="#38bdf8" stroke-width="2.2" stroke-dasharray="5 3" />
            {/if}

            <!-- Hover crosshair -->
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

          <!-- Gear shift labels outside clip so text is crisp -->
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
          {#if showShiftsB}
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

        <!-- Live hover readout / zoom hint -->
        <div class="flex flex-wrap items-center justify-between gap-2 text-[10px] font-mono text-zinc-400 px-1">
          {#if hoverDist != null && (hoverA || hoverB)}
            <div class="flex flex-wrap items-center gap-3">
              <span class="text-zinc-300">{Math.round(hoverDist)}{tr(lang, 'м', 'm')}</span>
              {#if hoverA}
                <span class="text-amber-300">
                  A: {hoverA.speed.toFixed(1)} {unit}{hoverA.gear > 0 ? ` · G${hoverA.gear}` : ''}
                </span>
              {/if}
              {#if hoverB}
                <span class="text-sky-300">
                  B: {hoverB.speed.toFixed(1)} {unit}{hoverB.gear > 0 ? ` · G${hoverB.gear}` : ''}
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
      {/if}
    </div>

    <!-- Overlaid Trajectory Map -->
    <div class="lg:col-span-2 p-3 rounded-xl bg-zinc-950 border border-zinc-800">
      <div class="text-[10px] text-zinc-400 uppercase mb-1">{tr(lang, 'Наложение траекторий (A · B)', 'Trajectory Overlay (A · B)')}</div>
      {#if !mapBounds}
        <div class="h-44 flex items-center justify-center text-zinc-500">{tr(lang, 'Нет данных траектории', 'No trajectory data')}</div>
      {:else}
        <svg viewBox="0 0 {MW} {MH}" class="w-full h-auto">
          <path d={toMapPath(runA.entry.trail ?? [])} fill="none" stroke="#fbbf24" stroke-width="3" stroke-linecap="round" stroke-opacity="0.9" />
          <path d={toMapPath(runB.entry.trail ?? [])} fill="none" stroke="#38bdf8" stroke-width="2.2" stroke-linecap="round" stroke-dasharray="5 3" stroke-opacity="0.9" />
        </svg>
      {/if}
    </div>
  </div>

  {#if metricRows.length > 0}
    <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 overflow-x-auto">
      <table class="w-full text-xs tabular-nums">
        <thead class="text-zinc-500 border-b border-zinc-800">
          <tr class="text-left">
            <th class="py-1.5 pr-3">{tr(lang, 'Показатель', 'Metric')}</th>
            <th class="pr-3 text-amber-400">A: {runA.entry.name}</th>
            <th class="pr-3 text-sky-400">B: {runB.entry.name}</th>
            <th class="text-right">{tr(lang, 'Разница (A vs B)', 'Delta (A vs B)')}</th>
          </tr>
        </thead>
        <tbody>
          {#each metricRows as row}
            <tr class="border-b border-zinc-800/50 last:border-b-0">
              <td class="py-1.5 pr-3 text-zinc-400">{row.label}</td>
              <td class="pr-3 font-mono font-bold text-zinc-100">{row.a}</td>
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
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</div>
