# Aperture API v1 — contract

The single source of truth for `backend/` and `web/`. Change it here first.

## Conventions
- Base path `/api/v1`. JSON, `snake_case` keys. Timestamps are ISO-8601 UTC strings (`"2026-11-30T14:00:00Z"`).
- **All units are metric** (km, km/h, °C, kWh, kW, Wh/km, bar). The client converts for display.
- Money is a plain number in the configured currency (`AppSettings.currency`). Unknown cost → `null`.
- Errors: HTTP 4xx/5xx with body `{ "error": { "code": string, "message": string, "auth_mode"?: AuthMode } }`
  (`auth_mode` is present on every 401).
- Pagination: `?limit=` (default 50, max 500) and `?cursor=` (opaque). Response `{ items, next_cursor: string|null }`.
- Date filters: `?from=` / `?to=` (ISO-8601, both optional, inclusive/exclusive).
- Mutating requests (`POST/PUT/PATCH/DELETE`) must send header `X-Aperture: 1` (CSRF guard); otherwise 403.
- Auth failure → 401 `{error:{code:"unauthorized", message, auth_mode}}`. See "Auth & SSO proxies" below for
  how the UI must react to each `auth_mode`.

## Types (TypeScript notation)

```ts
type ISO = string;

interface Health {
  status: "ok" | "degraded"; db: boolean; mqtt: boolean; teslamate_schema_version: string | null; version: string;
  egress: EgressStatus;
  car_control: CarControlStatus; car_control_reason: CarControlReason | null /* null when enabled */;
}
// docs/NETWORK.md. external: public hosts Aperture may contact right now (e.g. "dcfctracker.com");
// internal_allowed: internal clients are limited to private Docker-network addresses (always true);
// internal: active internal purposes ("notifications" | "teslamate_api" | "ai_local"); tailnet: APERTURE_EGRESS_ALLOW_TAILNET.
// ai_provider: the AI provider selected in settings; ai_host: its host ("local" for the internal provider).
// fingerprint: sha256 build fingerprint of the egress policy; compare with the release notes.
interface EgressStatus {
  external: string[]; internal_allowed: boolean; internal: string[]; tailnet: boolean;
  ai_provider: "anthropic" | "openai" | "gemini" | "local" | null; ai_host: string | null; fingerprint: string;
}

type AuthMode = "tailscale" | "password" | "none" | "cloudflare_access" | "pangolin" | "proxy_header";
interface Me {
  user: string | null;          // email (cloudflare_access), Remote-Email or Remote-User (pangolin), "admin" (password)
  auth_mode: AuthMode;
  logout_url: string | null;    // navigate here to end the SSO session; "/cdn-cgi/access/logout" for cloudflare_access,
                                // APERTURE_LOGOUT_URL if configured, else null
}

interface Settings {
  teslamate: { unit_of_length: "km" | "mi"; unit_of_temperature: "C" | "F"; preferred_range: "ideal" | "rated"; language: string };
  app: AppSettings;
  car_control: CarControlStatus; car_control_reason: CarControlReason | null;
  car_commands: CarCommandName[] /* allowlisted commands; [] when disabled */;
}
interface AppSettings { currency: string /* ISO 4217, default "USD" */; heatmap_default_resolution: number /* 6..11, default 9 */; theme: "system" | "dark" | "light" /* default "light" */ }

interface Car {
  id: number; name: string | null; model: string | null; trim_badging: string | null;
  vin: string | null; efficiency: number | null /* kWh/km from cars.efficiency */;
  exterior_color: string | null; wheel_type: string | null;
  free_supercharging: boolean;
  battery_capacity_kwh: number | null; // estimate: from recent charges, (energy_added / ΔSoC%) × 100, median of last 20 with ΔSoC ≥ 20; else null
}

// Departure planner ("Time to go"), stored in aperture.settings under key `departure:{car_id}`
interface DeparturePlan {
  car_id: number; enabled: boolean;
  time: string /* "HH:MM" local to `timezone` */; days: number[] /* 0=Sun..6=Sat; empty = next occurrence only */;
  timezone: string /* IANA, sent by the browser */; target_soc: number | null /* null = use charge_limit_soc */;
  precondition: boolean /* "Precondition before departure"; default false; only acted on when car control is enabled */;
  charge_ready: boolean /* "Start charging so it's ready" (off-peak charging, done by departure); default false */;
}
// precondition/charge_ready are optional in the PUT body (default false). Saving the plan never sends a command:
// the UI then asks for confirmation and sends `set_scheduled_departure` through the command endpoint.
// Readiness is computed client-side from LiveState + Car.battery_capacity_kwh:
// kwh_needed = max(0, target - battery_level)/100 × capacity; eta = now + kwh_needed / charger_power (or time_to_full_charge when target == limit)

// Live state — every field nullable; populated from MQTT topics teslamate/cars/{id}/{field}
interface LiveState {
  car_id: number; updated_at: ISO | null;
  display_name: string | null;
  state: "online" | "asleep" | "offline" | "driving" | "charging" | "updating" | "suspended" | string | null;
  since: ISO | null; healthy: boolean | null; version: string | null;
  update_available: boolean | null; update_version: string | null;
  latitude: number | null; longitude: number | null; heading: number | null; elevation: number | null;
  geofence: string | null; shift_state: string | null; speed: number | null; power: number | null;
  odometer: number | null;
  battery_level: number | null; usable_battery_level: number | null;
  est_battery_range_km: number | null; rated_battery_range_km: number | null; ideal_battery_range_km: number | null;
  plugged_in: boolean | null; charge_port_door_open: boolean | null;
  charge_energy_added: number | null; charge_limit_soc: number | null;
  charger_power: number | null; charger_voltage: number | null; charger_actual_current: number | null; charger_phases: number | null;
  charge_current_request: number | null; charge_current_request_max: number | null;
  time_to_full_charge: number | null /* hours */; scheduled_charging_start_time: ISO | null;
  locked: boolean | null; sentry_mode: boolean | null; windows_open: boolean | null; doors_open: boolean | null;
  trunk_open: boolean | null; frunk_open: boolean | null; is_user_present: boolean | null;
  is_climate_on: boolean | null; is_preconditioning: boolean | null; inside_temp: number | null; outside_temp: number | null;
  tpms_pressure_fl: number | null; tpms_pressure_fr: number | null; tpms_pressure_rl: number | null; tpms_pressure_rr: number | null;
  active_route_destination: string | null; active_route_minutes_to_arrival: number | null;
  active_route_miles_to_arrival: number | null /* TeslaMate publishes miles; backend ALSO sets km below */;
  active_route_km_to_arrival: number | null;
  active_route_energy_at_arrival: number | null /* % SoC */; active_route_traffic_minutes_delay: number | null;
}

interface CarSummary {
  car_id: number; odometer_km: number | null;
  lifetime: { distance_km: number; drives: number; energy_used_kwh: number; charges: number; energy_added_kwh: number; cost: number | null; efficiency_wh_km: number | null };
  last_30d: { distance_km: number; drives: number; energy_added_kwh: number; cost: number | null; efficiency_wh_km: number | null };
  last_drive: DriveSummary | null; last_charge: ChargeSummary | null;
}

interface Place { address: string | null; geofence_id: number | null; geofence_name: string | null; latitude: number | null; longitude: number | null }

interface DriveSummary {
  id: number; car_id: number; start_date: ISO; end_date: ISO | null; duration_min: number | null;
  start: Place; end: Place;
  distance_km: number | null; speed_max: number | null; power_max: number | null; power_min: number | null;
  start_battery_level: number | null; end_battery_level: number | null;
  start_range_km: number | null; end_range_km: number | null /* preferred_range */;
  energy_kwh: number | null /* (start_range - end_range) × car.efficiency */;
  efficiency_wh_km: number | null; outside_temp_avg: number | null; inside_temp_avg: number | null;
  ascent: number | null; descent: number | null;
}
// Path sample: [lat, lon, unix_ms, speed_kmh|null, power_kw|null, elevation_m|null, battery_level|null]
type PathPoint = [number, number, number, number | null, number | null, number | null, number | null];
interface DriveDetail extends DriveSummary { path: PathPoint[] /* downsampled to ≤ 2000 pts */ }

interface ChargeSummary {
  id: number; car_id: number; start_date: ISO; end_date: ISO | null; duration_min: number | null;
  place: Place; kind: "ac" | "dc" | null; fast_charger_brand: string | null;
  energy_added_kwh: number | null; energy_used_kwh: number | null; charger_efficiency: number | null /* added/used 0..1 */;
  start_battery_level: number | null; end_battery_level: number | null;
  start_range_km: number | null; end_range_km: number | null;
  power_max_kw: number | null; outside_temp_avg: number | null;
  cost: number | null; cost_per_kwh: number | null;
  cost_source: CostSource | null /* null when cost is null */;
  price_suggestion: PriceSuggestionBrief | null /* DCFC Tracker suggestion, any status */;
}
// "teslamate": stored by TeslaMate (incl. free Supercharging) or imported; "geofence": the session's geofence has a tariff;
// "manual": edited via PATCH /charges/:id; "dcfc": applied from a DCFC Tracker suggestion (accepted or auto).
// manual/dcfc only while the stored cost still equals the value written.
type CostSource = "teslamate" | "geofence" | "manual" | "dcfc";
// Charge sample: [unix_ms, battery_level, charger_power_kw, charger_voltage, charger_actual_current, outside_temp]
type ChargePoint = [number, number | null, number | null, number | null, number | null, number | null];
interface ChargeDetail extends ChargeSummary { samples: ChargePoint[] }

type Bucket = "day" | "week" | "month" | "year";

interface DriveStats {
  totals: { drives: number; distance_km: number; duration_min: number; energy_kwh: number; efficiency_wh_km: number | null; speed_max: number | null; avg_speed_kmh: number | null };
  buckets: { start: ISO; drives: number; distance_km: number; duration_min: number; energy_kwh: number; efficiency_wh_km: number | null }[];
  efficiency_by_temp: { temp_c: number /* bucket floor, 5°C steps */; efficiency_wh_km: number; distance_km: number }[];
  efficiency_by_speed: { speed_kmh: number /* 10 km/h steps, by drive avg speed */; efficiency_wh_km: number; distance_km: number }[];
}

interface ChargeStats {
  totals: { sessions: number; energy_added_kwh: number; energy_used_kwh: number; cost: number | null; avg_cost_per_kwh: number | null; charger_efficiency: number | null; duration_min: number; ac_kwh: number; dc_kwh: number; free_kwh: number };
  buckets: { start: ISO; sessions: number; energy_added_kwh: number; cost: number | null; ac_kwh: number; dc_kwh: number }[];
  by_location: { geofence_id: number | null; name: string /* geofence name or address */; sessions: number; energy_added_kwh: number; cost: number | null; cost_per_kwh: number | null }[]; // top 15 by energy
  soc_start_histogram: { soc: number /* 10% steps */; count: number }[];
  soc_end_histogram: { soc: number; count: number }[];
}

interface Geofence {
  id: number; name: string; latitude: number; longitude: number; radius: number /* m */;
  billing_type: "per_kwh" | "per_minute"; cost_per_unit: number | null; session_fee: number | null;
  inserted_at: ISO; updated_at: ISO;
  stats: { charges: number; drives_start: number; drives_end: number };
}
interface GeofenceInput { name: string; latitude: number; longitude: number; radius: number; billing_type: "per_kwh" | "per_minute"; cost_per_unit: number | null; session_fee: number | null }
interface GeofenceImpact { // preview of what saving would change
  charges_matched: number; drives_start_matched: number; drives_end_matched: number;
  overlaps: { id: number; name: string }[];
  charges_cost_recalculable: number; // charges inside the fence
}
interface RecalcResult { dry_run: boolean; charges_updated: number; total_cost_before: number | null; total_cost_after: number | null; sample: { charge_id: number; before: number | null; after: number | null }[] }

interface HeatCell { h3: string; kwh: number /* consumed, >0 only */; regen_kwh: number; km: number; wh_per_km: number | null; samples: number }
interface Heatmap { resolution: number; metric: "energy" | "efficiency"; cells: HeatCell[]; max_kwh: number; max_wh_per_km: number | null; drives: number; bounds: [number, number, number, number] | null /* [minLon,minLat,maxLon,maxLat] */ }

interface MapConfig { pmtiles_url: string | null /* e.g. "/tiles/basemap.pmtiles" */; attribution: string | null }

type LiveEvent = { type: "state"; car_id: number; state: LiveState } // full snapshot each time (simple, small)

// ---- DCFC Tracker price fallback (PLAN.md §5b). Prices are USD.
type SuggestionStatus = "pending" | "accepted" | "rejected" | "auto" | "undone";
interface PriceSuggestionBrief { cost: number; rate: number; unit: "kWh" | "minute"; station_name: string; network: string | null; status: SuggestionStatus }
interface PriceSuggestion {
  charge_id: number; station_id: string; station_name: string; network: string | null;
  station_url: string | null /* https://dcfctracker.com/… only; for attribution links */;
  distance_m: number /* session position → station, ≤ 150 */;
  unit: "kWh" | "minute"; rate: number /* USD per unit */; session_fee: number | null; cost: number /* USD, 2 decimals */;
  currency: "USD"; member_rate: boolean /* Tesla member (vehicle) rate used */;
  price_basis: "history" | "current" /* priceHistory snapshot before the session, or current pricing */;
  price_captured_at: ISO | null; applied_cost: number | null /* value written to the session (accepted/auto) */;
  status: SuggestionStatus; created_at: ISO; updated_at: ISO;
}
interface DcfcSettings {
  enabled: boolean; mode: "suggest" | "auto"; effective_mode: "suggest" | "auto" /* auto only when currency is USD */;
  use_member_rate: boolean; currency: string; auto_available: boolean /* currency == "USD" */;
  key: {
    configured: boolean; source: "env" | "settings" | null; last4: string | null /* never the key itself */;
    writable: boolean /* state dir writable: keys can be saved from Settings */; state_dir: string;
  };
}
// PUT body (all optional): { enabled, mode, use_member_rate, api_key /* write-only */, clear_key: true }
interface DcfcTestResult { ok: true; plan: string; limit: number; used: number; remaining: number; resets_at: ISO | null }
interface DcfcRunResult { processed: number; suggested: number; auto_applied: number; unmatched: number; errors: number }
interface DcfcStatus {
  enabled: boolean; configured: boolean; running: boolean;
  last_sync: ISO | null; last_result: DcfcRunResult | null; last_error: string | null;
  pending: number /* suggestions waiting for accept/reject */;
  quota: { limit: number | null; remaining: number | null; reset_at: ISO | null; plan: string | null; updated_at: ISO | null } | null;
}
```

// ---- Car control (optional, off by default; see "Car control" below)
type CarControlStatus = "enabled" | "disabled";
type CarControlReason = "disabled by environment" | "not compiled in";
type CarCommandName =
  | "wake_up" | "charge_start" | "charge_stop" | "set_charge_limit" | "set_charging_amps"
  | "charge_port_door_open" | "charge_port_door_close" | "auto_conditioning_start" | "auto_conditioning_stop"
  | "set_temps" | "door_lock" | "door_unlock" | "honk_horn" | "flash_lights" | "set_scheduled_departure";
// Typed params per command (any other command takes no params; extra keys are rejected with 400):
//   set_charge_limit        { percent: 50..100 }
//   set_charging_amps       { charging_amps: 1..48 }
//   set_temps               { driver_temp: 15..28 (°C), passenger_temp?: 15..28 (defaults to driver_temp) }
//   set_scheduled_departure { enable: boolean, departure_time: 0..1439 (minutes after local midnight),
//                             preconditioning_enabled: boolean, off_peak_charging_enabled: boolean }
interface CarCommandRequest { confirm: true; params?: Record<string, number | boolean> }
interface CommandResult {
  id: number /* audit log id */; car_id: number; command: CarCommandName;
  ok: boolean /* the car accepted it (Tesla `response.result`) */; reason: string | null /* car/Tesla reason when !ok */;
  at: ISO;
}
interface CommandLogEntry {
  id: number; at: ISO; car_id: number; user: string | null; via: "ui" | string /* later: "agent" for applied AI proposals */;
  command: CarCommandName; params: Record<string, number | boolean>;
  result: "ok" | "failed" | "error" | "pending"; detail: string | null /* reason or error code */; duration_ms: number | null;
}

## Endpoints

| Method | Path | Returns | Notes |
|---|---|---|---|
| GET | `/api/v1/health` | `Health` | no auth |
| GET | `/api/v1/auth/me` | `Me` | |
| POST | `/api/v1/auth/login` | `Me` | body `{password}`; only in `password` mode; no auth, still requires `X-Aperture` |
| POST | `/api/v1/auth/logout` | 204 | clears the password-mode cookie; in SSO modes the UI then navigates to `Me.logout_url` |
| GET | `/api/v1/settings` | `Settings` | |
| PUT | `/api/v1/settings` | `Settings` | body `Partial<AppSettings>` |
| GET | `/api/v1/map/config` | `MapConfig` | |
| GET | `/api/v1/cars` | `Car[]` | |
| GET | `/api/v1/cars/:id/state` | `LiveState` | MQTT cache; falls back to latest DB position/state |
| GET | `/api/v1/cars/:id/summary` | `CarSummary` | |
| GET | `/api/v1/cars/:id/departure` | `DeparturePlan` | defaults `{enabled:false,time:"08:00",days:[1,2,3,4,5],timezone:"UTC",target_soc:null}` |
| PUT | `/api/v1/cars/:id/departure` | `DeparturePlan` | body `DeparturePlan` minus `car_id`; validate time/days/soc 1..100 |
| GET | `/api/v1/stream` | SSE | `event: state`, `data: LiveEvent`; 15 s keep-alive comments; `Cache-Control: no-cache`, `X-Accel-Buffering: no`, never compressed |
| GET | `/api/v1/cars/:id/drives` | `Page<DriveSummary>` | `from,to,limit,cursor,geofence_id` newest first |
| GET | `/api/v1/cars/:id/drives/stats` | `DriveStats` | `from,to,bucket` (default `month`) |
| GET | `/api/v1/drives/:id` | `DriveDetail` | |
| GET | `/api/v1/cars/:id/charges` | `Page<ChargeSummary>` | `from,to,limit,cursor,geofence_id,kind` |
| GET | `/api/v1/cars/:id/charges/stats` | `ChargeStats` | `from,to,bucket` |
| GET | `/api/v1/charges/:id` | `ChargeDetail` | |
| PATCH | `/api/v1/charges/:id` | `ChargeSummary` | body `{cost: number|null}`; marks `cost_source: "manual"` |
| GET | `/api/v1/charges/:id/price-suggestion` | `PriceSuggestion` | 404 when none |
| POST | `/api/v1/charges/:id/price-suggestion/accept` | `PriceSuggestion` | writes `cost` only if still NULL (else 409 `cost_already_set`); from pending/rejected/undone |
| POST | `/api/v1/charges/:id/price-suggestion/reject` | `PriceSuggestion` | from pending/undone; never writes `cost` |
| POST | `/api/v1/charges/:id/price-suggestion/undo` | `PriceSuggestion` | accepted/auto → `cost = NULL` only if it still equals `applied_cost` (else 409 `cost_changed`) |
| GET | `/api/v1/integrations/dcfc` | `DcfcSettings` | never contains the key |
| PUT | `/api/v1/integrations/dcfc` | `DcfcSettings` | body see `DcfcSettings`; key → `$APERTURE_STATE_DIR/secrets.env`; 409 `state_not_writable` / `key_set_via_env` |
| POST | `/api/v1/integrations/dcfc/test` | `DcfcTestResult` | `GET /usage` upstream (not counted); 400 `dcfc_not_configured` / `dcfc_invalid_key` / `dcfc_plan_required`, 429 `dcfc_rate_limited`, 502 `dcfc_unavailable` |
| GET | `/api/v1/integrations/dcfc/status` | `DcfcStatus` | |
| POST | `/api/v1/integrations/dcfc/sync` | 202 `DcfcStatus` | starts a run now (new sessions + retries) in the background |
| GET | `/api/v1/geofences` | `Geofence[]` | |
| POST | `/api/v1/geofences` | `Geofence` | body `GeofenceInput`; assigns geofence to drives/charges whose position is inside and which have none |
| PUT | `/api/v1/geofences/:id` | `Geofence` | body `GeofenceInput`; reassigns membership (clears rows no longer inside, sets rows now inside & unassigned) |
| DELETE | `/api/v1/geofences/:id` | 204 | nulls references first (same as TeslaMate) |
| POST | `/api/v1/geofences/impact` | `GeofenceImpact` | body `GeofenceInput & {id?: number}`; read-only preview |
| POST | `/api/v1/geofences/:id/recalculate-costs` | `RecalcResult` | body `{dry_run: boolean, only_empty: boolean}` |
| POST | `/api/v1/cars/:id/commands/:command` | `CommandResult` | **only registered when car control is enabled** (else 404). Body `CarCommandRequest`. See "Car control" |
| GET | `/api/v1/commands/log` | `CommandLogEntry[]` | newest first, `?limit=` (default 50, max 500), `?car_id=`; only registered when car control is enabled |
| GET | `/api/v1/cars/:id/heatmap` | `Heatmap` | `from,to,drive_ids=1,2,3,resolution (6..11),metric` |
| GET | `/tiles/:name.pmtiles` | bytes | Range requests; name must match `[a-z0-9_-]+` |
| GET | `/*` | SPA | `index.html` fallback for client routes |

## Implementation notes (backend, binding)
- `POST /geofences` returns **201**.
- Geofence PUT/DELETE: rows that leave a fence are moved to the nearest *other* containing geofence, else set to NULL (TeslaMate's own behaviour).
- Free supercharging applies when the session's `fast_charger_type` starts with `Tesla` and `car_settings.free_supercharging` is on.
- Error codes: `unauthorized` (401, also for users outside the allowlist), `csrf` (403), `bad_request` (400, e.g. login when not in password mode), `too_many_requests` (429 login throttle), `not_found` (404), `egress_blocked` (400: a saved notification/webhook/TeslaMateApi URL is not an allowed private Docker-network address, see docs/NETWORK.md).
- Outbound HTTP (backend only) goes through `backend/src/egress.rs`. External: `dcfctracker.com`, the selected AI provider (`api.anthropic.com` | `api.openai.com` | `generativelanguage.googleapis.com`; no custom base URL), `<team>.cloudflareaccess.com`, HTTPS:443 only, each only when its feature is configured. The `local` AI provider is internal. Internal (ntfy/webhook, TeslaMateApi): RFC 1918 / `fd00::/8` only (plus `100.64.0.0/10` with `APERTURE_EGRESS_ALLOW_TAILNET=1`). URLs that users save for internal services are checked with `egress::validate_internal_url` before they are stored.
- In password mode `Me.user` is `"admin"`.
- The SPA's static assets are served without auth; `/api/*` (except `health` and `auth/login`) and `/tiles/*` require it.
- TeslaMate ≥ 2.x publishes navigation as a JSON `active_route` topic; the backend parses it into the flat `active_route_*` fields.
- Env: `APERTURE_NO_MIGRATE=1` skips creating the `aperture` schema (in-memory settings). `APERTURE_ALLOW_NON_LOOPBACK=1` is required for tailscale auth on a non-loopback bind (`none` always needs loopback).
  `cloudflare_access`, `pangolin` and `proxy_header` bind non-loopback by design and are protected as described below.
- Cache headers: `/api/*` → `no-store` (SSE: `no-cache`); `index.html` / SPA fallback → `no-store`;
  hashed `/assets/*` → `public, max-age=31536000, immutable`; `/tiles/*` → `private, max-age=3600, no-transform`
  (Range-served, never compressed, never stored by shared caches).
- DCFC Tracker (PLAN.md §5b):
  - Key: env `APERTURE_DCFC_API_KEY` (source `env`, read-only in the UI) beats `$APERTURE_STATE_DIR/secrets.env`
    (default `/data/state`; source `settings`). The file is a strict `KEY=VALUE` overlay, written atomically with mode 0600,
    reloaded on save (no restart). The key is never stored in the database, returned, or logged; keys must match `dcfc_[A-Za-z0-9_-]+`.
  - Only the backend calls `https://dcfctracker.com/api/v1`, and only when a key is configured; the CSP stays `'self'`.
  - Matching: DC sessions (fast charger, or no AC phases) with `cost IS NULL`, finished, and no priced geofence. `GET /stations`
    with a ±400 m bbox around the session (position rounded to 0.001°; cached 24 h), keep stations ≤ 150 m (haversine), rank by
    distance (30 m buckets), then network ≈ `fast_charger_brand`/`fast_charger_type`, then `maxPowerKw ≥ peak`; `GET /stations/{id}`
    (cached 24 h) for the best ≤ 3 candidates until one has a price.
  - Price: newest `priceHistory` snapshot captured ≤ session start (connector match preferred), else current `pricing` with the
    time-of-use `schedule` evaluated per minute of the session in the site `timeZone` (time-weighted), else `flatRate`, else the
    station's `pricePerKwh`. Member track/snapshots only when `use_member_rate` and the network is Tesla.
    Cost = rate × max(energy_used, energy_added) (kWh) or rate × duration_min (minute), + `sessionFee`, rounded to cents.
  - Auto mode writes `charging_processes.cost` in the same transaction as the suggestion, only if still NULL. Auto requires
    currency USD; otherwise suggestions only.
  - Background job: every 15 min when enabled and configured (≤ 25 sessions/run, sequential, single in-flight request, stops when
    < 100 requests remain today), nightly retry (03:00 UTC) of sessions that found no price (≤ 5 attempts). 429 honours `Retry-After`.

## Car control (TeslaMateApi, optional)

Aperture is **read-only by default**. Sending commands to the car needs both layers switched on:

1. **Compile time:** Cargo feature `car-control` (off by default). The default image has no command code at all.
   `docker build .` → read-only image; `docker build --build-arg APERTURE_FEATURES=car-control .` → control-capable image.
2. **Run time:** env `APERTURE_CAR_CONTROL=on` (default `off`; accepts `on|off|true|false|1|0`).

When either layer is off: the command routes are not registered (404 like any unknown `/api` path), no TeslaMateApi
client is built, `TESLAMATEAPI_URL` / `TESLAMATEAPI_TOKEN` / `APERTURE_CAR_COMMANDS` are never read, and `Health` /
`Settings` report `car_control: "disabled"` with `car_control_reason` `"disabled by environment"` or `"not compiled in"`
(`APERTURE_CAR_CONTROL=on` in a read-only image logs a warning and stays disabled). Startup logs one line either way.

When enabled:
- Env: `TESLAMATEAPI_URL` (e.g. `http://teslamateapi:8080`, required, `http(s)://`), `TESLAMATEAPI_TOKEN` (TeslaMateApi's
  `API_TOKEN`, required, sent as `Authorization: Bearer`; never logged or returned), optional `APERTURE_CAR_COMMANDS`
  (comma list of `CarCommandName`; narrows the allowlist, unknown names refuse startup; default = all of them),
  optional `APERTURE_CAR_COMMAND_TIMEOUT_SECS` (default 15, 1..120).
- Egress (docs/NETWORK.md): TeslaMateApi is an **internal** service. Calls go only through
  `egress::internal(Purpose::TeslaMateApi)` (private Docker-network addresses only, enforced in the DNS resolver at
  connect time; no redirects, no proxies). At startup `TESLAMATEAPI_URL` is validated with
  `egress::validate_internal_url`: if it does not resolve to an allowed private address, Aperture refuses to start
  ("car control refused"). The resolver re-checks every address again at connect time.
- Upstream (TeslaMateApi v1.25): `POST {TESLAMATEAPI_URL}/api/v1/cars/:id/command/:command` with the Tesla JSON body, and
  `POST /api/v1/cars/:id/wake_up`. TeslaMateApi itself must have `ENABLE_COMMANDS=true` and allow the commands
  (`COMMANDS_WAKE`, `COMMANDS_CHARGING`, `COMMANDS_CLIMATE`, `COMMANDS_DOORS`, `COMMANDS_ALERT`, or `COMMANDS_ALL`).
- Safety, enforced in order: `X-Aperture: 1` (403 `csrf`) → known command (404 `unknown_command`) → allowlist
  (403 `command_not_allowed`) → body `confirm: true` (400 `confirmation_required`) → typed params (400 `bad_request`)
  → car exists (404) → at most one command per car per 3 s (429 `rate_limited`, `Retry-After`) → audit row written
  (`aperture.command_log`, `pending`) → TeslaMateApi call → audit row updated.
- Results: 200 `CommandResult` when the request reached Tesla (`ok: false` + `reason` when the car refused, e.g. asleep);
  502 `teslamateapi_unauthorized` (TeslaMateApi 401: wrong token **or** the command is not in its `COMMANDS_*` allowlist),
  502 `teslamateapi_commands_disabled` (TeslaMateApi 403: `ENABLE_COMMANDS` is not true), 502 `teslamateapi_error`
  (other failures), 502 `egress_blocked` (address not allowed by the egress policy), 504 `teslamateapi_timeout`.
- Audit: `aperture.command_log(id, at, car_id, user_name, via, command, params, result, detail, duration_ms)`; in memory
  (last 500) when the database is not writable. Every attempt that passed validation is logged, including failures.
- UI: shows no controls at all unless `Settings.car_control === "enabled"`, and only allowlisted commands. Every command
  opens a confirmation sheet; `door_unlock` and `charge_port_door_open` need a second confirmation.
- Service API (for the AI agent, later): `CarControl::execute(car_id, CarCommand, ConfirmedBy)` in `backend/src/control`.
  An agent may only *propose* a command; it is executed when the user presses Apply, with `ConfirmedBy { user, via }`.

## Auth & SSO proxies

| `auth_mode` | Who authenticates | How Aperture verifies | `logout_url` |
|---|---|---|---|
| `tailscale` | tailnet identity | `Tailscale-User-Login` from `tailscale serve`, loopback bind only | `null` |
| `password` | Aperture | argon2 password → signed cookie | `null` (use `POST /auth/logout`) |
| `none` | nobody (dev) | loopback bind only | `null` |
| `cloudflare_access` | Cloudflare Access SSO | RS256 JWT from `Cf-Access-Jwt-Assertion` (or the `CF_Authorization` cookie), verified on **every** request against the team JWKS: `aud` ∋ `APERTURE_CF_AUD`, `iss` = `https://$APERTURE_CF_TEAM_DOMAIN`, `exp`/`nbf` ±30 s, `type` = `app`, `email` required. `Cf-Access-Authenticated-User-Email` is ignored. | `/cdn-cgi/access/logout` |
| `pangolin` | Pangolin SSO | `Remote-Email` (else `Remote-User`) **only** if the TCP peer is in `APERTURE_TRUSTED_PROXIES` and/or the shared-secret header matches `APERTURE_PROXY_SECRET` (constant-time). At least one is required or Aperture refuses to start. | `APERTURE_LOGOUT_URL` or `null` |
| `proxy_header` | any SSO proxy | like `pangolin`, identity header from `APERTURE_PROXY_USER_HEADER` | `APERTURE_LOGOUT_URL` or `null` |

All modes honour `APERTURE_ALLOWED_USERS` (case-insensitive; a user outside it gets 401). Env reference:
`APERTURE_CF_TEAM_DOMAIN` (`your-team.cloudflareaccess.com`), `APERTURE_CF_AUD` (Application AUD tag),
`APERTURE_TRUSTED_PROXIES` (comma-separated CIDRs, matched against the socket peer, never `X-Forwarded-For`),
`APERTURE_PROXY_SECRET` (≥ 32 chars), `APERTURE_PROXY_SECRET_HEADER` (default `X-Aperture-Proxy-Secret`),
`APERTURE_PROXY_USER_HEADER` (comma-separated, first non-empty wins), `APERTURE_LOGOUT_URL` (path or `https://` URL).
Setup guides: [`docs/ACCESS.md`](ACCESS.md).

**UI behaviour (binding for `web/`):**
- Show the password form **only** when `auth_mode === "password"`. In `cloudflare_access` / `pangolin` /
  `proxy_header` there is no Aperture login: the user already signed in at the proxy.
- A 401 whose `error.auth_mode` is an SSO mode means the proxy session expired: show a non-blocking banner
  "Your session expired — Reload" (Cloudflare: "Your Cloudflare session expired"), where Reload does a full
  `location.reload()` so the proxy can run its sign-in redirect. Pause polling / SSE until then.
- Behind Cloudflare an expired session can also surface as a **network error** instead of a 401: Access answers
  the XHR with a cross-origin redirect to `<team>.cloudflareaccess.com`, which `fetch` reports as a `TypeError`
  (and `EventSource` as an error). When `auth_mode === "cloudflare_access"`, treat a same-origin `/api` fetch
  `TypeError` or a repeated SSE error followed by a failing `GET /auth/me` the same way (banner + reload).
- Sign out: `POST /api/v1/auth/logout` (with `X-Aperture: 1`), then, if `Me.logout_url` is non-null,
  `window.location.assign(logout_url)`. Hide "Sign out" when `auth_mode` is `tailscale`/`none`, or when it is
  `pangolin`/`proxy_header` with `logout_url === null`.
- Cloudflare logout ends the Access session for **all** apps of that team, not just Aperture; the UI may say so.
