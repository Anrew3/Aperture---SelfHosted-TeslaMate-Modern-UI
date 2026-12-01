//! SSO proxy auth modes (`cloudflare_access`, `pangolin`, `proxy_header`) and
//! proxy-friendly response headers. No database needed.
//!
//! Cloudflare tests sign tokens with throwaway RSA keys generated here and
//! serve the JWKS from a local axum server, so nothing leaves the machine.

use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use aperture::{AppState, build_router, cf_access::CfVerifier, config::Config, mqtt::LiveHub, settings::KvStore};
use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, State},
    http::{Request, StatusCode},
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use http_body_util::BodyExt;
use getrandom::SysRng;
use rsa::{Pkcs1v15Sign, PrivateKey, traits::PublicKeyParts};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const TEAM: &str = "your-team.cloudflareaccess.com";
const AUD: &str = "test-aud-0000000000000000000000000000000000000000000000000000000000";
const SECRET: &str = "test-proxy-secret-0123456789abcdef"; // gitleaks:allow (test literal)

// ------------------------------------------------------------------ helpers

async fn app_from(env: &[(&str, &str)], tweak: impl FnOnce(&mut AppState)) -> Router {
    let m: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let cfg = Config::from_lookup(|k| m.get(k).cloned()).unwrap();
    let kv = KvStore::init(None, true).await;
    let mut st = AppState::new(cfg, None, Arc::new(LiveHub::new()), kv);
    tweak(&mut st);
    build_router(st)
}

struct Resp {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    json: Value,
}

async fn send(app: &Router, req: Request<Body>) -> Resp {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    Resp { status, headers, json: serde_json::from_slice(&bytes).unwrap_or(Value::Null) }
}

fn req(uri: &str, headers: &[(&str, &str)], peer: Option<&str>) -> Request<Body> {
    let mut b = Request::get(uri);
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    let mut r = b.body(Body::empty()).unwrap();
    if let Some(p) = peer {
        let addr: SocketAddr = p.parse().unwrap();
        r.extensions_mut().insert(ConnectInfo(addr));
    }
    r
}

fn assert_401(r: &Resp, mode: &str) {
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.json);
    assert_eq!(r.json["error"]["code"], "unauthorized");
    assert_eq!(r.json["error"]["auth_mode"], mode, "{}", r.json);
}

// ------------------------------------------------------- Cloudflare Access

struct Key {
    kid: &'static str,
    key: PrivateKey,
}

static KEYS: LazyLock<(Key, Key)> = LazyLock::new(|| {
    let gen_key = || PrivateKey::new(&mut SysRng, 2048).expect("rsa keygen");
    (Key { kid: "kid-a", key: gen_key() }, Key { kid: "kid-b", key: gen_key() })
});

fn jwk(k: &Key) -> Value {
    let p = k.key.to_public_key();
    json!({
        "kid": k.kid, "kty": "RSA", "alg": "RS256", "use": "sig",
        "n": URL_SAFE_NO_PAD.encode(p.n().as_ref().to_be_bytes_trimmed_vartime()),
        "e": URL_SAFE_NO_PAD.encode(p.e().to_be_bytes_trimmed_vartime()),
    })
}

/// DER prefix of a PKCS#1 v1.5 SHA-256 DigestInfo.
const SHA256_PREFIX: [u8; 19] =
    [0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20];

fn sign_with(k: &PrivateKey, header: Value, claims: Value) -> String {
    let input = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    let mut digest_info = SHA256_PREFIX.to_vec();
    digest_info.extend_from_slice(&Sha256::digest(input.as_bytes()));
    let sig = k.sign(Pkcs1v15Sign::new_unprefixed(), &digest_info).unwrap();
    format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig))
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn claims(email: &str) -> Value {
    let n = now();
    json!({
        "aud": [AUD], "email": email, "exp": n + 600, "iat": n, "nbf": n,
        "iss": format!("https://{TEAM}"), "type": "app", "identity_nonce": "test", "sub": "test-sub", "country": "US",
    })
}

fn token(k: &Key, claims: Value) -> String {
    sign_with(&k.key, json!({"alg": "RS256", "kid": k.kid, "typ": "JWT"}), claims)
}

/// Local stand-in for `https://<team>/cdn-cgi/access/certs`.
#[derive(Clone)]
struct Jwks {
    body: Arc<Mutex<Value>>,
    hits: Arc<AtomicUsize>,
    url: String,
}

impl Jwks {
    async fn start(keys: &[&Key]) -> Self {
        let body = Arc::new(Mutex::new(json!({ "keys": keys.iter().map(|k| jwk(k)).collect::<Vec<_>>() })));
        let hits = Arc::new(AtomicUsize::new(0));
        let app = Router::new()
            .route(
                "/cdn-cgi/access/certs",
                get(|State((b, h)): State<(Arc<Mutex<Value>>, Arc<AtomicUsize>)>| async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    axum::Json(b.lock().unwrap().clone())
                }),
            )
            .with_state((body.clone(), hits.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/cdn-cgi/access/certs", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Jwks { body, hits, url }
    }
    fn set(&self, keys: &[&Key]) {
        *self.body.lock().unwrap() = json!({ "keys": keys.iter().map(|k| jwk(k)).collect::<Vec<_>>() });
    }
    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

async fn cf_app(jwks: &Jwks, extra: &[(&str, &str)], min_refresh: Duration) -> Router {
    // The JWKS mock is plain http on loopback; let egress clients reach it (debug builds only).
    aperture::egress::testing::allow_loopback();
    let mut env = vec![
        ("APERTURE_AUTH", "cloudflare_access"),
        ("APERTURE_BIND", "0.0.0.0:8080"),
        ("APERTURE_CF_TEAM_DOMAIN", TEAM),
        ("APERTURE_CF_AUD", AUD),
        ("APERTURE_CF_CERTS_URL", jwks.url.as_str()),
        ("APERTURE_TILES_DIR", "/nonexistent-aperture-tiles"),
    ];
    env.extend_from_slice(extra);
    app_from(&env, |st| {
        let mut v = CfVerifier::new(st.cfg.cf.clone().unwrap());
        v.jwks.min_refresh = min_refresh;
        st.cf = Some(Arc::new(v));
    })
    .await
}

async fn me_with(app: &Router, tok: &str) -> Resp {
    send(app, req("/api/v1/auth/me", &[("cf-access-jwt-assertion", tok)], Some("172.20.0.2:5000"))).await
}

#[tokio::test]
async fn cloudflare_valid_token_header_and_cookie() {
    let (a, _) = &*KEYS;
    let jwks = Jwks::start(&[a]).await;
    let app = cf_app(&jwks, &[], Duration::from_secs(30)).await;
    let tok = token(a, claims("you@example.com"));

    let r = me_with(&app, &tok).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    assert_eq!(
        r.json,
        json!({"user": "you@example.com", "auth_mode": "cloudflare_access", "logout_url": "/cdn-cgi/access/logout"})
    );

    // CF_Authorization cookie fallback.
    let cookie = format!("other=1; CF_Authorization={tok}");
    let r = send(&app, req("/api/v1/map/config", &[("cookie", &cookie)], None)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);

    // `aud` as a plain string is accepted too.
    let mut c = claims("you@example.com");
    c["aud"] = json!(AUD);
    assert_eq!(me_with(&app, &token(a, c)).await.status, StatusCode::OK);

    // Small clock skew on exp is tolerated.
    let mut c = claims("you@example.com");
    c["exp"] = json!(now() - 10);
    assert_eq!(me_with(&app, &token(a, c)).await.status, StatusCode::OK);

    // Keys were fetched once and cached.
    assert_eq!(jwks.hits(), 1);
}

#[tokio::test]
async fn cloudflare_rejects_bad_tokens() {
    let (a, b) = &*KEYS;
    let jwks = Jwks::start(&[a]).await;
    let app = cf_app(&jwks, &[], Duration::from_secs(30)).await;
    let mode = "cloudflare_access";

    // Missing token, on both /auth/me and a protected route.
    assert_401(&send(&app, req("/api/v1/auth/me", &[], None)).await, mode);
    assert_401(&send(&app, req("/api/v1/map/config", &[], None)).await, mode);
    assert_401(&send(&app, req("/api/v1/stream", &[], None)).await, mode);

    // The unsigned convenience header alone is never trusted.
    let spoof = send(&app, req("/api/v1/auth/me", &[("cf-access-authenticated-user-email", "you@example.com")], None)).await;
    assert_401(&spoof, mode);

    let cases: Vec<(&str, Value)> = vec![
        ("expired", { let mut c = claims("you@example.com"); c["exp"] = json!(now() - 120); c }),
        ("no exp", { let mut c = claims("you@example.com"); c.as_object_mut().unwrap().remove("exp"); c }),
        ("not yet valid", { let mut c = claims("you@example.com"); c["nbf"] = json!(now() + 300); c }),
        ("wrong aud", { let mut c = claims("you@example.com"); c["aud"] = json!(["another-app"]); c }),
        ("missing aud", { let mut c = claims("you@example.com"); c.as_object_mut().unwrap().remove("aud"); c }),
        ("wrong iss", { let mut c = claims("you@example.com"); c["iss"] = json!("https://evil-team.cloudflareaccess.com"); c }),
        ("org token", { let mut c = claims("you@example.com"); c["type"] = json!("org"); c }),
        ("service token", {
            let mut c = claims("you@example.com");
            c.as_object_mut().unwrap().remove("email");
            c["common_name"] = json!("client-id.access");
            c
        }),
    ];
    for (name, c) in cases {
        let r = me_with(&app, &token(a, c)).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{name}: {}", r.json);
        assert_eq!(r.json["error"]["auth_mode"], mode, "{name}");
    }

    // Signed by a different key but claiming kid-a: bad signature.
    let forged = sign_with(&b.key, json!({"alg": "RS256", "kid": a.kid}), claims("you@example.com"));
    assert_401(&me_with(&app, &forged).await, mode);
    // Tampered payload.
    let good = token(a, claims("you@example.com"));
    let parts: Vec<&str> = good.split('.').collect();
    let evil = URL_SAFE_NO_PAD.encode(claims("mallory@example.com").to_string());
    assert_401(&me_with(&app, &format!("{}.{}.{}", parts[0], evil, parts[2])).await, mode);
    // alg=none and HS256 are refused outright.
    let none = format!(
        "{}.{}.",
        URL_SAFE_NO_PAD.encode(json!({"alg": "none", "kid": a.kid}).to_string()),
        URL_SAFE_NO_PAD.encode(claims("you@example.com").to_string())
    );
    assert_401(&me_with(&app, &none).await, mode);
    let hs = format!(
        "{}.{}.{}",
        URL_SAFE_NO_PAD.encode(json!({"alg": "HS256", "kid": a.kid}).to_string()),
        URL_SAFE_NO_PAD.encode(claims("you@example.com").to_string()),
        URL_SAFE_NO_PAD.encode(b"sig")
    );
    assert_401(&me_with(&app, &hs).await, mode);
    assert_401(&me_with(&app, "not-a-jwt").await, mode);
}

#[tokio::test]
async fn cloudflare_unknown_kid_refetches_keys() {
    let (a, b) = &*KEYS;
    let jwks = Jwks::start(&[a]).await;
    let app = cf_app(&jwks, &[], Duration::ZERO).await;
    assert_eq!(me_with(&app, &token(a, claims("you@example.com"))).await.status, StatusCode::OK);
    assert_eq!(jwks.hits(), 1);

    // Cloudflare rotates: kid-b appears. The first token signed with it triggers a refetch.
    jwks.set(&[a, b]);
    let r = me_with(&app, &token(b, claims("you@example.com"))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    assert_eq!(jwks.hits(), 2);
    // Now cached.
    assert_eq!(me_with(&app, &token(b, claims("you@example.com"))).await.status, StatusCode::OK);
    assert_eq!(jwks.hits(), 2);

    // A kid that never appears: refetch, then 401.
    let ghost = Key { kid: "kid-ghost", key: b.key.clone() };
    assert_401(&me_with(&app, &token(&ghost, claims("you@example.com"))).await, "cloudflare_access");
    assert_eq!(jwks.hits(), 3);
}

#[tokio::test]
async fn cloudflare_refresh_is_rate_limited() {
    let (a, b) = &*KEYS;
    let jwks = Jwks::start(&[a]).await;
    let app = cf_app(&jwks, &[], Duration::from_secs(60)).await;
    assert_eq!(me_with(&app, &token(a, claims("you@example.com"))).await.status, StatusCode::OK);
    assert_eq!(jwks.hits(), 1);
    // A flood of unknown kids must not hammer the JWKS endpoint.
    for i in 0..5 {
        let k = Key { kid: ["x1", "x2", "x3", "x4", "x5"][i], key: b.key.clone() };
        assert_401(&me_with(&app, &token(&k, claims("you@example.com"))).await, "cloudflare_access");
    }
    assert_eq!(jwks.hits(), 1);
}

#[tokio::test]
async fn cloudflare_allowlist() {
    let (a, _) = &*KEYS;
    let jwks = Jwks::start(&[a]).await;
    let app = cf_app(&jwks, &[("APERTURE_ALLOWED_USERS", "you@example.com")], Duration::from_secs(30)).await;
    assert_eq!(me_with(&app, &token(a, claims("YOU@example.com"))).await.status, StatusCode::OK);
    assert_401(&me_with(&app, &token(a, claims("other@example.com"))).await, "cloudflare_access");
}

#[tokio::test]
async fn cloudflare_jwks_unreachable_is_401_not_500() {
    let (a, _) = &*KEYS;
    // Nothing listens here.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/cdn-cgi/access/certs", listener.local_addr().unwrap());
    drop(listener);
    let jwks = Jwks { body: Arc::new(Mutex::new(Value::Null)), hits: Arc::new(AtomicUsize::new(0)), url };
    let app = cf_app(&jwks, &[], Duration::from_secs(30)).await;
    assert_401(&me_with(&app, &token(a, claims("you@example.com"))).await, "cloudflare_access");
}

// ------------------------------------------------------------ Pangolin mode

async fn pangolin_app(extra: &[(&str, &str)]) -> Router {
    let mut env = vec![
        ("APERTURE_AUTH", "pangolin"),
        ("APERTURE_BIND", "0.0.0.0:8080"),
        ("APERTURE_TRUSTED_PROXIES", "172.20.0.0/24"),
        ("APERTURE_PROXY_SECRET", SECRET),
        ("APERTURE_TILES_DIR", "/nonexistent-aperture-tiles"),
    ];
    env.extend_from_slice(extra);
    app_from(&env, |_| {}).await
}

const NEWT: &str = "172.20.0.2:41234";

#[tokio::test]
async fn pangolin_trusted_peer_with_secret() {
    let app = pangolin_app(&[]).await;
    let h = [("remote-email", "you@example.com"), ("remote-user", "you"), ("x-aperture-proxy-secret", SECRET)];
    let r = send(&app, req("/api/v1/auth/me", &h, Some(NEWT))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.json);
    assert_eq!(r.json, json!({"user": "you@example.com", "auth_mode": "pangolin", "logout_url": null}));
    assert_eq!(send(&app, req("/api/v1/map/config", &h, Some(NEWT))).await.status, StatusCode::OK);
    // Dual-stack sockets report IPv4 peers as IPv4-mapped IPv6.
    assert_eq!(send(&app, req("/api/v1/map/config", &h, Some("[::ffff:172.20.0.2]:5000"))).await.status, StatusCode::OK);
    // Users without an email fall back to Remote-User.
    let h2 = [("remote-user", "you"), ("x-aperture-proxy-secret", SECRET)];
    assert_eq!(send(&app, req("/api/v1/auth/me", &h2, Some(NEWT))).await.json["user"], "you");
}

#[tokio::test]
async fn pangolin_untrusted_peer_spoofing_is_rejected() {
    let app = pangolin_app(&[]).await;
    // Everything right except the socket peer, plus a forged X-Forwarded-For.
    let h = [
        ("remote-email", "you@example.com"),
        ("x-aperture-proxy-secret", SECRET),
        ("x-forwarded-for", "172.20.0.2"),
        ("x-real-ip", "172.20.0.2"),
    ];
    assert_401(&send(&app, req("/api/v1/auth/me", &h, Some("192.0.2.10:5000"))).await, "pangolin");
    assert_401(&send(&app, req("/api/v1/map/config", &h, Some("192.0.2.10:5000"))).await, "pangolin");
    // No connect info at all → untrusted.
    assert_401(&send(&app, req("/api/v1/auth/me", &h, None)).await, "pangolin");
}

#[tokio::test]
async fn pangolin_wrong_or_missing_secret() {
    let app = pangolin_app(&[]).await;
    let wrong = [("remote-email", "you@example.com"), ("x-aperture-proxy-secret", "test-proxy-secret-0123456789abcdeX")];
    assert_401(&send(&app, req("/api/v1/auth/me", &wrong, Some(NEWT))).await, "pangolin");
    let missing = [("remote-email", "you@example.com")];
    assert_401(&send(&app, req("/api/v1/auth/me", &missing, Some(NEWT))).await, "pangolin");
    // Secret right but no identity header.
    let anon = [("x-aperture-proxy-secret", SECRET)];
    assert_401(&send(&app, req("/api/v1/auth/me", &anon, Some(NEWT))).await, "pangolin");
}

#[tokio::test]
async fn pangolin_allowlist_and_logout_url() {
    let app = pangolin_app(&[
        ("APERTURE_ALLOWED_USERS", "you@example.com"),
        ("APERTURE_LOGOUT_URL", "https://pangolin.example.com/"),
    ])
    .await;
    let ok = [("remote-email", "you@example.com"), ("x-aperture-proxy-secret", SECRET)];
    let r = send(&app, req("/api/v1/auth/me", &ok, Some(NEWT))).await;
    assert_eq!(r.json["logout_url"], "https://pangolin.example.com/");
    let other = [("remote-email", "other@example.com"), ("x-aperture-proxy-secret", SECRET)];
    assert_401(&send(&app, req("/api/v1/map/config", &other, Some(NEWT))).await, "pangolin");
}

#[tokio::test]
async fn proxy_header_mode_trusted_peers_only() {
    let app = app_from(
        &[
            ("APERTURE_AUTH", "proxy_header"),
            ("APERTURE_BIND", "0.0.0.0:8080"),
            ("APERTURE_TRUSTED_PROXIES", "10.0.0.0/8,fd00::/8"),
            ("APERTURE_PROXY_USER_HEADER", "X-Forwarded-Email"),
            ("APERTURE_TILES_DIR", "/nonexistent-aperture-tiles"),
        ],
        |_| {},
    )
    .await;
    let h = [("x-forwarded-email", "you@example.com")];
    let r = send(&app, req("/api/v1/auth/me", &h, Some("[fd00::5]:443"))).await;
    assert_eq!(r.json["user"], "you@example.com");
    assert_eq!(r.json["auth_mode"], "proxy_header");
    assert_401(&send(&app, req("/api/v1/auth/me", &h, Some("203.0.113.5:443"))).await, "proxy_header");
    // Pangolin's headers mean nothing in this mode.
    assert_401(&send(&app, req("/api/v1/auth/me", &[("remote-user", "you")], Some("10.0.0.5:1"))).await, "proxy_header");
}

// ------------------------------------------------------- proxy-safe headers

#[tokio::test]
async fn sse_is_not_buffered_or_compressed() {
    let app = app_from(&[("APERTURE_AUTH", "none"), ("APERTURE_TILES_DIR", "/nonexistent-aperture-tiles")], |_| {}).await;
    let r = app
        .clone()
        .oneshot(req("/api/v1/stream", &[("accept-encoding", "gzip, br")], None))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let h = r.headers();
    assert!(h["content-type"].to_str().unwrap().starts_with("text/event-stream"));
    assert_eq!(h["cache-control"], "no-cache");
    assert_eq!(h["x-accel-buffering"], "no");
    assert!(h.get("content-encoding").is_none(), "SSE must not be compressed");
    // The body is an endless stream; drop it.
}

#[tokio::test]
async fn cache_headers_for_api_spa_and_tiles() {
    let dir = std::env::temp_dir().join(format!("aperture-sso-tiles-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("basemap.pmtiles"), vec![7u8; 4096]).unwrap();
    let app = app_from(&[("APERTURE_AUTH", "none"), ("APERTURE_TILES_DIR", dir.to_str().unwrap())], |_| {}).await;

    let r = send(&app, req("/api/v1/map/config", &[], None)).await;
    assert_eq!(r.headers["cache-control"], "no-store");
    let r = send(&app, req("/", &[], None)).await;
    assert_eq!(r.headers["cache-control"], "no-store");
    let r = send(&app, req("/drives/12", &[], None)).await;
    assert_eq!(r.headers["cache-control"], "no-store");

    // PMTiles Range requests stay byte-exact: 206, uncompressed, not shared-cacheable.
    let r = send(&app, req("/tiles/basemap.pmtiles", &[("range", "bytes=0-127"), ("accept-encoding", "gzip, br")], None)).await;
    assert_eq!(r.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(r.headers["content-range"], "bytes 0-127/4096");
    assert_eq!(r.headers["accept-ranges"], "bytes");
    assert_eq!(r.headers["cache-control"], "private, max-age=3600, no-transform");
    assert!(r.headers.get("content-encoding").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}
