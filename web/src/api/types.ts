// Mirrors docs/API.md exactly. Do not diverge — change the contract first.
export type ISO = string

export interface Health {
  status: 'ok' | 'degraded'
  db: boolean
  mqtt: boolean
  teslamate_schema_version: string | null
  version: string
  car_control: CarControlStatus
  /** null when enabled */
  car_control_reason: CarControlReason | null
}

export type AuthMode = 'tailscale' | 'password' | 'none' | 'cloudflare_access' | 'pangolin' | 'proxy_header'

export interface Me {
  /** email (cloudflare_access), Remote-Email/Remote-User (pangolin), "admin" (password) */
  user: string | null
  auth_mode: AuthMode
  /** navigate here after POST /auth/logout to end the SSO session; null when there is none */
  logout_url: string | null
}

export interface Settings {
  teslamate: {
    unit_of_length: 'km' | 'mi'
    unit_of_temperature: 'C' | 'F'
    preferred_range: 'ideal' | 'rated'
    language: string
  }
  car_control: CarControlStatus
  car_control_reason: CarControlReason | null
  /** allowlisted commands; [] when disabled */
  car_commands: CarCommandName[]
  app: AppSettings
}
export interface AppSettings {
  currency: string
  heatmap_default_resolution: number
  theme: 'system' | 'dark' | 'light'
}

export interface Car {
  id: number
  name: string | null
  model: string | null
  trim_badging: string | null
  vin: string | null
  efficiency: number | null
  exterior_color: string | null
  wheel_type: string | null
  free_supercharging: boolean
  /** estimate from recent charges; null when unknown */
  battery_capacity_kwh: number | null
}

/** Departure planner ("Time to go"). */
export interface DeparturePlan {
  car_id: number
  enabled: boolean
  /** "HH:MM" local to `timezone` */
  time: string
  /** 0=Sun..6=Sat; empty = next occurrence only */
  days: number[]
  /** IANA zone, sent by the browser */
  timezone: string
  /** null = use charge_limit_soc */
  target_soc: number | null
  /** "Precondition before departure" (sent to the car only via a confirmed command) */
  precondition: boolean
  /** "Start charging so it's ready" (off-peak charging finished by departure) */
  charge_ready: boolean
}
export type DeparturePlanInput = Omit<DeparturePlan, 'car_id'>

// ---- Car control (optional TeslaMateApi; off by default)
export type CarControlStatus = 'enabled' | 'disabled'
export type CarControlReason = 'disabled by environment' | 'not compiled in'
export type CarCommandName =
  | 'wake_up'
  | 'charge_start'
  | 'charge_stop'
  | 'set_charge_limit'
  | 'set_charging_amps'
  | 'charge_port_door_open'
  | 'charge_port_door_close'
  | 'auto_conditioning_start'
  | 'auto_conditioning_stop'
  | 'set_temps'
  | 'door_lock'
  | 'door_unlock'
  | 'honk_horn'
  | 'flash_lights'
  | 'set_scheduled_departure'
export type CommandParams = Record<string, number | boolean>
export interface CarCommandRequest {
  confirm: true
  params?: CommandParams
}
export interface CommandResult {
  /** audit log id */
  id: number
  car_id: number
  command: CarCommandName
  ok: boolean
  reason: string | null
  at: ISO
}
export interface CommandLogEntry {
  id: number
  at: ISO
  car_id: number
  user: string | null
  via: 'ui' | (string & {})
  command: CarCommandName
  params: CommandParams
  result: 'ok' | 'failed' | 'error' | 'pending'
  detail: string | null
  duration_ms: number | null
}

export interface LiveState {
  car_id: number
  updated_at: ISO | null
  display_name: string | null
  state: 'online' | 'asleep' | 'offline' | 'driving' | 'charging' | 'updating' | 'suspended' | (string & {}) | null
  since: ISO | null
  healthy: boolean | null
  version: string | null
  update_available: boolean | null
  update_version: string | null
  latitude: number | null
  longitude: number | null
  heading: number | null
  elevation: number | null
  geofence: string | null
  shift_state: string | null
  speed: number | null
  power: number | null
  odometer: number | null
  battery_level: number | null
  usable_battery_level: number | null
  est_battery_range_km: number | null
  rated_battery_range_km: number | null
  ideal_battery_range_km: number | null
  plugged_in: boolean | null
  charge_port_door_open: boolean | null
  charge_energy_added: number | null
  charge_limit_soc: number | null
  charger_power: number | null
  charger_voltage: number | null
  charger_actual_current: number | null
  charger_phases: number | null
  charge_current_request: number | null
  charge_current_request_max: number | null
  time_to_full_charge: number | null
  scheduled_charging_start_time: ISO | null
  locked: boolean | null
  sentry_mode: boolean | null
  windows_open: boolean | null
  doors_open: boolean | null
  trunk_open: boolean | null
  frunk_open: boolean | null
  is_user_present: boolean | null
  is_climate_on: boolean | null
  is_preconditioning: boolean | null
  inside_temp: number | null
  outside_temp: number | null
  tpms_pressure_fl: number | null
  tpms_pressure_fr: number | null
  tpms_pressure_rl: number | null
  tpms_pressure_rr: number | null
  active_route_destination: string | null
  active_route_minutes_to_arrival: number | null
  active_route_miles_to_arrival: number | null
  active_route_km_to_arrival: number | null
  active_route_energy_at_arrival: number | null
  active_route_traffic_minutes_delay: number | null
}

export interface CarSummary {
  car_id: number
  odometer_km: number | null
  lifetime: {
    distance_km: number
    drives: number
    energy_used_kwh: number
    charges: number
    energy_added_kwh: number
    cost: number | null
    efficiency_wh_km: number | null
  }
  last_30d: {
    distance_km: number
    drives: number
    energy_added_kwh: number
    cost: number | null
    efficiency_wh_km: number | null
  }
  last_drive: DriveSummary | null
  last_charge: ChargeSummary | null
}

export interface Place {
  address: string | null
  geofence_id: number | null
  geofence_name: string | null
  latitude: number | null
  longitude: number | null
}

export interface DriveSummary {
  id: number
  car_id: number
  start_date: ISO
  end_date: ISO | null
  duration_min: number | null
  start: Place
  end: Place
  distance_km: number | null
  speed_max: number | null
  power_max: number | null
  power_min: number | null
  start_battery_level: number | null
  end_battery_level: number | null
  start_range_km: number | null
  end_range_km: number | null
  energy_kwh: number | null
  efficiency_wh_km: number | null
  outside_temp_avg: number | null
  inside_temp_avg: number | null
  ascent: number | null
  descent: number | null
}
/** [lat, lon, unix_ms, speed_kmh|null, power_kw|null, elevation_m|null, battery_level|null] */
export type PathPoint = [number, number, number, number | null, number | null, number | null, number | null]
export interface DriveDetail extends DriveSummary {
  path: PathPoint[]
}

export interface ChargeSummary {
  id: number
  car_id: number
  start_date: ISO
  end_date: ISO | null
  duration_min: number | null
  place: Place
  kind: 'ac' | 'dc' | null
  fast_charger_brand: string | null
  energy_added_kwh: number | null
  energy_used_kwh: number | null
  charger_efficiency: number | null
  start_battery_level: number | null
  end_battery_level: number | null
  start_range_km: number | null
  end_range_km: number | null
  power_max_kw: number | null
  outside_temp_avg: number | null
  cost: number | null
  cost_per_kwh: number | null
  /** where `cost` came from; null when there is no cost */
  cost_source: CostSource | null
  /** DCFC Tracker price suggestion (any status), if one exists */
  price_suggestion: PriceSuggestionBrief | null
}
export type CostSource = 'teslamate' | 'geofence' | 'manual' | 'dcfc'
/** [unix_ms, battery_level, charger_power_kw, charger_voltage, charger_actual_current, outside_temp] */
export type ChargePoint = [number, number | null, number | null, number | null, number | null, number | null]
export interface ChargeDetail extends ChargeSummary {
  samples: ChargePoint[]
}

export type Bucket = 'day' | 'week' | 'month' | 'year'

export interface DriveStats {
  totals: {
    drives: number
    distance_km: number
    duration_min: number
    energy_kwh: number
    efficiency_wh_km: number | null
    speed_max: number | null
    avg_speed_kmh: number | null
  }
  buckets: {
    start: ISO
    drives: number
    distance_km: number
    duration_min: number
    energy_kwh: number
    efficiency_wh_km: number | null
  }[]
  efficiency_by_temp: { temp_c: number; efficiency_wh_km: number; distance_km: number }[]
  efficiency_by_speed: { speed_kmh: number; efficiency_wh_km: number; distance_km: number }[]
}

export interface ChargeStats {
  totals: {
    sessions: number
    energy_added_kwh: number
    energy_used_kwh: number
    cost: number | null
    avg_cost_per_kwh: number | null
    charger_efficiency: number | null
    duration_min: number
    ac_kwh: number
    dc_kwh: number
    free_kwh: number
  }
  buckets: { start: ISO; sessions: number; energy_added_kwh: number; cost: number | null; ac_kwh: number; dc_kwh: number }[]
  by_location: {
    geofence_id: number | null
    name: string
    sessions: number
    energy_added_kwh: number
    cost: number | null
    cost_per_kwh: number | null
  }[]
  soc_start_histogram: { soc: number; count: number }[]
  soc_end_histogram: { soc: number; count: number }[]
}

export type BillingType = 'per_kwh' | 'per_minute'

export interface Geofence {
  id: number
  name: string
  latitude: number
  longitude: number
  radius: number
  billing_type: BillingType
  cost_per_unit: number | null
  session_fee: number | null
  inserted_at: ISO
  updated_at: ISO
  stats: { charges: number; drives_start: number; drives_end: number }
}
export interface GeofenceInput {
  name: string
  latitude: number
  longitude: number
  radius: number
  billing_type: BillingType
  cost_per_unit: number | null
  session_fee: number | null
}
export interface GeofenceImpact {
  charges_matched: number
  drives_start_matched: number
  drives_end_matched: number
  overlaps: { id: number; name: string }[]
  charges_cost_recalculable: number
}
export interface RecalcResult {
  dry_run: boolean
  charges_updated: number
  total_cost_before: number | null
  total_cost_after: number | null
  sample: { charge_id: number; before: number | null; after: number | null }[]
}

export interface HeatCell {
  h3: string
  kwh: number
  regen_kwh: number
  km: number
  wh_per_km: number | null
  samples: number
}
export type HeatMetric = 'energy' | 'efficiency'
export interface Heatmap {
  resolution: number
  metric: HeatMetric
  cells: HeatCell[]
  max_kwh: number
  max_wh_per_km: number | null
  drives: number
  /** [minLon, minLat, maxLon, maxLat] */
  bounds: [number, number, number, number] | null
}

export interface MapConfig {
  pmtiles_url: string | null
  attribution: string | null
}

export type LiveEvent = { type: 'state'; car_id: number; state: LiveState }

export interface Page<T> {
  items: T[]
  next_cursor: string | null
}

export interface ApiErrorBody {
  /** `auth_mode` is present on every 401 */
  error: { code: string; message: string; auth_mode?: AuthMode }
}

// ---------------------------------------------------------------- DCFC Tracker (prices are USD)
export type SuggestionStatus = 'pending' | 'accepted' | 'rejected' | 'auto' | 'undone'
export type PriceUnit = 'kWh' | 'minute'
export interface PriceSuggestionBrief {
  cost: number
  rate: number
  unit: PriceUnit
  station_name: string
  network: string | null
  status: SuggestionStatus
}
export interface PriceSuggestion {
  charge_id: number
  station_id: string
  station_name: string
  network: string | null
  /** https://dcfctracker.com/… only */
  station_url: string | null
  distance_m: number
  unit: PriceUnit
  rate: number
  session_fee: number | null
  cost: number
  currency: 'USD'
  member_rate: boolean
  price_basis: 'history' | 'current'
  price_captured_at: ISO | null
  applied_cost: number | null
  status: SuggestionStatus
  created_at: ISO
  updated_at: ISO
}
export type DcfcMode = 'suggest' | 'auto'
export interface DcfcSettings {
  enabled: boolean
  mode: DcfcMode
  /** auto only applies when the app currency is USD */
  effective_mode: DcfcMode
  use_member_rate: boolean
  currency: string
  auto_available: boolean
  key: {
    configured: boolean
    source: 'env' | 'settings' | null
    /** never the key itself */
    last4: string | null
    /** whether a key entered here can be saved (state dir writable) */
    writable: boolean
    state_dir: string
  }
}
export interface DcfcSettingsInput {
  enabled?: boolean
  mode?: DcfcMode
  use_member_rate?: boolean
  /** write-only */
  api_key?: string
  clear_key?: true
}
export interface DcfcTestResult {
  ok: true
  plan: string
  limit: number
  used: number
  remaining: number
  resets_at: ISO | null
}
export interface DcfcRunResult {
  processed: number
  suggested: number
  auto_applied: number
  unmatched: number
  errors: number
}
export interface DcfcStatus {
  enabled: boolean
  configured: boolean
  running: boolean
  last_sync: ISO | null
  last_result: DcfcRunResult | null
  last_error: string | null
  pending: number
  quota: { limit: number | null; remaining: number | null; reset_at: ISO | null; plan: string | null; updated_at: ISO | null } | null
}
