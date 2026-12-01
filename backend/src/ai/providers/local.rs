//! "Local": an OpenAI-compatible Chat Completions server (Ollama, LM Studio,
//! vLLM, …) reached ONLY over the internal network: the URL comes from
//! Settings and is validated by the egress guard on save; every request goes
//! through `egress::internal`, whose resolver refuses public addresses. Local models have no known price: usage is recorded but
//! the spend cap cannot count it.

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{
    ApiError, ChatRequest, Delta, DeltaFn, Final, MAX_OUTPUT_TOKENS, Provider, ProviderId, Usage, for_each_sse, post_with_retry, strip_extras,
    tool_result_text,
};
use crate::secrets_file::Secret;

/// Canonical conversation → Chat Completions `messages`.
pub fn to_messages(system: &str, canonical: &[Value]) -> Vec<Value> {
    let mut out = vec![json!({"role": "system", "content": system})];
    for m in canonical {
        let m = strip_extras(m);
        let blocks: Vec<Value> = match &m["content"] {
            Value::String(s) => vec![json!({"type": "text", "text": s})],
            Value::Array(a) => a.clone(),
            _ => vec![],
        };
        let text: Vec<&str> = blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
        if m["role"] == "assistant" {
            let calls: Vec<Value> = blocks
                .iter()
                .filter(|b| b["type"] == "tool_use")
                .map(|b| json!({"id": b["id"], "type": "function", "function": {"name": b["name"], "arguments": b["input"].to_string()}}))
                .collect();
            let mut msg = json!({"role": "assistant", "content": if text.is_empty() { Value::Null } else { Value::String(text.join("\n\n")) }});
            if !calls.is_empty() {
                msg["tool_calls"] = Value::Array(calls);
            }
            out.push(msg);
        } else {
            for r in blocks.iter().filter(|b| b["type"] == "tool_result") {
                let mut content = tool_result_text(&r["content"]);
                if r["is_error"] == true {
                    content = format!("ERROR: {content}");
                }
                out.push(json!({"role": "tool", "tool_call_id": r["tool_use_id"], "content": content}));
            }
            if !text.is_empty() {
                out.push(json!({"role": "user", "content": text.join("\n\n")}));
            }
        }
    }
    out
}

/// Conservative, widely supported fields only (no `strict`, no reasoning params).
pub fn build_body(r: &ChatRequest<'_>) -> Value {
    let tools: Vec<Value> = r
        .tools
        .iter()
        .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.schema}}))
        .collect();
    json!({
        "model": r.model,
        "messages": to_messages(r.system, r.messages),
        "tools": tools,
        "tool_choice": "auto",
        "stream": true,
        "stream_options": {"include_usage": true},
        "max_tokens": MAX_OUTPUT_TOKENS,
    })
}

/// Folds Chat Completions stream chunks into a canonical [`Final`].
#[derive(Default)]
pub struct Accumulator {
    text: String,
    calls: Vec<(String, String, String)>, // id, name, arguments
    finish: Option<String>,
    fin: Final,
}

impl Accumulator {
    pub fn new(model: &str) -> Self {
        Self { fin: Final { model: model.to_string(), ..Default::default() }, ..Default::default() }
    }

    pub fn apply(&mut self, data: &str) -> Result<Vec<Delta>, ApiError> {
        if data.trim() == "[DONE]" {
            return Ok(vec![]);
        }
        let v: Value = serde_json::from_str(data).map_err(|_| ApiError::Unavailable("malformed stream".into()))?;
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            let msg = e["message"].as_str().unwrap_or("stream error").to_string();
            return Err(if e["type"] == "server_error" { ApiError::Unavailable(msg) } else { ApiError::BadRequest(msg) });
        }
        if let Some(m) = v["model"].as_str() {
            self.fin.model = m.to_string();
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            let prompt = u["prompt_tokens"].as_u64().unwrap_or(0);
            let cached = u["prompt_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0);
            self.fin.usage = Usage {
                input_tokens: prompt.saturating_sub(cached),
                output_tokens: u["completion_tokens"].as_u64().unwrap_or(0),
                cache_read_input_tokens: cached,
                cache_creation_input_tokens: 0,
            };
        }
        let mut out = Vec::new();
        let Some(choice) = v["choices"].get(0) else { return Ok(out) };
        let d = &choice["delta"];
        if let Some(t) = d["content"].as_str().filter(|t| !t.is_empty()) {
            self.text.push_str(t);
            out.push(Delta::Text(t.to_string()));
        }
        if let Some(r) = d["refusal"].as_str().filter(|t| !t.is_empty()) {
            self.text.push_str(r);
            self.finish.get_or_insert_with(|| "refusal".into());
        }
        for tc in d["tool_calls"].as_array().into_iter().flatten() {
            let i = tc["index"].as_u64().unwrap_or(self.calls.len() as u64) as usize;
            while self.calls.len() <= i {
                self.calls.push((String::new(), String::new(), String::new()));
            }
            let c = &mut self.calls[i];
            let new = c.1.is_empty();
            if let Some(id) = tc["id"].as_str() {
                c.0 = id.to_string();
            }
            if let Some(n) = tc["function"]["name"].as_str() {
                c.1.push_str(n);
            }
            if let Some(a) = tc["function"]["arguments"].as_str() {
                c.2.push_str(a);
            }
            if new && !c.1.is_empty() {
                if c.0.is_empty() {
                    c.0 = format!("call_{i}");
                }
                out.push(Delta::ToolStart { id: c.0.clone(), name: c.1.clone() });
            }
        }
        if let Some(f) = choice["finish_reason"].as_str() {
            self.finish = Some(f.to_string());
        }
        Ok(out)
    }

    pub fn finish(mut self) -> Result<Final, ApiError> {
        let Some(f) = self.finish.clone() else { return Err(ApiError::Unavailable("the stream ended early".into())) };
        let mut content = Vec::new();
        if !self.text.is_empty() {
            content.push(json!({"type": "text", "text": self.text}));
        }
        for (i, (id, name, args)) in self.calls.iter().enumerate() {
            let id = if id.is_empty() { format!("call_{i}") } else { id.clone() };
            let input = if args.trim().is_empty() {
                json!({})
            } else {
                match serde_json::from_str::<Value>(args) {
                    Ok(o) if o.is_object() => o,
                    _ => {
                        self.fin.bad_tool_inputs.push(id.clone());
                        json!({})
                    }
                }
            };
            content.push(json!({"type": "tool_use", "id": id, "name": name, "input": input}));
        }
        let has_calls = !self.calls.is_empty();
        self.fin.stop_reason = Some(
            match f.as_str() {
                "tool_calls" | "function_call" => "tool_use",
                "length" => "max_tokens",
                "content_filter" | "refusal" => "refusal",
                // some compatible servers report "stop" even with tool calls
                _ if has_calls => "tool_use",
                _ => "end_turn",
            }
            .to_string(),
        );
        self.fin.content = content;
        Ok(self.fin)
    }
}

/// Validates the configured local URL's shape (`http(s)://host[:port][/v1]`, no credentials or query).
/// Whether it is internal is enforced by the egress guard (`egress::validate_internal_url`
/// on save, and the internal client's resolver on every request).
pub fn parse_url(raw: &str) -> Result<reqwest::Url, String> {
    let u = reqwest::Url::parse(raw.trim()).map_err(|_| "the local server URL is not a valid URL".to_string())?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err("the local server URL must start with http:// or https://".into());
    }
    if u.host_str().is_none() || !u.username().is_empty() || u.password().is_some() || u.query().is_some() || u.fragment().is_some() {
        return Err("the local server URL must be like http://ollama:11434 (no credentials or query)".into());
    }
    Ok(u)
}

pub fn chat_url(u: &reqwest::Url) -> String {
    let base = u.as_str().trim_end_matches('/');
    let base = base.strip_suffix("/v1").unwrap_or(base);
    format!("{base}/v1/chat/completions")
}

/// A local OpenAI-compatible server at `url`, reached through the egress guard's
/// internal client (private addresses only, no redirects, no proxy).
pub struct Local {
    pub url: String,
}

impl Provider for Local {
    fn id(&self) -> ProviderId {
        ProviderId::Local
    }
    fn send<'a>(&'a self, key: Option<&'a Secret>, req: &'a ChatRequest<'a>, on_delta: DeltaFn<'a>) -> BoxFuture<'a, Result<Final, ApiError>> {
        Box::pin(async move {
            let u = parse_url(&self.url).map_err(ApiError::NotAllowed)?;
            let http = super::client_for(ProviderId::Local)?;
            let body = build_body(req);
            let headers = match key {
                Some(k) => vec![("authorization", crate::secrets_file::bearer_header(k).ok_or(ApiError::Unauthorized)?)],
                None => Vec::new(),
            };
            let resp = post_with_retry(&http, &chat_url(&u), &headers, &body, ProviderId::Local).await?;
            let mut acc = Accumulator::new(req.model);
            for_each_sse(
                resp,
                |_event, data| {
                    for d in acc.apply(data)? {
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
    use crate::ai::providers::ToolSpec;

    #[test]
    fn canonical_to_chat_messages() {
        let canonical = vec![
            json!({"role": "user", "content": [{"type": "text", "text": "<context/>"}, {"type": "text", "text": "hi"}]}),
            json!({"role": "assistant", "content": [{"type": "thinking", "thinking": "", "signature": "s"}, {"type": "text", "text": "Checking."},
                {"type": "tool_use", "id": "call_1", "name": "list_geofences", "input": {}}, {"type": "tool_use", "id": "call_2", "name": "list_cars", "input": {}}]}),
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "call_1", "content": "{\"a\":1}"},
                {"type": "tool_result", "tool_use_id": "call_2", "content": "boom", "is_error": true}]}),
        ];
        let m = to_messages("SYS", &canonical);
        assert_eq!(m[0], json!({"role": "system", "content": "SYS"}));
        assert_eq!(m[1], json!({"role": "user", "content": "<context/>\n\nhi"}));
        assert_eq!(m[2]["content"], "Checking.");
        assert_eq!(m[2]["tool_calls"][1]["function"]["name"], "list_cars");
        assert_eq!(m[2]["tool_calls"][0]["function"]["arguments"], "{}");
        assert_eq!(m[3], json!({"role": "tool", "tool_call_id": "call_1", "content": "{\"a\":1}"}));
        assert_eq!(m[4]["content"], "ERROR: boom");
    }

    #[test]
    fn url_shape() {
        assert!(parse_url("ftp://x").is_err());
        assert!(parse_url("http://user:pw@ollama:11434").is_err());
        assert!(parse_url("http://ollama:11434?x=1").is_err());
        assert_eq!(chat_url(&parse_url("http://ollama:11434/v1/").unwrap()), "http://ollama:11434/v1/chat/completions");
        assert_eq!(chat_url(&parse_url("http://lmstudio:1234").unwrap()), "http://lmstudio:1234/v1/chat/completions");
    }

    #[test]
    fn body_and_stream() {
        let tools = vec![ToolSpec { name: "list_cars", description: "d", schema: json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false}) }];
        let msgs = vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})];
        let r = ChatRequest { model: "llama3.1", effort: crate::ai::settings::Effort::Medium, system: "S", tools: &tools, messages: &msgs };
        let c = build_body(&r);
        assert!(c["tools"][0]["function"].get("strict").is_none());
        assert!(c.get("reasoning_effort").is_none());
        assert_eq!(c["max_tokens"], MAX_OUTPUT_TOKENS);

        let mut a = Accumulator::new("llama3.1");
        let chunks = [
            r#"{"model":"llama3.1","choices":[{"index":0,"delta":{"role":"assistant","content":"Let me "}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"content":"look."}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"search_drives","arguments":"{\"lim"}}]}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"it\":3}"}}]}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"id":"call_b","type":"function","function":{"name":"list_cars","arguments":"{}"}}]}}]}"#,
            r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":1000,"completion_tokens":50,"prompt_tokens_details":{"cached_tokens":800}}}"#,
            "[DONE]",
        ];
        let mut deltas = vec![];
        for c in chunks {
            deltas.extend(a.apply(c).unwrap());
        }
        let f = a.finish().unwrap();
        assert_eq!(deltas[0], Delta::Text("Let me ".into()));
        assert!(deltas.contains(&Delta::ToolStart { id: "call_b".into(), name: "list_cars".into() }));
        assert_eq!(f.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(f.content[0], json!({"type": "text", "text": "Let me look."}));
        assert_eq!(f.content[1]["input"], json!({"limit": 3}));
        assert_eq!(f.content[2]["name"], "list_cars");
        assert_eq!((f.usage.input_tokens, f.usage.cache_read_input_tokens, f.usage.output_tokens), (200, 800, 50));
        assert_eq!(f.cost_usd(ProviderId::Local), None, "local models have no price");
    }
}
