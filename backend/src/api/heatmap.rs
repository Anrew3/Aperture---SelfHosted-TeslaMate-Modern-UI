use axum::{Json, extract::State};
use chrono::NaiveDateTime;
use futures_util::TryStreamExt;
use serde::Deserialize;
use sqlx::{QueryBuilder, Row};

use super::{ApiQuery, Id, RangeQuery};
use crate::{
    error::{ApiResult, AppError},
    heatmap::{Aggregator, Heatmap, Sample},
    settings::AppSettings,
    state::AppState,
};

#[derive(Deserialize, Default)]
pub struct HeatmapQuery {
    from: Option<String>,
    to: Option<String>,
    drive_ids: Option<String>,
    resolution: Option<u8>,
    metric: Option<String>,
}

pub fn parse_drive_ids(s: Option<&str>) -> Result<Option<Vec<i64>>, AppError> {
    let Some(s) = s.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(None) };
    let ids = s
        .split(',')
        .map(|p| p.trim().parse::<i64>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| AppError::bad_request("drive_ids must be a comma-separated list of integers"))?;
    if ids.len() > 10_000 {
        return Err(AppError::bad_request("too many drive_ids"));
    }
    Ok(Some(ids))
}

pub async fn heatmap(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<HeatmapQuery>) -> ApiResult<Json<Heatmap>> {
    let window = RangeQuery { from: q.from.clone(), to: q.to.clone(), ..Default::default() }.window()?;
    let drive_ids = parse_drive_ids(q.drive_ids.as_deref())?;
    let resolution = match q.resolution {
        Some(r) => r,
        None => AppSettings::load(&st.kv).await.heatmap_default_resolution,
    };
    let metric = match q.metric.as_deref().unwrap_or("energy") {
        m @ ("energy" | "efficiency") => m.to_string(),
        _ => return Err(AppError::bad_request("metric must be energy or efficiency")),
    };
    let mut agg = Aggregator::new(resolution).ok_or_else(|| AppError::bad_request("resolution must be 6..11"))?;
    let pool = st.pool()?;

    let mut qb = QueryBuilder::new(
        "SELECT p.drive_id::int8 AS drive_id, p.date, p.latitude::float8 AS lat, p.longitude::float8 AS lon, \
         p.power::float8 AS power FROM positions p WHERE p.drive_id IN (SELECT d.id FROM drives d WHERE d.car_id = ",
    );
    qb.push_bind(car);
    if let Some(f) = window.0 {
        qb.push(" AND d.start_date >= ").push_bind(f.naive_utc());
    }
    if let Some(t) = window.1 {
        qb.push(" AND d.start_date < ").push_bind(t.naive_utc());
    }
    if let Some(ids) = &drive_ids {
        qb.push(" AND d.id = ANY(").push_bind(ids.clone()).push(")");
    }
    qb.push(") ORDER BY p.drive_id, p.date");

    // Streamed: memory is bounded by the number of H3 cells, not rows.
    let mut rows = qb.build().fetch(pool);
    while let Some(r) = rows.try_next().await? {
        let date: NaiveDateTime = r.try_get("date")?;
        let (lat, lon): (Option<f64>, Option<f64>) = (r.try_get("lat")?, r.try_get("lon")?);
        let (Some(lat), Some(lon)) = (lat, lon) else { continue };
        agg.push(Sample {
            drive_id: r.try_get("drive_id")?,
            unix_ms: date.and_utc().timestamp_millis(),
            lat,
            lon,
            power_kw: r.try_get("power")?,
        });
    }
    Ok(Json(agg.finish(&metric)))
}
