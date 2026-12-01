//! EIA Open Data API v2: weekly U.S. retail gasoline prices
//! (route `petroleum/pri/gnd`, `frequency=weekly`, `data[0]=value`).
//!
//! The API key must be in the URL (`api_key=`; EIA ignores headers), so the URL
//! is never logged and request errors are reported without it.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::classes::FuelGrade;

pub const DEFAULT_BASE_URL: &str = "https://api.eia.gov/v2";
/// Rows per request (the API's maximum for JSON).
pub const PAGE: usize = 5000;

/// EIA `duoarea` facet values offered in Settings.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default, utoipa::ToSchema)]
pub enum EiaArea {
    #[default]
    #[serde(rename = "NUS")]
    Us,
    #[serde(rename = "R10")]
    Padd1,
    #[serde(rename = "R20")]
    Padd2,
    #[serde(rename = "R30")]
    Padd3,
    #[serde(rename = "R40")]
    Padd4,
    #[serde(rename = "R50")]
    Padd5,
    #[serde(rename = "SCA")]
    California,
}

#[derive(Serialize, Clone, Copy, Debug, utoipa::ToSchema)]
pub struct AreaInfo {
    pub id: EiaArea,
    pub label: &'static str,
}

impl EiaArea {
    pub const ALL: [EiaArea; 7] =
        [EiaArea::Us, EiaArea::Padd1, EiaArea::Padd2, EiaArea::Padd3, EiaArea::Padd4, EiaArea::Padd5, EiaArea::California];

    pub fn code(self) -> &'static str {
        match self {
            EiaArea::Us => "NUS",
            EiaArea::Padd1 => "R10",
            EiaArea::Padd2 => "R20",
            EiaArea::Padd3 => "R30",
            EiaArea::Padd4 => "R40",
            EiaArea::Padd5 => "R50",
            EiaArea::California => "SCA",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EiaArea::Us => "U.S. average",
            EiaArea::Padd1 => "East Coast (PADD 1)",
            EiaArea::Padd2 => "Midwest (PADD 2)",
            EiaArea::Padd3 => "Gulf Coast (PADD 3)",
            EiaArea::Padd4 => "Rocky Mountain (PADD 4)",
            EiaArea::Padd5 => "West Coast (PADD 5)",
            EiaArea::California => "California",
        }
    }

    pub fn infos() -> Vec<AreaInfo> {
        Self::ALL.iter().map(|a| AreaInfo { id: *a, label: a.label() }).collect()
    }
}

/// The data URL for one page. Contains the key: never log it.
pub fn data_url(base: &str, key: &str, area: EiaArea, grade: FuelGrade, start: NaiveDate, offset: usize) -> String {
    format!(
        "{}/petroleum/pri/gnd/data/?api_key={}&frequency=weekly&data[0]=value&facets[product][]={}&facets[duoarea][]={}\
         &start={}&sort[0][column]=period&sort[0][direction]=asc&offset={offset}&length={PAGE}",
        base.trim_end_matches('/'),
        key,
        grade.eia_product(),
        area.code(),
        start.format("%Y-%m-%d"),
    )
}

#[derive(Deserialize)]
struct Envelope {
    response: Option<Body>,
    error: Option<Value>,
}

#[derive(Deserialize)]
struct Body {
    total: Option<Value>,
    #[serde(default)]
    data: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    period: Option<String>,
    value: Option<Value>,
    units: Option<String>,
    #[serde(rename = "value-units")]
    value_units: Option<String>,
}

/// One page of weekly prices (USD per gallon) and the total row count.
#[derive(Debug, PartialEq)]
pub struct Page {
    pub rows: Vec<(NaiveDate, f64)>,
    pub raw_rows: usize,
    pub total: Option<usize>,
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Parses an EIA v2 JSON response. Rows without a date or a plausible $/gal value are skipped.
pub fn parse(body: &[u8]) -> Result<Page, String> {
    let env: Envelope = serde_json::from_slice(body).map_err(|_| "EIA returned an unexpected response".to_string())?;
    if let Some(e) = env.error {
        let msg = e.as_str().map(str::to_string).unwrap_or_else(|| "request rejected".into());
        // EIA error messages never echo the key, but keep them short.
        return Err(format!("EIA: {}", msg.chars().take(200).collect::<String>()));
    }
    let body = env.response.ok_or("EIA returned no data")?;
    let raw_rows = body.data.len();
    let rows = body
        .data
        .into_iter()
        .filter(|r| {
            let u = r.units.as_deref().or(r.value_units.as_deref()).unwrap_or("$/GAL");
            u.eq_ignore_ascii_case("$/GAL")
        })
        .filter_map(|r| {
            let d = NaiveDate::parse_from_str(r.period.as_deref()?.trim(), "%Y-%m-%d").ok()?;
            let v = num(r.value.as_ref()?)?;
            (v.is_finite() && v > 0.2 && v < 30.0).then_some((d, v))
        })
        .collect();
    Ok(Page { rows, raw_rows, total: body.total.as_ref().and_then(num).map(|t| t as usize) })
}

/// Newest week on or before `day`, at most this many days old.
pub const MAX_WEEK_AGE_DAYS: i64 = 21;

/// The weekly price for `day` from a week-sorted series.
pub fn week_price(weeks: &[(NaiveDate, f64)], day: NaiveDate) -> Option<(NaiveDate, f64)> {
    let i = weeks.partition_point(|(d, _)| *d <= day);
    let (w, p) = *weeks.get(i.checked_sub(1)?)?;
    ((day - w).num_days() <= MAX_WEEK_AGE_DAYS).then_some((w, p))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/eia/gnd-weekly.json");

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn parses_fixture() {
        let p = parse(FIXTURE).unwrap();
        assert_eq!(p.total, Some(5));
        assert_eq!(p.raw_rows, 5);
        // the null value is skipped; string and number values both parse
        assert_eq!(p.rows, vec![(d("2026-11-02"), 3.105), (d("2026-11-09"), 3.071), (d("2026-11-16"), 3.042), (d("2026-11-23"), 3.012)]);
    }

    #[test]
    fn errors_and_junk() {
        assert_eq!(parse(br#"{"error":"invalid api_key","code":403}"#).unwrap_err(), "EIA: invalid api_key");
        assert!(parse(b"<html>").is_err());
        assert!(parse(br#"{}"#).is_err());
        let p = parse(br#"{"response":{"total":2,"data":[{"period":"2026-01-05","value":"999","units":"$/GAL"},{"period":"2026-01-05","value":"3","units":"$/BBL"}]}}"#).unwrap();
        assert!(p.rows.is_empty());
    }

    #[test]
    fn url_shape() {
        let u = data_url("https://api.eia.gov/v2/", "eia_test_xxxxxxxxxxxx", EiaArea::Padd5, FuelGrade::Premium, d("2025-01-06"), 5000);
        assert!(u.starts_with("https://api.eia.gov/v2/petroleum/pri/gnd/data/?api_key=eia_test_xxxxxxxxxxxx&frequency=weekly"));
        assert!(u.contains("facets[product][]=EPMP&facets[duoarea][]=R50&start=2025-01-06"));
        assert!(u.ends_with("offset=5000&length=5000"));
        assert_eq!(serde_json::to_value(EiaArea::California).unwrap(), "SCA");
        assert_eq!(serde_json::from_str::<EiaArea>(r#""R30""#).unwrap(), EiaArea::Padd3);
    }

    #[test]
    fn weekly_lookup() {
        let weeks = parse(FIXTURE).unwrap().rows;
        assert_eq!(week_price(&weeks, d("2026-11-01")), None, "before the first week");
        assert_eq!(week_price(&weeks, d("2026-11-02")), Some((d("2026-11-02"), 3.105)));
        assert_eq!(week_price(&weeks, d("2026-11-15")), Some((d("2026-11-09"), 3.071)));
        assert_eq!(week_price(&weeks, d("2026-11-29")), Some((d("2026-11-23"), 3.012)));
        assert_eq!(week_price(&weeks, d("2026-12-14")), Some((d("2026-11-23"), 3.012)));
        assert_eq!(week_price(&weeks, d("2026-12-15")), None, "stale cache");
        assert_eq!(week_price(&[], d("2026-12-15")), None);
    }
}
