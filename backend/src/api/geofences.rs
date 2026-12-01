use axum::{Json, extract::State, http::StatusCode};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::{ApiJson, Id};
use crate::{
    db::{
        self,
        geofences::{self, Geofence, GeofenceImpact, GeofenceInput, RecalcOptions, RecalcResult},
    },
    error::{ApiResult, AppError},
    state::AppState,
    tariff::{Rate, RateSchedule, store::GeofenceTariff},
    time::{Ts, parse_iso},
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
    #[serde(default)]
    overwrite_manual: bool,
}

pub async fn recalculate(State(st): State<AppState>, Id(id): Id, ApiJson(b): ApiJson<RecalcBody>) -> ApiResult<Json<RecalcResult>> {
    let pool = st.pool()?;
    let rk = db::range_kind(pool).await?;
    let tables = st.tariffs.ensure_schema(pool, st.cfg.no_migrate).await;
    let opts = RecalcOptions { dry_run: b.dry_run, only_empty: b.only_empty, overwrite_manual: b.overwrite_manual };
    geofences::recalculate(pool, rk, id, opts, tables)
        .await?
        .map(Json)
        .ok_or_else(|| AppError::not_found("no such geofence"))
}

// ------------------------------------------------------------ tariffs

async fn tariff_pool(st: &AppState) -> ApiResult<&sqlx::PgPool> {
    let pool = st.pool()?;
    if !st.tariffs.ensure_schema(pool, st.cfg.no_migrate).await {
        return Err(AppError::new(StatusCode::SERVICE_UNAVAILABLE, "tariffs_unavailable", "the tariff tables are not available"));
    }
    Ok(pool)
}

pub async fn get_tariff(State(st): State<AppState>, Id(id): Id) -> ApiResult<Json<GeofenceTariff>> {
    let pool = tariff_pool(&st).await?;
    crate::tariff::store::get(pool, id).await?.map(Json).ok_or_else(|| AppError::not_found("no schedule for this geofence"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TariffBody {
    enabled: bool,
    schedule: RateSchedule,
}

pub async fn put_tariff(State(st): State<AppState>, Id(id): Id, ApiJson(b): ApiJson<TariffBody>) -> ApiResult<Json<GeofenceTariff>> {
    b.schedule.validate().map_err(AppError::bad_request)?;
    let pool = tariff_pool(&st).await?;
    let t = crate::tariff::store::set(pool, id, b.enabled, &b.schedule).await?.ok_or_else(|| AppError::not_found("no such geofence"))?;
    if t.enabled {
        st.tariffs.wake();
    }
    Ok(Json(t))
}

pub async fn delete_tariff(State(st): State<AppState>, Id(id): Id) -> ApiResult<StatusCode> {
    let pool = tariff_pool(&st).await?;
    if crate::tariff::store::delete(pool, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError::not_found("no schedule for this geofence"))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewBody {
    schedule: RateSchedule,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

#[derive(Serialize)]
pub struct PreviewSegment {
    start: Ts,
    end: Ts,
    rate: Rate,
    rule: Option<String>,
}

#[derive(Serialize)]
pub struct RateHours {
    rate: Rate,
    hours: f64,
}

/// `TariffPreview` in docs/API.md.
#[derive(Serialize)]
pub struct TariffPreview {
    from: Ts,
    to: Ts,
    segments: Vec<PreviewSegment>,
    hours: Vec<RateHours>,
}

pub fn preview(s: &RateSchedule, from: DateTime<Utc>, to: DateTime<Utc>) -> TariffPreview {
    let segs = s.segments(from, to);
    let hours = s.hours_by_rate(from, to).into_iter().map(|(rate, h)| RateHours { rate, hours: db::round(h, 2) }).collect();
    TariffPreview {
        from: Ts(from),
        to: Ts(to),
        segments: segs
            .iter()
            .map(|g| PreviewSegment { start: Ts(g.start), end: Ts(g.end), rate: g.rate, rule: s.rule_name(g.rule).map(str::to_string) })
            .collect(),
        hours,
    }
}

pub async fn preview_tariff(ApiJson(b): ApiJson<PreviewBody>) -> ApiResult<Json<TariffPreview>> {
    b.schedule.validate().map_err(AppError::bad_request)?;
    let p = |v: &Option<String>, name: &str| -> ApiResult<Option<DateTime<Utc>>> {
        v.as_deref().filter(|s| !s.is_empty()).map(|s| parse_iso(s).ok_or_else(|| AppError::bad_request(format!("{name} must be ISO-8601")))).transpose()
    };
    let (wf, wt) = b.schedule.week_of(Utc::now());
    let from = p(&b.from, "from")?.unwrap_or(wf);
    let to = p(&b.to, "to")?.unwrap_or(if b.from.is_some() { from + Duration::days(7) } else { wt });
    if to <= from || to - from > Duration::days(31) {
        return Err(AppError::bad_request("to must be after from, at most 31 days later"));
    }
    Ok(Json(preview(&b.schedule, from, to)))
}
