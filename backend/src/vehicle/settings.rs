//! `VehicleSettings` (`aperture.settings` key `vehicle`) and the per-car delivery-date
//! override (key `vehicle:{car_id}`).

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    egress::{self, Purpose},
    settings::KvStore,
};

const KEY: &str = "vehicle";

/// Both NHTSA lookups are off by default (they send data to a public US government API).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, utoipa::ToSchema)]
pub struct VehicleSettings {
    /// "Decode VIN with NHTSA" (sends the VIN to vpic.nhtsa.dot.gov).
    #[serde(default)]
    pub nhtsa_vin_decode: bool,
    /// "Check recalls" (sends make, model and year to api.nhtsa.gov).
    #[serde(default)]
    pub nhtsa_recalls: bool,
}

#[derive(Deserialize, Debug, Default, Clone, Copy, utoipa::ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
pub struct VehicleSettingsPatch {
    #[garde(skip)]
    pub nhtsa_vin_decode: Option<bool>,
    #[garde(skip)]
    pub nhtsa_recalls: Option<bool>,
}

impl VehicleSettings {
    /// Reads the settings (no side effects).
    pub async fn load(kv: &KvStore) -> Self {
        kv.get(KEY).await.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    /// Loads the settings and points the egress guard at them (startup and before every NHTSA use).
    pub async fn load_synced(kv: &KvStore) -> Self {
        let s = Self::load(kv).await;
        s.sync_egress();
        s
    }

    /// Saves the settings and updates the egress guard.
    pub async fn save(&self, kv: &KvStore) {
        kv.put(KEY, serde_json::to_value(self).unwrap_or(Value::Null)).await;
        self.sync_egress();
    }

    pub fn apply(&mut self, p: &VehicleSettingsPatch) {
        if let Some(v) = p.nhtsa_vin_decode {
            self.nhtsa_vin_decode = v;
        }
        if let Some(v) = p.nhtsa_recalls {
            self.nhtsa_recalls = v;
        }
    }

    /// NHTSA clients can only be built (and only send) while their toggle is on.
    pub fn sync_egress(&self) {
        egress::set_public_data_enabled(Purpose::NhtsaVpic, self.nhtsa_vin_decode);
        egress::set_public_data_enabled(Purpose::NhtsaRecalls, self.nhtsa_recalls);
    }
}

fn car_key(car_id: i64) -> String {
    format!("{KEY}:{car_id}")
}

/// The owner's delivery date for a car (warranty start), if set.
pub async fn delivery_override(kv: &KvStore, car_id: i64) -> Option<NaiveDate> {
    kv.get(&car_key(car_id)).await?.get("delivery_date")?.as_str().and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
}

pub async fn set_delivery_override(kv: &KvStore, car_id: i64, d: Option<NaiveDate>) {
    kv.put(&car_key(car_id), json!({ "delivery_date": d.map(|d| d.format("%Y-%m-%d").to_string()) })).await;
}

/// `"YYYY-MM-DD"` between 2008-01-01 and today + 1 day.
pub fn parse_delivery_date(s: &str, today: NaiveDate) -> Result<NaiveDate, String> {
    let d = NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| "delivery_date must be YYYY-MM-DD".to_string())?;
    let min = NaiveDate::from_ymd_opt(2008, 1, 1).expect("valid date");
    if d < min || d > today + chrono::Duration::days(1) {
        return Err("delivery_date must be between 2008-01-01 and today".into());
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn defaults_off_roundtrip_and_override() {
        let kv = KvStore::memory_only();
        assert_eq!(VehicleSettings::load(&kv).await, VehicleSettings::default());
        assert!(serde_json::from_str::<VehicleSettingsPatch>(r#"{"vin":"x"}"#).is_err());
        let p: VehicleSettingsPatch = serde_json::from_str(r#"{"nhtsa_recalls":true}"#).unwrap();
        let mut s = VehicleSettings::default();
        s.apply(&p);
        assert!(s.nhtsa_recalls && !s.nhtsa_vin_decode);
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        assert!(parse_delivery_date("2021-03-15", today).is_ok());
        assert!(parse_delivery_date("2030-01-01", today).is_err());
        assert!(parse_delivery_date("2007-12-31", today).is_err());
        assert!(parse_delivery_date("15.03.2021", today).is_err());
        assert_eq!(delivery_override(&kv, 4).await, None);
        set_delivery_override(&kv, 4, NaiveDate::from_ymd_opt(2021, 3, 15)).await;
        assert_eq!(delivery_override(&kv, 4).await, NaiveDate::from_ymd_opt(2021, 3, 15));
        set_delivery_override(&kv, 4, None).await;
        assert_eq!(delivery_override(&kv, 4).await, None);
    }
}
