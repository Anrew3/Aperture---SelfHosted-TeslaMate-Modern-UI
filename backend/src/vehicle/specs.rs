//! The reviewed spec table (`specs.json`, compiled in) and its matching rules.
//! Every row cites its sources; usable capacities are secondary measurements ("approx").

use std::{collections::HashMap, sync::OnceLock};

use serde::{Deserialize, Serialize};

use super::Chemistry;
use crate::db::round;

const MILE_KM: f64 = 1.609_344;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Exact,
    Approx,
}

#[derive(Deserialize, Debug)]
struct RawWarranty {
    years: u32,
    miles: Option<f64>,
    min_retention_pct: Option<f64>,
}

#[derive(Deserialize, Debug)]
struct RawSpec {
    id: String,
    label: String,
    model: String,
    years: [i32; 2],
    #[serde(default)]
    battery_codes: Vec<String>,
    #[serde(default)]
    drive_codes: Vec<String>,
    #[serde(default)]
    plants: Vec<String>,
    #[serde(default)]
    trims: Vec<String>,
    #[serde(default)]
    marketing: Vec<String>,
    usable_kwh: f64,
    chemistry: Chemistry,
    epa_range_mi: Option<f64>,
    peak_dc_kw: Option<f64>,
    warranty: String,
    confidence: Confidence,
    sources: Vec<String>,
}

#[derive(Deserialize, Debug)]
struct RawWheel {
    names: Vec<String>,
    model: Option<String>,
    diameter_in: u8,
    front: Option<String>,
    rear: Option<String>,
    confidence: Confidence,
}

#[derive(Deserialize, Debug)]
struct RawTable {
    sources: HashMap<String, String>,
    warranties: HashMap<String, RawWarranty>,
    specs: Vec<RawSpec>,
    wheels: Vec<RawWheel>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, utoipa::ToSchema)]
pub struct Warranty {
    pub years: u32,
    /// `None` = unlimited distance.
    pub km: Option<f64>,
    pub min_retention_pct: Option<f64>,
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct VehicleSpec {
    pub id: String,
    pub label: String,
    pub usable_kwh: f64,
    pub chemistry: Chemistry,
    pub epa_range_km: Option<f64>,
    /// Battery side: usable capacity / EPA range.
    pub rated_wh_km: Option<f64>,
    pub peak_dc_kw: Option<f64>,
    pub battery_warranty: Warranty,
    pub drive_unit_warranty: Warranty,
    pub confidence: Confidence,
    pub sources: Vec<String>,
    pub matched_on: Vec<&'static str>,
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct WheelSpec {
    pub wheel_type: String,
    pub diameter_in: Option<u8>,
    pub tyre_front: Option<String>,
    pub tyre_rear: Option<String>,
    pub confidence: Confidence,
}

struct Table {
    sources: HashMap<String, String>,
    warranties: HashMap<String, Warranty>,
    specs: Vec<RawSpec>,
    wheels: Vec<RawWheel>,
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let raw: RawTable = serde_json::from_str(include_str!("specs.json")).expect("vehicle/specs.json is valid");
        let warranties = raw
            .warranties
            .into_iter()
            .map(|(k, w)| (k, Warranty { years: w.years, km: w.miles.map(|m| round(m * MILE_KM, 0)), min_retention_pct: w.min_retention_pct }))
            .collect();
        Table { sources: raw.sources, warranties, specs: raw.specs, wheels: raw.wheels }
    })
}

/// What is known about a car for matching. Codes are single characters from the VIN.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatchInput<'a> {
    /// `S` | `3` | `X` | `Y` | `C` (VIN position 4 or TeslaMate `cars.model`).
    pub model: Option<&'a str>,
    pub year: Option<i32>,
    pub battery_code: Option<&'a str>,
    pub drive_code: Option<&'a str>,
    pub plant_code: Option<&'a str>,
    pub trim_badging: Option<&'a str>,
    pub marketing_name: Option<&'a str>,
}

/// TeslaMate `cars.model` → VIN model code.
pub fn model_code(teslamate_model: &str) -> Option<&'static str> {
    Some(match teslamate_model.trim().to_ascii_uppercase().as_str() {
        "S" | "MODEL S" | "MODELS" => "S",
        "3" | "MODEL 3" | "MODEL3" => "3",
        "X" | "MODEL X" | "MODELX" => "X",
        "Y" | "MODEL Y" | "MODELY" => "Y",
        "C" | "CYBERTRUCK" | "CT" => "C",
        _ => return None,
    })
}

fn eq_ci(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// The best row for a car, or `None` (model and year are required).
pub fn find(m: &MatchInput) -> Option<VehicleSpec> {
    let (model, year) = (m.model?, m.year?);
    let t = table();
    let mut best: Option<(u32, &RawSpec, Vec<&'static str>)> = None;
    for r in &t.specs {
        if r.model != model || year < r.years[0] || year > r.years[1] {
            continue;
        }
        let mut score = 2;
        let mut on = vec!["model", "year"];
        // A constraint must hold when the car's value is known; unknown values don't exclude.
        let mut check = |codes: &[String], v: Option<&str>, name: &'static str, eq: &dyn Fn(&str, &str) -> bool| -> bool {
            match v {
                _ if codes.is_empty() => true,
                None => true,
                Some(v) if codes.iter().any(|c| eq(c, v)) => {
                    score += 2;
                    on.push(name);
                    true
                }
                Some(_) => false,
            }
        };
        let contains = |c: &str, v: &str| v.to_ascii_lowercase().contains(&c.to_ascii_lowercase());
        if !check(&r.battery_codes, m.battery_code, "battery_code", &eq_ci)
            || !check(&r.drive_codes, m.drive_code, "drive_code", &eq_ci)
            || !check(&r.plants, m.plant_code, "plant", &eq_ci)
            || !check(&r.trims, m.trim_badging, "trim_badging", &eq_ci)
            || !check(&r.marketing, m.marketing_name, "marketing_name", &contains)
        {
            continue;
        }
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, r, on));
        }
    }
    let (_, r, on) = best?;
    let w = *t.warranties.get(&r.warranty).expect("warranty key exists");
    let epa_km = r.epa_range_mi.map(|mi| round(mi * MILE_KM, 0));
    Some(VehicleSpec {
        id: r.id.clone(),
        label: r.label.clone(),
        usable_kwh: r.usable_kwh,
        chemistry: r.chemistry,
        epa_range_km: epa_km,
        rated_wh_km: epa_km.filter(|k| *k > 0.0).map(|k| round(r.usable_kwh * 1000.0 / k, 1)),
        peak_dc_kw: r.peak_dc_kw,
        battery_warranty: w,
        drive_unit_warranty: w,
        confidence: r.confidence,
        sources: r.sources.iter().filter_map(|s| t.sources.get(s).cloned()).collect(),
        matched_on: on,
    })
}

/// Wheel/tyre sizes for TeslaMate's `wheel_type` (e.g. `Pinwheel18`, `Pinwheel18CapKit`).
/// Unknown names still give the diameter when it is part of the name.
pub fn wheels(model: Option<&str>, wheel_type: &str) -> Option<WheelSpec> {
    let wt = wheel_type.trim();
    if wt.is_empty() {
        return None;
    }
    let lower = wt.to_ascii_lowercase();
    let hit = table().wheels.iter().find(|w| {
        w.model.as_deref().is_none_or(|wm| model.is_none_or(|m| m == wm))
            && w.names.iter().any(|n| lower.starts_with(&n.to_ascii_lowercase()))
    });
    if let Some(w) = hit {
        return Some(WheelSpec {
            wheel_type: wt.to_string(),
            diameter_in: Some(w.diameter_in),
            tyre_front: w.front.clone(),
            tyre_rear: w.rear.clone(),
            confidence: w.confidence,
        });
    }
    // First run of digits in a plausible wheel size, e.g. "Zero-G21" → 21.
    let digits: String = wt.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    let d = digits.parse::<u8>().ok().filter(|d| (15..=23).contains(d));
    Some(WheelSpec { wheel_type: wt.to_string(), diameter_in: d, tyre_front: None, tyre_rear: None, confidence: Confidence::Approx })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m<'a>(model: &'a str, year: i32) -> MatchInput<'a> {
        MatchInput { model: Some(model), year: Some(year), ..Default::default() }
    }

    #[test]
    fn table_is_consistent() {
        let t = table();
        let mut ids = std::collections::HashSet::new();
        for r in &t.specs {
            assert!(ids.insert(&r.id), "duplicate id {}", r.id);
            assert!(r.years[0] <= r.years[1], "{}", r.id);
            assert!(r.usable_kwh > 30.0 && r.usable_kwh < 200.0, "{}", r.id);
            assert!(t.warranties.contains_key(&r.warranty), "{}", r.id);
            assert!(!r.sources.is_empty(), "{} cites no source", r.id);
            for s in &r.sources {
                assert!(t.sources.contains_key(s), "{}: unknown source {s}", r.id);
            }
            assert!(model_code(&r.model).is_some(), "{}", r.id);
        }
    }

    #[test]
    fn matches_by_codes() {
        let lr = find(&MatchInput { drive_code: Some("B"), battery_code: Some("E"), ..m("3", 2021) }).unwrap();
        assert_eq!(lr.id, "m3-lr-awd-2021");
        assert!(lr.matched_on.contains(&"drive_code"));
        assert_eq!(lr.battery_warranty.years, 8);
        assert_eq!(lr.battery_warranty.km, Some(193_121.0));
        assert!(lr.rated_wh_km.unwrap() > 120.0 && lr.rated_wh_km.unwrap() < 160.0);

        let lfp = find(&MatchInput { drive_code: Some("A"), battery_code: Some("F"), ..m("3", 2021) }).unwrap();
        assert_eq!(lfp.id, "m3-sr-plus-lfp-2021");
        assert_eq!(lfp.chemistry, Chemistry::Lfp);
        let nca = find(&MatchInput { drive_code: Some("A"), battery_code: Some("E"), ..m("3", 2021) }).unwrap();
        assert_eq!(nca.id, "m3-sr-plus-2021");

        let plaid = find(&MatchInput { drive_code: Some("6"), ..m("S", 2022) }).unwrap();
        assert_eq!(plaid.id, "ms-plaid");
        assert_eq!(plaid.battery_warranty.km, Some(241_402.0));

        let y = find(&MatchInput { drive_code: Some("D"), battery_code: Some("F"), ..m("Y", 2024) }).unwrap();
        assert_eq!(y.id, "my-rwd-lfp", "the battery code beats the generic RWD row");
    }

    #[test]
    fn matches_by_teslamate_trim_and_marketing() {
        let p85d = find(&MatchInput { trim_badging: Some("p85d"), ..m("S", 2015) }).unwrap();
        assert_eq!(p85d.id, "ms-85");
        assert_eq!(p85d.battery_warranty.km, None, "unlimited distance");
        assert!(p85d.matched_on.contains(&"trim_badging"));
        let ninety = find(&MatchInput { trim_badging: Some("90D"), ..m("S", 2015) }).unwrap();
        assert_eq!(ninety.id, "ms-90");

        let rwd = find(&MatchInput { drive_code: Some("A"), ..m("3", 2025) }).unwrap();
        assert_eq!(rwd.id, "m3-rwd-2024");
        let lr_rwd = find(&MatchInput { drive_code: Some("A"), marketing_name: Some("Long Range RWD"), ..m("3", 2025) }).unwrap();
        assert_eq!(lr_rwd.id, "m3-lr-rwd-2025");
    }

    #[test]
    fn no_guessing_without_model_or_year() {
        assert!(find(&MatchInput { model: Some("3"), ..Default::default() }).is_none());
        assert!(find(&MatchInput { year: Some(2021), ..Default::default() }).is_none());
        assert!(find(&m("3", 2009)).is_none());
        // Contradicting a row's constraint excludes it.
        assert!(find(&MatchInput { drive_code: Some("Z"), ..m("3", 2021) }).is_none());
        assert_eq!(model_code("Model Y"), Some("Y"));
        assert_eq!(model_code("Roadster"), None);
    }

    #[test]
    fn wheel_sizes() {
        let w = wheels(Some("3"), "Pinwheel18CapKit").unwrap();
        assert_eq!(w.diameter_in, Some(18));
        assert_eq!(w.tyre_front.as_deref(), Some("235/45R18"));
        let y = wheels(Some("Y"), "Uberturbine21").unwrap();
        assert_eq!(y.tyre_rear.as_deref(), Some("275/35R21"));
        let s = wheels(Some("S"), "Arachnid21Grey").unwrap();
        assert_eq!(s.tyre_front.as_deref(), Some("245/35R21"));
        let unknown = wheels(Some("3"), "Mystery20").unwrap();
        assert_eq!(unknown.diameter_in, Some(20));
        assert_eq!(unknown.tyre_front, None);
        assert_eq!(wheels(None, "  "), None);
    }
}
