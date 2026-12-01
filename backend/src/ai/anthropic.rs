//! Minimal Claude Messages API client (`POST /v1/messages`, streaming).
//!
//! There is no official Anthropic Rust SDK, so this speaks raw HTTP with
//! reqwest + rustls. Only `https://api.anthropic.com` is ever contacted (tests
//! point the base URL at a local mock). The API key is sent in `x-api-key`
//! and never logged: errors carry the status and Anthropic's error message only.

use std::time::Duration;

use futures_util::StreamExt;
use serde::Serialize;
use serde_json::{Value, json};

use super::settings::{Effort, Model, price_of};
use crate::secrets_file::Secret;

pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
pub const API_VERSION: &str = "2026-10-21";
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
pub const MAX_TOKENS: u32 = 16_000;

// ------------------------------------------------------------------ request

/// Everything that shapes one Messages request.
pub struct MessagesRequest<'a> {
    pub model: Model,
    pub effort: Effort,
    pub system: &'a str,
    /// Tool definitions, already sorted (deterministic for prompt caching).
    pub tools: &'a [Value],
    /// Conversation so far, exactly as stored (assistant turns unchanged).
    pub messages: &'a [Value],
}

/// Builds the JSON body. Deliberately never sets `temperature`, `top_p`,
/// `top_k`, `budget_tokens` or a disabled thinking mode, and never forces a tool.
pub fn build_body(r: &MessagesRequest<'_>) -> Value {
    let mut messages: Vec<Value> = r.messages.to_vec();
    // Second cache breakpoint: the end of the conversation so far, so each
    // agent-loop iteration re-reads the previous prefix from the cache.
    if let Some(last) = messages.last_mut()
        && let Some(blocks) = last.get_mut("content").and_then(Value::as_array_mut)
        && let Some(b) = blocks.last_mut()
        && let Some(o) = b.as_object_mut()
    {
        o.insert("cache_control".into(), json!({"type": "ephemeral"}));
    }
    let mut body = json!({
        "model": r.model.id(),
        "max_tokens": MAX_TOKENS,
        "stream": true,
        // First breakpoint: tools render before system, so this caches both.
        "system": [{"type": "text", "text": r.system, "cache_control": {"type": "ephemeral"}}],
        "tools": r.tools,
        "tool_choice": {"type": "auto"},
        "thinking": {"type": "adaptive"},
        "output_config": {"effort": r.effort.as_str()},
        "messages": messages,
    });
    if r.model.supports_fallback() {
        body["fallbacks"] = json!("default");
    }
    body
}

// ------------------------------------------------------------------ usage

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
}

impl Usage {
    fn merge_from(&mut self, v: &Value) {
        let g = |k: &str| v.get(k).and_then(Value::as_u64);
        if let Some(x) = g("input_tokens") {
            self.input_tokens = x;
        }
        if let Some(x) = g("output_tokens") {
            self.output_tokens = x;
        }
        if let Some(x) = g("cache_read_input_tokens") {
            self.cache_read_input_tokens = x;
        }
        if let Some(x) = g("cache_creation_input_tokens") {
            self.cache_creation_input_tokens = x;
        }
    }
    pub fn add(&mut self, o: &Usage) {
        self.input_tokens += o.input_tokens;
        self.output_tokens += o.output_tokens;
        self.cache_read_input_tokens += o.cache_read_input_tokens;
        self.cache_creation_input_tokens += o.cache_creation_input_tokens;
    }
    /// USD for these tokens at `model`'s prices.
    pub fn cost_usd(&self, model: &str) -> f64 {
        let p = price_of(model);
        (self.input_tokens as f64 * p.input
            + self.output_tokens as f64 * p.output
            + self.cache_read_input_tokens as f64 * p.cache_read
            + self.cache_creation_input_tokens as f64 * p.cache_write())
            / 1_000_000.0
    }
}

// ------------------------------------------------------------------ SSE

/// Incremental `text/event-stream` parser: feed bytes, get `(event, data)` frames.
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

/// What the agent forwards to the UI while a response streams.
#[derive(Debug, Clone, PartialEq)]
pub enum Delta {
    Text(String),
    ToolStart { id: String, name: String },
    /// A server-side fallback took over (a `fallback` content block).
    Fallback,
}

/// The finished assistant message.
#[derive(Debug, Clone, Default)]
pub struct Final {
    /// Content blocks exactly as the API produced them (thinking, signatures,
    /// fallback blocks included), with tool inputs parsed into objects.
    pub content: Vec<Value>,
    pub stop_reason: Option<String>,
    pub stop_details: Option<Value>,
    pub model: String,
    pub usage: Usage,
    /// Per-attempt usage when a server-side fallback ran (`usage.iterations`).
    pub iterations: Vec<(String, Usage)>,
    /// Indexes of `tool_use` blocks whose input JSON could not be parsed.
    pub bad_tool_inputs: Vec<String>,
}

impl Final {
    /// Cost of this response: summed over fallback iterations when present.
    pub fn cost_usd(&self) -> f64 {
        if self.iterations.is_empty() {
            self.usage.cost_usd(&self.model)
        } else {
            self.iterations.iter().map(|(m, u)| u.cost_usd(m)).sum()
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

/// Folds streamed events into a [`Final`].
#[derive(Default)]
pub struct Accumulator {
    blocks: Vec<Option<Value>>,
    partial_json: Vec<String>,
    fin: Final,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamError {
    /// `event: error` inside the stream (e.g. `overloaded_error`).
    Api { kind: String, message: String },
    Malformed(String),
}

impl Accumulator {
    pub fn new(requested_model: &str) -> Self {
        Self { fin: Final { model: requested_model.to_string(), ..Default::default() }, ..Default::default() }
    }

    /// Applies one SSE frame. Returns a delta worth forwarding, if any.
    pub fn apply(&mut self, event: &str, data: &str) -> Result<Option<Delta>, StreamError> {
        if event == "ping" {
            return Ok(None);
        }
        let v: Value = serde_json::from_str(data).map_err(|_| StreamError::Malformed(format!("bad JSON in {event} event")))?;
        let ty = v.get("type").and_then(Value::as_str).unwrap_or(event);
        match ty {
            "message_start" => {
                if let Some(m) = v["message"]["model"].as_str() {
                    self.fin.model = m.to_string();
                }
                self.fin.usage.merge_from(&v["message"]["usage"]);
            }
            "content_block_start" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                let mut block = v["content_block"].clone();
                let mut delta = None;
                match block["type"].as_str() {
                    Some("tool_use") => {
                        block["input"] = json!({});
                        delta = Some(Delta::ToolStart {
                            id: block["id"].as_str().unwrap_or_default().to_string(),
                            name: block["name"].as_str().unwrap_or_default().to_string(),
                        });
                    }
                    Some("fallback") => delta = Some(Delta::Fallback),
                    _ => {}
                }
                if self.blocks.len() <= i {
                    self.blocks.resize(i + 1, None);
                    self.partial_json.resize(i + 1, String::new());
                }
                self.blocks[i] = Some(block);
                return Ok(delta);
            }
            "content_block_delta" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                let Some(Some(block)) = self.blocks.get_mut(i) else {
                    return Err(StreamError::Malformed("delta for an unknown block".into()));
                };
                let d = &v["delta"];
                match d["type"].as_str() {
                    Some("text_delta") => {
                        let t = d["text"].as_str().unwrap_or_default();
                        let cur = block["text"].as_str().unwrap_or_default().to_string();
                        block["text"] = Value::String(cur + t);
                        return Ok(Some(Delta::Text(t.to_string())));
                    }
                    Some("thinking_delta") => {
                        let cur = block["thinking"].as_str().unwrap_or_default().to_string();
                        block["thinking"] = Value::String(cur + d["thinking"].as_str().unwrap_or_default());
                    }
                    Some("signature_delta") => {
                        let cur = block["signature"].as_str().unwrap_or_default().to_string();
                        block["signature"] = Value::String(cur + d["signature"].as_str().unwrap_or_default());
                    }
                    Some("input_json_delta") => {
                        self.partial_json[i].push_str(d["partial_json"].as_str().unwrap_or_default());
                    }
                    Some("citations_delta") => {
                        if let Some(o) = block.as_object_mut() {
                            let arr = o.entry("citations").or_insert_with(|| json!([]));
                            if let Some(a) = arr.as_array_mut() {
                                a.push(d["citation"].clone());
                            }
                        }
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                if let Some(Some(block)) = self.blocks.get_mut(i)
                    && block["type"] == "tool_use"
                {
                    let raw = self.partial_json[i].trim();
                    if raw.is_empty() {
                        block["input"] = json!({});
                    } else {
                        match serde_json::from_str::<Value>(raw) {
                            Ok(o) if o.is_object() => block["input"] = o,
                            _ => self.fin.bad_tool_inputs.push(block["id"].as_str().unwrap_or_default().to_string()),
                        }
                    }
                }
            }
            "message_delta" => {
                if let Some(r) = v["delta"]["stop_reason"].as_str() {
                    self.fin.stop_reason = Some(r.to_string());
                }
                if !v["delta"]["stop_details"].is_null() {
                    self.fin.stop_details = Some(v["delta"]["stop_details"].clone());
                }
                self.fin.usage.merge_from(&v["usage"]);
                if let Some(its) = v["usage"]["iterations"].as_array() {
                    self.fin.iterations = its
                        .iter()
                        .map(|it| {
                            let mut u = Usage::default();
                            u.merge_from(it);
                            let m = it["model"].as_str().unwrap_or(&self.fin.model).to_string();
                            (m, u)
                        })
                        .collect();
                }
            }
            "message_stop" => {}
            "error" => {
                return Err(StreamError::Api {
                    kind: v["error"]["type"].as_str().unwrap_or("error").to_string(),
                    message: v["error"]["message"].as_str().unwrap_or("stream error").to_string(),
                });
            }
            _ => {}
        }
        Ok(None)
    }

    pub fn finish(mut self) -> Final {
        self.fin.content = self.blocks.into_iter().flatten().collect();
        self.fin
    }
}

// ------------------------------------------------------------------ client

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// 401/403: the key is wrong or revoked.
    Unauthorized,
    RateLimited,
    /// 5xx / 529 / `overloaded_error`.
    Unavailable(String),
    /// 400-class: our request was rejected (message from Anthropic).
    BadRequest(String),
    Network(String),
}

impl ApiError {
    pub fn code(&self) -> &'static str {
        match self {
            ApiError::Unauthorized => "ai_invalid_key",
            ApiError::RateLimited => "ai_rate_limited",
            ApiError::Unavailable(_) | ApiError::Network(_) => "ai_unavailable",
            ApiError::BadRequest(_) => "ai_bad_request",
        }
    }
    pub fn message(&self) -> String {
        match self {
            ApiError::Unauthorized => "The Anthropic API key was rejected. Check it in Settings → AI assistant.".into(),
            ApiError::RateLimited => "Anthropic rate limit reached. Try again in a minute.".into(),
            ApiError::Unavailable(m) => format!("Claude is temporarily unavailable ({m})."),
            ApiError::BadRequest(m) => format!("The request was rejected: {m}"),
            ApiError::Network(m) => format!("Could not reach the Anthropic API ({m})."),
        }
    }
}

pub struct Client {
    http: reqwest::Client,
    base: String,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnthropicClient").field("base", &self.base).finish()
    }
}

fn error_message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(|s| s.chars().take(300).collect()))
        .unwrap_or_else(|| "no details".into())
}

/// The one place the AI provider HTTP client is made. Egress policy: the AI
/// client may reach only `api.anthropic.com` over HTTPS; redirects and proxies
/// are off.
fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .user_agent(concat!("aperture/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("reqwest client")
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    /// The production client: always `https://api.anthropic.com` (not configurable).
    pub fn new() -> Self {
        Self { http: http_client(), base: DEFAULT_BASE_URL.to_string() }
    }

    /// Test seam only: points the client at a local mock.
    #[cfg(test)]
    pub fn with_base_url(base: &str) -> Self {
        let http = reqwest::Client::builder().no_proxy().build().expect("reqwest client");
        Self { http, base: base.trim_end_matches('/').to_string() }
    }

    /// Sends one streaming request and folds it into a [`Final`], calling
    /// `on_delta` for text and tool starts. Retries once on 429/5xx before any
    /// byte of the stream was read.
    pub async fn stream(
        &self,
        key: &Secret,
        model: Model,
        body: &Value,
        mut on_delta: impl FnMut(Delta),
    ) -> Result<Final, ApiError> {
        let url = format!("{}/v1/messages", self.base);
        let mut attempt = 0;
        let resp = loop {
            attempt += 1;
            let mut req = self
                .http
                .post(&url)
                .header("x-api-key", key.expose())
                .header("anthropic-version", API_VERSION)
                .header("content-type", "application/json")
                .header("accept", "text/event-stream");
            if model.supports_fallback() {
                req = req.header("anthropic-beta", FALLBACK_BETA);
            }
            let resp = req
                .body(body.to_string())
                .send()
                .await
                .map_err(|e| ApiError::Network(if e.is_timeout() { "timeout".into() } else { "connection failed".into() }))?;
            let status = resp.status().as_u16();
            if (200..300).contains(&status) {
                break resp;
            }
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok());
            let text = resp.text().await.unwrap_or_default();
            let retryable = status == 429 || status >= 500;
            if retryable && attempt < 2 {
                let wait = retry_after.unwrap_or(1).min(5);
                tracing::info!(status, wait_s = wait, "Anthropic API busy; retrying once");
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }
            tracing::warn!(status, "Anthropic API request failed");
            return Err(match status {
                401 | 403 => ApiError::Unauthorized,
                429 => ApiError::RateLimited,
                s if s >= 500 => ApiError::Unavailable(format!("HTTP {s}")),
                _ => ApiError::BadRequest(error_message(&text)),
            });
        };

        let mut acc = Accumulator::new(model.id());
        let mut parser = SseParser::default();
        let mut stream = resp.bytes_stream();
        let mut pending = Vec::<u8>::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| ApiError::Network("stream interrupted".into()))?;
            pending.extend_from_slice(&chunk);
            // Only decode complete UTF-8 prefixes; keep the tail for the next chunk.
            let valid = match std::str::from_utf8(&pending) {
                Ok(_) => pending.len(),
                Err(e) => e.valid_up_to(),
            };
            let text = String::from_utf8_lossy(&pending[..valid]).into_owned();
            pending.drain(..valid);
            for (event, data) in parser.push(&text) {
                match acc.apply(&event, &data) {
                    Ok(Some(d)) => on_delta(d),
                    Ok(None) => {}
                    Err(StreamError::Api { kind, message }) => {
                        tracing::warn!(kind = %kind, "Anthropic stream error");
                        return Err(match kind.as_str() {
                            "overloaded_error" | "api_error" => ApiError::Unavailable(kind),
                            "rate_limit_error" => ApiError::RateLimited,
                            "authentication_error" | "permission_error" => ApiError::Unauthorized,
                            _ => ApiError::BadRequest(message),
                        });
                    }
                    Err(StreamError::Malformed(m)) => return Err(ApiError::Unavailable(m)),
                }
            }
        }
        let fin = acc.finish();
        if fin.stop_reason.is_none() {
            return Err(ApiError::Unavailable("the stream ended early".into()));
        }
        Ok(fin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_shape() {
        let tools = vec![json!({"name": "a"}), json!({"name": "b"})];
        let msgs = vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})];
        let b = build_body(&MessagesRequest { model: Model::Opus55, effort: Effort::Medium, system: "S", tools: &tools, messages: &msgs });
        assert_eq!(b["model"], "claude-opus-5-5");
        assert_eq!(b["thinking"], json!({"type": "adaptive"}));
        assert_eq!(b["output_config"], json!({"effort": "medium"}));
        assert_eq!(b["tool_choice"], json!({"type": "auto"}));
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["stream"], true);
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(b["messages"][0]["content"][0]["cache_control"]["type"], "ephemeral");
        for k in ["temperature", "top_p", "top_k"] {
            assert!(b.get(k).is_none());
        }
        assert!(!b.to_string().contains("budget_tokens"));
        assert!(!b.to_string().contains("disabled"));
        // input is not modified
        assert!(msgs[0]["content"][0].get("cache_control").is_none());
        let h = build_body(&MessagesRequest { model: Model::Haiku55, effort: Effort::Low, system: "S", tools: &tools, messages: &msgs });
        assert!(h.get("fallbacks").is_none());
    }

    #[test]
    fn sse_parser_handles_split_frames() {
        let mut p = SseParser::default();
        assert!(p.push("event: ping\ndata: {\"type\"").is_empty());
        let f = p.push(":\"ping\"}\n\nevent: message_stop\r\ndata: {}\r\n\r\n");
        assert_eq!(f, vec![("ping".into(), "{\"type\":\"ping\"}".into()), ("message_stop".into(), "{}".into())]);
    }

    #[test]
    fn accumulates_text_thinking_tools_and_usage() {
        let mut a = Accumulator::new("claude-opus-5-5");
        let ev = [
            ("message_start", r#"{"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":100,"cache_read_input_tokens":2000,"cache_creation_input_tokens":0,"output_tokens":1}}}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}"#),
            ("content_block_stop", r#"{"type":"content_block_stop","index":0}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hi "}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"there"}}"#),
            ("content_block_stop", r#"{"type":"content_block_stop","index":1}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"search_drives","input":{}}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"limit\":"}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"5}"}}"#),
            ("content_block_stop", r#"{"type":"content_block_stop","index":2}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"tool_use","stop_details":null},"usage":{"output_tokens":50}}"#),
            ("message_stop", r#"{"type":"message_stop"}"#),
        ];
        let mut deltas = vec![];
        for (e, d) in ev {
            if let Some(x) = a.apply(e, d).unwrap() {
                deltas.push(x);
            }
        }
        let f = a.finish();
        assert_eq!(deltas[0], Delta::Text("Hi ".into()));
        assert_eq!(deltas[2], Delta::ToolStart { id: "toolu_1".into(), name: "search_drives".into() });
        assert_eq!(f.content[0], json!({"type":"thinking","thinking":"hmm","signature":"sig"}));
        assert_eq!(f.content[1], json!({"type":"text","text":"Hi there"}));
        assert_eq!(f.content[2]["input"], json!({"limit": 5}));
        assert_eq!(f.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(f.usage.cache_read_input_tokens, 2000);
        assert_eq!(f.usage.output_tokens, 50);
        // 100×4 + 50×20 + 2000×0.2 per MTok
        assert!((f.cost_usd() - (400.0 + 1000.0 + 400.0) / 1e6).abs() < 1e-12);
    }

    #[test]
    fn stream_error_event_and_iterations() {
        let mut a = Accumulator::new("claude-opus-5-5");
        let e = a.apply("error", r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#).unwrap_err();
        assert_eq!(e, StreamError::Api { kind: "overloaded_error".into(), message: "Overloaded".into() });
        let mut a = Accumulator::new("claude-opus-5-5");
        a.apply("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":10,"iterations":[{"type":"message","model":"claude-opus-5-5","input_tokens":1000,"output_tokens":0},{"type":"fallback_message","model":"claude-opus-4-8","input_tokens":1000,"output_tokens":10}]}}"#).unwrap();
        let f = a.finish();
        assert_eq!(f.iterations.len(), 2);
        let want = (1000.0 * 4.0 + 1000.0 * 5.0 + 10.0 * 25.0) / 1e6;
        assert!((f.cost_usd() - want).abs() < 1e-12);
        assert_eq!(f.total_usage().input_tokens, 2000);
    }
}
