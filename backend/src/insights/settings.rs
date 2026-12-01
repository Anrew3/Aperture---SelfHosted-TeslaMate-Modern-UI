//! `InsightSettings` in `aperture.settings` under key `insights`: trip grouping,
//! grid CO₂, and the "Cost savings vs. gas" comparison (vehicle class, fuel
//! price source, opt-in EIA fuel prices and ECB exchange rates).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    fuel::{classes::ClassId, eia::EiaArea},
    settings::KvStore,
};

const KEY: &str = "insights";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum VehicleMode {
    /// Class picked from TeslaMate `cars.model`.
    #[default]
    Auto,
    /// `vehicle_class`.
    Class,
    /// `petrol_l_per_100km`.
    Custom,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum GradeChoice {
    #[default]
    Auto,
    Regular,
    Premium,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PriceSource {
    /// "My price": `petrol_price_per_l`.
    #[default]
    Manual,
    /// Weekly EIA average (needs `eia_enabled`, a key and cached prices).
    Eia,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, utoipa::ToSchema)]
pub struct InsightSettings {
    /// Consecutive drives closer than this form one trip.
    pub trip_gap_hours: f64,
    /// A trip needs more than this distance, or a DC charge.
    pub trip_min_km: f64,
    /// Grid carbon intensity at the wall.
    pub grid_co2_g_per_kwh: f64,
    pub vehicle_mode: VehicleMode,
    pub vehicle_class: Option<ClassId>,
    /// Custom comparison consumption (`vehicle_mode = custom`).
    pub petrol_l_per_100km: f64,
    pub fuel_grade: GradeChoice,
    pub fuel_price_source: PriceSource,
    /// "My price" in the app currency per litre.
    pub petrol_price_per_l: f64,
    /// Opt-in egress to api.eia.gov.
    pub eia_enabled: bool,
    pub eia_area: EiaArea,
    /// Opt-in egress to www.ecb.europa.eu.
    pub ecb_enabled: bool,
}

impl Default for InsightSettings {
    fn default() -> Self {
        Self {
            trip_gap_hours: 4.0,
            trip_min_km: 150.0,
            grid_co2_g_per_kwh: 400.0,
            vehicle_mode: VehicleMode::Auto,
            vehicle_class: None,
            petrol_l_per_100km: 8.0,
            fuel_grade: GradeChoice::Auto,
            fuel_price_source: PriceSource::Manual,
            petrol_price_per_l: 1.8,
            eia_enabled: false,
            eia_area: EiaArea::Us,
            ecb_enabled: false,
        }
    }
}

#[derive(Deserialize, Debug, Default, Clone, Copy, utoipa::ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
pub struct InsightSettingsPatch {
    #[garde(range(min = 0.5, max = 48.0), custom(crate::api::rules::finite))]
    #[schema(minimum = 0.5, maximum = 48.0)]
    pub trip_gap_hours: Option<f64>,
    #[garde(range(min = 10.0, max = 5000.0), custom(crate::api::rules::finite))]
    #[schema(minimum = 10.0, maximum = 5000.0)]
    pub trip_min_km: Option<f64>,
    #[garde(range(min = 0.0, max = 2000.0), custom(crate::api::rules::finite))]
    #[schema(minimum = 0.0, maximum = 2000.0)]
    pub grid_co2_g_per_kwh: Option<f64>,
    #[garde(skip)]
    pub vehicle_mode: Option<VehicleMode>,
    #[garde(skip)]
    pub vehicle_class: Option<ClassId>,
    #[garde(range(min = 1.0, max = 40.0), custom(crate::api::rules::finite))]
    #[schema(minimum = 1.0, maximum = 40.0)]
    pub petrol_l_per_100km: Option<f64>,
    #[garde(skip)]
    pub fuel_grade: Option<GradeChoice>,
    #[garde(skip)]
    pub fuel_price_source: Option<PriceSource>,
    #[garde(range(min = 0.0, max = 20.0), custom(crate::api::rules::finite))]
    #[schema(minimum = 0.0, maximum = 20.0)]
    pub petrol_price_per_l: Option<f64>,
    #[garde(skip)]
    pub eia_enabled: Option<bool>,
    #[garde(skip)]
    pub eia_area: Option<EiaArea>,
    #[garde(skip)]
    pub ecb_enabled: Option<bool>,
}

fn check(name: &str, v: Option<f64>, lo: f64, hi: f64) -> Result<(), String> {
    match v {
        Some(x) if !x.is_finite() || x < lo || x > hi => Err(format!("{name} must be {lo}..{hi}")),
        _ => Ok(()),
    }
}

impl InsightSettings {
    /// Loads the settings. Callers that act on the EIA/ECB switches also call
    /// [`crate::fuel::sync_egress`] (startup, settings changes, each fuel sync).
    pub async fn load(kv: &KvStore) -> Self {
        let mut s = Self::default();
        if let Some(v) = kv.get(KEY).await
            && let Ok(p) = serde_json::from_value::<InsightSettingsPatch>(v)
            && p.validate().is_ok()
        {
            s.apply(&p);
        }
        s
    }

    pub async fn save(&self, kv: &KvStore) {
        kv.put(KEY, serde_json::to_value(self).unwrap_or(Value::Null)).await;
    }

    pub fn apply(&mut self, p: &InsightSettingsPatch) {
        macro_rules! set {
            ($($f:ident),*) => { $( if let Some(v) = p.$f { self.$f = v; } )* };
        }
        set!(
            trip_gap_hours,
            trip_min_km,
            grid_co2_g_per_kwh,
            vehicle_mode,
            petrol_l_per_100km,
            fuel_grade,
            fuel_price_source,
            petrol_price_per_l,
            eia_enabled,
            eia_area,
            ecb_enabled
        );
        if let Some(c) = p.vehicle_class {
            self.vehicle_class = Some(c);
        }
    }
}

impl InsightSettingsPatch {
    pub fn validate(&self) -> Result<(), String> {
        check("trip_gap_hours", self.trip_gap_hours, 0.5, 48.0)?;
        check("trip_min_km", self.trip_min_km, 10.0, 5000.0)?;
        check("grid_co2_g_per_kwh", self.grid_co2_g_per_kwh, 0.0, 2000.0)?;
        check("petrol_l_per_100km", self.petrol_l_per_100km, 1.0, 40.0)?;
        check("petrol_price_per_l", self.petrol_price_per_l, 0.0, 20.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn defaults_validation_roundtrip() {
        let kv = KvStore::memory_only();
        assert_eq!(InsightSettings::load(&kv).await, InsightSettings::default());
        let p: InsightSettingsPatch = serde_json::from_str(r#"{"trip_gap_hours":6,"petrol_price_per_l":2.1}"#).unwrap();
        p.validate().unwrap();
        let mut s = InsightSettings::load(&kv).await;
        s.apply(&p);
        s.save(&kv).await;
        let l = InsightSettings::load(&kv).await;
        assert_eq!(l.trip_gap_hours, 6.0);
        assert_eq!(l.petrol_price_per_l, 2.1);
        assert_eq!(l.trip_min_km, 150.0);
        for bad in [r#"{"trip_gap_hours":0.1}"#, r#"{"trip_min_km":1e9}"#, r#"{"grid_co2_g_per_kwh":-1}"#, r#"{"petrol_l_per_100km":0}"#] {
            let p: InsightSettingsPatch = serde_json::from_str(bad).unwrap();
            assert!(p.validate().is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<InsightSettingsPatch>(r#"{"nope":1}"#).is_err());
        for bad in [r#"{"vehicle_mode":"sometimes"}"#, r#"{"vehicle_class":"tank"}"#, r#"{"eia_area":"MARS"}"#, r#"{"fuel_price_source":"oracle"}"#] {
            assert!(serde_json::from_str::<InsightSettingsPatch>(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn fuel_fields_roundtrip() {
        let kv = KvStore::memory_only();
        let mut s = InsightSettings::default();
        let p: InsightSettingsPatch = serde_json::from_str(
            r#"{"vehicle_mode":"class","vehicle_class":"large_suv_v8","fuel_grade":"regular","fuel_price_source":"eia",
                "eia_area":"R50","petrol_l_per_100km":9.4}"#,
        )
        .unwrap();
        p.validate().unwrap();
        s.apply(&p);
        s.save(&kv).await;
        let l = InsightSettings::load(&kv).await;
        assert_eq!(l, s);
        assert_eq!(l.vehicle_class, Some(ClassId::LargeSuvV8));
        assert_eq!(l.eia_area, EiaArea::Padd5);
        let v = serde_json::to_value(l).unwrap();
        assert_eq!(v["vehicle_mode"], "class");
        assert_eq!(v["fuel_price_source"], "eia");
        assert_eq!(v["eia_area"], "R50");
        assert_eq!(v["fuel_grade"], "regular");
        // Settings saved by an older version (no fuel fields) still load.
        kv.put(KEY, serde_json::json!({"trip_gap_hours": 5, "trip_min_km": 150, "grid_co2_g_per_kwh": 300,
            "petrol_l_per_100km": 7, "petrol_price_per_l": 1.9}))
            .await;
        let old = InsightSettings::load(&kv).await;
        assert_eq!((old.trip_gap_hours, old.vehicle_mode, old.eia_enabled), (5.0, VehicleMode::Auto, false));
    }
}
