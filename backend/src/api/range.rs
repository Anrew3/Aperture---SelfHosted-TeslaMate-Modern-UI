//! `/api/v1/cars/:id/range` ("Can I make it?") and `/api/v1/cars/:id/places/search`.
//! Thin wrappers over `crate::range`.

use axum::{Json, extract::State};
use serde::Deserialize;
use utoipa::IntoParams;

use super::{ApiQuery, Id, rules};
use crate::{
    db::cars,
    error::{ApiResult, AppError},
    range::{self, DestRef, PlaceHit, RangePrediction, Request, route::LatLon},
    state::AppState,
};

#[derive(Deserialize, Debug, Default, IntoParams, garde::Validate)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct PlacesQuery {
    /// Search text (place, geofence or address name), ≤ 100 characters.
    #[garde(length(chars, max = 100), custom(rules::opt_text))]
    #[param(max_length = 100)]
    pub q: Option<String>,
}

/// Search the car's own places (geofences, addresses, drive destinations).
#[utoipa::path(
    get,
    path = "/api/v1/cars/{id}/places/search",
    tag = "range",
    params(("id" = i64, Path, minimum = 1, description = "Car id"), PlacesQuery),
    responses((status = 200, description = "Matching places", body = Vec<PlaceHit>))
)]
pub async fn places(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<PlacesQuery>) -> ApiResult<Json<Vec<PlaceHit>>> {
    let text = q.q.unwrap_or_default();
    let pool = st.pool()?;
    if !cars::exists(pool, car).await? {
        return Err(AppError::not_found("no such car"));
    }
    Ok(Json(range::search_places(pool, car, &text).await?))
}

/// `RangeRequestQuery`: exactly one destination (`lat`+`lon`, `geofence_id`, `address_id`
/// or `drive_id`) plus optional overrides.
#[derive(Deserialize, Debug, Default, IntoParams, garde::Validate)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct RangeQuery {
    #[garde(range(min = -90.0, max = 90.0))]
    #[param(minimum = -90.0, maximum = 90.0)]
    pub lat: Option<f64>,
    #[garde(range(min = -180.0, max = 180.0))]
    #[param(minimum = -180.0, maximum = 180.0)]
    pub lon: Option<f64>,
    /// Label for a `lat`/`lon` destination, ≤ 120 characters.
    #[garde(length(chars, max = 120), custom(rules::opt_text))]
    #[param(max_length = 120)]
    pub label: Option<String>,
    #[garde(range(min = 1))]
    #[param(minimum = 1)]
    pub geofence_id: Option<i64>,
    #[garde(range(min = 1))]
    #[param(minimum = 1)]
    pub address_id: Option<i64>,
    #[garde(range(min = 1))]
    #[param(minimum = 1)]
    pub drive_id: Option<i64>,
    #[garde(range(min = -90.0, max = 90.0))]
    #[param(minimum = -90.0, maximum = 90.0)]
    pub origin_lat: Option<f64>,
    #[garde(range(min = -180.0, max = 180.0))]
    #[param(minimum = -180.0, maximum = 180.0)]
    pub origin_lon: Option<f64>,
    /// Starting state of charge, 1..100 %.
    #[garde(range(min = 1.0, max = 100.0))]
    #[param(minimum = 1.0, maximum = 100.0)]
    pub start_soc: Option<f64>,
    /// Outside temperature, -40..55 °C.
    #[garde(range(min = -40.0, max = 55.0))]
    #[param(minimum = -40.0, maximum = 55.0)]
    pub temp_c: Option<f64>,
    #[garde(skip)]
    pub round_trip: Option<bool>,
    /// Arrival reserve, 0..50 %.
    #[garde(range(min = 0.0, max = 50.0))]
    #[param(minimum = 0.0, maximum = 50.0)]
    pub reserve_pct: Option<f64>,
    #[garde(skip)]
    pub climate: Option<bool>,
    /// Road distance factor over the straight line, 1..2.
    #[garde(range(min = 1.0, max = 2.0))]
    #[param(minimum = 1.0, maximum = 2.0)]
    pub detour: Option<f64>,
}

impl RangeQuery {
    pub fn to_request(&self) -> Result<Request, AppError> {
        let mut dests = Vec::new();
        match (self.lat, self.lon) {
            (Some(lat), Some(lon)) => dests.push(DestRef::Point {
                lat,
                lon,
                label: self.label.as_deref().map(str::trim).filter(|l| !l.is_empty()).map(|l| l.chars().take(120).collect()),
            }),
            (None, None) => {}
            _ => return Err(AppError::bad_request("lat and lon go together")),
        }
        if let Some(id) = self.geofence_id {
            dests.push(DestRef::Geofence(id));
        }
        if let Some(id) = self.address_id {
            dests.push(DestRef::Address(id));
        }
        if let Some(id) = self.drive_id {
            dests.push(DestRef::Drive(id));
        }
        if dests.len() != 1 {
            return Err(AppError::bad_request("give exactly one destination: lat+lon, geofence_id, address_id or drive_id"));
        }
        let mut r = Request::new(dests.remove(0));
        r.origin = match (self.origin_lat, self.origin_lon) {
            (Some(lat), Some(lon)) => Some(LatLon { lat, lon }),
            (None, None) => None,
            _ => return Err(AppError::bad_request("origin_lat and origin_lon go together")),
        };
        r.start_soc = self.start_soc;
        r.temp_c = self.temp_c;
        r.round_trip = self.round_trip.unwrap_or(false);
        r.climate = self.climate.unwrap_or(true);
        if let Some(v) = self.reserve_pct {
            r.reserve_pct = v;
        }
        if let Some(v) = self.detour {
            r.detour = v;
        }
        r.validate().map_err(AppError::bad_request)?;
        Ok(r)
    }
}

/// "Can I make it?": predicted arrival state of charge for one destination.
#[utoipa::path(
    get,
    path = "/api/v1/cars/{id}/range",
    tag = "range",
    params(("id" = i64, Path, minimum = 1, description = "Car id"), RangeQuery),
    responses((status = 200, description = "The prediction", body = RangePrediction))
)]
pub async fn predict(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RangeQuery>) -> ApiResult<Json<RangePrediction>> {
    let req = q.to_request()?;
    Ok(Json(range::predict(&st, car, &req).await?))
}
