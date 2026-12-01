//! The decrypted secrets.env text (and the legacy plaintext file) is parsed line by line and
//! each known key is validated. Must never panic on any content.
#![no_main]
use aperture::secrets_file::{parse, parse_line};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    let _ = parse(text);
    for line in text.lines() {
        let _ = parse_line(line);
    }
});
