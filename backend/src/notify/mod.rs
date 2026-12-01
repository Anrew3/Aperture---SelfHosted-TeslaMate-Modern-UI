//! Notifications (opt-in egress, PLAN.md §5c).
//!
//! A per-car [`machine::Machine`] watches the MQTT live state and produces events;
//! when notifications are enabled and a target URL is configured, each enabled
//! event is POSTed to **exactly** that URL (ntfy topic or webhook). Nothing is
//! sent otherwise. The URL and the optional token come from the process env or
//! `$APERTURE_STATE_DIR/secrets.age`; they are never stored in the database,
//! returned by the API (only the host and the token's last 4) or logged.

pub mod machine;
pub mod sender;

use std::{sync::Mutex, time::Duration};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use self::{
    machine::{Machine, Notification, NotifyEvent},
    sender::{Provider, SendError, Sender},
};
use crate::{
    config::Config,
    dcfc::KeySource,
    secrets_file::{NOTIFY_TOKEN, NOTIFY_URL, Secret, SecretsFile},
    settings::KvStore,
    state::AppState,
};

/// How often time-based events (plugged in / unplugged) are re-evaluated.
pub const TICK: Duration = Duration::from_secs(60);
const KEY: &str = "notifications";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, utoipa::ToSchema)]
pub struct EventToggles {
    pub charge_complete: bool,
    pub plugged_not_charging: bool,
    pub unplugged_below: bool,
    pub sentry_triggered: bool,
    pub update_available: bool,
    #[serde(default = "yes")]
    pub smart_charge_failed: bool,
}

fn yes() -> bool {
    true
}

impl Default for EventToggles {
    fn default() -> Self {
        Self {
            charge_complete: true,
            plugged_not_charging: true,
            unplugged_below: true,
            sentry_triggered: true,
            update_available: true,
            smart_charge_failed: true,
        }
    }
}

impl EventToggles {
    pub fn get(&self, e: NotifyEvent) -> bool {
        match e {
            NotifyEvent::ChargeComplete => self.charge_complete,
            NotifyEvent::PluggedNotCharging => self.plugged_not_charging,
            NotifyEvent::UnpluggedBelow => self.unplugged_below,
            NotifyEvent::SentryTriggered => self.sentry_triggered,
            NotifyEvent::UpdateAvailable => self.update_available,
            NotifyEvent::SmartChargeFailed => self.smart_charge_failed,
        }
    }
}

#[derive(Deserialize, Default, Debug, Clone, Copy, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EventTogglesPatch {
    pub charge_complete: Option<bool>,
    pub plugged_not_charging: Option<bool>,
    pub unplugged_below: Option<bool>,
    pub sentry_triggered: Option<bool>,
    pub update_available: Option<bool>,
    pub smart_charge_failed: Option<bool>,
}

/// Stored in `aperture.settings` (never the URL or token).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct NotifySettings {
    pub enabled: bool,
    pub provider: Provider,
    pub events: EventToggles,
    pub unplugged_below_pct: f64,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self { enabled: false, provider: Provider::Ntfy, events: EventToggles::default(), unplugged_below_pct: 50.0 }
    }
}

#[derive(Deserialize, Default, utoipa::ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
#[schema(as = NotificationSettingsInput)]
pub struct NotifySettingsPatch {
    #[garde(skip)]
    pub enabled: Option<bool>,
    #[garde(skip)]
    pub provider: Option<Provider>,
    #[garde(skip)]
    pub events: Option<EventTogglesPatch>,
    #[garde(range(min = 5.0, max = 95.0), custom(crate::api::rules::finite))]
    #[schema(minimum = 5.0, maximum = 95.0)]
    pub unplugged_below_pct: Option<f64>,
    /// Write-only. Saved to `secrets.age`, never returned.
    #[garde(length(min = 1, max = 2048), custom(crate::api::rules::opt_text))]
    #[schema(min_length = 1, max_length = 2048, write_only)]
    pub url: Option<String>,
    #[garde(skip)]
    pub clear_url: Option<bool>,
    /// Write-only. Saved to `secrets.age`, never returned.
    #[garde(length(min = 1, max = 512), custom(crate::api::rules::opt_text))]
    #[schema(min_length = 1, max_length = 512, write_only)]
    pub token: Option<String>,
    #[garde(skip)]
    pub clear_token: Option<bool>,
}

/// `Debug` never shows the URL or token.
impl std::fmt::Debug for NotifySettingsPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotifySettingsPatch")
            .field("enabled", &self.enabled)
            .field("provider", &self.provider)
            .field("events", &self.events)
            .field("unplugged_below_pct", &self.unplugged_below_pct)
            .field("url", &self.url.as_ref().map(|_| "<redacted>"))
            .field("clear_url", &self.clear_url)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("clear_token", &self.clear_token)
            .finish()
    }
}

impl NotifySettings {
    pub async fn load(kv: &KvStore) -> Self {
        kv.get(KEY).await.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    pub async fn save(&self, kv: &KvStore) {
        kv.put(KEY, serde_json::to_value(self).unwrap_or(Value::Null)).await;
    }

    pub fn validate(p: &NotifySettingsPatch) -> Result<(), String> {
        if let Some(v) = p.unplugged_below_pct
            && (!v.is_finite() || !(5.0..=95.0).contains(&v))
        {
            return Err("unplugged_below_pct must be 5..95".into());
        }
        if p.url.is_some() && p.clear_url == Some(true) {
            return Err("send either url or clear_url, not both".into());
        }
        if p.token.is_some() && p.clear_token == Some(true) {
            return Err("send either token or clear_token, not both".into());
        }
        Ok(())
    }

    pub fn apply(&mut self, p: &NotifySettingsPatch) {
        if let Some(v) = p.enabled {
            self.enabled = v;
        }
        if let Some(v) = p.provider {
            self.provider = v;
        }
        if let Some(v) = p.unplugged_below_pct {
            self.unplugged_below_pct = v;
        }
        if let Some(e) = p.events {
            let t = &mut self.events;
            t.charge_complete = e.charge_complete.unwrap_or(t.charge_complete);
            t.plugged_not_charging = e.plugged_not_charging.unwrap_or(t.plugged_not_charging);
            t.unplugged_below = e.unplugged_below.unwrap_or(t.unplugged_below);
            t.sentry_triggered = e.sentry_triggered.unwrap_or(t.sentry_triggered);
            t.update_available = e.update_available.unwrap_or(t.update_available);
            t.smart_charge_failed = e.smart_charge_failed.unwrap_or(t.smart_charge_failed);
        }
    }
}

/// The target URL: process env (or `_FILE`) beats `secrets.age`.
pub fn resolve_url(cfg: &Config, secrets: &SecretsFile) -> Option<(Secret, KeySource)> {
    cfg.notify_url
        .clone()
        .map(|u| (u, KeySource::of(cfg, NOTIFY_URL)))
        .or_else(|| secrets.get(NOTIFY_URL).map(|u| (u, KeySource::Settings)))
}

/// The optional bearer token: process env (or `_FILE`) beats `secrets.age`.
pub fn resolve_token(cfg: &Config, secrets: &SecretsFile) -> Option<(Secret, KeySource)> {
    cfg.notify_token
        .clone()
        .map(|t| (t, KeySource::of(cfg, NOTIFY_TOKEN)))
        .or_else(|| secrets.get(NOTIFY_TOKEN).map(|t| (t, KeySource::Settings)))
}

#[derive(Clone, Debug, Default)]
pub struct DeliveryStatus {
    pub last_sent: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

/// Shared notifier: the HTTP sender, the state machine and the last delivery result.
#[derive(Debug, Default)]
pub struct Notifier {
    pub sender: Sender,
    machine: Mutex<Machine>,
    status: Mutex<DeliveryStatus>,
}

impl Notifier {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn status(&self) -> DeliveryStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn record(&self, r: &Result<u16, SendError>) {
        if let Ok(mut s) = self.status.lock() {
            match r {
                Ok(_) => {
                    s.last_sent = Some(Utc::now());
                    s.last_error = None;
                }
                Err(e) => s.last_error = Some(e.to_string()),
            }
        }
    }

    /// Sends one notification to the configured target (the test button bypasses
    /// `enabled`; the background task checks it).
    pub async fn deliver(&self, st: &AppState, n: &Notification) -> Result<u16, DeliverError> {
        let Some((url, _)) = resolve_url(&st.cfg, &st.secrets) else { return Err(DeliverError::NotConfigured) };
        let token = resolve_token(&st.cfg, &st.secrets).map(|t| t.0);
        let provider = NotifySettings::load(&st.kv).await.provider;
        let r = self.sender.send(provider, &url, token.as_ref(), n).await;
        self.record(&r);
        r.map_err(DeliverError::Send)
    }

    /// Sends one event now (when notifications are enabled and the event is on).
    pub async fn send_event(&self, st: &AppState, n: Notification) {
        self.dispatch(st, vec![n]).await;
    }

    async fn dispatch(&self, st: &AppState, list: Vec<Notification>) {
        if list.is_empty() {
            return;
        }
        let s = NotifySettings::load(&st.kv).await;
        if !s.enabled {
            return;
        }
        for n in list.into_iter().filter(|n| s.events.get(n.event)) {
            match self.deliver(st, &n).await {
                Ok(_) => tracing::info!(event = n.event.as_str(), car_id = n.car_id, "notification sent"),
                Err(DeliverError::NotConfigured) => return,
                // The error text never contains the URL or token.
                Err(DeliverError::Send(e)) => tracing::warn!(event = n.event.as_str(), error = %e, "notification failed"),
            }
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum DeliverError {
    NotConfigured,
    Send(SendError),
}

/// Background task: follows the live state broadcast and a periodic tick.
pub async fn run_background(st: AppState) {
    let mut rx = st.live.tx.subscribe();
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let threshold = NotifySettings::load(&st.kv).await.unplugged_below_pct;
        let list = tokio::select! {
            ev = rx.recv() => match ev {
                Ok(ev) => {
                    let mut m = st.notify.machine.lock().unwrap_or_else(|p| p.into_inner());
                    m.unplugged_below_pct = threshold;
                    m.observe(&ev.state, Utc::now())
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => Vec::new(),
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            },
            _ = tick.tick() => {
                let mut m = st.notify.machine.lock().unwrap_or_else(|p| p.into_inner());
                m.unplugged_below_pct = threshold;
                m.tick(Utc::now())
            }
        };
        st.notify.dispatch(&st, list).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn settings_roundtrip_and_redaction() {
        let kv = KvStore::memory_only();
        assert_eq!(NotifySettings::load(&kv).await, NotifySettings::default());
        let p: NotifySettingsPatch = serde_json::from_str(
            r#"{"enabled":true,"provider":"webhook","events":{"sentry_triggered":false},"unplugged_below_pct":30,"url":"http://n8n/secret-path","token":"tk_xxxxxxxxxxxx"}"#,
        )
        .unwrap();
        NotifySettings::validate(&p).unwrap();
        let dbg = format!("{p:?}");
        assert!(!dbg.contains("secret-path") && !dbg.contains("tk_xxxxxxxxxxxx"));
        let mut s = NotifySettings::default();
        s.apply(&p);
        s.save(&kv).await;
        let l = NotifySettings::load(&kv).await;
        assert!(l.enabled);
        assert_eq!(l.provider, Provider::Webhook);
        assert!(!l.events.sentry_triggered && l.events.charge_complete);
        assert_eq!(l.unplugged_below_pct, 30.0);
        // the stored JSON never contains the URL or token
        let stored = kv.get(KEY).await.unwrap().to_string();
        assert!(!stored.contains("secret-path") && !stored.contains("tk_"));
        for bad in [r#"{"unplugged_below_pct":2}"#, r#"{"url":"http://ntfy/a","clear_url":true}"#] {
            let p: NotifySettingsPatch = serde_json::from_str(bad).unwrap();
            assert!(NotifySettings::validate(&p).is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<NotifySettingsPatch>(r#"{"provider":"email"}"#).is_err());
    }
}
