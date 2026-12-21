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

  function buildSpeedDist(trail: TrailPoint[]): Array<{ dist: number; speed: number }> {
    const out: Array<{ dist: number; speed: number }> = [];
    let d = 0;
    for (let i = 0; i < trail.length; i++) {
      if (i > 0) {
        d += Math.hypot(trail[i].x - trail[i - 1].x, trail[i].z - trail[i - 1].z);
      }
      out.push({ dist: d, speed: conv(trail[i].speed_kph) });
    }
    return out;
  }

  const sdA = $derived(buildSpeedDist(runA.entry.trail ?? []));
  const sdB = $derived(buildSpeedDist(runB.entry.trail ?? []));

  const maxDist = $derived(
    Math.max(
      sdA.length ? sdA[sdA.length - 1].dist : 100,
      sdB.length ? sdB[sdB.length - 1].dist : 100,
      50
    )
  );
  const maxSpeed = $derived(
    Math.max(
      ...sdA.map((p) => p.speed),
      ...sdB.map((p) => p.speed),
      40
    )
  );

  // SVG Speed vs Distance chart dimensions
  const CW = 560;
  const CH = 190;
  const CPAD = 34;

  function toChartPath(pts: Array<{ dist: number; speed: number }>): string {
    if (pts.length < 2) return '';
    return pts
      .map((p, i) => {
        const x = CPAD + (p.dist / maxDist) * (CW - CPAD - 14);
        const y = CH - 24 - (p.speed / maxSpeed) * (CH - 40);
        return `${i === 0 ? 'M' : 'L'}${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(' ');
  }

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
  const peakA = $derived(sdA.length ? Math.max(...sdA.map((p) => p.speed)) : 0);
  const peakB = $derived(sdB.length ? Math.max(...sdB.map((p) => p.speed)) : 0);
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

  <div class="grid grid-cols-1 lg:grid-cols-5 gap-4 items-center">
    <!-- Speed vs Distance Chart -->
    <div class="lg:col-span-3 p-3 rounded-xl bg-zinc-950 border border-zinc-800">
      <div class="text-[10px] text-zinc-400 uppercase mb-1">
        {tr(lang, `График: Скорость (${unit}) vs Дистанция (м)`, `Chart: Speed (${unit}) vs Distance (m)`)}
      </div>
      {#if sdA.length < 2 && sdB.length < 2}
        <div class="h-44 flex items-center justify-center text-zinc-500">
          {tr(lang, 'Нет точек маршрута для построения графика', 'No trail points to plot chart')}
        </div>
      {:else}
        <svg viewBox="0 0 {CW} {CH}" class="w-full h-auto">
          <!-- Horizontal grid lines -->
          {#each [0, 0.25, 0.5, 0.75, 1] as frac}
            <line
              x1={CPAD}
              y1={CH - 24 - frac * (CH - 40)}
              x2={CW - 14}
              y2={CH - 24 - frac * (CH - 40)}
              stroke="rgba(255,255,255,0.06)"
              stroke-width="1"
            />
            <text
              x={CPAD - 5}
              y={CH - 21 - frac * (CH - 40)}
              fill="#71717a"
              font-size="9"
              text-anchor="end"
              font-family="monospace"
            >
              {Math.round(maxSpeed * frac)}
            </text>
          {/each}
          <!-- Distance axis labels -->
          {#each [0, 0.25, 0.5, 0.75, 1] as frac}
            <text
              x={CPAD + frac * (CW - CPAD - 14)}
              y={CH - 8}
              fill="#71717a"
              font-size="9"
              text-anchor="middle"
              font-family="monospace"
            >
              {Math.round(maxDist * frac)}{tr(lang, 'м', 'm')}
            </text>
          {/each}

          {#if sdA.length >= 2}
            <path d={toChartPath(sdA)} fill="none" stroke="#fbbf24" stroke-width="2.2" />
          {/if}
          {#if sdB.length >= 2}
            <path d={toChartPath(sdB)} fill="none" stroke="#38bdf8" stroke-width="2.2" stroke-dasharray="5 3" />
          {/if}
        </svg>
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
</div>
