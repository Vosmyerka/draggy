<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { invoke, Channel } from '@tauri-apps/api/core';
  import {
    formatMs,
    formatRaceState,
    formatSpeed,
    type AppSettings,
    type DriverRole,
    type GameInstallStatus,
    type HudSnapshot,
    type HudWidgetLayout,
    type RaceHistoryRecord,
    type TrackConfig,
    type UpdateInfo,
  } from '../../lib/types';
  import { resolveLang, tr, type LanguagePref } from '../../lib/i18n';
  import TrackMiniMap from '../../lib/TrackMiniMap.svelte';
  import TrackEditor from '../../lib/TrackEditor.svelte';
  import TrailMap from '../../lib/TrailMap.svelte';
  import ObsEditor from '../../lib/ObsEditor.svelte';
  import CompareRuns, { type CompareRunItem } from '../../lib/CompareRuns.svelte';
  import { exportDragyResultCardPng } from '../../lib/exportCard';
  import { playPersonalBest, setSoundVolume } from '../../lib/sound';

  type Section = 'setup' | 'mode' | 'track' | 'race' | 'history' | 'hud' | 'settings' | 'logs';
  type SessionMode = 'solo' | 'multiplayer';
  type MpRole = 'p2p' | 'join' | 'host';
  type TrackSubTab = 'quick_drag' | 'free_dragy' | 'saved' | 'record';
  type HistorySubTab = 'all' | 'records' | 'compare';
  type SettingsSubTab = 'general' | 'plugin' | 'logs';

  let section = $state<Section>('track');
  let settingsTab = $state<SettingsSubTab>('general');
  let sessionMode = $state<SessionMode>('solo');
  let mpRole = $state<MpRole>('p2p');
  let p2pInviteInput = $state('');
  let p2pBusy = $state(false);
  let trackTab = $state<TrackSubTab>('quick_drag');
  let historyTab = $state<HistorySubTab>('all');
  let expandedHistoryKey = $state<string | null>(null);
  let compareSelection = $state<CompareRunItem[]>([]);
  let freeDragyDistanceM = $state<number>(402.336);

  let hud = $state<HudSnapshot | null>(null);
  let spd = $derived(formatSpeed(hud?.speed_kph, hud?.game, hud?.speed_unit));
  let statusMsg = $state<string>('Готов к настройке');
  let errorMsg = $state<string | null>(null);
  let logs = $state<string[]>([]);
  let savedTracks = $state<TrackConfig[]>([]);
  let userTracks = $derived(savedTracks.filter((t) => !t.id.startsWith('ats-demo-')));

  // Step 1: Plugin & mock
  let installs = $state<GameInstallStatus[]>([]);
  let manualPaths = $state<Record<string, string>>({ ATS: '', ETS2: '' });
  let mockMode = $state<'off' | 'drag' | 'circuit'>('off');
  let showMockTools = $state(false);

  // Step 2: Solo / Multiplayer & Settings
  let driverName = $state('Racer');
  let truckLabel = $state('Kenworth W900');
  let localServerRunning = $state(false);
  let localServerAddr = $state<string | null>(null);
  let serverUrl = $state('ws://127.0.0.1:7878/ws');
  let roomCode = $state('DRAG01');
  let roomPassword = $state('');
  let speedUnit = $state<'auto' | 'kph' | 'mph'>('auto');
  let language = $state<LanguagePref>('auto');
  let lang = $derived(resolveLang(language));
  let joinRole = $state<'racer' | 'spectator'>('racer');
  let anyExplicitJudge = $derived(
    (hud?.drivers ?? []).some((d) => d.role === 'judge'),
  );
  let githubRepo = $state('Vosmyerka/draggy');
  let hudScale = $state(1.0);
  let hudOpacity = $state(0.9);
  let autoHideHud = $state(false);
  let soundEnabled = $state(true);
  let soundVolume = $state(0.7);
  let lightsStyle = $state<'f1' | 'drag_tree'>('f1');
  let hotkeyHud = $state('F9');
  let hotkeyToggleHud = $state('F6');
  let hotkeyGate = $state('F10');
  let hotkeyLights = $state('F7');
  let hotkeyReset = $state('F8');
  type HotkeySlot = 'lights' | 'reset' | 'toggleHud' | 'hud' | 'gate';
  let capturingHotkey = $state<HotkeySlot | null>(null);
  let discordWebhook = $state('');
  let dataDirPath = $state('Documents\\DRAGGY');
  let myReady = $state(false);
  let editingTrack = $state<TrackConfig | null>(null);
  let showImportJson = $state(false);
  let importJsonText = $state('');
  let raceHistory = $state<RaceHistoryRecord[]>([]);
  let historyTrackFilter = $state<string>('');
  let historyVehicleFilter = $state<string>('');
  let updateInfo = $state<UpdateInfo | null>(null);
  let opponents = $derived(
    (hud?.standings ?? []).filter((s) => s.driver_id !== hud?.my_driver_id),
  );

  let historyTrackNames = $derived(
    Array.from(new Set(raceHistory.map((r) => r.track_name || r.track_id))).sort(),
  );
  let historyVehicleNames = $derived(
    Array.from(
      new Set(
        raceHistory
          .flatMap((r) => r.results.map((e) => e.vehicle_name ?? ''))
          .filter((v) => v.trim().length > 0),
      ),
    ).sort(),
  );
  let filteredRaceHistory = $derived(
    raceHistory.filter((rec) => {
      if (historyTrackFilter && (rec.track_name || rec.track_id) !== historyTrackFilter) {
        return false;
      }
      if (
        historyVehicleFilter &&
        !rec.results.some((e) => (e.vehicle_name ?? '') === historyVehicleFilter)
      ) {
        return false;
      }
      return true;
    }),
  );

  // Per-track TOP-10 Leaderboard computed from filtered race history
  let trackLeaderboards = $derived.by(() => {
    const byTrack = new Map<
      string,
      {
        trackName: string;
        entries: {
          name: string;
          vehicle: string;
          timeMs: number;
          bestLapMs?: number | null;
          zero60Ms?: number | null;
          zero100Ms?: number | null;
          qmMs?: number | null;
          date: string;
        }[];
      }
    >();

    for (const rec of filteredRaceHistory) {
      for (const r of rec.results) {
        if (!r.valid || r.total_ms == null) continue;
        if (historyVehicleFilter && (r.vehicle_name ?? '') !== historyVehicleFilter) continue;
        const key = rec.track_name || rec.track_id;
        let bucket = byTrack.get(key);
        if (!bucket) {
          bucket = { trackName: key, entries: [] };
          byTrack.set(key, bucket);
        }
        bucket.entries.push({
          name: r.name,
          vehicle: r.vehicle_name || '—',
          timeMs: r.total_ms,
          bestLapMs: r.best_lap_ms,
          zero60Ms: r.drag_metrics?.zero_to_60_mph_ms,
          zero100Ms: r.drag_metrics?.zero_to_100_kph_ms,
          qmMs: r.drag_metrics?.quarter_mile_ms,
          date: rec.finished_at.slice(0, 10),
        });
      }
    }

    const list = Array.from(byTrack.values());
    for (const b of list) {
      b.entries.sort((a, b2) => a.timeMs - b2.timeMs);
      b.entries = b.entries.slice(0, 10);
    }
    return list;
  });
  let checkingUpdates = $state(false);
  let installingUpdate = $state(false);
  let connectedRoom = $state(false);

  // Step 3: Track & Recorder
  let dragAheadDistM = $state(402.3);
  let activeLaps = $state(3);
  let recName = $state('My ATS Track');
  let recGame = $state<'ATS' | 'ETS2'>('ATS');
  let recMode = $state<'drag' | 'circuit'>('circuit');
  let recLaps = $state(3);
  let recWidth = $state(30);
  let recActive = $state(false);
  let recGateCount = $state(0);
  let exportedTrackJson = $state('');

  // HUD
  let overlayVisible = $state(true);

  let unmounted = false;
  let logTimer: ReturnType<typeof setInterval> | null = null;

  // Step completion indicators & role
  let step1Ready = $derived(Boolean(hud?.connected_telemetry));
  let step2Ready = $derived(sessionMode === 'solo' || connectedRoom);
  let step3Ready = $derived(Boolean(hud?.track_name));
  let canControlRace = $derived(!connectedRoom || Boolean(hud?.is_host || hud?.is_judge));

  async function refreshLogs() {
    try {
      logs = await invoke<string[]>('get_logs');
    } catch {
      // ignore
    }
  }

  async function clearLogs() {
    await invoke('clear_logs');
    await refreshLogs();
  }

  async function copyLogs() {
    await navigator.clipboard.writeText(logs.join('\n'));
    statusMsg = 'Логи скопированы в буфер обмена';
  }

  async function refreshPlugins() {
    installs = await invoke<GameInstallStatus[]>('check_scs_plugins');
    for (const item of installs) {
      if (item.game_dir && !manualPaths[item.game]) {
        manualPaths[item.game] = item.game_dir;
      }
    }
  }

  onMount(async () => {
    const channel = new Channel<HudSnapshot>();
    channel.onmessage = (snap) => {
      if (!unmounted) {
        hud = snap;
        recActive = snap.recorder_active;
        recGateCount = snap.recorder_gate_count;
        if (snap.detected_vehicle && snap.detected_vehicle !== truckLabel) {
          truckLabel = snap.detected_vehicle;
        }
        if (snap.kicked_message && connectedRoom) {
          connectedRoom = false;
          errorMsg = snap.kicked_message;
        }
      }
    };
    try {
      await invoke('subscribe_hud', { onEvent: channel });
      const saved = await invoke<AppSettings>('get_settings');
      speedUnit = saved.speed_unit;
      language = (saved.language as LanguagePref) ?? 'auto';
      serverUrl = saved.vps_server_url;
      driverName = saved.driver_name;
      truckLabel = saved.truck_label;
      roomCode = saved.room_code;
      githubRepo = saved.github_repo && saved.github_repo.trim().length > 0 ? saved.github_repo : 'Vosmyerka/draggy';
      hudScale = saved.hud_scale ?? 1.0;
      hudOpacity = saved.hud_opacity ?? 0.9;
      autoHideHud = saved.auto_hide_hud ?? false;
      soundEnabled = saved.sound_enabled ?? true;
      soundVolume = saved.sound_volume ?? 0.7;
      setSoundVolume(soundVolume);
      lightsStyle = saved.lights_style === 'drag_tree' ? 'drag_tree' : 'f1';
      hotkeyHud = saved.hotkey_hud ?? 'F9';
      hotkeyToggleHud = saved.hotkey_toggle_hud ?? 'F6';
      hotkeyGate = saved.hotkey_gate ?? 'F10';
      hotkeyLights = saved.hotkey_lights ?? 'F7';
      hotkeyReset = saved.hotkey_reset ?? 'F8';
      discordWebhook = saved.discord_webhook ?? '';
      try {
        dataDirPath = await invoke<string>('get_data_dir');
      } catch (_) {}
      await refreshPlugins();
      // Auto-skip plugin setup screen if DLL is already installed in ATS or ETS2
      if (!installs.some((g) => g.dll_installed)) {
        section = 'settings';
        settingsTab = 'plugin';
      }
      await refreshLogs();
      savedTracks = await invoke<TrackConfig[]>('list_saved_tracks');
      if (githubRepo.trim().length > 0) {
        checkUpdates(true);
      }
    } catch (e) {
      errorMsg = String(e);
    }
    logTimer = setInterval(() => {
      if (!unmounted && (section === 'logs' || (section === 'settings' && settingsTab === 'logs'))) {
        refreshLogs();
      }
    }, 1000);
  });

  onDestroy(() => {
    unmounted = true;
    if (logTimer) clearInterval(logTimer);
  });

  async function saveGamePath(game: 'ATS' | 'ETS2') {
    errorMsg = null;
    try {
      statusMsg = await invoke<string>('set_custom_game_dir', {
        game,
        path: manualPaths[game] ?? '',
      });
      await refreshPlugins();
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function installPlugin(game: 'ATS' | 'ETS2') {
    errorMsg = null;
    statusMsg = `Установка draggy-scs-telemetry.dll для ${game}...`;
    try {
      const customDir = (manualPaths[game] ?? '').trim();
      statusMsg = await invoke<string>('install_scs_plugin', {
        game,
        customDir: customDir.length > 0 ? customDir : null,
      });
      await refreshPlugins();
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function setMock(mode: 'off' | 'drag' | 'circuit') {
    errorMsg = null;
    try {
      await invoke('set_telemetry_source', { mode });
      mockMode = mode;
      statusMsg = mode === 'off' ? 'Источник: реальная игра (SCS SDK)' : `Включён Mock-симулятор (${mode})`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function chooseSoloAndContinue() {
    errorMsg = null;
    sessionMode = 'solo';
    if (connectedRoom) {
      await invoke('disconnect_room');
      connectedRoom = false;
    }
    await invoke('set_driver_name', { name: driverName });
    statusMsg = `Выбран одиночный заезд (пилот: ${driverName})`;
    section = 'track';
  }

  async function saveAppSettings(
    unitOverride?: 'auto' | 'kph' | 'mph',
    langOverride?: LanguagePref,
  ) {
    if (unitOverride) speedUnit = unitOverride;
    if (langOverride) language = langOverride;
    errorMsg = null;
    try {
      await invoke('save_settings', {
        settings: {
          speed_unit: speedUnit,
          vps_server_url: serverUrl.trim() || 'ws://127.0.0.1:7878/ws',
          driver_name: driverName.trim() || 'Racer',
          truck_label: truckLabel.trim() || 'Kenworth W900',
          room_code: roomCode.trim().toUpperCase() || 'DRAG01',
          github_repo: githubRepo.trim(),
          hud_scale: hudScale,
          hud_opacity: hudOpacity,
          auto_hide_hud: autoHideHud,
          sound_enabled: soundEnabled,
          sound_volume: soundVolume,
          lights_style: lightsStyle,
          hotkey_hud: hotkeyHud,
          hotkey_toggle_hud: hotkeyToggleHud,
          hotkey_gate: hotkeyGate,
          hotkey_lights: hotkeyLights,
          hotkey_reset: hotkeyReset,
          discord_webhook: discordWebhook.trim(),
          language,
        },
      });
      statusMsg = tr(lang, 'Настройки сохранены', 'Settings saved');
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function fetchSteamNickname() {
    errorMsg = null;
    try {
      const nick = await invoke<string | null>('get_steam_nickname');
      if (nick && nick.trim().length > 0) {
        driverName = nick.trim();
        await saveAppSettings();
        statusMsg = tr(
          lang,
          `Ник подтянут из Steam: ${driverName}`,
          `Steam nickname loaded: ${driverName}`,
        );
      } else {
        errorMsg = tr(
          lang,
          'Не удалось найти ник Steam (убедитесь, что Steam установлен и вы вошли в аккаунт)',
          'Could not detect Steam nickname (make sure Steam is installed and logged in)',
        );
      }
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function toggleReady() {
    myReady = !myReady;
    await invoke('set_ready', { ready: myReady });
  }

  async function deleteTrack(trackId: string) {
    errorMsg = null;
    try {
      await invoke('delete_saved_track', { trackId });
      savedTracks = await invoke<TrackConfig[]>('list_saved_tracks');
      statusMsg = 'Трасса удалена';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function saveTrackFromEditor(track: TrackConfig) {
    errorMsg = null;
    try {
      await invoke('save_edited_track', { track });
      editingTrack = null;
      savedTracks = await invoke<TrackConfig[]>('list_saved_tracks');
      activeLaps = track.laps;
      statusMsg = `Трасса «${track.name}» сохранена и активирована!`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  function encodeShareCode(track: TrackConfig): string {
    const json = JSON.stringify(track);
    const bytes = new TextEncoder().encode(json);
    let bin = '';
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return 'DRAGGY1:' + btoa(bin);
  }

  function decodeShareCodeOrJson(raw: string): string {
    const trimmed = raw.trim();
    if (trimmed.startsWith('DRAGGY1:')) {
      const bin = atob(trimmed.slice('DRAGGY1:'.length).trim());
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      return new TextDecoder().decode(bytes);
    }
    return trimmed;
  }

  async function copyTrackShareCode(track: TrackConfig) {
    try {
      const code = encodeShareCode(track);
      await navigator.clipboard.writeText(code);
      statusMsg = `Код трассы «${track.name}» скопирован (вставьте другу в «Импорт»!)`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function deleteHistoryItem(id: number) {
    errorMsg = null;
    try {
      await invoke('delete_race_history_item', { id });
      await refreshHistory();
      statusMsg = 'Запись удалена из истории';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function clearInvalidHistory() {
    errorMsg = null;
    try {
      const removed = await invoke<number>('clear_invalid_history');
      await refreshHistory();
      statusMsg = removed > 0 ? `Удалено невалидных заездов: ${removed}` : 'Невалидных заездов не найдено';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function importTrackFromJson() {
    errorMsg = null;
    try {
      const json = decodeShareCodeOrJson(importJsonText);
      const imported = await invoke<TrackConfig>('import_track_json', { json });
      savedTracks = await invoke<TrackConfig[]>('list_saved_tracks');
      importJsonText = '';
      showImportJson = false;
      statusMsg = `Импортирована трасса «${imported.name}»`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function refreshHistory() {
    try {
      raceHistory = await invoke<RaceHistoryRecord[]>('get_race_history');
    } catch {
      raceHistory = [];
    }
  }

  async function exportSplitsCsv() {
    if (!hud) return;
    const rows = [
      ['Driver', 'Lap', 'Gate', 'RaceTimeMs', 'SplitMs', `Speed_${spd.unit}`, 'Gear'].join(','),
      ...hud.gate_splits.map((s) => {
        const sp = formatSpeed(s.speed_kph, hud!.game, hud!.speed_unit);
        return [s.driver_name, s.lap, `"${s.gate_name}"`, s.race_time_ms, s.split_ms, sp.value.toFixed(1), s.gear].join(',');
      }),
    ];
    await navigator.clipboard.writeText(rows.join('\n'));
    statusMsg = 'Таблица отсечек скопирована в формате CSV!';
  }

  async function checkUpdates(silent = false) {
    if (!githubRepo.trim()) {
      if (!silent) errorMsg = 'Укажите GitHub-репозиторий (например, username/DRAGGY)';
      return;
    }
    checkingUpdates = true;
    if (!silent) errorMsg = null;
    try {
      const info = await invoke<UpdateInfo>('check_for_updates', { repo: githubRepo.trim() });
      updateInfo = info;
      if (!silent) {
        statusMsg = info.has_update
          ? `Доступно обновление v${info.latest_version}!`
          : `Установлена актуальная версия (v${info.current_version})`;
      }
    } catch (e) {
      if (!silent) errorMsg = String(e);
    } finally {
      checkingUpdates = false;
    }
  }

  async function applyUpdate() {
    if (!updateInfo?.download_url) {
      errorMsg = 'В релизе на GitHub не найден файл DRAGGY.exe';
      return;
    }
    installingUpdate = true;
    errorMsg = null;
    statusMsg = `Скачивание DRAGGY v${updateInfo.latest_version}...`;
    try {
      await invoke('install_update', { downloadUrl: updateInfo.download_url });
    } catch (e) {
      errorMsg = String(e);
      installingUpdate = false;
    }
  }

  async function hostCreateRoom() {
    errorMsg = null;
    try {
      await invoke('set_driver_name', { name: driverName });
      if (!localServerRunning) {
        const addr = await invoke<string>('start_local_server', { port: 7878 });
        localServerRunning = true;
        localServerAddr = addr;
        serverUrl = `ws://${addr}/ws`;
      }
      await invoke('connect_room', {
        serverUrl,
        roomCode,
        driverName,
        truckLabel,
        password: roomPassword.trim().length > 0 ? roomPassword.trim() : null,
        role: joinRole,
      });
      connectedRoom = true;
      sessionMode = 'multiplayer';
      statusMsg = `Комната ${roomCode.toUpperCase()} создана!`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function joinExistingRoom() {
    errorMsg = null;
    try {
      await invoke('set_driver_name', { name: driverName });
      await invoke('connect_room', {
        serverUrl,
        roomCode,
        driverName,
        truckLabel,
        password: roomPassword.trim().length > 0 ? roomPassword.trim() : null,
        role: joinRole,
      });
      connectedRoom = true;
      sessionMode = 'multiplayer';
      statusMsg = `Подключено к комнате ${roomCode.toUpperCase()}`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function disconnectRoom() {
    await invoke('disconnect_room');
    connectedRoom = false;
    statusMsg = 'Вы вышли из комнаты';
  }

  async function toggleSpectatorMode() {
    errorMsg = null;
    const next = !(hud?.spectator_mode ?? false);
    await invoke('set_spectator_mode', { spectator: next });
    statusMsg = next
      ? tr(lang, 'Включён режим наблюдателя (виджеты доступны, без участия в гонке)', 'Spectator mode enabled (widgets active, not racing)')
      : tr(lang, 'Вы снова участвуете как гонщик', 'Switched back to Racer');
  }

  async function changeDriverRole(targetDriverId: string, role: DriverRole, targetName: string) {
    errorMsg = null;
    try {
      await invoke('host_set_driver_role', { targetDriverId, role });
      const roleLabel =
        role === 'judge'
          ? tr(lang, 'Судья', 'Judge')
          : role === 'spectator'
            ? tr(lang, 'Наблюдатель', 'Spectator')
            : tr(lang, 'Гонщик', 'Racer');
      statusMsg = tr(
        lang,
        `Роль участника ${targetName} изменена на «${roleLabel}»`,
        `Changed ${targetName}'s role to ${roleLabel}`,
      );
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function transferAdminTo(targetDriverId: string, targetName: string) {
    errorMsg = null;
    try {
      await invoke('transfer_admin', { targetDriverId });
      statusMsg = `Права админа переданы пилоту ${targetName}`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function kickParticipant(targetDriverId: string, targetName: string) {
    errorMsg = null;
    try {
      await invoke('kick_driver', { targetDriverId });
      statusMsg = `Участник ${targetName} исключён из комнаты`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function stopLocalServer() {
    if (connectedRoom) {
      await invoke('disconnect_room');
      connectedRoom = false;
    }
    await invoke('stop_local_server');
    localServerRunning = false;
    localServerAddr = null;
    statusMsg = 'Локальный сервер остановлен';
  }

  function toggleCompareRun(item: CompareRunItem) {
    const exists = compareSelection.findIndex((x) => x.id === item.id);
    if (exists >= 0) {
      compareSelection = compareSelection.filter((x) => x.id !== item.id);
    } else if (compareSelection.length >= 2) {
      compareSelection = [compareSelection[1], item];
    } else {
      compareSelection = [...compareSelection, item];
    }
  }

  function formatCapturedKey(e: KeyboardEvent): string | null {
    // Ignore bare modifier presses until an actual key is pressed
    if (['Control', 'Alt', 'Shift', 'Meta'].includes(e.key)) return null;
    const code = e.code;
    let base: string | null = null;
    if (/^F([1-9]|1[0-2])$/.test(code)) base = code;
    else if (/^Key[A-Z]$/.test(code)) base = code.slice(3);
    else if (/^Digit[0-9]$/.test(code)) base = code.slice(5);
    else if (/^Numpad([0-9]|Add|Subtract|Multiply|Divide|Decimal)$/.test(code)) base = code;
    else if (
      [
        'Insert', 'Delete', 'Home', 'End', 'PageUp', 'PageDown',
        'Backquote', 'Minus', 'Equal', 'BracketLeft', 'BracketRight',
        'Backslash', 'Semicolon', 'Quote', 'Comma', 'Period', 'Slash',
        'Space', 'Tab', 'Pause', 'ScrollLock',
        'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight',
      ].includes(code)
    ) {
      base = code;
    }
    if (!base) return null;
    const parts: string[] = [];
    if (e.ctrlKey) parts.push('Ctrl');
    if (e.altKey) parts.push('Alt');
    if (e.shiftKey) parts.push('Shift');
    parts.push(base);
    return parts.join('+');
  }

  function handleHotkeyKeydown(e: KeyboardEvent) {
    if (!capturingHotkey) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === 'Escape') {
      capturingHotkey = null;
      return;
    }
    const combo = formatCapturedKey(e);
    if (!combo) return;
    if (capturingHotkey === 'lights') hotkeyLights = combo;
    else if (capturingHotkey === 'reset') hotkeyReset = combo;
    else if (capturingHotkey === 'toggleHud') hotkeyToggleHud = combo;
    else if (capturingHotkey === 'hud') hotkeyHud = combo;
    else if (capturingHotkey === 'gate') hotkeyGate = combo;
    capturingHotkey = null;
    saveAppSettings();
  }

  function clearHotkey(slot: HotkeySlot) {
    if (slot === 'lights') hotkeyLights = '';
    else if (slot === 'reset') hotkeyReset = '';
    else if (slot === 'toggleHud') hotkeyToggleHud = '';
    else if (slot === 'hud') hotkeyHud = '';
    else if (slot === 'gate') hotkeyGate = '';
    saveAppSettings();
  }

  async function hostP2pRoom() {
    errorMsg = null;
    p2pBusy = true;
    statusMsg = 'Запуск P2P-комнаты (iroh)...';
    try {
      const invite = await invoke<string>('start_p2p_room', {
        roomCode: roomCode.trim().toUpperCase() || 'DRAG01',
        driverName,
        truckLabel,
        password: roomPassword.trim().length > 0 ? roomPassword.trim() : null,
        role: joinRole,
      });
      connectedRoom = true;
      localServerRunning = true;
      await navigator.clipboard.writeText(invite).catch(() => {});
      statusMsg = 'P2P-комната запущена! Код приглашения скопирован в буфер обмена.';
    } catch (e) {
      errorMsg = String(e);
    } finally {
      p2pBusy = false;
    }
  }

  async function joinP2pRoom() {
    errorMsg = null;
    if (!p2pInviteInput.trim()) {
      errorMsg = 'Вставьте код приглашения DRAGGY-P2P:... от друга';
      return;
    }
    p2pBusy = true;
    statusMsg = 'Подключение к P2P-комнате друга (iroh)...';
    try {
      const joinedCode = await invoke<string>('join_p2p_room', {
        inviteCode: p2pInviteInput.trim(),
        driverName,
        truckLabel,
        password: roomPassword.trim().length > 0 ? roomPassword.trim() : null,
        role: joinRole,
      });
      roomCode = joinedCode;
      connectedRoom = true;
      statusMsg = `Подключено к P2P-комнате ${joinedCode}!`;
    } catch (e) {
      errorMsg = String(e);
    } finally {
      p2pBusy = false;
    }
  }

  async function copyP2pInvite() {
    if (!hud?.p2p_invite_code) return;
    await navigator.clipboard.writeText(hud.p2p_invite_code);
    statusMsg = 'P2P-код приглашения скопирован — отправьте другу!';
  }

  async function copyObsUrl() {
    await navigator.clipboard.writeText('http://127.0.0.1:7789/obs');
    statusMsg = 'URL для OBS Browser Source скопирован: http://127.0.0.1:7789/obs';
  }

  async function startFreeDragy(distM?: number) {
    errorMsg = null;
    const target = distM ?? freeDragyDistanceM;
    freeDragyDistanceM = target;
    try {
      await invoke('start_free_dragy', { distanceM: target });
      statusMsg = `Включён Free Dragy / Roll (${Math.round(target)}м) — разгоняйтесь на любой дороге!`;
      section = 'race';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function createDragAhead(distM?: number) {
    errorMsg = null;
    const distance = distM ?? dragAheadDistM;
    dragAheadDistM = distance;
    try {
      const track = await invoke<TrackConfig>('create_drag_ahead', {
        distanceM: distance,
        gateWidthM: 30.0,
      });
      statusMsg = `Финиш «${track.name}» поставлен строго перед вами!`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function loadSavedTrack(track: TrackConfig) {
    errorMsg = null;
    try {
      await invoke('load_saved_track', { track });
      activeLaps = track.laps;
      statusMsg = `Выбрана трасса «${track.name}»`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function applyTrackLaps() {
    errorMsg = null;
    try {
      const updated = await invoke<number>('set_track_laps', { laps: activeLaps });
      activeLaps = updated;
      statusMsg = `Количество кругов обновлено: ${updated}`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function resetRace() {
    errorMsg = null;
    try {
      await invoke('reset_local_race');
      statusMsg = 'Заезд сброшен — готов к новому старту!';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function startCountdown() {
    errorMsg = null;
    try {
      await invoke('host_start_countdown', { delayMs: 5000 });
      statusMsg = 'Запущен обратный отсчёт (5 сек)';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  // Track Recorder
  async function startRecording() {
    errorMsg = null;
    try {
      await invoke('recorder_start', {
        name: recName,
        game: recGame,
        mode: recMode,
        laps: recLaps,
        gateWidthM: recWidth,
      });
      recActive = true;
      recGateCount = 0;
      exportedTrackJson = '';
      statusMsg = 'Разметка активна — жмите F10 в игре, чтобы ставить ворота';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function recorderSetStartZone() {
    errorMsg = null;
    try {
      await invoke('recorder_set_start_zone', { radiusM: 15.0 });
      statusMsg = 'Стартовая зона Drag записана';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function recorderAddGate() {
    errorMsg = null;
    try {
      recGateCount = await invoke<number>('recorder_add_gate');
      statusMsg = `Ворота #${recGateCount} добавлены`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function recorderUndo() {
    errorMsg = null;
    try {
      recGateCount = await invoke<number>('recorder_undo');
      statusMsg = `Последние ворота отменены (осталось: ${recGateCount})`;
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function recorderCancel() {
    errorMsg = null;
    await invoke('recorder_cancel');
    recActive = false;
    recGateCount = 0;
    statusMsg = 'Разметка отменена';
  }

  async function recorderFinish() {
    errorMsg = null;
    try {
      const track = await invoke<TrackConfig>('recorder_finish');
      recActive = false;
      exportedTrackJson = JSON.stringify(track, null, 2);
      savedTracks = await invoke<TrackConfig[]>('list_saved_tracks');
      activeLaps = track.laps;
      statusMsg = `Трасса «${track.name}» сохранена и готова к заезду!`;
      section = 'race';
    } catch (e) {
      errorMsg = String(e);
    }
  }

  // HUD Controls
  async function toggleOverlay() {
    overlayVisible = await invoke<boolean>('toggle_overlay_visible');
  }

  async function toggleOverlayEdit() {
    await invoke('toggle_overlay_edit_mode');
  }

  async function toggleWidgetVisibility(key: keyof HudWidgetLayout) {
    if (!hud?.widget_layout) return;
    const next: HudWidgetLayout = {
      speedometer: { ...hud.widget_layout.speedometer },
      minimap: { ...hud.widget_layout.minimap },
      standings: { ...hud.widget_layout.standings },
      lights: { ...hud.widget_layout.lights },
      speed_board: hud.widget_layout.speed_board
        ? { ...hud.widget_layout.speed_board }
        : { x: 24, y: 280, visible: false },
    };
    next[key].visible = !next[key].visible;
    await invoke('save_widget_layout', { layout: next });
  }

  async function resetHudPositions() {
    await invoke('reset_widget_layout');
    statusMsg = 'Позиции виджетов HUD сброшены';
  }
</script>

<svelte:window onkeydown={handleHotkeyKeydown} />

<div class="h-screen flex bg-zinc-950 text-zinc-100 overflow-hidden">
  <!-- Left Sidebar Navigation -->
  <aside class="w-60 shrink-0 border-r border-zinc-800/90 bg-zinc-900/50 flex flex-col justify-between">
    <div>
      <!-- Brand -->
      <div class="px-4 py-4 border-b border-zinc-800/80 flex items-center gap-3">
        <div class="w-9 h-9 rounded-xl bg-amber-500 text-zinc-950 font-black text-lg flex items-center justify-center shadow-lg shadow-amber-500/20">
          D
        </div>
        <div>
          <h1 class="text-base font-black tracking-wider leading-none">DRAGGY</h1>
          <p class="text-[11px] text-zinc-400 mt-0.5">ATS / ETS2 Telemetry</p>
        </div>
      </div>

      <!-- Clean Primary Navigation -->
      <div class="p-3 space-y-1">
        {#each [
          ['race', '🏁', tr(lang, 'Заезд и приборы', 'Race & Telemetry')],
          ['track', '🗺️', tr(lang, 'Трассы и Dragy', 'Tracks & Dragy')],
          ['mode', '👥', tr(lang, 'Соло / Комната', 'Solo / Room')],
          ['history', '🏆', tr(lang, 'История и рекорды', 'History & Records')],
          ['hud', '🎛️', tr(lang, 'HUD и OBS', 'HUD & OBS')],
          ['settings', '⚙️', tr(lang, 'Настройки', 'Settings')],
        ] as [id, icon, label]}
          <button
            onclick={() => {
              section = id as Section;
              if (id === 'history') refreshHistory();
              if (id === 'settings' && settingsTab === 'logs') refreshLogs();
            }}
            class="w-full flex items-center justify-between px-3 py-2.5 rounded-xl text-xs font-semibold transition cursor-pointer {section === id ||
            (id === 'settings' && (section === 'setup' || section === 'logs'))
              ? 'bg-amber-500 text-zinc-950 shadow-md shadow-amber-500/15'
              : 'text-zinc-300 hover:bg-zinc-800/70'}"
          >
            <span class="flex items-center gap-2.5">
              <span class="text-sm">{icon}</span>
              <span>{label}</span>
            </span>
            {#if id === 'settings' && !step1Ready}
              <span class="w-2 h-2 rounded-full bg-amber-400 animate-pulse" title="Плагин SCS не установлен"></span>
            {:else if id === 'mode' && connectedRoom}
              <span class="px-1.5 py-0.5 rounded-full text-[10px] font-bold {section === 'mode' ? 'bg-zinc-950/20 text-zinc-950' : 'bg-emerald-500/20 text-emerald-300'}">
                {hud?.drivers.length ?? 1}
              </span>
            {/if}
          </button>
        {/each}
      </div>
    </div>

    <!-- Bottom Live Status Widget -->
    <div class="p-3 border-t border-zinc-800/80 space-y-2 text-[11px]">
      <div class="flex items-center justify-between px-2.5 py-2 rounded-lg bg-zinc-950 border border-zinc-800">
        <span class="text-zinc-400">{tr(lang, 'Телеметрия', 'Telemetry')}</span>
        <span class="font-bold {hud?.connected_telemetry ? 'text-emerald-400' : 'text-amber-400'}">
          {hud?.connected_telemetry ? `OK · ${hud.game}` : tr(lang, 'Ожидание', 'Waiting')}
        </span>
      </div>
      <div class="flex gap-1.5">
        <button
          onclick={toggleOverlayEdit}
          class="flex-1 py-1.5 rounded-lg font-semibold border transition cursor-pointer {hud?.overlay_edit_mode
            ? 'bg-amber-500 text-zinc-950 border-amber-400'
            : 'bg-zinc-800 hover:bg-zinc-700 border-zinc-700 text-zinc-200'}"
        >
          {hud?.overlay_edit_mode ? tr(lang, 'Фиксировать', 'Lock HUD') : `✥ HUD (${hotkeyHud || '—'})`}
        </button>
        <button
          onclick={toggleOverlay}
          class="px-2.5 py-1.5 rounded-lg border cursor-pointer {overlayVisible
            ? 'bg-emerald-500/15 border-emerald-500/30 text-emerald-300'
            : 'bg-zinc-800 border-zinc-700 text-zinc-400'}"
          title={tr(lang, `Показать / скрыть оверлей (${hotkeyToggleHud || '—'})`, `Show / hide overlay (${hotkeyToggleHud || '—'})`)}
        >
          {overlayVisible ? '👁' : '🚫'}
        </button>
      </div>
    </div>
  </aside>

  <!-- Main Workspace Area -->
  <div class="flex-1 flex flex-col min-w-0">
    <!-- Top Context & Quick-Action Bar -->
    <header class="px-5 py-2.5 border-b border-zinc-800/80 bg-zinc-900/40 flex flex-wrap items-center justify-between gap-2 text-xs">
      <div class="flex items-center gap-2 min-w-0">
        <button
          onclick={() => (section = 'track')}
          class="font-bold text-zinc-100 hover:text-amber-400 transition truncate cursor-pointer"
          title={tr(lang, 'Выбрать трассу', 'Select track')}
        >
          {hud?.track_name ?? tr(lang, 'Трасса не выбрана', 'No track selected')}
        </button>
        {#if connectedRoom}
          <button
            onclick={() => (section = 'mode')}
            class="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 hover:bg-emerald-500/25 cursor-pointer"
          >
            {hud?.room_has_password ? '🔒 ' : ''}{hud?.room_code ?? roomCode} · {hud?.drivers.length ?? 1}
          </button>
          <span class="px-2 py-0.5 rounded-full font-bold {hud?.is_host
            ? 'bg-amber-500/20 text-amber-300 border border-amber-500/40'
            : hud?.my_role === 'judge'
              ? 'bg-purple-500/20 text-purple-300 border border-purple-500/40'
              : hud?.spectator_mode
                ? 'bg-sky-500/20 text-sky-300 border border-sky-500/40'
                : 'bg-zinc-800 text-zinc-300'}">
            {#if hud?.is_host}
              👑 {tr(lang, 'Админ', 'Admin')}{hud?.is_judge ? ` · ⚖️ ${tr(lang, 'Судья', 'Judge')}` : ''}
            {:else if hud?.my_role === 'judge'}
              ⚖️ {tr(lang, 'Судья', 'Judge')}
            {:else if hud?.spectator_mode}
              👁 {tr(lang, 'Наблюдатель', 'Spectator')}
            {:else}
              🏁 {tr(lang, 'Гонщик', 'Racer')}
            {/if}
          </span>
        {:else}
          <button
            onclick={() => (section = 'mode')}
            class="px-2 py-0.5 rounded-full bg-zinc-800 hover:bg-zinc-700 text-zinc-400 cursor-pointer"
          >
            {tr(lang, 'Соло', 'Solo')}
          </button>
        {/if}
      </div>

      <!-- Quick Controls accessible from any tab -->
      <div class="flex items-center gap-1.5 shrink-0">
        {#if canControlRace && hud?.track_mode !== 'free_dragy' && hud?.track_name}
          <button
            onclick={startCountdown}
            class="px-2.5 py-1 rounded-lg bg-amber-500/20 hover:bg-amber-500/30 border border-amber-500/40 text-amber-300 font-bold cursor-pointer"
            title="Запустить светофор ({hotkeyLights || '—'})"
          >
            🚦 Старт {hotkeyLights ? `(${hotkeyLights})` : ''}
          </button>
        {/if}
        {#if (canControlRace || hud?.track_mode === 'free_dragy') && hud?.track_name}
          <button
            onclick={resetRace}
            class="px-2.5 py-1 rounded-lg bg-zinc-800 hover:bg-zinc-700 border border-zinc-700 text-zinc-200 font-semibold cursor-pointer"
            title="Сбросить заезд ({hotkeyReset || '—'})"
          >
            🔄 Сброс {hotkeyReset ? `(${hotkeyReset})` : ''}
          </button>
        {/if}
        <button
          onclick={toggleOverlay}
          class="px-2.5 py-1 rounded-lg border font-semibold cursor-pointer {overlayVisible
            ? 'bg-emerald-500/15 border-emerald-500/30 text-emerald-300'
            : 'bg-zinc-900 border-zinc-700 text-zinc-400'}"
          title="Вкл/Выкл игровой HUD ({hotkeyToggleHud || '—'})"
        >
          {overlayVisible ? '👁 HUD' : '🚫 HUD'}
        </button>
        <span class="pl-2 text-zinc-300 font-mono font-bold tabular-nums">
          {Math.round(spd.value)} {spd.unit} · G{hud?.gear ?? 0}
        </span>
      </div>
    </header>

    <!-- Scrollable Content -->
    <main class="flex-1 p-6 overflow-y-auto space-y-5">
      {#if updateInfo?.has_update}
        <div class="p-3 rounded-xl bg-emerald-500/15 border border-emerald-500/40 text-emerald-200 text-xs flex flex-wrap justify-between items-center gap-2">
          <span>
            🚀 Доступно обновление <strong>DRAGGY v{updateInfo.latest_version}</strong> (текущая v{updateInfo.current_version})
          </span>
          <button
            onclick={applyUpdate}
            disabled={installingUpdate}
            class="px-3.5 py-1.5 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer disabled:opacity-50"
          >
            {installingUpdate ? 'Скачивание...' : 'Обновить и перезапустить'}
          </button>
        </div>
      {/if}

      {#if errorMsg}
        <div class="p-3 rounded-xl bg-red-500/15 border border-red-500/40 text-red-200 text-xs flex justify-between items-center">
          <span>{errorMsg}</span>
          <button onclick={() => (errorMsg = null)} class="text-red-300 hover:text-white font-bold px-2 cursor-pointer">✕</button>
        </div>
      {/if}

      <!-- ==================== STEP 1: GAME & PLUGIN ==================== -->
      {#if section === 'setup'}
        <div class="max-w-3xl space-y-5">
          <div>
            <h2 class="text-xl font-black">Шаг 1 · Подключение ATS / ETS2</h2>
            <p class="text-xs text-zinc-400 mt-1">
              Убедитесь, что установлен плагин телеметрии <code class="text-amber-300">draggy-scs-telemetry.dll</code>, а игра запущена в режиме <strong>«Без рамки» (Borderless Windowed)</strong>.
            </p>
          </div>

          <!-- Live Connection Banner -->
          <div class="p-4 rounded-2xl border flex items-center justify-between {hud?.connected_telemetry
            ? 'bg-emerald-500/10 border-emerald-500/30'
            : 'bg-zinc-900/70 border-zinc-800'}">
            <div class="flex items-center gap-3">
              <div class="w-3 h-3 rounded-full {hud?.connected_telemetry ? 'bg-emerald-400 animate-pulse' : 'bg-amber-400'}"></div>
              <div>
                <div class="text-sm font-bold">
                  {hud?.connected_telemetry ? `Подключено к ${hud.game}!` : 'Ожидание запуска игры...'}
                </div>
                <div class="text-xs text-zinc-400">
                  {hud?.connected_telemetry
                    ? `Источник: ${hud.source_name} · Координаты X=${hud.pos_x.toFixed(0)}, Z=${hud.pos_z.toFixed(0)}`
                    : 'Установите DLL ниже и запустите American Truck Simulator или Euro Truck Simulator 2.'}
                </div>
              </div>
            </div>
            <button
              onclick={() => (section = 'mode')}
              class="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold text-xs cursor-pointer shrink-0"
            >
              Далее: Режим →
            </button>
          </div>

          <!-- Game Installs -->
          <div class="space-y-2.5">
            <div class="flex items-center justify-between">
              <h3 class="text-xs font-bold uppercase tracking-wider text-zinc-400">Установленные игры</h3>
              <button onclick={refreshPlugins} class="text-xs text-amber-400 hover:underline cursor-pointer">
                Обновить список
              </button>
            </div>
            <div class="grid grid-cols-1 md:grid-cols-2 gap-3">
              {#each installs as item}
                <div class="p-4 rounded-xl bg-zinc-900/70 border border-zinc-800 space-y-2.5">
                  <div class="flex items-center justify-between">
                    <span class="font-bold text-sm">{item.game === 'ATS' ? 'American Truck Simulator' : 'Euro Truck Simulator 2'}</span>
                    <span class="text-[11px] px-2 py-0.5 rounded-full {item.dll_installed ? 'bg-emerald-500/20 text-emerald-300' : 'bg-amber-500/20 text-amber-300'}">
                      {item.dll_installed ? 'Плагин OK' : 'Не установлен'}
                    </span>
                  </div>
                  <div class="text-[11px] text-zinc-400 break-all">
                    {item.game_dir ?? 'Папка не найдена — укажите путь вручную'}
                  </div>
                  <div class="flex gap-1.5">
                    <input
                      bind:value={manualPaths[item.game]}
                      placeholder="E:\Program\Steam\steamapps\common\..."
                      class="flex-1 px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800 text-[11px] outline-none focus:border-amber-500"
                    />
                    <button
                      onclick={() => saveGamePath(item.game)}
                      class="px-2.5 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-[11px] cursor-pointer"
                    >
                      Сохранить
                    </button>
                  </div>
                  <button
                    onclick={() => installPlugin(item.game)}
                    class="w-full py-2 rounded-lg text-xs font-bold cursor-pointer transition {item.dll_installed
                      ? 'bg-zinc-800 hover:bg-zinc-700 text-zinc-300'
                      : 'bg-amber-500 hover:bg-amber-400 text-zinc-950'}"
                  >
                    {item.dll_installed ? 'Переустановить draggy-scs-telemetry.dll' : 'Установить draggy-scs-telemetry.dll'}
                  </button>
                </div>
              {/each}
            </div>
          </div>

          <!-- Optional Mock Testing Toggle -->
          <div class="pt-2 border-t border-zinc-800/70">
            <button
              onclick={() => (showMockTools = !showMockTools)}
              class="text-xs text-zinc-500 hover:text-zinc-300 cursor-pointer"
            >
              {showMockTools ? '▾ Скрыть симулятор без игры (Mock)' : '▸ Тестировать без запуска игры (Mock-симулятор)'}
            </button>
            {#if showMockTools}
              <div class="mt-2.5 flex gap-2 text-xs">
                <button
                  onclick={() => setMock('off')}
                  class="px-3 py-1.5 rounded-lg border cursor-pointer {mockMode === 'off'
                    ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                    : 'bg-zinc-900 border-zinc-800 text-zinc-400'}"
                >
                  Реальная игра
                </button>
                <button
                  onclick={() => setMock('drag')}
                  class="px-3 py-1.5 rounded-lg border cursor-pointer {mockMode === 'drag'
                    ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                    : 'bg-zinc-900 border-zinc-800 text-zinc-400'}"
                >
                  Mock Drag 402м
                </button>
                <button
                  onclick={() => setMock('circuit')}
                  class="px-3 py-1.5 rounded-lg border cursor-pointer {mockMode === 'circuit'
                    ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                    : 'bg-zinc-900 border-zinc-800 text-zinc-400'}"
                >
                  Mock Кольцо
                </button>
              </div>
            {/if}
          </div>
        </div>

      <!-- ==================== STEP 2: SOLO OR MULTIPLAYER ==================== -->
      {:else if section === 'mode'}
        <div class="max-w-3xl space-y-5">
          <div>
            <h2 class="text-xl font-black">{tr(lang, 'Шаг 2 · Формат заезда', 'Step 2 · Session Mode')}</h2>
            <p class="text-xs text-zinc-400 mt-1">
              Выберите одиночный заезд (сервер не нужен) или создайте/войдите в комнату для гонок с друзьями.
            </p>
          </div>

          <!-- Driver Profile -->
          <div class="p-4 rounded-xl bg-zinc-900/70 border border-zinc-800 grid grid-cols-1 md:grid-cols-2 gap-3 text-xs">
            <label class="space-y-1">
              <span class="text-zinc-400">{tr(lang, 'Ваше имя гонщика', 'Driver Name')}</span>
              <div class="flex gap-1.5">
                <input
                  bind:value={driverName}
                  class="flex-1 min-w-0 px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 focus:border-amber-500 outline-none"
                />
                <button
                  onclick={fetchSteamNickname}
                  title={tr(lang, 'Подтянуть никнейм из локального клиента Steam', 'Fetch nickname from local Steam client')}
                  class="px-3 py-2 rounded-lg bg-zinc-800 hover:bg-sky-500 hover:text-zinc-950 text-sky-300 font-bold transition cursor-pointer shrink-0"
                >
                  🎮 Steam
                </button>
              </div>
            </label>
            <label class="space-y-1">
              <span class="text-zinc-400">Авто / ТС {hud?.detected_vehicle ? '(автоопределено из игры)' : '(подпись в таблице)'}</span>
              <input
                bind:value={truckLabel}
                class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 focus:border-amber-500 outline-none"
              />
            </label>
          </div>

          <!-- Two Big Mode Cards -->
          <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
            <!-- Solo Card -->
            <div class="p-5 rounded-2xl border flex flex-col justify-between gap-4 {sessionMode === 'solo' && !connectedRoom
              ? 'bg-amber-500/10 border-amber-500/50'
              : 'bg-zinc-900/60 border-zinc-800'}">
              <div class="space-y-1.5">
                <div class="text-2xl">🏎️</div>
                <h3 class="text-base font-bold">{tr(lang, 'Одиночный заезд (Соло)', 'Solo Session')}</h3>
                <p class="text-xs text-zinc-400">
                  {tr(lang, 'Никаких серверов и комнат. Идеально для замеров 0–60 MPH, 402 м и тренировок по кругам.', 'No servers or rooms required. Ideal for 0–60 MPH, 1/4 mile runs, and solo circuit practice.')}
                </p>
              </div>
              <button
                onclick={chooseSoloAndContinue}
                class="w-full py-2.5 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold text-xs cursor-pointer"
              >
                {tr(lang, 'Выбрать Соло и перейти к трассе →', 'Choose Solo & Select Track →')}
              </button>
            </div>

            <!-- Multiplayer Card -->
            <div class="p-5 rounded-2xl border flex flex-col justify-between gap-4 {sessionMode === 'multiplayer' || connectedRoom
              ? 'bg-emerald-500/10 border-emerald-500/40'
              : 'bg-zinc-900/60 border-zinc-800'}">
              <div class="space-y-1.5">
                <div class="text-2xl">🌐</div>
                <h3 class="text-base font-bold">{tr(lang, 'Мультиплеер (Комната)', 'Multiplayer (Room)')}</h3>
                <p class="text-xs text-zinc-400">
                  {tr(lang, 'Синхронный светофор, общая таблица позиций Live Timing, отрывы и сравнение отсечек всех участников.', 'Synchronized start lights, Live Timing standings, gaps, and split comparisons for all racers.')}
                </p>
              </div>
              <button
                onclick={() => (sessionMode = 'multiplayer')}
                class="w-full py-2.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-100 font-bold text-xs cursor-pointer"
              >
                {tr(lang, 'Настроить комнату ↓', 'Configure Room ↓')}
              </button>
            </div>
          </div>

          <!-- Multiplayer Room Panel -->
          {#if sessionMode === 'multiplayer' || connectedRoom}
            <div class="p-5 rounded-2xl bg-zinc-900/80 border border-zinc-800 space-y-4">
              <!-- Role selector before joining a room -->
              <div class="flex flex-wrap items-center justify-between gap-3 p-3 rounded-xl bg-zinc-950 border border-zinc-800 text-xs">
                <div>
                  <div class="font-bold text-zinc-200">{tr(lang, 'Роль при входе в комнату', 'Role when joining room')}</div>
                  <div class="text-[11px] text-zinc-400">
                    {tr(
                      lang,
                      'Наблюдатель не участвует в гонке, но видит все виджеты и скорости участников (судью назначает админ комнаты)',
                      'Spectators do not race, but see all widgets and live speeds (Judges are appointed by the room admin)',
                    )}
                  </div>
                </div>
                <div class="flex gap-1.5 shrink-0">
                  <button
                    onclick={() => (joinRole = 'racer')}
                    class="px-3 py-1.5 rounded-lg font-bold cursor-pointer {joinRole === 'racer'
                      ? 'bg-amber-500 text-zinc-950'
                      : 'bg-zinc-800 text-zinc-300 hover:bg-zinc-700'}"
                  >
                    🏎 {tr(lang, 'Гонщик', 'Racer')}
                  </button>
                  <button
                    onclick={() => (joinRole = 'spectator')}
                    class="px-3 py-1.5 rounded-lg font-bold cursor-pointer {joinRole === 'spectator'
                      ? 'bg-sky-500 text-zinc-950'
                      : 'bg-zinc-800 text-zinc-300 hover:bg-zinc-700'}"
                  >
                    👁 {tr(lang, 'Наблюдатель', 'Spectator')}
                  </button>
                </div>
              </div>

              <div class="flex flex-wrap gap-2 text-xs">
                <button
                  onclick={() => (mpRole = 'p2p')}
                  class="px-3.5 py-1.5 rounded-lg font-bold cursor-pointer {mpRole === 'p2p'
                    ? 'bg-emerald-500 text-zinc-950'
                    : 'bg-zinc-950 text-zinc-400 border border-zinc-800 hover:text-zinc-200'}"
                >
                  🌐 P2P-комната (без сервера и Radmin)
                </button>
                <button
                  onclick={() => (mpRole = 'join')}
                  class="px-3.5 py-1.5 rounded-lg font-bold cursor-pointer {mpRole === 'join'
                    ? 'bg-amber-500 text-zinc-950'
                    : 'bg-zinc-950 text-zinc-400 border border-zinc-800 hover:text-zinc-200'}"
                >
                  🖥️ Свой сервер / VPS
                </button>
                <button
                  onclick={() => (mpRole = 'host')}
                  class="px-3.5 py-1.5 rounded-lg font-bold cursor-pointer {mpRole === 'host'
                    ? 'bg-amber-500 text-zinc-950'
                    : 'bg-zinc-950 text-zinc-400 border border-zinc-800 hover:text-zinc-200'}"
                >
                  🏠 Локальный LAN-сервер
                </button>
              </div>

              {#if mpRole === 'p2p'}
                <div class="grid grid-cols-1 md:grid-cols-2 gap-4 text-xs">
                  <!-- P2P Host -->
                  <div class="p-4 rounded-xl bg-zinc-950 border border-emerald-500/30 space-y-3">
                    <div>
                      <div class="font-bold text-sm text-emerald-400">Создать P2P-комнату (Хост)</div>
                      <p class="text-[11px] text-zinc-400 mt-0.5">
                        Работает напрямую через <code class="text-emerald-300">iroh</code> (QUIC + авто-пробитие NAT + резервный Relay). Radmin и проброс портов не нужны!
                      </p>
                    </div>
                    <div class="grid grid-cols-2 gap-2">
                      <label class="space-y-1">
                        <span class="text-zinc-400">Код комнаты</span>
                        <input bind:value={roomCode} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-900 border border-zinc-800 uppercase font-mono" />
                      </label>
                      <label class="space-y-1">
                        <span class="text-zinc-400">Пароль (опц.)</span>
                        <input type="password" bind:value={roomPassword} placeholder="Без пароля" class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-900 border border-zinc-800" />
                      </label>
                    </div>
                    <button
                      onclick={hostP2pRoom}
                      disabled={p2pBusy}
                      class="w-full py-2.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer disabled:opacity-50"
                    >
                      {p2pBusy ? 'Поднимаем P2P-узел...' : '🚀 Запустить P2P-комнату'}
                    </button>

                    {#if hud?.p2p_invite_code}
                      <div class="p-2.5 rounded-lg bg-emerald-500/10 border border-emerald-500/30 space-y-2">
                        <div class="text-[11px] font-bold text-emerald-300">✅ P2P-комната активна! Отправьте код другу:</div>
                        <div class="flex gap-1.5">
                          <input
                            readonly
                            value={hud.p2p_invite_code}
                            class="flex-1 px-2 py-1 rounded bg-zinc-900 border border-zinc-800 font-mono text-[10px] text-zinc-300"
                          />
                          <button
                            onclick={copyP2pInvite}
                            class="px-3 py-1 rounded bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer shrink-0"
                          >
                            📋 Копировать
                          </button>
                        </div>
                      </div>
                    {/if}
                  </div>

                  <!-- P2P Guest -->
                  <div class="p-4 rounded-xl bg-zinc-950 border border-zinc-800 space-y-3">
                    <div>
                      <div class="font-bold text-sm text-sky-400">Войти в P2P-комнату друга</div>
                      <p class="text-[11px] text-zinc-400 mt-0.5">
                        Вставьте код <code class="text-sky-300">DRAGGY-P2P:...</code>, который скопировал хост.
                      </p>
                    </div>
                    <label class="block space-y-1">
                      <span class="text-zinc-400">Код приглашения от хоста</span>
                      <textarea
                        bind:value={p2pInviteInput}
                        rows="3"
                        placeholder="DRAGGY-P2P:..."
                        class="w-full p-2 rounded-lg bg-zinc-900 border border-zinc-800 font-mono text-[11px] focus:border-sky-500 outline-none"
                      ></textarea>
                    </label>
                    <label class="block space-y-1">
                      <span class="text-zinc-400">Пароль комнаты (если задан хостом)</span>
                      <input type="password" bind:value={roomPassword} placeholder="Оставьте пустым" class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-900 border border-zinc-800" />
                    </label>
                    <button
                      onclick={joinP2pRoom}
                      disabled={p2pBusy}
                      class="w-full py-2.5 rounded-xl bg-sky-500 hover:bg-sky-400 text-zinc-950 font-bold cursor-pointer disabled:opacity-50"
                    >
                      {p2pBusy ? 'Подключение по P2P...' : '🔗 Подключиться к другу'}
                    </button>
                  </div>
                </div>
              {:else if mpRole === 'host'}
                <div class="grid grid-cols-1 md:grid-cols-3 gap-3 text-xs">
                  <label class="space-y-1">
                    <span class="text-zinc-400">Код комнаты</span>
                    <input
                      bind:value={roomCode}
                      class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 uppercase font-mono"
                    />
                  </label>
                  <label class="space-y-1">
                    <span class="text-zinc-400">Пароль комнаты (необязательно)</span>
                    <input
                      type="password"
                      bind:value={roomPassword}
                      placeholder="Без пароля"
                      class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 font-mono"
                    />
                  </label>
                  <div class="flex items-end gap-2">
                    <button
                      onclick={hostCreateRoom}
                      class="flex-1 py-2 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer"
                    >
                      {connectedRoom ? 'Переподключиться' : 'Создать комнату'}
                    </button>
                    {#if localServerRunning}
                      <button
                        onclick={stopLocalServer}
                        class="px-3 py-2 rounded-lg bg-red-500/20 text-red-300 border border-red-500/30 cursor-pointer"
                      >
                        Стоп
                      </button>
                    {/if}
                  </div>
                </div>
                {#if localServerAddr}
                  <p class="text-[11px] text-emerald-400">
                    Сервер запущен на порту <code class="bg-zinc-950 px-1.5 py-0.5 rounded">7878</code>. Друзья могут подключиться по вашему IP (или Radmin/ZeroTier): <code class="bg-zinc-950 px-1.5 py-0.5 rounded">ws://&lt;ВАШ_IP&gt;:7878/ws</code>
                  </p>
                {/if}
              {:else}
                <div class="grid grid-cols-1 md:grid-cols-4 gap-3 text-xs">
                  <label class="md:col-span-2 space-y-1">
                    <span class="text-zinc-400">Адрес сервера (сохраняется автоматически)</span>
                    <input
                      bind:value={serverUrl}
                      class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 font-mono"
                    />
                  </label>
                  <label class="space-y-1">
                    <span class="text-zinc-400">Код комнаты</span>
                    <input
                      bind:value={roomCode}
                      class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 uppercase font-mono"
                    />
                  </label>
                  <label class="space-y-1">
                    <span class="text-zinc-400">Пароль (если есть)</span>
                    <input
                      type="password"
                      bind:value={roomPassword}
                      placeholder="—"
                      class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 font-mono"
                    />
                  </label>
                </div>
                <div class="flex gap-2 text-xs">
                  <button
                    onclick={joinExistingRoom}
                    class="px-5 py-2 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer"
                  >
                    Войти в комнату
                  </button>
                  {#if connectedRoom}
                    <button
                      onclick={disconnectRoom}
                      class="px-4 py-2 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-300 cursor-pointer"
                    >
                      Выйти
                    </button>
                  {/if}
                </div>
              {/if}

              {#if connectedRoom}
                <div class="pt-3 border-t border-zinc-800 space-y-3">
                  <!-- Ready Check + Spectator Mode Toggle -->
                  <div class="grid grid-cols-1 md:grid-cols-2 gap-2.5 text-xs">
                    <div class="flex items-center justify-between p-3 rounded-xl bg-zinc-950 border border-zinc-800">
                      <div>
                        <div class="font-bold text-zinc-200">{tr(lang, 'Готовность к старту', 'Start Ready Check')}</div>
                        <div class="text-[11px] text-zinc-400">
                          {hud?.spectator_mode
                            ? tr(lang, 'Не требуется для наблюдателей и судей', 'Not required for Spectators & Judges')
                            : tr(lang, 'Отметьте, когда встали на линию', 'Mark ready when staged on the line')}
                        </div>
                      </div>
                      <button
                        onclick={toggleReady}
                        disabled={hud?.spectator_mode}
                        class="px-3 py-1.5 rounded-lg font-bold cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed {myReady && !hud?.spectator_mode
                          ? 'bg-emerald-500 text-zinc-950'
                          : 'bg-zinc-800 hover:bg-zinc-700 text-zinc-300'}"
                      >
                        {myReady && !hud?.spectator_mode ? tr(lang, '✓ Готов', '✓ Ready') : tr(lang, 'Не готов', 'Not ready')}
                      </button>
                    </div>
                    <div class="flex items-center justify-between p-3 rounded-xl bg-zinc-950 border border-zinc-800">
                      <div>
                        <div class="font-bold text-zinc-200">{tr(lang, 'Моя роль в комнате', 'My Room Role')}</div>
                        <div class="text-[11px] text-zinc-400">
                          {hud?.my_role === 'judge'
                            ? tr(lang, 'Вы назначены судьёй комнаты (управление стартом и сбросом)', 'You are appointed as Judge (can start & reset race)')
                            : hud?.spectator_mode
                              ? tr(lang, 'Наблюдатель: не участвует в гонке, видит все виджеты', 'Spectator: not racing, sees all widgets')
                              : tr(lang, 'Участвует в заезде и таблице результатов', 'Participating in the race & standings')}
                        </div>
                      </div>
                      <button
                        onclick={toggleSpectatorMode}
                        class="px-3 py-1.5 rounded-lg font-bold cursor-pointer {hud?.my_role === 'judge'
                          ? 'bg-purple-500 text-zinc-950'
                          : hud?.spectator_mode
                            ? 'bg-sky-500 text-zinc-950'
                            : 'bg-zinc-800 hover:bg-zinc-700 text-zinc-300'}"
                      >
                        {hud?.my_role === 'judge'
                          ? tr(lang, '⚖️ Судья', '⚖️ Judge')
                          : hud?.spectator_mode
                            ? tr(lang, '👁 Наблюдатель', '👁 Spectator')
                            : tr(lang, '🏎 Гонщик', '🏎 Racer')}
                      </button>
                    </div>
                  </div>

                  <!-- Roster with Roles, Admin Role Selector & Transfer Admin -->
                  <div class="space-y-1.5">
                    <div class="flex items-center justify-between text-[11px] font-bold uppercase tracking-wider text-zinc-400">
                      <span>{tr(lang, 'Участники комнаты', 'Room Participants')} ({hud?.drivers.length ?? 0})</span>
                      {#if !anyExplicitJudge}
                        <span class="text-[10px] font-normal normal-case text-amber-300/80">
                          {tr(lang, 'Судья не назначен — обязанности судьи у админа комнаты', 'No Judge assigned — room Admin acts as Judge')}
                        </span>
                      {/if}
                    </div>
                    <div class="space-y-1.5">
                      {#each hud?.drivers ?? [] as d}
                        {@const effRole: DriverRole = d.role ?? (d.spectator ? 'spectator' : 'racer')}
                        {@const isRowHost = d.driver_id === hud?.host_id}
                        <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 text-xs">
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
                              {#if d.ready}
                                <span class="px-1.5 py-0.5 rounded bg-emerald-500/20 text-emerald-300 text-[10px] font-bold">
                                  ✓ {tr(lang, 'Готов', 'Ready')}
                                </span>
                              {/if}
                            {/if}
                          </div>
                          {#if hud?.is_host}
                            <div class="flex items-center gap-1.5">
                              <select
                                value={effRole}
                                onchange={(e) =>
                                  changeDriverRole(
                                    d.driver_id,
                                    (e.currentTarget as HTMLSelectElement).value as DriverRole,
                                    d.name,
                                  )}
                                title={tr(lang, 'Изменить роль участника', 'Change participant role')}
                                class="px-2 py-1 rounded bg-zinc-900 border border-zinc-700 text-zinc-200 text-[11px] font-semibold cursor-pointer focus:border-amber-500 outline-none"
                              >
                                <option value="racer">🏎 {tr(lang, 'Гонщик', 'Racer')}</option>
                                <option value="spectator">👁 {tr(lang, 'Наблюдатель', 'Spectator')}</option>
                                <option value="judge">⚖️ {tr(lang, 'Судья', 'Judge')}</option>
                              </select>
                              {#if d.driver_id !== hud?.my_driver_id}
                                <button
                                  onclick={() => transferAdminTo(d.driver_id, d.name)}
                                  class="px-2.5 py-1 rounded bg-zinc-800 hover:bg-amber-500 hover:text-zinc-950 text-zinc-300 text-[11px] font-semibold transition cursor-pointer"
                                >
                                  {tr(lang, 'Передать админку', 'Make Admin')}
                                </button>
                                <button
                                  onclick={() => kickParticipant(d.driver_id, d.name)}
                                  class="px-2.5 py-1 rounded bg-red-500/15 border border-red-500/30 hover:bg-red-500 hover:text-white text-red-300 text-[11px] font-semibold transition cursor-pointer"
                                >
                                  {tr(lang, 'Кикнуть', 'Kick')}
                                </button>
                              {/if}
                            </div>
                          {/if}
                        </div>
                      {/each}
                    </div>
                  </div>

                  <div class="flex justify-end">
                    <button
                      onclick={() => (section = 'track')}
                      class="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold text-xs cursor-pointer"
                    >
                      {tr(lang, 'Далее: Выбор трассы →', 'Next: Select Track →')}
                    </button>
                  </div>
                </div>
              {/if}
            </div>
          {/if}
        </div>

      <!-- ==================== STEP 3: TRACK SELECTION & RECORDER ==================== -->
      {:else if section === 'track'}
        <div class="max-w-4xl space-y-5">
          <div class="flex items-center justify-between">
            <div>
              <h2 class="text-xl font-black">{tr(lang, 'Шаг 3 · Трасса и параметры', 'Step 3 · Track & Setup')}</h2>
              <p class="text-xs text-zinc-400 mt-1">
                Поставьте быстрый Drag прямо перед собой, выберите сохранённую трассу или разметьте новую в игре.
              </p>
            </div>
            {#if step3Ready}
              <button
                onclick={() => (section = 'race')}
                class="px-4 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold text-xs cursor-pointer"
              >
                Перейти к заезду →
              </button>
            {/if}
          </div>

          <!-- Sub-tabs -->
          <div class="flex flex-wrap gap-2 text-xs">
            {#each [
              ['quick_drag', '⚡ Быстрый Drag перед собой'],
              ['free_dragy', '🚀 Свободный Dragy / Roll'],
              ['saved', `📍 Мои трассы (${userTracks.length})`],
              ['record', '✏️ Разметить новую трассу']
            ] as [id, label]}
              <button
                onclick={() => (trackTab = id as TrackSubTab)}
                class="px-4 py-2 rounded-xl font-bold border transition cursor-pointer {trackTab === id
                  ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                  : 'bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-200'}"
              >
                {label}
              </button>
            {/each}
          </div>

          {#if trackTab === 'free_dragy'}
            <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-4">
              <div>
                <h3 class="text-base font-bold">🚀 {tr(lang, 'Свободный режим Free Dragy / Roll (без ворот)', 'Free Dragy / Roll Mode (no gates)')}</h3>
                <p class="text-xs text-zinc-400 mt-1">
                  Едьте по любой дороге (прямой или извилистой) — ворота не нужны!
                </p>
              </div>
              <div class="grid grid-cols-1 md:grid-cols-3 gap-3 text-xs">
                <div class="p-3.5 rounded-xl bg-zinc-950 border border-zinc-800 space-y-1">
                  <div class="font-bold text-amber-400">🏁 Старт с места</div>
                  <p class="text-zinc-400">
                    Остановитесь до <code class="text-emerald-400">STAGED</code> и жмите газ: замеряются <strong>0–60 / 0–100</strong>, <strong>60ft</strong>, <strong>1/8</strong>, <strong>1/4</strong>, <strong>1/2 мили</strong> и <strong>1 км</strong>!
                  </p>
                </div>
                <div class="p-3.5 rounded-xl bg-zinc-950 border border-zinc-800 space-y-1">
                  <div class="font-bold text-sky-400">⚡ С хода (Roll-On)</div>
                  <p class="text-zinc-400">
                    Без остановки: автоматически ловятся <strong>40–80 MPH</strong>, <strong>60–100 KM/H</strong>, <strong>100–200 KM/H</strong> и <strong>60–130 MPH</strong>!
                  </p>
                </div>
                <div class="p-3.5 rounded-xl bg-zinc-950 border border-zinc-800 space-y-1">
                  <div class="font-bold text-rose-400">🛑 Торможение</div>
                  <p class="text-zinc-400">
                    Резко затормозите со <strong>100 KM/H</strong> или <strong>60 MPH</strong> до нуля — DRAGGY замерит время и тормозной путь в метрах!
                  </p>
                </div>
              </div>
              <div class="flex flex-wrap items-center gap-2 text-xs">
                <span class="text-zinc-400">Финиш с места:</span>
                {#each [
                  [402.336, '402 м (1/4 mi)'],
                  [804.672, '804 м (1/2 mi)'],
                  [1000, '1000 м (1 км)'],
                ] as [d, lbl]}
                  <button
                    onclick={() => (freeDragyDistanceM = d as number)}
                    class="px-3 py-1.5 rounded-lg border font-semibold cursor-pointer {Math.abs(freeDragyDistanceM - (d as number)) < 2
                      ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                      : 'bg-zinc-950 border-zinc-800 text-zinc-400 hover:border-zinc-600'}"
                  >
                    {lbl}
                  </button>
                {/each}
              </div>
              <button
                onclick={() => startFreeDragy()}
                class="px-5 py-2.5 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold text-xs cursor-pointer"
              >
                Запустить Free Dragy и перейти к приборам →
              </button>
            </div>
          {:else if trackTab === 'quick_drag'}
            <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 flex flex-col md:flex-row gap-6 items-center">
              <div class="flex-1 space-y-4">
                <div>
                  <h3 class="text-base font-bold">{tr(lang, 'Быстрый Drag строго по вашему курсу', 'Quick Drag Straight Ahead')}</h3>
                  <p class="text-xs text-zinc-400 mt-1">
                    Встаньте на прямой дороге в игре и выберите дистанцию — DRAGGY поставит зону старта под вами, а финишную линию строго впереди. Просто трогайтесь с места!
                  </p>
                </div>
                <div class="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
                  {#each [
                    [200, '200 м'],
                    [402.336, '402 м (1/4 mi)'],
                    [804.672, '804 м (1/2 mi)'],
                    [1000, '1000 м (1 км)']
                  ] as [d, lbl]}
                    <button
                      onclick={() => createDragAhead(d as number)}
                      class="py-2.5 px-3 rounded-xl bg-amber-500/15 border border-amber-500/40 text-amber-300 hover:bg-amber-500/25 font-bold cursor-pointer"
                    >
                      {lbl}
                    </button>
                  {/each}
                </div>
                <div class="flex items-center gap-2 text-xs">
                  <span class="text-zinc-400">Своя дистанция (м):</span>
                  <input
                    type="number"
                    bind:value={dragAheadDistM}
                    min="50"
                    max="20000"
                    step="50"
                    class="w-24 px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800 text-center tabular-nums"
                  />
                  <button
                    onclick={() => createDragAhead()}
                    class="px-4 py-1.5 rounded-lg bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold cursor-pointer"
                  >
                    Поставить финиш
                  </button>
                </div>
              </div>
              {#if hud}
                <TrackMiniMap
                  gates={hud.map_gates}
                  startZone={hud.map_start_zone}
                  truckX={hud.pos_x}
                  truckZ={hud.pos_z}
                  headingRad={hud.heading_rad}
                  showTruck={hud.connected_telemetry}
                  mode={hud.track_mode}
                  size={200}
                />
              {/if}
            </div>
          {:else if trackTab === 'saved'}
            {#if editingTrack}
              <TrackEditor
                initialTrack={editingTrack}
                truckX={hud?.pos_x ?? 0}
                truckZ={hud?.pos_z ?? 0}
                headingRad={hud?.heading_rad ?? 0}
                showTruck={hud?.connected_telemetry ?? false}
                onSave={saveTrackFromEditor}
                onCancel={() => (editingTrack = null)}
              />
            {:else}
              <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-4">
                <div class="flex items-center justify-between">
                  <span class="text-xs font-bold text-zinc-300">Сохранённые трассы ({userTracks.length})</span>
                  <button
                    onclick={() => (showImportJson = !showImportJson)}
                    class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs text-zinc-200 cursor-pointer"
                  >
                    {showImportJson ? 'Скрыть импорт' : '+ Импорт кода / JSON'}
                  </button>
                </div>

                {#if showImportJson}
                  <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2 text-xs">
                    <textarea
                      bind:value={importJsonText}
                      rows="4"
                      placeholder="Вставьте код DRAGGY1:... или JSON трассы от друга..."
                      class="w-full p-2 rounded bg-zinc-900 border border-zinc-800 font-mono text-[11px]"
                    ></textarea>
                    <button
                      onclick={importTrackFromJson}
                      class="px-4 py-1.5 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer"
                    >
                      Импортировать и сохранить
                    </button>
                  </div>
                {/if}

                {#if userTracks.length === 0}
                  <p class="text-xs text-zinc-400">
                    У вас пока нет сохранённых трасс. Перейдите во вкладку <strong>«Разметить новую трассу»</strong> или импортируйте JSON!
                  </p>
                {:else}
                  <div class="grid grid-cols-1 md:grid-cols-2 gap-3">
                    {#each userTracks as t}
                      <div class="p-3.5 rounded-xl bg-zinc-950 border flex items-center justify-between gap-2 {hud?.track_name === t.name
                        ? 'border-emerald-500'
                        : 'border-zinc-800'}">
                        <div class="min-w-0">
                          <div class="font-bold text-sm truncate">{t.name}</div>
                          <div class="text-[11px] text-zinc-400">
                            {t.mode === 'drag' ? 'Drag' : `Кольцо · ${t.laps} кр.`} · {t.gates.length} ворот
                          </div>
                        </div>
                        <div class="flex items-center gap-1.5 shrink-0">
                          <button
                            onclick={() => copyTrackShareCode(t)}
                            class="px-2.5 py-1.5 rounded-lg bg-sky-500/15 hover:bg-sky-500/30 border border-sky-500/30 text-sky-300 text-xs cursor-pointer"
                            title="Скопировать короткий код трассы для отправки другу"
                          >
                            🔗 Код
                          </button>
                          <button
                            onclick={() => (editingTrack = t)}
                            class="px-2.5 py-1.5 rounded-lg bg-zinc-800 hover:bg-amber-500 hover:text-zinc-950 text-zinc-300 text-xs cursor-pointer"
                            title="Редактировать точки и регламент"
                          >
                            ✏️
                          </button>
                          <button
                            onclick={() => loadSavedTrack(t)}
                            class="px-3 py-1.5 rounded-lg font-bold text-xs cursor-pointer {hud?.track_name === t.name
                              ? 'bg-emerald-500 text-zinc-950'
                              : 'bg-zinc-800 hover:bg-zinc-700 text-zinc-200'}"
                          >
                            {hud?.track_name === t.name ? 'Выбрана' : 'Выбрать'}
                          </button>
                          <button
                            onclick={() => deleteTrack(t.id)}
                            class="px-2 py-1.5 rounded-lg bg-red-500/15 hover:bg-red-500 text-red-300 hover:text-white text-xs cursor-pointer"
                            title="Удалить трассу"
                          >
                            🗑
                          </button>
                        </div>
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>
            {/if}
          {:else}
            <!-- Track Recorder -->
            <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-4">
              <div class="grid grid-cols-2 md:grid-cols-5 gap-3 text-xs">
                <label class="col-span-2 space-y-1">
                  <span class="text-zinc-400">Название трассы</span>
                  <input bind:value={recName} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800" />
                </label>
                <label class="space-y-1">
                  <span class="text-zinc-400">Режим</span>
                  <select bind:value={recMode} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800">
                    <option value="circuit">Кольцо (Circuit)</option>
                    <option value="drag">Драг (A → B)</option>
                  </select>
                </label>
                <label class="space-y-1">
                  <span class="text-zinc-400">Кругов</span>
                  <input type="number" bind:value={recLaps} min="1" max="999" disabled={recMode === 'drag'} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800 disabled:opacity-40" />
                </label>
                <label class="space-y-1">
                  <span class="text-zinc-400">Ширина (м)</span>
                  <input type="number" bind:value={recWidth} min="5" max="100" class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800" />
                </label>
              </div>

              <div class="flex flex-wrap gap-2 text-xs">
                {#if !recActive}
                  <button onclick={startRecording} class="px-4 py-2 rounded-xl bg-amber-500 text-zinc-950 font-bold cursor-pointer">
                    Начать разметку
                  </button>
                {:else}
                  {#if recMode === 'drag'}
                    <button onclick={recorderSetStartZone} class="px-3 py-2 rounded-xl bg-sky-500/20 border border-sky-500/40 text-sky-300 font-semibold cursor-pointer">
                      Задать зону старта
                    </button>
                  {/if}
                  <button onclick={recorderAddGate} class="px-4 py-2 rounded-xl bg-emerald-500 text-zinc-950 font-bold cursor-pointer">
                    + Поставить ворота ({recGateCount}) · F10
                  </button>
                  {#if recGateCount > 0}
                    <button onclick={recorderUndo} class="px-3 py-2 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer">
                      Отменить последние
                    </button>
                  {/if}
                  <button onclick={recorderFinish} class="px-4 py-2 rounded-xl bg-amber-500 text-zinc-950 font-bold cursor-pointer">
                    Завершить и сохранить
                  </button>
                  <button onclick={recorderCancel} class="px-3 py-2 rounded-xl bg-red-500/15 border border-red-500/30 text-red-300 cursor-pointer">
                    Отмена
                  </button>
                {/if}
              </div>

              <div class="flex flex-col md:flex-row gap-4 items-center">
                <div class="flex-1 space-y-1.5 text-xs text-zinc-400">
                  <p>1. Линия ворот строится <strong>от центра авто</strong> (половина влево, половина вправо).</p>
                  <p>2. В режиме <strong>Кольцо</strong>: 1-е ворота (<code class="text-emerald-400">S/F</code>) = Старт и Финиш, 2-е и далее = сектора.</p>
                  <p>3. Нажимайте <code class="text-amber-300">F10</code> прямо за рулём в игре, не сворачивая ATS/ETS2.</p>
                </div>
                {#if hud}
                  <TrackMiniMap
                    gates={hud.map_gates}
                    startZone={hud.map_start_zone}
                    truckX={hud.pos_x}
                    truckZ={hud.pos_z}
                    headingRad={hud.heading_rad}
                    mode={recActive ? recMode : hud.track_mode}
                    size={190}
                  />
                {/if}
              </div>
            </div>
          {/if}
        </div>

      <!-- ==================== STEP 4: LIVE RACE & RESULTS TABLE ==================== -->
      {:else if section === 'race'}
        <div class="space-y-4">
          <!-- Race Control Bar -->
          <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 flex flex-wrap items-center justify-between gap-3">
            <div>
              <div class="text-base font-black">{hud?.track_name ?? 'Трасса не выбрана'}</div>
              <div class="text-xs text-zinc-400">
                Статус: <strong class="text-emerald-400 uppercase">{formatRaceState(hud?.race_state)}</strong>
                {#if hud?.track_mode === 'circuit'}
                  · Круг {hud.current_lap}/{hud.total_laps}
                {/if}
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-2 text-xs">
              {#if hud?.track_mode === 'free_dragy'}
                <button
                  onclick={resetRace}
                  class="px-3.5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold cursor-pointer"
                >
                  🔄 Сбросить Free Dragy
                </button>
              {:else if canControlRace}
                {#if hud?.track_mode === 'circuit'}
                  <div class="flex items-center gap-1.5 bg-zinc-950 border border-zinc-800 rounded-lg px-2 py-1">
                    <span class="text-zinc-400">Кругов:</span>
                    <input
                      type="number"
                      bind:value={activeLaps}
                      min="1"
                      max="999"
                      class="w-12 bg-transparent text-center font-bold outline-none tabular-nums"
                    />
                    <button onclick={applyTrackLaps} class="text-amber-400 hover:underline font-semibold cursor-pointer">
                      OK
                    </button>
                  </div>
                {/if}
                <button
                  onclick={startCountdown}
                  class="px-3.5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold cursor-pointer"
                >
                  🚦 Светофор 5с
                </button>
                <button
                  onclick={resetRace}
                  class="px-3.5 py-2 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 font-semibold cursor-pointer"
                >
                  {connectedRoom ? '🔄 Сбросить заезд (для всех)' : '🔄 Сбросить заезд'}
                </button>
              {:else}
                <span class="px-3 py-1.5 rounded-xl bg-zinc-950 border border-zinc-800 text-zinc-400">
                  👑 Стартом и сбросом управляет Админ комнаты
                </span>
              {/if}
            </div>
          </div>

          {#if hud?.track_mode === 'free_dragy'}
            <div class="grid grid-cols-1 md:grid-cols-2 gap-3 text-xs">
              <div class="p-3 rounded-xl bg-zinc-900/70 border border-emerald-500/25">
                <div class="font-bold text-emerald-400">🏁 С места (0–60 / 0–100 / 1/4 мили)</div>
                <p class="text-zinc-400 mt-1">
                  Остановитесь до <strong class="text-zinc-200">0</strong> — статус станет <code class="text-amber-300">STAGED</code>.
                  Жмите газ: секундомер сам остановится ровно на <strong class="text-zinc-200">402 м (1/4 мили)</strong> и сохранит результат.
                </p>
              </div>
              <div class="p-3 rounded-xl bg-zinc-900/70 border border-sky-500/25">
                <div class="font-bold text-sky-400">⚡ С хода / с разгона (Roll)</div>
                <p class="text-zinc-400 mt-1">
                  Останавливаться <strong class="text-zinc-200">не нужно</strong>! Сбросьте скорость ниже
                  <strong class="text-zinc-200">40 MPH</strong> (<strong class="text-zinc-200">60 KM/H</strong>),
                  затем жмите газ в пол — замер начнётся сам и зафиксируется на
                  <strong class="text-zinc-200">80 MPH</strong> (<strong class="text-zinc-200">100 KM/H</strong>).
                </p>
              </div>
            </div>
          {/if}

          <!-- Live Telemetry + MiniMap Row -->
          <div class="grid grid-cols-1 md:grid-cols-4 gap-3 items-center">
            <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-center">
              <div class="text-[10px] text-zinc-400 uppercase">Скорость</div>
              <div class="text-3xl font-black tabular-nums text-amber-400">{Math.round(spd.value)}</div>
              <div class="text-[11px] text-zinc-500">{spd.unit}</div>
            </div>
            <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-center">
              <div class="text-[10px] text-zinc-400 uppercase">Передача</div>
              <div class="text-3xl font-black tabular-nums">G{hud?.gear ?? 0}</div>
              <div class="text-[11px] text-zinc-500 tabular-nums">{Math.round(hud?.rpm ?? 0)} RPM</div>
            </div>
            <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-center">
              <div class="text-[10px] text-zinc-400 uppercase">Таймер</div>
              <div class="text-2xl font-black tabular-nums text-emerald-400">{formatMs(hud?.elapsed_ms ?? 0)}</div>
              {#if hud?.ghost_delta_ms != null && (hud.race_state === 'racing' || hud.race_state === 'running')}
                <div class="text-[11px] font-mono font-bold {hud.ghost_delta_ms <= 0 ? 'text-emerald-400' : 'text-red-400'}">
                  Ghost {hud.ghost_delta_ms <= 0 ? '-' : '+'}{(Math.abs(hud.ghost_delta_ms) / 1000).toFixed(3)}s
                </div>
              {:else}
                <div class="text-[11px] text-zinc-500">Best: {formatMs(hud?.best_lap_ms)}</div>
              {/if}
            </div>
            <div class="flex justify-center">
              {#if hud}
                <TrackMiniMap
                  gates={hud.map_gates}
                  startZone={hud.map_start_zone}
                  truckX={hud.pos_x}
                  truckZ={hud.pos_z}
                  headingRad={hud.heading_rad}
                  showTruck={hud.connected_telemetry}
                  {opponents}
                  ghostPos={hud.ghost_pos_x != null && hud.ghost_pos_z != null && (hud.race_state === 'racing' || hud.race_state === 'running')
                    ? { x: hud.ghost_pos_x, z: hud.ghost_pos_z }
                    : null}
                  mode={hud.track_mode}
                  size={128}
                  compact={true}
                />
              {/if}
            </div>
          </div>

          <!-- Multiplayer Live Standings (only when drivers exist) -->
          {#if hud && hud.standings.length > 0}
            <section class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800">
              <h3 class="text-sm font-bold mb-2">Live Standings ({tr(lang, 'Комната', 'Room')} {hud.room_code})</h3>
              <table class="w-full text-xs tabular-nums">
                <thead class="text-zinc-500 border-b border-zinc-800">
                  <tr class="text-left">
                    <th class="py-1.5">#</th>
                    <th>Гонщик</th>
                    <th>Круг</th>
                    <th>Отрыв</th>
                    <th>Лучший круг</th>
                    <th>Скорость</th>
                  </tr>
                </thead>
                <tbody>
                  {#each hud.standings as row}
                    {@const rowSpd = formatSpeed(row.speed_kph, hud.game, hud.speed_unit)}
                    <tr class="border-b border-zinc-800/50">
                      <td class="py-1.5 font-bold text-amber-400">P{row.position}</td>
                      <td class="font-medium">{row.name} {!row.valid ? '⚠️' : ''}</td>
                      <td>{row.lap}</td>
                      <td>{row.position === 1 ? 'LEADER' : row.gap_to_leader_ms != null ? `+${formatMs(row.gap_to_leader_ms)}` : '--'}</td>
                      <td class="text-emerald-400">{formatMs(row.best_lap_ms)}</td>
                      <td>{Math.round(rowSpd.value)} {rowSpd.unit}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </section>
          {/if}

          <!-- Dedicated Large Dragy Instrument Tiles (Free Dragy & Drag modes) -->
          {#if hud && (hud.track_mode === 'free_dragy' || hud.track_mode === 'drag')}
            {@const dm = hud.drag_metrics}
            <section class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3">
              <div class="flex items-center justify-between">
                <h3 class="text-sm font-bold text-amber-400">🚀 {tr(lang, 'Приборная панель Dragy', 'Dragy Performance Telemetry')} ({spd.unit})</h3>
                {#if hud.track_mode === 'free_dragy'}
                  <span class="text-xs font-mono text-zinc-400">
                    Дистанция: <strong class="text-amber-300">{Math.round(hud.free_dragy_dist_m ?? 0)} / {Math.round(hud.free_dragy_target_m ?? 402)} м</strong>
                  </span>
                {/if}
              </div>

              {#if hud.track_mode === 'free_dragy'}
                <div class="h-2 w-full bg-zinc-950 rounded-full overflow-hidden border border-zinc-800">
                  <div
                    class="h-full bg-gradient-to-r from-amber-500 to-emerald-400 transition-all duration-75"
                    style="width: {Math.min(100, ((hud.free_dragy_dist_m ?? 0) / Math.max(1, hud.free_dragy_target_m ?? 402)) * 100)}%"
                  ></div>
                </div>
              {/if}

              <div class="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 gap-2.5 tabular-nums">
                <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800">
                  <div class="text-[10px] text-zinc-400 uppercase">{spd.isMph ? '0–60 MPH' : '0–100 KM/H'}</div>
                  <div class="text-xl font-black text-zinc-100 mt-0.5">
                    {formatMs(spd.isMph ? dm?.zero_to_60_mph_ms : dm?.zero_to_100_kph_ms)}
                  </div>
                </div>
                <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800">
                  <div class="text-[10px] text-zinc-400 uppercase">60 ft / 1/8 mi</div>
                  <div class="text-lg font-black text-zinc-100 mt-0.5">
                    {formatMs(dm?.sixty_ft_ms)} <span class="text-zinc-600">/</span> {formatMs(dm?.eighth_mile_ms)}
                  </div>
                </div>
                <div class="p-3 rounded-xl bg-zinc-950 border border-amber-500/30">
                  <div class="text-[10px] text-amber-400 uppercase">1/4 mi (402 м)</div>
                  <div class="text-xl font-black text-amber-300 mt-0.5">{formatMs(dm?.quarter_mile_ms)}</div>
                </div>
                <div class="p-3 rounded-xl bg-zinc-950 border border-sky-500/30">
                  <div class="text-[10px] text-sky-400 uppercase">{spd.isMph ? 'Roll 40–80 MPH' : 'Roll 60–100 KM/H'}</div>
                  <div class="text-xl font-black text-sky-300 mt-0.5">
                    {formatMs(spd.isMph ? dm?.roll_40_80_mph_ms : dm?.roll_60_100_kph_ms)}
                  </div>
                </div>
                <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800">
                  <div class="text-[10px] text-zinc-400 uppercase">{spd.isMph ? 'Roll 60–130 MPH' : 'Roll 100–200 KM/H'}</div>
                  <div class="text-lg font-bold text-sky-200 mt-0.5">
                    {formatMs(spd.isMph ? dm?.roll_60_130_mph_ms : dm?.roll_100_200_kph_ms)}
                  </div>
                </div>
                <div class="p-3 rounded-xl bg-zinc-950 border border-rose-500/25">
                  <div class="text-[10px] text-rose-400 uppercase">{spd.isMph ? 'Торможение 60–0' : 'Торможение 100–0'}</div>
                  <div class="text-lg font-bold text-rose-300 mt-0.5">
                    {#if spd.isMph && dm?.brake_60_0_mph_ms != null}
                      {formatMs(dm.brake_60_0_mph_ms)} <span class="text-xs text-zinc-400">({(dm.brake_60_0_mph_m ?? 0).toFixed(1)}м)</span>
                    {:else if !spd.isMph && dm?.brake_100_0_kph_ms != null}
                      {formatMs(dm.brake_100_0_kph_ms)} <span class="text-xs text-zinc-400">({(dm.brake_100_0_kph_m ?? 0).toFixed(1)}м)</span>
                    {:else}
                      --.--
                    {/if}
                  </div>
                </div>
                <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800">
                  <div class="text-[10px] text-zinc-400 uppercase">Макс. скорость</div>
                  <div class="text-lg font-bold text-emerald-300 mt-0.5">
                    {dm ? `${(spd.isMph ? dm.max_speed_kph * 0.621371 : dm.max_speed_kph).toFixed(1)} ${spd.unit}` : '--'}
                  </div>
                </div>
                <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800">
                  <div class="text-[10px] text-zinc-400 uppercase">Уклон ΔY</div>
                  <div class="text-lg font-bold text-zinc-200 mt-0.5">
                    {dm ? `${dm.elevation_delta_m >= 0 ? '+' : ''}${dm.elevation_delta_m.toFixed(1)} м` : '--'}
                  </div>
                </div>
              </div>
            </section>
          {/if}

          <!-- Detailed Checkpoint Telemetry Table + Final Row (Circuit / Drag with gates) -->
          {#if hud?.track_mode !== 'free_dragy' || (hud?.gate_splits.length ?? 0) > 0}
          <section class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3">
            <div class="flex items-center justify-between">
              <h3 class="text-sm font-bold">{tr(lang, 'Прохождение точек и итоговые результаты', 'Gate Splits & Final Results')}</h3>
              <div class="flex items-center gap-2 text-xs text-zinc-400">
                <span>Отсечек: {hud?.gate_splits.length ?? 0} · {spd.unit}</span>
                {#if hud && hud.gate_splits.length > 0}
                  <button onclick={exportSplitsCsv} class="px-2.5 py-1 rounded bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer">
                    Копировать CSV
                  </button>
                {/if}
              </div>
            </div>

            {#if hud && (hud.gate_splits.length > 0 || hud.final_results.length > 0)}
              <div class="overflow-x-auto">
                <table class="w-full text-xs tabular-nums">
                  <thead class="text-zinc-500 border-b border-zinc-800">
                    <tr class="text-left">
                      <th class="py-1.5 pr-2">Гонщик</th>
                      <th class="pr-2">Круг</th>
                      <th class="pr-2">Точка</th>
                      <th class="pr-2">Время от старта</th>
                      <th class="pr-2">Время участка</th>
                      <th class="pr-2">Скорость ({spd.unit})</th>
                      <th>Передача</th>
                    </tr>
                  </thead>
                  <tbody>
                    {#each hud.gate_splits as s}
                      {@const splitSpd = formatSpeed(s.speed_kph, hud.game, hud.speed_unit)}
                      <tr class="border-b border-zinc-800/50 hover:bg-zinc-800/30">
                        <td class="py-1.5 pr-2 font-medium text-zinc-100">{s.driver_name}</td>
                        <td class="pr-2 text-zinc-400">{s.lap}</td>
                        <td class="pr-2">
                          <span class="px-1.5 py-0.5 rounded bg-zinc-800 text-amber-300 font-semibold text-[11px]">
                            {s.gate_name}
                          </span>
                        </td>
                        <td class="pr-2 font-mono text-zinc-200">{formatMs(s.race_time_ms)}</td>
                        <td class="pr-2 font-mono text-emerald-400">+{formatMs(s.split_ms)}</td>
                        <td class="pr-2 font-bold text-zinc-100">{splitSpd.value.toFixed(1)}</td>
                        <td class="font-mono text-amber-400">G{s.gear}</td>
                      </tr>
                    {/each}

                    {#each hud.final_results as fin}
                      <tr class="bg-emerald-500/10 border-t-2 border-emerald-500/40 font-bold">
                        <td class="py-2 pr-2 text-emerald-300" title={(fin.invalid_reasons ?? []).join(' | ')}>
                          ИТОГО · P{fin.position} {fin.name} {!fin.valid ? '⚠️' : ''}
                        </td>
                        <td class="pr-2 text-emerald-300">FIN</td>
                        <td class="pr-2 text-emerald-300">Финиш</td>
                        <td class="pr-2 font-mono text-emerald-300 text-sm">{formatMs(fin.total_ms)}</td>
                        <td class="pr-2 font-mono text-zinc-300" colspan="3">
                          {#if fin.drag_metrics}
                            {@const maxSpd = formatSpeed(fin.drag_metrics.max_speed_kph, hud.game, hud.speed_unit)}
                            {spd.isMph ? '0–60' : '0–100'}: {formatMs(spd.isMph ? fin.drag_metrics.zero_to_60_mph_ms : fin.drag_metrics.zero_to_100_kph_ms)}
                            · 402м: {formatMs(fin.drag_metrics.quarter_mile_ms)}
                            · Max: {maxSpd.value.toFixed(1)} {maxSpd.unit}
                          {:else if fin.best_lap_ms != null}
                            Лучший круг: {formatMs(fin.best_lap_ms)}
                          {:else}
                            Статус: {fin.status}
                          {/if}
                          {#if !fin.valid && fin.invalid_reasons && fin.invalid_reasons.length > 0}
                            <div class="text-[11px] font-normal text-amber-300 mt-0.5">
                              Причина невалида: {fin.invalid_reasons.join('; ')}
                            </div>
                          {/if}
                        </td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              </div>
            {:else}
              <p class="text-xs text-zinc-500">
                Проезжайте контрольные точки трассы — здесь появится таблица со временем, скоростью и передачей на каждой метке и итоговой строкой.
              </p>
            {/if}
          </section>
          {/if}
        </div>

      <!-- ==================== HISTORY & LEADERBOARD ==================== -->
      {:else if section === 'history'}
        <div class="max-w-4xl space-y-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h2 class="text-xl font-black">{tr(lang, 'История заездов и рекорды', 'Race History & Records')}</h2>
              <p class="text-xs text-zinc-400 mt-1">Сохранённые протоколы (Соло + Мультиплеер + VPS) с картой маршрута и ТОП-10 по трассам.</p>
            </div>
            <div class="flex gap-2 text-xs">
              <button
                onclick={() => (historyTab = 'all')}
                class="px-3.5 py-1.5 rounded-xl font-bold cursor-pointer {historyTab === 'all'
                  ? 'bg-amber-500 text-zinc-950'
                  : 'bg-zinc-900 border border-zinc-800 text-zinc-400'}"
              >
                📜 Все заезды ({raceHistory.length})
              </button>
              <button
                onclick={() => (historyTab = 'records')}
                class="px-3.5 py-1.5 rounded-xl font-bold cursor-pointer {historyTab === 'records'
                  ? 'bg-amber-500 text-zinc-950'
                  : 'bg-zinc-900 border border-zinc-800 text-zinc-400'}"
              >
                🥇 Рекорды трасс (ТОП-10)
              </button>
              <button
                onclick={() => (historyTab = 'compare')}
                class="px-3.5 py-1.5 rounded-xl font-bold cursor-pointer {historyTab === 'compare'
                  ? 'bg-amber-500 text-zinc-950'
                  : 'bg-zinc-900 border border-zinc-800 text-zinc-400'}"
              >
                📊 Сравнение ({compareSelection.length}/2)
              </button>
              <button onclick={refreshHistory} class="px-3 py-1.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 cursor-pointer">
                Обновить
              </button>
            </div>
          </div>

          {#if historyTab !== 'compare' && raceHistory.length > 0}
            <div class="flex flex-wrap items-center gap-2 text-xs">
              <select
                bind:value={historyTrackFilter}
                class="px-3 py-1.5 rounded-xl bg-zinc-900 border border-zinc-800 text-zinc-200"
              >
                <option value="">Все трассы ({historyTrackNames.length})</option>
                {#each historyTrackNames as tn}
                  <option value={tn}>{tn}</option>
                {/each}
              </select>
              <select
                bind:value={historyVehicleFilter}
                class="px-3 py-1.5 rounded-xl bg-zinc-900 border border-zinc-800 text-zinc-200"
              >
                <option value="">Все авто / ТС ({historyVehicleNames.length})</option>
                {#each historyVehicleNames as vn}
                  <option value={vn}>{vn}</option>
                {/each}
              </select>
              {#if historyTrackFilter || historyVehicleFilter}
                <button
                  onclick={() => {
                    historyTrackFilter = '';
                    historyVehicleFilter = '';
                  }}
                  class="px-2.5 py-1.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-300 cursor-pointer"
                >
                  Сбросить фильтры
                </button>
              {/if}
              <button
                onclick={clearInvalidHistory}
                class="ml-auto px-3 py-1.5 rounded-xl bg-red-500/15 hover:bg-red-500/25 border border-red-500/30 text-red-300 cursor-pointer"
                title="Удалить все невалидные заезды из локальной БД"
              >
                🧹 Удалить невалидные
              </button>
            </div>
          {/if}

          {#if historyTab === 'compare'}
            {#if compareSelection.length < 2}
              <div class="p-6 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-xs text-zinc-400 space-y-2">
                <p>Выберите <strong>2 заезда</strong> во вкладке «Все заезды» кнопкой <code class="text-amber-300">+ Сравнить</code> (сейчас выбрано: {compareSelection.length}/2).</p>
                <button
                  onclick={() => (historyTab = 'all')}
                  class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer"
                >
                  ← Перейти ко всем заездам
                </button>
              </div>
            {:else}
              <div class="space-y-3">
                <div class="flex justify-end">
                  <button
                    onclick={() => (compareSelection = [])}
                    class="px-3 py-1 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs text-zinc-300 cursor-pointer"
                  >
                    Сбросить выбор
                  </button>
                </div>
                <CompareRuns runA={compareSelection[0]} runB={compareSelection[1]} useMph={spd.isMph} />
              </div>
            {/if}
          {:else if historyTab === 'records'}
            {#if trackLeaderboards.length === 0}
              <div class="p-6 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-xs text-zinc-400">
                Валидных рекордов пока нет — завершите хотя бы один заезд!
              </div>
            {:else}
              <div class="space-y-4">
                {#each trackLeaderboards as lb}
                  <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-2.5 text-xs">
                    <div class="flex items-center justify-between">
                      <span class="font-black text-sm text-amber-400">🏆 {lb.trackName}</span>
                      <span class="text-[11px] text-zinc-500">ТОП-{lb.entries.length}</span>
                    </div>
                    <table class="w-full tabular-nums">
                      <thead class="text-zinc-500 border-b border-zinc-800 text-left">
                        <tr>
                          <th class="py-1">#</th>
                          <th>Гонщик</th>
                          <th>Авто / ТС</th>
                          <th>Время</th>
                          <th>Детали</th>
                          <th class="text-right">Дата</th>
                        </tr>
                      </thead>
                      <tbody>
                        {#each lb.entries as row, idx}
                          <tr class="border-b border-zinc-800/40">
                            <td class="py-1.5 font-bold">
                              {idx === 0 ? '🥇' : idx === 1 ? '🥈' : idx === 2 ? '🥉' : `#${idx + 1}`}
                            </td>
                            <td class="font-semibold text-zinc-100">{row.name}</td>
                            <td class="text-zinc-400">{row.vehicle}</td>
                            <td class="font-mono font-bold text-emerald-400">{formatMs(row.timeMs)}</td>
                            <td class="font-mono text-[11px] text-zinc-400">
                              {#if row.qmMs != null}
                                {spd.isMph ? '0–60' : '0–100'}: {formatMs(spd.isMph ? row.zero60Ms : row.zero100Ms)} · 402м: {formatMs(row.qmMs)}
                              {:else if row.bestLapMs != null}
                                Best Lap: {formatMs(row.bestLapMs)}
                              {:else}
                                —
                              {/if}
                            </td>
                            <td class="text-right text-zinc-500">{row.date}</td>
                          </tr>
                        {/each}
                      </tbody>
                    </table>
                  </div>
                {/each}
              </div>
            {/if}
          {:else if filteredRaceHistory.length === 0}
            <div class="p-6 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-xs text-zinc-400">
              {raceHistory.length === 0
                ? 'Завершённых заездов в истории пока нет. Завершите заезд в Соло, Free Dragy или комнате — протокол и карта маршрута появятся здесь!'
                : 'Нет заездов по выбранным фильтрам.'}
            </div>
          {:else}
            <div class="space-y-3">
              {#each filteredRaceHistory as rec}
                <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-2 text-xs">
                  <div class="flex items-center justify-between gap-2">
                    <span class="font-bold text-sm text-amber-400">{rec.track_name}</span>
                    <div class="flex items-center gap-2">
                      <span class="text-[11px] text-zinc-400">Комната {rec.room_code} · {rec.finished_at.slice(0, 16).replace('T', ' ')}</span>
                      <button
                        onclick={() => deleteHistoryItem(rec.id)}
                        class="px-2 py-0.5 rounded bg-red-500/10 hover:bg-red-500/30 text-red-400 hover:text-red-200 text-[11px] cursor-pointer"
                        title="Удалить заезд из локальной истории"
                      >
                        🗑
                      </button>
                    </div>
                  </div>
                  <div class="space-y-1.5 tabular-nums">
                    {#each rec.results as r, rIdx}
                      {@const mapKey = `${rec.id}-${rIdx}`}
                      <div class="rounded-lg bg-zinc-950 p-2 space-y-2">
                        <div class="flex flex-wrap items-center justify-between gap-2">
                          <span>
                            <strong class="text-amber-400">P{r.position}</strong> {r.name}
                            {#if r.vehicle_name}
                              <span class="text-zinc-500 text-[11px]">({r.vehicle_name})</span>
                            {/if}
                            {!r.valid ? '⚠️' : ''}
                          </span>
                          <span class="font-mono text-zinc-400 text-[11px]">
                            {#if r.drag_metrics}
                              {spd.isMph ? '0–60' : '0–100'}: {formatMs(spd.isMph ? r.drag_metrics.zero_to_60_mph_ms : r.drag_metrics.zero_to_100_kph_ms)}
                              · 402м: {formatMs(r.drag_metrics.quarter_mile_ms)}
                            {:else if r.best_lap_ms != null}
                              Best: {formatMs(r.best_lap_ms)}
                            {/if}
                          </span>
                          <div class="flex flex-wrap items-center gap-1.5">
                            {#if r.trail && r.trail.length >= 2}
                              <button
                                onclick={() => (expandedHistoryKey = expandedHistoryKey === mapKey ? null : mapKey)}
                                class="px-2 py-0.5 rounded bg-sky-500/15 border border-sky-500/30 text-sky-300 hover:bg-sky-500/25 text-[11px] cursor-pointer"
                              >
                                {expandedHistoryKey === mapKey ? 'Скрыть карту' : '🗺️ Карта'}
                              </button>
                            {/if}
                            <button
                              onclick={() =>
                                toggleCompareRun({
                                  id: mapKey,
                                  trackName: rec.track_name,
                                  finishedAt: rec.finished_at,
                                  entry: r,
                                })}
                              class="px-2 py-0.5 rounded text-[11px] cursor-pointer border {compareSelection.some((x) => x.id === mapKey)
                                ? 'bg-amber-500/25 border-amber-400 text-amber-300 font-bold'
                                : 'bg-zinc-900 border-zinc-700 text-zinc-400 hover:text-zinc-200'}"
                            >
                              {compareSelection.some((x) => x.id === mapKey) ? '✓ В сравнении' : '+ Сравнить'}
                            </button>
                            <button
                              onclick={() =>
                                exportDragyResultCardPng({
                                  trackName: rec.track_name,
                                  roomCode: rec.room_code,
                                  finishedAt: rec.finished_at,
                                  entry: r,
                                  useMph: spd.isMph,
                                })}
                              class="px-2 py-0.5 rounded bg-emerald-500/15 border border-emerald-500/30 text-emerald-300 hover:bg-emerald-500/25 text-[11px] cursor-pointer"
                            >
                              📸 PNG
                            </button>
                            <span class="font-mono font-bold text-emerald-400 pl-1">{formatMs(r.total_ms)}</span>
                          </div>
                        </div>
                        {#if expandedHistoryKey === mapKey && r.trail && r.trail.length >= 2}
                          <div class="pt-1 flex justify-center">
                            <TrailMap
                              trail={r.trail}
                              game={hud?.game ?? 'ATS'}
                              speedUnit={hud?.speed_unit ?? 'auto'}
                              width={420}
                              height={220}
                            />
                          </div>
                        {/if}
                      </div>
                    {/each}
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>

      <!-- ==================== HUD CUSTOMIZATION ==================== -->
      {:else if section === 'hud'}
        <div class="max-w-2xl space-y-5">
          <div>
            <h2 class="text-xl font-black">{tr(lang, 'Настройка виджетов HUD и OBS', 'HUD & OBS Overlay Settings')}</h2>
            <p class="text-xs text-zinc-400 mt-1">
              Каждый элемент оверлея перемещается независимо по всему экрану. Нажмите <strong>«Режим расстановки (F9)»</strong>, перетащите виджеты в удобные места и снова нажмите <strong>F9</strong> — позиции сохранятся автоматически.
            </p>
          </div>

          <div class="flex flex-wrap gap-2 text-xs">
            <button
              onclick={toggleOverlayEdit}
              class="px-4 py-2.5 rounded-xl font-bold cursor-pointer {hud?.overlay_edit_mode
                ? 'bg-amber-500 text-zinc-950'
                : 'bg-amber-500/20 border border-amber-500 text-amber-300'}"
            >
              {hud?.overlay_edit_mode ? '✓ Завершить расстановку (F9)' : '✥ Включить режим расстановки (F9)'}
            </button>
            <button
              onclick={toggleOverlay}
              class="px-4 py-2.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 font-semibold cursor-pointer"
            >
              {overlayVisible ? 'Скрыть весь HUD' : 'Показать весь HUD'}
            </button>
            <button
              onclick={resetHudPositions}
              class="px-4 py-2.5 rounded-xl bg-zinc-900 border border-zinc-800 hover:border-zinc-600 text-zinc-300 cursor-pointer"
            >
              Сбросить позиции по умолчанию
            </button>
          </div>

          <!-- Scale, Opacity & Auto-Hide Controls -->
          <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3 text-xs">
            <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
              <label class="space-y-1.5">
                <div class="flex justify-between">
                  <span class="text-zinc-300 font-semibold">Масштаб виджетов</span>
                  <span class="text-amber-400 font-mono">{Math.round(hudScale * 100)}%</span>
                </div>
                <input
                  type="range"
                  min="0.7"
                  max="1.4"
                  step="0.05"
                  bind:value={hudScale}
                  onchange={() => saveAppSettings()}
                  class="w-full accent-amber-500"
                />
              </label>
              <label class="space-y-1.5">
                <div class="flex justify-between">
                  <span class="text-zinc-300 font-semibold">Прозрачность виджетов</span>
                  <span class="text-amber-400 font-mono">{Math.round(hudOpacity * 100)}%</span>
                </div>
                <input
                  type="range"
                  min="0.4"
                  max="1.0"
                  step="0.05"
                  bind:value={hudOpacity}
                  onchange={() => saveAppSettings()}
                  class="w-full accent-amber-500"
                />
              </label>
            </div>
            <label class="flex items-center justify-between pt-2 border-t border-zinc-800 cursor-pointer">
              <div>
                <div class="font-semibold text-zinc-200">Авто-скрытие HUD вне игры</div>
                <div class="text-[11px] text-zinc-400">Прячет оверлей, когда окно ATS/ETS2 свёрнуто или не в фокусе</div>
              </div>
              <input
                type="checkbox"
                bind:checked={autoHideHud}
                onchange={() => saveAppSettings()}
                class="w-4 h-4 accent-amber-500"
              />
            </label>
          </div>

          {#if hud?.widget_layout}
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
              {#each [
                ['speedometer', tr(lang, 'Спидометр и Dragy-таймер', 'Speedometer & Dragy Timer'), tr(lang, 'Скорость (MPH/KMH), передача, RPM, 0–60 и 402м', 'Speed (MPH/KMH), gear, RPM, 0–60 and 1/4 mi')],
                ['minimap', tr(lang, 'Мини-карта трассы', 'Track Mini-Map'), tr(lang, 'Линии ворот, зона старта и стрелка грузовика', 'Gate lines, start zone and live vehicle arrows')],
                ['standings', tr(lang, 'Live Timing (Таблица позиций)', 'Live Timing (Standings)'), tr(lang, 'Позиции, круги и отрывы в мультиплеере', 'Positions, laps and gaps in multiplayer')],
                ['lights', tr(lang, 'Светофор старта', 'Start Lights'), tr(lang, '5 красных огней обратного отсчёта и фальстарт', '5 red countdown lights and false start alert')],
                ['speed_board', tr(lang, '⚡ Скорость участников (Стрим)', '⚡ Live Speed Leaderboard'), tr(lang, 'Текущая скорость всех гонщиков для наблюдателей и стримеров', 'Live speed bars for all racers (for spectators & streamers)')]
              ] as [key, title, desc]}
                {@const w = hud.widget_layout[key as keyof HudWidgetLayout] ?? { x: 24, y: 280, visible: false }}
                <div class="p-4 rounded-xl bg-zinc-900/70 border border-zinc-800 flex items-start justify-between gap-3">
                  <div>
                    <div class="font-bold text-sm">{title}</div>
                    <div class="text-[11px] text-zinc-400 mt-0.5">{desc}</div>
                    <div class="text-[10px] text-zinc-500 font-mono mt-1.5">
                      X: {Math.round(w.x)}px · Y: {Math.round(w.y)}px
                    </div>
                  </div>
                  <button
                    onclick={() => toggleWidgetVisibility(key as keyof HudWidgetLayout)}
                    class="px-2.5 py-1 rounded-lg text-[11px] font-bold cursor-pointer shrink-0 {w.visible
                      ? 'bg-emerald-500/20 text-emerald-300 border border-emerald-500/30'
                      : 'bg-zinc-800 text-zinc-400'}"
                  >
                    {w.visible ? tr(lang, 'Вкл', 'On') : tr(lang, 'Выкл', 'Off')}
                  </button>
                </div>
              {/each}
            </div>
          {/if}

          <!-- Visual Stream Overlay Editor (OBS Browser Source) -->
          {#if hud?.obs_layout}
            <ObsEditor
              obsLayout={hud.obs_layout}
              {lang}
              onCopyUrl={copyObsUrl}
              onStatus={(msg) => (statusMsg = msg)}
            />
          {/if}
        </div>

      <!-- ==================== SETTINGS (General / Plugin / Logs) ==================== -->
      {:else if section === 'settings'}
        <div class="max-w-3xl space-y-5">
          <div class="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 class="text-xl font-black">{tr(lang, 'Настройки DRAGGY', 'DRAGGY Settings')}</h2>
            </div>
            <div class="flex gap-1.5 text-xs">
              {#each [
                ['general', tr(lang, '⚙️ Основные', '⚙️ General')],
                ['plugin', step1Ready ? tr(lang, '🔌 Плагин SCS ✓', '🔌 SCS Plugin ✓') : tr(lang, '🔌 Плагин SCS ⚠️', '🔌 SCS Plugin ⚠️')],
                ['logs', `${tr(lang, '📄 Логи', '📄 Logs')} (${logs.length})`],
              ] as [tabId, tabLabel]}
                <button
                  onclick={() => {
                    settingsTab = tabId as SettingsSubTab;
                    if (tabId === 'logs') refreshLogs();
                    if (tabId === 'plugin') refreshPlugins();
                  }}
                  class="px-3.5 py-1.5 rounded-xl font-bold cursor-pointer {settingsTab === tabId
                    ? 'bg-amber-500 text-zinc-950'
                    : 'bg-zinc-900 border border-zinc-800 text-zinc-400 hover:text-zinc-200'}"
                >
                  {tabLabel}
                </button>
              {/each}
            </div>
          </div>

          {#if settingsTab === 'plugin'}
            <div class="space-y-4">
              <div class="p-4 rounded-2xl border flex items-center justify-between {hud?.connected_telemetry
                ? 'bg-emerald-500/10 border-emerald-500/30'
                : 'bg-zinc-900/70 border-zinc-800'}">
                <div class="flex items-center gap-3">
                  <div class="w-3 h-3 rounded-full {hud?.connected_telemetry ? 'bg-emerald-400 animate-pulse' : 'bg-amber-400'}"></div>
                  <div>
                    <div class="text-sm font-bold">
                      {hud?.connected_telemetry ? `Подключено к ${hud.game}!` : 'Ожидание запуска игры...'}
                    </div>
                    <div class="text-xs text-zinc-400">
                      {hud?.connected_telemetry
                        ? `Телеметрия поступает · ${Math.round(spd.value)} ${spd.unit}`
                        : 'Установите DLL ниже и запустите ATS/ETS2 в режиме «Без рамки» (Borderless Windowed)'}
                    </div>
                  </div>
                </div>
                <button onclick={refreshPlugins} class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs cursor-pointer">
                  Проверить снова
                </button>
              </div>

              <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
                {#each installs as item}
                  <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3">
                    <div class="flex items-center justify-between">
                      <span class="font-bold text-sm">
                        {item.game === 'ATS' ? 'American Truck Simulator' : 'Euro Truck Simulator 2'}
                      </span>
                      <span class="px-2 py-0.5 rounded-full text-[11px] font-bold {item.dll_installed
                        ? 'bg-emerald-500/20 text-emerald-300'
                        : 'bg-amber-500/20 text-amber-300'}">
                        {item.dll_installed ? 'Установлен' : 'Не установлен'}
                      </span>
                    </div>
                    <div class="text-[11px] text-zinc-400 break-all">
                      {item.game_dir ?? 'Папка не найдена — укажите вручную'}
                    </div>
                    <div class="flex gap-1.5">
                      <input
                        bind:value={manualPaths[item.game]}
                        placeholder="E:\Steam\steamapps\common\..."
                        class="flex-1 px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800 text-[11px] font-mono focus:border-amber-500 outline-none"
                      />
                      <button
                        onclick={() => saveGamePath(item.game)}
                        class="px-2.5 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-[11px] font-semibold cursor-pointer"
                      >
                        Ок
                      </button>
                    </div>
                    <button
                      onclick={() => installPlugin(item.game)}
                      class="w-full py-2 rounded-xl text-xs font-bold transition cursor-pointer {item.dll_installed
                        ? 'bg-zinc-800 hover:bg-zinc-700 text-zinc-200'
                        : 'bg-amber-500 hover:bg-amber-400 text-zinc-950'}"
                    >
                      {item.dll_installed ? 'Переустановить draggy-scs-telemetry.dll' : 'Установить плагин в один клик'}
                    </button>
                  </div>
                {/each}
              </div>

              <div class="pt-1 text-xs">
                <button
                  onclick={() => (showMockTools = !showMockTools)}
                  class="text-zinc-500 hover:text-zinc-300 underline cursor-pointer"
                >
                  {showMockTools ? 'Скрыть тест без игры (Mock-симулятор)' : 'Хочу протестировать без игры (Mock-симулятор)'}
                </button>
                {#if showMockTools}
                  <div class="mt-2 p-3 rounded-xl bg-zinc-900/70 border border-zinc-800 flex flex-wrap gap-2">
                    <button onclick={() => setMock('off')} class="px-3 py-1.5 rounded-lg cursor-pointer {mockMode === 'off' ? 'bg-emerald-500 text-zinc-950 font-bold' : 'bg-zinc-800'}">Реальная игра</button>
                    <button onclick={() => setMock('drag')} class="px-3 py-1.5 rounded-lg cursor-pointer {mockMode === 'drag' ? 'bg-amber-500 text-zinc-950 font-bold' : 'bg-zinc-800'}">Mock Drag</button>
                    <button onclick={() => setMock('circuit')} class="px-3 py-1.5 rounded-lg cursor-pointer {mockMode === 'circuit' ? 'bg-amber-500 text-zinc-950 font-bold' : 'bg-zinc-800'}">Mock Circuit</button>
                  </div>
                {/if}
              </div>
            </div>

          {:else if settingsTab === 'logs'}
            <div class="space-y-3">
              <div class="flex items-center justify-between text-xs">
                <span class="text-zinc-400">Файл журнала: <code class="text-amber-300">{dataDirPath}\draggy.log</code></span>
                <div class="flex gap-2">
                  <button onclick={refreshLogs} class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 cursor-pointer">Обновить</button>
                  <button onclick={copyLogs} class="px-3 py-1.5 rounded-lg bg-amber-500 text-zinc-950 font-bold cursor-pointer">Копировать</button>
                  <button onclick={clearLogs} class="px-3 py-1.5 rounded-lg bg-red-500/20 text-red-300 border border-red-500/30 cursor-pointer">Очистить</button>
                </div>
              </div>
              <div class="h-[440px] overflow-y-auto rounded-xl bg-zinc-900/70 border border-zinc-800 p-3 font-mono text-[11px] space-y-0.5">
                {#if logs.length === 0}
                  <div class="text-zinc-500">Логи пока пусты.</div>
                {:else}
                  {#each logs as line}
                    <div class={line.includes('[ERROR]') ? 'text-red-400' : line.includes('[WARN]') ? 'text-amber-300' : 'text-zinc-300'}>
                      {line}
                    </div>
                  {/each}
                {/if}
              </div>
            </div>

          {:else}
          <div class="space-y-5">
            <!-- Language Selector -->
            <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3">
              <div>
                <h3 class="text-sm font-bold">🌐 {tr(lang, 'Язык интерфейса', 'Interface Language')}</h3>
                <p class="text-xs text-zinc-400 mt-0.5">
                  {tr(lang, 'По умолчанию используется язык вашей операционной системы.', 'Defaults to your operating system language.')}
                </p>
              </div>
              <div class="grid grid-cols-3 gap-2 text-xs">
                {#each [
                  ['auto', tr(lang, 'Авто (система)', 'Auto (System)'), lang === 'ru' ? 'Определён: Русский' : 'Detected: English'],
                  ['ru', 'Русский', 'Russian'],
                  ['en', 'English', 'Английский']
                ] as [val, title, sub]}
                  <button
                    onclick={() => saveAppSettings(undefined, val as LanguagePref)}
                    class="p-3 rounded-xl border text-left transition cursor-pointer {language === val
                      ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                      : 'bg-zinc-950 border-zinc-800 text-zinc-300 hover:border-zinc-600'}"
                  >
                    <div class="font-bold">{title}</div>
                    <div class="text-[10px] text-zinc-400 mt-0.5">{sub}</div>
                  </button>
                {/each}
              </div>
            </div>

            <div class="p-3 rounded-xl bg-zinc-900/70 border border-zinc-800 flex flex-wrap items-center justify-between gap-2 text-xs">
              <div>
                <div class="text-zinc-400">{tr(lang, 'Папка данных (логи, настройки, история БД и трассы):', 'Data directory (logs, settings, history DB & tracks):')}</div>
                <div class="font-mono text-amber-300 mt-0.5">{dataDirPath}</div>
              </div>
              <button
                onclick={() => invoke('open_data_dir')}
                class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-100 font-semibold cursor-pointer"
              >
                📂 {tr(lang, 'Открыть папку', 'Open folder')}
              </button>
            </div>

          <!-- Speed Unit Switcher -->
          <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3">
            <div>
              <h3 class="text-sm font-bold">{tr(lang, 'Единицы измерения спидометра и отсечек', 'Speed & Split Units')}</h3>
              <p class="text-xs text-zinc-400 mt-0.5">
                {tr(lang, 'Влияет на спидометр в HUD, максимальную скорость, таблицу отсечек и замер 0–60 MPH / 0–100 KM/H.', 'Applies to HUD speedometer, max speed, splits table, and 0–60 MPH / 0–100 KM/H timers.')}
              </p>
            </div>
            <div class="grid grid-cols-3 gap-2 text-xs">
              {#each [
                ['auto', tr(lang, 'Авто', 'Auto'), 'ATS → MPH, ETS2 → KM/H'],
                ['kph', tr(lang, 'KM/H (км/ч)', 'KM/H'), tr(lang, 'Всегда километры в час', 'Always km/h')],
                ['mph', tr(lang, 'MPH (ми/ч)', 'MPH'), tr(lang, 'Всегда мили в час', 'Always mph')]
              ] as [val, title, sub]}
                <button
                  onclick={() => saveAppSettings(val as 'auto' | 'kph' | 'mph')}
                  class="p-3 rounded-xl border text-left transition cursor-pointer {speedUnit === val
                    ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                    : 'bg-zinc-950 border-zinc-800 text-zinc-300 hover:border-zinc-600'}"
                >
                  <div class="font-bold">{title}</div>
                  <div class="text-[10px] text-zinc-400 mt-0.5">{sub}</div>
                </button>
              {/each}
            </div>
          </div>

          <!-- Saved VPS Server & Profile -->
          <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3 text-xs">
            <h3 class="text-sm font-bold">{tr(lang, 'Сохранённый сервер VPS и профиль', 'Saved VPS Server & Profile')}</h3>
            <label class="block space-y-1">
              <span class="text-zinc-400">Адрес сервера по умолчанию (WebSocket URL)</span>
              <input
                bind:value={serverUrl}
                placeholder="ws://123.45.67.89:7878/ws"
                class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 font-mono focus:border-amber-500 outline-none"
              />
            </label>
            <div class="grid grid-cols-1 md:grid-cols-3 gap-3">
              <label class="space-y-1">
                <span class="text-zinc-400">{tr(lang, 'Имя гонщика', 'Driver Name')}</span>
                <div class="flex gap-1">
                  <input bind:value={driverName} class="flex-1 min-w-0 px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800" />
                  <button
                    onclick={fetchSteamNickname}
                    title={tr(lang, 'Подтянуть ник из Steam', 'Fetch from Steam')}
                    class="px-2.5 py-2 rounded-lg bg-zinc-800 hover:bg-sky-500 hover:text-zinc-950 text-sky-300 font-bold cursor-pointer shrink-0"
                  >
                    🎮
                  </button>
                </div>
              </label>
              <label class="space-y-1">
                <span class="text-zinc-400">Авто / ТС</span>
                <input bind:value={truckLabel} class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800" />
              </label>
              <label class="space-y-1">
                <span class="text-zinc-400">Код комнаты</span>
                <input bind:value={roomCode} class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 uppercase font-mono" />
              </label>
            </div>
            <div class="pt-1">
              <button
                onclick={() => saveAppSettings()}
                class="px-5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold cursor-pointer"
              >
                Сохранить настройки
              </button>
            </div>
          </div>

          <!-- Audio, Hotkeys & Discord Webhook -->
          <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3.5 text-xs">
            <h3 class="text-sm font-bold">{tr(lang, 'Звуки, горячие клавиши и Discord', 'Audio, Hotkeys & Discord')}</h3>

            <label class="flex items-center justify-between cursor-pointer">
              <div>
                <div class="font-semibold text-zinc-200">Звуки светофора и отсечек</div>
                <div class="text-[11px] text-zinc-400">Бипы обратного отсчёта, прохождение ворот, PB и финиш</div>
              </div>
              <input
                type="checkbox"
                bind:checked={soundEnabled}
                onchange={() => saveAppSettings()}
                class="w-4 h-4 accent-amber-500"
              />
            </label>

            {#if soundEnabled}
              <div class="flex items-center gap-3 pt-1">
                <span class="text-zinc-400 shrink-0">Громкость:</span>
                <input
                  type="range"
                  min="0"
                  max="1"
                  step="0.05"
                  bind:value={soundVolume}
                  oninput={() => setSoundVolume(soundVolume)}
                  onchange={() => saveAppSettings()}
                  class="flex-1 accent-amber-500"
                />
                <span class="w-10 text-right font-mono text-amber-300">{Math.round(soundVolume * 100)}%</span>
                <button
                  onclick={() => {
                    setSoundVolume(soundVolume);
                    playPersonalBest();
                  }}
                  class="px-2.5 py-1 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer"
                >
                  🔊 Тест
                </button>
              </div>
            {/if}

            <!-- Countdown Lights Style (F1 vs Drag Tree) -->
            <div class="pt-2 border-t border-zinc-800 space-y-2">
              <div class="font-semibold text-zinc-200">Стиль стартового светофора на HUD</div>
              <div class="grid grid-cols-2 gap-2">
                {#each [
                  ['f1', '🔴 F1 Lights', '5 красных огней → зелёный'],
                  ['drag_tree', '🎄 Drag Christmas Tree', 'Stage + 3 жёлтых → зелёный + RT'],
                ] as [val, title, sub]}
                  <button
                    onclick={() => {
                      lightsStyle = val as 'f1' | 'drag_tree';
                      saveAppSettings();
                    }}
                    class="p-2.5 rounded-xl border text-left cursor-pointer transition {lightsStyle === val
                      ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                      : 'bg-zinc-950 border-zinc-800 text-zinc-300 hover:border-zinc-600'}"
                  >
                    <div class="font-bold">{title}</div>
                    <div class="text-[10px] text-zinc-400 mt-0.5">{sub}</div>
                  </button>
                {/each}
              </div>
            </div>

            <div class="pt-2 border-t border-zinc-800 space-y-2">
              <div class="text-[11px] text-zinc-400">
                Горячие клавиши (нажмите на кнопку и выберите <strong>любую клавишу</strong> или комбинацию <code class="text-zinc-300">Ctrl/Alt/Shift + клавиша</code>; <code class="text-zinc-300">Esc</code> — отмена):
              </div>
              <div class="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-2.5">
                {#each [
                  ['toggleHud', 'Вкл / Выкл HUD', hotkeyToggleHud],
                  ['hud', 'Расстановка HUD', hotkeyHud],
                  ['lights', 'Светофор 5с', hotkeyLights],
                  ['reset', 'Сброс заезда', hotkeyReset],
                  ['gate', 'Постановка ворот', hotkeyGate],
                ] as [slot, label, currentVal]}
                  <div class="p-2.5 rounded-xl bg-zinc-950 border border-zinc-800 space-y-1.5">
                    <div class="text-[11px] text-zinc-400">{label}</div>
                    <div class="flex items-center gap-1.5">
                      <button
                        onclick={() => (capturingHotkey = capturingHotkey === slot ? null : (slot as HotkeySlot))}
                        class="flex-1 px-2.5 py-1.5 rounded-lg font-mono font-bold text-xs text-center border cursor-pointer transition {capturingHotkey === slot
                          ? 'bg-amber-500/20 border-amber-400 text-amber-300 animate-pulse'
                          : 'bg-zinc-900 border-zinc-700 text-zinc-100 hover:border-amber-500/60'}"
                      >
                        {capturingHotkey === slot ? 'Нажмите клавишу...' : (currentVal || 'Не назначена')}
                      </button>
                      {#if currentVal}
                        <button
                          onclick={() => clearHotkey(slot as HotkeySlot)}
                          title="Очистить клавишу"
                          class="px-2 py-1.5 rounded-lg bg-zinc-900 border border-zinc-800 text-zinc-500 hover:text-red-400 hover:border-red-500/40 cursor-pointer"
                        >
                          ×
                        </button>
                      {/if}
                    </div>
                  </div>
                {/each}
              </div>
            </div>

            <!-- OBS Browser Source -->
            <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 flex flex-wrap items-center justify-between gap-2">
              <div>
                <div class="font-bold text-zinc-200">🎥 Оверлей для стримов (OBS Browser Source)</div>
                <div class="text-[11px] text-zinc-400 font-mono">http://127.0.0.1:7789/obs</div>
              </div>
              <button
                onclick={copyObsUrl}
                class="px-3 py-1.5 rounded-lg bg-sky-500/20 border border-sky-500/40 text-sky-300 hover:bg-sky-500/30 font-semibold cursor-pointer"
              >
                Копировать URL для OBS
              </button>
            </div>

            <label class="block space-y-1 pt-1 border-t border-zinc-800">
              <span class="text-zinc-400">Discord Webhook URL (для автопубликации итогов с локального сервера)</span>
              <input
                bind:value={discordWebhook}
                placeholder="https://discord.com/api/webhooks/..."
                class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 font-mono focus:border-amber-500 outline-none"
              />
            </label>

            <div>
              <button
                onclick={() => saveAppSettings()}
                class="px-4 py-2 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-100 font-bold cursor-pointer"
              >
                Применить и сохранить
              </button>
            </div>
          </div>

          <!-- GitHub Auto-Updates -->
          <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3 text-xs">
            <div class="flex items-center justify-between">
              <div>
                <h3 class="text-sm font-bold">{tr(lang, 'Автообновления (GitHub Releases)', 'Auto-Updates (GitHub Releases)')}</h3>
                <p class="text-[11px] text-zinc-400 mt-0.5">
                  Текущая версия: <code class="text-amber-300">v{updateInfo?.current_version ?? '0.1.0'}</code>
                </p>
              </div>
              <button
                onclick={() => checkUpdates(false)}
                disabled={checkingUpdates}
                class="px-4 py-2 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-100 font-bold cursor-pointer disabled:opacity-50"
              >
                {checkingUpdates ? 'Проверка...' : 'Проверить обновления'}
              </button>
            </div>

            <label class="block space-y-1">
              <span class="text-zinc-400">Репозиторий GitHub (owner/repo или полная ссылка)</span>
              <div class="flex gap-2">
                <input
                  bind:value={githubRepo}
                  placeholder="username/DRAGGY"
                  class="flex-1 px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 font-mono focus:border-amber-500 outline-none"
                />
                <button
                  onclick={() => saveAppSettings()}
                  class="px-3.5 py-2 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200 font-semibold cursor-pointer"
                >
                  Сохранить
                </button>
              </div>
            </label>

            {#if updateInfo}
              <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2">
                <div class="flex items-center justify-between">
                  <span class={updateInfo.has_update ? 'text-emerald-400 font-bold' : 'text-zinc-300'}>
                    {updateInfo.has_update
                      ? `Доступна новая версия v${updateInfo.latest_version}`
                      : `У вас установлена последняя версия (v${updateInfo.current_version})`}
                  </span>
                  {#if updateInfo.has_update && updateInfo.download_url}
                    <button
                      onclick={applyUpdate}
                      disabled={installingUpdate}
                      class="px-3.5 py-1.5 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer disabled:opacity-50"
                    >
                      {installingUpdate ? 'Установка...' : 'Скачать и установить'}
                    </button>
                  {/if}
                </div>
                {#if updateInfo.release_notes}
                  <div class="text-[11px] text-zinc-400 whitespace-pre-wrap border-t border-zinc-800 pt-2">
                    {updateInfo.release_notes}
                  </div>
                {/if}
              </div>
            {/if}
          </div>
          </div>
          {/if}
        </div>

      <!-- ==================== LOGS ==================== -->
      {:else if section === 'logs'}
        <div class="space-y-3">
          <div class="flex items-center justify-between">
            <div>
              <h2 class="text-lg font-black">{tr(lang, 'Журнал событий (draggy.log)', 'Event Log (draggy.log)')}</h2>
              <p class="text-xs text-zinc-400">Все события и ошибки сохраняются в <code class="text-amber-300">draggy.log</code></p>
            </div>
            <div class="flex gap-2 text-xs">
              <button onclick={refreshLogs} class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 cursor-pointer">
                Обновить
              </button>
              <button onclick={copyLogs} class="px-3 py-1.5 rounded-lg bg-amber-500 text-zinc-950 font-bold cursor-pointer">
                Копировать
              </button>
              <button onclick={clearLogs} class="px-3 py-1.5 rounded-lg bg-red-500/20 text-red-300 border border-red-500/30 cursor-pointer">
                Очистить
              </button>
            </div>
          </div>
          <div class="h-[460px] overflow-y-auto rounded-xl bg-zinc-900/70 border border-zinc-800 p-3 font-mono text-[11px] space-y-0.5">
            {#if logs.length === 0}
              <div class="text-zinc-500">Логи пока пусты.</div>
            {:else}
              {#each logs as line}
                <div class={line.includes('[ERROR]') ? 'text-red-400' : line.includes('[WARN]') ? 'text-amber-300' : 'text-zinc-300'}>
                  {line}
                </div>
              {/each}
            {/if}
          </div>
        </div>
      {/if}
    </main>

    <!-- Footer Status Bar -->
    <footer class="px-6 py-2 border-t border-zinc-800/80 bg-zinc-900/40 text-[11px] text-zinc-400 flex justify-between">
      <span>{statusMsg}</span>
      <span>Источник: {hud?.source_name ?? '—'}</span>
    </footer>
  </div>
</div>
