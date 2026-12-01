# Security policy

## Supported versions

Aperture is pre-1.0. Only the **latest release** (and `main`) gets security fixes; fixes ship as a new release
rather than as backports. Please upgrade before reporting, and include the version (or image digest) you run.

| Version | Supported |
|---|---|
| Latest release | Yes |
| Older releases | No |

## Reporting a vulnerability

Please **do not open a public issue, discussion or PR** for a vulnerability.

Report it privately through GitHub Security Advisories:
**[Report a vulnerability](https://github.com/ApertureEV/aperture/security/advisories/new)**
(repository *Security* tab, then *Report a vulnerability*).

Useful details: the affected version or digest, the deployment mode (`APERTURE_AUTH`, access path, hardened
topology or not), steps to reproduce, and the impact you expect. Never include real tokens, VINs, addresses or
hostnames; redact them or use the demo data.

What to expect: an acknowledgement within 7 days, an assessment and plan within 14 days, and a fix released as soon
as practical, with a published advisory (and a CVE where it applies) that credits you unless you prefer otherwise.
Please give us a reasonable window, normally up to 90 days, before disclosing publicly.

## Security model (summary)

Aperture is a self-hosted, single-owner UI over TeslaMate's data. The design aims to keep that data on your network:

- **Reached privately.** It is meant to be reached over Tailscale, Pangolin or Cloudflare Access, never exposed
  directly. Identity headers are accepted only from trusted proxies; Cloudflare tokens are verified
  cryptographically. See [docs/ACCESS.md](docs/ACCESS.md).
- **Read-only by default.** The default image has no car-command code at all; commands need the separate
  `aperture-car-control` image *and* `APERTURE_CAR_CONTROL=on`. The database role is least-privilege: `SELECT` on
  TeslaMate, writes only to geofences and cost/geofence columns, never the `tokens` table
  ([deploy/sql/aperture-role.sql](deploy/sql/aperture-role.sql)).
- **Egress allowlist.** Outbound HTTP is possible only through `backend/src/egress.rs`, to the exact hosts of
  features you enabled, with DNS and IP checks at connect time. Its fingerprint is locked in `security/egress.lock`
  (checked in CI and shown in `/api/v1/health`). The optional hardened topology removes the internet route entirely
  and leaves only an allowlist-only CONNECT proxy. See **[docs/NETWORK.md](docs/NETWORK.md)** and
  [deploy/hardened/](deploy/hardened/).
- **Browser.** CSRF header on every mutating request and a `'self'`-only CSP; the app runs offline with no
  third-party origins.
- **Secrets** come from environment variables or an untracked `.env` only, and are redacted from logs.

Out of scope: issues that require an attacker who already controls your Docker host, your TeslaMate database or
your identity provider, and TeslaMate itself (report those to
[TeslaMate](https://github.com/teslamate-org/teslamate/security)).

## Supply chain

- Release images are multi-arch, signed with cosign (keyless) and carry SLSA build provenance attestations; see
  [README: Images](README.md#images) for `cosign verify` and `gh attestation verify`.
- GitHub Actions are pinned by commit SHA with least-privilege tokens; Dependabot keeps actions, Cargo and npm
  dependencies current (weekly, grouped).
- CI runs CodeQL (Rust, JavaScript/TypeScript, Actions, Python), OpenSSF Scorecard, gitleaks, the egress lock
  check, and the dependency policy below.

### Dependency policy

- **Rust:** `cargo deny check` runs for each Rust workspace (`backend/`, `egress-proxy/`, `tools/demo-gen-fetch/`, each with its own `deny.toml`) on every PR,
  on `main` and weekly. It fails on RustSec advisories (the `cargo audit` database), on licences outside the
  MIT-compatible allowlist, on git or non-crates.io sources, and on wildcard versions.
- **Web:** `pnpm audit --prod --audit-level=high` runs in the `web` CI job: a high or critical advisory in a
  production dependency fails the build.
- **Exceptions** are a last resort, reviewed like code (`deny.toml` files are covered by CI and review) and each one
  states why it does not affect Aperture and when it can be removed:
  - Rust: `[advisories] ignore = [{ id = "RUSTSEC-…", reason = "…" }]` in the workspace's `deny.toml`.
  - Web: `auditConfig.ignoreGhsas` in `web/pnpm-workspace.yaml`, with a comment per GHSA.
  Prefer upgrading, or a pnpm `overrides` entry when a fixed version is API-compatible.
