//! TeslaMate MQTT messages are external input. Input layout: first line is the topic key
//! (the part after `cars/{id}/`), the rest is the payload. Also exercises topic splitting and
//! the scalar/timestamp parsers.
#![no_main]
use aperture::mqtt::{LiveState, fold, parse_bool, parse_num, parse_topic, parse_ts};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    let (key, payload) = text.split_once('\n').unwrap_or((text, ""));

    let mut state = LiveState::new(1);
    state.apply(key, payload);
    // More messages on top of existing state must not panic either.
    state.apply("location", payload);
    state.apply("active_route", payload);

    let _ = parse_topic("teslamate/cars/", key);
    let _ = parse_num(payload);
    let _ = parse_bool(payload);
    let _ = parse_ts(payload);

    let topic = format!("teslamate/cars/1/{key}");
    let _ = fold("teslamate/cars/", &[(topic.as_str(), payload), (key, payload)]);
});
