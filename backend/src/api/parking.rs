//! `/api/v1/cars/:id/parking/*` and `/api/v1/parking/settings`.
//! Thin wrappers over `crate::parking`.

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};

use super::{ApiJson, ApiQuery, Id, RangeQuery};
use crate::{
    db::cars,
    error::{ApiResult, AppError},
    parking::{
        self, FindMyCar, ParkingSettings,
        settings::ParkingSettingsPatch,
        stays::{ParkingHeatmap, ParkingSpot, ParkingStay},
    },
    settings::AppSettings,
    state::AppState,
};

#[derive(Serialize)]
pub struct Items<T> {
    pub items: Vec<T>,
}

#[derive(Deserialize, Debug, Default)]
pub struct ParkingQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: Option<i64>,
    pub resolution: Option<u8>,
}

impl ParkingQuery {
    fn window(&self) -> ApiResult<crate::insights::Window> {
        RangeQuery { from: self.from.clone(), to: self.to.clone(), ..Default::default() }.window()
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

pub async fn stays(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<ParkingQuery>) -> ApiResult<Json<Items<ParkingStay>>> {
    let w = q.window()?;
    let limit = q.limit(parking::DEFAULT_STAYS_LIMIT, 500)?;
    let pool = car_pool(&st, car).await?;
    let s = ParkingSettings::load(&st.kv).await;
    Ok(Json(Items { items: parking::stays(pool, car, w, limit, &s).await? }))
}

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

pub async fn spots(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<ParkingQuery>) -> ApiResult<Json<Items<ParkingSpot>>> {
    let w = q.window()?;
    let limit = q.limit(10, 50)?;
    let pool = car_pool(&st, car).await?;
    let s = ParkingSettings::load(&st.kv).await;
    Ok(Json(Items { items: parking::spots(pool, car, w, limit, &s).await? }))
}

pub async fn now(State(st): State<AppState>, Id(car): Id) -> ApiResult<Json<FindMyCar>> {
    let pool = car_pool(&st, car).await?;
    let live = crate::range::live_state(&st, car).await?;
    Ok(Json(parking::find_my_car(pool, car, live).await?))
}

pub async fn get_settings(State(st): State<AppState>) -> Json<ParkingSettings> {
    Json(ParkingSettings::load(&st.kv).await)
}

pub async fn put_settings(State(st): State<AppState>, ApiJson(p): ApiJson<ParkingSettingsPatch>) -> ApiResult<Json<ParkingSettings>> {
    p.validate().map_err(AppError::bad_request)?;
    let mut s = ParkingSettings::load(&st.kv).await;
    s.apply(p);
    s.save(&st.kv).await;
    Ok(Json(s))
}
