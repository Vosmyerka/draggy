<script lang="ts">
  import { tr, type Lang } from './i18n';

  let {
    hudScale = 1.0,
    hudOpacity = 0.9,
    hudCompact = false,
    hudShiftLights = true,
    minimapRotate = false,
    lightsStyle = 'f1',
    speedUnit = 'kph',
    lang = 'ru',
  }: {
    hudScale: number;
    hudOpacity: number;
    hudCompact: boolean;
    hudShiftLights?: boolean;
    minimapRotate: boolean;
    lightsStyle: 'f1' | 'drag_tree';
    speedUnit: string;
    lang: Lang;
  } = $props();

  const unitLabel = $derived(speedUnit === 'mph' ? 'MPH' : 'KM/H');
</script>

<div class="p-4 rounded-2xl bg-zinc-900/75 border border-zinc-800 space-y-2.5 text-xs">
  <div class="flex items-center justify-between">
    <span class="font-bold text-zinc-200">
      👁 {tr(lang, 'Живой предпросмотр HUD', 'Live HUD Preview')}
    </span>
    <span class="text-[10px] font-mono text-zinc-400">
      {Math.round(hudScale * 100)}% · {Math.round(hudOpacity * 100)}% · {hudCompact ? 'Compact' : 'Full'} · {minimapRotate ? 'HDG' : 'N↑'}
    </span>
  </div>

  <!-- Mini 16:9 simulated cockpit screen -->
  <div
    class="relative w-full aspect-[16/7] rounded-xl overflow-hidden border border-zinc-800 bg-gradient-to-b from-sky-950/60 via-zinc-900 to-zinc-950 select-none"
  >
    <!-- Horizon road hint -->
    <div class="absolute inset-x-0 bottom-0 h-1/2 bg-gradient-to-t from-zinc-950/95 via-zinc-900/70 to-transparent"></div>

    <!-- Live Timing preview (top-left) -->
    <div
      style="opacity: {hudOpacity}; transform: scale({Math.min(1.05, hudScale * 0.78)}); transform-origin: top left;"
      class="absolute top-2.5 left-2.5 w-48 rounded-lg bg-zinc-950/90 border border-zinc-700/80 p-2 space-y-1"
    >
      <div class="flex justify-between text-[8px] font-bold text-amber-400 border-b border-zinc-800 pb-0.5">
        <span>LIVE TIMING · DRAG01</span>
        <span class="text-zinc-400">LAP 1/3</span>
      </div>
      <div class="flex items-center justify-between px-1.5 py-0.5 rounded bg-amber-500/20 border-l-2 border-amber-400 text-[9px]">
        <span class="font-bold text-amber-200">1 You</span>
        <span class="font-mono text-amber-300">LEADER</span>
      </div>
      <div class="flex items-center justify-between px-1.5 py-0.5 rounded bg-zinc-900 border-l-2 border-slate-300 text-[9px]">
        <span class="text-zinc-200">2 Rival</span>
        <span class="font-mono text-zinc-400">+0.420</span>
      </div>
    </div>

    <!-- Lights preview (top-center) -->
    <div
      style="opacity: {hudOpacity}; transform: translateX(-50%) scale({Math.min(1.05, hudScale * 0.8)}); transform-origin: top center;"
      class="absolute top-2.5 left-1/2"
    >
      {#if lightsStyle === 'drag_tree'}
        <div class="px-2.5 py-1.5 rounded-xl bg-zinc-950/92 border border-zinc-700 flex flex-col items-center gap-1">
          <div class="text-[7px] text-amber-300 font-bold tracking-widest">STAGE</div>
          {#each [1, 2, 3] as row}
            <div class="flex gap-2">
              <div class="w-2.5 h-2.5 rounded-full {row <= 2 ? 'bg-amber-400 shadow-[0_0_6px_#fbbf24]' : 'bg-zinc-800'}"></div>
              <div class="w-2.5 h-2.5 rounded-full {row <= 2 ? 'bg-amber-400 shadow-[0_0_6px_#fbbf24]' : 'bg-zinc-800'}"></div>
            </div>
          {/each}
          <div class="flex gap-2">
            <div class="w-3 h-3 rounded-full bg-zinc-800"></div>
            <div class="w-3 h-3 rounded-full bg-zinc-800"></div>
          </div>
        </div>
      {:else}
        <div class="px-3 py-1.5 rounded-xl bg-zinc-950/92 border border-zinc-700 flex items-center gap-1.5">
          {#each [1, 2, 3, 4, 5] as idx}
            <div class="w-3.5 h-3.5 rounded-full {idx <= 3 ? 'bg-red-500 shadow-[0_0_8px_#ef4444]' : 'bg-zinc-800'}"></div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Mini-Map preview (bottom-right left) -->
    <div
      style="opacity: {hudOpacity}; transform: scale({Math.min(1.05, hudScale * 0.78)}); transform-origin: bottom right;"
      class="absolute bottom-2.5 right-52 w-24 h-24 rounded-lg bg-zinc-950/90 border border-zinc-700/80 p-1.5 flex items-center justify-center"
    >
      <span class="absolute top-1 left-1.5 text-[7px] font-bold text-zinc-400">
        {minimapRotate ? 'HDG' : 'N'}
      </span>
      <svg viewBox="0 0 60 60" class="w-full h-full">
        <path
          d="M12,46 L14,16 L46,14 L48,44 Z"
          fill="none"
          stroke="#52525b"
          stroke-width="4"
          stroke-linejoin="round"
        />
        <circle cx="46" cy="22" r="4" fill="#38bdf8" />
        <text x="46" y="24.5" text-anchor="middle" fill="#09090b" font-size="6" font-weight="900">2</text>
        <polygon points="14,24 18,32 10,32" fill="#fbbf24" />
      </svg>
    </div>

    <!-- Speedometer preview (bottom-right) -->
    <div
      style="opacity: {hudOpacity}; transform: scale({Math.min(1.05, hudScale * 0.78)}); transform-origin: bottom right;"
      class="absolute bottom-2.5 right-2.5 w-48 rounded-lg bg-zinc-950/92 border border-zinc-700/80 p-2 space-y-1.5 tabular-nums"
    >
      <div class="flex items-center justify-between">
        <div class="flex items-baseline gap-1">
          <span class="text-xl font-black text-amber-400 leading-none">142</span>
          <span class="text-[8px] text-zinc-400">{unitLabel}</span>
          {#if hudCompact}
            <span class="ml-1 px-1 py-0.5 rounded bg-zinc-800 border border-amber-500/40 text-[9px] font-bold text-amber-200">G8</span>
          {/if}
        </div>
        <div class="text-right">
          <div class="text-xs font-black text-emerald-400 leading-none">12.480</div>
          <div class="text-[7px] text-zinc-400">RACING</div>
        </div>
      </div>
      {#if hudShiftLights}
        <div class="grid grid-cols-12 gap-0.5 h-1.5 w-full">
          {#each Array(12) as _, idx}
            <div class="rounded-sm {idx < 9 ? (idx < 5 ? 'bg-emerald-400' : idx < 8 ? 'bg-amber-400' : 'bg-red-500') : 'bg-zinc-800'}"></div>
          {/each}
        </div>
      {:else}
        <div class="h-1 w-full bg-zinc-800 rounded-full overflow-hidden">
          <div class="h-full w-3/4 bg-gradient-to-r from-emerald-400 via-amber-400 to-red-500"></div>
        </div>
      {/if}
      {#if !hudCompact}
        <div class="grid grid-cols-2 gap-1 text-[8px]">
          <div class="px-1.5 py-0.5 rounded bg-zinc-900">
            <div class="text-zinc-500">0–100</div>
            <div class="font-bold text-zinc-200">5.420</div>
          </div>
          <div class="px-1.5 py-0.5 rounded bg-zinc-900">
            <div class="text-zinc-500">1/4 MI</div>
            <div class="font-bold text-amber-300">12.480</div>
          </div>
        </div>
      {/if}
    </div>
  </div>
</div>
