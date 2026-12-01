//! Comparison vehicle classes for "Cost savings vs. gas".
//!
//! A Tesla's performance roughly matches the larger-engine (V6/V8) version of
//! its gas counterpart, so each class uses the combined EPA rating of three
//! larger-engine comparison models from fueleconomy.gov (checked 2026-11-30 on
//! `https://www.fueleconomy.gov/feg/bymodel/<year>_<Make>_<Model>.shtml`; the
//! fueleconomy.gov vehicle id is given for each). The class MPG is the median of
//! the three, and the fuel grade is the majority grade. Users can override the
//! class or enter their own MPG.

use serde::{Deserialize, Serialize};

use super::units::mpg_to_l_per_100km;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FuelGrade {
    Regular,
    Premium,
}

impl FuelGrade {
    pub fn as_str(self) -> &'static str {
        match self {
            FuelGrade::Regular => "regular",
            FuelGrade::Premium => "premium",
        }
    }
    /// EIA `product` facet code (weekly retail gasoline).
    pub fn eia_product(self) -> &'static str {
        match self {
            FuelGrade::Regular => "EPMR",
            FuelGrade::Premium => "EPMP",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClassId {
    MidsizeSedanV6,
    LargeLuxurySedanV8,
    MidsizeSuvV6,
    LargeSuvV8,
    FullsizePickupV8,
}

/// `VehicleClass` in docs/API.md.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, utoipa::ToSchema)]
pub struct VehicleClass {
    pub id: ClassId,
    pub label: &'static str,
    /// Combined EPA rating, miles per US gallon.
    pub mpg: f64,
    pub l_per_100km: f64,
    pub grade: FuelGrade,
    pub examples: &'static str,
    pub tesla_models: &'static [&'static str],
}

const fn class(
    id: ClassId,
    label: &'static str,
    mpg: f64,
    grade: FuelGrade,
    examples: &'static str,
    tesla_models: &'static [&'static str],
) -> VehicleClass {
    VehicleClass { id, label, mpg, l_per_100km: 0.0, grade, examples, tesla_models }
}

/// The curated classes. `l_per_100km` is filled in by [`all`].
const CLASSES: [VehicleClass; 5] = [
    // Midsize sedan, V6 (Model 3). Combined MPG / grade:
    //   2024 Toyota Camry 3.5L V6 FWD (id 47085): 26, regular
    //   2023 Nissan Maxima 3.5L V6 (id 45943): 24, premium
    //   2023 Kia Stinger 3.3L V6 twin-turbo AWD (id 45237): 20, premium
    //   → median 24 MPG, premium.
    class(ClassId::MidsizeSedanV6, "Midsize sedan (V6)", 24.0, FuelGrade::Premium, "Toyota Camry V6, Nissan Maxima, Kia Stinger V6", &["Model 3"]),
    // Large luxury sedan, V8 (Model S):
    //   2024 Mercedes-Benz S580 4MATIC 4.0L V8 (id 47248): 21, premium
    //   2024 BMW 760i xDrive 4.4L V8 (id 46801): 20, premium
    //   2024 Audi S8 4.0L V8 (id 47095): 18, premium
    //   → median 20 MPG, premium.
    class(ClassId::LargeLuxurySedanV8, "Large luxury sedan (V8)", 20.0, FuelGrade::Premium, "Mercedes S 580, BMW 760i, Audi S8", &["Model S"]),
    // Midsize SUV, V6 (Model Y):
    //   2024 Jeep Grand Cherokee 4WD 3.6L V6 (id 47191): 22, regular
    //   2024 Ford Explorer AWD 3.0L V6 twin-turbo (ST engine; id 47679): 20, regular
    //   2024 Kia Telluride AWD 3.8L V6 (id 46729): 20, regular
    //   → median 20 MPG, regular.
    class(ClassId::MidsizeSuvV6, "Midsize SUV (V6)", 20.0, FuelGrade::Regular, "Jeep Grand Cherokee V6, Ford Explorer 3.0 V6, Kia Telluride V6", &["Model Y"]),
    // Large SUV, V8 (Model X):
    //   2024 Cadillac Escalade 4WD 6.2L V8 (id 47415): 16, premium
    //   2024 Mercedes-Benz GLS580 4MATIC 4.0L V8 (id 46902): 16, premium
    //   2024 Chevrolet Tahoe 4WD 5.3L V8 (id 47417): 17, regular
    //   → median 16 MPG, premium.
    class(ClassId::LargeSuvV8, "Large SUV (V8)", 16.0, FuelGrade::Premium, "Cadillac Escalade, Mercedes GLS 580, Chevrolet Tahoe V8", &["Model X"]),
    // Full-size pickup, V8 (Cybertruck):
    //   2024 Ford F-150 Pickup 4WD 5.0L V8 (id 47614): 19, regular
    //   2024 Ram 1500 4WD 5.7L V8 (id 46854): 19, midgrade
    //   2024 Chevrolet Silverado 4WD 5.3L V8 (id 46823): 17, regular
    //   → median 19 MPG, regular.
    class(ClassId::FullsizePickupV8, "Full-size pickup (V8)", 19.0, FuelGrade::Regular, "Ford F-150 5.0 V8, Ram 1500 5.7 V8, Chevrolet Silverado 5.3 V8", &["Cybertruck"]),
];

/// All classes, with `l_per_100km` derived from `mpg` (rounded to 0.1).
pub fn all() -> Vec<VehicleClass> {
    CLASSES.iter().map(|c| VehicleClass { l_per_100km: (mpg_to_l_per_100km(c.mpg) * 10.0).round() / 10.0, ..*c }).collect()
}

pub fn get(id: ClassId) -> VehicleClass {
    all().into_iter().find(|c| c.id == id).unwrap_or_else(|| all()[0])
}

/// Picks the class for a TeslaMate `cars.model` value ("3", "S", "X", "Y", "Cybertruck"/"CT", or a
/// "Model Y"-style name). Unknown or missing models fall back to the midsize sedan.
pub fn auto_select(model: Option<&str>) -> ClassId {
    let m = model.unwrap_or("").trim().to_ascii_lowercase();
    let m = m.strip_prefix("model").map(str::trim).unwrap_or(&m);
    match m {
        "3" => ClassId::MidsizeSedanV6,
        "s" => ClassId::LargeLuxurySedanV8,
        "y" => ClassId::MidsizeSuvV6,
        "x" => ClassId::LargeSuvV8,
        "ct" | "cybertruck" | "cyber truck" => ClassId::FullsizePickupV8,
        _ => ClassId::MidsizeSedanV6,
    }
}

/// Picks the class from the vehicle profile (`vehicle::profile`): the VIN model code
/// (`S` | `3` | `X` | `Y` | `C`) sizes the class, else its body class (`sedan` | `suv` |
/// `pickup`) picks the midsize/full-size class, else TeslaMate `cars.model` decides.
pub fn auto_select_profile(model_code: Option<&str>, body_class: Option<&str>, cars_model: Option<&str>) -> ClassId {
    match model_code.map(|c| c.trim().to_ascii_uppercase()).as_deref() {
        Some("3") => return ClassId::MidsizeSedanV6,
        Some("S") => return ClassId::LargeLuxurySedanV8,
        Some("Y") => return ClassId::MidsizeSuvV6,
        Some("X") => return ClassId::LargeSuvV8,
        Some("C") => return ClassId::FullsizePickupV8,
        _ => {}
    }
    let from_model = auto_select(cars_model);
    match body_class.map(|c| c.trim().to_ascii_lowercase()).as_deref() {
        // The body class alone can't tell 3 from S or Y from X: keep a cars.model match of the same body.
        Some("sedan") if matches!(from_model, ClassId::MidsizeSedanV6 | ClassId::LargeLuxurySedanV8) => from_model,
        Some("sedan") => ClassId::MidsizeSedanV6,
        Some("suv") if matches!(from_model, ClassId::MidsizeSuvV6 | ClassId::LargeSuvV8) => from_model,
        Some("suv") => ClassId::MidsizeSuvV6,
        Some("pickup" | "truck") => ClassId::FullsizePickupV8,
        _ => from_model,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_selection_from_profile() {
        assert_eq!(auto_select_profile(Some("Y"), Some("suv"), Some("3")), ClassId::MidsizeSuvV6, "VIN model code wins");
        assert_eq!(auto_select_profile(Some("x"), None, None), ClassId::LargeSuvV8);
        assert_eq!(auto_select_profile(Some("C"), Some("pickup"), None), ClassId::FullsizePickupV8);
        assert_eq!(auto_select_profile(None, Some("pickup"), None), ClassId::FullsizePickupV8);
        assert_eq!(auto_select_profile(None, Some("suv"), None), ClassId::MidsizeSuvV6);
        assert_eq!(auto_select_profile(None, Some("suv"), Some("X")), ClassId::LargeSuvV8);
        assert_eq!(auto_select_profile(None, Some("sedan"), Some("S")), ClassId::LargeLuxurySedanV8);
        assert_eq!(auto_select_profile(None, Some("sedan"), Some("Y")), ClassId::MidsizeSedanV6, "the profile's body class wins over cars.model");
        assert_eq!(auto_select_profile(None, None, Some("Cybertruck")), ClassId::FullsizePickupV8, "cars.model fallback");
        assert_eq!(auto_select_profile(None, Some("roadster"), None), ClassId::MidsizeSedanV6);
    }

    #[test]
    fn auto_selection() {
        assert_eq!(auto_select(Some("3")), ClassId::MidsizeSedanV6);
        assert_eq!(auto_select(Some("S")), ClassId::LargeLuxurySedanV8);
        assert_eq!(auto_select(Some("Y")), ClassId::MidsizeSuvV6);
        assert_eq!(auto_select(Some("X")), ClassId::LargeSuvV8);
        assert_eq!(auto_select(Some("Cybertruck")), ClassId::FullsizePickupV8);
        assert_eq!(auto_select(Some("CT")), ClassId::FullsizePickupV8);
        assert_eq!(auto_select(Some("Model Y")), ClassId::MidsizeSuvV6);
        assert_eq!(auto_select(Some(" model x ")), ClassId::LargeSuvV8);
        assert_eq!(auto_select(Some("Roadster")), ClassId::MidsizeSedanV6);
        assert_eq!(auto_select(None), ClassId::MidsizeSedanV6);
    }

    #[test]
    fn classes_are_consistent() {
        let all = all();
        assert_eq!(all.len(), 5);
        let suv = get(ClassId::MidsizeSuvV6);
        assert_eq!((suv.label, suv.mpg, suv.grade), ("Midsize SUV (V6)", 20.0, FuelGrade::Regular));
        assert_eq!(suv.l_per_100km, 11.8);
        assert_eq!(get(ClassId::LargeSuvV8).grade, FuelGrade::Premium);
        for c in &all {
            assert!(c.mpg >= 10.0 && c.mpg <= 40.0, "{c:?}");
            assert!(!c.tesla_models.is_empty());
            assert_eq!(auto_select(Some(c.tesla_models[0])), c.id);
        }
        assert_eq!(serde_json::to_value(ClassId::FullsizePickupV8).unwrap(), "fullsize_pickup_v8");
    }
}
