<script lang="ts">
  import type { Gate2D, TrackConfig } from './types';
  import TrackMiniMap from './TrackMiniMap.svelte';

  interface Props {
    initialTrack: TrackConfig;
    truckX: number;
    truckZ: number;
    headingRad: number;
    showTruck: boolean;
    onSave: (track: TrackConfig) => Promise<void> | void;
    onCancel: () => void;
  }

  let {
    initialTrack,
    truckX = 0,
    truckZ = 0,
    headingRad = 0,
    showTruck = false,
    onSave,
    onCancel,
  }: Props = $props();

  // Deep clone initialTrack so edits are local until Save
  let draft = $state<TrackConfig>(JSON.parse(JSON.stringify(initialTrack)));
  let copiedMsg = $state(false);

  function gateCenter(g: Gate2D): { x: number; z: number } {
    return { x: (g.a.x + g.b.x) * 0.5, z: (g.a.z + g.b.z) * 0.5 };
  }

  function gateWidth(g: Gate2D): number {
    return Math.hypot(g.b.x - g.a.x, g.b.z - g.a.z);
  }

  function buildGate(
    index: number,
    kind: Gate2D['kind'],
    name: string,
    cx: number,
    cz: number,
    nx: number,
    nz: number,
    width: number,
  ): Gate2D {
    const len = Math.hypot(nx, nz) || 1;
    const ux = nx / len;
    const uz = nz / len;
    // Right perpendicular to normal
    const rx = -uz;
    const rz = ux;
    const half = Math.max(4, width) * 0.5;
    return {
      index,
      kind,
      name,
      a: { x: cx - rx * half, z: cz - rz * half },
      b: { x: cx + rx * half, z: cz + rz * half },
      normal: { x: ux, z: uz },
    };
  }

  function reindex() {
    draft.gates = draft.gates.map((g, i) => ({ ...g, index: i }));
  }

  function updateGateCoords(idx: number, newCx: number, newCz: number, newWidth: number) {
    if (!Number.isFinite(newCx) || !Number.isFinite(newCz) || !Number.isFinite(newWidth)) return;
    const g = draft.gates[idx];
    draft.gates[idx] = buildGate(
      idx,
      g.kind,
      g.name,
      newCx,
      newCz,
      g.normal.x,
      g.normal.z,
      newWidth,
    );
  }

  function snapGateToTruck(idx: number) {
    const g = draft.gates[idx];
    const w = gateWidth(g) || 30;
    const fx = -Math.sin(headingRad);
    const fz = -Math.cos(headingRad);
    draft.gates[idx] = buildGate(idx, g.kind, g.name, truckX, truckZ, fx, fz, w);
  }

  function insertGateAt(insertIndex: number, useTruckPose: boolean) {
    let cx = truckX;
    let cz = truckZ;
    let nx = -Math.sin(headingRad);
    let nz = -Math.cos(headingRad);
    let width = 30;

    if (!useTruckPose && draft.gates.length > 0) {
      const prev = draft.gates[Math.max(0, insertIndex - 1)];
      const next = draft.gates[Math.min(draft.gates.length - 1, insertIndex)];
      const pc = gateCenter(prev);
      const nc = gateCenter(next);
      if (prev !== next) {
        cx = (pc.x + nc.x) * 0.5;
        cz = (pc.z + nc.z) * 0.5;
        nx = nc.x - pc.x;
        nz = nc.z - pc.z;
      } else {
        cx = pc.x + prev.normal.x * 50;
        cz = pc.z + prev.normal.z * 50;
        nx = prev.normal.x;
        nz = prev.normal.z;
      }
      width = Math.round(gateWidth(prev)) || 30;
    }

    const kind: Gate2D['kind'] =
      draft.mode === 'circuit'
        ? insertIndex === 0
          ? 'start_finish'
          : 'sector'
        : insertIndex === draft.gates.length
          ? 'finish'
          : 'checkpoint';

    const gate = buildGate(
      insertIndex,
      kind,
      `Gate ${insertIndex + 1}`,
      cx,
      cz,
      nx,
      nz,
      width,
    );
    draft.gates.splice(insertIndex, 0, gate);
    reindex();
  }

  function deleteGate(idx: number) {
    draft.gates.splice(idx, 1);
    reindex();
  }

  function moveGate(idx: number, delta: number) {
    const target = idx + delta;
    if (target < 0 || target >= draft.gates.length) return;
    const [item] = draft.gates.splice(idx, 1);
    draft.gates.splice(target, 0, item);
    reindex();
  }

  async function copyJson() {
    reindex();
    await navigator.clipboard.writeText(JSON.stringify(draft, null, 2));
    copiedMsg = true;
    setTimeout(() => (copiedMsg = false), 2000);
  }

  async function handleSave() {
    reindex();
    await onSave(JSON.parse(JSON.stringify(draft)));
  }
</script>

<div class="p-5 rounded-2xl bg-zinc-900/80 border border-amber-500/40 space-y-5">
  <div class="flex flex-wrap items-center justify-between gap-2">
    <div>
      <h3 class="text-base font-black text-amber-400">Редактор трассы и точек</h3>
      <p class="text-[11px] text-zinc-400">
        Редактируйте координаты, ширину и порядок ворот, вставляйте точки между существующими и задавайте регламент.
      </p>
    </div>
    <div class="flex gap-2 text-xs">
      <button onclick={copyJson} class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer">
        {copiedMsg ? '✓ JSON скопирован' : 'Экспорт JSON'}
      </button>
      <button onclick={onCancel} class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-300 cursor-pointer">
        Отмена
      </button>
      <button onclick={handleSave} class="px-4 py-1.5 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer">
        Сохранить трассу
      </button>
    </div>
  </div>

  <!-- Track Metadata + Regulations + Live MiniMap -->
  <div class="flex flex-col lg:flex-row gap-4 items-start">
    <div class="flex-1 space-y-3 w-full text-xs">
      <div class="grid grid-cols-2 md:grid-cols-4 gap-2.5">
        <label class="col-span-2 space-y-1">
          <span class="text-zinc-400">Название трассы</span>
          <input bind:value={draft.name} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800" />
        </label>
        <label class="space-y-1">
          <span class="text-zinc-400">Режим</span>
          <select bind:value={draft.mode} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800">
            <option value="circuit">Кольцо (Circuit)</option>
            <option value="drag">Драг (Drag)</option>
          </select>
        </label>
        <label class="space-y-1">
          <span class="text-zinc-400">Кругов</span>
          <input type="number" bind:value={draft.laps} min="1" max="999" disabled={draft.mode === 'drag'} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800 disabled:opacity-40" />
        </label>
      </div>

      <!-- Regulations -->
      <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2">
        <div class="text-[11px] font-bold uppercase tracking-wider text-zinc-400">Регламент и античит трассы</div>
        <div class="grid grid-cols-2 md:grid-cols-4 gap-2.5 items-end">
          <label class="flex items-center gap-2 py-1.5 cursor-pointer">
            <input type="checkbox" bind:checked={draft.regulations.require_trailer} class="accent-amber-500" />
            <span>Обязателен прицеп</span>
          </label>
          <label class="flex items-center gap-2 py-1.5 cursor-pointer">
            <input type="checkbox" bind:checked={draft.regulations.allow_f7_repair} class="accent-amber-500" />
            <span>Разрешить F7</span>
          </label>
          <label class="space-y-1">
            <span class="text-zinc-400">Мин. груз (кг)</span>
            <input
              type="number"
              value={draft.regulations.min_cargo_mass_kg ?? ''}
              oninput={(e) => {
                const v = (e.currentTarget as HTMLInputElement).value;
                draft.regulations.min_cargo_mass_kg = v === '' ? null : Number(v);
              }}
              placeholder="Любой"
              class="w-full px-2 py-1 rounded bg-zinc-900 border border-zinc-800"
            />
          </label>
          <label class="space-y-1">
            <span class="text-zinc-400">Макс. износ (%)</span>
            <input
              type="number"
              bind:value={draft.regulations.max_damage_pct}
              min="1"
              max="100"
              class="w-full px-2 py-1 rounded bg-zinc-900 border border-zinc-800"
            />
          </label>
        </div>
      </div>
    </div>

    <TrackMiniMap
      gates={draft.gates}
      startZone={draft.start_zone}
      {truckX}
      {truckZ}
      {headingRad}
      {showTruck}
      mode={draft.mode}
      size={190}
    />
  </div>

  <!-- Gate Actions Toolbar -->
  <div class="flex flex-wrap items-center justify-between gap-2 text-xs">
    <span class="font-bold text-zinc-200">Точки / ворота трассы ({draft.gates.length})</span>
    <div class="flex flex-wrap gap-1.5">
      <button
        onclick={() => insertGateAt(0, showTruck)}
        class="px-2.5 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer"
      >
        + Вставить в начало
      </button>
      <button
        onclick={() => insertGateAt(draft.gates.length, showTruck)}
        class="px-3 py-1.5 rounded-lg bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold cursor-pointer"
      >
        + Добавить точку в конец {showTruck ? '(позиция авто)' : ''}
      </button>
    </div>
  </div>

  <!-- Gates Table -->
  <div class="overflow-x-auto rounded-xl border border-zinc-800 bg-zinc-950">
    <table class="w-full text-xs tabular-nums">
      <thead class="text-zinc-500 border-b border-zinc-800 bg-zinc-900/50">
        <tr class="text-left">
          <th class="py-2 px-2">#</th>
          <th class="px-2">Название</th>
          <th class="px-2">Тип</th>
          <th class="px-2">X</th>
          <th class="px-2">Z</th>
          <th class="px-2">Шир. (м)</th>
          <th class="px-2 text-right">Действия</th>
        </tr>
      </thead>
      <tbody>
        {#each draft.gates as g, i}
          {@const c = gateCenter(g)}
          {@const w = Math.round(gateWidth(g))}
          <tr class="border-b border-zinc-800/60 hover:bg-zinc-900/40">
            <td class="py-1.5 px-2 font-mono text-zinc-400">
              <div class="flex items-center gap-1">
                <span>{i}</span>
                <button onclick={() => moveGate(i, -1)} disabled={i === 0} class="px-1 text-zinc-400 hover:text-white disabled:opacity-25 cursor-pointer" title="Выше">↑</button>
                <button onclick={() => moveGate(i, 1)} disabled={i === draft.gates.length - 1} class="px-1 text-zinc-400 hover:text-white disabled:opacity-25 cursor-pointer" title="Ниже">↓</button>
              </div>
            </td>
            <td class="px-2">
              <input
                bind:value={g.name}
                class="w-28 px-2 py-1 rounded bg-zinc-900 border border-zinc-800 text-zinc-100"
              />
            </td>
            <td class="px-2">
              <select bind:value={g.kind} class="px-1.5 py-1 rounded bg-zinc-900 border border-zinc-800 text-zinc-200">
                <option value="start_finish">Start/Finish</option>
                <option value="sector">Sector</option>
                <option value="checkpoint">Checkpoint</option>
                <option value="finish">Finish</option>
              </select>
            </td>
            <td class="px-2">
              <input
                type="number"
                step="1"
                value={Number(c.x.toFixed(1))}
                onchange={(e) => updateGateCoords(i, Number((e.currentTarget as HTMLInputElement).value), c.z, w)}
                class="w-24 px-2 py-1 rounded bg-zinc-900 border border-zinc-800 font-mono"
              />
            </td>
            <td class="px-2">
              <input
                type="number"
                step="1"
                value={Number(c.z.toFixed(1))}
                onchange={(e) => updateGateCoords(i, c.x, Number((e.currentTarget as HTMLInputElement).value), w)}
                class="w-24 px-2 py-1 rounded bg-zinc-900 border border-zinc-800 font-mono"
              />
            </td>
            <td class="px-2">
              <input
                type="number"
                min="4"
                max="150"
                value={w}
                onchange={(e) => updateGateCoords(i, c.x, c.z, Number((e.currentTarget as HTMLInputElement).value))}
                class="w-16 px-2 py-1 rounded bg-zinc-900 border border-zinc-800 text-center font-mono"
              />
            </td>
            <td class="px-2 text-right">
              <div class="flex items-center justify-end gap-1">
                {#if showTruck}
                  <button
                    onclick={() => snapGateToTruck(i)}
                    class="px-2 py-1 rounded bg-sky-500/20 text-sky-300 hover:bg-sky-500/30 cursor-pointer"
                    title="Переместить точку на текущую позицию грузовика"
                  >
                    📍 Сюда
                  </button>
                {/if}
                <button
                  onclick={() => insertGateAt(i + 1, false)}
                  class="px-2 py-1 rounded bg-emerald-500/20 text-emerald-300 hover:bg-emerald-500/30 cursor-pointer"
                  title="Вставить новую точку между этой и следующей"
                >
                  + После
                </button>
                <button
                  onclick={() => deleteGate(i)}
                  class="px-2 py-1 rounded bg-red-500/20 text-red-300 hover:bg-red-500/30 cursor-pointer"
                  title="Удалить точку"
                >
                  ✕
                </button>
              </div>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
</div>
