# Network policy (egress)

Aperture talks to TeslaMate's database and MQTT broker on your Docker network. Outbound HTTP is limited to two
kinds of destination, and the limit is enforced in code by `backend/src/egress.rs`:

- **Internet:** only the APIs of features you turned on: DCFC Tracker, the AI provider you selected for the
  assistant (Ion), and Cloudflare's key endpoint in `cloudflare_access` mode.
- **Your Docker network:** notifications (ntfy or a webhook) and TeslaMateApi. These never reach the internet.

## What is allowed

| Purpose | Kind | May reach | Active when |
|---|---|---|---|
| DCFC Tracker | external | `https://dcfctracker.com` (port 443) | a DCFC API key is configured |
| AI provider: Anthropic | external | `https://api.anthropic.com` (port 443) | selected in settings |
| AI provider: OpenAI | external | `https://api.openai.com` (port 443) | selected in settings |
| AI provider: Google Gemini | external | `https://generativelanguage.googleapis.com` (port 443) | selected in settings |
| AI provider: Local (Ollama / OpenAI-compatible) | internal | private addresses on the Docker network (or tailnet with the flag) | selected in settings |
| Cloudflare Access keys | external | `https://<team>.cloudflareaccess.com` (port 443) | `APERTURE_AUTH=cloudflare_access` |
| Notifications (ntfy / webhook) | internal | private addresses on the Docker network | a notification URL is saved |
| TeslaMateApi | internal | private addresses on the Docker network | a TeslaMateApi URL is saved |

- Only the AI provider selected in settings is active. A client for any other provider can't be built, and an existing
  one stops sending when the selection changes. External providers have no configurable base URL.
- **External** clients reach only their exact host name over HTTPS on port 443, with rustls and the bundled Mozilla
  roots. That host must also resolve to a public IP address, so a DNS answer pointing at your LAN is refused.
- **Internal** clients reach only private addresses: `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16` and IPv6
  ULA `fd00::/8`. Docker service names such as `ntfy` or `teslamateapi` resolve to these, so `http://ntfy:80/topic`
  works. Public addresses are refused.
- **Always refused**, for every client:
  - loopback (`127.0.0.0/8`, `::1`)
  - link-local (`169.254.0.0/16`, `fe80::/10`)
  - cloud metadata (`169.254.169.254`, `fd00:ec2::254`, and Alibaba Cloud's metadata address)
  - multicast and broadcast
  - `0.0.0.0` and `::`
  - other reserved ranges

  IPv4-mapped IPv6 addresses are judged by their IPv4 address. For example, `::ffff:10.0.0.1` counts as private.

## How it is enforced

- **One way to build a client.** `egress::external(Purpose)`, `egress::cloudflare_jwks(team)` and
  `egress::internal(Purpose)` are the only constructors. `backend/clippy.toml` forbids `reqwest::Client::new`,
  `reqwest::Client::builder`, `reqwest::ClientBuilder::new` and `reqwest::get` everywhere else, and the crate turns
  that lint into an error.
- **Checked when connecting, not just on the URL.** Every client has its own DNS resolver. It looks up the name,
  drops every address the policy forbids, and fails if none are left. A name that resolves to an allowed address at
  save time and to `169.254.169.254` later still can't be reached.
- **URL check before sending.** Each request URL is checked for scheme, port, an exact host match (external clients)
  and IP literals, which never pass through the resolver.
- **No redirects.** A `302` is returned to the caller, never followed.
- **No proxy from the environment.** `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` are ignored (see
  `APERTURE_EGRESS_PROXY` below).
- **Timeouts and size limits.** Connections time out after 5 s, and every purpose has read and total timeouts.
  Response bodies are read through a size cap (4 MiB for JSON by default, 256 KiB for Cloudflare keys).
- **Checked when you save.** A notification, webhook or TeslaMateApi URL must parse, use `http` or `https`, and
  resolve to an allowed private address. Otherwise the save fails with `400 egress_blocked`:
  *"Notifications can only be sent to services on your private Docker network (e.g. http://ntfy:80/topic)"*.
- **Visible.** At startup Aperture logs, for example,
  `egress: external=[dcfctracker.com,api.openai.com] internal=[] ai=api.openai.com tailnet=off`.
  `GET /api/v1/health` reports the same information as `egress`.

## Integrity and fingerprint

- `security/egress.lock` pins the sha256 of `backend/src/egress.rs` and the external allowlist. The pre-commit hook
  and the CI job `egress-integrity` run `scripts/check-egress-lock.sh`, and fail if either changed without a lock
  update. `.github/CODEOWNERS` makes the owner the required reviewer for `egress.rs`, `security/`, the hooks and
  the workflows.
- `backend/build.rs` embeds a fingerprint: sha256 over the source hash and the allowlist. At startup the binary logs
  `egress policy fingerprint: <hex>`, derives the value again from its compiled-in allowlist, and refuses to start if
  the two differ. `GET /api/v1/health` returns it as `egress.fingerprint`.
- **Check your build:** compare `egress.fingerprint` (or the startup log line) with the value published in the
  release notes, which is the `fingerprint` line of `security/egress.lock` for that release. A different value means
  the binary was built from a modified network policy.

Tests reach their mock servers over loopback with a debug-build-only switch (`egress::testing::allow_loopback`).
That switch is not compiled into release builds, so the release image can never reach loopback.

## Options

| Variable | Default | Effect |
|---|---|---|
| `APERTURE_EGRESS_ALLOW_TAILNET` | `0` | `1` also lets internal clients reach Tailscale/CGNAT addresses (`100.64.0.0/10`), e.g. an ntfy server on another tailnet machine. External clients are unaffected. |
| `APERTURE_EGRESS_PROXY` | unset | An `http://` or `https://` forward proxy. External clients use only this proxy, and internal clients never use a proxy. The host allowlist, HTTPS and port checks still apply, and the proxy itself may be private or public (never loopback or metadata). |

An invalid value stops Aperture at startup.

## Optional: lock it down at the Docker level too

The code-level guard is enough. If you also want Docker to enforce it, keep Aperture's private services on an
`internal: true` network, which has no route to the internet. Then give Aperture internet access only where it needs
it: either through a second network, or (stricter) only through a filtering egress proxy.

```yaml
# Placeholders only. Adjust names to your stack.
networks:
  backend:            # TeslaMate's database and MQTT broker, ntfy, teslamateapi, Aperture
    internal: true    # no route to the internet
  egress:             # only the proxy is on this one

services:
  aperture:
    networks: [backend]
    environment:
      APERTURE_EGRESS_PROXY: http://egress-proxy:3128
  ntfy:
    networks: [backend]
  teslamateapi:
    networks: [backend]
  egress-proxy:       # e.g. Squid or tinyproxy, allowing only CONNECT to the hosts in the table above
    image: <your-filtering-proxy-image>
    networks: [backend, egress]
```

Simpler alternative: attach Aperture to a second, normal network instead of using a proxy. The code-level allowlist
is then the only filter for internet traffic.

TeslaMate itself needs to reach Tesla's API, so attach the TeslaMate container to both its default network and
`backend`. Only Aperture, ntfy and teslamateapi stay on `backend` alone.
