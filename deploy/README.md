# Deploying Aperture

| Folder | What | Use it when |
|---|---|---|
| [`compose/`](compose/README.md) | **Default, hardened.** Aperture is offline; outbound goes only through `aperture-egress` (allowlisted, end-to-end-encrypted TLS tunnels). One overlay per access method: Tailscale, Pangolin or Cloudflare. | Always, unless you have a reason not to |
| [`basic/`](basic/README.md) | One Aperture container + Tailscale sidecar, no proxy. **Less isolated**: only the in-code guard limits egress. | You can't run the proxy |
| [`sql/`](sql/aperture-role.sql) | Least-privilege TeslaMate DB role for Aperture | Both |

Why the default looks the way it does: [docs/THREAT_MODEL.md](../docs/THREAT_MODEL.md).

## Moved files

The earlier example files were merged into `compose/` so there is one copy of each service.

| Before | Now |
|---|---|
| `docker-compose.example.yml`, `tailscale/serve.json` | `compose/` + `compose.tailscale.yml` (or `basic/` for the old single-namespace layout) |
| `hardened/docker-compose.yml` | `compose/compose.yml` |
| `hardened/tailscale.yml`, `hardened/serve.json` | `compose/compose.tailscale.yml`, `compose/serve.json` |
| `hardened/pangolin.yml`, `pangolin/docker-compose.yml` | `compose/compose.pangolin.yml` |
| `hardened/cloudflare.yml`, `cloudflare/docker-compose.yml` | `compose/compose.cloudflare.yml` |
| `pangolin/.env.example`, `cloudflare/.env.example` | `compose/.env.example` |

Coming from `hardened/`: the old files were merged into your TeslaMate project with `-f`. The new default is its
own compose project (`name: aperture`) and keeps the same network names (`aperture_internal`, `aperture_egress`,
`aperture_ts`, ...) and the same fixed addresses. Stop the old services (`docker compose -f docker-compose.yml -f
aperture/hardened/... down` in the TeslaMate folder, then `docker compose up -d` there without the extra files),
remove the old networks so the new project can create them (`docker network rm aperture_internal aperture_egress
aperture_ts`), then follow [`compose/README.md`](compose/README.md). Your `state` folder and allowlist carry over.
