# Demo dataset sources

Real-world inputs for the Aperture demo simulator (`tools/demo-gen`). The driver is **fictional**:
an 18-23-year-old UT Austin student with a 2022 Model 3 Long Range AWD, living in Mueller, working
part-time at a Starbucks, charging at home (Austin Energy) and sometimes at UT's Manor Garage.

Everything here is public. **No private addresses or people**: `home` is a point on a public street
centreline (snapped with OSRM `/nearest`), labelled only "Home", with no house number or address. All
other places are public businesses, parks or charging sites.

Data is re-fetchable with the fetcher in `tools/demo-gen-fetch/` (see "Reproducing" below).

## Files (`austin/`)

| File | What | Source | Licence |
|---|---|---|---|
| `places.json` | 24 places: `id`, `name`, `kind`, `lat`, `lon`, `radius_m` (suggested geofence), `source` URL, plus per-kind extras (stalls/max_kw for Superchargers, network for the campus charger). `approx: true` marks estimated positions. | OpenStreetMap (node/way links), locations.qdoba.com, tesla.com/findus + supercharge.info, parking.utexas.edu | ODbL for OSM-derived coordinates; facts from the cited pages |
| `routes.json` | Road routes between place pairs, both directions (see `tools/demo-gen-fetch/austin_route_plan.json`). Each route: `id` (`from__to`), `from`, `to`, `purpose`, `distance_m`, `duration_s`, `n`, `points`. Each point is `[lon, lat, cum_dist_m, speed_kmh, elevation_m]`. | OSRM demo server (`router.project-osrm.org`, OSM data); elevation from OpenTopoData `srtm30m` | © OpenStreetMap contributors (ODbL), routing by OSRM; SRTM GL1 is public domain (NASA/USGS) |
| `weather.json` | Hourly 2 m air temperature (°C) at KAUS for 2025-11-01..2026-10-31 (8760 hours, UTC). `temp_c[i]` is the hour `start_utc + i h`. | Open-Meteo Historical Weather API (ERA5 reanalysis) | CC BY 4.0, "Weather data by Open-Meteo.com" |
| `rates.json` | Austin Energy residential tariff FY2026 and FY2027 (tiers, customer charge, PSA, community benefit, regulatory), a demo all-in `$0.14/kWh`, the UT Manor Garage charging price, and Supercharger TOU prices per chosen site. | Austin Energy tariff PDFs, parking.utexas.edu, ChargeHub, dcfctracker.com, tesla.com, InsideEVs | Facts with citations |
| `vehicle.json` | 2022 Model 3 LR AWD: battery (82 nominal / ~76.5 usable kWh, Panasonic NCA), EPA range, rated Wh/km, mass, Cd, frontal area, Crr, AC/DC charging, a V3 charge curve, regen, HVAC draw, degradation. | fueleconomy.gov, InsideEVs, Electrek, EV-Database, Edmunds, CleanTechnica, Recurrent | Facts with citations |
| `calendar.json` | UT Austin Fall 2025 - Fall 2026 term dates (classes, breaks, finals), US federal and Texas state holidays. | registrar.utexas.edu, opm.gov, hr.sao.texas.gov | Facts with citations |

`kind` values: `home`, `work`, `school`, `gym`, `food`, `grocery`, `wholesale`, `entertainment`,
`supercharger`, `campus_charger`, `destination` (trip destinations). The UT Manor Garage entry is
`campus_charger` with `"also": "school"`: it is where the student parks for class.

### routes.json details

- Geometry comes from OSRM `overview=full&geometries=geojson&annotations=distance,duration,speed` and is
  resampled to about one point per 25-40 m (a vertex is kept once it is >= 25 m from the last kept point;
  points are interpolated along straight stretches longer than 40 m).
- `cum_dist_m` follows OSRM's per-segment distances. `speed_kmh` is OSRM's free-flow speed over the
  stretch from this point to the next (distance / duration); the last point repeats the previous value.
  Real driving should add traffic and stops.
- Coordinates have 6 decimals, speed and elevation 1 decimal.
- Trips are chains of legs (e.g. `home__sc_waco`, `sc_waco__sc_dallas_riverfront`, ...); reverse the chain
  for the way home.

### Approximate values

Anything marked `approx` is an estimate. The main ones are: the UT charging price ($0.09/kWh from
ChargeHub; UT does not publish it), Supercharger prices at Waco, Columbus and Austin E 41st St
(regional estimates), and San Antonio Broadway / Houston Kipling / Dallas Riverfront (prices copied from
a nearby site in the same metro), the Manor Garage coordinates, the usable battery capacity, frontal
area, Crr, regen limit, HVAC draw, the V3 charge curve, the TeslaMate rated Wh/km and degradation.

Qdoba has no store in Austin (locations.qdoba.com lists none), so the two Qdoba places are on trip
corridors: Texas State's LBJ Student Center in San Marcos and Midway in Dallas.

## Reproducing

```sh
cd tools/demo-gen-fetch
nice -n 10 cargo run --release -j 2 -- all     # or: weather | routes
```

The fetcher reads `austin/places.json` and `austin_route_plan.json`, caches every raw response under
`tools/demo-gen-fetch/.cache/` (gitignored) and never requests the same route or elevation point twice.
It is strictly sequential with at least 1.2 s between requests to the same host, backs off on 429/5xx,
and sends `User-Agent: ApertureDemoGen/1.0 (+https://github.com/ApertureEV/aperture)`. All APIs used
are keyless.

Places were chosen by hand from Nominatim / OpenStreetMap searches and supercharge.info; that step is
not scripted. The home point was snapped once with `router.project-osrm.org/nearest`.
