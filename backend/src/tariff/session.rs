//! Exact cost of one charging session under a [`RateSchedule`].
//!
//! The session is split at every rate change ([`RateSchedule::segments`]).
//! Energy comes from TeslaMate's `charges` samples: the increase of
//! `charge_energy_added` between two samples is spread over that interval by
//! time (negative steps count as 0), then everything is scaled so the total
//! equals TeslaMate's billed energy `max(energy_used, energy_added)`. Each kWh
//! is priced at the rate in force when it was added; per-minute rates use the
//! minutes inside the segment. Free Supercharging wins over everything.

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::schedule::{Rate, RateSchedule, Segment};
use crate::{cost::round2, time::Ts};

/// One `charges` row: time and cumulative `charge_energy_added` (kWh).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChargeSample {
    pub at: DateTime<Utc>,
    pub energy_added_kwh: f64,
}

/// What is needed to price a session.
#[derive(Clone, Copy, Debug)]
pub struct SessionInput<'a> {
    pub start: DateTime<Utc>,
    /// `end_date`, else the last sample, else `start`.
    pub end: DateTime<Utc>,
    pub energy_added_kwh: Option<f64>,
    pub energy_used_kwh: Option<f64>,
    /// Ordered by time.
    pub samples: &'a [ChargeSample],
    /// Tesla Supercharger and the car has free Supercharging (see [`crate::cost`]).
    pub free_supercharging: bool,
}

/// `CostSegment` in docs/API.md.
#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct CostSegment {
    pub start: Ts,
    pub end: Ts,
    pub rate: Rate,
    /// Rule name; `None` = the default rate.
    pub rule: Option<String>,
    pub energy_kwh: f64,
    pub minutes: f64,
    pub cost: f64,
}

/// `CostBreakdown` in docs/API.md.
#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct SessionCost {
    /// Rounded to cents. `None` when a per-kWh rate applies and no energy is known.
    pub total: Option<f64>,
    pub session_fee: Option<f64>,
    pub free_supercharging: bool,
    /// Billed energy, `max(energy_used, energy_added)` (or the sample sum).
    pub energy_kwh: Option<f64>,
    pub segments: Vec<CostSegment>,
}

fn round_to(v: f64, d: i32) -> f64 {
    let f = 10f64.powi(d);
    (v * f).round() / f
}

fn ms(a: DateTime<Utc>, b: DateTime<Utc>) -> f64 {
    (b - a).num_milliseconds() as f64
}

/// Adds `kwh` added during `[a, b]` to the segments it overlaps, by time.
fn spread(segs: &[Segment], energy: &mut [f64], a: DateTime<Utc>, b: DateTime<Utc>, kwh: f64) {
    if kwh <= 0.0 || segs.is_empty() {
        return;
    }
    if b <= a {
        let i = segs.iter().position(|s| s.start <= a && a < s.end).unwrap_or(segs.len() - 1);
        energy[i] += kwh;
        return;
    }
    let total = ms(a, b);
    for (i, s) in segs.iter().enumerate() {
        let lo = a.max(s.start);
        let hi = b.min(s.end);
        if hi > lo {
            energy[i] += kwh * ms(lo, hi) / total;
        }
    }
}

/// Prices one session. See the module docs for the method.
pub fn price_session(schedule: &RateSchedule, s: &SessionInput) -> SessionCost {
    if s.free_supercharging {
        return SessionCost { total: Some(0.0), session_fee: None, free_supercharging: true, energy_kwh: billed(s), segments: vec![] };
    }
    let end = s.end.max(s.start);
    let mut segs = schedule.segments(s.start, end);
    if segs.is_empty() {
        let rule = schedule.rule_at(s.start);
        segs.push(Segment { start: s.start, end, rate: schedule.rate_at(s.start), rule });
    }

    // Energy per segment from the sample deltas.
    let mut energy = vec![0.0; segs.len()];
    let (mut prev_t, mut prev_e) = (s.start, 0.0_f64);
    let mut measured = 0.0;
    for x in s.samples {
        let t = x.at.clamp(s.start, end);
        let e = x.energy_added_kwh;
        if !e.is_finite() {
            continue;
        }
        let d = (e - prev_e).max(0.0);
        spread(&segs, &mut energy, prev_t, t, d);
        measured += d;
        prev_t = t;
        prev_e = e;
    }
    let target = billed(s).or((measured > 0.0).then_some(measured));
    match target {
        Some(t) if measured > 0.0 => energy.iter_mut().for_each(|e| *e *= t / measured),
        Some(t) => {
            // No usable samples: spread evenly over the session.
            energy.iter_mut().for_each(|e| *e = 0.0);
            spread(&segs, &mut energy, s.start, end, t);
        }
        None => {}
    }

    let mut unknown = false;
    let mut sum = 0.0;
    let segments: Vec<CostSegment> = segs
        .iter()
        .zip(&energy)
        .map(|(g, &kwh)| {
            let minutes = ms(g.start, g.end) / 60_000.0;
            let cost = match g.rate {
                Rate::Free => 0.0,
                Rate::PerKwh(p) => {
                    unknown |= target.is_none();
                    p * kwh
                }
                Rate::PerMinute(p) => p * minutes,
            };
            sum += cost;
            CostSegment {
                start: Ts(g.start),
                end: Ts(g.end),
                rate: g.rate,
                rule: schedule.rule_name(g.rule).map(str::to_string),
                energy_kwh: round_to(kwh, 3),
                minutes: round_to(minutes, 2),
                cost: round_to(cost, 4),
            }
        })
        .collect();
    let fee = schedule.session_fee.filter(|f| *f > 0.0);
    SessionCost {
        total: (!unknown).then(|| round2(fee.unwrap_or(0.0) + sum)),
        session_fee: fee,
        free_supercharging: false,
        energy_kwh: target.map(|t| round_to(t, 3)),
        segments,
    }
}

/// TeslaMate's billed energy: `max(energy_used, energy_added)`.
fn billed(s: &SessionInput) -> Option<f64> {
    match (s.energy_used_kwh, s.energy_added_kwh) {
        (Some(u), Some(a)) => Some(u.max(a)),
        (Some(u), None) => Some(u),
        (None, Some(a)) => Some(a),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cost::{self, BillingType, Pricing, Session},
        tariff::schedule::{RateRule, WeekTime},
    };
    use chrono::{Duration, NaiveDateTime, TimeZone, Weekday::*};
    use chrono_tz::Tz;

    const LA: &str = "America/Los_Angeles";

    fn at(s: &str) -> DateTime<Utc> {
        let n = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        let tz: Tz = LA.parse().unwrap();
        tz.from_local_datetime(&n).single().unwrap().with_timezone(&Utc)
    }

    fn free_weekends(default: Rate) -> RateSchedule {
        RateSchedule {
            timezone: LA.into(),
            default,
            rules: vec![RateRule {
                name: "Free weekend".into(),
                start: WeekTime::new(Fri, 21, 0),
                end: WeekTime::new(Sun, 21, 0),
                months: None,
                rate: Rate::Free,
                priority: 0,
            }],
            session_fee: None,
        }
    }

    /// Constant-power samples every minute from `start` for `minutes`.
    fn samples(start: DateTime<Utc>, minutes: i64, kw: f64) -> Vec<ChargeSample> {
        (0..=minutes)
            .map(|i| ChargeSample { at: start + Duration::minutes(i), energy_added_kwh: kw * i as f64 / 60.0 })
            .collect()
    }

    fn input<'a>(start: DateTime<Utc>, end: DateTime<Utc>, added: f64, used: Option<f64>, s: &'a [ChargeSample]) -> SessionInput<'a> {
        SessionInput { start, end, energy_added_kwh: Some(added), energy_used_kwh: used, samples: s, free_supercharging: false }
    }

    #[test]
    fn sunday_evening_split_at_21() {
        // Sun 20:00–23:00 at 11 kW: 11 kWh free, 22 kWh at 0.31.
        let (a, b) = (at("2026-11-29 20:00"), at("2026-11-29 23:00"));
        let smp = samples(a, 180, 11.0);
        let c = price_session(&free_weekends(Rate::PerKwh(0.31)), &input(a, b, 33.0, None, &smp));
        assert_eq!(c.segments.len(), 2);
        assert_eq!(c.segments[0].rule.as_deref(), Some("Free weekend"));
        assert!((c.segments[0].energy_kwh - 11.0).abs() < 1e-6);
        assert_eq!(c.segments[0].cost, 0.0);
        assert_eq!(c.segments[1].rule, None);
        assert!((c.segments[1].energy_kwh - 22.0).abs() < 1e-6);
        assert_eq!(c.total, Some(6.82));
        assert_eq!(c.segments[1].minutes, 120.0);
    }

    #[test]
    fn scaled_to_max_of_used_and_added() {
        // Samples sum to 33 kWh, TeslaMate bills max(used 36.3, added 33) = 36.3 → ×1.1.
        let (a, b) = (at("2026-11-29 20:00"), at("2026-11-29 23:00"));
        let smp = samples(a, 180, 11.0);
        let c = price_session(&free_weekends(Rate::PerKwh(0.31)), &input(a, b, 33.0, Some(36.3), &smp));
        assert_eq!(c.energy_kwh, Some(36.3));
        assert!((c.segments[0].energy_kwh - 12.1).abs() < 1e-6);
        assert!((c.segments[1].energy_kwh - 24.2).abs() < 1e-6);
        assert_eq!(c.total, Some(7.5));
    }

    #[test]
    fn uneven_power_follows_the_samples() {
        // 1 h at 20 kW before 21:00, then 1 h at 2 kW: the cheap kWh are the free ones.
        let (a, b) = (at("2026-11-29 20:00"), at("2026-11-29 22:00"));
        let mut smp = samples(a, 60, 20.0);
        smp.extend((1..=60).map(|i| ChargeSample { at: a + Duration::minutes(60 + i), energy_added_kwh: 20.0 + 2.0 * i as f64 / 60.0 }));
        let c = price_session(&free_weekends(Rate::PerKwh(0.5)), &input(a, b, 22.0, None, &smp));
        assert!((c.segments[0].energy_kwh - 20.0).abs() < 1e-6);
        assert_eq!(c.total, Some(1.0));
        // A counter reset (negative step) adds nothing; counting resumes from the new value.
        let mut reset = smp.clone();
        for i in 10..=60 {
            reset[60 + i].energy_added_kwh = 2.0 * (i - 10) as f64 / 60.0;
        }
        let c2 = price_session(&free_weekends(Rate::PerKwh(0.5)), &SessionInput { energy_added_kwh: None, ..input(a, b, 0.0, None, &reset) });
        assert_eq!(c2.total, Some(0.98));
    }

    #[test]
    fn flat_schedule_equals_teslamate_formula() {
        let (a, b) = (at("2026-11-24 10:00"), at("2026-11-24 13:00"));
        let smp = samples(a, 180, 11.0);
        let mut s = RateSchedule::flat(LA, Rate::PerKwh(0.3));
        s.session_fee = Some(1.0);
        let c = price_session(&s, &input(a, b, 31.0, Some(34.5), &smp));
        let p = Pricing { billing_type: BillingType::PerKwh, cost_per_unit: Some(0.3), session_fee: Some(1.0) };
        let tm = cost::charge_cost(&Session { energy_added_kwh: Some(31.0), energy_used_kwh: Some(34.5), duration_min: Some(180.0), ..Default::default() }, Some(&p));
        assert_eq!(c.total, tm);
        assert_eq!(c.total, Some(11.35));
        assert_eq!(c.session_fee, Some(1.0));
    }

    #[test]
    fn per_minute_uses_segment_time() {
        // 0.10/min until Fri 21:00, then free: 30 min paid.
        let s = free_weekends(Rate::PerMinute(0.1));
        let (a, b) = (at("2026-11-27 20:30"), at("2026-11-27 22:00"));
        let c = price_session(&s, &input(a, b, 10.0, None, &[]));
        assert_eq!(c.segments[0].minutes, 30.0);
        assert_eq!(c.total, Some(3.0));
        // and matches TeslaMate for a flat per-minute tariff
        let flat = RateSchedule { session_fee: Some(1.0), ..RateSchedule::flat(LA, Rate::PerMinute(0.26)) };
        let c = price_session(&flat, &input(a, a + Duration::minutes(29), 10.0, None, &[]));
        assert_eq!(c.total, Some(8.54));
    }

    #[test]
    fn session_fee_once() {
        let mut s = free_weekends(Rate::PerKwh(0.31));
        s.session_fee = Some(2.5);
        let (a, b) = (at("2026-11-29 20:00"), at("2026-11-29 23:00"));
        let smp = samples(a, 180, 11.0);
        let c = price_session(&s, &input(a, b, 33.0, None, &smp));
        assert_eq!(c.total, Some(9.32));
        assert_eq!(c.session_fee, Some(2.5));
        // fully inside the free window: only the fee
        let (a, b) = (at("2026-11-28 10:00"), at("2026-11-28 12:00"));
        let smp = samples(a, 120, 11.0);
        assert_eq!(price_session(&s, &input(a, b, 22.0, None, &smp)).total, Some(2.5));
    }

    #[test]
    fn free_supercharging_wins() {
        let s = RateSchedule::flat(LA, Rate::PerKwh(0.6));
        let (a, b) = (at("2026-11-24 10:00"), at("2026-11-24 10:30"));
        let c = price_session(&s, &SessionInput { free_supercharging: true, ..input(a, b, 40.0, Some(42.0), &[]) });
        assert_eq!(c.total, Some(0.0));
        assert!(c.free_supercharging);
        assert!(c.segments.is_empty());
    }

    #[test]
    fn no_samples_spreads_evenly_and_unknown_energy() {
        let s = free_weekends(Rate::PerKwh(0.31));
        let (a, b) = (at("2026-11-29 20:00"), at("2026-11-29 23:00"));
        let c = price_session(&s, &input(a, b, 33.0, None, &[]));
        assert_eq!(c.total, Some(6.82));
        let c = price_session(&s, &SessionInput { energy_added_kwh: None, ..input(a, b, 0.0, None, &[]) });
        assert_eq!(c.total, None, "per-kWh with no energy is unknown");
        // all-free schedule needs no energy
        let c = price_session(&RateSchedule::flat(LA, Rate::Free), &SessionInput { energy_added_kwh: None, ..input(a, b, 0.0, None, &[]) });
        assert_eq!(c.total, Some(0.0));
    }

    #[test]
    fn zero_length_session() {
        let a = at("2026-11-29 20:00");
        let c = price_session(&free_weekends(Rate::PerKwh(0.31)), &input(a, a, 1.0, None, &[]));
        assert_eq!(c.segments.len(), 1);
        assert_eq!(c.total, Some(0.0));
    }

    #[test]
    fn dst_night_session() {
        // Fall back in LA: a Sat 23:00 → Sun 03:00 session lasts 5 h; all free under free weekends.
        let s = free_weekends(Rate::PerKwh(0.31));
        let a = at("2026-10-31 23:00");
        let b = a + Duration::hours(5);
        let smp = samples(a, 300, 7.0);
        let c = price_session(&s, &input(a, b, 35.0, None, &smp));
        assert_eq!(c.total, Some(0.0));
        assert_eq!(c.segments.len(), 1);
        assert_eq!(c.segments[0].minutes, 300.0);
    }
}
