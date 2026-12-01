# OWASP ASVS 4.0.3 — Level 2 mapping

How Aperture meets the [OWASP Application Security Verification Standard](https://owasp.org/www-project-application-security-verification-standard/)
4.0.3 at Level 2, chapter by chapter, for the requirements that apply to a self-hosted, single-tenant
dashboard behind an authenticating proxy. **✅** met · **◐** partly met / by deployment · **TODO** gap.
See also [THREAT_MODEL.md](THREAT_MODEL.md), [NETWORK.md](NETWORK.md), [ACCESS.md](ACCESS.md) and
[SECURITY.md](../SECURITY.md).

## V1 Architecture, design and threat modeling
| Req | Status | How |
|---|---|---|
| 1.1.2 threat model | ✅ | `docs/THREAT_MODEL.md`. |
| 1.1.6 central security controls | ✅ | One router (`backend/src/api/mod.rs`): auth layer, CSRF guard, View-only guard, content-type guard, body limit, rate limits, security headers wrap every route. |
| 1.4.1 trusted enforcement points | ✅ | All checks are server side; the UI only hides controls. |
| 1.5.1 / 1.5.3 input contract, validated server side | ✅ | `docs/openapi.json` generated from code; `ApiJson`/`ApiQuery` enforce it (V5). |
| 1.9.1 / 1.14.x outbound traffic segregated | ✅ | Egress guard (`src/egress.rs`, integrity-locked) + egress proxy topology (`docs/NETWORK.md`). |
| 1.14.6 no unsupported client tech | ✅ | React SPA only; no plugins. |

## V2 Authentication
| Req | Status | How |
|---|---|---|
| 2.1.x password policy | ◐ | Default deployments use SSO at the proxy (Tailscale, Cloudflare Access, Pangolin). Password mode is a single admin password chosen by the operator (argon2 PHC in env). |
| 2.2.1 anti-automation | ✅ | Login: strict per-client limit (`APERTURE_RATE_LIMIT_STRICT_*`) + a global failure throttle (`LoginLimiter`). |
| 2.4.1 password storage | ✅ | argon2 (`APERTURE_PASSWORD_HASH`); constant-time verify. |
| 2.5.x credential recovery | n/a | No in-app accounts. |
| 2.7–2.9 MFA / OTP | ◐ | Delegated to the SSO proxy (Cloudflare Access / Pangolin / Tailscale identities). |
| 2.10.x service credentials | ✅ | Secrets only from env or `secrets.env` (0600, write-only through the API, never returned: `last4` only). MCP tokens stored as argon2 hashes. |

## V3 Session management
| Req | Status | How |
|---|---|---|
| 3.2.x session tokens | ✅ | Password mode: HMAC-SHA256 signed, expiring token; SSO modes: verified per request (Cloudflare Access JWT with JWKS; trusted-peer identity headers). |
| 3.3.1 logout | ✅ | `POST /auth/logout` clears the cookie; `Me.logout_url` ends the SSO session. |
| 3.4.1–3.4.3 cookie attributes | ✅ | `HttpOnly; SameSite=Strict; Secure` (unless `APERTURE_COOKIE_SECURE=false` for plain-HTTP dev); `Path=/`. |
| 3.5.3 stateless tokens signed | ✅ | HMAC with `APERTURE_SESSION_SECRET`. |
| 3.3.2 re-authentication / idle timeout | TODO | Fixed 30-day lifetime in password mode; add an idle timeout. |

## V4 Access control
| Req | Status | How |
|---|---|---|
| 4.1.1 / 4.1.3 enforced server side, deny by default | ✅ | `require_auth` on every non-public route; `tests/contract.rs::every_route_requires_auth_and_csrf` enumerates every route of the contract. |
| 4.1.5 fail securely | ✅ | Auth errors are 401 with `auth_mode`, never partial data. |
| 4.2.2 CSRF | ✅ | Every POST/PUT/PATCH/DELETE needs `X-Aperture: 1` (403 `csrf`), plus `SameSite=Strict`; MCP uses bearer tokens. Proven for every route by the contract test. |
| 4.3.x administrative interfaces | ✅ | **View-only mode**: `APERTURE_VIEW_ONLY=on` registers no mutating route at all; the Settings switch makes every mutation 403 `view_only` except turning it off with a confirmation. Ultra Secure Mode and the car-control kill switches (compile time + env + runtime) gate the most sensitive actions. |
| 4.2.1 IDOR | ◐ | Single tenant: one TeslaMate database, every authenticated user may see every car by design. |

## V5 Validation, sanitization and encoding
| Req | Status | How |
|---|---|---|
| 5.1.1 HTTP parameter pollution | ✅ | `serde_urlencoded` with `deny_unknown_fields`; duplicate/unknown parameters → 400 `invalid_request`. |
| 5.1.3 / 5.1.4 positive validation, structured data | ✅ | `#[serde(deny_unknown_fields)]` on every body and query; `garde` rules on every field (ranges, lengths, enums, ISO timestamps, lat/lon bounds, money ≥ 0, ids ≥ 1, no control characters); enums instead of free strings. |
| 5.1.5 URL redirects | ✅ | No redirects from user input. Notification / local-AI URLs must resolve to private Docker-network addresses (egress guard). |
| 5.2.x sanitization / SSRF | ✅ | No HTML rendering of user input server side; outbound requests only through the egress allowlist (`src/egress.rs`). |
| 5.3.4 SQL injection | ✅ | `sqlx` bound parameters; dynamic SQL only via `sqlf!` from trusted fragments. ZAP's SQLi rules are FAIL in CI. |
| 5.3.x output encoding | ✅ | JSON responses; React escapes output; strict CSP. |
| 5.5.x deserialization | ✅ | Typed serde structs only; no `serde_json::Value` in request bodies (car-command params are typed number/boolean maps). |

## V7 Error handling and logging
| Req | Status | How |
|---|---|---|
| 7.1.1 / 7.1.2 no secrets in logs | ✅ | Secret types redact in `Debug`; `Config` debug output redacts keys; sqlx errors never carry the DB password. |
| 7.1.3 security events logged | ✅ | Login failures throttled, untrusted identity headers, security-switch changes (`privacy & security settings changed`), key saves, MCP client create/revoke, AI and car-command audit logs. |
| 7.4.1 generic errors | ✅ | Uniform `{error:{code,message}}`; 500s say "internal error"; validation messages name the field, never echo values or parser positions. |
| 7.3.x log protection / time sync | ◐ | stderr to the container runtime; retention and forwarding are the operator's. |

## V8 Data protection
| Req | Status | How |
|---|---|---|
| 8.1.1 / 8.2.1 no caching of sensitive data | ✅ | Every `/api` response `Cache-Control: no-store`. |
| 8.3.1 sensitive data not in URLs | ✅ | Keys/tokens only in bodies (write-only); never in query strings. |
| 8.3.4 minimal exposure | ✅ | VINs masked; keys returned as `last4` only; Ion shares coarse locations unless enabled; precise locations stay local. |
| 8.3.x data at rest | ◐ | TeslaMate's database is the operator's; `secrets.env` is 0600 on the state volume. |

## V9 Communications
| Req | Status | How |
|---|---|---|
| 9.1.x TLS for clients | ◐ | By deployment: TLS ends at the auth proxy (Tailscale Serve / Cloudflare / Pangolin), which sets HSTS. Aperture binds loopback or a private Docker network only. |
| 9.2.1 outbound TLS | ✅ | rustls only (no OpenSSL), certificate validation on, allowlisted hosts only. |

## V10 Malicious code
| Req | Status | How |
|---|---|---|
| 10.3.2 dependency integrity | ✅ | Locked `Cargo.lock` / `pnpm-lock.yaml`, cargo-deny, Dependabot, pinned action SHAs, SLSA provenance (supply-chain workflows). |

## V12 Files and resources
| Req | Status | How |
|---|---|---|
| 12.1.1 upload limits | ✅ | No file uploads; JSON bodies capped at 64 KiB (`DefaultBodyLimit`), 413 otherwise. |
| 12.3.1 path traversal | ✅ | Tiles: file name validated against a strict pattern before joining to `APERTURE_TILES_DIR`; SPA assets are embedded (`rust-embed`), not read from disk by user path. ZAP path-traversal rule is FAIL in CI. |
| 12.6.1 SSRF | ✅ | Egress allowlist; internal targets must be private Docker-network addresses. |

## V13 API and web service
| Req | Status | How |
|---|---|---|
| 13.1.1 / 13.1.5 consistent encoding, content types | ✅ | JSON only; mutating requests with a body must be `application/json` (415 otherwise). |
| 13.1.3 no sensitive data in URLs | ✅ | See 8.3.1. |
| 13.1.4 authorization per resource and action | ✅ | Every route behind `require_auth`; mutations additionally behind CSRF and View-only guards. |
| 13.2.1 HTTP methods | ✅ | Only the methods in the contract are routed (405 otherwise); View-only lock removes every mutating method. |
| 13.2.2 / 13.2.6 schema validation | ✅ | `docs/openapi.json` is generated from code and checked in CI; requests are validated against the same types (V5); `web/src/api/schema.d.ts` is generated from it (`pnpm check:api`). |
| 13.2.5 CSRF on REST | ✅ | `X-Aperture` header (V4.2.2). |
| 13.4.x rate limiting | ✅ | `tower_governor`: per-client global limit + stricter limit on login, Ion chat and car commands. |
| DAST | ✅ | CI job `zap` runs the OWASP ZAP API scan against the running backend from `docs/openapi.json`; high-risk alerts fail (`.zap/rules.tsv`). |

## V14 Configuration
| Req | Status | How |
|---|---|---|
| 14.1.x build and deploy | ✅ | Reproducible container, pinned dependencies, egress-policy fingerprint verified at startup. |
| 14.2.x dependencies | ✅ | cargo-deny, `pnpm audit`, Dependabot, CodeQL, OpenSSF Scorecard. |
| 14.3.2 no debug in production | ✅ | `/api/v1/openapi.json` and other debug-only routes exist only in debug builds; no Swagger UI. |
| 14.4.x security headers | ✅ | CSP (`script-src 'self'`, `frame-ancestors 'none'`), `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`, COOP `same-origin`. |
| 14.4.x Permissions-Policy, COEP/CORP | TODO | Not set yet (ZAP WARN rules 10063, 90004). |
| 14.5.3 CORS | ✅ | No CORS headers: same-origin only. |
