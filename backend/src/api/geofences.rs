use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;

use super::{ApiJson, Id};
use crate::{
    db::{
        self,
        geofences::{self, Geofence, GeofenceImpact, GeofenceInput, RecalcResult},
    },
    error::{ApiResult, AppError},
    state::AppState,
};

pub async fn list(State(st): State<AppState>) -> ApiResult<Json<Vec<Geofence>>> {
    Ok(Json(geofences::list(st.pool()?).await?))
}

pub async fn create(State(st): State<AppState>, ApiJson(i): ApiJson<GeofenceInput>) -> ApiResult<(StatusCode, Json<Geofence>)> {
    i.validate().map_err(AppError::bad_request)?;
    Ok((StatusCode::CREATED, Json(geofences::create(st.pool()?, &i).await?)))
}

pub async fn update(State(st): State<AppState>, Id(id): Id, ApiJson(i): ApiJson<GeofenceInput>) -> ApiResult<Json<Geofence>> {
    i.validate().map_err(AppError::bad_request)?;
    geofences::update(st.pool()?, id, &i).await?.map(Json).ok_or_else(|| AppError::not_found("no such geofence"))
}

pub async fn delete(State(st): State<AppState>, Id(id): Id) -> ApiResult<StatusCode> {
    if geofences::delete(st.pool()?, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError::not_found("no such geofence"))
    }
}

pub async fn impact(State(st): State<AppState>, ApiJson(i): ApiJson<GeofenceInput>) -> ApiResult<Json<GeofenceImpact>> {
    i.validate().map_err(AppError::bad_request)?;
    Ok(Json(geofences::impact(st.pool()?, &i).await?))
}

#[derive(Deserialize)]
pub struct RecalcBody {
    dry_run: bool,
    #[serde(default)]
    only_empty: bool,
}

pub async fn recalculate(State(st): State<AppState>, Id(id): Id, ApiJson(b): ApiJson<RecalcBody>) -> ApiResult<Json<RecalcResult>> {
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    geofences::recalculate(pool, rk, id, b.dry_run, b.only_empty)
        .await?
        .map(Json)
        .ok_or_else(|| AppError::not_found("no such geofence"))
}
