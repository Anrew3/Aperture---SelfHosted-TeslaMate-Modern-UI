//! Integration tests for "Can I make it?" and parking history, against the
//! `teslamate_insights` database (`tests/fixtures/seed_insights.sql`, loaded by
//! `scripts/test-db.sh`). Read-only. Skipped unless `TEST_DATABASE_URL` is set.
//!
//! The fixture: Home (geofence 1, Civic Center SF) → Gilroy (DC charge) →
//! Monterey, back to Home 180 km, two short errands to the Ferry Building, and a
//! final home charge. No MQTT, so live state comes from the latest DB position
//! (the last home charge, 25 %).

use std::{collections::HashMap, sync::Arc};

use aperture::{
    AppState, build_router,
    ai::{
        privacy::Privacy,
        tools::{Origin, ToolCtx},
    },
    config::Config,
    mqtt::LiveHub,
    settings::KvStore,
};
use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tower::ServiceExt;

async fn pool() -> Option<PgPool> {
    let url = std::env::var("TEST_DATABASE_URL").ok()?;
    let (base, _) = url.rsplit_once('/')?;
    let url = format!("{base}/teslamate_insights");
    Some(PgPoolOptions::new().max_connections(5).connect(&url).await.expect("connect teslamate_insights"))
}

fn state(pool: PgPool) -> AppState {
    let m: HashMap<String, String> = [("APERTURE_AUTH", "none"), ("APERTURE_TILES_DIR", "/nonexistent-aperture-tiles"), ("APERTURE_STATE_DIR", "/nonexistent-aperture-state")]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let cfg = Config::from_lookup(|k| m.get(k).cloned()).unwrap();
    AppState::new(cfg, Some(pool), Arc::new(LiveHub::new()), KvStore::memory_only())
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

async fn get(app: &Router, uri: &str) -> Value {
    let (s, v) = call(app, Method::GET, uri, None).await;
    assert_eq!(s, StatusCode::OK, "{uri}: {v}");
    v
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

macro_rules! setup {
    () => {{
        let Some(pool) = pool().await else {
            eprintln!("TEST_DATABASE_URL not set; skipping");
            return;
        };
        let st = state(pool);
        (build_router(st.clone()), st)
    }};
}

const MONTEREY_ADDRESS: i64 = 3;

#[tokio::test]
async fn place_search() {
    let (app, _st) = setup!();
    let top = get(&app, "/api/v1/cars/1/places/search").await;
    let top = top.as_array().unwrap();
    assert_eq!(top[0]["kind"], "geofence");
    assert_eq!(top[0]["label"], "Home");
    assert_eq!(top[0]["visits"], 2);
    assert_eq!(top.len(), 4, "{top:?}");
    let hits = get(&app, "/api/v1/cars/1/places/search?q=monter").await;
    assert_eq!(hits.as_array().unwrap().len(), 1);
    assert_eq!(hits[0]["kind"], "address");
    assert_eq!(hits[0]["id"], MONTEREY_ADDRESS);
    // LIKE wildcards are literal
    assert_eq!(get(&app, "/api/v1/cars/1/places/search?q=%25").await, json!([]));
    let (s, _) = call(&app, Method::GET, &format!("/api/v1/cars/1/places/search?q={}", "x".repeat(101)), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(&app, Method::GET, "/api/v1/cars/99/places/search", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn range_matches_a_past_drive() {
    let (app, _st) = setup!();
    let p = get(&app, &format!("/api/v1/cars/1/range?address_id={MONTEREY_ADDRESS}&start_soc=90")).await;
    // origin: the latest DB position (home charge)
    assert_eq!(p["origin"]["source"], "live");
    assert_eq!(p["destination"]["label"], "Monterey, Monterey");
    // the 180 km drive back from Monterey, reversed
    assert_eq!(p["route"]["source"], "past_drive");
    assert_eq!(p["route"]["distance_km"], 180.0);
    assert_eq!(p["route"]["reversed"], true);
    assert_eq!(p["route"]["matched_drives"], 1);
    assert_eq!(p["route"]["detour_factor"], Value::Null);
    // temperature from the drives (15 °C), capacity from charging history
    assert_eq!(p["temp_source"], "history");
    assert_eq!(f(&p["outside_temp_c"]), 15.0);
    assert_eq!(p["model"]["capacity_source"], "estimate");
    assert_eq!(p["model"]["base_source"], "history");
    assert_eq!(p["model"]["samples"], 5);
    assert_eq!(p["model"]["regen_source"], "default");
    assert!(f(&p["model"]["climate_kw"]) > 0.0);
    let (a10, a50, a90) = (f(&p["arrival"]["p10"]), f(&p["arrival"]["p50"]), f(&p["arrival"]["p90"]));
    assert!(a10 < a50 && a50 < a90, "{}", p["arrival"]);
    assert!(a50 > 40.0 && a50 < 70.0, "{a50}");
    assert_eq!(p["verdict"], "yes");
    assert!(p["headline"].as_str().unwrap().starts_with("Yes, with ~"), "{}", p["headline"]);
    assert_eq!(p["return"], Value::Null);
    // long trip: the DC charger used in Gilroy is on the way
    let ch = p["chargers"].as_array().unwrap();
    assert_eq!(ch.len(), 1, "{ch:?}");
    assert_eq!(ch[0]["sessions"], 1);
    assert!(f(&ch[0]["along_km"]) > 50.0);

    // not enough charge → charge first, with the minimum departure SoC
    let low = get(&app, &format!("/api/v1/cars/1/range?address_id={MONTEREY_ADDRESS}&start_soc=30")).await;
    assert_eq!(low["verdict"], "charge_first");
    let min = f(&low["min_departure_soc"]);
    assert!(min > 40.0 && min < 70.0, "{min}");
    assert!(low["headline"].as_str().unwrap().starts_with("Charge to "), "{}", low["headline"]);

    // round trip: back home with less
    let rt = get(&app, &format!("/api/v1/cars/1/range?address_id={MONTEREY_ADDRESS}&start_soc=100&round_trip=true&temp_c=0")).await;
    assert_eq!(rt["temp_source"], "input");
    assert_eq!(rt["route"]["duration_min"], 140.0);
    assert!(f(&rt["return"]["p50"]) < f(&rt["arrival"]["p50"]));
    assert!(f(&rt["model"]["climate_kwh"]) > f(&p["model"]["climate_kwh"]));
    assert_eq!(rt["verdict"], "yes", "360 km at 0 °C just fits: {}", rt["return"]);
    assert!(f(&rt["return"]["p10"]) < 15.0);
    // with a 15 % reserve only the median case makes it
    let tight = get(&app, &format!("/api/v1/cars/1/range?address_id={MONTEREY_ADDRESS}&start_soc=100&round_trip=true&temp_c=0&reserve_pct=15")).await;
    assert_eq!(tight["verdict"], "tight");
    assert!(tight["headline"].as_str().unwrap().starts_with("Probably, with ~"));
}

#[tokio::test]
async fn range_estimates_without_a_match() {
    let (app, _st) = setup!();
    // Sacramento: never driven there
    let p = get(&app, "/api/v1/cars/1/range?lat=38.5816&lon=-121.4944&label=Capitol&start_soc=80&climate=false").await;
    assert_eq!(p["route"]["source"], "estimate");
    assert_eq!(p["route"]["detour_factor"], 1.25);
    let straight = f(&p["route"]["straight_km"]);
    assert!((f(&p["route"]["distance_km"]) - straight * 1.25).abs() < 0.2);
    assert_eq!(p["destination"]["label"], "Capitol");
    assert_eq!(p["model"]["climate_kwh"], 0.0);
    // explicit origin; a past drive's end point as destination
    let p = get(&app, "/api/v1/cars/1/range?drive_id=4&origin_lat=37.7793&origin_lon=-122.4193").await;
    assert_eq!(p["origin"]["source"], "input");
    assert_eq!(p["start_soc_source"], "live");
    assert_eq!(f(&p["start_soc"]), 25.0);
    assert_eq!(p["route"]["source"], "past_drive");
    assert_eq!(p["route"]["matched_drives"], 2, "out and back to the Ferry Building");
    assert_eq!(p["chargers"], json!([]), "short trip with a yes");
    assert_eq!(p["verdict"], "yes");

    for bad in [
        "/api/v1/cars/1/range",
        "/api/v1/cars/1/range?geofence_id=1&address_id=3",
        "/api/v1/cars/1/range?lat=37.0",
        "/api/v1/cars/1/range?geofence_id=1&start_soc=0",
        "/api/v1/cars/1/range?geofence_id=1&reserve_pct=90",
        "/api/v1/cars/1/range?geofence_id=1&nope=1",
    ] {
        let (s, v) = call(&app, Method::GET, bad, None).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    let (s, _) = call(&app, Method::GET, "/api/v1/cars/1/range?geofence_id=999", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&app, Method::GET, "/api/v1/cars/99/range?geofence_id=1", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ion_can_i_make_it() {
    let (_app, st) = setup!();
    let ctx = ToolCtx {
        st: st.clone(),
        privacy: Privacy { precise: false },
        default_car: None,
        origin: Origin::Chat { conversation_id: "conv_range_test".into() },
        call_id: None,
        currency: "USD".into(),
    };
    let input = json!({"car_id": null, "destination": "Monterey", "start_soc": 90, "outside_temp_c": null, "round_trip": null, "reserve_pct": null});
    let out = st.ai.registry.call(&ctx, "can_i_make_it", input).await.unwrap();
    let v = out.value;
    assert_eq!(v["verdict"], "yes");
    assert_eq!(v["route"]["source"], "past_drive");
    // coarse privacy: ~1 km coordinates, the address label reduced to the city
    assert_eq!(f(&v["destination"]["latitude"]), 36.6);
    assert_eq!(v["destination"]["label"], "Monterey");
    // coordinates as a destination; unknown names are a clear error
    let input = json!({"car_id": 1, "destination": "37.7955, -122.3937", "start_soc": null, "outside_temp_c": 12, "round_trip": true, "reserve_pct": 5});
    let v = st.ai.registry.call(&ctx, "can_i_make_it", input).await.unwrap().value;
    assert_eq!(v["round_trip"], true);
    assert_eq!(v["reserve_pct"], 5.0);
    let input = json!({"car_id": null, "destination": "Atlantis", "start_soc": null, "outside_temp_c": null, "round_trip": null, "reserve_pct": null});
    let e = st.ai.registry.call(&ctx, "can_i_make_it", input).await.unwrap_err();
    assert!(e.message().contains("not found"), "{e:?}");
}

#[tokio::test]
async fn parking_stays_heatmap_spots() {
    let (app, _st) = setup!();
    let all = get(&app, "/api/v1/cars/1/parking/stays").await;
    let items = all["items"].as_array().unwrap();
    assert_eq!(items.len(), 5, "{items:#?}");
    // newest first: still parked at home after the errand, with the night charge
    assert_eq!(items[0]["end"], Value::Null);
    assert_eq!(items[0]["drive_id"], 5);
    assert_eq!(items[0]["place"]["geofence_name"], "Home");
    assert_eq!(items[0]["charged"], true);
    // the long wait at home before the errands: 30 → 29 %
    let home = &items[2];
    assert_eq!(home["start"], "2026-11-15T18:20:00Z");
    assert_eq!(home["end"], "2026-11-20T09:00:00Z");
    assert_eq!(f(&home["hours"]), 110.67);
    assert_eq!(f(&home["soc_lost"]), 1.0);
    assert_eq!(f(&home["outside_temp"]), 15.0);
    assert!(f(&home["awake_pct"]) < 5.0);
    assert_eq!(home["sentry_likely"], false);
    // the DC stop in Gilroy: charged, nothing lost
    let gilroy = &items[4];
    assert_eq!(gilroy["charged"], true);
    assert_eq!(f(&gilroy["charged_kwh"]), 18.0);
    assert_eq!(f(&gilroy["soc_lost"]), 0.0);

    // "where was I parked on 14 Nov?"
    let day = get(&app, "/api/v1/cars/1/parking/stays?from=2026-11-14T00:00:00Z&to=2026-11-15T00:00:00Z").await;
    assert_eq!(day["items"].as_array().unwrap().len(), 2);
    assert_eq!(day["items"][0]["place"]["address"], "Monterey, Monterey");

    let w = "from=2026-11-01T00:00:00Z&to=2026-11-21T00:00:00Z";
    let h = get(&app, &format!("/api/v1/cars/1/parking/heatmap?{w}&resolution=9")).await;
    assert_eq!(h["resolution"], 9);
    assert_eq!(h["cells"].as_array().unwrap().len(), 4);
    assert_eq!(h["stays"], 5);
    assert_eq!(h["hidden_stays"], 0);
    assert_eq!(f(&h["max_hours"]), 122.0, "110.67 h + 11.33 h up to the window end");
    assert!((f(&h["total_hours"]) - 153.33).abs() < 0.02, "{}", h["total_hours"]);
    let (s, _) = call(&app, Method::GET, "/api/v1/cars/1/parking/heatmap?resolution=12", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let sp = get(&app, &format!("/api/v1/cars/1/parking/spots?{w}")).await;
    let sp = sp["items"].as_array().unwrap();
    assert_eq!(sp.len(), 4);
    assert_eq!(sp[0]["label"], "Home");
    assert_eq!(sp[0]["key"], "g:1");
    assert_eq!(sp[0]["stays"], 2);
    assert_eq!(f(&sp[0]["total_hours"]), 122.0);
    assert_eq!(sp[1]["label"], "Monterey, Monterey");
    let (s, _) = call(&app, Method::GET, "/api/v1/cars/1/parking/spots?limit=0", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn parking_privacy_setting() {
    let (app, _st) = setup!();
    let s = get(&app, "/api/v1/parking/settings").await;
    assert_eq!(s, json!({"hidden_geofence_ids": [], "min_stay_minutes": 5.0}));
    let (st, s) = call(&app, Method::PUT, "/api/v1/parking/settings", Some(json!({"hidden_geofence_ids": [1]}))).await;
    assert_eq!(st, StatusCode::OK, "{s}");
    assert_eq!(s["hidden_geofence_ids"], json!([1]));
    let w = "from=2026-11-01T00:00:00Z&to=2026-11-21T00:00:00Z";
    let h = get(&app, &format!("/api/v1/cars/1/parking/heatmap?{w}&resolution=9")).await;
    assert_eq!(h["hidden_stays"], 2);
    assert_eq!(h["cells"].as_array().unwrap().len(), 3);
    let sp = get(&app, &format!("/api/v1/cars/1/parking/spots?{w}")).await;
    assert!(sp["items"].as_array().unwrap().iter().all(|x| x["label"] != "Home"));
    // the stay list and Find my car still show home
    let stays = get(&app, "/api/v1/cars/1/parking/stays?limit=1").await;
    assert_eq!(stays["items"][0]["place"]["geofence_name"], "Home");
    for bad in [json!({"min_stay_minutes": 999}), json!({"hidden_geofence_ids": [0]})] {
        let (st, _) = call(&app, Method::PUT, "/api/v1/parking/settings", Some(bad.clone())).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (st, _) = call(&app, Method::PUT, "/api/v1/parking/settings", Some(json!({"nope": 1}))).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "unknown fields are rejected by the JSON extractor");
    // CSRF header required
    let req = Request::builder().method(Method::PUT).uri("/api/v1/parking/settings").header("content-type", "application/json").body(Body::from("{}")).unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn find_my_car() {
    let (app, _st) = setup!();
    let c = get(&app, "/api/v1/cars/1/parking/now").await;
    assert_eq!(c["parked"], true);
    assert_eq!(c["source"], "live");
    assert_eq!(c["since"], "2026-11-20T12:40:00Z");
    assert_eq!(c["place"]["geofence_name"], "Home");
    assert_eq!(f(&c["latitude"]), 37.7793);
    assert_eq!(f(&c["battery_level"]), 25.0);
    assert!(f(&c["hours"]) > 200.0);
    let (s, _) = call(&app, Method::GET, "/api/v1/cars/99/parking/now", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
