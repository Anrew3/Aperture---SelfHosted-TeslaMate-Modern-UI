//! Offline route heuristics: match a past drive between nearby endpoints, else
//! estimate from the straight line; past DC chargers near the straight line.

use std::collections::HashMap;

use crate::{geo::haversine_km, insights::median, time::Ts};

pub const DEFAULT_DETOUR: f64 = 1.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

impl LatLon {
    pub fn km_to(&self, o: &LatLon) -> f64 {
        haversine_km(self.lat, self.lon, o.lat, o.lon)
    }
}

/// A past drive's endpoints (with elevations where TeslaMate recorded them).
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoints {
    pub drive_id: i64,
    pub start_date: Ts,
    pub start: LatLon,
    pub end: LatLon,
    pub start_elevation: Option<f64>,
    pub end_elevation: Option<f64>,
    pub km: f64,
    pub minutes: Option<f64>,
    pub ascent_m: Option<f64>,
    pub descent_m: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RouteMatch {
    pub drive_id: i64,
    pub reversed: bool,
    pub matched: usize,
    pub distance_km: f64,
    /// For the requested direction (swapped when the best match was reversed).
    pub ascent_m: Option<f64>,
    pub descent_m: Option<f64>,
    pub speed_kmh: Option<f64>,
}

/// Endpoint tolerance: 5 % of the straight-line distance, 0.5..3 km.
pub fn match_radius_km(straight_km: f64) -> f64 {
    (straight_km * 0.05).clamp(0.5, 3.0)
}

/// Default average speed when no past drive matches.
pub fn default_speed_kmh(km: f64) -> f64 {
    if km < 10.0 {
        35.0
    } else if km < 40.0 {
        55.0
    } else {
        90.0
    }
}

/// Past drives from `origin` to `dest` (or back). See docs/API.md for the rule.
pub fn match_route(origin: LatLon, dest: LatLon, drives: &[Endpoints]) -> Option<RouteMatch> {
    let r = match_radius_km(origin.km_to(&dest));
    // (offset km, newest first tiebreak, reversed, drive)
    let mut hits: Vec<(f64, bool, &Endpoints)> = Vec::new();
    for d in drives.iter().filter(|d| d.km >= 1.0) {
        let fwd = (d.start.km_to(&origin), d.end.km_to(&dest));
        let rev = (d.start.km_to(&dest), d.end.km_to(&origin));
        if fwd.0 <= r && fwd.1 <= r {
            hits.push((fwd.0 + fwd.1, false, d));
        } else if rev.0 <= r && rev.1 <= r {
            hits.push((rev.0 + rev.1, true, d));
        }
    }
    if hits.is_empty() {
        return None;
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.2.start_date.cmp(&a.2.start_date)));
    let (_, reversed, best) = hits[0];
    let distance = median(&hits.iter().map(|h| h.2.km).collect::<Vec<_>>())?;
    let speeds: Vec<f64> = hits
        .iter()
        .filter_map(|h| h.2.minutes.filter(|m| *m > 0.0).map(|m| h.2.km / (m / 60.0)))
        .collect();
    let elev = hits.iter().find_map(|(_, rev, d)| match (d.ascent_m, d.descent_m) {
        (Some(a), Some(b)) => Some(if *rev { (b, a) } else { (a, b) }),
        _ => None,
    });
    Some(RouteMatch {
        drive_id: best.drive_id,
        reversed,
        matched: hits.len(),
        distance_km: distance,
        ascent_m: elev.map(|e| e.0),
        descent_m: elev.map(|e| e.1),
        speed_kmh: median(&speeds),
    })
}

/// Elevation of the known drive endpoint nearest to `p` (≤ 1 km).
pub fn endpoint_elevation(p: LatLon, drives: &[Endpoints]) -> Option<f64> {
    drives
        .iter()
        .flat_map(|d| [(d.start, d.start_elevation), (d.end, d.end_elevation)])
        .filter_map(|(q, e)| e.map(|e| (q.km_to(&p), e)))
        .filter(|(km, _)| *km <= 1.0)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
}

/// Along-track and cross-track km of `p` relative to the straight line
/// `a → b` (local equirectangular projection; fine for a few hundred km).
pub fn corridor(a: LatLon, b: LatLon, p: LatLon) -> (f64, f64) {
    let lat0 = ((a.lat + b.lat) / 2.0).to_radians();
    let k = 111.195; // km per degree of latitude
    let xy = |q: LatLon| ((q.lon - a.lon) * k * lat0.cos(), (q.lat - a.lat) * k);
    let (bx, by) = xy(b);
    let (px, py) = xy(p);
    let len2 = bx * bx + by * by;
    if len2 <= f64::EPSILON {
        return (0.0, (px * px + py * py).sqrt());
    }
    let t = (px * bx + py * by) / len2;
    let along = t * len2.sqrt();
    let tc = t.clamp(0.0, 1.0);
    let (dx, dy) = (px - tc * bx, py - tc * by);
    (along, (dx * dx + dy * dy).sqrt())
}

/// A DC charging session at a location.
#[derive(Clone, Debug, PartialEq)]
pub struct DcSession {
    pub name: String,
    pub geofence_id: Option<i64>,
    pub at: LatLon,
    pub start_date: Ts,
    pub power_kw: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, utoipa::ToSchema)]
pub struct PastCharger {
    pub name: String,
    pub geofence_id: Option<i64>,
    pub latitude: f64,
    pub longitude: f64,
    pub sessions: u32,
    pub last_used: Ts,
    pub max_power_kw: Option<f64>,
    pub along_km: f64,
    pub off_route_km: f64,
}

/// Past DC chargers near the straight line `a → b`, ordered along it (≤ `limit`).
pub fn chargers_near(a: LatLon, b: LatLon, sessions: &[DcSession], limit: usize) -> Vec<PastCharger> {
    let straight = a.km_to(&b);
    let max_off = (straight * 0.35).clamp(20.0, 80.0);
    let mut groups: HashMap<String, PastCharger> = HashMap::new();
    for s in sessions {
        let key = match s.geofence_id {
            Some(g) => format!("g{g}"),
            None => format!("p{}:{}", (s.at.lat / 0.005).round() as i64, (s.at.lon / 0.005).round() as i64),
        };
        let e = groups.entry(key).or_insert_with(|| PastCharger {
            name: s.name.clone(),
            geofence_id: s.geofence_id,
            latitude: s.at.lat,
            longitude: s.at.lon,
            sessions: 0,
            last_used: s.start_date,
            max_power_kw: None,
            along_km: 0.0,
            off_route_km: 0.0,
        });
        e.sessions += 1;
        if s.start_date > e.last_used {
            e.last_used = s.start_date;
        }
        if let Some(p) = s.power_kw {
            e.max_power_kw = Some(e.max_power_kw.map_or(p, |m: f64| m.max(p)));
        }
    }
    let mut out: Vec<PastCharger> = groups
        .into_values()
        .filter_map(|mut c| {
            let (along, off) = corridor(a, b, LatLon { lat: c.latitude, lon: c.longitude });
            c.along_km = (along * 10.0).round() / 10.0;
            c.off_route_km = (off * 10.0).round() / 10.0;
            (off <= max_off && along >= -10.0 && along <= straight + 10.0).then_some(c)
        })
        .collect();
    out.sort_by(|x, y| x.along_km.total_cmp(&y.along_km).then(x.name.cmp(&y.name)));
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: LatLon = LatLon { lat: 37.7793, lon: -122.4193 };
    const MONTEREY: LatLon = LatLon { lat: 36.6002, lon: -121.8947 };

    fn ts(s: &str) -> Ts {
        Ts(crate::time::parse_iso(s).unwrap())
    }

    fn ep(id: i64, start: LatLon, end: LatLon, km: f64, ascent: Option<f64>, descent: Option<f64>) -> Endpoints {
        Endpoints {
            drive_id: id,
            start_date: ts(&format!("2026-11-{:02}T10:00:00Z", id)),
            start,
            end,
            start_elevation: None,
            end_elevation: None,
            km,
            minutes: Some(km / 90.0 * 60.0),
            ascent_m: ascent,
            descent_m: descent,
        }
    }

    #[test]
    fn radius() {
        assert_eq!(match_radius_km(2.0), 0.5);
        assert_eq!(match_radius_km(30.0), 1.5);
        assert_eq!(match_radius_km(500.0), 3.0);
    }

    #[test]
    fn matches_forward_and_reverse() {
        let near_home = LatLon { lat: 37.7800, lon: -122.4200 }; // ~100 m away
        let drives = vec![
            ep(1, HOME, MONTEREY, 190.0, Some(300.0), Some(320.0)),
            ep(2, MONTEREY, HOME, 180.0, Some(330.0), Some(310.0)),
            ep(3, HOME, LatLon { lat: 37.0, lon: -121.6 }, 90.0, None, None),
            ep(4, HOME, MONTEREY, 0.5, None, None), // too short
        ];
        let m = match_route(near_home, MONTEREY, &drives).unwrap();
        assert_eq!(m.matched, 2);
        assert_eq!(m.drive_id, 2, "drive 2 starts exactly at Monterey/ends at home: smaller offset? both are 100 m; newest wins");
        assert!(m.reversed);
        assert_eq!(m.distance_km, 185.0);
        // reversed: drive 2's ascent 330 / descent 310 become descent / ascent
        assert_eq!((m.ascent_m, m.descent_m), (Some(310.0), Some(330.0)));
        assert!((m.speed_kmh.unwrap() - 90.0).abs() < 1e-9);

        // only the forward drive when it is the closer one
        let m = match_route(HOME, MONTEREY, &drives[..1]).unwrap();
        assert_eq!((m.drive_id, m.reversed, m.matched), (1, false, 1));
        // nothing near: no match
        assert!(match_route(HOME, LatLon { lat: 38.58, lon: -121.49 }, &drives).is_none());
    }

    #[test]
    fn closest_endpoints_win() {
        let a = LatLon { lat: 37.7793, lon: -122.4193 };
        let b = LatLon { lat: 37.7955, lon: -122.3937 };
        let off = LatLon { lat: 37.7990, lon: -122.3937 }; // ~390 m from b
        let drives = vec![ep(9, a, off, 3.0, None, None), ep(5, a, b, 2.8, None, None)];
        let m = match_route(a, b, &drives).unwrap();
        assert_eq!(m.drive_id, 5);
        assert_eq!(m.matched, 2);
        assert_eq!(m.distance_km, 2.9);
    }

    #[test]
    fn elevation_from_endpoints() {
        let mut d = ep(1, HOME, MONTEREY, 190.0, None, None);
        d.start_elevation = Some(40.0);
        d.end_elevation = Some(12.0);
        assert_eq!(endpoint_elevation(LatLon { lat: 37.7795, lon: -122.4195 }, std::slice::from_ref(&d)), Some(40.0));
        assert_eq!(endpoint_elevation(MONTEREY, std::slice::from_ref(&d)), Some(12.0));
        assert_eq!(endpoint_elevation(LatLon { lat: 38.0, lon: -122.0 }, &[d]), None);
    }

    #[test]
    fn corridor_geometry() {
        let a = LatLon { lat: 37.0, lon: -122.0 };
        let b = LatLon { lat: 38.0, lon: -122.0 }; // ~111 km north
        let (along, off) = corridor(a, b, LatLon { lat: 37.5, lon: -122.1 });
        assert!((along - 55.6).abs() < 0.5, "{along}");
        assert!((off - 8.8).abs() < 0.3, "{off}");
        let (along, _) = corridor(a, b, LatLon { lat: 36.9, lon: -122.0 });
        assert!(along < 0.0);
    }

    #[test]
    fn chargers_along_the_way() {
        let gilroy = LatLon { lat: 37.0058, lon: -121.5683 };
        let s = |name: &str, g: Option<i64>, at: LatLon, d: &str, p: f64| DcSession {
            name: name.into(),
            geofence_id: g,
            at,
            start_date: ts(d),
            power_kw: Some(p),
        };
        let sessions = vec![
            s("Gilroy", None, gilroy, "2026-11-14T10:10:00Z", 150.0),
            s("Gilroy", None, LatLon { lat: 37.0060, lon: -121.5685 }, "2026-11-20T10:10:00Z", 250.0),
            s("Sacramento", Some(7), LatLon { lat: 38.58, lon: -121.49 }, "2026-10-01T10:00:00Z", 150.0),
        ];
        let c = chargers_near(HOME, MONTEREY, &sessions, 5);
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!(c[0].name, "Gilroy");
        assert_eq!(c[0].sessions, 2);
        assert_eq!(c[0].max_power_kw, Some(250.0));
        assert_eq!(c[0].last_used, ts("2026-11-20T10:10:00Z"));
        assert!(c[0].along_km > 50.0 && c[0].along_km < 130.0, "{:?}", c[0]);
    }
}
