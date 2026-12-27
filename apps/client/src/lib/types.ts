import type { Lang } from './i18n';

export type DriverRole = 'racer' | 'spectator' | 'judge';

export interface Vec2 {
  x: number;
  z: number;
}

export interface Gate2D {
  index: number;
  kind: 'start_finish' | 'checkpoint' | 'sector' | 'finish';
  name: string;
  a: Vec2;
  b: Vec2;
  normal: Vec2;
}

export interface TrackConfig {
  schema_version: number;
  id: string;
  name: string;
  game: 'ATS' | 'ETS2';
  mode: 'drag' | 'circuit';
  laps: number;
  start_type: 'auto_rollout' | 'standing' | 'rolling';
  start_zone?: {
    center: Vec2;
    radius_m: number;
    trigger_speed_mps: number;
  } | null;
  gates: Gate2D[];
  regulations: {
    require_trailer: boolean;
    min_cargo_mass_kg?: number | null;
    max_cargo_mass_kg?: number | null;
    max_damage_pct: number;
    allow_f7_repair: boolean;
    teleport_threshold_m: number;
  };
}

export interface DragMetrics {
  total_ms: number;
  reaction_ms?: number | null;
  zero_to_100_kph_ms?: number | null;
  zero_to_60_mph_ms?: number | null;
  zero_to_100_mph_ms?: number | null;
  sixty_ft_ms?: number | null;
  eighth_mile_ms?: number | null;
  eighth_mile_trap_kph?: number | null;
  quarter_mile_ms?: number | null;
  quarter_mile_trap_kph?: number | null;
  half_mile_ms?: number | null;
  half_mile_trap_kph?: number | null;
  km_1_ms?: number | null;
  km_1_trap_kph?: number | null;
  roll_60_100_kph_ms?: number | null;
  roll_40_80_mph_ms?: number | null;
  roll_100_200_kph_ms?: number | null;
  roll_60_130_mph_ms?: number | null;
  brake_100_0_kph_ms?: number | null;
  brake_100_0_kph_m?: number | null;
  brake_60_0_mph_ms?: number | null;
  brake_60_0_mph_m?: number | null;
  max_speed_kph: number;
  elevation_delta_m: number;
}

export type FalseStartPolicy =
  | { mode: 'warn_only' }
  | { mode: 'time_penalty'; seconds: number }
  | { mode: 'dsq' }
  | { mode: 'auto_restart' };

export interface DriverInfo {
  driver_id: string;
  name: string;
  truck_label: string;
  ready: boolean;
  status: string;
  spectator: boolean;
  role?: DriverRole;
  false_start?: boolean;
  penalty_ms?: number;
  selected_for_race?: boolean;
  speed_kph?: number;
  gear?: number;
  elapsed_ms?: number;
  in_start_zone?: boolean;
}

export interface StandingEntry {
  position: number;
  driver_id: string;
  name: string;
  status: string;
  lap: number;
  gate_idx: number;
  dist_to_next_m: number;
  speed_kph: number;
  gap_to_leader_ms?: number | null;
  interval_ms?: number | null;
  last_lap_ms?: number | null;
  best_lap_ms?: number | null;
  valid: boolean;
  pos_x?: number;
  pos_z?: number;
  heading_rad?: number;
  gear?: number;
  false_start?: boolean;
  penalty_ms?: number;
  elapsed_ms?: number;
}

export interface GateSplitRecord {
  driver_id: string;
  driver_name: string;
  lap: number;
  gate_idx: number;
  gate_name: string;
  race_time_ms: number;
  split_ms: number;
  speed_kph: number;
  gear: number;
}

export interface TrailPoint {
  x: number;
  z: number;
  speed_kph: number;
  gear?: number;
  rpm_pct?: number;
  throttle_pct?: number;
  brake_pct?: number;
}

export interface FinalEntry {
  position: number;
  driver_id: string;
  name: string;
  vehicle_name?: string | null;
  status: string;
  total_ms?: number | null;
  best_lap_ms?: number | null;
  drag_metrics?: DragMetrics | null;
  valid: boolean;
  invalid_reasons?: string[];
  trail?: TrailPoint[];
  false_start?: boolean;
  penalty_ms?: number;
  best_sectors_ms?: Array<number | null>;
}

export interface WidgetRect {
  x: number;
  y: number;
  visible: boolean;
}

export interface HudWidgetLayout {
  speedometer: WidgetRect;
  minimap: WidgetRect;
  standings: WidgetRect;
  lights: WidgetRect;
  speed_board: WidgetRect;
}

export type ObsWidgetKind =
  | 'speedometer'
  | 'standings'
  | 'speed_board'
  | 'lights'
  | 'drag_metrics'
  | 'race_header';

export interface ObsWidgetItem {
  id: string;
  kind: ObsWidgetKind;
  x: number;
  y: number;
  scale: number;
  visible: boolean;
}

export interface ObsOverlayLayout {
  canvas_width: number;
  canvas_height: number;
  opacity: number;
  widgets: ObsWidgetItem[];
}

export interface AppSettings {
  speed_unit: 'auto' | 'kph' | 'mph';
  vps_server_url: string;
  driver_name: string;
  truck_label: string;
  room_code: string;
  github_repo: string;
  hud_scale: number;
  hud_opacity: number;
  hud_blur?: boolean;
  hud_compact?: boolean;
  minimap_rotate?: boolean;
  hud_shift_lights?: boolean;
  client_id?: string;
  auto_hide_hud: boolean;
  sound_enabled: boolean;
  sound_volume: number;
  lights_style: 'f1' | 'drag_tree';
  hotkey_hud: string;
  hotkey_toggle_hud: string;
  hotkey_gate: string;
  hotkey_lights: string;
  hotkey_reset: string;
  discord_webhook: string;
  language: 'auto' | 'ru' | 'en';
  hud_software_render?: boolean;
}

export interface RaceHistoryRecord {
  id: number;
  room_code: string;
  track_id: string;
  track_name: string;
  finished_at: string;
  results: FinalEntry[];
}

export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  has_update: boolean;
  download_url?: string | null;
  release_notes: string;
  html_url: string;
}

export interface HudSnapshot {
  connected_telemetry: boolean;
  source_name: string;
  game: string;
  speed_kph: number;
  rpm: number;
  rpm_max: number;
  gear: number;
  pos_x: number;
  pos_y: number;
  pos_z: number;
  heading_rad: number;
  cargo_mass_kg: number;
  wear_pct: number;
  race_state: string;
  elapsed_ms: number;
  current_lap: number;
  total_laps: number;
  best_lap_ms?: number | null;
  theoretical_best_ms?: number | null;
  best_sectors_ms?: Array<number | null>;
  last_sector_ms?: number | null;
  last_delta_ms?: number | null;
  last_sector_pb: boolean;
  drag_metrics?: DragMetrics | null;
  lights_active: number; // 0..5 red lights, 6 = GREEN!
  false_start: boolean;
  last_violation?: string | null;
  standings: StandingEntry[];
  room_code?: string | null;
  room_phase: string;
  room_has_password: boolean;
  host_id?: string | null;
  my_driver_id?: string | null;
  is_host: boolean;
  spectator_mode: boolean;
  my_role?: DriverRole;
  is_judge?: boolean;
  speed_unit: 'auto' | 'kph' | 'mph';
  language?: 'auto' | 'ru' | 'en';
  kicked_message?: string | null;
  drivers: DriverInfo[];
  track_name?: string | null;
  track_mode?: string | null;
  overlay_edit_mode: boolean;
  rtt_ms: number;
  recorder_active: boolean;
  recorder_gate_count: number;
  map_gates: Gate2D[];
  map_start_zone?: {
    center: Vec2;
    radius_m: number;
    trigger_speed_mps: number;
  } | null;
  gate_splits: GateSplitRecord[];
  final_results: FinalEntry[];
  widget_layout: HudWidgetLayout;
  obs_layout?: ObsOverlayLayout;
  hud_scale: number;
  hud_opacity: number;
  hud_blur?: boolean;
  hud_compact?: boolean;
  minimap_rotate?: boolean;
  hud_shift_lights?: boolean;
  auto_hide_hud: boolean;
  game_window_focused: boolean;
  sound_enabled: boolean;
  sound_volume?: number;
  lights_style?: 'f1' | 'drag_tree' | string;
  sound_event_seq: number;
  sound_event_kind: string;
  detected_vehicle?: string | null;
  ghost_delta_ms?: number | null;
  ghost_pos_x?: number | null;
  ghost_pos_z?: number | null;
  custom_ghost_label?: string | null;
  free_dragy_target_m?: number;
  free_dragy_dist_m?: number;
  p2p_invite_code?: string | null;
  ws_reconnecting?: boolean;
  false_start_policy?: FalseStartPolicy;
  dnf_timeout_sec?: number;
  my_selected_for_race?: boolean;
  announcement_text?: string | null;
  announcement_kind?: string;
  announcement_seq?: number;
  announcement_progress?: number;
  server_error_msg?: string | null;
  server_error_seq?: number;
}

export interface GameInstallStatus {
  game: 'ATS' | 'ETS2';
  game_dir: string | null;
  plugins_dir: string | null;
  dll_installed: boolean;
  dll_path: string | null;
  source: 'manual' | 'registry' | 'steam_vdf' | 'not_found';
}

export function formatRaceState(state?: string | null, lang: Lang = 'ru'): string {
  if (!state) return lang === 'ru' ? 'ГОТОВ' : 'READY';
  switch (state.toLowerCase()) {
    case 'idle':
      return lang === 'ru' ? 'ГОТОВ' : 'READY';
    case 'waitingforstartline':
      return lang === 'ru' ? 'ЖДЁТ СТАРТ' : 'WAIT START';
    case 'countdown':
      return lang === 'ru' ? 'СВЕТОФОР' : 'COUNTDOWN';
    case 'staged':
      return 'STAGED';
    case 'racing':
    case 'running':
      return lang === 'ru' ? 'ЗАЕЗД' : 'RACING';
    case 'finished':
      return lang === 'ru' ? 'ФИНИШ' : 'FINISHED';
    default:
      return state.toUpperCase();
  }
}

export function formatSpeed(
  speedKph: number | null | undefined,
  game: string | null | undefined,
  unitPref?: 'auto' | 'kph' | 'mph' | string | null,
): { value: number; unit: string; isMph: boolean } {
  const kph = speedKph ?? 0;
  const isMph =
    unitPref === 'mph'
      ? true
      : unitPref === 'kph'
        ? false
        : (game ?? '').toUpperCase() === 'ATS';
  return {
    value: isMph ? kph * 0.621371 : kph,
    unit: isMph ? 'MPH' : 'KM/H',
    isMph,
  };
}

export function formatMs(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms)) return '--.--';
  const sign = ms < 0 ? '-' : '';
  const abs = Math.abs(Math.round(ms));
  const mins = Math.floor(abs / 60000);
  const secs = Math.floor((abs % 60000) / 1000);
  const millis = abs % 1000;
  if (mins > 0) {
    return `${sign}${mins}:${String(secs).padStart(2, '0')}.${String(millis).padStart(3, '0')}`;
  }
  return `${sign}${secs}.${String(millis).padStart(3, '0')}`;
}
