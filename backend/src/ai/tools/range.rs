//! `can_i_make_it`: the offline range predictor as a read tool. The result
//! passes through [`crate::ai::privacy::Privacy::scrub_deep`].

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::{Tool, ToolCtx, ToolError, ToolKind, ToolOutput, car_id_prop, nullable, object, parse, typed};
use crate::range::{self, Request};

pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![Arc::new(CanIMakeIt)]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct In {
    car_id: Option<i64>,
    destination: String,
    start_soc: Option<f64>,
    outside_temp_c: Option<f64>,
    round_trip: Option<bool>,
    reserve_pct: Option<f64>,
}

tool!(
    CanIMakeIt,
    "can_i_make_it",
    "Can I make it?",
    ToolKind::Read,
    "Predicts whether the car reaches a destination (and optionally back) on its current charge, offline, from the \
     owner's own drive history: route distance from a matching past drive (else straight line × 1.25), consumption by \
     speed and temperature band, elevation, climate. Returns arrival SoC with a P10–P90 band, a verdict, the minimum \
     departure SoC and, for long trips, DC chargers the owner has used near the route.",
    object(&[
        car_id_prop(),
        ("destination", typed("string", "A geofence name, part of a past destination's address, or \"lat,lon\"")),
        ("start_soc", nullable("number", "Departure SoC % (1..100); null = the car's current level")),
        ("outside_temp_c", nullable("number", "Outside temperature °C; null = live reading, else recent drives")),
        ("round_trip", nullable("boolean", "Also drive back to the start; null = false")),
        ("reserve_pct", nullable("number", "SoC % to keep in reserve at the end (0..50); null = 10")),
    ]),
    run
);

async fn run(ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let i: In = parse(input)?;
    let car = ctx.car(i.car_id).await?;
    let dest = i.destination.trim();
    if dest.is_empty() || dest.chars().count() > 100 {
        return Err(ToolError::Invalid("destination must be 1..100 characters".into()));
    }
    let dest = range::resolve_query(ctx.pool()?, car, dest).await.map_err(|e| match e.status.as_u16() {
        404 => ToolError::NotFound(e.message),
        _ => ToolError::Failed(e.message),
    })?;
    let dest_is_geofence = matches!(dest, range::DestRef::Geofence(_));
    let mut req = Request::new(dest);
    req.start_soc = i.start_soc;
    req.temp_c = i.outside_temp_c;
    req.round_trip = i.round_trip.unwrap_or(false);
    if let Some(r) = i.reserve_pct {
        req.reserve_pct = r;
    }
    req.validate().map_err(ToolError::Invalid)?;
    let p = range::predict(&ctx.st, car, &req).await.map_err(|e| match e.status.as_u16() {
        400 => ToolError::Invalid(e.message),
        404 => ToolError::NotFound(e.message),
        _ => ToolError::Failed(e.message),
    })?;
    let mut v = serde_json::to_value(&p).map_err(|_| ToolError::Failed("serialization".into()))?;
    ctx.privacy.scrub_deep(&mut v);
    // Labels are addresses unless they name a geofence (the live origin label is one).
    if !ctx.privacy.precise {
        let origin_is_geofence = p.origin.source == "live";
        for (key, keep) in [("destination", dest_is_geofence), ("origin", origin_is_geofence)] {
            if !keep && let Some(l) = v[key]["label"].as_str().map(str::to_string) {
                v[key]["label"] = ctx.privacy.address(Some(&l)).map(Value::from).unwrap_or(Value::Null);
            }
        }
    }
    Ok(v.into())
}
