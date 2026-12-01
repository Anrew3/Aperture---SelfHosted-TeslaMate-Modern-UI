//! Pure charge planning: which spans of a rate schedule to charge in so the car
//! reaches its target by departure at minimum cost (docs/API.md "Smart charge
//! scheduling"). No I/O; every input is passed in, so tests use a fake clock.

use chrono::{DateTime, Datelike, Duration, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::Serialize;

use super::rates::per_kwh;
use crate::tariff::{ChargeSample, Rate, RateSchedule, SessionInput, price_session};
use crate::time::Ts;

/// Full power up to this SoC …
pub const TAPER_START: f64 = 90.0;
/// … then linearly down to this fraction of it at 100 %.
pub const TAPER_FLOOR: f64 = 0.4;
/// Battery kWh / grid kWh (charging losses) for cost estimates.
pub const CHARGE_EFFICIENCY: f64 = 0.9;

const K: f64 = (1.0 - TAPER_FLOOR) / (100.0 - TAPER_START);

/// Power at `soc` as a fraction of the charger's power.
pub fn power_factor(soc: f64) -> f64 {
    if soc <= TAPER_START { 1.0 } else { (1.0 - K * (soc.min(100.0) - TAPER_START)).max(TAPER_FLOOR) }
}

/// Hours to charge from `a` to `b` % (taper included).
pub fn hours_between(a: f64, b: f64, capacity_kwh: f64, power_kw: f64) -> f64 {
    if b <= a || power_kw <= 0.0 || capacity_kwh <= 0.0 {
        return 0.0;
    }
    let per_pct = capacity_kwh / 100.0 / power_kw;
    let lin_end = b.min(TAPER_START);
    let mut h = if a < lin_end { (lin_end - a) * per_pct } else { 0.0 };
    let (ta, tb) = (a.max(TAPER_START), b.min(100.0));
    if tb > ta {
        // ∫ ds / (1 − K(s − 90)) = −ln(1 − K(s − 90)) / K
        let f = |s: f64| (1.0 - K * (s - TAPER_START)).ln();
        h += (f(ta) - f(tb)) / K * per_pct;
    }
    h
}

/// SoC after charging `hours` from `a` (never above 100).
pub fn soc_after(a: f64, hours: f64, capacity_kwh: f64, power_kw: f64) -> f64 {
    if hours <= 0.0 || power_kw <= 0.0 || capacity_kwh <= 0.0 {
        return a;
    }
    let pct_per_h = power_kw / capacity_kwh * 100.0;
    let mut soc = a;
    let mut h = hours;
    if soc < TAPER_START {
        let need = (TAPER_START - soc) / pct_per_h;
        if h <= need {
            return soc + h * pct_per_h;
        }
        soc = TAPER_START;
        h -= need;
    }
    // Inverse of the taper integral.
    let x0 = 1.0 - K * (soc - TAPER_START);
    let x = x0 * (-K * h * pct_per_h).exp();
    (TAPER_START + (1.0 - x) / K).min(100.0)
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RateKind {
    Free,
    Cheap,
    Regular,
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct RateSpan {
    pub start: Ts,
    pub end: Ts,
    pub price_per_kwh: f64,
    pub kind: RateKind,
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct ChargeWindow {
    pub start: Ts,
    pub end: Ts,
    pub price_per_kwh: f64,
    pub kind: RateKind,
    pub energy_kwh: f64,
    pub cost: f64,
    pub soc_from: f64,
    pub soc_to: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanInput {
    pub now: DateTime<Utc>,
    pub departure: DateTime<Utc>,
    pub current_soc: f64,
    pub target_soc: f64,
    pub capacity_kwh: f64,
    pub power_kw: f64,
}

/// What [`plan`] computes (the API's `SmartChargePlan` adds context around it).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub energy_needed_kwh: f64,
    pub charge_hours: f64,
    pub windows: Vec<ChargeWindow>,
    pub rates: Vec<RateSpan>,
    /// The whole session as it would be billed: windows + session fee (+ per-minute time plugged in).
    pub cost: f64,
    pub session_fee: Option<f64>,
    pub charge_now_cost: f64,
    pub savings: f64,
    pub start_at: Option<DateTime<Utc>>,
    pub ready_at: Option<DateTime<Utc>>,
    pub meets_target: bool,
    pub soc_at_departure: f64,
    pub earliest_ready_at: DateTime<Utc>,
}

impl Plan {
    /// Whether `t` falls inside a planned window.
    pub fn in_window(&self, t: DateTime<Utc>) -> bool {
        self.windows.iter().any(|w| w.start.0 <= t && t < w.end.0)
    }
}

fn round(v: f64, d: i32) -> f64 {
    let m = 10f64.powi(d);
    (v * m).round() / m
}

fn dur_h(a: DateTime<Utc>, b: DateTime<Utc>) -> f64 {
    (b - a).num_milliseconds() as f64 / 3_600_000.0
}

fn add_h(t: DateTime<Utc>, h: f64) -> DateTime<Utc> {
    t + Duration::milliseconds((h * 3_600_000.0).round() as i64)
}

fn kind_of(rate: Rate, price: f64, max: f64) -> RateKind {
    if rate.is_free() || price <= 1e-9 {
        RateKind::Free
    } else if price + 1e-9 < max {
        RateKind::Cheap
    } else {
        RateKind::Regular
    }
}

/// A stretch of time to charge in, at one rate.
struct Piece {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    rate: Rate,
}

/// Walks `pieces` in time order from `soc` with the taper model, filling energy, SoC and cost.
fn walk(pieces: &[Piece], soc: f64, target: f64, inp: &PlanInput, max: f64) -> (Vec<ChargeWindow>, f64) {
    let mut s = soc;
    let mut out = Vec::new();
    for p in pieces {
        if s >= target - 1e-9 {
            break;
        }
        let h = dur_h(p.start, p.end);
        let to = soc_after(s, h, inp.capacity_kwh, inp.power_kw).min(target);
        // Trim the piece when the target is reached early (taper, rounding).
        let used = hours_between(s, to, inp.capacity_kwh, inp.power_kw).min(h);
        let energy = inp.capacity_kwh * (to - s) / 100.0;
        let price = per_kwh(p.rate, inp.power_kw);
        out.push(ChargeWindow {
            start: Ts(p.start),
            end: Ts(add_h(p.start, used)),
            price_per_kwh: round(price, 4),
            kind: kind_of(p.rate, price, max),
            energy_kwh: energy,
            cost: energy / CHARGE_EFFICIENCY * price,
            soc_from: s,
            soc_to: to,
        });
        s = to;
    }
    out.retain(|w| w.end.0 > w.start.0);
    (out, s)
}

/// Prices charging in `windows` (plugged in from `from`) as the session will be
/// billed ([`price_session`]: energy per rate, per-minute time, session fee).
fn session_cost(sched: &RateSchedule, from: DateTime<Utc>, windows: &[ChargeWindow]) -> Option<f64> {
    let end = windows.last().map(|w| w.end.0).unwrap_or(from).max(from);
    let mut samples = vec![ChargeSample { at: from, energy_added_kwh: 0.0 }];
    let mut cum = 0.0;
    for w in windows {
        samples.push(ChargeSample { at: w.start.0, energy_added_kwh: cum });
        cum += w.energy_kwh;
        samples.push(ChargeSample { at: w.end.0, energy_added_kwh: cum });
    }
    if cum <= 0.0 {
        return Some(0.0);
    }
    price_session(
        sched,
        &SessionInput {
            start: from,
            end,
            energy_added_kwh: Some(cum),
            energy_used_kwh: Some(cum / CHARGE_EFFICIENCY),
            samples: &samples,
            free_supercharging: false,
        },
    )
    .total
}

/// Plans charging from `inp.now` to `inp.departure` over a time-of-use
/// schedule. `None` when there is no time left before departure.
///
/// Window selection is [`RateSchedule::cheapest_windows`] for the charging
/// *time* the taper model needs (free first, then cheapest, ties → earliest;
/// it may return several separate windows and excludes the session fee); the
/// windows are then walked in time order with the taper to get energy, SoC and
/// cost, and the whole session is priced with [`price_session`].
pub fn plan(inp: &PlanInput, sched: &RateSchedule) -> Option<Plan> {
    let soc = inp.current_soc.clamp(0.0, 100.0);
    let target = inp.target_soc.clamp(0.0, 100.0);
    let hours = hours_between(soc, target, inp.capacity_kwh, inp.power_kw);
    let energy = (inp.capacity_kwh * (target - soc) / 100.0).max(0.0);
    let segs = sched.segments(inp.now, inp.departure);
    if segs.is_empty() || inp.power_kw <= 0.0 {
        return None;
    }
    let max = segs.iter().map(|s| per_kwh(s.rate, inp.power_kw)).filter(|p| p.is_finite()).fold(0.0, f64::max);
    let rates: Vec<RateSpan> = segs
        .iter()
        .map(|s| {
            let price = per_kwh(s.rate, inp.power_kw);
            RateSpan { start: Ts(s.start), end: Ts(s.end), price_per_kwh: round(price, 4), kind: kind_of(s.rate, price, max) }
        })
        .collect();

    // Time at full power ↔ "energy" for cheapest_windows (the taper only stretches time).
    let picks: Vec<Piece> = sched
        .cheapest_windows(inp.now, inp.departure, hours * inp.power_kw, inp.power_kw)
        .into_iter()
        .map(|w| Piece { start: w.start, end: w.end, rate: w.rate })
        .collect();
    let (mut windows, reached) = walk(&picks, soc, target, inp, max);
    let meets = reached >= target - 0.05;
    let windows_cost: f64 = windows.iter().map(|w| w.cost).sum();
    let cost = session_cost(sched, inp.now, &windows).unwrap_or(windows_cost);

    // Charging now, continuously, for the same energy as the plan (may run past departure).
    let earliest = add_h(inp.now, hours);
    let now_until = add_h(inp.now, hours_between(soc, reached.min(target), inp.capacity_kwh, inp.power_kw)).max(inp.now + Duration::minutes(1));
    let now_pieces: Vec<Piece> =
        sched.segments(inp.now, now_until).into_iter().map(|s| Piece { start: s.start, end: s.end, rate: s.rate }).collect();
    let (now_windows, _) = walk(&now_pieces, soc, reached.min(target), inp, max);
    let now_sum: f64 = now_windows.iter().map(|w| w.cost).sum();
    let charge_now_cost = session_cost(sched, inp.now, &now_windows).unwrap_or(now_sum);

    for w in &mut windows {
        w.energy_kwh = round(w.energy_kwh, 2);
        w.cost = round(w.cost, 2);
        w.soc_from = round(w.soc_from, 1);
        w.soc_to = round(w.soc_to, 1);
    }
    Some(Plan {
        energy_needed_kwh: round(energy, 2),
        charge_hours: round(hours, 2),
        start_at: windows.first().map(|w| w.start.0),
        ready_at: if meets { Some(windows.last().map(|w| w.end.0).unwrap_or(inp.now)) } else { None },
        windows,
        rates,
        cost: round(cost, 2),
        session_fee: sched.session_fee.filter(|f| *f > 0.0),
        charge_now_cost: round(charge_now_cost, 2),
        savings: round((charge_now_cost - cost).max(0.0), 2),
        meets_target: meets,
        soc_at_departure: round(reached.max(soc), 1),
        earliest_ready_at: earliest,
    })
}

// ------------------------------------------------------------ departure time

/// The next departure instant of a plan (`time` "HH:MM" local to `timezone`;
/// `days` 0 = Sunday; empty = next occurrence). Mirrors `web/src/lib/departure.ts`.
pub fn next_departure(time: &str, days: &[u8], timezone: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    if time.len() != 5 {
        return None;
    }
    let t = NaiveTime::parse_from_str(time, "%H:%M").ok()?;
    let tz: Tz = timezone.parse().unwrap_or(Tz::UTC);
    let today = now.with_timezone(&tz).date_naive();
    for i in 0..8 {
        let d = today + Duration::days(i);
        if !days.is_empty() && !days.contains(&(d.weekday().num_days_from_sunday() as u8)) {
            continue;
        }
        let naive = d.and_time(t);
        // Ambiguous (clocks go back): the first one. Skipped (clocks go forward): one hour later.
        let local = tz.from_local_datetime(&naive).earliest().or_else(|| tz.from_local_datetime(&(naive + Duration::hours(1))).earliest())?;
        let utc = local.with_timezone(&Utc);
        if utc > now {
            return Some(utc);
        }
    }
    None
}

/// "Start charging at 21:00 Friday" in the departure time zone.
pub fn advice(p: &Plan, target: f64, departure: DateTime<Utc>, now: DateTime<Utc>, timezone: &str) -> String {
    let tz: Tz = timezone.parse().unwrap_or(Tz::UTC);
    let at = |t: DateTime<Utc>| t.with_timezone(&tz).format("%H:%M %A").to_string();
    if p.windows.is_empty() && p.meets_target {
        return format!("Already at {target:.0}%: no charging needed");
    }
    if !p.meets_target {
        return format!("Charge now: it won't reach {target:.0}% by {} (ready {} at the earliest)", at(departure), at(p.earliest_ready_at));
    }
    match p.start_at {
        Some(s) if s <= now + Duration::minutes(1) => format!("Charge now, until {}", at(p.windows[0].end.0)),
        Some(s) => format!("Start charging at {}", at(s)),
        None => "No charging needed".into(),
    }
}
#[cfg(test)]
pub(crate) mod tests {
    use chrono::Weekday;

    use super::*;
    use crate::tariff::{RateRule, WeekTime};

    fn utc(s: &str) -> DateTime<Utc> {
        crate::time::parse_iso(s).unwrap()
    }

    fn input(now: &str, dep: &str, soc: f64, target: f64, cap: f64, kw: f64) -> PlanInput {
        PlanInput { now: utc(now), departure: utc(dep), current_soc: soc, target_soc: target, capacity_kwh: cap, power_kw: kw }
    }

    fn rule(start: WeekTime, end: WeekTime, rate: Rate) -> RateRule {
        RateRule { name: "Window".into(), start, end, months: None, rate, priority: 0 }
    }

    /// The same `(h1, m1, h2, m2, rate)` windows every day, over a per-kWh default.
    pub(crate) fn daily(tz: &str, default: f64, windows: &[(u16, u16, u16, u16, Rate)]) -> RateSchedule {
        const DAYS: [Weekday; 7] = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun];
        let mut rules = Vec::new();
        for (i, d) in DAYS.iter().enumerate() {
            for &(h1, m1, h2, m2, rate) in windows {
                let end_day = if (h2, m2) <= (h1, m1) { DAYS[(i + 1) % 7] } else { *d };
                rules.push(rule(WeekTime::new(*d, h1, m1), WeekTime::new(end_day, h2, m2), rate));
            }
        }
        let s = RateSchedule { timezone: tz.into(), default: Rate::PerKwh(default), rules, session_fee: None };
        s.validate().unwrap();
        s
    }

    fn free_weekend() -> RateSchedule {
        let s = RateSchedule {
            timezone: "America/Los_Angeles".into(),
            default: Rate::PerKwh(0.30),
            rules: vec![rule(WeekTime::new(Weekday::Fri, 21, 0), WeekTime::new(Weekday::Sun, 21, 0), Rate::Free)],
            session_fee: None,
        };
        s.validate().unwrap();
        s
    }

    #[test]
    fn taper_model() {
        assert_eq!(power_factor(50.0), 1.0);
        assert!((power_factor(100.0) - TAPER_FLOOR).abs() < 1e-9);
        // 75 kWh, 7.5 kW: 1 % = 0.1 h below the taper.
        assert!((hours_between(50.0, 80.0, 75.0, 7.5) - 3.0).abs() < 1e-9);
        // 90 → 100 takes longer than 10 linear percent (1 h) …
        let h = hours_between(90.0, 100.0, 75.0, 7.5);
        assert!(h > 1.5 && h < 1.6, "{h}");
        // … and soc_after inverts it, across the taper boundary too.
        for (a, b) in [(20.0, 80.0), (85.0, 95.0), (90.0, 100.0), (10.0, 99.0)] {
            let h = hours_between(a, b, 75.0, 7.5);
            assert!((soc_after(a, h, 75.0, 7.5) - b).abs() < 1e-6, "{a}->{b}");
        }
        assert_eq!(soc_after(99.0, 100.0, 75.0, 7.5), 100.0);
    }

    /// Plug in Friday 18:00, leave Monday 07:00; free Friday 21:00 – Sunday 21:00.
    #[test]
    fn free_weekend_plan() {
        let sched = free_weekend();
        // 2026-11-27 is a Friday; 18:00 PST = 02:00Z next day.
        let inp = input("2026-11-28T02:00:00Z", "2026-11-30T15:00:00Z", 30.0, 80.0, 75.0, 7.5);
        let p = plan(&inp, &sched).unwrap();
        let free_start = utc("2026-11-28T05:00:00Z"); // Fri 21:00 PST
        let free_end = utc("2026-11-30T05:00:00Z"); // Sun 21:00 PST
        assert!(p.meets_target);
        assert_eq!(p.windows.len(), 1, "{:?}", p.windows);
        let w = &p.windows[0];
        assert_eq!(w.kind, RateKind::Free);
        assert!(w.start.0 >= free_start && w.end.0 <= free_end, "{w:?}");
        assert_eq!(w.start.0, free_start, "ties → earliest");
        assert_eq!(p.cost, 0.0);
        assert!((p.energy_needed_kwh - 37.5).abs() < 1e-9);
        // Charging now: 3 regular hours (22.5 kWh / 0.9 × 0.30) before the free window.
        assert_eq!(p.charge_now_cost, 7.5);
        assert_eq!(p.savings, 7.5);
        assert_eq!(p.start_at, Some(free_start));
        assert_eq!(p.ready_at, Some(w.end.0));
        let kinds: Vec<RateKind> = p.rates.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, vec![RateKind::Regular, RateKind::Free, RateKind::Regular]);
        // The tariff module agrees on the free hours available.
        let free_h: f64 = sched.hours_by_rate(inp.now, inp.departure).iter().filter(|(r, _)| r.is_free()).map(|(_, h)| h).sum();
        assert_eq!(free_h, 48.0);
        assert_eq!(advice(&p, 80.0, inp.departure, inp.now, "America/Los_Angeles"), "Start charging at 21:00 Friday");
    }

    /// Cheapest first, split across separate windows when one is too short.
    #[test]
    fn splits_across_windows_and_prefers_free() {
        // Night 00:00–05:00 cheap 0.10, 11:00–13:00 free (solar), else 0.40.
        let sched = daily("UTC", 0.40, &[(0, 0, 5, 0, Rate::PerKwh(0.10)), (11, 0, 13, 0, Rate::Free)]);
        // 6 h needed: 2 h free + 4 h cheap.
        let inp = input("2026-12-01T18:00:00Z", "2026-12-02T14:00:00Z", 20.0, 80.0, 75.0, 7.5);
        let p = plan(&inp, &sched).unwrap();
        assert!(p.meets_target);
        let got: Vec<(String, String, RateKind)> =
            p.windows.iter().map(|w| (w.start.0.format("%H:%M").to_string(), w.end.0.format("%H:%M").to_string(), w.kind)).collect();
        assert_eq!(got, vec![("00:00".into(), "04:00".into(), RateKind::Cheap), ("11:00".into(), "13:00".into(), RateKind::Free)]);
        // 30 kWh into the battery at 0.10, grid = / 0.9; priced by price_session.
        assert!((p.cost - 3.33).abs() < 0.01, "{}", p.cost);
        assert_eq!(p.ready_at, Some(utc("2026-12-02T13:00:00Z")));
        let soc: Vec<(f64, f64)> = p.windows.iter().map(|w| (w.soc_from, w.soc_to)).collect();
        assert_eq!(soc, vec![(20.0, 60.0), (60.0, 80.0)]);
    }

    #[test]
    fn session_fee_and_per_minute_rates() {
        let mut sched = daily("UTC", 0.40, &[(0, 0, 5, 0, Rate::PerKwh(0.10))]);
        sched.session_fee = Some(1.0);
        let inp = input("2026-12-01T20:00:00Z", "2026-12-02T07:00:00Z", 50.0, 60.0, 75.0, 7.5);
        let p = plan(&inp, &sched).unwrap();
        // 7.5 kWh / 0.9 × 0.10 = 0.83, plus the fee once.
        assert_eq!(p.cost, 1.83);
        assert_eq!(p.session_fee, Some(1.0));
        // The fee applies either way: savings are the energy difference only.
        assert!((p.charge_now_cost - (7.5 / 0.9 * 0.40 + 1.0)).abs() < 0.01, "{}", p.charge_now_cost);
        assert_eq!(p.savings, round(p.charge_now_cost - p.cost, 2));
        // Per-minute rate: converted at the charging power for selection and display.
        let pm = RateSchedule { timezone: "UTC".into(), default: Rate::PerMinute(0.05), rules: vec![], session_fee: None };
        let p = plan(&inp, &pm).unwrap();
        assert!((p.rates[0].price_per_kwh - 0.4).abs() < 1e-9);
    }

    #[test]
    fn insufficient_time() {
        let sched = daily("UTC", 0.40, &[(0, 0, 5, 0, Rate::PerKwh(0.10))]);
        // 3 h until departure, 6 h needed.
        let inp = input("2026-12-01T21:00:00Z", "2026-12-02T00:00:00Z", 20.0, 80.0, 75.0, 7.5);
        let p = plan(&inp, &sched).unwrap();
        assert!(!p.meets_target);
        assert_eq!(p.ready_at, None);
        assert!((p.soc_at_departure - 50.0).abs() < 0.05, "{}", p.soc_at_departure);
        assert_eq!(p.earliest_ready_at, utc("2026-12-02T03:00:00Z"));
        assert_eq!(p.windows.len(), 1);
        assert_eq!(p.windows[0].start.0, inp.now);
        assert_eq!(p.windows[0].end.0, inp.departure);
        // Same energy either way: nothing to save when every minute is already used.
        assert_eq!(p.savings, 0.0);
        assert_eq!(p.charge_now_cost, p.cost);
        let text = advice(&p, 80.0, inp.departure, inp.now, "UTC");
        assert!(text.starts_with("Charge now: it won't reach 80%"), "{text}");
        assert!(plan(&input("2026-12-01T21:00:00Z", "2026-12-01T21:00:00Z", 20.0, 80.0, 75.0, 7.5), &sched).is_none());
    }

    #[test]
    fn taper_extends_the_plan() {
        let sched = RateSchedule::flat("UTC", Rate::PerKwh(0.30));
        let inp = input("2026-12-01T20:00:00Z", "2026-12-02T08:00:00Z", 80.0, 100.0, 75.0, 7.5);
        let p = plan(&inp, &sched).unwrap();
        // 80→90 linear 1 h + 90→100 tapered ≈ 1.53 h.
        assert!(p.charge_hours > 2.5 && p.charge_hours < 2.6, "{}", p.charge_hours);
        assert!(p.meets_target);
        let w = &p.windows[0];
        assert_eq!(w.soc_to, 100.0);
        assert!((p.energy_needed_kwh - 15.0).abs() < 1e-9);
        // Without the taper it would end at 22:00.
        assert!(w.end.0 > utc("2026-12-01T22:30:00Z"));
    }

    #[test]
    fn already_at_target() {
        let sched = RateSchedule::flat("UTC", Rate::PerKwh(0.30));
        let inp = input("2026-12-01T20:00:00Z", "2026-12-02T08:00:00Z", 85.0, 80.0, 75.0, 7.5);
        let p = plan(&inp, &sched).unwrap();
        assert!(p.windows.is_empty() && p.meets_target);
        assert_eq!(p.ready_at, Some(inp.now));
        assert_eq!(p.cost, 0.0);
    }

    /// US fall-back night (2026-11-01, Los Angeles): the 00:00–06:00 local cheap
    /// window lasts 7 real hours, and a 07:00 departure is 15:00Z (PST).
    #[test]
    fn dst_fall_back() {
        let tz = "America/Los_Angeles";
        // Saturday 2026-10-31 20:00 PDT = 2026-11-01T03:00Z.
        let now = utc("2026-11-01T03:00:00Z");
        let dep = next_departure("07:00", &[0], tz, now).unwrap();
        assert_eq!(dep, utc("2026-11-01T15:00:00Z"));
        let sched = daily(tz, 0.40, &[(0, 0, 6, 0, Rate::PerKwh(0.10))]);
        let cheap: Vec<_> = sched.segments(now, dep).into_iter().filter(|s| s.rate == Rate::PerKwh(0.10)).collect();
        assert_eq!(cheap[0].start, utc("2026-11-01T07:00:00Z"));
        assert_eq!(cheap[0].end, utc("2026-11-01T14:00:00Z"));
        // 6.5 h needed: fits only because the night is 25 hours long.
        let inp = PlanInput { now, departure: dep, current_soc: 15.0, target_soc: 80.0, capacity_kwh: 75.0, power_kw: 7.5 };
        let p = plan(&inp, &sched).unwrap();
        assert!(p.meets_target);
        assert_eq!(p.windows.len(), 1);
        assert_eq!(p.windows[0].kind, RateKind::Cheap);
        assert_eq!(p.windows[0].start.0, utc("2026-11-01T07:00:00Z"));
        assert_eq!(p.windows[0].end.0, utc("2026-11-01T13:30:00Z"));
        assert_eq!(advice(&p, 80.0, dep, now, tz), "Start charging at 00:00 Sunday");

        // Spring forward (2026-03-08): 02:30 does not exist → 03:30 PDT.
        let d = next_departure("02:30", &[], tz, utc("2026-03-08T08:00:00Z")).unwrap();
        assert_eq!(d, utc("2026-03-08T10:30:00Z"));
    }

    #[test]
    fn next_departure_weekdays() {
        // Monday 2026-11-30 10:00Z; Mon-Fri 08:00 UTC → Tuesday.
        let now = utc("2026-11-30T10:00:00Z");
        assert_eq!(next_departure("08:00", &[1, 2, 3, 4, 5], "UTC", now), Some(utc("2026-12-01T08:00:00Z")));
        assert_eq!(next_departure("12:00", &[], "UTC", now), Some(utc("2026-11-30T12:00:00Z")));
        assert_eq!(next_departure("8:00", &[], "UTC", now), None);
    }
}
