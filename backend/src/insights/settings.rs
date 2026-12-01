//! `InsightSettings` in `aperture.settings` under key `insights`. Static values
//! only: there is no external CO₂ or fuel-price API.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings::KvStore;

const KEY: &str = "insights";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct InsightSettings {
    /// Consecutive drives closer than this form one trip.
    pub trip_gap_hours: f64,
    /// A trip needs more than this distance, or a DC charge.
    pub trip_min_km: f64,
    /// Grid carbon intensity at the wall.
    pub grid_co2_g_per_kwh: f64,
    /// Comparison petrol car consumption.
    pub petrol_l_per_100km: f64,
    /// Petrol price in the app currency per litre.
    pub petrol_price_per_l: f64,
}

impl Default for InsightSettings {
    fn default() -> Self {
        Self { trip_gap_hours: 4.0, trip_min_km: 150.0, grid_co2_g_per_kwh: 400.0, petrol_l_per_100km: 8.0, petrol_price_per_l: 1.8 }
    }
}

#[derive(Deserialize, Debug, Default, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct InsightSettingsPatch {
    pub trip_gap_hours: Option<f64>,
    pub trip_min_km: Option<f64>,
    pub grid_co2_g_per_kwh: Option<f64>,
    pub petrol_l_per_100km: Option<f64>,
    pub petrol_price_per_l: Option<f64>,
}

fn check(name: &str, v: Option<f64>, lo: f64, hi: f64) -> Result<(), String> {
    match v {
        Some(x) if !x.is_finite() || x < lo || x > hi => Err(format!("{name} must be {lo}..{hi}")),
        _ => Ok(()),
    }
}

impl InsightSettings {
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
        if let Some(v) = p.trip_gap_hours {
            self.trip_gap_hours = v;
        }
        if let Some(v) = p.trip_min_km {
            self.trip_min_km = v;
        }
        if let Some(v) = p.grid_co2_g_per_kwh {
            self.grid_co2_g_per_kwh = v;
        }
        if let Some(v) = p.petrol_l_per_100km {
            self.petrol_l_per_100km = v;
        }
        if let Some(v) = p.petrol_price_per_l {
            self.petrol_price_per_l = v;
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
    }
}
