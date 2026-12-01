//! Station matching: bounding box around the session, haversine filter, ranking.

use super::model::Station;
use crate::geo::haversine_km;

/// Half-size of the search box (≈ ±400 m).
pub const SEARCH_HALF_M: f64 = 400.0;
/// Stations farther than this from the session are ignored.
pub const MAX_DISTANCE_M: f64 = 150.0;
/// Distances within the same bucket count as equal, so network/power can break the tie.
pub const DISTANCE_BUCKET_M: f64 = 30.0;
const M_PER_DEG_LAT: f64 = 111_320.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BBox {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

/// A box of ±`half_m` metres around a point (clamped at the poles).
pub fn bbox(lat: f64, lng: f64, half_m: f64) -> BBox {
    let dlat = half_m / M_PER_DEG_LAT;
    let cos = lat.to_radians().cos().abs().max(1e-6);
    let dlng = (half_m / (M_PER_DEG_LAT * cos)).min(180.0);
    BBox {
        south: (lat - dlat).max(-90.0),
        north: (lat + dlat).min(90.0),
        west: (lng - dlng).max(-180.0),
        east: (lng + dlng).min(180.0),
    }
}

/// Cache key for a search: the position rounded to ~100 m, so nearby sessions
/// share one `/stations` request. Searching ±400 m around the rounded point
/// still covers 150 m around the exact one.
pub fn search_key(lat: f64, lng: f64) -> (String, f64, f64) {
    let (rl, rg) = ((lat * 1000.0).round() / 1000.0, (lng * 1000.0).round() / 1000.0);
    (format!("{rl:.3},{rg:.3}"), rl, rg)
}

/// What we know about the session for ranking.
#[derive(Clone, Debug, Default)]
pub struct SessionHints {
    pub lat: f64,
    pub lng: f64,
    /// TeslaMate `fast_charger_brand` (most common in the session).
    pub brand: Option<String>,
    /// TeslaMate `fast_charger_type` (e.g. `Tesla`, `Combo`, `CHAdeMO`).
    pub charger_type: Option<String>,
    pub peak_kw: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub station: Station,
    pub distance_m: f64,
    pub network_match: bool,
    pub power_ok: bool,
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

pub fn is_tesla_network(s: &Station) -> bool {
    s.network.as_deref().is_some_and(|n| norm(n).starts_with("tesla"))
        || s.network_name.as_deref().is_some_and(|n| norm(n).starts_with("tesla"))
}

/// Does the station's network fit TeslaMate's brand/type for the session?
pub fn network_matches(s: &Station, h: &SessionHints) -> bool {
    let nets: Vec<String> = [s.network.as_deref(), s.network_name.as_deref()].into_iter().flatten().map(norm).filter(|n| !n.is_empty()).collect();
    if nets.is_empty() {
        return false;
    }
    if let Some(b) = h.brand.as_deref().map(norm).filter(|b| b.len() >= 3)
        && nets.iter().any(|n| n.contains(&b) || b.contains(n.as_str()))
    {
        return true;
    }
    // TeslaMate reports Superchargers as fast_charger_type "Tesla…".
    h.charger_type.as_deref().is_some_and(|t| norm(t).starts_with("tesla")) && is_tesla_network(s)
}

/// Connector type in DCFC Tracker terms, from TeslaMate's `fast_charger_type`.
pub fn connector_from_type(t: Option<&str>) -> Option<&'static str> {
    let t = norm(t?);
    if t.contains("chademo") {
        Some("CHAdeMO")
    } else if t.contains("combo") || t.contains("ccs") {
        Some("CCS")
    } else if t.starts_with("tesla") {
        Some("NACS")
    } else {
        None
    }
}

/// Keeps stations within [`MAX_DISTANCE_M`] and ranks them: distance (in
/// [`DISTANCE_BUCKET_M`] buckets), then network match, then `maxPowerKw ≥ peak`,
/// then exact distance.
pub fn rank(stations: Vec<Station>, h: &SessionHints) -> Vec<Candidate> {
    let mut c: Vec<Candidate> = stations
        .into_iter()
        .filter_map(|s| {
            let (lat, lng) = (s.lat?, s.lng?);
            let d = haversine_km(h.lat, h.lng, lat, lng) * 1000.0;
            if d.is_nan() || d > MAX_DISTANCE_M {
                return None;
            }
            let network_match = network_matches(&s, h);
            let power_ok = match (s.max_power_kw, h.peak_kw) {
                (Some(m), Some(p)) => m + 0.5 >= p,
                _ => false,
            };
            Some(Candidate { station: s, distance_m: d, network_match, power_ok })
        })
        .collect();
    c.sort_by(|a, b| {
        let bucket = |x: &Candidate| (x.distance_m / DISTANCE_BUCKET_M).floor() as i64;
        bucket(a)
            .cmp(&bucket(b))
            .then(b.network_match.cmp(&a.network_match))
            .then(b.power_ok.cmp(&a.power_ok))
            .then(a.distance_m.total_cmp(&b.distance_m))
    });
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAT: f64 = 37.7701;
    const LNG: f64 = -122.3870;

    fn st(id: &str, network: &str, dlat_m: f64, kw: f64) -> Station {
        Station {
            id: id.into(),
            name: format!("Station {id}"),
            network: Some(network.into()),
            lat: Some(LAT + dlat_m / M_PER_DEG_LAT),
            lng: Some(LNG),
            max_power_kw: Some(kw),
            ..Default::default()
        }
    }

    #[test]
    fn bbox_is_about_400m() {
        let b = bbox(LAT, LNG, SEARCH_HALF_M);
        let ns = haversine_km(b.south, LNG, b.north, LNG) * 1000.0;
        let ew = haversine_km(LAT, b.west, LAT, b.east) * 1000.0;
        assert!((ns - 800.0).abs() < 2.0, "{ns}");
        assert!((ew - 800.0).abs() < 2.0, "{ew}");
        assert!(b.south < LAT && LAT < b.north && b.west < LNG && LNG < b.east);
        let p = bbox(89.999, 0.0, SEARCH_HALF_M);
        assert_eq!(p.north, 90.0);
        assert!(p.west >= -180.0 && p.east <= 180.0);
    }

    #[test]
    fn search_key_rounds_and_covers() {
        let (k, rl, rg) = search_key(37.77049, -122.38751);
        assert_eq!(k, "37.770,-122.388");
        // the worst-case rounding offset (~70 m) + 150 m stays inside the 400 m box
        let off = haversine_km(37.77049, -122.38751, rl, rg) * 1000.0;
        assert!(off + MAX_DISTANCE_M < SEARCH_HALF_M);
    }

    #[test]
    fn filters_by_distance_and_ranks() {
        let h = SessionHints { lat: LAT, lng: LNG, brand: Some("Electrify America".into()), charger_type: Some("Combo".into()), peak_kw: Some(140.0) };
        let r = rank(
            vec![
                st("far", "Electrify America", 300.0, 350.0),
                st("near-other", "EVgo", 10.0, 100.0),
                st("near-ea", "Electrify America", 20.0, 150.0),
                st("mid-ea", "Electrify America", 120.0, 350.0),
                Station { id: "nolat".into(), ..Default::default() },
            ],
            &h,
        );
        let ids: Vec<&str> = r.iter().map(|c| c.station.id.as_str()).collect();
        assert_eq!(ids, vec!["near-ea", "near-other", "mid-ea"], "300 m and no-position dropped; same bucket → network first");
        assert!(r[0].network_match && r[0].power_ok);
        assert!(!r[1].network_match && !r[1].power_ok);
        assert!((r[0].distance_m - 20.0).abs() < 0.5);
    }

    #[test]
    fn power_breaks_ties_after_network() {
        let h = SessionHints { lat: LAT, lng: LNG, brand: None, charger_type: None, peak_kw: Some(200.0) };
        let r = rank(vec![st("slow", "EVgo", 5.0, 50.0), st("fast", "EVgo", 12.0, 350.0)], &h);
        assert_eq!(r[0].station.id, "fast");
        // different buckets: distance wins
        let r = rank(vec![st("slow", "EVgo", 5.0, 50.0), st("fast", "EVgo", 100.0, 350.0)], &h);
        assert_eq!(r[0].station.id, "slow");
    }

    #[test]
    fn tesla_type_matches_tesla_network() {
        let h = SessionHints { charger_type: Some("Tesla".into()), ..Default::default() };
        assert!(network_matches(&st("a", "Tesla", 0.0, 250.0), &h));
        assert!(!network_matches(&st("a", "Electrify America", 0.0, 250.0), &h));
        assert_eq!(connector_from_type(Some("Tesla")), Some("NACS"));
        assert_eq!(connector_from_type(Some("Combo")), Some("CCS"));
        assert_eq!(connector_from_type(Some("CHAdeMO")), Some("CHAdeMO"));
        assert_eq!(connector_from_type(Some("<invalid>")), None);
        assert_eq!(connector_from_type(None), None);
    }
}
