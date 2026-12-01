//! Car control through TeslaMateApi (docs/API.md "Car control").
//!
//! Two independent kill switches keep Aperture read-only by default:
//!
//! 1. **Compile time:** everything that can talk to the car lives in the
//!    submodules below, which only exist with the `car-control` Cargo feature.
//!    A default build contains no command code, no TeslaMateApi client and no
//!    command routes.
//! 2. **Run time:** `APERTURE_CAR_CONTROL=on` (default off). When off, the
//!    TeslaMateApi env vars are never read, no client is built and the command
//!    routes are not registered (see [`crate::config::CarControlConfig`]).
//!
//! This file is always compiled: it only *reports* the status.

#[cfg(feature = "car-control")]
mod client;
#[cfg(feature = "car-control")]
mod command;
#[cfg(feature = "car-control")]
mod service;
#[cfg(feature = "car-control")]
mod store;

#[cfg(feature = "car-control")]
pub use self::{
    client::{TeslaMateApi, UpstreamError, UpstreamReply},
    command::{CHARGE_LIMIT, CarCommand, CommandName, TeslaMateApiConfig},
    service::{CarControl, CommandError, CommandResult, ConfirmedBy},
    store::{CommandLogEntry, CommandLogStore},
};

use crate::config::{CarControlConfig, Config};

/// What `Health` / `Settings` report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// `"enabled"` or `"disabled"`.
    pub status: &'static str,
    /// `None` when enabled, else `"disabled by environment"` / `"not compiled in"`.
    pub reason: Option<&'static str>,
    /// Allowlisted command names (empty when disabled).
    pub commands: Vec<&'static str>,
}

// ------------------------------------------------------------ runtime gate

/// Why vehicle controls are blocked at run time (Settings → Privacy & Security).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeBlock {
    /// Ultra Secure Mode is on (from Settings, or forced by `APERTURE_ULTRA_SECURE`).
    UltraSecure,
    /// The Vehicle Controls switch is off.
    SwitchedOff,
    /// View-only mode is on (from Settings, or forced by `APERTURE_VIEW_ONLY`).
    ViewOnly,
}

impl RuntimeBlock {
    /// `car_control_reason` while blocked.
    pub fn as_str(self) -> &'static str {
        match self {
            RuntimeBlock::UltraSecure => "Ultra Secure Mode",
            RuntimeBlock::SwitchedOff => "turned off in Settings",
            RuntimeBlock::ViewOnly => "View-only mode",
        }
    }

    /// The error message every refused command carries.
    pub fn message(self) -> &'static str {
        match self {
            RuntimeBlock::UltraSecure => "Vehicle controls are blocked by Ultra Secure Mode; nothing was sent to the car",
            RuntimeBlock::SwitchedOff => "Vehicle controls are turned off in Settings → Privacy & Security; nothing was sent to the car",
            RuntimeBlock::ViewOnly => "Aperture is in View-only mode; nothing was sent to the car",
        }
    }
}

/// 0 = not blocked, 1 = Ultra Secure Mode, 2 = Vehicle Controls switched off.
static RUNTIME_BLOCK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Sets the run-time vehicle-controls gate (called at startup and on every change of the
/// `security` settings). Process-wide, like the egress switches.
pub fn set_runtime_block(b: Option<RuntimeBlock>) {
    let v = match b {
        None => 0,
        Some(RuntimeBlock::UltraSecure) => 1,
        Some(RuntimeBlock::SwitchedOff) => 2,
        Some(RuntimeBlock::ViewOnly) => 3,
    };
    RUNTIME_BLOCK.store(v, std::sync::atomic::Ordering::SeqCst);
}

/// The active run-time block, if any. `APERTURE_ULTRA_SECURE=on` always blocks, whatever
/// was set from Settings.
pub fn runtime_block() -> Option<RuntimeBlock> {
    match gate(crate::egress::ultra_secure_locked(), RUNTIME_BLOCK.load(std::sync::atomic::Ordering::SeqCst)) {
        None if crate::ultra_secure::view_only_env_locked() => Some(RuntimeBlock::ViewOnly),
        other => other,
    }
}

fn gate(env_locked: bool, stored: u8) -> Option<RuntimeBlock> {
    match (env_locked, stored) {
        (true, _) | (_, 1) => Some(RuntimeBlock::UltraSecure),
        (_, 2) => Some(RuntimeBlock::SwitchedOff),
        (_, 3) => Some(RuntimeBlock::ViewOnly),
        _ => None,
    }
}

/// `Err` while vehicle controls are blocked at run time. Every path that could send a
/// command (HTTP route, Ion proposals, smart-charging automation) checks this, and
/// `CarControl::execute` checks it again before anything is logged or sent.
pub fn check_runtime() -> Result<(), RuntimeBlock> {
    runtime_block().map_or(Ok(()), Err)
}

/// The status as configured at startup (compile time + env), ignoring the run-time gate.
pub fn configured_status(cfg: &Config) -> Status {
    match &cfg.car_control {
        CarControlConfig::Disabled(r) => Status { status: "disabled", reason: Some(r.as_str()), commands: Vec::new() },
        #[cfg(feature = "car-control")]
        CarControlConfig::Enabled(c) => {
            Status { status: "enabled", reason: None, commands: c.commands.iter().map(|n| n.as_str()).collect() }
        }
    }
}

/// What `Health` / `Settings` report: the configured status, reported as disabled while the
/// run-time gate blocks commands.
pub fn status(cfg: &Config) -> Status {
    let s = configured_status(cfg);
    match runtime_block() {
        Some(b) if s.status == "enabled" => Status { status: "disabled", reason: Some(b.as_str()), commands: Vec::new() },
        _ => s,
    }
}

/// Startup check (car control on only): `TESLAMATEAPI_URL` must resolve to a
/// private Docker-network service under the egress policy
/// (`egress::validate_internal_url`). Anything else refuses to start, so car
/// control is never enabled against a public address. The egress client's
/// resolver re-checks every address again at connect time.
pub async fn validate_startup(cfg: &Config) -> anyhow::Result<()> {
    #[cfg(feature = "car-control")]
    if let CarControlConfig::Enabled(c) = &cfg.car_control {
        use crate::egress::{Purpose, validate_internal_url};
        validate_internal_url(Purpose::TeslaMateApi, &c.url)
            .await
            .map_err(|e| anyhow::anyhow!("car control refused: TESLAMATEAPI_URL is not allowed by the egress policy: {}", e.message))?;
    }
    #[cfg(not(feature = "car-control"))]
    let _ = cfg;
    Ok(())
}

/// One clear startup line either way.
pub fn log_startup(cfg: &Config) {
    match &cfg.car_control {
        CarControlConfig::Disabled(crate::config::DisabledReason::NotCompiled) => tracing::warn!(
            "car control: DISABLED (not compiled in) - APERTURE_CAR_CONTROL=on is ignored because this build has no \
             car-control feature; Aperture is read-only and cannot send any command to the car"
        ),
        CarControlConfig::Disabled(r) => tracing::info!(
            "car control: DISABLED ({}) - Aperture is read-only and cannot send any command to the car",
            r.as_str()
        ),
        #[cfg(feature = "car-control")]
        CarControlConfig::Enabled(c) => tracing::warn!(
            teslamateapi = %c.url_display(),
            commands = %c.commands.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(","),
            "car control: ENABLED - commands are sent through TeslaMateApi after explicit confirmation"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_env_lock_wins() {
        assert_eq!(gate(false, 0), None);
        assert_eq!(gate(false, 1), Some(RuntimeBlock::UltraSecure));
        assert_eq!(gate(false, 2), Some(RuntimeBlock::SwitchedOff));
        // APERTURE_ULTRA_SECURE blocks even when Settings says "not blocked".
        assert_eq!(gate(true, 0), Some(RuntimeBlock::UltraSecure));
        assert_eq!(gate(true, 2), Some(RuntimeBlock::UltraSecure));
        assert_eq!(RuntimeBlock::UltraSecure.as_str(), "Ultra Secure Mode");
        assert!(RuntimeBlock::SwitchedOff.message().contains("nothing was sent"));
    }
}
