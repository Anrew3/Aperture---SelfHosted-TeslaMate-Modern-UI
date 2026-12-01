//! The persona's year: a UT student (18–23) with part-time Starbucks shifts.
//!
//! Planning happens in local time (America/Chicago). Each day gets fixed blocks
//! (classes, finals, shifts, trips) and then flexible ones (gym, meals, Target,
//! Costco, movies, friends, errands, Lake Travis) that are inserted only when
//! they fit between their neighbours including travel time. The blocks are then
//! turned into a continuous list of visits (home in between when there is time,
//! or when no direct route exists).

use std::collections::{BTreeSet, HashMap};

use chrono::{Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Weekday};
use chrono_tz::Tz;
use serde::Serialize;

use crate::rng::Rng;
use crate::sources::Sources;

pub const TZ: Tz = chrono_tz::America::Chicago;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Home,
    Class,
    Finals,
    Work,
    Gym,
    Meal,
    Target,
    Costco,
    Movie,
    Friends,
    Errand,
    Lake,
    Trip,
    Supercharge,
}

impl Purpose {
    pub fn fixed(self) -> bool {
        matches!(self, Purpose::Class | Purpose::Finals | Purpose::Work | Purpose::Trip | Purpose::Supercharge)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Block {
    pub place: String,
    pub start: i64,
    /// None: leave as soon as charged (Supercharger stops).
    pub end: Option<i64>,
    pub purpose: Purpose,
    pub label: String,
    /// Leave this long after arriving (stops on a road trip), seconds.
    pub stay: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct Visit {
    pub place: String,
    pub start: i64,
    /// Planned departure; None with `stay` None = leave once charged (Supercharger).
    pub end: Option<i64>,
    pub purpose: Purpose,
    pub label: String,
    pub stay: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Trip {
    pub dest: String,
    /// Stops between home and the destination (Superchargers, food), in driving order.
    pub out: Vec<String>,
    /// Stops on the way back (the outbound chain reversed).
    pub back: Vec<String>,
    /// Side trips from the destination: (place, purpose).
    pub locals: Vec<(String, Purpose)>,
    pub depart: i64,
    pub ret: i64,
    pub label: String,
}

pub struct Plan {
    pub blocks: Vec<Block>,
    pub visits: Vec<Visit>,
    pub trips: Vec<Trip>,
    pub home: String,
}

pub fn local(d: NaiveDate, h: u32, m: u32) -> i64 {
    let t = NaiveTime::from_hms_opt(h % 24, m, 0).unwrap();
    let d = if h >= 24 { d + Duration::days(1) } else { d };
    let base = TZ.from_local_datetime(&d.and_time(t)).earliest().unwrap_or_else(|| TZ.from_local_datetime(&(d.and_time(t) + Duration::hours(1))).earliest().unwrap());
    base.timestamp()
}
/// Local wall-clock time `minutes` after midnight (DST-safe; ≥ 24 h rolls into the next day).
pub fn local_minutes(d: NaiveDate, minutes: i64) -> i64 {
    let day = d + Duration::days(minutes.div_euclid(1440));
    let m = minutes.rem_euclid(1440);
    local(day, (m / 60) as u32, (m % 60) as u32)
}

pub struct Places {
    pub home: String,
    pub ut: String,
    pub work: String,
    pub gym: String,
    pub meals: Vec<String>,
    pub targets: Vec<String>,
    pub costco: Option<String>,
    pub cinema: Option<String>,
    pub lake: Option<String>,
    pub friends: Vec<String>,
    /// Out-of-town food places reachable from home for an evening (Qdoba at Texas State).
    pub far_friends: Vec<String>,
    pub errands: Vec<String>,
    pub destinations: Vec<String>,
}

fn find(src: &Sources, kinds: &[&str], name_hint: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = src.places_of(kinds).iter().map(|p| p.id.clone()).collect();
    if v.is_empty() {
        v = src
            .places
            .iter()
            .filter(|p| {
                let n = format!("{} {}", p.id, p.name).to_lowercase();
                name_hint.iter().any(|h| n.contains(h))
            })
            .map(|p| p.id.clone())
            .collect();
    }
    v
}

impl Places {
    pub fn resolve(src: &Sources) -> anyhow::Result<Self> {
        let home_id = find(src, &["home"], &["home"]).into_iter().next().ok_or_else(|| anyhow::anyhow!("places.json: no home place"))?;
        let hp = src.place(&home_id).clone();
        let dist = |id: &String| {
            let p = src.place(id);
            crate::geo::haversine_km(hp.lat, hp.lon, p.lat, p.lon)
        };
        let reach = |id: &String| src.route(&home_id, id).is_some() && src.route(id, &home_id).is_some();
        // everyday places: within 40 km of home and routable both ways
        let local = |v: Vec<String>| -> Vec<String> { v.into_iter().filter(|id| dist(id) <= 40.0 && reach(id)).collect() };
        let one = |kinds: &[&str], hint: &[&str]| local(find(src, kinds, hint)).into_iter().next();
        let req = |kinds: &[&str], hint: &[&str], what: &str| one(kinds, hint).ok_or_else(|| anyhow::anyhow!("places.json/routes.json: no reachable {what} place"));
        let ut = src
            .places
            .iter()
            .find(|p| ["campus", "school", "university", "campus_charger"].contains(&p.kind.as_str()) && reach(&p.id))
            .map(|p| p.id.clone())
            .ok_or_else(|| anyhow::anyhow!("places.json: no campus place"))?;
        let meals = {
            let mut m = local(find(src, &[], &["chipotle"]));
            m.extend(local(find(src, &[], &["qdoba"])));
            if m.is_empty() {
                m = local(find(src, &["restaurant", "food"], &[]));
            }
            m
        };
        let targets = local(find(src, &[], &["target"]));
        let mut friends = local(find(src, &["friend", "friends", "social"], &["friend"]));
        if friends.is_empty() {
            // West Campus: park at the campus garage and walk over
            friends.push(ut.clone());
        }
        let mut errands = local(find(src, &["errand", "errands"], &["h-e-b", "heb", "errand"]));
        if errands.is_empty() {
            errands = local(find(src, &["grocery"], &[]));
        }
        let far_friends = find(src, &["food", "restaurant"], &[])
            .into_iter()
            .filter(|id| (30.0..=80.0).contains(&dist(id)) && reach(id))
            .collect();
        let destinations = find(src, &["destination", "trip", "city", "hotel"], &[]).into_iter().filter(|id| dist(id) > 60.0).collect();
        Ok(Self {
            ut,
            work: req(&["work", "job"], &["starbucks"], "work")?,
            gym: req(&["gym", "fitness"], &["gym", "fitness"], "gym")?,
            meals,
            targets,
            costco: one(&["wholesale"], &["costco"]),
            cinema: one(&["entertainment", "cinema", "movie", "movies", "theater"], &["cinema", "alamo", "movie", "theater", "theatre"]),
            lake: local(find(src, &[], &["lake"])).into_iter().next(),
            friends,
            far_friends,
            errands,
            destinations,
            home: home_id,
        })
    }
}

pub struct Planner<'a> {
    pub src: &'a Sources,
    pub p: Places,
    rng: Rng,
    travel_cache: HashMap<(String, String), i64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shift {
    Open,
    Open2,
    Mid,
    Close,
}
impl Shift {
    fn span(self) -> (i64, i64) {
        // minutes from midnight, shift start/end (arrive 10 min before)
        match self {
            Shift::Open => (5 * 60 + 30, 11 * 60 + 30),
            Shift::Open2 => (6 * 60, 12 * 60 + 30),
            Shift::Mid => (10 * 60 + 30, 16 * 60 + 30),
            Shift::Close => (15 * 60 + 30, 21 * 60 + 30),
        }
    }
}

impl<'a> Planner<'a> {
    pub fn new(src: &'a Sources, seed: u64) -> anyhow::Result<Self> {
        Ok(Self { src, p: Places::resolve(src)?, rng: Rng::fork(seed, "schedule"), travel_cache: HashMap::new() })
    }

    /// Estimated door-to-door travel time in seconds (direct, or via home).
    pub fn travel(&mut self, a: &str, b: &str) -> i64 {
        if a == b {
            return 0;
        }
        let k = (a.to_string(), b.to_string());
        if let Some(v) = self.travel_cache.get(&k) {
            return *v;
        }
        let v = match self.src.route(a, b) {
            Some(r) => (r.duration_s / 1.08) as i64 + 180,
            None => {
                let h = self.p.home.clone();
                let x = self.src.route(a, &h).map(|r| r.duration_s);
                let y = self.src.route(&h, b).map(|r| r.duration_s);
                match (x, y) {
                    (Some(x), Some(y)) => ((x + y) / 1.08) as i64 + 900,
                    _ => i64::MAX / 4,
                }
            }
        };
        self.travel_cache.insert(k, v);
        v
    }

    fn reachable(&self, place: &str) -> bool {
        self.src.route(&self.p.home, place).is_some() && self.src.route(place, &self.p.home).is_some()
    }

    pub fn plan(mut self, start: NaiveDate, end: NaiveDate) -> Plan {
        let trips = self.pick_trips(start, end);
        let mut blocks: Vec<Block> = vec![];
        let mut trip_days: BTreeSet<NaiveDate> = BTreeSet::new();
        for t in &trips {
            let a = TZ.timestamp_opt(t.depart, 0).unwrap().date_naive();
            let b = TZ.timestamp_opt(t.ret, 0).unwrap().date_naive();
            let mut d = a;
            while d <= b {
                trip_days.insert(d);
                d += Duration::days(1);
            }
        }
        // weekly shift plans
        let mut shifts: HashMap<NaiveDate, Shift> = HashMap::new();
        let mut d = start - Duration::days(start.weekday().num_days_from_monday() as i64);
        while d < end {
            for (day, s) in self.week_shifts(d, &trip_days) {
                shifts.insert(day, s);
            }
            d += Duration::days(7);
        }
        // class patterns per semester
        let mut patterns: HashMap<String, ((i64, i64), (i64, i64))> = HashMap::new();
        for s in &self.src.calendar.semesters {
            let mwf_start = *self.rng.pick(&[8 * 60, 9 * 60, 10 * 60]);
            let mwf_len = self.rng.int(170, 290);
            let tth_start = *self.rng.pick(&[9 * 60 + 30, 11 * 60, 12 * 60 + 30]);
            let tth_len = self.rng.int(165, 270);
            patterns.insert(s.name.clone(), ((mwf_start, mwf_start + mwf_len), (tth_start, tth_start + tth_len)));
        }

        let mut late_prev = false;
        let mut next_movie = start + Duration::days(self.rng.int(20, 70));
        let mut costco_dates: BTreeSet<NaiveDate> = BTreeSet::new();
        let mut target_week: HashMap<NaiveDate, NaiveDate> = HashMap::new();
        let mut day = start;
        while day < end {
            if day.day() == 1 || day == start {
                // 1–2 Costco runs this month, on weekends
                let n = if self.rng.chance(0.55) { 1 } else { 2 };
                let weekends: Vec<NaiveDate> = (0..31)
                    .map(|i| day + Duration::days(i))
                    .filter(|x| x.month() == day.month() && x.weekday().num_days_from_monday() >= 5)
                    .collect();
                for _ in 0..n {
                    if !weekends.is_empty() {
                        costco_dates.insert(*self.rng.pick(&weekends));
                    }
                }
            }
            let monday = day - Duration::days(day.weekday().num_days_from_monday() as i64);
            if let std::collections::hash_map::Entry::Vacant(e) = target_week.entry(monday) {
                e.insert(monday + Duration::days(self.rng.int(0, 5)));
            }
            if trip_days.contains(&day) {
                late_prev = false;
                day += Duration::days(1);
                continue;
            }
            let mut today: Vec<Block> = vec![];
            let wd = day.weekday();
            let weekend = wd.num_days_from_monday() >= 5;
            let cal = &self.src.calendar;
            // --- classes
            if cal.is_class_day(day) && !self.rng.chance(0.03) {
                let sem = cal.semester_on(day).unwrap().name.clone();
                let ((a, b), (c, e)) = patterns[&sem];
                let (s0, s1) = if matches!(wd, Weekday::Tue | Weekday::Thu) { (c, e) } else { (a, b) };
                today.push(Block {
                    place: self.p.ut.clone(),
                    start: local_minutes(day, s0 - 20),
                    end: Some(local_minutes(day, s1 + 15)),
                    purpose: Purpose::Class,
                    label: format!("Classes ({sem})"),
                    stay: None,
                });
            } else if cal.is_finals(day) && !weekend && self.rng.chance(0.55) {
                let s0 = *self.rng.pick(&[9 * 60, 14 * 60, 19 * 60]);
                today.push(Block {
                    place: self.p.ut.clone(),
                    start: local_minutes(day, s0 - 30),
                    end: Some(local_minutes(day, s0 + 180 + 10)),
                    purpose: Purpose::Finals,
                    label: "Final exam".into(),
                    stay: None,
                });
            }
            // --- work shift
            let shift = shifts.get(&day).copied();
            if let Some(s) = shift {
                let (a, b) = s.span();
                let blk = Block {
                    place: self.p.work.clone(),
                    start: local_minutes(day, a - 10),
                    end: Some(local_minutes(day, b + 5)),
                    purpose: Purpose::Work,
                    label: format!("{:?} shift", s),
                    stay: None,
                };
                if self.fits(&today, &blk) {
                    today.push(blk);
                }
            }
            today.sort_by_key(|b| b.start);
            let sleep_in = late_prev || self.rng.chance(0.12);
            let earliest_flex = local_minutes(day, if sleep_in { 11 * 60 } else { 8 * 60 });
            // anchor end: end of the last fixed block of the day (for "after work/school" stops)
            let anchor_end = today.iter().filter_map(|b| b.end.map(|e| (e, b.place.clone()))).max_by_key(|x| x.0);

            // --- Target, once a week right after work or school
            if target_week.get(&monday) == Some(&day) || (target_week.get(&monday).is_some_and(|t| *t < day) && self.rng.chance(0.0)) {
                let tp = anchor_end.as_ref().and_then(|(_, ap)| {
                    let t = self.p.targets.iter().find(|t| self.src.route(ap, t).is_some()).or(self.p.targets.first());
                    t.cloned()
                });
                if let (Some(tp), Some((ae, _))) = (tp, anchor_end.clone()) {
                    let st = ae + self.travel_from_prev(&today, ae, &tp) + 60;
                    let blk = Block { place: tp, start: st, end: Some(st + self.rng.int(25, 50) * 60), purpose: Purpose::Target, label: "Target run".into(), stay: None };
                    if self.fits(&today, &blk) {
                        today.push(blk);
                    } else {
                        // try next day
                        target_week.insert(monday, day + Duration::days(1));
                    }
                } else if anchor_end.is_none() {
                    target_week.insert(monday, day + Duration::days(1));
                }
            }
            // --- Costco
            if costco_dates.contains(&day)
                && let Some(c) = self.p.costco.clone() {
                    let st = local_minutes(day, self.rng.int(13 * 60, 16 * 60));
                    let blk = Block { place: c, start: st, end: Some(st + self.rng.int(55, 90) * 60), purpose: Purpose::Costco, label: "Costco".into(), stay: None };
                    if !self.fits_push(&mut today, blk) {
                        costco_dates.insert(day + Duration::days(1));
                    }
                }
            // --- Lake Travis (summer weekends, rarely otherwise)
            if weekend && self.p.lake.is_some() {
                let m = day.month();
                let p = if (5..=9).contains(&m) { 0.3 } else if m == 4 || m == 10 { 0.1 } else { 0.0 };
                if self.rng.chance(p) {
                    // afternoon, else morning, else a sunset swim
                    let opts = [(self.rng.int(13 * 60 + 30, 15 * 60), self.rng.int(4 * 60, 6 * 60)), (self.rng.int(9 * 60 + 30, 10 * 60 + 30), self.rng.int(3 * 60, 4 * 60)), (self.rng.int(16 * 60 + 30, 17 * 60 + 30), self.rng.int(150, 210))];
                    for (st, len) in opts {
                        let st = local_minutes(day, st);
                        let blk = Block { place: self.p.lake.clone().unwrap(), start: st, end: Some(st + len * 60), purpose: Purpose::Lake, label: "Lake Travis".into(), stay: None };
                        if self.fits_push(&mut today, blk) {
                            break;
                        }
                    }
                }
            }
            // --- a friend at Texas State (San Marcos): dinner at the Qdoba there, ~1–2× a month
            if weekend && !self.p.far_friends.is_empty() && self.rng.chance(0.3) {
                let f = self.rng.pick(&self.p.far_friends.clone()).clone();
                let st = local_minutes(day, self.rng.int(16 * 60, 17 * 60 + 30));
                let blk = Block {
                    place: f,
                    start: st,
                    end: Some(st + self.rng.int(150, 270) * 60),
                    purpose: Purpose::Friends,
                    label: "Friend at Texas State + Qdoba".into(),
                    stay: None,
                };
                self.fits_push(&mut today, blk);
            }
            // --- movie every 3–4 months (Fri/Sat evening)
            if day >= next_movie && matches!(wd, Weekday::Fri | Weekday::Sat)
                && let Some(c) = self.p.cinema.clone() {
                    let st = local_minutes(day, self.rng.int(18 * 60 + 30, 19 * 60 + 30));
                    let blk = Block { place: c, start: st, end: Some(st + self.rng.int(150, 185) * 60), purpose: Purpose::Movie, label: "Movie night".into(), stay: None };
                    if self.fits_push(&mut today, blk) {
                        next_movie = day + Duration::days(self.rng.int(90, 120));
                    }
                }
            // --- meals: Chipotle / Qdoba several times a week
            if !self.p.meals.is_empty() && self.rng.chance(0.5) {
                let m = self.rng.pick(&self.p.meals.clone()).clone();
                let dur = self.rng.int(15, 40) * 60;
                let mut cands = vec![];
                if let Some(b) = today.iter().find(|b| b.purpose.fixed())
                    && let Some(e) = b.end {
                        cands.push(e + self.travel(&b.place.clone(), &m) + 120);
                    }
                cands.push(local_minutes(day, self.rng.int(11 * 60 + 30, 13 * 60 + 30)));
                cands.push(local_minutes(day, self.rng.int(18 * 60 + 30, 20 * 60 + 30)));
                for st in cands {
                    let blk = Block { place: m.clone(), start: st, end: Some(st + dur), purpose: Purpose::Meal, label: "Burrito bowl".into(), stay: None };
                    if blk.start >= earliest_flex && self.fits(&today, &blk) {
                        today.push(blk);
                        break;
                    }
                }
            }
            // --- gym every evening (~1 h), skipping sometimes
            let p_gym = if weekend { 0.62 } else { 0.84 };
            if self.rng.chance(p_gym) {
                let dur = self.rng.int(50, 75) * 60;
                let after_close = shift == Some(Shift::Close);
                let st = if after_close {
                    if self.rng.chance(0.35) { Some(local_minutes(day, 21 * 60 + 55)) } else { None }
                } else {
                    let mu = 18.0 * 60.0 + 30.0;
                    Some(local_minutes(day, self.rng.normal(mu, 45.0).clamp(16.5 * 60.0, 21.0 * 60.0) as i64))
                };
                if let Some(st) = st {
                    let mut ok = false;
                    let tries: &[i64] = if after_close { &[0, 20] } else { &[0, 45, 90, -60] };
                    for &shift_min in tries {
                        let blk = Block { place: self.p.gym.clone(), start: st + shift_min * 60, end: Some(st + shift_min * 60 + dur), purpose: Purpose::Gym, label: "Gym".into(), stay: None };
                        if self.fits(&today, &blk) {
                            today.push(blk);
                            ok = true;
                            break;
                        }
                    }
                    let _ = ok;
                }
            }
            // --- errands
            if !self.p.errands.is_empty() && self.rng.chance(0.22) {
                let e = self.rng.pick(&self.p.errands.clone()).clone();
                let st = local_minutes(day, self.rng.int(10 * 60, 20 * 60));
                let blk = Block { place: e, start: st.max(earliest_flex), end: Some(st.max(earliest_flex) + self.rng.int(15, 40) * 60), purpose: Purpose::Errand, label: "Errand".into(), stay: None };
                self.fits_push(&mut today, blk);
            }
            // --- friends / late nights
            let tomorrow = day + Duration::days(1);
            let early_tomorrow = shifts.get(&tomorrow).is_some_and(|s| matches!(s, Shift::Open | Shift::Open2))
                || (cal.is_class_day(tomorrow) && !trip_days.contains(&tomorrow));
            let mut late = false;
            if !self.p.friends.is_empty() {
                let pf = match wd {
                    Weekday::Fri | Weekday::Sat => 0.45,
                    _ => 0.09,
                };
                if self.rng.chance(pf) {
                    let f = self.rng.pick(&self.p.friends.clone()).clone();
                    let st = local_minutes(day, self.rng.int(19 * 60 + 30, 21 * 60));
                    let until = if early_tomorrow { self.rng.int(22 * 60, 23 * 60) } else { self.rng.int(24 * 60, 25 * 60 + 45) };
                    let blk = Block { place: f, start: st, end: Some(local_minutes(day, until)), purpose: Purpose::Friends, label: "Friends".into(), stay: None };
                    if self.fits_push(&mut today, blk) {
                        late = !early_tomorrow;
                    }
                }
            }
            late_prev = late;
            // drop flexible blocks that start before the sleep-in time
            today.retain(|b| b.purpose.fixed() || b.start >= earliest_flex);
            today.sort_by_key(|b| b.start);
            blocks.extend(today);
            day += Duration::days(1);
        }
        // trips: out chain, destination with side trips, back chain, home
        for t in &trips {
            let h = self.p.home.clone();
            let mut seq: Vec<Block> = vec![];
            let mut est = t.depart;
            let mut prev = h.clone();
            for stop in &t.out {
                est += self.travel(&prev, stop);
                est = self.chain_stop(stop, est, &mut seq);
                prev = stop.clone();
            }
            est += self.travel(&prev, &t.dest);
            // destination stays, broken up by side trips
            let d0 = TZ.timestamp_opt(t.depart, 0).unwrap().date_naive();
            let d1 = TZ.timestamp_opt(t.ret, 0).unwrap().date_naive();
            let mut sides: Vec<(i64, String, Purpose)> = vec![];
            for (p, purpose) in &t.locals {
                match purpose {
                    Purpose::Meal if d1 > d0 + Duration::days(1) => {
                        sides.push((local(d0 + Duration::days(1), 12, self.rng.int(0, 40) as u32), p.clone(), *purpose))
                    }
                    Purpose::Supercharge => sides.push((local(d1 - Duration::days(1), 19, self.rng.int(0, 40) as u32), p.clone(), *purpose)),
                    _ => {}
                }
            }
            sides.sort_by_key(|x| x.0);
            let mut dest_start = est;
            for (st, p, purpose) in sides {
                let leave = st - self.travel(&t.dest, &p);
                if leave <= dest_start + 3600 {
                    continue;
                }
                seq.push(Block { place: t.dest.clone(), start: dest_start, end: Some(leave), purpose: Purpose::Trip, label: t.label.clone(), stay: None });
                let (end, lbl) = if purpose == Purpose::Supercharge { (None, "Supercharger") } else { (Some(st + self.rng.int(40, 60) * 60), "Lunch") };
                seq.push(Block { place: p.clone(), start: st, end, purpose, label: lbl.into(), stay: None });
                dest_start = end.unwrap_or(st + 40 * 60) + self.travel(&p, &t.dest);
            }
            seq.push(Block { place: t.dest.clone(), start: dest_start, end: Some(t.ret), purpose: Purpose::Trip, label: t.label.clone(), stay: None });
            let mut est = t.ret;
            let mut prev = t.dest.clone();
            for stop in &t.back {
                est += self.travel(&prev, stop);
                est = self.chain_stop(stop, est, &mut seq);
                prev = stop.clone();
            }
            est += self.travel(&prev, &h);
            seq.push(Block { place: h.clone(), start: est, end: None, purpose: Purpose::Home, label: "Home".into(), stay: None });
            blocks.extend(seq);
        }
        blocks.sort_by_key(|b| b.start);
        let visits = self.visits(&blocks, start);
        Plan { blocks, visits, trips, home: self.p.home.clone() }
    }

    fn travel_from_prev(&mut self, today: &[Block], t: i64, to: &str) -> i64 {
        let prev = today.iter().filter(|b| b.end.is_some_and(|e| e <= t)).max_by_key(|b| b.end).map(|b| b.place.clone());
        match prev {
            Some(p) => self.travel(&p, to),
            None => 0,
        }
    }

    fn fits_push(&mut self, today: &mut Vec<Block>, b: Block) -> bool {
        if self.fits(today, &b) {
            today.push(b);
            true
        } else {
            false
        }
    }

    /// The block does not overlap any other block, with travel time to/from its neighbours.
    pub fn fits(&mut self, today: &[Block], b: &Block) -> bool {
        if !self.reachable(&b.place) {
            return false;
        }
        let be = b.end.unwrap_or(b.start);
        for o in today {
            let oe = o.end.unwrap_or(o.start);
            if o.start <= b.start {
                if oe + self.travel(&o.place, &b.place) + 120 > b.start {
                    return false;
                }
            } else if be + self.travel(&b.place, &o.place) + 120 > o.start {
                return false;
            }
        }
        true
    }

    fn week_shifts(&mut self, monday: NaiveDate, trip_days: &BTreeSet<NaiveDate>) -> Vec<(NaiveDate, Shift)> {
        let cal = &self.src.calendar;
        let semester = (0..7).any(|i| cal.is_class_day(monday + Duration::days(i)));
        let n = if semester {
            if self.rng.chance(0.65) { 3 } else { 4 }
        } else if self.rng.chance(0.6) {
            4
        } else {
            3
        };
        let mut days: Vec<(NaiveDate, f64)> = (0..7)
            .map(|i| monday + Duration::days(i))
            .filter(|d| !trip_days.contains(d) && !is_store_holiday(*d))
            .map(|d| (d, if d.weekday().num_days_from_monday() >= 5 { 3.0 } else { 1.0 }))
            .collect();
        let mut out = vec![];
        while out.len() < n && !days.is_empty() {
            let tot: f64 = days.iter().map(|x| x.1).sum();
            let mut r = self.rng.f() * tot;
            let mut k = 0;
            for (i, x) in days.iter().enumerate() {
                if r < x.1 {
                    k = i;
                    break;
                }
                r -= x.1;
            }
            let (d, _) = days.remove(k);
            let class = cal.is_class_day(d);
            let weekend = d.weekday().num_days_from_monday() >= 5;
            let opts: Vec<Shift> = if weekend {
                vec![Shift::Open, Shift::Open, Shift::Open2, Shift::Mid, Shift::Close]
            } else if class {
                vec![Shift::Close]
            } else {
                vec![Shift::Open, Shift::Open2, Shift::Mid, Shift::Mid, Shift::Close]
            };
            out.push((d, *self.rng.pick(&opts)));
        }
        out
    }

    fn chain_stop(&mut self, stop: &str, est: i64, seq: &mut Vec<Block>) -> i64 {
        if self.src.place(stop).kind.contains("supercharger") {
            seq.push(Block { place: stop.to_string(), start: est, end: None, purpose: Purpose::Supercharge, label: "Supercharger".into(), stay: None });
            est + 30 * 60
        } else {
            let stay = self.rng.int(25, 45) * 60;
            seq.push(Block { place: stop.to_string(), start: est, end: None, purpose: Purpose::Meal, label: "Food stop".into(), stay: Some(stay) });
            est + stay
        }
    }

    /// Shortest chain of legs home → … → dest through out-of-town places (BFS over routes).
    fn chain(&self, dest: &str) -> Option<Vec<String>> {
        let home = &self.p.home;
        let hp = self.src.place(home);
        let far = |id: &str| {
            let p = self.src.place(id);
            crate::geo::haversine_km(hp.lat, hp.lon, p.lat, p.lon) > 30.0
        };
        let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
        for (a, b) in self.src.routes.keys() {
            adj.entry(a.as_str()).or_default().push(b.as_str());
        }
        adj.values_mut().for_each(|v| v.sort());
        let mut prev: HashMap<&str, &str> = HashMap::new();
        let mut q = std::collections::VecDeque::from([home.as_str()]);
        while let Some(x) = q.pop_front() {
            if x == dest {
                let mut path = vec![dest.to_string()];
                let mut c = dest;
                while let Some(&p) = prev.get(c) {
                    path.push(p.to_string());
                    c = p;
                }
                path.reverse();
                return Some(path);
            }
            for &y in adj.get(x).map(|v| v.as_slice()).unwrap_or(&[]) {
                if y == home || prev.contains_key(y) || !far(y) {
                    continue;
                }
                prev.insert(y, x);
                q.push_back(y);
            }
        }
        None
    }

    fn pick_trips(&mut self, start: NaiveDate, end: NaiveDate) -> Vec<Trip> {
        let mut opts: Vec<(String, Vec<String>, Vec<(String, Purpose)>)> = vec![];
        for d in self.p.destinations.clone() {
            let Some(path) = self.chain(&d) else { continue };
            let stops: Vec<String> = path[1..path.len() - 1].to_vec();
            // the way back must exist leg by leg
            let mut back_nodes = path.clone();
            back_nodes.reverse();
            if back_nodes.windows(2).any(|w| self.src.route(&w[0], &w[1]).is_none()) {
                continue;
            }
            let dp = self.src.place(&d).clone();
            let mut locals = vec![];
            for p in &self.src.places {
                if p.id == d || path.contains(&p.id) || crate::geo::haversine_km(dp.lat, dp.lon, p.lat, p.lon) > 40.0 {
                    continue;
                }
                if self.src.route(&d, &p.id).is_none() || self.src.route(&p.id, &d).is_none() {
                    continue;
                }
                if p.kind.contains("supercharger") {
                    locals.push((p.id.clone(), Purpose::Supercharge));
                } else if ["food", "restaurant"].contains(&p.kind.as_str()) {
                    locals.push((p.id.clone(), Purpose::Meal));
                }
            }
            opts.push((d, stops, locals));
        }
        if opts.is_empty() {
            return vec![];
        }
        // windows: Thanksgiving, spring break, an early-summer weekend
        let cal = &self.src.calendar;
        let mut windows: Vec<(NaiveDate, i64, String)> = vec![];
        for s in &cal.semesters {
            for (n, a, b) in &s.no_class {
                let nl = n.to_lowercase();
                if nl.contains("spring") && (*b - *a).num_days() >= 4 {
                    // the Saturday that starts spring break
                    let sat = *a - Duration::days((a.weekday().num_days_from_monday() as i64 + 2) % 7);
                    windows.push((sat, 3, "Spring break".into()));
                } else if nl.contains("thanksgiving") {
                    // the Wednesday before Thanksgiving Day, back on Saturday
                    let wed = *a + Duration::days((2 - a.weekday().num_days_from_monday() as i64).rem_euclid(7));
                    windows.push((wed, 3, "Thanksgiving".into()));
                }
            }
        }
        for y in [start.year(), start.year() + 1] {
            if let Some(j) = NaiveDate::from_ymd_opt(y, 6, 8) {
                let fri = j + Duration::days((4 - j.weekday().num_days_from_monday() as i64).rem_euclid(7));
                windows.push((fri, 2, "Summer weekend".into()));
            }
        }
        windows.retain(|(d, len, _)| *d >= start + Duration::days(3) && *d + Duration::days(*len + 1) < end);
        windows.sort_by_key(|w| w.0);
        windows.dedup_by_key(|w| w.0);
        windows.truncate(3);
        let mut out = vec![];
        for (k, (d, len, label)) in windows.into_iter().enumerate() {
            let (dest, stops, locals) = opts[k % opts.len()].clone();
            // leave mid-morning when the first stop is a meal, otherwise early
            let food_first = stops.first().is_some_and(|x| !self.src.place(x).kind.contains("supercharger"));
            let depart = if food_first { local(d, 10, self.rng.int(0, 40) as u32) } else { local(d, 8, self.rng.int(0, 50) as u32) };
            let ret = local(d + Duration::days(len), self.rng.int(10, 12) as u32, self.rng.int(0, 45) as u32);
            let city = self.src.place(&dest).city.clone();
            let mut back = stops.clone();
            back.reverse();
            out.push(Trip { dest, out: stops, back, locals, depart, ret, label: format!("{label}: {city}") });
        }
        out
    }

    fn visits(&mut self, blocks: &[Block], start: NaiveDate) -> Vec<Visit> {
        let home = self.p.home.clone();
        let mut out: Vec<Visit> = vec![Visit { place: home.clone(), start: local(start, 0, 0), end: None, purpose: Purpose::Home, label: "Home".into(), stay: None }];
        let trip_chain = |p: Purpose| matches!(p, Purpose::Supercharge | Purpose::Trip);
        for b in blocks {
            let prev = out.last().unwrap().clone();
            let cur = prev.place.clone();
            let prev_end = prev.end.unwrap_or(prev.start);
            if trip_chain(b.purpose) || trip_chain(prev.purpose) || b.purpose == Purpose::Home || b.stay.is_some() || prev.stay.is_some() {
                if cur == b.place {
                    continue;
                }
                if cur != home && self.src.route(&cur, &b.place).is_none() {
                    // e.g. a closing shift the evening before a road trip: go home first
                    let arrive = prev_end + self.travel(&cur, &home);
                    out.push(Visit { place: home.clone(), start: arrive, end: None, purpose: Purpose::Home, label: "Home".into(), stay: None });
                }
                out.push(Visit { place: b.place.clone(), start: b.start, end: b.end, purpose: b.purpose, label: b.label.clone(), stay: b.stay });
                continue;
            }
            let direct = self.src.route(&cur, &b.place).is_some();
            let gap = b.start - prev_end;
            if cur != home && (cur != b.place || gap > 45 * 60) {
                let via = self.travel(&cur, &home) + self.travel(&home, &b.place);
                if !direct || cur == b.place || gap >= via + 45 * 60 {
                    let arrive = prev_end + self.travel(&cur, &home);
                    let leave = b.start - self.travel(&home, &b.place);
                    if leave - arrive < 10 * 60 && !b.purpose.fixed() {
                        // no time to go home and no direct route: skip this flexible block
                        continue;
                    }
                    out.push(Visit { place: home.clone(), start: arrive, end: None, purpose: Purpose::Home, label: "Home".into(), stay: None });
                }
            }
            if out.last().unwrap().place == b.place {
                // same place back to back: extend
                let l = out.last_mut().unwrap();
                l.end = b.end;
                continue;
            }
            out.push(Visit { place: b.place.clone(), start: b.start, end: b.end, purpose: b.purpose, label: b.label.clone(), stay: b.stay });
        }
        // planned leave times: next start − travel − a couple of minutes (± jitter)
        for i in 0..out.len() {
            if out[i].purpose == Purpose::Supercharge || out[i].stay.is_some() || i + 1 >= out.len() {
                continue;
            }
            let (a, b) = (out[i].place.clone(), out[i + 1].place.clone());
            let tr = self.travel(&a, &b);
            let jitter = self.rng.normal(0.0, 180.0) as i64;
            let leave = out[i + 1].start - tr - 120 + jitter;
            out[i].end = Some(match out[i].end {
                Some(e) if out[i].purpose != Purpose::Home => e.min(leave).max(e - 600).max(out[i].start + 300),
                _ => leave.max(out[i].start + 300),
            });
        }
        if let Some(l) = out.last_mut()
            && l.place != home {
                let e = l.end.unwrap_or(l.start + 3600);
                l.end = Some(e);
                let tr = self.travel(&l.place.clone(), &home);
                out.push(Visit { place: home, start: e + tr, end: None, purpose: Purpose::Home, label: "Home".into(), stay: None });
            }
        out
    }
}

fn is_store_holiday(d: NaiveDate) -> bool {
    (d.month() == 12 && d.day() == 25) || (d.month() == 11 && d.weekday() == Weekday::Thu && (22..=28).contains(&d.day()))
}
