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

/// Vehicle profile settings (NHTSA lookups, opt-in).
#[utoipa::path(get, path = "/api/v1/vehicle/settings", tag = "vehicle", responses((status = 200, description = "Settings", body = VehicleSettings)))]
pub async fn get_settings(State(st): State<AppState>) -> Json<VehicleSettings> {
    Json(VehicleSettings::load_synced(&st.kv).await)
}

/// Change vehicle profile settings.
#[utoipa::path(
    put,
    path = "/api/v1/vehicle/settings",
    tag = "vehicle",
    request_body = VehicleSettingsPatch,
    responses((status = 200, description = "The new settings", body = VehicleSettings))
)]
pub async fn put_settings(State(st): State<AppState>, ApiJson(p): ApiJson<VehicleSettingsPatch>) -> Json<VehicleSettings> {
    let mut s = VehicleSettings::load(&st.kv).await;
    s.apply(&p);
    s.save(&st.kv).await;
    tracing::info!(nhtsa_vin_decode = s.nhtsa_vin_decode, nhtsa_recalls = s.nhtsa_recalls, "vehicle settings changed");
    Json(s)
}

/// The vehicle profile (decoded VIN, specs, age, warranty).
#[utoipa::path(
    get,
    path = "/api/v1/cars/{id}/vehicle",
    tag = "vehicle",
    params(("id" = i64, Path, minimum = 1, description = "Car id")),
    responses((status = 200, description = "The profile", body = VehicleReport), (status = 404, description = "No such car", body = crate::error::ErrorBody))
)]
pub async fn report(State(st): State<AppState>, Id(car): Id) -> ApiResult<Json<VehicleReport>> {
    let pool = st.pool()?;
    vehicle::report(&st, pool, car, true).await?.map(Json).ok_or_else(|| AppError::not_found("no such car"))
}

/// `PUT /api/v1/cars/{id}/vehicle` body.
#[derive(Deserialize, Debug, utoipa::ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
#[schema(as = VehicleInput)]
pub struct VehiclePut {
    /// `YYYY-MM-DD`, or `null` to use the detected date.
    #[garde(length(max = 10), custom(super::rules::opt_text))]
    #[schema(value_type = Option<String>, format = Date, max_length = 10)]
    delivery_date: Option<String>,
}

/// Override the delivery date.
#[utoipa::path(
    put,
    path = "/api/v1/cars/{id}/vehicle",
    tag = "vehicle",
    params(("id" = i64, Path, minimum = 1, description = "Car id")),
    request_body = VehiclePut,
    responses((status = 200, description = "The profile", body = VehicleReport), (status = 404, description = "No such car", body = crate::error::ErrorBody))
)]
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

/// Open recalls (NHTSA, opt-in).
#[utoipa::path(
    get,
    path = "/api/v1/cars/{id}/vehicle/recalls",
    tag = "vehicle",
    params(("id" = i64, Path, minimum = 1, description = "Car id")),
    responses((status = 200, description = "Recalls", body = RecallList), (status = 404, description = "No such car", body = crate::error::ErrorBody))
)]
pub async fn recalls(State(st): State<AppState>, Id(car): Id) -> ApiResult<Json<RecallList>> {
    let pool = st.pool()?;
    vehicle::recalls(&st, pool, car).await?.map(Json).ok_or_else(|| AppError::not_found("no such car"))
}
