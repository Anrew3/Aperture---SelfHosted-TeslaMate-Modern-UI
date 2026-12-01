//! Lenient parser for `GET /api/1/dx/charging/history` pages.
//!
//! Tesla publishes no response schema; the field names below come from community clients
//! and are treated as provisional. Every field is optional except a session id and a start
//! time. An item without them is skipped and logged with its **key names only** (never a
//! value). The raw item (minus `vin`) is kept for re-matching later.

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::Serialize;
use serde_json::{Map, Value};

/// One billing fee line (`TeslaFee` in docs/API.md).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Fee {
    #[serde(rename = "type")]
    pub fee_type: Option<String>,
    pub currency: Option<String>,
    pub uom: Option<String>,
    pub usage: Option<f64>,
    pub rate: Option<f64>,
    pub total: Option<f64>,
}

/// One billed charging session.
#[derive(Clone, Debug, PartialEq)]
pub struct BillSession {
    pub id: String,
    /// Only used to find the TeslaMate car; never stored or logged.
    pub vin: Option<String>,
    pub start: DateTime<Utc>,
    pub end: Option<DateTime<Utc>>,
    pub site_name: Option<String>,
    /// "state postal, country" (whatever the bill has).
    pub location: Option<String>,
    pub fees: Vec<Fee>,
    /// Σ fee totals when all fees share one currency.
    pub total: Option<f64>,
    pub currency: Option<String>,
    pub energy_kwh: Option<f64>,
    pub minutes: Option<f64>,
    pub has_invoice: bool,
    /// The item as received, without `vin`.
    pub raw: Value,
}

#[derive(Debug, Default)]
pub struct Page {
    pub items: Vec<BillSession>,
    pub has_more: bool,
    /// Items that could not be understood.
    pub skipped: usize,
    /// Items in the page (understood or not), for paging decisions.
    pub raw_len: usize,
}

fn get<'a>(o: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|k| o.get(*k).filter(|v| !v.is_null()))
}

fn text(o: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    match get(o, keys)? {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn num(o: &Map<String, Value>, keys: &[&str]) -> Option<f64> {
    match get(o, keys)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
    .filter(|v: &f64| v.is_finite())
}

/// RFC 3339 (with offset), else a naive ISO time taken as UTC, else epoch seconds/ms.
pub fn parse_time(v: &Value) -> Option<DateTime<Utc>> {
    match v {
        Value::String(s) => {
            let s = s.trim();
            DateTime::parse_from_rfc3339(s)
                .map(|d| d.with_timezone(&Utc))
                .ok()
                .or_else(|| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").ok().map(|n| n.and_utc()))
                .or_else(|| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").ok().map(|n| n.and_utc()))
        }
        Value::Number(n) => {
            let x = n.as_i64()?;
            if x > 100_000_000_000 { DateTime::from_timestamp_millis(x) } else { DateTime::from_timestamp(x, 0) }
        }
        _ => None,
    }
}

fn is_kwh(uom: Option<&str>) -> bool {
    uom.is_some_and(|u| u.eq_ignore_ascii_case("kwh"))
}

fn is_minutes(uom: Option<&str>) -> bool {
    uom.is_some_and(|u| matches!(u.to_ascii_lowercase().as_str(), "min" | "mins" | "minute" | "minutes"))
}

fn parse_fee(v: &Value) -> Option<Fee> {
    let o = v.as_object()?;
    Some(Fee {
        fee_type: text(o, &["feeType", "fee_type", "type"]).map(|s| s.to_ascii_uppercase()),
        currency: text(o, &["currencyCode", "currency"]).map(|s| s.to_ascii_uppercase()),
        uom: text(o, &["uom", "unitOfMeasure"]),
        usage: num(o, &["usageBase", "usage"]),
        rate: num(o, &["rateBase", "rate"]),
        total: num(o, &["totalDue", "total", "amount"]),
    })
}

fn keys_of(o: &Map<String, Value>) -> Vec<&str> {
    let mut k: Vec<&str> = o.keys().map(String::as_str).collect();
    k.sort_unstable();
    k
}

/// Parses one history item. `Err` carries the item's key names (for a value-free log line).
pub fn parse_item(v: &Value) -> Result<BillSession, Vec<String>> {
    let Some(o) = v.as_object() else { return Err(vec!["<not an object>".into()]) };
    let id = text(o, &["sessionId", "session_id", "id"]);
    let start = get(o, &["chargeStartDateTime", "chargeStartTime", "startTime"]).and_then(parse_time);
    let (Some(id), Some(start)) = (id, start) else {
        return Err(keys_of(o).into_iter().map(String::from).collect());
    };
    let end = get(o, &["chargeStopDateTime", "chargeEndDateTime", "chargeStopTime", "endTime"]).and_then(parse_time);
    let fees: Vec<Fee> = get(o, &["fees"]).and_then(Value::as_array).map(|a| a.iter().filter_map(parse_fee).collect()).unwrap_or_default();
    let mut currencies: Vec<&str> = fees.iter().filter(|f| f.total.is_some()).filter_map(|f| f.currency.as_deref()).collect();
    currencies.sort_unstable();
    currencies.dedup();
    let totals: Vec<f64> = fees.iter().filter_map(|f| f.total).collect();
    let (total, currency) = match currencies.as_slice() {
        [c] if !totals.is_empty() => (Some((totals.iter().sum::<f64>() * 100.0).round() / 100.0), Some(c.to_string())),
        [] if !totals.is_empty() => (Some((totals.iter().sum::<f64>() * 100.0).round() / 100.0), None),
        _ => (None, None),
    };
    let charging = |f: &&Fee| f.fee_type.as_deref().is_none_or(|t| t == "CHARGING");
    let energy: Vec<f64> = fees.iter().filter(charging).filter(|f| is_kwh(f.uom.as_deref())).filter_map(|f| f.usage).collect();
    let minutes: Vec<f64> = fees.iter().filter(charging).filter(|f| is_minutes(f.uom.as_deref())).filter_map(|f| f.usage).collect();
    let place = [text(o, &["state"]), text(o, &["postalCode", "postal_code"])].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let location = match (place.is_empty(), text(o, &["country", "countryCode"])) {
        (false, Some(c)) => Some(format!("{place}, {c}")),
        (false, None) => Some(place),
        (true, c) => c,
    };
    let has_invoice = get(o, &["invoices"])
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|i| i.get("contentId").and_then(Value::as_str).is_some_and(|s| !s.is_empty())));
    let mut raw = o.clone();
    let vin = raw.remove("vin").and_then(|v| v.as_str().map(|s| s.trim().to_ascii_uppercase())).filter(|s| !s.is_empty());
    Ok(BillSession {
        id: id.chars().take(100).collect(),
        vin,
        start,
        end: end.filter(|e| *e >= start),
        site_name: text(o, &["siteLocationName", "siteName", "locationName"]).map(|s| s.chars().take(200).collect()),
        location: location.map(|s| s.chars().take(200).collect()),
        fees,
        total,
        currency,
        energy_kwh: (!energy.is_empty()).then(|| energy.iter().sum()),
        minutes: (!minutes.is_empty()).then(|| minutes.iter().sum()),
        has_invoice,
        raw: Value::Object(raw),
    })
}

/// Parses a page: `{response: {data: [...], hasMoreData, totalResults}}` (also a bare array or `data`).
pub fn parse_page(v: &Value, page_size: usize) -> Page {
    let resp = v.get("response").unwrap_or(v);
    let list = resp.get("data").or_else(|| resp.as_array().map(|_| resp)).and_then(Value::as_array);
    let Some(list) = list else {
        let keys: Vec<&str> = resp.as_object().map(keys_of).unwrap_or_default();
        tracing::warn!(keys = ?keys, "Tesla charging history: unrecognised page shape (skipped)");
        return Page::default();
    };
    let mut page = Page { raw_len: list.len(), ..Default::default() };
    for item in list {
        match parse_item(item) {
            Ok(s) => page.items.push(s),
            Err(keys) => {
                page.skipped += 1;
                tracing::warn!(keys = ?keys, "Tesla charging history: item without a session id or start time (skipped)");
            }
        }
    }
    page.has_more = match resp.get("hasMoreData").and_then(Value::as_bool) {
        Some(b) => b,
        None => list.len() >= page_size && page_size > 0,
    };
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item() -> Value {
        json!({
            "sessionId": 123456789,
            "vin": "5YJ3E1EA0XF000000",
            "siteLocationName": "San Francisco, CA - Sample Avenue",
            "chargeStartDateTime": "2026-11-12T09:12:00-08:00",
            "chargeStopDateTime": "2026-11-12T09:31:30-08:00",
            "country": "USA", "countryCode": "US", "state": "CA", "postalCode": "94103",
            "billingType": "IMMEDIATE",
            "vehicleMakeType": "TSLA",
            "fees": [
                {"feeType": "CHARGING", "currencyCode": "USD", "pricingType": "PAYMENT", "uom": "kwh", "rateBase": 0.48, "usageBase": 41.0, "totalDue": 19.68},
                {"feeType": "PARKING", "currencyCode": "USD", "pricingType": "PAYMENT", "uom": "min", "rateBase": 0.5, "usageBase": 3, "totalDue": 1.5}
            ],
            "invoices": [{"fileName": "invoice.pdf", "contentId": "demo-content-id", "invoiceType": "IMMEDIATE"}]
        })
    }

    #[test]
    fn parses_known_shape() {
        let s = parse_item(&item()).unwrap();
        assert_eq!(s.id, "123456789");
        assert_eq!(s.vin.as_deref(), Some("5YJ3E1EA0XF000000"));
        assert_eq!(s.start.to_rfc3339(), "2026-11-12T17:12:00+00:00");
        assert_eq!(s.end.unwrap().to_rfc3339(), "2026-11-12T17:31:30+00:00");
        assert_eq!(s.total, Some(21.18));
        assert_eq!(s.currency.as_deref(), Some("USD"));
        assert_eq!(s.energy_kwh, Some(41.0));
        assert_eq!(s.minutes, None, "idle minutes are not charging minutes");
        assert_eq!(s.location.as_deref(), Some("CA 94103, USA"));
        assert!(s.has_invoice);
        assert!(s.raw.get("vin").is_none(), "the VIN is never stored");
        assert_eq!(s.raw["siteLocationName"], "San Francisco, CA - Sample Avenue");
    }

    #[test]
    fn lenient_and_value_free_errors() {
        // Unknown fields, string numbers, naive times, per-minute billing.
        let v = json!({"sessionId": "abc", "chargeStartDateTime": "2026-11-01T10:00:00", "newField": {"x": 1},
                       "fees": [{"feeType": "charging", "currencyCode": "eur", "uom": "MIN", "usageBase": "12.5", "totalDue": "6.25"}]});
        let s = parse_item(&v).unwrap();
        assert_eq!(s.start.to_rfc3339(), "2026-11-01T10:00:00+00:00");
        assert_eq!((s.total, s.currency.as_deref(), s.minutes), (Some(6.25), Some("EUR"), Some(12.5)));
        assert_eq!(s.end, None);
        // Mixed currencies: no total.
        let v = json!({"sessionId": 1, "chargeStartDateTime": "2026-11-01T10:00:00Z",
                       "fees": [{"currencyCode": "EUR", "totalDue": 1.0}, {"currencyCode": "USD", "totalDue": 2.0}]});
        assert_eq!(parse_item(&v).unwrap().total, None);
        // Missing id: the error names keys only, never values.
        let err = parse_item(&json!({"vin": "5YJ3E1EA0XF000000", "chargeStartDateTime": "2026-11-01T10:00:00Z"})).unwrap_err();
        assert_eq!(err, vec!["chargeStartDateTime".to_string(), "vin".to_string()]);
        assert!(!format!("{err:?}").contains("5YJ3"));
    }

    #[test]
    fn pages() {
        let p = parse_page(&json!({"response": {"data": [item(), {"bogus": true}], "totalResults": 2, "hasMoreData": false}}), 50);
        assert_eq!((p.items.len(), p.skipped, p.has_more, p.raw_len), (1, 1, false, 2));
        let p = parse_page(&json!({"response": [item(), item()]}), 2);
        assert!(p.has_more, "a full page without hasMoreData means maybe more");
        let p = parse_page(&json!({"response": {"something": "else"}}), 50);
        assert_eq!((p.items.len(), p.has_more), (0, false));
    }
}
