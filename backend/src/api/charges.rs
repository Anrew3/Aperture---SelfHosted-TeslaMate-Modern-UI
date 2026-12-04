use axum::{Json, extract::State};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use super::{ApiJson, ApiQuery, BucketParam, Id, rules, window};
use crate::{
    db::{
        self, Page,
        charges::{self, ChargeDetail, ChargeFilter, ChargeStats, ChargeSummary},
    },
    error::{ApiResult, AppError, ErrorBody},
    state::AppState,
};

/// `ac` | `dc`
#[derive(Deserialize, Clone, Copy, Debug, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ChargeKind {
    Ac,
    Dc,
}

/// `?from&to&limit&cursor&geofence_id&kind` of a charge list.
#[derive(Deserialize, Default, Debug, IntoParams, garde::Validate)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ChargeListQuery {
    #[garde(custom(rules::iso))]
    #[param(value_type = Option<String>, format = DateTime, max_length = 40)]
    pub from: Option<String>,
    #[garde(custom(rules::iso))]
    #[param(value_type = Option<String>, format = DateTime, max_length = 40)]
    pub to: Option<String>,
    /// 1..500, default 50.
    #[garde(range(min = 1, max = 500))]
    #[param(minimum = 1, maximum = 500)]
    pub limit: Option<i64>,
    /// Opaque `next_cursor` from the previous page.
    #[garde(length(max = 200), custom(rules::opt_text))]
    #[param(max_length = 200)]
    pub cursor: Option<String>,
    #[garde(range(min = 1))]
    #[param(minimum = 1)]
    pub geofence_id: Option<i64>,
    #[garde(skip)]
    #[param(inline)]
    pub kind: Option<ChargeKind>,
}

/// `?from&to&geofence_id&kind&bucket` of charge statistics.
#[derive(Deserialize, Default, Debug, IntoParams, garde::Validate)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ChargeStatsQuery {
    #[garde(custom(rules::iso))]
    #[param(value_type = Option<String>, format = DateTime, max_length = 40)]
    pub from: Option<String>,
    #[garde(custom(rules::iso))]
    #[param(value_type = Option<String>, format = DateTime, max_length = 40)]
    pub to: Option<String>,
    #[garde(range(min = 1))]
    #[param(minimum = 1)]
    pub geofence_id: Option<i64>,
    #[garde(skip)]
    #[param(inline)]
    pub kind: Option<ChargeKind>,
    /// Default `month`.
    #[garde(skip)]
    #[param(inline)]
    pub bucket: Option<BucketParam>,
}

fn filter(car: i64, from: &Option<String>, to: &Option<String>, geofence_id: Option<i64>, kind: Option<ChargeKind>) -> ChargeFilter {
    let (from, to) = window(from, to);
    let kind = kind.map(|k| match k {
        ChargeKind::Ac => "ac".to_string(),
        ChargeKind::Dc => "dc".to_string(),
    });
    ChargeFilter { car_id: Some(car), from, to, geofence_id, kind, ..Default::default() }
}

/// Charging sessions of a car, newest first.
#[utoipa::path(
    get,
    path = "/api/v1/cars/{id}/charges",
    tag = "charges",
    params(("id" = i64, Path, minimum = 1, description = "Car id"), ChargeListQuery),
    responses((status = 200, description = "A page of charging sessions", body = Page<ChargeSummary>))
)]
pub async fn list(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<ChargeListQuery>) -> ApiResult<Json<Page<ChargeSummary>>> {
    let f = filter(car, &q.from, &q.to, q.geofence_id, q.kind);
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    Ok(Json(charges::list(pool, st.app_db.as_ref(), rk, &f, q.limit.unwrap_or(50), q.cursor.as_deref()).await?))
}

/// Charging totals and per-bucket series.
#[utoipa::path(
    get,
    path = "/api/v1/cars/{id}/charges/stats",
    tag = "charges",
    params(("id" = i64, Path, minimum = 1, description = "Car id"), ChargeStatsQuery),
    responses((status = 200, description = "Charging statistics", body = ChargeStats))
)]
pub async fn stats(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<ChargeStatsQuery>) -> ApiResult<Json<ChargeStats>> {
    let f = filter(car, &q.from, &q.to, q.geofence_id, q.kind);
    let bucket = BucketParam::bucket(q.bucket);
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    let all = charges::all(pool, rk, &f).await?;
    Ok(Json(charges::compute_stats(&all, bucket)))
}

/// One charging session with its samples and cost breakdown.
#[utoipa::path(
    get,
    path = "/api/v1/charges/{id}",
    tag = "charges",
    params(("id" = i64, Path, minimum = 1, description = "Charge id")),
    responses((status = 200, description = "The session", body = ChargeDetail), (status = 404, description = "No such charge", body = ErrorBody))
)]
pub async fn detail(State(st): State<AppState>, Id(id): Id) -> ApiResult<Json<ChargeDetail>> {
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    let app = st.app_pool()?;
    let summary = charges::get(pool, Some(app), rk, id).await?.ok_or_else(|| AppError::not_found("no such charge"))?;
    let samples = charges::samples(pool, id).await?;
    let cost_breakdown = match summary.place.geofence_id {
        Some(_) if st.tariffs.ensure_schema(app, st.cfg.no_migrate).await => crate::tariff::store::breakdown(pool, app, rk, id).await?,
        _ => None,
    };
    Ok(Json(ChargeDetail { summary, samples, cost_breakdown }))
}

/// `PATCH /api/v1/charges/{id}` body.
#[derive(Deserialize, ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
#[schema(as = ChargeCostPatch)]
pub struct CostPatch {
    /// The session cost in the app currency; `null` clears it.
    #[garde(range(min = 0.0, max = 999_999_999_999.0), custom(rules::finite))]
    #[schema(minimum = 0.0, maximum = 999_999_999_999.0)]
    cost: Option<f64>,
}

/// Set (or clear) a session's cost by hand.
#[utoipa::path(
    patch,
    path = "/api/v1/charges/{id}",
    tag = "charges",
    params(("id" = i64, Path, minimum = 1, description = "Charge id")),
    request_body = CostPatch,
    responses((status = 200, description = "The updated session", body = ChargeSummary), (status = 404, description = "No such charge", body = ErrorBody))
)]
pub async fn patch(State(st): State<AppState>, Id(id): Id, ApiJson(body): ApiJson<CostPatch>) -> ApiResult<Json<ChargeSummary>> {
    let (pool, app) = st.pools()?;
    // Two databases: the manual source is recorded first (best effort: the table may be absent).
    // If the cost write then fails, the source does not match the cost and is ignored.
    let tables = st.dcfc.ensure_schema(app, st.cfg.no_migrate).await;
    if tables
        && charges::exists(pool, id).await?
        && let Err(e) = crate::dcfc::store::set_manual(app, id, body.cost.map(|c| crate::db::round(c, 2))).await
    {
        tracing::warn!(error = %e, "could not record manual cost source");
    }
    if !charges::set_cost(pool, id, body.cost).await? {
        return Err(AppError::not_found("no such charge"));
    }
    let rk = db::range_kind(pool).await?;
    charges::get(pool, Some(app), rk, id).await?.map(Json).ok_or_else(|| AppError::not_found("no such charge"))
}
