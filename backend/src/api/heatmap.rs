use axum::{Json, extract::State};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use super::{ApiQuery, Id, rules, window};
use crate::{
    error::{ApiResult, AppError},
    heatmap::{self, Aggregator, Heatmap},
    settings::AppSettings,
    state::AppState,
};

/// `energy` | `efficiency`
#[derive(Deserialize, Clone, Copy, Debug, Default, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum HeatMetric {
    #[default]
    Energy,
    Efficiency,
}

#[derive(Deserialize, Default, Debug, IntoParams, garde::Validate)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct HeatmapQuery {
    #[garde(custom(rules::iso))]
    #[param(value_type = Option<String>, format = DateTime, max_length = 40)]
    from: Option<String>,
    #[garde(custom(rules::iso))]
    #[param(value_type = Option<String>, format = DateTime, max_length = 40)]
    to: Option<String>,
    /// Comma-separated drive ids (at most 10000).
    #[garde(length(max = 200_000), custom(drive_id_list))]
    #[param(max_length = 200000, pattern = "^[0-9]+(,[0-9]+)*$")]
    drive_ids: Option<String>,
    /// H3 resolution 6..11 (default: `AppSettings.heatmap_default_resolution`).
    #[garde(range(min = 6, max = 11))]
    #[param(minimum = 6, maximum = 11)]
    resolution: Option<u8>,
    /// Default `energy`.
    #[garde(skip)]
    #[param(inline)]
    metric: Option<HeatMetric>,
}

fn drive_id_list(v: &Option<String>, _: &()) -> garde::Result {
    parse_drive_ids(v.as_deref()).map(|_| ()).map_err(|e| garde::Error::new(e.message))
}

pub fn parse_drive_ids(s: Option<&str>) -> Result<Option<Vec<i64>>, AppError> {
    let Some(s) = s.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(None) };
    let ids = s
        .split(',')
        .map(|p| p.trim().parse::<i64>().ok().filter(|id| *id > 0))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| AppError::bad_request("drive_ids must be a comma-separated list of positive integers"))?;
    if ids.len() > 10_000 {
        return Err(AppError::bad_request("too many drive_ids"));
    }
    Ok(Some(ids))
}

/// H3 energy / efficiency heatmap of a car's drives.
#[utoipa::path(
    get,
    path = "/api/v1/cars/{id}/heatmap",
    tag = "drives",
    params(("id" = i64, Path, minimum = 1, description = "Car id"), HeatmapQuery),
    responses((status = 200, description = "Heatmap cells", body = Heatmap))
)]
pub async fn heatmap(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<HeatmapQuery>) -> ApiResult<Json<Heatmap>> {
    let window = window(&q.from, &q.to);
    let drive_ids = parse_drive_ids(q.drive_ids.as_deref())?;
    let resolution = match q.resolution {
        Some(r) => r,
        None => AppSettings::load(&st.kv).await.heatmap_default_resolution,
    };
    let metric = match q.metric.unwrap_or_default() {
        HeatMetric::Energy => "energy",
        HeatMetric::Efficiency => "efficiency",
    };
    let mut agg = Aggregator::new(resolution).ok_or_else(|| AppError::bad_request("resolution must be 6..11"))?;
    let pool = st.pool()?;

    heatmap::aggregate_car(pool, &mut agg, car, window, drive_ids.as_deref()).await?;
    Ok(Json(agg.finish(metric)))
}
