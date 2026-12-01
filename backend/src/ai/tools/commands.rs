//! Car commands as PROPOSALS. This module exists only in `car-control`
//! builds, and the tool is only registered when car control is switched on at
//! run time (`AppState.control` is `Some`). The tool never talks to the car:
//! it stores a proposal; applying it (the user's tap) runs the car-commands
//! service (`CarControl::execute`) with `ConfirmedBy { via: "agent" }`, so the
//! allowlist, rate limit and command audit log all apply.

use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Tool, ToolCtx, ToolError, ToolKind, ToolOutput, car_id_prop, nullable, object, parse, string_enum, typed};
use crate::{
    ai::proposals::{self, Kind, NewProposal},
    control::{CarCommand, CommandName},
};

/// Commands the assistant may propose (the departure schedule has its own proposal).
fn proposable(c: CommandName) -> bool {
    c != CommandName::SetScheduledDeparture
}

pub fn label(c: CommandName) -> &'static str {
    match c {
        CommandName::WakeUp => "Wake the car",
        CommandName::ChargeStart => "Start charging",
        CommandName::ChargeStop => "Stop charging",
        CommandName::SetChargeLimit => "Set charge limit",
        CommandName::SetChargingAmps => "Set charging current",
        CommandName::ChargePortDoorOpen => "Open charge port",
        CommandName::ChargePortDoorClose => "Close charge port",
        CommandName::AutoConditioningStart => "Start climate",
        CommandName::AutoConditioningStop => "Stop climate",
        CommandName::SetTemps => "Set cabin temperature",
        CommandName::DoorLock => "Lock",
        CommandName::DoorUnlock => "Unlock",
        CommandName::HonkHorn => "Honk horn",
        CommandName::FlashLights => "Flash lights",
        CommandName::SetScheduledDeparture => "Set scheduled departure",
    }
}

pub struct ProposeCarCommand {
    allowed: Vec<CommandName>,
}

impl ProposeCarCommand {
    /// `None` when no command is proposable (then the tool is not registered).
    pub fn new(allowed: &[CommandName]) -> Option<Self> {
        let allowed: Vec<CommandName> = allowed.iter().copied().filter(|c| proposable(*c)).collect();
        (!allowed.is_empty()).then_some(Self { allowed })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct In {
    car_id: Option<i64>,
    command: String,
    percent: Option<i64>,
    charging_amps: Option<i64>,
    driver_temp_c: Option<f64>,
    passenger_temp_c: Option<f64>,
    reason: String,
}

impl Tool for ProposeCarCommand {
    fn name(&self) -> &'static str {
        "propose_car_command"
    }
    fn label(&self) -> &'static str {
        "Proposed car command"
    }
    fn description(&self) -> &'static str {
        "Proposes ONE command to the car (e.g. set the charge limit, start climate, lock). It does NOT send \
         anything: the owner reviews the proposal in Aperture and taps Apply, which sends it through the car-control \
         service (allowlist, rate limit, audit log). Only the listed commands exist. Parameters: set_charge_limit needs \
         percent (50..100); set_charging_amps needs charging_amps (1..48); set_temps needs driver_temp_c (15..28 °C, \
         passenger optional). Leave unused parameters null."
    }
    fn input_schema(&self) -> Value {
        let names: Vec<&str> = self.allowed.iter().map(|c| c.as_str()).collect();
        object(&[
            car_id_prop(),
            ("command", string_enum(&names, "The command")),
            ("percent", nullable("integer", "set_charge_limit: 50..100")),
            ("charging_amps", nullable("integer", "set_charging_amps: 1..48")),
            ("driver_temp_c", nullable("number", "set_temps: driver °C, 15..28")),
            ("passenger_temp_c", nullable("number", "set_temps: passenger °C; null = same as driver")),
            ("reason", typed("string", "One sentence the owner sees: why")),
        ])
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Proposal
    }
    fn call<'a>(&'a self, ctx: &'a ToolCtx, input: Value) -> BoxFuture<'a, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            // Ultra Secure Mode / the Vehicle Controls switch: no car proposal is created at all.
            crate::control::check_runtime().map_err(|b| ToolError::Failed(b.message().to_string()))?;
            let i: In = parse(input)?;
            let name = CommandName::parse(&i.command)
                .filter(|c| self.allowed.contains(c))
                .ok_or_else(|| ToolError::Invalid(format!("{} is not an allowed command", i.command)))?;
            let mut p = Map::new();
            match name {
                CommandName::SetChargeLimit => {
                    p.insert("percent".into(), json!(i.percent));
                }
                CommandName::SetChargingAmps => {
                    p.insert("charging_amps".into(), json!(i.charging_amps));
                }
                CommandName::SetTemps => {
                    p.insert("driver_temp".into(), json!(i.driver_temp_c));
                    if let Some(t) = i.passenger_temp_c {
                        p.insert("passenger_temp".into(), json!(t));
                    }
                }
                _ => {}
            }
            // Validate exactly like the command endpoint does.
            let cmd = CarCommand::from_params(name, Some(&Value::Object(p))).map_err(ToolError::Invalid)?;
            let car = ctx.car(i.car_id).await?;
            let mut after = json!({"command": label(name)});
            if let Value::Object(m) = cmd.params() {
                for (k, v) in m {
                    after[k] = v;
                }
            }
            let summary = match &cmd {
                CarCommand::SetChargeLimit { percent } => format!("Set the charge limit to {percent}%."),
                CarCommand::SetChargingAmps { charging_amps } => format!("Set the charging current to {charging_amps} A."),
                CarCommand::SetTemps { driver_temp, .. } => format!("Set the cabin temperature to {driver_temp} °C."),
                _ => format!("{}.", label(name)),
            };
            proposals::create(
                ctx,
                NewProposal {
                    kind: Kind::CarCommand,
                    title: label(name).into(),
                    summary,
                    reason: Some(i.reason),
                    payload: json!({"car_id": car, "command": name.as_str(), "params": cmd.params()}),
                    before: None,
                    after: Some(after),
                    target_type: "car",
                    target_id: Some(car),
                },
            )
            .await
        })
    }
}
