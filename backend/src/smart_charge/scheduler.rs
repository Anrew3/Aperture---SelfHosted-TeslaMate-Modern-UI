//! Smart-charging automation: starts and stops charging for the plan.
//!
//! Only compiled with the `car-control` feature, and only started when car
//! control is enabled at run time ([`spawn`] returns `None` otherwise). Every
//! command goes through [`CarControl::execute`], so the allowlist, the per-car
//! rate limit and the command audit log (`via: "smart_charge"`) all apply.
//!
//! The decision logic is a pure state machine ([`Machine`]) driven by an
//! [`Observation`] and an explicit `now`, so tests use a fake clock and a mock
//! actuator; it never retries endlessly (exponential backoff, then `failed`
//! plus one notification until the situation changes).

use std::{collections::HashMap, sync::Mutex, time::Duration as StdDuration};

use chrono::{DateTime, Duration, Utc};
use futures_util::future::BoxFuture;

use super::{Automation, Evaluation, Inputs, LastCommand, SmartChargeSettings, Status, evaluate, gather};
use crate::{
    control::{CarCommand, CarControl, CommandError, CommandName, ConfirmedBy},
    notify::{Notification, NotifyEvent},
    state::AppState,
    time::Ts,
};

/// How long the live state gets to follow a command before it counts as failed.
pub const CONFIRM_WINDOW: Duration = Duration::minutes(3);
/// Consecutive failures before giving up.
pub const MAX_FAILURES: u32 = 5;
/// Periodic re-plan, on top of live-state changes.
pub const TICK: StdDuration = StdDuration::from_secs(60);
/// `via` in the command audit log.
pub const VIA: &str = "smart_charge";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    WakeUp,
    SetChargeLimit(u8),
    ChargeStart,
    ChargeStop,
}

impl Cmd {
    pub fn name(self) -> &'static str {
        self.command().name().as_str()
    }

    pub fn command(self) -> CarCommand {
        match self {
            Cmd::WakeUp => CarCommand::Simple(CommandName::WakeUp),
            Cmd::SetChargeLimit(p) => CarCommand::SetChargeLimit { percent: p },
            Cmd::ChargeStart => CarCommand::Simple(CommandName::ChargeStart),
            Cmd::ChargeStop => CarCommand::Simple(CommandName::ChargeStop),
        }
    }
}

/// The result of sending one command.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Ok,
    /// The car answered but refused (e.g. asleep).
    Refused(Option<String>),
    /// Not delivered (TeslaMateApi / egress / audit error, not allowlisted).
    Error(String),
    /// The per-car rate limit: try again soon, not a failure.
    RateLimited(StdDuration),
}

/// What the machine sees on each step.
#[derive(Clone, Debug, PartialEq)]
pub struct Observation {
    /// Smart charging and automation on, not paused.
    pub active: bool,
    pub paused: bool,
    /// Changes when the situation changes (plug, geofence, departure, target, settings): resets failures.
    pub context: String,
    pub plugged_in: bool,
    pub has_plan: bool,
    pub in_window: bool,
    pub charging: bool,
    pub asleep: bool,
    pub soc: f64,
    pub target: f64,
    pub charge_limit: Option<f64>,
    pub can_wake: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Awaiting {
    cmd: Cmd,
    deadline: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Machine {
    state: &'static str,
    message: Option<String>,
    context: Option<String>,
    failures: u32,
    retry_at: Option<DateTime<Utc>>,
    awaiting: Option<Awaiting>,
    last: Option<LastCommand>,
    notified: bool,
    notify_pending: Option<String>,
}

fn limit_for(target: f64) -> u8 {
    let (lo, hi) = crate::control::CHARGE_LIMIT;
    (target.round() as i64).clamp(lo as i64, hi as i64) as u8
}

fn satisfied(cmd: Cmd, o: &Observation) -> bool {
    match cmd {
        Cmd::WakeUp => !o.asleep,
        Cmd::SetChargeLimit(p) => o.charge_limit.is_some_and(|l| (l - f64::from(p)).abs() < 0.5),
        Cmd::ChargeStart => o.charging,
        Cmd::ChargeStop => !o.charging,
    }
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            state: "inactive",
            message: None,
            context: None,
            failures: 0,
            retry_at: None,
            awaiting: None,
            last: None,
            notified: false,
            notify_pending: None,
        }
    }
}

impl Machine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> &'static str {
        self.state
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }

    fn reset(&mut self) {
        self.failures = 0;
        self.retry_at = None;
        self.awaiting = None;
        self.notified = false;
        self.message = None;
        if self.state == "failed" || self.state == "backoff" {
            self.state = "waiting";
        }
    }

    fn set(&mut self, state: &'static str, message: Option<String>) {
        self.state = state;
        self.message = message;
    }

    /// One decision. Returns the command to send now, if any; the caller sends
    /// it and reports back with [`Machine::record`].
    pub fn step(&mut self, o: &Observation, now: DateTime<Utc>) -> Option<Cmd> {
        if !o.active {
            self.reset();
            self.context = None;
            self.set(if o.paused { "paused" } else { "inactive" }, None);
            return None;
        }
        if self.context.as_deref() != Some(o.context.as_str()) {
            self.reset();
            self.context = Some(o.context.clone());
        }
        if !o.plugged_in {
            self.awaiting = None;
            self.set("blocked", Some("Not plugged in".into()));
            return None;
        }
        if !o.has_plan {
            self.awaiting = None;
            self.set("blocked", Some("No plan here: not at a geofence with a rate schedule".into()));
            return None;
        }
        if self.state == "failed" {
            return None;
        }
        let want_charge = o.in_window && o.soc < o.target;

        if let Some(a) = self.awaiting.clone() {
            let still_wanted = match a.cmd {
                Cmd::ChargeStart | Cmd::SetChargeLimit(_) | Cmd::WakeUp => want_charge,
                Cmd::ChargeStop => !want_charge,
            };
            if satisfied(a.cmd, o) {
                self.awaiting = None;
                self.failures = 0;
                self.retry_at = None;
            } else if !still_wanted {
                self.awaiting = None;
            } else if now < a.deadline {
                self.set(if want_charge { "charging" } else { "waiting" }, Some("Waiting for the car to respond".into()));
                return None;
            } else {
                self.awaiting = None;
                self.fail(now, format!("{} had no effect", a.cmd.name()));
                if self.state == "failed" {
                    return None;
                }
            }
        }
        if let Some(r) = self.retry_at {
            if now < r {
                self.state = "backoff";
                return None;
            }
            self.retry_at = None;
        }

        let limit = limit_for(o.target);
        let cmd = if want_charge && !o.charging {
            if o.asleep && o.can_wake {
                Some(Cmd::WakeUp)
            } else if o.charge_limit.is_none_or(|l| (l - f64::from(limit)).abs() >= 0.5) {
                Some(Cmd::SetChargeLimit(limit))
            } else {
                Some(Cmd::ChargeStart)
            }
        } else if !want_charge && o.charging {
            Some(Cmd::ChargeStop)
        } else {
            None
        };
        match cmd {
            Some(c) => {
                self.awaiting = Some(Awaiting { cmd: c, deadline: now + CONFIRM_WINDOW });
                self.set(if want_charge { "charging" } else { "waiting" }, None);
            }
            None if want_charge => self.set("charging", None),
            None if o.soc >= o.target => self.set("done", None),
            None => self.set("waiting", None),
        }
        cmd
    }

    /// Records what happened to a command [`Machine::step`] asked for.
    pub fn record(&mut self, cmd: Cmd, outcome: &Outcome, now: DateTime<Utc>) {
        let (ok, detail) = match outcome {
            Outcome::Ok => (true, None),
            Outcome::Refused(r) => (false, Some(r.clone().unwrap_or_else(|| "refused by the car".into()))),
            Outcome::Error(e) => (false, Some(e.clone())),
            Outcome::RateLimited(d) => {
                self.awaiting = None;
                self.retry_at = Some(now + Duration::from_std(*d).unwrap_or(Duration::seconds(3)));
                return;
            }
        };
        self.last = Some(LastCommand { command: cmd.name(), at: Ts(now), ok, detail: detail.clone() });
        if !ok {
            self.awaiting = None;
            self.fail(now, format!("{}: {}", cmd.name(), detail.unwrap_or_default()));
        }
    }

    fn fail(&mut self, now: DateTime<Utc>, why: String) {
        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            self.retry_at = None;
            self.set("failed", Some(format!("Gave up after {} attempts ({why}). Pause and resume, or replug, to try again.", self.failures)));
            if !self.notified {
                self.notified = true;
                self.notify_pending = Some(why);
            }
        } else {
            let wait = Duration::minutes(1 << (self.failures - 1).min(6));
            let at = now + wait;
            self.retry_at = Some(at);
            self.set("backoff", Some(format!("{why}; retrying at {}", at.format("%H:%M UTC"))));
        }
    }

    /// A failure notification to send (once per failure streak).
    pub fn take_notification(&mut self) -> Option<String> {
        self.notify_pending.take()
    }

    pub fn view(&self, available: bool, active: bool) -> Automation {
        Automation {
            available,
            active,
            state: self.state,
            message: self.message.clone(),
            last_command: self.last.clone(),
            failures: self.failures,
            retry_at: self.retry_at.map(Ts),
        }
    }
}

// ------------------------------------------------------------ runtime

/// Sends commands. [`CarControl`] in production; a mock in tests.
pub trait Actuator: Send + Sync {
    fn send<'a>(&'a self, car_id: i64, cmd: Cmd, by: ConfirmedBy) -> BoxFuture<'a, Outcome>;
    fn can_wake(&self) -> bool;
}

impl Actuator for CarControl {
    fn send<'a>(&'a self, car_id: i64, cmd: Cmd, by: ConfirmedBy) -> BoxFuture<'a, Outcome> {
        Box::pin(async move {
            match self.execute(car_id, cmd.command(), by).await {
                Ok(r) if r.ok => Outcome::Ok,
                Ok(r) => Outcome::Refused(r.reason),
                Err(CommandError::RateLimited { retry_after }) => Outcome::RateLimited(retry_after),
                Err(CommandError::NotAllowed(n)) => Outcome::Error(format!("{} is not allowlisted", n.as_str())),
                Err(CommandError::AuditUnavailable) => Outcome::Error("audit_unavailable".into()),
                Err(CommandError::Upstream(u)) => Outcome::Error(u.code().into()),
                Err(CommandError::Blocked(_)) => Outcome::Error("vehicle_controls_blocked".into()),
            }
        })
    }

    fn can_wake(&self) -> bool {
        self.allows(CommandName::WakeUp)
    }
}

/// Per-car machines. Exists only when car control is enabled.
#[derive(Debug, Default)]
pub struct SmartChargeRuntime {
    machines: Mutex<HashMap<i64, Machine>>,
}

impl SmartChargeRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn view(&self, settings: &SmartChargeSettings, car_id: i64) -> Automation {
        let active = settings.enabled && settings.automation && !settings.paused;
        let m = self.machines.lock().unwrap_or_else(|p| p.into_inner());
        match m.get(&car_id) {
            Some(mc) => mc.view(true, active),
            None => {
                let mut a = Machine::new().view(true, active);
                a.state = if settings.paused && settings.automation { "paused" } else if active { "waiting" } else { "inactive" };
                a
            }
        }
    }
}

/// What the machine sees, from the gathered inputs and the evaluated plan.
pub fn observe(i: &Inputs, ev: &Evaluation, now: DateTime<Utc>, can_wake: bool) -> Observation {
    let s = &i.settings;
    let live = i.live.as_ref();
    let plan = ev.plan.as_ref().filter(|_| matches!(ev.status, Status::Planned | Status::Ready));
    let state = live.and_then(|l| l.state.as_deref()).unwrap_or("");
    let power = live.and_then(|l| l.charger_power).unwrap_or(0.0);
    let plugged_in = live.and_then(|l| l.plugged_in) == Some(true);
    let target = super::target_soc(&i.departure, live);
    let context = format!(
        "{plugged_in}|{}|{}|{target}|{}|{}",
        i.geofence.as_ref().map(|g| g.id).unwrap_or(0),
        plan.map(|p| p.departure.0.timestamp()).unwrap_or(0),
        s.automation_enabled_at.map(|t| t.timestamp()).unwrap_or(0),
        i.departure.time,
    );
    Observation {
        active: s.enabled && s.automation && !s.paused,
        paused: s.automation && s.paused,
        context,
        plugged_in,
        has_plan: plan.is_some(),
        in_window: plan.is_some_and(|p| p.in_window(now)),
        charging: state == "charging" || power > 0.5,
        asleep: matches!(state, "asleep" | "offline" | "suspended"),
        soc: live.and_then(|l| l.battery_level).unwrap_or(0.0),
        target,
        charge_limit: live.and_then(|l| l.charge_limit_soc),
        can_wake,
    }
}

/// One automation step for a car with already-gathered inputs. Returns the
/// command sent (if any) and the failure notification text (if any).
pub async fn drive_with(rt: &SmartChargeRuntime, act: &dyn Actuator, car_id: i64, i: &Inputs, now: DateTime<Utc>) -> (Option<Cmd>, Option<String>) {
    let ev = evaluate(i, now);
    let o = observe(i, &ev, now, act.can_wake());
    let cmd = {
        let mut m = rt.machines.lock().unwrap_or_else(|p| p.into_inner());
        m.entry(car_id).or_default().step(&o, now)
    };
    if let Some(c) = cmd {
        // The user explicitly confirmed automation for this plan (PUT smart-charge with confirm: true).
        let by = ConfirmedBy { user: i.settings.automation_enabled_by.clone(), via: VIA };
        tracing::info!(car_id, command = c.name(), "smart charging: sending command");
        let outcome = act.send(car_id, c, by).await;
        let mut m = rt.machines.lock().unwrap_or_else(|p| p.into_inner());
        m.entry(car_id).or_default().record(c, &outcome, now);
    }
    let note = rt.machines.lock().unwrap_or_else(|p| p.into_inner()).get_mut(&car_id).and_then(Machine::take_notification);
    (cmd, note)
}

/// One step for a car through the app's car-control service. A no-op unless
/// car control is enabled (the runtime only exists then).
pub async fn drive(st: &AppState, car_id: i64, i: &Inputs, now: DateTime<Utc>) -> Option<Cmd> {
    let (Some(rt), Some(cc)) = (st.smart_charge.as_ref(), st.control.as_ref()) else { return None };
    if super::automation_available(st).is_err() {
        return None;
    }
    let (cmd, note) = drive_with(rt, cc.as_ref(), car_id, i, now).await;
    if let Some(why) = note {
        let n = Notification {
            event: NotifyEvent::SmartChargeFailed,
            car_id,
            car_name: i.live.as_ref().and_then(|l| l.display_name.clone()),
            title: "Smart charging stopped".into(),
            message: format!("Automatic charging gave up after {MAX_FAILURES} attempts ({why}). Check the car and resume in Aperture."),
            at: now,
        };
        st.notify.send_event(st, n).await;
    }
    cmd
}

async fn tick_car(st: &AppState, car_id: i64) {
    let settings = SmartChargeSettings::load(&st.kv, car_id).await;
    if !(settings.enabled && settings.automation) {
        // Cheap path: keep the machine in its idle state without touching the DB.
        if let Some(rt) = &st.smart_charge {
            let o = Observation {
                active: false,
                paused: false,
                context: String::new(),
                plugged_in: false,
                has_plan: false,
                in_window: false,
                charging: false,
                asleep: false,
                soc: 0.0,
                target: 0.0,
                charge_limit: None,
                can_wake: false,
            };
            rt.machines.lock().unwrap_or_else(|p| p.into_inner()).entry(car_id).or_default().step(&o, Utc::now());
        }
        return;
    }
    let inputs = gather(st, car_id).await;
    drive(st, car_id, &inputs, Utc::now()).await;
}

/// Starts the automation task. `None` (nothing started) unless car control is
/// enabled and the automation commands are allowlisted.
pub fn spawn(st: AppState) -> Option<tokio::task::JoinHandle<()>> {
    st.smart_charge.as_ref()?;
    st.control.as_ref()?;
    // Configured, not the run-time gate: the task keeps running while Ultra Secure Mode
    // blocks vehicle controls (each step checks the gate) so automation resumes when lifted.
    if super::automation_configured(&st).is_err() {
        tracing::info!("smart charging: automation unavailable (charge_start, charge_stop and set_charge_limit must be allowlisted)");
        return None;
    }
    tracing::info!("smart charging: automation scheduler started");
    Some(tokio::spawn(async move {
        let mut rx = st.live.tx.subscribe();
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                ev = rx.recv() => match ev {
                    Ok(ev) => tick_car(&st, ev.car_id).await,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                },
                _ = tick.tick() => {
                    for s in st.live.snapshot().await {
                        tick_car(&st, s.car_id).await;
                    }
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex as StdMutex};

    use super::*;
    use crate::{
        mqtt::LiveState,
        settings::DeparturePlan,
        smart_charge::{CapacitySource, GeofenceRef, planner::tests::daily},
        tariff::Rate,
    };

    fn utc(s: &str) -> DateTime<Utc> {
        crate::time::parse_iso(s).unwrap()
    }

    /// Mock car behind a mock TeslaMateApi: records commands; the test decides the answers.
    #[derive(Default)]
    struct MockCar {
        sent: StdMutex<Vec<(Cmd, ConfirmedBy)>>,
        answer: StdMutex<Option<Outcome>>,
    }
    impl Actuator for MockCar {
        fn send<'a>(&'a self, _car: i64, cmd: Cmd, by: ConfirmedBy) -> BoxFuture<'a, Outcome> {
            self.sent.lock().unwrap().push((cmd, by));
            let a = self.answer.lock().unwrap().clone().unwrap_or(Outcome::Ok);
            Box::pin(async move { a })
        }
        fn can_wake(&self) -> bool {
            true
        }
    }
    impl MockCar {
        fn cmds(&self) -> Vec<Cmd> {
            self.sent.lock().unwrap().iter().map(|(c, _)| *c).collect()
        }
    }

    /// Cheap 00:00–05:00 UTC; 40 % → 80 % of 75 kWh at 7.5 kW = 4 h → 00:00–04:00.
    fn inputs() -> Inputs {
        let mut live = LiveState::new(1);
        live.state = Some("online".into());
        live.battery_level = Some(40.0);
        live.charge_limit_soc = Some(90.0);
        live.plugged_in = Some(true);
        let mut dep = DeparturePlan::default_for(1);
        dep.enabled = true;
        dep.time = "07:00".into();
        dep.days = vec![];
        dep.target_soc = Some(80);
        let mut settings = SmartChargeSettings::default_for(1);
        settings.enabled = true;
        settings.automation = true;
        settings.automation_enabled_by = Some("demo@example.com".into());
        settings.automation_enabled_at = Some(utc("2026-12-01T12:00:00Z"));
        Inputs {
            settings,
            departure: dep,
            live: Some(live),
            capacity: Some((75.0, CapacitySource::Estimate)),
            geofence: Some(GeofenceRef { id: 3, name: "Home".into() }),
            rates: Some(Arc::new(daily("UTC", 0.40, &[(0, 0, 5, 0, Rate::PerKwh(0.10))]))),
            last_session_kw: Some(7.5),
        }
    }

    /// Fake clock walk through one night: wait → set limit → start → (car charges) → stop.
    #[tokio::test]
    async fn full_night() {
        let rt = SmartChargeRuntime::new();
        let car = MockCar::default();
        let mut i = inputs();
        // 20:00: outside the window, not charging → nothing.
        let (c, _) = drive_with(&rt, &car, 1, &i, utc("2026-12-01T20:00:00Z")).await;
        assert_eq!(c, None);
        assert_eq!(rt.view(&i.settings, 1).state, "waiting");
        // Plugged in and the car starts charging on its own at 20:05 → stop it.
        i.live.as_mut().unwrap().state = Some("charging".into());
        i.live.as_mut().unwrap().charger_power = Some(7.5);
        let (c, _) = drive_with(&rt, &car, 1, &i, utc("2026-12-01T20:05:00Z")).await;
        assert_eq!(c, Some(Cmd::ChargeStop));
        // While waiting for the car to follow, nothing is resent.
        let (c, _) = drive_with(&rt, &car, 1, &i, utc("2026-12-01T20:06:00Z")).await;
        assert_eq!(c, None);
        i.live.as_mut().unwrap().state = Some("online".into());
        i.live.as_mut().unwrap().charger_power = Some(0.0);
        assert_eq!(drive_with(&rt, &car, 1, &i, utc("2026-12-01T20:07:00Z")).await.0, None);
        // 00:00: window opens → limit to the target first, then start.
        assert_eq!(drive_with(&rt, &car, 1, &i, utc("2026-12-02T00:00:00Z")).await.0, Some(Cmd::SetChargeLimit(80)));
        i.live.as_mut().unwrap().charge_limit_soc = Some(80.0);
        assert_eq!(drive_with(&rt, &car, 1, &i, utc("2026-12-02T00:01:00Z")).await.0, Some(Cmd::ChargeStart));
        i.live.as_mut().unwrap().state = Some("charging".into());
        i.live.as_mut().unwrap().charger_power = Some(7.5);
        assert_eq!(drive_with(&rt, &car, 1, &i, utc("2026-12-02T00:02:00Z")).await.0, None);
        assert_eq!(rt.view(&i.settings, 1).state, "charging");
        // 03:59 with 79 % (re-planned from live state: still inside the window).
        i.live.as_mut().unwrap().battery_level = Some(79.0);
        assert_eq!(drive_with(&rt, &car, 1, &i, utc("2026-12-02T03:59:00Z")).await.0, None);
        // Target reached: the car stops itself at its limit; nothing to send.
        i.live.as_mut().unwrap().battery_level = Some(80.0);
        i.live.as_mut().unwrap().state = Some("online".into());
        i.live.as_mut().unwrap().charger_power = Some(0.0);
        assert_eq!(drive_with(&rt, &car, 1, &i, utc("2026-12-02T04:05:00Z")).await.0, None);
        assert_eq!(rt.view(&i.settings, 1).state, "done");

        assert_eq!(car.cmds(), vec![Cmd::ChargeStop, Cmd::SetChargeLimit(80), Cmd::ChargeStart]);
        let by = &car.sent.lock().unwrap()[0].1;
        assert_eq!(by, &ConfirmedBy { user: Some("demo@example.com".into()), via: "smart_charge" });
    }

    #[tokio::test]
    async fn never_acts_when_unsafe() {
        let rt = SmartChargeRuntime::new();
        let car = MockCar::default();
        let at = utc("2026-12-02T01:00:00Z"); // inside the window
        // Unplugged.
        let mut i = inputs();
        i.live.as_mut().unwrap().plugged_in = Some(false);
        assert_eq!(drive_with(&rt, &car, 1, &i, at).await.0, None);
        assert_eq!(rt.view(&i.settings, 1).state, "blocked");
        // Away from the scheduled geofence.
        let mut i = inputs();
        i.geofence = None;
        assert_eq!(drive_with(&rt, &car, 1, &i, at).await.0, None);
        // Paused (kill switch).
        let mut i = inputs();
        i.settings.paused = true;
        assert_eq!(drive_with(&rt, &car, 1, &i, at).await.0, None);
        assert_eq!(rt.view(&i.settings, 1).state, "paused");
        // Automation off / smart charging off.
        let mut i = inputs();
        i.settings.automation = false;
        assert_eq!(drive_with(&rt, &car, 1, &i, at).await.0, None);
        let mut i = inputs();
        i.settings.enabled = false;
        assert_eq!(drive_with(&rt, &car, 1, &i, at).await.0, None);
        // Departure planner off → no plan.
        let mut i = inputs();
        i.departure.enabled = false;
        assert_eq!(drive_with(&rt, &car, 1, &i, at).await.0, None);
        assert!(car.cmds().is_empty());
    }

    #[tokio::test]
    async fn backs_off_then_gives_up_once() {
        let rt = SmartChargeRuntime::new();
        let car = MockCar::default();
        *car.answer.lock().unwrap() = Some(Outcome::Refused(Some("vehicle unavailable".into())));
        let mut i = inputs();
        i.live.as_mut().unwrap().charge_limit_soc = Some(80.0);
        let mut now = utc("2026-12-02T00:00:00Z");
        let mut notes = Vec::new();
        let mut sends = Vec::new();
        // Tick every minute for an hour.
        for _ in 0..60 {
            let (c, n) = drive_with(&rt, &car, 1, &i, now).await;
            if c.is_some() {
                sends.push((now - utc("2026-12-02T00:00:00Z")).num_minutes());
            }
            notes.extend(n);
            now += Duration::minutes(1);
        }
        // Attempts at 0, +1, +2, +4, +8 minutes (backoff), then nothing.
        assert_eq!(sends, vec![0, 1, 3, 7, 15]);
        assert_eq!(notes.len(), 1, "notified exactly once");
        let v = rt.view(&i.settings, 1);
        assert_eq!((v.state, v.failures), ("failed", MAX_FAILURES));
        assert_eq!(v.last_command.unwrap().detail.as_deref(), Some("vehicle unavailable"));
        // Re-plugging (a new situation) starts over.
        i.live.as_mut().unwrap().plugged_in = Some(false);
        drive_with(&rt, &car, 1, &i, now).await;
        i.live.as_mut().unwrap().plugged_in = Some(true);
        *car.answer.lock().unwrap() = Some(Outcome::Ok);
        assert_eq!(drive_with(&rt, &car, 1, &i, now + Duration::minutes(1)).await.0, Some(Cmd::ChargeStart));
    }

    #[tokio::test]
    async fn no_effect_counts_as_failure_and_rate_limit_does_not() {
        let rt = SmartChargeRuntime::new();
        let car = MockCar::default();
        let mut i = inputs();
        i.live.as_mut().unwrap().charge_limit_soc = Some(80.0);
        let t0 = utc("2026-12-02T00:00:00Z");
        assert_eq!(drive_with(&rt, &car, 1, &i, t0).await.0, Some(Cmd::ChargeStart));
        // The car accepted but never starts: after the confirm window it is a failure.
        assert_eq!(drive_with(&rt, &car, 1, &i, t0 + Duration::minutes(2)).await.0, None);
        assert_eq!(drive_with(&rt, &car, 1, &i, t0 + Duration::minutes(3)).await.0, None);
        assert_eq!(rt.view(&i.settings, 1).failures, 1);
        assert_eq!(drive_with(&rt, &car, 1, &i, t0 + Duration::minutes(4)).await.0, Some(Cmd::ChargeStart));
        // Rate limited: retried shortly, no failure counted.
        let rt = SmartChargeRuntime::new();
        *car.answer.lock().unwrap() = Some(Outcome::RateLimited(StdDuration::from_secs(2)));
        assert_eq!(drive_with(&rt, &car, 1, &i, t0).await.0, Some(Cmd::ChargeStart));
        assert_eq!(rt.view(&i.settings, 1).failures, 0);
        assert_eq!(drive_with(&rt, &car, 1, &i, t0 + Duration::seconds(1)).await.0, None);
        assert_eq!(drive_with(&rt, &car, 1, &i, t0 + Duration::seconds(3)).await.0, Some(Cmd::ChargeStart));
    }

    #[tokio::test]
    async fn wakes_a_sleeping_car_and_replans_on_departure_edit() {
        let rt = SmartChargeRuntime::new();
        let car = MockCar::default();
        let mut i = inputs();
        i.live.as_mut().unwrap().state = Some("asleep".into());
        let t0 = utc("2026-12-02T00:00:00Z");
        assert_eq!(drive_with(&rt, &car, 1, &i, t0).await.0, Some(Cmd::WakeUp));
        i.live.as_mut().unwrap().state = Some("online".into());
        assert_eq!(drive_with(&rt, &car, 1, &i, t0 + Duration::seconds(30)).await.0, Some(Cmd::SetChargeLimit(80)));
        // Departure moved to 03:00 with a 60 % target: the window and limit follow.
        i.departure.time = "03:00".into();
        i.departure.target_soc = Some(60);
        assert_eq!(drive_with(&rt, &car, 1, &i, t0 + Duration::minutes(1)).await.0, Some(Cmd::SetChargeLimit(60)));
        // A 45 % target is below the car's minimum limit: limit 50, and the scheduler stops at the target.
        let mut j = inputs();
        j.departure.target_soc = Some(45);
        j.live.as_mut().unwrap().charge_limit_soc = Some(50.0);
        j.live.as_mut().unwrap().battery_level = Some(45.0);
        j.live.as_mut().unwrap().state = Some("charging".into());
        let rt2 = SmartChargeRuntime::new();
        assert_eq!(drive_with(&rt2, &car, 1, &j, t0).await.0, Some(Cmd::ChargeStop));
    }
}
