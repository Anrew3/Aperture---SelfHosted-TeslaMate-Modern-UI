//! Parking history: stays between drives, a heat map of time parked, top
//! spots. Read-only, from `drives`, `charging_processes` and `states`; no
//! `positions` scan and no egress.
//!
//! Service API: [`stays`], [`heatmap`], [`spots`]; settings in
//! [`settings::ParkingSettings`].

pub mod settings;
pub mod stays;

use chrono::{DateTime, Utc};
use sqlx::PgPool;

pub use self::settings::ParkingSettings;
use self::stays::{HiddenFence, ParkingHeatmap, ParkingSpot, ParkingStay};
use crate::{
    db::{
        self,
        charges::{self, ChargeFilter},
        drives::{self, DriveFilter},
    },
    insights::{Window, states_between},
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
