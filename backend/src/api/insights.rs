//! `/api/v1/insights/*`, `/api/v1/cars/:id/insights/*`, `/api/v1/cars/:id/trips`, `/api/v1/trips/:id`.
//! Thin wrappers over the service functions in `crate::insights`.

use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;

use super::{ApiJson, ApiQuery, Id, RangeQuery};
use crate::{
    db::cars,
    error::{ApiResult, AppError},
    fuel::{self, FuelStatus},
    secrets_file::{EIA_API_KEY, SecretsError},
    insights::{
        self, InsightSettings, Period,
        battery::BatteryHealth,
        recap::Recap,
        savings::Savings,
        settings::{InsightSettingsPatch, VehicleMode},
        trips::{TripDetail, TripList},
        vampire::{EnergyBreakdown, VampireDrain},
    },
    state::AppState,
};

pub async fn get_settings(State(st): State<AppState>) -> Json<InsightSettings> {
    Json(InsightSettings::load(&st.kv).await)
}

pub async fn put_settings(State(st): State<AppState>, ApiJson(p): ApiJson<InsightSettingsPatch>) -> ApiResult<Json<InsightSettings>> {
    p.validate().map_err(AppError::bad_request)?;
    let mut s = InsightSettings::load(&st.kv).await;
    let before = s;
    s.apply(&p);
    if s.vehicle_mode == VehicleMode::Class && s.vehicle_class.is_none() {
        return Err(AppError::bad_request("pick a vehicle_class for vehicle_mode \"class\""));
    }
    s.save(&st.kv).await;
    fuel::sync_egress(&s);
    let fetch_changed = (s.eia_enabled && (!before.eia_enabled || s.eia_area != before.eia_area))
        || (s.ecb_enabled && !before.ecb_enabled);
    if fetch_changed {
        st.fuel.wake(false);
    }
    Ok(Json(s))
}

#[derive(Deserialize, Debug, Default)]
pub struct FuelQuery {
    pub car_id: Option<i64>,
}

pub async fn get_fuel(State(st): State<AppState>, ApiQuery(q): ApiQuery<FuelQuery>) -> Json<FuelStatus> {
    Json(fuel::status(&st, q.car_id).await)
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct FuelPatch {
    /// Write-only. Saved to `secrets.age`, never returned.
    pub eia_api_key: Option<String>,
    pub clear_eia_key: Option<bool>,
}

impl std::fmt::Debug for FuelPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FuelPatch")
            .field("eia_api_key", &self.eia_api_key.as_ref().map(|_| "<redacted>"))
            .field("clear_eia_key", &self.clear_eia_key)
            .finish()
    }
}

pub async fn put_fuel(State(st): State<AppState>, ApiJson(p): ApiJson<FuelPatch>) -> ApiResult<Json<FuelStatus>> {
    let clear = p.clear_eia_key == Some(true);
    if clear && p.eia_api_key.is_some() {
        return Err(AppError::bad_request("send either eia_api_key or clear_eia_key, not both"));
    }
    if p.eia_api_key.is_some() || clear {
        if st.cfg.eia_api_key.is_some() {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                "key_set_via_env",
                "The EIA API key is set via the APERTURE_EIA_API_KEY environment variable",
            ));
        }
        let value = p.eia_api_key.as_deref().map(str::trim).map(str::to_string);
        let secrets = st.secrets.clone();
        let res = tokio::task::spawn_blocking(move || secrets.set(EIA_API_KEY, value.as_deref()))
            .await
            .map_err(|_| AppError::internal("internal error"))?;
        match res {
            Ok(()) => {}
            Err(SecretsError::NotWritable) => {
                return Err(AppError::new(
                    StatusCode::CONFLICT,
                    "state_not_writable",
                    format!("Mount a volume at {} to save keys from Settings, or set APERTURE_EIA_API_KEY", st.cfg.state_dir.display()),
                ));
            }
            Err(SecretsError::Invalid(m)) => return Err(AppError::bad_request(m)),
            Err(e) => return Err(crate::secrets_file::encryption_error(&e).unwrap_or_else(|| AppError::internal("internal error"))),
        }
        tracing::info!(action = if clear { "cleared" } else { "saved" }, "EIA API key updated in secrets.age");
        if !clear {
            st.fuel.wake(true);
        }
    }
    Ok(Json(fuel::status(&st, None).await))
}

/// Fetches now in the background (ignores the once-a-day limit).
pub async fn sync_fuel(State(st): State<AppState>) -> (StatusCode, Json<FuelStatus>) {
    st.fuel.wake(true);
    (StatusCode::ACCEPTED, Json(fuel::status(&st, None).await))
}

async fn car_pool(st: &AppState, id: i64) -> ApiResult<&sqlx::PgPool> {
    let pool = st.pool()?;
    if !cars::exists(pool, id).await? {
        return Err(AppError::not_found("no such car"));
    }
    Ok(pool)
}

pub async fn battery(State(st): State<AppState>, Id(car): Id) -> ApiResult<Json<BatteryHealth>> {
    let pool = car_pool(&st, car).await?;
    Ok(Json(insights::battery_health(pool, car).await?))
}

pub async fn vampire(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RangeQuery>) -> ApiResult<Json<VampireDrain>> {
    let w = q.window()?;
    let pool = car_pool(&st, car).await?;
    Ok(Json(insights::vampire_drain(pool, car, w).await?))
}

pub async fn energy(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RangeQuery>) -> ApiResult<Json<EnergyBreakdown>> {
    let w = q.window()?;
    let pool = car_pool(&st, car).await?;
    Ok(Json(insights::energy_breakdown(pool, car, w).await?))
}

pub async fn savings(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RangeQuery>) -> ApiResult<Json<Savings>> {
    let w = q.window()?;
    let pool = car_pool(&st, car).await?;
    let s = InsightSettings::load(&st.kv).await;
    Ok(Json(insights::savings(pool, &st.kv, car, w, &s).await?))
}

#[derive(Deserialize, Debug, Default)]
pub struct RecapQuery {
    pub year: Option<String>,
    pub month: Option<String>,
}

pub async fn recap(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RecapQuery>) -> ApiResult<Json<Recap>> {
    let period = Period::parse(q.year.as_deref(), q.month.as_deref()).map_err(AppError::bad_request)?;
    let pool = car_pool(&st, car).await?;
    let s = InsightSettings::load(&st.kv).await;
    Ok(Json(insights::recap(pool, &st.kv, car, period, &s).await?))
}

pub async fn trips(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RangeQuery>) -> ApiResult<Json<TripList>> {
    let (from, to) = q.window()?;
    let pool = car_pool(&st, car).await?;
    let s = InsightSettings::load(&st.kv).await;
    Ok(Json(TripList { items: insights::list_trips(pool, car, from, to, &s).await? }))
}

pub async fn trip(State(st): State<AppState>, Id(id): Id) -> ApiResult<Json<TripDetail>> {
    let pool = st.pool()?;
    let s = InsightSettings::load(&st.kv).await;
    insights::trip_detail(pool, id, &s).await?.map(Json).ok_or_else(|| AppError::not_found("no trip starts with this drive"))
}
