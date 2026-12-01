//! Geometry helpers.

pub const EARTH_RADIUS_KM: f64 = 6371.0088;

/// Great-circle distance in km.
pub fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = (lat2 - lat1).to_radians();
    let dl = (lon2 - lon1).to_radians();
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_KM * a.sqrt().min(1.0).asin()
}

/// Picks at most `max` evenly spaced items, always keeping the first and last.
pub fn downsample<T: Clone>(items: &[T], max: usize) -> Vec<T> {
    let n = items.len();
    if n <= max {
        return items.to_vec();
    }
    if max < 2 {
        return items.iter().take(max).cloned().collect();
    }
    let step = (n - 1) as f64 / (max - 1) as f64;
    (0..max).map(|i| items[((i as f64) * step).round() as usize].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haversine_known_distance() {
        // SF Ferry Building -> Golden Gate Bridge toll plaza ≈ 7.0 km
        let d = haversine_km(37.7955, -122.3937, 37.8077, -122.4750);
        assert!((d - 7.25).abs() < 0.3, "{d}");
        assert_eq!(haversine_km(37.0, -122.0, 37.0, -122.0), 0.0);
    }

    #[test]
    fn downsample_bounds() {
        let v: Vec<u32> = (0..10_000).collect();
        let d = downsample(&v, 2000);
        assert_eq!(d.len(), 2000);
        assert_eq!(d[0], 0);
        assert_eq!(*d.last().unwrap(), 9_999);
        let small: Vec<u32> = (0..5).collect();
        assert_eq!(downsample(&small, 2000), small);
    }
}
