# Hardened topology: Aperture without an internet route

`backend/src/egress.rs` limits what Aperture *chooses* to contact. This topology limits what it *can* contact, at
the Docker network level, so the policy still holds if the Aperture image or binary were modified or compromised:

- **Aperture is only on `aperture_internal`**, an `internal: true` network. Docker gives it no gateway and no NAT,
  so it has no route to the internet. Containers that are only on internal networks also get no external DNS from
  Docker's embedded resolver (Docker Engine 26 or later), so DNS can't be used as a side channel either.
- **The only way out is `aperture-egress`** ([`egress-proxy/`](../../egress-proxy/)), a small Rust HTTPS CONNECT
  proxy that is on `aperture_internal` and on `aperture_egress` (a normal network that holds nothing else). It
  tunnels only `CONNECT <host>:443` for hosts in a **read-only** allowlist file, and only when the TLS SNI equals
  that host. It resolves the host itself and refuses private, loopback, link-local, CGNAT and metadata addresses.
  It never decrypts or logs payloads. Aperture uses it via `APERTURE_EGRESS_PROXY=http://aperture-egress:3128`.
- **TeslaMate's database and mosquitto** join `aperture_internal` as well (and stay on TeslaMate's default network
  for the `teslamate` container, which needs Tesla's API). Optional ntfy, teslamateapi and a local LLM go on
  `aperture_internal` too. That traffic never goes through the proxy.
- **The access connector** (tailscale, newt or cloudflared) has its own normal network plus `aperture_internal`.

```
            internet
               ▲                                    ▲ tailnet / Pangolin / Cloudflare
     aperture_egress                          aperture_ts | aperture_newt | aperture_cf
               │                                    │
        aperture-egress (allowlist, SNI, no private IPs)   tailscale | newt | cloudflared
               │                                    │
  ─────────────┴──────── aperture_internal (internal: true) ───┴──────────────
        aperture          database          mosquitto         [ntfy] [teslamateapi] [LLM]
```

| What | Enforced by | Holds if Aperture is compromised? |
|---|---|---|
| No direct internet from Aperture | Docker: `internal: true` network, Aperture on no other network | yes |
| Only allowlisted hosts, only TLS on 443, SNI = host | `aperture-egress` + its `:ro` allowlist | yes |
| No DNS rebinding to internal hosts through the proxy | `aperture-egress` resolves and checks every answer | yes |
| Which feature may call which host, and only when enabled | `backend/src/egress.rs` | no (in-app guard) |
| Notifications / TeslaMateApi stay on the Docker network | `egress.rs` + they are only reachable on internal networks | partly: the network still has no internet |

## Files

| File | Purpose |
|---|---|
| `docker-compose.yml` | networks, `aperture-egress`, `aperture`, and `database`/`mosquitto` joining `aperture_internal` |
| `tailscale.yml` + `serve.json` | Tailscale sidecar, `tailscale serve` → `http://aperture:8080` |
| `pangolin.yml` | newt connector |
| `cloudflare.yml` | cloudflared connector |
| [`../../egress-proxy/allowlist.example.toml`](../../egress-proxy/allowlist.example.toml) | the proxy allowlist to copy and trim |

## Setup

From your TeslaMate directory (where its `docker-compose.yml` is), with this repo checked out at `./aperture/src`:

```sh
mkdir -p aperture/hardened aperture/egress aperture/state
cp aperture/src/deploy/hardened/*.yml aperture/src/deploy/hardened/serve.json aperture/hardened/
cp aperture/src/egress-proxy/allowlist.example.toml aperture/egress/allowlist.toml
$EDITOR aperture/egress/allowlist.toml        # keep only what you use (see below)
sudo chown 65532:65532 aperture/state

# Build the proxy image (or set `image:` to one you publish yourself)
docker build -t ghcr.io/apertureev/aperture-egress:latest aperture/src/egress-proxy

# Check the allowlist with the same binary (exit 0 = valid, 2 = invalid; it never starts on 2)
docker run --rm -v "$PWD/aperture/egress/allowlist.toml:/a.toml:ro" \
  ghcr.io/apertureev/aperture-egress:latest --check-config --config /a.toml

# Pick ONE mode file: tailscale.yml, pangolin.yml or cloudflare.yml
docker compose -f docker-compose.yml -f aperture/hardened/docker-compose.yml \
  -f aperture/hardened/tailscale.yml up -d
```

Remove any older `aperture` / `aperture-ts` services from your TeslaMate compose file first (the old example used
`network_mode: service:aperture-ts`, which this topology replaces). Secrets (`TS_AUTHKEY`, `APERTURE_DB_PASS`,
`NEWT_SECRET`, `TUNNEL_TOKEN`, `APERTURE_PROXY_SECRET`, ...) go in `./.env`, never in these files.

### What to put in the allowlist

| Host | Keep it when |
|---|---|
| `dcfctracker.com` | a DCFC Tracker key is configured |
| `api.anthropic.com` / `api.openai.com` / `generativelanguage.googleapis.com` | that AI provider is selected (keep only that one) |
| `your-team.cloudflareaccess.com` (or `*.cloudflareaccess.com`) | `cloudflare_access` mode only |

These must also be on Aperture's own allowlist in `backend/src/egress.rs`; the proxy is a second, independent
filter, not a way to widen it. The proxy reads the file once at startup: restart it after editing
(`docker compose restart aperture-egress`). The startup log line shows the file's `allowlist_sha256` and the
binary `version`, so you can confirm which policy is running.

### Access modes

- **Tailscale** (`tailscale.yml`): Aperture and the sidecar no longer share a network namespace. The sidecar has a
  fixed address on `aperture_internal` (`172.31.251.10`), and Aperture runs with
  `APERTURE_TRUSTED_PROXIES=172.31.251.10/32`: it accepts `Tailscale-User-Login` only when the TCP peer is the
  sidecar, and answers 401 to the same header from any other container. (`APERTURE_TRUSTED_PROXIES` is what lets
  `APERTURE_AUTH=tailscale` bind `0.0.0.0`; without it Aperture still refuses a non-loopback bind.)
- **Pangolin** (`pangolin.yml`): newt at `172.31.251.11`, trusted by address **and** the shared-secret header.
- **Cloudflare** (`cloudflare.yml`): every request carries an Access JWT that Aperture verifies. The signing keys
  are fetched from your team domain through `aperture-egress`.

If `172.31.251.0/24` collides with a network on your host, change the subnet and the fixed addresses together.

## Verify the lockdown

The images have no shell, so `docker compose exec aperture sh` can't be used. Instead, start a throwaway
`curlimages/curl` container on the same internal network; it gets exactly the network access Aperture has.

```sh
CURL="docker run --rm --network aperture_internal curlimages/curl:8.11.1 -sS -m 10"

# 1. Aperture is attached to aperture_internal only
docker inspect -f '{{range $k, $v := .NetworkSettings.Networks}}{{$k}} {{end}}' \
  "$(docker compose ps -q aperture)"
#    expected: aperture_internal

# 2. No direct internet (DNS for public names fails, and so does a raw IP)
$CURL https://example.com            # expected: "Could not resolve host"
$CURL https://1.1.1.1                # expected: timeout / "Network is unreachable"

# 3. The proxy refuses hosts that are not allowlisted
$CURL -x http://aperture-egress:3128 https://example.com
#    expected: "CONNECT tunnel failed, response 403"

# 4. ... plain HTTP, other ports, and an SNI that differs from the CONNECT host
$CURL -x http://aperture-egress:3128 http://dcfctracker.com/          # expected: 405
$CURL -x http://aperture-egress:3128 https://dcfctracker.com:8443/    # expected: CONNECT ... 403
$CURL -x http://aperture-egress:3128 --connect-to example.com:443:dcfctracker.com:443 https://example.com/
#    expected: TLS handshake fails (proxy closes: sni_mismatch)

# 5. It allows an allowlisted host
$CURL -x http://aperture-egress:3128 -o /dev/null -w '%{http_code}\n' https://dcfctracker.com/
#    expected: an HTTP status from dcfctracker.com (e.g. 200 or 30x)

# 6. The decisions, without payloads
docker compose logs aperture-egress | tail
#    ts=... event=tunnel decision=deny reason=not_allowlisted peer=172.31.251.x:5xxxx method=CONNECT host=example.com ms=0
#    ts=... event=tunnel decision=allow reason=closed peer=... method=CONNECT host=dcfctracker.com ip=... bytes_up=... bytes_down=... ms=...

# 7. Identity headers are refused from anyone but the access connector (tailscale mode)
$CURL -o /dev/null -w '%{http_code}\n' -H 'Tailscale-User-Login: you@example.com' http://aperture:8080/api/v1/auth/me
#    expected: 401
```

Also check that nothing on the host itself is reachable from the internal network: Docker still gives the bridge
an address on the host (`172.31.251.1` here). Host services that listen on all interfaces may answer there, e.g.
`$CURL http://172.31.251.1:<port>/`. Bind host services to specific interfaces or add a host firewall rule if so.

## Residual risks

- Anything on `aperture_internal` can talk to anything else on it (Docker has no per-container ACLs inside a
  network). Aperture reaches the database with its least-privilege role (`deploy/sql/aperture-role.sql`).
- The access connector and the proxy sit on both sides; keep their images pinned and updated.
- Containers get `CAP_NET_RAW` by default; the compose files drop all capabilities from Aperture and the proxy.
  Consider `cap_drop: [NET_RAW]` on the other containers on `aperture_internal` as well, so none of them can forge
  traffic from the access connector's address.
- An allowlisted host is reachable with any path and payload: the proxy limits *where*, not *what*.
- TLS Encrypted Client Hello (ECH) puts a different public name in the outer SNI; such connections are refused.
