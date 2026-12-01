//! The allowlisted command set, typed parameters and their TeslaMateApi shape.
//!
//! TeslaMateApi v1.25 (`src/v1_TeslaMateAPICarsCommand.go`, `src/webserver.go`):
//! `POST /api/v1/cars/:CarID/command/:Command` forwards the JSON body to Tesla's
//! `/api/1/vehicles/{id}/command/{Command}`; `POST /api/v1/cars/:CarID/wake_up`
//! wakes the car. Both need `Authorization: Bearer <API_TOKEN>`.

use std::time::Duration;

use anyhow::bail;
use serde_json::{Map, Value, json};

use crate::secrets_file::Secret;

/// Every command Aperture can send. Anything else is rejected before it
/// reaches TeslaMateApi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandName {
    WakeUp,
    ChargeStart,
    ChargeStop,
    SetChargeLimit,
    SetChargingAmps,
    ChargePortDoorOpen,
    ChargePortDoorClose,
    AutoConditioningStart,
    AutoConditioningStop,
    SetTemps,
    DoorLock,
    DoorUnlock,
    HonkHorn,
    FlashLights,
    SetScheduledDeparture,
}

impl CommandName {
    pub const ALL: [CommandName; 15] = [
        CommandName::WakeUp,
        CommandName::ChargeStart,
        CommandName::ChargeStop,
        CommandName::SetChargeLimit,
        CommandName::SetChargingAmps,
        CommandName::ChargePortDoorOpen,
        CommandName::ChargePortDoorClose,
        CommandName::AutoConditioningStart,
        CommandName::AutoConditioningStop,
        CommandName::SetTemps,
        CommandName::DoorLock,
        CommandName::DoorUnlock,
        CommandName::HonkHorn,
        CommandName::FlashLights,
        CommandName::SetScheduledDeparture,
    ];

    /// Tesla / TeslaMateApi command name (also Aperture's API name).
    pub fn as_str(self) -> &'static str {
        match self {
            CommandName::WakeUp => "wake_up",
            CommandName::ChargeStart => "charge_start",
            CommandName::ChargeStop => "charge_stop",
            CommandName::SetChargeLimit => "set_charge_limit",
            CommandName::SetChargingAmps => "set_charging_amps",
            CommandName::ChargePortDoorOpen => "charge_port_door_open",
            CommandName::ChargePortDoorClose => "charge_port_door_close",
            CommandName::AutoConditioningStart => "auto_conditioning_start",
            CommandName::AutoConditioningStop => "auto_conditioning_stop",
            CommandName::SetTemps => "set_temps",
            CommandName::DoorLock => "door_lock",
            CommandName::DoorUnlock => "door_unlock",
            CommandName::HonkHorn => "honk_horn",
            CommandName::FlashLights => "flash_lights",
            CommandName::SetScheduledDeparture => "set_scheduled_departure",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

/// A validated command with typed parameters.
#[derive(Clone, Debug, PartialEq)]
pub enum CarCommand {
    /// Commands without parameters.
    Simple(CommandName),
    SetChargeLimit { percent: u8 },
    SetChargingAmps { charging_amps: u8 },
    SetTemps { driver_temp: f64, passenger_temp: f64 },
    SetScheduledDeparture { enable: bool, departure_time: u16, preconditioning_enabled: bool, off_peak_charging_enabled: bool },
}

pub const CHARGE_LIMIT: (u8, u8) = (50, 100);
pub const CHARGING_AMPS: (u8, u8) = (1, 48);
pub const TEMP_C: (f64, f64) = (15.0, 28.0);

fn int(p: &Map<String, Value>, k: &str, (lo, hi): (i64, i64)) -> Result<i64, String> {
    let v = p.get(k).ok_or_else(|| format!("{k} is required"))?;
    match v.as_i64() {
        Some(n) if (lo..=hi).contains(&n) => Ok(n),
        _ => Err(format!("{k} must be an integer {lo}..{hi}")),
    }
}

fn temp(p: &Map<String, Value>, k: &str) -> Result<Option<f64>, String> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_f64() {
            Some(t) if t.is_finite() && (TEMP_C.0..=TEMP_C.1).contains(&t) => Ok(Some((t * 2.0).round() / 2.0)),
            _ => Err(format!("{k} must be {}..{} °C", TEMP_C.0, TEMP_C.1)),
        },
    }
}

fn boolean(p: &Map<String, Value>, k: &str) -> Result<bool, String> {
    p.get(k).and_then(Value::as_bool).ok_or_else(|| format!("{k} must be true or false"))
}

impl CarCommand {
    /// Builds a command from its name and JSON params. Unknown or extra keys are rejected.
    pub fn from_params(name: CommandName, params: Option<&Value>) -> Result<Self, String> {
        let empty = Map::new();
        let p = match params {
            None | Some(Value::Null) => &empty,
            Some(Value::Object(m)) => m,
            Some(_) => return Err("params must be an object".into()),
        };
        let allowed: &[&str] = match name {
            CommandName::SetChargeLimit => &["percent"],
            CommandName::SetChargingAmps => &["charging_amps"],
            CommandName::SetTemps => &["driver_temp", "passenger_temp"],
            CommandName::SetScheduledDeparture => {
                &["enable", "departure_time", "preconditioning_enabled", "off_peak_charging_enabled"]
            }
            _ => &[],
        };
        if let Some(k) = p.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(format!("{} does not take parameter {k:?}", name.as_str()));
        }
        Ok(match name {
            CommandName::SetChargeLimit => CarCommand::SetChargeLimit {
                percent: int(p, "percent", (CHARGE_LIMIT.0.into(), CHARGE_LIMIT.1.into()))? as u8,
            },
            CommandName::SetChargingAmps => CarCommand::SetChargingAmps {
                charging_amps: int(p, "charging_amps", (CHARGING_AMPS.0.into(), CHARGING_AMPS.1.into()))? as u8,
            },
            CommandName::SetTemps => {
                let driver = temp(p, "driver_temp")?.ok_or("driver_temp is required")?;
                CarCommand::SetTemps { driver_temp: driver, passenger_temp: temp(p, "passenger_temp")?.unwrap_or(driver) }
            }
            CommandName::SetScheduledDeparture => CarCommand::SetScheduledDeparture {
                enable: boolean(p, "enable")?,
                departure_time: int(p, "departure_time", (0, 1439))? as u16,
                preconditioning_enabled: boolean(p, "preconditioning_enabled")?,
                off_peak_charging_enabled: boolean(p, "off_peak_charging_enabled")?,
            },
            other => CarCommand::Simple(other),
        })
    }

    pub fn name(&self) -> CommandName {
        match self {
            CarCommand::Simple(n) => *n,
            CarCommand::SetChargeLimit { .. } => CommandName::SetChargeLimit,
            CarCommand::SetChargingAmps { .. } => CommandName::SetChargingAmps,
            CarCommand::SetTemps { .. } => CommandName::SetTemps,
            CarCommand::SetScheduledDeparture { .. } => CommandName::SetScheduledDeparture,
        }
    }

    /// Params as Aperture's API names them (for the audit log).
    pub fn params(&self) -> Value {
        match *self {
            CarCommand::Simple(_) => json!({}),
            CarCommand::SetChargeLimit { percent } => json!({ "percent": percent }),
            CarCommand::SetChargingAmps { charging_amps } => json!({ "charging_amps": charging_amps }),
            CarCommand::SetTemps { driver_temp, passenger_temp } => {
                json!({ "driver_temp": driver_temp, "passenger_temp": passenger_temp })
            }
            CarCommand::SetScheduledDeparture { enable, departure_time, preconditioning_enabled, off_peak_charging_enabled } => {
                json!({ "enable": enable, "departure_time": departure_time,
                        "preconditioning_enabled": preconditioning_enabled,
                        "off_peak_charging_enabled": off_peak_charging_enabled })
            }
        }
    }

    /// TeslaMateApi path (relative to its base URL) and the Tesla JSON body.
    pub fn upstream(&self, car_id: i64) -> (String, Value) {
        let path = match self.name() {
            CommandName::WakeUp => format!("/api/v1/cars/{car_id}/wake_up"),
            n => format!("/api/v1/cars/{car_id}/command/{}", n.as_str()),
        };
        let body = match *self {
            CarCommand::SetScheduledDeparture { enable, departure_time, preconditioning_enabled, off_peak_charging_enabled } => {
                // Tesla's shape; "finish charging by departure" = off-peak window ending at departure.
                json!({
                    "enable": enable,
                    "departure_time": departure_time,
                    "preconditioning_enabled": preconditioning_enabled,
                    "preconditioning_weekdays_only": false,
                    "off_peak_charging_enabled": off_peak_charging_enabled,
                    "off_peak_charging_weekdays_only": false,
                    "end_off_peak_time": departure_time,
                })
            }
            _ => self.params(),
        };
        (path, body)
    }
}

// --------------------------------------------------------------- config

/// Read only when `APERTURE_CAR_CONTROL=on` in a `car-control` build.
#[derive(Clone)]
pub struct TeslaMateApiConfig {
    /// Base URL, e.g. `http://teslamateapi:8080` (no trailing slash).
    pub url: String,
    /// TeslaMateApi's `API_TOKEN`.
    pub token: Secret,
    /// Allowlist (`APERTURE_CAR_COMMANDS`, default all).
    pub commands: Vec<CommandName>,
    pub timeout: Duration,
    /// Minimum gap between two commands to the same car.
    pub min_interval: Duration,
}

pub const MIN_INTERVAL: Duration = Duration::from_secs(3);

impl std::fmt::Debug for TeslaMateApiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TeslaMateApiConfig")
            .field("url", &self.url_display())
            .field("token", &"<redacted>")
            .field("commands", &self.commands)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl TeslaMateApiConfig {
    pub fn from_lookup(get: &impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let Some(url) = get("TESLAMATEAPI_URL") else {
            bail!("APERTURE_CAR_CONTROL=on requires TESLAMATEAPI_URL (e.g. http://teslamateapi:8080)");
        };
        if !(url.starts_with("http://") || url.starts_with("https://")) || url.contains(char::is_whitespace) {
            bail!("TESLAMATEAPI_URL must be an http:// or https:// URL");
        }
        let url = url.trim_end_matches('/').to_string();
        let Some(token) = get("TESLAMATEAPI_TOKEN") else {
            bail!("APERTURE_CAR_CONTROL=on requires TESLAMATEAPI_TOKEN (TeslaMateApi's API_TOKEN)");
        };
        if token.len() < 32 {
            tracing::warn!("TESLAMATEAPI_TOKEN is shorter than 32 characters; TeslaMateApi recommends a longer API_TOKEN");
        }
        let commands = match get("APERTURE_CAR_COMMANDS") {
            None => CommandName::ALL.to_vec(),
            Some(list) => {
                let mut out = Vec::new();
                for name in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    let Some(c) = CommandName::parse(name) else {
                        bail!(
                            "APERTURE_CAR_COMMANDS: unknown command {name:?} (allowed: {})",
                            CommandName::ALL.map(|c| c.as_str()).join(", ")
                        );
                    };
                    if !out.contains(&c) {
                        out.push(c);
                    }
                }
                if out.is_empty() {
                    bail!("APERTURE_CAR_COMMANDS is empty; set APERTURE_CAR_CONTROL=off instead");
                }
                out
            }
        };
        let timeout = match get("APERTURE_CAR_COMMAND_TIMEOUT_SECS") {
            None => Duration::from_secs(15),
            Some(v) => match v.parse::<u64>() {
                Ok(s) if (1..=120).contains(&s) => Duration::from_secs(s),
                _ => bail!("APERTURE_CAR_COMMAND_TIMEOUT_SECS must be 1..120"),
            },
        };
        Ok(Self { url, token: Secret::new(token), commands, timeout, min_interval: MIN_INTERVAL })
    }

    /// Scheme + host + port only (never a path, query or userinfo), for logs.
    pub fn url_display(&self) -> String {
        match self.url.split_once("://") {
            Some((scheme, r)) => {
                let host = r.split(['/', '?', '#']).next().unwrap_or("");
                let host = host.rsplit('@').next().unwrap_or(host);
                format!("{scheme}://{host}")
            }
            None => "<invalid>".into(),
        }
    }

    pub fn allows(&self, c: CommandName) -> bool {
        self.commands.contains(&c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn p(v: Value) -> Option<Value> {
        Some(v)
    }

    #[test]
    fn names_roundtrip() {
        for c in CommandName::ALL {
            assert_eq!(CommandName::parse(c.as_str()), Some(c));
        }
        assert_eq!(CommandName::parse("remote_start_drive"), None);
        assert_eq!(CommandName::parse("actuate_trunk"), None);
    }

    #[test]
    fn typed_params() {
        use CommandName::*;
        assert_eq!(CarCommand::from_params(ChargeStart, None), Ok(CarCommand::Simple(ChargeStart)));
        assert!(CarCommand::from_params(ChargeStart, p(json!({"x": 1})).as_ref()).is_err());
        assert_eq!(
            CarCommand::from_params(SetChargeLimit, p(json!({"percent": 80})).as_ref()),
            Ok(CarCommand::SetChargeLimit { percent: 80 })
        );
        for bad in [json!({"percent": 49}), json!({"percent": 101}), json!({"percent": 80.5}), json!({}), json!({"percent": "80"})] {
            assert!(CarCommand::from_params(SetChargeLimit, Some(&bad)).is_err(), "{bad}");
        }
        assert!(CarCommand::from_params(SetChargingAmps, p(json!({"charging_amps": 0})).as_ref()).is_err());
        assert!(CarCommand::from_params(SetChargingAmps, p(json!({"charging_amps": 49})).as_ref()).is_err());
        assert_eq!(
            CarCommand::from_params(SetTemps, p(json!({"driver_temp": 21.3})).as_ref()),
            Ok(CarCommand::SetTemps { driver_temp: 21.5, passenger_temp: 21.5 })
        );
        assert!(CarCommand::from_params(SetTemps, p(json!({"driver_temp": 30})).as_ref()).is_err());
        assert!(CarCommand::from_params(SetTemps, p(json!([1])).as_ref()).is_err());
        let dep = json!({"enable": true, "departure_time": 450, "preconditioning_enabled": true, "off_peak_charging_enabled": false});
        let c = CarCommand::from_params(SetScheduledDeparture, Some(&dep)).unwrap();
        let (path, body) = c.upstream(1);
        assert_eq!(path, "/api/v1/cars/1/command/set_scheduled_departure");
        assert_eq!(body["end_off_peak_time"], 450);
        assert!(CarCommand::from_params(SetScheduledDeparture, p(json!({"enable": true, "departure_time": 1440, "preconditioning_enabled": true, "off_peak_charging_enabled": false})).as_ref()).is_err());
    }

    #[test]
    fn upstream_paths() {
        assert_eq!(CarCommand::Simple(CommandName::WakeUp).upstream(3).0, "/api/v1/cars/3/wake_up");
        let (path, body) = CarCommand::SetChargeLimit { percent: 90 }.upstream(2);
        assert_eq!(path, "/api/v1/cars/2/command/set_charge_limit");
        assert_eq!(body, json!({"percent": 90}));
        assert_eq!(CarCommand::Simple(CommandName::DoorLock).upstream(2).1, json!({}));
    }

    fn conf(pairs: &[(&str, &str)]) -> anyhow::Result<TeslaMateApiConfig> {
        let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        TeslaMateApiConfig::from_lookup(&|k: &str| m.get(k).cloned())
    }

    #[test]
    fn config_allowlist() {
        let base = [("TESLAMATEAPI_URL", "http://teslamateapi:8080/"), ("TESLAMATEAPI_TOKEN", "<API_TOKEN>")];
        let c = conf(&base).unwrap();
        assert_eq!(c.commands.len(), CommandName::ALL.len());
        assert_eq!(c.url, "http://teslamateapi:8080");
        let mut env = base.to_vec();
        env.push(("APERTURE_CAR_COMMANDS", " charge_start, charge_stop ,charge_start"));
        let c = conf(&env).unwrap();
        assert_eq!(c.commands, vec![CommandName::ChargeStart, CommandName::ChargeStop]);
        assert!(c.allows(CommandName::ChargeStop) && !c.allows(CommandName::DoorUnlock));
        let mut env = base.to_vec();
        env.push(("APERTURE_CAR_COMMANDS", "charge_start,remote_start_drive"));
        assert!(conf(&env).is_err());
        assert!(conf(&[("TESLAMATEAPI_URL", "ftp://x"), ("TESLAMATEAPI_TOKEN", "t")]).is_err());
        assert!(conf(&[("TESLAMATEAPI_URL", "http://teslamateapi:8080")]).is_err());
        let c = conf(&[("TESLAMATEAPI_URL", "https://user:pw@teslamateapi:8080/x?y"), ("TESLAMATEAPI_TOKEN", "t")]).unwrap();
        assert_eq!(c.url_display(), "https://teslamateapi:8080");
        assert!(!format!("{c:?}").contains("pw"));
    }
}
