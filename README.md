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
It has a Rust (axum) backend and a React 19 frontend, ships as small signed containers, and by default runs with no internet route of its own,
behind Tailscale, Pangolin or Cloudflare.

- **Live dashboard**: SoC, range, charging, climate, locks, TPMS and location, streamed from TeslaMate's MQTT
- **Time to go**: when the charge will finish, and the ETA and arrival SoC while navigating
- **Charging costs and statistics**: cost per session, location and month, cost/kWh, AC vs DC, charger efficiency
- **Drive statistics**: efficiency vs temperature and speed, and route detail with speed, power and elevation
- **Energy heat map**: H3 hexagons showing where the most energy was used, for all drives or the ones you pick
- **Geofence editor**: draw and resize geofences, set pricing, preview the impact, and recalculate past costs

**[Try the live demo](https://apertureev.github.io/aperture/)**: the whole app running in your browser on a year of
realistic sample data (a fictional driver in Austin, TX: commutes to UT, errands, Supercharger road trips). Nothing
leaves your browser, and a reload starts it over.

See [PLAN.md](PLAN.md) for the architecture and [docs/API.md](docs/API.md) for the API contract.

## Deploy (next to TeslaMate)

The default deployment is hardened. The Aperture container holds your API keys and is **offline**: it has no
route to the internet. Outbound traffic goes only through `aperture-egress`, a separate proxy that passes
end-to-end-encrypted TLS tunnels to the hosts in a read-only allowlist, so it never sees keys or payloads. Inbound,
Tailscale, Pangolin or Cloudflare reaches only the web UI, after you sign in. No host ports are published.

```sh
git clone https://github.com/ApertureEV/aperture.git && cd aperture/deploy/compose
cp .env.example .env && cp ../../egress-proxy/allowlist.example.toml allowlist.toml
mkdir -p state tiles secrets && sudo chown 65532:65532 state && $EDITOR .env allowlist.toml
docker run --rm ghcr.io/apertureev/aperture keygen > secrets/master.key && chmod 600 secrets/master.key && sudo chown 65532:65532 secrets/master.key
docker compose -f compose.yml -f compose.tailscale.yml up -d     # or compose.pangolin.yml / compose.cloudflare.yml
```

Then, in your TeslaMate folder, copy `deploy/compose/teslamate.override.yml` in as `docker-compose.override.yml`,
create Aperture's least-privilege DB role from [`deploy/sql/aperture-role.sql`](deploy/sql/aperture-role.sql), and
run `docker compose up -d`. Full steps, allowlist trimming and the lockdown checks:
[`deploy/compose/README.md`](deploy/compose/README.md).

- **Access methods:** Tailscale (tailnet only), Pangolin or Cloudflare Tunnel + Access (browser SSO). One overlay
  file each; see [`docs/ACCESS.md`](docs/ACCESS.md).
- **Basic install:** [`deploy/basic/`](deploy/basic/README.md) is a single container plus a Tailscale sidecar with
  no egress proxy. It is **less isolated**: only the in-code guard limits what Aperture contacts.
- **Security:** [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md) (what is protected, from whom, and what isn't),
  [`docs/NETWORK.md`](docs/NETWORK.md) (the egress policy) and [`docs/SECRETS.md`](docs/SECRETS.md) (keys, `_FILE`
  variables and encryption at rest).
- **Master key:** `secrets/master.key` (above) encrypts the keys you save in Settings, Ion history and stored Tesla
  charging data. Back it up **separately** from `state/`; if it is lost, re-enter your keys. Rotate it with
  `aperture rekey` ([docs/SECRETS.md](docs/SECRETS.md#rotating-the-master-key)). Without it Aperture still runs, but
  keys can only come from environment variables or `_FILE`.

### Charging prices from DCFC Tracker (optional)
When a DC fast-charging session has no price from TeslaMate or a geofence, Aperture can look up the station's price
with the [DCFC Tracker API](https://dcfctracker.com/developers) (Pro plan, bring your own key) and either suggest it
for you to confirm or apply it automatically. Only the backend contacts `dcfctracker.com`, and only once a key is set.

- **Key in Settings (needs the master key):** paste it under Settings → Charging prices. It is written encrypted
  to `$APERTURE_STATE_DIR/secrets.age` (default `/data/state`, mounted from `deploy/compose/state`) with mode 0600
  and loaded immediately. **This folder holds secrets:** it is gitignored; back it up privately. The container user
  (uid 65532) must be able to write it: `mkdir -p state && sudo chown 65532:65532 state`.
- **Key via environment:** `APERTURE_DCFC_API_KEY_FILE=/run/secrets/<name>` (preferred) or
  `APERTURE_DCFC_API_KEY=dcfc_…` takes precedence and is shown read-only in Settings.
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
Put it at `deploy/compose/tiles/basemap.pmtiles`. Without it, maps still draw routes, hexes and geofences on a
plain background.

## Development
```sh
# frontend only, on mock data (the Austin demo dataset in web/src/mocks/datasets/)
cd web && pnpm install && pnpm dev:mock

# optional: the demo's street basemap for the mock maps (Austin z11-14 + central Texas z0-10, ~31 MB;
# same bboxes as .github/workflows/demo.yml; pmtiles CLI 1.29+ for `merge`)
B=https://build.protomaps.com/20260811.pmtiles
pmtiles extract $B region.pmtiles --bbox=-99.2,29.0,-94.9,33.1 --maxzoom=10
pmtiles extract $B metro.pmtiles --bbox=-98.05,30.05,-97.40,30.65 --minzoom=11 --maxzoom=14
pmtiles merge region.pmtiles metro.pmtiles basemap.pmtiles
APERTURE_DEV_PMTILES=$PWD/basemap.pmtiles pnpm dev:mock

# the Pages demo build and its smoke test (every route, tab and demo control at 1440 and 390 px)
pnpm build:demo && pnpm smoke:demo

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
| `ghcr.io/apertureev/aperture-egress` | Allowlist-only egress proxy of the default deployment |

Every release lists image digests and the egress policy fingerprint. Pin a version in `.env` (`APERTURE_VERSION`),
or a digest (`image: ghcr.io/apertureev/aperture:<version>@sha256:<digest>`). Verify before running:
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
