//! Minimal Model Context Protocol client (tools only).
//! Transports: stdio (spawned process, newline-delimited JSON-RPC) and Streamable HTTP
//! (POST JSON-RPC; reply is JSON or an SSE stream; `Mcp-Session-Id` header kept).

use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::oneshot;

pub const PROTOCOL_VERSION: &str = "2025-06-18";
// Generous: `npx -y pkg` downloads the server on first use, which can take minutes on slow links.
const INIT_TIMEOUT: Duration = Duration::from_secs(180);
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_RESULT_CHARS: usize = 6000;
const MAX_LOG_LINES: usize = 600;

fn default_true() -> bool {
    true
}
fn default_ask() -> String {
    "ask".into()
}
fn default_stdio() -> String {
    "stdio".into()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct McpServerConfig {
    pub name: String,
    #[serde(default = "default_stdio")]
    pub transport: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// "ask" = approval card before every call; "always" = run without asking.
    #[serde(default = "default_ask")]
    pub approval: String,
    /// Allow this server's tools in background dots (only effective with approval = "always").
    #[serde(default)]
    pub allow_in_dots: bool,
    /// Set for servers contributed by a plugin.
    #[serde(default)]
    pub plugin: Option<String>,
}

impl McpServerConfig {
    pub fn validate(&self) -> Result<()> {
        if !valid_name(&self.name) {
            bail!("server name must be 1-32 letters, digits, '-' or '_'");
        }
        match self.transport.as_str() {
            "stdio" => {
                if self.command.trim().is_empty() {
                    bail!("command is required for stdio servers");
                }
            }
            "http" => {
                let u = reqwest::Url::parse(&self.url).context("invalid URL")?;
                if !matches!(u.scheme(), "http" | "https") {
                    bail!("URL must be http or https");
                }
            }
            t => bail!("unknown transport '{t}'"),
        }
        Ok(())
    }
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 32 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Parse the common `{"mcpServers": {name: {command,args,env} | {url,headers}}}` format.
pub fn parse_config_json(text: &str) -> Result<Vec<McpServerConfig>> {
    let v: Value = serde_json::from_str(text).context("invalid JSON")?;
    let servers = v
        .get("mcpServers")
        .or_else(|| v.get("servers"))
        .unwrap_or(&v)
        .as_object()
        .context("expected an object of servers")?;
    let mut out = vec![];
    for (name, cfg) in servers {
        let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).take(32).collect();
        let strmap = |k: &str| -> BTreeMap<String, String> {
            cfg.get(k)
                .and_then(|e| e.as_object())
                .map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().map(|s| s.to_string()).unwrap_or_else(|| v.to_string()))).collect())
                .unwrap_or_default()
        };
        let url = cfg.get("url").or_else(|| cfg.get("serverUrl")).and_then(|u| u.as_str()).unwrap_or("").to_string();
        let c = McpServerConfig {
            name,
            transport: if url.is_empty() { "stdio".into() } else { "http".into() },
            command: cfg.get("command").and_then(|c| c.as_str()).unwrap_or("").to_string(),
            args: cfg
                .get("args")
                .and_then(|a| a.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default(),
            env: strmap("env"),
            url,
            headers: strmap("headers"),
            enabled: !cfg.get("disabled").and_then(|d| d.as_bool()).unwrap_or(false),
            approval: "ask".into(),
            allow_in_dots: false,
            plugin: None,
        };
        c.validate().with_context(|| format!("server '{}'", c.name))?;
        out.push(c);
    }
    Ok(out)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct McpTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "inputSchema")]
    pub input_schema: Value,
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;
type Logs = Arc<Mutex<VecDeque<String>>>;

fn log(logs: &Logs, line: String) {
    let mut l = logs.lock().unwrap_or_else(|e| e.into_inner());
    if l.len() >= MAX_LOG_LINES {
        l.pop_front();
    }
    l.push_back(line);
}

enum Transport {
    Stdio {
        child: tokio::sync::Mutex<Child>,
        stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
        pending: Pending,
    },
    Http {
        http: reqwest::Client,
        url: String,
        headers: BTreeMap<String, String>,
        session: Mutex<Option<String>>,
    },
}

pub struct McpClient {
    pub name: String,
    transport: Transport,
    next_id: AtomicU64,
    pub tools: Vec<McpTool>,
    pub server_info: Value,
    initialized: bool,
}

async fn write_line(stdin: &tokio::sync::Mutex<ChildStdin>, msg: &Value) -> Result<()> {
    let mut s = stdin.lock().await;
    let mut line = msg.to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).await?;
    s.flush().await?;
    Ok(())
}

impl McpClient {
    pub async fn connect(cfg: &McpServerConfig, http: reqwest::Client, logs: Logs) -> Result<McpClient> {
        cfg.validate()?;
        let transport = match cfg.transport.as_str() {
            "stdio" => {
                let mut cmd = Command::new(&cfg.command);
                cmd.args(&cfg.args)
                    .envs(&cfg.env)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .kill_on_drop(true);
                let mut child = cmd.spawn().with_context(|| format!("could not start '{}'", cfg.command))?;
                let stdin = Arc::new(tokio::sync::Mutex::new(child.stdin.take().context("no stdin")?));
                let stdout = child.stdout.take().context("no stdout")?;
                let stderr = child.stderr.take().context("no stderr")?;
                let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
                {
                    let logs = logs.clone();
                    let name = cfg.name.clone();
                    tokio::spawn(async move {
                        let mut lines = BufReader::new(stderr).lines();
                        while let Ok(Some(l)) = lines.next_line().await {
                            log(&logs, format!("[{name}] {l}"));
                        }
                    });
                }
                {
                    let pending = pending.clone();
                    let stdin = stdin.clone();
                    let logs = logs.clone();
                    let name = cfg.name.clone();
                    tokio::spawn(async move {
                        let mut lines = BufReader::new(stdout).lines();
                        while let Ok(Some(l)) = lines.next_line().await {
                            let Ok(msg) = serde_json::from_str::<Value>(&l) else {
                                log(&logs, format!("[{name}] (non-JSON) {}", l.chars().take(200).collect::<String>()));
                                continue;
                            };
                            let has_method = msg.get("method").is_some();
                            match (msg.get("id").and_then(|i| i.as_u64()), has_method) {
                                // Response to one of our requests.
                                (Some(id), false) => {
                                    if let Some(tx) = pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
                                        let _ = tx.send(msg);
                                    }
                                }
                                // Server → client request (sampling, roots, …): not supported.
                                (_, true) if msg.get("id").is_some() => {
                                    let reply = json!({"jsonrpc": "2.0", "id": msg["id"], "error": {"code": -32601, "message": "not supported by Jackson"}});
                                    let _ = write_line(&stdin, &reply).await;
                                }
                                _ => {} // notifications
                            }
                        }
                        // Process ended: fail all waiters.
                        pending.lock().unwrap_or_else(|e| e.into_inner()).clear();
                        log(&logs, format!("[{name}] process exited"));
                    });
                }
                Transport::Stdio { child: tokio::sync::Mutex::new(child), stdin, pending }
            }
            _ => Transport::Http { http, url: cfg.url.clone(), headers: cfg.headers.clone(), session: Mutex::new(None) },
        };
        let mut c = McpClient {
            name: cfg.name.clone(),
            transport,
            next_id: AtomicU64::new(1),
            tools: vec![],
            server_info: Value::Null,
            initialized: false,
        };
        let init = c
            .request(
                "initialize",
                json!({"protocolVersion": PROTOCOL_VERSION, "capabilities": {}, "clientInfo": {"name": "jackson", "version": env!("CARGO_PKG_VERSION")}}),
                INIT_TIMEOUT,
            )
            .await
            .context("initialize failed")?;
        c.server_info = init.get("serverInfo").cloned().unwrap_or(Value::Null);
        c.initialized = true;
        c.notify("notifications/initialized", json!({})).await?;
        c.tools = c.list_tools().await.context("tools/list failed")?;
        log(&logs, format!("[{}] connected: {} tools", c.name, c.tools.len()));
        Ok(c)
    }

    async fn list_tools(&self) -> Result<Vec<McpTool>> {
        let mut tools = vec![];
        let mut cursor: Option<String> = None;
        for _ in 0..20 {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let r = self.request("tools/list", params, INIT_TIMEOUT).await?;
            if let Some(arr) = r.get("tools").and_then(|t| t.as_array()) {
                for t in arr {
                    if let Ok(tool) = serde_json::from_value::<McpTool>(t.clone()) {
                        tools.push(tool);
                    }
                }
            }
            cursor = r.get("nextCursor").and_then(|c| c.as_str()).map(|s| s.to_string());
            if cursor.is_none() {
                break;
            }
        }
        Ok(tools)
    }

    /// Call a tool; returns text for the model. `isError` results become Err.
    pub async fn call_tool(&self, tool: &str, args: Value) -> Result<String> {
        let r = self.request("tools/call", json!({"name": tool, "arguments": args}), CALL_TIMEOUT).await?;
        let text = result_to_text(&r);
        if r.get("isError").and_then(|e| e.as_bool()).unwrap_or(false) {
            bail!("{}", if text.is_empty() { "tool reported an error".to_string() } else { text });
        }
        Ok(text)
    }

    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        let msg = json!({"jsonrpc": "2.0", "method": method, "params": params});
        match &self.transport {
            Transport::Stdio { stdin, .. } => write_line(stdin, &msg).await,
            Transport::Http { .. } => self.http_post(&msg, None).await.map(|_| ()),
        }
    }

    async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let resp = match &self.transport {
            Transport::Stdio { stdin, pending, .. } => {
                let (tx, rx) = oneshot::channel();
                pending.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
                if let Err(e) = write_line(stdin, &msg).await {
                    pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                    bail!("server is not running: {e}");
                }
                match tokio::time::timeout(timeout, rx).await {
                    Ok(Ok(v)) => v,
                    Ok(Err(_)) => bail!("server closed the connection"),
                    Err(_) => {
                        pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                        bail!("{method} timed out after {}s", timeout.as_secs())
                    }
                }
            }
            Transport::Http { .. } => tokio::time::timeout(timeout, self.http_post(&msg, Some(id)))
                .await
                .map_err(|_| anyhow!("{method} timed out after {}s", timeout.as_secs()))??
                .ok_or_else(|| anyhow!("no response to {method}"))?,
        };
        if let Some(err) = resp.get("error") {
            bail!("{} (code {})", err.get("message").and_then(|m| m.as_str()).unwrap_or("error"), err.get("code").unwrap_or(&Value::Null));
        }
        Ok(resp.get("result").cloned().unwrap_or(Value::Null))
    }

    /// POST one JSON-RPC message. Returns the response with matching id (from JSON or SSE).
    async fn http_post(&self, msg: &Value, want_id: Option<u64>) -> Result<Option<Value>> {
        let Transport::Http { http, url, headers, session } = &self.transport else { unreachable!() };
        let mut req = http
            .post(url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .json(msg);
        if self.initialized {
            req = req.header("MCP-Protocol-Version", PROTOCOL_VERSION);
        }
        if let Some(sid) = session.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            req = req.header("Mcp-Session-Id", sid);
        }
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let resp = req.send().await.context("HTTP request failed")?;
        if let Some(sid) = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
            *session.lock().unwrap_or_else(|e| e.into_inner()) = Some(sid.to_string());
        }
        let status = resp.status();
        if status == reqwest::StatusCode::ACCEPTED || want_id.is_none() {
            return Ok(None);
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("HTTP {status}: {}", body.chars().take(300).collect::<String>());
        }
        let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
        if ctype.contains("text/event-stream") {
            let mut stream = resp.bytes_stream();
            let mut buf = Vec::new();
            while let Some(chunk) = stream.next().await {
                buf.extend_from_slice(&chunk?);
                while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=pos).collect();
                    let line = String::from_utf8_lossy(&line);
                    if let Some(data) = line.trim().strip_prefix("data:") {
                        if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                            if v.get("id").and_then(|i| i.as_u64()) == want_id {
                                return Ok(Some(v));
                            }
                        }
                    }
                }
            }
            bail!("SSE stream ended without a response")
        } else {
            let v: Value = resp.json().await.context("invalid JSON response")?;
            // Batch responses are allowed by older servers.
            if let Some(arr) = v.as_array() {
                return Ok(arr.iter().find(|m| m.get("id").and_then(|i| i.as_u64()) == want_id).cloned());
            }
            Ok(Some(v))
        }
    }

    pub async fn shutdown(&self) {
        match &self.transport {
            Transport::Stdio { child, .. } => {
                let _ = child.lock().await.kill().await;
            }
            Transport::Http { http, url, session, headers } => {
                let sid = session.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(sid) = sid {
                    let mut req = http.delete(url).header("Mcp-Session-Id", sid);
                    for (k, v) in headers {
                        req = req.header(k, v);
                    }
                    let _ = req.timeout(Duration::from_secs(3)).send().await;
                }
            }
        }
    }
}

/// Flatten an MCP tool result into text.
pub fn result_to_text(r: &Value) -> String {
    let mut parts = vec![];
    if let Some(content) = r.get("content").and_then(|c| c.as_array()) {
        for c in content {
            match c.get("type").and_then(|t| t.as_str()) {
                Some("text") => parts.push(c.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string()),
                Some("image") => parts.push("[image returned; not shown to the text model]".into()),
                Some("audio") => parts.push("[audio returned]".into()),
                Some("resource") => {
                    let res = &c["resource"];
                    let t = res.get("text").and_then(|t| t.as_str()).unwrap_or("");
                    parts.push(format!("[resource {}]\n{t}", res.get("uri").and_then(|u| u.as_str()).unwrap_or("")));
                }
                Some("resource_link") => parts.push(format!("[link] {}", c.get("uri").and_then(|u| u.as_str()).unwrap_or(""))),
                _ => {}
            }
        }
    }
    if parts.is_empty() {
        if let Some(sc) = r.get("structuredContent") {
            parts.push(sc.to_string());
        }
    }
    let s = parts.join("\n");
    if s.chars().count() > MAX_RESULT_CHARS {
        let mut t: String = s.chars().take(MAX_RESULT_CHARS).collect();
        t.push_str("\n…[truncated]");
        t
    } else {
        s
    }
}

/// Model-facing tool name: `mcp_<server>_<tool>`, restricted to [A-Za-z0-9_-], max 64.
pub fn exposed_name(server: &str, tool: &str) -> String {
    let raw = format!("mcp_{server}_{tool}");
    raw.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(64).collect()
}

/// Simplify a JSON schema for small models: drop noise keys, cap description length.
pub fn slim_schema(schema: &Value) -> Value {
    let mut s = if schema.is_object() { schema.clone() } else { json!({"type": "object", "properties": {}}) };
    if let Some(o) = s.as_object_mut() {
        o.remove("$schema");
        o.remove("additionalProperties");
        o.remove("$id");
        o.entry("type").or_insert(json!("object"));
        o.entry("properties").or_insert(json!({}));
        if let Some(props) = o.get_mut("properties").and_then(|p| p.as_object_mut()) {
            for (_, p) in props.iter_mut() {
                if let Some(d) = p.get_mut("description") {
                    if let Some(t) = d.as_str() {
                        *d = json!(t.chars().take(160).collect::<String>());
                    }
                }
            }
        }
    }
    s
}

#[derive(Serialize, Clone, Debug)]
pub struct ServerStatus {
    pub name: String,
    pub connected: bool,
    pub connecting: bool,
    pub error: Option<String>,
    pub tools: Vec<McpTool>,
    pub server_info: Value,
}

/// Holds live connections. Configs live in Settings (+ plugins).
#[derive(Default)]
pub struct McpManager {
    clients: tokio::sync::RwLock<HashMap<String, Arc<McpClient>>>,
    errors: Mutex<HashMap<String, String>>,
    connecting: Mutex<std::collections::HashSet<String>>,
    pub logs: Logs,
}

impl McpManager {
    pub async fn connect(&self, cfg: &McpServerConfig, http: reqwest::Client) -> Result<()> {
        self.disconnect(&cfg.name).await;
        self.connecting.lock().unwrap_or_else(|e| e.into_inner()).insert(cfg.name.clone());
        let r = McpClient::connect(cfg, http, self.logs.clone()).await;
        self.connecting.lock().unwrap_or_else(|e| e.into_inner()).remove(&cfg.name);
        match r {
            Ok(c) => {
                self.errors.lock().unwrap_or_else(|e| e.into_inner()).remove(&cfg.name);
                self.clients.write().await.insert(cfg.name.clone(), Arc::new(c));
                Ok(())
            }
            Err(e) => {
                let msg = format!("{e:#}");
                log(&self.logs, format!("[{}] error: {msg}", cfg.name));
                self.errors.lock().unwrap_or_else(|e| e.into_inner()).insert(cfg.name.clone(), msg.clone());
                Err(anyhow!(msg))
            }
        }
    }

    pub async fn disconnect(&self, name: &str) {
        if let Some(c) = self.clients.write().await.remove(name) {
            c.shutdown().await;
        }
    }

    /// Bring connections in line with configs: connect enabled ones that changed, drop others.
    pub async fn sync(&self, configs: &[McpServerConfig], http: reqwest::Client, previous: &[McpServerConfig]) {
        let names: Vec<String> = self.clients.read().await.keys().cloned().collect();
        for n in names {
            if !configs.iter().any(|c| c.name == n && c.enabled) {
                self.disconnect(&n).await;
            }
        }
        for c in configs.iter().filter(|c| c.enabled) {
            let unchanged = previous.iter().any(|p| p == c) && self.clients.read().await.contains_key(&c.name);
            if !unchanged {
                let _ = self.connect(c, http.clone()).await;
            }
        }
    }

    pub async fn status(&self, configs: &[McpServerConfig]) -> Vec<ServerStatus> {
        let clients = self.clients.read().await;
        let errors = self.errors.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let connecting = self.connecting.lock().unwrap_or_else(|e| e.into_inner()).clone();
        configs
            .iter()
            .map(|c| {
                let cl = clients.get(&c.name);
                ServerStatus {
                    name: c.name.clone(),
                    connected: cl.is_some(),
                    connecting: connecting.contains(&c.name),
                    error: if cl.is_some() { None } else { errors.get(&c.name).cloned() },
                    tools: cl.map(|x| x.tools.clone()).unwrap_or_default(),
                    server_info: cl.map(|x| x.server_info.clone()).unwrap_or(Value::Null),
                }
            })
            .collect()
    }

    /// All connected (server, tool) pairs.
    pub async fn all_tools(&self) -> Vec<(String, McpTool)> {
        let clients = self.clients.read().await;
        let mut v = vec![];
        for (name, c) in clients.iter() {
            for t in &c.tools {
                v.push((name.clone(), t.clone()));
            }
        }
        v.sort_by(|a, b| (&a.0, &a.1.name).cmp(&(&b.0, &b.1.name)));
        v
    }

    pub async fn call(&self, server: &str, tool: &str, args: Value) -> Result<String> {
        let c = self.clients.read().await.get(server).cloned().ok_or_else(|| anyhow!("MCP server '{server}' is not connected"))?;
        c.call_tool(tool, args).await
    }

    pub fn logs(&self, tail: usize) -> Vec<String> {
        let l = self.logs.lock().unwrap_or_else(|e| e.into_inner());
        l.iter().rev().take(tail).rev().cloned().collect()
    }

    pub async fn shutdown_all(&self) {
        let all: Vec<_> = self.clients.write().await.drain().map(|(_, c)| c).collect();
        for c in all {
            c.shutdown().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_standard_config() {
        let cfg = r#"{"mcpServers": {
            "filesystem": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"]},
            "remote api": {"url": "https://example.com/mcp", "headers": {"Authorization": "Bearer x"}},
            "off": {"command": "foo", "disabled": true}
        }}"#;
        let v = parse_config_json(cfg).unwrap();
        assert_eq!(v.len(), 3);
        let fs = v.iter().find(|c| c.name == "filesystem").unwrap();
        assert_eq!(fs.transport, "stdio");
        assert_eq!(fs.args.len(), 3);
        assert_eq!(fs.approval, "ask");
        let r = v.iter().find(|c| c.name == "remote-api").unwrap();
        assert_eq!(r.transport, "http");
        assert_eq!(r.headers["Authorization"], "Bearer x");
        assert!(!v.iter().find(|c| c.name == "off").unwrap().enabled);
        assert!(parse_config_json(r#"{"mcpServers": {"x": {"url": "file:///etc"}}}"#).is_err());
    }

    #[test]
    fn names_and_results() {
        assert_eq!(exposed_name("git hub", "create.issue"), "mcp_git_hub_create_issue");
        assert!(exposed_name("a", &"x".repeat(100)).len() <= 64);
        let r = json!({"content": [{"type": "text", "text": "hello"}, {"type": "image", "data": "..."}]});
        assert_eq!(result_to_text(&r), "hello\n[image returned; not shown to the text model]");
        let s = slim_schema(&json!({"$schema": "x", "type": "object", "additionalProperties": false, "properties": {"a": {"type": "string", "description": "d".repeat(500)}}}));
        assert!(s.get("$schema").is_none());
        assert_eq!(s["properties"]["a"]["description"].as_str().unwrap().len(), 160);
    }
}
