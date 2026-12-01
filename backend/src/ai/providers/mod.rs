//! AI providers behind one trait. Ion talks to whichever provider the user
//! selects in Settings; everything else (tools, proposals, spend cap, privacy,
//! conversation storage) is provider-agnostic.
//!
//! Conversations are stored in one canonical shape: Anthropic-style content
//! blocks (`text`, `tool_use`, `tool_result`, `thinking`, …). Anthropic gets
//! them unchanged; the other providers translate to/from their wire format
//! and keep provider-specific data (e.g. Gemini thought signatures) under an
//! `x_provider` member that is stripped for every other provider.
//!
//! Egress: Anthropic, OpenAI and Gemini have FIXED hosts (no configurable
//! base URL outside `#[cfg(test)]`). "Local" is an OpenAI-compatible server
//! that must resolve to an internal (private / loopback / link-local / CGNAT)
//! address.

pub mod anthropic;
pub mod gemini;
pub mod local;
pub mod openai;

use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::settings::Effort;
use crate::{
    egress::{self, AiProvider, EgressClient, Purpose},
    secrets_file::Secret,
};

pub const MAX_OUTPUT_TOKENS: u32 = 16_000;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = AiProviderId)]
pub enum ProviderId {
    Anthropic,
    #[serde(rename = "openai")]
    OpenAi,
    Gemini,
    Local,
}

impl ProviderId {
    pub const ALL: [ProviderId; 4] = [ProviderId::Anthropic, ProviderId::OpenAi, ProviderId::Gemini, ProviderId::Local];

    pub fn as_str(self) -> &'static str {
        match self {
            ProviderId::Anthropic => "anthropic",
            ProviderId::OpenAi => "openai",
            ProviderId::Gemini => "gemini",
            ProviderId::Local => "local",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ProviderId::Anthropic => "Anthropic",
            ProviderId::OpenAi => "OpenAI",
            ProviderId::Gemini => "Google Gemini",
            ProviderId::Local => "Local (OpenAI-compatible)",
        }
    }
    /// Env var / `secrets.age` key holding this provider's API key.
    pub fn key_var(self) -> &'static str {
        match self {
            ProviderId::Anthropic => crate::secrets_file::ANTHROPIC_API_KEY,
            ProviderId::OpenAi => crate::secrets_file::OPENAI_API_KEY,
            ProviderId::Gemini => crate::secrets_file::GEMINI_API_KEY,
            ProviderId::Local => crate::secrets_file::LOCAL_AI_API_KEY,
        }
    }
    pub fn key_required(self) -> bool {
        self != ProviderId::Local
    }
    /// The egress guard's provider (fixed hosts live in `egress.rs`).
    pub fn egress(self) -> AiProvider {
        match self {
            ProviderId::Anthropic => AiProvider::Anthropic,
            ProviderId::OpenAi => AiProvider::OpenAi,
            ProviderId::Gemini => AiProvider::Gemini,
            ProviderId::Local => AiProvider::Local,
        }
    }
}

/// A curated model with its price (USD per million tokens).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, utoipa::ToSchema)]
#[schema(as = AiModelInfo)]
pub struct ModelInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub input_usd_per_mtok: f64,
    pub output_usd_per_mtok: f64,
    /// Cached-input price; `None` = same as input.
    pub cache_read_usd_per_mtok: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    /// Anthropic 5-minute cache writes: 1.25 × input; others bill cache writes as input.
    pub cache_write: f64,
}

pub fn curated(p: ProviderId) -> &'static [ModelInfo] {
    match p {
        ProviderId::Anthropic => anthropic::MODELS,
        ProviderId::OpenAi => openai::MODELS,
        ProviderId::Gemini => gemini::MODELS,
        ProviderId::Local => &[],
    }
}

pub fn default_model(p: ProviderId) -> &'static str {
    match p {
        ProviderId::Local => "llama3.1",
        _ => curated(p)[0].id,
    }
}

/// The price of a model, or `None` when unknown (local and custom models):
/// then usage is recorded but the spend cap cannot count it.
pub fn price_of(p: ProviderId, model: &str) -> Option<Price> {
    if p == ProviderId::Anthropic
        && let Some(x) = anthropic::fallback_price(model)
    {
        return Some(x);
    }
    curated(p).iter().find(|m| m.id == model).map(|m| Price {
        input: m.input_usd_per_mtok,
        output: m.output_usd_per_mtok,
        cache_read: m.cache_read_usd_per_mtok.unwrap_or(m.input_usd_per_mtok),
        cache_write: if p == ProviderId::Anthropic { m.input_usd_per_mtok * 1.25 } else { m.input_usd_per_mtok },
    })
}

/// Model ids are free text (custom models allowed) but must look like ids.
pub fn valid_model_id(m: &str) -> bool {
    (1..=100).contains(&m.len()) && m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '/'))
}

// ------------------------------------------------------------ usage / results

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// Uncached input tokens.
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
}

impl Usage {
    pub fn add(&mut self, o: &Usage) {
        self.input_tokens += o.input_tokens;
        self.output_tokens += o.output_tokens;
        self.cache_read_input_tokens += o.cache_read_input_tokens;
        self.cache_creation_input_tokens += o.cache_creation_input_tokens;
    }
    pub fn cost_with(&self, p: &Price) -> f64 {
        (self.input_tokens as f64 * p.input
            + self.output_tokens as f64 * p.output
            + self.cache_read_input_tokens as f64 * p.cache_read
            + self.cache_creation_input_tokens as f64 * p.cache_write)
            / 1_000_000.0
    }
}

/// What the agent forwards to the UI while a response streams.
#[derive(Debug, Clone, PartialEq)]
pub enum Delta {
    Text(String),
    ToolStart { id: String, name: String },
    /// A server-side fallback took over (Anthropic `fallback` block).
    Fallback,
}

/// Upper bound on content-block / output-item indices accepted from a provider stream,
/// so a hostile or broken upstream cannot make us allocate by index.
pub const MAX_STREAM_BLOCKS: usize = 256;

/// A finished assistant message in canonical form.
#[derive(Debug, Clone, Default)]
pub struct Final {
    /// Canonical content blocks (provider extras under `x_provider`).
    pub content: Vec<Value>,
    /// Canonical: `tool_use` | `end_turn` | `max_tokens` | `refusal` (others pass through).
    pub stop_reason: Option<String>,
    pub stop_details: Option<Value>,
    /// The model that answered (may differ after a fallback).
    pub model: String,
    pub usage: Usage,
    /// Per-attempt `(model, usage)` when an Anthropic server-side fallback ran.
    pub iterations: Vec<(String, Usage)>,
    /// `tool_use` ids whose input JSON could not be parsed.
    pub bad_tool_inputs: Vec<String>,
}

impl Final {
    /// Cost in USD, or `None` when the model's price is unknown.
    pub fn cost_usd(&self, provider: ProviderId) -> Option<f64> {
        if self.iterations.is_empty() {
            price_of(provider, &self.model).map(|p| self.usage.cost_with(&p))
        } else {
            self.iterations.iter().map(|(m, u)| price_of(provider, m).map(|p| u.cost_with(&p))).sum()
        }
    }
    pub fn total_usage(&self) -> Usage {
        if self.iterations.is_empty() {
            return self.usage;
        }
        let mut u = Usage::default();
        for (_, it) in &self.iterations {
            u.add(it);
        }
        u
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// 401/403: the key is wrong or revoked.
    Unauthorized,
    RateLimited,
    /// 5xx / overloaded.
    Unavailable(String),
    /// 400-class: the request was rejected (provider message).
    BadRequest(String),
    Network(String),
    /// Local provider URL missing or not on the internal network.
    NotAllowed(String),
}

impl ApiError {
    pub fn code(&self) -> &'static str {
        match self {
            ApiError::Unauthorized => "ai_invalid_key",
            ApiError::RateLimited => "ai_rate_limited",
            ApiError::Unavailable(_) | ApiError::Network(_) => "ai_unavailable",
            ApiError::BadRequest(_) => "ai_bad_request",
            ApiError::NotAllowed(_) => "ai_egress_blocked",
        }
    }
    pub fn message(&self, provider: ProviderId) -> String {
        let name = provider.label();
        match self {
            ApiError::Unauthorized => format!("The {name} API key was rejected. Check it in Settings → Ion."),
            ApiError::RateLimited => format!("{name} rate limit reached. Try again in a minute."),
            ApiError::Unavailable(m) => format!("{name} is temporarily unavailable ({m})."),
            ApiError::BadRequest(m) => format!("The request was rejected: {m}"),
            ApiError::Network(m) => format!("Could not reach {name} ({m})."),
            ApiError::NotAllowed(m) => m.clone(),
        }
    }
}

/// Maps an HTTP error status to an [`ApiError`] (message from the body).
pub fn status_error(status: u16, body: &str) -> ApiError {
    match status {
        401 | 403 => ApiError::Unauthorized,
        429 => ApiError::RateLimited,
        s if s >= 500 => ApiError::Unavailable(format!("HTTP {s}")),
        _ => ApiError::BadRequest(error_message(body)),
    }
}

/// `error.message` from a JSON error body (Anthropic, OpenAI and Gemini all use it).
pub fn error_message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(|s| s.chars().take(300).collect()))
        .unwrap_or_else(|| "no details".into())
}

/// A tool as providers see it.
#[derive(Clone, Debug)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

/// One model call.
pub struct ChatRequest<'a> {
    pub model: &'a str,
    pub effort: Effort,
    /// Static system prompt (cached prefix where the provider supports it).
    pub system: &'a str,
    /// Sorted, deterministic.
    pub tools: &'a [ToolSpec],
    /// Canonical conversation so far.
    pub messages: &'a [Value],
}

pub type DeltaFn<'a> = &'a (dyn Fn(Delta) + Send + Sync);

pub trait Provider: Send + Sync {
    fn id(&self) -> ProviderId;
    /// Sends one streaming request and folds it into a canonical [`Final`].
    fn send<'a>(&'a self, key: Option<&'a Secret>, req: &'a ChatRequest<'a>, on_delta: DeltaFn<'a>) -> BoxFuture<'a, Result<Final, ApiError>>;
}

// ------------------------------------------------------------ helpers

/// Removes provider extras (`x_provider`) from canonical blocks for another provider.
pub fn strip_extras(v: &Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(o.iter().filter(|(k, _)| *k != "x_provider").map(|(k, x)| (k.clone(), strip_extras(x))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(strip_extras).collect()),
        x => x.clone(),
    }
}

/// Plain text of a canonical `tool_result` content (string or text blocks).
pub fn tool_result_text(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// Incremental `text/event-stream` parser: feed text, get `(event, data)` frames.
#[derive(Default)]
pub struct SseParser {
    buf: String,
}

impl SseParser {
    pub fn push(&mut self, chunk: &str) -> Vec<(String, String)> {
        self.buf.push_str(&chunk.replace("\r\n", "\n"));
        let mut out = Vec::new();
        while let Some(i) = self.buf.find("\n\n") {
            let frame: String = self.buf.drain(..i + 2).collect();
            let mut event = String::from("message");
            let mut data = Vec::new();
            for line in frame.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    event = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("data:") {
                    data.push(v.strip_prefix(' ').unwrap_or(v).to_string());
                }
            }
            if !data.is_empty() {
                out.push((event, data.join("\n")));
            }
        }
        out
    }
}

/// Streams an HTTP response body as SSE frames into `f`; stops early when `f` returns `Err`.
pub async fn for_each_sse<E>(
    resp: reqwest::Response,
    mut f: impl FnMut(&str, &str) -> Result<(), E>,
    net_err: impl Fn() -> E,
) -> Result<(), E> {
    use futures_util::StreamExt;
    let mut parser = SseParser::default();
    let mut stream = resp.bytes_stream();
    let mut pending = Vec::<u8>::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| net_err())?;
        pending.extend_from_slice(&chunk);
        let valid = match std::str::from_utf8(&pending) {
            Ok(_) => pending.len(),
            Err(e) => e.valid_up_to(),
        };
        let text = String::from_utf8_lossy(&pending[..valid]).into_owned();
        pending.drain(..valid);
        for (event, data) in parser.push(&text) {
            f(&event, &data)?;
        }
    }
    for (event, data) in parser.push("\n\n") {
        f(&event, &data)?;
    }
    Ok(())
}

/// The egress-guarded client for a provider: `egress::external` with the provider's
/// fixed host for the cloud providers, `egress::internal` for Local. Fails unless the
/// provider is the one selected in Settings.
pub fn client_for(p: ProviderId) -> Result<EgressClient, ApiError> {
    let purpose = Purpose::AiProvider(p.egress());
    let c = if p == ProviderId::Local { egress::internal(purpose) } else { egress::external(purpose) };
    c.map_err(|e| ApiError::NotAllowed(format!("Blocked by the egress policy: {e}")))
}

/// POSTs `body` with `headers`, retrying once on 429/5xx (before any byte is read).
pub async fn post_with_retry(
    http: &EgressClient,
    url: &str,
    headers: &[(&str, reqwest::header::HeaderValue)],
    body: &Value,
    provider: ProviderId,
) -> Result<reqwest::Response, ApiError> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let mut req = http
            .post(url)
            .map_err(|e| ApiError::NotAllowed(format!("Blocked by the egress policy: {e}")))?
            .header("content-type", "application/json")
            .header("accept", "text/event-stream");
        for (k, v) in headers {
            req = req.header(*k, v.clone());
        }
        let resp = match req.body(body.to_string()).send().await {
            Ok(r) => r,
            Err(e) if egress::is_blocked(&e) => return Err(ApiError::NotAllowed("Blocked by the egress policy".into())),
            Err(e) => return Err(ApiError::Network(if e.is_timeout() { "timeout".into() } else { "connection failed".into() })),
        };
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(resp);
        }
        let retry_after = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        let text = egress::read_limited(resp, 64 * 1024).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        if (status == 429 || status >= 500) && attempt < 2 {
            let wait = retry_after.unwrap_or(1).min(5);
            tracing::info!(provider = provider.as_str(), status, wait_s = wait, "AI provider busy; retrying once");
            tokio::time::sleep(Duration::from_secs(wait)).await;
            continue;
        }
        tracing::warn!(provider = provider.as_str(), status, "AI provider request failed");
        return Err(status_error(status, &text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sse_parser_handles_split_frames() {
        let mut p = SseParser::default();
        assert!(p.push("event: ping\ndata: {\"type\"").is_empty());
        let f = p.push(":\"ping\"}\n\nevent: message_stop\r\ndata: {}\r\n\r\n");
        assert_eq!(f, vec![("ping".into(), "{\"type\":\"ping\"}".into()), ("message_stop".into(), "{}".into())]);
    }

    #[test]
    fn extras_are_stripped() {
        let v = json!([{"type": "tool_use", "id": "a", "x_provider": {"gemini": {"thoughtSignature": "s"}}, "input": {"x_provider": 1}}]);
        assert_eq!(strip_extras(&v), json!([{"type": "tool_use", "id": "a", "input": {}}]));
    }

    #[test]
    fn prices_and_ids() {
        assert!(price_of(ProviderId::Anthropic, "claude-opus-5-5").is_some());
        assert!(price_of(ProviderId::Local, "llama3.1").is_none());
        assert!(price_of(ProviderId::OpenAi, "my-custom-finetune").is_none());
        assert!(valid_model_id("models/gemini-x:latest"));
        assert!(!valid_model_id("bad id"));
        assert!(!valid_model_id(""));
        for p in ProviderId::ALL {
            assert!(valid_model_id(default_model(p)));
        }
    }
}
