# Aperture — agent rules

## PUBLIC REPO — secrets are a hard limit
Everything committed here is public. Never write any of these into a tracked file, test, fixture,
screenshot, commit message, PR or issue:
- Tesla access/refresh tokens, TeslaMate `ENCRYPTION_KEY`, DB/MQTT passwords, Tailscale auth keys
- real hostnames, IPs, tailnet names (`*.ts.net`), the owner's server names, VINs, home/work coordinates or addresses
Real connection details come only from env vars or untracked `.env` files (gitignored). Mock/seed data
uses obviously fake values (car "Demo", VIN `5YJ3E1EA0XF000000`, San Francisco-area coordinates).
Screenshots taken against the real instance stay in the scratchpad, never in the repo.
Before committing: `git config core.hooksPath .githooks` (gitleaks pre-commit) must be active.

## Contract
`docs/API.md` is the single source of truth between `backend/` (Rust) and `web/` (React). Change it first.

## Machine resources
Heavy jobs: check `~/.cache/resource-watchdog/status` first, run with `nice -n 10`, cargo `-j 2`.
Stop every server/DB/dev server you start.
