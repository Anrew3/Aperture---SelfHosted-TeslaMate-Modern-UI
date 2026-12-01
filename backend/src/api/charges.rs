use axum::{Json, extract::State};
use serde::Deserialize;

use super::{ApiJson, ApiQuery, Id, RangeQuery};
use crate::{
    db::{
        self, Page,
        charges::{self, ChargeDetail, ChargeFilter, ChargeStats, ChargeSummary},
        drives::Bucket,
    },
    error::{ApiResult, AppError},
    state::AppState,
};

fn filter(car: i64, q: &RangeQuery) -> ApiResult<ChargeFilter> {
    let (from, to) = q.window()?;
    let kind = match q.kind.as_deref() {
        None | Some("") => None,
        Some(k @ ("ac" | "dc")) => Some(k.to_string()),
        Some(_) => return Err(AppError::bad_request("kind must be ac or dc")),
    };
    Ok(ChargeFilter { car_id: Some(car), from, to, geofence_id: q.geofence_id, kind, ..Default::default() })
}

pub async fn list(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RangeQuery>) -> ApiResult<Json<Page<ChargeSummary>>> {
    let f = filter(car, &q)?;
    let limit = q.limit()?;
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    Ok(Json(charges::list(pool, rk, &f, limit, q.cursor.as_deref()).await?))
}

pub async fn stats(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RangeQuery>) -> ApiResult<Json<ChargeStats>> {
    let f = filter(car, &q)?;
    let bucket = Bucket::parse(q.bucket.as_deref()).ok_or_else(|| AppError::bad_request("bucket must be day, week, month or year"))?;
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    let all = charges::all(pool, rk, &f).await?;
    Ok(Json(charges::compute_stats(&all, bucket)))
}

pub async fn detail(State(st): State<AppState>, Id(id): Id) -> ApiResult<Json<ChargeDetail>> {
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    let summary = charges::get(pool, rk, id).await?.ok_or_else(|| AppError::not_found("no such charge"))?;
    let samples = charges::samples(pool, id).await?;
    let cost_breakdown = match summary.place.geofence_id {
        Some(_) if st.tariffs.ensure_schema(pool, st.cfg.no_migrate).await => crate::tariff::store::breakdown(pool, rk, id).await?,
        _ => None,
    };
    Ok(Json(ChargeDetail { summary, samples, cost_breakdown }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CostPatch {
    cost: Option<f64>,
}

pub async fn patch(State(st): State<AppState>, Id(id): Id, ApiJson(body): ApiJson<CostPatch>) -> ApiResult<Json<ChargeSummary>> {
    if let Some(c) = body.cost
        && !(c.is_finite() && (0.0..1e12).contains(&c))
    {
        return Err(AppError::bad_request("cost must be a non-negative number or null"));
    }
    let pool = st.pool()?;
    if !charges::set_cost(pool, id, body.cost).await? {
        return Err(AppError::not_found("no such charge"));
    }
    // Remember a manual edit for `cost_source` (best effort: the table may be absent).
    if st.dcfc.ensure_schema(pool, st.cfg.no_migrate).await
        && let Err(e) = crate::dcfc::store::set_manual(pool, id, body.cost.map(|c| crate::db::round(c, 2))).await
    {
        tracing::warn!(error = %e, "could not record manual cost source");
    }
    let rk = db::range_kind(pool).await?;
    charges::get(pool, rk, id).await?.map(Json).ok_or_else(|| AppError::not_found("no such charge"))
}
