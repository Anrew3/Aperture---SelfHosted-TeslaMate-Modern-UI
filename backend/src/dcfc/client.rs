//! HTTP client for DCFC Tracker: an [`egress`] external client (rustls,
//! `dcfctracker.com:443` only, timeouts, no redirects), one request at a time,
//! `Retry-After`/429 backoff and quota tracking from `X-RateLimit-*` headers.
//!
//! The API key travels only in the `Authorization` header; it is never part of
//! a URL, an error message or a log line.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use reqwest::{StatusCode, header::HeaderMap};
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::Semaphore;

use super::model::{ErrorBody, StationDetail, StationList, Usage};
use crate::{
    egress::{self, EgressClient, EgressError, Purpose},
    secrets_file::Secret,
};

pub const DEFAULT_BASE_URL: &str = "https://dcfctracker.com/api/v1";
/// Longest `Retry-After` we wait for inline; longer ones end the run.
const MAX_INLINE_WAIT: Duration = Duration::from_secs(30);
const MAX_ATTEMPTS: u32 = 3;
/// Largest response body accepted from the API.
const MAX_BODY: usize = egress::DEFAULT_JSON_LIMIT;

#[derive(Debug, Clone, PartialEq)]
pub enum DcfcError {
    /// 401 `missing_api_key` / `invalid_api_key`.
    Unauthorized,
    /// 403 `plan_required`.
    PlanRequired,
    /// 429 with the advertised wait.
    RateLimited { retry_after_s: Option<u64> },
    NotFound,
    /// 400 `invalid_parameter` (a bug on our side; message is the API's).
    BadRequest(String),
    /// 5xx or an unparsable response.
    Upstream(String),
    /// Connect/timeout/TLS error.
    Network(String),
}

impl std::fmt::Display for DcfcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DcfcError::Unauthorized => f.write_str("DCFC Tracker rejected the API key"),
            DcfcError::PlanRequired => f.write_str("DCFC Tracker requires an active Pro plan for API access"),
            DcfcError::RateLimited { retry_after_s: Some(s) } => write!(f, "DCFC Tracker rate limit reached; retry in {s} s"),
            DcfcError::RateLimited { retry_after_s: None } => f.write_str("DCFC Tracker rate limit reached"),
            DcfcError::NotFound => f.write_str("not found at DCFC Tracker"),
            DcfcError::BadRequest(m) => write!(f, "DCFC Tracker rejected the request: {m}"),
            DcfcError::Upstream(m) => write!(f, "DCFC Tracker error: {m}"),
            DcfcError::Network(m) => write!(f, "could not reach DCFC Tracker: {m}"),
        }
    }
}

/// Daily quota as last reported by the API.
#[derive(Serialize, Clone, Debug, PartialEq, Default, utoipa::ToSchema)]
pub struct Quota {
    pub limit: Option<u64>,
    pub remaining: Option<u64>,
    pub reset_at: Option<DateTime<Utc>>,
    pub plan: Option<String>,
    pub updated_at: Option<DateTime<Utc>>,
}

pub struct Client {
    /// Built on first use: while internet access is off (Ultra Secure Mode, including
    /// `APERTURE_ULTRA_SECURE=on` at startup) the egress guard refuses to build it.
    http: std::sync::OnceLock<EgressClient>,
    base: String,
    /// Single-flight gate: at most one request in flight (the API allows two per server).
    gate: Semaphore,
    quota: Mutex<Quota>,
    blocked_until: Mutex<Option<Instant>>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("base", &self.base).finish_non_exhaustive()
    }
}

fn header_u64(h: &HeaderMap, name: &str) -> Option<u64> {
    h.get(name)?.to_str().ok()?.trim().parse().ok()
}

/// `Retry-After` in seconds (delta-seconds form only; HTTP dates are rare here).
pub fn retry_after(h: &HeaderMap) -> Option<u64> {
    header_u64(h, "retry-after")
}

impl Client {
    pub fn new(base: impl Into<String>) -> Self {
        Self {
            http: std::sync::OnceLock::new(),
            base: base.into().trim_end_matches('/').to_string(),
            gate: Semaphore::new(1),
            quota: Mutex::new(Quota::default()),
            blocked_until: Mutex::new(None),
        }
    }

    pub fn quota(&self) -> Quota {
        self.quota.lock().map(|q| q.clone()).unwrap_or_default()
    }

    /// Remaining requests today, if known.
    pub fn remaining(&self) -> Option<u64> {
        self.quota().remaining
    }

    fn note_quota(&self, h: &HeaderMap) {
        let (limit, remaining, reset) =
            (header_u64(h, "x-ratelimit-limit"), header_u64(h, "x-ratelimit-remaining"), header_u64(h, "x-ratelimit-reset"));
        if limit.is_none() && remaining.is_none() {
            return;
        }
        if let Ok(mut q) = self.quota.lock() {
            q.limit = limit.or(q.limit);
            q.remaining = remaining.or(q.remaining);
            q.reset_at = reset.and_then(|s| DateTime::from_timestamp(s as i64, 0)).or(q.reset_at);
            q.updated_at = Some(Utc::now());
        }
    }

    fn blocked_for(&self) -> Option<Duration> {
        let b = self.blocked_until.lock().ok()?;
        b.and_then(|t| t.checked_duration_since(Instant::now()))
    }

    /// The egress client, built on first use (refused while internet access is off).
    fn http(&self) -> Result<&EgressClient, DcfcError> {
        if let Some(c) = self.http.get() {
            return Ok(c);
        }
        let c = egress::external(Purpose::DcfcTracker).map_err(|e| DcfcError::Network(e.to_string()))?;
        Ok(self.http.get_or_init(|| c))
    }

    async fn get<T: DeserializeOwned>(&self, key: &Secret, path: &str, query: &[(&str, String)]) -> Result<T, DcfcError> {
        if let Some(d) = self.blocked_for() {
            return Err(DcfcError::RateLimited { retry_after_s: Some(d.as_secs().max(1)) });
        }
        let _permit = self.gate.acquire().await.map_err(|_| DcfcError::Network("client closed".into()))?;
        let url = format!("{}{}", self.base, path);
        let mut attempt = 0;
        loop {
            attempt += 1;
            let resp = self
                .http()?
                .get(&url)
                .map_err(|e| DcfcError::Network(e.to_string()))?
                .query(query)
                .header(reqwest::header::AUTHORIZATION, crate::secrets_file::auth_header(key))
                .header(reqwest::header::ACCEPT, "application/json")
                .send()
                .await
                .map_err(|e| DcfcError::Network(net_reason(&e)))?;
            let status = resp.status();
            let headers = resp.headers().clone();
            self.note_quota(&headers);
            let body = egress::read_limited(resp, MAX_BODY).await.map_err(|e| match e {
                EgressError::Http(e) => DcfcError::Network(net_reason(&e)),
                other => DcfcError::Upstream(other.to_string()),
            })?;
            if status.is_success() {
                return serde_json::from_slice(&body).map_err(|e| DcfcError::Upstream(format!("unexpected response: {e}")));
            }
            let api_msg = serde_json::from_slice::<ErrorBody>(&body).map(|b| b.error.message).unwrap_or_default();
            match status {
                StatusCode::UNAUTHORIZED => return Err(DcfcError::Unauthorized),
                StatusCode::FORBIDDEN => return Err(DcfcError::PlanRequired),
                StatusCode::NOT_FOUND => return Err(DcfcError::NotFound),
                StatusCode::BAD_REQUEST => return Err(DcfcError::BadRequest(api_msg.chars().take(200).collect())),
                StatusCode::TOO_MANY_REQUESTS => {
                    let wait = retry_after(&headers);
                    let d = Duration::from_secs(wait.unwrap_or(5).max(1));
                    if attempt < MAX_ATTEMPTS && d <= MAX_INLINE_WAIT {
                        tracing::info!(wait_s = d.as_secs(), "DCFC Tracker 429; backing off");
                        tokio::time::sleep(d).await;
                        continue;
                    }
                    if let Ok(mut b) = self.blocked_until.lock() {
                        *b = Some(Instant::now() + d);
                    }
                    return Err(DcfcError::RateLimited { retry_after_s: wait });
                }
                s if s.is_server_error() && attempt < MAX_ATTEMPTS => {
                    tokio::time::sleep(Duration::from_secs(2 * attempt as u64)).await;
                    continue;
                }
                s => return Err(DcfcError::Upstream(format!("HTTP {}", s.as_u16()))),
            }
        }
    }

    /// `GET /usage` (free): validates the key and refreshes the quota.
    pub async fn usage(&self, key: &Secret) -> Result<Usage, DcfcError> {
        let u: Usage = self.get(key, "/usage", &[]).await?;
        if let Ok(mut q) = self.quota.lock() {
            q.limit = Some(u.limit);
            q.remaining = Some(u.remaining);
            q.reset_at = u.resets_at.as_deref().and_then(crate::time::parse_iso).or(q.reset_at);
            q.plan = Some(u.plan.clone());
            q.updated_at = Some(Utc::now());
        }
        Ok(u)
    }

    /// `GET /stations` inside a bounding box. Only documented parameters are sent
    /// (unknown ones are a 400).
    pub async fn stations_in_bbox(&self, key: &Secret, b: &super::matcher::BBox) -> Result<StationList, DcfcError> {
        let q = [
            ("south", format!("{:.6}", b.south)),
            ("west", format!("{:.6}", b.west)),
            ("north", format!("{:.6}", b.north)),
            ("east", format!("{:.6}", b.east)),
            ("limit", "100".to_string()),
        ];
        self.get(key, "/stations", &q).await
    }

    /// `GET /stations/{id}`. The id is percent-encoded as a path segment.
    pub async fn station(&self, key: &Secret, id: &str) -> Result<StationDetail, DcfcError> {
        if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(DcfcError::BadRequest("invalid station id".into()));
        }
        self.get(key, &format!("/stations/{id}"), &[]).await
    }
}

/// A short, secret-free reason for a transport error.
fn net_reason(e: &reqwest::Error) -> String {
    if egress::is_blocked(e) {
        "blocked by the egress policy".into()
    } else if e.is_timeout() {
        "timeout".into()
    } else if e.is_connect() {
        "connection failed".into()
    } else if e.is_decode() || e.is_body() {
        "bad response body".into()
    } else {
        "request failed".into()
    }
}
