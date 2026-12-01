//! Ion settings in `aperture.settings` (key `ai`). API keys are NOT here: they
//! live in the process env or `$APERTURE_STATE_DIR/secrets.age`, like the DCFC key.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::providers::{ProviderId, default_model, valid_model_id};
use crate::settings::KvStore;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AiSettings {
    pub enabled: bool,
    /// The provider Ion uses (only this one's host is reachable).
    pub provider: ProviderId,
    /// Model per provider (curated id or custom text).
    pub models: BTreeMap<ProviderId, String>,
    /// Local OpenAI-compatible server, e.g. `http://ollama:11434` (internal only).
    pub local_url: Option<String>,
    pub effort: Effort,
    pub monthly_cap_usd: f64,
    pub share_precise_locations: bool,
    pub mcp_enabled: bool,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: ProviderId::Anthropic,
            models: BTreeMap::new(),
            local_url: None,
            effort: Effort::Medium,
            monthly_cap_usd: 10.0,
            share_precise_locations: false,
            mcp_enabled: false,
        }
    }
}

#[derive(Deserialize, Default, utoipa::ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
#[schema(as = AiSettingsInput)]
pub struct AiSettingsPatch {
    #[garde(skip)]
    pub enabled: Option<bool>,
    #[garde(skip)]
    pub provider: Option<ProviderId>,
    /// Model for `provider` (or the current provider when absent).
    #[garde(length(max = 100), custom(crate::api::rules::opt_text))]
    #[schema(max_length = 100)]
    pub model: Option<String>,
    /// `""` clears it.
    #[garde(length(max = 2048), custom(crate::api::rules::opt_text))]
    #[schema(max_length = 2048)]
    pub local_url: Option<String>,
    #[garde(skip)]
    pub effort: Option<Effort>,
    #[garde(range(min = 0.0, max = 1000.0), custom(crate::api::rules::finite))]
    #[schema(minimum = 0.0, maximum = 1000.0)]
    pub monthly_cap_usd: Option<f64>,
    #[garde(skip)]
    pub share_precise_locations: Option<bool>,
    #[garde(skip)]
    pub mcp_enabled: Option<bool>,
    /// Write-only key for `provider` (or the current provider). Saved to `secrets.age`.
    #[garde(length(min = 1, max = 512), custom(crate::api::rules::opt_text))]
    #[schema(min_length = 1, max_length = 512, write_only)]
    pub api_key: Option<String>,
    #[garde(skip)]
    pub clear_key: Option<bool>,
}

/// `Debug` never shows the key.
impl std::fmt::Debug for AiSettingsPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiSettingsPatch")
            .field("enabled", &self.enabled)
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("local_url", &self.local_url)
            .field("effort", &self.effort)
            .field("monthly_cap_usd", &self.monthly_cap_usd)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("clear_key", &self.clear_key)
            .finish_non_exhaustive()
    }
}

const KEY: &str = "ai";
pub const MAX_CAP_USD: f64 = 1000.0;

impl AiSettings {
    pub async fn load(kv: &KvStore) -> Self {
        kv.get(KEY).await.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    pub async fn save(&self, kv: &KvStore) {
        kv.put(KEY, serde_json::to_value(self).unwrap_or(Value::Null)).await;
    }

    pub fn model_for(&self, p: ProviderId) -> String {
        self.models.get(&p).cloned().unwrap_or_else(|| default_model(p).to_string())
    }

    pub fn model(&self) -> String {
        self.model_for(self.provider)
    }

    /// The provider the egress guard should allow (None while Ion is off).
    pub fn active_provider(&self) -> Option<ProviderId> {
        self.enabled.then_some(self.provider)
    }

    pub fn validate(p: &AiSettingsPatch) -> Result<(), &'static str> {
        if let Some(c) = p.monthly_cap_usd
            && !(c.is_finite() && (0.0..=MAX_CAP_USD).contains(&c))
        {
            return Err("monthly_cap_usd must be 0..1000");
        }
        if p.clear_key == Some(true) && p.api_key.is_some() {
            return Err("send either api_key or clear_key, not both");
        }
        if let Some(m) = &p.model
            && !valid_model_id(m.trim())
        {
            return Err("model must be 1..100 characters of letters, digits and . - _ : /");
        }
        if let Some(u) = p.local_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
            super::providers::local::parse_url(u).map_err(|_| "local_url must be like http://ollama:11434")?;
        }
        Ok(())
    }

    pub fn apply(&mut self, p: &AiSettingsPatch) {
        if let Some(v) = p.enabled {
            self.enabled = v;
        }
        if let Some(v) = p.provider {
            self.provider = v;
        }
        if let Some(m) = &p.model {
            self.models.insert(p.provider.unwrap_or(self.provider), m.trim().to_string());
        }
        if let Some(u) = &p.local_url {
            let u = u.trim();
            self.local_url = (!u.is_empty()).then(|| u.to_string());
        }
        if let Some(v) = p.effort {
            self.effort = v;
        }
        if let Some(v) = p.monthly_cap_usd {
            self.monthly_cap_usd = (v * 100.0).round() / 100.0;
        }
        if let Some(v) = p.share_precise_locations {
            self.share_precise_locations = v;
        }
        if let Some(v) = p.mcp_enabled {
            self.mcp_enabled = v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn roundtrip_and_validation() {
        let kv = KvStore::memory_only();
        let s = AiSettings::load(&kv).await;
        assert_eq!(s, AiSettings::default());
        assert_eq!(s.provider, ProviderId::Anthropic);
        assert_eq!(s.model(), "claude-opus-5-5");
        assert_eq!(s.effort, Effort::Medium);
        assert!(!s.share_precise_locations);
        assert_eq!(s.active_provider(), None);
        let p: AiSettingsPatch = serde_json::from_str(
            r#"{"enabled":true,"provider":"openai","model":"gpt-6-luna","effort":"low","monthly_cap_usd":2.5,"api_key":"sk-test-xxxxxxxxxxxxxxxxxxxx"}"#,
        )
        .unwrap();
        assert!(!format!("{p:?}").contains("sk-test"));
        AiSettings::validate(&p).unwrap();
        let mut s = s;
        s.apply(&p);
        s.save(&kv).await;
        let l = AiSettings::load(&kv).await;
        assert_eq!((l.enabled, l.provider, l.model(), l.effort, l.monthly_cap_usd), (true, ProviderId::OpenAi, "gpt-6-luna".into(), Effort::Low, 2.5));
        assert_eq!(l.model_for(ProviderId::Anthropic), "claude-opus-5-5");
        assert_eq!(l.active_provider(), Some(ProviderId::OpenAi));
        assert!(!kv.get("ai").await.unwrap().to_string().contains("sk-test"));
        for bad in [r#"{"monthly_cap_usd":-1}"#, r#"{"monthly_cap_usd":5000}"#, r#"{"model":"bad model"}"#, r#"{"local_url":"ftp://x"}"#] {
            let p: AiSettingsPatch = serde_json::from_str(bad).unwrap();
            assert!(AiSettings::validate(&p).is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<AiSettingsPatch>(r#"{"provider":"other"}"#).is_err());
        assert!(serde_json::from_str::<AiSettingsPatch>(r#"{"effort":"max"}"#).is_err());
        assert!(serde_json::from_str::<AiSettingsPatch>(r#"{"key":"x"}"#).is_err());
    }
}
