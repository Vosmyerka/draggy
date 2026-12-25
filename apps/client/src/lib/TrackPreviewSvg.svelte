<script lang="ts">
  import type { TrackConfig } from './types';

  let {
    track,
    size = 46,
  }: {
    track: TrackConfig;
    size?: number;
  } = $props();

  const computed = $derived.by(() => {
    const pts: Array<{ x: number; z: number }> = [];
    if (track.start_zone) {
      pts.push({ x: track.start_zone.center.x, z: track.start_zone.center.z });
    }
    for (const g of track.gates ?? []) {
      pts.push({ x: (g.a.x + g.b.x) * 0.5, z: (g.a.z + g.b.z) * 0.5 });
    }
    if (pts.length === 0) return { path: '', start: null, finish: null };

    let minX = Infinity, maxX = -Infinity, minZ = Infinity, maxZ = -Infinity;
    for (const p of pts) {
      if (p.x < minX) minX = p.x;
      if (p.x > maxX) maxX = p.x;
      if (p.z < minZ) minZ = p.z;
      if (p.z > maxZ) maxZ = p.z;
    }
    const span = Math.max(maxX - minX, maxZ - minZ, 20);
    const cx = (minX + maxX) * 0.5;
    const cz = (minZ + maxZ) * 0.5;
    const pad = 7;
    const scale = (size - pad * 2) / span;
    const mapped = pts.map((p) => ({
      x: size * 0.5 + (p.x - cx) * scale,
      y: size * 0.5 + (p.z - cz) * scale,
    }));

    let path = mapped.map((p, i) => `${i === 0 ? 'M' : 'L'}${p.x.toFixed(1)},${p.y.toFixed(1)}`).join(' ');
    if (track.mode === 'circuit' && mapped.length >= 3) {
      path += ' Z';
    }
    return {
      path,
      start: mapped[0],
      finish: mapped[mapped.length - 1],
    };
  });
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 {size} {size}"
  class="shrink-0 rounded-lg bg-zinc-900/90 border border-zinc-800"
>
  {#if computed.path}
    <path
      d={computed.path}
      fill="none"
      stroke={track.mode === 'drag' ? '#fbbf24' : '#38bdf8'}
      stroke-width="2.4"
      stroke-linecap="round"
      stroke-linejoin="round"
    />
    {#if computed.start}
      <circle cx={computed.start.x} cy={computed.start.y} r="3" fill="#34d399" />
    {/if}
    {#if computed.finish && track.mode === 'drag'}
      <circle cx={computed.finish.x} cy={computed.finish.y} r="3" fill="#f87171" />
    {/if}
  {:else}
    <text x={size / 2} y={size / 2 + 3} text-anchor="middle" fill="#52525b" font-size="9">?</text>
  {/if}
</svg>
