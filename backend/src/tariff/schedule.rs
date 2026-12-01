//! The time-of-use model: [`RateSchedule`], its [`RateRule`]s and [`Rate`]s,
//! and the time queries on it ([`RateSchedule::rate_at`],
//! [`RateSchedule::segments`], [`RateSchedule::cheapest_windows`]).
//!
//! Rules are written in **local wall-clock time** of the schedule's IANA
//! `timezone` on a weekly clock (Mon 00:00 … Sun 23:59). Every query takes UTC
//! instants and converts them with `chrono-tz`, so DST is handled for free:
//! a rule "Fri 21:00 → Sun 21:00" is 48 h in a normal week, 47 h when the
//! clocks spring forward inside it and 49 h when they fall back.

use std::str::FromStr;

use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, Offset, TimeZone, Timelike, Utc, Weekday};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

/// Minutes in a week.
pub const WEEK_MINUTES: u32 = 7 * 1440;
/// Upper bounds used by [`RateSchedule::validate`].
pub const MAX_RULES: usize = 64;
pub const MAX_PRICE: f64 = 100_000.0;
pub const MAX_SESSION_FEE: f64 = 1_000_000.0;
pub const MAX_PRIORITY: i32 = 1000;

// ------------------------------------------------------------------ Rate

/// A price. JSON: `{"type":"free"}`, `{"type":"per_kwh","price":0.31}`,
/// `{"type":"per_minute","price":0.26}` (`"price": null` is accepted for `free`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(try_from = "RateRepr", into = "RateRepr")]
pub enum Rate {
    Free,
    /// Price per kWh, in the app currency.
    PerKwh(f64),
    /// Price per minute plugged in (session time), in the app currency.
    PerMinute(f64),
}

#[derive(Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = Rate)]
struct RateRepr {
    /// `free` | `per_kwh` | `per_minute`
    #[serde(rename = "type")]
    #[schema(pattern = "^(free|per_kwh|per_minute)$")]
    kind: String,
    /// Price in the app currency (required for `per_kwh` / `per_minute`), 0..=100000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(minimum = 0.0, maximum = 100000.0)]
    price: Option<f64>,
}

impl utoipa::PartialSchema for Rate {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        <RateRepr as utoipa::PartialSchema>::schema()
    }
}
impl utoipa::ToSchema for Rate {
    fn name() -> std::borrow::Cow<'static, str> {
        <RateRepr as utoipa::ToSchema>::name()
    }
}

impl TryFrom<RateRepr> for Rate {
    type Error = String;
    fn try_from(r: RateRepr) -> Result<Self, String> {
        match (r.kind.as_str(), r.price) {
            ("free", _) => Ok(Rate::Free),
            ("per_kwh", Some(p)) => Ok(Rate::PerKwh(p)),
            ("per_minute", Some(p)) => Ok(Rate::PerMinute(p)),
            ("per_kwh" | "per_minute", None) => Err(format!("rate {} needs a price", r.kind)),
            (k, _) => Err(format!("unknown rate type {k:?} (free, per_kwh, per_minute)")),
        }
    }
}

impl From<Rate> for RateRepr {
    fn from(r: Rate) -> Self {
        match r {
            Rate::Free => RateRepr { kind: "free".into(), price: None },
            Rate::PerKwh(p) => RateRepr { kind: "per_kwh".into(), price: Some(p) },
            Rate::PerMinute(p) => RateRepr { kind: "per_minute".into(), price: Some(p) },
        }
    }
}

impl Rate {
    pub fn is_free(self) -> bool {
        matches!(self, Rate::Free)
    }

    /// Effective price per kWh when charging at `power_kw` (per-minute rates
    /// are converted: `price × 60 / power_kw`). `None` for a per-minute rate
    /// without a positive power.
    pub fn per_kwh_at(self, power_kw: f64) -> Option<f64> {
        match self {
            Rate::Free => Some(0.0),
            Rate::PerKwh(p) => Some(p),
            Rate::PerMinute(p) if power_kw > 0.0 => Some(p * 60.0 / power_kw),
            Rate::PerMinute(_) => None,
        }
    }

    fn validate(self) -> Result<(), String> {
        match self {
            Rate::Free => Ok(()),
            Rate::PerKwh(p) | Rate::PerMinute(p) if p.is_finite() && (0.0..MAX_PRICE).contains(&p) => Ok(()),
            _ => Err("price must be 0..99999.9999".into()),
        }
    }
}

// --------------------------------------------------------------- WeekTime

/// A point on the weekly clock: weekday + local time of day (minute precision).
/// JSON: `{"day":"fri","time":"21:00"}`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(try_from = "WeekTimeRepr", into = "WeekTimeRepr")]
pub struct WeekTime {
    pub day: Weekday,
    /// Minutes after local midnight, 0..1439.
    pub minutes: u16,
}

#[derive(Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = WeekTime)]
struct WeekTimeRepr {
    /// `mon` … `sun`
    #[schema(pattern = "^(?i)(mon|tue|wed|thu|fri|sat|sun)$")]
    day: String,
    /// `HH:MM`, 00:00..23:59
    #[schema(pattern = "^([01][0-9]|2[0-3]):[0-5][0-9]$")]
    time: String,
}

impl utoipa::PartialSchema for WeekTime {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        <WeekTimeRepr as utoipa::PartialSchema>::schema()
    }
}
impl utoipa::ToSchema for WeekTime {
    fn name() -> std::borrow::Cow<'static, str> {
        <WeekTimeRepr as utoipa::ToSchema>::name()
    }
}

const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// `"mon"` … `"sun"` (case-insensitive).
pub fn parse_weekday(s: &str) -> Option<Weekday> {
    const DAYS: [Weekday; 7] = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun];
    DAY_NAMES.iter().position(|d| d.eq_ignore_ascii_case(s)).map(|i| DAYS[i])
}

pub fn weekday_name(d: Weekday) -> &'static str {
    DAY_NAMES[d.num_days_from_monday() as usize]
}

/// `"HH:MM"`, 00:00..23:59 → minutes after midnight.
pub fn parse_hhmm(s: &str) -> Option<u16> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl TryFrom<WeekTimeRepr> for WeekTime {
    type Error = String;
    fn try_from(r: WeekTimeRepr) -> Result<Self, String> {
        let day = parse_weekday(&r.day).ok_or_else(|| format!("day must be mon..sun, got {:?}", r.day))?;
        let minutes = parse_hhmm(&r.time).ok_or_else(|| format!("time must be HH:MM (00:00..23:59), got {:?}", r.time))?;
        Ok(WeekTime { day, minutes })
    }
}

impl From<WeekTime> for WeekTimeRepr {
    fn from(w: WeekTime) -> Self {
        WeekTimeRepr { day: weekday_name(w.day).into(), time: format!("{:02}:{:02}", w.minutes / 60, w.minutes % 60) }
    }
}

impl WeekTime {
    /// Panics if `hour`/`minute` are out of range (use in code and tests only).
    pub fn new(day: Weekday, hour: u16, minute: u16) -> Self {
        assert!(hour < 24 && minute < 60, "invalid time {hour}:{minute}");
        WeekTime { day, minutes: hour * 60 + minute }
    }

    /// Minutes since Monday 00:00, 0..10079.
    pub fn minute_of_week(self) -> u32 {
        self.day.num_days_from_monday() * 1440 + self.minutes as u32
    }
}

/// Minute of the week (Monday 00:00 = 0) of a local wall-clock time.
pub fn minute_of_week(local: NaiveDateTime) -> u32 {
    local.weekday().num_days_from_monday() * 1440 + local.hour() * 60 + local.minute()
}

// --------------------------------------------------------------- RateRule

/// One time-of-use window with its rate.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, utoipa::ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
pub struct RateRule {
    /// Shown in breakdowns ("Free weekend"), 1..60 chars.
    #[garde(length(chars, min = 1, max = 60), custom(crate::api::rules::text))]
    #[schema(min_length = 1, max_length = 60)]
    pub name: String,
    /// Half-open `[start, end)` on the weekly clock. `end` at or before `start`
    /// wraps (Fri 21:00 → Sun 21:00 = 48 h; Sun 23:00 → Mon 07:00 crosses the
    /// week). `end == start` covers the whole week. "Every night 23:00–07:00"
    /// is seven rules (Mon 23:00 → Tue 07:00, …, Sun 23:00 → Mon 07:00).
    #[garde(skip)]
    pub start: WeekTime,
    #[garde(skip)]
    pub end: WeekTime,
    /// Local months 1..12 (of the instant being priced); `None` = all year.
    #[serde(default)]
    #[garde(length(min = 1, max = 12), inner(inner(range(min = 1, max = 12))))]
    #[schema(min_items = 1, max_items = 12)]
    pub months: Option<Vec<u8>>,
    #[garde(skip)]
    pub rate: Rate,
    /// The highest-priority matching rule wins; ties go to the earlier rule.
    #[serde(default)]
    #[garde(range(min = -1000, max = 1000))]
    #[schema(minimum = -1000, maximum = 1000)]
    pub priority: i32,
}

impl RateRule {
    /// Whether the rule covers local wall-clock time `local`.
    pub fn matches(&self, local: NaiveDateTime) -> bool {
        if let Some(months) = &self.months
            && !months.contains(&(local.month() as u8))
        {
            return false;
        }
        let m = minute_of_week(local);
        let (s, e) = (self.start.minute_of_week(), self.end.minute_of_week());
        match s.cmp(&e) {
            std::cmp::Ordering::Less => s <= m && m < e,
            std::cmp::Ordering::Greater => m >= s || m < e,
            std::cmp::Ordering::Equal => true,
        }
    }

    /// Length of the window on the weekly clock, in minutes (ignores DST and months).
    pub fn week_minutes(&self) -> u32 {
        let (s, e) = (self.start.minute_of_week(), self.end.minute_of_week());
        if e > s { e - s } else { WEEK_MINUTES - s + e }
    }
}

// ----------------------------------------------------------- RateSchedule

/// A geofence's time-of-use tariff.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, utoipa::ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
pub struct RateSchedule {
    /// IANA zone the rules are written in, e.g. `America/Los_Angeles`.
    #[garde(length(min = 1, max = 64), custom(crate::api::rules::text))]
    #[schema(min_length = 1, max_length = 64)]
    pub timezone: String,
    /// Rate when no rule matches.
    #[garde(skip)]
    pub default: Rate,
    #[serde(default)]
    #[garde(length(max = 64), dive)]
    #[schema(max_items = 64)]
    pub rules: Vec<RateRule>,
    /// Fixed fee added once per session.
    #[serde(default)]
    #[garde(range(min = 0.0, max = 999999.99), custom(crate::api::rules::finite))]
    #[schema(minimum = 0.0, maximum = 1000000.0)]
    pub session_fee: Option<f64>,
}

/// A stretch of time with one rate. `rule` indexes [`RateSchedule::rules`]
/// (`None` = the default rate).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub rate: Rate,
    pub rule: Option<usize>,
}

impl Segment {
    pub fn duration(&self) -> Duration {
        self.end - self.start
    }
    pub fn hours(&self) -> f64 {
        self.duration().num_milliseconds() as f64 / 3_600_000.0
    }
}

/// A charging window proposed by [`RateSchedule::cheapest_windows`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub rate: Rate,
    pub rule: Option<usize>,
    /// Energy charged in this window at the given power.
    pub energy_kwh: f64,
    /// `energy_kwh` × the rate's effective per-kWh price (no session fee).
    pub cost: f64,
}

impl RateSchedule {
    /// A schedule with one rate all week.
    pub fn flat(timezone: &str, rate: Rate) -> Self {
        RateSchedule { timezone: timezone.into(), default: rate, rules: vec![], session_fee: None }
    }

    /// The parsed time zone (UTC if the name is invalid; [`Self::validate`] rejects that).
    pub fn tz(&self) -> Tz {
        Tz::from_str(&self.timezone).unwrap_or(Tz::UTC)
    }

    /// Checks every field; the error names the first problem.
    pub fn validate(&self) -> Result<(), String> {
        if Tz::from_str(&self.timezone).is_err() {
            return Err(format!("unknown time zone {:?}", self.timezone));
        }
        self.default.validate().map_err(|e| format!("default rate: {e}"))?;
        if self.rules.len() > MAX_RULES {
            return Err(format!("at most {MAX_RULES} rules"));
        }
        if let Some(f) = self.session_fee
            && !(f.is_finite() && (0.0..MAX_SESSION_FEE).contains(&f))
        {
            return Err("session_fee must be ≥ 0".into());
        }
        for (i, r) in self.rules.iter().enumerate() {
            let n = r.name.trim().chars().count();
            if n == 0 || n > 60 {
                return Err(format!("rule {}: name must be 1..60 characters", i + 1));
            }
            r.rate.validate().map_err(|e| format!("rule {}: {e}", i + 1))?;
            if let Some(m) = &r.months
                && (m.is_empty() || m.iter().any(|x| !(1..=12).contains(x)))
            {
                return Err(format!("rule {}: months must be 1..12 (null = every month)", i + 1));
            }
            if r.priority.abs() > MAX_PRIORITY {
                return Err(format!("rule {}: priority must be -1000..1000", i + 1));
            }
        }
        Ok(())
    }

    /// True when every instant is free and there is no fee ("Always free").
    pub fn always_free(&self) -> bool {
        self.default.is_free() && self.rules.iter().all(|r| r.rate.is_free()) && self.session_fee.unwrap_or(0.0) == 0.0
    }

    /// Index of the rule in force at local time `local` (`None` = default).
    pub fn rule_at_local(&self, local: NaiveDateTime) -> Option<usize> {
        let mut best: Option<usize> = None;
        for (i, r) in self.rules.iter().enumerate() {
            if r.matches(local) && best.is_none_or(|b| r.priority > self.rules[b].priority) {
                best = Some(i);
            }
        }
        best
    }

    /// Index of the rule in force at `ts` (`None` = default).
    pub fn rule_at(&self, ts: DateTime<Utc>) -> Option<usize> {
        self.rule_at_local(ts.with_timezone(&self.tz()).naive_local())
    }

    fn rate_of(&self, rule: Option<usize>) -> Rate {
        rule.map(|i| self.rules[i].rate).unwrap_or(self.default)
    }

    /// The rate in force at `ts`.
    pub fn rate_at(&self, ts: DateTime<Utc>) -> Rate {
        self.rate_of(self.rule_at(ts))
    }

    /// The name of a segment's rule (`None` = default rate).
    pub fn rule_name(&self, rule: Option<usize>) -> Option<&str> {
        rule.and_then(|i| self.rules.get(i)).map(|r| r.name.as_str())
    }

    /// Splits `[from, to)` into maximal pieces with one rule each, in order.
    /// Adjacent pieces always differ in rule. Empty when `from >= to`.
    pub fn segments(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Segment> {
        if from >= to {
            return vec![];
        }
        let mut cuts = self.cut_points(from, to);
        cuts.push(from);
        cuts.push(to);
        cuts.retain(|t| *t >= from && *t <= to);
        cuts.sort();
        cuts.dedup();
        let mut out: Vec<Segment> = Vec::new();
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            let rule = self.rule_at(a);
            match out.last_mut() {
                Some(last) if last.rule == rule => last.end = b,
                _ => out.push(Segment { start: a, end: b, rate: self.rate_of(rule), rule }),
            }
        }
        out
    }

    /// Every instant in (about) `[from, to]` where the rule in force may
    /// change: each rule start/end, local midnights (month changes) and DST
    /// transitions. Extra points are harmless; [`Self::segments`] merges.
    fn cut_points(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<DateTime<Utc>> {
        let tz = self.tz();
        let mut per_day: [Vec<u16>; 7] = Default::default();
        for r in &self.rules {
            for p in [r.start, r.end] {
                per_day[p.day.num_days_from_monday() as usize].push(p.minutes);
            }
        }
        for d in per_day.iter_mut() {
            d.push(0);
            d.sort_unstable();
            d.dedup();
        }
        let first = from.with_timezone(&tz).date_naive() - Duration::days(1);
        let last = to.with_timezone(&tz).date_naive() + Duration::days(1);
        let mut out = Vec::new();
        let mut day = first;
        while day <= last {
            for &m in &per_day[day.weekday().num_days_from_monday() as usize] {
                let local = day.and_hms_opt(0, 0, 0).unwrap_or_default() + Duration::minutes(m as i64);
                match tz.from_local_datetime(&local) {
                    LocalResult::Single(t) => out.push(t.with_timezone(&Utc)),
                    LocalResult::Ambiguous(a, b) => {
                        out.push(a.with_timezone(&Utc));
                        out.push(b.with_timezone(&Utc));
                    }
                    // Inside a spring-forward gap: the change happens at the transition, added below.
                    LocalResult::None => {}
                }
            }
            day += Duration::days(1);
        }
        out.extend(dst_transitions(tz, first, last));
        out
    }

    /// Hours per distinct rate in `[from, to)`, most hours first.
    pub fn hours_by_rate(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<(Rate, f64)> {
        let mut out: Vec<(Rate, f64)> = Vec::new();
        for g in self.segments(from, to) {
            match out.iter_mut().find(|h| h.0 == g.rate) {
                Some(h) => h.1 += g.hours(),
                None => out.push((g.rate, g.hours())),
            }
        }
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out
    }

    /// The local week (Monday 00:00 → next Monday 00:00) containing `now`.
    pub fn week_of(&self, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
        let tz = self.tz();
        let today = now.with_timezone(&tz).date_naive();
        let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
        let at = |d: NaiveDate| match tz.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap_or_default()) {
            LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.with_timezone(&Utc),
            LocalResult::None => d.and_hms_opt(1, 0, 0).unwrap_or_default().and_utc(),
        };
        (at(monday), at(monday + Duration::days(7)))
    }

    /// The cheapest time to charge `needed_kwh` at `power_kw` inside
    /// `[from, to)`: whole segments in ascending effective price per kWh
    /// (per-minute rates converted at `power_kw`; ties → earlier), the last
    /// one trimmed to its first minutes. Returned in chronological order;
    /// touching windows with the same rule are merged. If `[from, to)` is too
    /// short, every segment is returned (sum `energy_kwh` to see the shortfall).
    /// Session fees are not included.
    pub fn cheapest_windows(&self, from: DateTime<Utc>, to: DateTime<Utc>, needed_kwh: f64, power_kw: f64) -> Vec<Window> {
        if !(needed_kwh > 0.0 && power_kw > 0.0 && needed_kwh.is_finite() && power_kw.is_finite()) {
            return vec![];
        }
        let segs = self.segments(from, to);
        let mut order: Vec<usize> = (0..segs.len()).collect();
        let price = |s: &Segment| s.rate.per_kwh_at(power_kw).unwrap_or(f64::INFINITY);
        order.sort_by(|&a, &b| price(&segs[a]).total_cmp(&price(&segs[b])).then(segs[a].start.cmp(&segs[b].start)));
        let mut left_ms = (needed_kwh / power_kw * 3_600_000.0).ceil() as i64;
        let mut picked: Vec<Window> = Vec::new();
        for i in order {
            if left_ms <= 0 {
                break;
            }
            let s = segs[i];
            let take = s.duration().num_milliseconds().min(left_ms);
            left_ms -= take;
            let end = s.start + Duration::milliseconds(take);
            let energy = (power_kw * take as f64 / 3_600_000.0).min(needed_kwh);
            picked.push(Window { start: s.start, end, rate: s.rate, rule: s.rule, energy_kwh: energy, cost: energy * price(&s) });
        }
        picked.sort_by_key(|w| w.start);
        let mut out: Vec<Window> = Vec::new();
        for w in picked {
            match out.last_mut() {
                Some(l) if l.end == w.start && l.rule == w.rule => {
                    l.end = w.end;
                    l.energy_kwh += w.energy_kwh;
                    l.cost += w.cost;
                }
                _ => out.push(w),
            }
        }
        out
    }
}

/// UTC instants in `[first, last + 1 day]` (local dates, padded) where the
/// zone's UTC offset changes (at most one per UTC day), to the second.
fn dst_transitions(tz: Tz, first: NaiveDate, last: NaiveDate) -> Vec<DateTime<Utc>> {
    let off = |t: DateTime<Utc>| tz.offset_from_utc_datetime(&t.naive_utc()).fix().local_minus_utc();
    let mut out = Vec::new();
    let mut u = first.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc() - Duration::days(1);
    let stop = last.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc() + Duration::days(2);
    while u < stop {
        let next = u + Duration::days(1);
        if off(u) != off(next) {
            let (mut lo, mut hi) = (u.timestamp(), next.timestamp());
            let at = |s: i64| DateTime::from_timestamp(s, 0).unwrap_or(u);
            let base = off(u);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if off(at(mid)) == base { lo = mid } else { hi = mid }
            }
            out.push(at(hi));
        }
        u = next;
    }
    out
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Weekday::*;

    fn rule(name: &str, s: (Weekday, u16, u16), e: (Weekday, u16, u16), rate: Rate) -> RateRule {
        RateRule {
            name: name.into(),
            start: WeekTime::new(s.0, s.1, s.2),
            end: WeekTime::new(e.0, e.1, e.2),
            months: None,
            rate,
            priority: 0,
        }
    }

    fn free_weekends(tz: &str) -> RateSchedule {
        RateSchedule {
            timezone: tz.into(),
            default: Rate::PerKwh(0.31),
            rules: vec![rule("Free weekend", (Fri, 21, 0), (Sun, 21, 0), Rate::Free)],
            session_fee: None,
        }
    }

    fn nightly(tz: &str, start_h: u16, end_h: u16, rate: Rate) -> RateSchedule {
        let days = [Mon, Tue, Wed, Thu, Fri, Sat, Sun];
        RateSchedule {
            timezone: tz.into(),
            default: Rate::PerKwh(0.40),
            rules: days.iter().map(|d| rule("Night", (*d, start_h, 0), (d.succ(), end_h, 0), rate)).collect(),
            session_fee: None,
        }
    }

    /// Local wall-clock time in `tz` → UTC (must be unambiguous).
    fn at(tz: &str, s: &str) -> DateTime<Utc> {
        let tz = Tz::from_str(tz).unwrap();
        let n = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        tz.from_local_datetime(&n).single().expect("unambiguous").with_timezone(&Utc)
    }

    fn utc(s: &str) -> DateTime<Utc> {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap().and_utc()
    }

    const LA: &str = "America/Los_Angeles";
    const BERLIN: &str = "Europe/Berlin";

    #[test]
    fn json_shape() {
        let s = free_weekends(LA);
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["rules"][0]["start"], serde_json::json!({"day": "fri", "time": "21:00"}));
        assert_eq!(v["rules"][0]["rate"], serde_json::json!({"type": "free"}));
        assert_eq!(v["default"], serde_json::json!({"type": "per_kwh", "price": 0.31}));
        let back: RateSchedule = serde_json::from_value(v).unwrap();
        assert_eq!(back, s);
        // lenient free with null price; strict otherwise
        let r: Rate = serde_json::from_str(r#"{"type":"free","price":null}"#).unwrap();
        assert_eq!(r, Rate::Free);
        assert!(serde_json::from_str::<Rate>(r#"{"type":"per_kwh"}"#).is_err());
        assert!(serde_json::from_str::<Rate>(r#"{"type":"flat","price":1}"#).is_err());
        assert!(serde_json::from_str::<WeekTime>(r#"{"day":"fri","time":"24:00"}"#).is_err());
        assert!(serde_json::from_str::<WeekTime>(r#"{"day":"fry","time":"21:00"}"#).is_err());
        assert!(serde_json::from_str::<WeekTime>(r#"{"day":"Fri","time":"7:00"}"#).is_err());
    }

    #[test]
    fn validation() {
        assert!(free_weekends(LA).validate().is_ok());
        assert!(free_weekends("Mars/Olympus").validate().is_err());
        let mut s = free_weekends(LA);
        s.rules[0].months = Some(vec![]);
        assert!(s.validate().is_err());
        s.rules[0].months = Some(vec![13]);
        assert!(s.validate().is_err());
        let mut s = free_weekends(LA);
        s.rules[0].name = "  ".into();
        assert!(s.validate().is_err());
        let mut s = free_weekends(LA);
        s.default = Rate::PerKwh(-0.1);
        assert!(s.validate().is_err());
        let mut s = free_weekends(LA);
        s.session_fee = Some(f64::NAN);
        assert!(s.validate().is_err());
        let mut s = free_weekends(LA);
        s.rules = vec![s.rules[0].clone(); MAX_RULES + 1];
        assert!(s.validate().is_err());
    }

    #[test]
    fn week_wrap_fri_to_sun() {
        let s = free_weekends(LA);
        // 2026-11-27 is a Friday.
        assert_eq!(s.rate_at(at(LA, "2026-11-27 20:59")), Rate::PerKwh(0.31));
        assert_eq!(s.rate_at(at(LA, "2026-11-27 21:00")), Rate::Free);
        assert_eq!(s.rate_at(at(LA, "2026-11-28 12:00")), Rate::Free);
        assert_eq!(s.rate_at(at(LA, "2026-11-29 20:59")), Rate::Free);
        assert_eq!(s.rate_at(at(LA, "2026-11-29 21:00")), Rate::PerKwh(0.31));
        assert_eq!(s.rate_at(at(LA, "2026-11-30 10:00")), Rate::PerKwh(0.31));
        assert_eq!(s.rules[0].week_minutes(), 48 * 60);
        // A week of segments: exactly 48 h free.
        let segs = s.segments(at(LA, "2026-11-23 00:00"), at(LA, "2026-11-30 00:00"));
        assert_eq!(segs.len(), 3);
        let free: f64 = segs.iter().filter(|x| x.rate.is_free()).map(|x| x.hours()).sum();
        assert_eq!(free, 48.0);
        assert_eq!(segs[1].rule, Some(0));
        assert_eq!(s.rule_name(segs[1].rule), Some("Free weekend"));
    }

    #[test]
    fn wrap_across_the_week_boundary() {
        let s = RateSchedule {
            timezone: "UTC".into(),
            default: Rate::PerKwh(0.5),
            rules: vec![rule("Sun night", (Sun, 23, 0), (Mon, 7, 0), Rate::PerKwh(0.1))],
            session_fee: None,
        };
        assert_eq!(s.rate_at(utc("2026-11-29 22:59")), Rate::PerKwh(0.5));
        assert_eq!(s.rate_at(utc("2026-11-29 23:30")), Rate::PerKwh(0.1));
        assert_eq!(s.rate_at(utc("2026-11-30 06:59")), Rate::PerKwh(0.1));
        assert_eq!(s.rate_at(utc("2026-11-30 07:00")), Rate::PerKwh(0.5));
        assert_eq!(s.rules[0].week_minutes(), 8 * 60);
        // start == end → all week
        let all = RateSchedule { rules: vec![rule("All", (Wed, 9, 0), (Wed, 9, 0), Rate::Free)], ..s.clone() };
        assert!(all.rate_at(utc("2026-11-29 03:00")).is_free());
        assert_eq!(all.rules[0].week_minutes(), WEEK_MINUTES);
    }

    #[test]
    fn midnight_wrap_daily_rules() {
        let s = nightly(LA, 21, 7, Rate::Free);
        for d in 23..=29 {
            assert!(s.rate_at(at(LA, &format!("2026-11-{d} 23:30"))).is_free(), "day {d}");
            assert!(s.rate_at(at(LA, &format!("2026-11-{d} 06:59"))).is_free(), "day {d}");
            assert_eq!(s.rate_at(at(LA, &format!("2026-11-{d} 07:00"))), Rate::PerKwh(0.40));
            assert_eq!(s.rate_at(at(LA, &format!("2026-11-{d} 20:59"))), Rate::PerKwh(0.40));
        }
        // Adjacent nights merge only within the same rule; a day has 10 h free, 14 h paid.
        let segs = s.segments(at(LA, "2026-11-24 00:00"), at(LA, "2026-11-25 00:00"));
        let free: f64 = segs.iter().filter(|x| x.rate.is_free()).map(|x| x.hours()).sum();
        assert_eq!(free, 10.0);
        assert_eq!(segs.len(), 3);
    }

    #[test]
    fn segments_cover_the_range_without_gaps() {
        let s = nightly(BERLIN, 23, 7, Rate::PerKwh(0.2));
        let (from, to) = (utc("2026-03-01 05:17"), utc("2026-04-03 11:41"));
        let segs = s.segments(from, to);
        assert_eq!(segs.first().unwrap().start, from);
        assert_eq!(segs.last().unwrap().end, to);
        for w in segs.windows(2) {
            assert_eq!(w[0].end, w[1].start);
            assert_ne!(w[0].rule, w[1].rule);
        }
        // every segment's rate holds at its start, its middle and just before its end
        for g in &segs {
            for t in [g.start, g.start + (g.end - g.start) / 2, g.end - Duration::seconds(1)] {
                assert_eq!(s.rule_at(t), g.rule, "{t}");
            }
        }
        assert!(s.segments(to, from).is_empty());
    }

    #[test]
    fn dst_spring_forward_los_angeles() {
        // 2026-03-08 02:00 PST → 03:00 PDT. Saturday 21:00 → Sunday 21:00 free contains the gap.
        let s = RateSchedule {
            timezone: LA.into(),
            default: Rate::PerKwh(0.31),
            rules: vec![rule("Free", (Sat, 21, 0), (Sun, 21, 0), Rate::Free)],
            session_fee: None,
        };
        let segs = s.segments(at(LA, "2026-03-07 12:00"), at(LA, "2026-03-08 23:00"));
        let free: Vec<_> = segs.iter().filter(|g| g.rate.is_free()).collect();
        assert_eq!(free.len(), 1);
        assert_eq!(free[0].hours(), 23.0, "a 24 h wall-clock window loses an hour");
        assert_eq!(free[0].start, utc("2026-03-08 05:00"));
        assert_eq!(free[0].end, utc("2026-03-09 04:00"));

        // A boundary inside the gap (02:30) takes effect at the transition (03:00 PDT = 10:00 UTC).
        let g = RateSchedule {
            timezone: LA.into(),
            default: Rate::PerKwh(0.31),
            rules: vec![rule("Gap", (Sun, 2, 30), (Sun, 5, 0), Rate::PerKwh(0.1))],
            session_fee: None,
        };
        let segs = g.segments(utc("2026-03-08 08:00"), utc("2026-03-08 14:00"));
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[1].start, utc("2026-03-08 10:00"));
        assert_eq!(segs[1].end, utc("2026-03-08 12:00"));
        assert_eq!(segs[1].rate, Rate::PerKwh(0.1));
    }

    #[test]
    fn dst_fall_back_los_angeles() {
        // 2026-11-01 02:00 PDT → 01:00 PST: Sunday has 25 h.
        let s = RateSchedule {
            timezone: LA.into(),
            default: Rate::PerKwh(0.31),
            rules: vec![rule("Free", (Sat, 21, 0), (Sun, 21, 0), Rate::Free)],
            session_fee: None,
        };
        let segs = s.segments(utc("2026-10-31 12:00"), utc("2026-11-02 12:00"));
        let free: Vec<_> = segs.iter().filter(|g| g.rate.is_free()).collect();
        assert_eq!(free.len(), 1);
        assert_eq!(free[0].hours(), 25.0);
        assert_eq!(free[0].start, utc("2026-11-01 04:00"));
        assert_eq!(free[0].end, utc("2026-11-02 05:00"));
        // A rule boundary at 01:30 happens twice; the rule is in force for both 01:30–02:00 stretches.
        let g = RateSchedule {
            timezone: LA.into(),
            default: Rate::PerKwh(0.31),
            rules: vec![rule("Late", (Sun, 1, 30), (Sun, 2, 0), Rate::Free)],
            session_fee: None,
        };
        let segs = g.segments(utc("2026-11-01 07:00"), utc("2026-11-01 11:00"));
        let free: Vec<_> = segs.iter().filter(|x| x.rate.is_free()).collect();
        assert_eq!(free.len(), 2);
        assert_eq!((free[0].start, free[0].end), (utc("2026-11-01 08:30"), utc("2026-11-01 09:00")));
        assert_eq!((free[1].start, free[1].end), (utc("2026-11-01 09:30"), utc("2026-11-01 10:00")));
    }

    #[test]
    fn dst_berlin_both_ways() {
        // Spring: 2026-03-29 02:00 CET → 03:00 CEST. Fall: 2026-10-25 03:00 CEST → 02:00 CET.
        let s = nightly(BERLIN, 23, 7, Rate::Free);
        let spring = s.segments(at(BERLIN, "2026-03-28 22:00"), at(BERLIN, "2026-03-29 08:00"));
        let free: f64 = spring.iter().filter(|g| g.rate.is_free()).map(|g| g.hours()).sum();
        assert_eq!(free, 7.0, "23:00 → 07:00 is 7 h on the spring-forward night");
        let fall = s.segments(at(BERLIN, "2026-10-24 22:00"), at(BERLIN, "2026-10-25 08:00"));
        let free: f64 = fall.iter().filter(|g| g.rate.is_free()).map(|g| g.hours()).sum();
        assert_eq!(free, 9.0, "and 9 h on the fall-back night");
        // Instants inside the repeated hour are both free.
        assert!(s.rate_at(utc("2026-10-25 00:30")).is_free()); // 02:30 CEST
        assert!(s.rate_at(utc("2026-10-25 01:30")).is_free()); // 02:30 CET
        assert_eq!(s.rate_at(utc("2026-03-29 06:00")), Rate::PerKwh(0.40)); // 08:00 CEST
    }

    #[test]
    fn months_filter() {
        let mut summer = rule("Summer peak", (Mon, 16, 0), (Mon, 21, 0), Rate::PerKwh(0.6));
        summer.months = Some(vec![6, 7, 8, 9]);
        let s = RateSchedule { timezone: LA.into(), default: Rate::PerKwh(0.3), rules: vec![summer], session_fee: None };
        assert_eq!(s.rate_at(at(LA, "2026-07-13 17:00")), Rate::PerKwh(0.6));
        assert_eq!(s.rate_at(at(LA, "2026-11-23 17:00")), Rate::PerKwh(0.3));
        // The month is evaluated per instant (local): Sep 30 → Oct 1 at local midnight.
        let mut late = rule("Sep nights", (Wed, 22, 0), (Thu, 2, 0), Rate::Free);
        late.months = Some(vec![9]);
        let s = RateSchedule { rules: vec![late], ..s };
        let segs = s.segments(at(LA, "2026-09-30 21:00"), at(LA, "2026-10-01 03:00"));
        let free: f64 = segs.iter().filter(|g| g.rate.is_free()).map(|g| g.hours()).sum();
        assert_eq!(free, 2.0);
    }

    #[test]
    fn priority_and_ties() {
        let mut holiday = rule("Peak", (Mon, 0, 0), (Mon, 0, 0), Rate::PerKwh(0.9));
        holiday.priority = -1;
        let night = rule("Night", (Mon, 0, 0), (Mon, 6, 0), Rate::PerKwh(0.1));
        let mut boost = rule("Boost", (Mon, 2, 0), (Mon, 3, 0), Rate::Free);
        boost.priority = 5;
        let s = RateSchedule { timezone: "UTC".into(), default: Rate::PerKwh(0.3), rules: vec![holiday, night, boost], session_fee: None };
        assert_eq!(s.rate_at(utc("2026-11-30 01:00")), Rate::PerKwh(0.1), "0 beats -1");
        assert_eq!(s.rate_at(utc("2026-11-30 02:30")), Rate::Free, "5 beats 0");
        assert_eq!(s.rate_at(utc("2026-11-30 12:00")), Rate::PerKwh(0.9), "all-week rule beats the default");
        // ties go to the earlier rule
        let a = rule("A", (Tue, 0, 0), (Tue, 6, 0), Rate::PerKwh(0.11));
        let b = rule("B", (Tue, 0, 0), (Tue, 6, 0), Rate::PerKwh(0.22));
        let s = RateSchedule { rules: vec![a, b], ..s };
        assert_eq!(s.rate_at(utc("2026-12-01 01:00")), Rate::PerKwh(0.11));
    }

    #[test]
    fn cheapest_windows_picks_free_first() {
        let s = free_weekends(LA);
        // From Friday 18:00 to Monday 08:00, need 33 kWh at 11 kW = 3 h → first 3 free hours.
        let w = s.cheapest_windows(at(LA, "2026-11-27 18:00"), at(LA, "2026-11-30 08:00"), 33.0, 11.0);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].start, at(LA, "2026-11-27 21:00"));
        assert_eq!(w[0].end, at(LA, "2026-11-28 00:00"));
        assert!(w[0].rate.is_free());
        assert!((w[0].energy_kwh - 33.0).abs() < 1e-9);
        assert_eq!(w[0].cost, 0.0);
        // Not enough free time: free + cheapest paid, chronological.
        let w = s.cheapest_windows(at(LA, "2026-11-29 20:00"), at(LA, "2026-11-29 23:00"), 22.0, 11.0);
        assert_eq!(w.len(), 2);
        assert!(w[0].rate.is_free());
        assert_eq!(w[0].end, at(LA, "2026-11-29 21:00"));
        assert_eq!(w[1].end, at(LA, "2026-11-29 22:00"));
        assert!((w[1].cost - 11.0 * 0.31).abs() < 1e-9);
        // Too short: all of it.
        let w = s.cheapest_windows(at(LA, "2026-11-29 20:00"), at(LA, "2026-11-29 21:30"), 100.0, 11.0);
        let e: f64 = w.iter().map(|x| x.energy_kwh).sum();
        assert!((e - 16.5).abs() < 1e-9);
        assert!(s.cheapest_windows(at(LA, "2026-11-29 20:00"), at(LA, "2026-11-29 21:30"), 0.0, 11.0).is_empty());
    }

    #[test]
    fn cheapest_windows_per_minute_converted() {
        // 0.20/min at 12 kW = 1.00/kWh: worse than 0.5/kWh.
        let s = RateSchedule {
            timezone: "UTC".into(),
            default: Rate::PerKwh(0.5),
            rules: vec![rule("Per minute", (Mon, 0, 0), (Mon, 12, 0), Rate::PerMinute(0.2))],
            session_fee: None,
        };
        let w = s.cheapest_windows(utc("2026-11-30 00:00"), utc("2026-11-30 18:00"), 12.0, 12.0);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].start, utc("2026-11-30 12:00"));
        assert_eq!(Rate::PerMinute(0.2).per_kwh_at(12.0), Some(1.0));
        assert_eq!(Rate::PerMinute(0.2).per_kwh_at(0.0), None);
    }

    #[test]
    fn always_free() {
        assert!(RateSchedule::flat(LA, Rate::Free).always_free());
        assert!(!free_weekends(LA).always_free());
        let mut s = RateSchedule::flat(LA, Rate::Free);
        s.session_fee = Some(1.0);
        assert!(!s.always_free());
    }
}
