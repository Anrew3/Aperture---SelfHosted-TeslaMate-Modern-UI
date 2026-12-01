//! Parking history: stays between drives, a heat map of time parked, top
//! spots and "Find my car". Read-only, from `drives`, `charging_processes`,
//! `states` and live state; no `positions` scan and no egress.
//!
//! Service API: [`stays`], [`heatmap`], [`spots`], [`find_my_car`]; settings in
//! [`settings::ParkingSettings`].

pub mod settings;
pub mod stays;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;

pub use self::settings::ParkingSettings;
use self::stays::{HiddenFence, ParkingHeatmap, ParkingSpot, ParkingStay};
use crate::{
    db::{
        self, Place,
        charges::{self, ChargeFilter},
        drives::{self, DriveFilter},
        round,
    },
    geo::haversine_km,
    insights::{Window, states_between},
    mqtt::LiveState,
    time::Ts,
};

pub const DEFAULT_STAYS_LIMIT: usize = 100;

/// Every stay of the car, oldest first.
pub async fn all_stays(pool: &PgPool, car_id: i64, s: &ParkingSettings, now: DateTime<Utc>) -> Result<Vec<ParkingStay>, sqlx::Error> {
    let rk = db::range_kind(pool).await?;
    let d = drives::all(pool, rk, &DriveFilter { car_id: Some(car_id), ..Default::default() }).await?;
    let c = charges::all(pool, rk, &ChargeFilter { car_id: Some(car_id), ..Default::default() }).await?;
    let span = d.first().map(|x| x.start_date.0);
    let states = match span {
        Some(a) => states_between(pool, car_id, a, now).await?,
        None => Vec::new(),
    };
    Ok(stays::derive_stays(&d, &c, &states, now, s.min_stay_minutes))
}

/// Stays overlapping the window, newest first, ≤ `limit`.
pub async fn stays(pool: &PgPool, car_id: i64, w: Window, limit: usize, s: &ParkingSettings) -> Result<Vec<ParkingStay>, sqlx::Error> {
    let now = Utc::now();
    let all = all_stays(pool, car_id, s, now).await?;
    Ok(all.into_iter().rev().filter(|x| x.overlaps(w.0, w.1, now)).take(limit).collect())
}

async fn hidden_fences(pool: &PgPool, s: &ParkingSettings) -> Result<Vec<HiddenFence>, sqlx::Error> {
    if s.hidden_geofence_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<(i64, f64, f64, f64)> = sqlx::query_as(
        "SELECT id::int8, latitude::float8, longitude::float8, radius::float8 FROM geofences WHERE id = ANY($1)",
    )
    .bind(&s.hidden_geofence_ids)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(id, lat, lon, radius_m)| HiddenFence { id, lat, lon, radius_m }).collect())
}

/// Visible stays in the window with their hours inside it, and how many were hidden.
async fn visible(pool: &PgPool, car_id: i64, w: Window, s: &ParkingSettings) -> Result<(Vec<(ParkingStay, f64)>, u32), sqlx::Error> {
    let now = Utc::now();
    let fences = hidden_fences(pool, s).await?;
    let mut hidden = 0;
    let mut out = Vec::new();
    for x in all_stays(pool, car_id, s, now).await? {
        if !x.overlaps(w.0, w.1, now) {
            continue;
        }
        if stays::is_hidden(&x, &fences) {
            hidden += 1;
            continue;
        }
        let h = x.hours_in(w.0, w.1, now);
        out.push((x, h));
    }
    Ok((out, hidden))
}

/// Hours parked per H3 cell; `None` for an invalid resolution.
pub async fn heatmap(pool: &PgPool, car_id: i64, w: Window, resolution: u8, s: &ParkingSettings) -> Result<Option<ParkingHeatmap>, sqlx::Error> {
    let (v, hidden) = visible(pool, car_id, w, s).await?;
    let refs: Vec<(&ParkingStay, f64)> = v.iter().map(|(x, h)| (x, *h)).collect();
    Ok(stays::heatmap(&refs, resolution, hidden))
}

/// Top spots by total time parked in the window.
pub async fn spots(pool: &PgPool, car_id: i64, w: Window, limit: usize, s: &ParkingSettings) -> Result<Vec<ParkingSpot>, sqlx::Error> {
    let (v, _) = visible(pool, car_id, w, s).await?;
    let refs: Vec<(&ParkingStay, f64)> = v.iter().map(|(x, h)| (x, *h)).collect();
    Ok(stays::spots(&refs, limit))
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FindMyCar {
    pub car_id: i64,
    pub parked: bool,
    pub state: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub place: Option<Place>,
    pub since: Option<Ts>,
    pub hours: Option<f64>,
    pub battery_level: Option<f64>,
    pub source: &'static str,
}

/// Where the car is: the live position (MQTT, else TeslaMate's latest
/// position), else the last drive's end.
pub async fn find_my_car(pool: &PgPool, car_id: i64, live: Option<LiveState>) -> Result<FindMyCar, sqlx::Error> {
    let rk = db::range_kind(pool).await?;
    let last = drives::last(pool, rk, car_id).await?;
    let now = Utc::now();
    let driving = live.as_ref().and_then(|s| s.state.as_deref()) == Some("driving") || last.as_ref().is_some_and(|d| d.end_date.is_none());
    let since = if driving { None } else { last.as_ref().and_then(|d| d.end_date) };
    let last_end = last.as_ref().map(|d| d.end.clone());
    let live_pos = live.as_ref().and_then(|s| Some((s.latitude?, s.longitude?)));
    let (lat, lon, place, source) = match (live_pos, &last_end) {
        (Some((lat, lon)), Some(p)) => {
            // Same spot as the last drive's end → reuse its address/geofence.
            let near = matches!((p.latitude, p.longitude), (Some(a), Some(b)) if haversine_km(a, b, lat, lon) <= 0.3);
            let place = if near {
                Place { latitude: Some(lat), longitude: Some(lon), ..p.clone() }
            } else {
                Place { latitude: Some(lat), longitude: Some(lon), geofence_name: live.as_ref().and_then(|s| s.geofence.clone()), ..Default::default() }
            };
            (Some(lat), Some(lon), Some(place), "live")
        }
        (Some((lat, lon)), None) => (
            Some(lat),
            Some(lon),
            Some(Place { latitude: Some(lat), longitude: Some(lon), geofence_name: live.as_ref().and_then(|s| s.geofence.clone()), ..Default::default() }),
            "live",
        ),
        (None, Some(p)) => (p.latitude, p.longitude, Some(p.clone()), "last_drive"),
        (None, None) => (None, None, None, "last_drive"),
    };
    Ok(FindMyCar {
        car_id,
        parked: !driving,
        state: live.as_ref().and_then(|s| s.state.clone()),
        latitude: lat,
        longitude: lon,
        place,
        since,
        hours: since.map(|s| round((now - s.0).num_milliseconds() as f64 / 3_600_000.0, 2)),
        battery_level: live.as_ref().and_then(|s| s.battery_level).or(last.and_then(|d| d.end_battery_level)),
        source,
    })
}
