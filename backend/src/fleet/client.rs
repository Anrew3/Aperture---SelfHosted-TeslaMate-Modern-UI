//! HTTP access to the selected Tesla Fleet provider, only through the egress guard
//! (`Purpose::TeslaFleet(p)` / `Purpose::TeslaFleetAuth(p)`), HTTPS:443, certificates verified.
//!
//! Tokens travel only in the `Authorization` header (or the refresh form body); they are never
//! part of a URL, an error message or a log line. URLs may contain a VIN, so request errors are
//! reported without them.

use secrecy::ExposeSecret;
use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDate, Utc};
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Fleet, settings::{FleetSettings, ProviderId}};
use crate::{
    config::Config,
    dcfc::KeySource,
    egress::{self, EgressClient, EgressError, FleetProvider, Purpose},
    secrets_file::{Secret, SecretsError, SecretsFile, TESLA_REFRESH_SEED, TESLA_REFRESH_TOKEN},
    settings::KvStore,
};

/// Largest JSON body accepted (a history page of 50 items is far smaller).
const MAX_BODY: usize = egress::DEFAULT_JSON_LIMIT;
/// Refresh the access token this long before it expires.
const EXPIRY_MARGIN: Duration = Duration::from_secs(120);
/// When Tesla does not say how long the access token lives.
const DEFAULT_TOKEN_LIFETIME: Duration = Duration::from_secs(3600);
const CALLS_KEY: &str = "fleet_calls";

#[derive(Debug, Clone, PartialEq)]
pub enum FleetError {
    /// No provider, token or client id (message says what is missing).
    NotConfigured(String),
    /// The egress guard refused (Ultra Secure Mode, provider deselected).
    Blocked(String),
    /// 401/403 from the provider (or the token refresh).
    Unauthorized(String),
    RateLimited { retry_after_s: Option<u64> },
    /// `daily_call_cap` reached for today (UTC).
    CallCap(u32),
    /// 402 (out of credits / plan allowance).
    PaymentRequired,
    NotFound,
    /// 4xx/5xx or an unparsable response.
    Upstream(String),
    /// Connect/timeout/TLS error.
    Network(String),
}

impl std::fmt::Display for FleetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FleetError::NotConfigured(m) => write!(f, "the Tesla connection is not configured: {m}"),
            FleetError::Blocked(m) => write!(f, "blocked by Aperture's network policy: {m}"),
            FleetError::Unauthorized(m) => write!(f, "the provider rejected the token{}", if m.is_empty() { String::new() } else { format!(" ({m})") }),
            FleetError::RateLimited { retry_after_s: Some(s) } => write!(f, "provider rate limit reached; retry in {s} s"),
            FleetError::RateLimited { retry_after_s: None } => f.write_str("provider rate limit reached"),
            FleetError::CallCap(n) => write!(f, "daily API call cap reached ({n} calls today)"),
            FleetError::PaymentRequired => f.write_str("the provider refused the call (out of credits or plan allowance)"),
            FleetError::NotFound => f.write_str("not found at the provider"),
            FleetError::Upstream(m) => write!(f, "provider error: {m}"),
            FleetError::Network(m) => write!(f, "could not reach the provider: {m}"),
        }
    }
}

/// A request error without its URL (which can contain a VIN).
fn net_error(e: &reqwest::Error) -> FleetError {
    if egress::is_blocked(e) {
        return FleetError::Blocked("the address is not allowed".into());
    }
    let what = if e.is_timeout() {
        "timed out"
    } else if e.is_connect() {
        "connection failed"
    } else if e.is_body() || e.is_decode() {
        "the response was cut off"
    } else {
        "request failed"
    };
    FleetError::Network(what.into())
}

fn egress_error(e: EgressError) -> FleetError {
    match e {
        EgressError::Blocked { reason, .. } => FleetError::Blocked(reason),
        EgressError::Http(h) => net_error(&h),
        EgressError::TooLarge(n) => FleetError::Upstream(format!("response larger than {n} bytes")),
        EgressError::Json(_) => FleetError::Upstream("invalid JSON".into()),
        EgressError::Config(m) => FleetError::Blocked(m),
    }
}

// ------------------------------------------------------------------ tokens

/// sha256 prefix of an env-provided refresh token (identifies the rotation chain; not a secret).
pub fn seed_of(token: &Secret) -> String {
    let h = Sha256::digest(token.expose_secret().as_bytes());
    h.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The effective token of a provider: env first, then `secrets.age`. For Tesla direct, a rotated
/// refresh token in `secrets.age` descending from the current env value wins over that env value.
pub fn resolve_token(cfg: &Config, secrets: &SecretsFile, p: ProviderId) -> Option<(Secret, KeySource)> {
    let var = p.token_var()?;
    if let Some(env) = cfg.fleet_tokens.get(var) {
        if var == TESLA_REFRESH_TOKEN
            && secrets.get(TESLA_REFRESH_SEED).is_some_and(|s| s.expose_secret() == seed_of(env))
            && let Some(rotated) = secrets.get(TESLA_REFRESH_TOKEN)
        {
            return Some((rotated, KeySource::of(cfg, var)));
        }
        return Some((env.clone(), KeySource::of(cfg, var)));
    }
    secrets.get(var).map(|t| (t, KeySource::Settings))
}

/// Persists a rotated Tesla refresh token atomically (with the chain seed when the env set it).
/// Without a master key it is kept in memory only (and `EncryptionKeyMissing` is returned):
/// never written in plaintext.
pub fn persist_rotated(cfg: &Config, secrets: &SecretsFile, new: &str) -> Result<(), SecretsError> {
    let seed = cfg.fleet_tokens.get(TESLA_REFRESH_TOKEN).map(seed_of);
    let pairs = [(TESLA_REFRESH_TOKEN, Some(new)), (TESLA_REFRESH_SEED, seed.as_deref())];
    match secrets.set_many(&pairs) {
        Err(SecretsError::EncryptionKeyMissing) => {
            secrets.set_volatile(&pairs);
            Err(SecretsError::EncryptionKeyMissing)
        }
        r => r,
    }
}

/// In-memory Tesla access token (never persisted).
#[derive(Clone)]
pub struct AccessToken {
    pub provider: ProviderId,
    pub token: Secret,
    pub expires_at: Instant,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
}

// ------------------------------------------------------------------ calls

#[derive(Default, Clone, Copy, Debug)]
pub struct CallCounter {
    pub day: Option<NaiveDate>,
    pub n: u32,
}

/// Everything a call needs.
pub struct Ctx<'a> {
    pub fleet: &'a Fleet,
    pub cfg: &'a Config,
    pub secrets: &'a std::sync::Arc<SecretsFile>,
    pub kv: &'a KvStore,
    pub settings: &'a FleetSettings,
}

impl Ctx<'_> {
    fn provider(&self) -> Result<(ProviderId, FleetProvider), FleetError> {
        let id = self.settings.provider;
        let p = id.egress().ok_or_else(|| FleetError::NotConfigured("no provider selected".into()))?;
        Ok((id, p))
    }

    fn api_base(&self, p: FleetProvider) -> String {
        match &self.fleet.test_bases {
            Some(b) => b.api.clone(),
            None => format!("https://{}", p.host()),
        }
    }

    fn auth_base(&self, p: FleetProvider) -> Option<String> {
        match &self.fleet.test_bases {
            Some(b) => Some(b.auth.clone()),
            None => p.auth_host().map(|h| format!("https://{h}")),
        }
    }

    /// Counts one REST call against `daily_call_cap` (UTC day), or refuses it.
    pub async fn count_call(&self) -> Result<(), FleetError> {
        let today = Utc::now().date_naive();
        let cap = self.settings.daily_call_cap;
        let fresh = self.fleet.calls.lock().map(|c| c.day.is_none()).unwrap_or(false);
        // First call since start: continue from the stored count.
        let stored = if fresh {
            self.kv
                .get(CALLS_KEY)
                .await
                .filter(|v| v.get("day").and_then(Value::as_str) == Some(today.to_string().as_str()))
                .and_then(|v| v.get("n").and_then(Value::as_u64))
                .map(|n| n as u32)
        } else {
            None
        };
        let n = {
            let mut c = self.fleet.calls.lock().map_err(|_| FleetError::Upstream("internal".into()))?;
            if c.day.is_none() {
                *c = CallCounter { day: Some(today), n: stored.unwrap_or(0) };
            }
            if c.day != Some(today) {
                *c = CallCounter { day: Some(today), n: 0 };
            }
            if c.n >= cap {
                return Err(FleetError::CallCap(c.n));
            }
            c.n += 1;
            c.n
        };
        self.kv.put(CALLS_KEY, serde_json::json!({"day": today.to_string(), "n": n})).await;
        Ok(())
    }

    /// Fails fast while the provider asked us to back off.
    fn check_backoff(&self) -> Result<(), FleetError> {
        if let Some(until) = self.fleet.retry_until()
            && until > Utc::now()
        {
            return Err(FleetError::RateLimited { retry_after_s: Some((until - Utc::now()).num_seconds().max(1) as u64) });
        }
        Ok(())
    }

    /// The bearer token for API calls (a fresh Tesla access token for Tesla direct).
    async fn bearer(&self, id: ProviderId, p: FleetProvider) -> Result<Secret, FleetError> {
        if id.is_direct() {
            return self.access_token(id, p, false).await;
        }
        resolve_token(self.cfg, self.secrets, id).map(|t| t.0).ok_or_else(|| FleetError::NotConfigured("no API token".into()))
    }

    /// Tesla direct: the cached access token, or a refresh (one at a time: the mutex is held
    /// across the refresh, so concurrent callers wait and reuse the new token).
    pub async fn access_token(&self, id: ProviderId, p: FleetProvider, force: bool) -> Result<Secret, FleetError> {
        let mut g = self.fleet.token.lock().await;
        if !force
            && let Some(t) = g.as_ref()
            && t.provider == id
            && t.expires_at > Instant::now() + EXPIRY_MARGIN
        {
            return Ok(t.token.clone());
        }
        *g = None;
        let client_id = self.settings.client_id.clone().ok_or_else(|| FleetError::NotConfigured("no client id".into()))?;
        let (refresh, _) = resolve_token(self.cfg, self.secrets, id).ok_or_else(|| FleetError::NotConfigured("no refresh token".into()))?;
        let base = self.auth_base(p).ok_or_else(|| FleetError::NotConfigured("no token host".into()))?;
        let http = egress::external(Purpose::TeslaFleetAuth(p)).map_err(egress_error)?;
        self.count_call().await?;
        let form = [("grant_type", "refresh_token"), ("client_id", client_id.as_str()), ("refresh_token", refresh.expose_secret())];
        let resp = http
            .request(Method::POST, &format!("{base}/oauth2/v3/token"))
            .map_err(egress_error)?
            .form(&form)
            .send()
            .await
            .map_err(|e| net_error(&e))?;
        let status = resp.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(self.rate_limited(resp.headers()));
        }
        if status.is_client_error() {
            // 400/401 `login_required`: the refresh token expired, was used already, or the password changed.
            let code = egress::read_json::<Value>(resp, 64 * 1024)
                .await
                .ok()
                .and_then(|v| v.get("error").and_then(Value::as_str).map(|s| s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect()))
                .unwrap_or_default();
            return Err(FleetError::Unauthorized(code));
        }
        if !status.is_success() {
            return Err(FleetError::Upstream(format!("token refresh HTTP {}", status.as_u16())));
        }
        let body: TokenResponse = egress::read_json(resp, 256 * 1024).await.map_err(egress_error)?;
        let access = body.access_token.filter(|t| !t.is_empty()).ok_or_else(|| FleetError::Upstream("no access token in the response".into()))?;
        if let Some(new_refresh) = body.refresh_token.filter(|t| !t.is_empty() && t != refresh.expose_secret()) {
            // Single-use refresh tokens: save the new one before using the access token.
            let (cfg, secrets) = (self.cfg.clone(), self.secrets.clone());
            let saved = tokio::task::spawn_blocking(move || persist_rotated(&cfg, &secrets, &new_refresh))
                .await
                .map_err(|_| FleetError::Upstream("internal".into()))?;
            match saved {
                Ok(()) => tracing::info!("Tesla refresh token rotated and saved to secrets.age"),
                Err(SecretsError::EncryptionKeyMissing) => {
                    tracing::warn!("Tesla refresh token rotated; no master key, so it is kept in memory only (re-enter it after a restart)");
                    self.fleet.note_error("the rotated Tesla refresh token is kept in memory only: add a master key so it survives restarts");
                }
                Err(e) => {
                    // The previous refresh token stays valid for 24 h: say so loudly, keep working.
                    tracing::warn!(reason = %e, "could not save the rotated Tesla refresh token");
                    self.fleet.note_error("could not save the rotated Tesla refresh token to secrets.age (is the state dir writable?)");
                }
            }
        }
        let life = body.expires_in.map(Duration::from_secs).unwrap_or(DEFAULT_TOKEN_LIFETIME);
        let token = Secret::new(access);
        *g = Some(AccessToken { provider: id, token: token.clone(), expires_at: Instant::now() + life });
        Ok(token)
    }

    fn rate_limited(&self, h: &reqwest::header::HeaderMap) -> FleetError {
        let s = crate::dcfc::client::retry_after(h);
        self.fleet.set_retry_until(Utc::now() + chrono::TimeDelta::seconds(s.unwrap_or(3600) as i64));
        FleetError::RateLimited { retry_after_s: s }
    }

    /// One JSON request to the provider's API host (`path` starts with `/`).
    pub async fn json(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Value, FleetError> {
        let (id, p) = self.provider()?;
        self.check_backoff()?;
        let http = egress::external(Purpose::TeslaFleet(p)).map_err(egress_error)?;
        let url = format!("{}{path}", self.api_base(p));
        let mut retried = false;
        loop {
            let token = self.bearer(id, p).await?;
            self.count_call().await?;
            let mut req = http.request(method.clone(), &url).map_err(egress_error)?.header(reqwest::header::AUTHORIZATION, crate::secrets_file::auth_header(&token));
            if let Some(b) = body {
                req = req.header("content-type", "application/json").body(serde_json::to_vec(b).unwrap_or_default());
            }
            let resp = req.send().await.map_err(|e| net_error(&e))?;
            let status = resp.status();
            if status == StatusCode::UNAUTHORIZED && id.is_direct() && !retried {
                // The access token may have been revoked or expired early: refresh once.
                retried = true;
                self.access_token(id, p, true).await?;
                continue;
            }
            return match status {
                s if s.is_success() => egress::read_json::<Value>(resp, MAX_BODY).await.map_err(egress_error),
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(FleetError::Unauthorized(String::new())),
                StatusCode::PAYMENT_REQUIRED => Err(FleetError::PaymentRequired),
                StatusCode::NOT_FOUND => Err(FleetError::NotFound),
                StatusCode::TOO_MANY_REQUESTS => Err(self.rate_limited(resp.headers())),
                s => Err(FleetError::Upstream(format!("HTTP {}", s.as_u16()))),
            };
        }
    }

    /// Opens a Server-Sent Events stream (Teslemetry only, `egress::external_stream`). Not counted
    /// against the call cap.
    pub async fn sse(&self, path: &str) -> Result<reqwest::Response, FleetError> {
        let (id, p) = self.provider()?;
        self.check_backoff()?;
        // A long-lived stream: no total timeout, closed after 90 s without data (Teslemetry only).
        let http: EgressClient = egress::external_stream(Purpose::TeslaFleet(p)).map_err(egress_error)?;
        let token = self.bearer(id, p).await?;
        let url = format!("{}{path}", self.api_base(p));
        let resp = http
            .request(Method::GET, &url)
            .map_err(egress_error)?
            .header(reqwest::header::AUTHORIZATION, crate::secrets_file::auth_header(&token))
            .header("accept", "text/event-stream")
            .send()
            .await
            .map_err(|e| net_error(&e))?;
        match resp.status() {
            s if s.is_success() => Ok(resp),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(FleetError::Unauthorized(String::new())),
            StatusCode::PAYMENT_REQUIRED => Err(FleetError::PaymentRequired),
            StatusCode::TOO_MANY_REQUESTS => Err(self.rate_limited(resp.headers())),
            s => Err(FleetError::Upstream(format!("HTTP {}", s.as_u16()))),
        }
    }
}

/// Percent-encodes a query value (RFC 3986 unreserved characters kept).
pub fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// ISO-8601 UTC with an explicit offset, as in Tesla's examples.
pub fn iso(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_encoding() {
        assert_eq!(enc("2026-11-01T10:00:00+00:00"), "2026-11-01T10%3A00%3A00%2B00%3A00");
        assert_eq!(enc("SelfDrivingMilesSinceReset;MilesSinceReset"), "SelfDrivingMilesSinceReset%3BMilesSinceReset");
    }

    #[test]
    fn errors_never_contain_tokens() {
        let e = FleetError::Unauthorized("login_required".into());
        assert_eq!(e.to_string(), "the provider rejected the token (login_required)");
        assert_eq!(seed_of(&Secret::new("rt-test-0000-aaaa")).len(), 16);
        assert_ne!(seed_of(&Secret::new("a-token-1")), seed_of(&Secret::new("a-token-2")));
    }

    #[test]
    fn refresh_seed_chain() {
        use std::collections::HashMap;
        let dir = tempfile::tempdir().unwrap();
        let secrets = SecretsFile::open(dir.path(), Some(std::sync::Arc::new(crate::vault::MasterKey::generate())));
        let env_cfg = |v: &str| {
            let m: HashMap<String, String> = [
                ("APERTURE_AUTH", "none"),
                ("APERTURE_TESLA_REFRESH_TOKEN", v),
            ]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
            Config::from_lookup(|k| m.get(k).cloned()).unwrap()
        };
        let cfg = env_cfg("rt-env-seed-0001");
        assert_eq!(resolve_token(&cfg, &secrets, ProviderId::TeslaNa).unwrap().0.expose_secret(), "rt-env-seed-0001");
        // A rotation from that seed is used while the env value is unchanged…
        persist_rotated(&cfg, &secrets, "rt-rotated-0002").unwrap();
        let (t, src) = resolve_token(&cfg, &secrets, ProviderId::TeslaEu).unwrap();
        assert_eq!((t.expose_secret(), src), ("rt-rotated-0002", KeySource::Env));
        // …and a new env value always wins.
        let cfg2 = env_cfg("rt-env-seed-0003");
        assert_eq!(resolve_token(&cfg2, &secrets, ProviderId::TeslaEu).unwrap().0.expose_secret(), "rt-env-seed-0003");
        // Without env: the file value (source settings), no seed.
        let none = Config::from_lookup(|k| (k == "APERTURE_AUTH").then(|| "none".to_string())).unwrap();
        persist_rotated(&none, &secrets, "rt-settings-0004").unwrap();
        assert_eq!(resolve_token(&none, &secrets, ProviderId::TeslaCn).unwrap(), (Secret::new("rt-settings-0004"), KeySource::Settings));
        assert!(secrets.get(TESLA_REFRESH_SEED).is_none());
        assert!(resolve_token(&none, &secrets, ProviderId::None).is_none());
    }
}
