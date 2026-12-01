-- The subset of TeslaMate's schema that Aperture reads/writes, as produced by
-- TeslaMate's Ecto migrations (priv/repo/migrations, up to 20261102130000).
-- Column types follow 20200410112005_database_efficiency_improvements and
-- 20260718160000_increase_geofence_cost_precision; enums follow
-- 20200528163852_cost_by_minute, 20200528173223_rename_unit_enums and
-- 20261014120000_rename_range_enum_to_preferred_range.
-- Test fixture only: never run this against a real TeslaMate database.

CREATE EXTENSION IF NOT EXISTS cube WITH SCHEMA public;
CREATE EXTENSION IF NOT EXISTS earthdistance WITH SCHEMA public;

CREATE TYPE billing_type AS ENUM ('per_kwh', 'per_minute');
CREATE TYPE unit_of_length AS ENUM ('km', 'mi');
CREATE TYPE unit_of_temperature AS ENUM ('C', 'F');
CREATE TYPE unit_of_pressure AS ENUM ('bar', 'psi');
CREATE TYPE preferred_range AS ENUM ('ideal', 'rated');
CREATE TYPE states_status AS ENUM ('online', 'offline', 'asleep');

CREATE TABLE schema_migrations (
    version bigint PRIMARY KEY,
    inserted_at timestamp(0) without time zone
);

CREATE TABLE settings (
    id bigserial PRIMARY KEY,
    inserted_at timestamp(0) without time zone NOT NULL,
    updated_at timestamp(0) without time zone NOT NULL,
    unit_of_length unit_of_length NOT NULL DEFAULT 'km',
    unit_of_temperature unit_of_temperature NOT NULL DEFAULT 'C',
    preferred_range preferred_range NOT NULL DEFAULT 'rated',
    base_url varchar(255),
    grafana_url varchar(255),
    language text NOT NULL DEFAULT 'en',
    unit_of_pressure unit_of_pressure NOT NULL DEFAULT 'bar',
    theme_mode text NOT NULL DEFAULT 'system'
);

CREATE TABLE car_settings (
    id bigserial PRIMARY KEY,
    suspend_min integer NOT NULL DEFAULT 21,
    suspend_after_idle_min integer NOT NULL DEFAULT 15,
    req_not_unlocked boolean NOT NULL DEFAULT false,
    free_supercharging boolean NOT NULL DEFAULT false,
    use_streaming_api boolean NOT NULL DEFAULT true,
    enabled boolean NOT NULL DEFAULT true,
    lfp_battery boolean NOT NULL DEFAULT false
);

CREATE TABLE cars (
    id smallserial PRIMARY KEY,
    eid bigint NOT NULL UNIQUE,
    vid bigint NOT NULL UNIQUE,
    model varchar(255),
    efficiency double precision,
    inserted_at timestamp(0) without time zone NOT NULL,
    updated_at timestamp(0) without time zone NOT NULL,
    vin text NOT NULL UNIQUE,
    name varchar(255),
    trim_badging varchar(255),
    settings_id bigint NOT NULL REFERENCES car_settings(id) ON DELETE CASCADE,
    exterior_color varchar(255),
    spoiler_type varchar(255),
    wheel_type varchar(255),
    display_priority smallint NOT NULL DEFAULT 1,
    marketing_name varchar(255)
);

CREATE TABLE addresses (
    id serial PRIMARY KEY,
    display_name varchar(512),
    latitude numeric(8,6),
    longitude numeric(9,6),
    name varchar(255),
    house_number varchar(255),
    road varchar(255),
    neighbourhood varchar(255),
    city varchar(255),
    county varchar(255),
    postcode varchar(255),
    state varchar(255),
    state_district varchar(255),
    country varchar(255),
    raw jsonb,
    inserted_at timestamp(0) without time zone NOT NULL,
    updated_at timestamp(0) without time zone NOT NULL,
    osm_id bigint,
    osm_type text,
    UNIQUE (osm_id, osm_type)
);

CREATE TABLE geofences (
    id serial PRIMARY KEY,
    name varchar(255) NOT NULL,
    latitude numeric(8,6) NOT NULL,
    longitude numeric(9,6) NOT NULL,
    radius smallint NOT NULL DEFAULT 25,
    inserted_at timestamp(0) without time zone NOT NULL,
    updated_at timestamp(0) without time zone NOT NULL,
    cost_per_unit numeric(9,4),
    session_fee numeric(14,2),
    billing_type billing_type NOT NULL DEFAULT 'per_kwh'
);
CREATE INDEX geofences_earth_box_index ON geofences ((earth_box(ll_to_earth(latitude::float8, longitude::float8), radius::float8)));

CREATE TABLE positions (
    id serial PRIMARY KEY,
    date timestamp without time zone NOT NULL,
    latitude numeric(8,6) NOT NULL,
    longitude numeric(9,6) NOT NULL,
    speed smallint,
    power smallint,
    odometer double precision,
    ideal_battery_range_km numeric(6,2),
    battery_level smallint,
    outside_temp numeric(4,1),
    elevation smallint,
    fan_status integer,
    driver_temp_setting numeric(4,1),
    passenger_temp_setting numeric(4,1),
    is_climate_on boolean,
    is_rear_defroster_on boolean,
    is_front_defroster_on boolean,
    car_id smallint NOT NULL REFERENCES cars(id) ON DELETE CASCADE,
    drive_id integer,
    inside_temp numeric(4,1),
    battery_heater_on boolean,
    battery_heater boolean,
    battery_heater_no_power boolean,
    est_battery_range_km numeric(6,2),
    rated_battery_range_km numeric(6,2),
    usable_battery_level smallint,
    tpms_pressure_fl numeric(4,1),
    tpms_pressure_fr numeric(4,1),
    tpms_pressure_rl numeric(4,1),
    tpms_pressure_rr numeric(4,1)
);
CREATE INDEX positions_car_id_date_index ON positions (car_id, date);
CREATE INDEX positions_drive_id_date_index ON positions (drive_id, date);

CREATE TABLE drives (
    id serial PRIMARY KEY,
    start_date timestamp without time zone NOT NULL,
    end_date timestamp without time zone,
    outside_temp_avg numeric(4,1),
    speed_max smallint,
    power_max smallint,
    power_min smallint,
    start_ideal_range_km numeric(6,2),
    end_ideal_range_km numeric(6,2),
    start_km double precision,
    end_km double precision,
    distance double precision,
    duration_min smallint,
    car_id smallint NOT NULL REFERENCES cars(id) ON DELETE CASCADE,
    inside_temp_avg numeric(4,1),
    start_address_id integer REFERENCES addresses(id) ON DELETE SET NULL,
    end_address_id integer REFERENCES addresses(id) ON DELETE SET NULL,
    start_rated_range_km numeric(6,2),
    end_rated_range_km numeric(6,2),
    start_position_id integer REFERENCES positions(id) ON DELETE SET NULL,
    end_position_id integer REFERENCES positions(id) ON DELETE SET NULL,
    start_geofence_id integer REFERENCES geofences(id) ON DELETE SET NULL,
    end_geofence_id integer REFERENCES geofences(id) ON DELETE SET NULL,
    ascent smallint,
    descent smallint
);
CREATE INDEX drives_car_id_index ON drives (car_id);
CREATE INDEX drives_start_date_index ON drives (start_date);
ALTER TABLE positions ADD CONSTRAINT positions_drive_id_fkey
    FOREIGN KEY (drive_id) REFERENCES drives(id) ON DELETE SET NULL;

CREATE TABLE charging_processes (
    id serial PRIMARY KEY,
    start_date timestamp without time zone NOT NULL,
    end_date timestamp without time zone,
    charge_energy_added numeric(8,2),
    start_ideal_range_km numeric(6,2),
    end_ideal_range_km numeric(6,2),
    start_battery_level smallint,
    end_battery_level smallint,
    duration_min smallint,
    outside_temp_avg numeric(4,1),
    car_id smallint NOT NULL REFERENCES cars(id) ON DELETE CASCADE,
    position_id integer NOT NULL REFERENCES positions(id),
    address_id integer REFERENCES addresses(id) ON DELETE SET NULL,
    start_rated_range_km numeric(6,2),
    end_rated_range_km numeric(6,2),
    geofence_id integer REFERENCES geofences(id) ON DELETE SET NULL,
    charge_energy_used numeric(8,2),
    cost numeric(14,2)
);
CREATE INDEX charging_processes_car_id_index ON charging_processes (car_id);

CREATE TABLE charges (
    id serial PRIMARY KEY,
    date timestamp without time zone NOT NULL,
    battery_heater_on boolean,
    battery_level smallint,
    charge_energy_added numeric(8,2) NOT NULL,
    charger_actual_current smallint,
    charger_phases smallint CHECK (charger_phases > 0),
    charger_pilot_current smallint,
    charger_power smallint NOT NULL,
    charger_voltage smallint,
    fast_charger_present boolean,
    conn_charge_cable varchar(255),
    fast_charger_brand varchar(255),
    fast_charger_type varchar(255),
    ideal_battery_range_km numeric(6,2) NOT NULL,
    not_enough_power_to_heat boolean,
    outside_temp numeric(4,1),
    charging_process_id integer NOT NULL REFERENCES charging_processes(id) ON DELETE CASCADE,
    battery_heater boolean,
    battery_heater_no_power boolean,
    rated_battery_range_km numeric(6,2),
    usable_battery_level smallint
);
CREATE INDEX charges_charging_process_id_date_index ON charges (charging_process_id, date);

CREATE TABLE states (
    id serial PRIMARY KEY,
    state states_status NOT NULL,
    start_date timestamp without time zone NOT NULL,
    end_date timestamp without time zone,
    car_id smallint NOT NULL REFERENCES cars(id) ON DELETE CASCADE
);

CREATE TABLE updates (
    id serial PRIMARY KEY,
    start_date timestamp without time zone NOT NULL,
    end_date timestamp without time zone,
    version varchar(255),
    car_id smallint NOT NULL REFERENCES cars(id) ON DELETE CASCADE
);

-- TeslaMate keeps API tokens in schema `private` (20250924215353). Aperture
-- must never read it; the fixture table stays empty.
CREATE SCHEMA private;
CREATE TABLE private.tokens (
    id serial PRIMARY KEY,
    access bytea,
    refresh bytea,
    inserted_at timestamp(0) without time zone NOT NULL,
    updated_at timestamp(0) without time zone NOT NULL
);
