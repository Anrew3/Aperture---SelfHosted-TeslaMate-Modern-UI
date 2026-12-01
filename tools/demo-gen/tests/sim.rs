//! End-to-end: simulate two months on the fixtures (same shape as sources/austin, synthetic
//! routes), run every consistency check, and round-trip the web dataset encoding.

use std::path::PathBuf;

use chrono::NaiveDate;
use demo_gen::{check, sim, sources, sql, summary, web};
use serde_json::Value;

fn fixtures() -> sources::Sources {
    sources::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")).unwrap()
}

fn run(seed: u64) -> (sources::Sources, sim::Sim) {
    let src = fixtures();
    let cfg = sim::Config { seed, start: NaiveDate::from_ymd_opt(2025, 11, 1).unwrap(), end: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap() };
    let s = sim::run(&src, &cfg).unwrap();
    (src, s)
}

#[test]
fn all_checks_pass_on_fixtures() {
    let (src, s) = run(7);
    let sum = summary::summarize(&s);
    let r = check::run(&s, &src, &sum);
    r.print();
    // the yearly mileage bound only applies to a full year; everything else must hold
    assert!(r.ok(), "checks failed");
    assert!(s.drives.len() > 150, "{} drives", s.drives.len());
    assert!(s.plan.trips.len() == 1, "Thanksgiving trip expected");
    assert!(s.charges.iter().any(|c| c.site == sim::ChargeSite::Supercharger));
}

#[test]
fn deterministic() {
    let (_, a) = run(11);
    let (_, b) = run(11);
    assert_eq!(a.drives.len(), b.drives.len());
    assert_eq!(a.positions.len(), b.positions.len());
    assert_eq!(a.drives.last().unwrap().end_km, b.drives.last().unwrap().end_km);
    assert_eq!(a.charges.last().unwrap().cost, b.charges.last().unwrap().cost);
    let (_, c) = run(12);
    assert_ne!(a.drives.last().unwrap().end_km, c.drives.last().unwrap().end_km);
}

fn undelta(col: &Value, scale: f64) -> Vec<f64> {
    let mut acc = 0i64;
    col.as_array().unwrap().iter().map(|x| {
        acc += x.as_i64().unwrap();
        acc as f64 / scale
    }).collect()
}

#[test]
fn web_dataset_round_trips() {
    let (src, s) = run(7);
    let sum = summary::summarize(&s);
    let dir = std::env::temp_dir().join(format!("demo-gen-test-{}", std::process::id()));
    let files = web::write(&s, &src, &sum, &dir).unwrap();
    assert!(files.iter().any(|f| f.0 == "meta.json"));
    let drives: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("drives.json")).unwrap()).unwrap();
    let d0 = &drives["drives"][0];
    let month = d0["month"].as_str().unwrap();
    let pm: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("positions-{month}.json"))).unwrap()).unwrap();
    let pd = pm["drives"].as_array().unwrap().iter().find(|x| x["id"] == d0["id"]).unwrap();
    let scale: Vec<f64> = pm["scale"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    let cols: Vec<Vec<f64>> = pd["c"].as_array().unwrap().iter().zip(&scale).map(|(c, sc)| undelta(c, *sc)).collect();
    let d = &s.drives[0];
    let ps = &s.positions[d.pos.0..d.pos.1];
    assert_eq!(cols[0].len(), ps.len());
    for (i, p) in ps.iter().enumerate() {
        assert_eq!(cols[0][i] as i64, p.t);
        assert!((cols[1][i] - p.lat).abs() < 1e-5);
        assert!((cols[7][i] - p.odometer).abs() < 0.006);
        assert!((cols[8][i] - p.rated).abs() < 1e-6);
    }
    // drive energy as the API computes it: (start_range - end_range) × efficiency
    let e = (d0["start_range_km"].as_f64().unwrap() - d0["end_range_km"].as_f64().unwrap()) * s.rated_eff;
    assert!((e - d.energy_kwh).abs() < 0.01);
    // heat map rows add up to the month's drives
    let hm: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("heatmap-{month}.json"))).unwrap()).unwrap();
    for r in 6..=11 {
        let cells = hm["resolutions"][r.to_string()]["cells"].as_array().unwrap();
        let samples: i64 = cells.iter().map(|c| c[4].as_i64().unwrap()).sum();
        let first: i64 = hm["resolutions"]["6"]["cells"].as_array().unwrap().iter().map(|c| c[4].as_i64().unwrap()).sum();
        assert_eq!(samples, first, "resolution {r}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sql_seed_is_complete() {
    let (src, s) = run(7);
    let mut out = Vec::new();
    sql::write(&s, &src, &mut out).unwrap();
    let txt = String::from_utf8(out).unwrap();
    for t in ["cars", "addresses", "geofences", "drives", "positions", "charging_processes", "charges", "states", "updates"] {
        assert!(txt.contains(&format!("COPY {t} (")) || txt.contains(&format!("INSERT INTO {t} (")), "{t}");
    }
    assert!(txt.contains("5YJ3E1EA0XF000000"));
    assert!(txt.trim_end().ends_with("COMMIT;"));
    // every COPY block is terminated
    assert_eq!(txt.matches(" FROM stdin;").count(), txt.matches("\n\\.\n").count());
}
