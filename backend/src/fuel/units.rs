//! Fuel unit conversions (US gallons, miles, litres, kilometres).

/// Litres per US gallon (exact).
pub const L_PER_US_GAL: f64 = 3.785_411_784;
/// Kilometres per mile (exact).
pub const KM_PER_MI: f64 = 1.609_344;
/// `L/100 km = MPG_FACTOR / MPG` (100 × L/gal ÷ km/mi).
pub const MPG_FACTOR: f64 = 100.0 * L_PER_US_GAL / KM_PER_MI;

/// Tank-to-wheel CO₂ of gasoline, kg per litre (European figure, used with km units).
pub const GASOLINE_KG_CO2_PER_L: f64 = 2.31;
/// Tank-to-wheel CO₂ of gasoline, kg per US gallon (US EPA: 8,887 g, used with mile units).
pub const GASOLINE_KG_CO2_PER_US_GAL: f64 = 8.887;

pub fn mpg_to_l_per_100km(mpg: f64) -> f64 {
    if mpg > 0.0 { MPG_FACTOR / mpg } else { f64::INFINITY }
}

pub fn l_per_100km_to_mpg(l: f64) -> f64 {
    if l > 0.0 { MPG_FACTOR / l } else { f64::INFINITY }
}

pub fn per_gal_to_per_l(p: f64) -> f64 {
    p / L_PER_US_GAL
}

pub fn per_l_to_per_gal(p: f64) -> f64 {
    p * L_PER_US_GAL
}

/// kg CO₂ per litre for the unit system TeslaMate uses (`"mi"` → US EPA gallon figure).
pub fn co2_kg_per_l(unit_of_length: &str) -> f64 {
    if unit_of_length == "mi" { GASOLINE_KG_CO2_PER_US_GAL / L_PER_US_GAL } else { GASOLINE_KG_CO2_PER_L }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() < eps
    }

    #[test]
    fn conversions() {
        assert!(close(MPG_FACTOR, 235.2146, 1e-3));
        assert!(close(mpg_to_l_per_100km(21.0), 11.2007, 1e-3));
        assert!(close(l_per_100km_to_mpg(mpg_to_l_per_100km(33.3)), 33.3, 1e-9));
        assert!(close(per_gal_to_per_l(3.785_411_784), 1.0, 1e-12));
        assert!(close(per_l_to_per_gal(per_gal_to_per_l(3.5)), 3.5, 1e-12));
        assert!(mpg_to_l_per_100km(0.0).is_infinite());
        // 100 mi at 25 MPG = 4 gal; the same via litres.
        let litres = 100.0 * KM_PER_MI * mpg_to_l_per_100km(25.0) / 100.0;
        assert!(close(litres / L_PER_US_GAL, 4.0, 1e-9));
        assert!(close(co2_kg_per_l("km"), 2.31, 1e-12));
        assert!(close(co2_kg_per_l("mi") * L_PER_US_GAL, 8.887, 1e-9));
    }
}
