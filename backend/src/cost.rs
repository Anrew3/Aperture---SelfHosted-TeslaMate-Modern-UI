//! Charging cost, mirroring TeslaMate (`TeslaMate.Log.complete_charging_process/1`
//! `put_cost/2` and `TeslaMate.Locations.calculate_charge_costs/1`):
//!
//! * Free supercharging: cost `0` when the session's most common
//!   `fast_charger_type` starts with `"Tesla"` and the car has
//!   `car_settings.free_supercharging`.
//! * `per_kwh`: `session_fee + cost_per_unit × max(energy_used, energy_added)`;
//!   `None` when neither energy is known, or neither fee nor price is set.
//! * `per_minute`: `session_fee + cost_per_unit × duration_min`.
//! * No geofence (or no pricing) → `None`.
//!
//! Results are rounded to 2 decimals, the scale of `charging_processes.cost`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BillingType {
    PerKwh,
    PerMinute,
}

impl BillingType {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "per_kwh" => Some(BillingType::PerKwh),
            "per_minute" => Some(BillingType::PerMinute),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            BillingType::PerKwh => "per_kwh",
            BillingType::PerMinute => "per_minute",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Pricing {
    pub billing_type: BillingType,
    pub cost_per_unit: Option<f64>,
    pub session_fee: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Session {
    pub energy_added_kwh: Option<f64>,
    pub energy_used_kwh: Option<f64>,
    pub duration_min: Option<f64>,
    /// Most common `fast_charger_type` of the session's samples with power > 0.
    pub is_tesla_supercharger: bool,
    pub car_free_supercharging: bool,
}

pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn is_tesla_fast_charger_type(t: Option<&str>) -> bool {
    t.is_some_and(|t| t.starts_with("Tesla"))
}

pub fn charge_cost(session: &Session, pricing: Option<&Pricing>) -> Option<f64> {
    if session.is_tesla_supercharger && session.car_free_supercharging {
        return Some(0.0);
    }
    let p = pricing?;
    if p.cost_per_unit.is_none() && p.session_fee.is_none() {
        return None;
    }
    let variable = match p.billing_type {
        BillingType::PerKwh => {
            let kwh = match (session.energy_used_kwh, session.energy_added_kwh) {
                (Some(u), Some(a)) => u.max(a),
                (Some(u), None) => u,
                (None, Some(a)) => a,
                (None, None) => return None,
            };
            p.cost_per_unit.map(|c| c * kwh)
        }
        BillingType::PerMinute => match session.duration_min {
            Some(m) => p.cost_per_unit.map(|c| c * m),
            None if p.session_fee.is_some() => None,
            None => return None,
        },
    };
    Some(round2(p.session_fee.unwrap_or(0.0) + variable.unwrap_or(0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(added: Option<f64>, used: Option<f64>, min: Option<f64>) -> Session {
        Session { energy_added_kwh: added, energy_used_kwh: used, duration_min: min, ..Default::default() }
    }
    fn kwh(c: Option<f64>, fee: Option<f64>) -> Pricing {
        Pricing { billing_type: BillingType::PerKwh, cost_per_unit: c, session_fee: fee }
    }
    fn min(c: Option<f64>, fee: Option<f64>) -> Pricing {
        Pricing { billing_type: BillingType::PerMinute, cost_per_unit: c, session_fee: fee }
    }

    #[test]
    fn per_kwh_uses_max_of_used_and_added() {
        assert_eq!(charge_cost(&s(Some(10.0), Some(11.5), None), Some(&kwh(Some(0.3), None))), Some(3.45));
        assert_eq!(charge_cost(&s(Some(12.0), Some(11.5), None), Some(&kwh(Some(0.3), None))), Some(3.6));
        assert_eq!(charge_cost(&s(Some(10.0), None, None), Some(&kwh(Some(0.3), Some(1.0)))), Some(4.0));
        assert_eq!(charge_cost(&s(None, Some(10.0), None), Some(&kwh(Some(0.25), None))), Some(2.5));
    }

    #[test]
    fn per_kwh_no_energy_is_unknown() {
        assert_eq!(charge_cost(&s(None, None, Some(30.0)), Some(&kwh(Some(0.3), Some(1.0)))), None);
    }

    #[test]
    fn session_fee_only() {
        assert_eq!(charge_cost(&s(Some(10.0), None, None), Some(&kwh(None, Some(2.5)))), Some(2.5));
        assert_eq!(charge_cost(&s(None, None, Some(10.0)), Some(&min(None, Some(2.5)))), Some(2.5));
    }

    #[test]
    fn per_minute() {
        assert_eq!(charge_cost(&s(Some(30.0), Some(33.0), Some(42.0)), Some(&min(Some(0.26), Some(1.0)))), Some(11.92));
        assert_eq!(charge_cost(&s(None, None, None), Some(&min(Some(0.26), None))), None);
    }

    #[test]
    fn no_pricing_is_unknown() {
        assert_eq!(charge_cost(&s(Some(10.0), Some(11.0), Some(10.0)), None), None);
        assert_eq!(charge_cost(&s(Some(10.0), Some(11.0), Some(10.0)), Some(&kwh(None, None))), None);
    }

    #[test]
    fn free_supercharging() {
        let mut sess = s(Some(40.0), Some(42.0), Some(25.0));
        sess.is_tesla_supercharger = true;
        sess.car_free_supercharging = true;
        assert_eq!(charge_cost(&sess, None), Some(0.0));
        assert_eq!(charge_cost(&sess, Some(&kwh(Some(0.5), None))), Some(0.0));
        sess.car_free_supercharging = false;
        assert_eq!(charge_cost(&sess, Some(&kwh(Some(0.5), None))), Some(21.0));
        assert!(is_tesla_fast_charger_type(Some("Tesla")));
        assert!(is_tesla_fast_charger_type(Some("Tesla_CCS")));
        assert!(!is_tesla_fast_charger_type(Some("Combo")));
        assert!(!is_tesla_fast_charger_type(None));
    }

    #[test]
    fn rounding() {
        assert_eq!(round2(1.005_1), 1.01);
        assert_eq!(charge_cost(&s(Some(7.777), None, None), Some(&kwh(Some(0.3333), None))), Some(2.59));
    }
}
