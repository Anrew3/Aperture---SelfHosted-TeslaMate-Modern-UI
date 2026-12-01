use std::time::Duration;

use axum::{Json, extract::State};
use serde::Serialize;

use super::ApiJson;
use crate::{
    db::{self, TeslaMateSettings},
    error::{ApiResult, AppError},
    settings::{AppSettings, AppSettingsPatch},
    state::AppState,
    tiles,
};

#[derive(Serialize)]
pub struct Health {
    status: &'static str,
    db: bool,
    mqtt: bool,
    teslamate_schema_version: Option<String>,
    version: &'static str,
    egress: crate::egress::EgressStatus,
    car_control: &'static str,
    car_control_reason: Option<&'static str>,
}

pub async fn health(State(st): State<AppState>) -> Json<Health> {
    let (db_ok, schema) = match &st.db {
        Some(pool) => {
            let q = async {
                sqlx::query_scalar::<_, Option<String>>("SELECT max(version)::text FROM schema_migrations")
                    .fetch_one(pool)
                    .await
            };
            match tokio::time::timeout(Duration::from_secs(3), q).await {
                Ok(Ok(v)) => (true, v),
                Ok(Err(e)) => {
                    // Connected but no schema_migrations: still report db reachability.
                    let ok = !matches!(e, sqlx::Error::PoolTimedOut | sqlx::Error::Io(_) | sqlx::Error::PoolClosed);
                    (ok, None)
                }
                Err(_) => (false, None),
            }
        }
        None => (false, None),
    };
    let mqtt = st.live.is_connected();
    let mqtt_ok = mqtt || !st.live.is_enabled();
    let cc = crate::control::status(&st.cfg);
    Json(Health {
        car_control: cc.status,
        car_control_reason: cc.reason,
        status: if db_ok && mqtt_ok { "ok" } else { "degraded" },
        db: db_ok,
        mqtt,
        teslamate_schema_version: schema,
        version: env!("CARGO_PKG_VERSION"),
        egress: crate::notify::with_egress_status(&st, crate::egress::status(&st)),
    })
}

#[derive(Serialize)]
pub struct Settings {
    teslamate: TeslaMateSettings,
    app: AppSettings,
    car_control: &'static str,
    car_control_reason: Option<&'static str>,
    car_commands: Vec<&'static str>,
}

async fn settings(st: &AppState) -> Settings {
    let teslamate = match &st.db {
        Some(pool) => db::teslamate_settings(pool).await.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "could not read TeslaMate settings; using defaults");
            TeslaMateSettings::default()
        }),
        None => TeslaMateSettings::default(),
    };
    let cc = crate::control::status(&st.cfg);
    Settings {
        teslamate,
        app: AppSettings::load(&st.kv).await,
        car_control: cc.status,
        car_control_reason: cc.reason,
        car_commands: cc.commands,
    }
}

pub async fn get_settings(State(st): State<AppState>) -> Json<Settings> {
    Json(settings(&st).await)
}

pub async fn put_settings(State(st): State<AppState>, ApiJson(patch): ApiJson<AppSettingsPatch>) -> ApiResult<Json<Settings>> {
    AppSettings::validate_patch(&patch).map_err(AppError::bad_request)?;
    AppSettings::apply(&st.kv, patch).await;
    Ok(Json(settings(&st).await))
}

#[derive(Serialize)]
pub struct MapConfig {
    pmtiles_url: Option<String>,
    attribution: Option<String>,
}

pub async fn map_config(State(st): State<AppState>) -> Json<MapConfig> {
    let dir = st.cfg.tiles_dir.clone();
    let found = tokio::task::spawn_blocking(move || tiles::find_basemap(&dir)).await.ok().flatten();
    Json(MapConfig {
        attribution: found.as_ref().map(|_| "© OpenStreetMap contributors, © Protomaps".to_string()),
        pmtiles_url: found.map(|f| format!("/tiles/{f}")),
    })
}
