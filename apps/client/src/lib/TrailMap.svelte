<script lang="ts">
  import { formatSpeed, type TrailPoint } from './types';

  interface Props {
    trail: TrailPoint[];
    game?: string | null;
    speedUnit?: string | null;
    width?: number;
    height?: number;
  }

  let {
    trail = [],
    game = 'ATS',
    speedUnit = 'auto',
    width = 360,
    height = 220,
  }: Props = $props();

  const PAD = 22;
  const uid = Math.random().toString(36).slice(2, 8);

  /** Interpolate speed ratio t in [0..1] across Blue -> Green -> Amber -> Red */
  function speedColor(t: number): string {
    const c = Math.max(0, Math.min(1, t));
    const stops: [number, [number, number, number]][] = [
      [0.0, [56, 189, 248]],  // sky-400 (slow)
      [0.35, [34, 197, 94]],  // green-500 (mid)
      [0.7, [245, 158, 11]],  // amber-500 (fast)
      [1.0, [239, 68, 68]],   // red-500 (top speed)
    ];
    for (let i = 0; i < stops.length - 1; i++) {
      const [t0, rgb0] = stops[i];
      const [t1, rgb1] = stops[i + 1];
      if (c >= t0 && c <= t1) {
        const f = (c - t0) / (t1 - t0);
        const r = Math.round(rgb0[0] + (rgb1[0] - rgb0[0]) * f);
        const g = Math.round(rgb0[1] + (rgb1[1] - rgb0[1]) * f);
        const b = Math.round(rgb0[2] + (rgb1[2] - rgb0[2]) * f);
        return `rgb(${r},${g},${b})`;
      }
    }
    return 'rgb(239,68,68)';
  }

  let computed = $derived.by(() => {
    if (trail.length < 2) {
      return { segments: [], minSpd: 0, maxSpd: 1, spanM: 0, start: null, end: null };
    }
    let minX = Infinity, maxX = -Infinity, minZ = Infinity, maxZ = -Infinity;
    let minSpd = Infinity, maxSpd = -Infinity;

    for (const p of trail) {
      if (p.x < minX) minX = p.x;
      if (p.x > maxX) maxX = p.x;
      if (p.z < minZ) minZ = p.z;
      if (p.z > maxZ) maxZ = p.z;
      if (p.speed_kph < minSpd) minSpd = p.speed_kph;
      if (p.speed_kph > maxSpd) maxSpd = p.speed_kph;
    }

    const spanX = Math.max(maxX - minX, 30);
    const spanZ = Math.max(maxZ - minZ, 30);
    const scale = Math.min((width - PAD * 2) / spanX, (height - PAD * 2) / spanZ);
    const cx = (minX + maxX) * 0.5;
    const cz = (minZ + maxZ) * 0.5;
    const spdSpan = Math.max(maxSpd - minSpd, 10);

    const toScreen = (p: TrailPoint) => ({
      x: width * 0.5 + (p.x - cx) * scale,
      y: height * 0.5 + (p.z - cz) * scale,
      t: (p.speed_kph - minSpd) / spdSpan,
      spd: p.speed_kph,
    });

    const pts = trail.map(toScreen);
    const segments = [];
    for (let i = 0; i < pts.length - 1; i++) {
      const a = pts[i];
      const b = pts[i + 1];
      segments.push({
        id: `g-${uid}-${i}`,
        x1: a.x,
        y1: a.y,
        x2: b.x,
        y2: b.y,
        c1: speedColor(a.t),
        c2: speedColor(b.t),
      });
    }

    return {
      segments,
      minSpd,
      maxSpd,
      spanM: Math.round(Math.max(spanX, spanZ)),
      start: pts[0],
      end: pts[pts.length - 1],
    };
  });

  let minDisp = $derived(formatSpeed(computed.minSpd, game, speedUnit));
  let maxDisp = $derived(formatSpeed(computed.maxSpd, game, speedUnit));
</script>

{#if computed.segments.length > 0}
  <div class="rounded-xl bg-zinc-950 border border-zinc-800 p-2.5 space-y-2 inline-block">
    <svg {width} {height} viewBox="0 0 {width} {height}" class="block rounded-lg bg-zinc-950">
      <defs>
        {#each computed.segments as seg}
          <linearGradient
            id={seg.id}
            gradientUnits="userSpaceOnUse"
            x1={seg.x1}
            y1={seg.y1}
            x2={seg.x2}
            y2={seg.y2}
          >
            <stop offset="0%" stop-color={seg.c1} />
            <stop offset="100%" stop-color={seg.c2} />
          </linearGradient>
        {/each}
      </defs>

      <!-- Subtle grid -->
      <line x1={width / 2} y1="0" x2={width / 2} y2={height} stroke="#1f1f23" stroke-width="1" />
      <line x1="0" y1={height / 2} x2={width} y2={height / 2} stroke="#1f1f23" stroke-width="1" />

      <!-- Gradient speed trail -->
      {#each computed.segments as seg}
        <line
          x1={seg.x1}
          y1={seg.y1}
          x2={seg.x2}
          y2={seg.y2}
          stroke="url(#{seg.id})"
          stroke-width="4"
          stroke-linecap="round"
        />
      {/each}

      <!-- Start & Finish markers -->
      {#if computed.start}
        <circle cx={computed.start.x} cy={computed.start.y} r="6" fill="#22c55e" stroke="#09090b" stroke-width="1.5" />
        <text x={computed.start.x} y={computed.start.y + 3} text-anchor="middle" fill="#09090b" font-size="8" font-weight="900">S</text>
      {/if}
      {#if computed.end}
        <circle cx={computed.end.x} cy={computed.end.y} r="6" fill="#ef4444" stroke="#09090b" stroke-width="1.5" />
        <text x={computed.end.x} y={computed.end.y + 3} text-anchor="middle" fill="#ffffff" font-size="8" font-weight="900">F</text>
      {/if}

      <text x="6" y={height - 6} fill="#71717a" font-size="9" font-family="monospace">
        {computed.spanM}m · N↑
      </text>
    </svg>

    <!-- Speed Gradient Legend -->
    <div class="flex items-center gap-2 text-[10px] text-zinc-400 font-mono">
      <span>{Math.round(minDisp.value)} {minDisp.unit}</span>
      <div
        class="flex-1 h-2 rounded-full"
        style="background: linear-gradient(90deg, #38bdf8 0%, #22c55e 35%, #f59e0b 70%, #ef4444 100%);"
      ></div>
      <span class="text-red-400 font-bold">{Math.round(maxDisp.value)} {maxDisp.unit}</span>
    </div>
  </div>
{/if}
