//! The embedded single-page app (`web/dist`, or a placeholder when absent).

use axum::{
    body::Body,
    http::{HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;

use crate::error::AppError;

#[derive(RustEmbed)]
#[folder = "$APERTURE_EMBED_DIR"]
struct Assets;

fn asset_response(path: &str) -> Option<Response> {
    let file = Assets::get(path)?;
    let mime = file.metadata.mimetype();
    // index.html is never stored by the browser or a proxy cache (Cloudflare),
    // so a new deploy and an expired SSO session are both picked up on reload.
    let cache = if path == "index.html" {
        "no-store"
    } else if path == "sw.js" || path.ends_with(".webmanifest") {
        "no-cache"
    } else if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=3600"
    };
    let mut resp = Response::new(Body::from(file.data.into_owned()));
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    Some(resp)
}

/// Serves an embedded file, or `index.html` for client-side routes.
pub async fn spa(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") || path == "api" {
        return AppError::not_found("no such endpoint").into_response();
    }
    if !path.is_empty() && !path.contains("..")
        && let Some(r) = asset_response(path)
    {
        return r;
    }
    // Missing files with an extension (e.g. a stale hashed asset) are real 404s.
    let last = path.rsplit('/').next().unwrap_or("");
    if last.contains('.') && !last.ends_with(".html") {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    asset_response("index.html").unwrap_or_else(|| (StatusCode::NOT_FOUND, "not found").into_response())
}
