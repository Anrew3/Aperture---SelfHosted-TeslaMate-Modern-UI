//! What location detail tool results may contain.
//!
//! By default ("share precise locations" off) coordinates are rounded to
//! 0.01° (about 1 km), street addresses are reduced to the city, and heat-map
//! cells are capped at H3 resolution 7. Geofence names (user-chosen labels)
//! are kept. VINs and drive paths are never part of any tool result.

use serde_json::Value;

use crate::db::Place;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Privacy {
    pub precise: bool,
}

impl Privacy {
    pub fn coarse() -> Self {
        Self { precise: false }
    }

    pub fn coord(&self, v: f64) -> f64 {
        if self.precise { (v * 1e5).round() / 1e5 } else { (v * 100.0).round() / 100.0 }
    }

    pub fn opt_coord(&self, v: Option<f64>) -> Option<f64> {
        v.map(|x| self.coord(x))
    }

    /// The city part of an address. Aperture renders addresses as
    /// `"<name or street>, <city>"`, TeslaMate's display name as
    /// `"<place>, <city>, <state>, <country>"`.
    pub fn address(&self, a: Option<&str>) -> Option<String> {
        let a = a?.trim();
        if a.is_empty() {
            return None;
        }
        if self.precise {
            return Some(a.to_string());
        }
        let parts: Vec<&str> = a.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
        match parts.len() {
            0 | 1 => None,
            2 => Some(parts[1].to_string()),
            n => Some(parts[n - 3].to_string()),
        }
    }

    /// A short label for a place: the geofence name, else the (redacted) address.
    pub fn place_name(&self, p: &Place) -> Option<String> {
        p.geofence_name.clone().or_else(|| self.address(p.address.as_deref()))
    }

    pub fn place(&self, p: &Place) -> Value {
        serde_json::json!({
            "name": self.place_name(p),
            "geofence_id": p.geofence_id,
            "latitude": self.opt_coord(p.latitude),
            "longitude": self.opt_coord(p.longitude),
        })
    }

    /// Maximum heat-map resolution the model may see.
    pub fn max_h3_resolution(&self) -> u8 {
        if self.precise { 9 } else { 7 }
    }

    /// Recursively applies the policy to any service result: rounds
    /// coordinates, reduces `address` fields (and `name` of places without a
    /// geofence) to the city, drops `path` arrays, `vin` and `heading`.
    pub fn scrub_deep(&self, v: &mut Value) {
        match v {
            Value::Object(o) => {
                o.remove("path");
                o.remove("vin");
                for k in ["latitude", "longitude", "lat", "lon", "lng"] {
                    if let Some(x) = o.get(k).and_then(Value::as_f64) {
                        o.insert(k.into(), Value::from(self.coord(x)));
                    }
                }
                if !self.precise {
                    o.remove("heading");
                    let keys: Vec<String> = o.keys().filter(|k| *k == "address" || k.ends_with("_address")).cloned().collect();
                    for k in keys {
                        if let Some(a) = o.get(&k).and_then(Value::as_str).map(str::to_string) {
                            o.insert(k, self.address(Some(&a)).map(Value::from).unwrap_or(Value::Null));
                        }
                    }
                    if o.get("geofence_id").is_some_and(Value::is_null)
                        && let Some(n) = o.get("name").and_then(Value::as_str).map(str::to_string)
                    {
                        o.insert("name".into(), self.address(Some(&n)).map(Value::from).unwrap_or(Value::from("Unknown place")));
                    }
                }
                for x in o.values_mut() {
                    self.scrub_deep(x);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| self.scrub_deep(x)),
            _ => {}
        }
    }

    /// Rounds `latitude`/`longitude`-like keys and drops `heading` in a JSON object (in place).
    pub fn scrub_object(&self, v: &mut Value) {
        if let Some(o) = v.as_object_mut() {
            for k in ["latitude", "longitude"] {
                if let Some(x) = o.get(k).and_then(Value::as_f64) {
                    o.insert(k.into(), Value::from(self.coord(x)));
                }
            }
            if !self.precise {
                o.remove("heading");
                o.remove("elevation");
                if let Some(d) = o.get("active_route_destination").and_then(Value::as_str).map(str::to_string) {
                    o.insert("active_route_destination".into(), self.address(Some(&d)).map(Value::from).unwrap_or(Value::Null));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn coarse_rounds_and_redacts() {
        let p = Privacy::coarse();
        assert_eq!(p.coord(37.779312), 37.78);
        assert_eq!(p.coord(-122.419311), -122.42);
        assert_eq!(p.address(Some("1 Example Street, San Francisco, CA, USA")).as_deref(), Some("San Francisco"));
        assert_eq!(p.address(Some("Civic Center, San Francisco")).as_deref(), Some("San Francisco"));
        assert_eq!(p.address(Some("Somewhere")), None);
        assert_eq!(p.max_h3_resolution(), 7);
        let place = Place {
            address: Some("Example Street 1, San Francisco".into()),
            geofence_id: None,
            geofence_name: None,
            latitude: Some(37.7680123),
            longitude: Some(-122.3920456),
        };
        let v = p.place(&place);
        assert_eq!(v["name"], "San Francisco");
        assert_eq!(v["latitude"], 37.77);
        assert!(!v.to_string().contains("Example Street"));
        let mut s = json!({"latitude": 37.7680123, "longitude": -122.39, "heading": 90, "active_route_destination": "1 Example Street, San Francisco, CA, USA"});
        p.scrub_object(&mut s);
        assert_eq!(s, json!({"latitude": 37.77, "longitude": -122.39, "active_route_destination": "San Francisco"}));
    }

    #[test]
    fn precise_keeps_detail() {
        let p = Privacy { precise: true };
        assert_eq!(p.coord(37.7793123), 37.77931);
        assert_eq!(p.address(Some("1 Example Street, San Francisco")).as_deref(), Some("1 Example Street, San Francisco"));
    }
}
