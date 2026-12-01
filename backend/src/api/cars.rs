use axum::{Extension, Json, extract::State};

use super::{ApiJson, Id};
use crate::{
    db::{self, cars},
    error::{ApiResult, AppError},
    mqtt::LiveState,
    auth::AuthUser,
    settings::{DeparturePlan, DeparturePlanInput},
    smart_charge::{self, SmartCharge, SmartChargePatch, SmartChargeSettings},
    state::AppState,
};

pub async fn list(State(st): State<AppState>) -> ApiResult<Json<Vec<cars::Car>>> {
    Ok(Json(cars::list(st.pool()?).await?))
}

pub async fn state(State(st): State<AppState>, Id(id): Id) -> ApiResult<Json<LiveState>> {
    if let Some(s) = st.live.get(id).await {
        return Ok(Json(s));
    }
    match db::state::fallback(st.pool()?, id).await? {
        Some(s) => Ok(Json(s)),
        None => Err(AppError::not_found("no such car")),
    }
}

pub async fn summary(State(st): State<AppState>, Id(id): Id) -> ApiResult<Json<cars::CarSummary>> {
    let pool = st.pool()?;
    if !cars::exists(pool, id).await? {
        return Err(AppError::not_found("no such car"));
    }
    let rk = db::range_kind(pool).await?;
    Ok(Json(cars::summary(pool, rk, id).await?))
}

pub(super) async fn check_car(st: &AppState, id: i64) -> ApiResult<()> {
    // Without a DB we cannot verify the car; accept any positive id.
    if let Some(pool) = &st.db {
        if !cars::exists(pool, id).await? {
            return Err(AppError::not_found("no such car"));
        }
    } else if id <= 0 {
        return Err(AppError::not_found("no such car"));
    }
    Ok(())
}

pub async fn get_departure(State(st): State<AppState>, Id(id): Id) -> ApiResult<Json<DeparturePlan>> {
    check_car(&st, id).await?;
    Ok(Json(DeparturePlan::load(&st.kv, id).await))
}

pub async fn put_departure(
    State(st): State<AppState>,
    Id(id): Id,
    ApiJson(input): ApiJson<DeparturePlanInput>,
) -> ApiResult<Json<DeparturePlan>> {
    check_car(&st, id).await?;
    let plan = DeparturePlan::from_input(id, input).map_err(AppError::bad_request)?;
    let value = serde_json::to_value(&plan).map_err(|e| AppError::internal(e.to_string()))?;
    st.kv.put(&DeparturePlan::key(id), value).await;
    Ok(Json(plan))
}

pub async fn get_smart_charge(State(st): State<AppState>, Id(id): Id) -> ApiResult<Json<SmartCharge>> {
    check_car(&st, id).await?;
    Ok(Json(smart_charge::view(&st, id, chrono::Utc::now()).await))
}

pub async fn put_smart_charge(
    State(st): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Id(id): Id,
    ApiJson(patch): ApiJson<SmartChargePatch>,
) -> ApiResult<Json<SmartCharge>> {
    check_car(&st, id).await?;
    let mut s = SmartChargeSettings::load(&st.kv, id).await;
    s.apply(patch, smart_charge::automation_available(&st), user.0, chrono::Utc::now())?;
    s.save(&st.kv).await;
    Ok(Json(smart_charge::view(&st, id, chrono::Utc::now()).await))
}
