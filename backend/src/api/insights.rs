//! `/api/v1/insights/*`, `/api/v1/cars/:id/insights/*`, `/api/v1/cars/:id/trips`, `/api/v1/trips/:id`.
//! Thin wrappers over the service functions in `crate::insights`.

use axum::{Json, extract::State};
use serde::Deserialize;

use super::{ApiJson, ApiQuery, Id, RangeQuery};
use crate::{
    db::cars,
    error::{ApiResult, AppError},
    insights::{
        self, InsightSettings, Period,
        battery::BatteryHealth,
        recap::Recap,
        savings::Savings,
        settings::InsightSettingsPatch,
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
    s.apply(&p);
    s.save(&st.kv).await;
    Ok(Json(s))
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
    Ok(Json(insights::savings(pool, car, w, &s).await?))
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
    Ok(Json(insights::recap(pool, car, period, &s).await?))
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
