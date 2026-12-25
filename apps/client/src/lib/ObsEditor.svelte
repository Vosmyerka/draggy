<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { tr, type Lang } from './i18n';
  import type { ObsOverlayLayout, ObsWidgetItem, ObsWidgetKind } from './types';

  interface Props {
    obsLayout: ObsOverlayLayout;
    lang: Lang;
    onCopyUrl: () => void;
    onStatus?: (msg: string) => void;
  }

  let { obsLayout, lang, onCopyUrl, onStatus }: Props = $props();

  // Local editable copy for smooth 60fps dragging
  let layout = $state<ObsOverlayLayout>({
    canvas_width: 1920,
    canvas_height: 1080,
    opacity: 0.9,
    widgets: [],
  });
  let selectedId = $state<string | null>(null);
  let canvasEl = $state<HTMLDivElement | null>(null);
  let lastSyncedJson = '';
  let saving = false;
  let dragging = $state<{
    id: string;
    startClientX: number;
    startClientY: number;
    origX: number;
    origY: number;
  } | null>(null);

  $effect(() => {
    if (!dragging && !saving && obsLayout) {
      const incomingJson = JSON.stringify(obsLayout);
      if (incomingJson === lastSyncedJson) return;
      lastSyncedJson = incomingJson;
      layout = {
        canvas_width: obsLayout.canvas_width || 1920,
        canvas_height: obsLayout.canvas_height || 1080,
        opacity: obsLayout.opacity ?? 0.9,
        widgets: (obsLayout.widgets ?? []).map((w) => ({ ...w })),
      };
      if (selectedId && !layout.widgets.some((w) => w.id === selectedId)) {
        selectedId = layout.widgets[0]?.id ?? null;
      }
    }
  });

  const WIDGET_META: Record<
    ObsWidgetKind,
    { icon: string; ru: string; en: string; w: number; h: number; accent: string }
  > = {
    speed_board: {
      icon: '⚡',
      ru: 'Таблица скоростей (Стрим)',
      en: 'Live Speed Leaderboard',
      w: 350,
      h: 250,
      accent: 'border-sky-400/70 bg-sky-500/15 text-sky-200',
    },
    standings: {
      icon: '🏆',
      ru: 'Таблица позиций (Live Timing)',
      en: 'Live Standings',
      w: 310,
      h: 220,
      accent: 'border-amber-400/70 bg-amber-500/15 text-amber-200',
    },
    speedometer: {
      icon: '🏎',
      ru: 'Спидометр и таймер',
      en: 'Speedometer & Timer',
      w: 300,
      h: 170,
      accent: 'border-emerald-400/70 bg-emerald-500/15 text-emerald-200',
    },
    lights: {
      icon: '🚦',
      ru: 'Светофор старта',
      en: 'Start Lights',
      w: 240,
      h: 64,
      accent: 'border-red-400/70 bg-red-500/15 text-red-200',
    },
    drag_metrics: {
      icon: '🏁',
      ru: 'Замеры Dragy (0–100 / 402м)',
      en: 'Dragy Metrics',
      w: 300,
      h: 150,
      accent: 'border-purple-400/70 bg-purple-500/15 text-purple-200',
    },
    race_header: {
      icon: '📺',
      ru: 'Шапка эфира (Трасса / Комната)',
      en: 'Broadcast Header',
      w: 440,
      h: 52,
      accent: 'border-zinc-400/70 bg-zinc-500/20 text-zinc-100',
    },
  };

  const WIDGET_KINDS: ObsWidgetKind[] = [
    'speed_board',
    'standings',
    'speedometer',
    'lights',
    'drag_metrics',
    'race_header',
  ];

  let selectedWidget = $derived(
    layout.widgets.find((w) => w.id === selectedId) ?? null,
  );

  async function persist(next: ObsOverlayLayout = layout) {
    saving = true;
    lastSyncedJson = JSON.stringify(next);
    try {
      await invoke('save_obs_layout', { layout: next });
    } catch {
      // ignore
    } finally {
      setTimeout(() => {
        saving = false;
      }, 120);
    }
  }

  async function addWidget(kind: ObsWidgetKind) {
    const id = `obs-${kind}-${Date.now().toString(36).slice(-4)}`;
    const offset = (layout.widgets.length % 6) * 36;
    const item: ObsWidgetItem = {
      id,
      kind,
      x: 60 + offset,
      y: 60 + offset,
      scale: 1.0,
      visible: true,
    };
    layout = {
      ...layout,
      widgets: [...layout.widgets, item],
    };
    selectedId = id;
    await persist(layout);
    onStatus?.(
      tr(
        lang,
        `Виджет «${WIDGET_META[kind].ru}» добавлен в OBS-оверлей`,
        `Added "${WIDGET_META[kind].en}" to OBS overlay`,
      ),
    );
  }

  async function removeWidget(id: string) {
    layout = {
      ...layout,
      widgets: layout.widgets.filter((w) => w.id !== id),
    };
    if (selectedId === id) {
      selectedId = layout.widgets[0]?.id ?? null;
    }
    await persist(layout);
  }

  async function toggleVisible(id: string) {
    layout = {
      ...layout,
      widgets: layout.widgets.map((w) =>
        w.id === id ? { ...w, visible: !w.visible } : w,
      ),
    };
    await persist(layout);
  }

  async function applyStreamerPreset() {
    layout = {
      canvas_width: 1920,
      canvas_height: 1080,
      opacity: layout.opacity,
      widgets: [
        { id: 'obs-header', kind: 'race_header', x: 740, y: 20, scale: 1.0, visible: true },
        { id: 'obs-lights', kind: 'lights', x: 840, y: 88, scale: 1.0, visible: true },
        { id: 'obs-standings', kind: 'standings', x: 28, y: 28, scale: 1.0, visible: true },
        { id: 'obs-speed-board', kind: 'speed_board', x: 1542, y: 28, scale: 1.0, visible: true },
      ],
    };
    selectedId = 'obs-speed-board';
    await persist(layout);
    onStatus?.(
      tr(
        lang,
        'Применён пресет стримера (таблица скоростей + позиции + светофор + шапка)',
        'Streamer preset applied (Speed Board + Standings + Lights + Header)',
      ),
    );
  }

  async function resetToDefault() {
    try {
      const fresh = await invoke<ObsOverlayLayout>('reset_obs_layout');
      layout = fresh;
      selectedId = fresh.widgets[0]?.id ?? null;
      onStatus?.(tr(lang, 'OBS-оверлей сброшен по умолчанию', 'OBS overlay reset to default'));
    } catch {
      // ignore
    }
  }

  function startDrag(item: ObsWidgetItem, e: PointerEvent) {
    e.preventDefault();
    e.stopPropagation();
    selectedId = item.id;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    dragging = {
      id: item.id,
      startClientX: e.clientX,
      startClientY: e.clientY,
      origX: item.x,
      origY: item.y,
    };
  }

  function onPointerMove(e: PointerEvent) {
    if (!dragging || !canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const scaleX = layout.canvas_width / rect.width;
    const scaleY = layout.canvas_height / rect.height;
    const dx = (e.clientX - dragging.startClientX) * scaleX;
    const dy = (e.clientY - dragging.startClientY) * scaleY;
    const nx = Math.round(Math.max(0, Math.min(layout.canvas_width - 80, dragging.origX + dx)));
    const ny = Math.round(Math.max(0, Math.min(layout.canvas_height - 40, dragging.origY + dy)));
    layout = {
      ...layout,
      widgets: layout.widgets.map((w) =>
        w.id === dragging!.id ? { ...w, x: nx, y: ny } : w,
      ),
    };
  }

  async function endDrag() {
    if (!dragging) return;
    const snapshot: ObsOverlayLayout = {
      ...layout,
      widgets: layout.widgets.map((w) => ({ ...w })),
    };
    saving = true;
    lastSyncedJson = JSON.stringify(snapshot);
    dragging = null;
    await persist(snapshot);
  }
</script>

<div class="p-4 rounded-2xl bg-zinc-900/75 border border-zinc-800 space-y-4 text-xs">
  <div class="flex flex-wrap items-center justify-between gap-3">
    <div>
      <div class="font-bold text-sm text-zinc-100">
        🎥 {tr(lang, 'Оверлей для стримов (OBS Browser Source)', 'Stream Overlay (OBS Browser Source)')}
      </div>
      <div class="text-zinc-400 mt-0.5">
        {tr(
          lang,
          'Добавляйте, перетаскивайте и удаляйте виджеты — изменения применяются в OBS мгновенно:',
          'Add, drag, and remove widgets — changes sync to OBS in real time:',
        )}
        <code class="text-sky-300 ml-1">http://127.0.0.1:7789/obs</code>
      </div>
    </div>
    <div class="flex flex-wrap gap-2">
      <button
        onclick={applyStreamerPreset}
        class="px-3 py-1.5 rounded-xl bg-amber-500/20 border border-amber-500/40 text-amber-300 hover:bg-amber-500/30 font-bold cursor-pointer"
      >
        🎬 {tr(lang, 'Пресет стримера', 'Streamer Preset')}
      </button>
      <button
        onclick={resetToDefault}
        class="px-3 py-1.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-300 font-semibold cursor-pointer"
      >
        {tr(lang, 'Сбросить', 'Reset')}
      </button>
      <button
        onclick={onCopyUrl}
        class="px-3.5 py-1.5 rounded-xl bg-sky-500/20 border border-sky-500/40 text-sky-300 hover:bg-sky-500/30 font-bold cursor-pointer"
      >
        📋 {tr(lang, 'Копировать URL OBS', 'Copy OBS URL')}
      </button>
    </div>
  </div>

  <!-- Add Widget Bar + Opacity -->
  <div class="flex flex-wrap items-center justify-between gap-3 p-3 rounded-xl bg-zinc-950 border border-zinc-800">
    <div class="flex flex-wrap items-center gap-1.5">
      <span class="text-[11px] font-bold text-zinc-400 mr-1">
        {tr(lang, 'Добавить виджет:', 'Add widget:')}
      </span>
      {#each WIDGET_KINDS as kind}
        {@const meta = WIDGET_META[kind]}
        <button
          onclick={() => addWidget(kind)}
          class="px-2.5 py-1 rounded-lg bg-zinc-900 hover:bg-zinc-800 border border-zinc-700 text-zinc-200 font-semibold cursor-pointer transition"
        >
          + {meta.icon} {lang === 'ru' ? meta.ru : meta.en}
        </button>
      {/each}
    </div>
    <label class="flex items-center gap-2 shrink-0">
      <span class="text-zinc-400">{tr(lang, 'Прозрачность OBS', 'OBS Opacity')}</span>
      <input
        type="range"
        min="0.35"
        max="1.0"
        step="0.05"
        bind:value={layout.opacity}
        onchange={() => persist(layout)}
        class="w-24 accent-sky-500"
      />
      <span class="font-mono text-sky-300 w-9 text-right">{Math.round(layout.opacity * 100)}%</span>
    </label>
  </div>

  <!-- Interactive 16:9 Canvas Preview (1920x1080 logical space) -->
  <div
    bind:this={canvasEl}
    class="relative w-full aspect-video rounded-xl overflow-hidden border border-zinc-700 bg-zinc-950 select-none"
    style="background-image: radial-gradient(rgba(255,255,255,0.06) 1px, transparent 1px); background-size: 20px 20px;"
    onpointermove={onPointerMove}
    onpointerup={endDrag}
    onpointerdown={() => (selectedId = null)}
  >
    <div class="absolute top-2 right-2 text-[10px] font-mono text-zinc-600 pointer-events-none">
      1920 × 1080 · {tr(lang, 'перетаскивайте виджеты мышкой', 'drag widgets to position')}
    </div>

    {#each layout.widgets as w (w.id)}
      {@const meta = WIDGET_META[w.kind] ?? WIDGET_META.speedometer}
      {@const leftPct = (w.x / layout.canvas_width) * 100}
      {@const topPct = (w.y / layout.canvas_height) * 100}
      {@const widthPct = ((meta.w * (w.scale || 1)) / layout.canvas_width) * 100}
      {@const heightPct = ((meta.h * (w.scale || 1)) / layout.canvas_height) * 100}
      <div
        style="left: {leftPct}%; top: {topPct}%; width: {widthPct}%; height: {heightPct}%; opacity: {w.visible ? layout.opacity : 0.3};"
        onpointerdown={(e) => startDrag(w, e)}
        class="absolute rounded-lg border-2 px-2 py-1 flex flex-col justify-between cursor-move transition-shadow overflow-hidden {meta.accent} {selectedId === w.id
          ? 'ring-2 ring-white shadow-xl z-20'
          : 'z-10'}"
      >
        <div class="flex items-center justify-between gap-1 text-[10px] font-bold leading-tight truncate">
          <span class="truncate">{meta.icon} {lang === 'ru' ? meta.ru : meta.en}</span>
          <button
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => removeWidget(w.id)}
            title={tr(lang, 'Удалить виджет', 'Remove widget')}
            class="px-1 rounded bg-black/40 hover:bg-red-600 text-white text-[9px] cursor-pointer shrink-0"
          >
            ✕
          </button>
        </div>
        <div class="text-[9px] font-mono opacity-80 truncate">
          {Math.round(w.x)}, {Math.round(w.y)} · {(w.scale || 1).toFixed(1)}×
        </div>
      </div>
    {/each}
  </div>

  <!-- Selected Widget Fine-Tune Controls + Active Widget List -->
  <div class="grid grid-cols-1 md:grid-cols-2 gap-3">
    <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2">
      <div class="text-[11px] font-bold uppercase tracking-wider text-zinc-400">
        {tr(lang, `Виджеты на сцене (${layout.widgets.length})`, `Widgets on canvas (${layout.widgets.length})`)}
      </div>
      {#if layout.widgets.length === 0}
        <div class="text-zinc-500 py-2">
          {tr(lang, 'Нет виджетов. Нажмите кнопку «+» выше, чтобы добавить.', 'No widgets yet. Click a "+" button above to add one.')}
        </div>
      {:else}
        <div class="space-y-1.5 max-h-44 overflow-y-auto pr-1">
          {#each layout.widgets as w (w.id)}
            {@const meta = WIDGET_META[w.kind] ?? WIDGET_META.speedometer}
            <div
              onclick={() => (selectedId = w.id)}
              onkeydown={(e) => e.key === 'Enter' && (selectedId = w.id)}
              role="button"
              tabindex="0"
              class="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg border cursor-pointer {selectedId === w.id
                ? 'bg-zinc-800 border-sky-500/60'
                : 'bg-zinc-900/70 border-zinc-800 hover:border-zinc-700'}"
            >
              <div class="truncate">
                <span class="font-semibold text-zinc-100">{meta.icon} {lang === 'ru' ? meta.ru : meta.en}</span>
                <span class="text-[10px] text-zinc-500 font-mono ml-1.5">({Math.round(w.x)}, {Math.round(w.y)})</span>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <button
                  onclick={(e) => {
                    e.stopPropagation();
                    toggleVisible(w.id);
                  }}
                  class="px-2 py-0.5 rounded text-[10px] font-bold cursor-pointer {w.visible
                    ? 'bg-emerald-500/20 text-emerald-300'
                    : 'bg-zinc-800 text-zinc-400'}"
                >
                  {w.visible ? tr(lang, 'Вкл', 'On') : tr(lang, 'Скрыт', 'Off')}
                </button>
                <button
                  onclick={(e) => {
                    e.stopPropagation();
                    removeWidget(w.id);
                  }}
                  class="px-2 py-0.5 rounded text-[10px] font-bold bg-red-500/15 text-red-300 hover:bg-red-500 hover:text-white cursor-pointer"
                >
                  {tr(lang, 'Удалить', 'Delete')}
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2.5">
      <div class="text-[11px] font-bold uppercase tracking-wider text-zinc-400">
        {tr(lang, 'Параметры выбранного виджета', 'Selected Widget Settings')}
      </div>
      {#if selectedWidget}
        {@const meta = WIDGET_META[selectedWidget.kind] ?? WIDGET_META.speedometer}
        <div class="font-bold text-zinc-100">{meta.icon} {lang === 'ru' ? meta.ru : meta.en}</div>
        <div class="grid grid-cols-2 gap-2">
          <label class="space-y-1">
            <span class="text-[10px] text-zinc-400">X (px)</span>
            <input
              type="number"
              min="0"
              max="1880"
              value={Math.round(selectedWidget.x)}
              onchange={(e) => {
                const v = Number((e.currentTarget as HTMLInputElement).value) || 0;
                layout = {
                  ...layout,
                  widgets: layout.widgets.map((w) =>
                    w.id === selectedWidget!.id ? { ...w, x: Math.max(0, Math.min(1880, v)) } : w,
                  ),
                };
                persist(layout);
              }}
              class="w-full px-2 py-1 rounded bg-zinc-900 border border-zinc-700 font-mono"
            />
          </label>
          <label class="space-y-1">
            <span class="text-[10px] text-zinc-400">Y (px)</span>
            <input
              type="number"
              min="0"
              max="1040"
              value={Math.round(selectedWidget.y)}
              onchange={(e) => {
                const v = Number((e.currentTarget as HTMLInputElement).value) || 0;
                layout = {
                  ...layout,
                  widgets: layout.widgets.map((w) =>
                    w.id === selectedWidget!.id ? { ...w, y: Math.max(0, Math.min(1040, v)) } : w,
                  ),
                };
                persist(layout);
              }}
              class="w-full px-2 py-1 rounded bg-zinc-900 border border-zinc-700 font-mono"
            />
          </label>
        </div>
        <label class="block space-y-1">
          <div class="flex justify-between text-[11px]">
            <span class="text-zinc-400">{tr(lang, 'Масштаб виджета', 'Widget Scale')}</span>
            <span class="font-mono text-sky-300">{Math.round((selectedWidget.scale || 1) * 100)}%</span>
          </div>
          <input
            type="range"
            min="0.6"
            max="1.6"
            step="0.05"
            value={selectedWidget.scale || 1}
            oninput={(e) => {
              const v = Number((e.currentTarget as HTMLInputElement).value) || 1;
              layout = {
                ...layout,
                widgets: layout.widgets.map((w) =>
                  w.id === selectedWidget!.id ? { ...w, scale: v } : w,
                ),
              };
            }}
            onchange={() => persist(layout)}
            class="w-full accent-sky-500"
          />
        </label>
      {:else}
        <div class="text-zinc-500 py-4 text-center">
          {tr(lang, 'Кликните на виджет на превью или в списке слева', 'Click a widget on the canvas or list to edit')}
        </div>
      {/if}
    </div>
  </div>
</div>
