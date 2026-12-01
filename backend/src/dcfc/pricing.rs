//! Price resolution for one session at one station.
//!
//! 1. The `priceHistory` snapshot captured nearest **before** the session start
//!    (preferring the session's connector, then "all connectors", then any).
//! 2. Otherwise the current `pricing`: the matching track's time-of-use
//!    `schedule`, evaluated in the site's `timeZone` for every minute of the
//!    session (time-weighted average; handles midnight and DST), else `flatRate`.
//! 3. Otherwise the station row's current `pricePerKwh`.
//!
//! The Tesla member (Tesla-vehicle) rate is used when `use_member_rate` is on
//! and the station is on the Tesla network; otherwise the public rate.
//! Cost = rate × max(energy_used, energy_added) for kWh, or rate × minutes,
//! plus `sessionFee`, rounded to cents (via [`crate::cost::charge_cost`]).

use chrono::{DateTime, Duration, Timelike, Utc};
use chrono_tz::Tz;

use super::{
    matcher::is_tesla_network,
    model::{PriceSnapshot, Pricing, StationDetail, Track},
};
use crate::cost::{self, BillingType};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Kwh,
    Minute,
}

impl Unit {
    pub fn as_str(self) -> &'static str {
        match self {
            Unit::Kwh => "kWh",
            Unit::Minute => "minute",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "kwh" => Some(Unit::Kwh),
            "minute" | "min" | "minutes" | "per_minute" => Some(Unit::Minute),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    History,
    Current,
}

impl Basis {
    pub fn as_str(self) -> &'static str {
        match self {
            Basis::History => "history",
            Basis::Current => "current",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedPrice {
    pub unit: Unit,
    pub rate: f64,
    pub session_fee: Option<f64>,
    pub basis: Basis,
    /// When the price was captured (history) or last updated (current), if known.
    pub captured_at: Option<DateTime<Utc>>,
    pub member: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SessionInfo {
    pub start: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
    pub duration_min: Option<f64>,
    pub energy_added_kwh: Option<f64>,
    pub energy_used_kwh: Option<f64>,
}

fn want_member(d: &StationDetail, use_member_rate: bool) -> bool {
    use_member_rate && is_tesla_network(&d.station)
}

fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    crate::time::parse_iso(s)
}

/// Picks the snapshot nearest before `start`.
fn from_history(d: &StationDetail, start: DateTime<Utc>, member: bool, connector: Option<&str>, unit_hint: Option<Unit>) -> Option<ResolvedPrice> {
    let rate_of = |s: &PriceSnapshot| -> Option<(Unit, f64)> {
        let kwh = s.price_per_kwh.filter(|v| v.is_finite() && *v >= 0.0).map(|v| (Unit::Kwh, v));
        let min = s.price_per_min.filter(|v| v.is_finite() && *v >= 0.0).map(|v| (Unit::Minute, v));
        match unit_hint {
            Some(Unit::Minute) => min.or(kwh),
            _ => kwh.or(min),
        }
    };
    let wanted_rate = if member { "member" } else { "public" };
    // (rate preference, connector preference) — lower is better
    let score = |s: &PriceSnapshot| -> (u8, u8) {
        let r = match s.rate.as_deref() {
            Some(r) if r.eq_ignore_ascii_case(wanted_rate) => 0,
            None => 1,
            _ => 2,
        };
        let c = match (connector, s.connector_type.as_deref()) {
            (Some(w), Some(t)) if t.eq_ignore_ascii_case(w) => 0,
            (_, None) => 1,
            (None, Some(_)) => 1,
            _ => 3,
        };
        (r, c)
    };
    type Best<'a> = (&'a PriceSnapshot, DateTime<Utc>, (u8, u8), Unit, f64);
    let mut best: Option<Best> = None;
    for s in &d.price_history {
        let Some(t) = parse_ts(&s.captured_at) else { continue };
        if t > start {
            continue;
        }
        let Some((unit, rate)) = rate_of(s) else { continue };
        let sc = score(s);
        // a member snapshot is never used for a non-member session
        if !member && s.rate.as_deref().is_some_and(|r| r.eq_ignore_ascii_case("member")) {
            continue;
        }
        // connector known and snapshot is for a different connector → skip
        if sc.1 == 3 {
            continue;
        }
        let better = match &best {
            None => true,
            Some((_, bt, bsc, _, _)) => sc < *bsc || (sc == *bsc && t > *bt),
        };
        if better {
            best = Some((s, t, sc, unit, rate));
        }
    }
    let (s, t, sc, unit, rate) = best?;
    Some(ResolvedPrice {
        unit,
        rate,
        session_fee: s.session_fee.filter(|f| f.is_finite() && *f >= 0.0),
        basis: Basis::History,
        captured_at: Some(t),
        member: member && sc.0 == 0,
    })
}

fn hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h <= 24 && m < 60 && h * 60 + m <= 1440).then_some(h * 60 + m)
}

/// The rate of `track` at a local minute-of-day (0..1440).
pub fn rate_at(track: &Track, minute_of_day: u32) -> Option<f64> {
    for w in &track.schedule {
        let (Some(from), Some(to), Some(rate)) = (hhmm(&w.from), hhmm(&w.to), w.rate) else { continue };
        let inside = if from <= to {
            (from..to).contains(&minute_of_day)
        } else {
            // tolerate windows that wrap midnight even though the API splits them
            minute_of_day >= from || minute_of_day < to
        };
        if inside {
            return Some(rate);
        }
    }
    track.flat_rate
}

fn pick_track(p: &Pricing, member: bool) -> Option<(&Track, bool)> {
    let by = |k: &str| p.tracks.iter().find(|t| t.kind.eq_ignore_ascii_case(k));
    if member && let Some(t) = by("member") {
        return Some((t, true));
    }
    by("public").or_else(|| by("single")).or_else(|| p.tracks.iter().find(|t| !t.kind.eq_ignore_ascii_case("member"))).map(|t| (t, false))
}

/// Time-weighted average rate over `[start, end)` evaluated per minute in `tz`.
pub fn tou_rate(track: &Track, tz: Tz, start: DateTime<Utc>, end: Option<DateTime<Utc>>) -> Option<f64> {
    if track.schedule.is_empty() {
        return track.flat_rate;
    }
    let minutes = end.map(|e| (e - start).num_minutes()).unwrap_or(1).clamp(1, 24 * 60);
    let (mut sum, mut n) = (0.0, 0u32);
    for i in 0..minutes {
        let local = (start + Duration::minutes(i)).with_timezone(&tz);
        if let Some(r) = rate_at(track, local.hour() * 60 + local.minute()) {
            sum += r;
            n += 1;
        }
    }
    // rounded to 6 decimals so a uniform window yields its exact rate
    (n > 0).then(|| ((sum / n as f64) * 1e6).round() / 1e6)
}

fn from_current(d: &StationDetail, s: &SessionInfo, member: bool) -> Option<ResolvedPrice> {
    let p = d.pricing.as_ref()?;
    let unit = Unit::parse(&p.unit)?;
    let (track, is_member) = pick_track(p, member)?;
    let tz: Tz = d.time_zone.as_deref().and_then(|z| z.parse().ok()).unwrap_or(chrono_tz::UTC);
    let rate = match s.start {
        Some(start) => tou_rate(track, tz, start, s.end)?,
        None => track.flat_rate?,
    };
    Some(ResolvedPrice {
        unit,
        rate,
        session_fee: None,
        basis: Basis::Current,
        captured_at: d.station.price_updated_at.as_deref().and_then(parse_ts),
        member: is_member,
    })
}

fn from_station_row(d: &StationDetail, member: bool) -> Option<ResolvedPrice> {
    let (rate, is_member) = match (member, d.station.member_price_per_kwh, d.station.price_per_kwh) {
        (true, Some(m), _) => (m, true),
        (_, _, Some(p)) => (p, false),
        _ => return None,
    };
    Some(ResolvedPrice {
        unit: Unit::Kwh,
        rate,
        session_fee: None,
        basis: Basis::Current,
        captured_at: d.station.price_updated_at.as_deref().and_then(parse_ts),
        member: is_member,
    })
}

pub fn resolve(d: &StationDetail, s: &SessionInfo, use_member_rate: bool, connector: Option<&str>) -> Option<ResolvedPrice> {
    let member = want_member(d, use_member_rate);
    let unit_hint = d.pricing.as_ref().and_then(|p| Unit::parse(&p.unit));
    let r = s
        .start
        .and_then(|start| from_history(d, start, member, connector, unit_hint))
        .or_else(|| from_current(d, s, member))
        .or_else(|| from_station_row(d, member))?;
    (r.rate.is_finite() && r.rate >= 0.0 && r.rate < 100.0).then_some(r)
}

/// Session cost for a resolved price (rounded to cents).
pub fn cost(p: &ResolvedPrice, s: &SessionInfo) -> Option<f64> {
    let pricing = cost::Pricing {
        billing_type: match p.unit {
            Unit::Kwh => BillingType::PerKwh,
            Unit::Minute => BillingType::PerMinute,
        },
        cost_per_unit: Some(p.rate),
        session_fee: p.session_fee,
    };
    let session = cost::Session {
        energy_added_kwh: s.energy_added_kwh,
        energy_used_kwh: s.energy_used_kwh,
        duration_min: s.duration_min,
        ..Default::default()
    };
    // Require the variable part: a fee-only "cost" would be misleading here.
    match p.unit {
        Unit::Kwh if s.energy_added_kwh.is_none() && s.energy_used_kwh.is_none() => return None,
        Unit::Minute if s.duration_min.is_none() => return None,
        _ => {}
    }
    cost::charge_cost(&session, Some(&pricing))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dcfc::model::{Station, Window};

    fn t(s: &str) -> DateTime<Utc> {
        crate::time::parse_iso(s).unwrap()
    }
    fn w(from: &str, to: &str, rate: f64) -> Window {
        Window { from: from.into(), to: to.into(), rate: Some(rate) }
    }
    fn tou_track(kind: &str) -> Track {
        // off-peak 0.30, peak 16:00–21:00 0.56, overnight 0.25 split at midnight
        Track {
            kind: kind.into(),
            flat_rate: Some(0.30),
            schedule: vec![w("00:00", "06:00", 0.25), w("16:00", "21:00", 0.56), w("22:00", "24:00", 0.25)],
        }
    }
    fn snap(at: &str, kwh: Option<f64>, min: Option<f64>, fee: Option<f64>, rate: &str, conn: Option<&str>) -> PriceSnapshot {
        PriceSnapshot {
            price_per_kwh: kwh,
            price_per_min: min,
            session_fee: fee,
            captured_at: at.into(),
            rate: Some(rate.into()),
            connector_type: conn.map(Into::into),
        }
    }
    fn detail(network: &str, tz: &str, tracks: Vec<Track>, history: Vec<PriceSnapshot>) -> StationDetail {
        StationDetail {
            station: Station { id: "1".into(), name: "Demo".into(), network: Some(network.into()), ..Default::default() },
            time_zone: Some(tz.into()),
            pricing: Some(Pricing { unit: "kWh".into(), tracks }),
            price_history: history,
        }
    }
    fn session(start: &str, end: &str, added: f64, used: f64) -> SessionInfo {
        let (s, e) = (t(start), t(end));
        SessionInfo {
            start: Some(s),
            end: Some(e),
            duration_min: Some((e - s).num_minutes() as f64),
            energy_added_kwh: Some(added),
            energy_used_kwh: Some(used),
        }
    }

    #[test]
    fn tou_in_site_timezone() {
        let tr = tou_track("public");
        let la: Tz = "America/Los_Angeles".parse().unwrap();
        // 2026-11-18 01:00Z = 17:00 PST → peak
        assert_eq!(tou_rate(&tr, la, t("2026-11-18T01:00:00Z"), Some(t("2026-11-18T01:30:00Z"))), Some(0.56));
        // same instant in New York is 20:00 → still peak; in UTC 01:00 → overnight
        let ny: Tz = "America/New_York".parse().unwrap();
        assert_eq!(tou_rate(&tr, ny, t("2026-11-18T01:00:00Z"), Some(t("2026-11-18T01:30:00Z"))), Some(0.56));
        assert_eq!(tou_rate(&tr, chrono_tz::UTC, t("2026-11-18T01:00:00Z"), Some(t("2026-11-18T01:30:00Z"))), Some(0.25));
        // 12:00 PST → no window → flat rate
        assert_eq!(tou_rate(&tr, la, t("2026-11-18T20:00:00Z"), Some(t("2026-11-18T20:20:00Z"))), Some(0.30));
    }

    #[test]
    fn tou_across_midnight_and_boundaries() {
        let tr = tou_track("public");
        let la: Tz = "America/Los_Angeles".parse().unwrap();
        // 23:50–00:10 PST spans the "22:00–24:00" and "00:00–06:00" windows: both 0.25
        let r = tou_rate(&tr, la, t("2026-11-19T07:50:00Z"), Some(t("2026-11-19T08:10:00Z"))).unwrap();
        assert!((r - 0.25).abs() < 1e-9, "{r}");
        // 20:50–21:10 PST: 10 min peak (0.56) + 10 min flat (0.30) → 0.43
        let r = tou_rate(&tr, la, t("2026-11-19T04:50:00Z"), Some(t("2026-11-19T05:10:00Z"))).unwrap();
        assert!((r - 0.43).abs() < 1e-9, "{r}");
        // a window that wraps midnight is tolerated
        let wrap = Track { kind: "public".into(), flat_rate: None, schedule: vec![w("22:00", "06:00", 0.2)] };
        assert_eq!(rate_at(&wrap, 23 * 60), Some(0.2));
        assert_eq!(rate_at(&wrap, 5 * 60 + 59), Some(0.2));
        assert_eq!(rate_at(&wrap, 6 * 60), None);
        assert_eq!(rate_at(&tou_track("x"), 24 * 60 - 1), Some(0.25), "24:00 means end of day");
    }

    #[test]
    fn history_nearest_before_start() {
        let d = detail(
            "Electrify America",
            "America/Los_Angeles",
            vec![tou_track("public")],
            vec![
                snap("2026-09-01T00:00:00Z", Some(0.48), None, None, "public", None),
                snap("2026-11-01T00:00:00Z", Some(0.52), None, Some(1.0), "public", None),
                snap("2026-11-20T00:00:00Z", Some(0.64), None, None, "public", None), // after start
                snap("2026-11-02T00:00:00Z", Some(0.40), None, None, "public", Some("CHAdeMO")),
            ],
        );
        let s = session("2026-11-18T20:00:00Z", "2026-11-18T20:30:00Z", 40.0, 42.0);
        let p = resolve(&d, &s, false, Some("CCS")).unwrap();
        assert_eq!((p.rate, p.session_fee, p.basis), (0.52, Some(1.0), Basis::History));
        assert_eq!(p.captured_at, Some(t("2026-11-01T00:00:00Z")));
        // 0.52 × 42 + 1.00
        assert_eq!(cost(&p, &s), Some(22.84));
        // CHAdeMO session picks the connector-specific snapshot
        assert_eq!(resolve(&d, &s, false, Some("CHAdeMO")).unwrap().rate, 0.40);
        // before any snapshot → current TOU pricing (12:00 PST → flat 0.30)
        let early = session("2026-08-01T19:00:00Z", "2026-08-01T19:30:00Z", 10.0, 9.0);
        let p = resolve(&d, &early, false, None).unwrap();
        assert_eq!((p.rate, p.basis), (0.30, Basis::Current));
        assert_eq!(cost(&p, &early), Some(3.0));
    }

    #[test]
    fn member_rate_only_for_tesla() {
        let tracks = vec![
            Track { kind: "public".into(), flat_rate: Some(0.50), schedule: vec![] },
            Track { kind: "member".into(), flat_rate: Some(0.38), schedule: vec![] },
        ];
        let s = session("2026-11-18T20:00:00Z", "2026-11-18T20:30:00Z", 30.0, 31.0);
        let tesla = detail("Tesla", "America/Los_Angeles", tracks.clone(), vec![]);
        let p = resolve(&tesla, &s, true, Some("NACS")).unwrap();
        assert_eq!((p.rate, p.member), (0.38, true));
        assert_eq!(resolve(&tesla, &s, false, None).unwrap().rate, 0.50);
        let other = detail("EVgo", "America/Los_Angeles", tracks, vec![]);
        assert_eq!(resolve(&other, &s, true, None).unwrap().rate, 0.50);
        // member history snapshots are skipped for public sessions
        let h = detail("Tesla", "UTC", vec![], vec![
            snap("2026-11-01T00:00:00Z", Some(0.30), None, None, "member", None),
            snap("2026-10-01T00:00:00Z", Some(0.45), None, None, "public", None),
        ]);
        assert_eq!(resolve(&h, &s, false, None).unwrap().rate, 0.45);
        assert_eq!(resolve(&h, &s, true, None).unwrap().rate, 0.30);
    }

    #[test]
    fn per_minute_cost() {
        let mut d = detail("Tesla", "UTC", vec![Track { kind: "public".into(), flat_rate: Some(0.26), schedule: vec![] }], vec![]);
        d.pricing.as_mut().unwrap().unit = "minute".into();
        let s = session("2026-11-18T20:00:00Z", "2026-11-18T20:42:00Z", 30.0, 33.0);
        let p = resolve(&d, &s, false, None).unwrap();
        assert_eq!(p.unit, Unit::Minute);
        assert_eq!(cost(&p, &s), Some(10.92)); // 0.26 × 42
        // history snapshot with per-minute price and a fee
        let d = detail("Tesla", "UTC", vec![], vec![snap("2026-11-01T00:00:00Z", None, Some(0.30), Some(1.5), "public", None)]);
        let p = resolve(&d, &s, false, None).unwrap();
        assert_eq!(cost(&p, &s), Some(14.1)); // 0.30 × 42 + 1.5
    }

    #[test]
    fn kwh_cost_uses_max_energy_and_requires_energy() {
        let d = detail("EVgo", "UTC", vec![Track { kind: "single".into(), flat_rate: Some(0.5), schedule: vec![] }], vec![]);
        let s = session("2026-11-18T20:00:00Z", "2026-11-18T20:30:00Z", 40.0, 38.0);
        let p = resolve(&d, &s, false, None).unwrap();
        assert_eq!(cost(&p, &s), Some(20.0));
        let none = SessionInfo { energy_added_kwh: None, energy_used_kwh: None, ..s };
        assert_eq!(cost(&p, &none), None);
    }

    #[test]
    fn falls_back_to_station_row_and_rejects_garbage() {
        let mut d = detail("EVgo", "UTC", vec![], vec![]);
        d.pricing = None;
        let s = session("2026-11-18T20:00:00Z", "2026-11-18T20:30:00Z", 10.0, 10.0);
        assert!(resolve(&d, &s, false, None).is_none());
        d.station.price_per_kwh = Some(0.0);
        assert_eq!(cost(&resolve(&d, &s, false, None).unwrap(), &s), Some(0.0), "free station");
        d.station.price_per_kwh = Some(f64::NAN);
        assert!(resolve(&d, &s, false, None).is_none());
        d.station.price_per_kwh = Some(0.4);
        d.time_zone = Some("Not/AZone".into());
        assert_eq!(resolve(&d, &s, false, None).unwrap().rate, 0.4);
    }
}
