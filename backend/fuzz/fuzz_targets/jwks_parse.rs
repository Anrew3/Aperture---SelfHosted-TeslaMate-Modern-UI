//! Cloudflare Access signing keys (JWKS) arrive over the network. The parser must reject or
//! skip anything malformed without panicking.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = aperture::cf_access::fuzz_parse_jwks(data);
});
