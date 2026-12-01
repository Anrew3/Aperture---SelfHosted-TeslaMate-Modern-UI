//! Contract for the car command routes. They exist only in `car-control` builds with
//! `APERTURE_CAR_CONTROL=on` (404 otherwise), but they are always part of
//! `docs/openapi.json`, so the request body is always generated for the web UI.

use std::collections::BTreeMap;

use serde::Deserialize;
use utoipa::ToSchema;

/// One command parameter: a number or a boolean.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, ToSchema)]
#[serde(untagged)]
pub enum CommandParam {
    Number(f64),
    Bool(bool),
}

/// `POST /api/v1/cars/{id}/commands/{command}` body.
#[derive(Deserialize, Debug, Default, ToSchema, garde::Validate)]
#[serde(deny_unknown_fields)]
pub struct CarCommandRequest {
    /// Must be `true`: the user confirmed this exact command (400 `confirmation_required` otherwise).
    #[serde(default)]
    #[garde(skip)]
    pub confirm: Option<bool>,
    /// Typed per command (e.g. `{"percent": 80}` for `set_charge_limit`); unknown keys are refused.
    #[serde(default)]
    #[garde(custom(params_shape))]
    pub params: Option<BTreeMap<String, CommandParam>>,
}

fn params_shape(v: &Option<BTreeMap<String, CommandParam>>, _: &()) -> garde::Result {
    let Some(m) = v else { return Ok(()) };
    if m.len() > 8 {
        return Err(garde::Error::new("at most 8 parameters"));
    }
    if m.keys().any(|k| !(1..=40).contains(&k.len()) || !k.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')) {
        return Err(garde::Error::new("parameter names are 1..40 characters of a-z and _"));
    }
    if m.values().any(|p| matches!(p, CommandParam::Number(n) if !n.is_finite())) {
        return Err(garde::Error::new("parameters must be finite numbers or booleans"));
    }
    Ok(())
}

impl CarCommandRequest {
    /// The params as the JSON object `CarCommand::from_params` reads.
    pub fn params_value(&self) -> Option<serde_json::Value> {
        self.params.as_ref().map(|m| {
            serde_json::Value::Object(
                m.iter()
                    .map(|(k, v)| {
                        let v = match *v {
                            CommandParam::Number(n) => serde_json::Number::from_f64(n).map_or(serde_json::Value::Null, serde_json::Value::Number),
                            CommandParam::Bool(b) => serde_json::Value::Bool(b),
                        };
                        // Integers stay integers (`percent: 80`, not `80.0`).
                        let v = match v.as_f64() {
                            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => serde_json::Value::from(f as i64),
                            _ => v,
                        };
                        (k.clone(), v)
                    })
                    .collect(),
            )
        })
    }
}

/// Mirrors `control::CommandResult` (compiled only with `car-control`).
#[derive(ToSchema)]
#[schema(as = CommandResult)]
#[allow(dead_code)]
pub struct CommandResultDoc {
    /// Audit log id.
    id: i64,
    car_id: i64,
    command: CommandNameDoc,
    ok: bool,
    reason: Option<String>,
    at: crate::time::Ts,
}

/// Mirrors `control::CommandLogEntry` (compiled only with `car-control`).
#[derive(ToSchema)]
#[schema(as = CommandLogEntry)]
#[allow(dead_code)]
pub struct CommandLogEntryDoc {
    id: i64,
    at: crate::time::Ts,
    car_id: i64,
    user: Option<String>,
    /// `ui` or `agent`.
    via: String,
    command: CommandNameDoc,
    params: BTreeMap<String, CommandParam>,
    /// `pending` | `ok` | `failed` (car refused) | `error` (not delivered).
    result: String,
    detail: Option<String>,
    duration_ms: Option<i32>,
}

/// The allowlistable car commands (`APERTURE_CAR_COMMANDS`).
#[derive(ToSchema)]
#[schema(as = CarCommandName, rename_all = "snake_case")]
#[allow(dead_code)]
pub enum CommandNameDoc {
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

/// `?limit=&car_id=` of the command log.
#[derive(Deserialize, Default, Debug, utoipa::IntoParams, garde::Validate)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct LogQuery {
    /// 1..500, default 50.
    #[garde(range(min = 1, max = 500))]
    #[param(minimum = 1, maximum = 500)]
    pub limit: Option<i64>,
    #[garde(range(min = 1))]
    #[param(minimum = 1)]
    pub car_id: Option<i64>,
}

/// Send one allowlisted command to the car (after the user confirmed it).
#[utoipa::path(
    post,
    path = "/api/v1/cars/{id}/commands/{command}",
    tag = "commands",
    params(
        ("id" = i64, Path, minimum = 1, description = "Car id"),
        ("command" = CommandNameDoc, Path, description = "Command name"),
    ),
    request_body = CarCommandRequest,
    responses(
        (status = 200, description = "The car accepted (or refused) the command", body = CommandResultDoc),
        (status = 404, description = "Car control is not enabled, or no such car/command", body = ErrorBody),
        (status = 409, description = "`vehicle_controls_blocked` (Ultra Secure, View-only or switched off)", body = ErrorBody),
    )
)]
#[allow(dead_code)]
pub fn execute() {}

/// The command audit log, newest first.
#[utoipa::path(
    get,
    path = "/api/v1/commands/log",
    tag = "commands",
    params(LogQuery),
    responses(
        (status = 200, description = "Audit log entries", body = Vec<CommandLogEntryDoc>),
        (status = 404, description = "Car control is not enabled", body = ErrorBody),
    )
)]
#[allow(dead_code)]
pub fn log() {}

use crate::error::ErrorBody;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_round_trip() {
        let r: CarCommandRequest = serde_json::from_str(r#"{"confirm":true,"params":{"percent":80,"enable":true,"t":21.5}}"#).unwrap();
        assert_eq!(r.params_value().unwrap(), serde_json::json!({"percent": 80, "enable": true, "t": 21.5}));
        assert!(serde_json::from_str::<CarCommandRequest>(r#"{"confirm":true,"params":{"x":"a"}}"#).is_err());
        assert!(serde_json::from_str::<CarCommandRequest>(r#"{"confirm":true,"extra":1}"#).is_err());
    }
}
