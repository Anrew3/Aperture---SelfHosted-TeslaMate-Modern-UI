//! Per-car notification state machine over the MQTT live state.
//!
//! Pure: feed it each [`LiveState`] snapshot with [`Machine::observe`] and call
//! [`Machine::tick`] periodically for the time-based events. The first snapshot of
//! a car only sets the baseline, so a restart (MQTT retained values) does not
//! re-send old news.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::mqtt::LiveState;

/// Minimum time between two notifications of the same kind for one car.
pub const COOLDOWN: Duration = Duration::minutes(10);
/// "Plugged in but not charging" fires after this long.
pub const PLUGGED_GRACE: Duration = Duration::minutes(10);
/// "Left unplugged below X %" fires after this long parked.
pub const UNPLUGGED_GRACE: Duration = Duration::minutes(30);
/// TeslaMate `center_display_state` while Sentry Mode shows its alert.
pub const DISPLAY_SENTRY: f64 = 7.0;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum NotifyEvent {
    ChargeComplete,
    PluggedNotCharging,
    UnpluggedBelow,
    SentryTriggered,
    UpdateAvailable,
    /// Smart-charging automation gave up (car-control builds only).
    SmartChargeFailed,
}

impl NotifyEvent {
    pub const ALL: [NotifyEvent; 6] = [
        NotifyEvent::ChargeComplete,
        NotifyEvent::PluggedNotCharging,
        NotifyEvent::UnpluggedBelow,
        NotifyEvent::SentryTriggered,
        NotifyEvent::UpdateAvailable,
        NotifyEvent::SmartChargeFailed,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            NotifyEvent::ChargeComplete => "charge_complete",
            NotifyEvent::PluggedNotCharging => "plugged_not_charging",
            NotifyEvent::UnpluggedBelow => "unplugged_below",
            NotifyEvent::SentryTriggered => "sentry_triggered",
            NotifyEvent::UpdateAvailable => "update_available",
            NotifyEvent::SmartChargeFailed => "smart_charge_failed",
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Notification {
    pub event: NotifyEvent,
    pub car_id: i64,
    pub car_name: Option<String>,
    pub title: String,
    pub message: String,
    pub at: DateTime<Utc>,
}

#[derive(Default, Debug)]
struct Track {
    prev: Option<LiveState>,
    plugged_idle_since: Option<DateTime<Utc>>,
    plugged_notified: bool,
    unplugged_low_since: Option<DateTime<Utc>>,
    unplugged_notified: bool,
    update_notified: Option<String>,
    last_fired: HashMap<NotifyEvent, DateTime<Utc>>,
}

#[derive(Debug)]
pub struct Machine {
    cars: HashMap<i64, Track>,
    pub unplugged_below_pct: f64,
}

impl Default for Machine {
    fn default() -> Self {
        Self::new(50.0)
    }
}

fn is(s: &LiveState, state: &str) -> bool {
    s.state.as_deref() == Some(state)
}

fn below_limit(s: &LiveState) -> bool {
    match (s.battery_level, s.charge_limit_soc) {
        (Some(b), Some(l)) => b < l - 1.0,
        _ => false,
    }
}

fn pct(v: Option<f64>) -> String {
    v.map(|v| format!("{v:.0}%")).unwrap_or_else(|| "?".into())
}

impl Machine {
    pub fn new(unplugged_below_pct: f64) -> Self {
        Self { cars: HashMap::new(), unplugged_below_pct }
    }

    fn emit(t: &mut Track, out: &mut Vec<Notification>, s: &LiveState, event: NotifyEvent, title: &str, message: String, now: DateTime<Utc>) {
        if t.last_fired.get(&event).is_some_and(|last| now - *last < COOLDOWN) {
            return;
        }
        t.last_fired.insert(event, now);
        out.push(Notification {
            event,
            car_id: s.car_id,
            car_name: s.display_name.clone(),
            title: title.to_string(),
            message,
            at: now,
        });
    }

    /// Feeds one snapshot; returns the notifications it triggers.
    pub fn observe(&mut self, s: &LiveState, now: DateTime<Utc>) -> Vec<Notification> {
        let threshold = self.unplugged_below_pct;
        let t = self.cars.entry(s.car_id).or_default();
        let mut out = Vec::new();
        let Some(prev) = t.prev.replace(s.clone()) else {
            // Baseline only: remember what is already known.
            if s.update_available == Some(true) {
                t.update_notified = Some(s.update_version.clone().unwrap_or_default());
            }
            Self::timers(t, s, threshold, now, &mut out, false);
            return out;
        };

        // Charge complete: left `charging` while still plugged in, at (or near) the limit.
        if is(&prev, "charging") && s.state.is_some() && !is(s, "charging") && s.plugged_in != Some(false) && !below_limit(s) {
            let added = s.charge_energy_added.or(prev.charge_energy_added);
            let msg = match added {
                Some(kwh) => format!("Charged to {} (+{kwh:.1} kWh).", pct(s.battery_level)),
                None => format!("Charged to {}.", pct(s.battery_level)),
            };
            Self::emit(t, &mut out, s, NotifyEvent::ChargeComplete, "Charge complete", msg, now);
        }

        // Sentry: the display switches to the Sentry alert while Sentry Mode is on.
        if s.sentry_mode == Some(true)
            && s.center_display_state == Some(DISPLAY_SENTRY)
            && prev.center_display_state != Some(DISPLAY_SENTRY)
        {
            let at = s.geofence.as_deref().map(|g| format!(" at {g}")).unwrap_or_default();
            Self::emit(t, &mut out, s, NotifyEvent::SentryTriggered, "Sentry Mode triggered", format!("Sentry Mode recorded an event{at}."), now);
        }

        // Software update: once per version.
        if s.update_available == Some(true) {
            let v = s.update_version.clone().unwrap_or_default();
            if t.update_notified.as_deref() != Some(v.as_str()) {
                t.update_notified = Some(v.clone());
                let msg = if v.is_empty() { "A software update is available.".to_string() } else { format!("Software update {v} is available.") };
                Self::emit(t, &mut out, s, NotifyEvent::UpdateAvailable, "Software update available", msg, now);
            }
        } else if s.update_available == Some(false) {
            t.update_notified = None;
        }

        Self::timers(t, s, threshold, now, &mut out, true);
        out
    }

    /// Re-evaluates time-based events against the last snapshot of each car.
    pub fn tick(&mut self, now: DateTime<Utc>) -> Vec<Notification> {
        let threshold = self.unplugged_below_pct;
        let mut out = Vec::new();
        for t in self.cars.values_mut() {
            if let Some(s) = t.prev.clone() {
                Self::timers(t, &s, threshold, now, &mut out, true);
            }
        }
        out
    }

    fn timers(t: &mut Track, s: &LiveState, threshold: f64, now: DateTime<Utc>, out: &mut Vec<Notification>, fire: bool) {
        // Plugged in but not charging (and no scheduled start ahead).
        let scheduled_ahead = s.scheduled_charging_start_time.is_some_and(|ts| ts.0 > now);
        let plugged_idle = s.plugged_in == Some(true) && !is(s, "charging") && below_limit(s) && !scheduled_ahead;
        if s.plugged_in == Some(false) {
            t.plugged_notified = false;
        }
        if plugged_idle {
            let since = *t.plugged_idle_since.get_or_insert(now);
            if fire && !t.plugged_notified && now - since >= PLUGGED_GRACE {
                t.plugged_notified = true;
                let msg = format!("Plugged in at {} but not charging (limit {}).", pct(s.battery_level), pct(s.charge_limit_soc));
                Self::emit(t, out, s, NotifyEvent::PluggedNotCharging, "Plugged in, not charging", msg, now);
            }
        } else {
            t.plugged_idle_since = None;
        }

        // Left unplugged below the threshold while parked.
        let parked = s.state.is_some() && !is(s, "driving") && !is(s, "charging");
        let low = s.battery_level.is_some_and(|b| b < threshold);
        if s.plugged_in == Some(true) || is(s, "driving") {
            t.unplugged_notified = false;
        }
        if parked && s.plugged_in == Some(false) && low {
            let since = *t.unplugged_low_since.get_or_insert(now);
            if fire && !t.unplugged_notified && now - since >= UNPLUGGED_GRACE {
                t.unplugged_notified = true;
                let msg = format!("Parked and unplugged at {} (below {threshold:.0}%).", pct(s.battery_level));
                Self::emit(t, out, s, NotifyEvent::UnpluggedBelow, "Not plugged in", msg, now);
            }
        } else {
            t.unplugged_low_since = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Ts;

    fn t0() -> DateTime<Utc> {
        crate::time::parse_iso("2026-11-30T18:00:00Z").unwrap()
    }
    fn st(state: &str, soc: f64, plugged: bool) -> LiveState {
        LiveState {
            car_id: 1,
            display_name: Some("Demo".into()),
            state: Some(state.into()),
            battery_level: Some(soc),
            charge_limit_soc: Some(80.0),
            plugged_in: Some(plugged),
            update_available: Some(false),
            sentry_mode: Some(false),
            ..Default::default()
        }
    }
    fn events(v: &[Notification]) -> Vec<NotifyEvent> {
        v.iter().map(|n| n.event).collect()
    }

    #[test]
    fn charge_complete_once() {
        let mut m = Machine::default();
        assert!(m.observe(&st("charging", 60.0, true), t0()).is_empty(), "baseline");
        let mut done = st("online", 80.0, true);
        done.charge_energy_added = Some(15.04);
        let n = m.observe(&done, t0() + Duration::minutes(90));
        assert_eq!(events(&n), vec![NotifyEvent::ChargeComplete]);
        assert_eq!(n[0].message, "Charged to 80% (+15.0 kWh).");
        assert_eq!(n[0].car_name.as_deref(), Some("Demo"));
        assert!(m.observe(&st("asleep", 80.0, true), t0() + Duration::minutes(120)).is_empty());
        // Unplugged mid-charge: not "complete".
        let mut m = Machine::default();
        m.observe(&st("charging", 60.0, true), t0());
        m.observe(&st("charging", 62.0, true), t0() + Duration::minutes(1));
        assert!(m.observe(&st("online", 62.0, false), t0() + Duration::minutes(2)).is_empty());
    }

    #[test]
    fn plugged_not_charging_after_grace() {
        let mut m = Machine::default();
        m.observe(&st("online", 40.0, false), t0());
        assert!(m.observe(&st("online", 40.0, true), t0() + Duration::minutes(1)).is_empty());
        assert!(m.tick(t0() + Duration::minutes(5)).is_empty());
        let n = m.tick(t0() + Duration::minutes(12));
        assert_eq!(events(&n), vec![NotifyEvent::PluggedNotCharging]);
        assert!(m.tick(t0() + Duration::minutes(40)).is_empty(), "once per plug-in");
        // A scheduled charge start ahead suppresses it.
        let mut m = Machine::default();
        let mut s = st("online", 40.0, true);
        s.scheduled_charging_start_time = Some(Ts(t0() + Duration::hours(5)));
        m.observe(&s, t0());
        m.observe(&s, t0() + Duration::minutes(1));
        assert!(m.tick(t0() + Duration::minutes(30)).is_empty());
        // At the limit it is fine.
        let mut m = Machine::default();
        m.observe(&st("online", 80.0, true), t0());
        assert!(m.tick(t0() + Duration::minutes(30)).is_empty());
    }

    #[test]
    fn unplugged_below_threshold() {
        let mut m = Machine::new(50.0);
        m.observe(&st("driving", 35.0, false), t0());
        assert!(m.observe(&st("online", 35.0, false), t0() + Duration::minutes(1)).is_empty());
        assert!(m.tick(t0() + Duration::minutes(20)).is_empty());
        assert_eq!(events(&m.tick(t0() + Duration::minutes(32))), vec![NotifyEvent::UnpluggedBelow]);
        assert!(m.tick(t0() + Duration::minutes(90)).is_empty());
        // Above the threshold: nothing.
        let mut m = Machine::new(30.0);
        m.observe(&st("online", 35.0, false), t0());
        assert!(m.tick(t0() + Duration::hours(3)).is_empty());
    }

    #[test]
    fn sentry_and_update() {
        let mut m = Machine::default();
        let mut s = st("online", 70.0, false);
        s.sentry_mode = Some(true);
        s.center_display_state = Some(0.0);
        s.update_available = Some(true);
        s.update_version = Some("2026.44.1".into());
        assert!(m.observe(&s, t0()).is_empty(), "known update at startup is not re-sent");
        s.center_display_state = Some(7.0);
        assert_eq!(events(&m.observe(&s, t0() + Duration::minutes(1))), vec![NotifyEvent::SentryTriggered]);
        s.center_display_state = Some(0.0);
        m.observe(&s, t0() + Duration::minutes(2));
        s.center_display_state = Some(7.0);
        assert!(m.observe(&s, t0() + Duration::minutes(3)).is_empty(), "cooldown");
        s.update_version = Some("2026.44.2".into());
        let n = m.observe(&s, t0() + Duration::minutes(4));
        assert_eq!(events(&n), vec![NotifyEvent::UpdateAvailable]);
        assert!(n[0].message.contains("2026.44.2"));
        assert!(m.observe(&s, t0() + Duration::minutes(30)).is_empty());
    }
}
