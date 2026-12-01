//! CO₂ and money saved vs a petrol car, from static settings only.

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::settings::InsightSettings;
use crate::{db::round, time::Ts};

/// Tank-to-wheel CO₂ of petrol, kg per litre.
pub const PETROL_KG_CO2_PER_L: f64 = 2.31;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Savings {
    pub car_id: i64,
    pub from: Option<Ts>,
    pub to: Option<Ts>,
    pub distance_km: f64,
    pub ev_kwh: f64,
    pub ev_cost: Option<f64>,
    pub uncosted_kwh: f64,
    pub petrol_litres: f64,
    pub petrol_cost: f64,
    pub saved: Option<f64>,
    pub ev_co2_kg: f64,
    pub petrol_co2_kg: f64,
    pub co2_saved_kg: f64,
    pub settings: InsightSettings,
}

/// One charge for savings: grid kWh and its cost (if known).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CostedKwh {
    pub kwh: f64,
    pub cost: Option<f64>,
}

pub fn compute(
    car_id: i64,
    window: (Option<DateTime<Utc>>, Option<DateTime<Utc>>),
    distance_km: f64,
    charges: &[CostedKwh],
    s: &InsightSettings,
) -> Savings {
    let ev_kwh: f64 = charges.iter().map(|c| c.kwh).sum();
    let uncosted: f64 = charges.iter().filter(|c| c.cost.is_none()).map(|c| c.kwh).sum();
    let ev_cost = charges.iter().filter_map(|c| c.cost).fold(None, |a: Option<f64>, c| Some(a.unwrap_or(0.0) + c));
    let litres = distance_km * s.petrol_l_per_100km / 100.0;
    let petrol_cost = litres * s.petrol_price_per_l;
    let ev_co2 = ev_kwh * s.grid_co2_g_per_kwh / 1000.0;
    let petrol_co2 = litres * PETROL_KG_CO2_PER_L;
    Savings {
        car_id,
        from: window.0.map(Ts),
        to: window.1.map(Ts),
        distance_km: round(distance_km, 2),
        ev_kwh: round(ev_kwh, 2),
        ev_cost: ev_cost.map(|c| round(c, 2)),
        uncosted_kwh: round(uncosted, 2),
        petrol_litres: round(litres, 2),
        petrol_cost: round(petrol_cost, 2),
        // With no known cost at all, "saved" would be overstated: report null.
        saved: ev_cost.map(|c| round(petrol_cost - c, 2)),
        ev_co2_kg: round(ev_co2, 1),
        petrol_co2_kg: round(petrol_co2, 1),
        co2_saved_kg: round(petrol_co2 - ev_co2, 1),
        settings: *s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn petrol_comparison() {
        let s = InsightSettings { petrol_l_per_100km: 8.0, petrol_price_per_l: 2.0, grid_co2_g_per_kwh: 400.0, ..Default::default() };
        let charges = [CostedKwh { kwh: 150.0, cost: Some(30.0) }, CostedKwh { kwh: 50.0, cost: None }, CostedKwh { kwh: 20.0, cost: Some(0.0) }];
        let r = compute(1, (None, None), 1000.0, &charges, &s);
        assert_eq!(r.petrol_litres, 80.0);
        assert_eq!(r.petrol_cost, 160.0);
        assert_eq!(r.ev_kwh, 220.0);
        assert_eq!(r.ev_cost, Some(30.0));
        assert_eq!(r.uncosted_kwh, 50.0);
        assert_eq!(r.saved, Some(130.0));
        assert_eq!(r.ev_co2_kg, 88.0);
        assert_eq!(r.petrol_co2_kg, 184.8);
        assert_eq!(r.co2_saved_kg, 96.8);
    }

    #[test]
    fn unknown_costs_give_null_saved() {
        let r = compute(1, (None, None), 100.0, &[CostedKwh { kwh: 15.0, cost: None }], &InsightSettings::default());
        assert_eq!(r.saved, None);
        assert_eq!(r.ev_cost, None);
        assert_eq!(r.petrol_litres, 8.0);
        let r = compute(1, (None, None), 0.0, &[], &InsightSettings::default());
        assert_eq!((r.petrol_cost, r.co2_saved_kg), (0.0, 0.0));
    }
}
