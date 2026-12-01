//! Delivery to the one configured URL (ntfy topic or generic webhook).
//!
//! Every request goes through the egress guard's internal client,
//! `egress::internal(Purpose::Notifications)`: private Docker-network addresses
//! only (checked again at connect time), no redirects, no proxy. The URL (an
//! ntfy topic is a secret) and the token never appear in errors or logs:
//! reqwest errors are stripped of their URL before they are formatted.

use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::machine::{Notification, NotifyEvent};
use crate::{
    egress::{self, Purpose},
    secrets_file::Secret,
};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Ntfy,
    Webhook,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SendError {
    /// The target answered with a non-2xx status.
    Status(u16),
    /// Connect/timeout/TLS error (message never contains the URL).
    Network(String),
    /// Refused by the egress policy (not an allowed private-network address).
    Blocked(String),
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SendError::Status(s) => write!(f, "the notification target answered HTTP {s}"),
            SendError::Network(m) => write!(f, "could not reach the notification target: {m}"),
            SendError::Blocked(m) => write!(f, "notification not sent: {m}"),
        }
    }
}

/// HTTP headers must be visible ASCII; ntfy titles are short, so replace the rest.
fn ascii_header(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '?' }).take(200).collect()
}

fn ntfy_tags(e: NotifyEvent) -> &'static str {
    match e {
        NotifyEvent::ChargeComplete => "white_check_mark,electric_plug",
        NotifyEvent::PluggedNotCharging => "warning,electric_plug",
        NotifyEvent::UnpluggedBelow => "battery",
        NotifyEvent::SentryTriggered => "rotating_light",
        NotifyEvent::UpdateAvailable => "arrow_up",
        NotifyEvent::SmartChargeFailed => "warning,zap",
    }
}

/// Stateless: the egress client is built per send, so the current egress settings always apply.
#[derive(Debug, Default)]
pub struct Sender;

impl Sender {
    pub fn new() -> Self {
        Self
    }

    /// POSTs one notification to exactly `url`. Returns the HTTP status.
    pub async fn send(&self, provider: Provider, url: &Secret, token: Option<&Secret>, n: &Notification) -> Result<u16, SendError> {
        let title = match &n.car_name {
            Some(name) => format!("{name}: {}", n.title),
            None => n.title.clone(),
        };
        let client = egress::internal(Purpose::Notifications).map_err(|e| SendError::Blocked(e.to_string()))?;
        // The error never echoes the URL (it may contain a secret topic).
        let mut req = client
            .post(url.expose_secret())
            .map_err(|_| SendError::Blocked("the URL is not an allowed private-network address".into()))?;
        if let Some(t) = token {
            req = req.header(reqwest::header::AUTHORIZATION, crate::secrets_file::auth_header(t));
        }
        req = match provider {
            Provider::Ntfy => req
                .header("Title", ascii_header(&title))
                .header("Tags", ntfy_tags(n.event))
                .header("Priority", if n.event == NotifyEvent::SentryTriggered { "4" } else { "3" })
                .header("Content-Type", "text/plain; charset=utf-8")
                .body(n.message.clone()),
            Provider::Webhook => req.header("Content-Type", "application/json").body(
                json!({
                    "event": n.event.as_str(),
                    "car_id": n.car_id,
                    "car_name": n.car_name,
                    "title": n.title,
                    "message": n.message,
                    "at": crate::time::Ts(n.at),
                })
                .to_string(),
            ),
        };
        match req.send().await {
            Ok(resp) if resp.status().is_success() => Ok(resp.status().as_u16()),
            Ok(resp) => Err(SendError::Status(resp.status().as_u16())),
            Err(e) if egress::is_blocked(&e) => Err(SendError::Blocked("blocked by the egress policy".into())),
            Err(e) => {
                let e = e.without_url();
                let kind = if e.is_timeout() {
                    "timed out".to_string()
                } else if e.is_connect() {
                    "connection failed".to_string()
                } else {
                    e.to_string()
                };
                Err(SendError::Network(kind))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_sanitizing() {
        assert_eq!(ascii_header("Démo: Charge complete"), "D?mo: Charge complete");
        assert_eq!(ascii_header("a\r\nInjected: 1"), "a??Injected: 1");
    }
}
