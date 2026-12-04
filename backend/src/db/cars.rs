//! Cars and per-car summaries.

use serde::Serialize;
use sqlx::{PgPool, Row};

use super::{
    RangeKind,
    charges::{self, ChargeSummary},
    drives::{self, DriveSummary},
    round,
};

#[derive(Serialize, Clone, Debug, utoipa::ToSchema)]
pub struct Car {
    pub id: i64,
    pub name: Option<String>,
    pub model: Option<String>,
    pub trim_badging: Option<String>,
    /// Masked: `vehicle::vin::mask` (the full VIN is never returned).
    pub vin: Option<String>,
    pub efficiency: Option<f64>,
    pub exterior_color: Option<String>,
    pub wheel_type: Option<String>,
    pub free_supercharging: bool,
    pub battery_capacity_kwh: Option<f64>,
}

pub async fn list(pool: &PgPool) -> Result<Vec<Car>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT c.id::int8 AS id, c.name, c.model, c.trim_badging, c.vin, c.efficiency::float8 AS efficiency, \
         c.exterior_color, c.wheel_type, COALESCE(s.free_supercharging, false) AS free_supercharging \
         FROM cars c LEFT JOIN car_settings s ON s.id = c.settings_id \
         ORDER BY c.display_priority, c.id",
    )
    .fetch_all(pool)
    .await?;
    let mut cars = Vec::with_capacity(rows.len());
    for r in rows {
        let id: i64 = r.try_get("id")?;
        cars.push(Car {
            id,
            name: r.try_get("name")?,
            model: r.try_get("model")?,
            trim_badging: r.try_get("trim_badging")?,
            // Never return the full VIN (docs/API.md).
            vin: r.try_get::<Option<String>, _>("vin")?.map(|v| crate::vehicle::vin::mask(&v)),
            efficiency: r.try_get("efficiency")?,
            exterior_color: r.try_get("exterior_color")?,
            wheel_type: r.try_get("wheel_type")?,
            free_supercharging: r.try_get("free_supercharging")?,
            battery_capacity_kwh: charges::battery_capacity_kwh(pool, id).await?,
        });
    }
    Ok(cars)
}

pub async fn exists(pool: &PgPool, id: i64) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, i32>("SELECT 1 FROM cars WHERE id = $1").bind(id).fetch_optional(pool).await?.is_some())
}

#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct Lifetime {
    pub distance_km: f64,
    pub drives: i64,
    pub energy_used_kwh: f64,
    pub charges: i64,
    pub energy_added_kwh: f64,
    pub cost: Option<f64>,
    pub efficiency_wh_km: Option<f64>,
}

#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct Last30d {
    pub distance_km: f64,
    pub drives: i64,
    pub energy_added_kwh: f64,
    pub cost: Option<f64>,
    pub efficiency_wh_km: Option<f64>,
}

#[derive(Serialize, Debug, utoipa::ToSchema)]
pub struct CarSummary {
    pub car_id: i64,
    pub odometer_km: Option<f64>,
    pub lifetime: Lifetime,
    pub last_30d: Last30d,
    pub last_drive: Option<DriveSummary>,
    pub last_charge: Option<ChargeSummary>,
}

struct Agg {
    distance: f64,
    drives: i64,
    energy: f64,
    eff_km: f64,
    eff_kwh: f64,
    charges: i64,
    added: f64,
    cost: Option<f64>,
}

async fn aggregate(pool: &PgPool, rk: RangeKind, car_id: i64, since_days: Option<i64>) -> Result<Agg, sqlx::Error> {
    let r = rk.col();
    let since = since_days.map(|d| (chrono::Utc::now() - chrono::Duration::days(d)).naive_utc());
    let drive_row = sqlx::query(sqlf!(
        "WITH d AS ( \
           SELECT d.distance::float8 AS km, \
                  (d.start_{r}_range_km - d.end_{r}_range_km)::float8 * c.efficiency::float8 AS kwh \
           FROM drives d JOIN cars c ON c.id = d.car_id \
           WHERE d.car_id = $1 AND ($2::timestamp IS NULL OR d.start_date >= $2) \
         ) SELECT COALESCE(sum(km), 0)::float8 AS distance, count(*)::int8 AS drives, \
           COALESCE(sum(kwh), 0)::float8 AS energy, \
           COALESCE(sum(km) FILTER (WHERE kwh IS NOT NULL AND km > 0), 0)::float8 AS eff_km, \
           COALESCE(sum(kwh) FILTER (WHERE kwh IS NOT NULL AND km > 0), 0)::float8 AS eff_kwh FROM d"
    ))
    .bind(car_id)
    .bind(since)
    .fetch_one(pool)
    .await?;
    let charge_row = sqlx::query(
        "SELECT count(*)::int8 AS n, COALESCE(sum(GREATEST(charge_energy_added, 0)), 0)::float8 AS added, \
         sum(cost)::float8 AS cost \
         FROM charging_processes WHERE car_id = $1 AND ($2::timestamp IS NULL OR start_date >= $2)",
    )
    .bind(car_id)
    .bind(since)
    .fetch_one(pool)
    .await?;
    Ok(Agg {
        distance: drive_row.try_get("distance")?,
        drives: drive_row.try_get("drives")?,
        energy: drive_row.try_get("energy")?,
        eff_km: drive_row.try_get("eff_km")?,
        eff_kwh: drive_row.try_get("eff_kwh")?,
        charges: charge_row.try_get("n")?,
        added: charge_row.try_get("added")?,
        cost: charge_row.try_get("cost")?,
    })
}

fn eff(a: &Agg) -> Option<f64> {
    (a.eff_km > 0.5).then(|| round(a.eff_kwh * 1000.0 / a.eff_km, 1))
}

pub async fn summary(pool: &PgPool, app: Option<&crate::appdb::AppDb>, rk: RangeKind, car_id: i64) -> Result<CarSummary, sqlx::Error> {
    let odometer: Option<f64> = sqlx::query_scalar(
        "SELECT odometer::float8 FROM positions WHERE car_id = $1 ORDER BY date DESC LIMIT 1",
    )
    .bind(car_id)
    .fetch_optional(pool)
    .await?
    .flatten();
    let life = aggregate(pool, rk, car_id, None).await?;
    let month = aggregate(pool, rk, car_id, Some(30)).await?;
    Ok(CarSummary {
        car_id,
        odometer_km: odometer.map(|o| round(o, 1)),
        lifetime: Lifetime {
            distance_km: round(life.distance, 2),
            drives: life.drives,
            energy_used_kwh: round(life.energy, 2),
            charges: life.charges,
            energy_added_kwh: round(life.added, 2),
            cost: life.cost.map(|c| round(c, 2)),
            efficiency_wh_km: eff(&life),
        },
        last_30d: Last30d {
            distance_km: round(month.distance, 2),
            drives: month.drives,
            energy_added_kwh: round(month.added, 2),
            cost: month.cost.map(|c| round(c, 2)),
            efficiency_wh_km: eff(&month),
        },
        last_drive: drives::last(pool, rk, car_id).await?,
        last_charge: charges::last(pool, app, rk, car_id).await?,
    })
}
