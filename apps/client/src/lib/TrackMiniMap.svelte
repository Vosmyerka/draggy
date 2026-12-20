<script lang="ts">
  import type { Gate2D, StandingEntry, Vec2 } from './types';

  interface Props {
    gates: Gate2D[];
    startZone?: { center: Vec2; radius_m: number } | null;
    truckX: number;
    truckZ: number;
    headingRad: number;
    showTruck?: boolean;
    opponents?: StandingEntry[];
    ghostPos?: Vec2 | null;
    mode?: string | null;
    size?: number;
    compact?: boolean;
  }

  let {
    gates = [],
    startZone = null,
    truckX = 0,
    truckZ = 0,
    headingRad = 0,
    showTruck = true,
    opponents = [],
    ghostPos = null,
    mode = 'circuit',
    size = 180,
    compact = false,
  }: Props = $props();

  const OPP_COLORS = ['#38bdf8', '#a78bfa', '#f472b6', '#4ade80', '#fb923c', '#2dd4bf'];

  const PAD = 16;

  // Compute bounding box of all gates, startZone, and (only when connected) truck position
  let bounds = $derived.by(() => {
    const hasTrack = gates.length > 0 || startZone != null;
    const includeTruck = showTruck || !hasTrack;

    let minX = includeTruck ? truckX : Infinity;
    let maxX = includeTruck ? truckX : -Infinity;
    let minZ = includeTruck ? truckZ : Infinity;
    let maxZ = includeTruck ? truckZ : -Infinity;

    for (const g of gates) {
      minX = Math.min(minX, g.a.x, g.b.x);
      maxX = Math.max(maxX, g.a.x, g.b.x);
      minZ = Math.min(minZ, g.a.z, g.b.z);
      maxZ = Math.max(maxZ, g.a.z, g.b.z);
    }
    if (startZone) {
      minX = Math.min(minX, startZone.center.x - startZone.radius_m);
      maxX = Math.max(maxX, startZone.center.x + startZone.radius_m);
      minZ = Math.min(minZ, startZone.center.z - startZone.radius_m);
      maxZ = Math.max(maxZ, startZone.center.z + startZone.radius_m);
    }
    if (!Number.isFinite(minX)) {
      minX = 0; maxX = 0; minZ = 0; maxZ = 0;
    }

    const span = Math.max(maxX - minX, maxZ - minZ, 80);
    const cx = (minX + maxX) * 0.5;
    const cz = (minZ + maxZ) * 0.5;
    const scale = (size - PAD * 2) / span;
    return { cx, cz, scale, span };
  });

  function px(x: number): number {
    return size * 0.5 + (x - bounds.cx) * bounds.scale;
  }

  function pz(z: number): number {
    // In SCS Prism3D, -Z is North (up on screen), +Z is South (down on screen)
    return size * 0.5 + (z - bounds.cz) * bounds.scale;
  }

  // Track polyline connecting gate centers
  let pathPoints = $derived.by(() => {
    if (gates.length < 2) return '';
    const pts = gates.map((g) => {
      const mx = (g.a.x + g.b.x) * 0.5;
      const mz = (g.a.z + g.b.z) * 0.5;
      return `${px(mx).toFixed(1)},${pz(mz).toFixed(1)}`;
    });
    if (mode === 'circuit' && gates.length >= 2) {
      pts.push(pts[0]);
    }
    return pts.join(' ');
  });

  // Truck arrow polygon in screen space
  let truckArrow = $derived.by(() => {
    const cx = px(truckX);
    const cy = pz(truckZ);
    // forward_xz(h) = (-sin(h), -cos(h))
    const fx = -Math.sin(headingRad);
    const fz = -Math.cos(headingRad);
    const rx = -fz;
    const rz = fx;
    const tip = `${(cx + fx * 8).toFixed(1)},${(cy + fz * 8).toFixed(1)}`;
    const left = `${(cx - fx * 5 - rx * 4.5).toFixed(1)},${(cy - fz * 5 - rz * 4.5).toFixed(1)}`;
    const right = `${(cx - fx * 5 + rx * 4.5).toFixed(1)},${(cy - fz * 5 + rz * 4.5).toFixed(1)}`;
    return `${tip} ${left} ${right}`;
  });
</script>

<div
  class="rounded-xl bg-zinc-950/85 border border-zinc-800/90 overflow-hidden select-none flex flex-col items-center justify-center"
  style="width: {size}px; height: {size}px;"
>
  <svg width={size} height={size} viewBox="0 0 {size} {size}">
    <!-- Subtle grid crosshair -->
    <line x1={size / 2} y1="0" x2={size / 2} y2={size} stroke="#27272a" stroke-width="0.7" />
    <line x1="0" y1={size / 2} x2={size} y2={size / 2} stroke="#27272a" stroke-width="0.7" />

    <!-- Track loop/path -->
    {#if pathPoints}
      <polyline
        points={pathPoints}
        fill="none"
        stroke="#52525b"
        stroke-width="2"
        stroke-dasharray="4 3"
      />
    {/if}

    <!-- Drag start zone -->
    {#if startZone}
      <circle
        cx={px(startZone.center.x)}
        cy={pz(startZone.center.z)}
        r={Math.max(4, startZone.radius_m * bounds.scale)}
        fill="rgba(56, 189, 248, 0.18)"
        stroke="#38bdf8"
        stroke-width="1.5"
      />
    {/if}

    <!-- Gates (2D line segments + direction ticks) -->
    {#each gates as g}
      {@const x1 = px(g.a.x)}
      {@const y1 = pz(g.a.z)}
      {@const x2 = px(g.b.x)}
      {@const y2 = pz(g.b.z)}
      {@const mx = (x1 + x2) * 0.5}
      {@const my = (y1 + y2) * 0.5}
      {@const color = g.kind === 'start_finish' ? '#34d399' : g.kind === 'finish' ? '#f87171' : '#fbbf24'}
      <!-- Gate line segment (minimum visible length 12px so it's always readable even on huge tracks) -->
      {@const dx = x2 - x1}
      {@const dy = y2 - y1}
      {@const segLen = Math.hypot(dx, dy)}
      {@const ux = segLen > 0.1 ? dx / segLen : 1}
      {@const uy = segLen > 0.1 ? dy / segLen : 0}
      {@const halfDraw = Math.max(segLen * 0.5, 7)}
      <line
        x1={mx - ux * halfDraw}
        y1={my - uy * halfDraw}
        x2={mx + ux * halfDraw}
        y2={my + uy * halfDraw}
        stroke={color}
        stroke-width="3"
        stroke-linecap="round"
      />
      <!-- Direction tick showing valid forward crossing normal -->
      <line
        x1={mx}
        y1={my}
        x2={mx + g.normal.x * 10}
        y2={my + g.normal.z * 10}
        stroke={color}
        stroke-width="1.5"
      />
      {#if !compact}
        <text
          x={mx + 6}
          y={my - 6}
          fill={color}
          font-size="9"
          font-weight="700"
        >
          {g.kind === 'start_finish' ? 'S/F' : g.kind === 'finish' ? 'FIN' : `G${g.index}`}
        </text>
      {/if}
    {/each}

    <!-- Live Opponents on Track -->
    {#each opponents as opp, i}
      {#if (opp.pos_x ?? 0) !== 0 || (opp.pos_z ?? 0) !== 0}
        {@const ox = px(opp.pos_x ?? 0)}
        {@const oy = pz(opp.pos_z ?? 0)}
        {@const oc = OPP_COLORS[i % OPP_COLORS.length]}
        <circle cx={ox} cy={oy} r="4" fill={oc} stroke="#09090b" stroke-width="1.2" />
        <text x={ox + 5} y={oy + 3} fill={oc} font-size="8" font-weight="700">
          {opp.name.slice(0, 6)}
        </text>
      {/if}
    {/each}

    <!-- Live PB Ghost Dot (translucent violet-white marker) -->
    {#if ghostPos}
      <circle
        cx={px(ghostPos.x)}
        cy={pz(ghostPos.z)}
        r="5"
        fill="rgba(192, 132, 252, 0.78)"
        stroke="#ffffff"
        stroke-width="1.3"
      />
      <text
        x={px(ghostPos.x) + 6}
        y={pz(ghostPos.z) + 3}
        fill="#d8b4fe"
        font-size="8"
        font-weight="700"
      >
        PB
      </text>
    {/if}

    <!-- Live Truck Arrow (only when telemetry is connected) -->
    {#if showTruck}
      <polygon points={truckArrow} fill="#f59e0b" stroke="#ffffff" stroke-width="1.2" />
    {/if}

    <!-- Scale label -->
    <text x="6" y={size - 6} fill="#71717a" font-size="8" font-family="monospace">
      {Math.round(bounds.span)}m · N↑
    </text>
  </svg>
</div>
