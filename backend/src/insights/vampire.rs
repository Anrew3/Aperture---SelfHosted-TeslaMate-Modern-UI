//! Vampire drain: range lost while parked, and the energy breakdown.
//!
//! Idle periods are the gaps of at least [`MIN_IDLE_HOURS`] between the end of one
//! drive/charge and the start of the next. What the car lost in between (rated range
//! × `cars.efficiency`) is the idle drain. TeslaMate's `states` table tells how much
//! of each period the car slept; a small least-squares fit turns that into a mean
//! drain power asleep vs awake (sentry, climate keep the car awake).

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::{
    db::{charges::ChargeSummary, drives::DriveSummary, round},
    time::Ts,
};

pub const MIN_IDLE_HOURS: f64 = 1.0;
pub const MAX_PERIODS: usize = 200;

/// A drive or a charge: what the battery looked like at its start and end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Activity {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub start_soc: Option<f64>,
    pub end_soc: Option<f64>,
    pub start_range_km: Option<f64>,
    pub end_range_km: Option<f64>,
}

impl Activity {
    pub fn from_drive(d: &DriveSummary) -> Option<Self> {
        Some(Self {
            start: d.start_date.0,
            end: d.end_date?.0,
            start_soc: d.start_battery_level,
            end_soc: d.end_battery_level,
            start_range_km: d.start_range_km,
            end_range_km: d.end_range_km,
        })
    }
    pub fn from_charge(c: &ChargeSummary) -> Option<Self> {
        Some(Self {
            start: c.start_date.0,
            end: c.end_date?.0,
            start_soc: c.start_battery_level,
            end_soc: c.end_battery_level,
            start_range_km: c.start_range_km,
            end_range_km: c.end_range_km,
        })
    }
}

/// A row of TeslaMate's `states` (`online` / `offline` / `asleep`).
#[derive(Clone, Debug, PartialEq)]
pub struct StateSpan {
    pub asleep: bool,
    pub start: DateTime<Utc>,
    /// `None` = still in this state.
    pub end: Option<DateTime<Utc>>,
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct IdlePeriod {
    pub start: Ts,
    pub end: Ts,
    pub hours: f64,
    pub start_soc: Option<f64>,
    pub end_soc: Option<f64>,
    pub soc_lost: Option<f64>,
    pub start_range_km: Option<f64>,
    pub end_range_km: Option<f64>,
    pub range_lost_km: Option<f64>,
    pub energy_kwh: Option<f64>,
    pub asleep_pct: Option<f64>,
    pub per_day_km: Option<f64>,
    pub per_day_pct: Option<f64>,
    pub per_day_kwh: Option<f64>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default, utoipa::ToSchema)]
pub struct VampireTotals {
    pub periods: u32,
    pub hours: f64,
    pub range_lost_km: f64,
    pub soc_lost: f64,
    pub energy_kwh: f64,
    pub per_day_km: Option<f64>,
    pub per_day_pct: Option<f64>,
    pub per_day_kwh: Option<f64>,
    pub asleep_pct: Option<f64>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Default, utoipa::ToSchema)]
pub struct DrainRates {
    pub asleep_w: Option<f64>,
    pub awake_w: Option<f64>,
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct VampireDrain {
    pub car_id: i64,
    pub min_hours: f64,
    pub totals: VampireTotals,
    pub rates: DrainRates,
    pub periods: Vec<IdlePeriod>,
}

fn hours_between(a: DateTime<Utc>, b: DateTime<Utc>) -> f64 {
    (b - a).num_milliseconds() as f64 / 3_600_000.0
}

fn diff(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    Some(a? - b?)
}

/// Share (0..100) of `[start, end)` the car was asleep. `states` sorted by start.
/// `None` when no state row covers any part of the period.
pub fn asleep_pct(start: DateTime<Utc>, end: DateTime<Utc>, states: &[StateSpan], now: DateTime<Utc>) -> Option<f64> {
    let total = hours_between(start, end);
    if total <= 0.0 {
        return None;
    }
    // States are non-overlapping; skip those that end before the period (binary search on start).
    let first = states.partition_point(|s| s.start < start).saturating_sub(1);
    let (mut covered, mut asleep) = (0.0, 0.0);
    for s in &states[first..] {
        if s.start >= end {
            break;
        }
        let s_end = s.end.unwrap_or(now);
        let o = hours_between(s.start.max(start), s_end.min(end));
        if o > 0.0 {
            covered += o;
            if s.asleep {
                asleep += o;
            }
        }
    }
    (covered > 0.0).then(|| round(asleep / total * 100.0, 1))
}

/// Idle periods between consecutive activities (any order; sorted here).
pub fn idle_periods(
    activities: &[Activity],
    states: &[StateSpan],
    efficiency: Option<f64>,
    min_hours: f64,
    now: DateTime<Utc>,
) -> Vec<IdlePeriod> {
    let mut acts = activities.to_vec();
    acts.sort_by_key(|a| a.start);
    let mut out = Vec::new();
    for w in acts.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let hours = hours_between(a.end, b.start);
        if hours < min_hours {
            continue;
        }
        let soc_lost = diff(a.end_soc, b.start_soc);
        let range_lost = diff(a.end_range_km, b.start_range_km);
        let energy = range_lost.zip(efficiency).map(|(r, e)| r * e);
        let per_day = |v: Option<f64>, d: i32| v.map(|v| round(v / hours * 24.0, d));
        out.push(IdlePeriod {
            start: Ts(a.end),
            end: Ts(b.start),
            hours: round(hours, 2),
            start_soc: a.end_soc,
            end_soc: b.start_soc,
            soc_lost: soc_lost.map(|v| round(v, 1)),
            start_range_km: a.end_range_km,
            end_range_km: b.start_range_km,
            range_lost_km: range_lost.map(|v| round(v, 2)),
            energy_kwh: energy.map(|v| round(v, 3)),
            asleep_pct: asleep_pct(a.end, b.start, states, now),
            per_day_km: per_day(range_lost, 2),
            per_day_pct: per_day(soc_lost, 2),
            per_day_kwh: per_day(energy, 3),
        });
    }
    out
}

pub fn totals(periods: &[IdlePeriod]) -> VampireTotals {
    let mut t = VampireTotals { periods: periods.len() as u32, ..Default::default() };
    let (mut range_h, mut soc_h, mut kwh_h) = (0.0, 0.0, 0.0);
    let (mut sleep_w, mut sleep_h) = (0.0, 0.0);
    for p in periods {
        t.hours += p.hours;
        if let Some(r) = p.range_lost_km {
            t.range_lost_km += r;
            range_h += p.hours;
        }
        if let Some(s) = p.soc_lost {
            t.soc_lost += s;
            soc_h += p.hours;
        }
        if let Some(e) = p.energy_kwh {
            t.energy_kwh += e;
            kwh_h += p.hours;
        }
        if let Some(a) = p.asleep_pct {
            sleep_w += a * p.hours;
            sleep_h += p.hours;
        }
    }
    let rate = |v: f64, h: f64, d: i32| (h > 0.0).then(|| round(v / h * 24.0, d));
    t.per_day_km = rate(t.range_lost_km, range_h, 2);
    t.per_day_pct = rate(t.soc_lost, soc_h, 2);
    t.per_day_kwh = rate(t.energy_kwh, kwh_h, 3);
    t.asleep_pct = (sleep_h > 0.0).then(|| round(sleep_w / sleep_h, 1));
    t.hours = round(t.hours, 2);
    t.range_lost_km = round(t.range_lost_km, 2);
    t.soc_lost = round(t.soc_lost, 1);
    t.energy_kwh = round(t.energy_kwh, 3);
    t
}

/// Non-negative least squares for `kwh ≈ a·asleep_h + b·awake_h`.
/// Returns `(a, b)` in kWh per hour, or `None` with fewer than 3 usable periods.
pub fn fit_rates(samples: &[(f64, f64, f64)]) -> Option<(f64, f64)> {
    if samples.len() < 3 {
        return None;
    }
    let (mut sxx, mut sxy, mut syy, mut sxk, mut syk) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(x, y, k) in samples {
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        sxk += x * k;
        syk += y * k;
    }
    let sse = |a: f64, b: f64| samples.iter().map(|&(x, y, k)| (k - a * x - b * y).powi(2)).sum::<f64>();
    let mut cands: Vec<(f64, f64)> = Vec::new();
    let det = sxx * syy - sxy * sxy;
    if det.abs() > 1e-9 {
        let a = (sxk * syy - syk * sxy) / det;
        let b = (syk * sxx - sxk * sxy) / det;
        if a >= 0.0 && b >= 0.0 {
            cands.push((a, b));
        }
    }
    if sxx > 0.0 {
        cands.push(((sxk / sxx).max(0.0), 0.0));
    }
    if syy > 0.0 {
        cands.push((0.0, (syk / syy).max(0.0)));
    }
    cands.into_iter().min_by(|p, q| sse(p.0, p.1).total_cmp(&sse(q.0, q.1)))
}

pub fn rates(periods: &[IdlePeriod]) -> DrainRates {
    let samples: Vec<(f64, f64, f64)> = periods
        .iter()
        .filter_map(|p| {
            let a = p.asleep_pct? / 100.0;
            Some((p.hours * a, p.hours * (1.0 - a), p.energy_kwh?))
        })
        .collect();
    // Only report a rate for a state that was actually observed.
    let seen_asleep = samples.iter().any(|s| s.0 > 0.0);
    let seen_awake = samples.iter().any(|s| s.1 > 0.0);
    match fit_rates(&samples) {
        Some((a, b)) => DrainRates {
            asleep_w: seen_asleep.then(|| round(a * 1000.0, 0)),
            awake_w: seen_awake.then(|| round(b * 1000.0, 0)),
        },
        None => DrainRates::default(),
    }
}

pub fn compute(car_id: i64, activities: &[Activity], states: &[StateSpan], efficiency: Option<f64>, now: DateTime<Utc>) -> VampireDrain {
    let periods = idle_periods(activities, states, efficiency, MIN_IDLE_HOURS, now);
    let totals = totals(&periods);
    let rates = rates(&periods);
    VampireDrain { car_id, min_hours: MIN_IDLE_HOURS, totals, rates, periods: periods.into_iter().rev().take(MAX_PERIODS).collect() }
}

// ------------------------------------------------------------- breakdown

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct EnergyBreakdown {
    pub car_id: i64,
    pub from: Option<Ts>,
    pub to: Option<Ts>,
    pub charged_kwh: f64,
    pub added_kwh: f64,
    pub charging_loss_kwh: f64,
    pub driving_kwh: f64,
    pub idle_kwh: f64,
    pub idle_awake_kwh: f64,
    pub idle_asleep_kwh: f64,
    pub other_kwh: f64,
}

/// `(energy_added, energy_used)` of each charge: grid kWh is `used`, else `added`.
pub fn grid_kwh(added: Option<f64>, used: Option<f64>) -> f64 {
    used.filter(|u| *u > 0.0).or(added).unwrap_or(0.0).max(0.0)
}

/// Energy breakdown. Idle drain is split asleep/awake with the fitted rates
/// (by time when no fit is available).
pub fn breakdown(
    car_id: i64,
    window: (Option<DateTime<Utc>>, Option<DateTime<Utc>>),
    charges: &[(Option<f64>, Option<f64>)],
    driving_kwh: f64,
    periods: &[IdlePeriod],
    rates: DrainRates,
) -> EnergyBreakdown {
    let charged: f64 = charges.iter().map(|(a, u)| grid_kwh(*a, *u)).sum();
    let added: f64 = charges.iter().filter_map(|c| c.0).filter(|a| *a > 0.0).sum();
    let (mut idle, mut awake) = (0.0, 0.0);
    for p in periods {
        let Some(e) = p.energy_kwh.filter(|e| *e > 0.0) else { continue };
        idle += e;
        let a = p.asleep_pct.unwrap_or(0.0) / 100.0;
        let (ha, hw) = (p.hours * a, p.hours * (1.0 - a));
        let share = match (rates.asleep_w, rates.awake_w) {
            (Some(rs), Some(rw)) if rs * ha + rw * hw > 0.0 => rw * hw / (rs * ha + rw * hw),
            (None, Some(_)) => 1.0,
            (Some(_), None) => 0.0,
            _ => 1.0 - a,
        };
        awake += e * share;
    }
    EnergyBreakdown {
        car_id,
        from: window.0.map(Ts),
        to: window.1.map(Ts),
        charged_kwh: round(charged, 2),
        added_kwh: round(added, 2),
        charging_loss_kwh: round((charged - added).max(0.0), 2),
        driving_kwh: round(driving_kwh, 2),
        idle_kwh: round(idle, 2),
        idle_awake_kwh: round(awake, 2),
        idle_asleep_kwh: round(idle - awake, 2),
        other_kwh: round(added - driving_kwh - idle, 2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        crate::time::parse_iso(s).unwrap()
    }
    fn act(s: &str, e: &str, soc: (f64, f64), range: (f64, f64)) -> Activity {
        Activity { start: at(s), end: at(e), start_soc: Some(soc.0), end_soc: Some(soc.1), start_range_km: Some(range.0), end_range_km: Some(range.1) }
    }

    #[test]
    fn periods_and_rates() {
        let acts = [
            // out of order on purpose
            act("2026-11-02T08:00:00Z", "2026-11-02T08:30:00Z", (78.0, 74.0), (382.2, 362.6)),
            act("2026-11-01T08:00:00Z", "2026-11-01T08:30:00Z", (80.0, 79.0), (392.0, 387.1)),
            // 20 min stop: not idle
            act("2026-11-02T08:50:00Z", "2026-11-02T09:10:00Z", (74.0, 72.0), (362.6, 352.8)),
        ];
        let states = vec![
            StateSpan { asleep: false, start: at("2026-11-01T08:00:00Z"), end: Some(at("2026-11-01T09:30:00Z")) },
            StateSpan { asleep: true, start: at("2026-11-01T09:30:00Z"), end: Some(at("2026-11-02T07:30:00Z")) },
            StateSpan { asleep: false, start: at("2026-11-02T07:30:00Z"), end: None },
        ];
        let now = at("2026-11-03T00:00:00Z");
        let v = compute(1, &acts, &states, Some(0.15), now);
        assert_eq!(v.periods.len(), 1);
        let p = &v.periods[0];
        assert_eq!(p.hours, 23.5);
        assert_eq!(p.soc_lost, Some(1.0));
        assert_eq!(p.range_lost_km, Some(4.9));
        assert_eq!(p.energy_kwh, Some(0.735));
        // 1 h awake + 1.5 h awake out of 23.5 h → 22 h asleep
        assert_eq!(p.asleep_pct, Some(round(22.0 / 23.5 * 100.0, 1)));
        assert_eq!(p.per_day_km, Some(5.0));
        assert_eq!(v.totals.per_day_kwh, Some(round(0.735 / 23.5 * 24.0, 3)));
        assert!(v.rates.asleep_w.is_none(), "fewer than 3 periods: no fit");
    }

    #[test]
    fn asleep_pct_without_states_is_none() {
        assert_eq!(asleep_pct(at("2026-11-01T00:00:00Z"), at("2026-11-01T10:00:00Z"), &[], at("2026-11-02T00:00:00Z")), None);
    }

    #[test]
    fn nnls_recovers_rates() {
        // 0.05 kWh/h asleep (50 W), 0.25 kWh/h awake (250 W, sentry)
        let s: Vec<(f64, f64, f64)> = [(10.0, 2.0), (20.0, 0.0), (5.0, 8.0), (12.0, 12.0)]
            .iter()
            .map(|&(x, y)| (x, y, 0.05 * x + 0.25 * y))
            .collect();
        let (a, b) = fit_rates(&s).unwrap();
        assert!((a - 0.05).abs() < 1e-9 && (b - 0.25).abs() < 1e-9, "{a} {b}");
        // Data that would give a negative awake rate is clamped to the asleep-only fit.
        let s = vec![(10.0, 1.0, 0.4), (10.0, 5.0, 0.3), (10.0, 9.0, 0.2)];
        let (a, b) = fit_rates(&s).unwrap();
        assert!(a > 0.0 && b == 0.0, "{a} {b}");
        assert!(fit_rates(&s[..2]).is_none());
    }

    #[test]
    fn breakdown_balances() {
        let periods = vec![
            IdlePeriod {
                start: Ts(at("2026-11-01T00:00:00Z")),
                end: Ts(at("2026-11-02T00:00:00Z")),
                hours: 24.0,
                start_soc: None,
                end_soc: None,
                soc_lost: None,
                start_range_km: None,
                end_range_km: None,
                range_lost_km: None,
                energy_kwh: Some(2.0),
                asleep_pct: Some(50.0),
                per_day_km: None,
                per_day_pct: None,
                per_day_kwh: None,
            },
            // gained range (cold → warm): not counted as drain
            IdlePeriod {
                start: Ts(at("2026-11-03T00:00:00Z")),
                end: Ts(at("2026-11-04T00:00:00Z")),
                hours: 24.0,
                start_soc: None,
                end_soc: None,
                soc_lost: None,
                start_range_km: None,
                end_range_km: None,
                range_lost_km: None,
                energy_kwh: Some(-0.5),
                asleep_pct: Some(100.0),
                per_day_km: None,
                per_day_pct: None,
                per_day_kwh: None,
            },
        ];
        let rates = DrainRates { asleep_w: Some(50.0), awake_w: Some(250.0) };
        let b = breakdown(1, (None, None), &[(Some(40.0), Some(44.0)), (Some(10.0), None)], 45.0, &periods, rates);
        assert_eq!(b.charged_kwh, 54.0);
        assert_eq!(b.added_kwh, 50.0);
        assert_eq!(b.charging_loss_kwh, 4.0);
        assert_eq!(b.idle_kwh, 2.0);
        // 12 h × 50 W vs 12 h × 250 W → 5/6 of the drain was awake
        assert_eq!(b.idle_awake_kwh, round(2.0 * 250.0 / 300.0, 2));
        assert_eq!(b.idle_asleep_kwh, round(2.0 - 2.0 * 250.0 / 300.0, 2));
        assert_eq!(b.other_kwh, 3.0);
        assert_eq!(grid_kwh(Some(5.0), Some(0.0)), 5.0);
    }
}
