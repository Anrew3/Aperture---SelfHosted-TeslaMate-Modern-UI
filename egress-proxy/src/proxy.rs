//! The CONNECT handler.
//!
//! For every client connection, in order:
//! 1. read the request head (≤ 8 KiB, within the handshake timeout);
//! 2. require `CONNECT host:443 HTTP/1.x` with an allowlisted DNS host name
//!    (anything else: 403/405/400 and close);
//! 3. resolve the host and refuse if *any* answer is not a public address;
//! 4. answer `200`, then read the TLS ClientHello and require its SNI to equal
//!    the CONNECT host (otherwise close);
//! 5. connect to the address that was checked, forward the ClientHello and
//!    relay bytes until either side closes or the idle/total timeout fires.
//!
//! Every connection ends with exactly one log line (`event=tunnel`).

use std::{
    future::Future,
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    time::{Instant, sleep, sleep_until, timeout, timeout_at},
};

use crate::{
    config::{Config, normalize_host},
    log::{self, V},
    policy, tls,
};

const MAX_HEAD: usize = 8 * 1024;
const MAX_HELLO_BUF: usize = tls::MAX_HELLO + 4 * 1024;
/// After one side of a tunnel closes, how long the other side may keep it open.
const HALF_CLOSE_GRACE: Duration = Duration::from_secs(5);

/// Resolves host names. Swappable so tests can return any address.
pub trait Resolver: Send + Sync + 'static {
    fn resolve(&self, host: &str) -> impl Future<Output = io::Result<Vec<IpAddr>>> + Send;
}

/// The system resolver (Docker's embedded DNS inside a container).
pub struct SystemResolver;

impl Resolver for SystemResolver {
    async fn resolve(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        Ok(tokio::net::lookup_host((host, 443)).await?.map(|a| a.ip()).collect())
    }
}

/// Opens upstream connections. Swappable so tests can redirect to a local server.
pub trait Connector: Send + Sync + 'static {
    fn connect(&self, addr: SocketAddr) -> impl Future<Output = io::Result<TcpStream>> + Send;
}

pub struct TcpConnector;

impl Connector for TcpConnector {
    async fn connect(&self, addr: SocketAddr) -> io::Result<TcpStream> {
        TcpStream::connect(addr).await
    }
}

pub struct Proxy<R, C> {
    cfg: Arc<Config>,
    resolver: R,
    connector: C,
    slots: Arc<Semaphore>,
}

/// Why a connection was refused (`status` is sent before closing, if any).
#[derive(Debug)]
struct Deny {
    status: Option<u16>,
    reason: &'static str,
}

fn deny(status: Option<u16>, reason: &'static str) -> Deny {
    Deny { status, reason }
}

/// What happened, for the log line.
#[derive(Default)]
struct Record {
    method: Option<&'static str>,
    host: Option<String>,
    ip: Option<IpAddr>,
    up: u64,
    down: u64,
}

impl<R: Resolver, C: Connector> Proxy<R, C> {
    pub fn new(cfg: Arc<Config>, resolver: R, connector: C) -> Arc<Self> {
        let slots = Arc::new(Semaphore::new(cfg.limits.max_connections));
        Arc::new(Proxy { cfg, resolver, connector, slots })
    }

    /// Accepts connections forever.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        loop {
            let (sock, peer) = match listener.accept().await {
                Ok(c) => c,
                Err(e) => {
                    // e.g. out of file descriptors: back off instead of spinning.
                    log::emit(&[("event", "accept_error".into()), ("error", V::S(&e.to_string()))]);
                    sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            let _ = sock.set_nodelay(true);
            match self.slots.clone().try_acquire_owned() {
                Ok(permit) => {
                    let me = self.clone();
                    tokio::spawn(async move {
                        me.handle(sock, peer).await;
                        drop(permit);
                    });
                }
                Err(_) => {
                    // Best effort, never blocks: the socket is dropped right after.
                    let _ = sock.try_write(b"HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                    log::emit(&[
                        ("event", "tunnel".into()),
                        ("decision", "deny".into()),
                        ("reason", "too_many_connections".into()),
                        ("peer", V::S(&peer.to_string())),
                    ]);
                }
            }
        }
    }

    /// Handles one client connection and logs its outcome.
    pub async fn handle(&self, mut client: TcpStream, peer: SocketAddr) {
        let started = Instant::now();
        let mut rec = Record::default();
        let result = self.tunnel(&mut client, started, &mut rec).await;
        let (decision, reason) = match &result {
            Ok(end) => ("allow", *end),
            Err(d) => ("deny", d.reason),
        };
        if let Err(Deny { status: Some(code), .. }) = &result {
            let _ = timeout(Duration::from_secs(2), client.write_all(response(*code).as_bytes())).await;
        }
        let _ = timeout(Duration::from_secs(2), client.shutdown()).await;
        let peer_s = peer.to_string();
        let ip_s = rec.ip.map(|i| i.to_string());
        let mut fields = vec![
            ("event", V::S("tunnel")),
            ("decision", V::S(decision)),
            ("reason", V::S(reason)),
            ("peer", V::S(&peer_s)),
        ];
        if let Some(m) = rec.method {
            fields.push(("method", V::S(m)));
        }
        if let Some(h) = &rec.host {
            fields.push(("host", V::S(h)));
        }
        if let Some(i) = &ip_s {
            fields.push(("ip", V::S(i)));
        }
        if let Ok(_) | Err(Deny { status: None, .. }) = &result {
            fields.push(("bytes_up", V::N(rec.up)));
            fields.push(("bytes_down", V::N(rec.down)));
        }
        fields.push(("ms", V::N(started.elapsed().as_millis() as u64)));
        log::emit(&fields);
    }

    async fn tunnel(&self, client: &mut TcpStream, started: Instant, rec: &mut Record) -> Result<&'static str, Deny> {
        let lim = self.cfg.limits;
        let total_deadline = started + lim.total;

        // 1. Request head.
        let mut buf = Vec::with_capacity(1024);
        let head_len = match timeout(lim.handshake, read_head(client, &mut buf)).await {
            Err(_) => return Err(deny(Some(408), "handshake_timeout")),
            Ok(Err(d)) => return Err(d),
            Ok(Ok(n)) => n,
        };
        let head = std::str::from_utf8(&buf[..head_len]).map_err(|_| deny(Some(400), "bad_request"))?;

        // 2. Method, target, port, allowlist.
        let host = check_request(&self.cfg, head, rec)?;
        let early = buf[head_len..].to_vec();

        // 3. Resolve and refuse anything that is not public.
        let addrs = match timeout(lim.connect, self.resolver.resolve(&host)).await {
            Ok(Ok(a)) if !a.is_empty() => a,
            Ok(_) => return Err(deny(Some(502), "dns_failed")),
            Err(_) => return Err(deny(Some(504), "dns_timeout")),
        };
        if let Some(bad) = addrs.iter().find(|ip| policy::refused(**ip).is_some()) {
            rec.ip = Some(*bad);
            return Err(deny(Some(403), "non_public_ip"));
        }

        // 4. Tunnel established, now the ClientHello must name the same host.
        timeout(lim.handshake, client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n"))
            .await
            .map_err(|_| deny(None, "handshake_timeout"))?
            .map_err(|_| deny(None, "client_closed"))?;
        let hello = match timeout(lim.handshake, read_hello(client, early)).await {
            Err(_) => return Err(deny(None, "hello_timeout")),
            Ok(r) => r?,
        };
        match hello.1 {
            None => return Err(deny(None, "sni_missing")),
            Some(sni) if sni != host => return Err(deny(None, "sni_mismatch")),
            Some(_) => {}
        }

        // 5. Connect to a checked address and relay.
        let mut upstream = None;
        for ip in &addrs {
            rec.ip = Some(*ip);
            if let Ok(Ok(s)) = timeout(lim.connect, self.connector.connect(SocketAddr::new(*ip, 443))).await {
                upstream = Some(s);
                break;
            }
        }
        let mut upstream = upstream.ok_or_else(|| deny(None, "connect_failed"))?;
        let _ = upstream.set_nodelay(true);
        timeout(lim.idle, upstream.write_all(&hello.0))
            .await
            .map_err(|_| deny(None, "idle_timeout"))?
            .map_err(|_| deny(None, "upstream_closed"))?;
        rec.up = hello.0.len() as u64;
        Ok(relay(client, &mut upstream, lim.idle, total_deadline, rec).await)
    }
}

fn response(code: u16) -> String {
    let text = match code {
        400 => "Bad Request",
        403 => "Forbidden",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        431 => "Request Header Fields Too Large",
        502 => "Bad Gateway",
        504 => "Gateway Timeout",
        _ => "Error",
    };
    let allow = if code == 405 { "Allow: CONNECT\r\n" } else { "" };
    format!("HTTP/1.1 {code} {text}\r\n{allow}Connection: close\r\nContent-Length: 0\r\n\r\n")
}

/// Reads until the end of the request head; returns its length (incl. CRLFCRLF).
async fn read_head(client: &mut TcpStream, buf: &mut Vec<u8>) -> Result<usize, Deny> {
    let mut chunk = [0u8; 2048];
    loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            return Ok(i + 4);
        }
        if buf.len() >= MAX_HEAD {
            return Err(deny(Some(431), "head_too_large"));
        }
        let n = client.read(&mut chunk).await.map_err(|_| deny(None, "client_closed"))?;
        if n == 0 {
            return Err(deny(None, "client_closed"));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// Validates the request line and returns the allowlisted host.
fn check_request(cfg: &Config, head: &str, rec: &mut Record) -> Result<String, Deny> {
    let line = head.split("\r\n").next().unwrap_or_default();
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(deny(Some(400), "bad_request"));
    };
    if !version.starts_with("HTTP/1.") {
        return Err(deny(Some(400), "bad_request"));
    }
    if method != "CONNECT" {
        rec.method = Some(match method {
            "GET" => "GET",
            "POST" => "POST",
            "PUT" => "PUT",
            "HEAD" => "HEAD",
            "DELETE" => "DELETE",
            "OPTIONS" => "OPTIONS",
            _ => "other",
        });
        let plain = target.len() > 7 && target[..7].eq_ignore_ascii_case("http://");
        return Err(deny(Some(405), if plain { "plain_http" } else { "method_not_allowed" }));
    }
    rec.method = Some("CONNECT");
    let Some((h, port)) = target.rsplit_once(':') else {
        return Err(deny(Some(400), "bad_target"));
    };
    if h.starts_with('[') || h.parse::<IpAddr>().is_ok() {
        return Err(deny(Some(403), "ip_literal"));
    }
    let host = normalize_host(h).ok_or_else(|| deny(Some(403), "bad_host"))?;
    rec.host = Some(host.clone());
    if port != "443" {
        return Err(deny(Some(403), "port_not_allowed"));
    }
    if !cfg.allows(&host) {
        return Err(deny(Some(403), "not_allowlisted"));
    }
    Ok(host)
}

/// Reads the ClientHello. Returns the bytes read so far (to forward) and the SNI.
async fn read_hello(client: &mut TcpStream, mut buf: Vec<u8>) -> Result<(Vec<u8>, Option<String>), Deny> {
    let mut chunk = [0u8; 4096];
    loop {
        match tls::parse(&buf) {
            tls::Hello::Sni(sni) => return Ok((buf, sni)),
            tls::Hello::Invalid(_) => return Err(deny(None, "not_tls")),
            tls::Hello::NeedMore if buf.len() >= MAX_HELLO_BUF => return Err(deny(None, "not_tls")),
            tls::Hello::NeedMore => {}
        }
        let n = client.read(&mut chunk).await.map_err(|_| deny(None, "client_closed"))?;
        if n == 0 {
            return Err(deny(None, "client_closed"));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// Copies bytes both ways until both sides close, an error, or a timeout.
/// Returns why it ended.
async fn relay(
    client: &mut TcpStream,
    upstream: &mut TcpStream,
    idle: Duration,
    deadline: Instant,
    rec: &mut Record,
) -> &'static str {
    let (mut cr, mut cw) = client.split();
    let (mut ur, mut uw) = upstream.split();
    let mut cbuf = vec![0u8; 16 * 1024];
    let mut ubuf = vec![0u8; 16 * 1024];
    let (mut c_open, mut u_open) = (true, true);
    loop {
        if !c_open && !u_open {
            return "closed";
        }
        // Once one side has closed, the other gets only a short grace period.
        let half_closed = !c_open || !u_open;
        let idle_at = Instant::now() + if half_closed { idle.min(HALF_CLOSE_GRACE) } else { idle };
        tokio::select! {
            _ = sleep_until(deadline) => return "total_timeout",
            _ = sleep_until(idle_at) => return if half_closed { "closed" } else { "idle_timeout" },
            r = cr.read(&mut cbuf), if c_open => match r {
                Ok(0) | Err(_) => { c_open = false; let _ = uw.shutdown().await; }
                Ok(n) => {
                    match timeout_at(deadline.min(Instant::now() + idle), uw.write_all(&cbuf[..n])).await {
                        Ok(Ok(())) => rec.up += n as u64,
                        Ok(Err(_)) => return "upstream_error",
                        Err(_) => return "idle_timeout",
                    }
                }
            },
            r = ur.read(&mut ubuf), if u_open => match r {
                Ok(0) | Err(_) => { u_open = false; let _ = cw.shutdown().await; }
                Ok(n) => {
                    match timeout_at(deadline.min(Instant::now() + idle), cw.write_all(&ubuf[..n])).await {
                        Ok(Ok(())) => rec.down += n as u64,
                        Ok(Err(_)) => return "client_error",
                        Err(_) => return "idle_timeout",
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::parse(br#"hosts = ["dcfctracker.com", "*.cloudflareaccess.com"]"#).unwrap()
    }

    fn check(head: &str) -> Result<String, Deny> {
        check_request(&cfg(), head, &mut Record::default())
    }

    fn reason(head: &str) -> (Option<u16>, &'static str) {
        let d = check(head).unwrap_err();
        (d.status, d.reason)
    }

    #[test]
    fn request_line() {
        assert_eq!(check("CONNECT dcfctracker.com:443 HTTP/1.1\r\nHost: x\r\n\r\n").unwrap(), "dcfctracker.com");
        assert_eq!(check("CONNECT DCFCTRACKER.com:443 HTTP/1.0\r\n\r\n").unwrap(), "dcfctracker.com");
        assert_eq!(check("CONNECT your-team.cloudflareaccess.com:443 HTTP/1.1\r\n\r\n").unwrap(), "your-team.cloudflareaccess.com");
        assert_eq!(reason("CONNECT example.com:443 HTTP/1.1\r\n\r\n"), (Some(403), "not_allowlisted"));
        assert_eq!(reason("CONNECT dcfctracker.com:80 HTTP/1.1\r\n\r\n"), (Some(403), "port_not_allowed"));
        assert_eq!(reason("CONNECT dcfctracker.com:8443 HTTP/1.1\r\n\r\n"), (Some(403), "port_not_allowed"));
        assert_eq!(reason("CONNECT dcfctracker.com:0443 HTTP/1.1\r\n\r\n"), (Some(403), "port_not_allowed"));
        assert_eq!(reason("CONNECT dcfctracker.com HTTP/1.1\r\n\r\n"), (Some(400), "bad_target"));
        assert_eq!(reason("CONNECT 192.0.2.1:443 HTTP/1.1\r\n\r\n"), (Some(403), "ip_literal"));
        assert_eq!(reason("CONNECT [2001:db8::1]:443 HTTP/1.1\r\n\r\n"), (Some(403), "ip_literal"));
        assert_eq!(reason("CONNECT dcfctracker.com.:443 HTTP/1.1\r\n\r\n"), (Some(403), "bad_host"));
        assert_eq!(reason("CONNECT user@dcfctracker.com:443 HTTP/1.1\r\n\r\n"), (Some(403), "bad_host"));
        assert_eq!(reason("GET http://dcfctracker.com/ HTTP/1.1\r\n\r\n"), (Some(405), "plain_http"));
        assert_eq!(reason("POST https://dcfctracker.com/ HTTP/1.1\r\n\r\n"), (Some(405), "method_not_allowed"));
        assert_eq!(reason("connect dcfctracker.com:443 HTTP/1.1\r\n\r\n"), (Some(405), "method_not_allowed"));
        assert_eq!(reason("CONNECT dcfctracker.com:443\r\n\r\n"), (Some(400), "bad_request"));
        assert_eq!(reason("CONNECT  dcfctracker.com:443 HTTP/1.1\r\n\r\n"), (Some(400), "bad_request"));
        assert_eq!(reason("CONNECT dcfctracker.com:443 HTTP/2\r\n\r\n"), (Some(400), "bad_request"));
    }
}
