//! The agent loop: LLM → tool calls → tool results → LLM, bounded and cancellable.
//! Independent of Tauri so it can be unit-tested.

use crate::db::{self, Db, Message};
use crate::llm::{self, StreamEvent, ToolCall};
use crate::office::{self, Kind};
use crate::prompts;
use crate::settings::Settings;
use crate::tools::{self, local::score, ApproveFn, Source, ToolCtx, ToolSpec};
use crate::mcp::{McpManager, McpServerConfig, McpTool};
use crate::skills::Skill;
use anyhow::Result;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const MAX_ROUNDS: usize = 4;
pub const MAX_CALLS_PER_ROUND: usize = 3;
pub const MAX_TOOLS_OFFERED: usize = 6;

pub enum LoopEvent<'a> {
    Delta(&'a str),
    Reasoning(&'a str),
    ToolCall { id: &'a str, name: &'a str, args: &'a Value },
    ToolResult { id: &'a str, name: &'a str, ok: bool, output: &'a str },
    /// Discard text streamed so far (the round is being retried).
    Reset,
    /// A message produced mid-loop (assistant tool-call turn or tool result) for persistence.
    Step(Message),
}

#[derive(Default, Debug)]
pub struct LoopOutput {
    pub content: String,
    pub reasoning: String,
    pub stats: llm::Stats,
    pub cancelled: bool,
    pub tools_used: Vec<String>,
}

/// Separate inline `<think>…</think>` blocks (when the server does not split reasoning).
pub fn split_think(content: &str, reasoning: &str) -> (String, String) {
    let mut r = reasoning.to_string();
    let mut c = content.to_string();
    if let Some(end) = c.find("</think>") {
        let before = &c[..end];
        let inner = before.find("<think>").map(|s| &before[s + 7..]).unwrap_or(before);
        r.push_str(inner.trim());
        c = c[end + 8..].to_string();
    } else if let Some(start) = c.find("<think>") {
        // unterminated think block: everything after it is reasoning
        r.push_str(c[start + 7..].trim());
        c = c[..start].to_string();
    }
    (c.trim().to_string(), r)
}

/// Some small models print a tool call as text instead of using native tool calls.
/// Opening of the code block that the handshake's content round starts with.
pub fn prefill_for(path: &str) -> String {
    let ext = path.rsplit('.').next().unwrap_or("");
    format!("```{ext} {path}\n")
}

/// XML-style tool calls some models write as text:
/// `<function name="x"><param name="k">v</param></function>` or `<function=x><parameter=k>v</parameter></function>`.
fn parse_xml_tool_call(text: &str) -> Option<(String, serde_json::Map<String, Value>, usize, usize)> {
    let start = text.find("<function")?;
    let rest = &text[start..];
    let head_end = rest.find('>')?;
    let head = &rest[9..head_end];
    let name = head.trim_start_matches([' ', '=']).trim_start_matches("name=").trim().trim_matches(['"', '\'']).trim().to_string();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    let close = rest.find("</function>").map(|e| e + 11).unwrap_or(rest.len());
    let body = &rest[head_end + 1..close.min(rest.len())];
    let mut args = serde_json::Map::new();
    let mut b = body;
    while let Some(ps) = b.find("<param") {
        let after = &b[ps..];
        let Some(he) = after.find('>') else { break };
        let h = &after[..he];
        let key = h
            .trim_start_matches("<parameter")
            .trim_start_matches("<param")
            .trim_start_matches([' ', '='])
            .trim_start_matches("name=")
            .trim()
            .trim_matches(['"', '\''])
            .to_string();
        let val_start = &after[he + 1..];
        let ve = val_start.find("</param").unwrap_or(val_start.len());
        let raw = val_start[..ve].trim();
        let v = serde_json::from_str::<Value>(raw).ok().filter(|v| !v.is_string()).unwrap_or(json!(raw));
        if !key.is_empty() {
            args.insert(key, v);
        }
        b = &val_start[ve.min(val_start.len())..];
        if let Some(n) = b.find('>') { b = &b[n + 1..]; } else { break }
    }
    Some((name, args, start, start + close))
}

/// Remove unparsed tool-call markup (`<tool_call>…</tool_call>`, `<function …>…</function>`) from prose.
pub fn strip_tool_markup(content: &str) -> String {
    let mut c = content.to_string();
    for _ in 0..8 {
        if let (Some(s), Some(e)) = (c.find("<tool_call>"), c.find("</tool_call>")) {
            if e > s {
                c.replace_range(s..e + 12, "");
                continue;
            }
        }
        if let Some((_, _, s, e)) = parse_xml_tool_call(&c) {
            c.replace_range(s..e, "");
            continue;
        }
        break;
    }
    c.trim().to_string()
}

pub fn parse_text_tool_call(content: &str, offered: &[ToolSpec]) -> Option<ToolCall> {
    let trimmed = content.trim();
    if !trimmed.contains("<tool_call>") {
        if let Some((name, args, _, _)) = parse_xml_tool_call(trimmed) {
            if offered.iter().any(|t| t.name == name) {
                return Some(ToolCall { id: format!("call_txt_{}", &db::new_id()[..8]), name, arguments: Value::Object(args).to_string(), ..Default::default() });
            }
        }
    }
    let candidate: Option<&str> = if let (Some(s), Some(e)) = (trimmed.find("<tool_call>"), trimmed.find("</tool_call>")) {
        (e > s).then(|| &trimmed[s + 11..e])
    } else {
        let body = trimmed
            .trim_start_matches("```json")
            .trim_start_matches("```")
            .trim_end_matches("```")
            .trim();
        (body.starts_with('{') && body.ends_with('}')).then_some(body)
    };
    let v: Value = serde_json::from_str(candidate?.trim()).ok()?;
    let name = v
        .get("name")
        .or_else(|| v.pointer("/function/name"))
        .or_else(|| v.get("tool"))
        .and_then(|n| n.as_str())?;
    if !offered.iter().any(|t| t.name == name) {
        return None;
    }
    let args = v
        .get("arguments")
        .or_else(|| v.get("parameters"))
        .or_else(|| v.get("args"))
        .or_else(|| v.pointer("/function/arguments"))
        .cloned()
        .unwrap_or(json!({}));
    let arguments = match args {
        Value::String(s) => s,
        other => other.to_string(),
    };
    Some(ToolCall {
        id: format!("call_txt_{}", &db::new_id()[..8]),
        name: name.to_string(),
        arguments,
        ..Default::default()
    })
}

/// Lenient argument parsing: empty → {}, garbage around a JSON object is stripped.
pub fn parse_args(raw: &str) -> Value {
    let raw = raw.trim();
    if raw.is_empty() {
        return json!({});
    }
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        return match v {
            Value::String(s) => parse_args(&s),
            v => v,
        };
    }
    if let (Some(s), Some(e)) = (raw.find('{'), raw.rfind('}')) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw[s..=e]) {
            return v;
        }
    }
    json!({})
}

fn tool_calls_json(calls: &[ToolCall]) -> Value {
    Value::Array(
        calls
            .iter()
            .map(|c| {
                let mut v = json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments}});
                if let Some(x) = &c.extra_content {
                    v["extra_content"] = x.clone();
                }
                v
            })
            .collect(),
    )
}

/// Optional context for tools beyond the basics.
#[derive(Default)]
pub struct AgentExt<'a> {
    pub conversation_id: Option<&'a str>,
    pub mcp: Option<&'a McpManager>,
    pub approve: Option<&'a ApproveFn>,
    pub browser: Option<&'a crate::browser::BrowserFn>,
    /// Override tool rounds (coding needs more: write files, test, fix).
    pub max_rounds: Option<usize>,
    /// Override reply token limit (files are long).
    pub max_tokens: Option<u32>,
    /// Save fenced blocks like ```html index.html as workspace files (coding mode).
    pub file_blocks: bool,
    /// The user asked for this kind of office file: don't end the turn without one.
    pub office: Option<Kind>,
}

/// llama-server rejected the model's tool call because the arguments weren't valid JSON.
pub fn is_tool_json_error(e: &anyhow::Error) -> bool {
    let m = e.to_string();
    m.contains("Failed to parse tool call") || (m.contains("parse_error") && m.contains("tool"))
}

pub const CODING_ROUNDS: usize = 14;

/// Replace long string arguments (file contents) in a tool call with a placeholder before it
/// goes into the conversation history, so an 8k context isn't eaten by code already on disk.
pub fn compact_args(arguments: &str) -> String {
    compact_args_for("", arguments)
}

/// Like `compact_args`, but file writes are always compacted (the file is on disk).
pub fn compact_args_for(tool: &str, arguments: &str) -> String {
    let file_write = matches!(tool, "ws_write_file" | "save_file");
    if file_write {
        if let Ok(Value::Object(mut o)) = serde_json::from_str::<Value>(arguments) {
            if let Some(t) = o.get("content").and_then(|c| c.as_str()) {
                let n = t.chars().count();
                if n > 100 {
                    o.insert("content".into(), json!(format!("[{n} chars, saved; use ws_read_file to see it]")));
                    return Value::Object(o).to_string();
                }
            }
        }
    }
    if arguments.len() <= 1200 {
        return arguments.to_string();
    }
    match serde_json::from_str::<Value>(arguments) {
        Ok(Value::Object(mut o)) => {
            for (_, v) in o.iter_mut() {
                if let Some(t) = v.as_str() {
                    if t.len() > 600 {
                        *v = json!(format!("[{} chars, saved; use ws_read_file to see it]", t.chars().count()));
                    }
                }
            }
            Value::Object(o).to_string()
        }
        _ => arguments.chars().take(600).collect(),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn agent_loop(
    db: &Db,
    http: &reqwest::Client,
    s: &Settings,
    mut messages: Vec<Value>,
    offered: Vec<ToolSpec>,
    read_only: bool,
    ext: &AgentExt<'_>,
    cancel: Arc<AtomicBool>,
    on: &mut (dyn FnMut(LoopEvent<'_>) + Send),
) -> Result<LoopOutput> {
    let schemas: Vec<Value> = offered.iter().map(|t| t.schema.clone()).collect();
    let ctx = ToolCtx {
        db,
        http,
        settings: s,
        read_only,
        conversation_id: ext.conversation_id,
        mcp: ext.mcp,
        approve: ext.approve,
        browser: ext.browser,
    };
    let max_rounds = ext.max_rounds.unwrap_or(MAX_ROUNDS);
    let mut out = LoopOutput::default();
    let mut json_retries = 0;
    let mut nudged_empty = false;
    // Unnamed code blocks from earlier rounds not yet claimed by a ws_write_file call (FIFO).
    let mut pending_blocks: std::collections::VecDeque<(String, bool, bool)> = Default::default(); // (content, truncated, append)
    // Files the model asked to write (ws_write_file(path) with no block yet): the next round offers no
    // tools, so the model replies with the code block, which is saved under these paths in order.
    let mut awaiting: std::collections::VecDeque<(String, bool)> = Default::default(); // (path, append)
    let mut awaiting_tries = 0;
    // Assistant prefill is a llama-server feature; Gemini is just asked for the block.
    let mut prefill_failed = s.is_gemini();
    // Last output of each non-writing call, to spot identical repeats (cleared when a file changes).
    let mut repeat_seen: std::collections::HashMap<String, String> = Default::default();
    let mut repeats = 0usize;
    let mut written: Vec<String> = vec![];
    // Office files saved whole and without problems this turn; asking to write them again is a loop.
    let mut finished: Vec<String> = vec![];

    for round in 0..=max_rounds {
        let last_round = round == max_rounds || repeats >= 3;
        if last_round {
            messages.push(json!({"role": "user", "content": prompts::FORCE_ANSWER}));
        }
        let offer: &[Value] = if last_round || !awaiting.is_empty() { &[] } else { &schemas };
        // Content round of the write handshake: start the code block for the model (assistant
        // prefill), so it can't drift into another tool call or a promise to write the file.
        let prefill = match awaiting.front() {
            Some((path, _)) if !prefill_failed && !last_round => Some(prefill_for(path)),
            _ => None,
        };
        let req: std::borrow::Cow<[Value]> = match &prefill {
            Some(p) => {
                let mut m = messages.clone();
                m.push(json!({"role": "assistant", "content": p}));
                std::borrow::Cow::Owned(m)
            }
            None => std::borrow::Cow::Borrowed(&messages),
        };
        if let Some(p) = &prefill {
            on(LoopEvent::Delta(p));
        }
        let result = llm::chat_stream(http, s, &req, offer, ext.max_tokens, cancel.clone(), |ev| match ev {
            StreamEvent::Content(t) => on(LoopEvent::Delta(t)),
            StreamEvent::Reasoning(t) => on(LoopEvent::Reasoning(t)),
        })
        .await;
        let result = result.map(|mut c| {
            if let Some(p) = &prefill {
                // Streaming servers don't echo the prefill; some echo it, and some models open their own fence.
                if !c.content.trim_start().starts_with("```") {
                    c.content = format!("{p}{}", c.content);
                }
            }
            c
        });
        let comp = match result {
            Ok(c) => c,
            // Server refused the prefill (e.g. some thinking templates): retry this round without it.
            Err(e) if prefill.is_some() && !is_tool_json_error(&e) && !e.to_string().contains("cannot reach") => {
                prefill_failed = true;
                on(LoopEvent::Reset);
                continue;
            }
            // The server choked on malformed tool-call JSON: drop that output and nudge the model.
            Err(e) if is_tool_json_error(&e) && json_retries < 2 && !last_round => {
                json_retries += 1;
                on(LoopEvent::Reset);
                messages.push(json!({"role": "user", "content": prompts::tool_json_retry(ext.file_blocks)}));
                continue;
            }
            Err(e) => return Err(e),
        };

        out.stats.prompt_tokens = comp.stats.prompt_tokens;
        out.stats.completion_tokens += comp.stats.completion_tokens;
        out.stats.elapsed_ms += comp.stats.elapsed_ms;
        if out.stats.ttft_ms == 0 {
            out.stats.ttft_ms = comp.stats.ttft_ms;
        }
        if comp.stats.tokens_per_second > 0.0 {
            out.stats.tokens_per_second = comp.stats.tokens_per_second;
        }

        let (content, reasoning) = split_think(&comp.content, &comp.reasoning);
        if !reasoning.is_empty() {
            if !out.reasoning.is_empty() {
                out.reasoning.push_str("\n\n");
            }
            out.reasoning.push_str(&reasoning);
        }
        if comp.cancelled {
            out.cancelled = true;
            out.content = content;
            return Ok(out);
        }

        let mut calls = comp.tool_calls;
        calls.truncate(MAX_CALLS_PER_ROUND);
        let mut content = content;
        // Coding: code blocks in the reply carry file contents (never JSON). Named blocks
        // (```html index.html) are saved directly; ws_write_file(path) calls take the matching
        // named block, else the next unnamed block written before them.
        let mut truncated_files: Vec<(String, String, String)> = vec![]; // (call id, path, last line)
        let mut deferred: Vec<String> = vec![];
        let mut already: Vec<String> = vec![];
        if ext.file_blocks {
            use crate::fileblocks::Segment;
            let mut segs = crate::fileblocks::segments(&content);
            // Models often stop without closing the fence. For an office file that is a finished
            // document, not a cut-off one, unless the length limit was hit.
            if comp.finish_reason != "length" {
                for s in segs.iter_mut() {
                    if let Segment::Code { path, lang, truncated, .. } = s {
                        *truncated &= office::kind_of(path.as_deref().unwrap_or(&format!("x.{lang}"))).is_none();
                    }
                }
            }
            let mut used = vec![false; segs.len()];
            let code_idx: Vec<usize> = segs.iter().enumerate().filter(|(_, s)| matches!(s, Segment::Code { .. })).map(|(i, _)| i).collect();
            let last_line = |c: &str| c.lines().last().unwrap_or("").trim().chars().take(80).collect::<String>();
            // 0) A reply to "send the content of X": its code blocks are the awaited files.
            if !awaiting.is_empty() {
                let mut synthetic_await = vec![];
                while let Some((want, append)) = awaiting.front().cloned() {
                    let pick = code_idx
                        .iter()
                        .copied()
                        .find(|&i| !used[i] && matches!(&segs[i], Segment::Code { path: Some(p), .. } if *p == want))
                        .or_else(|| code_idx.iter().copied().find(|&i| !used[i]));
                    let Some(i) = pick else { break };
                    if let Segment::Code { content: body, truncated, append: cont, .. } = &segs[i] {
                        used[i] = true;
                        awaiting.pop_front();
                        let id = format!("call_await_{i}_{}", &db::new_id()[..8]);
                        if *truncated {
                            truncated_files.push((id.clone(), want.clone(), last_line(body)));
                        }
                        synthetic_await.push(ToolCall {
                            id,
                            name: "ws_write_file".into(),
                            arguments: json!({"path": want, "content": body, "append": append || *cont}).to_string(),
                            ..Default::default()
                        });
                    }
                }
                if !awaiting.is_empty() && synthetic_await.is_empty() {
                    // No code block in the reply: ask again (twice at most), then give up on those files.
                    awaiting_tries += 1;
                    let (want, _) = awaiting.front().cloned().unwrap();
                    if awaiting_tries <= 2 && !last_round {
                        messages.push(json!({"role": "assistant", "content": content}));
                        let ext_ = want.rsplit('.').next().unwrap_or("");
                        messages.push(json!({"role": "user", "content": format!("Write the complete content of {want} now{}, in one ```{ext_} code block.", office::content_hint(&want))}));
                        continue;
                    }
                    awaiting.clear();
                }
                awaiting_tries = 0;
                calls.splice(0..0, synthetic_await);
            }
            // 1) Fill ws_write_file calls that have no content.
            for c in calls.iter_mut().filter(|c| c.name == "ws_write_file") {
                let mut a = parse_args(&c.arguments);
                if a.get("content").and_then(|x| x.as_str()).is_some() {
                    continue;
                }
                let want = a.get("path").and_then(|p| p.as_str()).unwrap_or("").trim_start_matches("./").to_string();
                let pick = code_idx
                    .iter()
                    .copied()
                    .find(|&i| !used[i] && matches!(&segs[i], Segment::Code { path: Some(p), .. } if *p == want))
                    .or_else(|| code_idx.iter().copied().find(|&i| !used[i] && matches!(&segs[i], Segment::Code { path: None, .. })));
                let chosen: Option<(String, bool, bool)> = match pick {
                    Some(i) => match &segs[i] {
                        Segment::Code { content: body, truncated, append, .. } => {
                            used[i] = true;
                            Some((body.clone(), *truncated, *append))
                        }
                        _ => None,
                    },
                    // Blocks written in an earlier round, then saved with a later call.
                    None => pending_blocks.pop_front(),
                };
                if chosen.is_none() && finished.contains(&want) {
                    already.push(c.id.clone());
                    continue;
                }
                if chosen.is_none() {
                    // Defer: the next round (no tools) should contain the file's code block.
                    deferred.push(c.id.clone());
                    awaiting.push_back((want.clone(), a.get("append").and_then(|x| x.as_bool()).unwrap_or(false)));
                    continue;
                }
                if let Some((body, truncated, append)) = chosen {
                    a["content"] = json!(body);
                    if append && a.get("append").is_none() {
                        a["append"] = json!(true);
                    }
                    if truncated {
                        truncated_files.push((c.id.clone(), want.clone(), last_line(&body)));
                    }
                    c.arguments = a.to_string();
                }
            }
            // 2) Named blocks no call claimed are saved too (before the model's own calls).
            let mut synthetic = vec![];
            for &i in &code_idx {
                if used[i] {
                    continue;
                }
                // A ```pptx / ```docx / ```xlsx block without a file name can only be an office file.
                let named = match &segs[i] {
                    Segment::Code { path: Some(p), .. } => Some(p.clone()),
                    Segment::Code { lang, content, .. } => office::kind_of(&format!("x.{lang}")).map(|k| office::default_name(k, content)),
                    _ => None,
                };
                if let (Some(p), Segment::Code { content: body, append, truncated, .. }) = (&named, &segs[i]) {
                    used[i] = true;
                    let id = format!("call_file_{i}_{}", &db::new_id()[..8]);
                    if *truncated {
                        truncated_files.push((id.clone(), p.clone(), last_line(body)));
                    }
                    synthetic.push(ToolCall { id, name: "ws_write_file".into(), arguments: json!({"path": p, "content": body, "append": append}).to_string(), ..Default::default() });
                }
            }
            // Unnamed blocks left over may be saved by a ws_write_file call in a later round.
            for &i in &code_idx {
                if let (false, Segment::Code { path: None, content: body, truncated, append, lang, .. }) = (used[i], &segs[i]) {
                    if !matches!(lang.as_str(), "bash" | "sh" | "shell" | "console" | "text" | "") || body.lines().count() > 3 {
                        pending_blocks.push_back((body.clone(), *truncated, *append));
                    }
                }
            }
            if used.iter().any(|u| *u) || !synthetic.is_empty() {
                calls.splice(0..0, synthetic);
                // Prose without the saved blocks (keeps history small).
                content = segs
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !used[*i])
                    .map(|(_, s)| match s {
                        Segment::Text(t) => t.clone(),
                        Segment::Code { raw, .. } => raw.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
                    .trim()
                    .to_string();
            }
        }
        if calls.is_empty() && !offer.is_empty() {
            if let Some(c) = parse_text_tool_call(&content, &offered) {
                calls.push(c);
                content.clear();
            }
        }
        if calls.is_empty() {
            // Tool-call markup the server didn't parse (no tools offered) must not leak into the answer.
            content = strip_tool_markup(&content);
            // Coding turn ending with an empty project folder: the model probably "described" files
            // instead of saving them. Nudge once.
            if ext.file_blocks && !nudged_empty && !last_round {
                if let Some(conv) = ext.conversation_id {
                    let missing = match ext.office {
                        Some(_) => !out.tools_used.iter().any(|t| t == "ws_write_file" || t == "ws_edit_file"),
                        None => !crate::workspace::has_files(conv),
                    };
                    if missing {
                        nudged_empty = true;
                        on(LoopEvent::Reset);
                        messages.push(json!({"role": "assistant", "content": content}));
                        messages.push(json!({"role": "user", "content": ext.office.map(Kind::nudge).unwrap_or_else(|| prompts::NO_FILES_SAVED.into())}));
                        continue;
                    }
                }
            }
            out.content = content;
            return Ok(out);
        }
        let cut_off = comp.finish_reason == "length";

        let compacted: Vec<ToolCall> = calls.iter().map(|c| ToolCall { arguments: compact_args_for(&c.name, &c.arguments), ..c.clone() }).collect();
        let tc_json = tool_calls_json(&compacted);
        messages.push(json!({"role": "assistant", "content": content, "tool_calls": tc_json}));
        on(LoopEvent::Step(Message {
            role: "assistant".into(),
            content: content.clone(),
            tool_calls: Some(tc_json),
            ..Default::default()
        }));

        for c in &calls {
            let args = parse_args(&c.arguments);
            let shown = parse_args(&compact_args_for(&c.name, &c.arguments));
            on(LoopEvent::ToolCall { id: &c.id, name: &c.name, args: &shown });
            // Output hit the token limit mid-call: the arguments are incomplete, so don't run it.
            if cut_off && serde_json::from_str::<Value>(c.arguments.trim()).is_err() {
                let output = "Error: your output was cut off by the length limit, so nothing was saved. \
                    Write the file in smaller parts: call ws_write_file with the first part, then ws_write_file with append=true for each next part."
                    .to_string();
                out.tools_used.push(c.name.clone());
                on(LoopEvent::ToolResult { id: &c.id, name: &c.name, ok: false, output: &output });
                messages.push(json!({"role": "tool", "tool_call_id": c.id, "name": c.name, "content": output}));
                on(LoopEvent::Step(Message { role: "tool".into(), content: output, tool_call_id: Some(c.id.clone()), name: Some(c.name.clone()), ..Default::default() }));
                continue;
            }
            // Offered tools run via their spec; unoffered built-ins are still allowed (respecting read-only).
            let result = if already.contains(&c.id) {
                Ok(office::DONE.to_string())
            } else if deferred.contains(&c.id) {
                let p = args.get("path").and_then(|x| x.as_str()).unwrap_or("the file");
                let ext_ = p.rsplit('.').next().unwrap_or("");
                Ok(format!("Ready to save {p}. Now reply with the complete content of {p}{} in one ```{ext_} code block (no tool call).", office::content_hint(p)))
            } else {
                match offered.iter().find(|t| t.name == c.name) {
                    Some(spec) => tools::execute_spec(&ctx, spec, &args).await,
                    None => tools::execute(&ctx, &c.name, &args).await,
                }
            };
            if c.name == "ws_write_file" && !deferred.contains(&c.id) && !already.contains(&c.id) && result.is_ok() {
                if let Some(p) = args.get("path").and_then(|x| x.as_str()) {
                    written.push(p.to_string());
                    if result.as_ref().is_ok_and(|r| r.ends_with(office::DONE)) && !truncated_files.iter().any(|(id, _, _)| id == &c.id) {
                        finished.push(p.trim_start_matches("./").to_string());
                    }
                }
            }
            let (ok, mut output) = match result {
                Ok(o) => (true, o),
                Err(e) => (false, format!("Error: {e}")),
            };
            // Same read-only call, same result, nothing changed in between: stop the model looping.
            let key = format!("{}{}", c.name, args);
            let raw = output.clone();
            if repeat_seen.get(&key) == Some(&raw) {
                repeats += 1;
                output.push_str("\nNote: this is the same result as your previous identical call; nothing changed. \
                    Don't repeat it: fix something or give your final answer now.");
            }
            if c.name.starts_with("ws_write") || c.name.starts_with("ws_edit") || c.name.starts_with("ws_delete") {
                repeat_seen.clear();
            } else {
                repeat_seen.insert(key, raw);
            }
            if let Some((_, path, last)) = truncated_files.iter().find(|(id, _, _)| id == &c.id) {
                output = output.replace(office::DONE, "");
                let ext_ = path.rsplit('.').next().unwrap_or("");
                output.push_str(&format!(
                    "\nWarning: your reply was cut off, so {path} is incomplete (it ends with: {last}). \
                     Continue it in a new block ```{ext_} {path} (continued) that starts right after that line."
                ));
            }
            out.tools_used.push(c.name.clone());
            on(LoopEvent::ToolResult { id: &c.id, name: &c.name, ok, output: &output });
            messages.push(json!({"role": "tool", "tool_call_id": c.id, "name": c.name, "content": output}));
            on(LoopEvent::Step(Message {
                role: "tool".into(),
                content: output,
                tool_call_id: Some(c.id.clone()),
                name: Some(c.name.clone()),
                ..Default::default()
            }));
            if cancel.load(Ordering::Relaxed) {
                out.cancelled = true;
                return Ok(out);
            }
        }
    }
    if out.content.trim().is_empty() {
        out.content = if written.is_empty() {
            "I ran out of steps before finishing. Ask me to continue.".into()
        } else {
            written.dedup();
            format!("Saved {}. I reached my step limit; ask me to continue or test it.", written.join(", "))
        };
    }
    Ok(out)
}

/// Was this conversation already a coding session? (So "continue" or "fix it" stays in coding mode
/// even when nothing has been saved yet.) Looks at the previous user request and recent workspace tool calls.
pub fn was_coding(history: &[Message]) -> bool {
    let last_user = history.iter().rposition(|m| m.role == "user").unwrap_or(history.len());
    let earlier = &history[..last_user];
    let prev_user_coding = earlier.iter().rev().find(|m| m.role == "user").map(|m| prompts::is_coding(&m.content, false)).unwrap_or(false);
    let recent_ws = earlier.iter().rev().take(30).any(|m| {
        m.tool_calls.as_ref().map(|tc| tc.to_string().contains("\"ws_")).unwrap_or(false)
            || m.name.as_deref().map(|n| n.starts_with("ws_")).unwrap_or(false)
    });
    prev_user_coding || recent_ws
}

/// Office file this turn is about. `asked` means the user asked for one now (or says "continue"
/// before it was saved), so the turn must produce it; otherwise it is a follow-up in a chat that
/// has only office files.
pub fn office_turn(query: &str, history: &[Message], files: &[crate::workspace::WsFile]) -> Option<(Kind, bool)> {
    if let Some(k) = prompts::wants_office(query) {
        return Some((k, true));
    }
    if prompts::is_coding(query, false) || files.iter().any(|f| office::kind_of(&f.path).is_none()) {
        return None;
    }
    if let Some(f) = files.iter().max_by_key(|f| f.modified) {
        return office::kind_of(&f.path).map(|k| (k, false));
    }
    let resume = ["continue", "go on", "go ahead", "yes", "retry", "try again"].iter().any(|w| query.trim().to_lowercase().starts_with(w));
    let mut users = history.iter().rev().filter(|m| m.role == "user").skip(1);
    users.next().filter(|_| resume).and_then(|m| prompts::wants_office(&m.content)).map(|k| (k, true))
}

/// Tools to offer for a chat turn. Pure visual/math requests get no tools, so the
/// model answers with a diagram instead of wandering into calculator/time calls.
pub fn plan_tools(query: &str) -> Vec<ToolSpec> {
    let offered = tools::select(query, false, MAX_TOOLS_OFFERED);
    let visual = !prompts::render_hints(query).is_empty();
    if visual && offered.iter().all(|t| t.core) {
        return vec![];
    }
    tools::specs(offered)
}

pub const MAX_MCP_TOOLS: usize = 3;

/// Rank MCP tools by relevance to the query; explicit server mentions get more slots.
pub fn select_mcp(query: &str, tools: &[(String, McpTool)], cfgs: &[McpServerConfig], read_only: bool) -> Vec<ToolSpec> {
    let q = query.to_lowercase();
    let mut scored: Vec<(usize, &String, &McpTool)> = tools
        .iter()
        .filter_map(|(server, t)| {
            let cfg = cfgs.iter().find(|c| &c.name == server)?;
            if read_only && !(cfg.allow_in_dots && cfg.approval == "always") {
                return None;
            }
            let words = format!("{} {} {}", server, t.name.replace(['_', '-'], " "), t.description);
            let mut sc = score(query, &words) + score(query, &t.name.replace(['_', '-'], " ")) * 2;
            let mentioned = q.contains(&server.to_lowercase()) || server.split(['-', '_']).any(|p| p.len() > 3 && q.contains(&p.to_lowercase()));
            if mentioned {
                sc += 3;
            }
            (sc > 0).then_some((sc, server, t))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    let max = if scored.first().map(|s| s.0 >= 3).unwrap_or(false) { MAX_MCP_TOOLS + 2 } else { MAX_MCP_TOOLS };
    scored
        .into_iter()
        .take(max)
        .map(|(_, server, t)| {
            let approval = cfgs.iter().find(|c| &c.name == server).map(|c| c.approval != "always").unwrap_or(true);
            tools::mcp_spec(server, t, approval && !read_only)
        })
        .collect()
}

/// Full tool plan for a chat turn: built-ins, attachment reader, skill-requested tools and MCP tools.
pub fn plan_turn(
    query: &str,
    has_attachments: bool,
    skill: Option<&Skill>,
    mcp_tools: &[(String, McpTool)],
    mcp_cfgs: &[McpServerConfig],
) -> Vec<ToolSpec> {
    plan_turn_full(query, has_attachments, false, skill, mcp_tools, mcp_cfgs)
}

fn wants_export(query: &str) -> bool {
    let q = query.to_lowercase();
    ["save", "export", "copy", "desktop", "folder", "store", "move it", "~/"].iter().any(|w| q.contains(w))
}

/// Coding toolset: workspace files + browser, plus export/type/delete when the message hints at them.
pub fn coding_tools(query: &str) -> Vec<ToolSpec> {
    let q = query.to_lowercase();
    // ws_write_file takes only a path: the content comes from the code block written before the call
    // (see fileblocks.rs), because small models break JSON when escaping whole files.
    let mut names = vec!["ws_write_file", "ws_edit_file", "ws_read_file", "ws_list_files", "browser_open", "browser_click", "browser_query"];
    if wants_export(query) {
        names.push("export_workspace");
    }
    if ["form", "input", "type ", "login", "sign up", "signup", "search box", "field"].iter().any(|w| q.contains(w)) {
        names.push("browser_type");
    }
    if ["delete", "remove the file", "remove file", "rename"].iter().any(|w| q.contains(w)) {
        names.push("ws_delete_file");
    }
    names.into_iter().filter_map(tools::find).map(ToolSpec::from).collect()
}

pub fn plan_turn_full(
    query: &str,
    has_attachments: bool,
    coding: bool,
    skill: Option<&Skill>,
    mcp_tools: &[(String, McpTool)],
    mcp_cfgs: &[McpServerConfig],
) -> Vec<ToolSpec> {
    let mut offered = if coding {
        let mut v = coding_tools(query);
        let extra: Vec<ToolSpec> = tools::specs(tools::select(query, false, 2)).into_iter().filter(|t| !v.iter().any(|x| x.name == t.name)).collect();
        v.extend(extra);
        v
    } else if skill.is_some_and(crate::skills::writes_files) {
        // The skill brings its own file tools; keep the list short. `save_file` would bypass the project folder.
        let mut v: Vec<ToolSpec> = tools::specs(tools::select(query, false, 3)).into_iter().filter(|t| t.name != "save_file").collect();
        if wants_export(query) {
            v.extend(tools::find("export_workspace").map(ToolSpec::from));
        }
        v
    } else if skill.is_some() || has_attachments {
        tools::specs(tools::select(query, false, MAX_TOOLS_OFFERED))
    } else {
        plan_tools(query)
    };
    let push = |name: &str, offered: &mut Vec<ToolSpec>| {
        if !offered.iter().any(|t| t.name == name) {
            if let Some(d) = tools::find(name) {
                offered.push(ToolSpec::from(d));
            }
        }
    };
    if has_attachments {
        push("read_attachment", &mut offered);
    }
    if let Some(sk) = skill {
        for t in &sk.tools {
            push(t, &mut offered);
        }
    }
    offered.extend(select_mcp(query, mcp_tools, mcp_cfgs, false));
    offered
}

/// Every built-in tool, for the one-time "second chance" retry.
pub fn all_tools() -> Vec<ToolSpec> {
    tools::specs(tools::registry().iter().filter(|t| t.name != "read_attachment" && t.name != "save_file" && !tools::CODING_TOOLS.contains(&t.name)).collect())
}

/// Is this an MCP tool spec? (for UI labels)
pub fn is_mcp(spec: &ToolSpec) -> bool {
    matches!(spec.source, Source::Mcp { .. })
}

/// Detects "I can't do that" answers that a tool could have solved.
pub fn is_refusal(content: &str) -> bool {
    let c = content.to_lowercase();
    const PATTERNS: &[&str] = &[
        "i don't have access", "i do not have access", "i can't access", "i cannot access", "unable to access",
        "i don't have the ability", "i can't browse", "i cannot browse", "don't have real-time", "do not have real-time",
        "i can't check", "i cannot check", "i'm not able to access", "i am not able to access", "no access to your",
        "i can't set reminders", "i cannot set reminders", "i can't read files", "i cannot read files",
    ];
    c.len() < 1200 && PATTERNS.iter().any(|p| c.contains(p))
}

/// Pick memories relevant to `query`. Small stores are injected whole.
pub fn relevant_memories(db: &Db, s: &Settings, query: &str) -> Vec<String> {
    if !s.memory_enabled {
        return vec![];
    }
    let mems = db.list_memories().unwrap_or_default();
    if mems.len() <= 5 {
        return mems.into_iter().map(|m| m.content).collect();
    }
    let mut ranked: Vec<_> = mems.into_iter().map(|m| (score(query, &m.content), m)).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    ranked.into_iter().filter(|(s, _)| *s > 0).take(5).map(|(_, m)| m.content).collect()
}

/// Build the request messages for a chat turn, pruning history to fit the context budget.
/// Earlier turns keep only user text and final assistant answers (tool chatter is dropped);
/// the current turn (after the last user message) is kept in full.
pub fn build_chat_messages(
    system: &str,
    history: &[Message],
    ctx_size: u32,
    max_tokens: u32,
    current_user: Option<Value>,
) -> Vec<Value> {
    let tool_overhead = 900u32; // tool schemas, roughly
    let budget_tokens = ctx_size.saturating_sub(max_tokens + tool_overhead).max(1024);
    let budget_chars = (budget_tokens as f64 * 3.3) as usize;

    let last_user = history.iter().rposition(|m| m.role == "user");
    let mut items: Vec<Value> = Vec::new();
    let mut used = system.len();
    let mut current: Vec<Value> = Vec::new();
    if let Some(lu) = last_user {
        let mut current_user = current_user;
        for (i, m) in history[lu..].iter().enumerate() {
            if i == 0 {
                if let Some(c) = current_user.take() {
                    used += c.as_str().map(|s| s.len()).unwrap_or(4000);
                    current.push(json!({"role": "user", "content": c}));
                    continue;
                }
            }
            let v = match m.role.as_str() {
                "assistant" => {
                    let mut v = json!({"role": "assistant", "content": m.content});
                    if let Some(tc) = &m.tool_calls {
                        v["tool_calls"] = tc.clone();
                    }
                    v
                }
                "tool" => json!({"role": "tool", "tool_call_id": m.tool_call_id, "name": m.name, "content": m.content}),
                _ => json!({"role": m.role, "content": m.content}),
            };
            used += m.content.len();
            current.push(v);
        }
    }
    let earlier = &history[..last_user.unwrap_or(history.len())];
    for m in earlier.iter().rev() {
        let keep = match m.role.as_str() {
            "user" => true,
            "assistant" => m.tool_calls.is_none() && !m.content.trim().is_empty(),
            _ => false,
        };
        if !keep {
            continue;
        }
        let content = if m.attachments.is_empty() {
            m.content.clone()
        } else {
            let names: Vec<&str> = m.attachments.iter().map(|a| a.name.as_str()).collect();
            format!("{}\n[attached: {}]", m.content, names.join(", "))
        };
        if used + content.len() > budget_chars {
            break;
        }
        used += content.len();
        items.push(json!({"role": m.role, "content": content}));
    }
    items.reverse();
    // Chat templates want the history to start with a user turn.
    while items.first().map(|v| v["role"] != "user").unwrap_or(false) {
        items.remove(0);
    }
    let mut msgs = vec![json!({"role": "system", "content": system})];
    msgs.extend(items);
    msgs.extend(current);
    msgs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: &str, content: &str) -> Message {
        Message { role: role.into(), content: content.into(), ..Default::default() }
    }

    #[test]
    fn xml_tool_calls_parse_and_strip() {
        let offered = coding_tools("build a site");
        let t = "I'll write it now. <function name=\"ws_write_file\"><param name=\"path\">index.html</param></function>";
        let c = parse_text_tool_call(t, &offered).expect("xml call");
        assert_eq!(c.name, "ws_write_file");
        assert_eq!(parse_args(&c.arguments)["path"], "index.html");
        let q = "<function=ws_read_file>\n<parameter=path>\nstyle.css\n</parameter>\n</function>";
        assert_eq!(parse_args(&parse_text_tool_call(q, &offered).unwrap().arguments)["path"], "style.css");
        assert_eq!(strip_tool_markup(t), "I'll write it now.");
        assert_eq!(strip_tool_markup("plain answer"), "plain answer");
        assert_eq!(prefill_for("css/style.css"), "```css css/style.css\n");
    }

    #[test]
    fn continue_stays_in_coding_mode() {
        let u = |c: &str| Message { role: "user".into(), content: c.into(), ..Default::default() };
        let a = |c: &str| Message { role: "assistant".into(), content: c.into(), ..Default::default() };
        let h = vec![u("Build a landing page for a shoe brand"), a("ok"), u("continue")];
        assert!(was_coding(&h));
        let ws = Message { role: "assistant".into(), tool_calls: Some(json!([{"function": {"name": "ws_write_file"}}])), ..Default::default() };
        assert!(was_coding(&[u("hello"), ws, u("continue")]));
        assert!(!was_coding(&[u("what time is it"), a("9am"), u("continue")]));
        assert!(!was_coding(&[u("Build a website")]), "only earlier turns count");
    }

    #[test]
    fn office_turns_and_tools() {
        let f = |p: &str, modified| crate::workspace::WsFile { path: p.into(), size: 1, modified };
        let h = [msg("user", "Create slides about tea"), msg("assistant", "Which kind?"), msg("user", "continue")];
        assert_eq!(office_turn("make a deck about tea", &h, &[]), Some((Kind::Slides, true)));
        assert_eq!(office_turn("continue", &h, &[]), Some((Kind::Slides, true)));
        assert_eq!(office_turn("what time is it", &h, &[]), None);
        assert_eq!(office_turn("add a row", &h, &[f("a.docx", 1), f("b.xlsx", 2)]), Some((Kind::Sheet, false)));
        assert_eq!(office_turn("make it blue", &h, &[f("a.docx", 1), f("index.html", 2)]), None, "website chats stay websites");
        assert_eq!(office_turn("build a landing page", &h, &[f("a.docx", 1)]), None);

        let sk = Skill { tools: vec!["ws_write_file".into(), "ws_edit_file".into(), "ws_read_file".into()], ..Default::default() };
        let t = plan_turn("create slides about tea and save them to ~/Documents/tea.pptx", false, Some(&sk), &[], &[]);
        let names: Vec<&str> = t.iter().map(|t| t.name.as_str()).collect();
        assert!(names.contains(&"ws_write_file") && names.contains(&"export_workspace") && !names.contains(&"save_file"), "{names:?}");
        assert!(names.len() <= 7, "{names:?}");
    }

    #[test]
    fn think_split() {
        let (c, r) = split_think("<think>hmm</think>\nHello", "");
        assert_eq!(c, "Hello");
        assert_eq!(r, "hmm");
        let (c, r) = split_think("plan</think>Answer", "");
        assert_eq!((c.as_str(), r.as_str()), ("Answer", "plan"));
    }

    #[test]
    fn text_tool_call_fallback() {
        let offered = all_tools();
        let c = parse_text_tool_call(
            "<tool_call>\n{\"name\": \"calculator\", \"arguments\": {\"expression\": \"2+2\"}}\n</tool_call>",
            &offered,
        )
        .unwrap();
        assert_eq!(c.name, "calculator");
        assert_eq!(parse_args(&c.arguments)["expression"], "2+2");
        assert!(parse_text_tool_call("The answer is {not json}", &offered).is_none());
        assert!(parse_text_tool_call("{\"name\": \"rm_rf\", \"arguments\": {}}", &offered).is_none());
    }

    #[test]
    fn tool_planning_and_refusals() {
        assert!(plan_tools("draw a flowchart of TCP handshake").is_empty());
        let mt = |n: &str, d: &str| McpTool { name: n.into(), description: d.into(), input_schema: json!({}) };
        let tools_ = vec![
            ("github".to_string(), mt("create_issue", "Create a new issue in a repository")),
            ("github".to_string(), mt("list_pull_requests", "List pull requests")),
            ("weather".to_string(), mt("get_forecast", "Get weather forecast for a city")),
        ];
        let cfg = |n: &str, approval: &str, dots: bool| McpServerConfig {
            name: n.into(), transport: "stdio".into(), command: "x".into(), args: vec![], env: Default::default(),
            url: String::new(), headers: Default::default(), enabled: true, approval: approval.into(), allow_in_dots: dots, plugin: None,
        };
        let cfgs = vec![cfg("github", "ask", false), cfg("weather", "always", true)];
        let picked = select_mcp("what's the weather forecast in Lahore", &tools_, &cfgs, false);
        assert_eq!(picked[0].name, "mcp_weather_get_forecast");
        assert!(matches!(picked[0].source, Source::Mcp { approval: false, .. }));
        let gh = select_mcp("create an issue on github about the bug", &tools_, &cfgs, false);
        assert_eq!(gh[0].name, "mcp_github_create_issue");
        assert!(matches!(gh[0].source, Source::Mcp { approval: true, .. }));
        // background: only allow_in_dots + always servers
        let bg = select_mcp("github issue and weather", &tools_, &cfgs, true);
        assert!(bg.iter().all(|t| t.name.starts_with("mcp_weather")));
        let code = plan_turn_full("build a landing page and save it to my desktop", false, true, None, &[], &[]);
        for n in ["ws_edit_file", "browser_open", "export_workspace"] {
            assert!(code.iter().any(|t| t.name == n), "{n} missing");
        }
        assert!(!plan_tools("build a landing page").iter().any(|t| t.name.starts_with("ws_")), "coding tools are never keyword-routed");
        let save = plan_tools("save that list to ~/Documents/groceries.md");
        assert!(save.iter().any(|t| t.name == "save_file"), "{:?}", save.iter().map(|t| &t.name).collect::<Vec<_>>());
        let long = json!({"path": "index.html", "content": "x".repeat(5000)}).to_string();
        let c = compact_args(&long);
        assert!(c.len() < 300 && c.contains("5000 chars") && c.contains("index.html"));
        let plan = plan_turn("summarize this", true, None, &[], &[]);
        assert!(plan.iter().any(|t| t.name == "read_attachment"));
        assert!(!plan_tools("remind me to draw a diagram at 5pm").is_empty());
        assert!(is_refusal("I'm sorry, but I don't have access to your files."));
        assert!(!is_refusal("Here is the diagram you asked for."));
        assert_eq!(all_tools().len(), tools::registry().len() - 2 - tools::CODING_TOOLS.len(), "context-specific tools are not in the retry set");
    }

    #[test]
    fn lenient_args() {
        assert_eq!(parse_args(""), json!({}));
        assert_eq!(parse_args("{\"a\":1}")["a"], 1);
        assert_eq!(parse_args("\"{\\\"a\\\":2}\"")["a"], 2);
        assert_eq!(parse_args("args: {\"a\":3} ok")["a"], 3);
    }

    #[test]
    fn history_pruning_drops_old_tool_chatter_and_respects_budget() {
        let mut h = vec![];
        for i in 0..200 {
            h.push(msg("user", &format!("question {i} {}", "x".repeat(200))));
            let mut tc = msg("assistant", "");
            tc.tool_calls = Some(json!([]));
            h.push(tc);
            h.push(msg("tool", "tool output"));
            h.push(msg("assistant", &format!("answer {i}")));
        }
        h.push(msg("user", "latest question"));
        let out = build_chat_messages("SYS", &h, 4096, 512, None);
        assert_eq!(out[0]["role"], "system");
        assert_eq!(out.last().unwrap()["content"], "latest question");
        assert_eq!(out[1]["role"], "user");
        assert!(out.iter().all(|m| m["role"] != "tool"));
        let chars: usize = out.iter().map(|m| m["content"].as_str().unwrap_or("").len()).sum();
        assert!(chars < (4096 - 512 - 900) as usize * 4, "{chars}");
        assert!(out.len() < 100);
    }
}
