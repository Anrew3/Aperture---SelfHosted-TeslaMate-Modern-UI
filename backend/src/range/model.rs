//! The energy model behind "Can I make it?": pure functions, learned from the
//! user's own drives. See docs/API.md ("Can I make it?") for the formulas.
//!
//! 1. Every past drive's energy is adjusted by removing its climate energy (at
//!    its average outside temperature) and its elevation energy.
//! 2. Distance-weighted Wh/km per speed band (10 km/h) and temperature band
//!    (5 °C) give `base = speed_band × temp_band / overall`.
//! 3. The regen fraction is fitted to the residuals of drives with descent.
//! 4. The spread of `actual / predicted` over past drives gives the P10/P90 band.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::db::{drives::DriveSummary, round};

pub const G: f64 = 9.81;
/// Motor + inverter efficiency for climbing.
pub const DRIVETRAIN_EFF: f64 = 0.9;
pub const DEFAULT_REGEN_FRACTION: f64 = 0.6;
pub const DEFAULT_SPREAD: (f64, f64) = (0.9, 1.15);
pub const DEFAULT_WH_KM: f64 = 160.0;
pub const DEFAULT_CAPACITY_KWH: f64 = 75.0;
/// A band needs at least this much driving to be used.
pub const MIN_BAND_KM: f64 = 10.0;
const MIN_REGEN_DRIVES: usize = 5;
const MIN_REGEN_DESCENT_M: f64 = 30.0;
const MIN_SPREAD_DRIVES: usize = 8;
const MIN_SPREAD_KM: f64 = 5.0;
pub const DRIVER_KG: f64 = 80.0;

/// Climate power while driving (kW) at outside temperature `t` (°C).
pub fn climate_kw(t: Option<f64>) -> f64 {
    let Some(t) = t.filter(|t| t.is_finite()) else { return 0.0 };
    (0.12 * (18.0 - t).max(0.0) + 0.08 * (t - 24.0).max(0.0)).min(4.0)
}

/// Kerb mass by TeslaMate `cars.model` plus a driver.
pub fn mass_kg(model: Option<&str>) -> f64 {
    let kerb = match model.map(str::trim).map(str::to_ascii_uppercase).as_deref() {
        Some("3") => 1850.0,
        Some("Y") => 2050.0,
        Some("S") => 2200.0,
        Some("X") => 2450.0,
        Some("C") => 3100.0,
        _ => 2000.0,
    };
    kerb + DRIVER_KG
}

/// Potential energy of `metres` of height in kWh.
pub fn potential_kwh(mass_kg: f64, metres: f64) -> f64 {
    mass_kg * G * metres.max(0.0) / 3.6e6
}

/// Net elevation energy: climbing through the drivetrain minus recovered regen.
pub fn elevation_kwh(mass_kg: f64, ascent_m: f64, descent_m: f64, regen_fraction: f64) -> f64 {
    potential_kwh(mass_kg, ascent_m) / DRIVETRAIN_EFF - regen_fraction * potential_kwh(mass_kg, descent_m)
}

/// One past drive, as the model sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveSample {
    pub km: f64,
    pub kwh: f64,
    pub minutes: f64,
    pub temp_c: Option<f64>,
    pub ascent_m: Option<f64>,
    pub descent_m: Option<f64>,
}

impl DriveSample {
    pub fn from_drive(d: &DriveSummary) -> Option<Self> {
        let s = Self {
            km: d.distance_km?,
            kwh: d.energy_kwh?,
            minutes: d.duration_min?,
            temp_c: d.outside_temp_avg,
            ascent_m: d.ascent,
            descent_m: d.descent,
        };
        (s.km >= 1.0 && s.kwh > 0.0 && s.minutes > 0.0 && s.km.is_finite() && s.kwh.is_finite()).then_some(s)
    }
    pub fn speed_kmh(&self) -> f64 {
        self.km / (self.minutes / 60.0)
    }
    fn hours(&self) -> f64 {
        self.minutes / 60.0
    }
}

/// A leg to predict.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leg {
    pub km: f64,
    pub speed_kmh: f64,
    pub temp_c: Option<f64>,
    pub ascent_m: f64,
    pub descent_m: f64,
}

impl Leg {
    pub fn hours(&self) -> f64 {
        if self.speed_kmh > 0.0 { self.km / self.speed_kmh } else { 0.0 }
    }
    pub fn reversed(&self) -> Self {
        Self { ascent_m: self.descent_m, descent_m: self.ascent_m, ..*self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct LegEnergy {
    pub base_kwh: f64,
    pub climate_kwh: f64,
    pub elevation_kwh: f64,
}

impl LegEnergy {
    pub fn total(&self) -> f64 {
        self.base_kwh + self.climate_kwh + self.elevation_kwh
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BaseSource {
    History,
    CarEfficiency,
    Default,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub overall_wh_km: f64,
    /// band floor → Wh/km (only bands with ≥ MIN_BAND_KM)
    pub speed_bands: BTreeMap<i64, f64>,
    pub temp_bands: BTreeMap<i64, f64>,
    pub regen_fraction: f64,
    pub regen_learned: bool,
    pub spread: (f64, f64),
    pub samples: usize,
    pub mass_kg: f64,
    pub source: BaseSource,
}

#[derive(Default, Clone, Copy)]
struct Acc {
    km: f64,
    kwh: f64,
}

impl Acc {
    fn wh_km(&self) -> Option<f64> {
        (self.km >= MIN_BAND_KM && self.kwh > 0.0).then(|| self.kwh * 1000.0 / self.km)
    }
}

fn band(v: f64, step: f64) -> i64 {
    ((v / step).floor() * step) as i64
}

/// Value of the band containing `key`, else the nearest band with data.
fn nearest(bands: &BTreeMap<i64, f64>, key: i64) -> Option<(i64, f64)> {
    bands.iter().min_by_key(|(k, _)| ((**k - key).abs(), **k)).map(|(k, v)| (*k, *v))
}

/// Weighted quantile (`q` in 0..1) of `(value, weight)` pairs.
pub fn weighted_quantile(v: &[(f64, f64)], q: f64) -> Option<f64> {
    let mut s: Vec<(f64, f64)> = v.iter().copied().filter(|(x, w)| x.is_finite() && *w > 0.0).collect();
    if s.is_empty() {
        return None;
    }
    s.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = s.iter().map(|x| x.1).sum();
    let target = q.clamp(0.0, 1.0) * total;
    let mut cum = 0.0;
    for (x, w) in &s {
        cum += w;
        if cum >= target {
            return Some(*x);
        }
    }
    s.last().map(|x| x.0)
}

impl Model {
    /// A model without history: `fallback_wh_km` (from `cars.efficiency`) or the default.
    pub fn fallback(mass_kg: f64, fallback_wh_km: Option<f64>) -> Self {
        let (wh, source) = match fallback_wh_km.filter(|w| w.is_finite() && *w > 50.0) {
            Some(w) => (w, BaseSource::CarEfficiency),
            None => (DEFAULT_WH_KM, BaseSource::Default),
        };
        Self {
            overall_wh_km: wh,
            speed_bands: BTreeMap::new(),
            temp_bands: BTreeMap::new(),
            regen_fraction: DEFAULT_REGEN_FRACTION,
            regen_learned: false,
            spread: DEFAULT_SPREAD,
            samples: 0,
            mass_kg,
            source,
        }
    }

    /// Learns the model from past drives (any order).
    pub fn learn(samples: &[DriveSample], mass_kg: f64, fallback_wh_km: Option<f64>) -> Self {
        let mut m = Self::fallback(mass_kg, fallback_wh_km);
        // Bands and the regen fraction depend on each other: alternate a few times.
        for _ in 0..4 {
            if !m.fit_bands(samples) {
                return m;
            }
            match fit_regen(&m, samples) {
                Some(r) => {
                    m.regen_fraction = r;
                    m.regen_learned = true;
                }
                None => break,
            }
        }
        m.regen_fraction = round(m.regen_fraction, 3);
        if m.regen_learned {
            m.fit_bands(samples);
        }

        // 3. Spread of actual / predicted.
        let ratios: Vec<(f64, f64)> = samples
            .iter()
            .filter(|s| s.km >= MIN_SPREAD_KM)
            .filter_map(|s| {
                let leg = Leg {
                    km: s.km,
                    speed_kmh: s.speed_kmh(),
                    temp_c: s.temp_c,
                    ascent_m: s.ascent_m.unwrap_or(0.0),
                    descent_m: s.descent_m.unwrap_or(0.0),
                };
                let p = m.leg(&leg, true).total();
                (p > 0.0).then(|| (s.kwh / p, s.km))
            })
            .collect();
        if ratios.len() >= MIN_SPREAD_DRIVES
            && let (Some(lo), Some(hi)) = (weighted_quantile(&ratios, 0.1), weighted_quantile(&ratios, 0.9))
        {
            m.spread = (round(lo.clamp(0.6, 1.0), 3), round(hi.clamp(1.0, 1.6), 3));
        }
        m
    }

    /// Step 1: climate- and elevation-adjusted Wh/km bands (with the current
    /// regen fraction). Returns false when no drive is usable.
    fn fit_bands(&mut self, samples: &[DriveSample]) -> bool {
        let adjusted: Vec<(DriveSample, f64)> = samples
            .iter()
            .filter_map(|s| {
                let adj = s.kwh
                    - climate_kw(s.temp_c) * s.hours()
                    - elevation_kwh(self.mass_kg, s.ascent_m.unwrap_or(0.0), s.descent_m.unwrap_or(0.0), self.regen_fraction);
                // Steep downhill drives say little about the flat-road base.
                (adj * 1000.0 / s.km >= 50.0).then_some((*s, adj))
            })
            .collect();
        let mut all = Acc::default();
        let mut speed: BTreeMap<i64, Acc> = BTreeMap::new();
        let mut temp: BTreeMap<i64, Acc> = BTreeMap::new();
        for (s, adj) in &adjusted {
            all.km += s.km;
            all.kwh += adj;
            let e = speed.entry(band(s.speed_kmh(), 10.0)).or_default();
            e.km += s.km;
            e.kwh += adj;
            if let Some(t) = s.temp_c {
                let e = temp.entry(band(t, 5.0)).or_default();
                e.km += s.km;
                e.kwh += adj;
            }
        }
        let Some(overall) = all.wh_km() else { return false };
        self.overall_wh_km = overall;
        self.source = BaseSource::History;
        self.samples = adjusted.len();
        self.speed_bands = speed.into_iter().filter_map(|(k, a)| a.wh_km().map(|w| (k, w))).collect();
        self.temp_bands = temp.into_iter().filter_map(|(k, a)| a.wh_km().map(|w| (k, w))).collect();
        true
    }

    /// Base Wh/km at a speed and temperature, with the bands used.
    pub fn base_wh_km(&self, speed_kmh: f64, temp_c: Option<f64>) -> (f64, Option<i64>, Option<i64>) {
        let (speed_band, speed_wh) = match nearest(&self.speed_bands, band(speed_kmh, 10.0)) {
            Some((k, w)) => (Some(k), w),
            None => (None, self.overall_wh_km),
        };
        let (temp_band, factor) = match temp_c.and_then(|t| nearest(&self.temp_bands, band(t, 5.0))) {
            Some((k, w)) => (Some(k), (w / self.overall_wh_km).clamp(0.7, 1.6)),
            None => (None, 1.0),
        };
        (speed_wh * factor, speed_band, temp_band)
    }

    pub fn leg(&self, l: &Leg, climate: bool) -> LegEnergy {
        let (base, _, _) = self.base_wh_km(l.speed_kmh, l.temp_c);
        LegEnergy {
            base_kwh: base * l.km / 1000.0,
            climate_kwh: if climate { climate_kw(l.temp_c) * l.hours() } else { 0.0 },
            elevation_kwh: elevation_kwh(self.mass_kg, l.ascent_m, l.descent_m, self.regen_fraction),
        }
    }

    /// (P10, P50, P90) energy for a total P50 (P90 = most energy).
    pub fn band(&self, p50_kwh: f64) -> (f64, f64, f64) {
        let (a, b) = (p50_kwh * self.spread.0, p50_kwh * self.spread.1);
        (a.min(b), p50_kwh, a.max(b))
    }
}

/// Step 2: regen fraction by least squares on the residuals of drives with real descent.
fn fit_regen(m: &Model, samples: &[DriveSample]) -> Option<f64> {
    let (mut num, mut den, mut n) = (0.0, 0.0, 0);
    for s in samples {
        let d = s.descent_m.unwrap_or(0.0);
        if d < MIN_REGEN_DESCENT_M {
            continue;
        }
        let (base, _, _) = m.base_wh_km(s.speed_kmh(), s.temp_c);
        let without_regen = base * s.km / 1000.0
            + climate_kw(s.temp_c) * s.hours()
            + potential_kwh(m.mass_kg, s.ascent_m.unwrap_or(0.0)) / DRIVETRAIN_EFF;
        let residual = s.kwh - without_regen; // ≈ −r × pe
        let pe = potential_kwh(m.mass_kg, d);
        num += -residual * pe;
        den += pe * pe;
        n += 1;
    }
    (n >= MIN_REGEN_DRIVES && den > 0.0).then(|| (num / den).clamp(0.0, 0.9))
}

/// SoC % after using `kwh` from `start_soc`.
pub fn soc_after(start_soc: f64, kwh: f64, capacity_kwh: f64) -> f64 {
    start_soc - kwh / capacity_kwh * 100.0
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, utoipa::ToSchema)]
pub struct SocBand {
    pub p10: f64,
    pub p50: f64,
    pub p90: f64,
}

impl SocBand {
    /// From an energy band (P10 = least energy): P10 SoC uses the most energy.
    pub fn from_energy(start_soc: f64, e: (f64, f64, f64), capacity_kwh: f64) -> Self {
        Self {
            p10: round(soc_after(start_soc, e.2, capacity_kwh), 1),
            p50: round(soc_after(start_soc, e.1, capacity_kwh), 1),
            p90: round(soc_after(start_soc, e.0, capacity_kwh), 1),
        }
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Yes,
    Tight,
    ChargeFirst,
    StopNeeded,
}

/// Verdict, headline and the minimum departure SoC for the final SoC band
/// (back home on a round trip), the P90 trip energy and the reserve.
pub fn verdict(final_soc: SocBand, p90_kwh: f64, capacity_kwh: f64, reserve_pct: f64) -> (Verdict, String, f64) {
    let min_departure = (reserve_pct + p90_kwh.max(0.0) / capacity_kwh * 100.0).ceil();
    let left = final_soc.p50.round().max(0.0);
    if final_soc.p10 >= reserve_pct {
        (Verdict::Yes, format!("Yes, with ~{left:.0}% left"), min_departure)
    } else if final_soc.p50 >= reserve_pct {
        (Verdict::Tight, format!("Probably, with ~{left:.0}% left"), min_departure)
    } else if min_departure <= 100.0 {
        let to = ((min_departure / 5.0).ceil() * 5.0).min(100.0);
        (Verdict::ChargeFirst, format!("Charge to {to:.0}% first"), min_departure)
    } else {
        (Verdict::StopNeeded, "Needs a charging stop".to_string(), min_departure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(km: f64, wh_km: f64, speed: f64, temp: f64) -> DriveSample {
        // energy chosen so the climate-adjusted Wh/km is exactly `wh_km`
        let minutes = km / speed * 60.0;
        let kwh = wh_km * km / 1000.0 + climate_kw(Some(temp)) * minutes / 60.0;
        DriveSample { km, kwh, minutes, temp_c: Some(temp), ascent_m: None, descent_m: None }
    }

    #[test]
    fn climate_power_curve() {
        assert_eq!(climate_kw(None), 0.0);
        assert_eq!(climate_kw(Some(20.0)), 0.0);
        assert!((climate_kw(Some(0.0)) - 2.16).abs() < 1e-9);
        assert!((climate_kw(Some(34.0)) - 0.8).abs() < 1e-9);
        assert_eq!(climate_kw(Some(-40.0)), 4.0, "capped");
    }

    #[test]
    fn elevation_energy() {
        // 2000 kg up 100 m: 2000 × 9.81 × 100 / 3.6e6 = 0.545 kWh, / 0.9 = 0.6056
        assert!((elevation_kwh(2000.0, 100.0, 0.0, 0.6) - 0.60556).abs() < 1e-4);
        // down 100 m recovers 60 %
        assert!((elevation_kwh(2000.0, 0.0, 100.0, 0.6) + 0.327).abs() < 1e-3);
        assert_eq!(mass_kg(Some("3")), 1930.0);
        assert_eq!(mass_kg(Some("x")), 2530.0);
        assert_eq!(mass_kg(None), 2080.0);
    }

    #[test]
    fn learns_speed_and_temperature_bands() {
        let mut v = Vec::new();
        for _ in 0..6 {
            v.push(s(20.0, 140.0, 45.0, 20.0)); // city, mild
            v.push(s(60.0, 180.0, 105.0, 20.0)); // highway, mild
            v.push(s(20.0, 168.0, 45.0, 2.0)); // city, cold: +20 %
        }
        let m = Model::learn(&v, 1930.0, None);
        assert_eq!(m.source, BaseSource::History);
        assert_eq!(m.samples, 18);
        assert!((m.speed_bands[&40] - 154.0).abs() < 0.01, "{:?}", m.speed_bands);
        assert!((m.speed_bands[&100] - 180.0).abs() < 0.01);
        // overall = (6×20×140 + 6×60×180 + 6×20×168) / (6×100) = 169.6
        assert!((m.overall_wh_km - 169.6).abs() < 0.01);
        let (cold, sb, tb) = m.base_wh_km(45.0, Some(1.0));
        assert_eq!((sb, tb), (Some(40), Some(0)));
        assert!((cold - 154.0 * 168.0 / 169.6).abs() < 0.01);
        // a speed band with no data uses the nearest one
        let (_, sb, _) = m.base_wh_km(130.0, None);
        assert_eq!(sb, Some(100));
        // a leg: base + climate + elevation
        let leg = Leg { km: 100.0, speed_kmh: 100.0, temp_c: Some(20.0), ascent_m: 0.0, descent_m: 0.0 };
        let e = m.leg(&leg, true);
        assert_eq!(e.climate_kwh, 0.0);
        let (b, _, _) = m.base_wh_km(100.0, Some(20.0));
        assert!((e.total() - b / 10.0).abs() < 1e-9);
        let cold_leg = Leg { temp_c: Some(0.0), ..leg };
        assert!((m.leg(&cold_leg, true).climate_kwh - 2.16).abs() < 1e-9);
        assert_eq!(m.leg(&cold_leg, false).climate_kwh, 0.0);
    }

    #[test]
    fn fallback_without_history() {
        let m = Model::learn(&[], 2000.0, Some(168.3));
        assert_eq!(m.source, BaseSource::CarEfficiency);
        assert_eq!(m.overall_wh_km, 168.3);
        assert_eq!(m.spread, DEFAULT_SPREAD);
        assert!(!m.regen_learned);
        let m = Model::learn(&[], 2000.0, None);
        assert_eq!((m.source, m.overall_wh_km), (BaseSource::Default, DEFAULT_WH_KM));
    }

    #[test]
    fn learns_regen_fraction() {
        let mass = 2000.0;
        let mut v = Vec::new();
        for i in 0..10 {
            v.push(s(30.0, 150.0, 60.0, 20.0));
            // descending drives that recovered exactly 70 % of their potential energy
            let d = 100.0 + 20.0 * i as f64;
            let mut x = s(30.0, 150.0, 60.0, 20.0);
            x.kwh -= 0.7 * potential_kwh(mass, d);
            x.descent_m = Some(d);
            x.ascent_m = Some(0.0);
            v.push(x);
        }
        let m = Model::learn(&v, mass, None);
        assert!(m.regen_learned);
        assert!((m.regen_fraction - 0.7).abs() < 0.05, "{}", m.regen_fraction);
    }

    #[test]
    fn confidence_band_from_variance() {
        // a symmetric mix: 60 % of drives at the model, 20 % at ±20 %
        let mut v = Vec::new();
        for i in 0..20 {
            let f = match i % 5 {
                0 => 0.8,
                1 => 1.2,
                _ => 1.0,
            };
            let mut x = s(20.0, 150.0, 50.0, 20.0);
            x.kwh *= f;
            v.push(x);
        }
        let m = Model::learn(&v, 2000.0, None);
        let (lo, hi) = m.spread;
        assert!((0.75..1.0).contains(&lo), "{lo}");
        assert!(hi > 1.0 && hi <= 1.25, "{hi}"); // (1, 1.25]
        let (p10, p50, p90) = m.band(10.0);
        assert!(p10 < p50 && p50 < p90);
        // too few drives → default spread
        let m = Model::learn(&v[..5], 2000.0, None);
        assert_eq!(m.spread, DEFAULT_SPREAD);
    }

    #[test]
    fn weighted_quantiles() {
        assert_eq!(weighted_quantile(&[], 0.5), None);
        let v = [(1.0, 1.0), (2.0, 1.0), (3.0, 8.0)];
        assert_eq!(weighted_quantile(&v, 0.1), Some(1.0));
        assert_eq!(weighted_quantile(&v, 0.2), Some(2.0));
        assert_eq!(weighted_quantile(&v, 0.9), Some(3.0));
    }

    #[test]
    fn soc_band_and_verdicts() {
        let b = SocBand::from_energy(80.0, (18.0, 20.0, 24.0), 80.0);
        assert_eq!(b, SocBand { p10: 50.0, p50: 55.0, p90: 57.5 });
        let (v, h, min) = verdict(b, 24.0, 80.0, 10.0);
        assert_eq!((v, h.as_str(), min), (Verdict::Yes, "Yes, with ~55% left", 40.0));
        let tight = SocBand { p10: 7.0, p50: 12.0, p90: 15.0 };
        assert_eq!(verdict(tight, 50.0, 75.0, 10.0).0, Verdict::Tight);
        // needs 10 + 60/75×100 = 90 % → "Charge to 90% first"
        let short = SocBand { p10: -5.0, p50: 2.0, p90: 4.0 };
        let (v, h, min) = verdict(short, 60.0, 75.0, 10.0);
        assert_eq!((v, h.as_str(), min), (Verdict::ChargeFirst, "Charge to 90% first", 90.0));
        let (v, h, _) = verdict(short, 71.0, 75.0, 10.0);
        assert_eq!(v, Verdict::StopNeeded, "{h}");
        // 10 + 52/75×100 = 79.33 → 80 → "Charge to 80% first"
        assert_eq!(verdict(short, 52.0, 75.0, 10.0).1, "Charge to 80% first");
    }
}
