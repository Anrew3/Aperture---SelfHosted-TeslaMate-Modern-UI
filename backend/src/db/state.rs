//! Live-state fallback from the database when MQTT has nothing for a car.

use chrono::NaiveDateTime;
use sqlx::{PgPool, Row};

use crate::{
    mqtt::LiveState,
    time::{Ts, opt},
};

pub async fn fallback(pool: &PgPool, car_id: i64) -> Result<Option<LiveState>, sqlx::Error> {
    let Some(r) = sqlx::query(
        "SELECT c.id::int8 AS id, c.name, \
           p.id::int8 AS position_id, p.date, p.latitude::float8 AS latitude, p.longitude::float8 AS longitude, \
           p.elevation::float8 AS elevation, p.speed::float8 AS speed, p.power::float8 AS power, \
           p.odometer::float8 AS odometer, p.battery_level::float8 AS battery_level, \
           p.usable_battery_level::float8 AS usable_battery_level, \
           p.est_battery_range_km::float8 AS est_battery_range_km, \
           p.rated_battery_range_km::float8 AS rated_battery_range_km, \
           p.ideal_battery_range_km::float8 AS ideal_battery_range_km, \
           p.inside_temp::float8 AS inside_temp, p.outside_temp::float8 AS outside_temp, \
           p.is_climate_on, \
           p.tpms_pressure_fl::float8 AS tpms_pressure_fl, p.tpms_pressure_fr::float8 AS tpms_pressure_fr, \
           p.tpms_pressure_rl::float8 AS tpms_pressure_rl, p.tpms_pressure_rr::float8 AS tpms_pressure_rr, \
           s.state, s.start_date AS since, u.version, \
           (SELECT d.start_date FROM drives d WHERE d.car_id = c.id AND d.end_date IS NULL \
              ORDER BY d.start_date DESC LIMIT 1) AS open_drive, \
           (SELECT cp.start_date FROM charging_processes cp WHERE cp.car_id = c.id AND cp.end_date IS NULL \
              ORDER BY cp.start_date DESC LIMIT 1) AS open_charge \
         FROM cars c \
         LEFT JOIN LATERAL (SELECT * FROM positions WHERE car_id = c.id ORDER BY date DESC LIMIT 1) p ON true \
         LEFT JOIN LATERAL (SELECT state::text AS state, start_date FROM states WHERE car_id = c.id \
                            ORDER BY start_date DESC LIMIT 1) s ON true \
         LEFT JOIN LATERAL (SELECT version FROM updates WHERE car_id = c.id \
                            ORDER BY start_date DESC LIMIT 1) u ON true \
         WHERE c.id = $1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };

    let mut st = LiveState::new(car_id);
    st.display_name = r.try_get("name")?;
    st.updated_at = opt(r.try_get("date")?);
    st.latitude = r.try_get("latitude")?;
    st.longitude = r.try_get("longitude")?;
    st.elevation = r.try_get("elevation")?;
    st.speed = r.try_get("speed")?;
    st.power = r.try_get("power")?;
    st.odometer = r.try_get("odometer")?;
    st.battery_level = r.try_get("battery_level")?;
    st.usable_battery_level = r.try_get("usable_battery_level")?;
    st.est_battery_range_km = r.try_get("est_battery_range_km")?;
    st.rated_battery_range_km = r.try_get("rated_battery_range_km")?;
    st.ideal_battery_range_km = r.try_get("ideal_battery_range_km")?;
    st.inside_temp = r.try_get("inside_temp")?;
    st.outside_temp = r.try_get("outside_temp")?;
    st.is_climate_on = r.try_get("is_climate_on")?;
    st.tpms_pressure_fl = r.try_get("tpms_pressure_fl")?;
    st.tpms_pressure_fr = r.try_get("tpms_pressure_fr")?;
    st.tpms_pressure_rl = r.try_get("tpms_pressure_rl")?;
    st.tpms_pressure_rr = r.try_get("tpms_pressure_rr")?;
    st.version = r.try_get("version")?;

    let open_drive: Option<NaiveDateTime> = r.try_get("open_drive")?;
    let open_charge: Option<NaiveDateTime> = r.try_get("open_charge")?;
    let since: Option<NaiveDateTime> = r.try_get("since")?;
    let state: Option<String> = r.try_get("state")?;
    (st.state, st.since) = match (open_drive, open_charge) {
        (Some(d), _) => (Some("driving".into()), Some(Ts::from_naive(d))),
        (None, Some(c)) => (Some("charging".into()), Some(Ts::from_naive(c))),
        _ => (state, opt(since)),
    };
    if open_charge.is_some() {
        st.plugged_in = Some(true);
    }

    // Geofence of the latest position (needs earthdistance; ignore failures).
    if let (Some(lat), Some(lon)) = (st.latitude, st.longitude) {
        let sql = format!(
            "SELECT g.name FROM geofences g, (SELECT $1::float8 AS latitude, $2::float8 AS longitude) p \
             WHERE {} ORDER BY earth_distance(ll_to_earth(g.latitude, g.longitude), ll_to_earth(p.latitude, p.longitude)) \
             LIMIT 1",
            super::inside("g.latitude", "g.longitude", "g.radius", "p")
        );
        match sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql)).bind(lat).bind(lon).fetch_optional(pool).await {
            Ok(name) => st.geofence = name,
            Err(e) => tracing::debug!(error = %e, "geofence lookup failed"),
        }
    }
    Ok(Some(st))
}
