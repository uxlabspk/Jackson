//! Minimal chat client: streaming completions with tool calls, health, props.
//! Talks to llama-server, or to Gemini's OpenAI-compatible endpoint when the user selects it.

use crate::settings::Settings;
use anyhow::{anyhow, bail, Result};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
    /// Provider data that must be sent back with the call (Gemini thought signatures).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_content: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Stats {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub tokens_per_second: f64,
    pub elapsed_ms: u64,
    pub ttft_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Completion {
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: String,
    pub stats: Stats,
    pub cancelled: bool,
}

pub enum StreamEvent<'a> {
    Content(&'a str),
    Reasoning(&'a str),
}

fn auth(req: reqwest::RequestBuilder, s: &Settings) -> reqwest::RequestBuilder {
    if s.api_key.trim().is_empty() {
        req
    } else {
        req.bearer_auth(s.api_key.trim())
    }
}

/// Gemini thinks before answering and those tokens count towards max_tokens, so leave room for them.
const GEMINI_THINKING_HEADROOM: u32 = 8192;

/// Models usable for chat, from the user's Gemini account.
pub async fn gemini_models(http: &reqwest::Client, base: &str, key: &str) -> Result<Vec<String>> {
    if key.trim().is_empty() {
        bail!("enter a Gemini API key first");
    }
    let r = http
        .get(format!("{}/models", base.trim_end_matches('/')))
        .bearer_auth(key.trim())
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| anyhow!("cannot reach Gemini: {e}"))?;
    let code = r.status();
    let text = r.text().await.unwrap_or_default();
    if !code.is_success() {
        bail!("Gemini error {code}: {}", error_text(&text));
    }
    let v: Value = serde_json::from_str(&text)?;
    let mut ids: Vec<String> = v["data"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| m["id"].as_str()).filter_map(chat_model_id).collect())
        .unwrap_or_default();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// Strip the `models/` prefix and drop models that don't do text chat.
fn chat_model_id(id: &str) -> Option<String> {
    const NOT_CHAT: &[&str] = &["embedding", "image", "tts", "audio", "live", "transcribe", "robotics", "banana", "omni", "decision", "computer-use"];
    let id = id.trim_start_matches("models/");
    (id.starts_with("gemini-") && !NOT_CHAT.iter().any(|w| id.contains(w))).then(|| id.to_string())
}

/// The message from an error body: `{"error":{"message"}}`, or Gemini's `[{"error":…}]`, else the raw text.
fn error_text(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let v = v.get(0).unwrap_or(&v);
    v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or(body).chars().take(400).collect()
}

/// Gemini 3+ rejects a tool-call turn whose first call has no thought signature. Calls Jackson
/// synthesizes (saved code blocks, text tool calls) have none, so use Google's documented placeholder.
fn sign_tool_calls(messages: &[Value]) -> Vec<Value> {
    let mut out = messages.to_vec();
    for m in &mut out {
        if let Some(first) = m.pointer_mut("/tool_calls/0") {
            if first.pointer("/extra_content/google/thought_signature").is_none() {
                first["extra_content"] = json!({"google": {"thought_signature": "skip_thought_signature_validator"}});
            }
        }
    }
    out
}

/// Gemini rejects unknown fields, so only parameters it supports are sent.
fn gemini_body(s: &Settings, messages: &[Value], tools: &[Value], max_tokens: u32) -> Value {
    let mut body = json!({
        "model": s.gemini_model.trim().trim_start_matches("models/"),
        "messages": sign_tool_calls(messages),
        "stream": true,
        "temperature": s.temperature,
        "top_p": s.top_p,
        "max_tokens": max_tokens.saturating_add(GEMINI_THINKING_HEADROOM),
        "stream_options": { "include_usage": true },
        "reasoning_effort": if s.thinking { "high" } else { "low" },
    });
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools.to_vec());
        body["tool_choice"] = json!("auto");
    }
    body
}

pub async fn health(http: &reqwest::Client, s: &Settings) -> Result<()> {
    if s.is_gemini() {
        // Polled every few seconds: check the configuration only, never call the cloud from here.
        if s.gemini_api_key.trim().is_empty() {
            bail!("Gemini API key is missing. Add it in Settings.");
        }
        if s.gemini_model.trim().is_empty() {
            bail!("Choose a Gemini model in Settings.");
        }
        return Ok(());
    }
    let r = auth(http.get(format!("{}/health", s.base_url())), s)
        .timeout(Duration::from_secs(3))
        .send()
        .await?;
    if r.status().is_success() {
        Ok(())
    } else {
        let code = r.status();
        let body = r.text().await.unwrap_or_default();
        bail!("server returned {code}: {}", body.chars().take(200).collect::<String>())
    }
}

/// Server metadata: model, context size, build. Uses /props (llama.cpp) and /v1/models.
pub async fn info(http: &reqwest::Client, s: &Settings) -> Result<Value> {
    if s.is_gemini() {
        return Ok(json!({"n_ctx": s.context_tokens(), "models": [s.gemini_model.trim()], "modalities": {"vision": true}}));
    }
    let mut out = json!({});
    if let Ok(r) = auth(http.get(format!("{}/props", s.base_url())), s)
        .timeout(Duration::from_secs(3))
        .send()
        .await
    {
        if let Ok(v) = r.json::<Value>().await {
            out["n_ctx"] = v
                .pointer("/default_generation_settings/n_ctx")
                .cloned()
                .or_else(|| v.get("n_ctx").cloned())
                .unwrap_or(Value::Null);
            out["model_path"] = v.get("model_path").cloned().unwrap_or(Value::Null);
            out["build_info"] = v.get("build_info").cloned().unwrap_or(Value::Null);
            out["modalities"] = v.get("modalities").cloned().unwrap_or(Value::Null);
        }
    }
    if let Ok(r) = auth(http.get(format!("{}/v1/models", s.base_url())), s)
        .timeout(Duration::from_secs(3))
        .send()
        .await
    {
        if let Ok(v) = r.json::<Value>().await {
            let ids: Vec<Value> = v
                .get("data")
                .and_then(|d| d.as_array())
                .map(|a| a.iter().filter_map(|m| m.get("id").cloned()).collect())
                .unwrap_or_default();
            out["models"] = Value::Array(ids);
        }
    }
    Ok(out)
}

/// Stream a chat completion. `on_event` receives text deltas as they arrive.
pub async fn chat_stream(
    http: &reqwest::Client,
    s: &Settings,
    messages: &[Value],
    tools: &[Value],
    max_tokens: Option<u32>,
    cancel: Arc<AtomicBool>,
    mut on_event: impl FnMut(StreamEvent<'_>),
) -> Result<Completion> {
    let gemini = s.is_gemini();
    let name = if gemini { "Gemini" } else { "llama-server" };
    if gemini {
        health(http, s).await?;
    }
    let mut body = json!({
        "model": "jackson",
        "messages": messages,
        "stream": true,
        "temperature": s.temperature,
        "top_p": s.top_p,
        "top_k": s.top_k,
        "repeat_penalty": s.repeat_penalty,
        "max_tokens": max_tokens.unwrap_or(s.max_tokens),
        "stream_options": { "include_usage": true },
        "chat_template_kwargs": { "enable_thinking": s.thinking },
    });
    if s.seed >= 0 {
        body["seed"] = json!(s.seed);
    }
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools.to_vec());
        body["tool_choice"] = json!("auto");
        body["parse_tool_calls"] = json!(true);
    }

    let req = if gemini {
        body = gemini_body(s, messages, tools, max_tokens.unwrap_or(s.max_tokens));
        http.post(format!("{}/chat/completions", s.gemini_url.trim_end_matches('/'))).bearer_auth(s.gemini_api_key.trim())
    } else {
        auth(http.post(format!("{}/v1/chat/completions", s.base_url())), s)
    };

    let started = Instant::now();
    let resp = req
        .json(&body)
        .send()
        .await
        .map_err(|e| anyhow!("cannot reach {name} at {}: {e}", if gemini { s.gemini_url.clone() } else { s.base_url() }))?;
    if !resp.status().is_success() {
        let code = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if gemini {
            bail!("Gemini error {code}: {}", error_text(&text));
        }
        bail!("llama-server error {code}: {}", text.chars().take(400).collect::<String>());
    }

    let mut out = Completion::default();
    let mut partial: Vec<ToolCall> = Vec::new();
    let mut buf: Vec<u8> = Vec::new();
    let mut stream = resp.bytes_stream();
    let mut first_token: Option<Instant> = None;

    'outer: while let Some(chunk) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            out.cancelled = true;
            break;
        }
        let chunk = chunk.map_err(|e| anyhow!("stream interrupted: {e}"))?;
        buf.extend_from_slice(&chunk);
        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            let Some(data) = line.strip_prefix("data:") else { continue };
            let data = data.trim();
            if data == "[DONE]" {
                break 'outer;
            }
            let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
            if let Some(err) = v.get("error") {
                bail!("{name}: {}", err.get("message").and_then(|m| m.as_str()).unwrap_or("unknown error"));
            }
            if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
                out.stats.prompt_tokens = u["prompt_tokens"].as_u64().unwrap_or(0);
                out.stats.completion_tokens = u["completion_tokens"].as_u64().unwrap_or(0);
            }
            if let Some(t) = v.get("timings") {
                if let Some(tps) = t["predicted_per_second"].as_f64() {
                    out.stats.tokens_per_second = tps;
                }
            }
            let Some(choice) = v.get("choices").and_then(|c| c.get(0)) else { continue };
            if let Some(fr) = choice.get("finish_reason").and_then(|f| f.as_str()) {
                out.finish_reason = fr.to_string();
            }
            let delta = &choice["delta"];
            if let Some(r) = delta.get("reasoning_content").and_then(|c| c.as_str()) {
                if !r.is_empty() {
                    first_token.get_or_insert_with(Instant::now);
                    out.reasoning.push_str(r);
                    on_event(StreamEvent::Reasoning(r));
                }
            }
            if let Some(c) = delta.get("content").and_then(|c| c.as_str()) {
                if !c.is_empty() {
                    first_token.get_or_insert_with(Instant::now);
                    out.content.push_str(c);
                    on_event(StreamEvent::Content(c));
                }
            }
            if let Some(tcs) = delta.get("tool_calls").and_then(|t| t.as_array()) {
                first_token.get_or_insert_with(Instant::now);
                for tc in tcs {
                    let mut idx = tc.get("index").and_then(|i| i.as_u64()).unwrap_or(partial.len() as u64) as usize;
                    // Gemini can send parallel calls that all claim the same index: a new id is a new call.
                    if gemini {
                        if let Some(id) = tc.get("id").and_then(|i| i.as_str()).filter(|i| !i.is_empty()) {
                            if partial.get(idx).is_some_and(|p| !p.id.is_empty() && p.id != id) {
                                idx = partial.iter().position(|p| p.id == id).unwrap_or(partial.len());
                            }
                        }
                    }
                    while partial.len() <= idx {
                        partial.push(ToolCall::default());
                    }
                    let p = &mut partial[idx];
                    if let Some(id) = tc.get("id").and_then(|i| i.as_str()) {
                        if !id.is_empty() {
                            p.id = id.to_string();
                        }
                    }
                    if let Some(x) = tc.get("extra_content").filter(|x| !x.is_null()) {
                        p.extra_content = Some(x.clone());
                    }
                    if let Some(f) = tc.get("function") {
                        if let Some(n) = f.get("name").and_then(|n| n.as_str()) {
                            p.name.push_str(n);
                        }
                        if let Some(a) = f.get("arguments").and_then(|a| a.as_str()) {
                            p.arguments.push_str(a);
                        }
                    }
                }
            }
        }
    }

    out.tool_calls = partial
        .into_iter()
        .filter(|t| !t.name.is_empty())
        .enumerate()
        .map(|(i, mut t)| {
            if t.id.is_empty() {
                t.id = format!("call_{i}_{}", &crate::db::new_id()[..8]);
            }
            t
        })
        .collect();
    out.stats.elapsed_ms = started.elapsed().as_millis() as u64;
    out.stats.ttft_ms = first_token.map(|f| (f - started).as_millis() as u64).unwrap_or(0);
    if out.stats.tokens_per_second == 0.0 && out.stats.completion_tokens > 0 {
        let gen_ms = out.stats.elapsed_ms.saturating_sub(out.stats.ttft_ms).max(1);
        out.stats.tokens_per_second = out.stats.completion_tokens as f64 * 1000.0 / gen_ms as f64;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemini_body_has_only_supported_fields() {
        let s = Settings { provider: "gemini".into(), gemini_model: "models/gemini-x".into(), ..Settings::default() };
        let b = gemini_body(&s, &[json!({"role": "user", "content": "hi"})], &[], 64);
        assert_eq!(b["model"], "gemini-x");
        assert_eq!(b["max_tokens"], 64 + GEMINI_THINKING_HEADROOM);
        for k in ["top_k", "repeat_penalty", "chat_template_kwargs", "parse_tool_calls", "seed", "tools"] {
            assert!(b.get(k).is_none(), "{k}");
        }
    }

    #[test]
    fn gemini_model_list_keeps_chat_models() {
        assert_eq!(chat_model_id("models/gemini-flash-latest").as_deref(), Some("gemini-flash-latest"));
        for id in ["models/gemini-embedding-001", "models/gemini-4-live", "models/gemini-3-pro-image", "models/gemma-3-4b"] {
            assert!(chat_model_id(id).is_none(), "{id}");
        }
    }

    #[test]
    fn reads_gemini_error_bodies() {
        assert_eq!(error_text(r#"[{"error":{"message":"bad key"}}]"#), "bad key");
        assert_eq!(error_text(r#"{"error":{"message":"quota"}}"#), "quota");
        assert_eq!(error_text("oops"), "oops");
    }
}
