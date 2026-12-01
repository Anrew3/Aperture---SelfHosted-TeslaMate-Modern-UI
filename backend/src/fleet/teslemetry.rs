//! Teslemetry telemetry for FSD miles: streaming field config, recorded history (gap fill)
//! and the SSE stream. Only `SelfDrivingMilesSinceReset` and `MilesSinceReset` are read.

use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use reqwest::Method;
use serde_json::{Value, json};

use super::{client::{Ctx, FleetError, enc}, history::parse_time, store::Reading};

pub const FSD_FIELD: &str = "SelfDrivingMilesSinceReset";
pub const TOTAL_FIELD: &str = "MilesSinceReset";
/// History pages per run (200 records each).
const MAX_HISTORY_PAGES: usize = 10;

/// Adds both fields to Aperture's streaming config (merged with other subscribers) and turns on
/// Teslemetry's recording of them (for gap fill). 2 calls.
pub async fn ensure_config(ctx: &Ctx<'_>, vin: &str) -> Result<(), FleetError> {
    let stream = json!({"fields": {
        FSD_FIELD: {"interval_seconds": 1, "minimum_delta": 1},
        TOTAL_FIELD: {"interval_seconds": 60, "minimum_delta": 1},
    }});
    ctx.json(Method::PATCH, &format!("/api/config/{}", enc(vin)), Some(&stream)).await?;
    let record = json!({"fields": {FSD_FIELD: {"interval_seconds": 60}, TOTAL_FIELD: {"interval_seconds": 60}}});
    ctx.json(Method::PATCH, &format!("/api/config/{}/record", enc(vin)), Some(&record)).await?;
    Ok(())
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Object(o) => o.get("value").and_then(num),
        _ => None,
    }
    .filter(|x: &f64| x.is_finite() && *x >= 0.0)
}

/// A field value plus its vehicle time (`{value, createdAt}` in history, bare number in SSE).
fn field(data: &Value, name: &str, fallback: Option<DateTime<Utc>>) -> Option<(DateTime<Utc>, f64)> {
    let v = data.get(name)?;
    let at = v.get("createdAt").and_then(parse_time).or(fallback)?;
    Some((at, num(v)?))
}

/// Readings from one history page; `next_cursor` for the next call.
pub fn parse_history(v: &Value) -> (Vec<Reading>, Option<u64>) {
    let mut out = Vec::new();
    for rec in v.get("response").and_then(Value::as_array).into_iter().flatten() {
        let at = rec.get("recorded_at").and_then(parse_time);
        let Some(data) = rec.get("data") else { continue };
        if let Some((ts, m)) = field(data, FSD_FIELD, at) {
            out.push(Reading { ts, miles: Some(m), total_miles: None });
        }
        if let Some((ts, m)) = field(data, TOTAL_FIELD, at) {
            out.push(Reading { ts, miles: None, total_miles: Some(m) });
        }
    }
    (out, v.get("next_cursor").and_then(Value::as_u64))
}

/// Pulls recorded history from `cursor` on. Returns readings and the cursor to store.
pub async fn history(ctx: &Ctx<'_>, vin: &str, cursor: Option<u64>) -> Result<(Vec<Reading>, Option<u64>), FleetError> {
    let mut all = Vec::new();
    let mut cur = cursor;
    for _ in 0..MAX_HISTORY_PAGES {
        let mut path = format!(
            "/api/1/vehicles/{}/telemetry/history?fields={}&limit=200",
            enc(vin),
            enc(&format!("{FSD_FIELD};{TOTAL_FIELD}"))
        );
        if let Some(c) = cur {
            path.push_str(&format!("&cursor={c}"));
        }
        let v = ctx.json(Method::GET, &path, None).await?;
        let (rows, next) = parse_history(&v);
        let empty = rows.is_empty();
        all.extend(rows);
        let advanced = next.is_some() && next != cur;
        if next.is_some() {
            cur = next;
        }
        if empty || !advanced {
            break;
        }
    }
    Ok((all, cur))
}

/// Incremental SSE parser (`event:` / `data:` lines, blank line ends an event).
#[derive(Default)]
pub struct SseParser {
    buf: String,
    event: Option<String>,
    data: String,
}

/// A parsed `data` event.
#[derive(Debug, PartialEq)]
pub struct SseData {
    pub readings: Vec<Reading>,
    pub cursor: Option<u64>,
}

impl SseParser {
    /// Feeds bytes; returns the complete `data` events.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseData> {
        self.buf.push_str(&String::from_utf8_lossy(chunk));
        let mut out = Vec::new();
        while let Some(i) = self.buf.find('\n') {
            let line: String = self.buf.drain(..=i).collect();
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                let ev = self.event.take();
                let data = std::mem::take(&mut self.data);
                if matches!(ev.as_deref(), None | Some("data"))
                    && let Ok(v) = serde_json::from_str::<Value>(&data)
                    && let Some(d) = parse_sse_data(&v)
                {
                    out.push(d);
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("event:") {
                self.event = Some(rest.trim().to_string());
            } else if let Some(rest) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
            }
            // `id:`, `retry:` and `:` comments are ignored.
        }
        // Never buffer unbounded garbage.
        if self.buf.len() > 1 << 20 {
            self.buf.clear();
        }
        out
    }
}

/// `{createdAt, vin, cursor?, data: {Field: number|null}}`.
pub fn parse_sse_data(v: &Value) -> Option<SseData> {
    let data = v.get("data")?;
    let at = v.get("createdAt").and_then(parse_time);
    let mut readings = Vec::new();
    if let Some((ts, m)) = field(data, FSD_FIELD, at) {
        readings.push(Reading { ts, miles: Some(m), total_miles: None });
    }
    if let Some((ts, m)) = field(data, TOTAL_FIELD, at) {
        readings.push(Reading { ts, miles: None, total_miles: Some(m) });
    }
    let cursor = v.get("cursor").and_then(Value::as_u64);
    (!readings.is_empty() || cursor.is_some()).then_some(SseData { readings, cursor })
}

/// Reads one SSE connection until it ends (connection drop, 90 s without data) or `stop` is
/// set (checked every few seconds). Calls `on_data` for every event; returns the last cursor seen.
pub async fn stream_once<F, Fut>(
    ctx: &Ctx<'_>,
    vin: &str,
    cursor: Option<u64>,
    stop: &std::sync::atomic::AtomicBool,
    mut on_data: F,
) -> Result<Option<u64>, FleetError>
where
    F: FnMut(SseData) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    use std::sync::atomic::Ordering;
    let mut path = format!("/sse/{}?topics=data", enc(vin));
    if let Some(c) = cursor {
        path.push_str(&format!("&cursor={c}"));
    }
    let resp = ctx.sse(&path).await?;
    let mut stream = resp.bytes_stream();
    let mut parser = SseParser::default();
    let mut last = cursor;
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let chunk = tokio::select! {
            c = stream.next() => c,
            _ = tick.tick() => continue,
        };
        // End of stream, idle timeout or reset: the caller reconnects with the cursor.
        let Some(Ok(bytes)) = chunk else { break };
        for d in parser.push(&bytes) {
            if d.cursor.is_some() {
                last = d.cursor;
            }
            on_data(d).await;
        }
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_events() {
        let mut p = SseParser::default();
        assert!(p.push(b": keepalive\n\nevent: data\ndata: {\"createdAt\":\"2026-11-01T10:05:00Z\",\"vin\":\"5YJ3E1EA0XF000000\",").is_empty());
        let ev = p.push(b"\"cursor\":42,\"data\":{\"SelfDrivingMilesSinceReset\":101.0,\"Odometer\":1}}\r\n\r\nevent: state\ndata: {\"state\":\"online\"}\n\n");
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].cursor, Some(42));
        assert_eq!(ev[0].readings, vec![Reading { ts: parse_time(&json!("2026-11-01T10:05:00Z")).unwrap(), miles: Some(101.0), total_miles: None }]);
        // Events without our fields still carry a cursor; others are ignored.
        let ev = p.push(b"data: {\"createdAt\":\"2026-11-01T10:06:00Z\",\"cursor\":43,\"data\":{\"Odometer\":2}}\n\n");
        assert_eq!(ev, vec![SseData { readings: vec![], cursor: Some(43) }]);
        assert!(p.push(b"data: not json\n\n").is_empty());
    }

    #[test]
    fn history_page() {
        let v = json!({"response": [
            {"recorded_at": "2026-11-01T10:06:00Z", "data": {
                "SelfDrivingMilesSinceReset": {"value": 102, "createdAt": "2026-11-01T10:05:30Z"},
                "MilesSinceReset": {"value": 900.5, "createdAt": "2026-11-01T10:05:00Z", "unit": "mi"}}},
            {"recorded_at": "2026-11-01T10:08:00Z", "data": {"SelfDrivingMilesSinceReset": {"value": "103"}}}
        ], "next_cursor": 7});
        let (r, c) = parse_history(&v);
        assert_eq!(c, Some(7));
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].miles, Some(102.0));
        assert_eq!(r[0].ts, parse_time(&json!("2026-11-01T10:05:30Z")).unwrap(), "the vehicle time wins over recorded_at");
        assert_eq!(r[1].total_miles, Some(900.5));
        assert_eq!(r[2].ts, parse_time(&json!("2026-11-01T10:08:00Z")).unwrap());
    }
}
