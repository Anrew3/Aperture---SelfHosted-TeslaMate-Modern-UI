//! Small geodesy helpers (same haversine radius as backend/src/geo.rs).

pub const EARTH_R_KM: f64 = 6371.0088;

pub fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = (lat2 - lat1).to_radians();
    let dl = (lon2 - lon1).to_radians();
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * EARTH_R_KM * a.sqrt().min(1.0).asin()
}

/// Initial bearing in radians (0 = north, clockwise).
pub fn bearing(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dl = (lon2 - lon1).to_radians();
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    y.atan2(x)
}

/// Absolute difference of two angles in radians, in [0, π].
pub fn angle_diff(a: f64, b: f64) -> f64 {
    let mut d = (a - b).abs() % (2.0 * std::f64::consts::PI);
    if d > std::f64::consts::PI {
        d = 2.0 * std::f64::consts::PI - d;
    }
    d
}

/// Google encoded polyline (precision 5) of (lat, lon) points.
pub fn encode_polyline(pts: &[(f64, f64)]) -> String {
    fn enc(mut v: i64, out: &mut String) {
        v = if v < 0 { !(v << 1) } else { v << 1 };
        while v >= 0x20 {
            out.push(char::from_u32(((0x20 | (v & 0x1f)) + 63) as u32).unwrap());
            v >>= 5;
        }
        out.push(char::from_u32((v + 63) as u32).unwrap());
    }
    let mut out = String::new();
    let (mut plat, mut plon) = (0i64, 0i64);
    for &(lat, lon) in pts {
        let (la, lo) = ((lat * 1e5).round() as i64, (lon * 1e5).round() as i64);
        enc(la - plat, &mut out);
        enc(lo - plon, &mut out);
        plat = la;
        plon = lo;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn polyline_reference() {
        // Example from Google's polyline documentation.
        let s = encode_polyline(&[(38.5, -120.2), (40.7, -120.95), (43.252, -126.453)]);
        assert_eq!(s, "_p~iF~ps|U_ulLnnqC_mqNvxq`@");
    }
    #[test]
    fn haversine_sane() {
        let d = haversine_km(30.2672, -97.7431, 29.4241, -98.4936);
        assert!((d - 118.0).abs() < 3.0, "{d}");
    }
}
