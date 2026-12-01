//! `TeslaFleetSettings` (`aperture.settings` key `fleet`) and the provider catalogue.
//! Saving (and loading at startup) points the egress guard at the selected provider.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    egress::{self, FleetProvider},
    secrets_file::{MYTESLAMATE_TOKEN, TESLA_REFRESH_TOKEN, TESLEMETRY_TOKEN},
    settings::KvStore,
};

const KEY: &str = "fleet";
pub const DEFAULT_CALL_CAP: u32 = 200;
pub const CALL_CAP_RANGE: std::ops::RangeInclusive<u32> = 10..=5000;

/// `FleetProviderId` in docs/API.md.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = TeslaProviderId)]
pub enum ProviderId {
    #[default]
    None,
    Myteslamate,
    Teslemetry,
    TeslaNa,
    TeslaEu,
    TeslaCn,
}

impl ProviderId {
    pub const ALL: [ProviderId; 6] =
        [ProviderId::None, ProviderId::Myteslamate, ProviderId::Teslemetry, ProviderId::TeslaNa, ProviderId::TeslaEu, ProviderId::TeslaCn];

    /// The egress purpose provider (`None` = off).
    pub fn egress(self) -> Option<FleetProvider> {
        match self {
            ProviderId::None => None,
            ProviderId::Myteslamate => Some(FleetProvider::MyTeslaMate),
            ProviderId::Teslemetry => Some(FleetProvider::Teslemetry),
            ProviderId::TeslaNa => Some(FleetProvider::TeslaNa),
            ProviderId::TeslaEu => Some(FleetProvider::TeslaEu),
            ProviderId::TeslaCn => Some(FleetProvider::TeslaCn),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ProviderId::None => "none",
            ProviderId::Myteslamate => "myteslamate",
            ProviderId::Teslemetry => "teslemetry",
            ProviderId::TeslaNa => "tesla_na",
            ProviderId::TeslaEu => "tesla_eu",
            ProviderId::TeslaCn => "tesla_cn",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ProviderId::None => "Off (TeslaMate only)",
            ProviderId::Myteslamate => "MyTeslaMate",
            ProviderId::Teslemetry => "Teslemetry",
            ProviderId::TeslaNa => "Tesla Fleet API (North America / Asia-Pacific)",
            ProviderId::TeslaEu => "Tesla Fleet API (Europe / Middle East / Africa)",
            ProviderId::TeslaCn => "Tesla Fleet API (China)",
        }
    }

    pub fn is_direct(self) -> bool {
        matches!(self, ProviderId::TeslaNa | ProviderId::TeslaEu | ProviderId::TeslaCn)
    }

    pub fn kind(self) -> &'static str {
        match self {
            ProviderId::None => "none",
            ProviderId::Myteslamate | ProviderId::Teslemetry => "proxy",
            _ => "direct",
        }
    }

    /// The `secrets.age` / env variable holding this provider's token.
    pub fn token_var(self) -> Option<&'static str> {
        match self {
            ProviderId::None => None,
            ProviderId::Myteslamate => Some(MYTESLAMATE_TOKEN),
            ProviderId::Teslemetry => Some(TESLEMETRY_TOKEN),
            _ => Some(TESLA_REFRESH_TOKEN),
        }
    }

    pub fn token_kind(self) -> Option<&'static str> {
        match self {
            ProviderId::None => None,
            p if p.is_direct() => Some("refresh_token"),
            _ => Some("api_token"),
        }
    }

    /// FSD miles need Fleet Telemetry delivered to the client: only Teslemetry does that for us.
    pub fn fsd(self) -> bool {
        self == ProviderId::Teslemetry
    }

    pub fn pricing_url(self) -> Option<&'static str> {
        match self {
            ProviderId::None => None,
            ProviderId::Myteslamate => Some("https://www.myteslamate.com/pricing/"),
            ProviderId::Teslemetry => Some("https://teslemetry.com/pricing"),
            _ => Some("https://developer.tesla.com/docs/fleet-api/billing-and-limits"),
        }
    }

    pub fn token_url(self) -> Option<&'static str> {
        match self {
            ProviderId::None => None,
            ProviderId::Myteslamate => Some("https://app.myteslamate.com/fleet"),
            ProviderId::Teslemetry => Some("https://teslemetry.com"),
            ProviderId::TeslaCn => Some("https://developer.tesla.cn"),
            _ => Some("https://developer.tesla.com"),
        }
    }
}

/// `FleetProviderInfo` in docs/API.md.
#[derive(Serialize, Debug, Clone, utoipa::ToSchema)]
pub struct ProviderInfo {
    pub id: ProviderId,
    pub label: &'static str,
    pub kind: &'static str,
    pub host: Option<&'static str>,
    pub auth_host: Option<&'static str>,
    pub charging_history: bool,
    pub fsd_miles: bool,
    pub token_kind: Option<&'static str>,
    pub pricing_url: Option<&'static str>,
    pub token_url: Option<&'static str>,
}

pub fn providers() -> Vec<ProviderInfo> {
    ProviderId::ALL
        .iter()
        .map(|&p| ProviderInfo {
            id: p,
            label: p.label(),
            kind: p.kind(),
            host: p.egress().map(FleetProvider::host),
            auth_host: p.egress().and_then(FleetProvider::auth_host),
            charging_history: p != ProviderId::None,
            fsd_miles: p.fsd(),
            token_kind: p.token_kind(),
            pricing_url: p.pricing_url(),
            token_url: p.token_url(),
        })
        .collect()
}

/// Stored settings (see `TeslaFleetSettings` in docs/API.md).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct FleetSettings {
    pub provider: ProviderId,
    pub client_id: Option<String>,
    pub import_charging: bool,
    pub overwrite_manual: bool,
    pub fsd_enabled: bool,
    pub daily_call_cap: u32,
    pub backfill_from: Option<NaiveDate>,
}

impl Default for FleetSettings {
    fn default() -> Self {
        Self {
            provider: ProviderId::None,
            client_id: None,
            import_charging: true,
            overwrite_manual: false,
            fsd_enabled: true,
            daily_call_cap: DEFAULT_CALL_CAP,
            backfill_from: None,
        }
    }
}

/// PUT body. Tokens are handled by the API layer (write-only).
#[derive(Deserialize, Debug, Default, utoipa::ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
#[schema(as = TeslaFleetSettingsInput)]
pub struct FleetSettingsPatch {
    #[garde(skip)]
    pub provider: Option<ProviderId>,
    #[garde(length(max = 200), custom(crate::api::rules::opt_text))]
    #[schema(max_length = 200)]
    pub client_id: Option<String>,
    #[garde(skip)]
    pub import_charging: Option<bool>,
    #[garde(skip)]
    pub overwrite_manual: Option<bool>,
    #[garde(skip)]
    pub fsd_enabled: Option<bool>,
    #[garde(range(min = 10, max = 5000))]
    #[schema(minimum = 10, maximum = 5000)]
    pub daily_call_cap: Option<u32>,
    #[garde(length(max = 10))]
    #[schema(max_length = 10, format = Date)]
    pub backfill_from: Option<String>,
    #[garde(length(min = 1, max = 8192), custom(crate::api::rules::opt_text))]
    #[schema(min_length = 1, max_length = 8192, write_only)]
    pub token: Option<String>,
    #[garde(skip)]
    pub clear_token: Option<bool>,
}

/// A developer-app client id: 1..=100 of `[A-Za-z0-9._-]` (Tesla issues UUIDs).
pub fn validate_client_id(v: &str) -> Result<(), &'static str> {
    if v.is_empty() || v.len() > 100 || !v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return Err("the client id must be 1 to 100 letters, digits, '.', '_' or '-'");
    }
    Ok(())
}

impl FleetSettings {
    /// Reads the settings (no side effects).
    pub async fn load(kv: &KvStore) -> Self {
        kv.get(KEY).await.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    /// Loads the settings and points the egress guard at the selected provider (startup, every run).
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

    /// Only the selected provider (none by default) can be contacted.
    pub fn sync_egress(&self) {
        egress::select_fleet_provider(self.provider.egress());
    }

    /// Validates and applies a patch (tokens are not part of the stored settings).
    pub fn apply(&mut self, p: &FleetSettingsPatch, today: NaiveDate) -> Result<(), String> {
        if let Some(id) = &p.client_id {
            let id = id.trim();
            if id.is_empty() {
                self.client_id = None;
            } else {
                validate_client_id(id)?;
                self.client_id = Some(id.to_string());
            }
        }
        if let Some(cap) = p.daily_call_cap {
            if !CALL_CAP_RANGE.contains(&cap) {
                return Err(format!("daily_call_cap must be {}..{}", CALL_CAP_RANGE.start(), CALL_CAP_RANGE.end()));
            }
            self.daily_call_cap = cap;
        }
        if let Some(d) = &p.backfill_from {
            let d = d.trim();
            if d.is_empty() {
                self.backfill_from = None;
            } else {
                let day = NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|_| "backfill_from must be YYYY-MM-DD".to_string())?;
                if day > today || day < NaiveDate::from_ymd_opt(2012, 1, 1).unwrap_or(day) {
                    return Err("backfill_from must be between 2012-01-01 and today".into());
                }
                self.backfill_from = Some(day);
            }
        }
        if let Some(v) = p.provider {
            self.provider = v;
        }
        if let Some(v) = p.import_charging {
            self.import_charging = v;
        }
        if let Some(v) = p.overwrite_manual {
            self.overwrite_manual = v;
        }
        if let Some(v) = p.fsd_enabled {
            self.fsd_enabled = v;
        }
        Ok(())
    }

    /// The first day of the charging-history backfill (default: two years back).
    pub fn backfill_start(&self, today: NaiveDate) -> NaiveDate {
        self.backfill_from.unwrap_or(today - chrono::TimeDelta::days(730))
    }

    /// FSD sampling is active: Teslemetry selected and the switch on.
    pub fn fsd_active(&self) -> bool {
        self.provider.fsd() && self.fsd_enabled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn defaults_and_serde() {
        let s = FleetSettings::default();
        assert_eq!(s.provider, ProviderId::None);
        assert!(s.import_charging && s.fsd_enabled && !s.overwrite_manual);
        assert_eq!(s.daily_call_cap, 200);
        // Old / partial documents fill in defaults.
        let s: FleetSettings = serde_json::from_value(serde_json::json!({"provider": "teslemetry"})).unwrap();
        assert_eq!(s.provider, ProviderId::Teslemetry);
        assert!(s.fsd_active());
        assert_eq!(serde_json::to_value(ProviderId::TeslaNa).unwrap(), "tesla_na");
        assert_eq!(serde_json::to_value(ProviderId::Myteslamate).unwrap(), "myteslamate");
    }

    #[test]
    fn catalogue() {
        let p = providers();
        assert_eq!(p.len(), 6);
        assert_eq!(p[0].host, None);
        assert_eq!(p[1].host, Some("api.myteslamate.com"));
        assert!(!p[1].fsd_miles && p[2].fsd_miles);
        assert_eq!(p[2].host, Some("api.teslemetry.com"));
        assert_eq!(p[3].auth_host, Some("fleet-auth.prd.vn.cloud.tesla.com"));
        assert_eq!(p[5].auth_host, Some("auth.tesla.cn"));
        assert!(p.iter().skip(1).all(|i| i.charging_history && i.pricing_url.is_some()));
        assert_eq!(ProviderId::TeslaEu.token_kind(), Some("refresh_token"));
    }

    #[test]
    fn patch_validation() {
        let today = d("2026-11-30");
        let mut s = FleetSettings::default();
        let bad = |p: FleetSettingsPatch| FleetSettings::default().apply(&p, today).is_err();
        assert!(bad(FleetSettingsPatch { daily_call_cap: Some(5), ..Default::default() }));
        assert!(bad(FleetSettingsPatch { client_id: Some("has space".into()), ..Default::default() }));
        assert!(bad(FleetSettingsPatch { backfill_from: Some("2030-01-01".into()), ..Default::default() }));
        assert!(bad(FleetSettingsPatch { backfill_from: Some("yesterday".into()), ..Default::default() }));
        s.apply(
            &FleetSettingsPatch {
                provider: Some(ProviderId::TeslaEu),
                client_id: Some(" 00000000-0000-0000-0000-000000000000 ".into()),
                backfill_from: Some("2025-01-01".into()),
                daily_call_cap: Some(50),
                ..Default::default()
            },
            today,
        )
        .unwrap();
        assert_eq!(s.client_id.as_deref(), Some("00000000-0000-0000-0000-000000000000"));
        assert_eq!(s.backfill_start(today), d("2025-01-01"));
        s.apply(&FleetSettingsPatch { client_id: Some(String::new()), backfill_from: Some(String::new()), ..Default::default() }, today).unwrap();
        assert_eq!(s.client_id, None);
        assert_eq!(s.backfill_start(today), d("2024-11-30"));
        assert!(!s.fsd_active(), "FSD needs Teslemetry");
    }
}
