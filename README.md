<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/lockup-white.svg">
    <img src="brand/lockup.svg" alt="Aperture" height="64">
  </picture>
</p>

<p align="center">
  <a href="https://apertureev.github.io/aperture/"><img alt="Live demo" src="https://img.shields.io/badge/Live_demo-try_it_in_your_browser-0071e3"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/ApertureEV/aperture"><img alt="OpenSSF Scorecard" src="https://api.scorecard.dev/projects/github.com/ApertureEV/aperture/badge"></a>
</p>

# Aperture

A modern, self-hosted UI for [TeslaMate](https://github.com/teslamate-org/teslamate).
It has a Rust (axum) backend and a React 19 frontend, ships as one small container, runs fully offline, and is meant to be reached
over Tailscale.

- **Live dashboard**: SoC, range, charging, climate, locks, TPMS and location, streamed from TeslaMate's MQTT
- **Time to go**: when the charge will finish, and the ETA and arrival SoC while navigating
- **Charging costs and statistics**: cost per session, location and month, cost/kWh, AC vs DC, charger efficiency
- **Drive statistics**: efficiency vs temperature and speed, and route detail with speed, power and elevation
- **Energy heat map**: H3 hexagons showing where the most energy was used, for all drives or the ones you pick
- **Geofence editor**: draw and resize geofences, set pricing, preview the impact, and recalculate past costs

**[Try the live demo](https://apertureev.github.io/aperture/)**: the whole app running in your browser on sample data
(a demo car in San Francisco). Nothing leaves your browser, and a reload starts it over.

See [PLAN.md](PLAN.md) for the architecture and [docs/API.md](docs/API.md) for the API contract.

## Deploy (next to TeslaMate)

1. Clone this repo into your TeslaMate folder as `./aperture`.
2. Create the least-privilege DB role:
   ```sh
   docker compose exec -T database psql -U teslamate teslamate \
     -v pw="'a-strong-password'" < aperture/deploy/sql/aperture-role.sql
   ```
3. Copy the two services from `deploy/docker-compose.example.yml` into your `docker-compose.yml`.
   Use `build: ./aperture` for the `aperture` service. Put the Tailscale serve config at
   `./aperture/tailscale/serve.json` (copy it from `deploy/tailscale/serve.json`). Then set `TS_AUTHKEY` and
   `APERTURE_DB_PASS` in `.env`.
4. `docker compose up -d --build aperture aperture-ts`, then open `https://aperture.<tailnet>.ts.net`.

No ports are published on the host. Aperture listens on `127.0.0.1` inside the Tailscale sidecar's
network namespace, so the tailnet is the only way in. With `APERTURE_AUTH=tailscale`, the user comes from
the `Tailscale-User-Login` header that `tailscale serve` adds. You can restrict access with `APERTURE_ALLOWED_USERS`.

Prefer a browser-only setup with single sign-on? Aperture also runs behind **Pangolin** (`APERTURE_AUTH=pangolin`)
or **Cloudflare Tunnel + Access** (`APERTURE_AUTH=cloudflare_access`). You sign in once at the proxy and land on the
dashboard. See [`docs/ACCESS.md`](docs/ACCESS.md) and `deploy/pangolin/` or `deploy/cloudflare/`.

Want the network to enforce the egress policy too, even against a modified Aperture? [`deploy/hardened/`](deploy/hardened/README.md)
puts Aperture on a Docker network with no internet route, behind `aperture-egress`, a small allowlist-only CONNECT
proxy ([`egress-proxy/`](egress-proxy/)). It works with all three access modes.

### Charging prices from DCFC Tracker (optional)
When a DC fast-charging session has no price from TeslaMate or a geofence, Aperture can look up the station's price
with the [DCFC Tracker API](https://dcfctracker.com/developers) (Pro plan, bring your own key) and either suggest it
for you to confirm or apply it automatically. Only the backend contacts `dcfctracker.com`, and only once a key is set.

- **Key in Settings (no extra setup):** paste it under Settings → Charging prices. It is written to
  `$APERTURE_STATE_DIR/secrets.env` (default `/data/state`, mounted from `./aperture/state`) with mode 0600 and
  loaded immediately. **This folder holds secrets:** it is gitignored; back it up privately. The container user
  (uid 65532) must be able to write it: `mkdir -p aperture/state && sudo chown 65532:65532 aperture/state`.
- **Key via environment:** `APERTURE_DCFC_API_KEY=dcfc_…` takes precedence and is shown read-only in Settings.
- The key is never stored in the database, never returned by the API and never logged.

### Car control through TeslaMateApi (optional, off by default)
Aperture is **read-only** out of the box: it reads TeslaMate's database and MQTT and has no way to send anything
to the car. Car commands (charge start/stop, charge limit and amps, charge port, climate, lock/unlock, wake,
honk/flash, scheduled departure) are available through
[TeslaMateApi](https://github.com/tobiasehlert/teslamateapi), behind **two** independent switches:

| Layer | Off (default) | On |
|---|---|---|
| Image (compile time) | `docker build .` → no command code in the binary at all | `docker build --build-arg APERTURE_FEATURES=car-control .` (or `cargo build --features car-control`) |
| Environment (run time) | `APERTURE_CAR_CONTROL` unset or `off` | `APERTURE_CAR_CONTROL=on` + `TESLAMATEAPI_URL=http://teslamateapi:8080` + `TESLAMATEAPI_TOKEN=<API_TOKEN>` |

If either layer is off, the command endpoints don't exist (404), no TeslaMateApi client is created, the
TeslaMateApi variables are not even read, and Settings shows "Read-only mode". To guarantee a container can
never control the car, run the default image and leave `APERTURE_CAR_CONTROL` unset.

When on: TeslaMateApi needs `ENABLE_COMMANDS=true` plus its own allowlist (`COMMANDS_CHARGING`, `COMMANDS_CLIMATE`,
`COMMANDS_DOORS`, `COMMANDS_WAKE`, `COMMANDS_ALERT`). `APERTURE_CAR_COMMANDS=charge_start,charge_stop,…` narrows
Aperture's side further. Every command needs a confirmation in the UI (unlock and opening the charge port need two),
is rate-limited to one per car every 3 s, and is recorded in `aperture.command_log` (visible in Settings).
`TESLAMATEAPI_URL` must be a service on your private Docker network (egress policy, see `docs/NETWORK.md`);
Aperture refuses to start car control if it points at a public address.

### Offline maps (optional)
The app never contacts the internet except the APIs of features you turn on, from the backend only: `dcfctracker.com`
when you configure a DCFC key, and Cloudflare's key endpoint in `cloudflare_access` mode. Notifications and
TeslaMateApi can only reach services on your private Docker network. See [docs/NETWORK.md](docs/NETWORK.md). For a street basemap, download a regional extract with the
[Protomaps CLI](https://docs.protomaps.com/pmtiles/cli), for example
`pmtiles extract https://build.protomaps.com/<date>.pmtiles basemap.pmtiles --bbox=<your area>`.
Put it at `./aperture/tiles/basemap.pmtiles`. Without it, maps still draw routes, hexes and geofences on a
plain background.

## Development
```sh
# frontend only, on mock data
cd web && pnpm install && VITE_MOCK=1 pnpm dev

# backend against a throwaway seeded Postgres
cd backend && scripts/test-db.sh up
APERTURE_AUTH=none DATABASE_URL=postgres://... cargo run
```

## Images
Tagged releases publish signed multi-arch images (amd64 + arm64) to GHCR:

| Image | Purpose |
|---|---|
| `ghcr.io/apertureev/aperture` | Default, **read-only** build (no car-command code) |
| `ghcr.io/apertureev/aperture-car-control` | Includes car commands (still off until `APERTURE_CAR_CONTROL=on`) |
| `ghcr.io/apertureev/aperture-egress` | Allowlist-only egress proxy for the hardened topology |

Every release lists image digests and the egress policy fingerprint. Verify before running:
```sh
cosign verify ghcr.io/apertureev/aperture:<version> \
  --certificate-identity-regexp '^https://github.com/ApertureEV/aperture/.github/workflows/release.yml@refs/tags/v' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```
Each image also carries a SLSA build provenance attestation (which workflow, commit and runner built it).
Verify it with the GitHub CLI:
```sh
gh attestation verify oci://ghcr.io/apertureev/aperture:<version> --repo ApertureEV/aperture
```
Security policy and how to report a vulnerability: [SECURITY.md](SECURITY.md).

Documentation: https://github.com/ApertureEV/docs
