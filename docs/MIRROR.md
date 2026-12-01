# Data source: TeslaMateApi mirror (MyTeslaMate)

Aperture normally reads TeslaMate's own database and MQTT feed. If you don't run TeslaMate yourself, for example
because you use **MyTeslaMate**'s hosted TeslaMate, Aperture can read a **TeslaMateApi** instead and keep its own
copy of the data. Every screen works from that copy: heat maps, Insights, stats.

- Aperture never signs in to your MyTeslaMate account. It only talks to your own TeslaMateApi endpoint.
- The copy lives in `aperture-db`, Aperture's own Postgres (part of `compose.yml`), which only Aperture can reach (no
  published port). Back up its volume (`docker compose exec aperture-db pg_dump -U aperture -Fc aperture > aperture.dump`).
- It's off by default. You turn it on with `APERTURE_SOURCE=teslamateapi` and the `compose.mirror.yml` overlay.

Contract details (sync schedule, safety checks, egress rules): [API.md → Data source: TeslaMateApi
mirror](API.md#data-source-teslamateapi-mirror-myteslamate).

## MyTeslaMate

### 1. Turn on the API in MyTeslaMate

1. Sign in at [app.myteslamate.com](https://app.myteslamate.com) and open your TeslaMate **service**.
2. Enable **Connectivity: TeslaMate API & MQTT**. This is a MyTeslaMate option and may be billed by them; check
   their current pricing.
3. Choose **Basic Auth** (recommended, see below).
4. Copy three things: the **endpoint URL** (`https://<your-instance>.api.myteslamate.com`), the **login** and the
   **password** (or token).

> The exact names and placement of these options in MyTeslaMate's dashboard may change. The steps above are what
> Aperture needs; if a label differs, look for the TeslaMate API connectivity setting of your service.

**Why Basic Auth:** MyTeslaMate's gateway checks Basic Auth on every endpoint. With Bearer, the token is
TeslaMateApi's own `API_TOKEN`, which upstream TeslaMateApi doesn't check on its read endpoints: your
drives and charges would then be protected only by whatever else sits in front of the API.

### 2. Fill in the files

In `deploy/compose` (see [deploy/compose/README.md](../deploy/compose/README.md) for the base install):

```sh
cp .env.example .env && cp ../../egress-proxy/allowlist.example.toml allowlist.toml
mkdir -p state tiles secrets && sudo chown 65532:65532 state
docker run --rm ghcr.io/apertureev/aperture keygen > secrets/master.key
chmod 600 secrets/master.key && sudo chown 65532:65532 secrets/master.key

# Aperture's own database password (readable by Postgres and by Aperture only)
openssl rand -hex 32 > secrets/aperture_db_password
sudo chown 999:65532 secrets/aperture_db_password && chmod 440 secrets/aperture_db_password

# The MyTeslaMate password/token
printf '%s' '<YOUR_PASSWORD_OR_TOKEN>' > secrets/tmapi_token
sudo chown 65532:65532 secrets/tmapi_token && chmod 400 secrets/tmapi_token
```

In `.env`:

```sh
APERTURE_VERSION=<VERSION>
APERTURE_TMAPI_URL=https://your-instance.api.myteslamate.com
APERTURE_TMAPI_AUTH=basic
# APERTURE_TMAPI_USER=                       # only if your login is not "your-instance"
```

The login defaults to the first part of the host (`your-instance`). Set `APERTURE_TMAPI_USER` if MyTeslaMate gave
you a different one.

In `allowlist.toml`, keep only what you use and add your **exact** host. The proxy doesn't accept a wildcard for it:

```toml
hosts = [
  "your-instance.api.myteslamate.com",
]
```

### 3. Start

```sh
docker compose -f compose.yml -f compose.mirror.yml -f compose.tailscale.yml up -d   # or your access overlay
```

You don't need `teslamate.override.yml` or the DB role from `deploy/sql/`: there is no TeslaMate database here.

Upgrading a mirror set up with an earlier version: get the new compose files and `docker compose up -d`. The
database (`aperture-db`, its volume and `secrets/aperture_db_password`) is the same; it now comes from `compose.yml`
and is passed as `APERTURE_DB_*` (the old `DATABASE_*` names still work, with a warning in the log). You can drop
`APERTURE_DB_PASS=unused` from `.env`.
Open **Settings → Data source** to see the host, the connection, the last sync and the import progress. While
the first import runs, a thin "Importing your history…" ribbon shows at the top.

## Self-hosted TeslaMateApi

If TeslaMateApi runs in your own Docker setup, put it on `aperture_internal` so Aperture reaches it by name, and
point `APERTURE_TMAPI_URL` at it:

```sh
APERTURE_TMAPI_URL=http://teslamateapi:8080
APERTURE_TMAPI_AUTH=bearer        # TeslaMateApi's API_TOKEN goes in secrets/tmapi_token
```

- The address must be a private Docker-network address; Aperture refuses anything else. It's internal traffic,
  so it doesn't go through the egress proxy and needs no allowlist entry.
- `basic` works too if something in front of TeslaMateApi checks it; then `APERTURE_TMAPI_USER` is required.
- Remember that upstream TeslaMateApi doesn't protect its read endpoints with `API_TOKEN`: keep it off any network
  you don't trust.
- If you already run TeslaMate itself, you don't need this mode. Use the default (direct database) instead.

## What works and what doesn't

| | |
|---|---|
| Drives, charging, maps, heat maps, Insights, stats | Yes, from Aperture's copy |
| Live status (battery, charging, location) | Yes, polled from TeslaMateApi every 30 s while the app is open, otherwise every 5 min |
| Geofences, charge costs, tariffs, Tesla bills | Edits are **local only**: saved in Aperture's copy, never sent to TeslaMateApi. A later sync doesn't overwrite them |
| TPMS (tire pressure) history | No: TeslaMateApi doesn't provide it |
| Sleep and vampire-drain stats | Only for the time Aperture has been running (state changes are recorded as Aperture sees them) |
| Positions outside drives | No |
| Car commands through this TeslaMateApi | No |

**First import:** the drive and charge lists come in on the first sync. Routes and charge curves are fetched a few
at a time (at most 2 requests per second and 300 per sync, every 5 minutes), so a large history takes a while:
roughly `(drives + charges) ÷ 300 × 5 minutes`, e.g. about an hour for 3,000 drives and 800 charges. **Sync now**
in Settings runs the next batch right away. Until a drive's route arrives, it shows without a map.

**Ultra Secure Mode** blocks the MyTeslaMate host like any other external host; Settings → Data source says so and
syncing pauses.

## Supercharger bills

The mirror has what TeslaMate recorded, not what Tesla billed. For the amounts Tesla actually charged at
Superchargers, pair it with **Settings → Tesla Connection** and choose MyTeslaMate (their Fleet API subscription).
See [tesla-connection.mdx](tesla-connection.mdx). It's a separate, optional connection with its own token.
