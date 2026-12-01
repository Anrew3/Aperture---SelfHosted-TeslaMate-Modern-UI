use axum::{Json, extract::State};

use super::{ApiQuery, Id, RangeQuery};
use crate::{
    db::{
        self, Page,
        drives::{self, Bucket, DriveDetail, DriveFilter, DriveStats, DriveSummary},
    },
    error::{ApiResult, AppError},
    state::AppState,
};

pub async fn list(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RangeQuery>) -> ApiResult<Json<Page<DriveSummary>>> {
    let (from, to) = q.window()?;
    let limit = q.limit()?;
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    let f = DriveFilter { car_id: Some(car), from, to, geofence_id: q.geofence_id, drive_id: None };
    Ok(Json(drives::list(pool, rk, &f, limit, q.cursor.as_deref()).await?))
}

pub async fn stats(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RangeQuery>) -> ApiResult<Json<DriveStats>> {
    let (from, to) = q.window()?;
    let bucket = Bucket::parse(q.bucket.as_deref()).ok_or_else(|| AppError::bad_request("bucket must be day, week, month or year"))?;
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    let f = DriveFilter { car_id: Some(car), from, to, geofence_id: q.geofence_id, drive_id: None };
    let all = drives::all(pool, rk, &f).await?;
    Ok(Json(drives::compute_stats(&all, bucket)))
}

pub async fn detail(State(st): State<AppState>, Id(id): Id) -> ApiResult<Json<DriveDetail>> {
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    let summary = drives::get(pool, rk, id).await?.ok_or_else(|| AppError::not_found("no such drive"))?;
    let path = drives::path(pool, id).await?;
    Ok(Json(DriveDetail { summary, path }))
}
