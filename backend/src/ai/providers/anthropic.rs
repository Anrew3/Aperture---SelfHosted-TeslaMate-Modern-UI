//! Anthropic Claude Messages API (`POST /v1/messages`, streaming).
//!
//! There is no official Anthropic Rust SDK, so this speaks raw HTTP with
//! reqwest + rustls. Only `https://api.anthropic.com` is ever contacted (tests
//! point the client at a local mock through a `#[cfg(test)]` seam). The key is
//! sent in `x-api-key` and never logged.

use secrecy::ExposeSecret;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{
    ApiError, ChatRequest, Delta, DeltaFn, Final, MAX_OUTPUT_TOKENS, ModelInfo, Price, Provider, ProviderId, Usage, for_each_sse,
    post_with_retry, strip_extras,
};
use crate::secrets_file::Secret;

pub const BASE_URL: &str = "https://api.anthropic.com";
pub const API_VERSION: &str = "2026-10-21";
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// Curated models (exact ids, no date suffixes). The first is the default.
pub const MODELS: &[ModelInfo] = &[
    ModelInfo { id: "claude-opus-5-5", label: "Opus 5.5", input_usd_per_mtok: 4.0, output_usd_per_mtok: 20.0, cache_read_usd_per_mtok: Some(0.20) },
    ModelInfo { id: "claude-sonnet-5-5", label: "Sonnet 5.5", input_usd_per_mtok: 2.0, output_usd_per_mtok: 10.0, cache_read_usd_per_mtok: Some(0.10) },
    ModelInfo { id: "claude-haiku-5-5", label: "Haiku 5.5", input_usd_per_mtok: 0.10, output_usd_per_mtok: 0.50, cache_read_usd_per_mtok: Some(0.01) },
];

/// Prices of models a server-side fallback may answer with.
pub fn fallback_price(model: &str) -> Option<Price> {
    match model {
        "claude-opus-5" | "claude-opus-4-8" => Some(Price { input: 5.0, output: 25.0, cache_read: 0.50, cache_write: 6.25 }),
        "claude-sonnet-5" => Some(Price { input: 2.0, output: 10.0, cache_read: 0.20, cache_write: 2.5 }),
        _ => None,
    }
}

/// Server-side refusal fallback (`fallbacks: "default"`): Opus 5.5 and Sonnet 5.5; Haiku 5.5 has none.
pub fn supports_fallback(model: &str) -> bool {
    matches!(model, "claude-opus-5-5" | "claude-sonnet-5-5")
}

/// Builds the JSON body. Never sets `temperature`, `top_p`, `top_k`,
/// `budget_tokens` or a disabled thinking mode, and never forces a tool.
pub fn build_body(r: &ChatRequest<'_>) -> Value {
    let mut messages: Vec<Value> = r.messages.iter().map(|m| anthropic_message(&strip_extras(m))).collect();
    // Second cache breakpoint: the end of the conversation so far.
    if let Some(last) = messages.last_mut()
        && let Some(blocks) = last.get_mut("content").and_then(Value::as_array_mut)
        && let Some(b) = blocks.last_mut()
        && let Some(o) = b.as_object_mut()
    {
        o.insert("cache_control".into(), json!({"type": "ephemeral"}));
    }
    let tools: Vec<Value> = r
        .tools
        .iter()
        .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema, "strict": true}))
        .collect();
    let mut body = json!({
        "model": r.model,
        "max_tokens": MAX_OUTPUT_TOKENS,
        "stream": true,
        // First breakpoint: tools render before system, so this caches both.
        "system": [{"type": "text", "text": r.system, "cache_control": {"type": "ephemeral"}}],
        "tools": tools,
        "tool_choice": {"type": "auto"},
        "thinking": {"type": "adaptive"},
        "output_config": {"effort": r.effort.as_str()},
        "messages": messages,
    });
    if supports_fallback(r.model) {
        body["fallbacks"] = json!("default");
    }
    body
}

/// Drops blocks only other providers understand (`x_*` types, e.g. OpenAI
/// reasoning items) and empty text blocks (e.g. a Gemini signature carrier).
fn anthropic_message(m: &Value) -> Value {
    let mut m = m.clone();
    if let Some(blocks) = m.get_mut("content").and_then(Value::as_array_mut) {
        blocks.retain(|b| {
            let t = b["type"].as_str().unwrap_or_default();
            !t.starts_with("x_") && !(t == "text" && b["text"].as_str().is_some_and(str::is_empty))
        });
    }
    m
}

fn merge_usage(u: &mut Usage, v: &Value) {
    let g = |k: &str| v.get(k).and_then(Value::as_u64);
    if let Some(x) = g("input_tokens") {
        u.input_tokens = x;
    }
    if let Some(x) = g("output_tokens") {
        u.output_tokens = x;
    }
    if let Some(x) = g("cache_read_input_tokens") {
        u.cache_read_input_tokens = x;
    }
    if let Some(x) = g("cache_creation_input_tokens") {
        u.cache_creation_input_tokens = x;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamError {
    /// `event: error` inside the stream (e.g. `overloaded_error`).
    Api { kind: String, message: String },
    Malformed(String),
}

/// Folds streamed events into a [`Final`].
#[derive(Default)]
pub struct Accumulator {
    blocks: Vec<Option<Value>>,
    partial_json: Vec<String>,
    fin: Final,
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
                merge_usage(&mut self.fin.usage, &v["message"]["usage"]);
            }
            "content_block_start" => {
                let i = v["index"].as_u64().unwrap_or(0) as usize;
                if i >= super::MAX_STREAM_BLOCKS {
                    return Err(StreamError::Malformed("content block index out of range".into()));
                }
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
                merge_usage(&mut self.fin.usage, &v["usage"]);
                if let Some(its) = v["usage"]["iterations"].as_array() {
                    self.fin.iterations = its
                        .iter()
                        .map(|it| {
                            let mut u = Usage::default();
                            merge_usage(&mut u, it);
                            (it["model"].as_str().unwrap_or(&self.fin.model).to_string(), u)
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

pub struct Client {
    pub base: String,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnthropicClient").field("base", &self.base).finish()
    }
}

impl Default for Client {
    fn default() -> Self {
        Self { base: BASE_URL.to_string() }
    }
}

impl Client {
    async fn run(&self, key: &Secret, req: &ChatRequest<'_>, on_delta: DeltaFn<'_>) -> Result<Final, ApiError> {
        let body = build_body(req);
        let api_key = crate::secrets_file::sensitive_header(key.expose_secret()).ok_or(ApiError::Unauthorized)?;
        let mut headers = vec![("x-api-key", api_key), ("anthropic-version", reqwest::header::HeaderValue::from_static(API_VERSION))];
        if supports_fallback(req.model) {
            headers.push(("anthropic-beta", reqwest::header::HeaderValue::from_static(FALLBACK_BETA)));
        }
        let http = super::client_for(ProviderId::Anthropic)?;
        let resp = post_with_retry(&http, &format!("{}/v1/messages", self.base), &headers, &body, ProviderId::Anthropic).await?;
        let mut acc = Accumulator::new(req.model);
        for_each_sse(
            resp,
            |event, data| match acc.apply(event, data) {
                Ok(Some(d)) => {
                    on_delta(d);
                    Ok(())
                }
                Ok(None) => Ok(()),
                Err(StreamError::Api { kind, message }) => {
                    tracing::warn!(kind = %kind, "Anthropic stream error");
                    Err(match kind.as_str() {
                        "overloaded_error" | "api_error" => ApiError::Unavailable(kind),
                        "rate_limit_error" => ApiError::RateLimited,
                        "authentication_error" | "permission_error" => ApiError::Unauthorized,
                        _ => ApiError::BadRequest(message),
                    })
                }
                Err(StreamError::Malformed(m)) => Err(ApiError::Unavailable(m)),
            },
            || ApiError::Network("stream interrupted".into()),
        )
        .await?;
        let fin = acc.finish();
        if fin.stop_reason.is_none() {
            return Err(ApiError::Unavailable("the stream ended early".into()));
        }
        Ok(fin)
    }
}

impl Provider for Client {
    fn id(&self) -> ProviderId {
        ProviderId::Anthropic
    }
    fn send<'a>(&'a self, key: Option<&'a Secret>, req: &'a ChatRequest<'a>, on_delta: DeltaFn<'a>) -> BoxFuture<'a, Result<Final, ApiError>> {
        Box::pin(async move {
            let key = key.ok_or(ApiError::Unauthorized)?;
            self.run(key, req, on_delta).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{providers::ToolSpec, settings::Effort};

    fn req<'a>(model: &'a str, tools: &'a [ToolSpec], msgs: &'a [Value]) -> ChatRequest<'a> {
        ChatRequest { model, effort: Effort::Medium, system: "S", tools, messages: msgs }
    }

    #[test]
    fn body_shape() {
        let tools = vec![ToolSpec { name: "a", description: "d", schema: json!({"type": "object"}) }];
        let msgs = vec![json!({"role": "user", "content": [{"type": "text", "text": "hi", "x_provider": {"gemini": {}}}]})];
        let b = build_body(&req("claude-opus-5-5", &tools, &msgs));
        assert_eq!(b["model"], "claude-opus-5-5");
        assert_eq!(b["thinking"], json!({"type": "adaptive"}));
        assert_eq!(b["output_config"], json!({"effort": "medium"}));
        assert_eq!(b["tool_choice"], json!({"type": "auto"}));
        assert_eq!(b["tools"][0]["strict"], true);
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["stream"], true);
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(b["messages"][0]["content"][0]["cache_control"]["type"], "ephemeral");
        assert!(b["messages"][0]["content"][0].get("x_provider").is_none());
        for k in ["temperature", "top_p", "top_k"] {
            assert!(b.get(k).is_none());
        }
        assert!(!b.to_string().contains("budget_tokens"));
        assert!(!b.to_string().contains("disabled"));
        assert!(msgs[0]["content"][0].get("cache_control").is_none());
        let h = build_body(&req("claude-haiku-5-5", &tools, &msgs));
        assert!(h.get("fallbacks").is_none());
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
        let cost = f.cost_usd(ProviderId::Anthropic).unwrap();
        assert!((cost - (400.0 + 1000.0 + 400.0) / 1e6).abs() < 1e-12);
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
        assert!((f.cost_usd(ProviderId::Anthropic).unwrap() - want).abs() < 1e-12);
        assert_eq!(f.total_usage().input_tokens, 2000);
    }
}
