//! Live state in mirror mode: `/cars/:id/status` polled every [`FAST`] while a client is
//! connected to `/api/v1/stream`, else every [`SLOW`], fed into the same live hub as MQTT
//! (same field names). State changes are appended to `states`, so sleep/vampire stats cover
//! the time Aperture has been running.

use std::time::Duration;

use super::{
    client::{MAX_BODY, MirrorError},
    convert::{StatusData, Units, states_status, status_topics, utc},
    store,
};
use crate::AppState;

pub const FAST: Duration = Duration::from_secs(30);
pub const SLOW: Duration = Duration::from_secs(5 * 60);

/// Polls every car once. Returns how many cars were polled (0 before the first sync).
pub async fn poll_once(st: &AppState) -> Result<usize, MirrorError> {
    let pool = st.db.as_ref().ok_or_else(|| MirrorError::Db("no database configured".into()))?;
    let cars = store::car_ids(pool).await?;
    if cars.is_empty() {
        return Ok(0);
    }
    let c = st.mirror.client()?;
    let mut n = 0;
    for car in cars {
        let d: StatusData = c.get(&format!("/cars/{car}/status"), &[], MAX_BODY).await?;
        let Some(s) = d.status else { continue };
        let topics = status_topics(&s, Units::of(&d.units));
        st.live.ingest_pairs(car, &topics).await;
        if let Some(status) = states_status(&s.state)
            && let Err(e) = store::record_state(pool, car, status, utc(&s.state_since)).await
        {
            tracing::debug!(error = %e, "could not record state");
        }
        n += 1;
    }
    st.mirror.note_live_poll();
    Ok(n)
}

/// Runs forever in mirror mode. Marks the live hub enabled, and connected while polls work
/// (Health then reports the live link instead of "MQTT down").
pub async fn run(st: AppState) {
    if !st.mirror.enabled() || st.db.is_none() {
        return;
    }
    st.live.set_link(true, false);
    loop {
        match poll_once(&st).await {
            Ok(0) => {
                // No cars yet: the first sync is still running.
                tokio::time::sleep(Duration::from_secs(15)).await;
                continue;
            }
            Ok(_) => st.live.set_link(true, true),
            Err(e) => {
                st.live.set_link(true, false);
                tracing::debug!(error = %e, "TeslaMateApi status poll failed");
            }
        }
        let fast = st.live.stream_clients() > 0;
        tokio::select! {
            _ = tokio::time::sleep(if fast { FAST } else { SLOW }) => {}
            // A UI connects: poll right away and switch to the fast interval.
            _ = st.live.client_joined(), if !fast => {}
        }
    }
}
