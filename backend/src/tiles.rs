//! Serves `.pmtiles` basemaps from `APERTURE_TILES_DIR` with HTTP Range support.

use std::path::{Path, PathBuf};

use axum::{
    body::Body,
    extract::{Path as UrlPath, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::{error::AppError, state::AppState};

pub const TILES_CACHE_CONTROL: &str = "private, max-age=3600, no-transform";

/// Accepts `name.pmtiles` where name matches `[a-z0-9_-]+` (max 64 chars).
/// Returns the bare name.
pub fn validate_file_name(file: &str) -> Option<&str> {
    let name = file.strip_suffix(".pmtiles")?;
    (!name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'))
    .then_some(name)
}

#[derive(Debug, PartialEq, Eq)]
pub enum RangeSpec {
    Full,
    /// Inclusive byte range.
    Partial(u64, u64),
    Unsatisfiable,
}

/// Parses a single `Range: bytes=...` header against a file length.
/// Multiple ranges are not supported and are answered with the full body.
pub fn parse_range(value: Option<&str>, len: u64) -> RangeSpec {
    let Some(v) = value else { return RangeSpec::Full };
    let Some(spec) = v.trim().strip_prefix("bytes=") else { return RangeSpec::Full };
    if spec.contains(',') {
        return RangeSpec::Full;
    }
    let Some((a, b)) = spec.trim().split_once('-') else { return RangeSpec::Unsatisfiable };
    let (a, b) = (a.trim(), b.trim());
    if len == 0 {
        return RangeSpec::Unsatisfiable;
    }
    match (a.is_empty(), b.is_empty()) {
        (true, false) => match b.parse::<u64>() {
            Ok(0) | Err(_) => RangeSpec::Unsatisfiable,
            Ok(n) => RangeSpec::Partial(len.saturating_sub(n), len - 1),
        },
        (false, _) => {
            let Ok(start) = a.parse::<u64>() else { return RangeSpec::Unsatisfiable };
            if start >= len {
                return RangeSpec::Unsatisfiable;
            }
            let end = if b.is_empty() {
                len - 1
            } else {
                match b.parse::<u64>() {
                    Ok(e) if e >= start => e.min(len - 1),
                    _ => return RangeSpec::Unsatisfiable,
                }
            };
            RangeSpec::Partial(start, end)
        }
        (true, true) => RangeSpec::Unsatisfiable,
    }
}

/// Picks the basemap to advertise: `basemap.pmtiles` if present, otherwise
/// the first valid `.pmtiles` file in alphabetical order.
pub fn find_basemap(dir: &Path) -> Option<String> {
    if dir.join("basemap.pmtiles").is_file() {
        return Some("basemap.pmtiles".into());
    }
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| validate_file_name(n).is_some())
        .collect();
    names.sort();
    names.into_iter().next()
}

pub async fn serve(State(st): State<AppState>, UrlPath(file): UrlPath<String>, headers: HeaderMap) -> Response {
    if validate_file_name(&file).is_none() {
        return AppError::not_found("no such tiles file").into_response();
    }
    let path: PathBuf = st.cfg.tiles_dir.join(&file);
    match serve_file(&path, &headers).await {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => AppError::not_found("no such tiles file").into_response(),
        Err(e) => {
            tracing::warn!(error = %e, "tiles read failed");
            AppError::internal("could not read tiles file").into_response()
        }
    }
}

async fn serve_file(path: &Path, headers: &HeaderMap) -> std::io::Result<Response> {
    let mut f = tokio::fs::File::open(path).await?;
    let meta = f.metadata().await?;
    if !meta.is_file() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let len = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let etag = format!("\"{len:x}-{mtime:x}\"");

    let range_hdr = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    // If-Range with a stale validator → send the whole file.
    let honor_range = headers
        .get(header::IF_RANGE)
        .and_then(|v| v.to_str().ok())
        .is_none_or(|v| v == etag);
    let spec = if honor_range { parse_range(range_hdr, len) } else { RangeSpec::Full };

    let mut builder = Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, HeaderValue::from_str(&etag).unwrap())
        // `private`: tiles sit behind auth, so shared caches (Cloudflare) must not
        // store them. `no-transform`: proxies must not re-encode, or Range breaks.
        .header(header::CACHE_CONTROL, TILES_CACHE_CONTROL);

    let resp = match spec {
        RangeSpec::Full => builder
            .status(StatusCode::OK)
            .header(header::CONTENT_LENGTH, len)
            .body(Body::from_stream(ReaderStream::new(f))),
        RangeSpec::Partial(start, end) => {
            f.seek(std::io::SeekFrom::Start(start)).await?;
            let n = end - start + 1;
            builder = builder
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_LENGTH, n)
                .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
            builder.body(Body::from_stream(ReaderStream::new(f.take(n))))
        }
        RangeSpec::Unsatisfiable => builder
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{len}"))
            .body(Body::empty()),
    };
    Ok(resp.expect("valid response"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        assert_eq!(validate_file_name("basemap.pmtiles"), Some("basemap"));
        assert_eq!(validate_file_name("sf-bay_area2.pmtiles"), Some("sf-bay_area2"));
        for bad in [
            "../etc/passwd",
            "..%2Fsecret.pmtiles",
            "../basemap.pmtiles",
            "a/b.pmtiles",
            "Basemap.pmtiles",
            ".pmtiles",
            "basemap.pmtiles.bak",
            "basemap",
            "base map.pmtiles",
            "base\\map.pmtiles",
            "..pmtiles",
            "a.b.pmtiles",
        ] {
            assert_eq!(validate_file_name(bad), None, "{bad}");
        }
        assert_eq!(validate_file_name(&format!("{}.pmtiles", "a".repeat(65))), None);
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range(None, 100), RangeSpec::Full);
        assert_eq!(parse_range(Some("bytes=0-15"), 100), RangeSpec::Partial(0, 15));
        assert_eq!(parse_range(Some("bytes=90-"), 100), RangeSpec::Partial(90, 99));
        assert_eq!(parse_range(Some("bytes=90-500"), 100), RangeSpec::Partial(90, 99));
        assert_eq!(parse_range(Some("bytes=-10"), 100), RangeSpec::Partial(90, 99));
        assert_eq!(parse_range(Some("bytes=-500"), 100), RangeSpec::Partial(0, 99));
        assert_eq!(parse_range(Some("bytes=100-"), 100), RangeSpec::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=20-10"), 100), RangeSpec::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=-0"), 100), RangeSpec::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=x-y"), 100), RangeSpec::Unsatisfiable);
        assert_eq!(parse_range(Some("bytes=0-1,5-6"), 100), RangeSpec::Full);
        assert_eq!(parse_range(Some("items=0-1"), 100), RangeSpec::Full);
    }

    #[tokio::test]
    async fn serves_partial_content() {
        let dir = std::env::temp_dir().join(format!("aperture-tiles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("basemap.pmtiles");
        std::fs::write(&p, (0u8..=255).collect::<Vec<_>>()).unwrap();
        let mut h = HeaderMap::new();
        h.insert(header::RANGE, HeaderValue::from_static("bytes=16-31"));
        let r = serve_file(&p, &h).await.unwrap();
        assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(r.headers()[header::CONTENT_RANGE], "bytes 16-31/256");
        assert_eq!(r.headers()[header::CONTENT_LENGTH], "16");
        let body = axum::body::to_bytes(r.into_body(), 1024).await.unwrap();
        assert_eq!(body.as_ref(), (16u8..32).collect::<Vec<_>>().as_slice());
        assert_eq!(find_basemap(&dir).as_deref(), Some("basemap.pmtiles"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
