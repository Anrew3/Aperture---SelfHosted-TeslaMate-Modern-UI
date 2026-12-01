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

pub fn status(cfg: &Config) -> Status {
    match &cfg.car_control {
        CarControlConfig::Disabled(r) => Status { status: "disabled", reason: Some(r.as_str()), commands: Vec::new() },
        #[cfg(feature = "car-control")]
        CarControlConfig::Enabled(c) => {
            Status { status: "enabled", reason: None, commands: c.commands.iter().map(|n| n.as_str()).collect() }
        }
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
