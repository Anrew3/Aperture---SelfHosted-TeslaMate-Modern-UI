//! Smart charging: the automation is unreachable unless car control is compiled
//! in AND enabled, and when it is, commands go through the car-commands service
//! (allowlist, rate limit, audit log) to a local axum mock of TeslaMateApi on
//! 127.0.0.1. No database, no real car, no real URL or token.
//!
//! Run both ways:
//!   cargo test --test smart_charge                         # read-only build
//!   cargo test --test smart_charge --features car-control  # control-capable build

use std::{collections::HashMap, sync::Arc};

use aperture::{AppState, build_router, config::Config, mqtt::LiveHub, settings::KvStore};
use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

fn config(env: &[(&str, &str)]) -> Config {
    let mut m: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    m.entry("APERTURE_AUTH".into()).or_insert("none".into());
    m.insert("APERTURE_TILES_DIR".into(), "/nonexistent-aperture-tiles".into());
    Config::from_lookup(|k| m.get(k).cloned()).unwrap()
}

fn state(cfg: Config) -> AppState {
    AppState::new(cfg, None, Arc::new(LiveHub::new()), KvStore::memory_only())
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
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
    (status, if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) })
}

/// Car control off (either layer): advisory only. Automation is unavailable and cannot be switched on.
async fn assert_advisory_only(app: &Router) {
    let (s, v) = call(app, Method::GET, "/api/v1/cars/1/smart-charge", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["automation"]["available"], false, "{v}");
    assert_eq!(v["automation"]["active"], false);
    assert_eq!(v["status"], "off");
    let (s, v) = call(app, Method::PUT, "/api/v1/cars/1/smart-charge", Some(json!({"enabled": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["settings"]["enabled"], true);
    let (s, v) = call(app, Method::PUT, "/api/v1/cars/1/smart-charge", Some(json!({"automation": true, "confirm": true}))).await;
    assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("car_control_disabled")), "{v}");
    let (_, v) = call(app, Method::GET, "/api/v1/cars/1/smart-charge", None).await;
    assert_eq!(v["settings"]["automation"], false);
    // Turning it off is always fine; bad values are rejected.
    let (s, _) = call(app, Method::PUT, "/api/v1/cars/1/smart-charge", Some(json!({"automation": false}))).await;
    assert_eq!(s, StatusCode::OK);
    for bad in [json!({"default_power_kw": 0}), json!({"default_power_kw": 500}), json!({"nope": 1})] {
        let (s, _) = call(app, Method::PUT, "/api/v1/cars/1/smart-charge", Some(bad.clone())).await;
        assert!(s.is_client_error(), "{bad}: {s}");
    }
    // CSRF guard as for every mutation.
    let req = Request::builder()
        .method(Method::PUT)
        .uri("/api/v1/cars/1/smart-charge")
        .header("content-type", "application/json")
        .body(Body::from(json!({"enabled": false}).to_string()))
        .unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn runtime_off_is_advisory_only() {
    let st = state(config(&[("APERTURE_CAR_CONTROL", "off")]));
    assert_advisory_only(&build_router(st)).await;
}

#[cfg(not(feature = "car-control"))]
#[tokio::test]
async fn not_compiled_in_is_advisory_only() {
    // Even with the switch on, a read-only build has no scheduler (the module does not exist).
    let st = state(config(&[
        ("APERTURE_CAR_CONTROL", "on"),
        ("TESLAMATEAPI_URL", "http://127.0.0.1:9"),
        ("TESLAMATEAPI_TOKEN", "<API_TOKEN>"),
    ]));
    assert_advisory_only(&build_router(st)).await;
}

#[cfg(feature = "car-control")]
mod enabled {
    use super::*;
    use std::sync::Mutex;

    use aperture::{
        config::CarControlConfig,
        mqtt::LiveState,
        settings::DeparturePlan,
        smart_charge::{
            CapacitySource, GeofenceRef, Inputs, SmartChargeSettings,
            scheduler::{self, Cmd},
        },
        tariff::{Rate, RateRule, RateSchedule, WeekTime},
    };
    use axum::{
        Json,
        extract::{OriginalUri, State},
        response::IntoResponse,
        routing::post,
    };
    use chrono::{DateTime, Utc, Weekday};

    const TOKEN: &str = "test-token-0123456789abcdef0123456789"; // gitleaks:allow (test literal, mock only)

    #[derive(Default)]
    struct Mock {
        seen: Mutex<Vec<(String, Value)>>,
    }

    async fn handler(State(m): State<Arc<Mock>>, OriginalUri(uri): OriginalUri, body: String) -> axum::response::Response {
        m.seen.lock().unwrap().push((uri.path().to_string(), serde_json::from_str(&body).unwrap_or(Value::Null)));
        Json(json!({"response": {"result": true, "reason": ""}})).into_response()
    }

    async fn mock() -> (String, Arc<Mock>) {
        aperture::egress::testing::allow_loopback();
        let m = Arc::new(Mock::default());
        let r = Router::new()
            .route("/api/v1/cars/{id}/command/{cmd}", post(handler))
            .route("/api/v1/cars/{id}/wake_up", post(handler))
            .with_state(m.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
        (format!("http://{addr}"), m)
    }

    fn enabled_cfg(url: &str, extra: &[(&str, &str)]) -> Config {
        let mut env = vec![("APERTURE_CAR_CONTROL", "on"), ("TESLAMATEAPI_URL", url), ("TESLAMATEAPI_TOKEN", TOKEN)];
        env.extend_from_slice(extra);
        let mut c = config(&env);
        if let CarControlConfig::Enabled(t) = &mut c.car_control {
            t.min_interval = std::time::Duration::ZERO;
        }
        c
    }

    fn utc(s: &str) -> DateTime<Utc> {
        aperture::time::parse_iso(s).unwrap()
    }

    /// A real tariff schedule: 0.10 every night 00:00–05:00 UTC, 0.40 otherwise.
    fn night_cheap() -> RateSchedule {
        let days = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun];
        let rules = days
            .iter()
            .map(|d| RateRule {
                name: "Night".into(),
                start: WeekTime::new(*d, 0, 0),
                end: WeekTime::new(*d, 5, 0),
                months: None,
                rate: Rate::PerKwh(0.10),
                priority: 0,
            })
            .collect();
        RateSchedule { timezone: "UTC".into(), default: Rate::PerKwh(0.40), rules, session_fee: None }
    }

    /// Plugged in at "Home" (cheap 00:00–05:00 UTC), 40 % → 80 %.
    fn inputs(automation: bool) -> Inputs {
        let mut live = LiveState::new(1);
        live.state = Some("online".into());
        live.battery_level = Some(40.0);
        live.charge_limit_soc = Some(90.0);
        live.plugged_in = Some(true);
        let mut dep = DeparturePlan::default_for(1);
        dep.enabled = true;
        dep.time = "07:00".into();
        dep.days = vec![];
        dep.target_soc = Some(80);
        let mut settings = SmartChargeSettings::default_for(1);
        settings.enabled = true;
        settings.automation = automation;
        settings.automation_enabled_by = Some("demo@example.com".into());
        Inputs {
            settings,
            departure: dep,
            live: Some(live),
            capacity: Some((75.0, CapacitySource::Estimate)),
            geofence: Some(GeofenceRef { id: 3, name: "Home".into() }),
            rates: Some(Arc::new(night_cheap())),
            last_session_kw: Some(7.5),
        }
    }

    #[tokio::test]
    async fn runtime_off_never_reaches_teslamateapi() {
        let (url, m) = mock().await;
        let st = state(config(&[("APERTURE_CAR_CONTROL", "off"), ("TESLAMATEAPI_URL", &url), ("TESLAMATEAPI_TOKEN", TOKEN)]));
        assert!(st.smart_charge.is_none() && st.control.is_none());
        assert!(scheduler::spawn(st.clone()).is_none(), "no scheduler task");
        // Even a forced step with automation "on" in its inputs does nothing.
        for t in ["2026-12-02T00:00:00Z", "2026-12-02T01:00:00Z", "2026-12-01T20:00:00Z"] {
            assert_eq!(scheduler::drive(&st, 1, &inputs(true), utc(t)).await, None);
        }
        assert_advisory_only(&build_router(st)).await;
        assert!(m.seen.lock().unwrap().is_empty(), "the mock must never be called");
    }

    #[tokio::test]
    async fn enabled_goes_through_the_command_service() {
        let (url, m) = mock().await;
        let st = state(enabled_cfg(&url, &[]));
        let app = build_router(st.clone());
        let (_, v) = call(&app, Method::GET, "/api/v1/cars/1/smart-charge", None).await;
        assert_eq!(v["automation"]["available"], true, "{v}");
        assert_eq!(v["automation"]["active"], false);
        // Needs explicit confirmation.
        let (s, v) = call(&app, Method::PUT, "/api/v1/cars/1/smart-charge", Some(json!({"enabled": true, "automation": true}))).await;
        assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::BAD_REQUEST, Some("confirmation_required")), "{v}");
        let (s, v) = call(&app, Method::PUT, "/api/v1/cars/1/smart-charge", Some(json!({"enabled": true, "automation": true, "confirm": true}))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!((v["automation"]["active"].as_bool(), v["settings"]["automation"].as_bool()), (Some(true), Some(true)));
        // Pause = kill switch.
        let (_, v) = call(&app, Method::PUT, "/api/v1/cars/1/smart-charge", Some(json!({"paused": true}))).await;
        assert_eq!((v["automation"]["active"].as_bool(), v["automation"]["state"].as_str()), (Some(false), Some("paused")), "{v}");
        let mut paused = inputs(true);
        paused.settings.paused = true;
        assert_eq!(scheduler::drive(&st, 1, &paused, utc("2026-12-02T00:00:00Z")).await, None);
        assert!(m.seen.lock().unwrap().is_empty());

        // Outside the window: nothing. Inside: limit, then start, via the real CarControl → mock TeslaMateApi.
        let mut i = inputs(true);
        assert_eq!(scheduler::drive(&st, 1, &i, utc("2026-12-01T20:00:00Z")).await, None);
        assert_eq!(scheduler::drive(&st, 1, &i, utc("2026-12-02T00:00:00Z")).await, Some(Cmd::SetChargeLimit(80)));
        i.live.as_mut().unwrap().charge_limit_soc = Some(80.0);
        assert_eq!(scheduler::drive(&st, 1, &i, utc("2026-12-02T00:00:30Z")).await, Some(Cmd::ChargeStart));
        let seen = m.seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0], ("/api/v1/cars/1/command/set_charge_limit".to_string(), json!({"percent": 80})));
        assert_eq!(seen[1].0, "/api/v1/cars/1/command/charge_start");

        // Audit log: via smart_charge, attributed to the user who confirmed automation.
        let (_, log) = call(&app, Method::GET, "/api/v1/commands/log", None).await;
        let log = log.as_array().unwrap();
        assert_eq!(log.len(), 2);
        assert!(log.iter().all(|e| e["via"] == "smart_charge" && e["user"] == "demo@example.com" && e["result"] == "ok"), "{log:?}");
        assert_eq!(log[0]["command"], "charge_start");
    }

    #[tokio::test]
    async fn allowlist_without_charge_commands_disables_automation() {
        let (url, m) = mock().await;
        let st = state(enabled_cfg(&url, &[("APERTURE_CAR_COMMANDS", "door_lock,charge_start")]));
        assert!(scheduler::spawn(st.clone()).is_none());
        assert_eq!(scheduler::drive(&st, 1, &inputs(true), utc("2026-12-02T00:00:00Z")).await, None);
        let app = build_router(st);
        let (_, v) = call(&app, Method::GET, "/api/v1/cars/1/smart-charge", None).await;
        assert_eq!(v["automation"]["available"], false);
        let (s, v) = call(&app, Method::PUT, "/api/v1/cars/1/smart-charge", Some(json!({"automation": true, "confirm": true}))).await;
        assert_eq!((s, v["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("commands_not_allowed")), "{v}");
        assert!(m.seen.lock().unwrap().is_empty());
    }
}
