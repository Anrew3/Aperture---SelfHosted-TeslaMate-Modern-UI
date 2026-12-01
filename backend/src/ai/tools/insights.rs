//! Insights read tools: thin wrappers over the `crate::insights` service
//! functions (battery health, vampire drain, energy breakdown, savings,
//! trips, recap). Results pass through [`crate::ai::privacy::Privacy::scrub_deep`].

use std::sync::Arc;

use serde::Deserialize;
use serde::Serialize;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolError, ToolKind, ToolOutput, car_id_prop, day_or_iso, nullable, object, parse};
use crate::insights::{self, InsightSettings, Period};

pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(GetBatteryHealth),
        Arc::new(GetVampireDrain),
        Arc::new(GetEnergyBreakdown),
        Arc::new(GetSavings),
        Arc::new(ListTrips),
        Arc::new(GetRecap),
    ]
}

fn window_props() -> [(&'static str, Value); 3] {
    [
        car_id_prop(),
        ("from", nullable("string", "Start (inclusive), YYYY-MM-DD or ISO-8601 UTC; null = no lower bound")),
        ("to", nullable("string", "End (exclusive), YYYY-MM-DD or ISO-8601 UTC; null = no upper bound")),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowIn {
    car_id: Option<i64>,
    from: Option<String>,
    to: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CarOnly {
    car_id: Option<i64>,
}

/// Serializes a service result and applies the privacy policy.
fn out(ctx: &ToolCtx, car: i64, key: &str, v: impl Serialize) -> Result<ToolOutput, ToolError> {
    let mut v = serde_json::to_value(v).map_err(|_| ToolError::Failed("serialization".into()))?;
    ctx.privacy.scrub_deep(&mut v);
    let mut o = json!({"car_id": car, "currency": ctx.currency});
    o[key] = v;
    Ok(o.into())
}

async fn window(ctx: &ToolCtx, input: Value) -> Result<(i64, insights::Window), ToolError> {
    let i: WindowIn = parse(input)?;
    let car = ctx.car(i.car_id).await?;
    Ok((car, (day_or_iso(i.from.as_deref(), "from")?, day_or_iso(i.to.as_deref(), "to")?)))
}

tool!(
    GetBatteryHealth,
    "get_battery_health",
    "Battery health",
    ToolKind::Read,
    "Battery health estimate from charging sessions: projected range at 100 %, estimated capacity and degradation \
     over time (monthly medians).",
    object(&[car_id_prop()]),
    battery_health
);

async fn battery_health(ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let i: CarOnly = parse(input)?;
    let car = ctx.car(i.car_id).await?;
    out(ctx, car, "battery", insights::battery_health(ctx.pool()?, car).await?)
}

tool!(
    GetVampireDrain,
    "get_vampire_drain",
    "Vampire drain",
    ToolKind::Read,
    "Range and charge lost while parked (idle periods ≥ 1 h) in a window: per-period loss, totals, and fitted drain \
     rates while asleep vs awake.",
    object(&window_props()),
    vampire_drain
);

async fn vampire_drain(ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let (car, w) = window(ctx, input).await?;
    let v = insights::vampire_drain(ctx.pool()?, car, w).await?;
    // Keep the answer compact: the newest 20 periods are enough to explain it.
    let mut val = serde_json::to_value(&v).map_err(|_| ToolError::Failed("serialization".into()))?;
    if let Some(p) = val.get_mut("periods").and_then(Value::as_array_mut)
        && p.len() > 20
    {
        p.drain(..p.len() - 20);
    }
    out(ctx, car, "vampire_drain", val)
}

tool!(
    GetEnergyBreakdown,
    "get_energy_breakdown",
    "Energy breakdown",
    ToolKind::Read,
    "Where the energy went in a window: driving, idle drain and charging losses (grid kWh vs kWh added).",
    object(&window_props()),
    energy_breakdown
);

async fn energy_breakdown(ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let (car, w) = window(ctx, input).await?;
    out(ctx, car, "energy", insights::energy_breakdown(ctx.pool()?, car, w).await?)
}

tool!(
    GetSavings,
    "get_savings",
    "Savings & CO₂",
    ToolKind::Read,
    "Fuel-cost and CO₂ savings versus a comparable petrol car for a window, using the owner's insight settings \
     (fuel price, consumption, grid intensity). Money in the app currency.",
    object(&window_props()),
    savings
);

async fn savings(ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let (car, w) = window(ctx, input).await?;
    let s = InsightSettings::load(&ctx.st.kv).await;
    out(ctx, car, "savings", insights::savings(ctx.pool()?, car, w, &s).await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TripsIn {
    car_id: Option<i64>,
    from: Option<String>,
    to: Option<String>,
    limit: Option<i64>,
}

tool!(
    ListTrips,
    "list_trips",
    "Trips",
    ToolKind::Read,
    "Road trips (chains of drives with charging stops) whose first drive starts in the window, newest first: \
     start/end/farthest place, km, kWh, Wh/km, charging stops (DC), cost, durations.",
    object(&[
        car_id_prop(),
        ("from", nullable("string", "Start (inclusive), YYYY-MM-DD; null = no lower bound")),
        ("to", nullable("string", "End (exclusive), YYYY-MM-DD; null = no upper bound")),
        ("limit", nullable("integer", "Max trips, 1..20; null = 10")),
    ]),
    trips
);

async fn trips(ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let i: TripsIn = parse(input)?;
    let car = ctx.car(i.car_id).await?;
    let s = InsightSettings::load(&ctx.st.kv).await;
    let list = insights::list_trips(
        ctx.pool()?,
        car,
        day_or_iso(i.from.as_deref(), "from")?,
        day_or_iso(i.to.as_deref(), "to")?,
        &s,
    )
    .await?;
    let n = list.len();
    let limit = i.limit.unwrap_or(10).clamp(1, 20) as usize;
    let page: Vec<_> = list.into_iter().take(limit).collect();
    let mut o = out(ctx, car, "trips", page)?;
    o.value["matched"] = json!(n);
    Ok(o)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecapIn {
    car_id: Option<i64>,
    year: String,
    month: Option<String>,
}

tool!(
    GetRecap,
    "get_recap",
    "Recap",
    ToolKind::Read,
    "The monthly or yearly recap (\"Wrapped\"): distance, energy, efficiency, cost, top places, records and \
     per-bucket series for a year (month null) or one month.",
    object(&[
        car_id_prop(),
        ("year", super::typed("string", "Year, e.g. 2026")),
        ("month", nullable("string", "Month 1..12; null = the whole year")),
    ]),
    recap
);

async fn recap(ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let i: RecapIn = parse(input)?;
    let car = ctx.car(i.car_id).await?;
    let period = Period::parse(Some(&i.year), i.month.as_deref()).map_err(ToolError::Invalid)?;
    let s = InsightSettings::load(&ctx.st.kv).await;
    out(ctx, car, "recap", insights::recap(ctx.pool()?, car, period, &s).await?)
}
