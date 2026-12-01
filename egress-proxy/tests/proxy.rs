//! End-to-end tests over real loopback sockets, with a fake resolver (so a host
//! can "resolve" to any address) and a fake connector (so an allowed tunnel to
//! a public address actually lands on a local test server).

use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use aperture_egress::{
    config::Config,
    proxy::{Connector, Proxy, Resolver},
    tls::test_client_hello,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

struct FakeResolver(HashMap<&'static str, Vec<IpAddr>>);

impl Resolver for FakeResolver {
    async fn resolve(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        self.0.get(host).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "nxdomain"))
    }
}

/// Sends every upstream connection to `target` and counts them.
struct FakeConnector {
    target: SocketAddr,
    calls: Arc<AtomicUsize>,
}

impl Connector for FakeConnector {
    async fn connect(&self, addr: SocketAddr) -> io::Result<TcpStream> {
        assert_eq!(addr.port(), 443);
        self.calls.fetch_add(1, Ordering::SeqCst);
        TcpStream::connect(self.target).await
    }
}

#[derive(Clone, Copy)]
enum Upstream {
    /// Echo everything back.
    Echo,
    /// Read and never answer.
    Silent,
    /// Send a byte every 100 ms forever.
    Chatty,
}

async fn upstream(kind: Upstream) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { return };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                match kind {
                    Upstream::Echo => loop {
                        match s.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => {
                                if s.write_all(&buf[..n]).await.is_err() {
                                    return;
                                }
                            }
                        }
                    },
                    Upstream::Silent => while let Ok(n) = s.read(&mut buf).await {
                        if n == 0 {
                            return;
                        }
                    },
                    Upstream::Chatty => loop {
                        if s.write_all(b".").await.is_err() {
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    },
                }
            });
        }
    });
    addr
}

struct Harness {
    addr: SocketAddr,
    upstream_calls: Arc<AtomicUsize>,
}

async fn start(limits: &str, kind: Upstream) -> Harness {
    let text = format!("hosts = [\"dcfctracker.com\", \"api.anthropic.com\", \"*.cloudflareaccess.com\"]\n{limits}");
    let cfg = Arc::new(Config::parse(text.as_bytes()).unwrap());
    let ip = |s: &str| s.parse::<IpAddr>().unwrap();
    let resolver = FakeResolver(HashMap::from([
        ("dcfctracker.com", vec![ip("1.1.1.1")]),
        ("api.anthropic.com", vec![ip("1.0.0.1"), ip("2606:4700::1111")]),
        // DNS answers that point inside: must be refused even though the names are allowlisted.
        ("your-team.cloudflareaccess.com", vec![ip("10.0.0.5")]),
        ("other-team.cloudflareaccess.com", vec![ip("1.1.1.1"), ip("169.254.169.254")]),
        ("loop-team.cloudflareaccess.com", vec![ip("::ffff:127.0.0.1")]),
    ]));
    let calls = Arc::new(AtomicUsize::new(0));
    let connector = FakeConnector { target: upstream(kind).await, calls: calls.clone() };
    let proxy = Proxy::new(cfg, resolver, connector);
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(proxy.serve(l));
    Harness { addr, upstream_calls: calls }
}

/// Sends `req` and returns the proxy's response head.
async fn send(addr: SocketAddr, req: &str) -> (TcpStream, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(req.as_bytes()).await.unwrap();
    let head = read_head(&mut s).await;
    (s, head)
}

async fn read_head(s: &mut TcpStream) -> String {
    let mut out = Vec::new();
    let mut b = [0u8; 1];
    while !out.ends_with(b"\r\n\r\n") {
        match tokio::time::timeout(Duration::from_secs(5), s.read(&mut b)).await {
            Ok(Ok(1)) => out.push(b[0]),
            _ => break,
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Waits for the proxy to close the connection; returns how long it took.
async fn closed_within(s: &mut TcpStream, max: Duration) -> Duration {
    let t = Instant::now();
    let mut buf = [0u8; 1024];
    loop {
        match tokio::time::timeout(max, s.read(&mut buf)).await {
            Ok(Ok(0)) | Ok(Err(_)) => return t.elapsed(),
            Ok(Ok(_)) => {}
            Err(_) => panic!("connection still open after {max:?}"),
        }
    }
}

fn connect_req(target: &str) -> String {
    format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n")
}

#[tokio::test]
async fn allowed_tunnel_relays_bytes() {
    let h = start("", Upstream::Echo).await;
    let (mut s, head) = send(h.addr, &connect_req("dcfctracker.com:443")).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let hello = test_client_hello(Some("dcfctracker.com"));
    s.write_all(&hello).await.unwrap();
    let mut back = vec![0u8; hello.len()];
    s.read_exact(&mut back).await.unwrap();
    assert_eq!(back, hello, "ClientHello forwarded unchanged");
    s.write_all(b"more").await.unwrap();
    let mut more = [0u8; 4];
    s.read_exact(&mut more).await.unwrap();
    assert_eq!(&more, b"more");
    assert_eq!(h.upstream_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn hello_sent_with_connect_is_accepted() {
    // A client that pipelines the ClientHello right after the CONNECT head.
    let h = start("", Upstream::Echo).await;
    let hello = test_client_hello(Some("api.anthropic.com"));
    let mut s = TcpStream::connect(h.addr).await.unwrap();
    let mut req = connect_req("api.anthropic.com:443").into_bytes();
    req.extend_from_slice(&hello);
    s.write_all(&req).await.unwrap();
    assert!(read_head(&mut s).await.starts_with("HTTP/1.1 200"));
    let mut back = vec![0u8; hello.len()];
    s.read_exact(&mut back).await.unwrap();
    assert_eq!(back, hello);
}

#[tokio::test]
async fn sni_mismatch_is_closed() {
    let h = start("", Upstream::Echo).await;
    let (mut s, head) = send(h.addr, &connect_req("dcfctracker.com:443")).await;
    assert!(head.starts_with("HTTP/1.1 200"));
    s.write_all(&test_client_hello(Some("example.com"))).await.unwrap();
    closed_within(&mut s, Duration::from_secs(2)).await;
    assert_eq!(h.upstream_calls.load(Ordering::SeqCst), 0, "never connected upstream");
}

#[tokio::test]
async fn missing_sni_or_not_tls_is_closed() {
    let h = start("", Upstream::Echo).await;
    let (mut s, _) = send(h.addr, &connect_req("dcfctracker.com:443")).await;
    s.write_all(&test_client_hello(None)).await.unwrap();
    closed_within(&mut s, Duration::from_secs(2)).await;

    // Plain HTTP inside the tunnel.
    let (mut s, _) = send(h.addr, &connect_req("dcfctracker.com:443")).await;
    s.write_all(b"GET / HTTP/1.1\r\nHost: dcfctracker.com\r\n\r\n").await.unwrap();
    closed_within(&mut s, Duration::from_secs(2)).await;
    assert_eq!(h.upstream_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn refuses_hosts_ports_methods() {
    let h = start("", Upstream::Echo).await;
    for (req, status) in [
        (connect_req("example.com:443"), "403"),
        (connect_req("api.anthropic.com.example.com:443"), "403"),
        (connect_req("dcfctracker.com:80"), "403"),
        (connect_req("dcfctracker.com:22"), "403"),
        (connect_req("1.1.1.1:443"), "403"),
        ("GET http://dcfctracker.com/ HTTP/1.1\r\nHost: dcfctracker.com\r\n\r\n".into(), "405"),
        ("POST / HTTP/1.1\r\nHost: dcfctracker.com\r\n\r\n".into(), "405"),
        ("OPTIONS * HTTP/1.1\r\n\r\n".into(), "405"),
        ("garbage\r\n\r\n".into(), "400"),
    ] {
        let (mut s, head) = send(h.addr, &req).await;
        assert!(head.starts_with(&format!("HTTP/1.1 {status} ")), "{req:?} -> {head:?}");
        closed_within(&mut s, Duration::from_secs(2)).await;
    }
    assert_eq!(h.upstream_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn refuses_private_resolution() {
    let h = start("", Upstream::Echo).await;
    for host in ["your-team.cloudflareaccess.com", "other-team.cloudflareaccess.com", "loop-team.cloudflareaccess.com"] {
        let (_, head) = send(h.addr, &connect_req(&format!("{host}:443"))).await;
        assert!(head.starts_with("HTTP/1.1 403 "), "{host} -> {head:?}");
    }
    // Allowlisted by wildcard but does not resolve.
    let (_, head) = send(h.addr, &connect_req("nx-team.cloudflareaccess.com:443")).await;
    assert!(head.starts_with("HTTP/1.1 502 "), "{head:?}");
    assert_eq!(h.upstream_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn idle_timeout_closes_tunnel() {
    let h = start("[limits]\nidle_timeout_secs = 1\n", Upstream::Silent).await;
    let (mut s, head) = send(h.addr, &connect_req("dcfctracker.com:443")).await;
    assert!(head.starts_with("HTTP/1.1 200"));
    s.write_all(&test_client_hello(Some("dcfctracker.com"))).await.unwrap();
    let took = closed_within(&mut s, Duration::from_secs(4)).await;
    assert!(took >= Duration::from_millis(800), "{took:?}");
}

#[tokio::test]
async fn total_timeout_closes_busy_tunnel() {
    // Traffic every 100 ms keeps it from idling out; the 1 s total cap still ends it.
    let h = start("[limits]\nidle_timeout_secs = 5\ntotal_timeout_secs = 1\n", Upstream::Chatty).await;
    let (mut s, _) = send(h.addr, &connect_req("dcfctracker.com:443")).await;
    s.write_all(&test_client_hello(Some("dcfctracker.com"))).await.unwrap();
    let took = closed_within(&mut s, Duration::from_secs(4)).await;
    assert!(took < Duration::from_secs(3), "{took:?}");
}

#[tokio::test]
async fn handshake_timeouts() {
    let h = start("[limits]\nhandshake_timeout_secs = 1\n", Upstream::Echo).await;
    // Never finishes the CONNECT head.
    let mut s = TcpStream::connect(h.addr).await.unwrap();
    s.write_all(b"CONNECT dcfctracker.com:443 HTTP/1.1\r\n").await.unwrap();
    assert!(read_head(&mut s).await.starts_with("HTTP/1.1 408 "));
    // Tunnel accepted but no ClientHello.
    let (mut s, head) = send(h.addr, &connect_req("dcfctracker.com:443")).await;
    assert!(head.starts_with("HTTP/1.1 200"));
    closed_within(&mut s, Duration::from_secs(4)).await;
    assert_eq!(h.upstream_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn connection_limit() {
    let h = start("[limits]\nmax_connections = 1\n", Upstream::Silent).await;
    let (mut first, head) = send(h.addr, &connect_req("dcfctracker.com:443")).await;
    assert!(head.starts_with("HTTP/1.1 200"));
    first.write_all(&test_client_hello(Some("dcfctracker.com"))).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (_, head) = send(h.addr, &connect_req("dcfctracker.com:443")).await;
    assert!(head.starts_with("HTTP/1.1 503 "), "{head:?}");
    drop(first);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (_, head) = send(h.addr, &connect_req("dcfctracker.com:443")).await;
    assert!(head.starts_with("HTTP/1.1 200"), "slot freed: {head:?}");
}

#[test]
fn check_config_fails_closed() {
    let dir = std::env::temp_dir().join(format!("aperture-egress-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bin = env!("CARGO_BIN_EXE_aperture-egress");
    let run = |name: &str, body: &str| {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        Command::new(bin).args(["--check-config", "--config"]).arg(&p).output().unwrap()
    };
    let ok = run("ok.toml", "hosts = [\"dcfctracker.com\"]\n");
    assert!(ok.status.success());
    let out = String::from_utf8_lossy(&ok.stdout);
    assert!(out.contains("event=config_ok") && out.contains("allowlist_sha256=") && out.contains("version="), "{out}");

    for (name, body) in [
        ("syntax.toml", "hosts = [\"dcfctracker.com\""),
        ("empty.toml", "hosts = []\n"),
        ("wild.toml", "hosts = [\"*.example.com\"]\n"),
        ("unknown.toml", "hosts = [\"dcfctracker.com\"]\nallow_all = true\n"),
    ] {
        let o = run(name, body);
        assert_eq!(o.status.code(), Some(2), "{name}");
        assert!(String::from_utf8_lossy(&o.stdout).contains("event=config_error"), "{name}");
    }
    // Missing file.
    let o = Command::new(bin).args(["--check-config", "--config", "/nonexistent/allowlist.toml"]).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}
