//! `/healthz` on a separate, internal-only port (default `127.0.0.1:9091`).

use std::{net::SocketAddr, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 3\r\nConnection: close\r\n\r\nok\n";
const NOT_FOUND: &[u8] = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

pub async fn serve(listener: TcpListener) {
    loop {
        let Ok((mut sock, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        tokio::spawn(async move {
            let mut buf = [0u8; 512];
            let Ok(Ok(n)) = timeout(Duration::from_secs(2), sock.read(&mut buf)).await else { return };
            let reply = if buf[..n].starts_with(b"GET /healthz ") { OK } else { NOT_FOUND };
            let _ = timeout(Duration::from_secs(2), sock.write_all(reply)).await;
            let _ = sock.shutdown().await;
        });
    }
}

/// Client side of the container healthcheck (`aperture-egress --healthcheck`):
/// the image has no shell or curl.
pub async fn probe(addr: SocketAddr) -> bool {
    let attempt = async {
        let mut s = TcpStream::connect(addr).await.ok()?;
        s.write_all(b"GET /healthz HTTP/1.0\r\n\r\n").await.ok()?;
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.ok()?;
        Some(buf.starts_with(b"HTTP/1.1 200"))
    };
    matches!(timeout(Duration::from_secs(3), attempt).await, Ok(Some(true)))
}
