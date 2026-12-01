-- Least-privilege role for Aperture. Run once as the TeslaMate DB owner:
--   docker compose exec -T database psql -U teslamate teslamate \
--     -v pw="'choose-a-strong-password'" < deploy/sql/aperture-role.sql
\set ON_ERROR_STOP on

CREATE ROLE aperture LOGIN PASSWORD :pw;
GRANT CONNECT ON DATABASE teslamate TO aperture;
GRANT USAGE ON SCHEMA public TO aperture;

-- Read everything TeslaMate logs ...
GRANT SELECT ON ALL TABLES IN SCHEMA public TO aperture;
-- ... except the encrypted Tesla API tokens.
REVOKE ALL ON TABLE public.tokens FROM aperture;

-- Geofence editor
GRANT INSERT, UPDATE, DELETE ON public.geofences TO aperture;
GRANT USAGE ON SEQUENCE public.geofences_id_seq TO aperture;
-- Geofence (re)assignment and charge cost edits
GRANT UPDATE (cost, geofence_id) ON public.charging_processes TO aperture;
GRANT UPDATE (start_geofence_id, end_geofence_id) ON public.drives TO aperture;

-- Aperture's own settings live in a separate schema it owns.
CREATE SCHEMA IF NOT EXISTS aperture AUTHORIZATION aperture;
