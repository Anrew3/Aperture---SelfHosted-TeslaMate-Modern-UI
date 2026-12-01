//! OpenAI Responses API (`POST /v1/responses`, streaming, function tools).
//! The Responses API is required for tool calling with the current flagship
//! models. `store: false`: the conversation lives in Aperture; reasoning items
//! (with their encrypted content) are kept and passed back in order, as the
//! OpenAI docs require for reasoning models that call tools.

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{
    ApiError, ChatRequest, Delta, DeltaFn, Final, MAX_OUTPUT_TOKENS, ModelInfo, Provider, ProviderId, Usage, for_each_sse, post_with_retry,
    strip_extras, tool_result_text,
};
use crate::secrets_file::Secret;

pub const BASE_URL: &str = "https://api.openai.com";

/// Curated models; the first is the default. USD per million tokens (standard tier).
pub const MODELS: &[ModelInfo] = &[
    ModelInfo { id: "gpt-6.2-sol", label: "GPT-6.2 Sol", input_usd_per_mtok: 2.0, output_usd_per_mtok: 10.0, cache_read_usd_per_mtok: Some(0.10) },
    ModelInfo { id: "gpt-6.2-astra", label: "GPT-6.2 Astra", input_usd_per_mtok: 8.0, output_usd_per_mtok: 40.0, cache_read_usd_per_mtok: Some(0.40) },
    ModelInfo { id: "gpt-6.1-terra", label: "GPT-6.1 Terra", input_usd_per_mtok: 1.0, output_usd_per_mtok: 5.0, cache_read_usd_per_mtok: Some(0.05) },
    ModelInfo { id: "gpt-6-luna", label: "GPT-6 Luna", input_usd_per_mtok: 0.10, output_usd_per_mtok: 0.50, cache_read_usd_per_mtok: Some(0.01) },
];

/// Block type used to keep OpenAI reasoning items in the canonical history.
pub const REASONING_BLOCK: &str = "x_openai_reasoning";

/// Canonical conversation → Responses `input` items (order preserved).
pub fn to_input(canonical: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for m in canonical {
        let blocks: Vec<Value> = match &m["content"] {
            Value::String(s) => vec![json!({"type": "text", "text": s})],
            Value::Array(a) => a.clone(),
            _ => vec![],
        };
        let assistant = m["role"] == "assistant";
        let mut user_text: Vec<String> = Vec::new();
        for b in &blocks {
            match b["type"].as_str() {
                Some(REASONING_BLOCK) if assistant => {
                    if let Some(item) = b["x_provider"]["openai"].as_object() {
                        out.push(Value::Object(item.clone()));
                    }
                }
                Some("text") if assistant => {
                    if let Some(t) = b["text"].as_str().filter(|t| !t.is_empty()) {
                        out.push(json!({"role": "assistant", "content": t}));
                    }
                }
                Some("text") => user_text.push(b["text"].as_str().unwrap_or_default().to_string()),
                Some("tool_use") => {
                    let input = strip_extras(&b["input"]);
                    out.push(json!({"type": "function_call", "call_id": b["id"], "name": b["name"], "arguments": input.to_string()}));
                }
                Some("tool_result") => {
                    let mut text = tool_result_text(&b["content"]);
                    if b["is_error"] == true {
                        text = format!("ERROR: {text}");
                    }
                    out.push(json!({"type": "function_call_output", "call_id": b["tool_use_id"], "output": text}));
                }
                _ => {}
            }
        }
        if !user_text.is_empty() {
            out.push(json!({"role": "user", "content": user_text.join("\n\n")}));
        }
    }
    out
}

pub fn build_body(r: &ChatRequest<'_>) -> Value {
    let tools: Vec<Value> = r
        .tools
        .iter()
        .map(|t| json!({"type": "function", "name": t.name, "description": t.description, "parameters": t.schema, "strict": true}))
        .collect();
    json!({
        "model": r.model,
        "instructions": r.system,
        "input": to_input(r.messages),
        "tools": tools,
        "tool_choice": "auto",
        "parallel_tool_calls": true,
        "stream": true,
        "store": false,
        "max_output_tokens": MAX_OUTPUT_TOKENS,
        "reasoning": {"effort": r.effort.as_str()},
    })
}

/// Folds Responses stream events into a canonical [`Final`].
#[derive(Default)]
pub struct Accumulator {
    /// Finished output items by `output_index`.
    items: Vec<Option<Value>>,
    final_output: Option<Vec<Value>>,
    status: Option<String>,
    incomplete_reason: Option<String>,
    fin: Final,
}

impl Accumulator {
    pub fn new(model: &str) -> Self {
        Self { fin: Final { model: model.to_string(), ..Default::default() }, ..Default::default() }
    }

    fn set_item(&mut self, i: usize, item: Value) {
        if self.items.len() <= i {
            self.items.resize(i + 1, None);
        }
        self.items[i] = Some(item);
    }

    fn terminal(&mut self, resp: &Value) {
        self.status = resp["status"].as_str().map(str::to_string);
        self.incomplete_reason = resp["incomplete_details"]["reason"].as_str().map(str::to_string);
        if let Some(m) = resp["model"].as_str() {
            self.fin.model = m.to_string();
        }
        if let Some(o) = resp["output"].as_array().filter(|o| !o.is_empty()) {
            self.final_output = Some(o.clone());
        }
        let u = &resp["usage"];
        let input = u["input_tokens"].as_u64().unwrap_or(0);
        let cached = u["input_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0);
        self.fin.usage = Usage {
            input_tokens: input.saturating_sub(cached),
            output_tokens: u["output_tokens"].as_u64().unwrap_or(0),
            cache_read_input_tokens: cached,
            cache_creation_input_tokens: 0,
        };
    }

    pub fn apply(&mut self, event: &str, data: &str) -> Result<Option<Delta>, ApiError> {
        let v: Value = serde_json::from_str(data).map_err(|_| ApiError::Unavailable("malformed stream".into()))?;
        let ty = v["type"].as_str().unwrap_or(event).to_string();
        match ty.as_str() {
            "response.output_text.delta" => return Ok(v["delta"].as_str().map(|t| Delta::Text(t.to_string()))),
            "response.output_item.added" => {
                let it = &v["item"];
                if it["type"] == "function_call" {
                    return Ok(Some(Delta::ToolStart {
                        id: it["call_id"].as_str().unwrap_or_default().to_string(),
                        name: it["name"].as_str().unwrap_or_default().to_string(),
                    }));
                }
            }
            "response.output_item.done" => {
                let i = v["output_index"].as_u64().unwrap_or(self.items.len() as u64) as usize;
                if i >= super::MAX_STREAM_BLOCKS {
                    return Err(ApiError::Unavailable("malformed stream".into()));
                }
                self.set_item(i, v["item"].clone());
            }
            "response.completed" | "response.incomplete" | "response.failed" => {
                self.terminal(&v["response"]);
                if ty == "response.failed" {
                    let msg = v["response"]["error"]["message"].as_str().unwrap_or("the response failed").to_string();
                    return Err(ApiError::Unavailable(msg));
                }
            }
            "error" => {
                let msg = v["message"].as_str().or(v["error"]["message"].as_str()).unwrap_or("stream error").to_string();
                let code = v["code"].as_str().or(v["error"]["code"].as_str()).unwrap_or_default();
                return Err(if code.contains("rate_limit") {
                    ApiError::RateLimited
                } else if code.contains("server") || code.contains("overloaded") {
                    ApiError::Unavailable(msg)
                } else {
                    ApiError::BadRequest(msg)
                });
            }
            _ => {}
        }
        Ok(None)
    }

    pub fn finish(mut self) -> Result<Final, ApiError> {
        let Some(status) = self.status.clone() else { return Err(ApiError::Unavailable("the stream ended early".into())) };
        let items: Vec<Value> = self.final_output.take().unwrap_or_else(|| self.items.iter().flatten().cloned().collect());
        let mut content = Vec::new();
        let mut refused = false;
        let mut calls = 0;
        for it in items {
            match it["type"].as_str() {
                Some("reasoning") => content.push(json!({"type": REASONING_BLOCK, "x_provider": {"openai": it}})),
                Some("message") => {
                    for part in it["content"].as_array().into_iter().flatten() {
                        match part["type"].as_str() {
                            Some("output_text") => content.push(json!({"type": "text", "text": part["text"]})),
                            Some("refusal") => {
                                refused = true;
                                content.push(json!({"type": "text", "text": part["refusal"]}));
                            }
                            _ => {}
                        }
                    }
                }
                Some("function_call") => {
                    calls += 1;
                    let id = it["call_id"].as_str().unwrap_or_default().to_string();
                    let args = it["arguments"].as_str().unwrap_or("{}");
                    let input = match serde_json::from_str::<Value>(if args.trim().is_empty() { "{}" } else { args }) {
                        Ok(o) if o.is_object() => o,
                        _ => {
                            self.fin.bad_tool_inputs.push(id.clone());
                            json!({})
                        }
                    };
                    content.push(json!({"type": "tool_use", "id": id, "name": it["name"], "input": input}));
                }
                _ => {}
            }
        }
        self.fin.stop_reason = Some(
            if refused || self.incomplete_reason.as_deref() == Some("content_filter") {
                "refusal"
            } else if status == "incomplete" && self.incomplete_reason.as_deref() == Some("max_output_tokens") {
                "max_tokens"
            } else if calls > 0 {
                "tool_use"
            } else {
                "end_turn"
            }
            .to_string(),
        );
        self.fin.content = content;
        Ok(self.fin)
    }
}

pub struct Client {
    pub base: String,
}

impl Default for Client {
    fn default() -> Self {
        Self { base: BASE_URL.to_string() }
    }
}

impl Provider for Client {
    fn id(&self) -> ProviderId {
        ProviderId::OpenAi
    }
    fn send<'a>(&'a self, key: Option<&'a Secret>, req: &'a ChatRequest<'a>, on_delta: DeltaFn<'a>) -> BoxFuture<'a, Result<Final, ApiError>> {
        Box::pin(async move {
            let key = key.ok_or(ApiError::Unauthorized)?;
            let body = build_body(req);
            let headers = [("authorization", crate::secrets_file::bearer_header(key).ok_or(ApiError::Unauthorized)?)];
            let http = super::client_for(ProviderId::OpenAi)?;
            let resp = post_with_retry(&http, &format!("{}/v1/responses", self.base), &headers, &body, ProviderId::OpenAi).await?;
            let mut acc = Accumulator::new(req.model);
            for_each_sse(
                resp,
                |event, data| {
                    if let Some(d) = acc.apply(event, data)? {
                        on_delta(d);
                    }
                    Ok(())
                },
                || ApiError::Network("stream interrupted".into()),
            )
            .await?;
            acc.finish()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{providers::ToolSpec, settings::Effort};

    #[test]
    fn canonical_to_input_items() {
        let canonical = vec![
            json!({"role": "user", "content": [{"type": "text", "text": "<context/>"}, {"type": "text", "text": "hi"}]}),
            json!({"role": "assistant", "content": [
                {"type": "thinking", "thinking": "", "signature": "anthropic-only"},
                {"type": REASONING_BLOCK, "x_provider": {"openai": {"type": "reasoning", "id": "rs_1", "encrypted_content": "enc", "summary": []}}},
                {"type": "text", "text": "Checking."},
                {"type": "tool_use", "id": "call_1", "name": "list_geofences", "input": {}},
            ]}),
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "call_1", "content": "{\"a\":1}"}]}),
        ];
        let i = to_input(&canonical);
        assert_eq!(i[0], json!({"role": "user", "content": "<context/>\n\nhi"}));
        assert_eq!(i[1]["type"], "reasoning");
        assert_eq!(i[1]["encrypted_content"], "enc");
        assert_eq!(i[2], json!({"role": "assistant", "content": "Checking."}));
        assert_eq!(i[3], json!({"type": "function_call", "call_id": "call_1", "name": "list_geofences", "arguments": "{}"}));
        assert_eq!(i[4], json!({"type": "function_call_output", "call_id": "call_1", "output": "{\"a\":1}"}));
        assert!(!serde_json::to_string(&i).unwrap().contains("anthropic-only"));
    }

    #[test]
    fn body_and_stream() {
        let tools = vec![ToolSpec { name: "list_cars", description: "d", schema: json!({"type": "object"}) }];
        let msgs = vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})];
        let r = ChatRequest { model: "gpt-6.2-sol", effort: Effort::Medium, system: "S", tools: &tools, messages: &msgs };
        let b = build_body(&r);
        assert_eq!(b["instructions"], "S");
        assert_eq!(b["tools"][0], json!({"type": "function", "name": "list_cars", "description": "d", "parameters": {"type": "object"}, "strict": true}));
        assert_eq!(b["store"], false);
        assert_eq!(b["reasoning"]["effort"], "medium");
        for k in ["temperature", "top_p"] {
            assert!(b.get(k).is_none());
        }
        let mut a = Accumulator::new("gpt-6.2-sol");
        let ev = [
            ("response.output_item.added", json!({"type": "response.output_item.added", "output_index": 0, "item": {"type": "reasoning", "id": "rs_1"}})),
            ("response.output_item.done", json!({"type": "response.output_item.done", "output_index": 0, "item": {"type": "reasoning", "id": "rs_1", "encrypted_content": "enc", "summary": []}})),
            ("response.output_text.delta", json!({"type": "response.output_text.delta", "output_index": 1, "delta": "Let me look."})),
            ("response.output_item.done", json!({"type": "response.output_item.done", "output_index": 1, "item": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Let me look."}]}})),
            ("response.output_item.added", json!({"type": "response.output_item.added", "output_index": 2, "item": {"type": "function_call", "call_id": "call_a", "name": "search_drives", "arguments": ""}})),
            ("response.function_call_arguments.delta", json!({"type": "response.function_call_arguments.delta", "output_index": 2, "delta": "{\"limit\":3}"})),
            ("response.output_item.done", json!({"type": "response.output_item.done", "output_index": 2, "item": {"type": "function_call", "call_id": "call_a", "name": "search_drives", "arguments": "{\"limit\":3}"}})),
            ("response.completed", json!({"type": "response.completed", "response": {"status": "completed", "model": "gpt-6.2-sol", "output": [],
                "usage": {"input_tokens": 1000, "input_tokens_details": {"cached_tokens": 800}, "output_tokens": 50}}})),
        ];
        let mut deltas = vec![];
        for (e, d) in ev {
            if let Some(x) = a.apply(e, &d.to_string()).unwrap() {
                deltas.push(x);
            }
        }
        let f = a.finish().unwrap();
        assert_eq!(deltas, vec![Delta::Text("Let me look.".into()), Delta::ToolStart { id: "call_a".into(), name: "search_drives".into() }]);
        assert_eq!(f.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(f.content[0]["type"], REASONING_BLOCK);
        assert_eq!(f.content[1], json!({"type": "text", "text": "Let me look."}));
        assert_eq!(f.content[2], json!({"type": "tool_use", "id": "call_a", "name": "search_drives", "input": {"limit": 3}}));
        assert_eq!((f.usage.input_tokens, f.usage.cache_read_input_tokens), (200, 800));
        let cost = f.cost_usd(ProviderId::OpenAi).unwrap();
        assert!((cost - (200.0 * 2.0 + 800.0 * 0.10 + 50.0 * 10.0) / 1e6).abs() < 1e-12);

        let mut a = Accumulator::new("gpt-6.2-sol");
        a.apply("response.incomplete", &json!({"type": "response.incomplete", "response": {"status": "incomplete", "incomplete_details": {"reason": "max_output_tokens"}, "usage": {}}}).to_string()).unwrap();
        assert_eq!(a.finish().unwrap().stop_reason.as_deref(), Some("max_tokens"));
        let mut a = Accumulator::new("gpt-6.2-sol");
        assert_eq!(a.apply("error", r#"{"type":"error","code":"rate_limit_exceeded","message":"slow down"}"#).unwrap_err(), ApiError::RateLimited);
    }
}
