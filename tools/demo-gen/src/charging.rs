//! Charging sessions: AC Level 2 (home 48 A, campus ~6.6 kW) and DC Supercharging (V3 curve).
//!
//! The battery-side energy is integrated per step (AC 30 s, DC 10 s) and stops
//! exactly at the target energy. `energy_used` is what the car measures at its
//! input (AC: V·I at the wall; DC: the DC input power), so used > added:
//!   AC: P_batt = 0.935·V·I − 0.30 kW (charger loss + car electronics/pumps)  → ≈ 90 % at 11.5 kW
//!   DC: P_in   = P_batt / 0.965                                              → ≈ 96–97 %
//! `time_to_full_charge` is predicted from the nominal power (no noise), so it
//! only goes down as energy goes in.

use crate::rng::Rng;
use crate::sources::Vehicle;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Charger {
    HomeL2,
    Campus { kw: f64 },
    Supercharger,
}

#[derive(Clone, Copy, Debug)]
pub struct RawChargeSample {
    pub t: i64,
    pub energy: f64, // battery kWh
    pub added: f64,
    pub used: f64,
    pub batt_kw: f64,
    pub in_kw: f64,
    pub voltage: f64,
    pub current: f64,
    pub pilot: f64,
    pub ttf_h: f64,
    pub outside: f64,
}

pub struct ChargeTrace {
    pub samples: Vec<RawChargeSample>,
    pub end_t: i64,
    pub added: f64,
    pub used: f64,
    pub complete: bool,
    pub derate: f64,
}

pub struct ChargeParams<'a> {
    pub veh: &'a Vehicle,
    pub kind: Charger,
    pub start: i64,
    pub stop_by: Option<i64>,
    /// Site power cap (V2 Superchargers), kW.
    pub site_max_kw: Option<f64>,
    pub e_start: f64,
    pub e_target: f64,
    pub capacity: f64,
    pub temp_at: &'a dyn Fn(i64) -> f64,
}

const AC_EFF: f64 = 0.935;
const AC_OVERHEAD_KW: f64 = 0.30;
pub const DC_IN_EFF: f64 = 0.965;

fn ac_nominal(kind: Charger) -> (f64, f64) {
    match kind {
        Charger::HomeL2 => (240.0, 48.0),
        Charger::Campus { kw } => (208.0, (kw * 1000.0 / 208.0).round()),
        Charger::Supercharger => unreachable!(),
    }
}

fn ac_current(i_max: f64, soc: f64) -> f64 {
    if soc < 0.95 { i_max } else { i_max * (1.0 - (soc - 0.95) / 0.05 * 0.7).max(0.3) }
}

/// Hours to reach `e_target` from `e` at nominal power.
fn ttf(p: &ChargeParams, e: f64, derate: f64) -> f64 {
    let mut h = 0.0;
    let mut x = e;
    let step: f64 = 0.25; // kWh
    while x < p.e_target - 1e-9 {
        let de = step.min(p.e_target - x);
        let soc = x / p.capacity;
        let kw = match p.kind {
            Charger::Supercharger => (p.veh.sc_power(soc * 100.0) * derate).min(p.site_max_kw.unwrap_or(f64::MAX)),
            k => {
                let (v, i) = ac_nominal(k);
                (AC_EFF * v * ac_current(i, soc) / 1000.0 - AC_OVERHEAD_KW).max(0.5)
            }
        };
        h += de / kw;
        x += de;
    }
    h
}

pub fn simulate(p: &ChargeParams, rng: &mut Rng) -> ChargeTrace {
    let dc = p.kind == Charger::Supercharger;
    let dt = if dc { 10 } else { 30 };
    let sample_every = if dc { 30 } else { 60 };
    let derate = if dc {
        if rng.chance(0.15) { rng.range(0.6, 0.78) } else { rng.range(0.9, 1.0) }
    } else {
        1.0
    };
    let (v_nom, i_nom) = if dc { (0.0, 0.0) } else { ac_nominal(p.kind) };
    let mut v_off = rng.normal(0.0, 1.2);
    let mut t = p.start;
    let mut e = p.e_start;
    let (mut added, mut used) = (0.0, 0.0);
    let mut samples = vec![];
    let mut complete = false;
    let mut since_sample = 0;
    let push = |t: i64, e: f64, added: f64, used: f64, bkw: f64, ikw: f64, v: f64, i: f64, pilot: f64, done: bool, samples: &mut Vec<RawChargeSample>| {
        let ttf_h = if done { 0.0 } else { ttf(p, e, derate) };
        samples.push(RawChargeSample { t, energy: e, added, used, batt_kw: bkw, in_kw: ikw, voltage: v, current: i, pilot, ttf_h, outside: (p.temp_at)(t) });
    };
    // first sample: connected, power ramping
    let v0 = if dc { 340.0 + 60.0 * e / p.capacity } else { v_nom + v_off };
    push(t, e, 0.0, 0.0, 0.0, 0.0, v0, 0.0, i_nom, false, &mut samples);
    let mut step_i = 0;
    loop {
        let soc = e / p.capacity;
        let ramp = ((step_i + 1) as f64 * dt as f64 / if dc { 60.0 } else { 45.0 }).min(1.0);
        let (bkw, ikw, v, i) = if dc {
            let b = (p.veh.sc_power(soc * 100.0) * derate).min(p.site_max_kw.unwrap_or(f64::MAX)) * ramp;
            let v = 340.0 + 60.0 * soc + rng.normal(0.0, 0.8);
            let inp = b / DC_IN_EFF;
            (b, inp, v, inp * 1000.0 / v)
        } else {
            v_off = 0.95 * v_off + rng.normal(0.0, 0.25);
            let v = v_nom + v_off;
            let i = (ac_current(i_nom, soc) * ramp).round();
            let w = v * i / 1000.0;
            ((AC_EFF * w - AC_OVERHEAD_KW).max(0.0), w, v, i)
        };
        let mut step = dt as f64;
        let mut done = false;
        if bkw > 0.0 && e + bkw * step / 3600.0 >= p.e_target {
            step = ((p.e_target - e) * 3600.0 / bkw).max(0.0);
            done = true;
        }
        if let Some(sb) = p.stop_by
            && t as f64 + step >= sb as f64 {
                step = (sb - t).max(0) as f64;
                let de = bkw * step / 3600.0;
                e += de;
                added += de;
                used += ikw * step / 3600.0;
                t = sb;
                push(t, e, added, used, bkw, ikw, v, i, i_nom, false, &mut samples);
                break;
            }
        // whole seconds: round the final step up and stop exactly at the target
        let step_s = step.ceil().max(1.0) as i64;
        let de = if done { p.e_target - e } else { bkw * step / 3600.0 };
        e += de;
        added += de;
        used += ikw * step / 3600.0;
        t += step_s;
        since_sample += step_s;
        step_i += 1;
        if done {
            complete = true;
            push(t, e, added, used, bkw, ikw, v, i, i_nom, true, &mut samples);
            break;
        }
        if since_sample >= sample_every {
            since_sample = 0;
            push(t, e, added, used, bkw, ikw, v, i, i_nom, false, &mut samples);
        }
        if step_i > 100_000 {
            break;
        }
    }
    ChargeTrace { end_t: t, added, used, complete, derate, samples }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn veh() -> Vehicle {
        Vehicle {
            year: 2022,
            model: "Model 3".into(),
            trim: "LR".into(),
            trim_badging: "74D".into(),
            usable_kwh_new: 75.0,
            rated_range_km_new: 576.0,
            curb_mass_kg: 1844.0,
            cd: 0.23,
            frontal_area_m2: 2.22,
            crr: 0.0095,
            drivetrain_eff: 0.90,
            regen_eff: 0.72,
            max_regen_kw: 70.0,
            ac_max_kw: 11.5,
            rated_wh_per_km: Some(152.0),
            campus_kw: None,
            sc_curve: vec![(0.0, 170.0), (5.0, 250.0), (20.0, 250.0), (50.0, 130.0), (80.0, 55.0), (100.0, 10.0)],
        }
    }

    #[test]
    fn home_l2_efficiency_and_ttf() {
        let v = veh();
        let temp = |_t: i64| 20.0;
        let p = ChargeParams { veh: &v, kind: Charger::HomeL2, start: 0, stop_by: None, site_max_kw: None, e_start: 30.0, e_target: 56.8, capacity: 71.0, temp_at: &temp };
        let tr = simulate(&p, &mut Rng::new(3));
        assert!(tr.complete);
        assert!((tr.added - 26.8).abs() < 1e-9);
        let eff = tr.added / tr.used;
        assert!((0.88..0.92).contains(&eff), "{eff}");
        let hours = tr.end_t as f64 / 3600.0;
        assert!((2.3..2.8).contains(&hours), "{hours}");
        for w in tr.samples.windows(2) {
            assert!(w[1].ttf_h <= w[0].ttf_h + 1e-9);
        }
        assert_eq!(tr.samples.last().unwrap().ttf_h, 0.0);
    }

    #[test]
    fn supercharger_curve() {
        let v = veh();
        let temp = |_t: i64| 20.0;
        let p = ChargeParams { veh: &v, kind: Charger::Supercharger, start: 0, stop_by: None, site_max_kw: None, e_start: 7.0, e_target: 56.0, capacity: 71.0, temp_at: &temp };
        let tr = simulate(&p, &mut Rng::new(5));
        let mins = tr.end_t as f64 / 60.0;
        assert!((18.0..50.0).contains(&mins), "{mins}");
        assert!(tr.used > tr.added);
    }
}
