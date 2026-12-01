//! Cloudflare Access application-token validation (`cloudflare_access` mode).
//!
//! Every API request must carry the Access JWT, either in the
//! `Cf-Access-Jwt-Assertion` header (preferred) or in the `CF_Authorization`
//! cookie. The token is verified locally:
//! RS256 signature against the team's JWKS, `aud` containing the Application
//! AUD tag, `iss` equal to `https://<team>.cloudflareaccess.com`, and `exp`/`nbf`
//! with a small leeway. `Cf-Access-Authenticated-User-Email` is never trusted.
//!
//! See <https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/authorization-cookie/validating-json/>.
//!
//! The JWKS (`https://<team>.cloudflareaccess.com/cdn-cgi/access/certs`) is
//! fetched with an [`egress::cloudflare_jwks`] client, only in this mode. Keys are cached;
//! an unknown `kid` triggers a refetch, rate-limited to one per
//! [`JwksCache::min_refresh`].

use std::{
    collections::HashMap,
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::http::HeaderMap;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use serde::Deserialize;
use tokio::sync::{Mutex, RwLock};

use crate::{
    egress::{self, EgressClient},
    error::AppError,
};

pub const JWT_HEADER: &str = "cf-access-jwt-assertion";
pub const JWT_COOKIE: &str = "CF_Authorization";
pub const LOGOUT_PATH: &str = "/cdn-cgi/access/logout";
/// Clock skew tolerated on `exp` / `nbf`.
pub const LEEWAY_SECS: i64 = 30;
const MAX_TOKEN_LEN: usize = 16 * 1024;
const MAX_JWKS_BYTES: usize = 256 * 1024;

#[derive(Clone)]
pub struct CfAccessConfig {
    /// e.g. `your-team.cloudflareaccess.com` (no scheme, no slash).
    pub team_domain: String,
    /// Application Audience (AUD) tag.
    pub aud: String,
    pub certs_url: String,
}

impl fmt::Debug for CfAccessConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CfAccessConfig")
            .field("team_domain", &self.team_domain)
            .field("aud", &"<set>")
            .field("certs_url", &self.certs_url)
            .finish()
    }
}

impl CfAccessConfig {
    pub fn issuer(&self) -> String {
        format!("https://{}", self.team_domain)
    }
}

// ------------------------------------------------------------------- JWKS

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kty: String,
    kid: Option<String>,
    alg: Option<String>,
    #[serde(rename = "use")]
    use_: Option<String>,
    n: Option<String>,
    e: Option<String>,
}

#[derive(Debug)]
struct RsaKey {
    n: Vec<u8>,
    e: Vec<u8>,
}

fn parse_jwks(body: &[u8]) -> Result<HashMap<String, Arc<RsaKey>>, String> {
    let jwks: Jwks = serde_json::from_slice(body).map_err(|e| format!("JWKS is not valid JSON: {e}"))?;
    let mut out = HashMap::new();
    for k in jwks.keys {
        if k.kty != "RSA"
            || k.alg.as_deref().is_some_and(|a| a != "RS256")
            || k.use_.as_deref().is_some_and(|u| u != "sig")
        {
            continue;
        }
        let (Some(kid), Some(n), Some(e)) = (k.kid, k.n, k.e) else { continue };
        let (Ok(n), Ok(e)) = (URL_SAFE_NO_PAD.decode(n.trim_end_matches('=')), URL_SAFE_NO_PAD.decode(e.trim_end_matches('='))) else {
            continue;
        };
        out.insert(kid, Arc::new(RsaKey { n, e }));
    }
    if out.is_empty() {
        return Err("JWKS contains no usable RS256 keys".into());
    }
    Ok(out)
}

/// Fuzzing entry point (backend/fuzz): feeds untrusted bytes to the JWKS parser and returns
/// how many keys it accepted. Not part of the public API.
#[doc(hidden)]
pub fn fuzz_parse_jwks(body: &[u8]) -> usize {
    parse_jwks(body).map(|m| m.len()).unwrap_or(0)
}

struct Keys {
    map: HashMap<String, Arc<RsaKey>>,
    fetched_at: Option<Instant>,
}

/// Cached team signing keys.
pub struct JwksCache {
    url: String,
    client: EgressClient,
    keys: RwLock<Keys>,
    /// Serialises fetches; holds the time of the last attempt.
    last_attempt: Mutex<Option<Instant>>,
    /// Minimum time between two fetches (unknown-`kid` storms can't hammer Cloudflare).
    pub min_refresh: Duration,
    /// Known keys are refreshed in the background of a request after this long.
    pub max_age: Duration,
}

impl JwksCache {
    /// `team_domain` must be `<team>.cloudflareaccess.com` (checked by the config);
    /// the client can reach nothing else.
    pub fn new(team_domain: &str, url: String) -> Self {
        let client = egress::cloudflare_jwks(team_domain).expect("Cloudflare Access egress client");
        Self {
            url,
            client,
            keys: RwLock::new(Keys { map: HashMap::new(), fetched_at: None }),
            last_attempt: Mutex::new(None),
            min_refresh: Duration::from_secs(30),
            max_age: Duration::from_secs(3600),
        }
    }

    async fn fetch(&self) -> Result<HashMap<String, Arc<RsaKey>>, String> {
        let req = self.client.get(&self.url).map_err(|e| format!("fetching JWKS: {e}"))?;
        let resp = req.send().await.map_err(|e| format!("fetching JWKS: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("fetching JWKS: HTTP {}", resp.status()));
        }
        let body = egress::read_limited(resp, MAX_JWKS_BYTES).await.map_err(|e| format!("reading JWKS: {e}"))?;
        parse_jwks(&body)
    }

    /// Refetches the keys unless another fetch happened within `min_refresh`.
    /// Returns whether a fetch was attempted.
    pub async fn refresh(&self) -> bool {
        let mut last = self.last_attempt.lock().await;
        if last.is_some_and(|t| t.elapsed() < self.min_refresh) {
            return false;
        }
        *last = Some(Instant::now());
        match self.fetch().await {
            Ok(map) => {
                tracing::info!(keys = map.len(), "Cloudflare Access signing keys loaded");
                *self.keys.write().await = Keys { map, fetched_at: Some(Instant::now()) };
            }
            // On failure keep the old keys: Cloudflare keeps a rotated key valid for 7 days.
            Err(e) => tracing::warn!(error = %e, "could not refresh Cloudflare Access signing keys"),
        }
        true
    }

    async fn key(&self, kid: &str) -> Option<Arc<RsaKey>> {
        let (hit, stale) = {
            let k = self.keys.read().await;
            (k.map.get(kid).cloned(), k.fetched_at.is_none_or(|t| t.elapsed() > self.max_age))
        };
        if let Some(key) = hit {
            if stale {
                self.refresh().await;
            }
            return Some(key);
        }
        // Unknown kid: keys may have rotated.
        self.refresh().await;
        self.keys.read().await.map.get(kid).cloned()
    }
}

// -------------------------------------------------------------------- JWT

#[derive(Deserialize)]
struct JwtHeader {
    alg: String,
    kid: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Aud {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct Claims {
    aud: Option<Aud>,
    iss: Option<String>,
    exp: Option<i64>,
    nbf: Option<i64>,
    email: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

/// Verifies Cloudflare Access application tokens.
pub struct CfVerifier {
    pub cfg: CfAccessConfig,
    issuer: String,
    pub jwks: JwksCache,
}

fn invalid(msg: &str) -> AppError {
    AppError::unauthorized(format!("Cloudflare Access token rejected: {msg}"))
}

impl CfVerifier {
    pub fn new(cfg: CfAccessConfig) -> Self {
        let issuer = cfg.issuer();
        let jwks = JwksCache::new(&cfg.team_domain, cfg.certs_url.clone());
        Self { cfg, issuer, jwks }
    }

    /// Token from the header, falling back to the `CF_Authorization` cookie.
    pub fn token_from(headers: &HeaderMap) -> Option<&str> {
        headers
            .get(JWT_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .or_else(|| crate::auth::cookie_value(headers, JWT_COOKIE))
    }

    /// Returns the verified user email.
    pub async fn verify(&self, token: &str, now_unix: i64) -> Result<String, AppError> {
        if token.len() > MAX_TOKEN_LEN {
            return Err(invalid("too long"));
        }
        let mut parts = token.split('.');
        let (Some(h64), Some(p64), Some(s64), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
            return Err(invalid("malformed"));
        };
        let header: JwtHeader = URL_SAFE_NO_PAD
            .decode(h64)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| invalid("malformed header"))?;
        if header.alg != "RS256" {
            return Err(invalid("unsupported algorithm"));
        }
        let kid = header.kid.ok_or_else(|| invalid("no key id"))?;
        let sig = URL_SAFE_NO_PAD.decode(s64).map_err(|_| invalid("malformed signature"))?;

        let key = self.jwks.key(&kid).await.ok_or_else(|| invalid("unknown signing key"))?;
        let signed = &token[..h64.len() + 1 + p64.len()];
        RsaPublicKeyComponents { n: &key.n, e: &key.e }
            .verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &sig)
            .map_err(|_| invalid("bad signature"))?;

        // Claims are only parsed after the signature checks out.
        let claims: Claims = URL_SAFE_NO_PAD
            .decode(p64)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| invalid("malformed claims"))?;
        let aud_ok = match &claims.aud {
            Some(Aud::One(a)) => *a == self.cfg.aud,
            Some(Aud::Many(v)) => v.contains(&self.cfg.aud),
            None => false,
        };
        if !aud_ok {
            return Err(invalid("wrong audience"));
        }
        if claims.iss.as_deref() != Some(self.issuer.as_str()) {
            return Err(invalid("wrong issuer"));
        }
        match claims.exp {
            Some(exp) if now_unix < exp + LEEWAY_SECS => {}
            Some(_) => return Err(invalid("expired")),
            None => return Err(invalid("no expiry")),
        }
        if claims.nbf.is_some_and(|nbf| now_unix + LEEWAY_SECS < nbf) {
            return Err(invalid("not yet valid"));
        }
        if claims.kind.as_deref().is_some_and(|t| t != "app") {
            return Err(invalid("not an application token"));
        }
        claims
            .email
            .map(|e| e.trim().to_string())
            .filter(|e| !e.is_empty())
            .ok_or_else(|| invalid("no email (service tokens are not supported)"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwks_parsing_skips_unusable_keys() {
        let body = br#"{"keys":[
            {"kty":"RSA","kid":"a","alg":"RS256","use":"sig","n":"AQAB","e":"AQAB"},
            {"kty":"EC","kid":"b","crv":"P-256","x":"AA","y":"AA"},
            {"kty":"RSA","kid":"c","alg":"RS512","n":"AQAB","e":"AQAB"},
            {"kty":"RSA","alg":"RS256","n":"AQAB","e":"AQAB"}
        ],"public_cert":{"kid":"a","cert":"x"}}"#;
        let m = parse_jwks(body).unwrap();
        assert_eq!(m.keys().collect::<Vec<_>>(), vec!["a"]);
        assert!(parse_jwks(br#"{"keys":[]}"#).is_err());
        assert!(parse_jwks(b"nope").is_err());
    }

    #[test]
    fn token_source_prefers_header() {
        let mut h = HeaderMap::new();
        h.insert("cookie", "x=1; CF_Authorization=cookie.tok.en".parse().unwrap());
        assert_eq!(CfVerifier::token_from(&h), Some("cookie.tok.en"));
        h.insert(JWT_HEADER, "header.tok.en".parse().unwrap());
        assert_eq!(CfVerifier::token_from(&h), Some("header.tok.en"));
        assert_eq!(CfVerifier::token_from(&HeaderMap::new()), None);
    }
}
