//! `/api/v1/cars/:id/parking/*` and `/api/v1/parking/settings`.
//! Thin wrappers over `crate::parking`.

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use utoipa::IntoParams;

use super::{ApiJson, ApiQuery, Id, rules};
use crate::{
    db::cars,
    error::{ApiResult, AppError},
    parking::{
        self, ParkingSettings,
        settings::ParkingSettingsPatch,
        stays::{ParkingHeatmap, ParkingSpot, ParkingStay},
    },
    settings::AppSettings,
    state::AppState,
};

#[derive(Serialize, utoipa::ToSchema)]
pub struct Items<T> {
    pub items: Vec<T>,
}

#[derive(Deserialize, Debug, Default, IntoParams, garde::Validate)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ParkingQuery {
    #[garde(custom(rules::iso))]
    #[param(value_type = Option<String>, format = DateTime, max_length = 40)]
    pub from: Option<String>,
    #[garde(custom(rules::iso))]
    #[param(value_type = Option<String>, format = DateTime, max_length = 40)]
    pub to: Option<String>,
    /// Stays: 1..500 (default 100); spots: 1..50 (default 10).
    #[garde(range(min = 1, max = 500))]
    #[param(minimum = 1, maximum = 500)]
    pub limit: Option<i64>,
    /// Heatmap only: H3 resolution 6..11.
    #[garde(range(min = 6, max = 11))]
    #[param(minimum = 6, maximum = 11)]
    pub resolution: Option<u8>,
}

impl ParkingQuery {
    fn window(&self) -> ApiResult<crate::insights::Window> {
        Ok(super::window(&self.from, &self.to))
    }
    fn limit(&self, default: usize, max: usize) -> ApiResult<usize> {
        match self.limit {
            None => Ok(default),
            Some(l) if l >= 1 && l as usize <= max => Ok(l as usize),
            Some(_) => Err(AppError::bad_request(format!("limit must be 1..{max}"))),
        }
    }
}

async fn car_pool(st: &AppState, id: i64) -> ApiResult<&sqlx::PgPool> {
    let pool = st.pool()?;
    if !cars::exists(pool, id).await? {
        return Err(AppError::not_found("no such car"));
    }
    Ok(pool)
}

/// Parking stays (where and how long the car was parked), newest first.
#[utoipa::path(
    get,
    path = "/api/v1/cars/{id}/parking/stays",
    tag = "parking",
    params(("id" = i64, Path, minimum = 1, description = "Car id"), ParkingQuery),
    responses((status = 200, description = "Stays", body = Items<ParkingStay>))
)]
pub async fn stays(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<ParkingQuery>) -> ApiResult<Json<Items<ParkingStay>>> {
    let w = q.window()?;
    let limit = q.limit(parking::DEFAULT_STAYS_LIMIT, 500)?;
    let pool = car_pool(&st, car).await?;
    let s = ParkingSettings::load(&st.kv).await;
    Ok(Json(Items { items: parking::stays(pool, car, w, limit, &s).await? }))
}

/// H3 heatmap of parked time.
#[utoipa::path(
    get,
    path = "/api/v1/cars/{id}/parking/heatmap",
    tag = "parking",
    params(("id" = i64, Path, minimum = 1, description = "Car id"), ParkingQuery),
    responses((status = 200, description = "Heatmap cells", body = ParkingHeatmap))
)]
pub async fn heatmap(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<ParkingQuery>) -> ApiResult<Json<ParkingHeatmap>> {
    let w = q.window()?;
    let resolution = match q.resolution {
        Some(r) => r,
        None => AppSettings::load(&st.kv).await.heatmap_default_resolution,
    };
    let pool = car_pool(&st, car).await?;
    let s = ParkingSettings::load(&st.kv).await;
    parking::heatmap(pool, car, w, resolution, &s).await?.map(Json).ok_or_else(|| AppError::bad_request("resolution must be 6..11"))
}

/// The most-used parking spots.
#[utoipa::path(
    get,
    path = "/api/v1/cars/{id}/parking/spots",
    tag = "parking",
    params(("id" = i64, Path, minimum = 1, description = "Car id"), ParkingQuery),
    responses((status = 200, description = "Spots", body = Items<ParkingSpot>))
)]
pub async fn spots(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<ParkingQuery>) -> ApiResult<Json<Items<ParkingSpot>>> {
    let w = q.window()?;
    let limit = q.limit(10, 50)?;
    let pool = car_pool(&st, car).await?;
    let s = ParkingSettings::load(&st.kv).await;
    Ok(Json(Items { items: parking::spots(pool, car, w, limit, &s).await? }))
}

/// Parking history settings.
#[utoipa::path(get, path = "/api/v1/parking/settings", tag = "parking", responses((status = 200, description = "Settings", body = ParkingSettings)))]
pub async fn get_settings(State(st): State<AppState>) -> Json<ParkingSettings> {
    Json(ParkingSettings::load(&st.kv).await)
}

/// Change parking history settings.
#[utoipa::path(
    put,
    path = "/api/v1/parking/settings",
    tag = "parking",
    request_body = ParkingSettingsPatch,
    responses((status = 200, description = "The new settings", body = ParkingSettings))
)]
pub async fn put_settings(State(st): State<AppState>, ApiJson(p): ApiJson<ParkingSettingsPatch>) -> ApiResult<Json<ParkingSettings>> {
    p.validate().map_err(AppError::bad_request)?;
    let mut s = ParkingSettings::load(&st.kv).await;
    s.apply(p);
    s.save(&st.kv).await;
    Ok(Json(s))
}
