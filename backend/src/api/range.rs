//! `/api/v1/cars/:id/range` ("Can I make it?") and `/api/v1/cars/:id/places/search`.
//! Thin wrappers over `crate::range`.

use axum::{Json, extract::State};
use serde::Deserialize;

use super::{ApiQuery, Id};
use crate::{
    db::cars,
    error::{ApiResult, AppError},
    range::{self, DestRef, PlaceHit, RangePrediction, Request, route::LatLon},
    state::AppState,
};

#[derive(Deserialize, Debug, Default)]
pub struct PlacesQuery {
    pub q: Option<String>,
}

pub async fn places(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<PlacesQuery>) -> ApiResult<Json<Vec<PlaceHit>>> {
    let text = q.q.unwrap_or_default();
    if text.chars().count() > 100 {
        return Err(AppError::bad_request("q must be ≤ 100 characters"));
    }
    let pool = st.pool()?;
    if !cars::exists(pool, car).await? {
        return Err(AppError::not_found("no such car"));
    }
    Ok(Json(range::search_places(pool, car, &text).await?))
}

#[derive(Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct RangeQuery {
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub label: Option<String>,
    pub geofence_id: Option<i64>,
    pub address_id: Option<i64>,
    pub drive_id: Option<i64>,
    pub origin_lat: Option<f64>,
    pub origin_lon: Option<f64>,
    pub start_soc: Option<f64>,
    pub temp_c: Option<f64>,
    pub round_trip: Option<bool>,
    pub reserve_pct: Option<f64>,
    pub climate: Option<bool>,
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

pub async fn predict(State(st): State<AppState>, Id(car): Id, ApiQuery(q): ApiQuery<RangeQuery>) -> ApiResult<Json<RangePrediction>> {
    let req = q.to_request()?;
    Ok(Json(range::predict(&st, car, &req).await?))
}
