//! Monthly report and yearly "Wrapped" recap.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::Serialize;

use super::{
    savings::{self, CostedKwh, DriveKm, Savings},
    settings::InsightSettings,
    trips::TripSummary,
    vampire::grid_kwh,
};
use crate::{
    db::{charges::ChargeSummary, drives::DriveSummary, round},
    fuel::FuelContext,
    time::Ts,
};

/// Lower bound for the "most efficient drive" (short hops are noisy).
pub const MIN_EFFICIENT_DRIVE_KM: f64 = 10.0;
pub const TOP_PLACES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Month { year: i32, month: u32 },
    Year { year: i32 },
}

impl Period {
    /// Exactly one of `year=YYYY` or `month=YYYY-MM`.
    pub fn parse(year: Option<&str>, month: Option<&str>) -> Result<Self, String> {
        let bad_year = || "year must be YYYY (2000..2100)".to_string();
        let y = |s: &str| s.parse::<i32>().ok().filter(|y| (2000..=2100).contains(y) && s.len() == 4);
        match (year.filter(|s| !s.is_empty()), month.filter(|s| !s.is_empty())) {
            (Some(ys), None) => y(ys).map(|year| Period::Year { year }).ok_or_else(bad_year),
            (None, Some(ms)) => {
                let (ys, mm) = ms.split_once('-').ok_or("month must be YYYY-MM")?;
                let year = y(ys).ok_or_else(bad_year)?;
                let month = mm.parse::<u32>().ok().filter(|m| (1..=12).contains(m) && mm.len() == 2).ok_or("month must be YYYY-MM")?;
                Ok(Period::Month { year, month })
            }
            _ => Err("pass exactly one of year=YYYY or month=YYYY-MM".into()),
        }
    }

    pub fn bounds(self) -> (DateTime<Utc>, DateTime<Utc>) {
        let d = |y: i32, m: u32| NaiveDate::from_ymd_opt(y, m, 1).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc();
        match self {
            Period::Year { year } => (d(year, 1), d(year + 1, 1)),
            Period::Month { year, month: 12 } => (d(year, 12), d(year + 1, 1)),
            Period::Month { year, month } => (d(year, month), d(year, month + 1)),
        }
    }

    pub fn label(self) -> String {
        match self {
            Period::Year { year } => format!("{year}"),
            Period::Month { year, month } => format!("{year}-{month:02}"),
        }
    }

    fn kind(self) -> &'static str {
        match self {
            Period::Year { .. } => "year",
            Period::Month { .. } => "month",
        }
    }

    /// Bucket start for a timestamp: day (month report) or month (year recap).
    fn bucket(self, t: DateTime<Utc>) -> DateTime<Utc> {
        let d = t.date_naive();
        let day = match self {
            Period::Year { .. } => NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap(),
            Period::Month { .. } => d,
        };
        day.and_hms_opt(0, 0, 0).unwrap().and_utc()
    }

    fn all_buckets(self) -> Vec<DateTime<Utc>> {
        let (from, to) = self.bounds();
        let mut v = Vec::new();
        let mut t = from;
        while t < to {
            v.push(t);
            t = match self {
                Period::Month { .. } => t + chrono::Duration::days(1),
                Period::Year { .. } => {
                    let (y, m) = if t.month() == 12 { (t.year() + 1, 1) } else { (t.year(), t.month() + 1) };
                    NaiveDate::from_ymd_opt(y, m, 1).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc()
                }
            };
        }
        v
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct TopPlace {
    pub name: String,
    pub geofence_id: Option<i64>,
    pub visits: u32,
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct RecapBucket {
    pub start: Ts,
    pub distance_km: f64,
    pub energy_kwh: f64,
    pub cost: Option<f64>,
}

#[derive(Serialize, Clone, Debug, utoipa::ToSchema)]
pub struct Recap {
    pub car_id: i64,
    pub period: &'static str,
    pub label: String,
    pub from: Ts,
    pub to: Ts,
    pub distance_km: f64,
    pub drives: u32,
    pub driving_min: f64,
    pub days_driven: u32,
    pub energy_kwh: f64,
    pub efficiency_wh_km: Option<f64>,
    pub charged_kwh: f64,
    pub added_kwh: f64,
    pub charging_sessions: u32,
    pub ac_kwh: f64,
    pub dc_kwh: f64,
    pub cost: Option<f64>,
    pub cost_per_100km: Option<f64>,
    pub idle_kwh: f64,
    pub savings: Savings,
    pub top_places: Vec<TopPlace>,
    pub longest_trip: Option<TripSummary>,
    pub longest_drive: Option<DriveSummary>,
    pub most_efficient_drive: Option<DriveSummary>,
    pub buckets: Vec<RecapBucket>,
}

fn add(acc: &mut Option<f64>, v: Option<f64>) {
    if let Some(v) = v {
        *acc = Some(acc.unwrap_or(0.0) + v);
    }
}

/// Drives as (day, km) for the savings maths.
pub fn drive_km(drives: &[DriveSummary]) -> Vec<DriveKm> {
    drives.iter().map(|d| DriveKm { day: d.start_date.0.date_naive(), km: d.distance_km.unwrap_or(0.0) }).collect()
}

/// Pure recap over the drives/charges/trips of the period.
#[allow(clippy::too_many_arguments)]
pub fn compute(
    car_id: i64,
    period: Period,
    drives: &[DriveSummary],
    charges: &[ChargeSummary],
    trips: &[TripSummary],
    idle_kwh: f64,
    s: &InsightSettings,
    fuel: &FuelContext,
) -> Recap {
    let (from, to) = period.bounds();
    let distance: f64 = drives.iter().filter_map(|d| d.distance_km).sum();
    let energy: f64 = drives.iter().filter_map(|d| d.energy_kwh).sum();
    let days: BTreeSet<NaiveDate> = drives.iter().map(|d| d.start_date.0.date_naive()).collect();

    let mut places: HashMap<(Option<i64>, String), u32> = HashMap::new();
    for d in drives {
        if let Some(name) = d.end.geofence_name.clone().or_else(|| d.end.address.clone()) {
            *places.entry((d.end.geofence_id, name)).or_default() += 1;
        }
    }
    let mut top: Vec<TopPlace> = places.into_iter().map(|((g, name), visits)| TopPlace { name, geofence_id: g, visits }).collect();
    top.sort_by(|a, b| b.visits.cmp(&a.visits).then_with(|| a.name.cmp(&b.name)));
    top.truncate(TOP_PLACES);

    let mut buckets: BTreeMap<DateTime<Utc>, RecapBucket> =
        period.all_buckets().into_iter().map(|t| (t, RecapBucket { start: Ts(t), distance_km: 0.0, energy_kwh: 0.0, cost: None })).collect();
    for d in drives {
        if let Some(b) = buckets.get_mut(&period.bucket(d.start_date.0)) {
            b.distance_km += d.distance_km.unwrap_or(0.0);
            b.energy_kwh += d.energy_kwh.unwrap_or(0.0);
        }
    }
    let mut cost = None;
    let (mut charged, mut added, mut ac, mut dc) = (0.0, 0.0, 0.0, 0.0);
    let mut costed = Vec::with_capacity(charges.len());
    for c in charges {
        let a = c.energy_added_kwh.unwrap_or(0.0).max(0.0);
        let g = grid_kwh(c.energy_added_kwh, c.energy_used_kwh);
        charged += g;
        added += a;
        match c.kind {
            Some("dc") => dc += a,
            Some("ac") => ac += a,
            _ => {}
        }
        add(&mut cost, c.cost);
        costed.push(CostedKwh { kwh: g, cost: c.cost });
        if let Some(b) = buckets.get_mut(&period.bucket(c.start_date.0)) {
            add(&mut b.cost, c.cost);
        }
    }
    let longest_drive = drives.iter().filter(|d| d.distance_km.is_some()).max_by(|a, b| a.distance_km.unwrap_or(0.0).total_cmp(&b.distance_km.unwrap_or(0.0))).cloned();
    let most_efficient = drives
        .iter()
        .filter(|d| d.distance_km.unwrap_or(0.0) >= MIN_EFFICIENT_DRIVE_KM && d.efficiency_wh_km.is_some_and(|e| e > 0.0))
        .min_by(|a, b| a.efficiency_wh_km.unwrap_or(f64::MAX).total_cmp(&b.efficiency_wh_km.unwrap_or(f64::MAX)))
        .cloned();
    let longest_trip = trips.iter().max_by(|a, b| a.distance_km.total_cmp(&b.distance_km)).cloned();

    Recap {
        car_id,
        period: period.kind(),
        label: period.label(),
        from: Ts(from),
        to: Ts(to),
        distance_km: round(distance, 2),
        drives: drives.len() as u32,
        driving_min: drives.iter().filter_map(|d| d.duration_min).sum(),
        days_driven: days.len() as u32,
        energy_kwh: round(energy, 2),
        efficiency_wh_km: crate::db::drives::efficiency_wh_km(Some(energy), Some(distance)),
        charged_kwh: round(charged, 2),
        added_kwh: round(added, 2),
        charging_sessions: charges.len() as u32,
        ac_kwh: round(ac, 2),
        dc_kwh: round(dc, 2),
        cost: cost.map(|c| round(c, 2)),
        cost_per_100km: cost.filter(|_| distance > 1.0).map(|c| round(c / distance * 100.0, 2)),
        idle_kwh: round(idle_kwh, 2),
        savings: savings::compute(car_id, (Some(from), Some(to)), &drive_km(drives), &costed, s, fuel),
        top_places: top,
        longest_trip,
        longest_drive,
        most_efficient_drive: most_efficient,
        buckets: buckets
            .into_values()
            .map(|mut b| {
                b.distance_km = round(b.distance_km, 2);
                b.energy_kwh = round(b.energy_kwh, 2);
                b.cost = b.cost.map(|c| round(c, 2));
                b
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Place;

    #[test]
    fn period_parsing_and_bounds() {
        assert_eq!(Period::parse(Some("2026"), None), Ok(Period::Year { year: 2026 }));
        assert_eq!(Period::parse(None, Some("2026-11")), Ok(Period::Month { year: 2026, month: 11 }));
        for (y, m) in [(None, None), (Some("2026"), Some("2026-11")), (Some("26"), None), (None, Some("2026-13")), (None, Some("2026-1")), (None, Some("x"))] {
            assert!(Period::parse(y, m).is_err(), "{y:?} {m:?}");
        }
        let (f, t) = Period::Month { year: 2026, month: 12 }.bounds();
        assert_eq!((f.to_rfc3339(), t.to_rfc3339()), ("2026-12-01T00:00:00+00:00".into(), "2027-01-01T00:00:00+00:00".into()));
        assert_eq!(Period::Month { year: 2026, month: 2 }.all_buckets().len(), 28);
        assert_eq!(Period::Year { year: 2026 }.all_buckets().len(), 12);
        assert_eq!(Period::Month { year: 2026, month: 3 }.label(), "2026-03");
    }

    fn d(id: i64, start: &str, km: f64, wh_km: f64, to: &str) -> DriveSummary {
        DriveSummary {
            id,
            car_id: 1,
            start_date: Ts(crate::time::parse_iso(start).unwrap()),
            end_date: None,
            duration_min: Some(30.0),
            start: Place::default(),
            end: Place { geofence_name: Some(to.into()), ..Default::default() },
            distance_km: Some(km),
            speed_max: None,
            power_max: None,
            power_min: None,
            start_battery_level: None,
            end_battery_level: None,
            start_range_km: None,
            end_range_km: None,
            energy_kwh: Some(km * wh_km / 1000.0),
            efficiency_wh_km: Some(wh_km),
            outside_temp_avg: None,
            inside_temp_avg: None,
            ascent: None,
            descent: None,
        }
    }

    #[test]
    fn month_recap() {
        let drives = vec![
            d(1, "2026-11-02T08:00:00Z", 12.0, 150.0, "Work"),
            d(2, "2026-11-02T17:00:00Z", 12.0, 140.0, "Home"),
            d(3, "2026-11-03T08:00:00Z", 12.0, 160.0, "Work"),
            d(4, "2026-11-14T08:00:00Z", 200.0, 170.0, "Monterey"),
            d(5, "2026-11-20T08:00:00Z", 3.0, 90.0, "Shop"),
        ];
        let s = InsightSettings { vehicle_mode: crate::insights::settings::VehicleMode::Custom, ..Default::default() };
        let r = compute(1, Period::Month { year: 2026, month: 11 }, &drives, &[], &[], 1.5, &s, &FuelContext::manual(&s));
        assert_eq!(r.period, "month");
        assert_eq!(r.drives, 5);
        assert_eq!(r.days_driven, 4);
        assert_eq!(r.distance_km, 239.0);
        assert_eq!(r.top_places[0], TopPlace { name: "Work".into(), geofence_id: None, visits: 2 });
        assert_eq!(r.longest_drive.as_ref().unwrap().id, 4);
        assert_eq!(r.most_efficient_drive.as_ref().unwrap().id, 2, "the 3 km drive is too short to count");
        assert_eq!(r.buckets.len(), 30);
        assert_eq!(r.buckets[1].distance_km, 24.0);
        assert_eq!(r.cost, None);
        assert_eq!(r.savings.saved, None);
        assert_eq!(r.savings.petrol_litres, round(239.0 * 0.08, 2));
        assert_eq!(r.idle_kwh, 1.5);
    }
}
