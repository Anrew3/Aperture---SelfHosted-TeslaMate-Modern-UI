//! Ask Aperture settings in `aperture.settings` (key `ai`) and the model price
//! table. The Anthropic API key is NOT here: it lives in the process env or
//! `$APERTURE_STATE_DIR/secrets.env`, like the DCFC key.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings::KvStore;

/// The models a user can pick. Exact API ids, no date suffixes.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    #[serde(rename = "claude-opus-5-5")]
    Opus55,
    #[serde(rename = "claude-sonnet-5-5")]
    Sonnet55,
    #[serde(rename = "claude-haiku-5-5")]
    Haiku55,
}

impl Model {
    pub const ALL: [Model; 3] = [Model::Opus55, Model::Sonnet55, Model::Haiku55];

    pub fn id(self) -> &'static str {
        match self {
            Model::Opus55 => "claude-opus-5-5",
            Model::Sonnet55 => "claude-sonnet-5-5",
            Model::Haiku55 => "claude-haiku-5-5",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Model::Opus55 => "Opus 5.5",
            Model::Sonnet55 => "Sonnet 5.5",
            Model::Haiku55 => "Haiku 5.5",
        }
    }
    /// Server-side refusal fallback (`fallbacks: "default"`). Haiku 5.5 has none.
    pub fn supports_fallback(self) -> bool {
        !matches!(self, Model::Haiku55)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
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

/// USD per million tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
}

impl Price {
    /// 5-minute cache writes cost 1.25 × input.
    pub fn cache_write(&self) -> f64 {
        self.input * 1.25
    }
}

/// Price table for the selectable models plus the models a server-side
/// fallback may run on. Unknown models are priced at the highest Opus rate so
/// the spend cap errs on the safe side.
pub fn price_of(model: &str) -> Price {
    match model {
        "claude-opus-5-5" => Price { input: 4.0, output: 20.0, cache_read: 0.20 },
        "claude-sonnet-5-5" => Price { input: 2.0, output: 10.0, cache_read: 0.10 },
        "claude-haiku-5-5" => Price { input: 0.10, output: 0.50, cache_read: 0.01 },
        // possible fallback targets
        "claude-opus-5" | "claude-opus-4-8" => Price { input: 5.0, output: 25.0, cache_read: 0.50 },
        "claude-sonnet-5" => Price { input: 2.0, output: 10.0, cache_read: 0.20 },
        _ => Price { input: 10.0, output: 50.0, cache_read: 1.0 },
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct AiSettings {
    pub enabled: bool,
    pub model: Model,
    pub effort: Effort,
    pub monthly_cap_usd: f64,
    pub share_precise_locations: bool,
    pub mcp_enabled: bool,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            model: Model::Opus55,
            effort: Effort::Medium,
            monthly_cap_usd: 10.0,
            share_precise_locations: false,
            mcp_enabled: false,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct AiSettingsPatch {
    pub enabled: Option<bool>,
    pub model: Option<Model>,
    pub effort: Option<Effort>,
    pub monthly_cap_usd: Option<f64>,
    pub share_precise_locations: Option<bool>,
    pub mcp_enabled: Option<bool>,
    /// Write-only. Saved to `secrets.env`, never returned.
    pub api_key: Option<String>,
    pub clear_key: Option<bool>,
}

/// `Debug` never shows the key.
impl std::fmt::Debug for AiSettingsPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiSettingsPatch")
            .field("enabled", &self.enabled)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("monthly_cap_usd", &self.monthly_cap_usd)
            .field("share_precise_locations", &self.share_precise_locations)
            .field("mcp_enabled", &self.mcp_enabled)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("clear_key", &self.clear_key)
            .finish()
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

    pub fn validate(p: &AiSettingsPatch) -> Result<(), &'static str> {
        if let Some(c) = p.monthly_cap_usd
            && !(c.is_finite() && (0.0..=MAX_CAP_USD).contains(&c))
        {
            return Err("monthly_cap_usd must be 0..1000");
        }
        if p.clear_key == Some(true) && p.api_key.is_some() {
            return Err("send either api_key or clear_key, not both");
        }
        Ok(())
    }

    pub fn apply(&mut self, p: &AiSettingsPatch) {
        if let Some(v) = p.enabled {
            self.enabled = v;
        }
        if let Some(v) = p.model {
            self.model = v;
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

    #[test]
    fn model_ids_are_exact() {
        let ids: Vec<&str> = Model::ALL.iter().map(|m| m.id()).collect();
        assert_eq!(ids, ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"]);
        assert_eq!(serde_json::to_value(Model::Sonnet55).unwrap(), "claude-sonnet-5-5");
        assert!(serde_json::from_value::<Model>("claude-opus-5-5-20260101".into()).is_err());
        assert_eq!(price_of("claude-opus-5-5"), Price { input: 4.0, output: 20.0, cache_read: 0.20 });
        assert_eq!(price_of("claude-haiku-5-5").output, 0.50);
        assert!(!Model::Haiku55.supports_fallback());
    }

    #[tokio::test]
    async fn roundtrip_and_validation() {
        let kv = KvStore::memory_only();
        let s = AiSettings::load(&kv).await;
        assert_eq!(s, AiSettings::default());
        assert_eq!(s.model, Model::Opus55);
        assert_eq!(s.effort, Effort::Medium);
        assert!(!s.share_precise_locations);
        let p: AiSettingsPatch =
            serde_json::from_str(r#"{"enabled":true,"model":"claude-haiku-5-5","effort":"low","monthly_cap_usd":2.5,"api_key":"sk-ant-test-xxxxxxxxxxxxxxxx"}"#)
                .unwrap();
        assert!(!format!("{p:?}").contains("sk-ant"));
        AiSettings::validate(&p).unwrap();
        let mut s = s;
        s.apply(&p);
        s.save(&kv).await;
        let l = AiSettings::load(&kv).await;
        assert_eq!((l.enabled, l.model, l.effort, l.monthly_cap_usd), (true, Model::Haiku55, Effort::Low, 2.5));
        assert!(!kv.get("ai").await.unwrap().to_string().contains("sk-ant"));
        for bad in [r#"{"monthly_cap_usd":-1}"#, r#"{"monthly_cap_usd":5000}"#] {
            let p: AiSettingsPatch = serde_json::from_str(bad).unwrap();
            assert!(AiSettings::validate(&p).is_err());
        }
        assert!(serde_json::from_str::<AiSettingsPatch>(r#"{"model":"gpt"}"#).is_err());
        assert!(serde_json::from_str::<AiSettingsPatch>(r#"{"effort":"max"}"#).is_err());
        assert!(serde_json::from_str::<AiSettingsPatch>(r#"{"key":"x"}"#).is_err());
    }
}
