//! Minimal TeslaMateApi client: one POST per command, bearer token, hard
//! timeout. The token never appears in a URL, error or log.
//!
//! The HTTP client is an [`egress::internal`] client for
//! [`Purpose::TeslaMateApi`]: private Docker-network addresses only (enforced
//! in its DNS resolver at connect time), no redirects, no proxies.

use reqwest::StatusCode;
use serde_json::Value;

use super::command::{CarCommand, TeslaMateApiConfig};
use crate::{
    egress::{self, EgressClient, EgressError, Purpose},
    secrets_file::Secret,
};

/// Largest TeslaMateApi response we read (Tesla replies are tiny; wake_up returns the vehicle object).
const MAX_BODY: usize = 256 * 1024;

pub struct TeslaMateApi {
    http: EgressClient,
    timeout: std::time::Duration,
    base: String,
    token: Secret,
}

impl std::fmt::Debug for TeslaMateApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TeslaMateApi").finish_non_exhaustive()
    }
}

/// The car's answer, relayed by TeslaMateApi from Tesla.
#[derive(Debug, Clone, PartialEq)]
pub struct UpstreamReply {
    pub ok: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UpstreamError {
    /// TeslaMateApi 401: wrong token, or the command is not in its `COMMANDS_*` allowlist.
    Unauthorized,
    /// TeslaMateApi 403: `ENABLE_COMMANDS` is not true.
    CommandsDisabled,
    Timeout,
    /// The egress policy refused the address (not a private Docker-network service).
    Blocked,
    /// Connection failure, 5xx without a Tesla answer, unparsable body.
    Other(String),
}

impl std::fmt::Display for UpstreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UpstreamError::Unauthorized => f.write_str(
                "TeslaMateApi rejected the request: check TESLAMATEAPI_TOKEN and that the command is allowed by its COMMANDS_* settings",
            ),
            UpstreamError::CommandsDisabled => f.write_str("TeslaMateApi has commands disabled (set ENABLE_COMMANDS=true there)"),
            UpstreamError::Timeout => f.write_str("TeslaMateApi did not answer in time"),
            UpstreamError::Blocked => f.write_str(Purpose::TeslaMateApi.blocked_message()),
            UpstreamError::Other(m) => write!(f, "TeslaMateApi error: {m}"),
        }
    }
}

impl UpstreamError {
    pub fn code(&self) -> &'static str {
        match self {
            UpstreamError::Unauthorized => "teslamateapi_unauthorized",
            UpstreamError::CommandsDisabled => "teslamateapi_commands_disabled",
            UpstreamError::Timeout => "teslamateapi_timeout",
            UpstreamError::Blocked => "egress_blocked",
            UpstreamError::Other(_) => "teslamateapi_error",
        }
    }
}

/// Tesla's `{"response": {"result": bool, "reason": str}}` (or `{"response": {...vehicle}}` for
/// wake_up), or `{"error": "..."}` relayed with Tesla's status code.
fn interpret(status: StatusCode, body: &Value) -> Result<UpstreamReply, UpstreamError> {
    match status {
        StatusCode::UNAUTHORIZED => return Err(UpstreamError::Unauthorized),
        StatusCode::FORBIDDEN => return Err(UpstreamError::CommandsDisabled),
        _ => {}
    }
    let err_text = body.get("error").and_then(|e| e.as_str().map(str::to_string).or_else(|| Some(e.to_string())));
    if let Some(resp) = body.get("response").filter(|r| !r.is_null()) {
        if let Some(result) = resp.get("result").and_then(Value::as_bool) {
            let reason = resp.get("reason").and_then(Value::as_str).filter(|r| !r.is_empty()).map(str::to_string);
            return Ok(UpstreamReply { ok: result && status.is_success(), reason });
        }
        if status.is_success() {
            // wake_up answers with the vehicle object.
            return Ok(UpstreamReply { ok: true, reason: None });
        }
    }
    if status.is_success() {
        return Ok(UpstreamReply { ok: true, reason: None });
    }
    match err_text {
        // Tesla answered (e.g. 408 vehicle unavailable): the car refused, not a transport failure.
        Some(e) if status.is_client_error() => Ok(UpstreamReply { ok: false, reason: Some(truncate(&e)) }),
        Some(e) => Err(UpstreamError::Other(format!("HTTP {}: {}", status.as_u16(), truncate(&e)))),
        None => Err(UpstreamError::Other(format!("HTTP {}", status.as_u16()))),
    }
}

fn truncate(s: &str) -> String {
    s.chars().take(200).collect()
}

impl TeslaMateApi {
    pub fn new(cfg: &TeslaMateApiConfig) -> Result<Self, EgressError> {
        Ok(Self { http: egress::internal(Purpose::TeslaMateApi)?, timeout: cfg.timeout, base: cfg.url.clone(), token: cfg.token.clone() })
    }

    /// The only function that talks to TeslaMateApi.
    pub async fn send(&self, car_id: i64, cmd: &CarCommand) -> Result<UpstreamReply, UpstreamError> {
        let (path, body) = cmd.upstream(car_id);
        let resp = self
            .http
            .post(&format!("{}{path}", self.base))
            .map_err(|e| egress_error(&e))?
            .timeout(self.timeout)
            .header(reqwest::header::AUTHORIZATION, crate::secrets_file::auth_header(&self.token))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| net_error(&e))?;
        let status = resp.status();
        let bytes = egress::read_limited(resp, MAX_BODY).await.map_err(|e| egress_error(&e))?;
        let json: Value = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
        interpret(status, &json)
    }
}

fn egress_error(e: &EgressError) -> UpstreamError {
    match e {
        EgressError::Blocked { .. } => UpstreamError::Blocked,
        EgressError::Http(h) => net_error(h),
        EgressError::TooLarge(_) => UpstreamError::Other("response too large".into()),
        _ => UpstreamError::Other("request failed".into()),
    }
}

fn net_error(e: &reqwest::Error) -> UpstreamError {
    if egress::is_blocked(e) {
        UpstreamError::Blocked
    } else if e.is_timeout() {
        UpstreamError::Timeout
    } else if e.is_connect() {
        UpstreamError::Other("connection failed".into())
    } else if e.is_decode() || e.is_body() {
        UpstreamError::Other("bad response body".into())
    } else {
        UpstreamError::Other("request failed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn interprets_tesla_replies() {
        let ok = interpret(StatusCode::OK, &json!({"response": {"result": true, "reason": ""}})).unwrap();
        assert_eq!(ok, UpstreamReply { ok: true, reason: None });
        let no = interpret(StatusCode::OK, &json!({"response": {"result": false, "reason": "already_set"}})).unwrap();
        assert_eq!(no, UpstreamReply { ok: false, reason: Some("already_set".into()) });
        let wake = interpret(StatusCode::OK, &json!({"response": {"id": 1, "state": "online"}})).unwrap();
        assert!(wake.ok);
        let asleep = interpret(StatusCode::REQUEST_TIMEOUT, &json!({"response": null, "error": "vehicle unavailable"})).unwrap();
        assert_eq!(asleep, UpstreamReply { ok: false, reason: Some("vehicle unavailable".into()) });
        assert_eq!(interpret(StatusCode::UNAUTHORIZED, &json!({"error": "unauthorized"})), Err(UpstreamError::Unauthorized));
        assert_eq!(interpret(StatusCode::FORBIDDEN, &json!({})), Err(UpstreamError::CommandsDisabled));
        assert!(matches!(interpret(StatusCode::INTERNAL_SERVER_ERROR, &Value::Null), Err(UpstreamError::Other(_))));
        assert!(matches!(interpret(StatusCode::BAD_GATEWAY, &json!({"error": "x"})), Err(UpstreamError::Other(_))));
    }
}
