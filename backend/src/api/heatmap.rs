use axum::{Json, extract::State};
use serde::Deserialize;

use super::{ApiQuery, Id, RangeQuery};
use crate::{
    error::{ApiResult, AppError},
    heatmap::{self, Aggregator, Heatmap},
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

    heatmap::aggregate_car(pool, &mut agg, car, window, drive_ids.as_deref()).await?;
    Ok(Json(agg.finish(&metric)))
}
