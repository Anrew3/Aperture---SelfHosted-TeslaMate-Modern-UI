//! Security headers and the CSRF guard.

use axum::{
    extract::Request,
    http::{HeaderName, HeaderValue, Method, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::error::AppError;

pub const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data: blob:; worker-src 'self' blob:; connect-src 'self'; font-src 'self'; \
frame-ancestors 'none'; base-uri 'none'";

pub const CSRF_HEADER: &str = "x-aperture";

pub fn header_layers() -> Vec<SetResponseHeaderLayer<HeaderValue>> {
    vec![
        SetResponseHeaderLayer::overriding(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP)),
        SetResponseHeaderLayer::overriding(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        SetResponseHeaderLayer::overriding(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
        SetResponseHeaderLayer::overriding(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
        SetResponseHeaderLayer::overriding(
            HeaderName::from_static("cross-origin-opener-policy"),
            HeaderValue::from_static("same-origin"),
        ),
    ]
}

pub fn is_mutating(m: &Method) -> bool {
    !matches!(*m, Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE)
}

pub fn csrf_ok(method: &Method, headers: &axum::http::HeaderMap) -> bool {
    !is_mutating(method) || headers.get(CSRF_HEADER).is_some_and(|v| v.as_bytes() == b"1")
}

/// `/mcp` authenticates with a bearer token, which a browser never attaches on
/// its own, so the CSRF header does not apply (MCP clients cannot send it).
pub fn csrf_exempt(path: &str) -> bool {
    path == "/mcp" || path.starts_with("/mcp/")
}

/// Rejects mutating requests without `X-Aperture: 1` with 403.
pub async fn csrf_guard(req: Request, next: Next) -> Response {
    if !csrf_exempt(req.uri().path()) && !csrf_ok(req.method(), req.headers()) {
        return AppError::forbidden("csrf", "missing X-Aperture: 1 header").into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderMap;

    #[test]
    fn csrf_rules() {
        let mut h = HeaderMap::new();
        assert!(csrf_ok(&Method::GET, &h));
        assert!(!csrf_ok(&Method::POST, &h));
        assert!(!csrf_ok(&Method::DELETE, &h));
        h.insert(CSRF_HEADER, HeaderValue::from_static("0"));
        assert!(!csrf_ok(&Method::PUT, &h));
        h.insert(CSRF_HEADER, HeaderValue::from_static("1"));
        assert!(csrf_ok(&Method::PATCH, &h));
        assert!(csrf_ok(&Method::POST, &h));
        assert!(csrf_exempt("/mcp"));
        assert!(!csrf_exempt("/mcpx"));
        assert!(!csrf_exempt("/api/v1/ai/chat"));
    }
}
