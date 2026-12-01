//! Ask Aperture + MCP integration tests: a local axum mock of the Anthropic
//! Messages API (scripted SSE streams: tool_use, refusal, max_tokens, errors)
//! against the throwaway Postgres (`scripts/test-db.sh up`). Skipped unless
//! `TEST_DATABASE_URL` is set. The real Anthropic API is never called; the
//! only key used is the obvious fake below.
//!
//! These live inside the crate because the AI client's base URL can only be
//! changed through a `#[cfg(test)]` seam (production always uses api.anthropic.com).

use std::{
    collections::{HashMap, VecDeque},
    io::Write,
    net::SocketAddr,
    sync::{Arc, Mutex as StdMutex, OnceLock},
};

use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, Method, Request, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::sync::Mutex;
use tower::ServiceExt;

use super::{
    agent::{MAX_ITERATIONS, SYSTEM_PROMPT},
    privacy::Privacy,
    tools::{Origin, ToolCtx},
};
use crate::{AppState, build_router, config::Config, mqtt::LiveHub, settings::KvStore};

static LOCK: Mutex<()> = Mutex::const_new(());
const KEY: &str = "sk-ant-test-xxxxxxxxxxxxxxxxxxxx";
/// Seeded DC session without a cost (tests/fixtures/seed.sql).
const CHARGE: i64 = 5;

// ------------------------------------------------------------------ log capture

static LOGS: OnceLock<Arc<StdMutex<Vec<u8>>>> = OnceLock::new();

#[derive(Clone)]
struct Buf(Arc<StdMutex<Vec<u8>>>);
impl Write for Buf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Captures every log line (TRACE, all crates) of this test binary.
fn logs() -> Arc<StdMutex<Vec<u8>>> {
    LOGS.get_or_init(|| {
        let buf = Arc::new(StdMutex::new(Vec::new()));
        let b2 = buf.clone();
        let sub = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(move || Buf(b2.clone()))
            .finish();
        let _ = tracing::subscriber::set_global_default(sub);
        buf
    })
    .clone()
}

fn assert_key_not_logged() {
    let l = logs();
    let text = String::from_utf8_lossy(&l.lock().unwrap()).to_string();
    assert!(!text.contains(KEY), "the API key leaked into the logs");
    assert!(!text.contains("sk-ant-test"), "a key prefix leaked into the logs");
}

// ------------------------------------------------------------------ mock Anthropic

enum Script {
    Sse(Vec<(&'static str, Value)>),
    Status(u16, Value),
}

#[derive(Default)]
struct Mock {
    script: StdMutex<VecDeque<Script>>,
    requests: StdMutex<Vec<(HeaderMap, Value)>>,
}

impl Mock {
    fn push(&self, s: Script) {
        self.script.lock().unwrap().push_back(s);
    }
    fn requests(&self) -> Vec<(HeaderMap, Value)> {
        self.requests.lock().unwrap().clone()
    }
}

async fn messages(State(m): State<Arc<Mock>>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    m.requests.lock().unwrap().push((headers.clone(), body));
    if headers.get("x-api-key").and_then(|v| v.to_str().ok()) != Some(KEY) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}}))).into_response();
    }
    let Some(s) = m.script.lock().unwrap().pop_front() else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"message": "script exhausted"}}))).into_response();
    };
    match s {
        Script::Status(code, v) => (StatusCode::from_u16(code).unwrap(), [("retry-after", "0")], Json(v)).into_response(),
        Script::Sse(events) => {
            let mut out = String::new();
            for (e, d) in events {
                out.push_str(&format!("event: {e}\ndata: {d}\n\n"));
            }
            ([("content-type", "text/event-stream")], out).into_response()
        }
    }
}

async fn start_mock() -> (String, Arc<Mock>) {
    let m = Arc::new(Mock::default());
    let app = Router::new().route("/v1/messages", post(messages)).with_state(m.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}"), m)
}

fn usage(input: u64, cache_read: u64, cache_write: u64) -> Value {
    json!({"input_tokens": input, "output_tokens": 1, "cache_read_input_tokens": cache_read, "cache_creation_input_tokens": cache_write})
}

fn start(u: Value) -> (&'static str, Value) {
    ("message_start", json!({"type": "message_start", "message": {"id": "msg_test", "type": "message", "role": "assistant", "model": "claude-opus-5-5", "content": [], "usage": u}}))
}

fn stop(reason: &str, out: u64, details: Value) -> Vec<(&'static str, Value)> {
    vec![
        ("message_delta", json!({"type": "message_delta", "delta": {"stop_reason": reason, "stop_details": details}, "usage": {"output_tokens": out}})),
        ("message_stop", json!({"type": "message_stop"})),
    ]
}

/// thinking block + text + parallel tool calls, stop_reason tool_use.
fn tool_turn(calls: &[(&str, &str, Value)], u: Value) -> Script {
    let mut ev = vec![
        start(u),
        ("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}})),
        ("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "sig-abc"}})),
        ("content_block_stop", json!({"type": "content_block_stop", "index": 0})),
        ("ping", json!({"type": "ping"})),
        ("content_block_start", json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}})),
        ("content_block_delta", json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Let me check."}})),
        ("content_block_stop", json!({"type": "content_block_stop", "index": 1})),
    ];
    for (n, (id, name, input)) in calls.iter().enumerate() {
        let i = n + 2;
        let s = input.to_string();
        let (a, b) = s.split_at(s.len() / 2);
        ev.push(("content_block_start", json!({"type": "content_block_start", "index": i, "content_block": {"type": "tool_use", "id": id, "name": name, "input": {}}})));
        ev.push(("content_block_delta", json!({"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": a}})));
        ev.push(("content_block_delta", json!({"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": b}})));
        ev.push(("content_block_stop", json!({"type": "content_block_stop", "index": i})));
    }
    ev.extend(stop("tool_use", 80, Value::Null));
    Script::Sse(ev)
}

fn text_turn(text: &str, reason: &str, u: Value) -> Script {
    let mut ev = vec![
        start(u),
        ("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})),
    ];
    for w in text.split_inclusive(' ') {
        ev.push(("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": w}})));
    }
    ev.push(("content_block_stop", json!({"type": "content_block_stop", "index": 0})));
    ev.extend(stop(reason, 40, Value::Null));
    Script::Sse(ev)
}

// ------------------------------------------------------------------ app

async fn pool() -> Option<PgPool> {
    let url = std::env::var("TEST_DATABASE_URL").ok()?;
    Some(PgPoolOptions::new().max_connections(5).connect(&url).await.expect("connect TEST_DATABASE_URL"))
}

struct TestApp {
    router: Router,
    st: AppState,
    _dir: tempfile::TempDir,
}

async fn app(pool: &PgPool, base: &str) -> TestApp {
    logs();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("secrets.env"), format!("APERTURE_ANTHROPIC_API_KEY={KEY}\n")).unwrap();
    let mut m: HashMap<String, String> = HashMap::new();
    m.insert("APERTURE_AUTH".into(), "none".into());
    m.insert("APERTURE_TILES_DIR".into(), "/nonexistent-aperture-tiles".into());
    m.insert("APERTURE_STATE_DIR".into(), dir.path().display().to_string());
    let cfg = Config::from_lookup(|k| m.get(k).cloned()).unwrap();
    let kv = KvStore::init(Some(pool.clone()), false).await;
    let st = AppState::new(cfg, Some(pool.clone()), Arc::new(LiveHub::new()), kv).with_ai_base_url(base);
    TestApp { router: build_router(st.clone()), st, _dir: dir }
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value, String) {
    let mut b = Request::builder().method(method.clone()).uri(uri);
    if method != Method::GET {
        b = b.header("x-aperture", "1");
    }
    let req = match body {
        Some(v) => b.header("content-type", "application/json").body(Body::from(v.to_string())).unwrap(),
        None => b.body(Body::empty()).unwrap(),
    };
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8_lossy(&bytes).to_string();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null), raw)
}

/// Posts a chat message and returns the parsed SSE events `(event, data)`.
async fn chat(app: &Router, body: Value) -> (StatusCode, Vec<(String, Value)>, String) {
    let (s, _, raw) = call(app, Method::POST, "/api/v1/ai/chat", Some(body)).await;
    let mut p = super::anthropic::SseParser::default();
    let ev = p.push(&raw).into_iter().map(|(e, d)| (e, serde_json::from_str(&d).unwrap_or(Value::Null))).collect();
    (s, ev, raw)
}

fn kinds(ev: &[(String, Value)]) -> Vec<String> {
    ev.iter().map(|(e, _)| e.clone()).collect()
}

async fn reset(pool: &PgPool) {
    for q in [
        "DELETE FROM aperture.ai_messages",
        "DELETE FROM aperture.ai_conversations",
        "DELETE FROM aperture.ai_proposals",
        "DELETE FROM aperture.ai_audit",
        "DELETE FROM aperture.ai_usage",
        "DELETE FROM aperture.mcp_clients",
        "DELETE FROM aperture.cost_sources",
        "DELETE FROM aperture.settings WHERE key = 'ai' OR key LIKE 'departure:%'",
    ] {
        let _ = sqlx::query(q).execute(pool).await;
    }
    sqlx::query("UPDATE charging_processes SET cost = NULL WHERE id = $1").bind(CHARGE as i32).execute(pool).await.unwrap();
}

async fn enable(a: &TestApp, extra: Value) {
    let mut body = json!({"enabled": true});
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    let (s, v, _) = call(&a.router, Method::PUT, "/api/v1/ai/settings", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

async fn cost_of(pool: &PgPool, id: i64) -> Option<f64> {
    sqlx::query_scalar("SELECT cost::float8 FROM charging_processes WHERE id = $1").bind(id as i32).fetch_one(pool).await.unwrap()
}

fn ctx(a: &TestApp, precise: bool) -> ToolCtx {
    ToolCtx {
        st: a.st.clone(),
        privacy: Privacy { precise },
        default_car: None,
        origin: Origin::Chat { conversation_id: "conv_test".into() },
        call_id: None,
        currency: "USD".into(),
    }
}

macro_rules! db_or_skip {
    () => {
        match pool().await {
            Some(p) => p,
            None => return eprintln!("TEST_DATABASE_URL not set; skipping"),
        }
    };
}

// ------------------------------------------------------------------ tests

#[tokio::test]
async fn settings_and_key_handling() {
    let pool = db_or_skip!();
    let _g = LOCK.lock().await;
    reset(&pool).await;
    let (base, mock) = start_mock().await;
    let a = app(&pool, &base).await;

    let (s, v, raw) = call(&a.router, Method::GET, "/api/v1/ai/settings", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["enabled"], false);
    assert_eq!(v["model"], "claude-opus-5-5");
    assert_eq!(v["effort"], "medium");
    assert_eq!(v["share_precise_locations"], false);
    assert_eq!(v["mcp_enabled"], false);
    assert_eq!(v["key"]["configured"], true);
    assert_eq!(v["key"]["source"], "settings");
    assert_eq!(v["key"]["last4"], "xxxx");
    assert_eq!(v["models"].as_array().unwrap().len(), 3);
    assert!(!raw.contains(KEY));

    // disabled → JSON 409 before any upstream call
    let (s, v, _) = call(&a.router, Method::POST, "/api/v1/ai/chat", Some(json!({"message": "hi"}))).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("ai_disabled")));

    // bad keys never reach the file; replace + clear work; CSRF required
    for bad in ["sk-live-notakey-xxxxxxxxxxxx", "sk-ant-x\nEVIL=1xxxxxxxxxxxxx", "sk-ant-has space-xxxxxxxxxx"] {
        let (s, _, _) = call(&a.router, Method::PUT, "/api/v1/ai/settings", Some(json!({"api_key": bad}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad:?}");
    }
    let req = Request::put("/api/v1/ai/settings").header("content-type", "application/json").body(Body::from("{}")).unwrap();
    assert_eq!(a.router.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
    let other = "sk-ant-test-yyyyyyyyyyyyyyyyzzzz";
    let (s, v, raw) = call(&a.router, Method::PUT, "/api/v1/ai/settings", Some(json!({"api_key": other, "model": "claude-sonnet-5-5", "monthly_cap_usd": 5}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["key"]["last4"], "zzzz");
    assert_eq!(v["model"], "claude-sonnet-5-5");
    assert!(!raw.contains(other));
    let (_, v, _) = call(&a.router, Method::PUT, "/api/v1/ai/settings", Some(json!({"clear_key": true}))).await;
    assert_eq!(v["key"]["configured"], false);
    let (s, v, _) = call(&a.router, Method::PUT, "/api/v1/ai/settings", Some(json!({"monthly_cap_usd": 5000}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    // the DB never stores the key
    let stored: String = sqlx::query_scalar("SELECT value::text FROM aperture.settings WHERE key = 'ai'").fetch_one(&pool).await.unwrap();
    assert!(!stored.contains("sk-ant"));
    // no key → 400 ai_not_configured, still no upstream call
    enable(&a, json!({})).await;
    let (s, v, _) = call(&a.router, Method::POST, "/api/v1/ai/chat", Some(json!({"message": "hi"}))).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("ai_not_configured")));
    assert!(mock.requests().is_empty(), "no outbound call without a key or while disabled");
    assert_key_not_logged();
}

#[tokio::test]
async fn loop_parallel_tools_request_shape_and_caching() {
    let pool = db_or_skip!();
    let _g = LOCK.lock().await;
    reset(&pool).await;
    let (base, mock) = start_mock().await;
    let a = app(&pool, &base).await;
    enable(&a, json!({})).await;

    mock.push(tool_turn(
        &[
            ("toolu_a", "search_charges", json!({"car_id": null, "from": "2026-10-01", "to": "2026-11-01", "kind": null, "place": null, "uncosted_only": null, "sort": null, "limit": 5})),
            ("toolu_b", "get_charge_stats", json!({"car_id": null, "from": "2026-10-01", "to": "2026-11-01", "bucket": "month"})),
            ("toolu_c", "no_such_tool", json!({})),
        ],
        usage(5000, 0, 4000),
    ));
    mock.push(text_turn("Charging cost you 42.00 USD last month.", "end_turn", usage(300, 4000, 200)));

    let (s, ev, _) = chat(&a.router, json!({"message": "What did charging cost me last month?", "timezone": "America/Los_Angeles"})).await;
    assert_eq!(s, StatusCode::OK);
    let k = kinds(&ev);
    assert_eq!(k.first().map(String::as_str), Some("conversation"));
    assert_eq!(k.last().map(String::as_str), Some("done"), "{ev:?}");
    let tools: Vec<&Value> = ev.iter().filter(|(e, _)| e == "tool").map(|(_, v)| v).collect();
    assert!(tools.iter().any(|t| t["id"] == "toolu_a" && t["status"] == "running" && t["label"] == "Charges"));
    assert!(tools.iter().any(|t| t["id"] == "toolu_a" && t["status"] == "ok"));
    assert!(tools.iter().any(|t| t["id"] == "toolu_c" && t["status"] == "error"));
    let text: String = ev.iter().filter(|(e, _)| e == "text").map(|(_, v)| v["delta"].as_str().unwrap()).collect();
    assert!(text.ends_with("Charging cost you 42.00 USD last month."));
    let done = &ev.last().unwrap().1;
    assert_eq!(done["stop_reason"], "end_turn");
    assert_eq!(done["usage"]["cache_read_input_tokens"], 4000);
    assert!(done["cost_usd"].as_f64().unwrap() > 0.0);

    let reqs = mock.requests();
    assert_eq!(reqs.len(), 2);
    for (h, b) in &reqs {
        assert_eq!(h["x-api-key"], KEY);
        assert_eq!(h["anthropic-version"], "2026-10-21");
        assert_eq!(h["anthropic-beta"], "server-side-fallback-2026-07-01");
        assert_eq!(b["model"], "claude-opus-5-5");
        assert_eq!(b["stream"], true);
        assert!((16_000..=32_000).contains(&b["max_tokens"].as_u64().unwrap()));
        assert_eq!(b["thinking"], json!({"type": "adaptive"}));
        assert_eq!(b["output_config"], json!({"effort": "medium"}));
        assert_eq!(b["tool_choice"], json!({"type": "auto"}));
        assert_eq!(b["fallbacks"], "default");
        for f in ["temperature", "top_p", "top_k"] {
            assert!(b.get(f).is_none(), "{f} must not be sent");
        }
        assert!(!b.to_string().contains("budget_tokens"));
        // stable prefix: static system prompt with a cache breakpoint; sorted strict tools
        assert_eq!(b["system"][0]["text"], SYSTEM_PROMPT);
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        let names: Vec<&str> = b["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted);
        assert!(b["tools"].as_array().unwrap().iter().all(|t| t["strict"] == true && t["input_schema"]["additionalProperties"] == false));
    }
    assert_eq!(reqs[0].1["tools"], reqs[1].1["tools"], "tool list is deterministic");
    // volatile context is in the user turn, not the system prompt
    let first_user = &reqs[0].1["messages"][0];
    assert!(first_user["content"][0]["text"].as_str().unwrap().contains("Current time (UTC)"));
    assert!(first_user["content"][0]["text"].as_str().unwrap().contains("America/Los_Angeles"));
    assert!(!SYSTEM_PROMPT.contains("Current time"));
    // second request: assistant content echoed unchanged (thinking + signature), then ONE user message with all results
    let msgs = reqs[1].1["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[1]["role"], "assistant");
    assert_eq!(msgs[1]["content"][0], json!({"type": "thinking", "thinking": "", "signature": "sig-abc"}));
    assert_eq!(msgs[1]["content"][2]["input"]["limit"], 5);
    let results = msgs[2]["content"].as_array().unwrap();
    assert_eq!(msgs[2]["role"], "user");
    assert_eq!(results.len(), 3, "all tool results in one message");
    assert!(results.iter().all(|r| r["type"] == "tool_result"));
    let ids: Vec<&str> = results.iter().map(|r| r["tool_use_id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["toolu_a", "toolu_b", "toolu_c"]);
    assert_eq!(results[2]["is_error"], true);
    assert!(results[0].get("is_error").is_none());
    assert_eq!(results.last().unwrap()["cache_control"]["type"], "ephemeral", "second breakpoint on the last block");

    // usage recorded (cache reads visible), conversation stored and viewable
    let (cr, n): (i64, i64) = sqlx::query_as("SELECT sum(cache_read_tokens)::int8, count(*)::int8 FROM aperture.ai_usage").fetch_one(&pool).await.unwrap();
    assert_eq!((cr, n), (4000, 2));
    let conv_id = ev[0].1["conversation_id"].as_str().unwrap().to_string();
    let (s, d, _) = call(&a.router, Method::GET, &format!("/api/v1/ai/conversations/{conv_id}"), None).await;
    assert_eq!(s, StatusCode::OK);
    let m = d["messages"].as_array().unwrap();
    assert_eq!(m.len(), 2);
    assert_eq!(m[0]["role"], "user");
    assert_eq!(m[0]["text"], "What did charging cost me last month?");
    assert_eq!(m[1]["tools"].as_array().unwrap().len(), 3);
    assert!(m[1]["text"].as_str().unwrap().contains("42.00 USD"));
    let (s, v, _) = call(&a.router, Method::GET, "/api/v1/ai/settings", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["usage"]["requests"], 2);
    assert_eq!(v["usage"]["cache_read_tokens"], 4000);

    // a follow-up in the same conversation replays the stored history first
    mock.push(text_turn("You're welcome.", "end_turn", usage(10, 4500, 0)));
    let (_, ev2, _) = chat(&a.router, json!({"conversation_id": conv_id, "message": "Thanks"})).await;
    assert_eq!(kinds(&ev2).last().map(String::as_str), Some("done"));
    let r3 = &mock.requests()[2].1;
    assert_eq!(r3["messages"].as_array().unwrap().len(), 5);
    assert_eq!(r3["messages"][1], reqs[1].1["messages"][1], "stored assistant turn replayed unchanged");
    assert_key_not_logged();
}

#[tokio::test]
async fn iteration_cap() {
    let pool = db_or_skip!();
    let _g = LOCK.lock().await;
    reset(&pool).await;
    let (base, mock) = start_mock().await;
    let a = app(&pool, &base).await;
    enable(&a, json!({"model": "claude-haiku-5-5", "effort": "low"})).await;
    for i in 0..MAX_ITERATIONS + 3 {
        let id = format!("toolu_{i}");
        mock.push(tool_turn(&[(Box::leak(id.into_boxed_str()), "list_geofences", json!({}))], usage(100, 0, 0)));
    }
    let (_, ev, _) = chat(&a.router, json!({"message": "loop forever"})).await;
    assert_eq!(mock.requests().len(), MAX_ITERATIONS, "at most 12 model calls per message");
    assert!(ev.iter().any(|(e, v)| e == "notice" && v["code"] == "iteration_limit"));
    assert_eq!(ev.last().unwrap().1["stop_reason"], "iteration_limit");
    // Haiku: no fallback beta / fallbacks field
    let (h, b) = &mock.requests()[0];
    assert!(h.get("anthropic-beta").is_none());
    assert!(b.get("fallbacks").is_none());
    assert_eq!(b["model"], "claude-haiku-5-5");
    assert_eq!(b["output_config"]["effort"], "low");
    assert_key_not_logged();
}

#[tokio::test]
async fn refusal_max_tokens_and_api_errors() {
    let pool = db_or_skip!();
    let _g = LOCK.lock().await;
    reset(&pool).await;
    let (base, mock) = start_mock().await;
    let a = app(&pool, &base).await;
    enable(&a, json!({})).await;

    // refusal: error event, the turn is discarded
    let mut ev = vec![start(usage(10, 0, 0))];
    ev.extend(stop("refusal", 0, json!({"type": "refusal", "category": "cyber", "explanation": null})));
    mock.push(Script::Sse(ev));
    let (_, ev, _) = chat(&a.router, json!({"message": "something declined"})).await;
    let last = &ev.last().unwrap();
    assert_eq!((last.0.as_str(), last.1["code"].as_str()), ("error", Some("refusal")));
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM aperture.ai_messages").fetch_one(&pool).await.unwrap();
    assert_eq!(n, 0, "refused turn not kept");

    // max_tokens in the middle of a tool call: discarded with an error
    let mut ev = vec![
        start(usage(10, 0, 0)),
        ("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "toolu_x", "name": "search_drives", "input": {}}})),
        ("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{\"limit\": "}})),
        ("content_block_stop", json!({"type": "content_block_stop", "index": 0})),
    ];
    ev.extend(stop("max_tokens", 16000, Value::Null));
    mock.push(Script::Sse(ev));
    let (_, ev, _) = chat(&a.router, json!({"message": "long"})).await;
    assert_eq!(ev.last().unwrap().1["code"], "max_tokens");

    // max_tokens on plain text: kept, with a notice
    mock.push(text_turn("A very long answer", "max_tokens", usage(10, 0, 0)));
    let (_, ev, _) = chat(&a.router, json!({"message": "long text"})).await;
    assert!(ev.iter().any(|(e, v)| e == "notice" && v["code"] == "max_tokens"));
    assert_eq!(ev.last().unwrap().1["stop_reason"], "max_tokens");

    // 5xx is retried once, then surfaces as ai_unavailable
    let before = mock.requests().len();
    mock.push(Script::Status(529, json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}})));
    mock.push(Script::Status(500, json!({"type": "error", "error": {"type": "api_error", "message": "boom"}})));
    let (_, ev, _) = chat(&a.router, json!({"message": "hi"})).await;
    assert_eq!(ev.last().unwrap().1["code"], "ai_unavailable");
    assert_eq!(mock.requests().len() - before, 2);

    // in-stream error event
    mock.push(Script::Sse(vec![start(usage(1, 0, 0)), ("error", json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}))]));
    let (_, ev, _) = chat(&a.router, json!({"message": "hi"})).await;
    assert_eq!(ev.last().unwrap().1["code"], "ai_unavailable");

    // 400 shows Anthropic's message; wrong key → ai_invalid_key
    mock.push(Script::Status(400, json!({"type": "error", "error": {"type": "invalid_request_error", "message": "messages: bad shape"}})));
    let (_, ev, _) = chat(&a.router, json!({"message": "hi"})).await;
    assert_eq!(ev.last().unwrap().1["code"], "ai_bad_request");
    assert!(ev.last().unwrap().1["message"].as_str().unwrap().contains("bad shape"));
    a.st.secrets.set(crate::secrets_file::ANTHROPIC_API_KEY, Some("sk-ant-test-wrongwrongwrongwrong")).unwrap();
    let (_, ev, raw) = chat(&a.router, json!({"message": "hi"})).await;
    assert_eq!(ev.last().unwrap().1["code"], "ai_invalid_key");
    assert!(!raw.contains("wrongwrong"));
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM aperture.ai_messages WHERE role = 'user' AND display IS NOT NULL").fetch_one(&pool).await.unwrap();
    assert_eq!(n, 1, "only the max_tokens text turn was kept");
    assert_key_not_logged();
    let l = logs();
    assert!(!String::from_utf8_lossy(&l.lock().unwrap()).contains("sk-ant-test-wrong"));
}

#[tokio::test]
async fn spend_cap_blocks_calls() {
    let pool = db_or_skip!();
    let _g = LOCK.lock().await;
    reset(&pool).await;
    let (base, mock) = start_mock().await;
    let a = app(&pool, &base).await;
    enable(&a, json!({"monthly_cap_usd": 0.05})).await;

    // the first call costs 0.06 USD (15k input tokens × $4/MTok) → the second is blocked
    mock.push(tool_turn(&[("toolu_1", "list_geofences", json!({}))], usage(15_000, 0, 0)));
    mock.push(text_turn("never sent", "end_turn", usage(1, 0, 0)));
    let (_, ev, _) = chat(&a.router, json!({"message": "hi"})).await;
    assert_eq!(mock.requests().len(), 1);
    assert!(ev.iter().any(|(e, v)| e == "error" && v["code"] == "spend_cap_reached"));
    assert_eq!(ev.last().unwrap().1["stop_reason"], "spend_cap");
    // now over the cap: rejected before streaming, no upstream call
    let (s, v, _) = call(&a.router, Method::POST, "/api/v1/ai/chat", Some(json!({"message": "again"}))).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("spend_cap_reached")));
    assert_eq!(mock.requests().len(), 1);
    let (_, v, _) = call(&a.router, Method::GET, "/api/v1/ai/settings", None).await;
    assert!(v["usage"]["spent_usd"].as_f64().unwrap() >= 0.06);
    assert_eq!(v["usage"]["remaining_usd"], 0.0);
    // cap 0 blocks everything
    reset(&pool).await;
    enable(&a, json!({"monthly_cap_usd": 0})).await;
    let (s, _, _) = call(&a.router, Method::POST, "/api/v1/ai/chat", Some(json!({"message": "x"}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_key_not_logged();
}

#[tokio::test]
async fn proposals_never_write_until_apply_and_undo() {
    let pool = db_or_skip!();
    let _g = LOCK.lock().await;
    reset(&pool).await;
    let (base, mock) = start_mock().await;
    let a = app(&pool, &base).await;
    enable(&a, json!({})).await;

    // the model proposes a cost through the chat loop
    mock.push(tool_turn(
        &[("toolu_p", "propose_charge_cost", json!({"charge_id": CHARGE, "cost": 12.34, "reason": "Matches the station's posted rate"}))],
        usage(100, 0, 0),
    ));
    mock.push(text_turn("I proposed a cost of 12.34 USD; it waits for your approval.", "end_turn", usage(100, 0, 0)));
    let (_, ev, _) = chat(&a.router, json!({"message": "fix the unpriced session"})).await;
    let proposal = ev.iter().find(|(e, _)| e == "proposal").expect("proposal event").1["proposal"].clone();
    assert_eq!(proposal["kind"], "charge_cost");
    assert_eq!(proposal["status"], "pending");
    assert_eq!(proposal["after"]["cost"], 12.34);
    assert_eq!(proposal["source_label"], "Ask Aperture");
    let tool_result = &mock.requests()[1].1["messages"][2]["content"][0]["content"];
    assert!(tool_result.as_str().unwrap().contains("pending_user_approval"));
    assert_eq!(cost_of(&pool, CHARGE).await, None, "proposing never writes");
    let id = proposal["id"].as_str().unwrap().to_string();

    // the conversation view carries the proposal card
    let conv = ev[0].1["conversation_id"].as_str().unwrap();
    let (_, d, _) = call(&a.router, Method::GET, &format!("/api/v1/ai/conversations/{conv}"), None).await;
    assert_eq!(d["messages"][1]["proposals"][0]["id"], id.as_str());

    // apply needs the CSRF header
    let req = Request::post(format!("/api/v1/ai/proposals/{id}/apply")).body(Body::empty()).unwrap();
    assert_eq!(a.router.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
    assert_eq!(cost_of(&pool, CHARGE).await, None);

    let (s, v, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{id}/apply"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "applied");
    assert_eq!(v["undoable"], true);
    assert_eq!(cost_of(&pool, CHARGE).await, Some(12.34));
    let (s, v, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{id}/apply"), None).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("proposal_not_pending")));
    // the charge reports cost_source manual
    let (_, c, _) = call(&a.router, Method::GET, &format!("/api/v1/charges/{CHARGE}"), None).await;
    assert_eq!(c["cost_source"], "manual");

    let (s, v, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{id}/undo"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "undone");
    assert_eq!(cost_of(&pool, CHARGE).await, None);
    let (s, _, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{id}/undo"), None).await;
    assert_eq!(s, StatusCode::CONFLICT);

    // stale: the target changed between proposing and applying
    let c = ctx(&a, false);
    let out = a.st.ai.registry.call(&c, "propose_charge_cost", json!({"charge_id": CHARGE, "cost": 9.99, "reason": "r"})).await.unwrap();
    let stale_id = out.proposal.unwrap().id;
    sqlx::query("UPDATE charging_processes SET cost = 1.00 WHERE id = $1").bind(CHARGE as i32).execute(&pool).await.unwrap();
    let (s, v, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{stale_id}/apply"), None).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("proposal_stale")));
    assert_eq!(cost_of(&pool, CHARGE).await, Some(1.0), "nothing written on a stale apply");
    sqlx::query("UPDATE charging_processes SET cost = NULL WHERE id = $1").bind(CHARGE as i32).execute(&pool).await.unwrap();

    // dismiss
    let out = a.st.ai.registry.call(&c, "propose_charge_cost", json!({"charge_id": CHARGE, "cost": 3.0, "reason": "r"})).await.unwrap();
    let did = out.proposal.unwrap().id;
    let (_, v, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{did}/dismiss"), None).await;
    assert_eq!(v["status"], "dismissed");
    let (s, _, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{did}/apply"), None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(cost_of(&pool, CHARGE).await, None);

    // geofence create → apply → undo removes it again
    let n0: i64 = sqlx::query_scalar("SELECT count(*) FROM geofences").fetch_one(&pool).await.unwrap();
    let out = a
        .st
        .ai
        .registry
        .call(&c, "propose_geofence", json!({"action": "create", "geofence_id": null, "name": "Demo Office", "latitude": 37.7749, "longitude": -122.4194,
            "radius_m": 75, "billing_type": null, "cost_per_unit": 0.25, "session_fee": null, "clear_pricing": null, "reason": "frequent stop"}))
        .await
        .unwrap();
    let gid = out.proposal.unwrap().id;
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM geofences").fetch_one(&pool).await.unwrap(), n0);
    let (s, v, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{gid}/apply"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM geofences").fetch_one(&pool).await.unwrap(), n0 + 1);
    let (s, _, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{gid}/undo"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM geofences").fetch_one(&pool).await.unwrap(), n0);

    // geofence update: stale when edited in between
    let out = a
        .st
        .ai
        .registry
        .call(&c, "propose_geofence", json!({"action": "update", "geofence_id": 2, "name": null, "latitude": null, "longitude": null,
            "radius_m": null, "billing_type": null, "cost_per_unit": 0.42, "session_fee": null, "clear_pricing": null, "reason": "work tariff"}))
        .await
        .unwrap();
    let uid = out.proposal.unwrap().id;
    let (s, v, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{uid}/apply"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let cpu: Option<f64> = sqlx::query_scalar("SELECT cost_per_unit::float8 FROM geofences WHERE id = 2").fetch_one(&pool).await.unwrap();
    assert_eq!(cpu, Some(0.42));
    let (s, _, _) = call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{uid}/undo"), None).await;
    assert_eq!(s, StatusCode::OK);
    let cpu: Option<f64> = sqlx::query_scalar("SELECT cost_per_unit::float8 FROM geofences WHERE id = 2").fetch_one(&pool).await.unwrap();
    assert_eq!(cpu, None);

    // departure plan apply/undo
    let out = a
        .st
        .ai
        .registry
        .call(&c, "propose_departure_plan", json!({"car_id": 1, "enabled": true, "time": "07:15", "days": [1, 2, 3, 4, 5], "timezone": "America/Los_Angeles", "target_soc": 80, "reason": "commute"}))
        .await
        .unwrap();
    let pid = out.proposal.unwrap().id;
    let (_, d0, _) = call(&a.router, Method::GET, "/api/v1/cars/1/departure", None).await;
    assert_eq!(d0["enabled"], false);
    call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{pid}/apply"), None).await;
    let (_, d1, _) = call(&a.router, Method::GET, "/api/v1/cars/1/departure", None).await;
    assert_eq!((d1["enabled"].as_bool(), d1["time"].as_str(), d1["target_soc"].as_i64()), (Some(true), Some("07:15"), Some(80)));
    call(&a.router, Method::POST, &format!("/api/v1/ai/proposals/{pid}/undo"), None).await;
    let (_, d2, _) = call(&a.router, Method::GET, "/api/v1/cars/1/departure", None).await;
    assert_eq!(d2["enabled"], false);

    // audit trail and list filter
    let (_, audit, _) = call(&a.router, Method::GET, "/api/v1/ai/audit", None).await;
    let actions: Vec<&str> = audit.as_array().unwrap().iter().map(|e| e["action"].as_str().unwrap()).collect();
    for want in ["propose", "apply", "undo", "dismiss"] {
        assert!(actions.contains(&want), "{want}");
    }
    let (_, pend, _) = call(&a.router, Method::GET, "/api/v1/ai/proposals?status=pending", None).await;
    assert!(pend.as_array().unwrap().iter().all(|p| p["status"] == "pending"));
    assert_key_not_logged();
}

#[tokio::test]
async fn location_redaction() {
    let pool = db_or_skip!();
    let _g = LOCK.lock().await;
    reset(&pool).await;
    let (base, _mock) = start_mock().await;
    let a = app(&pool, &base).await;
    let coarse = ctx(&a, false);
    let precise = ctx(&a, true);
    let decimals = |x: f64| {
        let s = format!("{x}");
        s.split('.').nth(1).map(str::len).unwrap_or(0)
    };
    fn coords(v: &Value, out: &mut Vec<f64>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    if (k == "latitude" || k == "longitude") && x.is_f64() {
                        out.push(x.as_f64().unwrap());
                    }
                    coords(x, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| coords(x, out)),
            _ => {}
        }
    }
    let reg = &a.st.ai.registry;
    for (tool, input) in [
        ("list_geofences", json!({})),
        ("search_charges", json!({"car_id": null, "from": null, "to": null, "kind": null, "place": null, "uncosted_only": null, "sort": null, "limit": 50})),
        ("search_drives", json!({"car_id": null, "from": null, "to": null, "place": null, "min_distance_km": null, "sort": null, "limit": 50})),
        ("get_live_state", json!({"car_id": null})),
        ("get_heatmap_summary", json!({"car_id": null, "from": null, "to": null, "metric": null, "top_n": 25})),
        ("get_charge_stats", json!({"car_id": null, "from": null, "to": null, "bucket": null})),
    ] {
        let v = reg.call(&coarse, tool, input.clone()).await.unwrap_or_else(|e| panic!("{tool}: {e:?}")).value;
        let text = v.to_string();
        for street in ["Example Street", "Sample Avenue", "Polk Street", "Embarcadero"] {
            assert!(!text.contains(street), "{tool} leaked a street address: {text}");
        }
        assert!(!text.contains("5YJ3E1EA0XF000000"), "{tool} leaked a VIN");
        let mut cs = vec![];
        coords(&v, &mut cs);
        assert!(cs.iter().all(|c| decimals(*c) <= 2), "{tool} has precise coordinates: {cs:?}");
        if tool == "get_heatmap_summary" {
            assert!(v["resolution"].as_u64().unwrap() <= 7);
        }
        let p = reg.call(&precise, tool, input).await.unwrap().value;
        if tool == "list_geofences" {
            let mut cs = vec![];
            coords(&p, &mut cs);
            assert!(cs.iter().any(|c| decimals(*c) > 2), "precise sharing keeps detail");
        }
    }
    let v = reg.call(&coarse, "list_cars", json!({})).await.unwrap().value;
    assert!(!v.to_string().to_lowercase().contains("vin"));
    // strict schemas reject unknown fields from MCP clients
    let e = reg.call(&coarse, "list_geofences", json!({"evil": 1})).await.unwrap_err();
    assert!(matches!(e, super::tools::ToolError::Invalid(_)));
}

#[tokio::test]
async fn mcp_token_auth_and_tool_list() {
    use rmcp::{
        ServiceExt,
        model::CallToolRequestParams,
        transport::{StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig},
    };
    let pool = db_or_skip!();
    let _g = LOCK.lock().await;
    reset(&pool).await;
    let (base, mock) = start_mock().await;
    let a = app(&pool, &base).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = a.router.clone();
    let server = tokio::spawn(async move { axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await });
    let url = format!("http://{addr}/mcp");
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}});

    // off by default
    let r = http.post(&url).header("accept", "application/json, text/event-stream").header("content-type", "application/json").body(init.to_string()).send().await.unwrap();
    assert_eq!(r.status(), 404);
    enable(&a, json!({"enabled": false, "mcp_enabled": true})).await;
    // no / bad token → 401 with WWW-Authenticate
    let r = http.post(&url).header("accept", "application/json, text/event-stream").header("content-type", "application/json").body(init.to_string()).send().await.unwrap();
    assert_eq!(r.status(), 401);
    assert!(r.headers().get("www-authenticate").unwrap().to_str().unwrap().starts_with("Bearer"));
    let r = http
        .post(&url)
        .bearer_auth("apmcp_00000000_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        .header("accept", "application/json, text/event-stream")
        .header("content-type", "application/json").body(init.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // create a client: the token is shown once, only a hash is stored
    let (s, created, _) = call(&a.router, Method::POST, "/api/v1/ai/mcp/clients", Some(json!({"name": "Claude Code"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{created}");
    let token = created["token"].as_str().unwrap().to_string();
    let cid = created["client"]["id"].as_str().unwrap().to_string();
    let hash: String = sqlx::query_scalar("SELECT token_hash FROM aperture.mcp_clients WHERE id = $1").bind(&cid).fetch_one(&pool).await.unwrap();
    assert!(hash.starts_with("$argon2") && !hash.contains(&token));
    let (_, list, raw) = call(&a.router, Method::GET, "/api/v1/ai/mcp/clients", None).await;
    assert!(!raw.contains(&token));
    assert!(list[0]["last_used_at"].is_null());

    // a browser Origin is rejected even with a valid token
    let r = http
        .post(&url)
        .bearer_auth(&token)
        .header("origin", "https://evil.example")
        .header("accept", "application/json, text/event-stream")
        .header("content-type", "application/json").body(init.to_string())
        .send()
        .await
        .unwrap();
    assert!(r.status().is_client_error(), "{}", r.status());

    // the official rmcp client: same tool list as the registry
    let transport = StreamableHttpClientTransport::from_config(StreamableHttpClientTransportConfig::with_uri(url.clone()).auth_header(token.clone()));
    let client = ().serve(transport).await.expect("mcp connect");
    let tools = client.list_all_tools().await.unwrap();
    let mut names: Vec<String> = tools.iter().map(|t| t.name.to_string()).collect();
    names.sort();
    let want: Vec<String> = a.st.ai.registry.iter().map(|t| t.name().to_string()).collect();
    assert_eq!(names, want);
    let ro = tools.iter().find(|t| t.name == "list_geofences").unwrap();
    assert_eq!(ro.annotations.as_ref().unwrap().read_only_hint, Some(true));
    let r = client.call_tool(CallToolRequestParams::new("list_geofences").with_arguments(serde_json::Map::new())).await.unwrap();
    assert_ne!(r.is_error, Some(true));
    assert!(r.structured_content.unwrap()["geofences"].as_array().unwrap().len() >= 2);
    // write tools only propose, from the MCP client
    let mut args = serde_json::Map::new();
    args.insert("charge_id".into(), json!(CHARGE));
    args.insert("cost".into(), json!(7.5));
    args.insert("reason".into(), json!("from MCP"));
    let r = client.call_tool(CallToolRequestParams::new("propose_charge_cost").with_arguments(args)).await.unwrap();
    let v = r.structured_content.unwrap();
    assert_eq!(v["status"], "pending_user_approval");
    assert_eq!(cost_of(&pool, CHARGE).await, None);
    let (_, pend, _) = call(&a.router, Method::GET, "/api/v1/ai/proposals?status=pending", None).await;
    assert_eq!(pend[0]["source"], "mcp");
    assert_eq!(pend[0]["source_label"], "MCP: Claude Code");
    let _ = client.cancel().await;

    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let (_, list, _) = call(&a.router, Method::GET, "/api/v1/ai/mcp/clients", None).await;
    assert!(!list[0]["last_used_at"].is_null(), "last used is tracked");

    // revoke → 401 even though the verification was cached
    let (s, _, _) = call(&a.router, Method::DELETE, &format!("/api/v1/ai/mcp/clients/{cid}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let r = http.post(&url).bearer_auth(&token).header("accept", "application/json, text/event-stream").header("content-type", "application/json").body(init.to_string()).send().await.unwrap();
    assert_eq!(r.status(), 401);
    // MCP never calls the AI provider
    assert!(mock.requests().is_empty());
    server.abort();
    let l = logs();
    assert!(!String::from_utf8_lossy(&l.lock().unwrap()).contains(&token), "MCP token leaked into the logs");
    assert_key_not_logged();
}
