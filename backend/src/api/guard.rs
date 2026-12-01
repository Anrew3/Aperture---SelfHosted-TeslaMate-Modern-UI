//! Request guards in front of every API route: View-only mode, strict content types,
//! and per-client rate limits (tower_governor).

use std::{net::IpAddr, sync::Arc, time::Duration};

use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use axum::routing::MethodRouter;
use governor::{clock::QuantaInstant, middleware::NoOpMiddleware};
use tower_governor::{
    GovernorError, GovernorLayer,
    governor::{GovernorConfig, GovernorConfigBuilder},
    key_extractor::KeyExtractor,
};

use crate::{error::AppError, proxy_auth::Cidr, security::is_mutating, state::AppState};

/// Mutating requests that stay available in View-only mode: signing in and out, and the
/// Privacy & Security endpoint (which itself only accepts turning View-only off).
pub fn view_only_exempt(method: &Method, path: &str) -> bool {
    matches!(
        (method.as_str(), path),
        ("POST", "/api/v1/auth/login") | ("POST", "/api/v1/auth/logout") | ("PUT", "/api/v1/security")
    )
}

/// 403 `view_only` for every mutating request while View-only mode is on.
pub async fn view_only_guard(State(st): State<AppState>, req: Request, next: Next) -> Response {
    if is_mutating(req.method())
        && !view_only_exempt(req.method(), req.uri().path())
        && crate::ultra_secure::view_only_active(&st.cfg, &st.kv).await
    {
        return view_only_error().into_response();
    }
    next.run(req).await
}

pub fn view_only_error() -> AppError {
    AppError::forbidden("view_only", "Aperture is in View-only mode: nothing can be changed")
}

/// A request body must be JSON: a mutating request that carries a body needs
/// `Content-Type: application/json` (415 otherwise). Bodiless POSTs (sync, accept, …) pass.
pub async fn content_type_guard(req: Request, next: Next) -> Response {
    if is_mutating(req.method()) && has_body(&req) && !is_json(req.headers().get(header::CONTENT_TYPE)) {
        return AppError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_media_type", "Content-Type must be application/json")
            .into_response();
    }
    next.run(req).await
}

fn has_body(req: &Request) -> bool {
    let h = req.headers();
    if h.contains_key(header::TRANSFER_ENCODING) {
        return true;
    }
    match h.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()) {
        Some(n) => n > 0,
        // No length header: trust the body's own size hint (tests, HTTP/2).
        None => axum::body::HttpBody::size_hint(req.body()).upper().is_none_or(|n| n > 0),
    }
}

fn is_json(v: Option<&HeaderValue>) -> bool {
    let Some(v) = v.and_then(|v| v.to_str().ok()) else { return false };
    let mime = v.split(';').next().unwrap_or("").trim();
    mime.eq_ignore_ascii_case("application/json")
}

// ------------------------------------------------------------ rate limiting

/// The client address for rate limiting: the socket peer, or the first untrusted hop of
/// `X-Forwarded-For` when the peer is a trusted proxy (same rule as the auth layer).
/// Requests without connection info (in-process tests) share one bucket.
#[derive(Clone)]
pub struct ClientKey {
    trusted: Arc<Vec<Cidr>>,
}

impl ClientKey {
    pub fn new(st: &AppState) -> Self {
        let trusted = match &st.cfg.proxy {
            Some(p) => p.trusted.clone(),
            None => st.cfg.tailscale_trusted.clone(),
        };
        Self { trusted: Arc::new(trusted) }
    }
}

impl KeyExtractor for ClientKey {
    type Key = Option<IpAddr>;
    fn extract<T>(&self, req: &axum::http::Request<T>) -> Result<Self::Key, GovernorError> {
        let peer = crate::auth::peer_ip(req.extensions());
        Ok(crate::proxy_auth::client_ip(&self.trusted, req.headers(), peer))
    }
}

type Config = Arc<GovernorConfig<ClientKey, NoOpMiddleware<QuantaInstant>>>;

/// A per-client limit of `per_min` requests a minute with bursts of `burst`; `None` when
/// that limit is off (`APERTURE_RATE_LIMIT=off`).
fn config(st: &AppState, limit: Option<(u32, u32)>) -> Option<Config> {
    let (per_min, burst) = limit?;
    let period = (Duration::from_secs(60) / per_min.max(1)).max(Duration::from_millis(1));
    let config = Arc::new(
        GovernorConfigBuilder::default().key_extractor(ClientKey::new(st)).period(period).burst_size(burst.max(1)).finish()?,
    );
    // Forget idle clients now and then (the map would otherwise only grow).
    if let Ok(rt) = tokio::runtime::Handle::try_current() {
        let weak = Arc::downgrade(&config);
        rt.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            loop {
                tick.tick().await;
                let Some(c) = weak.upgrade() else { break };
                c.limiter().retain_recent();
            }
        });
    }
    Some(config)
}

fn layer(c: Config) -> GovernorLayer<ClientKey, NoOpMiddleware<QuantaInstant>, Body> {
    GovernorLayer::new(c).error_handler(rate_limited)
}

/// Wraps every route of `router` in the per-client `limit`.
pub fn rate_limit<S: Clone + Send + Sync + 'static>(router: axum::Router<S>, st: &AppState, limit: Option<(u32, u32)>) -> axum::Router<S> {
    match config(st, limit) {
        Some(c) => router.layer(layer(c)),
        None => router,
    }
}

/// The stricter per-client limit (`APERTURE_RATE_LIMIT_STRICT_*`) on one route: login,
/// Ion chat and car commands. Without a state (building the OpenAPI document) it is a no-op.
pub fn strict<S: Clone + Send + Sync + 'static>(m: MethodRouter<S>, st: Option<&AppState>) -> MethodRouter<S> {
    match st.and_then(|st| config(st, st.cfg.rate_limit.strict)) {
        Some(c) => m.layer(layer(c)),
        None => m,
    }
}

fn rate_limited(e: GovernorError) -> Response {
    match e {
        GovernorError::TooManyRequests { wait_time, .. } => {
            let mut r = AppError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "too many requests; slow down and retry shortly")
                .into_response();
            r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(wait_time.max(1)));
            r
        }
        _ => AppError::internal("internal error").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_content_types() {
        assert!(is_json(Some(&HeaderValue::from_static("application/json"))));
        assert!(is_json(Some(&HeaderValue::from_static("Application/JSON; charset=utf-8"))));
        assert!(!is_json(Some(&HeaderValue::from_static("text/plain"))));
        assert!(!is_json(Some(&HeaderValue::from_static("application/json-patch+json"))));
        assert!(!is_json(Some(&HeaderValue::from_static("application/x-www-form-urlencoded"))));
        assert!(!is_json(None));
    }

    #[test]
    fn view_only_exemptions() {
        assert!(view_only_exempt(&Method::POST, "/api/v1/auth/login"));
        assert!(view_only_exempt(&Method::PUT, "/api/v1/security"));
        assert!(!view_only_exempt(&Method::PUT, "/api/v1/settings"));
        assert!(!view_only_exempt(&Method::POST, "/api/v1/security"));
        assert!(!view_only_exempt(&Method::DELETE, "/api/v1/geofences/1"));
    }
}
