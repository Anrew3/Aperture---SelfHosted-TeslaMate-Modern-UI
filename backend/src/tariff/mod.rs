//! Time-of-use (TOU) pricing: the shared tariff model.
//!
//! * [`schedule`] — the model ([`RateSchedule`], [`RateRule`], [`Rate`],
//!   [`WeekTime`]) and its time queries: [`RateSchedule::rate_at`],
//!   [`RateSchedule::segments`] and [`RateSchedule::cheapest_windows`]
//!   (also used by charge scheduling). Pure, DST-correct via `chrono-tz`.
//! * [`session`] — exact cost of a charging session from its `charges`
//!   samples ([`price_session`]).
//! * [`store`] — `aperture.geofence_tariffs`, enabling/disabling a schedule on a
//!   geofence (recording and restoring TeslaMate's flat tariff), writing costs
//!   with `cost_source = "schedule"`, and the background pricing job.
//!
//! JSON shapes are `RateSchedule`, `RateRule`, `Rate`, `WeekTime`,
//! `CostSegment` and `CostBreakdown` in docs/API.md.
//!
//! ```
//! use aperture::tariff::{Rate, RateRule, RateSchedule, WeekTime};
//! use chrono::{TimeZone, Utc, Weekday};
//!
//! // Free from Friday 21:00 to Sunday 21:00, 0.31/kWh otherwise.
//! let s = RateSchedule {
//!     timezone: "America/Los_Angeles".into(),
//!     default: Rate::PerKwh(0.31),
//!     rules: vec![RateRule {
//!         name: "Free weekend".into(),
//!         start: WeekTime::new(Weekday::Fri, 21, 0),
//!         end: WeekTime::new(Weekday::Sun, 21, 0),
//!         months: None,
//!         rate: Rate::Free,
//!         priority: 0,
//!     }],
//!     session_fee: None,
//! };
//! assert!(s.validate().is_ok());
//! // Saturday 2026-11-28 12:00 PST is free.
//! assert_eq!(s.rate_at(Utc.with_ymd_and_hms(2026, 11, 28, 20, 0, 0).unwrap()), Rate::Free);
//! let week = s.segments(
//!     Utc.with_ymd_and_hms(2026, 11, 23, 8, 0, 0).unwrap(),
//!     Utc.with_ymd_and_hms(2026, 11, 30, 8, 0, 0).unwrap(),
//! );
//! assert_eq!(week.iter().filter(|g| g.rate == Rate::Free).map(|g| g.hours()).sum::<f64>(), 48.0);
//! ```

pub mod schedule;
pub mod session;
pub mod store;

pub use schedule::{Rate, RateRule, RateSchedule, Segment, WeekTime, Window, minute_of_week, parse_hhmm, parse_weekday, weekday_name};
pub use session::{ChargeSample, CostSegment, SessionCost, SessionInput, price_session};
