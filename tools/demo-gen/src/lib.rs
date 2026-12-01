//! Aperture demo-data generator: a deterministic, seeded simulation of a year of
//! TeslaMate data for a fictional Austin, TX student driving a 2022 Model 3 LR AWD.

#![allow(clippy::type_complexity, clippy::too_many_arguments)]

pub mod charging;
pub mod check;
pub mod geo;
pub mod physics;
pub mod rng;
pub mod schedule;
pub mod sim;
pub mod sources;
pub mod sql;
pub mod summary;
pub mod web;
