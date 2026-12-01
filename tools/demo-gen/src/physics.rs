//! Drive physics: speed profile along a route and a road-load energy model.
//!
//! The route polyline is resampled every `DS` metres. Each grid point gets a
//! speed limit (OSRM free-flow speed × the driver's factor and noise, capped by
//! road type, curvature and traffic stops). A forward/backward pass applies the
//! acceleration and braking limits. Each grid step then has a constant
//! acceleration, so its time and battery energy are exact:
//!
//!   F = m_eff·a + m·g·(Crr·cosθ + sinθ) + ½·ρ·CdA·v²,  P_wheel = F·v
//!   P_batt = P_wheel/η + motor idle loss + electronics + HVAC         (P_wheel ≥ 0)
//!   P_batt = max(P_wheel·η_regen, −regen limit) + electronics + HVAC  (P_wheel < 0)
//!
//! The drive's battery energy is exactly Σ P_batt·dt over the steps; position
//! samples report the mean battery power over the preceding sample interval,
//! so integrating the samples gives the same energy.

use crate::geo::{angle_diff, bearing, haversine_km};
use crate::rng::Rng;
use crate::sources::{Route, Vehicle};

pub const DS: f64 = 10.0; // m
const G: f64 = 9.81;
pub const SAMPLE_S: f64 = 5.0;
pub const MAX_ACCEL: f64 = 3.2; // m/s², hard cap (checked)
pub const MAX_DECEL: f64 = 3.5;

#[derive(Clone, Copy, Debug)]
pub struct GridPt {
    pub lat: f64,
    pub lon: f64,
    pub elev: f64,
    pub s: f64, // m from start
    pub v_osrm: f64, // km/h of the containing edge
}

/// Resamples the route every DS metres (plus the exact end point).
pub fn grid(route: &Route) -> Vec<GridPt> {
    let mut out = vec![];
    let p = &route.pts;
    let mut s_total = 0.0;
    let mut next_s = 0.0;
    for i in 0..p.len() - 1 {
        let (a, b) = (p[i], p[i + 1]);
        let len = haversine_km(a.lat, a.lon, b.lat, b.lon) * 1000.0;
        while next_s <= s_total + len {
            let t = if len > 0.0 { (next_s - s_total) / len } else { 0.0 };
            out.push(GridPt {
                lat: a.lat + (b.lat - a.lat) * t,
                lon: a.lon + (b.lon - a.lon) * t,
                elev: a.elev + (b.elev - a.elev) * t,
                s: next_s,
                v_osrm: route.speed_kmh[i],
            });
            next_s += DS;
        }
        s_total += len;
    }
    let last = p[p.len() - 1];
    if out.last().is_none_or(|g| s_total - g.s > 0.5) {
        out.push(GridPt { lat: last.lat, lon: last.lon, elev: last.elev, s: s_total, v_osrm: route.speed_kmh[route.speed_kmh.len() - 1] });
    } else if let Some(g) = out.last_mut() {
        // Snap the final point onto the route end.
        g.lat = last.lat;
        g.lon = last.lon;
        g.elev = last.elev;
    }
    // Smooth elevation (±50 m) to remove DEM steps.
    let raw: Vec<f64> = out.iter().map(|g| g.elev).collect();
    for i in 0..out.len() {
        let lo = i.saturating_sub(5);
        let hi = (i + 5).min(out.len() - 1);
        out[i].elev = raw[lo..=hi].iter().sum::<f64>() / (hi - lo + 1) as f64;
    }
    out
}

/// Everything about the conditions of one drive.
pub struct DriveParams<'a> {
    pub veh: &'a Vehicle,
    pub start_unix: i64,
    pub local_hour: f64,
    pub weekday: bool,
    pub temp_at: &'a dyn Fn(i64) -> f64,
    pub cabin_start: f64,
    pub setpoint: f64,
    pub soc_start: f64, // 0..1
    pub capacity_kwh: f64,
    pub extra_mass_kg: f64,
    pub tire_cold_bar: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct RawSample {
    pub t: f64, // unix seconds
    pub lat: f64,
    pub lon: f64,
    pub v_kmh: f64,
    pub p_kw: f64, // mean battery power over the preceding interval
    pub elev: f64,
    pub dist_km: f64,
    pub energy_kwh: f64, // cumulative battery energy since the drive start
    pub outside: f64,
    pub inside: f64,
    pub tire_bar: [f64; 4],
    pub climate_on: bool,
}

pub struct DriveTrace {
    pub samples: Vec<RawSample>,
    /// Σ step energies (kWh), exact.
    pub energy_kwh: f64,
    pub distance_km: f64,
    pub duration_s: f64,
    pub end_cabin: f64,
    pub end_tire_temp: f64,
    pub step_count: usize,
    pub max_accel: f64,
    pub max_decel: f64,
    pub speed_factor: f64,
}

struct Step {
    t0: f64,
    dt: f64,
    s0: f64,
    s1: f64,
    p_kw: f64,
    v0: f64,
    v1: f64,
}

fn road_cap(v_osrm: f64) -> f64 {
    if v_osrm >= 100.0 {
        132.0
    } else if v_osrm >= 80.0 {
        (v_osrm * 1.22).min(125.0)
    } else {
        (v_osrm * 1.3).min(95.0)
    }
}

pub fn simulate(route: &Route, p: &DriveParams, rng: &mut Rng) -> DriveTrace {
    let veh = p.veh;
    let g = grid(route);
    let n = g.len();
    let rush = p.weekday && ((7.0..9.5).contains(&p.local_hour) || (16.0..19.0).contains(&p.local_hour));
    let hw_traffic = if rush { rng.range(0.45, 0.85) } else if rng.chance(0.08) { rng.range(0.6, 0.9) } else { 1.0 };
    let city_traffic = if rush { rng.range(0.8, 0.95) } else { rng.range(0.93, 1.0) };
    let factor = rng.range(1.05, 1.12);
    let a_max = rng.range(2.3, 2.9);
    let b_max = rng.range(2.2, 2.9);
    let a_lat = rng.range(2.6, 3.4);

    // ---- speed limits (m/s)
    let mut vlim = vec![0.0f64; n];
    let mut noise = 0.0f64;
    let mut dwell = vec![0.0f64; n];
    let headings: Vec<f64> = (0..n.saturating_sub(1)).map(|i| bearing(g[i].lat, g[i].lon, g[i + 1].lat, g[i + 1].lon)).collect();
    for i in 0..n {
        if i % 10 == 0 {
            noise = 0.7 * noise + rng.normal(0.0, 0.035 * (1.0f64 - 0.49).sqrt());
        }
        let vo = g[i].v_osrm;
        let traffic = if vo >= 80.0 { hw_traffic } else { city_traffic };
        // OSRM's motorway speeds sit well under the 70–75 mph limits; this driver does ~80 mph
        let hw_boost = if vo >= 90.0 { 1.07 } else { 1.0 };
        let mut v = (vo * factor * hw_boost * (1.0 + noise.clamp(-0.08, 0.08)) * traffic).min(road_cap(vo));
        // curvature over ±2 steps
        if i >= 2 && i + 2 < headings.len() {
            let d = angle_diff(headings[i - 2], headings[i + 1]);
            let k = d / (3.0 * DS);
            if k > 1e-4 {
                v = v.min((a_lat / k).sqrt() * 3.6);
            }
            if d > 0.87 && vo < 70.0 && rng.chance(0.4) {
                vlim[i] = 0.0;
                dwell[i] = if rng.chance(0.3) { rng.range(1.0, 4.0) } else { rng.range(5.0, 45.0) };
                continue;
            }
        }
        if vo < 65.0 && rng.chance(0.3 * DS / 1000.0) {
            vlim[i] = 0.0;
            dwell[i] = rng.range(4.0, 55.0);
            continue;
        }
        // parking lots at both ends
        let s_end = g[n - 1].s - g[i].s;
        if g[i].s < 40.0 || s_end < 40.0 {
            v = v.min(15.0);
        }
        vlim[i] = (v / 3.6).max(1.5);
    }
    vlim[0] = 0.0;
    vlim[n - 1] = 0.0;

    // ---- forward / backward passes
    let m = veh.curb_mass_kg + p.extra_mass_kg;
    let p_comfort = 120_000.0; // W: spirited but not launch-mode
    let mut v = vlim.clone();
    for i in 0..n - 1 {
        let ds = g[i + 1].s - g[i].s;
        let a = a_max.min(p_comfort / (m * v[i].max(1.0)));
        v[i + 1] = v[i + 1].min((v[i] * v[i] + 2.0 * a * ds).sqrt());
    }
    for i in (0..n - 1).rev() {
        let ds = g[i + 1].s - g[i].s;
        v[i] = v[i].min((v[i + 1] * v[i + 1] + 2.0 * b_max * ds).sqrt());
    }

    // ---- integrate
    let rho_at = |tc: f64| 101_325.0 / (287.05 * (tc + 273.15));
    let cda = veh.cd * veh.frontal_area_m2;
    let mut t = p.start_unix as f64;
    let mut cabin = p.cabin_start;
    let mut tire_t = (p.temp_at)(p.start_unix);
    let mut steps: Vec<Step> = Vec::with_capacity(n + 64);
    let mut energy = 0.0;
    let electronics = 0.25;
    let mut max_a: f64 = 0.0;
    let mut max_d: f64 = 0.0;
    let mut soc = p.soc_start;
    let _ = &mut soc;
    let mut cabin_at: Vec<(f64, f64, f64, bool)> = vec![]; // (t, cabin, tire temp, climate on)
    let hvac = |cabin: &mut f64, t_out: f64, dt: f64| -> (f64, bool) {
        let set = p.setpoint;
        let (pw, on) = if *cabin > set + 0.5 || t_out > 24.0 {
            (0.35 + 0.085 * (t_out - 20.0).max(0.0) + 0.16 * (*cabin - set).max(0.0), true)
        } else if *cabin < set - 0.5 || t_out < 15.0 {
            (0.3 + 0.10 * (18.0 - t_out).max(0.0) + 0.22 * (set - *cabin).max(0.0), true)
        } else {
            (0.15, true)
        };
        *cabin += (set - *cabin) * (dt / 240.0).min(1.0);
        (pw.min(6.0), on)
    };
    for i in 0..n {
        let t_out = (p.temp_at)(t as i64);
        if dwell[i] > 0.0 && i > 0 && i < n - 1 {
            let dt = dwell[i];
            let (ph, on) = hvac(&mut cabin, t_out, dt);
            let pk = electronics + ph;
            steps.push(Step { t0: t, dt, s0: g[i].s, s1: g[i].s, p_kw: pk, v0: 0.0, v1: 0.0 });
            energy += pk * dt / 3600.0;
            t += dt;
            cabin_at.push((t, cabin, tire_t, on));
        }
        if i == n - 1 {
            break;
        }
        let ds = g[i + 1].s - g[i].s;
        if ds <= 0.0 {
            continue;
        }
        let (v0, v1) = (v[i], v[i + 1]);
        let vavg = ((v0 + v1) / 2.0).max(0.3);
        let dt = ds / vavg;
        let a = (v1 * v1 - v0 * v0) / (2.0 * ds);
        max_a = max_a.max(a);
        max_d = max_d.max(-a);
        let grade = ((g[i + 1].elev - g[i].elev) / ds).clamp(-0.15, 0.15);
        let th = grade.atan();
        let f = 1.05 * m * a + m * G * (veh.crr * th.cos() + th.sin()) + 0.5 * rho_at(t_out) * cda * vavg * vavg;
        let p_wheel = f * vavg / 1000.0; // kW
        let (ph, on) = hvac(&mut cabin, t_out, dt);
        let regen_cap = veh.max_regen_kw
            * if soc > 0.9 { (1.0 - (soc - 0.9) / 0.1 * 0.7).max(0.3) } else { 1.0 }
            * if t_out < 5.0 { 0.6 } else { 1.0 };
        let drive_kw = if p_wheel >= 0.0 {
            p_wheel / veh.drivetrain_eff + 0.35
        } else {
            (p_wheel * veh.regen_eff).max(-regen_cap) + 0.2
        };
        let pk = drive_kw + electronics + ph;
        steps.push(Step { t0: t, dt, s0: g[i].s, s1: g[i + 1].s, p_kw: pk, v0, v1 });
        energy += pk * dt / 3600.0;
        soc -= pk * dt / 3600.0 / p.capacity_kwh;
        // tyres warm towards ambient + 8..18 °C depending on speed
        let target = t_out + 8.0 + 10.0 * (vavg / 33.0).min(1.0);
        tire_t += (target - tire_t) * (dt / 600.0).min(1.0);
        t += dt;
        cabin_at.push((t, cabin, tire_t, on));
    }
    // Whole-second end time: the car sits for the fraction (electronics only).
    let frac = t.ceil() - t;
    if frac > 0.0 {
        let pk = electronics + 0.15;
        let n_last = g[n - 1].s;
        steps.push(Step { t0: t, dt: frac, s0: n_last, s1: n_last, p_kw: pk, v0: 0.0, v1: 0.0 });
        energy += pk * frac / 3600.0;
        t += frac;
    }
    let duration = t - p.start_unix as f64;
    let dist_km = g[n - 1].s / 1000.0;

    // ---- sample every ~5 s (4–6 s jitter) from step boundaries
    let end_t = t;
    let mut samples = vec![];
    let mut si = 0usize; // step index
    let mut e_cum = 0.0; // energy at steps[si].t0
    let mut ci = 0usize;
    let mut last_t = p.start_unix as f64;
    let mut last_e = 0.0;
    let mut ts = p.start_unix as f64;
    loop {
        let at_end = ts >= end_t - 0.5;
        let tq = if at_end { end_t } else { ts };
        while si < steps.len() && steps[si].t0 + steps[si].dt <= tq {
            e_cum += steps[si].p_kw * steps[si].dt / 3600.0;
            si += 1;
        }
        let (s_pos, v_now, e_now) = if si < steps.len() {
            let st = &steps[si];
            let f = ((tq - st.t0) / st.dt).clamp(0.0, 1.0);
            // constant acceleration within a step
            let a = if st.dt > 0.0 { (st.v1 - st.v0) / st.dt } else { 0.0 };
            let el = f * st.dt;
            let s_lin = st.s0 + st.v0 * el + 0.5 * a * el * el;
            let s_pos = s_lin.clamp(st.s0.min(st.s1), st.s0.max(st.s1));
            (s_pos, st.v0 + a * el, e_cum + st.p_kw * el / 3600.0)
        } else {
            (g[n - 1].s, 0.0, e_cum)
        };
        // locate on grid
        let gi = match g.binary_search_by(|x| x.s.total_cmp(&s_pos)) {
            Ok(k) => k,
            Err(k) => k.saturating_sub(1),
        }
        .min(n - 2);
        let (ga, gb) = (g[gi], g[gi + 1]);
        let fr = if gb.s > ga.s { ((s_pos - ga.s) / (gb.s - ga.s)).clamp(0.0, 1.0) } else { 0.0 };
        while ci + 1 < cabin_at.len() && cabin_at[ci + 1].0 <= tq {
            ci += 1;
        }
        let (cab, tire, on) = if cabin_at.is_empty() { (cabin, tire_t, true) } else { (cabin_at[ci].1, cabin_at[ci].2, cabin_at[ci].3) };
        let dtp = tq - last_t;
        let p_mean = if dtp > 0.0 { (e_now - last_e) * 3600.0 / dtp } else { steps.first().map_or(0.0, |s| s.p_kw) };
        let cold = p.tire_cold_bar;
        let hot = cold * (tire + 273.15) / 293.15;
        samples.push(RawSample {
            t: tq,
            lat: ga.lat + (gb.lat - ga.lat) * fr,
            lon: ga.lon + (gb.lon - ga.lon) * fr,
            v_kmh: v_now.max(0.0) * 3.6,
            p_kw: p_mean,
            elev: ga.elev + (gb.elev - ga.elev) * fr,
            dist_km: s_pos / 1000.0,
            energy_kwh: e_now,
            outside: (p.temp_at)(tq as i64),
            inside: cab,
            tire_bar: [hot, hot + 0.01, hot + 0.03, hot + 0.02],
            climate_on: on,
        });
        last_t = tq;
        last_e = e_now;
        if at_end {
            break;
        }
        ts += SAMPLE_S + rng.int(-1, 1) as f64;
        if ts > end_t - 2.0 {
            ts = end_t;
        }
    }
    // Snap the final sample exactly onto the totals.
    if let Some(l) = samples.last_mut() {
        l.energy_kwh = energy;
        l.dist_km = dist_km;
    }
    DriveTrace {
        samples,
        energy_kwh: energy,
        distance_km: dist_km,
        duration_s: duration,
        end_cabin: cabin,
        end_tire_temp: tire_t,
        step_count: steps.len(),
        max_accel: max_a,
        max_decel: max_d,
        speed_factor: factor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::RoutePt;

    pub fn straight_route(km: f64, kmh: f64) -> Route {
        let n = (km * 10.0) as usize;
        let pts: Vec<RoutePt> = (0..=n).map(|i| RoutePt { lat: 30.0 + i as f64 * 0.0009, lon: -97.7, elev: 150.0 }).collect();
        Route {
            id: "t".into(),
            from: "a".into(),
            to: "b".into(),
            speed_kmh: vec![kmh; n],
            distance_km: km,
            duration_s: km / kmh * 3600.0,
            pts,
            reversed: false,
        }
    }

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
            sc_curve: vec![(0.0, 170.0), (20.0, 250.0), (100.0, 10.0)],
        }
    }

    #[test]
    fn highway_energy_plausible_and_sample_integral_matches() {
        let v = veh();
        let r = straight_route(30.0, 105.0);
        let temp = |_t: i64| 22.0;
        let p = DriveParams {
            veh: &v,
            start_unix: 1_767_000_000,
            local_hour: 12.0,
            weekday: false,
            temp_at: &temp,
            cabin_start: 22.0,
            setpoint: 21.0,
            soc_start: 0.8,
            capacity_kwh: 71.0,
            extra_mass_kg: 80.0,
            tire_cold_bar: 2.9,
        };
        let tr = simulate(&r, &p, &mut Rng::new(1));
        let wh_km = tr.energy_kwh * 1000.0 / tr.distance_km;
        assert!((120.0..220.0).contains(&wh_km), "{wh_km}");
        // trapezoid over samples ~= exact (samples carry interval means)
        let s: f64 = tr.samples.windows(2).map(|w| w[1].p_kw * (w[1].t - w[0].t) / 3600.0).sum();
        assert!((s - tr.energy_kwh).abs() < 1e-6, "{s} vs {}", tr.energy_kwh);
        assert!(tr.max_accel <= MAX_ACCEL && tr.max_decel <= MAX_DECEL);
        assert!(tr.samples.iter().all(|x| x.v_kmh < 140.0));
    }
}
