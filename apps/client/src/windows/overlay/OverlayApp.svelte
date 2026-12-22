<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { invoke, Channel } from '@tauri-apps/api/core';
  import {
    formatMs,
    formatRaceState,
    formatSpeed,
    type HudSnapshot,
    type HudWidgetLayout,
  } from '../../lib/types';
  import { resolveLang, tr } from '../../lib/i18n';
  import {
    playFalseStart,
    playFinish,
    playGateSplit,
    playLightGreen,
    playLightRed,
    playPersonalBest,
    setSoundVolume,
  } from '../../lib/sound';
  import TrackMiniMap from '../../lib/TrackMiniMap.svelte';

  type WidgetKey = keyof HudWidgetLayout;

  let hud = $state<HudSnapshot | null>(null);
  let lang = $derived(resolveLang(hud?.language));
  let spd = $derived(formatSpeed(hud?.speed_kph, hud?.game, hud?.speed_unit));
  let opponents = $derived(
    (hud?.standings ?? []).filter((s) => s.driver_id !== hud?.my_driver_id),
  );
  let hiddenByFocus = $derived(
    Boolean(
      hud?.auto_hide_hud &&
        !hud?.game_window_focused &&
        !hud?.overlay_edit_mode &&
        !hud?.spectator_mode,
    ),
  );
  let hudScale = $derived(hud?.hud_scale ?? 1.0);
  let hudOpacity = $derived(hud?.hud_opacity ?? 0.9);
  let hudCardBg = $derived(
    hud?.hud_blur
      ? 'bg-zinc-950/80 backdrop-blur-sm'
      : 'bg-zinc-950/92',
  );
  let prevLights = 0;
  let prevSoundSeq = 0;

  // Local reactive copy of widget positions so dragging is butter-smooth at 60fps
  let layout = $state<HudWidgetLayout>({
    speedometer: { x: 980, y: 520, visible: true },
    minimap: { x: 810, y: 540, visible: true },
    standings: { x: 24, y: 24, visible: true },
    lights: { x: 520, y: 32, visible: true },
    speed_board: { x: 24, y: 280, visible: false },
  });

  let dragging = $state<{
    key: WidgetKey;
    startClientX: number;
    startClientY: number;
    origX: number;
    origY: number;
  } | null>(null);

  let unmounted = false;
  let pendingSnap: HudSnapshot | null = null;
  let rafId = 0;

  function applyHudSnapshot(snap: HudSnapshot) {
    hud = snap;

    // Web Audio cues for countdown lights & race events
    setSoundVolume(snap.sound_volume ?? 0.7);
    if (snap.sound_enabled) {
      if (snap.lights_active !== prevLights) {
        if (snap.lights_active >= 1 && snap.lights_active <= 5) playLightRed();
        else if (snap.lights_active === 6) playLightGreen();
        prevLights = snap.lights_active;
      }
      if (snap.sound_event_seq !== prevSoundSeq && snap.sound_event_seq > 0) {
        prevSoundSeq = snap.sound_event_seq;
        if (snap.sound_event_kind === 'pb') playPersonalBest();
        else if (snap.sound_event_kind === 'gate') playGateSplit();
        else if (snap.sound_event_kind === 'finish') playFinish();
        else if (snap.sound_event_kind === 'false_start') playFalseStart();
      }
    } else {
      prevLights = snap.lights_active;
      prevSoundSeq = snap.sound_event_seq;
    }

    // Only overwrite local layout from backend when user is not actively dragging a widget
    if (!dragging && snap.widget_layout) {
      layout = {
        speedometer: { ...snap.widget_layout.speedometer },
        minimap: { ...snap.widget_layout.minimap },
        standings: { ...snap.widget_layout.standings },
        lights: { ...snap.widget_layout.lights },
        speed_board: snap.widget_layout.speed_board
          ? { ...snap.widget_layout.speed_board }
          : { x: 24, y: 280, visible: false },
      };
    }
  }

  onMount(async () => {
    const channel = new Channel<HudSnapshot>();
    channel.onmessage = (snap) => {
      if (unmounted) return;
      // Coalesce rapid IPC frames via requestAnimationFrame so stale frames never pile up under GPU load
      pendingSnap = snap;
      if (!rafId) {
        rafId = requestAnimationFrame(() => {
          rafId = 0;
          if (unmounted || !pendingSnap) return;
          const latest = pendingSnap;
          pendingSnap = null;
          applyHudSnapshot(latest);
        });
      }
    };
    try {
      await invoke('subscribe_hud', { onEvent: channel });
    } catch {
      // Standalone preview
    }
  });

  onDestroy(() => {
    unmounted = true;
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
  });

  function startDrag(key: WidgetKey, e: PointerEvent) {
    if (!hud?.overlay_edit_mode) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    dragging = {
      key,
      startClientX: e.clientX,
      startClientY: e.clientY,
      origX: layout[key].x,
      origY: layout[key].y,
    };
  }

  function onDragMove(e: PointerEvent) {
    if (!dragging) return;
    const dx = e.clientX - dragging.startClientX;
    const dy = e.clientY - dragging.startClientY;
    const maxX = Math.max(40, window.innerWidth - 100);
    const maxY = Math.max(40, window.innerHeight - 60);
    layout[dragging.key].x = Math.round(Math.min(maxX, Math.max(0, dragging.origX + dx)));
    layout[dragging.key].y = Math.round(Math.min(maxY, Math.max(0, dragging.origY + dy)));
  }

  async function endDrag() {
    if (!dragging) return;
    dragging = null;
    await persistLayout();
  }

  async function toggleWidgetVisible(key: WidgetKey) {
    layout[key].visible = !layout[key].visible;
    await persistLayout();
  }

  async function persistLayout() {
    try {
      await invoke('save_widget_layout', { layout });
    } catch {
      // ignore
    }
  }

  async function resetLayout() {
    try {
      const fresh = await invoke<HudWidgetLayout>('reset_widget_layout');
      layout = fresh;
    } catch {
      // ignore
    }
  }

  async function finishEdit() {
    await persistLayout();
    await invoke('toggle_overlay_edit_mode');
  }
</script>

<div
  class="relative w-screen h-screen overflow-hidden select-none transition-opacity duration-150 {hud?.overlay_edit_mode
    ? 'bg-zinc-950/25'
    : 'pointer-events-none'}"
  style="opacity: {hiddenByFocus ? 0 : 1};"
  onpointermove={onDragMove}
  onpointerup={endDrag}
>
  <!-- Floating Edit-Mode Top Control Bar -->
  {#if hud?.overlay_edit_mode}
    <div
      class="fixed top-3 left-1/2 -translate-x-1/2 z-50 pointer-events-auto flex items-center gap-2 px-4 py-2 rounded-full bg-zinc-950/95 border border-amber-500/80 shadow-2xl text-xs"
    >
      <span class="text-amber-400 font-bold">✥ {tr(lang, 'Режим расстановки HUD', 'HUD Layout Mode')}</span>
      <span class="text-zinc-400 hidden sm:inline">{tr(lang, 'Перетаскивайте каждый виджет отдельно', 'Drag each widget individually')}</span>
      <button
        onclick={resetLayout}
        class="px-2.5 py-1 rounded-full bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer"
      >
        {tr(lang, 'Сбросить', 'Reset')}
      </button>
      <button
        onclick={finishEdit}
        class="px-3 py-1 rounded-full bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold cursor-pointer"
      >
        {tr(lang, 'Готово (F9)', 'Done (F9)')}
      </button>
    </div>
  {/if}

  <!-- WIDGET 1: Countdown Lights -->
  {#if (hud?.overlay_edit_mode) || (layout.lights.visible && hud && (hud.lights_active > 0 || hud.false_start))}
    <div
      style="left: {layout.lights.x}px; top: {layout.lights.y}px; transform: scale({hudScale}); transform-origin: top left; opacity: {hudOpacity};"
      class="absolute flex flex-col items-center gap-1.5 {hud?.overlay_edit_mode
        ? 'pointer-events-auto cursor-move rounded-2xl p-1.5 border-2 border-dashed border-amber-400/80 bg-zinc-950/40'
        : ''} {!layout.lights.visible && hud?.overlay_edit_mode ? 'opacity-40' : ''}"
      onpointerdown={(e) => startDrag('lights', e)}
    >
      {#if hud?.overlay_edit_mode}
        <div class="w-full flex items-center justify-between gap-2 px-1 text-[10px] font-bold text-amber-300">
          <span>✥ {tr(lang, 'Светофор', 'Start Lights')}</span>
          <button
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => toggleWidgetVisible('lights')}
            class="px-1.5 py-0.5 rounded bg-zinc-900 text-zinc-300 hover:text-white cursor-pointer"
          >
            {layout.lights.visible ? tr(lang, 'Скрыть', 'Hide') : tr(lang, 'Показать', 'Show')}
          </button>
        </div>
      {/if}

      {#if hud?.lights_style === 'drag_tree'}
        <!-- Authentic Drag Christmas Tree (Stage + 3 Yellow -> Green / Foul Red) -->
        <div class="px-3.5 py-2.5 rounded-2xl bg-zinc-950/92 border border-zinc-700/80 shadow-2xl flex flex-col items-center gap-1.5">
          <div class="flex items-center gap-2 pb-1 border-b border-zinc-800">
            <div class="w-2.5 h-2.5 rounded-full bg-amber-300 shadow-[0_0_8px_#fcd34d]"></div>
            <span class="text-[9px] font-bold text-zinc-400 tracking-widest">STAGE</span>
            <div class="w-2.5 h-2.5 rounded-full bg-amber-300 shadow-[0_0_8px_#fcd34d]"></div>
          </div>
          {#each [1, 2, 3] as stage}
            {@const lit =
              hud?.lights_active !== 6 &&
              ((stage === 1 && ((hud?.lights_active ?? 0) >= 1 || hud?.overlay_edit_mode)) ||
                (stage === 2 && ((hud?.lights_active ?? 0) >= 3 || hud?.overlay_edit_mode)) ||
                (stage === 3 && (hud?.lights_active ?? 0) >= 5))}
            <div class="flex items-center gap-3">
              <div class="w-5 h-5 rounded-full border-2 transition-colors {lit ? 'bg-amber-400 border-amber-200 shadow-[0_0_14px_#fbbf24]' : 'bg-zinc-800 border-zinc-700'}"></div>
              <div class="w-5 h-5 rounded-full border-2 transition-colors {lit ? 'bg-amber-400 border-amber-200 shadow-[0_0_14px_#fbbf24]' : 'bg-zinc-800 border-zinc-700'}"></div>
            </div>
          {/each}
          <div class="flex items-center gap-3 pt-0.5">
            <div class="w-6 h-6 rounded-full border-2 transition-colors {hud?.lights_active === 6 && !hud?.false_start ? 'bg-emerald-400 border-emerald-200 shadow-[0_0_16px_#34d399]' : 'bg-zinc-800 border-zinc-700'}"></div>
            <div class="w-6 h-6 rounded-full border-2 transition-colors {hud?.false_start ? 'bg-red-500 border-red-300 shadow-[0_0_16px_#ef4444]' : 'bg-zinc-800 border-zinc-700'}"></div>
          </div>
        </div>
      {:else}
        <div class="px-4 py-2.5 rounded-2xl bg-zinc-950/90 border border-zinc-700/80 shadow-2xl flex items-center gap-2.5">
          {#each [1, 2, 3, 4, 5] as idx}
            <div
              class="w-6 h-6 rounded-full border-2 transition-colors {hud?.lights_active === 6
                ? 'bg-emerald-400 border-emerald-200 shadow-[0_0_14px_#34d399]'
                : (hud?.lights_active ?? 0) >= idx || (hud?.overlay_edit_mode && idx <= 3)
                  ? 'bg-red-500 border-red-300 shadow-[0_0_14px_#ef4444]'
                  : 'bg-zinc-800 border-zinc-700'}"
            ></div>
          {/each}
        </div>
      {/if}

      {#if hud?.false_start}
        <div class="px-3 py-1 rounded-lg bg-red-600/95 text-white font-black text-xs tracking-wider shadow-lg">
          {tr(lang, 'ФАЛЬСТАРТ!', 'FALSE START!')}
        </div>
      {/if}
    </div>
  {/if}

  <!-- WIDGET 2: Live Standings -->
  {#if (hud?.overlay_edit_mode) || (layout.standings.visible && hud && hud.standings.length > 0)}
    <div
      style="left: {layout.standings.x}px; top: {layout.standings.y}px; transform: scale({hudScale}); transform-origin: top left; opacity: {hudOpacity};"
      class="absolute w-72 {hud?.overlay_edit_mode
        ? 'pointer-events-auto cursor-move rounded-xl p-1 border-2 border-dashed border-amber-400/80 bg-zinc-950/40'
        : ''} {!layout.standings.visible && hud?.overlay_edit_mode ? 'opacity-40' : ''}"
      onpointerdown={(e) => startDrag('standings', e)}
    >
      {#if hud?.overlay_edit_mode}
        <div class="flex items-center justify-between px-1.5 pb-1 text-[10px] font-bold text-amber-300">
          <span>✥ Live Timing</span>
          <button
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => toggleWidgetVisible('standings')}
            class="px-1.5 py-0.5 rounded bg-zinc-900 text-zinc-300 hover:text-white cursor-pointer"
          >
            {layout.standings.visible ? tr(lang, 'Скрыть', 'Hide') : tr(lang, 'Показать', 'Show')}
          </button>
        </div>
      {/if}

      <div class="rounded-xl {hudCardBg} border border-zinc-800/90 p-2.5 shadow-xl">
        <div class="flex items-center justify-between text-[10px] font-bold tracking-wider text-zinc-400 uppercase pb-1.5 mb-1 border-b border-zinc-800">
          <span>LIVE TIMING {hud?.room_code ? `· ${hud.room_code}` : ''}</span>
          <span>LAP {hud?.current_lap ?? 1}/{hud?.total_laps || 1}</span>
        </div>
        <div class="space-y-1 text-xs tabular-nums">
          {#if hud && hud.standings.length > 0}
            {#each hud.standings.slice(0, 8) as row}
              <div class="flex items-center justify-between gap-2 px-1.5 py-0.5 rounded bg-zinc-900/60">
                <div class="flex items-center gap-2 min-w-0">
                  <span class="w-4 font-black {row.position === 1 ? 'text-amber-400' : 'text-zinc-400'}">
                    {row.position}
                  </span>
                  <span class="truncate font-semibold text-zinc-100">{row.name}</span>
                </div>
                <span class="text-[11px] font-mono {row.position === 1 ? 'text-amber-300' : 'text-zinc-300'}">
                  {row.position === 1
                    ? 'LEADER'
                    : row.gap_to_leader_ms != null
                      ? `+${formatMs(row.gap_to_leader_ms)}`
                      : '--'}
                </span>
              </div>
            {/each}
          {:else}
            <div class="text-[11px] text-zinc-500 py-1 text-center">{tr(lang, 'Таблица позиций (мультиплеер)', 'Live Standings (multiplayer)')}</div>
          {/if}
        </div>
      </div>
    </div>
  {/if}

  <!-- WIDGET 3: Track Mini-Map -->
  {#if (hud?.overlay_edit_mode) || (layout.minimap.visible && hud && (hud.map_gates.length > 0 || hud.recorder_active))}
    <div
      style="left: {layout.minimap.x}px; top: {layout.minimap.y}px; transform: scale({hudScale}); transform-origin: top left; opacity: {hudOpacity};"
      class="absolute {hud?.overlay_edit_mode
        ? 'pointer-events-auto cursor-move rounded-xl p-1 border-2 border-dashed border-amber-400/80 bg-zinc-950/40'
        : ''} {!layout.minimap.visible && hud?.overlay_edit_mode ? 'opacity-40' : ''}"
      onpointerdown={(e) => startDrag('minimap', e)}
    >
      {#if hud?.overlay_edit_mode}
        <div class="flex items-center justify-between px-1 pb-1 text-[10px] font-bold text-amber-300">
          <span>✥ {tr(lang, 'Мини-карта', 'Mini-Map')}</span>
          <button
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => toggleWidgetVisible('minimap')}
            class="px-1.5 py-0.5 rounded bg-zinc-900 text-zinc-300 hover:text-white cursor-pointer"
          >
            {layout.minimap.visible ? tr(lang, 'Скрыть', 'Hide') : tr(lang, 'Показать', 'Show')}
          </button>
        </div>
      {/if}

      <TrackMiniMap
        gates={hud?.map_gates ?? []}
        startZone={hud?.map_start_zone ?? null}
        truckX={hud?.pos_x ?? 0}
        truckZ={hud?.pos_z ?? 0}
        headingRad={hud?.heading_rad ?? 0}
        showTruck={hud?.connected_telemetry ?? false}
        {opponents}
        ghostPos={hud?.ghost_pos_x != null && hud?.ghost_pos_z != null && (hud.race_state === 'racing' || hud.race_state === 'running')
          ? { x: hud.ghost_pos_x, z: hud.ghost_pos_z }
          : null}
        mode={hud?.track_mode ?? 'circuit'}
        size={148}
        compact={true}
      />
    </div>
  {/if}

  <!-- WIDGET 4: Speedometer & Dragy Timer Pod -->
  {#if (hud?.overlay_edit_mode) || layout.speedometer.visible}
    <div
      style="left: {layout.speedometer.x}px; top: {layout.speedometer.y}px; transform: scale({hudScale}); transform-origin: top left; opacity: {hudOpacity};"
      class="absolute w-64 {hud?.overlay_edit_mode
        ? 'pointer-events-auto cursor-move rounded-xl p-1 border-2 border-dashed border-amber-400/80 bg-zinc-950/40'
        : ''} {!layout.speedometer.visible && hud?.overlay_edit_mode ? 'opacity-40' : ''}"
      onpointerdown={(e) => startDrag('speedometer', e)}
    >
      {#if hud?.overlay_edit_mode}
        <div class="flex items-center justify-between px-1.5 pb-1 text-[10px] font-bold text-amber-300">
          <span>✥ {tr(lang, 'Спидометр и таймер', 'Speedometer & Timer')}</span>
          <button
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => toggleWidgetVisible('speedometer')}
            class="px-1.5 py-0.5 rounded bg-zinc-900 text-zinc-300 hover:text-white cursor-pointer"
          >
            {layout.speedometer.visible ? tr(lang, 'Скрыть', 'Hide') : tr(lang, 'Показать', 'Show')}
          </button>
        </div>
      {/if}

      <div class="rounded-xl {hudCardBg} border border-zinc-800/90 p-3 shadow-2xl tabular-nums">
        <div class="flex items-baseline justify-between border-b border-zinc-800 pb-2 mb-2">
          <div>
            <div class="text-3xl font-black leading-none text-amber-400">
              {Math.round(spd.value)}
            </div>
            <div class="text-[10px] text-zinc-400 uppercase tracking-wider">{spd.unit} · G{hud?.gear ?? 0}</div>
          </div>
          <div class="text-right">
            <div class="text-xl font-black leading-none text-emerald-400">
              {formatMs(hud?.elapsed_ms ?? 0)}
            </div>
            <div class="text-[10px] text-zinc-400 uppercase">{formatRaceState(hud?.race_state, lang)}</div>
          </div>
        </div>

        <!-- RPM bar -->
        <div class="h-1.5 w-full bg-zinc-800 rounded-full overflow-hidden mb-2">
          <div
            class="h-full bg-gradient-to-r from-emerald-400 via-amber-400 to-red-500"
            style="width: {Math.min(100, ((hud?.rpm ?? 0) / Math.max(1, hud?.rpm_max ?? 2200)) * 100)}%"
          ></div>
        </div>

        {#if hud?.ghost_delta_ms != null && (hud.race_state === 'racing' || hud.race_state === 'running')}
          <div
            class="mb-2 px-2 py-1 rounded-lg text-center text-xs font-black tracking-wide {hud.ghost_delta_ms <= 0
              ? 'bg-emerald-500/20 text-emerald-300 border border-emerald-500/40'
              : 'bg-red-500/20 text-red-300 border border-red-500/40'}"
          >
            GHOST {hud.ghost_delta_ms <= 0 ? '-' : '+'}{(Math.abs(hud.ghost_delta_ms) / 1000).toFixed(3)}s
          </div>
        {/if}

        {#if hud?.track_mode === 'free_dragy' && (hud.free_dragy_dist_m ?? 0) > 0}
          <div class="mb-2 space-y-1">
            <div class="flex justify-between text-[10px] text-zinc-400 font-mono">
              <span>{tr(lang, 'ДИСТАНЦИЯ', 'DISTANCE')}</span>
              <span class="text-amber-300 font-bold">
                {Math.min(Math.round(hud.free_dragy_dist_m ?? 0), Math.round(hud.free_dragy_target_m ?? 402))} / {Math.round(hud.free_dragy_target_m ?? 402)} {tr(lang, 'м', 'm')}
              </span>
            </div>
            <div class="h-1.5 w-full bg-zinc-800 rounded-full overflow-hidden">
              <div
                class="h-full bg-amber-400 transition-all duration-75"
                style="width: {Math.min(100, ((hud.free_dragy_dist_m ?? 0) / Math.max(1, hud.free_dragy_target_m ?? 402)) * 100)}%"
              ></div>
            </div>
          </div>
        {/if}

        {#if hud?.drag_metrics}
          <div class="grid grid-cols-2 gap-1.5 text-[11px]">
            <div class="bg-zinc-900/80 rounded px-2 py-1">
              <span class="text-zinc-400 block text-[9px]">{spd.isMph ? '0–60 MPH' : '0–100 KM/H'}</span>
              <span class="font-bold text-zinc-100">
                {formatMs(spd.isMph ? hud.drag_metrics.zero_to_60_mph_ms : hud.drag_metrics.zero_to_100_kph_ms)}
              </span>
            </div>
            <div class="bg-zinc-900/80 rounded px-2 py-1">
              <span class="text-zinc-400 block text-[9px]">{spd.isMph ? '40–80 MPH' : '60–100 KM/H'}</span>
              <span class="font-bold text-sky-300">
                {formatMs(spd.isMph ? hud.drag_metrics.roll_40_80_mph_ms : hud.drag_metrics.roll_60_100_kph_ms)}
              </span>
            </div>
            <div class="bg-zinc-900/80 rounded px-2 py-1">
              <span class="text-zinc-400 block text-[9px]">60ft / 1/8 MI</span>
              <span class="font-bold text-zinc-100">
                {formatMs(hud.drag_metrics.sixty_ft_ms)} / {formatMs(hud.drag_metrics.eighth_mile_ms)}
              </span>
            </div>
            <div class="bg-zinc-900/80 rounded px-2 py-1">
              <span class="text-zinc-400 block text-[9px]">1/4 MI (402m)</span>
              <span class="font-bold text-amber-300">{formatMs(hud.drag_metrics.quarter_mile_ms)}</span>
            </div>
            <div class="bg-zinc-900/80 rounded px-2 py-1">
              <span class="text-zinc-400 block text-[9px]">MAX {spd.unit}</span>
              <span class="font-bold text-zinc-100">
                {(spd.isMph ? hud.drag_metrics.max_speed_kph * 0.621371 : hud.drag_metrics.max_speed_kph).toFixed(1)}
              </span>
            </div>
            <div class="bg-zinc-900/80 rounded px-2 py-1">
              <span class="text-zinc-400 block text-[9px]">Δ ELEVATION</span>
              <span class="font-bold text-zinc-100">
                {hud.drag_metrics.elevation_delta_m >= 0 ? '+' : ''}{hud.drag_metrics.elevation_delta_m.toFixed(1)}m
              </span>
            </div>
            {#if hud.drag_metrics.reaction_ms != null}
              <div class="col-span-2 bg-amber-500/15 border border-amber-500/30 rounded px-2 py-1 flex justify-between items-center">
                <span class="text-amber-300 text-[9px] font-bold">REACTION TIME</span>
                <span class="font-bold text-amber-200">{formatMs(hud.drag_metrics.reaction_ms)}</span>
              </div>
            {/if}
          </div>
        {:else if hud?.best_lap_ms != null || hud?.last_delta_ms != null || hud?.last_sector_ms != null}
          <div class="flex justify-between items-center text-[11px] text-zinc-300">
            <span>Best: <strong class="text-emerald-400">{formatMs(hud?.best_lap_ms)}</strong></span>
            {#if hud?.last_delta_ms != null}
              <span
                class="px-1.5 py-0.5 rounded font-mono font-bold {hud.last_delta_ms <= 0
                  ? 'bg-emerald-500/20 text-emerald-300'
                  : 'bg-red-500/20 text-red-300'}"
              >
                {hud.last_delta_ms <= 0 ? '' : '+'}{formatMs(hud.last_delta_ms)}
              </span>
            {:else if hud?.last_sector_ms != null}
              <span class={hud.last_sector_pb ? 'text-purple-400 font-bold' : 'text-zinc-300'}>
                SEC {formatMs(hud.last_sector_ms)}
              </span>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  {/if}

  <!-- WIDGET 5: Live Speed Leaderboard (for Streamers & Spectators) -->
  {#if (hud?.overlay_edit_mode) || (layout.speed_board.visible && hud && hud.standings.length > 0)}
    <div
      style="left: {layout.speed_board.x}px; top: {layout.speed_board.y}px; transform: scale({hudScale}); transform-origin: top left; opacity: {hudOpacity};"
      class="absolute w-72 {hud?.overlay_edit_mode
        ? 'pointer-events-auto cursor-move rounded-xl p-1 border-2 border-dashed border-sky-400/80 bg-zinc-950/40'
        : ''} {!layout.speed_board.visible && hud?.overlay_edit_mode ? 'opacity-40' : ''}"
      onpointerdown={(e) => startDrag('speed_board', e)}
    >
      {#if hud?.overlay_edit_mode}
        <div class="flex items-center justify-between px-1.5 pb-1 text-[10px] font-bold text-sky-300">
          <span>✥ ⚡ {tr(lang, 'Скорость участников', 'Live Speed Board')}</span>
          <button
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => toggleWidgetVisible('speed_board')}
            class="px-1.5 py-0.5 rounded bg-zinc-900 text-zinc-300 hover:text-white cursor-pointer"
          >
            {layout.speed_board.visible ? tr(lang, 'Скрыть', 'Hide') : tr(lang, 'Показать', 'Show')}
          </button>
        </div>
      {/if}

      <div class="rounded-xl {hudCardBg} border border-zinc-800/90 p-2.5 shadow-xl">
        <div class="flex items-center justify-between text-[10px] font-bold tracking-wider text-sky-400 uppercase pb-1.5 mb-1.5 border-b border-zinc-800">
          <span>⚡ {tr(lang, 'СКОРОСТЬ УЧАСТНИКОВ', 'LIVE SPEED BOARD')}</span>
          <span>{spd.unit}</span>
        </div>
        <div class="space-y-1.5 text-xs tabular-nums">
          {#if hud && hud.standings.length > 0}
            {#each hud.standings.slice(0, 10) as row}
              {@const rSpd = formatSpeed(row.speed_kph, hud.game, hud.speed_unit)}
              {@const maxRef = rSpd.isMph ? 130 : 210}
              {@const pct = Math.min(100, Math.max(0, (rSpd.value / maxRef) * 100))}
              <div class="px-1.5 py-1 rounded bg-zinc-900/70">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex items-center gap-1.5 min-w-0">
                    <span class="w-4 font-black {row.position === 1 ? 'text-amber-400' : 'text-zinc-400'}">
                      P{row.position}
                    </span>
                    <span class="truncate font-semibold text-zinc-100">{row.name}</span>
                  </div>
                  <span class="font-mono font-black text-sky-300 shrink-0">
                    {Math.round(rSpd.value)} <span class="text-[9px] text-zinc-400">{rSpd.unit}</span>
                  </span>
                </div>
                <div class="mt-1 h-1 w-full bg-zinc-800 rounded-full overflow-hidden">
                  <div
                    class="h-full bg-gradient-to-r from-sky-400 via-emerald-400 to-amber-400 transition-all duration-100"
                    style="width: {pct.toFixed(1)}%"
                  ></div>
                </div>
              </div>
            {/each}
          {:else}
            <div class="text-[11px] text-zinc-500 py-1 text-center">
              {tr(lang, 'Таблица скоростей участников (мультиплеер)', 'Live participant speeds (multiplayer)')}
            </div>
          {/if}
        </div>
      </div>
    </div>
  {/if}
</div>
