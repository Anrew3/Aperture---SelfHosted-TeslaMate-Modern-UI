//! ECB euro foreign exchange reference rates: XML parsing and USD conversion.
//!
//! The ECB publishes `eurofxref-daily.xml`, `eurofxref-hist-90d.xml` and
//! `eurofxref-hist.xml`, all in the same shape:
//!
//! ```xml
//! <Cube><Cube time="2026-11-27"><Cube currency="USD" rate="1.0563"/>…</Cube>…</Cube>
//! ```
//!
//! Rates are "1 EUR = rate × currency". The parser is a small tag scanner: it
//! reads only `Cube` elements and their `time`, `currency` and `rate` attributes
//! and ignores everything else (no DTDs, entities or namespaces are processed).

use chrono::NaiveDate;
use serde::Serialize;

/// Days a rate may be carried forward (weekends, TARGET holidays).
pub const MAX_CARRY_DAYS: i64 = 7;

/// `FxConverted` in docs/API.md.
#[derive(Serialize, Clone, Debug, PartialEq, utoipa::ToSchema)]
pub struct FxConverted {
    pub currency: String,
    pub cost: f64,
    /// 1 USD in `currency`.
    pub rate: f64,
    pub date: NaiveDate,
    pub source: &'static str,
}

/// One reference rate: on `day`, 1 EUR = `per_eur` × `currency`.
#[derive(Clone, Debug, PartialEq)]
pub struct EcbRate {
    pub day: NaiveDate,
    pub currency: String,
    pub per_eur: f64,
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(i) = rest.find(name) {
        let before_ok = i == 0 || rest.as_bytes()[i - 1].is_ascii_whitespace();
        let after = rest[i + name.len()..].trim_start();
        if before_ok && let Some(after) = after.strip_prefix('=') {
            let after = after.trim_start();
            let q = after.chars().next()?;
            if q == '"' || q == '\'' {
                let body = &after[1..];
                return body.find(q).map(|end| &body[..end]);
            }
            return None;
        }
        rest = &rest[i + name.len()..];
    }
    None
}

fn valid_currency(c: &str) -> bool {
    c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase())
}

/// Parses an ECB eurofxref XML document. Rows with a malformed date, currency or
/// rate are skipped. Returns an error only when the document has no rates at all.
pub fn parse_ecb_xml(xml: &str) -> Result<Vec<EcbRate>, String> {
    let mut out = Vec::new();
    let mut day: Option<NaiveDate> = None;
    let mut rest = xml;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('>') else { break };
        let tag = &after[..end];
        rest = &after[end + 1..];
        let name_end = tag.find(|c: char| c.is_ascii_whitespace() || c == '/').unwrap_or(tag.len());
        // Namespaced names (`gesmes:Cube`) are not ECB rate cubes.
        if &tag[..name_end] != "Cube" {
            continue;
        }
        if let Some(t) = attr(tag, "time") {
            day = NaiveDate::parse_from_str(t.trim(), "%Y-%m-%d").ok();
            continue;
        }
        let (Some(cur), Some(rate), Some(d)) = (attr(tag, "currency"), attr(tag, "rate"), day) else { continue };
        let cur = cur.trim();
        let Ok(r) = rate.trim().parse::<f64>() else { continue };
        if valid_currency(cur) && r.is_finite() && r > 0.0 && r < 1e7 {
            out.push(EcbRate { day: d, currency: cur.to_string(), per_eur: r });
        }
    }
    if out.is_empty() { Err("the ECB response contained no exchange rates".into()) } else { Ok(out) }
}

/// 1 USD in `currency` for each ECB day, from EUR-based rates. `rates` may contain any
/// currencies and days; the result is sorted by day.
pub fn usd_series(rates: &[EcbRate], currency: &str) -> Vec<(NaiveDate, f64)> {
    use std::collections::BTreeMap;
    let mut usd: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    let mut cur: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    for r in rates {
        if r.currency == "USD" {
            usd.insert(r.day, r.per_eur);
        }
        if r.currency == currency {
            cur.insert(r.day, r.per_eur);
        }
    }
    usd.into_iter()
        .filter_map(|(d, u)| {
            let c = if currency == "EUR" { Some(1.0) } else { cur.get(&d).copied() };
            c.map(|c| (d, c / u))
        })
        .collect()
}

/// The rate for `day` from a day-sorted series: the newest entry on or before `day`,
/// at most [`MAX_CARRY_DAYS`] earlier.
pub fn rate_on(series: &[(NaiveDate, f64)], day: NaiveDate) -> Option<(NaiveDate, f64)> {
    let i = series.partition_point(|(d, _)| *d <= day);
    let (d, r) = *series.get(i.checked_sub(1)?)?;
    ((day - d).num_days() <= MAX_CARRY_DAYS).then_some((d, r))
}

/// Converts a USD amount with the rate of `day` (rounded to cents).
pub fn convert_usd(series: &[(NaiveDate, f64)], currency: &str, usd: f64, day: NaiveDate) -> Option<FxConverted> {
    let (date, rate) = rate_on(series, day)?;
    Some(FxConverted { currency: currency.to_string(), cost: (usd * rate * 100.0).round() / 100.0, rate, date, source: "ecb" })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAILY: &str = include_str!("../../tests/fixtures/ecb/eurofxref-daily.xml");
    const HIST: &str = include_str!("../../tests/fixtures/ecb/eurofxref-hist-90d.xml");

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn parses_daily_fixture() {
        let r = parse_ecb_xml(DAILY).unwrap();
        assert!(r.iter().all(|x| x.day == d("2026-11-27")));
        let usd = r.iter().find(|x| x.currency == "USD").unwrap();
        assert_eq!(usd.per_eur, 1.0563);
        assert!(r.iter().any(|x| x.currency == "GBP"));
        // the gesmes envelope and sender are ignored
        assert!(r.iter().all(|x| valid_currency(&x.currency)));
    }

    #[test]
    fn parses_hist_fixture_and_skips_bad_rows() {
        let r = parse_ecb_xml(HIST).unwrap();
        let days: std::collections::BTreeSet<_> = r.iter().map(|x| x.day).collect();
        assert_eq!(days.len(), 3);
        assert!(!r.iter().any(|x| x.currency == "XXXX" || x.currency == "BAD"));
        assert!(parse_ecb_xml("<html>nope</html>").is_err());
        assert!(parse_ecb_xml("").is_err());
        // double quotes and odd spacing are fine
        let r = parse_ecb_xml(r#"<Cube><Cube  time = "2026-01-02"><Cube rate="1.10" currency="USD" /></Cube></Cube>"#).unwrap();
        assert_eq!(r, vec![EcbRate { day: d("2026-01-02"), currency: "USD".into(), per_eur: 1.10 }]);
    }

    #[test]
    fn usd_conversion_and_carry_forward() {
        let rates = vec![
            EcbRate { day: d("2026-11-20"), currency: "USD".into(), per_eur: 1.10 },
            EcbRate { day: d("2026-11-20"), currency: "GBP".into(), per_eur: 0.88 },
            EcbRate { day: d("2026-11-23"), currency: "USD".into(), per_eur: 1.00 },
            EcbRate { day: d("2026-11-23"), currency: "GBP".into(), per_eur: 0.80 },
        ];
        let eur = usd_series(&rates, "EUR");
        assert_eq!(eur.len(), 2);
        assert!((eur[0].1 - 1.0 / 1.10).abs() < 1e-12);
        let gbp = usd_series(&rates, "GBP");
        assert!((gbp[0].1 - 0.8).abs() < 1e-12);
        assert!((gbp[1].1 - 0.8).abs() < 1e-12);
        // weekend → Friday's rate; within 7 days only
        assert_eq!(rate_on(&gbp, d("2026-11-22")).unwrap().0, d("2026-11-20"));
        assert_eq!(rate_on(&gbp, d("2026-11-30")).unwrap().0, d("2026-11-23"));
        assert_eq!(rate_on(&gbp, d("2026-12-01")), None);
        assert_eq!(rate_on(&gbp, d("2026-11-19")), None);
        assert!(usd_series(&rates, "JPY").is_empty());
        let c = convert_usd(&eur, "EUR", 25.0, d("2026-11-24")).unwrap();
        assert_eq!((c.cost, c.date, c.currency.as_str()), (25.0, d("2026-11-23"), "EUR"));
        let c = convert_usd(&eur, "EUR", 11.0, d("2026-11-21")).unwrap();
        assert_eq!(c.cost, 10.0);
    }
}
