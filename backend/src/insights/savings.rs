//! CO₂ and money saved vs the comparison gas car.
//!
//! Gas cost is computed per drive: distance × L/100 km ÷ 100 × the gas price
//! of that drive's day (the EIA week, converted with the ECB rate when needed,
//! else "My price"). EV cost is the sum of known charging costs (TeslaMate,
//! geofence time-of-use tariffs, manual edits, DCFC Tracker); sessions without a
//! cost make the result "incomplete".

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;

use super::settings::{InsightSettings, PriceSource};
use crate::{
    db::round,
    fuel::{ComparisonVehicle, FuelContext, classes::FuelGrade, eia::EiaArea},
    time::Ts,
};

/// Tank-to-wheel CO₂ of gasoline, kg per litre (km units; see `fuel::units`).
pub const GASOLINE_KG_CO2_PER_L: f64 = crate::fuel::units::GASOLINE_KG_CO2_PER_L;

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct FxUsed {
    pub source: &'static str,
    pub currency: String,
    pub date: NaiveDate,
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct FuelUsed {
    pub vehicle: ComparisonVehicle,
    pub price_source: PriceSource,
    pub grade: FuelGrade,
    pub area: Option<EiaArea>,
    pub avg_price_per_l: Option<f64>,
    pub eia_km: f64,
    pub fallback_km: f64,
    pub fx: Option<FxUsed>,
}

#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct Savings {
    pub car_id: i64,
    pub from: Option<Ts>,
    pub to: Option<Ts>,
    pub distance_km: f64,
    pub ev_kwh: f64,
    pub ev_cost: Option<f64>,
    pub uncosted_kwh: f64,
    pub ev_cost_complete: bool,
    pub petrol_litres: f64,
    pub petrol_cost: f64,
    pub saved: Option<f64>,
    pub ev_co2_kg: f64,
    pub petrol_co2_kg: f64,
    pub co2_saved_kg: f64,
    pub petrol_co2_kg_per_l: f64,
    pub fuel: FuelUsed,
    pub settings: InsightSettings,
}

/// One charge for savings: grid kWh and its cost (if known).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CostedKwh {
    pub kwh: f64,
    pub cost: Option<f64>,
}

/// One drive for savings: the day it started and its distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveKm {
    pub day: NaiveDate,
    pub km: f64,
}

pub fn compute(
    car_id: i64,
    window: (Option<DateTime<Utc>>, Option<DateTime<Utc>>),
    drives: &[DriveKm],
    charges: &[CostedKwh],
    s: &InsightSettings,
    ctx: &FuelContext,
) -> Savings {
    let ev_kwh: f64 = charges.iter().map(|c| c.kwh).sum();
    let uncosted: f64 = charges.iter().filter(|c| c.cost.is_none()).map(|c| c.kwh).sum();
    let ev_cost = charges.iter().filter_map(|c| c.cost).fold(None, |a: Option<f64>, c| Some(a.unwrap_or(0.0) + c));
    let l100 = ctx.vehicle.l_per_100km;
    let (mut distance, mut litres, mut gas_cost, mut eia_km, mut fallback_km) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let mut fx_date: Option<NaiveDate> = None;
    for d in drives.iter().filter(|d| d.km.is_finite() && d.km > 0.0) {
        let l = d.km * l100 / 100.0;
        let p = ctx.book.price(d.day);
        distance += d.km;
        litres += l;
        gas_cost += l * p.per_l;
        if p.eia {
            eia_km += d.km;
        } else if ctx.book.source == PriceSource::Eia {
            fallback_km += d.km;
        }
        if let Some(fd) = p.fx_date {
            fx_date = Some(fx_date.map_or(fd, |x| x.max(fd)));
        }
    }
    let ev_co2 = ev_kwh * s.grid_co2_g_per_kwh / 1000.0;
    let gas_co2 = litres * ctx.co2_kg_per_l;
    let fx = match (&ctx.book.fx, fx_date) {
        (crate::fuel::FxMode::Ecb(cur, _), Some(date)) => Some(FxUsed { source: "ecb", currency: cur.clone(), date }),
        _ => None,
    };
    Savings {
        car_id,
        from: window.0.map(Ts),
        to: window.1.map(Ts),
        distance_km: round(distance, 2),
        ev_kwh: round(ev_kwh, 2),
        ev_cost: ev_cost.map(|c| round(c, 2)),
        uncosted_kwh: round(uncosted, 2),
        ev_cost_complete: uncosted <= 0.0,
        petrol_litres: round(litres, 2),
        petrol_cost: round(gas_cost, 2),
        // With no known cost at all, "saved" would be overstated: report null.
        saved: ev_cost.map(|c| round(gas_cost - c, 2)),
        ev_co2_kg: round(ev_co2, 1),
        petrol_co2_kg: round(gas_co2, 1),
        co2_saved_kg: round(gas_co2 - ev_co2, 1),
        petrol_co2_kg_per_l: round(ctx.co2_kg_per_l, 3),
        fuel: FuelUsed {
            vehicle: ctx.vehicle.clone(),
            price_source: ctx.book.source,
            grade: ctx.vehicle.grade,
            area: ctx.area,
            avg_price_per_l: (litres > 0.0).then(|| round(gas_cost / litres, 3)),
            eia_km: round(eia_km, 2),
            fallback_km: round(fallback_km, 2),
            fx,
        },
        settings: *s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fuel::{FxMode, PriceBook, resolve_vehicle, units},
        insights::settings::VehicleMode,
    };

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn custom(l100: f64, price: f64) -> (InsightSettings, FuelContext) {
        let s = InsightSettings {
            vehicle_mode: VehicleMode::Custom,
            petrol_l_per_100km: l100,
            petrol_price_per_l: price,
            grid_co2_g_per_kwh: 400.0,
            ..Default::default()
        };
        let ctx = FuelContext::manual(&s);
        (s, ctx)
    }

    #[test]
    fn gas_comparison() {
        let (s, ctx) = custom(8.0, 2.0);
        let charges = [CostedKwh { kwh: 150.0, cost: Some(30.0) }, CostedKwh { kwh: 50.0, cost: None }, CostedKwh { kwh: 20.0, cost: Some(0.0) }];
        let drives = [DriveKm { day: d("2026-11-01"), km: 600.0 }, DriveKm { day: d("2026-11-02"), km: 400.0 }];
        let r = compute(1, (None, None), &drives, &charges, &s, &ctx);
        assert_eq!(r.distance_km, 1000.0);
        assert_eq!(r.petrol_litres, 80.0);
        assert_eq!(r.petrol_cost, 160.0);
        assert_eq!(r.ev_kwh, 220.0);
        assert_eq!(r.ev_cost, Some(30.0));
        assert_eq!(r.uncosted_kwh, 50.0);
        assert!(!r.ev_cost_complete);
        assert_eq!(r.saved, Some(130.0));
        assert_eq!(r.ev_co2_kg, 88.0);
        assert_eq!(r.petrol_co2_kg, 184.8);
        assert_eq!(r.co2_saved_kg, 96.8);
        assert_eq!(r.fuel.avg_price_per_l, Some(2.0));
        assert_eq!((r.fuel.eia_km, r.fuel.fallback_km), (0.0, 0.0));
    }

    #[test]
    fn unknown_costs_give_null_saved() {
        let (s, ctx) = custom(8.0, 1.8);
        let r = compute(1, (None, None), &[DriveKm { day: d("2026-11-01"), km: 100.0 }], &[CostedKwh { kwh: 15.0, cost: None }], &s, &ctx);
        assert_eq!(r.saved, None);
        assert_eq!(r.ev_cost, None);
        assert_eq!(r.petrol_litres, 8.0);
        let r = compute(1, (None, None), &[], &[], &s, &ctx);
        assert_eq!((r.petrol_cost, r.co2_saved_kg, r.fuel.avg_price_per_l), (0.0, 0.0, None));
        assert!(r.ev_cost_complete);
    }

    /// 100 mi in a 25 MPG car = 4 US gal; at $3.00/gal that is $12.00 whatever the units.
    #[test]
    fn mpg_and_weekly_prices() {
        let s = InsightSettings { vehicle_mode: VehicleMode::Custom, petrol_l_per_100km: units::mpg_to_l_per_100km(25.0), ..Default::default() };
        let mut ctx = FuelContext::manual(&s);
        ctx.co2_kg_per_l = units::co2_kg_per_l("mi");
        ctx.book = PriceBook {
            source: PriceSource::Eia,
            manual_per_l: 9.99,
            weeks: vec![(d("2026-10-26"), 3.0), (d("2026-11-02"), 4.0)],
            fx: FxMode::Usd,
        };
        let km = 100.0 * units::KM_PER_MI;
        // one drive in each week: the price of *that* week applies
        let drives = [DriveKm { day: d("2026-10-30"), km }, DriveKm { day: d("2026-11-03"), km }];
        let r = compute(1, (None, None), &drives, &[CostedKwh { kwh: 60.0, cost: Some(9.0) }], &s, &ctx);
        assert!((r.petrol_litres - 8.0 * units::L_PER_US_GAL).abs() < 0.01);
        assert_eq!(r.petrol_cost, 28.0); // 4 gal × $3 + 4 gal × $4
        assert_eq!(r.saved, Some(19.0));
        assert!((r.petrol_co2_kg - 8.0 * 8.887).abs() < 0.1);
        assert_eq!(r.fuel.price_source, PriceSource::Eia);
        assert_eq!(r.fuel.fallback_km, 0.0);
        // a drive before the first EIA week uses "My price" and is counted as fallback
        let early = [DriveKm { day: d("2026-10-01"), km: 10.0 }];
        let r = compute(1, (None, None), &early, &[], &s, &ctx);
        assert_eq!((r.fuel.eia_km, r.fuel.fallback_km), (0.0, 10.0));
        assert!((r.fuel.avg_price_per_l.unwrap() - 9.99).abs() < 1e-9);
    }

    #[test]
    fn eur_conversion_uses_the_drive_day_rate() {
        let s = InsightSettings { vehicle_mode: VehicleMode::Custom, petrol_l_per_100km: 10.0, ..Default::default() };
        let mut ctx = FuelContext::manual(&s);
        ctx.book = PriceBook {
            source: PriceSource::Eia,
            manual_per_l: 2.0,
            weeks: vec![(d("2026-11-02"), units::L_PER_US_GAL)], // $1.00 / L
            fx: FxMode::Ecb("EUR".into(), vec![(d("2026-11-02"), 0.9), (d("2026-11-04"), 0.8)]),
        };
        let drives = [DriveKm { day: d("2026-11-03"), km: 100.0 }, DriveKm { day: d("2026-11-05"), km: 100.0 }];
        let r = compute(1, (None, None), &drives, &[], &s, &ctx);
        assert_eq!(r.petrol_cost, 17.0); // 10 L × 0.90 + 10 L × 0.80
        assert_eq!(r.fuel.fx, Some(FxUsed { source: "ecb", currency: "EUR".into(), date: d("2026-11-04") }));
        assert_eq!(r.fuel.vehicle, resolve_vehicle(&s, None));
    }
}
