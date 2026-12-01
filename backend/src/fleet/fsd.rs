//! FSD-miles attribution (pure). An APPROXIMATION from the Fleet Telemetry counter
//! `SelfDrivingMilesSinceReset` (1-mile steps): it says how many FSD miles were added and
//! roughly when, not when FSD was engaged.

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;

pub const KM_PER_MILE: f64 = 1.609_344;
/// A drive owns the steps whose time is in `[start − BEFORE, end + AFTER]` (telemetry latency).
pub const BEFORE: TimeDelta = TimeDelta::minutes(1);
pub const AFTER: TimeDelta = TimeDelta::minutes(3);
/// Larger jumps are treated as bogus (or a long gap that can't be attributed).
pub const MAX_STEP_MILES: f64 = 1000.0;

/// One counter increase: `miles` added, reported at `ts`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub ts: DateTime<Utc>,
    pub miles: f64,
}

/// Increases of a cumulative counter (time-sorted samples). A decrease is a reset: the new
/// value counts as driven since the reset.
pub fn steps(samples: &[(DateTime<Utc>, f64)]) -> Vec<Step> {
    let mut out = Vec::new();
    let mut prev: Option<f64> = None;
    for &(ts, v) in samples {
        if !v.is_finite() || v < 0.0 {
            continue;
        }
        if let Some(p) = prev {
            let d = if v >= p { v - p } else { v };
            if d > 1e-9 && d <= MAX_STEP_MILES {
                out.push(Step { ts, miles: d });
            }
        }
        prev = Some(v);
    }
    out
}

/// Σ miles of the steps inside the drive's window.
pub fn sum_in(steps: &[Step], start: DateTime<Utc>, end: DateTime<Utc>) -> (f64, usize) {
    let (a, b) = (start - BEFORE, end + AFTER);
    steps.iter().filter(|s| s.ts >= a && s.ts <= b).fold((0.0, 0), |(m, n), s| (m + s.miles, n + 1))
}

/// `FsdSegment` in docs/API.md.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, utoipa::ToSchema)]
pub struct Segment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub km: f64,
}

/// Path time ranges driven before each step: walk back along the path from the step's time
/// by `miles × 1.609 km`, not before the previous step (or the path start).
/// `path`: `(unix_ms, lat, lon)`, time-sorted.
pub fn segments(path: &[(i64, f64, f64)], steps_in_drive: &[Step]) -> Vec<Segment> {
    if path.len() < 2 {
        return Vec::new();
    }
    // Cumulative distance per path point.
    let mut cum = Vec::with_capacity(path.len());
    let mut d = 0.0;
    cum.push(0.0);
    for w in path.windows(2) {
        d += crate::geo::haversine_km(w[0].1, w[0].2, w[1].1, w[1].2);
        cum.push(d);
    }
    let dist_at = |ms: i64| -> f64 {
        let i = path.partition_point(|p| p.0 <= ms);
        if i == 0 {
            return 0.0;
        }
        if i >= path.len() {
            return *cum.last().unwrap_or(&0.0);
        }
        let (a, b) = (path[i - 1], path[i]);
        let f = if b.0 > a.0 { (ms - a.0) as f64 / (b.0 - a.0) as f64 } else { 0.0 };
        cum[i - 1] + (cum[i] - cum[i - 1]) * f
    };
    let time_at = |km: f64| -> i64 {
        let i = cum.partition_point(|c| *c < km);
        if i == 0 {
            return path[0].0;
        }
        if i >= cum.len() {
            return path[path.len() - 1].0;
        }
        let (ca, cb) = (cum[i - 1], cum[i]);
        let f = if cb > ca { (km - ca) / (cb - ca) } else { 1.0 };
        path[i - 1].0 + ((path[i].0 - path[i - 1].0) as f64 * f).round() as i64
    };
    let (first, last) = (path[0].0, path[path.len() - 1].0);
    let mut out: Vec<Segment> = Vec::new();
    let mut floor_ms = first;
    for s in steps_in_drive {
        let end_ms = s.ts.timestamp_millis().clamp(first, last);
        let km = s.miles * KM_PER_MILE;
        let start_ms = time_at((dist_at(end_ms) - km).max(0.0)).max(floor_ms).min(end_ms);
        if end_ms > start_ms {
            match out.last_mut() {
                Some(prev) if prev.end_ms >= start_ms => {
                    prev.end_ms = end_ms;
                    prev.km = ((prev.km + km) * 1000.0).round() / 1000.0;
                }
                _ => out.push(Segment { start_ms, end_ms, km: (km * 1000.0).round() / 1000.0 }),
            }
        }
        floor_ms = end_ms;
    }
    out
}

/// FSD and driven distance for one drive window.
#[derive(Clone, Debug, PartialEq)]
pub struct DriveShare {
    pub fsd_km: f64,
    pub driven_km: Option<f64>,
    pub pct: Option<f64>,
    /// "telemetry" (MilesSinceReset delta) or "distance" (the drive's odometer distance).
    pub denominator: Option<&'static str>,
    pub increments: usize,
}

/// FSD % uses the `MilesSinceReset` delta when it covers at least the FSD delta, else the drive distance.
pub fn share(fsd: &[Step], total: &[Step], start: DateTime<Utc>, end: DateTime<Utc>, distance_km: Option<f64>) -> DriveShare {
    let (fsd_mi, n) = sum_in(fsd, start, end);
    let (tot_mi, _) = sum_in(total, start, end);
    let fsd_km = fsd_mi * KM_PER_MILE;
    let (driven, denom) = if tot_mi > 0.0 && tot_mi + 1e-9 >= fsd_mi {
        (Some(tot_mi * KM_PER_MILE), Some("telemetry"))
    } else {
        (distance_km.filter(|d| *d > 0.0), distance_km.filter(|d| *d > 0.0).map(|_| "distance"))
    };
    let pct = driven.map(|d| (fsd_km / d * 100.0).clamp(0.0, 100.0));
    DriveShare {
        fsd_km: (fsd_km * 100.0).round() / 100.0,
        driven_km: driven.map(|d| (d * 100.0).round() / 100.0),
        pct: pct.map(|p| (p * 10.0).round() / 10.0),
        denominator: denom,
        increments: n,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn steps_and_resets() {
        let s = steps(&[
            (t("2026-11-01T10:00:00Z"), 100.0),
            (t("2026-11-01T10:02:00Z"), 101.0),
            (t("2026-11-01T10:03:00Z"), 101.0), // resend, no change
            (t("2026-11-01T10:05:00Z"), 103.0),
            (t("2026-11-02T08:00:00Z"), 1.0), // reset, then 1 mile
            (t("2026-11-02T08:01:00Z"), f64::NAN),
        ]);
        assert_eq!(s.iter().map(|x| x.miles).collect::<Vec<_>>(), vec![1.0, 2.0, 1.0]);
    }

    #[test]
    fn attribution_by_time() {
        let fsd = steps(&[
            (t("2026-11-01T09:00:00Z"), 10.0),
            (t("2026-11-01T10:05:00Z"), 11.0),
            (t("2026-11-01T10:20:00Z"), 13.0),
            (t("2026-11-01T10:32:00Z"), 14.0), // 2 min after the end: still this drive
            (t("2026-11-01T12:00:00Z"), 15.0), // another drive
        ]);
        let total = steps(&[
            (t("2026-11-01T09:00:00Z"), 500.0),
            (t("2026-11-01T10:30:00Z"), 510.0),
        ]);
        let s = share(&fsd, &total, t("2026-11-01T10:00:00Z"), t("2026-11-01T10:30:00Z"), Some(15.0));
        assert_eq!(s.increments, 3);
        assert_eq!(s.fsd_km, 6.44);
        assert_eq!(s.denominator, Some("telemetry"));
        assert_eq!(s.driven_km, Some(16.09));
        assert_eq!(s.pct, Some(40.0));
        // Without MilesSinceReset: the drive distance is the denominator.
        let s = share(&fsd, &[], t("2026-11-01T10:00:00Z"), t("2026-11-01T10:30:00Z"), Some(8.0));
        assert_eq!((s.denominator, s.pct), (Some("distance"), Some(80.5)));
        // Never above 100 %.
        let s = share(&fsd, &[], t("2026-11-01T10:00:00Z"), t("2026-11-01T10:30:00Z"), Some(1.0));
        assert_eq!(s.pct, Some(100.0));
    }

    #[test]
    fn map_segments_walk_back() {
        // A straight path north, 1 point per 10 s, ~0.1 km apart (0.0009° lat ≈ 100 m).
        let t0 = t("2026-11-01T10:00:00Z").timestamp_millis();
        let path: Vec<(i64, f64, f64)> = (0..60).map(|i| (t0 + i * 10_000, 37.70 + 0.0009 * i as f64, -122.40)).collect();
        let st = [Step { ts: DateTime::from_timestamp_millis(t0 + 300_000).unwrap(), miles: 1.0 }];
        let seg = segments(&path, &st);
        assert_eq!(seg.len(), 1);
        assert_eq!(seg[0].end_ms, t0 + 300_000);
        // 1.609 km back at ~10 m/s ≈ 160 s.
        let dur = (seg[0].end_ms - seg[0].start_ms) / 1000;
        assert!((150..=170).contains(&dur), "{dur}");
        // Two adjacent steps merge; a step never reaches back before the previous one.
        let st = [
            Step { ts: DateTime::from_timestamp_millis(t0 + 200_000).unwrap(), miles: 1.0 },
            Step { ts: DateTime::from_timestamp_millis(t0 + 260_000).unwrap(), miles: 1.0 },
        ];
        let seg = segments(&path, &st);
        assert_eq!(seg.len(), 1);
        assert_eq!(seg[0].end_ms, t0 + 260_000);
        assert!(seg[0].start_ms >= t0);
        assert_eq!(segments(&path[..1], &st), vec![]);
    }
}
