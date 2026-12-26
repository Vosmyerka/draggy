<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import {
    formatMs,
    formatSpeed,
    type DriverInfo,
    type DriverRole,
    type FalseStartPolicy,
    type HudSnapshot,
    type TrackConfig,
  } from './types';
  import { tr, type Lang } from './i18n';
  import TournamentPanel from './TournamentPanel.svelte';

  let {
    hud,
    savedTracks = [],
    lang = 'ru',
    onStatus,
    onError,
    onSelectTrack,
  }: {
    hud: HudSnapshot;
    savedTracks: TrackConfig[];
    lang: Lang;
    onStatus: (msg: string) => void;
    onError: (msg: string) => void;
    onSelectTrack: (track: TrackConfig) => Promise<void>;
  } = $props();

  let countdownDelayMs = $state(5000);
  let customAnnouncement = $state('');
  let announcementKind = $state<'info' | 'warn' | 'red_flag'>('info');
  let fsPolicyMode = $state<'warn_only' | 'time_penalty' | 'dsq' | 'auto_restart'>('warn_only');
  let fsPenaltySec = $state(5);
  let dnfTimeoutSec = $state(0);
  let selectedTrackId = $state('');
  let confirmKickId = $state<string | null>(null);
  let panelTab = $state<'control' | 'tournament'>('control');
  let lastServerPolicyKey = '';
  let lastServerDnf = -1;

  // Only sync local config controls when the server's values ACTUALLY change (prevents 30Hz snap-back!)
  $effect(() => {
    const pol = hud.false_start_policy;
    if (pol) {
      const key = JSON.stringify(pol);
      if (key !== lastServerPolicyKey) {
        lastServerPolicyKey = key;
        fsPolicyMode = pol.mode;
        if (pol.mode === 'time_penalty') {
          fsPenaltySec = pol.seconds;
        }
      }
    }
    const srvDnf = hud.dnf_timeout_sec ?? 0;
    if (srvDnf !== lastServerDnf) {
      lastServerDnf = srvDnf;
      dnfTimeoutSec = srvDnf;
    }
  });

  const isAdmin = $derived(Boolean(hud.is_host));
  const isJudge = $derived(Boolean(hud.is_judge));
  const anyExplicitJudge = $derived((hud.drivers ?? []).some((d) => d.role === 'judge'));
  const racers = $derived(
    (hud.drivers ?? []).filter((d) => (d.role ?? (d.spectator ? 'spectator' : 'racer')) === 'racer'),
  );
  const falseStartDrivers = $derived((hud.drivers ?? []).filter((d) => d.false_start));
  const raceActive = $derived(
    hud.room_phase === 'countdown' || hud.room_phase === 'racing' || hud.room_phase === 'finished',
  );

  // Merge standings data with DriverInfo for the live race monitor
  const liveMonitorRows = $derived.by(() => {
    const standingById = new Map((hud.standings ?? []).map((s) => [s.driver_id, s]));
    const list = racers.map((d) => {
      const st = standingById.get(d.driver_id);
      return {
        driver: d,
        position: st?.position ?? 99,
        lap: st?.lap ?? 0,
        gapMs: st?.gap_to_leader_ms ?? null,
        speedKph: st?.speed_kph ?? d.speed_kph ?? 0,
        gear: st?.gear ?? d.gear ?? 0,
        elapsedMs: st?.elapsed_ms ?? d.elapsed_ms ?? 0,
        falseStart: Boolean(st?.false_start || d.false_start),
        penaltyMs: st?.penalty_ms ?? d.penalty_ms ?? 0,
        status: st?.status ?? d.status,
        valid: st?.valid ?? true,
      };
    });
    list.sort((a, b) => a.position - b.position || a.driver.name.localeCompare(b.driver.name));
    return list;
  });

  async function startLights() {
    try {
      await invoke('host_start_countdown', { delayMs: countdownDelayMs });
      onStatus(tr(lang, `Запущен светофор (${countdownDelayMs / 1000}с)`, `Countdown started (${countdownDelayMs / 1000}s)`));
    } catch (e) {
      onError(String(e));
    }
  }

  async function startRolling() {
    try {
      await invoke('judge_start_rolling');
      onStatus(tr(lang, 'Старт с хода открыт! Гонщики могут пересекать линию.', 'Rolling start open! Racers may cross the start line.'));
    } catch (e) {
      onError(String(e));
    }
  }

  async function finishRace() {
    try {
      await invoke('judge_finish_race');
      onStatus(tr(lang, 'Заезд завершён судьёй — протокол сохранён', 'Race finished by Judge — results saved'));
    } catch (e) {
      onError(String(e));
    }
  }

  async function resetRace() {
    try {
      await invoke('reset_local_race');
      onStatus(tr(lang, 'Заезд сброшен в лобби', 'Race reset to lobby'));
    } catch (e) {
      onError(String(e));
    }
  }

  async function saveRaceConfig() {
    const policy: FalseStartPolicy =
      fsPolicyMode === 'time_penalty'
        ? { mode: 'time_penalty', seconds: Math.max(1, Math.min(60, Number(fsPenaltySec) || 5)) }
        : { mode: fsPolicyMode };
    try {
      await invoke('judge_set_room_race_config', {
        falseStartPolicy: policy,
        dnfTimeoutSec: Math.max(0, Math.min(600, Number(dnfTimeoutSec) || 0)),
      });
      onStatus(tr(lang, 'Регламент старта обновлён', 'Race start regulations updated'));
    } catch (e) {
      onError(String(e));
    }
  }

  async function sendAnnouncement(text: string, kind: 'info' | 'warn' | 'red_flag') {
    if (!text.trim()) return;
    try {
      await invoke('judge_announce', { text: text.trim(), kind });
      if (text === customAnnouncement) customAnnouncement = '';
      onStatus(tr(lang, `Объявление отправлено: ${text.trim()}`, `Announcement sent: ${text.trim()}`));
    } catch (e) {
      onError(String(e));
    }
  }

  async function setDriverStatus(driverId: string, status: string, name: string) {
    try {
      await invoke('judge_set_driver_status', { targetDriverId: driverId, status });
      onStatus(`${name}: ${status.toUpperCase()}`);
    } catch (e) {
      onError(String(e));
    }
  }

  async function addPenalty(driverId: string, penaltyMs: number, name: string) {
    try {
      await invoke('judge_add_penalty', { targetDriverId: driverId, penaltyMs });
      onStatus(
        penaltyMs === 0
          ? tr(lang, `Штраф снят: ${name}`, `Penalty cleared: ${name}`)
          : tr(lang, `Штраф +${penaltyMs / 1000}с: ${name}`, `Penalty +${penaltyMs / 1000}s: ${name}`),
      );
    } catch (e) {
      onError(String(e));
    }
  }

  async function toggleParticipantSelected(driver: DriverInfo) {
    const currentSelected = racers
      .filter((r) => r.selected_for_race !== false)
      .map((r) => r.driver_id);
    const exists = currentSelected.includes(driver.driver_id);
    const next = exists
      ? currentSelected.filter((id) => id !== driver.driver_id)
      : [...currentSelected, driver.driver_id];
    if (next.length === 0) {
      onError(tr(lang, 'Нужно выбрать хотя бы одного гонщика', 'Select at least one racer'));
      return;
    }
    try {
      await invoke('judge_set_selected_drivers', { driverIds: next });
    } catch (e) {
      onError(String(e));
    }
  }

  async function selectAllRacers() {
    try {
      await invoke('judge_set_selected_drivers', { driverIds: racers.map((r) => r.driver_id) });
      onStatus(tr(lang, 'Выбраны все гонщики', 'All racers selected'));
    } catch (e) {
      onError(String(e));
    }
  }

  async function selectFirstTwoRacers() {
    if (racers.length < 2) return;
    try {
      await invoke('judge_set_selected_drivers', { driverIds: racers.slice(0, 2).map((r) => r.driver_id) });
      onStatus(tr(lang, 'Выбрана пара (2 гонщика)', 'Selected pair (2 racers)'));
    } catch (e) {
      onError(String(e));
    }
  }

  async function changeRole(driverId: string, role: DriverRole, name: string) {
    try {
      await invoke('host_set_driver_role', { targetDriverId: driverId, role });
      onStatus(tr(lang, `Роль ${name} изменена на ${role}`, `Changed ${name}'s role to ${role}`));
    } catch (e) {
      onError(String(e));
    }
  }

  async function transferAdmin(driverId: string, name: string) {
    try {
      await invoke('transfer_admin', { targetDriverId: driverId });
      onStatus(tr(lang, `Права админа переданы: ${name}`, `Admin transferred to ${name}`));
    } catch (e) {
      onError(String(e));
    }
  }

  async function kickUser(driverId: string, name: string) {
    try {
      await invoke('kick_driver', { targetDriverId: driverId });
      onStatus(tr(lang, `Участник исключён: ${name}`, `Kicked: ${name}`));
    } catch (e) {
      onError(String(e));
    }
  }

  async function applySelectedTrack() {
    const found = savedTracks.find((t) => t.id === selectedTrackId);
    if (!found) return;
    await onSelectTrack(found);
  }

  async function applyRegulationPreset(preset: 'free' | 'trailer20t' | 'strict') {
    const regulations =
      preset === 'free'
        ? {
            require_trailer: false,
            min_cargo_mass_kg: null,
            max_cargo_mass_kg: null,
            max_damage_pct: 100.0,
            allow_f7_repair: true,
            teleport_threshold_m: 150.0,
          }
        : preset === 'trailer20t'
          ? {
              require_trailer: true,
              min_cargo_mass_kg: 20000,
              max_cargo_mass_kg: null,
              max_damage_pct: 25.0,
              allow_f7_repair: false,
              teleport_threshold_m: 80.0,
            }
          : {
              require_trailer: false,
              min_cargo_mass_kg: null,
              max_cargo_mass_kg: null,
              max_damage_pct: 10.0,
              allow_f7_repair: false,
              teleport_threshold_m: 60.0,
            };
    try {
      await invoke('host_update_regulations', { regulations });
      onStatus(
        preset === 'free'
          ? tr(lang, 'Регламент: Свободный (без ограничений)', 'Regulations: Free (no restrictions)')
          : preset === 'trailer20t'
            ? tr(lang, 'Регламент: С прицепом 20т+, без F7', 'Regulations: Trailer 20t+, no F7')
            : tr(lang, 'Регламент: Строгий (урон <10%, без F7)', 'Regulations: Strict (damage <10%, no F7)'),
      );
    } catch (e) {
      onError(String(e));
    }
  }
</script>

<div class="max-w-5xl space-y-5">
  <!-- Header -->
  <div class="flex flex-wrap items-center justify-between gap-3">
    <div>
      <h2 class="text-xl font-black flex items-center gap-2">
        <span>⚖️</span>
        <span>{tr(lang, 'Панель Админа и Судьи', 'Admin & Judge Control Panel')}</span>
      </h2>
      <p class="text-xs text-zinc-400 mt-1">
        {tr(lang, 'Комната', 'Room')} <strong class="text-amber-400 font-mono">{hud.room_code}</strong>
        · {tr(lang, 'Фаза:', 'Phase:')}
        <strong class="uppercase {raceActive ? 'text-emerald-400' : 'text-zinc-200'}">{hud.room_phase}</strong>
        {#if hud.track_name}
          · {tr(lang, 'Трасса:', 'Track:')} <strong class="text-zinc-200">{hud.track_name}</strong>
        {/if}
      </p>
    </div>
    <div class="flex items-center gap-2 text-xs">
      {#if isAdmin}
        <span class="px-2.5 py-1 rounded-lg bg-amber-500/20 border border-amber-500/40 text-amber-300 font-bold">
          👑 {tr(lang, 'Админ (роли / кик / трасса)', 'Admin (roles / kick / track)')}
        </span>
      {/if}
      {#if isJudge}
        <span class="px-2.5 py-1 rounded-lg bg-purple-500/20 border border-purple-500/40 text-purple-300 font-bold">
          ⚖️ {tr(lang, 'Судья (управление заездом)', 'Judge (race control)')}
        </span>
      {/if}
    </div>
  </div>

  <!-- Sub-tab Switcher: Race Control vs Tournament/Championship -->
  <div class="flex flex-wrap items-center gap-2 text-xs">
    <button
      onclick={() => (panelTab = 'control')}
      class="px-3.5 py-2 rounded-xl font-bold cursor-pointer {panelTab === 'control'
        ? 'bg-purple-500 text-zinc-950'
        : 'bg-zinc-900 border border-zinc-800 text-zinc-300 hover:text-white'}"
    >
      ⚖️ {tr(lang, 'Управление заездом и участники', 'Race Control & Users')}
    </button>
    <button
      onclick={() => (panelTab = 'tournament')}
      class="px-3.5 py-2 rounded-xl font-bold cursor-pointer {panelTab === 'tournament'
        ? 'bg-amber-500 text-zinc-950'
        : 'bg-zinc-900 border border-zinc-800 text-zinc-300 hover:text-white'}"
    >
      🏆 {tr(lang, 'Турнирная сетка / Чемпионат', 'Bracket / Championship')}
    </button>
  </div>

  <!-- Server Error Banner (e.g. if connected to an outdated VPS draggy-server) -->
  {#if hud.server_error_msg}
    <div class="p-3 rounded-xl bg-red-500/15 border border-red-500/40 text-red-200 text-xs">
      ⚠️ <strong>{tr(lang, 'Ответ сервера:', 'Server response:')}</strong> {hud.server_error_msg}
    </div>
  {/if}

  {#if panelTab === 'tournament'}
    <TournamentPanel {hud} {lang} {onStatus} {onError} />
  {:else}

  <!-- False Start Alert Banner (visible ONLY to Admin & Judge here) -->
  {#if falseStartDrivers.length > 0}
    <div class="p-3.5 rounded-2xl bg-red-600/20 border-2 border-red-500 flex flex-wrap items-center justify-between gap-3">
      <div class="flex items-center gap-2.5">
        <span class="text-xl">🚨</span>
        <div>
          <div class="text-sm font-black text-red-300 uppercase tracking-wide">
            {tr(lang, 'Зафиксирован фальстарт!', 'False Start Detected!')}
          </div>
          <div class="text-xs text-red-100 mt-0.5">
            {tr(lang, 'Нарушители:', 'Offenders:')}
            <strong>{falseStartDrivers.map((d) => d.name).join(', ')}</strong>
          </div>
        </div>
      </div>
      {#if isJudge}
        <button
          onclick={resetRace}
          class="px-3.5 py-1.5 rounded-xl bg-red-500 hover:bg-red-400 text-white font-bold text-xs cursor-pointer"
        >
          🚩 {tr(lang, 'Рестарт заезда', 'Restart Race')}
        </button>
      {/if}
    </div>
  {/if}

  <!-- ==================== JUDGE SECTION: RACE CONTROL ==================== -->
  {#if isJudge}
    <section class="p-4 rounded-2xl bg-zinc-900/75 border border-purple-500/30 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h3 class="text-sm font-black text-purple-300 uppercase tracking-wider">
          🏁 {tr(lang, 'Управление заездом (Судья)', 'Race Control (Judge)')}
        </h3>
        <div class="flex items-center gap-2 text-xs">
          <span class="text-zinc-400">{tr(lang, 'Задержка светофора:', 'Lights delay:')}</span>
          <select
            bind:value={countdownDelayMs}
            class="px-2 py-1 rounded-lg bg-zinc-950 border border-zinc-700 text-zinc-200 font-mono"
          >
            <option value={3000}>3s</option>
            <option value={5000}>5s</option>
            <option value={7000}>7s</option>
          </select>
        </div>
      </div>

      <!-- Primary Action Buttons -->
      <div class="grid grid-cols-2 md:grid-cols-4 gap-2.5 text-xs">
        <button
          onclick={startLights}
          class="py-2.5 px-3 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-black cursor-pointer shadow-lg shadow-emerald-500/15"
        >
          🚦 {tr(lang, 'Старт (Светофор)', 'Start (Lights)')}
        </button>
        <button
          onclick={startRolling}
          class="py-2.5 px-3 rounded-xl bg-sky-500 hover:bg-sky-400 text-zinc-950 font-black cursor-pointer"
        >
          ⚡ {tr(lang, 'Старт с хода', 'Rolling Start')}
        </button>
        <button
          onclick={finishRace}
          disabled={!raceActive || hud.room_phase === 'finished'}
          class="py-2.5 px-3 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-black cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
        >
          🏁 {tr(lang, 'Завершить заезд', 'Finish Race')}
        </button>
        <button
          onclick={resetRace}
          class="py-2.5 px-3 rounded-xl bg-zinc-800 hover:bg-red-500/80 hover:text-white text-zinc-200 font-bold border border-zinc-700 cursor-pointer"
        >
          🔄 {tr(lang, 'Сброс / Рестарт', 'Reset / Restart')}
        </button>
      </div>

      <!-- False Start Policy & DNF Timeout -->
      <div class="grid grid-cols-1 md:grid-cols-3 gap-3 p-3 rounded-xl bg-zinc-950 border border-zinc-800 text-xs items-end">
        <label class="space-y-1">
          <span class="text-zinc-400">{tr(lang, 'Политика фальстарта', 'False Start Policy')}</span>
          <select
            bind:value={fsPolicyMode}
            onchange={saveRaceConfig}
            class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-900 border border-zinc-700 text-zinc-100"
          >
            <option value="warn_only">{tr(lang, 'Пометка ФАЛЬСТАРТ (невалид)', 'Flag False Start (invalid)')}</option>
            <option value="time_penalty">{tr(lang, 'Временной штраф (+сек)', 'Time Penalty (+sec)')}</option>
            <option value="dsq">{tr(lang, 'Автоматический DSQ', 'Automatic DSQ')}</option>
            <option value="auto_restart">{tr(lang, 'Красный флаг (авто-рестарт)', 'Red Flag (auto-restart)')}</option>
          </select>
        </label>

        {#if fsPolicyMode === 'time_penalty'}
          <label class="space-y-1">
            <span class="text-zinc-400">{tr(lang, 'Штраф за фальстарт (сек)', 'Penalty (seconds)')}</span>
            <div class="flex gap-1.5">
              <input
                type="number"
                min="1"
                max="60"
                bind:value={fsPenaltySec}
                class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-900 border border-zinc-700 text-zinc-100 font-mono"
              />
              <button
                onclick={saveRaceConfig}
                class="px-3 py-1.5 rounded-lg bg-amber-500 text-zinc-950 font-bold cursor-pointer"
              >
                OK
              </button>
            </div>
          </label>
        {/if}

        <label class="space-y-1">
          <span class="text-zinc-400">{tr(lang, 'Авто-DNF после финиша лидера', 'Auto-DNF after leader finishes')}</span>
          <select
            bind:value={dnfTimeoutSec}
            onchange={saveRaceConfig}
            class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-900 border border-zinc-700 text-zinc-100"
          >
            <option value={0}>{tr(lang, 'Выкл (ждать вручную)', 'Off (manual finish)')}</option>
            <option value={30}>30 {tr(lang, 'сек', 'sec')}</option>
            <option value={60}>60 {tr(lang, 'сек', 'sec')}</option>
            <option value={120}>120 {tr(lang, 'сек', 'sec')}</option>
          </select>
        </label>
      </div>

      <!-- Quick HUD Announcements -->
      <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2 text-xs">
        <div class="text-[11px] font-bold text-zinc-400 uppercase">
          📢 {tr(lang, 'Объявления на HUD всем участникам', 'HUD Announcements to All Drivers')}
        </div>
        <div class="flex flex-wrap gap-1.5">
          <button
            onclick={() => sendAnnouncement(tr(lang, 'Внимание! На старт!', 'Attention! Line up at start!'), 'info')}
            class="px-2.5 py-1 rounded-lg bg-sky-500/15 hover:bg-sky-500/30 border border-sky-500/30 text-sky-300 cursor-pointer"
          >
            🚦 {tr(lang, 'На старт!', 'Line up!')}
          </button>
          <button
            onclick={() => sendAnnouncement(tr(lang, 'Готовность 10 секунд!', '10 seconds to start!'), 'warn')}
            class="px-2.5 py-1 rounded-lg bg-amber-500/15 hover:bg-amber-500/30 border border-amber-500/30 text-amber-300 cursor-pointer"
          >
            ⏱ {tr(lang, '10 сек!', '10 sec!')}
          </button>
          <button
            onclick={() => sendAnnouncement(tr(lang, 'ФАЛЬСТАРТ — возвращаемся на старт!', 'FALSE START — return to start!'), 'red_flag')}
            class="px-2.5 py-1 rounded-lg bg-red-500/15 hover:bg-red-500/30 border border-red-500/30 text-red-300 cursor-pointer"
          >
            🚨 {tr(lang, 'Фальстарт — рестарт', 'False start — restart')}
          </button>
          <button
            onclick={() => sendAnnouncement(tr(lang, 'КРАСНЫЙ ФЛАГ — гонка остановлена!', 'RED FLAG — race stopped!'), 'red_flag')}
            class="px-2.5 py-1 rounded-lg bg-red-600/20 hover:bg-red-600/40 border border-red-500/40 text-red-200 cursor-pointer"
          >
            🚩 {tr(lang, 'Красный флаг', 'Red Flag')}
          </button>
        </div>
        <div class="flex gap-2">
          <select
            bind:value={announcementKind}
            class="px-2 py-1.5 rounded-lg bg-zinc-900 border border-zinc-700 text-zinc-200"
          >
            <option value="info">Info</option>
            <option value="warn">Warn</option>
            <option value="red_flag">Red Flag</option>
          </select>
          <input
            bind:value={customAnnouncement}
            onkeydown={(e) => {
              if (e.key === 'Enter') sendAnnouncement(customAnnouncement, announcementKind);
            }}
            placeholder={tr(lang, 'Своё сообщение поверх игры...', 'Custom HUD banner message...')}
            class="flex-1 px-3 py-1.5 rounded-lg bg-zinc-900 border border-zinc-700 text-zinc-100"
          />
          <button
            onclick={() => sendAnnouncement(customAnnouncement, announcementKind)}
            class="px-3.5 py-1.5 rounded-lg bg-purple-500 hover:bg-purple-400 text-zinc-950 font-bold cursor-pointer"
          >
            {tr(lang, 'Отправить', 'Send')}
          </button>
        </div>
      </div>
    </section>
  {:else if isAdmin && anyExplicitJudge}
    <div class="p-3.5 rounded-xl bg-zinc-900/70 border border-zinc-800 text-xs text-zinc-400">
      ⚖️ {tr(lang, 'В комнате назначен отдельный судья — управление стартом, финишем и штрафами передано судье. Вы управляете ролями, участниками и трассой.', 'An explicit Judge is assigned — race start, finish, and penalties are managed by the Judge. You manage roles, participants, and track.')}
    </div>
  {/if}

  <!-- ==================== LIVE RACE MONITOR & PARTICIPANT SELECTION ==================== -->
  <section class="p-4 rounded-2xl bg-zinc-900/75 border border-zinc-800 space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h3 class="text-sm font-black text-zinc-100">
          📊 {tr(lang, 'Текущая гонка и выбор участников заезда', 'Live Race Telemetry & Heat Selection')}
        </h3>
        <p class="text-[11px] text-zinc-400">
          {tr(lang, 'Выбирайте, кто едет следующий заезд (работает и для Драга, и для Кольца), следите за скоростью, временем, позицией на старте и фальстартами.', 'Select participants for the next heat (works for both Drag & Circuit), monitor live speed, time, staging, and false starts.')}
        </p>
      </div>
      {#if isJudge && racers.length > 0}
        <div class="flex gap-1.5 text-xs">
          <button
            onclick={selectAllRacers}
            class="px-2.5 py-1 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer"
          >
            {tr(lang, 'Выбрать всех', 'Select All')}
          </button>
          {#if racers.length >= 2}
            <button
              onclick={selectFirstTwoRacers}
              class="px-2.5 py-1 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-amber-300 cursor-pointer"
            >
              {tr(lang, 'Пара (2)', 'Pair (2)')}
            </button>
          {/if}
        </div>
      {/if}
    </div>

    {#if liveMonitorRows.length === 0}
      <div class="p-4 rounded-xl bg-zinc-950 border border-zinc-800 text-xs text-zinc-500 text-center">
        {tr(lang, 'Нет участников с ролью «Гонщик» в комнате.', 'No participants with the Racer role in the room.')}
      </div>
    {:else}
      <div class="overflow-x-auto">
        <table class="w-full text-xs tabular-nums">
          <thead class="text-zinc-500 border-b border-zinc-800 text-left">
            <tr>
              {#if isJudge}
                <th class="py-1.5 pr-2">{tr(lang, 'В заезде', 'In Heat')}</th>
              {/if}
              <th class="py-1.5 pr-2">#</th>
              <th class="pr-2">{tr(lang, 'Гонщик', 'Driver')}</th>
              <th class="pr-2">{tr(lang, 'Статус / Старт', 'Status / Staging')}</th>
              <th class="pr-2">{tr(lang, 'Скорость', 'Speed')}</th>
              <th class="pr-2">{tr(lang, 'Время', 'Time')}</th>
              <th class="pr-2">{tr(lang, 'Штраф / Фальстарт', 'Penalty / FS')}</th>
              {#if isJudge}
                <th class="text-right">{tr(lang, 'Действия судьи', 'Judge Actions')}</th>
              {/if}
            </tr>
          </thead>
          <tbody>
            {#each liveMonitorRows as row}
              {@const sp = formatSpeed(row.speedKph, hud.game, hud.speed_unit)}
              {@const selected = row.driver.selected_for_race !== false}
              <tr class="border-b border-zinc-800/50 {!selected ? 'opacity-50' : ''} {row.falseStart ? 'bg-red-500/10' : ''}">
                {#if isJudge}
                  <td class="py-2 pr-2">
                    <input
                      type="checkbox"
                      checked={selected}
                      onchange={() => toggleParticipantSelected(row.driver)}
                      class="w-4 h-4 accent-amber-500 cursor-pointer"
                      title={tr(lang, 'Участвует в текущем/следующем заезде', 'Participates in current/next heat')}
                    />
                  </td>
                {/if}
                <td class="py-2 pr-2 font-black {row.position === 1 ? 'text-amber-400' : 'text-zinc-400'}">
                  {row.position < 99 ? `P${row.position}` : '—'}
                </td>
                <td class="pr-2">
                  <div class="font-bold text-zinc-100">{row.driver.name}</div>
                  <div class="text-[10px] text-zinc-500">{row.driver.truck_label}</div>
                </td>
                <td class="pr-2">
                  <div class="flex flex-wrap items-center gap-1">
                    <span class="px-1.5 py-0.5 rounded text-[10px] font-bold uppercase {row.status === 'finished'
                      ? 'bg-emerald-500/20 text-emerald-300'
                      : row.status === 'running'
                        ? 'bg-sky-500/20 text-sky-300'
                        : row.status === 'dsq'
                          ? 'bg-red-500/25 text-red-300'
                          : row.status === 'dnf'
                            ? 'bg-amber-500/20 text-amber-300'
                            : 'bg-zinc-800 text-zinc-300'}">
                      {row.status}
                    </span>
                    {#if hud.room_phase === 'lobby'}
                      {#if row.driver.in_start_zone}
                        <span class="px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 text-[10px] font-semibold">
                          🟢 {tr(lang, 'На старте', 'Staged')}
                        </span>
                      {:else if row.speedKph > 2}
                        <span class="px-1.5 py-0.5 rounded bg-amber-500/15 text-amber-300 text-[10px]">
                          🟡 {tr(lang, 'Едет', 'Moving')}
                        </span>
                      {/if}
                      {#if row.driver.ready}
                        <span class="px-1.5 py-0.5 rounded bg-emerald-500/20 text-emerald-300 text-[10px] font-bold">
                          ✓ {tr(lang, 'Готов', 'Ready')}
                        </span>
                      {/if}
                    {/if}
                  </div>
                </td>
                <td class="pr-2 font-mono font-bold text-sky-300">
                  {Math.round(sp.value)} <span class="text-[10px] text-zinc-400">{sp.unit}</span>
                  {#if row.gear > 0}
                    <span class="text-[10px] text-amber-400 ml-1">G{row.gear}</span>
                  {/if}
                </td>
                <td class="pr-2 font-mono">
                  <div class="font-bold text-emerald-300">{row.elapsedMs > 0 ? formatMs(row.elapsedMs) : '--.--'}</div>
                  {#if row.position > 1 && row.gapMs != null}
                    <div class="text-[10px] text-zinc-400">+{formatMs(row.gapMs)}</div>
                  {/if}
                </td>
                <td class="pr-2">
                  <div class="flex flex-wrap items-center gap-1">
                    {#if row.falseStart}
                      <span class="px-1.5 py-0.5 rounded bg-red-600 text-white text-[10px] font-black">
                        🚨 {tr(lang, 'ФАЛЬСТАРТ', 'FALSE START')}
                      </span>
                    {/if}
                    {#if row.penaltyMs > 0}
                      <span class="px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-300 font-mono text-[10px] font-bold">
                        +{(row.penaltyMs / 1000).toFixed(1)}s
                      </span>
                    {/if}
                    {#if !row.falseStart && row.penaltyMs === 0}
                      <span class="text-zinc-600">—</span>
                    {/if}
                  </div>
                </td>
                {#if isJudge}
                  <td class="text-right">
                    <div class="inline-flex items-center gap-1">
                      <button
                        onclick={() => addPenalty(row.driver.driver_id, 5000, row.driver.name)}
                        class="px-2 py-0.5 rounded bg-amber-500/15 hover:bg-amber-500/30 text-amber-300 font-mono cursor-pointer"
                        title={tr(lang, 'Добавить штраф +5 секунд', 'Add +5s penalty')}
                      >
                        +5s
                      </button>
                      {#if row.penaltyMs > 0}
                        <button
                          onclick={() => addPenalty(row.driver.driver_id, 0, row.driver.name)}
                          class="px-1.5 py-0.5 rounded bg-zinc-800 hover:bg-zinc-700 text-zinc-300 cursor-pointer"
                          title={tr(lang, 'Снять штраф', 'Clear penalty')}
                        >
                          ✕
                        </button>
                      {/if}
                      <button
                        onclick={() => setDriverStatus(row.driver.driver_id, 'dnf', row.driver.name)}
                        class="px-2 py-0.5 rounded bg-zinc-800 hover:bg-amber-500 hover:text-zinc-950 text-zinc-300 font-bold cursor-pointer"
                      >
                        DNF
                      </button>
                      <button
                        onclick={() => setDriverStatus(row.driver.driver_id, 'dsq', row.driver.name)}
                        class="px-2 py-0.5 rounded bg-red-500/20 hover:bg-red-500 hover:text-white text-red-300 font-bold cursor-pointer"
                      >
                        DSQ
                      </button>
                    </div>
                  </td>
                {/if}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>

  <!-- ==================== ADMIN SECTION: USERS, ROLES & TRACK ==================== -->
  <section class="p-4 rounded-2xl bg-zinc-900/75 border {isAdmin ? 'border-amber-500/30' : 'border-zinc-800'} space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h3 class="text-sm font-black text-amber-300 uppercase tracking-wider">
          👥 {tr(lang, 'Участники комнаты и роли', 'Room Users & Roles')} ({hud.drivers.length})
        </h3>
        {#if !isAdmin}
          <p class="text-[11px] text-zinc-400">
            {tr(lang, 'Изменение ролей, кик и выбор трассы доступны только Админу комнаты.', 'Role editing, kicking, and track selection are Admin-only.')}
          </p>
        {/if}
      </div>
      {#if isAdmin && savedTracks.length > 0}
        <div class="flex items-center gap-1.5 text-xs">
          <select
            bind:value={selectedTrackId}
            class="px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-700 text-zinc-200 max-w-52"
          >
            <option value="">{tr(lang, 'Сменить трассу комнаты...', 'Change room track...')}</option>
            {#each savedTracks as t}
              <option value={t.id}>{t.name} ({t.mode})</option>
            {/each}
          </select>
          <button
            onclick={applySelectedTrack}
            disabled={!selectedTrackId}
            class="px-3 py-1.5 rounded-lg bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold cursor-pointer disabled:opacity-40"
          >
            {tr(lang, 'Выбрать', 'Apply')}
          </button>
        </div>
      {/if}
    </div>

    {#if isAdmin && hud.track_name}
      <div class="flex flex-wrap items-center gap-1.5 p-2.5 rounded-xl bg-zinc-950 border border-zinc-800 text-[11px]">
        <span class="text-zinc-400 font-bold mr-1">📋 {tr(lang, 'Регламент комнаты:', 'Room Regulations:')}</span>
        <button
          onclick={() => applyRegulationPreset('free')}
          class="px-2.5 py-1 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer"
        >
          🟢 {tr(lang, 'Свободный', 'Free')}
        </button>
        <button
          onclick={() => applyRegulationPreset('trailer20t')}
          class="px-2.5 py-1 rounded-lg bg-sky-500/15 hover:bg-sky-500/30 border border-sky-500/30 text-sky-300 cursor-pointer"
        >
          🚛 {tr(lang, 'Прицеп 20т+ (без F7)', 'Trailer 20t+ (No F7)')}
        </button>
        <button
          onclick={() => applyRegulationPreset('strict')}
          class="px-2.5 py-1 rounded-lg bg-red-500/15 hover:bg-red-500/30 border border-red-500/30 text-red-300 cursor-pointer"
        >
          🔒 {tr(lang, 'Строгий (урон <10%, без F7)', 'Strict (Dmg <10%, No F7)')}
        </button>
      </div>
    {/if}

    <div class="space-y-1.5">
      {#each hud.drivers as d}
        {@const effRole: DriverRole = d.role ?? (d.spectator ? 'spectator' : 'racer')}
        {@const isRowHost = d.driver_id === hud.host_id}
        <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-xl bg-zinc-950 border border-zinc-800 text-xs">
          <div class="flex flex-wrap items-center gap-1.5">
            <span class="font-bold text-zinc-100">{d.name}</span>
            <span class="text-[11px] text-zinc-500">({d.truck_label})</span>
            {#if isRowHost}
              <span class="px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-300 text-[10px] font-bold">
                👑 {tr(lang, 'Админ', 'Admin')}
              </span>
            {/if}
            {#if effRole === 'judge' || (isRowHost && !anyExplicitJudge)}
              <span class="px-1.5 py-0.5 rounded bg-purple-500/20 text-purple-300 text-[10px] font-bold">
                ⚖️ {tr(lang, 'Судья', 'Judge')}
              </span>
            {/if}
            {#if effRole === 'spectator'}
              <span class="px-1.5 py-0.5 rounded bg-sky-500/20 text-sky-300 text-[10px] font-bold">
                👁 {tr(lang, 'Наблюдатель', 'Spectator')}
              </span>
            {:else if effRole === 'racer'}
              <span class="px-1.5 py-0.5 rounded bg-zinc-800 text-zinc-300 text-[10px]">
                🏎 {tr(lang, 'Гонщик', 'Racer')}
              </span>
            {/if}
            {#if d.false_start}
              <span class="px-1.5 py-0.5 rounded bg-red-600 text-white text-[10px] font-black">
                🚨 {tr(lang, 'ФАЛЬСТАРТ', 'FS')}
              </span>
            {/if}
          </div>

          {#if isAdmin}
            <div class="flex items-center gap-1.5">
              <select
                value={effRole}
                onchange={(e) =>
                  changeRole(d.driver_id, (e.currentTarget as HTMLSelectElement).value as DriverRole, d.name)}
                class="px-2 py-1 rounded-lg bg-zinc-900 border border-zinc-700 text-zinc-200 text-[11px] font-semibold cursor-pointer"
              >
                <option value="racer">🏎 {tr(lang, 'Гонщик', 'Racer')}</option>
                <option value="spectator">👁 {tr(lang, 'Наблюдатель', 'Spectator')}</option>
                <option value="judge">⚖️ {tr(lang, 'Судья', 'Judge')}</option>
              </select>
              {#if d.driver_id !== hud.my_driver_id}
                <button
                  onclick={() => transferAdmin(d.driver_id, d.name)}
                  class="px-2.5 py-1 rounded-lg bg-zinc-800 hover:bg-amber-500 hover:text-zinc-950 text-zinc-300 text-[11px] font-semibold cursor-pointer"
                >
                  {tr(lang, 'Передать админку', 'Make Admin')}
                </button>
                {#if confirmKickId === d.driver_id}
                  <span class="text-[10px] text-red-300 font-bold">{tr(lang, 'Кикнуть?', 'Kick?')}</span>
                  <button
                    onclick={() => {
                      confirmKickId = null;
                      kickUser(d.driver_id, d.name);
                    }}
                    class="px-2 py-1 rounded-lg bg-red-600 hover:bg-red-500 text-white text-[11px] font-bold cursor-pointer"
                  >
                    {tr(lang, 'Да', 'Yes')}
                  </button>
                  <button
                    onclick={() => (confirmKickId = null)}
                    class="px-2 py-1 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-300 text-[11px] cursor-pointer"
                  >
                    {tr(lang, 'Нет', 'No')}
                  </button>
                {:else}
                  <button
                    onclick={() => (confirmKickId = d.driver_id)}
                    class="px-2.5 py-1 rounded-lg bg-red-500/15 border border-red-500/30 hover:bg-red-500 hover:text-white text-red-300 text-[11px] font-semibold cursor-pointer"
                  >
                    {tr(lang, 'Кикнуть', 'Kick')}
                  </button>
                {/if}
              {/if}
            </div>
          {/if}
        </div>
      {/each}
    </div>
  </section>
  {/if}
</div>
