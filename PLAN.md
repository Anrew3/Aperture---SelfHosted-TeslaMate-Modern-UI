# Aperture — Plan

A modern, self-hosted UI for [TeslaMate](https://github.com/teslamate-org/teslamate).
Rust backend, React frontend, shipped as **one small container** that joins
TeslaMate's Docker network and is reached only over Tailscale.

## 1. Goals (v1)

| # | Feature | Source of data |
|---|---------|----------------|
| F1 | **Live vehicle dashboard**: state, SoC, range, charging, climate, locks, TPMS, location, software update | TeslaMate MQTT (live) + Postgres (fallback) |
| F2 | **Time to go**: (a) a **departure planner** (time, weekdays, target SoC) with a countdown ring and a "ready by" verdict, plus (b) a live card answering "when can I leave / when do I arrive?" Shows the time until the charge reaches its limit (`time_to_full_charge`) and the scheduled charge start. While navigating, it shows the ETA, minutes to arrival, traffic delay and energy at arrival (`active_route_*`) | MQTT |
| F3 | **Charging cost**: per session, per location, per month, cost/kWh, AC vs DC, free-supercharging aware. Edit the cost of a single session | Postgres `charging_processes`, `geofences`, `car_settings` |
| F4 | **Charging statistics**: energy added vs used (charger efficiency), sessions over time, top locations, SoC start/end histogram, power curve per session | `charging_processes`, `charges` |
| F5 | **Drive statistics**: distance, duration, efficiency (Wh/km), speed, temperature vs efficiency, by day/week/month; drive list + drive detail with route, speed/power/elevation charts | `drives`, `positions` |
| F6 | **Energy heat map**: H3 hexagons coloured by kWh consumed (or Wh/km), for all drives, a date range, or selected drives | `positions` (power × Δt per segment) |
| F7 | **Geofence editor**: create, move, resize and delete geofences on a map. Set the cost per kWh or per minute and the session fee. See the impact before saving. Optionally recalculate past session costs | `geofences` (write) |

Later (v2+): vampire drain, battery degradation, software update timeline, CSV export, PWA push
notifications. Car commands through the optional TeslaMateApi are in §5c (off by default).

## 2. Key decisions

### 2.1 Talk to TeslaMate's Postgres + Mosquitto directly (not TeslaMateApi)
TeslaMate has no REST API of its own. The community *TeslaMateApi* mostly wraps the same
tables and adds car commands, which need Tesla tokens. Aperture does not need car commands in
v1, so it reads **Postgres directly** (full SQL power for stats and heat maps) and subscribes to
**TeslaMate's MQTT broker** for live state. This gives no extra moving parts and no Tesla
credentials. A TeslaMateApi adapter is used for commands only, and only when explicitly enabled (§5c).

### 2.2 Separate container on the same Docker network (not inside TeslaMate's container)
Putting it inside TeslaMate's image would break on every TeslaMate update and mix runtimes
(Elixir and Rust). A sibling service in the same `docker-compose.yml` (or attached to the
external `teslamate_default` network) reaches `database:5432` and `mosquitto:1883` by service
name and exposes nothing publicly.

### 2.3 Tailscale-only exposure
Recommended topology: a `tailscale/tailscale` sidecar. Aperture runs with
`network_mode: service:aperture-ts`, binds `127.0.0.1:8080`, and the sidecar runs
`tailscale serve` → `http://127.0.0.1:8080`. The app is then reachable **only** at
`https://aperture.<tailnet>.ts.net`, with automatic HTTPS, and has no host ports.

Auth modes (`APERTURE_AUTH`):
- `tailscale` (default): trusts `Tailscale-User-Login`, which `tailscale serve` injects. It works
  only when the socket is loopback-bound. An optional `APERTURE_ALLOWED_USERS` allowlist is supported.
- `password`: argon2id hash in `APERTURE_PASSWORD_HASH`, HMAC-signed HttpOnly SameSite=Strict cookie.
- `none`: development only. Refuses to start unless bound to loopback.
- `cloudflare_access`: Cloudflare Tunnel + Access. The Access JWT is verified on every request (RS256, JWKS cached
  with refetch on unknown `kid`). The JWKS fetch is the only outbound call for sign-in.
- `pangolin` / `proxy_header`: identity headers from an SSO proxy (Pangolin's `Remote-Email`/`Remote-User`), trusted
  only from `APERTURE_TRUSTED_PROXIES` peers and/or with a shared-secret header. See `docs/ACCESS.md`.

### 2.3b Network policy (egress guard)
"ntfy or a webhook both stay on the backend and only communicate with their appropriate other containers or other
things on that Docker network. The only outgoing internet traffic should be the DCFC API and whatever agent API the
user is using." This is enforced in `backend/src/egress.rs` (docs/NETWORK.md):
- `egress::external(Purpose)` (`DcfcTracker` → `dcfctracker.com`; `AiProvider(Anthropic | OpenAi | Gemini)` →
  `api.anthropic.com` / `api.openai.com` / `generativelanguage.googleapis.com`, only the provider selected in
  settings, no custom base URL) and `egress::cloudflare_jwks(team)` reach only their exact host, over HTTPS on
  port 443, and only at public IPs. `AiProvider(Local)` (Ollama / OpenAI-compatible) is internal only.
- `egress::internal(Purpose)` (`Notifications`, `TeslaMateApi`) reaches only RFC 1918 and `fd00::/8` addresses.
  Tailnet `100.64.0.0/10` is allowed only with `APERTURE_EGRESS_ALLOW_TAILNET=1`.
- Loopback, link-local, metadata, multicast and `0.0.0.0` are always refused. The check runs in a DNS resolver
  at connect time, redirects are off, and env proxies are ignored (`APERTURE_EGRESS_PROXY` only).
- Saved internal URLs are validated (`400 egress_blocked`). Clippy forbids building a reqwest client elsewhere.
- Integrity: `security/egress.lock` pins the sha256 of `egress.rs` and the allowlist (pre-commit + CI job
  `egress-integrity`, CODEOWNERS review). The binary embeds a build fingerprint, logs it, refuses to start on a
  mismatch, and reports it in `/api/v1/health`.
- Network enforcement (the default deployment, `deploy/compose/`; threat model in `docs/THREAT_MODEL.md`): Aperture runs on an `internal: true` Docker network with no
  internet route. Its only way out is `aperture-egress` (`egress-proxy/`, Rust, distroless): CONNECT to
  `host:443` for hosts in a read-only allowlist, SNI must equal the host, and DNS answers that point at
  private/loopback/link-local/metadata addresses are refused. The access connector (tailscale, newt, cloudflared)
  has its own network plus the internal one; in tailscale mode Aperture trusts `Tailscale-User-Login` only from
  the sidecar's address (`APERTURE_TRUSTED_PROXIES`). The proxy's files are pinned in `security/egress.lock` too.

### 2.4 Fully offline at runtime
- No CDN fonts, scripts or tiles. Everything is bundled into the binary (`rust-embed`).
- Maps use **MapLibre GL + PMTiles**. The operator drops a regional `.pmtiles` extract
  (from Protomaps) into a volume, and the backend serves it with HTTP Range support. Glyphs and
  sprites are bundled. Without a tiles file, maps fall back to a plain dark canvas with routes,
  hexes and geofences still drawn.
- Strict CSP: `default-src 'self'`, `worker-src 'self' blob:`, `img-src 'self' data: blob:`.

### 2.5 Least-privilege DB role
`deploy/sql/aperture-role.sql` creates the `aperture` role:
- `SELECT` on all TeslaMate tables
- `INSERT/UPDATE/DELETE` on `geofences`
- `UPDATE (cost, geofence_id)` on `charging_processes`
- `UPDATE (start_geofence_id, end_geofence_id)` on `drives`
- its own schema `aperture` (key/value app settings)

The backend never runs DDL against TeslaMate's schema and never touches `tokens`.

## 3. Architecture

```
 Tailnet ──HTTPS──▶ tailscale serve (sidecar) ──▶ 127.0.0.1:8080  aperture (Rust, axum)
                                                     │  ├─ /            embedded SPA (React)
                                                     │  ├─ /api/v1/*    JSON API
                                                     │  ├─ /api/v1/stream  SSE live state
                                                     │  └─ /tiles/*.pmtiles  Range-served
                                                     ├──▶ database:5432  (sqlx, pool of 5)
                                                     └──▶ mosquitto:1883 (rumqttc, teslamate/cars/+/#)
```

### Backend (`backend/`, Rust 2024 edition)
- **axum 0.8**, **tokio**, **sqlx** (postgres, *runtime* queries so builds need no DB), **rumqttc**,
  **h3o** (H3 hex index), **serde**, **tower-http** (compression, trace, CSP headers),
  **rust-embed** (SPA), **argon2**, **tracing**.
- Modules: `config`, `auth`, `db/` (one file per domain), `mqtt` (topic → `LiveState` cache in
  `Arc<RwLock<HashMap<car_id, LiveState>>>` plus a `tokio::broadcast` for SSE), `api/` (routes),
  `heatmap`, `geofence` (geofence reassignment and cost recalculation in one transaction), `static_files`, `tiles`.
- Cost logic mirrors TeslaMate: `per_kwh` → `session_fee + cost_per_unit × max(energy_used, energy_added)`.
  `per_minute` → `session_fee + cost_per_unit × duration_min`. Free supercharging means cost 0 when
  `fast_charger_brand = 'Tesla'` and `car_settings.free_supercharging`.
- Heat map: walk `positions` ordered by `(drive_id, date)`. Each consecutive pair is a segment, with
  energy = mean(power) × Δt (kWh, positive = consumed, negative = regen) and distance by haversine.
  The segment is binned into the H3 cell of its midpoint at resolution 6–11. Segments with Δt > 60 s
  or distance > 2 km are skipped (GPS gaps). This is computed in Rust with a streamed cursor, so
  memory stays bounded.
- Tests: unit tests for cost, heat-map math and MQTT parsing. Integration tests run against a
  throwaway local Postgres seeded by `backend/tests/fixtures/schema.sql` + `seed.sql`.

### Frontend (`web/`)
- **React 19 + TypeScript + Vite**, **TanStack Router** (file routes) + **TanStack Query**,
  **Tailwind CSS v4**, Radix-based primitives (shadcn-style, copied in rather than installed from a CDN),
  **ECharts** (charts), **MapLibre GL** + **pmtiles** + **deck.gl `H3HexagonLayer`** (heat map),
  **iconoir-react** icons (Iconoir, MIT), self-hosted **Inter** + **JetBrains Mono** via `@fontsource`.
- **Visual direction:** modelled on the **Ubiquiti UniFi** web UI and **Pangolin**. Light mode is pure white and dark mode pure black,
  with hairline borders, UniFi blue (`#006FFF`) as the accent, and green/amber/red reserved for status. Layout is compact and table-friendly, using Inter
  with tabular numerals. There is no car illustration: the dashboard is a status header, an SoC bar, the map and status rows.
- **Motion:** GSAP (`@gsap/react`), subtle and functional only: count-ups, charts that draw in, camera glides, hex fades, and reduced-motion support.
  Command palette (cmdk).
- **Maps:** a soft Apple-Maps-light Protomaps flavour (white land, pale water, thin white roads, sparse labels) and a black dark flavour.
  Controls are small white buttons with a hairline border.
- **Light is the default theme**; UI testing and screenshots are done in light mode. Mobile-first layout (bottom tab bar on phones, sidebar on desktop) so it
  works well as a PWA on the phone over Tailscale.
- `VITE_MOCK=1` runs the UI against an in-browser mock of the API (MSW). The UI can be built and
  demoed without TeslaMate.
- Units: the API is always metric. The UI converts using TeslaMate's `settings.unit_of_length` /
  `unit_of_temperature` and the Aperture `currency` setting.

Pages: `/` Dashboard · `/drives` (list, stats) · `/drives/$id` · `/charging` (list, stats, cost) ·
`/charging/$id` · `/map` (heat map) · `/geofences` (editor) · `/settings`.

### Packaging (`Dockerfile`, `deploy/`)
Multi-stage build: `node` builds `web/dist`, `rust` builds the binary embedding it, and the final
image is `gcr.io/distroless/cc` (non-root, read-only rootfs, about 20 MB). `deploy/compose/` is the default deployment
(hardened, one overlay per access method); `deploy/basic/` is a single container + Tailscale sidecar.

## 4. API contract
See [`docs/API.md`](docs/API.md). It is the single source of truth shared by backend and frontend.

## 5. Work breakdown

| Track | Owner | Deliverable |
|-------|-------|-------------|
| A. Backend | agent "backend" | `backend/` crate, fixtures, tests, all endpoints in API.md |
| B. Frontend | agent "frontend" | `web/` app, all pages, MSW mocks matching API.md |
| C. Packaging & security | lead | Dockerfile, compose example, DB role SQL, README, final integration |

Milestones:
1. **M1 Skeleton**: the crate and the Vite app build, `/api/v1/health`, and the SPA is served by the binary.
2. **M2 Read features**: dashboard (MQTT + SSE), drives, charging, and stats endpoints and pages.
3. **M3 Heat map**: H3 aggregation endpoint + deck.gl layer + drive picker.
4. **M4 Geofence editor**: CRUD, impact preview, cost recalculation.
5. **M5 Hardening**: auth modes, CSP, DB role, container image, docs.

## 5b. Phase 2: DCFC Tracker price fallback (after v1)
The backend stays **100% Rust**. There is no Node at runtime; Node is only used at build time to compile the SPA, and the mocks are dev-only.

[DCFC Tracker API](https://dcfctracker.com/developers) (`https://dcfctracker.com/api/v1`, `Authorization: Bearer dcfc_…`,
Pro plan, 3,000 requests per day, at most 2 concurrent) fills in a charge's price when **neither TeslaMate nor a geofence** provides one.

- **Egress: opt-in, backend only.** Only the Rust backend calls `dcfctracker.com`, and only after a key is entered
  (through `egress::external(Purpose::DcfcTracker)`, §2.3b).
  The browser and CSP stay `'self'`. The key comes from env `APERTURE_DCFC_API_KEY` or, when entered in the UI, from
  `$APERTURE_STATE_DIR/secrets.env` (a 0600 env-style file on a small state volume; never the database). It is never
  returned to the UI (only `configured`, `source` and the last 4 characters), never logged, and never in the repo.
- **Settings:** `dcfc.enabled`, `api_key` (write-only, to `secrets.env`), `dcfc.mode` = `suggest` ("Recommended, confirm price")
  | `auto` (write the cost directly), and `dcfc.use_member_rate` (the Tesla vehicle rate at Superchargers).
- **Matching** (`backend/src/dcfc/`):
  1. Take each DC session with `cost IS NULL` and no priced geofence.
  2. Search `GET /stations` with a bounding box of about ±400 m around the session position, using `connectorTypes`/`minPowerKw`.
  3. Filter by haversine distance ≤ 150 m, and rank by distance, a `network` match with `fast_charger_brand`, and `maxPowerKw` ≥ session peak.
  4. Fetch `GET /stations/{id}` and pick the `priceHistory` snapshot whose `capturedAt` is nearest **before** the session start, falling back to the current `pricing`.
  5. Resolve time-of-use with `schedule` and the site `timeZone`.
  6. Cost = rate × max(energy_used, energy_added) for `kWh`, or rate × duration for `minute`, plus `sessionFee`.
- **Storage:** `aperture.dcfc_stations` + `aperture.dcfc_searches` (24 h cache), `aperture.dcfc_attempts` (retry
  bookkeeping), and `aperture.price_suggestions(charge_id, station_id, station_name, network, distance_m, unit, rate,
  session_fee, cost, price_captured_at, status pending|accepted|rejected|auto|undone, created_at)`.
  - In `auto` mode the backend writes `charging_processes.cost`, marks the suggestion `auto`, and can undo it.
  - In `suggest` mode the UI shows a "Recommended: $x.xx, confirm" chip with the station, network and price date.
- **Quota-aware sync:** a background job runs only for new sessions plus a nightly retry, with one request at a time. It honours
  `Retry-After` and `X-RateLimit-Remaining`, uses `/usage` (which doesn't count against the quota) for the settings page, and caches stations for 24 h.
- **Prices are USD.** Auto mode is disabled unless the app currency is USD; otherwise prices are shown as a hint only.
- **Attribution:** the UI shows "Prices: DCFC Tracker". Each user brings their own key, as its terms require.
- **Endpoints (see API.md; implemented):** `GET/PUT /api/v1/integrations/dcfc`, `POST /api/v1/integrations/dcfc/test`,
  `GET /api/v1/charges/:id/price-suggestion`, `POST /api/v1/charges/:id/price-suggestion/{accept|reject}`,
  and `ChargeSummary.cost_source: "teslamate"|"geofence"|"manual"|"dcfc"|null`.

## 5c. Car control through TeslaMateApi (opt-in, two kill switches)
Owner requirement: a setting that **completely** disables car control, so the container can only read data.
- **Compile time:** all command code lives in `backend/src/control/{client,command,service,store}.rs` and
  `backend/src/api/commands.rs` behind the Cargo feature `car-control` (off by default). The Dockerfile takes
  `ARG APERTURE_FEATURES=""`; the default image is read-only.
- **Run time:** `APERTURE_CAR_CONTROL=off|on` (default off). Off (or not compiled in) → no routes, no client, the
  TeslaMateApi env vars are never read, `Health`/`Settings` say `car_control: "disabled"` + reason, startup logs it.
- **On:** `TESLAMATEAPI_URL`, `TESLAMATEAPI_TOKEN`, optional `APERTURE_CAR_COMMANDS` allowlist. Safety: `X-Aperture`,
  body `confirm: true`, typed + range-checked params, 1 command / car / 3 s, audit row in `aperture.command_log`
  before sending, double confirmation in the UI for unlock and charge-port-open.
- **Departure planner:** optional "Precondition before departure" / "Start charging so it's ready" toggles, sent as
  `set_scheduled_departure` after a confirmation; hidden unless car control is enabled.
- **AI agent hook:** `CarControl::execute(car_id, cmd, ConfirmedBy)` is the single execution path; agents may only
  propose commands that the user applies.

## 5d. Phase 2: Insights pack
Still **100% Rust** on the backend. Everything except notifications is read-only math over TeslaMate's tables, with no egress.
Each computation is a plain async service function in `backend/src/insights/` (taking `&PgPool` + inputs, returning
serialisable types), so the axum handlers and the AI agent / MCP read tools share them.

| Feature | Method |
|---|---|
| **Battery health** | Per finished charge with end SoC ≥ 50 %: rated range at 100 % = end range / SoC × 100 (last sample's `usable_battery_level` preferred), × `cars.efficiency` = capacity. Monthly medians; baseline = best of the first 3 months; health = recent 3 months / baseline |
| **Vampire drain** | Idle periods = gaps ≥ 1 h between drives/charges; range/SoC lost per day; asleep share from `states`; a 2-variable non-negative least-squares fit gives mean drain power asleep vs awake (sentry, climate) |
| **Energy breakdown** | Charged (wall) → charging losses (used − added), driving, idle asleep/awake, other |
| **Trips** | Consecutive drives with gaps < `trip_gap_hours` (default 4 h), qualifying with a DC charge or > `trip_min_km` (default 150 km); combined route (positions by `drive_id`, streamed and strided), distance, energy, cost, stops |
| **Recap** | Month report (printable) and year "Wrapped": totals, top places, longest trip/drive, most efficient drive, CO₂ and savings |
| **CO₂ & savings** | Static settings only: grid g CO₂/kWh, gas L/100 km and price per litre; gas 2.31 kg CO₂/L |
| **Notifications** | Opt-in, to one ntfy topic URL or webhook **on the private Docker network** (see below) |

**Notifications (opt-in, private network only).** A per-car state machine fed by the MQTT live state fires `charge_complete`,
`plugged_not_charging`, `unplugged_below`, `sentry_triggered` and `update_available`. Delivery is a server-side `POST`
(no redirects, no proxy, short timeouts) to **exactly** the configured URL, and only when notifications are enabled.
Owner rule: the target must be a service on the private Docker network (e.g. `http://ntfy/aperture`), never the public
internet; the only outbound internet traffic in the app is the DCFC API and the AI provider API. Public URLs are refused
at save time (400 `egress_blocked`), and the connect-time guard in `backend/src/egress.rs` re-checks resolved addresses. The URL
(an ntfy topic is a secret) and an optional bearer token are stored like the DCFC key: env `APERTURE_NOTIFY_URL` /
`APERTURE_NOTIFY_TOKEN`, or `$APERTURE_STATE_DIR/secrets.env` when entered in the UI. They are never in the database,
never returned (only the host and the token's last 4) and never logged. Settings has a "Send test" button.

UI: one **Insights** entry in the nav with sub-tabs (Battery · Energy · Trips · Wrapped · Report), so the top nav stays small.

## 5e. Ion: AI assistant, MCP server and Claude skill
**Ion** ("Ask Ion") is an in-app assistant that answers questions about the owner's TeslaMate data and proposes changes.
The backend stays **100% Rust**; the model runs at the AI provider the user selects.

- **Providers** (one `Provider` trait, `backend/src/ai/providers/`): Anthropic (default, Claude Opus 5.5 / Sonnet 5.5 /
  Haiku 5.5), OpenAI (Responses API), Google Gemini, and a **local** OpenAI-compatible server (Ollama, LM Studio) on the
  private network. Per provider: one key (`APERTURE_{ANTHROPIC,OPENAI,GEMINI,LOCAL_AI}_API_KEY`, env or `secrets.env`,
  never in the DB / UI / logs) and a model (curated list with prices, or custom text with "price unknown").
- **Egress:** only the selected provider's fixed host (`egress::external(Purpose::AiProvider(p))`; no configurable base
  URL), or the internal client for Local. Nothing while Ion is off. The MCP server is inbound only.
- **Safety: propose → the owner taps Apply.** Every write tool only stores a proposal (before/after diff). Only
  `POST /api/v1/ai/proposals/:id/apply` executes it, through the existing service functions in one transaction with an
  audit row; undo where the feature supports it. Car commands are proposals too and exist only when car control is
  compiled in and switched on; applying runs `CarControl::execute` (allowlist, rate limit, command log).
- **Agent loop:** manual tool-use loop, ≤ 12 calls per message, monthly spend cap checked before each call (per-provider
  price table), streamed to the UI over SSE. Prompt caching: static system prompt + sorted tools; volatile context (time,
  car state) in the user turn.
- **Privacy:** by default coordinates are rounded to ~1 km and addresses reduced to the city before anything reaches the
  provider; VINs and drive paths are never sent.
- **MCP:** `/mcp` (official `rmcp` SDK, Streamable HTTP) exposes the same tools to Claude Desktop / Claude Code over
  Tailscale with per-client bearer tokens (argon2 hashes). Off unless enabled. A Claude skill in
  `integrations/claude-skill/aperture/` teaches the workflows.
- **UI:** floating "Ask Ion" pill + ⌘K action → side sheet chat with tool chips and proposal cards; Settings → Ion
  (provider, key, model, effort, spend cap, location sharing) and MCP clients.

## 5f. Vehicle profile from the VIN
Who the car is, decoded **offline** from TeslaMate's `cars.vin` (`backend/src/vehicle/`).
- **Decoder** (`vin.rs`): check digit (49 CFR 565.15) and the Tesla code tables from Tesla's Part 565 VIN filings with
  NHTSA and Tesla's service manuals: WMI, model, body, restraints, battery/energy type (position 7: `E` electric, `F`
  LFP), drive unit, model year, plant. Codes not in those tables are "unknown", never guessed.
- **Spec table** (`specs.json`, compiled in, sources per row, "approx" where usable capacity is a secondary
  measurement): nominal usable kWh, chemistry, EPA range, rated Wh/km, peak DC kW, battery and drive-unit warranty,
  wheel/tyre sizes by `wheel_type`. Matched on model + model year, narrowed by VIN codes, `trim_badging`, `marketing_name`.
- **Uses**: battery health against the nominal capacity (real degradation %, estimate fallback); chemistry-aware
  charging advice (also an Ion tool); DC sessions' peak vs the rated peak; rated vs real efficiency; warranty tracker
  (delivery date from the earliest TeslaMate data, overridable in Settings); the Insights → Vehicle tab.
- **NHTSA** (opt-in, both off by default): VIN decode via vPIC (sends the VIN; cached permanently by hash) and recalls
  by make/model/year (no VIN; cached 24 h), only through `egress::external(Purpose::NhtsaVpic | NhtsaRecalls)`.
- The VIN is never logged, never sent to Ion/MCP and only ever returned masked (last 6).
- Service API for other features: `vehicle::profile(pool, car_id) -> Option<VehicleProfile>` (offline).

## 6. Public-repo secret policy (hard limit)
The repo is public. No tokens, keys, passwords, hostnames, IPs, tailnet names, VINs or real coordinates are ever
committed. These are enforced by: `CLAUDE.md` rules, `.gitignore` (env files, pmtiles, data), a gitleaks pre-commit hook
(`git config core.hooksPath .githooks`) with project rules in `.gitleaks.toml` (Tesla tokens, `tskey-`, `*.ts.net`,
100.64/10 IPs, Postgres URLs with passwords), and a CI `secret-scan` workflow. Real-instance testing uses an SSH
tunnel and credentials held outside the repo.

## 7. Risks / notes
- **Car commands** are impossible in the default build and off by default at run time (§5c).
- **Writes to TeslaMate's DB** are limited to geofences, geofence assignment and charge cost, the
  same fields TeslaMate's own UI edits. TeslaMate reads geofences from the DB on each lookup, so
  edits take effect for the next drive or charge without a restart.
- TeslaMate schema drift: queries use only long-stable columns, and `/api/v1/health` reports the
  TeslaMate migration version (`schema_migrations`).
- Heat-map accuracy depends on the `positions` sampling rate (TeslaMate streams roughly every 1–5 s while driving).
