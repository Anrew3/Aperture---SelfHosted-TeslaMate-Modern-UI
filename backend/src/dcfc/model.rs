//! Wire types of the DCFC Tracker API v1 (<https://dcfctracker.com/developers>).
//! Only the fields Aperture uses; unknown fields and enum values are ignored.

use serde::{Deserialize, Deserializer, Serialize};

/// `null` → `Default` (lists may be null in some responses).
fn nd<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// `GET /stations` row (also `station` in the detail response).
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Station {
    pub id: String,
    #[serde(deserialize_with = "nd")]
    pub name: String,
    pub network: Option<String>,
    pub network_name: Option<String>,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    #[serde(deserialize_with = "nd")]
    pub connector_types: Vec<String>,
    pub max_power_kw: Option<f64>,
    /// Current public price, USD/kWh (0 = free, null = no per-kWh price).
    pub price_per_kwh: Option<f64>,
    pub member_price_per_kwh: Option<f64>,
    pub price_updated_at: Option<String>,
    pub url: Option<String>,
}

#[derive(Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Pagination {
    pub page: u32,
    pub limit: u32,
    pub total: u64,
    pub has_more: bool,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
pub struct StationList {
    #[serde(deserialize_with = "nd")]
    pub data: Vec<Station>,
    pub pagination: Pagination,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Window {
    /// Local `HH:MM`; `to` may be `"24:00"`.
    pub from: String,
    pub to: String,
    pub rate: Option<f64>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Track {
    /// `public` | `member` | `single`
    #[serde(rename = "type")]
    pub kind: String,
    pub flat_rate: Option<f64>,
    #[serde(deserialize_with = "nd")]
    pub schedule: Vec<Window>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Pricing {
    /// `kWh` (documented) or a per-minute unit (`minute`).
    #[serde(deserialize_with = "nd")]
    pub unit: String,
    #[serde(deserialize_with = "nd")]
    pub tracks: Vec<Track>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PriceSnapshot {
    pub price_per_kwh: Option<f64>,
    pub price_per_min: Option<f64>,
    pub session_fee: Option<f64>,
    #[serde(deserialize_with = "nd")]
    pub captured_at: String,
    /// `public` | `member`
    pub rate: Option<String>,
    /// `NACS` | `CCS` | `CHAdeMO` | null (all connectors)
    pub connector_type: Option<String>,
}

/// `GET /stations/{id}`.
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct StationDetail {
    pub station: Station,
    pub time_zone: Option<String>,
    pub pricing: Option<Pricing>,
    #[serde(deserialize_with = "nd")]
    pub price_history: Vec<PriceSnapshot>,
}

/// `GET /usage` (not counted against the quota).
#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub plan: String,
    pub limit: u64,
    pub used: u64,
    pub remaining: u64,
    pub resets_at: Option<String>,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
pub struct ErrorBody {
    pub error: ErrorInner,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
pub struct ErrorInner {
    pub code: String,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_documented_shapes() {
        let l: StationList = serde_json::from_str(
            r#"{"data":[{"id":"123456","name":"Demo","network":"Tesla","networkName":"Tesla","lat":37.77,"lng":-122.4,
               "connectorTypes":["NACS"],"maxPowerKw":250,"pricePerKwh":0.42,"unknownField":1}],
               "pagination":{"page":1,"limit":100,"total":1,"hasMore":false}}"#,
        )
        .unwrap();
        assert_eq!(l.data[0].id, "123456");
        assert_eq!(l.data[0].max_power_kw, Some(250.0));
        assert!(!l.pagination.has_more);
        let d: StationDetail = serde_json::from_str(
            r#"{"station":{"id":"1","name":"x"},"timeZone":"America/Chicago",
               "pricing":{"unit":"kWh","tracks":[{"type":"public","label":"Public","flatRate":null,
                 "schedule":[{"from":"16:00","to":"21:00","rate":0.56}]}],"note":"n"},
               "priceHistory":[{"pricePerKwh":0.5,"pricePerMin":null,"sessionFee":null,"capturedAt":"2026-01-01T00:00:00Z",
                 "source":"s","sourceType":"network","rate":"public","connectorType":null}],
               "statusHistory":[],"hardwareHistory":null,"site":null}"#,
        )
        .unwrap();
        assert_eq!(d.time_zone.as_deref(), Some("America/Chicago"));
        assert_eq!(d.pricing.unwrap().tracks[0].schedule[0].rate, Some(0.56));
        assert_eq!(d.price_history[0].price_per_kwh, Some(0.5));
        let u: Usage = serde_json::from_str(r#"{"plan":"pro","limit":3000,"used":42,"remaining":2958,"resetsAt":"2026-10-08T00:00:00.000Z"}"#).unwrap();
        assert_eq!(u.remaining, 2958);
    }
}
