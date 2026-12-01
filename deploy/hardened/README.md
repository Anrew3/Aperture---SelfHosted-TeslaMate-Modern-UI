# Moved: the hardened topology is now the default

The hardened topology (Aperture with no internet route, behind the `aperture-egress` allowlist proxy) is now the
default deployment in [`../compose/`](../compose/README.md):

- `compose.yml` replaces `docker-compose.yml`
- `compose.tailscale.yml`, `compose.pangolin.yml` and `compose.cloudflare.yml` replace the mode files
- "Verify your lockdown" and the residual risks are in [`../compose/README.md`](../compose/README.md#verify-your-lockdown)
- the threat model is in [`../../docs/THREAT_MODEL.md`](../../docs/THREAT_MODEL.md)

Migration notes: [`../README.md`](../README.md#moved-files). This page stays because other files link here.
