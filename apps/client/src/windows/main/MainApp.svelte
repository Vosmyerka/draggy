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
  import JudgeAdminPanel from '../../lib/JudgeAdminPanel.svelte';
  import TrackPreviewSvg from '../../lib/TrackPreviewSvg.svelte';
  import HudPreview from '../../lib/HudPreview.svelte';
  import { exportDragyResultCardPng } from '../../lib/exportCard';
  import {
    playAlertRed,
    playFalseStart,
    playFinish,
    playGateSplit,
    playLightGreen,
    playLightRed,
    playNotify,
    playPersonalBest,
    setSoundVolume,
  } from '../../lib/sound';

  type Section = 'setup' | 'mode' | 'track' | 'race' | 'judge' | 'history' | 'hud' | 'settings' | 'logs';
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
  let inspectedRun = $state<CompareRunItem | null>(null);
  let importFeedback = $state<{ ok: boolean; text: string } | null>(null);
  let freeDragyDistanceM = $state<number>(402.336);

  // UX/UI enhancements state
  let sidebarCollapsed = $state(false);
  let trackSearch = $state('');
  let trackFilter = $state<'all' | 'drag' | 'circuit' | 'ATS' | 'ETS2'>('all');
  let confirmDeleteTrackId = $state<string | null>(null);
  let confirmClearInvalid = $state(false);
  let historySearch = $state('');
  let historySort = $state<'date' | 'time' | 'speed'>('date');
  interface RecentRoomEntry {
    serverUrl: string;
    roomCode: string;
    label: string;
  }
  let recentRooms = $state<RecentRoomEntry[]>(
    (() => {
      try {
        return JSON.parse(localStorage.getItem('draggy_recent_rooms') ?? '[]');
      } catch {
        return [];
      }
    })(),
  );
  interface ToastItem {
    id: number;
    kind: 'ok' | 'err';
    text: string;
  }
  let toasts = $state<ToastItem[]>([]);
  let toastSeq = 0;
  let lastToastedStatus = '';
  let lastToastedError: string | null = null;

  function pushToast(kind: 'ok' | 'err', text: string) {
    const id = ++toastSeq;
    toasts = [...toasts.slice(-3), { id, kind, text }];
    setTimeout(() => {
      toasts = toasts.filter((t) => t.id !== id);
    }, kind === 'err' ? 6000 : 3500);
  }

  function recordRecentRoom(url: string, code: string) {
    if (!url.trim() || !code.trim()) return;
    const entry: RecentRoomEntry = {
      serverUrl: url.trim(),
      roomCode: code.trim().toUpperCase(),
      label: `${code.trim().toUpperCase()} · ${url.replace(/^wss?:\/\//, '').replace(/\/ws$/, '')}`,
    };
    recentRooms = [
      entry,
      ...recentRooms.filter((r) => !(r.serverUrl === entry.serverUrl && r.roomCode === entry.roomCode)),
    ].slice(0, 5);
    try {
      localStorage.setItem('draggy_recent_rooms', JSON.stringify(recentRooms));
    } catch {
      // ignore
    }
  }

  $effect(() => {
    if (statusMsg && statusMsg !== lastToastedStatus) {
      lastToastedStatus = statusMsg;
      pushToast('ok', statusMsg);
    }
  });

  $effect(() => {
    if (errorMsg && errorMsg !== lastToastedError) {
      lastToastedError = errorMsg;
      pushToast('err', errorMsg);
    } else if (!errorMsg) {
      lastToastedError = null;
    }
  });

  let hud = $state<HudSnapshot | null>(null);
  let spd = $derived(formatSpeed(hud?.speed_kph, hud?.game, hud?.speed_unit));
  let statusMsg = $state<string>('');
  let errorMsg = $state<string | null>(null);
  let logs = $state<string[]>([]);
  let savedTracks = $state<TrackConfig[]>([]);
  let userTracks = $derived(savedTracks.filter((t) => !t.id.startsWith('ats-demo-')));
  let filteredUserTracks = $derived(
    userTracks.filter((t) => {
      if (trackFilter === 'drag' && t.mode !== 'drag') return false;
      if (trackFilter === 'circuit' && t.mode !== 'circuit') return false;
      if (trackFilter === 'ATS' && t.game !== 'ATS') return false;
      if (trackFilter === 'ETS2' && t.game !== 'ETS2') return false;
      if (trackSearch.trim()) {
        const q = trackSearch.trim().toLowerCase();
        return t.name.toLowerCase().includes(q) || t.id.toLowerCase().includes(q);
      }
      return true;
    }),
  );

  let lastRecorderGateDistM = $derived.by(() => {
    if (!hud?.recorder_active || !hud.connected_telemetry || hud.map_gates.length === 0) return null;
    const g = hud.map_gates[hud.map_gates.length - 1];
    const gx = (g.a.x + g.b.x) * 0.5;
    const gz = (g.a.z + g.b.z) * 0.5;
    return Math.round(Math.hypot(hud.pos_x - gx, hud.pos_z - gz));
  });

  let myDriverInfo = $derived(
    hud?.my_driver_id
      ? (hud.drivers ?? []).find((d) => d.driver_id === hud?.my_driver_id) ?? null
      : null,
  );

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
  let hudSoftwareRender = $state(true);
  let hudBlur = $state(false);
  let hudCompact = $state(false);
  let minimapRotate = $state(false);
  let hudShiftLights = $state(true);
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
  let nonEmptyRaceHistory = $derived(
    raceHistory.filter((rec) =>
      rec.results.some((e) => e.total_ms != null || e.best_lap_ms != null || e.drag_metrics != null),
    ),
  );
  let filteredRaceHistory = $derived.by(() => {
    const q = historySearch.trim().toLowerCase();
    const list = nonEmptyRaceHistory.filter((rec) => {
      if (historyTrackFilter && (rec.track_name || rec.track_id) !== historyTrackFilter) {
        return false;
      }
      if (
        historyVehicleFilter &&
        !rec.results.some((e) => (e.vehicle_name ?? '') === historyVehicleFilter)
      ) {
        return false;
      }
      if (q) {
        const matchTrack = (rec.track_name || '').toLowerCase().includes(q);
        const matchDriver = rec.results.some(
          (e) =>
            e.name.toLowerCase().includes(q) ||
            (e.vehicle_name ?? '').toLowerCase().includes(q),
        );
        if (!matchTrack && !matchDriver) return false;
      }
      return true;
    });

    if (historySort === 'time') {
      return [...list].sort((a, b) => {
        const ta = Math.min(...a.results.map((r) => r.total_ms ?? r.best_lap_ms ?? Infinity));
        const tb = Math.min(...b.results.map((r) => r.total_ms ?? r.best_lap_ms ?? Infinity));
        return ta - tb;
      });
    }
    if (historySort === 'speed') {
      const peakOf = (rec: RaceHistoryRecord) =>
        Math.max(
          0,
          ...rec.results.map((r) =>
            r.drag_metrics?.max_speed_kph ??
            Math.max(0, ...(r.trail ?? []).map((p) => p.speed_kph)),
          ),
        );
      return [...list].sort((a, b) => peakOf(b) - peakOf(a));
    }
    return list;
  });

  function compareRunWithPb(item: CompareRunItem) {
    let best: CompareRunItem | null = null;
    let bestMs = Infinity;
    for (const rec of nonEmptyRaceHistory) {
      if (rec.track_name !== item.trackName) continue;
      rec.results.forEach((r, idx) => {
        const id = `${rec.id}-${idx}`;
        const ms = r.total_ms ?? r.best_lap_ms ?? null;
        if (id !== item.id && r.valid && ms != null && ms < bestMs) {
          bestMs = ms;
          best = { id, trackName: rec.track_name, finishedAt: rec.finished_at, entry: r };
        }
      });
    }
    if (!best) {
      statusMsg = tr(lang, 'На этой трассе нет другого валидного заезда для сравнения с PB', 'No other valid run on this track to compare with PB');
      return;
    }
    inspectedRun = null;
    compareSelection = [item, best];
    historyTab = 'compare';
  }

  // Estimate segment times across N equal distance slices from a trail (fallback for runs without saved gate sectors)
  function computeTrailSegmentTimes(
    trail: import('../../lib/types').TrailPoint[],
    refTimeMs: number,
    segments = 10,
  ): number[] | null {
    if (trail.length < 4 || refTimeMs <= 0) return null;
    const cumD: number[] = [0];
    const cumW: number[] = [0];
    let d = 0;
    let w = 0;
    for (let i = 1; i < trail.length; i++) {
      const seg = Math.hypot(trail[i].x - trail[i - 1].x, trail[i].z - trail[i - 1].z);
      const avgMps = Math.max(2.0, ((trail[i].speed_kph + trail[i - 1].speed_kph) * 0.5) / 3.6);
      d += seg;
      w += seg / avgMps;
      cumD.push(d);
      cumW.push(w);
    }
    if (d < 20 || w <= 0) return null;
    const sampleTimeAtDist = (targetD: number): number => {
      let lo = 0;
      let hi = cumD.length - 1;
      while (lo + 1 < hi) {
        const mid = (lo + hi) >> 1;
        if (cumD[mid] <= targetD) lo = mid;
        else hi = mid;
      }
      const span = Math.max(1e-6, cumD[hi] - cumD[lo]);
      const frac = Math.max(0, Math.min(1, (targetD - cumD[lo]) / span));
      const interpW = cumW[lo] + (cumW[hi] - cumW[lo]) * frac;
      return (interpW / w) * refTimeMs;
    };
    const out: number[] = [];
    let prevT = 0;
    for (let s = 1; s <= segments; s++) {
      const t = sampleTimeAtDist((d * s) / segments);
      out.push(Math.max(1, t - prevT));
      prevT = t;
    }
    return out;
  }

  // Per-track TOP-10 Leaderboard + Per-Vehicle Theoretical Best computed across ALL valid runs (self + others)
  let trackLeaderboards = $derived.by(() => {
    type VehicleIdealAcc = {
      vehicle: string;
      bestSectors: Array<{ ms: number; driver: string } | null>;
      bestTrailSegs: Array<{ ms: number; driver: string } | null>;
      trailRunsCount: number;
      runsCount: number;
    };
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
        byVehicle: Map<string, VehicleIdealAcc>;
        vehicleIdeals: {
          vehicle: string;
          ms: number;
          tooltip: string;
          runsCount: number;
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
          bucket = {
            trackName: key,
            entries: [],
            byVehicle: new Map(),
            vehicleIdeals: [],
          };
          byTrack.set(key, bucket);
        }
        const vehName = (r.vehicle_name ?? '').trim() || '—';
        bucket.entries.push({
          name: r.name,
          vehicle: vehName,
          timeMs: r.total_ms,
          bestLapMs: r.best_lap_ms,
          zero60Ms: r.drag_metrics?.zero_to_60_mph_ms,
          zero100Ms: r.drag_metrics?.zero_to_100_kph_ms,
          qmMs: r.drag_metrics?.quarter_mile_ms,
          date: rec.finished_at.slice(0, 10),
        });

        let vAcc = bucket.byVehicle.get(vehName);
        if (!vAcc) {
          vAcc = {
            vehicle: vehName,
            bestSectors: [],
            bestTrailSegs: [],
            trailRunsCount: 0,
            runsCount: 0,
          };
          bucket.byVehicle.set(vehName, vAcc);
        }
        vAcc.runsCount += 1;

        // 1. Exact gate-to-gate sectors (all new circuit runs)
        const secs = r.best_sectors_ms ?? [];
        if (secs.length > 0) {
          while (vAcc.bestSectors.length < secs.length) vAcc.bestSectors.push(null);
          for (let i = 0; i < secs.length; i++) {
            const ms = secs[i];
            if (ms != null && ms > 0) {
              const cur = vAcc.bestSectors[i];
              if (!cur || ms < cur.ms) {
                vAcc.bestSectors[i] = { ms, driver: r.name };
              }
            }
          }
        }

        // 2. Trail distance-segment fallback (works for all existing runs & drag runs with trails!)
        if (r.trail && r.trail.length >= 4) {
          const refMs = r.best_lap_ms ?? r.total_ms;
          const segs = computeTrailSegmentTimes(r.trail, refMs, 10);
          if (segs) {
            vAcc.trailRunsCount += 1;
            if (vAcc.bestTrailSegs.length === 0) {
              vAcc.bestTrailSegs = segs.map((ms) => ({ ms, driver: r.name }));
            } else {
              for (let i = 0; i < segs.length; i++) {
                const cur = vAcc.bestTrailSegs[i];
                if (!cur || segs[i] < cur.ms) {
                  vAcc.bestTrailSegs[i] = { ms: segs[i], driver: r.name };
                }
              }
            }
          }
        }
      }
    }

    const list = Array.from(byTrack.values());
    for (const b of list) {
      b.entries.sort((a, b2) => a.timeMs - b2.timeMs);
      b.entries = b.entries.slice(0, 10);

      for (const vAcc of b.byVehicle.values()) {
        if (vAcc.bestSectors.length > 0 && vAcc.bestSectors.every((s) => s != null)) {
          const ms = Math.round(vAcc.bestSectors.reduce((acc, s) => acc + (s?.ms ?? 0), 0));
          const tooltip =
            (lang === 'ru'
              ? `Теоретический идеал (${vAcc.vehicle}) по лучшим секторам: `
              : `Theoretical best (${vAcc.vehicle}) from best sectors: `) +
            vAcc.bestSectors.map((s, idx) => `S${idx + 1} ${formatMs(s?.ms)} (${s?.driver})`).join(' · ');
          b.vehicleIdeals.push({ vehicle: vAcc.vehicle, ms, tooltip, runsCount: vAcc.runsCount });
        } else if (vAcc.bestTrailSegs.length > 0 && vAcc.trailRunsCount >= 1) {
          const ms = Math.round(vAcc.bestTrailSegs.reduce((acc, s) => acc + (s?.ms ?? 0), 0));
          const tooltip = tr(
            lang,
            `Теоретический идеал (${vAcc.vehicle}) по 10 отрезкам маршрута (из ${vAcc.trailRunsCount} заездов)`,
            `Theoretical best (${vAcc.vehicle}) across 10 track segments (from ${vAcc.trailRunsCount} runs)`,
          );
          b.vehicleIdeals.push({ vehicle: vAcc.vehicle, ms, tooltip, runsCount: vAcc.runsCount });
        }
      }
      b.vehicleIdeals.sort((a, b2) => a.ms - b2.ms);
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
  let canControlRace = $derived(!connectedRoom || Boolean(hud?.is_judge));
  let canOpenJudgeAdminMenu = $derived(connectedRoom && Boolean(hud?.is_host || hud?.is_judge));
  let anyFalseStart = $derived((hud?.drivers ?? []).some((d) => d.false_start));

  // Prevent blank screen if user leaves room or loses Admin/Judge role while on the Judge tab
  $effect(() => {
    if (section === 'judge' && !canOpenJudgeAdminMenu) {
      section = 'mode';
    }
  });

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
    statusMsg = tr(lang, 'Логи скопированы в буфер обмена', 'Logs copied to clipboard');
  }

  async function refreshPlugins() {
    installs = await invoke<GameInstallStatus[]>('check_scs_plugins');
    for (const item of installs) {
      if (item.game_dir && !manualPaths[item.game]) {
        manualPaths[item.game] = item.game_dir;
      }
    }
  }

  let prevLights = 0;
  let prevSoundSeq = 0;
  let prevServerErrorSeq = 0;

  onMount(async () => {
    const channel = new Channel<HudSnapshot>();
    channel.onmessage = (snap) => {
      if (!unmounted) {
        hud = snap;
        recActive = snap.recorder_active;
        recGateCount = snap.recorder_gate_count;
        // Web Audio cues for countdown lights & race events (native HUD is pure Win32 GDI)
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
            else if (snap.sound_event_kind === 'notify') playNotify();
            else if (snap.sound_event_kind === 'alert_red') playAlertRed();
          }
        } else {
          prevLights = snap.lights_active;
          prevSoundSeq = snap.sound_event_seq;
        }
        if (snap.detected_vehicle && snap.detected_vehicle !== truckLabel) {
          truckLabel = snap.detected_vehicle;
        }
        if (snap.kicked_message && connectedRoom) {
          connectedRoom = false;
          errorMsg = snap.kicked_message;
        }
        if ((snap.server_error_seq ?? 0) > prevServerErrorSeq) {
          prevServerErrorSeq = snap.server_error_seq ?? 0;
          if (snap.server_error_msg) {
            errorMsg = snap.server_error_msg;
          }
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
      hudSoftwareRender = saved.hud_software_render ?? true;
      hudBlur = saved.hud_blur ?? false;
      hudCompact = saved.hud_compact ?? false;
      minimapRotate = saved.minimap_rotate ?? false;
      hudShiftLights = saved.hud_shift_lights ?? true;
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
    statusMsg = tr(lang, `Установка draggy-scs-telemetry.dll для ${game}...`, `Installing draggy-scs-telemetry.dll for ${game}...`);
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
      statusMsg = mode === 'off' ? tr(lang, 'Источник: реальная игра (SCS SDK)', 'Source: real game (SCS SDK)') : tr(lang, `Включён Mock-симулятор (${mode})`, `Mock simulator enabled (${mode})`);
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
    statusMsg = tr(lang, `Выбран одиночный заезд (пилот: ${driverName})`, `Solo session selected (driver: ${driverName})`);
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
          hud_software_render: hudSoftwareRender,
          hud_blur: hudBlur,
          hud_compact: hudCompact,
          minimap_rotate: minimapRotate,
          hud_shift_lights: hudShiftLights,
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
      statusMsg = tr(lang, 'Трасса удалена', 'Track deleted');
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
      statusMsg = tr(lang, `Трасса «${track.name}» сохранена и активирована!`, `Track "${track.name}" saved and activated!`);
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

  async function copyTextSafe(text: string): Promise<boolean> {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      try {
        const ta = document.createElement('textarea');
        ta.value = text;
        ta.style.position = 'fixed';
        ta.style.opacity = '0';
        document.body.appendChild(ta);
        ta.focus();
        ta.select();
        const ok = document.execCommand('copy');
        document.body.removeChild(ta);
        return ok;
      } catch {
        return false;
      }
    }
  }

  async function copyTrackShareCode(track: TrackConfig) {
    try {
      const code = encodeShareCode(track);
      const ok = await copyTextSafe(code);
      if (ok) {
        statusMsg = tr(lang, `Код трассы «${track.name}» скопирован (вставьте другу в «Импорт»!)`, `Track share code for "${track.name}" copied!`);
      } else {
        errorMsg = tr(lang, 'Не удалось скопировать в буфер обмена — используйте экспорт в .json файл', 'Clipboard copy failed — use .json file export');
      }
    } catch (e) {
      errorMsg = String(e);
    }
  }

  function exportTrackToFile(track: TrackConfig) {
    try {
      const json = JSON.stringify(track, null, 2);
      const blob = new Blob([json], { type: 'application/json;charset=utf-8' });
      const url = URL.createObjectURL(blob);
      const safeName = (track.id || track.name || 'track').replace(/[<>:"/\\|?*]+/g, '_');
      const a = document.createElement('a');
      a.href = url;
      a.download = `${safeName}.json`;
      document.body.appendChild(a);
      a.click();
      document.body.removeChild(a);
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      statusMsg = tr(lang, `Файл трассы «${safeName}.json» сохранён`, `Exported "${safeName}.json"`);
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function importTrackFromFile(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    errorMsg = null;
    importFeedback = null;
    try {
      const text = await file.text();
      const imported = await invoke<TrackConfig>('import_track_json', { json: text });
      savedTracks = await invoke<TrackConfig[]>('list_saved_tracks');
      importFeedback = {
        ok: true,
        text: tr(lang, `Импортирована трасса «${imported.name}» из файла`, `Imported track "${imported.name}" from file`),
      };
      statusMsg = importFeedback.text;
    } catch (err) {
      const msg = String(err);
      errorMsg = msg;
      importFeedback = { ok: false, text: msg };
    } finally {
      input.value = '';
    }
  }

  async function deleteHistoryItem(id: number) {
    errorMsg = null;
    try {
      await invoke('delete_race_history_item', { id });
      await refreshHistory();
      statusMsg = tr(lang, 'Запись удалена из истории', 'Entry deleted from history');
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function clearInvalidHistory() {
    errorMsg = null;
    try {
      const removed = await invoke<number>('clear_invalid_history');
      await refreshHistory();
      statusMsg = removed > 0 ? tr(lang, `Удалено невалидных заездов: ${removed}`, `Removed invalid runs: ${removed}`) : tr(lang, 'Невалидных заездов не найдено', 'No invalid runs found');
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function importTrackFromJson() {
    errorMsg = null;
    importFeedback = null;
    const raw = importJsonText.trim();
    if (!raw) {
      importFeedback = {
        ok: false,
        text: tr(lang, 'Поле пустое — вставьте код DRAGGY1:... или JSON трассы', 'Input is empty — paste a DRAGGY1:... code or track JSON'),
      };
      return;
    }
    try {
      const imported = await invoke<TrackConfig>('import_track_json', { json: raw });
      savedTracks = await invoke<TrackConfig[]>('list_saved_tracks');
      importJsonText = '';
      importFeedback = {
        ok: true,
        text: tr(lang, `Импортирована трасса «${imported.name}» (${imported.gates.length} ворот)`, `Imported track "${imported.name}" (${imported.gates.length} gates)`),
      };
      statusMsg = importFeedback.text;
    } catch (e) {
      const msg = String(e);
      errorMsg = msg;
      importFeedback = { ok: false, text: msg };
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
    statusMsg = tr(lang, 'Таблица отсечек скопирована в формате CSV!', 'Splits table copied as CSV!');
  }

  async function checkUpdates(silent = false) {
    if (!githubRepo.trim()) {
      if (!silent) errorMsg = tr(lang, 'Укажите GitHub-репозиторий (например, username/DRAGGY)', 'Specify a GitHub repository (e.g. username/DRAGGY)');
      return;
    }
    checkingUpdates = true;
    if (!silent) errorMsg = null;
    try {
      const info = await invoke<UpdateInfo>('check_for_updates', { repo: githubRepo.trim() });
      updateInfo = info;
      if (!silent) {
        statusMsg = info.has_update
          ? tr(lang, `Доступно обновление v${info.latest_version}!`, `Update v${info.latest_version} available!`)
          : tr(lang, `Установлена актуальная версия (v${info.current_version})`, `Up to date (v${info.current_version})`);
      }
    } catch (e) {
      if (!silent) errorMsg = String(e);
    } finally {
      checkingUpdates = false;
    }
  }

  async function applyUpdate() {
    if (!updateInfo?.download_url) {
      errorMsg = tr(lang, 'В релизе на GitHub не найден файл DRAGGY.exe', 'DRAGGY.exe asset not found in GitHub release');
      return;
    }
    installingUpdate = true;
    errorMsg = null;
    statusMsg = tr(lang, `Скачивание DRAGGY v${updateInfo.latest_version}...`, `Downloading DRAGGY v${updateInfo.latest_version}...`);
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
      recordRecentRoom(serverUrl, roomCode);
      sessionMode = 'multiplayer';
      statusMsg = tr(lang, `Комната ${roomCode.toUpperCase()} создана!`, `Room ${roomCode.toUpperCase()} created!`);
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
      recordRecentRoom(serverUrl, roomCode);
      sessionMode = 'multiplayer';
      statusMsg = tr(lang, `Подключено к комнате ${roomCode.toUpperCase()}`, `Connected to room ${roomCode.toUpperCase()}`);
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function disconnectRoom() {
    await invoke('disconnect_room');
    connectedRoom = false;
    statusMsg = tr(lang, 'Вы вышли из комнаты', 'Disconnected from room');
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
      statusMsg = tr(lang, `Права админа переданы пилоту ${targetName}`, `Admin rights transferred to ${targetName}`);
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function kickParticipant(targetDriverId: string, targetName: string) {
    errorMsg = null;
    try {
      await invoke('kick_driver', { targetDriverId });
      statusMsg = tr(lang, `Участник ${targetName} исключён из комнаты`, `Kicked ${targetName} from room`);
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
    statusMsg = tr(lang, 'Локальный сервер остановлен', 'Local server stopped');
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
    statusMsg = tr(lang, 'Запуск P2P-комнаты (iroh)...', 'Starting P2P room (iroh)...');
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
      statusMsg = tr(lang, 'P2P-комната запущена! Код приглашения скопирован в буфер обмена.', 'P2P room started! Invite code copied to clipboard.');
    } catch (e) {
      errorMsg = String(e);
    } finally {
      p2pBusy = false;
    }
  }

  async function joinP2pRoom() {
    errorMsg = null;
    if (!p2pInviteInput.trim()) {
      errorMsg = tr(lang, 'Вставьте код приглашения DRAGGY-P2P:... от друга', 'Paste a DRAGGY-P2P:... invite code from the host');
      return;
    }
    p2pBusy = true;
    statusMsg = tr(lang, 'Подключение к P2P-комнате друга (iroh)...', 'Connecting to P2P room (iroh)...');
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
      statusMsg = tr(lang, `Подключено к P2P-комнате ${joinedCode}!`, `Connected to P2P room ${joinedCode}!`);
    } catch (e) {
      errorMsg = String(e);
    } finally {
      p2pBusy = false;
    }
  }

  async function copyP2pInvite() {
    if (!hud?.p2p_invite_code) return;
    await navigator.clipboard.writeText(hud.p2p_invite_code);
    statusMsg = tr(lang, 'P2P-код приглашения скопирован — отправьте другу!', 'P2P invite code copied — send it to your friend!');
  }

  async function copyObsUrl() {
    await navigator.clipboard.writeText('http://127.0.0.1:7789/obs');
    statusMsg = tr(lang, 'URL для OBS Browser Source скопирован: http://127.0.0.1:7789/obs', 'OBS Browser Source URL copied: http://127.0.0.1:7789/obs');
  }

  async function startFreeDragy(distM?: number) {
    errorMsg = null;
    const target = distM ?? freeDragyDistanceM;
    freeDragyDistanceM = target;
    try {
      await invoke('start_free_dragy', { distanceM: target });
      statusMsg = tr(lang, `Включён Free Dragy / Roll (${Math.round(target)}м) — разгоняйтесь на любой дороге!`, `Free Dragy / Roll enabled (${Math.round(target)}m) — drive on any road!`);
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
      statusMsg = tr(lang, `Финиш «${track.name}» поставлен строго перед вами!`, `Finish "${track.name}" placed straight ahead!`);
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function loadSavedTrack(track: TrackConfig) {
    errorMsg = null;
    try {
      await invoke('load_saved_track', { track });
      activeLaps = track.laps;
      statusMsg = tr(lang, `Выбрана трасса «${track.name}»`, `Selected track "${track.name}"`);
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function applyTrackLaps() {
    errorMsg = null;
    try {
      const updated = await invoke<number>('set_track_laps', { laps: activeLaps });
      activeLaps = updated;
      statusMsg = tr(lang, `Количество кругов обновлено: ${updated}`, `Lap count updated: ${updated}`);
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function resetRace() {
    errorMsg = null;
    try {
      await invoke('reset_local_race');
      statusMsg = tr(lang, 'Заезд сброшен — готов к новому старту!', 'Race reset — ready for launch!');
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function startCountdown() {
    errorMsg = null;
    try {
      await invoke('host_start_countdown', { delayMs: 5000 });
      statusMsg = tr(lang, 'Запущен обратный отсчёт (5 сек)', '5-second countdown started');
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
      statusMsg = tr(lang, 'Разметка активна — жмите F10 в игре, чтобы ставить ворота', 'Recording active — press F10 in-game to place gates');
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function recorderSetStartZone() {
    errorMsg = null;
    try {
      await invoke('recorder_set_start_zone', { radiusM: 15.0 });
      statusMsg = tr(lang, 'Стартовая зона Drag записана', 'Drag start zone recorded');
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function recorderAddGate() {
    errorMsg = null;
    try {
      recGateCount = await invoke<number>('recorder_add_gate');
      statusMsg = tr(lang, `Ворота #${recGateCount} добавлены`, `Gate #${recGateCount} placed`);
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function recorderUndo() {
    errorMsg = null;
    try {
      recGateCount = await invoke<number>('recorder_undo');
      statusMsg = tr(lang, `Последние ворота отменены (осталось: ${recGateCount})`, `Last gate undone (remaining: ${recGateCount})`);
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function recorderCancel() {
    errorMsg = null;
    await invoke('recorder_cancel');
    recActive = false;
    recGateCount = 0;
    statusMsg = tr(lang, 'Разметка отменена', 'Recording cancelled');
  }

  async function recorderFinish() {
    errorMsg = null;
    try {
      const track = await invoke<TrackConfig>('recorder_finish');
      recActive = false;
      exportedTrackJson = JSON.stringify(track, null, 2);
      savedTracks = await invoke<TrackConfig[]>('list_saved_tracks');
      activeLaps = track.laps;
      statusMsg = tr(lang, `Трасса «${track.name}» сохранена и готова к заезду!`, `Track "${track.name}" saved and ready!`);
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

  async function loadRunAsGhost(trackId: string, label: string, trail: import('../../lib/types').TrailPoint[], totalMs: number) {
    errorMsg = null;
    try {
      await invoke('set_custom_ghost', { trackId, trail, totalMs, label });
      statusMsg = tr(lang, `Призрак (Ghost) установлен: ${label}`, `Custom Ghost loaded: ${label}`);
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function applyHudProfile(profile: 'drag' | 'circuit' | 'stream') {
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
    if (profile === 'drag') {
      hudCompact = false;
      hudShiftLights = true;
      lightsStyle = 'drag_tree';
      next.speedometer.visible = true;
      next.lights.visible = true;
      next.minimap.visible = false;
      next.standings.visible = true;
      next.speed_board.visible = false;
    } else if (profile === 'circuit') {
      hudCompact = true;
      hudShiftLights = true;
      minimapRotate = true;
      lightsStyle = 'f1';
      next.speedometer.visible = true;
      next.lights.visible = true;
      next.minimap.visible = true;
      next.standings.visible = true;
      next.speed_board.visible = false;
    } else {
      hudCompact = true;
      next.speedometer.visible = true;
      next.lights.visible = true;
      next.minimap.visible = true;
      next.standings.visible = true;
      next.speed_board.visible = true;
    }
    await invoke('save_widget_layout', { layout: next });
    await saveAppSettings();
    statusMsg = tr(
      lang,
      `Применён профиль HUD: ${profile === 'drag' ? 'Драг' : profile === 'circuit' ? 'Кольцо' : 'Стрим'}`,
      `Applied HUD profile: ${profile}`,
    );
  }

  async function resetHudPositions() {
    await invoke('reset_widget_layout');
    statusMsg = tr(lang, 'Позиции виджетов HUD сброшены', 'HUD widget positions reset');
  }
</script>

<svelte:window onkeydown={handleHotkeyKeydown} />

<div class="h-screen flex bg-zinc-950 text-zinc-100 overflow-hidden">
  <!-- Left Sidebar Navigation (Collapsible!) -->
  <aside class="{sidebarCollapsed ? 'w-16' : 'w-60'} shrink-0 border-r border-zinc-800/90 bg-zinc-900/50 flex flex-col justify-between transition-all duration-150">
    <div>
      <!-- Brand + Collapse Toggle -->
      <div class="px-3 py-3.5 border-b border-zinc-800/80 flex items-center {sidebarCollapsed ? 'justify-center flex-col gap-2' : 'justify-between gap-2'}">
        <div class="flex items-center gap-2.5 min-w-0">
          <div class="w-9 h-9 shrink-0 rounded-xl bg-amber-500 text-zinc-950 font-black text-lg flex items-center justify-center shadow-lg shadow-amber-500/20">
            D
          </div>
          {#if !sidebarCollapsed}
            <div class="min-w-0">
              <h1 class="text-base font-black tracking-wider leading-none">DRAGGY</h1>
              <p class="text-[11px] text-zinc-400 mt-0.5 truncate">ATS / ETS2 Telemetry</p>
            </div>
          {/if}
        </div>
        <button
          onclick={() => (sidebarCollapsed = !sidebarCollapsed)}
          class="p-1.5 rounded-lg bg-zinc-800/80 hover:bg-zinc-700 text-zinc-400 hover:text-zinc-100 text-[11px] cursor-pointer"
          title={sidebarCollapsed ? tr(lang, 'Развернуть меню', 'Expand sidebar') : tr(lang, 'Свернуть меню', 'Collapse sidebar')}
        >
          {sidebarCollapsed ? '»' : '«'}
        </button>
      </div>

      <!-- Clean Primary Navigation -->
      <div class="p-2.5 space-y-1">
        {#each [
          ['race', '🏁', tr(lang, 'Заезд и приборы', 'Race & Telemetry')],
          ['track', '🗺️', tr(lang, 'Трассы и Dragy', 'Tracks & Dragy')],
          ['mode', '👥', tr(lang, 'Соло / Комната', 'Solo / Room')],
          ...(canOpenJudgeAdminMenu
            ? [['judge', '⚖️', tr(lang, 'Судейская / Админ', 'Judge & Admin')]]
            : []),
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
            title={sidebarCollapsed ? label : undefined}
            class="w-full flex items-center {sidebarCollapsed ? 'justify-center px-2' : 'justify-between px-3'} py-2.5 rounded-xl text-xs font-semibold transition cursor-pointer relative {section === id ||
            (id === 'settings' && (section === 'setup' || section === 'logs'))
              ? 'bg-amber-500 text-zinc-950 shadow-md shadow-amber-500/15'
              : 'text-zinc-300 hover:bg-zinc-800/70'}"
          >
            <span class="flex items-center gap-2.5">
              <span class="text-sm">{icon}</span>
              {#if !sidebarCollapsed}
                <span>{label}</span>
              {/if}
            </span>
            {#if !sidebarCollapsed}
              {#if id === 'settings' && !step1Ready}
                <span class="w-2 h-2 rounded-full bg-amber-400 animate-pulse" title={tr(lang, 'Плагин SCS не установлен', 'SCS plugin not installed')}></span>
              {:else if id === 'judge' && anyFalseStart}
                <span class="px-1.5 py-0.5 rounded-full text-[10px] font-black bg-red-600 text-white animate-pulse">
                  FS!
                </span>
              {:else if id === 'mode' && connectedRoom}
                <span class="px-1.5 py-0.5 rounded-full text-[10px] font-bold {section === 'mode' ? 'bg-zinc-950/20 text-zinc-950' : 'bg-emerald-500/20 text-emerald-300'}">
                  {hud?.drivers.length ?? 1}
                </span>
              {/if}
            {:else if id === 'judge' && anyFalseStart}
              <span class="absolute top-1 right-1 w-2 h-2 rounded-full bg-red-500 animate-pulse"></span>
            {/if}
          </button>
        {/each}
      </div>
    </div>

    <!-- Bottom Live Status Widget -->
    <div class="p-2.5 border-t border-zinc-800/80 space-y-2 text-[11px]">
      {#if !sidebarCollapsed}
        <div class="flex items-center justify-between px-2.5 py-2 rounded-lg bg-zinc-950 border border-zinc-800">
          <span class="text-zinc-400">{tr(lang, 'Телеметрия', 'Telemetry')}</span>
          <span class="font-bold {hud?.connected_telemetry ? 'text-emerald-400' : 'text-amber-400'}">
            {hud?.connected_telemetry ? `OK · ${hud.game}` : tr(lang, 'Ожидание', 'Waiting')}
          </span>
        </div>
      {/if}
      <div class="flex {sidebarCollapsed ? 'flex-col' : ''} gap-1.5">
        <button
          onclick={toggleOverlayEdit}
          title={tr(lang, `Редактировать позиции HUD (${hotkeyHud || '—'})`, `Edit HUD positions (${hotkeyHud || '—'})`)}
          class="flex-1 py-1.5 rounded-lg font-semibold border transition cursor-pointer {hud?.overlay_edit_mode
            ? 'bg-amber-500 text-zinc-950 border-amber-400'
            : 'bg-zinc-800 hover:bg-zinc-700 border-zinc-700 text-zinc-200'}"
        >
          {#if sidebarCollapsed}
            {hud?.overlay_edit_mode ? '✓' : '🎛️'}
          {:else}
            {hud?.overlay_edit_mode ? tr(lang, 'Фиксировать', 'Lock HUD') : `HUD (${hotkeyHud || '—'})`}
          {/if}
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
    <header class="px-4 py-2.5 border-b border-zinc-800/80 bg-zinc-900/40 flex flex-wrap items-center justify-between gap-2 text-xs">
      <div class="flex flex-wrap items-center gap-2 min-w-0">
        <span class="px-2 py-0.5 rounded-full text-[11px] font-bold border {hud?.connected_telemetry
          ? 'bg-emerald-500/15 border-emerald-500/30 text-emerald-300'
          : 'bg-zinc-900 border-zinc-700 text-zinc-400'}">
          {hud?.connected_telemetry ? `${hud.game}${hud.detected_vehicle ? ` · ${hud.detected_vehicle}` : ''}` : tr(lang, 'Нет игры', 'No Game')}
        </span>
        <button
          onclick={() => (section = 'track')}
          class="font-bold text-zinc-100 hover:text-amber-400 transition truncate max-w-48 cursor-pointer"
          title={tr(lang, 'Выбрать трассу', 'Select track')}
        >
          {hud?.track_name ?? tr(lang, 'Трасса не выбрана', 'No track selected')}
        </button>
        {#if connectedRoom}
          {#if hud?.ws_reconnecting}
            <span class="px-2 py-0.5 rounded-full bg-amber-500/20 text-amber-300 border border-amber-500/40 font-bold animate-pulse">
              🔄 {tr(lang, 'Переподключение...', 'Reconnecting...')}
            </span>
          {/if}
          <button
            onclick={() => (section = 'mode')}
            class="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 hover:bg-emerald-500/25 cursor-pointer font-mono"
          >
            {hud?.room_has_password ? '🔒 ' : ''}{hud?.room_code ?? roomCode} · {hud?.drivers.length ?? 1}
            {#if (hud?.rtt_ms ?? 0) > 0}
              · {hud?.rtt_ms}ms
            {/if}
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
            title={tr(lang, `Запустить светофор (${hotkeyLights || '—'})`, `Start countdown lights (${hotkeyLights || '—'})`)}
          >
            🚦 {tr(lang, 'Старт', 'Start')} {#if hotkeyLights}<kbd class="ml-0.5 px-1 py-0.5 rounded bg-zinc-950/60 text-[10px] font-mono">{hotkeyLights}</kbd>{/if}
          </button>
        {/if}
        {#if (canControlRace || hud?.track_mode === 'free_dragy') && hud?.track_name}
          <button
            onclick={resetRace}
            class="px-2.5 py-1 rounded-lg bg-zinc-800 hover:bg-zinc-700 border border-zinc-700 text-zinc-200 font-semibold cursor-pointer"
            title={tr(lang, `Сбросить заезд (${hotkeyReset || '—'})`, `Reset race (${hotkeyReset || '—'})`)}
          >
            🔄 {tr(lang, 'Сброс', 'Reset')} {#if hotkeyReset}<kbd class="ml-0.5 px-1 py-0.5 rounded bg-zinc-950/60 text-[10px] font-mono">{hotkeyReset}</kbd>{/if}
          </button>
        {/if}
        <button
          onclick={toggleOverlay}
          class="px-2 py-1 rounded-lg border font-semibold cursor-pointer {overlayVisible
            ? 'bg-emerald-500/15 border-emerald-500/30 text-emerald-300'
            : 'bg-zinc-900 border-zinc-700 text-zinc-400'}"
          title={tr(lang, `Вкл/Выкл игровой HUD (${hotkeyToggleHud || '—'})`, `Toggle in-game HUD (${hotkeyToggleHud || '—'})`)}
        >
          {overlayVisible ? '👁' : '🚫'} {#if hotkeyToggleHud}<kbd class="px-1 rounded bg-zinc-950/60 text-[10px] font-mono">{hotkeyToggleHud}</kbd>{/if}
        </button>
        <span class="pl-1.5 text-zinc-300 font-mono font-bold tabular-nums">
          {Math.round(spd.value)} {spd.unit} · G{hud?.gear ?? 0}
        </span>
      </div>
    </header>

    <!-- Scrollable Content -->
    <main class="flex-1 p-6 overflow-y-auto space-y-5">
      {#if updateInfo?.has_update}
        <div class="p-3 rounded-xl bg-emerald-500/15 border border-emerald-500/40 text-emerald-200 text-xs flex flex-wrap justify-between items-center gap-2">
          <span>
            🚀 {tr(lang, 'Доступно обновление', 'Update available')} <strong>DRAGGY v{updateInfo.latest_version}</strong> ({tr(lang, 'текущая', 'current')} v{updateInfo.current_version})
          </span>
          <button
            onclick={applyUpdate}
            disabled={installingUpdate}
            class="px-3.5 py-1.5 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer disabled:opacity-50"
          >
            {installingUpdate ? tr(lang, 'Скачивание...', 'Downloading...') : tr(lang, 'Обновить и перезапустить', 'Update & Restart')}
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
            <h2 class="text-xl font-black">{tr(lang, 'Шаг 1 · Подключение ATS / ETS2', 'Step 1 · Connect ATS / ETS2')}</h2>
            <p class="text-xs text-zinc-400 mt-1">
              {tr(lang, 'Убедитесь, что установлен плагин телеметрии', 'Make sure the telemetry plugin')} <code class="text-amber-300">draggy-scs-telemetry.dll</code> {tr(lang, 'и игра запущена в режиме', 'is installed and the game runs in')} <strong>{tr(lang, '«Без рамки» (Borderless Windowed)', 'Borderless Windowed mode')}</strong>.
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
                  {hud?.connected_telemetry ? tr(lang, `Подключено к ${hud.game}!`, `Connected to ${hud.game}!`) : tr(lang, 'Ожидание запуска игры...', 'Waiting for game to launch...')}
                </div>
                <div class="text-xs text-zinc-400">
                  {hud?.connected_telemetry
                    ? tr(lang, `Источник: ${hud.source_name} · Координаты X=${hud.pos_x.toFixed(0)}, Z=${hud.pos_z.toFixed(0)}`, `Source: ${hud.source_name} · Coords X=${hud.pos_x.toFixed(0)}, Z=${hud.pos_z.toFixed(0)}`)
                    : tr(lang, 'Установите DLL ниже и запустите American Truck Simulator или Euro Truck Simulator 2.', 'Install the DLL below and launch American Truck Simulator or Euro Truck Simulator 2.')}
                </div>
              </div>
            </div>
            <button
              onclick={() => (section = 'mode')}
              class="px-4 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold text-xs cursor-pointer shrink-0"
            >
              {tr(lang, 'Далее: Режим →', 'Next: Mode →')}
            </button>
          </div>

          <!-- Game Installs -->
          <div class="space-y-2.5">
            <div class="flex items-center justify-between">
              <h3 class="text-xs font-bold uppercase tracking-wider text-zinc-400">{tr(lang, 'Установленные игры', 'Installed Games')}</h3>
              <button onclick={refreshPlugins} class="text-xs text-amber-400 hover:underline cursor-pointer">
                {tr(lang, 'Обновить список', 'Refresh list')}
              </button>
            </div>
            <div class="grid grid-cols-1 md:grid-cols-2 gap-3">
              {#each installs as item}
                <div class="p-4 rounded-xl bg-zinc-900/70 border border-zinc-800 space-y-2.5">
                  <div class="flex items-center justify-between">
                    <span class="font-bold text-sm">{item.game === 'ATS' ? 'American Truck Simulator' : 'Euro Truck Simulator 2'}</span>
                    <span class="text-[11px] px-2 py-0.5 rounded-full {item.dll_installed ? 'bg-emerald-500/20 text-emerald-300' : 'bg-amber-500/20 text-amber-300'}">
                      {item.dll_installed ? tr(lang, 'Плагин OK', 'Plugin OK') : tr(lang, 'Не установлен', 'Not installed')}
                    </span>
                  </div>
                  <div class="text-[11px] text-zinc-400 break-all">
                    {item.game_dir ?? tr(lang, 'Папка не найдена — укажите путь вручную', 'Folder not found — specify path manually')}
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
                      {tr(lang, 'Сохранить', 'Save')}
                    </button>
                  </div>
                  <button
                    onclick={() => installPlugin(item.game)}
                    class="w-full py-2 rounded-lg text-xs font-bold cursor-pointer transition {item.dll_installed
                      ? 'bg-zinc-800 hover:bg-zinc-700 text-zinc-300'
                      : 'bg-amber-500 hover:bg-amber-400 text-zinc-950'}"
                  >
                    {item.dll_installed ? tr(lang, 'Переустановить draggy-scs-telemetry.dll', 'Reinstall draggy-scs-telemetry.dll') : tr(lang, 'Установить draggy-scs-telemetry.dll', 'Install draggy-scs-telemetry.dll')}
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
              {showMockTools ? tr(lang, '▾ Скрыть симулятор без игры (Mock)', '▾ Hide mock simulator') : tr(lang, '▸ Тестировать без запуска игры (Mock-симулятор)', '▸ Test without launching game (Mock simulator)')}
            </button>
            {#if showMockTools}
              <div class="mt-2.5 flex gap-2 text-xs">
                <button
                  onclick={() => setMock('off')}
                  class="px-3 py-1.5 rounded-lg border cursor-pointer {mockMode === 'off'
                    ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                    : 'bg-zinc-900 border-zinc-800 text-zinc-400'}"
                >
                  {tr(lang, 'Реальная игра', 'Real Game')}
                </button>
                <button
                  onclick={() => setMock('drag')}
                  class="px-3 py-1.5 rounded-lg border cursor-pointer {mockMode === 'drag'
                    ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                    : 'bg-zinc-900 border-zinc-800 text-zinc-400'}"
                >
                  {tr(lang, 'Mock Drag 402м', 'Mock Drag 402m')}
                </button>
                <button
                  onclick={() => setMock('circuit')}
                  class="px-3 py-1.5 rounded-lg border cursor-pointer {mockMode === 'circuit'
                    ? 'bg-amber-500/20 border-amber-500 text-amber-300'
                    : 'bg-zinc-900 border-zinc-800 text-zinc-400'}"
                >
                  {tr(lang, 'Mock Кольцо', 'Mock Circuit')}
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
              {tr(lang, 'Выберите одиночный заезд (сервер не нужен) или создайте/войдите в комнату для гонок с друзьями.', 'Choose Solo (no server needed) or create/join a room to race with friends.')}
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
              <span class="text-zinc-400">{tr(lang, 'Авто / ТС', 'Vehicle')} {hud?.detected_vehicle ? tr(lang, '(автоопределено из игры)', '(auto-detected from game)') : tr(lang, '(подпись в таблице)', '(label in standings)')}</span>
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
                  🌐 {tr(lang, 'P2P-комната (без сервера и Radmin)', 'P2P Room (no server or VPN)')}
                </button>
                <button
                  onclick={() => (mpRole = 'join')}
                  class="px-3.5 py-1.5 rounded-lg font-bold cursor-pointer {mpRole === 'join'
                    ? 'bg-amber-500 text-zinc-950'
                    : 'bg-zinc-950 text-zinc-400 border border-zinc-800 hover:text-zinc-200'}"
                >
                  🖥️ {tr(lang, 'Свой сервер / VPS', 'Custom Server / VPS')}
                </button>
                <button
                  onclick={() => (mpRole = 'host')}
                  class="px-3.5 py-1.5 rounded-lg font-bold cursor-pointer {mpRole === 'host'
                    ? 'bg-amber-500 text-zinc-950'
                    : 'bg-zinc-950 text-zinc-400 border border-zinc-800 hover:text-zinc-200'}"
                >
                  🏠 {tr(lang, 'Локальный LAN-сервер', 'Local LAN Server')}
                </button>
              </div>

              {#if mpRole === 'p2p'}
                <div class="grid grid-cols-1 md:grid-cols-2 gap-4 text-xs">
                  <!-- P2P Host -->
                  <div class="p-4 rounded-xl bg-zinc-950 border border-emerald-500/30 space-y-3">
                    <div>
                      <div class="font-bold text-sm text-emerald-400">{tr(lang, 'Создать P2P-комнату (Хост)', 'Create P2P Room (Host)')}</div>
                      <p class="text-[11px] text-zinc-400 mt-0.5">
                        {tr(lang, 'Работает напрямую через', 'Works directly over')} <code class="text-emerald-300">iroh</code> {tr(lang, '(QUIC + авто-пробитие NAT + резервный Relay). Radmin и проброс портов не нужны!', '(QUIC + NAT traversal + relay fallback). No VPN or port forwarding needed!')}
                      </p>
                    </div>
                    <div class="grid grid-cols-2 gap-2">
                      <label class="space-y-1">
                        <span class="text-zinc-400">{tr(lang, 'Код комнаты', 'Room Code')}</span>
                        <input bind:value={roomCode} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-900 border border-zinc-800 uppercase font-mono" />
                      </label>
                      <label class="space-y-1">
                        <span class="text-zinc-400">{tr(lang, 'Пароль (опц.)', 'Password (opt.)')}</span>
                        <input type="password" bind:value={roomPassword} placeholder={tr(lang, 'Без пароля', 'No password')} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-900 border border-zinc-800" />
                      </label>
                    </div>
                    <button
                      onclick={hostP2pRoom}
                      disabled={p2pBusy}
                      class="w-full py-2.5 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer disabled:opacity-50"
                    >
                      {p2pBusy ? tr(lang, 'Поднимаем P2P-узел...', 'Starting P2P node...') : tr(lang, '🚀 Запустить P2P-комнату', '🚀 Start P2P Room')}
                    </button>

                    {#if hud?.p2p_invite_code}
                      <div class="p-2.5 rounded-lg bg-emerald-500/10 border border-emerald-500/30 space-y-2">
                        <div class="text-[11px] font-bold text-emerald-300">✅ {tr(lang, 'P2P-комната активна! Отправьте код другу:', 'P2P room active! Share this invite code:')}</div>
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
                            📋 {tr(lang, 'Копировать', 'Copy')}
                          </button>
                        </div>
                      </div>
                    {/if}
                  </div>

                  <!-- P2P Guest -->
                  <div class="p-4 rounded-xl bg-zinc-950 border border-zinc-800 space-y-3">
                    <div>
                      <div class="font-bold text-sm text-sky-400">{tr(lang, 'Войти в P2P-комнату друга', 'Join a Friend\'s P2P Room')}</div>
                      <p class="text-[11px] text-zinc-400 mt-0.5">
                        {tr(lang, 'Вставьте код', 'Paste the')} <code class="text-sky-300">DRAGGY-P2P:...</code> {tr(lang, 'который скопировал хост.', 'code copied by the host.')}
                      </p>
                    </div>
                    <label class="block space-y-1">
                      <span class="text-zinc-400">{tr(lang, 'Код приглашения от хоста', 'Host Invite Code')}</span>
                      <textarea
                        bind:value={p2pInviteInput}
                        rows="3"
                        placeholder="DRAGGY-P2P:..."
                        class="w-full p-2 rounded-lg bg-zinc-900 border border-zinc-800 font-mono text-[11px] focus:border-sky-500 outline-none"
                      ></textarea>
                    </label>
                    <label class="block space-y-1">
                      <span class="text-zinc-400">{tr(lang, 'Пароль комнаты (если задан хостом)', 'Room Password (if set by host)')}</span>
                      <input type="password" bind:value={roomPassword} placeholder={tr(lang, 'Оставьте пустым', 'Leave empty')} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-900 border border-zinc-800" />
                    </label>
                    <button
                      onclick={joinP2pRoom}
                      disabled={p2pBusy}
                      class="w-full py-2.5 rounded-xl bg-sky-500 hover:bg-sky-400 text-zinc-950 font-bold cursor-pointer disabled:opacity-50"
                    >
                      {p2pBusy ? tr(lang, 'Подключение по P2P...', 'Connecting via P2P...') : tr(lang, '🔗 Подключиться к другу', '🔗 Connect to Friend')}
                    </button>
                  </div>
                </div>
              {:else if mpRole === 'host'}
                <div class="grid grid-cols-1 md:grid-cols-3 gap-3 text-xs">
                  <label class="space-y-1">
                    <span class="text-zinc-400">{tr(lang, 'Код комнаты', 'Room Code')}</span>
                    <input
                      bind:value={roomCode}
                      class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 uppercase font-mono"
                    />
                  </label>
                  <label class="space-y-1">
                    <span class="text-zinc-400">{tr(lang, 'Пароль комнаты (необязательно)', 'Room Password (optional)')}</span>
                    <input
                      type="password"
                      bind:value={roomPassword}
                      placeholder={tr(lang, 'Без пароля', 'No password')}
                      class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 font-mono"
                    />
                  </label>
                  <div class="flex items-end gap-2">
                    <button
                      onclick={hostCreateRoom}
                      class="flex-1 py-2 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer"
                    >
                      {connectedRoom ? tr(lang, 'Переподключиться', 'Reconnect') : tr(lang, 'Создать комнату', 'Create Room')}
                    </button>
                    {#if localServerRunning}
                      <button
                        onclick={stopLocalServer}
                        class="px-3 py-2 rounded-lg bg-red-500/20 text-red-300 border border-red-500/30 cursor-pointer"
                      >
                        {tr(lang, 'Стоп', 'Stop')}
                      </button>
                    {/if}
                  </div>
                </div>
                {#if localServerAddr}
                  <p class="text-[11px] text-emerald-400">
                    {tr(lang, 'Сервер запущен на порту', 'Server running on port')} <code class="bg-zinc-950 px-1.5 py-0.5 rounded">7878</code>. {tr(lang, 'Друзья могут подключиться по вашему IP (или Radmin/ZeroTier):', 'Friends can connect via your IP (or LAN/VPN):')} <code class="bg-zinc-950 px-1.5 py-0.5 rounded">ws://&lt;IP&gt;:7878/ws</code>
                  </p>
                {/if}
              {:else}
                <div class="grid grid-cols-1 md:grid-cols-4 gap-3 text-xs">
                  <label class="md:col-span-2 space-y-1">
                    <span class="text-zinc-400">{tr(lang, 'Адрес сервера (сохраняется автоматически)', 'Server URL (auto-saved)')}</span>
                    <input
                      bind:value={serverUrl}
                      class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 font-mono"
                    />
                  </label>
                  <label class="space-y-1">
                    <span class="text-zinc-400">{tr(lang, 'Код комнаты', 'Room Code')}</span>
                    <input
                      bind:value={roomCode}
                      class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 uppercase font-mono"
                    />
                  </label>
                  <label class="space-y-1">
                    <span class="text-zinc-400">{tr(lang, 'Пароль (если есть)', 'Password (if any)')}</span>
                    <input
                      type="password"
                      bind:value={roomPassword}
                      placeholder="—"
                      class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 font-mono"
                    />
                  </label>
                </div>
                <div class="flex flex-wrap items-center gap-2 text-xs">
                  <button
                    onclick={joinExistingRoom}
                    class="px-5 py-2 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer"
                  >
                    {tr(lang, 'Войти в комнату', 'Join Room')}
                  </button>
                  {#if connectedRoom}
                    <button
                      onclick={disconnectRoom}
                      class="px-4 py-2 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-300 cursor-pointer"
                    >
                      {tr(lang, 'Выйти', 'Leave')}
                    </button>
                  {/if}
                </div>
                {#if recentRooms.length > 0}
                  <div class="flex flex-wrap items-center gap-1.5 text-[11px] pt-1">
                    <span class="text-zinc-500">{tr(lang, 'Недавние:', 'Recent:')}</span>
                    {#each recentRooms as rr}
                      <button
                        onclick={() => {
                          serverUrl = rr.serverUrl;
                          roomCode = rr.roomCode;
                          joinExistingRoom();
                        }}
                        class="px-2.5 py-1 rounded-lg bg-zinc-950 hover:bg-zinc-800 border border-zinc-800 text-zinc-300 font-mono cursor-pointer"
                        title={rr.serverUrl}
                      >
                        ⏱ {rr.label}
                      </button>
                    {/each}
                  </div>
                {/if}
              {/if}

              {#if connectedRoom}
                <div class="pt-3 border-t border-zinc-800 space-y-3">
                  <!-- Ready Check + Staging Indicator + Spectator Mode Toggle -->
                  <div class="grid grid-cols-1 md:grid-cols-2 gap-2.5 text-xs">
                    <div class="flex items-center justify-between p-3.5 rounded-xl bg-zinc-950 border {myReady && !hud?.spectator_mode ? 'border-emerald-500/50' : 'border-zinc-800'}">
                      <div>
                        <div class="font-bold text-zinc-100 flex items-center gap-2">
                          <span>{tr(lang, 'Готовность к старту', 'Start Ready Check')}</span>
                          {#if !hud?.spectator_mode}
                            {#if myDriverInfo?.in_start_zone}
                              <span class="px-1.5 py-0.5 rounded bg-emerald-500/20 text-emerald-300 text-[10px] font-bold">
                                🟢 {tr(lang, 'На старте', 'Staged')}
                              </span>
                            {:else}
                              <span class="px-1.5 py-0.5 rounded bg-amber-500/15 text-amber-300 text-[10px]">
                                🟡 {tr(lang, 'Встаньте на старт', 'Move to start')}
                              </span>
                            {/if}
                          {/if}
                        </div>
                        <div class="text-[11px] text-zinc-400 mt-0.5">
                          {hud?.spectator_mode
                            ? tr(lang, 'Не требуется для наблюдателей и судей', 'Not required for Spectators & Judges')
                            : tr(lang, 'Ожидание старта от судьи — нажмите «Готов», когда встанете на линию', 'Waiting for Judge start — mark Ready once staged')}
                        </div>
                      </div>
                      <button
                        onclick={toggleReady}
                        disabled={hud?.spectator_mode}
                        class="px-4 py-2 rounded-xl font-black cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed shrink-0 {myReady && !hud?.spectator_mode
                          ? 'bg-emerald-500 text-zinc-950 shadow-md shadow-emerald-500/20'
                          : 'bg-zinc-800 hover:bg-emerald-500/20 hover:text-emerald-300 text-zinc-200'}"
                      >
                        {myReady && !hud?.spectator_mode ? tr(lang, '✓ Готов', '✓ Ready') : tr(lang, 'Я готов', 'Mark Ready')}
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

                  <!-- Room Summary & Shortcut to Admin/Judge Panel (user roster moved to Judge & Admin menu) -->
                  <div class="flex flex-wrap items-center justify-between gap-2 p-3 rounded-xl bg-zinc-950 border border-zinc-800 text-xs">
                    <div class="text-zinc-300">
                      {tr(lang, 'Участников в комнате:', 'Participants in room:')}
                      <strong class="text-amber-400">{hud?.drivers.length ?? 0}</strong>
                      · {tr(lang, 'Фаза:', 'Phase:')}
                      <strong class="uppercase text-emerald-400">{hud?.room_phase ?? 'lobby'}</strong>
                    </div>
                    <div class="flex items-center gap-2">
                      {#if canOpenJudgeAdminMenu}
                        <button
                          onclick={() => (section = 'judge')}
                          class="px-3.5 py-1.5 rounded-xl bg-purple-500 hover:bg-purple-400 text-zinc-950 font-bold cursor-pointer"
                        >
                          ⚖️ {tr(lang, 'Открыть панель Админа / Судьи', 'Open Admin / Judge Panel')}
                        </button>
                      {/if}
                      <button
                        onclick={() => (section = 'track')}
                        class="px-4 py-1.5 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold cursor-pointer"
                      >
                        {tr(lang, 'Далее: Выбор трассы →', 'Next: Select Track →')}
                      </button>
                    </div>
                  </div>
                </div>
              {/if}
            </div>
          {/if}
        </div>

      <!-- ==================== ADMIN & JUDGE PANEL ==================== -->
      {:else if section === 'judge' && hud && canOpenJudgeAdminMenu}
        <JudgeAdminPanel
          {hud}
          {savedTracks}
          {lang}
          onStatus={(msg) => {
            errorMsg = null;
            statusMsg = msg;
          }}
          onError={(msg) => {
            errorMsg = msg;
          }}
          onSelectTrack={loadSavedTrack}
        />

      <!-- ==================== STEP 3: TRACK SELECTION & RECORDER ==================== -->
      {:else if section === 'track'}
        <div class="max-w-4xl space-y-5">
          <div class="flex items-center justify-between">
            <div>
              <h2 class="text-xl font-black">{tr(lang, 'Шаг 3 · Трасса и параметры', 'Step 3 · Track & Setup')}</h2>
              <p class="text-xs text-zinc-400 mt-1">
                {tr(lang, 'Поставьте быстрый Drag прямо перед собой, выберите сохранённую трассу или разметьте новую в игре.', 'Place a Quick Drag straight ahead, pick a saved track, or record a new one in-game.')}
              </p>
            </div>
            {#if step3Ready}
              <button
                onclick={() => (section = 'race')}
                class="px-4 py-2 rounded-xl bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold text-xs cursor-pointer"
              >
                {tr(lang, 'Перейти к заезду →', 'Go to Race →')}
              </button>
            {/if}
          </div>

          <!-- Sub-tabs -->
          <div class="flex flex-wrap gap-2 text-xs">
            {#each [
              ['quick_drag', tr(lang, '⚡ Быстрый Drag перед собой', '⚡ Quick Drag Ahead')],
              ['free_dragy', tr(lang, '🚀 Свободный Dragy / Roll', '🚀 Free Dragy / Roll')],
              ['saved', `${tr(lang, '📍 Мои трассы', '📍 My Tracks')} (${userTracks.length})`],
              ['record', tr(lang, '✏️ Разметить новую трассу', '✏️ Record New Track')]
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
                  {tr(lang, 'Едьте по любой дороге (прямой или извилистой) — ворота не нужны!', 'Drive on any road (straight or winding) — no gates needed!')}
                </p>
              </div>
              <div class="grid grid-cols-1 md:grid-cols-3 gap-3 text-xs">
                <div class="p-3.5 rounded-xl bg-zinc-950 border border-zinc-800 space-y-1">
                  <div class="font-bold text-amber-400">🏁 {tr(lang, 'Старт с места', 'Standing Start')}</div>
                  <p class="text-zinc-400">
                    {tr(lang, 'Остановитесь до', 'Come to a stop until')} <code class="text-emerald-400">STAGED</code> {tr(lang, 'и жмите газ: замеряются', 'then launch: measures')} <strong>0–60 / 0–100</strong>, <strong>60ft</strong>, <strong>1/8</strong>, <strong>1/4</strong>, <strong>1/2 mi</strong> {tr(lang, 'и', 'and')} <strong>1 km</strong>!
                  </p>
                </div>
                <div class="p-3.5 rounded-xl bg-zinc-950 border border-zinc-800 space-y-1">
                  <div class="font-bold text-sky-400">⚡ {tr(lang, 'С хода (Roll-On)', 'Roll-On Acceleration')}</div>
                  <p class="text-zinc-400">
                    {tr(lang, 'Без остановки: автоматически ловятся', 'No stopping required: automatically captures')} <strong>40–80 MPH</strong>, <strong>60–100 KM/H</strong>, <strong>100–200 KM/H</strong> {tr(lang, 'и', 'and')} <strong>60–130 MPH</strong>!
                  </p>
                </div>
                <div class="p-3.5 rounded-xl bg-zinc-950 border border-zinc-800 space-y-1">
                  <div class="font-bold text-rose-400">🛑 {tr(lang, 'Торможение', 'Braking Test')}</div>
                  <p class="text-zinc-400">
                    {tr(lang, 'Резко затормозите со', 'Brake hard from')} <strong>100 KM/H</strong> {tr(lang, 'или', 'or')} <strong>60 MPH</strong> {tr(lang, 'до нуля — DRAGGY замерит время и тормозной путь в метрах!', 'to 0 — DRAGGY measures braking time and stopping distance in meters!')}
                  </p>
                </div>
              </div>
              <div class="flex flex-wrap items-center gap-2 text-xs">
                <span class="text-zinc-400">{tr(lang, 'Финиш с места:', 'Standing distance:')}</span>
                {#each [
                  [402.336, tr(lang, '402 м (1/4 mi)', '402 m (1/4 mi)')],
                  [804.672, tr(lang, '804 м (1/2 mi)', '804 m (1/2 mi)')],
                  [1000, tr(lang, '1000 м (1 км)', '1000 m (1 km)')],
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
                {tr(lang, 'Запустить Free Dragy и перейти к приборам →', 'Start Free Dragy & Open Telemetry →')}
              </button>
            </div>
          {:else if trackTab === 'quick_drag'}
            <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 flex flex-col md:flex-row gap-6 items-center">
              <div class="flex-1 space-y-4">
                <div>
                  <h3 class="text-base font-bold">{tr(lang, 'Быстрый Drag строго по вашему курсу', 'Quick Drag Straight Ahead')}</h3>
                  <p class="text-xs text-zinc-400 mt-1">
                    {tr(lang, 'Встаньте на прямой дороге в игре и выберите дистанцию — DRAGGY поставит зону старта под вами, а финишную линию строго впереди. Просто трогайтесь с места!', 'Stop on a straight road in-game and choose a distance — DRAGGY places the start zone under you and the finish line straight ahead. Just launch!')}
                  </p>
                </div>
                <div class="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
                  {#each [
                    [200, tr(lang, '200 м', '200 m')],
                    [402.336, tr(lang, '402 м (1/4 mi)', '402 m (1/4 mi)')],
                    [804.672, tr(lang, '804 м (1/2 mi)', '804 m (1/2 mi)')],
                    [1000, tr(lang, '1000 м (1 км)', '1000 m (1 km)')]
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
                  <span class="text-zinc-400">{tr(lang, 'Своя дистанция (м):', 'Custom distance (m):')}</span>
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
                    {tr(lang, 'Поставить финиш', 'Set Finish')}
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
                {lang}
                onSave={saveTrackFromEditor}
                onCancel={() => (editingTrack = null)}
              />
            {:else}
              <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-4">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <span class="text-xs font-bold text-zinc-300">{tr(lang, 'Сохранённые трассы', 'Saved Tracks')} ({filteredUserTracks.length}/{userTracks.length})</span>
                  <div class="flex flex-wrap items-center gap-1.5">
                    <button
                      onclick={() => invoke('open_data_dir')}
                      class="px-2.5 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs text-zinc-200 cursor-pointer"
                      title={tr(lang, 'Открыть папку Documents\\DRAGGY', 'Open Documents\\DRAGGY folder')}
                    >
                      📁 {tr(lang, 'Папка', 'Folder')}
                    </button>
                    <label class="px-3 py-1.5 rounded-lg bg-sky-500/15 hover:bg-sky-500/30 border border-sky-500/30 text-sky-300 text-xs font-semibold cursor-pointer">
                      📂 {tr(lang, 'Импорт .json файла', 'Import .json File')}
                      <input type="file" accept=".json,application/json" onchange={importTrackFromFile} class="hidden" />
                    </label>
                    <button
                      onclick={() => {
                        showImportJson = !showImportJson;
                        importFeedback = null;
                      }}
                      class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs text-zinc-200 cursor-pointer"
                    >
                      {showImportJson ? tr(lang, 'Скрыть импорт', 'Hide Import') : tr(lang, '+ Импорт кода / JSON', '+ Import Code / JSON')}
                    </button>
                  </div>
                </div>

                <!-- Search & Filter Bar -->
                {#if userTracks.length > 0}
                  <div class="flex flex-wrap items-center gap-2 text-xs">
                    <input
                      bind:value={trackSearch}
                      placeholder={tr(lang, 'Поиск трассы...', 'Search tracks...')}
                      class="flex-1 min-w-40 px-3 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800 text-zinc-200"
                    />
                    <div class="flex flex-wrap gap-1">
                      {#each [
                        ['all', tr(lang, 'Все', 'All')],
                        ['drag', 'Drag'],
                        ['circuit', tr(lang, 'Кольцо', 'Circuit')],
                        ['ATS', 'ATS'],
                        ['ETS2', 'ETS2'],
                      ] as [fid, flbl]}
                        <button
                          onclick={() => (trackFilter = fid as typeof trackFilter)}
                          class="px-2.5 py-1 rounded-lg font-semibold cursor-pointer {trackFilter === fid
                            ? 'bg-amber-500 text-zinc-950'
                            : 'bg-zinc-950 border border-zinc-800 text-zinc-400 hover:text-zinc-200'}"
                        >
                          {flbl}
                        </button>
                      {/each}
                    </div>
                  </div>
                {/if}

                {#if importFeedback}
                  <div class="px-3 py-2 rounded-xl text-xs font-semibold {importFeedback.ok
                    ? 'bg-emerald-500/15 border border-emerald-500/40 text-emerald-300'
                    : 'bg-red-500/15 border border-red-500/40 text-red-300'}">
                    {importFeedback.ok ? '✅' : '⚠️'} {importFeedback.text}
                  </div>
                {/if}

                {#if showImportJson}
                  <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2 text-xs">
                    <textarea
                      bind:value={importJsonText}
                      rows="4"
                      placeholder={tr(lang, 'Вставьте код DRAGGY1:... или JSON трассы от друга...', 'Paste a DRAGGY1:... share code or track JSON...')}
                      class="w-full p-2 rounded bg-zinc-900 border border-zinc-800 font-mono text-[11px]"
                    ></textarea>
                    <button
                      onclick={importTrackFromJson}
                      class="px-4 py-1.5 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer"
                    >
                      {tr(lang, 'Импортировать и сохранить', 'Import & Save')}
                    </button>
                  </div>
                {/if}

                {#if filteredUserTracks.length === 0}
                  <p class="text-xs text-zinc-400">
                    {userTracks.length === 0
                      ? tr(lang, 'У вас пока нет сохранённых трасс. Перейдите во вкладку «Разметить новую трассу» или импортируйте JSON!', 'You have no saved tracks yet. Go to "Record New Track" or import JSON!')
                      : tr(lang, 'Нет трасс по выбранному фильтру.', 'No tracks match the filter.')}
                  </p>
                {:else}
                  <div class="grid grid-cols-1 md:grid-cols-2 gap-3">
                    {#each filteredUserTracks as t}
                      <div class="p-3.5 rounded-xl bg-zinc-950 border flex flex-col gap-2.5 {hud?.track_name === t.name
                        ? 'border-emerald-500'
                        : 'border-zinc-800'}">
                        <div class="flex items-center justify-between gap-2.5 min-w-0">
                          <TrackPreviewSvg track={t} size={44} />
                          <div class="min-w-0 flex-1">
                            <div class="font-bold text-sm text-zinc-100 truncate" title={t.name}>{t.name}</div>
                            <div class="text-[11px] text-zinc-400 mt-0.5">
                              {t.game} · {t.mode === 'drag' ? 'Drag' : tr(lang, `Кольцо · ${t.laps} кр.`, `Circuit · ${t.laps} laps`)} · {t.gates.length} {tr(lang, 'ворот', 'gates')}
                            </div>
                          </div>
                          <button
                            onclick={() => loadSavedTrack(t)}
                            class="px-3 py-1.5 rounded-lg font-bold text-xs shrink-0 cursor-pointer {hud?.track_name === t.name
                              ? 'bg-emerald-500 text-zinc-950'
                              : 'bg-zinc-800 hover:bg-zinc-700 text-zinc-200'}"
                          >
                            {hud?.track_name === t.name ? tr(lang, 'Выбрана', 'Active') : tr(lang, 'Выбрать', 'Load')}
                          </button>
                        </div>
                        <div class="flex flex-wrap items-center gap-1.5 pt-2 border-t border-zinc-800/70">
                          <button
                            onclick={() => copyTrackShareCode(t)}
                            class="px-2.5 py-1 rounded-lg bg-sky-500/15 hover:bg-sky-500/30 border border-sky-500/30 text-sky-300 text-[11px] font-semibold cursor-pointer"
                            title={tr(lang, 'Скопировать короткий код трассы для отправки другу', 'Copy short track share code')}
                          >
                            🔗 {tr(lang, 'Код', 'Code')}
                          </button>
                          <button
                            onclick={() => exportTrackToFile(t)}
                            class="px-2.5 py-1 rounded-lg bg-emerald-500/15 hover:bg-emerald-500/30 border border-emerald-500/30 text-emerald-300 text-[11px] font-semibold cursor-pointer"
                            title={tr(lang, 'Скачать файл трассы .json', 'Export track as .json file')}
                          >
                            💾 .json
                          </button>
                          <button
                            onclick={() => (editingTrack = t)}
                            class="px-2.5 py-1 rounded-lg bg-zinc-800 hover:bg-amber-500 hover:text-zinc-950 text-zinc-300 text-[11px] cursor-pointer"
                            title={tr(lang, 'Редактировать точки и регламент', 'Edit gates & regulations')}
                          >
                            ✏️ {tr(lang, 'Ред.', 'Edit')}
                          </button>
                          {#if confirmDeleteTrackId === t.id}
                            <div class="ml-auto flex items-center gap-1 text-[11px]">
                              <span class="text-red-300 font-bold">{tr(lang, 'Удалить?', 'Delete?')}</span>
                              <button
                                onclick={() => {
                                  confirmDeleteTrackId = null;
                                  deleteTrack(t.id);
                                }}
                                class="px-2 py-0.5 rounded bg-red-600 hover:bg-red-500 text-white font-bold cursor-pointer"
                              >
                                {tr(lang, 'Да', 'Yes')}
                              </button>
                              <button
                                onclick={() => (confirmDeleteTrackId = null)}
                                class="px-2 py-0.5 rounded bg-zinc-800 text-zinc-300 cursor-pointer"
                              >
                                {tr(lang, 'Нет', 'No')}
                              </button>
                            </div>
                          {:else}
                            <button
                              onclick={() => (confirmDeleteTrackId = t.id)}
                              class="ml-auto px-2 py-1 rounded-lg bg-red-500/15 hover:bg-red-500 text-red-300 hover:text-white text-[11px] cursor-pointer"
                              title={tr(lang, 'Удалить трассу', 'Delete track')}
                            >
                              🗑
                            </button>
                          {/if}
                        </div>
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>
            {/if}
          {:else}
            <!-- Track Recorder with 4-Step Wizard Bar & Live Distance -->
            <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-4">
              <div class="grid grid-cols-4 gap-2 text-[11px] font-bold">
                <div class="px-2.5 py-1.5 rounded-lg border {!recActive ? 'bg-amber-500/15 border-amber-500/40 text-amber-300' : 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300'}">
                  1. {tr(lang, 'Параметры', 'Setup')}
                </div>
                <div class="px-2.5 py-1.5 rounded-lg border {recActive && recGateCount === 0 ? 'bg-amber-500/15 border-amber-500/40 text-amber-300' : recActive ? 'bg-emerald-500/10 border-emerald-500/30 text-emerald-300' : 'bg-zinc-950 border-zinc-800 text-zinc-500'}">
                  2. {tr(lang, 'Старт', 'Start')}
                </div>
                <div class="px-2.5 py-1.5 rounded-lg border {recActive && recGateCount > 0 ? 'bg-amber-500/15 border-amber-500/40 text-amber-300' : 'bg-zinc-950 border-zinc-800 text-zinc-500'}">
                  3. {tr(lang, 'Ворота', 'Gates')} ({recGateCount}) {#if hotkeyGate}<kbd class="px-1 rounded bg-zinc-950 text-[10px]">{hotkeyGate}</kbd>{/if}
                </div>
                <div class="px-2.5 py-1.5 rounded-lg border {recActive && recGateCount >= (recMode === 'drag' ? 1 : 2) ? 'bg-emerald-500/20 border-emerald-500 text-emerald-300' : 'bg-zinc-950 border-zinc-800 text-zinc-500'}">
                  4. {tr(lang, 'Сохранить', 'Save')}
                </div>
              </div>
              {#if recActive && lastRecorderGateDistM != null}
                <div class="px-3 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800 text-xs text-zinc-300 flex items-center justify-between">
                  <span>{tr(lang, 'Расстояние от последних поставленных ворот:', 'Distance from last placed gate:')}</span>
                  <strong class="font-mono text-amber-400">{lastRecorderGateDistM} {tr(lang, 'м', 'm')}</strong>
                </div>
              {/if}
              <div class="grid grid-cols-2 md:grid-cols-5 gap-3 text-xs">
                <label class="col-span-2 space-y-1">
                  <span class="text-zinc-400">{tr(lang, 'Название трассы', 'Track Name')}</span>
                  <input bind:value={recName} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800" />
                </label>
                <label class="space-y-1">
                  <span class="text-zinc-400">{tr(lang, 'Режим', 'Mode')}</span>
                  <select bind:value={recMode} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800">
                    <option value="circuit">{tr(lang, 'Кольцо (Circuit)', 'Circuit')}</option>
                    <option value="drag">{tr(lang, 'Драг (A → B)', 'Drag (A → B)')}</option>
                  </select>
                </label>
                <label class="space-y-1">
                  <span class="text-zinc-400">{tr(lang, 'Кругов', 'Laps')}</span>
                  <input type="number" bind:value={recLaps} min="1" max="999" disabled={recMode === 'drag'} class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800 disabled:opacity-40" />
                </label>
                <label class="space-y-1">
                  <span class="text-zinc-400">{tr(lang, 'Ширина (м)', 'Width (m)')}</span>
                  <input type="number" bind:value={recWidth} min="5" max="100" class="w-full px-2.5 py-1.5 rounded-lg bg-zinc-950 border border-zinc-800" />
                </label>
              </div>

              <div class="flex flex-wrap gap-2 text-xs">
                {#if !recActive}
                  <button onclick={startRecording} class="px-4 py-2 rounded-xl bg-amber-500 text-zinc-950 font-bold cursor-pointer">
                    {tr(lang, 'Начать разметку', 'Start Recording')}
                  </button>
                {:else}
                  {#if recMode === 'drag'}
                    <button onclick={recorderSetStartZone} class="px-3 py-2 rounded-xl bg-sky-500/20 border border-sky-500/40 text-sky-300 font-semibold cursor-pointer">
                      {tr(lang, 'Задать зону старта', 'Set Start Zone')}
                    </button>
                  {/if}
                  <button onclick={recorderAddGate} class="px-4 py-2 rounded-xl bg-emerald-500 text-zinc-950 font-bold cursor-pointer">
                    + {tr(lang, 'Поставить ворота', 'Place Gate')} ({recGateCount}) · F10
                  </button>
                  {#if recGateCount > 0}
                    <button onclick={recorderUndo} class="px-3 py-2 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer">
                      {tr(lang, 'Отменить последние', 'Undo Last')}
                    </button>
                  {/if}
                  <button onclick={recorderFinish} class="px-4 py-2 rounded-xl bg-amber-500 text-zinc-950 font-bold cursor-pointer">
                    {tr(lang, 'Завершить и сохранить', 'Finish & Save')}
                  </button>
                  <button onclick={recorderCancel} class="px-3 py-2 rounded-xl bg-red-500/15 border border-red-500/30 text-red-300 cursor-pointer">
                    {tr(lang, 'Отмена', 'Cancel')}
                  </button>
                {/if}
              </div>

              <div class="flex flex-col md:flex-row gap-4 items-center">
                <div class="flex-1 space-y-1.5 text-xs text-zinc-400">
                  <p>1. {tr(lang, 'Линия ворот строится от центра авто (половина влево, половина вправо).', 'Gate lines are centered on your vehicle (half left, half right).')}</p>
                  <p>2. {tr(lang, 'В режиме Кольцо: 1-е ворота (S/F) = Старт и Финиш, 2-е и далее = сектора.', 'In Circuit mode: Gate 1 (S/F) = Start/Finish, subsequent gates = sectors.')}</p>
                  <p>3. {tr(lang, 'Нажимайте F10 прямо за рулём в игре, не сворачивая ATS/ETS2.', 'Press F10 while driving without minimizing ATS/ETS2.')}</p>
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
              <div class="text-base font-black">{hud?.track_name ?? tr(lang, 'Трасса не выбрана', 'No track selected')}</div>
              <div class="text-xs text-zinc-400">
                {tr(lang, 'Статус:', 'Status:')} <strong class="text-emerald-400 uppercase">{formatRaceState(hud?.race_state, lang)}</strong>
                {#if hud?.track_mode === 'circuit'}
                  · {tr(lang, 'Круг', 'Lap')} {hud.current_lap}/{hud.total_laps}
                {/if}
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-2 text-xs">
              {#if hud?.track_mode === 'free_dragy'}
                <button
                  onclick={resetRace}
                  class="px-3.5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold cursor-pointer"
                >
                  🔄 {tr(lang, 'Сбросить Free Dragy', 'Reset Free Dragy')}
                </button>
              {:else if canControlRace}
                {#if hud?.track_mode === 'circuit'}
                  <div class="flex items-center gap-1.5 bg-zinc-950 border border-zinc-800 rounded-lg px-2 py-1">
                    <span class="text-zinc-400">{tr(lang, 'Кругов:', 'Laps:')}</span>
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
                  🚦 {tr(lang, 'Светофор 5с', '5s Lights')}
                </button>
                <button
                  onclick={resetRace}
                  class="px-3.5 py-2 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 font-semibold cursor-pointer"
                >
                  {connectedRoom ? tr(lang, '🔄 Сбросить заезд (для всех)', '🔄 Reset Race (All)') : tr(lang, '🔄 Сбросить заезд', '🔄 Reset Race')}
                </button>
              {:else}
                <span class="px-3 py-1.5 rounded-xl bg-zinc-950 border border-zinc-800 text-zinc-400">
                  ⚖️ {tr(lang, 'Стартом и завершением заезда управляет Судья комнаты', 'Start & finish controlled by Room Judge')}
                </span>
              {/if}
            </div>
          </div>

          {#if hud?.announcement_text}
            <div class="p-3 rounded-2xl border-2 font-bold text-sm text-center {hud.announcement_kind === 'red_flag'
              ? 'bg-red-600/20 border-red-500 text-red-200'
              : hud.announcement_kind === 'warn'
                ? 'bg-amber-500/20 border-amber-500 text-amber-200'
                : 'bg-sky-500/20 border-sky-500 text-sky-200'}">
              📢 {hud.announcement_text}
            </div>
          {/if}

          {#if hud?.track_mode === 'free_dragy'}
            <div class="grid grid-cols-1 md:grid-cols-2 gap-3 text-xs">
              <div class="p-3 rounded-xl bg-zinc-900/70 border border-emerald-500/25">
                <div class="font-bold text-emerald-400">🏁 {tr(lang, 'С места (0–60 / 0–100 / 1/4 мили)', 'Standing Start (0–60 / 0–100 / 1/4 mi)')}</div>
                <p class="text-zinc-400 mt-1">
                  {tr(lang, 'Остановитесь до 0 — статус станет STAGED. Жмите газ: секундомер сам остановится ровно на 402 м (1/4 мили) и сохранит результат.', 'Stop completely until status shows STAGED. Hit the throttle: the timer stops automatically at 402 m (1/4 mi) and saves the result.')}
                </p>
              </div>
              <div class="p-3 rounded-xl bg-zinc-900/70 border border-sky-500/25">
                <div class="font-bold text-sky-400">⚡ {tr(lang, 'С хода / с разгона (Roll)', 'Rolling Start (Roll-On)')}</div>
                <p class="text-zinc-400 mt-1">
                  {tr(lang, 'Останавливаться не нужно! Сбросьте скорость ниже 40 MPH (60 KM/H), затем жмите газ в пол — замер начнётся сам и зафиксируется на 80 MPH (100 KM/H).', 'No need to stop! Slow below 40 MPH (60 KM/H), then floor it — the timer triggers automatically and records 80 MPH (100 KM/H).')}
                </p>
              </div>
            </div>
          {/if}

          <!-- Live Telemetry + MiniMap Row -->
          <div class="grid grid-cols-1 md:grid-cols-4 gap-3 items-center">
            <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-center">
              <div class="text-[10px] text-zinc-400 uppercase">{tr(lang, 'Скорость', 'Speed')}</div>
              <div class="text-3xl font-black tabular-nums text-amber-400">{Math.round(spd.value)}</div>
              <div class="text-[11px] text-zinc-500">{spd.unit}</div>
            </div>
            <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-center">
              <div class="text-[10px] text-zinc-400 uppercase">{tr(lang, 'Передача', 'Gear')}</div>
              <div class="text-3xl font-black tabular-nums">G{hud?.gear ?? 0}</div>
              <div class="text-[11px] text-zinc-500 tabular-nums">{Math.round(hud?.rpm ?? 0)} RPM</div>
            </div>
            <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-center">
              <div class="text-[10px] text-zinc-400 uppercase">{tr(lang, 'Таймер', 'Timer')}</div>
              <div class="text-2xl font-black tabular-nums text-emerald-400">{formatMs(hud?.elapsed_ms ?? 0)}</div>
              {#if hud?.ghost_delta_ms != null && (hud.race_state === 'racing' || hud.race_state === 'running')}
                <div class="text-[11px] font-mono font-bold {hud.ghost_delta_ms <= 0 ? 'text-emerald-400' : 'text-red-400'}">
                  Ghost {hud.ghost_delta_ms <= 0 ? '-' : '+'}{(Math.abs(hud.ghost_delta_ms) / 1000).toFixed(3)}s
                </div>
              {:else}
                <div class="text-[11px] text-zinc-500">
                  Best: {formatMs(hud?.best_lap_ms)}
                  {#if hud?.theoretical_best_ms != null}
                    <span class="text-purple-400 ml-1">· {tr(lang, 'Теоретический идеал:', 'Theoretical:')} {formatMs(hud.theoretical_best_ms)}</span>
                  {/if}
                </div>
              {/if}
              {#if hud?.custom_ghost_label}
                <div class="text-[10px] text-purple-300 truncate mt-0.5" title={hud.custom_ghost_label}>
                  👻 {hud.custom_ghost_label}
                </div>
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
                    <th>{tr(lang, 'Гонщик', 'Driver')}</th>
                    <th>{tr(lang, 'Круг', 'Lap')}</th>
                    <th>{tr(lang, 'Отрыв', 'Gap')}</th>
                    <th>{tr(lang, 'Лучший круг', 'Best Lap')}</th>
                    <th>{tr(lang, 'Скорость', 'Speed')}</th>
                  </tr>
                </thead>
                <tbody>
                  {#each hud.standings as row}
                    {@const rowSpd = formatSpeed(row.speed_kph, hud.game, hud.speed_unit)}
                    {@const canSeeFs = Boolean(row.false_start && (hud.is_host || hud.is_judge || row.driver_id === hud.my_driver_id))}
                    <tr class="border-b border-zinc-800/50">
                      <td class="py-1.5 font-bold text-amber-400">P{row.position}</td>
                      <td class="font-medium">
                        {row.name} {!row.valid ? '⚠️' : ''}
                        {#if canSeeFs}
                          <span class="ml-1 px-1.5 py-0.5 rounded bg-red-600 text-white text-[10px] font-black">
                            🚨 {tr(lang, 'ФАЛЬСТАРТ', 'FS')}
                          </span>
                        {/if}
                      </td>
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
                    {tr(lang, 'Дистанция:', 'Distance:')} <strong class="text-amber-300">{Math.round(hud.free_dragy_dist_m ?? 0)} / {Math.round(hud.free_dragy_target_m ?? 402)} {tr(lang, 'м', 'm')}</strong>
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
                  <div class="text-[10px] text-amber-400 uppercase">{tr(lang, '1/4 mi (402 м)', '1/4 mi (402 m)')}</div>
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
                  <div class="text-[10px] text-rose-400 uppercase">{spd.isMph ? tr(lang, 'Торможение 60–0', 'Braking 60–0') : tr(lang, 'Торможение 100–0', 'Braking 100–0')}</div>
                  <div class="text-lg font-bold text-rose-300 mt-0.5">
                    {#if spd.isMph && dm?.brake_60_0_mph_ms != null}
                      {formatMs(dm.brake_60_0_mph_ms)} <span class="text-xs text-zinc-400">({(dm.brake_60_0_mph_m ?? 0).toFixed(1)}{tr(lang, 'м', 'm')})</span>
                    {:else if !spd.isMph && dm?.brake_100_0_kph_ms != null}
                      {formatMs(dm.brake_100_0_kph_ms)} <span class="text-xs text-zinc-400">({(dm.brake_100_0_kph_m ?? 0).toFixed(1)}{tr(lang, 'м', 'm')})</span>
                    {:else}
                      --.--
                    {/if}
                  </div>
                </div>
                <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800">
                  <div class="text-[10px] text-zinc-400 uppercase">{tr(lang, 'Макс. скорость', 'Max Speed')}</div>
                  <div class="text-lg font-bold text-emerald-300 mt-0.5">
                    {dm ? `${(spd.isMph ? dm.max_speed_kph * 0.621371 : dm.max_speed_kph).toFixed(1)} ${spd.unit}` : '--'}
                  </div>
                </div>
                <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800">
                  <div class="text-[10px] text-zinc-400 uppercase">{tr(lang, 'Уклон ΔY', 'Elevation ΔY')}</div>
                  <div class="text-lg font-bold text-zinc-200 mt-0.5">
                    {dm ? `${dm.elevation_delta_m >= 0 ? '+' : ''}${dm.elevation_delta_m.toFixed(1)} ${tr(lang, 'м', 'm')}` : '--'}
                  </div>
                </div>
              </div>
            </section>
          {/if}

          <!-- Detailed Checkpoint Telemetry Table + Final Row (Circuit / Drag with gates) -->
          {#if hud?.track_mode !== 'free_dragy' || (hud?.gate_splits.length ?? 0) > 0}
          <section class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <h3 class="text-sm font-bold">{tr(lang, 'Прохождение точек и итоговые результаты', 'Gate Splits & Final Results')}</h3>
              <div class="flex flex-wrap items-center gap-2 text-xs text-zinc-400">
                <span>{tr(lang, 'Отсечек:', 'Splits:')} {hud?.gate_splits.length ?? 0} · {spd.unit}</span>
                {#if hud && hud.final_results.length > 0}
                  <button
                    onclick={() => {
                      const fin = hud!.final_results[0];
                      inspectedRun = {
                        id: `live-${Date.now()}`,
                        trackName: hud!.track_name ?? 'Track',
                        finishedAt: new Date().toISOString(),
                        entry: fin,
                      };
                      section = 'history';
                    }}
                    class="px-2.5 py-1 rounded bg-purple-500/20 hover:bg-purple-500/35 border border-purple-500/40 text-purple-200 font-semibold cursor-pointer"
                  >
                    📊 {tr(lang, 'Статистика', 'Stats')}
                  </button>
                  <button
                    onclick={() =>
                      exportDragyResultCardPng({
                        trackName: hud!.track_name ?? 'Track',
                        roomCode: hud!.room_code ?? 'SOLO',
                        finishedAt: new Date().toISOString(),
                        entry: hud!.final_results[0],
                        useMph: spd.isMph,
                        lang,
                      })}
                    class="px-2.5 py-1 rounded bg-emerald-500/20 hover:bg-emerald-500/35 border border-emerald-500/40 text-emerald-200 font-semibold cursor-pointer"
                  >
                    📸 PNG
                  </button>
                {/if}
                {#if hud && hud.gate_splits.length > 0}
                  <button onclick={exportSplitsCsv} class="px-2.5 py-1 rounded bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer">
                    {tr(lang, 'Копировать CSV', 'Copy CSV')}
                  </button>
                {/if}
              </div>
            </div>

            {#if hud && (hud.gate_splits.length > 0 || hud.final_results.length > 0)}
              <div class="overflow-x-auto">
                <table class="w-full text-xs tabular-nums">
                  <thead class="text-zinc-500 border-b border-zinc-800">
                    <tr class="text-left">
                      <th class="py-1.5 pr-2">{tr(lang, 'Гонщик', 'Driver')}</th>
                      <th class="pr-2">{tr(lang, 'Круг', 'Lap')}</th>
                      <th class="pr-2">{tr(lang, 'Точка', 'Gate')}</th>
                      <th class="pr-2">{tr(lang, 'Время от старта', 'Elapsed')}</th>
                      <th class="pr-2">{tr(lang, 'Время участка', 'Split')}</th>
                      <th class="pr-2">{tr(lang, 'Скорость', 'Speed')} ({spd.unit})</th>
                      <th>{tr(lang, 'Передача', 'Gear')}</th>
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
                          {tr(lang, 'ИТОГО', 'FINAL')} · P{fin.position} {fin.name} {!fin.valid ? '⚠️' : ''}
                        </td>
                        <td class="pr-2 text-emerald-300">FIN</td>
                        <td class="pr-2 text-emerald-300">{tr(lang, 'Финиш', 'Finish')}</td>
                        <td class="pr-2 font-mono text-emerald-300 text-sm">{formatMs(fin.total_ms)}</td>
                        <td class="pr-2 font-mono text-zinc-300" colspan="3">
                          {#if fin.drag_metrics}
                            {@const maxSpd = formatSpeed(fin.drag_metrics.max_speed_kph, hud.game, hud.speed_unit)}
                            {spd.isMph ? '0–60' : '0–100'}: {formatMs(spd.isMph ? fin.drag_metrics.zero_to_60_mph_ms : fin.drag_metrics.zero_to_100_kph_ms)}
                            · 1/4mi: {formatMs(fin.drag_metrics.quarter_mile_ms)}
                            · Max: {maxSpd.value.toFixed(1)} {maxSpd.unit}
                          {:else if fin.best_lap_ms != null}
                            {tr(lang, 'Лучший круг:', 'Best lap:')} {formatMs(fin.best_lap_ms)}
                          {:else}
                            {tr(lang, 'Статус:', 'Status:')} {fin.status}
                          {/if}
                          {#if !fin.valid && fin.invalid_reasons && fin.invalid_reasons.length > 0}
                            <div class="text-[11px] font-normal text-amber-300 mt-0.5">
                              {tr(lang, 'Причина невалида:', 'Invalid reason:')} {fin.invalid_reasons.join('; ')}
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
                {tr(lang, 'Проезжайте контрольные точки трассы — здесь появится таблица со временем, скоростью и передачей на каждой метке и итоговой строкой.', 'Cross track gates to see split times, speeds, gears, and final results here.')}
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
              <p class="text-xs text-zinc-400 mt-1">{tr(lang, 'Сохранённые протоколы (Соло + Мультиплеер + VPS) с картой маршрута и ТОП-10 по трассам.', 'Saved race logs (Solo + Multiplayer + VPS) with route maps and per-track TOP-10 records.')}</p>
            </div>
            <div class="flex gap-2 text-xs">
              <button
                onclick={() => (historyTab = 'all')}
                class="px-3.5 py-1.5 rounded-xl font-bold cursor-pointer {historyTab === 'all'
                  ? 'bg-amber-500 text-zinc-950'
                  : 'bg-zinc-900 border border-zinc-800 text-zinc-400'}"
              >
                📜 {tr(lang, 'Все заезды', 'All Runs')} ({nonEmptyRaceHistory.length})
              </button>
              <button
                onclick={() => (historyTab = 'records')}
                class="px-3.5 py-1.5 rounded-xl font-bold cursor-pointer {historyTab === 'records'
                  ? 'bg-amber-500 text-zinc-950'
                  : 'bg-zinc-900 border border-zinc-800 text-zinc-400'}"
              >
                🥇 {tr(lang, 'Рекорды трасс (ТОП-10)', 'Track Records (TOP-10)')}
              </button>
              <button
                onclick={() => (historyTab = 'compare')}
                class="px-3.5 py-1.5 rounded-xl font-bold cursor-pointer {historyTab === 'compare'
                  ? 'bg-amber-500 text-zinc-950'
                  : 'bg-zinc-900 border border-zinc-800 text-zinc-400'}"
              >
                📊 {tr(lang, 'Сравнение', 'Compare')} ({compareSelection.length}/2)
              </button>
              <button onclick={refreshHistory} class="px-3 py-1.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 cursor-pointer">
                {tr(lang, 'Обновить', 'Refresh')}
              </button>
            </div>
          </div>

          {#if historyTab !== 'compare' && nonEmptyRaceHistory.length > 0}
            <div class="flex flex-wrap items-center gap-2 text-xs">
              <input
                bind:value={historySearch}
                placeholder={tr(lang, 'Поиск по пилоту, авто или трассе...', 'Search driver, vehicle or track...')}
                class="flex-1 min-w-44 px-3 py-1.5 rounded-xl bg-zinc-900 border border-zinc-800 text-zinc-200"
              />
              <select
                bind:value={historySort}
                class="px-3 py-1.5 rounded-xl bg-zinc-900 border border-zinc-800 text-zinc-200"
              >
                <option value="date">🕒 {tr(lang, 'По дате', 'By Date')}</option>
                <option value="time">⏱ {tr(lang, 'Лучшее время', 'Fastest Time')}</option>
                <option value="speed">⚡ {tr(lang, 'Макс. скорость', 'Top Speed')}</option>
              </select>
              <select
                bind:value={historyTrackFilter}
                class="px-3 py-1.5 rounded-xl bg-zinc-900 border border-zinc-800 text-zinc-200"
              >
                <option value="">{tr(lang, 'Все трассы', 'All Tracks')} ({historyTrackNames.length})</option>
                {#each historyTrackNames as tn}
                  <option value={tn}>{tn}</option>
                {/each}
              </select>
              <select
                bind:value={historyVehicleFilter}
                class="px-3 py-1.5 rounded-xl bg-zinc-900 border border-zinc-800 text-zinc-200"
              >
                <option value="">{tr(lang, 'Все авто / ТС', 'All Vehicles')} ({historyVehicleNames.length})</option>
                {#each historyVehicleNames as vn}
                  <option value={vn}>{vn}</option>
                {/each}
              </select>
              {#if historyTrackFilter || historyVehicleFilter || historySearch}
                <button
                  onclick={() => {
                    historyTrackFilter = '';
                    historyVehicleFilter = '';
                    historySearch = '';
                  }}
                  class="px-2.5 py-1.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-300 cursor-pointer"
                >
                  {tr(lang, 'Сбросить', 'Clear')}
                </button>
              {/if}
              {#if confirmClearInvalid}
                <div class="ml-auto flex items-center gap-1.5 px-2.5 py-1 rounded-xl bg-red-500/15 border border-red-500/40">
                  <span class="text-red-200 font-bold">{tr(lang, 'Удалить все невалидные?', 'Delete all invalid?')}</span>
                  <button
                    onclick={() => {
                      confirmClearInvalid = false;
                      clearInvalidHistory();
                    }}
                    class="px-2 py-0.5 rounded bg-red-600 text-white font-bold cursor-pointer"
                  >
                    {tr(lang, 'Да', 'Yes')}
                  </button>
                  <button
                    onclick={() => (confirmClearInvalid = false)}
                    class="px-2 py-0.5 rounded bg-zinc-800 text-zinc-300 cursor-pointer"
                  >
                    {tr(lang, 'Нет', 'No')}
                  </button>
                </div>
              {:else}
                <button
                  onclick={() => (confirmClearInvalid = true)}
                  class="ml-auto px-3 py-1.5 rounded-xl bg-red-500/15 hover:bg-red-500/25 border border-red-500/30 text-red-300 cursor-pointer"
                  title={tr(lang, 'Удалить все невалидные заезды из локальной БД', 'Delete all invalid runs from local DB')}
                >
                  🧹 {tr(lang, 'Удалить невалидные', 'Clear Invalid')}
                </button>
              {/if}
            </div>
          {/if}

          {#if inspectedRun}
            <div class="space-y-3">
              <div class="flex items-center justify-between">
                <span class="text-xs font-bold text-amber-400">
                  📊 {tr(lang, 'Подробная статистика заезда', 'Detailed Run Analytics')}
                </span>
                <button
                  onclick={() => (inspectedRun = null)}
                  class="px-3 py-1 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs text-zinc-200 cursor-pointer"
                >
                  ← {tr(lang, 'Назад к истории', 'Back to History')}
                </button>
              </div>
              <CompareRuns runA={inspectedRun} runB={null} useMph={spd.isMph} {lang} />
            </div>
          {:else if historyTab === 'compare'}
            {#if compareSelection.length < 2}
              <div class="p-6 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-xs text-zinc-400 space-y-2">
                <p>{tr(lang, `Выберите 2 заезда во вкладке «Все заезды» кнопкой «+ Сравнить» (сейчас выбрано: ${compareSelection.length}/2).`, `Select 2 runs in "All Runs" using "+ Compare" (selected: ${compareSelection.length}/2).`)}</p>
                <button
                  onclick={() => (historyTab = 'all')}
                  class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer"
                >
                  ← {tr(lang, 'Перейти ко всем заездам', 'Back to All Runs')}
                </button>
              </div>
            {:else}
              <div class="space-y-3">
                <div class="flex justify-end">
                  <button
                    onclick={() => (compareSelection = [])}
                    class="px-3 py-1 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs text-zinc-300 cursor-pointer"
                  >
                    {tr(lang, 'Сбросить выбор', 'Clear Selection')}
                  </button>
                </div>
                <CompareRuns runA={compareSelection[0]} runB={compareSelection[1]} useMph={spd.isMph} {lang} />
              </div>
            {/if}
          {:else if historyTab === 'records'}
            {#if trackLeaderboards.length === 0}
              <div class="p-6 rounded-2xl bg-zinc-900/70 border border-zinc-800 text-xs text-zinc-400">
                {tr(lang, 'Валидных рекордов пока нет — завершите хотя бы один заезд!', 'No valid records yet — complete at least one run!')}
              </div>
            {:else}
              <div class="space-y-4">
                {#each trackLeaderboards as lb}
                  <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-2.5 text-xs">
                    <div class="flex flex-wrap items-center justify-between gap-2">
                      <span class="font-black text-sm text-amber-400">🏆 {lb.trackName}</span>
                      <span class="text-[11px] text-zinc-500">TOP-{lb.entries.length}</span>
                    </div>
                    {#if lb.vehicleIdeals.length > 0}
                      <div class="flex flex-wrap items-center gap-1.5">
                        <span class="text-[11px] text-purple-300/80 font-semibold">
                          ✨ {tr(lang, 'Теоретический идеал:', 'Theoretical best:')}
                        </span>
                        {#each lb.vehicleIdeals as vi}
                          <span
                            class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-lg bg-purple-500/15 border border-purple-500/35 text-purple-200 text-[11px]"
                            title={vi.tooltip}
                          >
                            <span class="text-purple-300/90 truncate max-w-[180px]">{vi.vehicle}</span>
                            <span class="font-mono font-bold text-purple-100">{formatMs(vi.ms)}</span>
                          </span>
                        {/each}
                      </div>
                    {/if}
                    <table class="w-full tabular-nums">
                      <thead class="text-zinc-500 border-b border-zinc-800 text-left">
                        <tr>
                          <th class="py-1">#</th>
                          <th>{tr(lang, 'Гонщик', 'Driver')}</th>
                          <th>{tr(lang, 'Авто / ТС', 'Vehicle')}</th>
                          <th>{tr(lang, 'Время', 'Time')}</th>
                          <th>{tr(lang, 'Детали', 'Details')}</th>
                          <th class="text-right">{tr(lang, 'Дата', 'Date')}</th>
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
                                {spd.isMph ? '0–60' : '0–100'}: {formatMs(spd.isMph ? row.zero60Ms : row.zero100Ms)} · 1/4mi: {formatMs(row.qmMs)}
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
                ? tr(lang, 'Завершённых заездов в истории пока нет. Завершите заезд в Соло, Free Dragy или комнате — протокол и карта маршрута появятся здесь!', 'No completed runs in history yet. Finish a Solo, Free Dragy, or Multiplayer run to see results and route maps here!')
                : tr(lang, 'Нет заездов по выбранным фильтрам.', 'No runs match the selected filters.')}
            </div>
          {:else}
            <div class="space-y-3">
              {#each filteredRaceHistory as rec}
                <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-2 text-xs">
                  <div class="flex items-center justify-between gap-2">
                    <span class="font-bold text-sm text-amber-400">{rec.track_name}</span>
                    <div class="flex items-center gap-2">
                      <span class="text-[11px] text-zinc-400">{tr(lang, 'Комната', 'Room')} {rec.room_code} · {rec.finished_at.slice(0, 16).replace('T', ' ')}</span>
                      <button
                        onclick={() => deleteHistoryItem(rec.id)}
                        class="px-2 py-0.5 rounded bg-red-500/10 hover:bg-red-500/30 text-red-400 hover:text-red-200 text-[11px] cursor-pointer"
                        title={tr(lang, 'Удалить заезд из локальной истории', 'Delete run from local history')}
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
                              · 1/4mi: {formatMs(r.drag_metrics.quarter_mile_ms)}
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
                                {expandedHistoryKey === mapKey ? tr(lang, 'Скрыть карту', 'Hide Map') : tr(lang, '🗺️ Карта', '🗺️ Map')}
                              </button>
                            {/if}
                            <button
                              onclick={() => {
                                inspectedRun = {
                                  id: mapKey,
                                  trackName: rec.track_name,
                                  finishedAt: rec.finished_at,
                                  entry: r,
                                };
                              }}
                              class="px-2 py-0.5 rounded bg-purple-500/15 border border-purple-500/35 text-purple-300 hover:bg-purple-500/30 text-[11px] font-semibold cursor-pointer"
                            >
                              📊 {tr(lang, 'Статистика', 'Stats')}
                            </button>
                            {#if r.trail && r.trail.length >= 2 && (r.total_ms ?? r.best_lap_ms)}
                              <button
                                onclick={() =>
                                  loadRunAsGhost(
                                    rec.track_id,
                                    `${r.name} · ${formatMs(r.total_ms ?? r.best_lap_ms)}`,
                                    r.trail!,
                                    (r.total_ms ?? r.best_lap_ms)!,
                                  )}
                                class="px-2 py-0.5 rounded bg-purple-500/15 border border-purple-500/35 text-purple-200 hover:bg-purple-500/30 text-[11px] cursor-pointer"
                                title={tr(lang, 'Загрузить этот заезд как активного Призрака (Ghost) на трассе', 'Load this run as active Ghost on track')}
                              >
                                👻 {tr(lang, 'Призрак', 'Ghost')}
                              </button>
                            {/if}
                            <button
                              onclick={() =>
                                compareRunWithPb({
                                  id: mapKey,
                                  trackName: rec.track_name,
                                  finishedAt: rec.finished_at,
                                  entry: r,
                                })}
                              class="px-2 py-0.5 rounded bg-amber-500/15 border border-amber-500/35 text-amber-300 hover:bg-amber-500/30 text-[11px] font-semibold cursor-pointer"
                              title={tr(lang, 'Сравнить с лучшим заездом на этой трассе', 'Compare with Personal Best on this track')}
                            >
                              ⚡ vs PB
                            </button>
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
                              {compareSelection.some((x) => x.id === mapKey) ? tr(lang, '✓ В сравнении', '✓ Selected') : tr(lang, '+ Сравнить', '+ Compare')}
                            </button>
                            <button
                              onclick={() =>
                                exportDragyResultCardPng({
                                  trackName: rec.track_name,
                                  roomCode: rec.room_code,
                                  finishedAt: rec.finished_at,
                                  entry: r,
                                  useMph: spd.isMph,
                                  lang,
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
              {tr(lang, 'Каждый элемент оверлея перемещается независимо по всему экрану. Нажмите «Режим расстановки (F9)», перетащите виджеты в удобные места и снова нажмите F9 — позиции сохранятся автоматически.', 'Every overlay widget moves independently anywhere on screen. Click "Layout Mode (F9)", drag widgets where you want them, and press F9 again — positions save automatically.')}
            </p>
          </div>

          <div class="flex flex-wrap gap-2 text-xs">
            <button
              onclick={toggleOverlayEdit}
              class="px-4 py-2.5 rounded-xl font-bold cursor-pointer {hud?.overlay_edit_mode
                ? 'bg-amber-500 text-zinc-950'
                : 'bg-amber-500/20 border border-amber-500 text-amber-300'}"
            >
              {hud?.overlay_edit_mode ? tr(lang, '✓ Завершить расстановку (F9)', '✓ Finish Layout (F9)') : tr(lang, '✥ Включить режим расстановки (F9)', '✥ Enable Layout Mode (F9)')}
            </button>
            <button
              onclick={toggleOverlay}
              class="px-4 py-2.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-200 font-semibold cursor-pointer"
            >
              {overlayVisible ? tr(lang, 'Скрыть весь HUD', 'Hide All HUD') : tr(lang, 'Показать весь HUD', 'Show All HUD')}
            </button>
            <button
              onclick={resetHudPositions}
              class="px-4 py-2.5 rounded-xl bg-zinc-900 border border-zinc-800 hover:border-zinc-600 text-zinc-300 cursor-pointer"
            >
              {tr(lang, 'Сбросить позиции по умолчанию', 'Reset Default Positions')}
            </button>
          </div>

          <!-- Scale, Opacity & Auto-Hide Controls -->
          <div class="p-4 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3 text-xs">
            <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
              <label class="space-y-1.5">
                <div class="flex justify-between">
                  <span class="text-zinc-300 font-semibold">{tr(lang, 'Масштаб виджетов', 'Widget Scale')}</span>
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
                  <span class="text-zinc-300 font-semibold">{tr(lang, 'Прозрачность виджетов', 'Widget Opacity')}</span>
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
                <div class="font-semibold text-zinc-200">{tr(lang, 'Авто-скрытие HUD вне игры', 'Auto-Hide HUD Outside Game')}</div>
                <div class="text-[11px] text-zinc-400">{tr(lang, 'Прячет оверлей, когда окно ATS/ETS2 свёрнуто или не в фокусе', 'Hides overlay when ATS/ETS2 window is minimized or unfocused')}</div>
              </div>
              <input
                type="checkbox"
                bind:checked={autoHideHud}
                onchange={() => saveAppSettings()}
                class="w-4 h-4 accent-amber-500"
              />
            </label>
            <label class="flex items-center justify-between pt-2 border-t border-zinc-800 cursor-pointer">
              <div>
                <div class="font-semibold text-zinc-200">{tr(lang, 'Компактный режим спидометра', 'Compact Speedometer Mode')}</div>
                <div class="text-[11px] text-zinc-400">{tr(lang, 'Горизонтальная полоска (скорость, передача, таймер, RPM) без 6 плиток Dragy', 'Slim horizontal strip (speed, gear, timer, RPM) without 6 Dragy tiles')}</div>
              </div>
              <input
                type="checkbox"
                bind:checked={hudCompact}
                onchange={() => saveAppSettings()}
                class="w-4 h-4 accent-amber-500"
              />
            </label>
            <label class="flex items-center justify-between pt-2 border-t border-zinc-800 cursor-pointer">
              <div>
                <div class="font-semibold text-zinc-200">{tr(lang, 'Светодиодная полоса переключения (Shift Lights)', 'LED Shift Lights Strip')}</div>
                <div class="text-[11px] text-zinc-400">{tr(lang, '12 светодиодов (зелёный → жёлтый → красный) с миганием у отсечки', '12 LED segments (green → amber → red) with redline flash')}</div>
              </div>
              <input
                type="checkbox"
                bind:checked={hudShiftLights}
                onchange={() => saveAppSettings()}
                class="w-4 h-4 accent-amber-500"
              />
            </label>
            <div class="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-zinc-800">
              <div>
                <div class="font-semibold text-zinc-200">{tr(lang, 'Быстрые профили HUD', 'Quick HUD Profiles')}</div>
                <div class="text-[11px] text-zinc-400">{tr(lang, 'Переключение набора виджетов, стиля светофора и режима спидометра в 1 клик', 'Switch widget set, lights style & speedometer mode in 1 click')}</div>
              </div>
              <div class="flex gap-1.5">
                <button onclick={() => applyHudProfile('drag')} class="px-2.5 py-1 rounded-lg bg-amber-500/15 hover:bg-amber-500/30 border border-amber-500/35 text-amber-300 font-bold cursor-pointer">
                  🔥 {tr(lang, 'Драг', 'Drag')}
                </button>
                <button onclick={() => applyHudProfile('circuit')} class="px-2.5 py-1 rounded-lg bg-sky-500/15 hover:bg-sky-500/30 border border-sky-500/35 text-sky-300 font-bold cursor-pointer">
                  🏁 {tr(lang, 'Кольцо', 'Circuit')}
                </button>
                <button onclick={() => applyHudProfile('stream')} class="px-2.5 py-1 rounded-lg bg-purple-500/15 hover:bg-purple-500/30 border border-purple-500/35 text-purple-300 font-bold cursor-pointer">
                  🎥 {tr(lang, 'Стрим', 'Stream')}
                </button>
              </div>
            </div>
            <label class="flex items-center justify-between pt-2 border-t border-zinc-800 cursor-pointer">
              <div>
                <div class="font-semibold text-zinc-200">{tr(lang, 'Вращать мини-карту по курсу (Навигатор)', 'Rotate Mini-Map by Heading (GPS Style)')}</div>
                <div class="text-[11px] text-zinc-400">{tr(lang, 'Стрелка машины всегда направлена вверх, карта вращается вокруг вас', 'Vehicle arrow always points up while the track rotates around you')}</div>
              </div>
              <input
                type="checkbox"
                bind:checked={minimapRotate}
                onchange={() => saveAppSettings()}
                class="w-4 h-4 accent-amber-500"
              />
            </label>
            <div class="flex items-center justify-between pt-2 border-t border-zinc-800 text-[11px]">
              <div>
                <div class="font-semibold text-emerald-400">
                  ⚡ {tr(lang, 'Нативный Rust Win32 HUD активен', 'Native Rust Win32 HUD Active')}
                </div>
                <div class="text-zinc-400">
                  {tr(lang, '5 отдельных прозрачных окон на CPU (0% нагрузки на видеокарту, без WebView2 — стабильные 60 FPS даже при 90–144+ FPS в игре)', '5 independent transparent CPU windows (0% GPU contention, no WebView2 — smooth 60 FPS even at 90–144+ game FPS)')}
                </div>
              </div>
              <span class="px-2 py-0.5 rounded-full bg-emerald-500/20 text-emerald-300 font-bold shrink-0">0% GPU</span>
            </div>
          </div>

          <!-- Live HUD Preview (Item 14) -->
          <HudPreview
            {hudScale}
            {hudOpacity}
            {hudCompact}
            {hudShiftLights}
            {minimapRotate}
            {lightsStyle}
            {speedUnit}
            {lang}
          />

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
                      {hud?.connected_telemetry ? tr(lang, `Подключено к ${hud.game}!`, `Connected to ${hud.game}!`) : tr(lang, 'Ожидание запуска игры...', 'Waiting for game to launch...')}
                    </div>
                    <div class="text-xs text-zinc-400">
                      {hud?.connected_telemetry
                        ? tr(lang, `Телеметрия поступает · ${Math.round(spd.value)} ${spd.unit}`, `Telemetry active · ${Math.round(spd.value)} ${spd.unit}`)
                        : tr(lang, 'Установите DLL ниже и запустите ATS/ETS2 в режиме «Без рамки» (Borderless Windowed)', 'Install the DLL below and launch ATS/ETS2 in Borderless Windowed mode')}
                    </div>
                  </div>
                </div>
                <button onclick={refreshPlugins} class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 text-xs cursor-pointer">
                  {tr(lang, 'Проверить снова', 'Check Again')}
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
                        {item.dll_installed ? tr(lang, 'Установлен', 'Installed') : tr(lang, 'Не установлен', 'Not Installed')}
                      </span>
                    </div>
                    <div class="text-[11px] text-zinc-400 break-all">
                      {item.game_dir ?? tr(lang, 'Папка не найдена — укажите вручную', 'Folder not found — specify manually')}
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
                        {tr(lang, 'Ок', 'OK')}
                      </button>
                    </div>
                    <button
                      onclick={() => installPlugin(item.game)}
                      class="w-full py-2 rounded-xl text-xs font-bold transition cursor-pointer {item.dll_installed
                        ? 'bg-zinc-800 hover:bg-zinc-700 text-zinc-200'
                        : 'bg-amber-500 hover:bg-amber-400 text-zinc-950'}"
                    >
                      {item.dll_installed ? tr(lang, 'Переустановить draggy-scs-telemetry.dll', 'Reinstall draggy-scs-telemetry.dll') : tr(lang, 'Установить плагин в один клик', 'Install Plugin (1-Click)')}
                    </button>
                  </div>
                {/each}
              </div>

              <div class="pt-1 text-xs">
                <button
                  onclick={() => (showMockTools = !showMockTools)}
                  class="text-zinc-500 hover:text-zinc-300 underline cursor-pointer"
                >
                  {showMockTools ? tr(lang, 'Скрыть тест без игры (Mock-симулятор)', 'Hide mock simulator') : tr(lang, 'Хочу протестировать без игры (Mock-симулятор)', 'Test without game (Mock simulator)')}
                </button>
                {#if showMockTools}
                  <div class="mt-2 p-3 rounded-xl bg-zinc-900/70 border border-zinc-800 flex flex-wrap gap-2">
                    <button onclick={() => setMock('off')} class="px-3 py-1.5 rounded-lg cursor-pointer {mockMode === 'off' ? 'bg-emerald-500 text-zinc-950 font-bold' : 'bg-zinc-800'}">{tr(lang, 'Реальная игра', 'Real Game')}</button>
                    <button onclick={() => setMock('drag')} class="px-3 py-1.5 rounded-lg cursor-pointer {mockMode === 'drag' ? 'bg-amber-500 text-zinc-950 font-bold' : 'bg-zinc-800'}">Mock Drag</button>
                    <button onclick={() => setMock('circuit')} class="px-3 py-1.5 rounded-lg cursor-pointer {mockMode === 'circuit' ? 'bg-amber-500 text-zinc-950 font-bold' : 'bg-zinc-800'}">Mock Circuit</button>
                  </div>
                {/if}
              </div>
            </div>

          {:else if settingsTab === 'logs'}
            <div class="space-y-3">
              <div class="flex items-center justify-between text-xs">
                <span class="text-zinc-400">{tr(lang, 'Файл журнала:', 'Log file:')} <code class="text-amber-300">{dataDirPath}\draggy.log</code></span>
                <div class="flex gap-2">
                  <button onclick={refreshLogs} class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 cursor-pointer">{tr(lang, 'Обновить', 'Refresh')}</button>
                  <button onclick={copyLogs} class="px-3 py-1.5 rounded-lg bg-amber-500 text-zinc-950 font-bold cursor-pointer">{tr(lang, 'Копировать', 'Copy')}</button>
                  <button onclick={clearLogs} class="px-3 py-1.5 rounded-lg bg-red-500/20 text-red-300 border border-red-500/30 cursor-pointer">{tr(lang, 'Очистить', 'Clear')}</button>
                </div>
              </div>
              <div class="h-[440px] overflow-y-auto rounded-xl bg-zinc-900/70 border border-zinc-800 p-3 font-mono text-[11px] space-y-0.5">
                {#if logs.length === 0}
                  <div class="text-zinc-500">{tr(lang, 'Логи пока пусты.', 'No logs yet.')}</div>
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
              <span class="text-zinc-400">{tr(lang, 'Адрес сервера по умолчанию (WebSocket URL)', 'Default Server URL (WebSocket)')}</span>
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
                <span class="text-zinc-400">{tr(lang, 'Авто / ТС', 'Vehicle')}</span>
                <input bind:value={truckLabel} class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800" />
              </label>
              <label class="space-y-1">
                <span class="text-zinc-400">{tr(lang, 'Код комнаты', 'Room Code')}</span>
                <input bind:value={roomCode} class="w-full px-3 py-2 rounded-lg bg-zinc-950 border border-zinc-800 uppercase font-mono" />
              </label>
            </div>
            <div class="pt-1">
              <button
                onclick={() => saveAppSettings()}
                class="px-5 py-2 rounded-xl bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold cursor-pointer"
              >
                {tr(lang, 'Сохранить настройки', 'Save Settings')}
              </button>
            </div>
          </div>

          <!-- Audio, Hotkeys & Discord Webhook -->
          <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3.5 text-xs">
            <h3 class="text-sm font-bold">{tr(lang, 'Звуки, горячие клавиши и Discord', 'Audio, Hotkeys & Discord')}</h3>

            <label class="flex items-center justify-between cursor-pointer">
              <div>
                <div class="font-semibold text-zinc-200">{tr(lang, 'Звуки светофора и отсечек', 'Lights & Split Audio Cues')}</div>
                <div class="text-[11px] text-zinc-400">{tr(lang, 'Бипы обратного отсчёта, прохождение ворот, PB и финиш', 'Countdown beeps, gate crossings, personal bests, and finish')}</div>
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
                <span class="text-zinc-400 shrink-0">{tr(lang, 'Громкость:', 'Volume:')}</span>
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
                  🔊 {tr(lang, 'Тест', 'Test')}
                </button>
              </div>
            {/if}

            <!-- Countdown Lights Style (F1 vs Drag Tree) -->
            <div class="pt-2 border-t border-zinc-800 space-y-2">
              <div class="font-semibold text-zinc-200">{tr(lang, 'Стиль стартового светофора на HUD', 'HUD Start Lights Style')}</div>
              <div class="grid grid-cols-2 gap-2">
                {#each [
                  ['f1', '🔴 F1 Lights', tr(lang, '5 красных огней → зелёный', '5 red lights → green')],
                  ['drag_tree', '🎄 Drag Christmas Tree', tr(lang, 'Stage + 3 жёлтых → зелёный + RT', 'Stage + 3 amber → green + RT')],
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
                {tr(lang, 'Горячие клавиши (нажмите на кнопку и выберите любую клавишу или комбинацию Ctrl/Alt/Shift + клавиша; Esc — отмена):', 'Hotkeys (click a button and press any key or Ctrl/Alt/Shift + key; Esc to cancel):')}
              </div>
              <div class="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-2.5">
                {#each [
                  ['toggleHud', tr(lang, 'Вкл / Выкл HUD', 'Toggle HUD'), hotkeyToggleHud],
                  ['hud', tr(lang, 'Расстановка HUD', 'HUD Layout Mode'), hotkeyHud],
                  ['lights', tr(lang, 'Светофор 5с', '5s Start Lights'), hotkeyLights],
                  ['reset', tr(lang, 'Сброс заезда', 'Reset Race'), hotkeyReset],
                  ['gate', tr(lang, 'Постановка ворот', 'Place Gate'), hotkeyGate],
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
                        {capturingHotkey === slot ? tr(lang, 'Нажмите клавишу...', 'Press a key...') : (currentVal || tr(lang, 'Не назначена', 'Unbound'))}
                      </button>
                      {#if currentVal}
                        <button
                          onclick={() => clearHotkey(slot as HotkeySlot)}
                          title={tr(lang, 'Очистить клавишу', 'Clear hotkey')}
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
                <div class="font-bold text-zinc-200">🎥 {tr(lang, 'Оверлей для стримов (OBS Browser Source)', 'Stream Overlay (OBS Browser Source)')}</div>
                <div class="text-[11px] text-zinc-400 font-mono">http://127.0.0.1:7789/obs</div>
              </div>
              <button
                onclick={copyObsUrl}
                class="px-3 py-1.5 rounded-lg bg-sky-500/20 border border-sky-500/40 text-sky-300 hover:bg-sky-500/30 font-semibold cursor-pointer"
              >
                {tr(lang, 'Копировать URL для OBS', 'Copy OBS URL')}
              </button>
            </div>

            <label class="block space-y-1 pt-1 border-t border-zinc-800">
              <span class="text-zinc-400">{tr(lang, 'Discord Webhook URL (для автопубликации итогов с локального сервера)', 'Discord Webhook URL (auto-post results from local server)')}</span>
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
                {tr(lang, 'Применить и сохранить', 'Apply & Save')}
              </button>
            </div>
          </div>

          <!-- GitHub Auto-Updates -->
          <div class="p-5 rounded-2xl bg-zinc-900/70 border border-zinc-800 space-y-3 text-xs">
            <div class="flex items-center justify-between">
              <div>
                <h3 class="text-sm font-bold">{tr(lang, 'Автообновления (GitHub Releases)', 'Auto-Updates (GitHub Releases)')}</h3>
                <p class="text-[11px] text-zinc-400 mt-0.5">
                  {tr(lang, 'Текущая версия:', 'Current version:')} <code class="text-amber-300">v{updateInfo?.current_version ?? '0.7.0'}</code>
                </p>
              </div>
              <button
                onclick={() => checkUpdates(false)}
                disabled={checkingUpdates}
                class="px-4 py-2 rounded-xl bg-zinc-800 hover:bg-zinc-700 text-zinc-100 font-bold cursor-pointer disabled:opacity-50"
              >
                {checkingUpdates ? tr(lang, 'Проверка...', 'Checking...') : tr(lang, 'Проверить обновления', 'Check for Updates')}
              </button>
            </div>

            <label class="block space-y-1">
              <span class="text-zinc-400">{tr(lang, 'Репозиторий GitHub (owner/repo или полная ссылка)', 'GitHub Repository (owner/repo or full URL)')}</span>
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
                  {tr(lang, 'Сохранить', 'Save')}
                </button>
              </div>
            </label>

            {#if updateInfo}
              <div class="p-3 rounded-xl bg-zinc-950 border border-zinc-800 space-y-2">
                <div class="flex items-center justify-between">
                  <span class={updateInfo.has_update ? 'text-emerald-400 font-bold' : 'text-zinc-300'}>
                    {updateInfo.has_update
                      ? tr(lang, `Доступна новая версия v${updateInfo.latest_version}`, `New version available: v${updateInfo.latest_version}`)
                      : tr(lang, `У вас установлена последняя версия (v${updateInfo.current_version})`, `You are up to date (v${updateInfo.current_version})`)}
                  </span>
                  {#if updateInfo.has_update && updateInfo.download_url}
                    <button
                      onclick={applyUpdate}
                      disabled={installingUpdate}
                      class="px-3.5 py-1.5 rounded-lg bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-bold cursor-pointer disabled:opacity-50"
                    >
                      {installingUpdate ? tr(lang, 'Установка...', 'Installing...') : tr(lang, 'Скачать и установить', 'Download & Install')}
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
              <p class="text-xs text-zinc-400">{tr(lang, 'Все события и ошибки сохраняются в', 'All events and errors are saved to')} <code class="text-amber-300">draggy.log</code></p>
            </div>
            <div class="flex gap-2 text-xs">
              <button onclick={refreshLogs} class="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 cursor-pointer">
                {tr(lang, 'Обновить', 'Refresh')}
              </button>
              <button onclick={copyLogs} class="px-3 py-1.5 rounded-lg bg-amber-500 text-zinc-950 font-bold cursor-pointer">
                {tr(lang, 'Копировать', 'Copy')}
              </button>
              <button onclick={clearLogs} class="px-3 py-1.5 rounded-lg bg-red-500/20 text-red-300 border border-red-500/30 cursor-pointer">
                {tr(lang, 'Очистить', 'Clear')}
              </button>
            </div>
          </div>
          <div class="h-[460px] overflow-y-auto rounded-xl bg-zinc-900/70 border border-zinc-800 p-3 font-mono text-[11px] space-y-0.5">
            {#if logs.length === 0}
              <div class="text-zinc-500">{tr(lang, 'Логи пока пусты.', 'No logs yet.')}</div>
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
      <span>{statusMsg || tr(lang, 'Готов', 'Ready')}</span>
      <span>{tr(lang, 'Источник:', 'Source:')} {hud?.source_name ?? '—'}</span>
    </footer>
  </div>

  <!-- Floating Toast Notifications (bottom-right) -->
  {#if toasts.length > 0}
    <div class="fixed bottom-9 right-4 z-50 flex flex-col gap-2 max-w-sm pointer-events-none">
      {#each toasts as toast (toast.id)}
        <div
          class="pointer-events-auto px-3.5 py-2.5 rounded-xl border shadow-2xl text-xs flex items-start justify-between gap-3 backdrop-blur-md {toast.kind === 'err'
            ? 'bg-red-950/95 border-red-500/60 text-red-100'
            : 'bg-zinc-900/95 border-emerald-500/50 text-emerald-100'}"
        >
          <span class="leading-snug">{toast.kind === 'err' ? '⚠️' : '✅'} {toast.text}</span>
          <button
            onclick={() => (toasts = toasts.filter((t) => t.id !== toast.id))}
            class="text-zinc-400 hover:text-white font-bold cursor-pointer shrink-0"
          >
            ✕
          </button>
        </div>
      {/each}
    </div>
  {/if}
</div>
