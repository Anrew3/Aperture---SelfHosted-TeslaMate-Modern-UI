//! Energy heat map: aggregate driving segments into H3 cells.
//!
//! Positions arrive ordered by `(drive_id, date)`. Each consecutive pair within
//! a drive is a segment with energy `mean(power kW) × Δt h` (positive =
//! consumed, negative = regen) and haversine length. Segments with
//! `Δt > 60 s`, `Δt ≤ 0` or length `> 2 km` are skipped (GPS gaps). A segment
//! is binned into the H3 cell of its midpoint. Memory is bounded by the number
//! of distinct cells, not the number of rows.

use std::collections::{HashMap, HashSet};

use h3o::{CellIndex, LatLng, Resolution};
use serde::Serialize;

use crate::geo::haversine_km;

pub const MAX_SEGMENT_SECONDS: f64 = 60.0;
pub const MAX_SEGMENT_KM: f64 = 2.0;
/// Below this distance a cell's Wh/km is too noisy to report.
pub const MIN_KM_FOR_EFFICIENCY: f64 = 0.05;

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub drive_id: i64,
    pub unix_ms: i64,
    pub lat: f64,
    pub lon: f64,
    pub power_kw: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    /// Signed energy in kWh (negative = regen).
    pub kwh: f64,
    pub km: f64,
    pub mid_lat: f64,
    pub mid_lon: f64,
}

/// Computes the segment between two consecutive samples, or `None` when it
/// must be skipped.
pub fn segment(a: &Sample, b: &Sample) -> Option<Segment> {
    if a.drive_id != b.drive_id {
        return None;
    }
    let dt_s = (b.unix_ms - a.unix_ms) as f64 / 1000.0;
    if dt_s <= 0.0 || dt_s > MAX_SEGMENT_SECONDS {
        return None;
    }
    let km = haversine_km(a.lat, a.lon, b.lat, b.lon);
    if !km.is_finite() || km > MAX_SEGMENT_KM {
        return None;
    }
    let power = match (a.power_kw, b.power_kw) {
        (Some(x), Some(y)) => (x + y) / 2.0,
        (Some(x), None) | (None, Some(x)) => x,
        (None, None) => return None,
    };
    Some(Segment {
        kwh: power * dt_s / 3600.0,
        km,
        mid_lat: (a.lat + b.lat) / 2.0,
        mid_lon: (a.lon + b.lon) / 2.0,
    })
}

#[derive(Default, Clone, Copy, Debug)]
struct Acc {
    kwh: f64,
    regen: f64,
    km: f64,
    samples: u64,
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct HeatCell {
    pub h3: String,
    pub kwh: f64,
    pub regen_kwh: f64,
    pub km: f64,
    pub wh_per_km: Option<f64>,
    pub samples: u64,
}

#[derive(Serialize, Clone, Debug, utoipa::ToSchema)]
pub struct Heatmap {
    pub resolution: u8,
    pub metric: String,
    pub cells: Vec<HeatCell>,
    pub max_kwh: f64,
    pub max_wh_per_km: Option<f64>,
    pub drives: u64,
    pub bounds: Option<[f64; 4]>,
}

pub struct Aggregator {
    res: Resolution,
    cells: HashMap<CellIndex, Acc>,
    prev: Option<Sample>,
    drives: HashSet<i64>,
    bounds: Option<[f64; 4]>,
}

fn r6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

impl Aggregator {
    pub fn new(resolution: u8) -> Option<Self> {
        if !(6..=11).contains(&resolution) {
            return None;
        }
        Some(Self {
            res: Resolution::try_from(resolution).ok()?,
            cells: HashMap::new(),
            prev: None,
            drives: HashSet::new(),
            bounds: None,
        })
    }

    pub fn push(&mut self, s: Sample) {
        if !s.lat.is_finite() || !s.lon.is_finite() {
            return;
        }
        if let Some(prev) = self.prev.replace(s)
            && let Some(seg) = segment(&prev, &s)
            && let Ok(ll) = LatLng::new(seg.mid_lat, seg.mid_lon)
        {
            let cell = ll.to_cell(self.res);
            let acc = self.cells.entry(cell).or_default();
            if seg.kwh >= 0.0 {
                acc.kwh += seg.kwh;
            } else {
                acc.regen += -seg.kwh;
            }
            acc.km += seg.km;
            acc.samples += 1;
            self.drives.insert(s.drive_id);
            for (lat, lon) in [(prev.lat, prev.lon), (s.lat, s.lon)] {
                let b = self.bounds.get_or_insert([lon, lat, lon, lat]);
                b[0] = b[0].min(lon);
                b[1] = b[1].min(lat);
                b[2] = b[2].max(lon);
                b[3] = b[3].max(lat);
            }
        }
    }

    pub fn finish(self, metric: &str) -> Heatmap {
        let mut cells: Vec<HeatCell> = self
            .cells
            .into_iter()
            .map(|(cell, a)| HeatCell {
                h3: cell.to_string(),
                kwh: r6(a.kwh),
                regen_kwh: r6(a.regen),
                km: r6(a.km),
                wh_per_km: (a.km >= MIN_KM_FOR_EFFICIENCY)
                    .then(|| ((a.kwh - a.regen) * 1000.0 / a.km * 10.0).round() / 10.0),
                samples: a.samples,
            })
            .collect();
        cells.sort_by(|a, b| a.h3.cmp(&b.h3));
        let max_kwh = cells.iter().map(|c| c.kwh).fold(0.0, f64::max);
        let max_wh_per_km = cells.iter().filter_map(|c| c.wh_per_km).reduce(f64::max);
        Heatmap {
            resolution: u8::from(self.res),
            metric: metric.to_string(),
            cells,
            max_kwh,
            max_wh_per_km,
            drives: self.drives.len() as u64,
            bounds: self.bounds,
        }
    }
}

/// Streams a car's positions (optionally limited by drive start window and
/// drive ids) through `agg`. Memory is bounded by the number of H3 cells.
pub async fn aggregate_car(
    pool: &sqlx::PgPool,
    agg: &mut Aggregator,
    car: i64,
    window: (Option<chrono::DateTime<chrono::Utc>>, Option<chrono::DateTime<chrono::Utc>>),
    drive_ids: Option<&[i64]>,
) -> Result<(), sqlx::Error> {
    use futures_util::TryStreamExt;
    use sqlx::{QueryBuilder, Row};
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
    if let Some(ids) = drive_ids {
        qb.push(" AND d.id = ANY(").push_bind(ids.to_vec()).push(")");
    }
    qb.push(") ORDER BY p.drive_id, p.date");
    let mut rows = qb.build().fetch(pool);
    while let Some(r) = rows.try_next().await? {
        let date: chrono::NaiveDateTime = r.try_get("date")?;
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(drive_id: i64, t: i64, lat: f64, lon: f64, p: Option<f64>) -> Sample {
        Sample { drive_id, unix_ms: t * 1000, lat, lon, power_kw: p }
    }

    #[test]
    fn segment_energy_is_mean_power_times_dt() {
        let seg = segment(&s(1, 0, 37.77, -122.42, Some(20.0)), &s(1, 36, 37.771, -122.42, Some(40.0))).unwrap();
        // mean 30 kW × 0.01 h = 0.3 kWh
        assert!((seg.kwh - 0.3).abs() < 1e-9);
        assert!((seg.km - 0.1112).abs() < 0.001, "{}", seg.km);
        assert!((seg.mid_lat - 37.7705).abs() < 1e-9);
    }

    #[test]
    fn regen_is_negative() {
        let seg = segment(&s(1, 0, 37.77, -122.42, Some(-30.0)), &s(1, 10, 37.7702, -122.42, Some(-10.0))).unwrap();
        assert!(seg.kwh < 0.0);
        assert!((seg.kwh + 20.0 * 10.0 / 3600.0).abs() < 1e-9);
    }

    #[test]
    fn skips_gaps_and_other_drives() {
        let a = s(1, 0, 37.77, -122.42, Some(10.0));
        assert!(segment(&a, &s(1, 61, 37.7701, -122.42, Some(10.0))).is_none(), "dt > 60 s");
        assert!(segment(&a, &s(1, 0, 37.7701, -122.42, Some(10.0))).is_none(), "dt = 0");
        assert!(segment(&a, &s(1, 30, 37.80, -122.42, Some(10.0))).is_none(), "> 2 km");
        assert!(segment(&a, &s(2, 5, 37.7701, -122.42, Some(10.0))).is_none(), "other drive");
        assert!(segment(&s(1, 0, 37.77, -122.42, None), &s(1, 5, 37.7701, -122.42, None)).is_none());
        // one-sided power uses the known value
        let seg = segment(&s(1, 0, 37.77, -122.42, None), &s(1, 36, 37.7701, -122.42, Some(10.0))).unwrap();
        assert!((seg.kwh - 0.1).abs() < 1e-9);
    }

    #[test]
    fn aggregates_into_cells() {
        let mut agg = Aggregator::new(9).unwrap();
        // 20 samples, 5 s apart, ~22 m apart, alternating consumption/regen
        for i in 0..20 {
            let p = if i < 10 { 36.0 } else { -18.0 };
            agg.push(s(7, i * 5, 37.77 + i as f64 * 0.0002, -122.42, Some(p)));
        }
        // a different drive far away, single point: no segment
        agg.push(s(8, 1000, 37.5, -122.0, Some(10.0)));
        let h = agg.finish("energy");
        assert_eq!(h.resolution, 9);
        assert_eq!(h.drives, 1);
        let total_kwh: f64 = h.cells.iter().map(|c| c.kwh).sum();
        let total_regen: f64 = h.cells.iter().map(|c| c.regen_kwh).sum();
        let samples: u64 = h.cells.iter().map(|c| c.samples).sum();
        assert_eq!(samples, 19);
        // 9 full consumption segments at 36 kW × 5 s = 0.05 kWh, 1 mixed (9 kW → 0.0125), 9 regen at 18 kW
        assert!((total_kwh - (9.0 * 0.05 + 0.0125)).abs() < 1e-5, "{total_kwh}");
        assert!((total_regen - 9.0 * 0.025).abs() < 1e-5, "{total_regen}");
        let b = h.bounds.unwrap();
        assert!(b[0] <= b[2] && b[1] < b[3]);
        assert!(h.cells.iter().all(|c| c.h3.len() == 15));
        assert!(h.max_kwh > 0.0);
    }

    #[test]
    fn resolution_bounds() {
        assert!(Aggregator::new(5).is_none());
        assert!(Aggregator::new(12).is_none());
        assert!(Aggregator::new(6).is_some());
        assert!(Aggregator::new(11).is_some());
    }
}
