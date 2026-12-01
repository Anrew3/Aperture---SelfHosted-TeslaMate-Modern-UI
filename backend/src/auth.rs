//! Authentication: `tailscale` (trusted `Tailscale-User-Login` header),
//! `password` (argon2 + HMAC-signed cookie), `none` (loopback dev only),
//! `cloudflare_access` (verified Access JWT, see [`crate::cf_access`]) and
//! `pangolin` / `proxy_header` (identity header from a trusted proxy, see
//! [`crate::proxy_auth`]).

use std::{
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{ConnectInfo, Request, State},
    http::{Extensions, HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::{
    cf_access::CfVerifier,
    config::{AuthMode, Config},
    error::{ApiResult, AppError},
    proxy_auth,
    state::AppState,
};

pub const TAILSCALE_HEADER: &str = "tailscale-user-login";
pub const COOKIE_NAME: &str = "aperture_session";
pub const SESSION_TTL_SECS: i64 = 30 * 24 * 3600;
pub const PASSWORD_USER: &str = "admin";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthUser(pub Option<String>);

#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct Me {
    pub user: Option<String>,
    #[schema(value_type = crate::config::AuthMode)]
    pub auth_mode: &'static str,
    /// Where to send the browser to end the SSO session (e.g. Cloudflare's
    /// `/cdn-cgi/access/logout`); `null` when there is none.
    pub logout_url: Option<String>,
}

fn check_allowed(cfg: &Config, user: String) -> Result<AuthUser, AppError> {
    if !cfg.allowed_users.is_empty() && !cfg.allowed_users.iter().any(|u| u.eq_ignore_ascii_case(&user)) {
        return Err(AppError::unauthorized("user is not allowed"));
    }
    Ok(AuthUser(Some(user)))
}

/// Decides who is calling, or why not, for every mode except
/// `cloudflare_access` (which needs the async key cache, see [`identify`]).
/// `peer` is the TCP socket peer (`None` = unknown, treated as untrusted).
pub fn authenticate(cfg: &Config, headers: &HeaderMap, peer: Option<IpAddr>, now_unix: i64) -> Result<AuthUser, AppError> {
    match cfg.auth {
        AuthMode::None => Ok(AuthUser(None)),
        AuthMode::Tailscale => {
            if !cfg.tailscale_trusted.is_empty() && !peer.is_some_and(|ip| proxy_auth::ip_trusted(&cfg.tailscale_trusted, ip)) {
                tracing::warn!(peer = ?peer, "Tailscale identity header from an untrusted peer rejected");
                return Err(AppError::unauthorized("request did not come through the trusted proxy"));
            }
            let login = headers
                .get(TAILSCALE_HEADER)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| AppError::unauthorized("missing Tailscale identity"))?;
            check_allowed(cfg, login.to_string())
        }
        AuthMode::Pangolin | AuthMode::ProxyHeader => {
            let p = cfg.proxy.as_ref().ok_or_else(|| AppError::internal("proxy auth is not configured"))?;
            check_allowed(cfg, proxy_auth::authenticate(p, headers, peer)?)
        }
        AuthMode::CloudflareAccess => Err(AppError::internal("cloudflare_access needs the async verifier")),
        AuthMode::Password => {
            let secret = cfg.session_secret.as_ref().map(secrecy::ExposeSecret::expose_secret).ok_or_else(|| AppError::unauthorized("not logged in"))?;
            let token = cookie_value(headers, COOKIE_NAME).ok_or_else(|| AppError::unauthorized("not logged in"))?;
            if verify_session(secret, token, now_unix) {
                Ok(AuthUser(Some(PASSWORD_USER.into())))
            } else {
                Err(AppError::unauthorized("session expired or invalid"))
            }
        }
    }
}

/// The TCP peer address, when served with `into_make_service_with_connect_info`.
pub fn peer_ip(ext: &Extensions) -> Option<IpAddr> {
    ext.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip())
}

/// Authenticates a request in any mode. Errors carry `auth_mode` so the UI
/// can tell "SSO session expired, reload" apart from "show the login form".
pub async fn identify(st: &AppState, headers: &HeaderMap, peer: Option<IpAddr>) -> Result<AuthUser, AppError> {
    let now = chrono::Utc::now().timestamp();
    let res = match (st.cfg.auth, &st.cf) {
        (AuthMode::CloudflareAccess, Some(cf)) => match CfVerifier::token_from(headers) {
            Some(token) => match cf.verify(token, now).await {
                Ok(email) => check_allowed(&st.cfg, email),
                Err(e) => Err(e),
            },
            None => Err(AppError::unauthorized("missing Cloudflare Access token")),
        },
        (AuthMode::CloudflareAccess, None) => Err(AppError::internal("Cloudflare Access is not configured")),
        _ => authenticate(&st.cfg, headers, peer, now),
    };
    res.map_err(|e| {
        if e.status == StatusCode::UNAUTHORIZED && st.cfg.auth != AuthMode::Password {
            let trusted = match &st.cfg.proxy {
                Some(p) => p.trusted.as_slice(),
                None => st.cfg.tailscale_trusted.as_slice(),
            };
            tracing::debug!(client = ?proxy_auth::client_ip(trusted, headers, peer), reason = %e.message, "unauthenticated request");
        }
        e.with_auth_mode(st.cfg.auth.as_str())
    })
}

pub async fn require_auth(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let peer = peer_ip(req.extensions());
    match identify(&st, req.headers(), peer).await {
        Ok(user) => {
            req.extensions_mut().insert(user);
            next.run(req).await
        }
        Err(e) => e.into_response(),
    }
}

// ------------------------------------------------------------------ cookies

pub fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

fn mac(secret: &[u8], payload: &[u8]) -> Hmac<Sha256> {
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(secret).expect("HMAC accepts any key length");
    m.update(payload);
    m
}

/// `base64url("v1.{issued}.{expires}") + "." + base64url(hmac)`.
pub fn sign_session(secret: &[u8], now_unix: i64) -> String {
    let payload = format!("v1.{}.{}", now_unix, now_unix + SESSION_TTL_SECS);
    let sig = mac(secret, payload.as_bytes()).finalize().into_bytes();
    format!("{}.{}", URL_SAFE_NO_PAD.encode(payload), URL_SAFE_NO_PAD.encode(sig))
}

pub fn verify_session(secret: &[u8], token: &str, now_unix: i64) -> bool {
    let Some((p64, s64)) = token.split_once('.') else { return false };
    let (Ok(payload), Ok(sig)) = (URL_SAFE_NO_PAD.decode(p64), URL_SAFE_NO_PAD.decode(s64)) else {
        return false;
    };
    if mac(secret, &payload).verify_slice(&sig).is_err() {
        return false;
    }
    let Ok(payload) = String::from_utf8(payload) else { return false };
    let mut parts = payload.split('.');
    match (parts.next(), parts.next().and_then(|v| v.parse::<i64>().ok()), parts.next().and_then(|v| v.parse::<i64>().ok())) {
        (Some("v1"), Some(issued), Some(expires)) => issued <= now_unix + 60 && now_unix < expires,
        _ => false,
    }
}

fn session_cookie(cfg: &Config, value: &str, max_age: i64) -> HeaderValue {
    let secure = if cfg.cookie_secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{COOKIE_NAME}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    ))
    .expect("cookie is ASCII")
}

// ----------------------------------------------------------- rate limiting

/// Global login throttle: at most `MAX_FAILURES` failed attempts per window.
pub struct LoginLimiter {
    inner: Mutex<(Instant, u32)>,
}

const MAX_FAILURES: u32 = 10;
const WINDOW: Duration = Duration::from_secs(60);

impl Default for LoginLimiter {
    fn default() -> Self {
        Self { inner: Mutex::new((Instant::now(), 0)) }
    }
}

impl LoginLimiter {
    pub fn allowed(&self) -> bool {
        let mut g = self.inner.lock().unwrap();
        if g.0.elapsed() > WINDOW {
            *g = (Instant::now(), 0);
        }
        g.1 < MAX_FAILURES
    }
    pub fn failed(&self) {
        let mut g = self.inner.lock().unwrap();
        if g.0.elapsed() > WINDOW {
            *g = (Instant::now(), 0);
        }
        g.1 += 1;
    }
}

pub fn verify_password(phc: &str, password: &str) -> bool {
    use argon2::{Argon2, PasswordHash, PasswordVerifier};
    match PasswordHash::new(phc) {
        Ok(h) => Argon2::default().verify_password(password.as_bytes(), &h).is_ok(),
        Err(_) => false,
    }
}

// ----------------------------------------------------------------- handlers

/// Who is signed in (no auth: answers 401 with `auth_mode` when nobody is).
#[utoipa::path(
    get,
    path = "/api/v1/auth/me",
    tag = "auth",
    responses((status = 200, description = "The current user", body = Me), (status = 401, description = "Not signed in", body = crate::error::ErrorBody))
)]
pub async fn me(State(st): State<AppState>, req: Request) -> ApiResult<Json<Me>> {
    let user = identify(&st, req.headers(), peer_ip(req.extensions())).await?;
    Ok(Json(Me { user: user.0, auth_mode: st.cfg.auth.as_str(), logout_url: st.cfg.logout_url.clone() }))
}

/// `POST /api/v1/auth/login` body.
#[derive(Deserialize, utoipa::ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
pub struct LoginBody {
    #[garde(length(min = 1, max = 1024))]
    #[schema(min_length = 1, max_length = 1024, write_only, format = Password)]
    pub password: String,
}

/// Sign in (password mode only); sets the session cookie.
#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    tag = "auth",
    request_body = LoginBody,
    responses(
        (status = 200, description = "Signed in", body = Me),
        (status = 401, description = "Wrong password", body = crate::error::ErrorBody),
    )
)]
pub async fn login(State(st): State<AppState>, crate::api::ApiJson(body): crate::api::ApiJson<LoginBody>) -> ApiResult<Response> {
    if st.cfg.auth != AuthMode::Password {
        return Err(AppError::bad_request("login is only available in password mode"));
    }
    if !st.login_limiter.allowed() {
        return Err(AppError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "too many failed logins; try again later"));
    }
    let hash = st.cfg.password_hash.clone().unwrap_or_default();
    let ok = tokio::task::spawn_blocking(move || verify_password(&hash, &body.password))
        .await
        .unwrap_or(false);
    if !ok {
        st.login_limiter.failed();
        return Err(AppError::unauthorized("wrong password").with_auth_mode("password"));
    }
    let secret = st.cfg.session_secret.as_ref().map(secrecy::ExposeSecret::expose_secret).unwrap_or_default();
    let token = sign_session(secret, chrono::Utc::now().timestamp());
    let me = Me { user: Some(PASSWORD_USER.into()), auth_mode: "password", logout_url: st.cfg.logout_url.clone() };
    let mut resp = Json(me).into_response();
    resp.headers_mut().insert(header::SET_COOKIE, session_cookie(&st.cfg, &token, SESSION_TTL_SECS));
    Ok(resp)
}

/// Sign out (clears the session cookie in password mode).
#[utoipa::path(post, path = "/api/v1/auth/logout", tag = "auth", responses((status = 204, description = "Signed out")))]
pub async fn logout(State(st): State<AppState>) -> Response {
    let mut resp = StatusCode::NO_CONTENT.into_response();
    if st.cfg.auth == AuthMode::Password {
        resp.headers_mut().insert(header::SET_COOKIE, session_cookie(&st.cfg, "", 0));
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(pairs: &[(&str, &str)]) -> Config {
        let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Config::from_lookup(|k| m.get(k).cloned()).unwrap()
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn tailscale_header_required() {
        let c = cfg(&[]);
        let e = authenticate(&c, &HeaderMap::new(), None, 0).unwrap_err();
        assert_eq!(e.status, StatusCode::UNAUTHORIZED);
        assert_eq!(e.code, "unauthorized");
        let u = authenticate(&c, &headers(&[("Tailscale-User-Login", "alice@example.com")]), None, 0).unwrap();
        assert_eq!(u.0.as_deref(), Some("alice@example.com"));
    }

    #[test]
    fn tailscale_trusted_proxy_peer() {
        let c = cfg(&[("APERTURE_BIND", "0.0.0.0:8080"), ("APERTURE_TRUSTED_PROXIES", "172.31.251.10/32")]);
        let h = headers(&[("Tailscale-User-Login", "alice@example.com")]);
        let ts: IpAddr = "172.31.251.10".parse().unwrap();
        let other: IpAddr = "172.31.251.20".parse().unwrap();
        assert_eq!(authenticate(&c, &h, Some(ts), 0).unwrap().0.as_deref(), Some("alice@example.com"));
        let mapped: IpAddr = "::ffff:172.31.251.10".parse().unwrap();
        assert!(authenticate(&c, &h, Some(mapped), 0).is_ok());
        // Same header from any other container on the network, or with no peer info: rejected.
        assert_eq!(authenticate(&c, &h, Some(other), 0).unwrap_err().status, StatusCode::UNAUTHORIZED);
        assert_eq!(authenticate(&c, &h, None, 0).unwrap_err().status, StatusCode::UNAUTHORIZED);
        // Trusted peer still needs the header.
        assert!(authenticate(&c, &HeaderMap::new(), Some(ts), 0).is_err());
    }

    #[test]
    fn tailscale_allowlist() {
        let c = cfg(&[("APERTURE_ALLOWED_USERS", "alice@example.com")]);
        assert!(authenticate(&c, &headers(&[("Tailscale-User-Login", "ALICE@example.com")]), None, 0).is_ok());
        let e = authenticate(&c, &headers(&[("Tailscale-User-Login", "mallory@example.com")]), None, 0).unwrap_err();
        assert_eq!(e.status, StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn none_mode() {
        let c = cfg(&[("APERTURE_AUTH", "none")]);
        assert_eq!(authenticate(&c, &HeaderMap::new(), None, 0).unwrap(), AuthUser(None));
    }

    #[test]
    fn session_sign_verify() {
        let secret = b"0123456789abcdef0123456789abcdef";
        let t = sign_session(secret, 1_000);
        assert!(verify_session(secret, &t, 1_001));
        assert!(!verify_session(secret, &t, 1_000 + SESSION_TTL_SECS + 1), "expired");
        assert!(!verify_session(b"another-secret-another-secret-xx", &t, 1_001), "wrong key");
        let mut tampered = t.clone();
        tampered.insert(3, 'A');
        assert!(!verify_session(secret, &tampered, 1_001));
        assert!(!verify_session(secret, "garbage", 1_001));
    }

    #[test]
    fn password_mode_cookie() {
        use argon2::{Argon2, PasswordHasher};
        let hash = Argon2::default().hash_password(b"correct horse").unwrap().to_string();
        assert!(verify_password(&hash, "correct horse"));
        assert!(!verify_password(&hash, "wrong"));
        let secret = "0123456789abcdef0123456789abcdef"; // gitleaks:allow (test literal)
        let c = cfg(&[
            ("APERTURE_AUTH", "password"),
            ("APERTURE_PASSWORD_HASH", &hash),
            ("APERTURE_SESSION_SECRET", secret),
        ]);
        assert!(authenticate(&c, &HeaderMap::new(), None, 10).is_err());
        let tok = sign_session(secret.as_bytes(), 10);
        let h = headers(&[("cookie", &format!("theme=dark; {COOKIE_NAME}={tok}"))]);
        assert_eq!(authenticate(&c, &h, None, 20).unwrap().0.as_deref(), Some(PASSWORD_USER));
    }

    #[test]
    fn limiter() {
        let l = LoginLimiter::default();
        for _ in 0..MAX_FAILURES {
            assert!(l.allowed());
            l.failed();
        }
        assert!(!l.allowed());
    }
}
