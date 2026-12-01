//! `/api/v1/cars/:id/vehicle*` and `/api/v1/vehicle/settings`. Thin wrappers over `crate::vehicle`.

use axum::{Json, extract::State};
use serde::Deserialize;

use super::{ApiJson, Id};
use crate::{
    error::{ApiResult, AppError},
    state::AppState,
    vehicle::{
        self, RecallList, VehicleReport,
        settings::{self as vs, VehicleSettings, VehicleSettingsPatch},
    },
};

pub async fn get_settings(State(st): State<AppState>) -> Json<VehicleSettings> {
    Json(VehicleSettings::load_synced(&st.kv).await)
}

pub async fn put_settings(State(st): State<AppState>, ApiJson(p): ApiJson<VehicleSettingsPatch>) -> Json<VehicleSettings> {
    let mut s = VehicleSettings::load(&st.kv).await;
    s.apply(&p);
    s.save(&st.kv).await;
    tracing::info!(nhtsa_vin_decode = s.nhtsa_vin_decode, nhtsa_recalls = s.nhtsa_recalls, "vehicle settings changed");
    Json(s)
}

pub async fn report(State(st): State<AppState>, Id(car): Id) -> ApiResult<Json<VehicleReport>> {
    let pool = st.pool()?;
    vehicle::report(&st, pool, car, true).await?.map(Json).ok_or_else(|| AppError::not_found("no such car"))
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct VehiclePut {
    delivery_date: Option<String>,
}

pub async fn put(State(st): State<AppState>, Id(car): Id, ApiJson(b): ApiJson<VehiclePut>) -> ApiResult<Json<VehicleReport>> {
    let pool = st.pool()?;
    if !crate::db::cars::exists(pool, car).await? {
        return Err(AppError::not_found("no such car"));
    }
    let d = match b.delivery_date.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Some(vs::parse_delivery_date(s, vehicle::analysis::today()).map_err(AppError::bad_request)?),
        None => None,
    };
    vs::set_delivery_override(&st.kv, car, d).await;
    vehicle::report(&st, pool, car, false).await?.map(Json).ok_or_else(|| AppError::not_found("no such car"))
}

pub async fn recalls(State(st): State<AppState>, Id(car): Id) -> ApiResult<Json<RecallList>> {
    let pool = st.pool()?;
    vehicle::recalls(&st, pool, car).await?.map(Json).ok_or_else(|| AppError::not_found("no such car"))
}
