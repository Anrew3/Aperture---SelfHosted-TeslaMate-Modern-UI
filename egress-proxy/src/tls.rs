//! Reads the SNI from a TLS ClientHello without terminating TLS.
//!
//! Only the bytes needed to find the `server_name` extension are parsed. The
//! proxy never decrypts anything and never logs the bytes.

use crate::config::normalize_host;

/// Largest ClientHello handshake message accepted (real ones are 0.5 to 2 KiB).
pub const MAX_HELLO: usize = 32 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Hello {
    /// Not enough bytes yet.
    NeedMore,
    /// A complete ClientHello. `None` when it carries no usable SNI.
    Sni(Option<String>),
    /// Not a TLS ClientHello (plain HTTP, garbage, oversize).
    Invalid(&'static str),
}

/// Parses the ClientHello at the start of `buf`, which may span several TLS
/// records.
pub fn parse(buf: &[u8]) -> Hello {
    // Reassemble the handshake bytes from consecutive handshake records.
    let mut hs: Vec<u8> = Vec::new();
    let mut pos = 0;
    loop {
        if buf.len() < pos + 5 {
            return if buf.len() > pos && buf[pos] != 22 { Hello::Invalid("not a TLS handshake record") } else { Hello::NeedMore };
        }
        let (ct, major, len) = (buf[pos], buf[pos + 1], u16::from_be_bytes([buf[pos + 3], buf[pos + 4]]) as usize);
        if ct != 22 || major != 3 {
            return Hello::Invalid("not a TLS handshake record");
        }
        if len == 0 || len > 16384 {
            return Hello::Invalid("bad TLS record length");
        }
        if buf.len() < pos + 5 + len {
            return Hello::NeedMore;
        }
        hs.extend_from_slice(&buf[pos + 5..pos + 5 + len]);
        pos += 5 + len;
        if hs.len() >= 4 {
            if hs[0] != 1 {
                return Hello::Invalid("first handshake message is not a ClientHello");
            }
            let mlen = u32::from_be_bytes([0, hs[1], hs[2], hs[3]]) as usize;
            if mlen > MAX_HELLO {
                return Hello::Invalid("ClientHello too large");
            }
            if hs.len() >= 4 + mlen {
                return match sni_from_body(&hs[4..4 + mlen]) {
                    Ok(sni) => Hello::Sni(sni),
                    Err(e) => Hello::Invalid(e),
                };
            }
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], &'static str> {
        if self.0.len() < n {
            return Err("truncated ClientHello");
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<usize, &'static str> {
        Ok(self.take(1)?[0] as usize)
    }
    fn u16(&mut self) -> Result<usize, &'static str> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]) as usize)
    }
    fn vec8(&mut self) -> Result<&'a [u8], &'static str> {
        let n = self.u8()?;
        self.take(n)
    }
    fn vec16(&mut self) -> Result<&'a [u8], &'static str> {
        let n = self.u16()?;
        self.take(n)
    }
}

fn sni_from_body(body: &[u8]) -> Result<Option<String>, &'static str> {
    let mut r = Reader(body);
    r.take(2)?; // legacy_version
    r.take(32)?; // random
    r.vec8()?; // legacy_session_id
    r.vec16()?; // cipher_suites
    r.vec8()?; // legacy_compression_methods
    if r.0.is_empty() {
        return Ok(None); // no extensions at all
    }
    let mut exts = Reader(r.vec16()?);
    let mut sni = None;
    while !exts.0.is_empty() {
        let ty = exts.u16()?;
        let data = exts.vec16()?;
        if ty != 0 {
            continue;
        }
        if sni.is_some() {
            return Err("duplicate server_name extension");
        }
        let mut list = Reader(Reader(data).vec16()?);
        let mut name = None;
        while !list.0.is_empty() {
            let kind = list.u8()?;
            let value = list.vec16()?;
            if kind == 0 {
                if name.is_some() {
                    return Err("more than one host_name in server_name");
                }
                name = Some(value);
            }
        }
        // A server_name that is not a valid DNS name counts as missing.
        sni = Some(name.and_then(|n| std::str::from_utf8(n).ok()).and_then(normalize_host));
    }
    Ok(sni.flatten())
}

/// Builds a minimal ClientHello for tests (one record, optional SNI).
#[doc(hidden)]
pub fn test_client_hello(sni: Option<&str>) -> Vec<u8> {
    let mut exts = Vec::new();
    if let Some(name) = sni {
        let n = name.as_bytes();
        let mut list = vec![0u8];
        list.extend_from_slice(&(n.len() as u16).to_be_bytes());
        list.extend_from_slice(n);
        let mut data = (list.len() as u16).to_be_bytes().to_vec();
        data.extend_from_slice(&list);
        exts.extend_from_slice(&0u16.to_be_bytes());
        exts.extend_from_slice(&(data.len() as u16).to_be_bytes());
        exts.extend_from_slice(&data);
    }
    // supported_versions (TLS 1.3) so it looks like a modern hello.
    exts.extend_from_slice(&[0x00, 0x2b, 0x00, 0x03, 0x02, 0x03, 0x04]);
    let mut body = vec![3, 3];
    body.extend_from_slice(&[7u8; 32]);
    body.push(0); // session id
    body.extend_from_slice(&[0, 2, 0x13, 0x01]); // one cipher suite
    body.extend_from_slice(&[1, 0]); // null compression
    body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
    body.extend_from_slice(&exts);
    let mut hs = vec![1];
    hs.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    hs.extend_from_slice(&body);
    let mut rec = vec![22, 3, 1];
    rec.extend_from_slice(&(hs.len() as u16).to_be_bytes());
    rec.extend_from_slice(&hs);
    rec
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_sni() {
        let h = test_client_hello(Some("DCFCTracker.com"));
        assert_eq!(parse(&h), Hello::Sni(Some("dcfctracker.com".into())));
    }

    #[test]
    fn missing_sni() {
        assert_eq!(parse(&test_client_hello(None)), Hello::Sni(None));
        // An IP literal in SNI is not a valid host name.
        assert_eq!(parse(&test_client_hello(Some("10.0.0.1"))), Hello::Sni(None));
    }

    #[test]
    fn incremental() {
        let h = test_client_hello(Some("example.com"));
        for i in 0..h.len() {
            assert_eq!(parse(&h[..i]), Hello::NeedMore, "prefix {i}");
        }
        assert!(matches!(parse(&h), Hello::Sni(Some(_))));
    }

    #[test]
    fn split_across_records() {
        let h = test_client_hello(Some("example.com"));
        let hs = &h[5..];
        let (a, b) = hs.split_at(10);
        let mut buf = Vec::new();
        for part in [a, b] {
            buf.extend_from_slice(&[22, 3, 1]);
            buf.extend_from_slice(&(part.len() as u16).to_be_bytes());
            buf.extend_from_slice(part);
        }
        assert_eq!(parse(&buf), Hello::Sni(Some("example.com".into())));
    }

    #[test]
    fn rejects_non_tls() {
        assert!(matches!(parse(b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n"), Hello::Invalid(_)));
        assert!(matches!(parse(b"G"), Hello::Invalid(_)));
        assert!(matches!(parse(&[22, 3, 1, 0, 0]), Hello::Invalid(_)));
        // A handshake record that is not a ClientHello (ServerHello = 2).
        let mut h = test_client_hello(Some("example.com"));
        h[5] = 2;
        assert!(matches!(parse(&h), Hello::Invalid(_)));
        // Truncated body inside a complete record.
        let mut h = test_client_hello(Some("example.com"));
        let cut = h.len() - 20;
        h.truncate(cut);
        let len = (h.len() - 5) as u16;
        h[3..5].copy_from_slice(&len.to_be_bytes());
        let mlen = (h.len() - 9) as u32 + 50; // claims more than is there, but within one record
        h[6..9].copy_from_slice(&mlen.to_be_bytes()[1..]);
        assert_eq!(parse(&h), Hello::NeedMore);
    }
}
