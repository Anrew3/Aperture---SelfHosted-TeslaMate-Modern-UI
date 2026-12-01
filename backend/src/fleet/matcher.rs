//! Matches a Tesla-billed session to one TeslaMate `charging_processes` row.
//!
//! The bill has times, a site name/address and (usually) billed kWh, but no coordinates.
//! Score = 0.5 × time + 0.25 × place + 0.25 × energy (see docs/API.md); AC sessions × 0.5.

use std::collections::HashSet;

use chrono::{DateTime, TimeDelta, Utc};

/// Time padding around the bill when looking for candidates.
pub const PAD_MIN: i64 = 10;
/// A bill without a stop time is assumed to last at most this long.
pub const DEFAULT_LEN_MIN: i64 = 120;
pub const MIN_SCORE: f64 = 0.55;
pub const MIN_MARGIN: f64 = 0.1;

#[derive(Clone, Debug)]
pub struct Bill {
    pub start: DateTime<Utc>,
    pub end: Option<DateTime<Utc>>,
    /// Site name + location text from the bill.
    pub place: String,
    pub energy_kwh: Option<f64>,
}

impl Bill {
    pub fn end_or_default(&self) -> DateTime<Utc> {
        self.end.unwrap_or(self.start + TimeDelta::minutes(DEFAULT_LEN_MIN))
    }
    /// The candidate window `[start − pad, end + pad]`.
    pub fn window(&self) -> (DateTime<Utc>, DateTime<Utc>) {
        (self.start - TimeDelta::minutes(PAD_MIN), self.end_or_default() + TimeDelta::minutes(PAD_MIN))
    }
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: i64,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    /// DC (fast charger or no AC phases); `None` when TeslaMate has no samples.
    pub dc: Option<bool>,
    pub energy_used: Option<f64>,
    pub energy_added: Option<f64>,
    /// Address display name, city, postcode and geofence name.
    pub place: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Matched { charge_id: i64, score: f64 },
    Ambiguous { charge_id: i64, score: f64 },
    Unmatched { score: Option<f64> },
}

const STOP: &[&str] = &["the", "and", "usa", "street", "road", "avenue", "supercharger", "tesla", "station", "charging"];

/// Lower-case alphanumeric tokens of ≥ 3 characters (postcodes kept), minus filler words.
pub fn tokens(s: &str) -> HashSet<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|t| t.chars().count() >= 3 && !STOP.contains(&t.as_str()))
        .collect()
}

fn secs(d: TimeDelta) -> f64 {
    d.num_milliseconds() as f64 / 1000.0
}

/// 0..1: overlap ÷ the shorter session, minus a penalty for a late/early start (0 if they don't touch).
pub fn time_score(b: &Bill, c: &Candidate) -> f64 {
    let (ws, we) = b.window();
    if c.end < ws || c.start > we {
        return 0.0;
    }
    let (bs, be) = (b.start, b.end_or_default());
    let overlap = secs(be.min(c.end) - bs.max(c.start)).max(0.0);
    let shorter = secs(be - bs).min(secs(c.end - c.start)).max(60.0);
    let ratio = (overlap / shorter).min(1.0);
    let offset_min = secs(b.start - c.start).abs() / 60.0;
    let start = (1.0 - offset_min / 30.0).max(0.0);
    (0.7 * ratio + 0.3 * start).clamp(0.0, 1.0)
}

/// 0..1 token overlap (containment of the smaller set); 0.5 when either side is empty.
pub fn place_score(bill: &str, cand: &str) -> f64 {
    let (a, b) = (tokens(bill), tokens(cand));
    if a.is_empty() || b.is_empty() {
        return 0.5;
    }
    let common = a.intersection(&b).count() as f64;
    (common / a.len().min(b.len()) as f64).min(1.0)
}

/// 0..1: billed kWh vs TeslaMate's `max(energy_used, energy_added)` (0.5 when unknown).
pub fn energy_score(bill_kwh: Option<f64>, c: &Candidate) -> f64 {
    let tm = match (c.energy_used, c.energy_added) {
        (Some(u), Some(a)) => Some(u.max(a)),
        (u, a) => u.or(a),
    };
    match (bill_kwh, tm) {
        (Some(b), Some(t)) if b > 0.0 && t > 0.0 => {
            let rel = (b - t).abs() / b.max(t);
            (1.0 - rel / 0.5).clamp(0.0, 1.0)
        }
        _ => 0.5,
    }
}

/// The candidate's score, or `None` when it does not touch the bill's time window.
pub fn score(b: &Bill, c: &Candidate) -> Option<f64> {
    let t = time_score(b, c);
    if t <= 0.0 {
        return None;
    }
    let s = 0.5 * t + 0.25 * place_score(&b.place, &c.place) + 0.25 * energy_score(b.energy_kwh, c);
    let s = if c.dc == Some(false) { s * 0.5 } else { s };
    Some((s * 1000.0).round() / 1000.0)
}

/// The best candidate: matched when ≥ [`MIN_SCORE`] and ≥ [`MIN_MARGIN`] ahead of the runner-up.
pub fn best(b: &Bill, cands: &[Candidate]) -> Outcome {
    let mut scored: Vec<(i64, f64)> = cands.iter().filter_map(|c| score(b, c).map(|s| (c.id, s))).collect();
    scored.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.cmp(&y.0)));
    match scored.as_slice() {
        [] => Outcome::Unmatched { score: None },
        [(id, s), rest @ ..] if *s >= MIN_SCORE => {
            if rest.first().is_some_and(|(_, s2)| s - s2 < MIN_MARGIN) {
                Outcome::Ambiguous { charge_id: *id, score: *s }
            } else {
                Outcome::Matched { charge_id: *id, score: *s }
            }
        }
        [(_, s), ..] => Outcome::Unmatched { score: Some(*s) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn bill() -> Bill {
        Bill {
            start: t("2026-11-12T17:12:00Z"),
            end: Some(t("2026-11-12T17:31:30Z")),
            place: "San Francisco, CA - Sample Avenue CA 94103, USA".into(),
            energy_kwh: Some(41.0),
        }
    }

    fn cand(id: i64, s: &str, e: &str, dc: bool, kwh: f64, place: &str) -> Candidate {
        Candidate { id, start: t(s), end: t(e), dc: Some(dc), energy_used: Some(kwh), energy_added: Some(kwh * 0.95), place: place.into() }
    }

    const SF: &str = "2 Sample Avenue, San Francisco, CA, USA Supercharger SoMa";

    #[test]
    fn clear_match() {
        let c = vec![
            cand(2, "2026-11-12T17:10:00Z", "2026-11-12T17:31:00Z", true, 40.0, SF),
            // Home AC the night before: outside the window.
            cand(1, "2026-11-11T22:00:00Z", "2026-11-12T01:00:00Z", false, 30.0, "Civic Center, San Francisco"),
        ];
        match best(&bill(), &c) {
            Outcome::Matched { charge_id, score } => {
                assert_eq!(charge_id, 2);
                assert!(score > 0.85, "{score}");
            }
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn time_is_required() {
        let c = vec![cand(2, "2026-11-12T19:00:00Z", "2026-11-12T19:30:00Z", true, 41.0, SF)];
        assert_eq!(best(&bill(), &c), Outcome::Unmatched { score: None });
        // Within the 10-minute padding still counts (clock skew), but scores lower.
        let near = cand(3, "2026-11-12T17:38:00Z", "2026-11-12T17:50:00Z", true, 41.0, SF);
        assert!(score(&bill(), &near).unwrap() < score(&bill(), &cand(4, "2026-11-12T17:12:00Z", "2026-11-12T17:31:00Z", true, 41.0, SF)).unwrap());
    }

    #[test]
    fn ambiguous_and_ac_penalty() {
        // Two near-identical DC sessions (e.g. a split session): ambiguous, never guessed.
        let c = vec![
            cand(5, "2026-11-12T17:12:00Z", "2026-11-12T17:31:00Z", true, 41.0, SF),
            cand(6, "2026-11-12T17:12:30Z", "2026-11-12T17:31:00Z", true, 41.0, SF),
        ];
        assert!(matches!(best(&bill(), &c), Outcome::Ambiguous { .. }));
        // An AC session at the same time loses to the DC one.
        let ac = cand(7, "2026-11-12T17:12:00Z", "2026-11-12T17:31:00Z", false, 41.0, SF);
        let dc = cand(8, "2026-11-12T17:13:00Z", "2026-11-12T17:31:00Z", true, 41.0, SF);
        assert_eq!(best(&bill(), &[ac.clone(), dc]), Outcome::Matched { charge_id: 8, score: score(&bill(), &cand(8, "2026-11-12T17:13:00Z", "2026-11-12T17:31:00Z", true, 41.0, SF)).unwrap() });
        assert!(matches!(best(&bill(), &[ac]), Outcome::Unmatched { score: Some(_) }));
    }

    #[test]
    fn components() {
        assert_eq!(place_score("", SF), 0.5);
        assert!(place_score("San Francisco, CA - Sample Avenue", SF) > 0.9);
        assert!(place_score("Fremont, CA - Main", SF) < 0.5);
        let c = cand(1, "2026-11-12T17:12:00Z", "2026-11-12T17:31:00Z", true, 41.0, SF);
        assert_eq!(energy_score(Some(41.0), &c), 1.0);
        assert_eq!(energy_score(None, &c), 0.5);
        assert!(energy_score(Some(20.0), &c) < 0.1);
        assert!(tokens("CA 94103, USA").contains("94103"));
        assert!(!tokens("Tesla Supercharger").contains("tesla"));
    }
}
