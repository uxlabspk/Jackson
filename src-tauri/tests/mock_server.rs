//! Integration tests for the agent loop against a scripted mock llama-server.
//! No model needed — these run everywhere (`cargo test --test mock_server`).

use jackson_lib::{agent, db::Db, settings::Settings, tools};
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// One scripted reply: either an SSE stream of chunks or an HTTP error.
#[derive(Clone)]
enum Reply {
    Sse(Vec<Value>),
    Error(u16, &'static str),
}

struct Mock {
    url: String,
    requests: Arc<Mutex<Vec<Value>>>,
}

fn content_chunk(t: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {"content": t}, "finish_reason": null}]})
}

fn tool_chunk(id: &str, name: &str, args: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {"tool_calls": [
        {"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": args}}
    ]}, "finish_reason": null}]})
}

fn finish(reason: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {}, "finish_reason": reason}],
           "usage": {"prompt_tokens": 100, "completion_tokens": 10},
           "timings": {"predicted_per_second": 42.0}})
}

async fn start(script: Vec<Reply>) -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let reqs = requests.clone();
    let script = Arc::new(Mutex::new(script.into_iter()));
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let reqs = reqs.clone();
            let script = script.clone();
            tokio::spawn(async move {
                // Read headers + body (Content-Length).
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                let (head_end, len) = loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        break (p + 4, len);
                    }
                };
                while buf.len() < head_end + len {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                let body: Value = serde_json::from_slice(&buf[head_end..]).unwrap_or(Value::Null);
                reqs.lock().unwrap().push(body);
                let reply = script.lock().unwrap().next().unwrap_or(Reply::Error(500, "script exhausted"));
                match reply {
                    Reply::Error(code, msg) => {
                        let b = json!({"error": {"message": msg}}).to_string();
                        let resp = format!("HTTP/1.1 {code} Error\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{b}", b.len());
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                    Reply::Sse(chunks) => {
                        let _ = sock
                            .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n")
                            .await;
                        for c in chunks {
                            let _ = sock.write_all(format!("data: {c}\n\n").as_bytes()).await;
                        }
                        let _ = sock.write_all(b"data: [DONE]\n\n").await;
                    }
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    Mock { url, requests }
}

fn settings(url: &str) -> Settings {
    Settings { server_url: url.to_string(), ..Settings::default() }
}

async fn run(mock: &Mock, q: &str, offered: Vec<tools::ToolSpec>) -> (anyhow::Result<agent::LoopOutput>, Vec<String>, Db) {
    let db = Db::open_memory().unwrap();
    let s = settings(&mock.url);
    let http = reqwest::Client::new();
    let msgs = vec![json!({"role": "system", "content": "sys"}), json!({"role": "user", "content": q})];
    let mut deltas = Vec::new();
    let out = {
        let mut on = |ev: agent::LoopEvent<'_>| {
            if let agent::LoopEvent::Delta(t) = ev {
                deltas.push(t.to_string());
            }
        };
        agent::agent_loop(&db, &http, &s, msgs, offered, false, &agent::AgentExt::default(), Arc::new(AtomicBool::new(false)), &mut on).await
    };
    (out, deltas, db)
}

#[tokio::test]
async fn native_tool_call_round_trip() {
    let mock = start(vec![
        Reply::Sse(vec![tool_chunk("c1", "calculator", "{\"expression\":"), tool_chunk("", "", "\"6*7\"}"), finish("tool_calls")]),
        Reply::Sse(vec![content_chunk("The answer "), content_chunk("is 42."), finish("stop")]),
    ])
    .await;
    let (out, deltas, _) = run(&mock, "what is 6*7", tools::specs(tools::select("calculate 6*7", false, 6))).await;
    let out = out.unwrap();
    assert_eq!(out.content, "The answer is 42.");
    assert_eq!(out.tools_used, vec!["calculator"]);
    assert_eq!(deltas.join(""), "The answer is 42.");
    assert_eq!(out.stats.tokens_per_second, 42.0);

    let reqs = mock.requests.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0]["tools"].as_array().unwrap().iter().any(|t| t["function"]["name"] == "calculator"));
    // Second request must carry the assistant tool call and the tool result.
    let msgs = reqs[1]["messages"].as_array().unwrap();
    let tool_msg = msgs.iter().find(|m| m["role"] == "tool").expect("tool message sent back");
    assert_eq!(tool_msg["content"], "6*7 = 42");
    assert_eq!(tool_msg["tool_call_id"], "c1");
}

#[tokio::test]
async fn text_tool_call_fallback() {
    let mock = start(vec![
        Reply::Sse(vec![
            content_chunk("<tool_call>\n{\"name\": \"calculator\", \"arguments\": {\"expression\": \"2^10\"}}\n</tool_call>"),
            finish("stop"),
        ]),
        Reply::Sse(vec![content_chunk("1024"), finish("stop")]),
    ])
    .await;
    let (out, _, _) = run(&mock, "2^10?", tools::specs(tools::select("calculate", false, 6))).await;
    let out = out.unwrap();
    assert_eq!(out.content, "1024");
    assert_eq!(out.tools_used, vec!["calculator"]);
}

#[tokio::test]
async fn bounded_rounds_then_forced_answer() {
    let mut script = vec![];
    for i in 0..agent::MAX_ROUNDS {
        script.push(Reply::Sse(vec![tool_chunk(&format!("c{i}"), "get_datetime", "{}"), finish("tool_calls")]));
    }
    script.push(Reply::Sse(vec![content_chunk("Final."), finish("stop")]));
    let mock = start(script).await;
    let (out, _, _) = run(&mock, "time?", tools::specs(tools::select("time", false, 6))).await;
    let out = out.unwrap();
    assert_eq!(out.content, "Final.");
    let reqs = mock.requests.lock().unwrap();
    assert_eq!(reqs.len(), agent::MAX_ROUNDS + 1);
    assert!(reqs.last().unwrap().get("tools").is_none(), "last round must not offer tools");
}

#[tokio::test]
async fn tool_errors_are_reported_not_fatal() {
    let mock = start(vec![
        Reply::Sse(vec![tool_chunk("c1", "read_file", "{\"path\":\"/etc/shadow\"}"), finish("tool_calls")]),
        Reply::Sse(vec![content_chunk("I can't read that file."), finish("stop")]),
    ])
    .await;
    let (out, _, _) = run(&mock, "read /etc/shadow", tools::specs(tools::select("read file", false, 6))).await;
    assert!(out.is_ok());
    let reqs = mock.requests.lock().unwrap();
    let tool_msg = reqs[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").cloned().unwrap();
    assert!(tool_msg["content"].as_str().unwrap().starts_with("Error:"), "{tool_msg}");
}

#[tokio::test]
async fn server_error_surfaces() {
    let mock = start(vec![Reply::Error(500, "model crashed")]).await;
    let (out, _, _) = run(&mock, "hi", vec![]).await;
    let err = out.unwrap_err().to_string();
    assert!(err.contains("500") && err.contains("model crashed"), "{err}");
}

#[tokio::test]
async fn think_tags_are_split_from_answer() {
    let mock = start(vec![Reply::Sse(vec![content_chunk("<think>planning</think>Hello!"), finish("stop")])]).await;
    let (out, _, _) = run(&mock, "hi", vec![]).await;
    let out = out.unwrap();
    assert_eq!(out.content, "Hello!");
    assert_eq!(out.reasoning, "planning");
}

#[tokio::test]
async fn unreachable_server_is_clear_error() {
    let s = settings("http://127.0.0.1:9");
    let db = Db::open_memory().unwrap();
    let mut on = |_: agent::LoopEvent<'_>| {};
    let r = agent::agent_loop(&db, &reqwest::Client::new(), &s, vec![json!({"role":"user","content":"x"})], vec![], false, &agent::AgentExt::default(), Arc::new(AtomicBool::new(false)), &mut on).await;
    assert!(r.unwrap_err().to_string().contains("cannot reach llama-server"));
}

// ---------------- MCP ----------------

use jackson_lib::mcp::{McpClient, McpManager, McpServerConfig};

fn echo_cfg(approval: &str) -> McpServerConfig {
    McpServerConfig {
        name: "echo".into(),
        transport: "stdio".into(),
        command: "python3".into(),
        args: vec![concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/echo_mcp.py").into()],
        env: Default::default(),
        url: String::new(),
        headers: Default::default(),
        enabled: true,
        approval: approval.into(),
        allow_in_dots: false,
        plugin: None,
    }
}

#[tokio::test]
async fn mcp_stdio_client() {
    let logs = Default::default();
    let c = McpClient::connect(&echo_cfg("ask"), reqwest::Client::new(), logs).await.expect("connect");
    assert_eq!(c.tools.len(), 3);
    assert_eq!(c.server_info["name"], "echo");
    assert_eq!(c.call_tool("add", json!({"a": 2, "b": 3})).await.unwrap(), "5");
    assert_eq!(c.call_tool("echo", json!({"text": "hi"})).await.unwrap(), "hi");
    let err = c.call_tool("fail", json!({})).await.unwrap_err().to_string();
    assert!(err.contains("boom"));
    assert!(c.call_tool("nope", json!({})).await.is_err());
    c.shutdown().await;
}

#[tokio::test]
async fn mcp_bad_command_reports_error() {
    let mgr = McpManager::default();
    let mut cfg = echo_cfg("ask");
    cfg.command = "/definitely/not/here".into();
    assert!(mgr.connect(&cfg, reqwest::Client::new()).await.is_err());
    let st = mgr.status(&[cfg]).await;
    assert!(!st[0].connected && st[0].error.as_deref().unwrap_or("").contains("could not start"));
}

async fn agent_with_mcp(approve_answer: Option<bool>) -> (agent::LoopOutput, Vec<Value>) {
    let mock = start(vec![
        Reply::Sse(vec![tool_chunk("c1", "mcp_echo_add", "{\"a\": 20, \"b\": 22}"), finish("tool_calls")]),
        Reply::Sse(vec![content_chunk("Done."), finish("stop")]),
    ])
    .await;
    let mgr = McpManager::default();
    let cfg = echo_cfg(if approve_answer.is_some() { "ask" } else { "always" });
    mgr.connect(&cfg, reqwest::Client::new()).await.unwrap();
    let tools_ = mgr.all_tools().await;
    let offered = agent::select_mcp("add numbers with echo", &tools_, &[cfg], false);
    assert!(offered.iter().any(|t| t.name == "mcp_echo_add"), "{:?}", offered.iter().map(|t| &t.name).collect::<Vec<_>>());
    let answer = approve_answer.unwrap_or(true);
    let approve: tools::ApproveFn = Box::new(move |req| {
        assert_eq!(req.tool, "add");
        Box::pin(async move { answer })
    });
    let ext = agent::AgentExt { conversation_id: None, mcp: Some(&mgr), approve: Some(&approve), ..Default::default() };
    let db = Db::open_memory().unwrap();
    let s = settings(&mock.url);
    let msgs = vec![json!({"role": "user", "content": "add 20 and 22"})];
    let mut on = |_: agent::LoopEvent<'_>| {};
    let out = agent::agent_loop(&db, &reqwest::Client::new(), &s, msgs, offered, false, &ext, Arc::new(AtomicBool::new(false)), &mut on).await.unwrap();
    let reqs = mock.requests.lock().unwrap().clone();
    mgr.shutdown_all().await;
    (out, reqs)
}

fn tool_result_text(reqs: &[Value]) -> String {
    reqs[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap()["content"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn agent_calls_mcp_tool_without_approval_when_always() {
    let (out, reqs) = agent_with_mcp(None).await;
    assert_eq!(out.content, "Done.");
    let t = tool_result_text(&reqs);
    assert!(t.contains("42") && t.contains("untrusted output from MCP server 'echo'"), "{t}");
}

#[tokio::test]
async fn agent_mcp_tool_approved() {
    let (_, reqs) = agent_with_mcp(Some(true)).await;
    assert!(tool_result_text(&reqs).contains("42"));
}

#[tokio::test]
async fn agent_mcp_tool_denied() {
    let (_, reqs) = agent_with_mcp(Some(false)).await;
    let t = tool_result_text(&reqs);
    assert!(t.contains("declined") && !t.contains("42"), "{t}");
}

/// Streamable HTTP MCP server: JSON for initialize (with session id), SSE for tools/list and tools/call.
#[tokio::test]
async fn mcp_streamable_http_client() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let saw_session = Arc::new(Mutex::new(Vec::<bool>::new()));
    let saw = saw_session.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let saw = saw.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                let (head, body) = loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                        let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                        while buf.len() < p + 4 + len {
                            let n = sock.read(&mut tmp).await.unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                        }
                        break (head, buf[p + 4..].to_vec());
                    }
                };
                if head.starts_with("delete") {
                    let _ = sock.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n").await;
                    return;
                }
                let msg: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let method = msg["method"].as_str().unwrap_or("").to_string();
                if method != "initialize" {
                    saw.lock().unwrap().push(head.contains("mcp-session-id: sess-123"));
                }
                let resp = match method.as_str() {
                    "initialize" => {
                        let b = json!({"jsonrpc":"2.0","id":msg["id"],"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"httpdemo"}}}).to_string();
                        format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nmcp-session-id: sess-123\r\ncontent-length: {}\r\n\r\n{b}", b.len())
                    }
                    "notifications/initialized" => "HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\n\r\n".to_string(),
                    "tools/list" => {
                        let ev = json!({"jsonrpc":"2.0","id":msg["id"],"result":{"tools":[{"name":"time","description":"Server time","inputSchema":{"type":"object"}}]}});
                        format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\nevent: message\ndata: {ev}\n\n")
                    }
                    _ => {
                        let ev = json!({"jsonrpc":"2.0","id":msg["id"],"result":{"content":[{"type":"text","text":"12:00"}]}});
                        format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}}\n\ndata: {ev}\n\n")
                    }
                };
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    let cfg = McpServerConfig { name: "httpdemo".into(), transport: "http".into(), url, ..echo_cfg("ask") };
    let c = McpClient::connect(&cfg, reqwest::Client::new(), Default::default()).await.expect("http connect");
    assert_eq!(c.tools[0].name, "time");
    assert_eq!(c.call_tool("time", json!({})).await.unwrap(), "12:00");
    c.shutdown().await;
    let saw = saw_session.lock().unwrap();
    assert!(!saw.is_empty() && saw.iter().all(|s| *s), "session id must be sent after initialize: {saw:?}");
}

// ---------------- coding: file blocks + tool-JSON error recovery ----------------

const USER_ERROR: &str = "Failed to parse tool call arguments as JSON: [json.exception.parse_error.101] parse error at line 1, column 603: syntax error while parsing value - invalid string: missing closing quote; last read: '\"<!DOCTYPE html>\\n<html lang=\\\"en\\\">";

async fn coding_run(script: Vec<Reply>, conv: &str) -> (anyhow::Result<agent::LoopOutput>, Vec<Value>, Vec<String>) {
    std::env::set_var("JACKSON_WORKSPACE_DIR", std::env::temp_dir().join("jackson-mock-ws"));
    let _ = jackson_lib::workspace::remove_all(conv);
    let mock = start(script).await;
    let db = Db::open_memory().unwrap();
    let s = settings(&mock.url);
    let msgs = vec![json!({"role": "user", "content": "build a landing page"})];
    let ext = agent::AgentExt { conversation_id: Some(conv), file_blocks: true, max_rounds: Some(agent::CODING_ROUNDS), ..Default::default() };
    let mut events = vec![];
    let out = {
        let mut on = |ev: agent::LoopEvent<'_>| match ev {
            agent::LoopEvent::Reset => events.push("reset".to_string()),
            agent::LoopEvent::ToolCall { name, args, .. } => events.push(format!("call {name} {}", args["path"].as_str().unwrap_or(""))),
            agent::LoopEvent::ToolResult { ok, output, .. } => events.push(format!("result {ok} {}", output.lines().next().unwrap_or(""))),
            _ => {}
        };
        agent::agent_loop(&db, &reqwest::Client::new(), &s, msgs, agent::coding_tools("build"), false, &ext, Arc::new(AtomicBool::new(false)), &mut on).await
    };
    let reqs = mock.requests.lock().unwrap().clone();
    (out, reqs, events)
}

#[tokio::test]
async fn recovers_from_llama_server_tool_json_error() {
    let conv = "mock-json-error";
    let (out, reqs, events) = coding_run(
        vec![
            Reply::Error(500, USER_ERROR),
            Reply::Sse(vec![content_chunk("Here it is:\n```html index.html\n<!DOCTYPE html>\n<html lang=\"en\"><head><meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\"><title>Bean There</title></head>\n<body><h1 class=\"t\">Hi</h1><p>Fresh coffee, roasted daily in small batches.</p></body></html>\n```\n"), finish("stop")]),
            Reply::Sse(vec![content_chunk("Your page is ready."), finish("stop")]),
        ],
        conv,
    )
    .await;
    let out = out.expect("turn must not fail");
    assert_eq!(out.content, "Your page is ready.");
    assert!(events.contains(&"reset".to_string()), "{events:?}");
    // The retry request carries the nudge to use fenced blocks.
    let nudge = reqs[1]["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
    assert!(nudge.contains("fenced code block"), "{nudge}");
    let html = jackson_lib::workspace::read(conv, "index.html", 0, 10_000).unwrap();
    assert!(html.contains("<h1 class=\"t\">Hi</h1>"), "quotes saved verbatim: {html}");
    // History sent back to the model has the file content compacted.
    let hist = serde_json::to_string(&reqs[2]["messages"]).unwrap();
    assert!(!hist.contains("<h1 class"), "file content must not be resent: {hist}");
    jackson_lib::workspace::remove_all(conv).unwrap();
}

#[tokio::test]
async fn gives_up_after_two_json_errors_with_clear_error() {
    let (out, _, _) = coding_run(vec![Reply::Error(500, USER_ERROR), Reply::Error(500, USER_ERROR), Reply::Error(500, USER_ERROR)], "mock-json-3").await;
    assert!(out.unwrap_err().to_string().contains("Failed to parse tool call"));
}

#[tokio::test]
async fn file_blocks_then_test_then_answer() {
    let conv = "mock-blocks";
    let (out, _, events) = coding_run(
        vec![
            Reply::Sse(vec![
                content_chunk("```html index.html\n<html><head><link rel=\"stylesheet\" href=\"style.css\"></head><body>Hi</body></html>\n```\n"),
                content_chunk("```css style.css\nbody { color: #333; }\n```\n"),
                tool_chunk("b1", "browser_open", "{\"path\": \"index.html\"}"),
                finish("tool_calls"),
            ]),
            Reply::Sse(vec![content_chunk("Built and tested."), finish("stop")]),
        ],
        conv,
    )
    .await;
    let out = out.unwrap();
    assert_eq!(out.tools_used, vec!["ws_write_file", "ws_write_file", "browser_open"], "{events:?}");
    assert!(events.iter().any(|e| e.contains("All local files referenced exist") || e.starts_with("result true Static check")), "{events:?}");
    assert_eq!(jackson_lib::workspace::list(conv).unwrap().len(), 2);
    jackson_lib::workspace::remove_all(conv).unwrap();
}

#[tokio::test]
async fn truncated_file_block_asks_for_continuation() {
    let conv = "mock-trunc";
    let (out, reqs, _) = coding_run(
        vec![
            Reply::Sse(vec![content_chunk("```html index.html\n<html>\n<body>\n<h1>Long page"), finish("length")]),
            Reply::Sse(vec![content_chunk("```html index.html (continued)\n</h1></body></html>\n```"), finish("stop")]),
            Reply::Sse(vec![content_chunk("Finished."), finish("stop")]),
        ],
        conv,
    )
    .await;
    assert_eq!(out.unwrap().content, "Finished.");
    let tool_msg = reqs[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap()["content"].as_str().unwrap().to_string();
    assert!(tool_msg.contains("cut off") && tool_msg.contains("(continued)"), "{tool_msg}");
    let html = jackson_lib::workspace::read(conv, "index.html", 0, 1000).unwrap();
    assert!(html.contains("<h1>Long page</h1></body></html>"), "{html}");
    jackson_lib::workspace::remove_all(conv).unwrap();
}

#[tokio::test]
async fn path_only_write_takes_preceding_code_blocks() {
    let conv = "mock-pathonly";
    let (out, reqs, events) = coding_run(
        vec![
            Reply::Sse(vec![
                content_chunk("```html\n<!DOCTYPE html>\n<html><head><link rel=\"stylesheet\" href=\"style.css\"></head><body><h1 class=\"hero\">Bean There</h1></body></html>\n```\n```css\n.hero { color: \"#fff\"; background: #4b3621; }\n```\n"),
                tool_chunk("w1", "ws_write_file", "{\"path\": \"index.html\"}"),
                finish("tool_calls"),
            ]),
            Reply::Sse(vec![tool_chunk("w2", "ws_write_file", "{\"path\": \"style.css\"}"), finish("tool_calls")]),
            Reply::Sse(vec![content_chunk("Saved both files."), finish("stop")]),
        ],
        conv,
    )
    .await;
    assert_eq!(out.unwrap().content, "Saved both files.");
    let html = jackson_lib::workspace::read(conv, "index.html", 0, 10_000).unwrap();
    assert!(html.contains("<h1 class=\"hero\">Bean There</h1>"), "{html}");
    // Round 2's call has no new block: it takes the css block written in round 1.
    assert!(events.iter().any(|e| e.starts_with("result true Saved index.html")), "{events:?}");
    assert!(events.iter().any(|e| e.starts_with("result true Saved style.css")), "{events:?}");
    let css = jackson_lib::workspace::read(conv, "style.css", 0, 10_000).unwrap();
    assert!(css.contains(".hero { color: \"#fff\""), "{css}");
    // The unused css block from round 1 stayed in history (not lost), but the html content did not.
    let hist = serde_json::to_string(&reqs[1]["messages"]).unwrap();
    assert!(!hist.contains("<h1 class"), "{hist}");
    jackson_lib::workspace::remove_all(conv).unwrap();
}

#[tokio::test]
async fn empty_folder_claim_gets_one_nudge() {
    let conv = "mock-empty";
    let (out, reqs, _) = coding_run(
        vec![
            Reply::Sse(vec![content_chunk("I've created index.html and style.css for you!"), finish("stop")]),
            Reply::Sse(vec![content_chunk("```html index.html\n<p>real</p>\n```"), finish("stop")]),
            Reply::Sse(vec![content_chunk("Now it's really saved."), finish("stop")]),
        ],
        conv,
    )
    .await;
    assert_eq!(out.unwrap().content, "Now it's really saved.");
    let nudge = reqs[1]["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
    assert!(nudge.contains("project folder is empty"), "{nudge}");
    assert!(jackson_lib::workspace::has_files(conv));
    jackson_lib::workspace::remove_all(conv).unwrap();
}

/// What Qwen3.5-4B actually does: calls ws_write_file(path) first, writes the block afterwards.
#[tokio::test]
async fn write_handshake_call_then_block() {
    let conv = "mock-handshake";
    let (out, reqs, events) = coding_run(
        vec![
            Reply::Sse(vec![tool_chunk("w1", "ws_write_file", "{\"path\": \"index.html\"}"), finish("tool_calls")]),
            Reply::Sse(vec![content_chunk("```html\n<!DOCTYPE html>\n<html><body><h1 class=\"hero\">Bean There</h1><p>Fresh coffee daily.</p></body></html>\n```"), finish("stop")]),
            Reply::Sse(vec![tool_chunk("b1", "browser_open", "{}"), finish("tool_calls")]),
            Reply::Sse(vec![content_chunk("Built and tested."), finish("stop")]),
        ],
        conv,
    )
    .await;
    assert_eq!(out.unwrap().content, "Built and tested.");
    assert!(events.iter().any(|e| e.contains("Ready to save index.html")), "{events:?}");
    assert!(reqs[1].get("tools").is_none(), "the content round must offer no tools");
    let last = reqs[1]["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((last["role"].as_str(), last["content"].as_str()), (Some("assistant"), Some("```html index.html\n")), "content round is prefilled");
    assert!(reqs[2].get("tools").is_some(), "tools return after the file is saved");
    let html = jackson_lib::workspace::read(conv, "index.html", 0, 10_000).unwrap();
    assert!(html.contains("<h1 class=\"hero\">Bean There</h1>"));
    assert!(!html.contains("```"), "no stray fence in the file");
    jackson_lib::workspace::remove_all(conv).unwrap();
}

/// The model continues the prefilled block directly (streaming servers don't echo the prefill).
#[tokio::test]
async fn write_handshake_prefill_continuation() {
    let conv = "mock-handshake-prefill";
    let (out, _reqs, _events) = coding_run(
        vec![
            Reply::Sse(vec![tool_chunk("w1", "ws_write_file", "{\"path\": \"index.html\"}"), finish("tool_calls")]),
            Reply::Sse(vec![content_chunk("<!DOCTYPE html>\n<html><body><h1>Stride Lab</h1></body></html>\n```\nSaved."), finish("stop")]),
            Reply::Sse(vec![content_chunk("Done."), finish("stop")]),
        ],
        conv,
    )
    .await;
    assert_eq!(out.unwrap().content, "Done.");
    let html = jackson_lib::workspace::read(conv, "index.html", 0, 10_000).unwrap();
    assert!(html.lines().nth(1) == Some("<!DOCTYPE html>") && html.contains("<h1>Stride Lab</h1>") && !html.contains("```"), "{html}");
    jackson_lib::workspace::remove_all(conv).unwrap();
}

/// A model that keeps re-testing an unchanged page is told so, then made to answer.
#[tokio::test]
async fn repeated_identical_calls_end_the_loop() {
    let conv = "mock-repeat";
    let open = || Reply::Sse(vec![tool_chunk("b", "browser_open", "{}"), finish("tool_calls")]);
    let (out, reqs, events) = coding_run(
        vec![
            Reply::Sse(vec![content_chunk("```html index.html\n<!DOCTYPE html><html><body>Hi</body></html>\n```"), finish("stop")]),
            open(), open(), open(), open(),
            Reply::Sse(vec![content_chunk("Built and tested."), finish("stop")]),
            open(), open(),
        ],
        conv,
    )
    .await;
    assert_eq!(out.unwrap().content, "Built and tested.");
    assert!(reqs.last().unwrap().to_string().contains("same result as your previous identical call"), "{events:?}");
    assert!(reqs.last().unwrap().get("tools").is_none(), "forced final answer offers no tools");
    assert_eq!(reqs.len(), 6, "loop stopped after three repeats");
    jackson_lib::workspace::remove_all(conv).unwrap();
}

#[tokio::test]
async fn gemini_parallel_calls_keep_signatures() {
    let call = |id: &str, expr: &str, sig: Option<&str>| {
        let mut c = tool_chunk(id, "calculator", &json!({"expression": expr}).to_string());
        if let Some(sig) = sig {
            c["choices"][0]["delta"]["tool_calls"][0]["extra_content"] = json!({"google": {"thought_signature": sig}});
        }
        c
    };
    // Both calls claim index 0, as Gemini can do.
    let mock = start(vec![
        Reply::Sse(vec![call("a", "6*7", Some("sig-1")), call("b", "2+3", None), finish("tool_calls")]),
        Reply::Sse(vec![content_chunk("42 and 5"), finish("stop")]),
    ])
    .await;
    let s = Settings {
        provider: "gemini".into(),
        gemini_api_key: "k".into(),
        gemini_url: mock.url.clone(),
        server_url: "http://127.0.0.1:1".into(),
        ..Settings::default()
    };
    let db = Db::open_memory().unwrap();
    let msgs = vec![json!({"role": "user", "content": "6*7 and 2+3"})];
    let out = agent::agent_loop(
        &db, &reqwest::Client::new(), &s, msgs, agent::all_tools(), false,
        &agent::AgentExt::default(), Arc::new(AtomicBool::new(false)), &mut |_| {},
    )
    .await
    .unwrap();
    assert_eq!(out.content, "42 and 5");
    assert_eq!(out.tools_used.len(), 2);
    let reqs = mock.requests.lock().unwrap();
    assert_eq!(reqs[0]["model"], "gemini-flash-latest");
    assert!(reqs[0].get("top_k").is_none());
    let sent = reqs[1]["messages"].as_array().unwrap().iter().find(|m| m.get("tool_calls").is_some()).unwrap();
    assert_eq!(sent.pointer("/tool_calls/0/extra_content/google/thought_signature").unwrap(), "sig-1");
    assert_eq!(sent["tool_calls"].as_array().unwrap().len(), 2);
}

// ---------------- office files ----------------

async fn office_run(script: Vec<Reply>, conv: &str) -> (agent::LoopOutput, Vec<Value>) {
    std::env::set_var("JACKSON_WORKSPACE_DIR", std::env::temp_dir().join("jackson-mock-ws"));
    let _ = jackson_lib::workspace::remove_all(conv);
    let mock = start(script).await;
    let db = Db::open_memory().unwrap();
    let ext = agent::AgentExt {
        conversation_id: Some(conv), file_blocks: true, max_rounds: Some(agent::CODING_ROUNDS),
        office: Some(jackson_lib::office::Kind::Slides), ..Default::default()
    };
    let msgs = vec![json!({"role": "user", "content": "make slides about tea"})];
    let out = agent::agent_loop(&db, &reqwest::Client::new(), &settings(&mock.url), msgs, agent::coding_tools("x"), false, &ext, Arc::new(AtomicBool::new(false)), &mut |_| {}).await.unwrap();
    let reqs = mock.requests.lock().unwrap().clone();
    (out, reqs)
}

#[tokio::test]
async fn slides_from_a_call_then_markdown() {
    let conv = "mock-office-call";
    let (out, reqs) = office_run(
        vec![
            Reply::Sse(vec![tool_chunk("a", "ws_write_file", "{\"path\": \"tea.pptx\"}"), finish("tool_calls")]),
            Reply::Sse(vec![content_chunk("# Tea\nA short history\n\n## Origins\n- Yunnan\n"), finish("stop")]),
            Reply::Sse(vec![content_chunk("Your deck is ready."), finish("stop")]),
        ],
        conv,
    )
    .await;
    assert_eq!(out.content, "Your deck is ready.");
    assert!(serde_json::to_string(&reqs[1]["messages"]).unwrap().contains("tea.pptx as Markdown"));
    let after = serde_json::to_string(&reqs[2]["messages"]).unwrap();
    assert!(after.contains("2 slides") && !after.contains("cut off"), "a forgotten closing fence is not a cut-off file: {after}");
    let file = jackson_lib::workspace::resolve(conv, "tea.pptx").unwrap();
    assert!(std::fs::read(file).unwrap().starts_with(b"PK"), "a real zip package");
    jackson_lib::workspace::remove_all(conv).unwrap();
}

#[tokio::test]
async fn slides_described_in_chat_get_a_nudge_and_unnamed_blocks_are_saved() {
    let conv = "mock-office-nudge";
    let (out, reqs) = office_run(
        vec![
            Reply::Sse(vec![content_chunk("Slide 1: Origins. Slide 2: Trade."), finish("stop")]),
            Reply::Sse(vec![content_chunk("```pptx\n# Green Tea\nIntro\n## Origins\n- Yunnan\n```"), finish("stop")]),
            Reply::Sse(vec![content_chunk("Done."), finish("stop")]),
        ],
        conv,
    )
    .await;
    assert_eq!(out.content, "Done.");
    assert!(serde_json::to_string(&reqs[1]["messages"]).unwrap().contains("No pptx file was saved"));
    assert_eq!(jackson_lib::workspace::list(conv).unwrap()[0].path, "green-tea.pptx");
    jackson_lib::workspace::remove_all(conv).unwrap();
}

#[tokio::test]
async fn finished_office_file_is_not_written_again() {
    let conv = "mock-office-loop";
    let (out, reqs) = office_run(
        vec![
            Reply::Sse(vec![content_chunk("```pptx tea.pptx\n# Tea\nIntro\n## Origins\n- Yunnan\n```"), finish("stop")]),
            Reply::Sse(vec![tool_chunk("b", "ws_write_file", "{\"path\": \"tea.pptx\"}"), finish("tool_calls")]),
            Reply::Sse(vec![content_chunk("Saved your deck."), finish("stop")]),
        ],
        conv,
    )
    .await;
    assert_eq!(out.content, "Saved your deck.");
    assert_eq!(reqs.len(), 3);
    assert!(!serde_json::to_string(&reqs[2]["messages"]).unwrap().contains("Ready to save"), "no second round of content");
    jackson_lib::workspace::remove_all(conv).unwrap();
}
