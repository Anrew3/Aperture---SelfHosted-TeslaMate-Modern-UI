//! Google Gemini API (`models/{model}:streamGenerateContent?alt=sse`, function
//! calling). Thought signatures returned on parts are kept on the canonical
//! block (`x_provider.gemini.thoughtSignature`) and sent back on the same part,
//! in the original order, as the Gemini docs require.

use secrecy::ExposeSecret;
use std::collections::HashMap;

use futures_util::future::BoxFuture;
use serde_json::{Map, Value, json};

use super::{ApiError, ChatRequest, Delta, DeltaFn, Final, MAX_OUTPUT_TOKENS, ModelInfo, Provider, ProviderId, Usage, for_each_sse, post_with_retry, tool_result_text};
use crate::{ai::settings::Effort, secrets_file::Secret};

pub const BASE_URL: &str = "https://generativelanguage.googleapis.com";

/// Curated models; the first is the default. USD per million tokens; where a
/// published price rises shortly, the higher one is used so the cap errs safe.
pub const MODELS: &[ModelInfo] = &[
    ModelInfo { id: "gemini-3.8-flash", label: "Gemini 3.8 Flash", input_usd_per_mtok: 1.50, output_usd_per_mtok: 7.50, cache_read_usd_per_mtok: Some(0.15) },
    ModelInfo { id: "gemini-4-carbon", label: "Gemini 4 Carbon", input_usd_per_mtok: 4.0, output_usd_per_mtok: 20.0, cache_read_usd_per_mtok: Some(0.20) },
    ModelInfo { id: "gemini-3.5-flash-lite", label: "Gemini 3.5 Flash-Lite", input_usd_per_mtok: 0.30, output_usd_per_mtok: 2.50, cache_read_usd_per_mtok: Some(0.03) },
];

/// JSON Schema (strict style) → Gemini's OpenAPI-subset `parameters`:
/// no `additionalProperties`; `["T", "null"]` / `anyOf [.., null]` → `nullable`; upper-case types.
pub fn to_gemini_schema(s: &Value) -> Value {
    let Some(o) = s.as_object() else { return s.clone() };
    if let Some(any) = o.get("anyOf").and_then(Value::as_array) {
        let non_null: Vec<&Value> = any.iter().filter(|x| x["type"] != "null").collect();
        if non_null.len() == 1 {
            let mut inner = to_gemini_schema(non_null[0]);
            if non_null.len() < any.len() {
                inner["nullable"] = json!(true);
            }
            if let Some(d) = o.get("description") {
                inner["description"] = d.clone();
            }
            return inner;
        }
    }
    let mut out = Map::new();
    for (k, v) in o {
        match k.as_str() {
            "additionalProperties" | "anyOf" => {}
            "type" => match v {
                Value::Array(ts) => {
                    if let Some(t) = ts.iter().find(|t| *t != "null").and_then(Value::as_str) {
                        out.insert("type".into(), json!(t.to_uppercase()));
                    }
                    if ts.iter().any(|t| t == "null") {
                        out.insert("nullable".into(), json!(true));
                    }
                }
                Value::String(t) => {
                    out.insert("type".into(), json!(t.to_uppercase()));
                }
                _ => {}
            },
            "properties" => {
                let props: Map<String, Value> = v.as_object().into_iter().flatten().map(|(pk, pv)| (pk.clone(), to_gemini_schema(pv))).collect();
                out.insert(k.clone(), Value::Object(props));
            }
            "items" => {
                out.insert(k.clone(), to_gemini_schema(v));
            }
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    // Gemini rejects an empty `properties` object on OBJECT parameters.
    if out.get("properties").and_then(Value::as_object).is_some_and(Map::is_empty) {
        out.remove("properties");
        out.remove("required");
    }
    Value::Object(out)
}

fn signature(b: &Value) -> Option<&Value> {
    b["x_provider"]["gemini"].get("thoughtSignature")
}

/// Canonical conversation → Gemini `contents`.
pub fn to_contents(canonical: &[Value]) -> Vec<Value> {
    let mut names: HashMap<String, String> = HashMap::new();
    for m in canonical {
        for b in m["content"].as_array().into_iter().flatten() {
            if b["type"] == "tool_use"
                && let (Some(id), Some(n)) = (b["id"].as_str(), b["name"].as_str())
            {
                names.insert(id.to_string(), n.to_string());
            }
        }
    }
    let mut out = Vec::new();
    for m in canonical {
        let assistant = m["role"] == "assistant";
        let mut parts = Vec::new();
        for b in m["content"].as_array().into_iter().flatten() {
            let mut part = match b["type"].as_str() {
                Some("text") => {
                    let t = b["text"].as_str().unwrap_or_default();
                    if t.is_empty() && signature(b).is_none() {
                        continue;
                    }
                    json!({"text": t})
                }
                Some("tool_use") if assistant => {
                    let mut fc = json!({"name": b["name"], "args": super::strip_extras(&b["input"])});
                    if let Some(id) = b["id"].as_str().filter(|i| !i.starts_with("gc_")) {
                        fc["id"] = json!(id);
                    }
                    json!({"functionCall": fc})
                }
                Some("tool_result") => {
                    let id = b["tool_use_id"].as_str().unwrap_or_default();
                    let text = tool_result_text(&b["content"]);
                    let response = if b["is_error"] == true {
                        json!({"error": text})
                    } else {
                        match serde_json::from_str::<Value>(&text) {
                            Ok(v @ Value::Object(_)) => v,
                            _ => json!({"result": text}),
                        }
                    };
                    let mut fr = json!({"name": names.get(id).cloned().unwrap_or_default(), "response": response});
                    if !id.starts_with("gc_") {
                        fr["id"] = json!(id);
                    }
                    json!({"functionResponse": fr})
                }
                _ => continue,
            };
            if assistant && let Some(sig) = signature(b) {
                part["thoughtSignature"] = sig.clone();
            }
            parts.push(part);
        }
        if !parts.is_empty() {
            out.push(json!({"role": if assistant { "model" } else { "user" }, "parts": parts}));
        }
    }
    out
}

fn thinking_level(model: &str, e: Effort) -> Option<&'static str> {
    // thinkingLevel is for Gemini 3 and later; older models reject it.
    let m = model.trim_start_matches("models/");
    (m.starts_with("gemini-3") || m.starts_with("gemini-4")).then_some(match e {
        Effort::Low => "LOW",
        Effort::Medium => "MEDIUM",
        Effort::High => "HIGH",
    })
}

pub fn build_body(r: &ChatRequest<'_>) -> Value {
    let decls: Vec<Value> = r
        .tools
        .iter()
        .map(|t| json!({"name": t.name, "description": t.description, "parameters": to_gemini_schema(&t.schema)}))
        .collect();
    let mut gen_cfg = json!({"maxOutputTokens": MAX_OUTPUT_TOKENS});
    if let Some(l) = thinking_level(r.model, r.effort) {
        gen_cfg["thinkingConfig"] = json!({"thinkingLevel": l});
    }
    json!({
        "systemInstruction": {"parts": [{"text": r.system}]},
        "contents": to_contents(r.messages),
        "tools": [{"functionDeclarations": decls}],
        "toolConfig": {"functionCallingConfig": {"mode": "AUTO"}},
        "generationConfig": gen_cfg,
    })
}

#[derive(Default)]
pub struct Accumulator {
    blocks: Vec<Value>,
    finish: Option<String>,
    calls: usize,
    fin: Final,
}

impl Accumulator {
    pub fn new(model: &str) -> Self {
        Self { fin: Final { model: model.to_string(), ..Default::default() }, ..Default::default() }
    }

    pub fn apply(&mut self, data: &str) -> Result<Vec<Delta>, ApiError> {
        let v: Value = serde_json::from_str(data).map_err(|_| ApiError::Unavailable("malformed stream".into()))?;
        if let Some(e) = v.get("error") {
            let msg = e["message"].as_str().unwrap_or("stream error").to_string();
            return Err(match e["code"].as_u64() {
                Some(429) => ApiError::RateLimited,
                Some(401 | 403) => ApiError::Unauthorized,
                Some(c) if c >= 500 => ApiError::Unavailable(msg),
                _ => ApiError::BadRequest(msg),
            });
        }
        if let Some(m) = v["modelVersion"].as_str() {
            self.fin.model = m.to_string();
        }
        if let Some(u) = v.get("usageMetadata").filter(|u| u.is_object()) {
            let g = |k: &str| u[k].as_u64().unwrap_or(0);
            let cached = g("cachedContentTokenCount");
            self.fin.usage = Usage {
                input_tokens: (g("promptTokenCount") + g("toolUsePromptTokenCount")).saturating_sub(cached),
                output_tokens: g("candidatesTokenCount") + g("thoughtsTokenCount"),
                cache_read_input_tokens: cached,
                cache_creation_input_tokens: 0,
            };
        }
        if v["promptFeedback"]["blockReason"].is_string() {
            self.finish = Some("SAFETY".into());
        }
        let mut out = Vec::new();
        let Some(c) = v["candidates"].get(0) else { return Ok(out) };
        for p in c["content"]["parts"].as_array().into_iter().flatten() {
            let sig = p.get("thoughtSignature").cloned();
            let extras = |b: &mut Value| {
                if let Some(s) = &sig {
                    b["x_provider"] = json!({"gemini": {"thoughtSignature": s}});
                }
            };
            if p["thought"] == true {
                continue; // thought summaries are not part of the answer
            }
            if let Some(fc) = p.get("functionCall") {
                let id = fc["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("gc_{}", self.calls));
                self.calls += 1;
                let args = if fc["args"].is_object() { fc["args"].clone() } else { json!({}) };
                let mut b = json!({"type": "tool_use", "id": id, "name": fc["name"], "input": args});
                extras(&mut b);
                out.push(Delta::ToolStart { id: id.clone(), name: fc["name"].as_str().unwrap_or_default().to_string() });
                self.blocks.push(b);
            } else if let Some(t) = p["text"].as_str() {
                let mergeable = sig.is_none()
                    && self.blocks.last().is_some_and(|l| l["type"] == "text" && l.get("x_provider").is_none());
                if mergeable {
                    let last = self.blocks.last_mut().expect("checked");
                    let cur = last["text"].as_str().unwrap_or_default().to_string();
                    last["text"] = json!(cur + t);
                } else {
                    let mut b = json!({"type": "text", "text": t});
                    extras(&mut b);
                    self.blocks.push(b);
                }
                if !t.is_empty() {
                    out.push(Delta::Text(t.to_string()));
                }
            }
        }
        if let Some(f) = c["finishReason"].as_str() {
            self.finish = Some(f.to_string());
        }
        Ok(out)
    }

    pub fn finish(mut self) -> Result<Final, ApiError> {
        let Some(f) = self.finish.clone() else { return Err(ApiError::Unavailable("the stream ended early".into())) };
        self.fin.stop_reason = Some(
            match f.as_str() {
                "MAX_TOKENS" => "max_tokens",
                "SAFETY" | "PROHIBITED_CONTENT" | "BLOCKLIST" | "SPII" | "RECITATION" | "IMAGE_SAFETY" => "refusal",
                "MALFORMED_FUNCTION_CALL" | "UNEXPECTED_TOOL_CALL" | "MISSING_THOUGHT_SIGNATURE" | "MALFORMED_RESPONSE" => {
                    return Err(ApiError::Unavailable(format!("Gemini finished with {f}")));
                }
                _ if self.calls > 0 => "tool_use",
                _ => "end_turn",
            }
            .to_string(),
        );
        self.fin.content = self.blocks;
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
        ProviderId::Gemini
    }
    fn send<'a>(&'a self, key: Option<&'a Secret>, req: &'a ChatRequest<'a>, on_delta: DeltaFn<'a>) -> BoxFuture<'a, Result<Final, ApiError>> {
        Box::pin(async move {
            let key = key.ok_or(ApiError::Unauthorized)?;
            let http = super::client_for(ProviderId::Gemini)?;
            let model = req.model.trim_start_matches("models/");
            let url = format!("{}/v1beta/models/{model}:streamGenerateContent?alt=sse", self.base);
            let headers = [("x-goog-api-key", crate::secrets_file::sensitive_header(key.expose_secret()).ok_or(ApiError::Unauthorized)?)];
            let resp = post_with_retry(&http, &url, &headers, &build_body(req), ProviderId::Gemini).await?;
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
    fn schema_conversion() {
        let s = json!({"type": "object", "additionalProperties": false, "required": ["a", "b", "c"], "properties": {
            "a": {"type": ["integer", "null"], "description": "x"},
            "b": {"anyOf": [{"type": "string", "enum": ["ac", "dc"]}, {"type": "null"}], "description": "kind"},
            "c": {"type": "array", "items": {"type": "integer"}},
        }});
        let g = to_gemini_schema(&s);
        assert_eq!(g["type"], "OBJECT");
        assert!(g.get("additionalProperties").is_none());
        assert_eq!(g["properties"]["a"], json!({"type": "INTEGER", "nullable": true, "description": "x"}));
        assert_eq!(g["properties"]["b"], json!({"type": "STRING", "enum": ["ac", "dc"], "nullable": true, "description": "kind"}));
        assert_eq!(g["properties"]["c"]["items"]["type"], "INTEGER");
        assert_eq!(to_gemini_schema(&json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false})), json!({"type": "OBJECT"}));
    }

    #[test]
    fn contents_keep_signatures_and_order() {
        let canonical = vec![
            json!({"role": "user", "content": [{"type": "text", "text": "hi"}]}),
            json!({"role": "assistant", "content": [
                {"type": "thinking", "thinking": "", "signature": "anthropic"},
                {"type": "tool_use", "id": "fc1", "name": "list_cars", "input": {}, "x_provider": {"gemini": {"thoughtSignature": "SIG"}}},
                {"type": "tool_use", "id": "fc2", "name": "list_geofences", "input": {}},
            ]}),
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "fc1", "content": "{\"cars\":[]}"},
                {"type": "tool_result", "tool_use_id": "fc2", "content": "boom", "is_error": true},
            ]}),
        ];
        let c = to_contents(&canonical);
        assert_eq!(c[0], json!({"role": "user", "parts": [{"text": "hi"}]}));
        assert_eq!(c[1]["role"], "model");
        assert_eq!(c[1]["parts"][0], json!({"functionCall": {"name": "list_cars", "args": {}, "id": "fc1"}, "thoughtSignature": "SIG"}));
        assert!(c[1]["parts"][1].get("thoughtSignature").is_none());
        assert_eq!(c[2]["parts"][0]["functionResponse"], json!({"name": "list_cars", "response": {"cars": []}, "id": "fc1"}));
        assert_eq!(c[2]["parts"][1]["functionResponse"]["response"], json!({"error": "boom"}));
        assert!(!c.iter().any(|x| x.to_string().contains("anthropic")));
    }

    #[test]
    fn body_and_stream() {
        let tools = vec![ToolSpec { name: "list_cars", description: "d", schema: json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false}) }];
        let msgs = vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})];
        let r = ChatRequest { model: "gemini-3.8-flash", effort: Effort::Medium, system: "S", tools: &tools, messages: &msgs };
        let b = build_body(&r);
        assert_eq!(b["systemInstruction"]["parts"][0]["text"], "S");
        assert_eq!(b["toolConfig"]["functionCallingConfig"]["mode"], "AUTO");
        assert_eq!(b["generationConfig"]["thinkingConfig"]["thinkingLevel"], "MEDIUM");
        assert_eq!(b["tools"][0]["functionDeclarations"][0]["name"], "list_cars");

        let mut a = Accumulator::new("gemini-3.8-flash");
        let chunks = [
            json!({"candidates": [{"content": {"role": "model", "parts": [{"text": "Let me "}]}}]}),
            json!({"candidates": [{"content": {"role": "model", "parts": [{"text": "check."}]}}]}),
            json!({"candidates": [{"content": {"role": "model", "parts": [
                {"functionCall": {"name": "search_drives", "args": {"limit": 3}, "id": "fc_a"}, "thoughtSignature": "SIG1"},
                {"functionCall": {"name": "list_cars", "args": {}, "id": "fc_b"}}]}, "finishReason": "STOP"}],
             "usageMetadata": {"promptTokenCount": 1000, "cachedContentTokenCount": 600, "candidatesTokenCount": 40, "thoughtsTokenCount": 10}}),
        ];
        let mut deltas = vec![];
        for c in chunks {
            deltas.extend(a.apply(&c.to_string()).unwrap());
        }
        let f = a.finish().unwrap();
        assert_eq!(deltas[0], Delta::Text("Let me ".into()));
        assert_eq!(f.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(f.content[0], json!({"type": "text", "text": "Let me check."}));
        assert_eq!(f.content[1]["x_provider"]["gemini"]["thoughtSignature"], "SIG1");
        assert_eq!(f.content[1]["input"], json!({"limit": 3}));
        assert_eq!(f.content[2]["id"], "fc_b");
        assert_eq!((f.usage.input_tokens, f.usage.cache_read_input_tokens, f.usage.output_tokens), (400, 600, 50));
        let cost = f.cost_usd(ProviderId::Gemini).unwrap();
        assert!((cost - (400.0 * 1.5 + 600.0 * 0.15 + 50.0 * 7.5) / 1e6).abs() < 1e-12);

        let mut a = Accumulator::new("gemini-3.8-flash");
        a.apply(&json!({"candidates": [{"finishReason": "SAFETY"}]}).to_string()).unwrap();
        assert_eq!(a.finish().unwrap().stop_reason.as_deref(), Some("refusal"));
        let mut a = Accumulator::new("gemini-3.8-flash");
        assert_eq!(a.apply(r#"{"error":{"code":429,"message":"quota","status":"RESOURCE_EXHAUSTED"}}"#).unwrap_err(), ApiError::RateLimited);
    }
}
