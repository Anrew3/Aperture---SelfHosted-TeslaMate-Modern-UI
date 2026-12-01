//! Vehicle read tools over `crate::vehicle`. They never trigger an NHTSA request and never
//! include the VIN, not even masked: the model gets the decoded model info only.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolError, ToolKind, ToolOutput, car_id_prop, object, parse};
use crate::vehicle;

pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![Arc::new(GetVehicleProfile), Arc::new(GetChargingAdvice)]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CarOnly {
    car_id: Option<i64>,
}

/// Removes every VIN-shaped field (full or masked) and applies the privacy policy.
fn clean(ctx: &ToolCtx, mut v: Value) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(o) => {
                o.retain(|k, _| !k.contains("vin"));
                o.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    strip(&mut v);
    ctx.privacy.scrub_deep(&mut v);
    v
}

async fn load(ctx: &ToolCtx, input: Value) -> Result<(i64, vehicle::VehicleReport), ToolError> {
    let i: CarOnly = parse(input)?;
    let car = ctx.car(i.car_id).await?;
    let pool = ctx.pool()?;
    // allow_fetch = false: a tool call never sends anything to NHTSA.
    let r = vehicle::report(&ctx.st, pool, car, false).await?.ok_or_else(|| ToolError::NotFound("no such car".into()))?;
    Ok((car, r))
}

tool!(
    GetVehicleProfile,
    "get_vehicle_profile",
    "Vehicle profile",
    ToolKind::Read,
    "The car's decoded identity and specs (no VIN): model, model year, factory, drive unit, battery type and \
     chemistry, the matched spec (nominal usable kWh, EPA range, rated Wh/km, peak DC kW, warranty terms, confidence), \
     wheel/tyre sizes, the warranty tracker (time and distance left), battery health against the nominal capacity and \
     rated vs real efficiency.",
    object(&[car_id_prop()]),
    vehicle_profile
);

async fn vehicle_profile(ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let (car, r) = load(ctx, input).await?;
    let mut p = serde_json::to_value(&r.profile).map_err(|_| ToolError::Failed("serialization".into()))?;
    if let Some(o) = p.as_object_mut() {
        // Keep the decoded fields; the NHTSA block is summarised by `filled` / `cross_check` only.
        o.remove("nhtsa");
        if let Some(sp) = o.get_mut("spec").and_then(Value::as_object_mut) {
            sp.remove("sources");
        }
    }
    let v = json!({
        "car_id": car,
        "profile": p,
        "warranty": r.warranty,
        "battery": r.battery,
        "efficiency": r.efficiency,
    });
    Ok(clean(ctx, v).into())
}

tool!(
    GetChargingAdvice,
    "get_charging_advice",
    "Charging advice",
    ToolKind::Read,
    "Chemistry-aware charging advice for the car (LFP: charge to 100 % at least weekly; NCA/NMC: about 80 % daily) \
     and the DC charging-curve check: sessions starting at ≤ 40 % whose peak power was below half the rated peak.",
    object(&[car_id_prop()]),
    charging_advice
);

async fn charging_advice(ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let (car, r) = load(ctx, input).await?;
    let mut curve = serde_json::to_value(&r.charging_curve).map_err(|_| ToolError::Failed("serialization".into()))?;
    if let Some(s) = curve.get_mut("slow").and_then(Value::as_array_mut) {
        s.truncate(5);
        // Addresses (not geofence names) follow the location-sharing setting.
        for x in s.iter_mut() {
            if x["geofence_id"].is_null()
                && let Some(n) = x["place_name"].as_str().map(str::to_string)
            {
                x["place_name"] = ctx.privacy.address(Some(&n)).map(Value::from).unwrap_or(Value::Null);
            }
        }
    }
    let v = json!({
        "car_id": car,
        "model": r.profile.model_name,
        "model_year": r.profile.model_year,
        "chemistry": r.profile.chemistry,
        "chemistry_source": r.profile.chemistry_source,
        "advice": r.advice,
        "charging_curve": curve,
    });
    Ok(clean(ctx, v).into())
}
