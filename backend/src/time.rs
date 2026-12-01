//! Timestamp helpers. TeslaMate stores `timestamp without time zone` in UTC.

use chrono::{DateTime, NaiveDateTime, SecondsFormat, Utc};
use serde::{Serialize, Serializer};

/// A UTC timestamp that serializes as ISO-8601 with a `Z` suffix and
/// millisecond precision only when needed (`2026-11-30T14:00:00Z`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ts(pub DateTime<Utc>);

impl Ts {
    pub fn from_naive(n: NaiveDateTime) -> Self {
        Ts(n.and_utc())
    }
    pub fn unix_ms(&self) -> i64 {
        self.0.timestamp_millis()
    }
}

impl Serialize for Ts {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let fmt = if self.0.timestamp_subsec_millis() == 0 {
            SecondsFormat::Secs
        } else {
            SecondsFormat::Millis
        };
        s.serialize_str(&self.0.to_rfc3339_opts(fmt, true))
    }
}

/// OpenAPI: an ISO-8601 UTC timestamp string (component `Iso`).
impl utoipa::PartialSchema for Ts {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{KnownFormat, ObjectBuilder, SchemaFormat, Type};
        ObjectBuilder::new()
            .schema_type(Type::String)
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::DateTime)))
            .description(Some("ISO-8601 UTC timestamp, e.g. 2026-11-30T14:00:00Z"))
            .into()
    }
}

impl utoipa::ToSchema for Ts {
    fn name() -> std::borrow::Cow<'static, str> {
        "Iso".into()
    }
}

pub fn opt(n: Option<NaiveDateTime>) -> Option<Ts> {
    n.map(Ts::from_naive)
}

/// Parses an ISO-8601 query value: RFC 3339, or a naive datetime / date taken as UTC.
pub fn parse_iso(s: &str) -> Option<DateTime<Utc>> {
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Utc));
    }
    for f in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S%.f"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, f) {
            return Some(n.and_utc());
        }
    }
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|n| n.and_utc())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_utc_z() {
        let t = Ts(parse_iso("2026-11-30T14:00:00+00:00").unwrap());
        assert_eq!(serde_json::to_string(&t).unwrap(), "\"2026-11-30T14:00:00Z\"");
        let t = Ts(parse_iso("2026-11-30T14:00:00.250Z").unwrap());
        assert_eq!(serde_json::to_string(&t).unwrap(), "\"2026-11-30T14:00:00.250Z\"");
    }

    #[test]
    fn parses_variants() {
        assert!(parse_iso("2026-11-30").is_some());
        assert!(parse_iso("2026-11-30T10:00:00").is_some());
        assert!(parse_iso("2026-11-30T10:00:00.123456Z").is_some());
        assert!(parse_iso("nope").is_none());
    }
}
