//! DCFC integration settings in `aperture.settings` (the API key is NOT here;
//! it lives in the process env or `$APERTURE_STATE_DIR/secrets.age`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings::KvStore;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// "Recommended — confirm price": the user accepts or rejects.
    Suggest,
    /// The price is written to `charging_processes.cost` automatically.
    Auto,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Suggest => "suggest",
            Mode::Auto => "auto",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DcfcSettings {
    pub enabled: bool,
    pub mode: Mode,
    pub use_member_rate: bool,
}

impl Default for DcfcSettings {
    fn default() -> Self {
        Self { enabled: false, mode: Mode::Suggest, use_member_rate: false }
    }
}

#[derive(Deserialize, Default, utoipa::ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
#[schema(as = DcfcSettingsInput)]
pub struct DcfcSettingsPatch {
    #[garde(skip)]
    pub enabled: Option<bool>,
    #[garde(skip)]
    pub mode: Option<Mode>,
    #[garde(skip)]
    pub use_member_rate: Option<bool>,
    /// Write-only. Saved to `secrets.age`, never returned.
    #[garde(length(min = 1, max = 256), custom(crate::api::rules::opt_text))]
    #[schema(min_length = 1, max_length = 256, write_only)]
    pub api_key: Option<String>,
    #[garde(skip)]
    pub clear_key: Option<bool>,
}

/// `Debug` never shows the key.
impl std::fmt::Debug for DcfcSettingsPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DcfcSettingsPatch")
            .field("enabled", &self.enabled)
            .field("mode", &self.mode)
            .field("use_member_rate", &self.use_member_rate)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("clear_key", &self.clear_key)
            .finish()
    }
}

const KEY: &str = "dcfc";

impl DcfcSettings {
    pub async fn load(kv: &KvStore) -> Self {
        kv.get(KEY).await.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    pub async fn save(&self, kv: &KvStore) {
        kv.put(KEY, serde_json::to_value(self).unwrap_or(Value::Null)).await;
    }

    pub fn apply(&mut self, p: &DcfcSettingsPatch) {
        if let Some(e) = p.enabled {
            self.enabled = e;
        }
        if let Some(m) = p.mode {
            self.mode = m;
        }
        if let Some(m) = p.use_member_rate {
            self.use_member_rate = m;
        }
    }

    /// Whether auto mode can apply: DCFC prices are USD, so the app currency must be USD
    /// or ECB conversion must be enabled (`fx_enabled`).
    pub fn auto_available(currency: &str, fx_enabled: bool) -> bool {
        currency.eq_ignore_ascii_case("USD") || fx_enabled
    }

    pub fn effective_mode(&self, currency: &str, fx_enabled: bool) -> Mode {
        if self.mode == Mode::Auto && Self::auto_available(currency, fx_enabled) { Mode::Auto } else { Mode::Suggest }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn roundtrip_and_effective_mode() {
        let kv = KvStore::memory_only();
        assert_eq!(DcfcSettings::load(&kv).await, DcfcSettings::default());
        let mut s = DcfcSettings::default();
        let p: DcfcSettingsPatch = serde_json::from_str(r#"{"enabled":true,"mode":"auto","api_key":"dcfc_test_xxxxxxxxxxxx"}"#).unwrap();
        assert!(!format!("{p:?}").contains("dcfc_test"));
        s.apply(&p);
        s.save(&kv).await;
        let l = DcfcSettings::load(&kv).await;
        assert_eq!(l.mode, Mode::Auto);
        assert!(l.enabled);
        assert_eq!(l.effective_mode("USD", false), Mode::Auto);
        assert_eq!(l.effective_mode("EUR", false), Mode::Suggest);
        assert_eq!(l.effective_mode("EUR", true), Mode::Auto, "ECB conversion enables auto in other currencies");
        assert!(DcfcSettings::auto_available("usd", false) && !DcfcSettings::auto_available("GBP", false));
        assert!(serde_json::from_str::<DcfcSettingsPatch>(r#"{"mode":"sometimes"}"#).is_err());
        assert!(serde_json::from_str::<DcfcSettingsPatch>(r#"{"key":"x"}"#).is_err());
        // the stored JSON never contains a key
        assert!(!kv.get("dcfc").await.unwrap().to_string().contains("dcfc_test"));
    }
}
