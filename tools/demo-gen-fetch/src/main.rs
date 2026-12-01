//! Caches public, keyless source data for the Aperture demo dataset.
//!
//! Inputs (hand-curated, committed):
//!   tools/demo-gen/sources/austin/places.json
//!   tools/demo-gen-fetch/austin_route_plan.json
//! Outputs (committed):
//!   tools/demo-gen/sources/austin/routes.json   (OSRM + OpenTopoData elevation)
//!   tools/demo-gen/sources/austin/weather.json  (Open-Meteo archive)
//!
//! Raw responses are cached under tools/demo-gen-fetch/.cache/ (gitignored) so each
//! remote request is made at most once. Requests are strictly sequential with a
//! minimum gap of >1 s between calls to the same public server.
//!
//! Usage: nice -n 10 cargo run --release -- [routes|weather|all]

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

const UA: &str = "ApertureDemoGen/1.0 (+https://github.com/ApertureEV/aperture)";
const OSRM: &str = "https://router.project-osrm.org/route/v1/driving";
const TOPO: &str = "https://api.opentopodata.org/v1/srtm30m";
const METEO: &str = "https://archive-api.open-meteo.com/v1/archive";

/// Output spacing: emit a vertex once >= MIN_GAP m from the last kept point, and
/// interpolate a point whenever a straight stretch exceeds MAX_GAP m.
const MIN_GAP: f64 = 25.0;
const MAX_GAP: f64 = 40.0;

/// Weather span: the most recent complete 12 months before the fetch date (2026-11-30).
const WEATHER_START: &str = "2025-11-01";
const WEATHER_END: &str = "2026-10-31";
/// Austin-Bergstrom International Airport (KAUS) ASOS location.
const KAUS: (f64, f64) = (30.1945, -97.6699);

fn main() -> Result<()> {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "all".into());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = root.join("../demo-gen/sources/austin");
    let cache = root.join(".cache");
    fs::create_dir_all(cache.join("osrm"))?;
    let mut http = Polite::new()?;
    match cmd.as_str() {
        "routes" => routes(&root, &out, &cache, &mut http),
        "weather" => weather(&out, &cache, &mut http),
        "all" => {
            weather(&out, &cache, &mut http)?;
            routes(&root, &out, &cache, &mut http)
        }
        other => bail!("unknown command {other:?} (routes|weather|all)"),
    }
}

/// Sequential HTTP client that never sends two requests to the same host less than
/// `gap` apart, and backs off on 429/5xx.
struct Polite {
    client: reqwest::blocking::Client,
    last: HashMap<String, Instant>,
    gap: Duration,
}

impl Polite {
    fn new() -> Result<Self> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(90))
            .build()?;
        Ok(Self { client, last: HashMap::new(), gap: Duration::from_millis(1200) })
    }

    fn get(&mut self, url: &str) -> Result<String> {
        let host = reqwest::Url::parse(url)?.host_str().unwrap_or("").to_string();
        let mut backoff = Duration::from_secs(5);
        for attempt in 0..6 {
            if let Some(t) = self.last.get(&host) {
                let since = t.elapsed();
                if since < self.gap {
                    sleep(self.gap - since);
                }
            }
            let res = self.client.get(url).send();
            self.last.insert(host.clone(), Instant::now());
            match res {
                Ok(r) if r.status().is_success() => return Ok(r.text()?),
                Ok(r) => {
                    let s = r.status();
                    let body = r.text().unwrap_or_default();
                    if s.as_u16() != 429 && !s.is_server_error() {
                        bail!("{s} from {host}: {}", body.chars().take(300).collect::<String>());
                    }
                    eprintln!("  {s} from {host} (attempt {attempt}), backing off {backoff:?}");
                }
                Err(e) => eprintln!("  error from {host} (attempt {attempt}): {e}; backing off {backoff:?}"),
            }
            sleep(backoff);
            backoff *= 2;
        }
        Err(anyhow!("giving up on {host}"))
    }
}

// ---------------------------------------------------------------- weather

fn weather(out: &Path, cache: &Path, http: &mut Polite) -> Result<()> {
    let file = cache.join(format!("meteo_{WEATHER_START}_{WEATHER_END}.json"));
    let raw = if file.exists() {
        fs::read_to_string(&file)?
    } else {
        let url = format!(
            "{METEO}?latitude={}&longitude={}&start_date={WEATHER_START}&end_date={WEATHER_END}&hourly=temperature_2m&timezone=GMT",
            KAUS.0, KAUS.1
        );
        eprintln!("GET {url}");
        let body = http.get(&url)?;
        fs::write(&file, &body)?;
        body
    };
    let v: Value = serde_json::from_str(&raw)?;
    let times = v["hourly"]["time"].as_array().context("no hourly.time")?;
    let temps = v["hourly"]["temperature_2m"].as_array().context("no temperature_2m")?;
    let mut vals = Vec::with_capacity(temps.len());
    let mut prev = 0.0;
    let mut gaps = 0;
    for t in temps {
        let x = match t.as_f64() {
            Some(x) => x,
            None => {
                gaps += 1;
                prev
            }
        };
        prev = x;
        vals.push(r1(x));
    }
    let doc = json!({
        "source": "Open-Meteo Historical Weather API (ERA5 / ERA5-Land reanalysis)",
        "source_url": format!("{METEO}?latitude={}&longitude={}&start_date={WEATHER_START}&end_date={WEATHER_END}&hourly=temperature_2m&timezone=GMT", KAUS.0, KAUS.1),
        "licence": "CC BY 4.0, Weather data by Open-Meteo.com",
        "location": { "name": "Austin-Bergstrom Intl (KAUS)", "lat": v["latitude"], "lon": v["longitude"], "elevation_m": v["elevation"] },
        "timezone": "UTC",
        "start_utc": times.first().and_then(Value::as_str),
        "end_utc": times.last().and_then(Value::as_str),
        "step_s": 3600,
        "hours": vals.len(),
        "filled_gaps": gaps,
        "temp_c": vals,
    });
    let s = serde_json::to_string(&doc)?;
    fs::write(out.join("weather.json"), s)?;
    eprintln!("weather.json: {} hours, {gaps} gaps filled", temps.len());
    Ok(())
}

// ---------------------------------------------------------------- routes

#[derive(Deserialize)]
struct Places {
    places: Vec<Place>,
}
#[derive(Deserialize, Clone)]
struct Place {
    id: String,
    lat: f64,
    lon: f64,
}
#[derive(Deserialize)]
struct Plan {
    routes: Vec<PlanRoute>,
}
#[derive(Deserialize)]
struct PlanRoute {
    from: String,
    to: String,
    #[serde(default = "yes")]
    both: bool,
    #[serde(default)]
    purpose: String,
}
fn yes() -> bool {
    true
}

struct Pt {
    lon: f64,
    lat: f64,
    cum: f64,
    speed_kmh: f64,
    ele: f64,
}

struct Route {
    id: String,
    from: String,
    to: String,
    purpose: String,
    distance_m: f64,
    duration_s: f64,
    pts: Vec<Pt>,
}

fn routes(root: &Path, out: &Path, cache: &Path, http: &mut Polite) -> Result<()> {
    let places: Places = serde_json::from_str(&fs::read_to_string(out.join("places.json"))?)?;
    let by_id: HashMap<_, _> = places.places.iter().map(|p| (p.id.clone(), p.clone())).collect();
    let plan: Plan = serde_json::from_str(&fs::read_to_string(root.join("austin_route_plan.json"))?)?;

    let mut pairs = Vec::new();
    for r in &plan.routes {
        pairs.push((r.from.clone(), r.to.clone(), r.purpose.clone()));
        if r.both {
            pairs.push((r.to.clone(), r.from.clone(), r.purpose.clone()));
        }
    }
    let mut routes = Vec::new();
    for (from, to, purpose) in pairs {
        let a = by_id.get(&from).with_context(|| format!("unknown place {from}"))?;
        let b = by_id.get(&to).with_context(|| format!("unknown place {to}"))?;
        let file = cache.join("osrm").join(format!("{from}__{to}.json"));
        let raw = if file.exists() {
            fs::read_to_string(&file)?
        } else {
            let url = format!(
                "{OSRM}/{:.6},{:.6};{:.6},{:.6}?overview=full&geometries=geojson&annotations=distance,duration,speed",
                a.lon, a.lat, b.lon, b.lat
            );
            eprintln!("GET osrm {from} -> {to}");
            let body = http.get(&url)?;
            let v: Value = serde_json::from_str(&body)?;
            if v["code"] != "Ok" {
                bail!("OSRM {from}->{to}: {}", v["code"]);
            }
            fs::write(&file, &body)?;
            body
        };
        let v: Value = serde_json::from_str(&raw)?;
        let r = &v["routes"][0];
        let pts = simplify(r)?;
        routes.push(Route {
            id: format!("{from}__{to}"),
            from,
            to,
            purpose,
            distance_m: r["distance"].as_f64().unwrap_or(0.0),
            duration_s: r["duration"].as_f64().unwrap_or(0.0),
            pts,
        });
    }

    add_elevation(&mut routes, cache, http)?;

    let total: usize = routes.iter().map(|r| r.pts.len()).sum();
    let mut s = String::new();
    s.push_str("{\n\"attribution\": \"© OpenStreetMap contributors (ODbL), routing by OSRM (router.project-osrm.org); elevation: OpenTopoData SRTM 30 m (NASA SRTM GL1, public domain)\",\n");
    s.push_str("\"point_format\": [\"lon\", \"lat\", \"cum_dist_m\", \"speed_kmh\", \"elevation_m\"],\n");
    s.push_str("\"notes\": \"speed_kmh is the OSRM free-flow speed of the stretch from this point to the next (last point repeats the previous). Points are resampled from the OSRM full-overview geometry to about one per 25-40 m.\",\n");
    s.push_str("\"routes\": [\n");
    for (i, r) in routes.iter().enumerate() {
        let mut p = String::new();
        for (j, q) in r.pts.iter().enumerate() {
            if j > 0 {
                p.push(',');
            }
            write!(p, "[{},{},{},{},{}]", r6(q.lon), r6(q.lat), q.cum.round() as i64, r1(q.speed_kmh), r1(q.ele))?;
        }
        write!(
            s,
            "{{\"id\":{},\"from\":{},\"to\":{},\"purpose\":{},\"distance_m\":{},\"duration_s\":{},\"n\":{},\"points\":[{p}]}}",
            json!(r.id), json!(r.from), json!(r.to), json!(r.purpose),
            r.distance_m.round() as i64, r.duration_s.round() as i64, r.pts.len()
        )?;
        s.push_str(if i + 1 < routes.len() { ",\n" } else { "\n" });
    }
    s.push_str("]\n}\n");
    fs::write(out.join("routes.json"), &s)?;
    eprintln!("routes.json: {} routes, {total} points, {} bytes", routes.len(), s.len());
    Ok(())
}

fn hav(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lon1, lat1) = (a.0.to_radians(), a.1.to_radians());
    let (lon2, lat2) = (b.0.to_radians(), b.1.to_radians());
    let h = ((lat2 - lat1) / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * ((lon2 - lon1) / 2.0).sin().powi(2);
    2.0 * 6_371_008.8 * h.sqrt().asin()
}

/// Resample the OSRM geometry to ~25-40 m spacing. Cumulative distance follows the
/// OSRM per-segment distances; per-point speed = distance / duration of the stretch to
/// the next kept point.
fn simplify(route: &Value) -> Result<Vec<Pt>> {
    let coords: Vec<(f64, f64)> = route["geometry"]["coordinates"]
        .as_array()
        .context("no geometry")?
        .iter()
        .map(|c| (c[0].as_f64().unwrap_or(0.0), c[1].as_f64().unwrap_or(0.0)))
        .collect();
    let mut seg_d = Vec::new();
    let mut seg_t = Vec::new();
    for leg in route["legs"].as_array().context("no legs")? {
        let ann = &leg["annotation"];
        for (d, t) in ann["distance"].as_array().context("no distance")?.iter().zip(ann["duration"].as_array().context("no duration")?) {
            seg_d.push(d.as_f64().unwrap_or(0.0));
            seg_t.push(t.as_f64().unwrap_or(0.0));
        }
    }
    if seg_d.len() + 1 != coords.len() {
        // Fall back to geometric distances and a uniform speed.
        let total_t = route["duration"].as_f64().unwrap_or(0.0);
        seg_d = coords.windows(2).map(|w| hav(w[0], w[1])).collect();
        let total_d: f64 = seg_d.iter().sum();
        seg_t = seg_d.iter().map(|d| if total_d > 0.0 { d / total_d * total_t } else { 0.0 }).collect();
    }

    // (lon, lat, cum_m, cum_s)
    let mut kept: Vec<(f64, f64, f64, f64)> = vec![(coords[0].0, coords[0].1, 0.0, 0.0)];
    let (mut cum_d, mut cum_t) = (0.0, 0.0);
    for i in 0..seg_d.len() {
        let (a, b) = (coords[i], coords[i + 1]);
        let (d, t) = (seg_d[i], seg_t[i]);
        // Interpolate along long stretches.
        let mut along = 0.0;
        loop {
            let last = kept.last().unwrap().2;
            let next_at = last + MAX_GAP - cum_d; // distance into this segment
            if next_at >= d - 1e-6 || next_at <= along {
                break;
            }
            along = next_at;
            let f = along / d;
            kept.push((a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f, cum_d + along, cum_t + t * f));
        }
        cum_d += d;
        cum_t += t;
        let last = kept.last().unwrap().2;
        if cum_d - last >= MIN_GAP {
            kept.push((b.0, b.1, cum_d, cum_t));
        }
    }
    let end = *coords.last().unwrap();
    let last = *kept.last().unwrap();
    if cum_d - last.2 > 1.0 {
        if cum_d - last.2 < 10.0 && kept.len() > 1 {
            kept.pop();
        }
        kept.push((end.0, end.1, cum_d, cum_t));
    }

    let mut pts: Vec<Pt> = Vec::with_capacity(kept.len());
    for (i, k) in kept.iter().enumerate() {
        let speed = if let Some(n) = kept.get(i + 1) {
            let (dd, dt) = (n.2 - k.2, n.3 - k.3);
            if dt > 0.0 { dd / dt * 3.6 } else { 0.0 }
        } else {
            pts.last().map(|p: &Pt| p.speed_kmh).unwrap_or(0.0)
        };
        pts.push(Pt { lon: k.0, lat: k.1, cum: k.2, speed_kmh: speed, ele: 0.0 });
    }
    Ok(pts)
}

/// Elevation from OpenTopoData SRTM 30 m, batched 100 points per request at >1 s
/// spacing. Results are cached per rounded coordinate (5 dp, ~1 m) in
/// .cache/elevation.json so re-runs only fetch new points.
fn add_elevation(routes: &mut [Route], cache: &Path, http: &mut Polite) -> Result<()> {
    let file = cache.join("elevation.json");
    let mut db: HashMap<String, Option<f64>> = if file.exists() {
        serde_json::from_str(&fs::read_to_string(&file)?)?
    } else {
        HashMap::new()
    };
    let key = |lat: f64, lon: f64| format!("{lat:.5},{lon:.5}");
    let mut missing: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for r in routes.iter() {
        for p in &r.pts {
            let k = key(p.lat, p.lon);
            if !db.contains_key(&k) && seen.insert(k.clone()) {
                missing.push(k);
            }
        }
    }
    let batches = missing.len().div_ceil(100);
    eprintln!("elevation: {} cached, {} missing ({batches} requests)", db.len(), missing.len());
    for (bi, chunk) in missing.chunks(100).enumerate() {
        let url = format!("{TOPO}?locations={}", chunk.join("|"));
        let body = http.get(&url)?;
        let v: Value = serde_json::from_str(&body)?;
        if v["status"] != "OK" {
            bail!("opentopodata: {}", v);
        }
        let res = v["results"].as_array().context("no results")?;
        if res.len() != chunk.len() {
            bail!("opentopodata returned {} of {}", res.len(), chunk.len());
        }
        for (k, r) in chunk.iter().zip(res) {
            db.insert(k.clone(), r["elevation"].as_f64());
        }
        if bi % 10 == 9 || bi + 1 == batches {
            fs::write(&file, serde_json::to_string(&db)?)?;
            eprintln!("  elevation batch {}/{batches}", bi + 1);
        }
    }
    for r in routes.iter_mut() {
        let mut prev = None;
        for p in r.pts.iter_mut() {
            let e = db.get(&key(p.lat, p.lon)).copied().flatten().or(prev).unwrap_or(150.0);
            p.ele = e;
            prev = Some(e);
        }
    }
    Ok(())
}

fn r6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}
fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
