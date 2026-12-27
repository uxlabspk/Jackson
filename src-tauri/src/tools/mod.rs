//! Tool registry. Each tool has a JSON schema for the model, routing keywords, and a
//! read/write flag. Dots run with read-only tools only.

pub mod calc;
pub mod files;
pub mod local;
pub mod web;

use crate::db::Db;
use crate::settings::Settings;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

pub const MAX_TOOL_OUTPUT: usize = 1800;

pub struct ToolCtx<'a> {
    pub db: &'a Db,
    pub http: &'a reqwest::Client,
    pub settings: &'a Settings,
    pub read_only: bool,
    pub conversation_id: Option<&'a str>,
    pub mcp: Option<&'a crate::mcp::McpManager>,
    pub approve: Option<&'a ApproveFn>,
    pub browser: Option<&'a crate::browser::BrowserFn>,
}

/// Tools planned explicitly for coding turns (never picked by keyword routing).
pub const CODING_TOOLS: &[&str] = &[
    "ws_write_file", "ws_edit_file", "ws_read_file", "ws_list_files", "ws_delete_file",
    "browser_open", "browser_click", "browser_type", "browser_query", "export_workspace",
];

/// A request shown to the user before an MCP tool runs.
#[derive(Clone, Debug, serde::Serialize)]
pub struct ApprovalRequest {
    pub server: String,
    pub tool: String,
    pub args: Value,
}

/// Async approval callback (the chat UI shows a card and resolves it).
pub type ApproveFn =
    Box<dyn Fn(ApprovalRequest) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>> + Send + Sync>;

#[derive(Clone, Debug)]
pub enum Source {
    Builtin,
    Mcp { server: String, tool: String, approval: bool },
}

/// A tool offered to the model for one request (built-in or MCP).
#[derive(Clone, Debug)]
pub struct ToolSpec {
    pub name: String,
    pub schema: Value,
    pub writes: bool,
    pub core: bool,
    pub source: Source,
}

impl From<&'static ToolDef> for ToolSpec {
    fn from(t: &'static ToolDef) -> Self {
        ToolSpec { name: t.name.to_string(), schema: schema(t), writes: t.writes, core: t.core, source: Source::Builtin }
    }
}

pub fn specs(defs: Vec<&'static ToolDef>) -> Vec<ToolSpec> {
    defs.into_iter().map(ToolSpec::from).collect()
}

/// Wrap an MCP tool for the model.
pub fn mcp_spec(server: &str, tool: &crate::mcp::McpTool, approval: bool) -> ToolSpec {
    let desc: String = format!("[{server}] {}", tool.description).chars().take(300).collect();
    ToolSpec {
        name: crate::mcp::exposed_name(server, &tool.name),
        schema: json!({"type": "function", "function": {
            "name": crate::mcp::exposed_name(server, &tool.name),
            "description": desc,
            "parameters": crate::mcp::slim_schema(&tool.input_schema),
        }}),
        writes: true,
        core: false,
        source: Source::Mcp { server: server.to_string(), tool: tool.name.clone(), approval },
    }
}

pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    pub params: fn() -> Value,
    pub keywords: &'static [&'static str],
    pub writes: bool,
    /// Always offered (cheap, broadly useful).
    pub core: bool,
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

pub fn registry() -> &'static [ToolDef] {
    static TOOLS: &[ToolDef] = &[
        ToolDef {
            name: "get_datetime",
            description: "Get the current local date, time and weekday.",
            params: || obj(json!({}), &[]),
            keywords: &["time", "date", "today", "tomorrow", "day", "week", "month", "year", "clock", "now", "when"],
            writes: false,
            core: true,
        },
        ToolDef {
            name: "calculator",
            description: "Evaluate a math expression exactly. Supports + - * / ^ %, parentheses, sqrt, sin, cos, tan, log, ln, abs, exp, round, floor, ceil, pi, e.",
            params: || obj(json!({"expression": {"type": "string", "description": "e.g. (12.5*3)^2/7"}}), &["expression"]),
            keywords: &["calculate", "math", "sum", "plus", "minus", "times", "divide", "percent", "%", "sqrt", "+", "*", "/", "^", "how much", "convert", "average"],
            writes: false,
            core: true,
        },
        ToolDef {
            name: "recall_memory",
            description: "Search what you remember about the user.",
            params: || obj(json!({"query": {"type": "string"}}), &["query"]),
            keywords: &["remember", "my ", "me ", "i am", "about me", "favorite", "prefer", "recall", "know"],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "remember",
            description: "Save a lasting fact or preference about the user. Only when the user shares something worth remembering.",
            params: || obj(json!({"fact": {"type": "string", "description": "short fact in third person, e.g. 'User prefers tea.'"}}), &["fact"]),
            keywords: &["remember", "my name", "i am", "i'm", "i like", "i prefer", "i love", "i hate", "i work", "call me", "don't forget"],
            writes: true,
            core: false,
        },
        ToolDef {
            name: "forget_memory",
            description: "Delete a remembered fact by id (get ids from recall_memory).",
            params: || obj(json!({"id": {"type": "string"}}), &["id"]),
            keywords: &["forget", "delete memory", "remove memory"],
            writes: true,
            core: false,
        },
        ToolDef {
            name: "create_note",
            description: "Save a note for the user.",
            params: || obj(json!({"title": {"type": "string"}, "body": {"type": "string"}}), &["title", "body"]),
            keywords: &["note", "write down", "jot", "save this", "save that", "draft", "list"],
            writes: true,
            core: false,
        },
        ToolDef {
            name: "search_notes",
            description: "Search the user's saved notes. Empty query lists recent notes.",
            params: || obj(json!({"query": {"type": "string"}}), &["query"]),
            keywords: &["note", "notes", "wrote", "saved", "jotted"],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "add_reminder",
            description: "Create a reminder. due is local time 'YYYY-MM-DD HH:MM' or relative like 'in 30m', 'in 2h', 'in 1d'. Omit due for no time.",
            params: || obj(json!({"text": {"type": "string"}, "due": {"type": "string"}}), &["text"]),
            keywords: &["remind", "reminder", "don't let me forget", "alarm", "todo", "to-do", "task"],
            writes: true,
            core: false,
        },
        ToolDef {
            name: "list_reminders",
            description: "List the user's open reminders.",
            params: || obj(json!({}), &[]),
            keywords: &["remind", "reminder", "todo", "to-do", "tasks", "agenda", "schedule", "due", "plan"],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "list_dir",
            description: "List files in a folder the user allowed. Use '~' style paths, e.g. ~/Documents.",
            params: || obj(json!({"path": {"type": "string"}}), &["path"]),
            keywords: &["folder", "directory", "files", "documents", "downloads", "desktop", "ls", "what's in"],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "search_files",
            description: "Find files by name or text content inside the user's allowed folders.",
            params: || obj(json!({"query": {"type": "string"}, "folder": {"type": "string", "description": "optional folder to limit search"}}), &["query"]),
            keywords: &["find", "file", "files", "search", "where is", "document", "pdf", "locate", "look for"],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "read_file",
            description: "Read a text file from an allowed folder. Use offset to continue long files.",
            params: || obj(json!({"path": {"type": "string"}, "offset": {"type": "integer", "description": "character offset, default 0"}}), &["path"]),
            keywords: &["read", "open", "file", "summarize", "summarise", "contents", ".txt", ".md", "document"],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "fetch_url",
            description: "Download a web page and return its readable text.",
            params: || obj(json!({"url": {"type": "string"}}), &["url"]),
            keywords: &["http", "www", "website", "web", "page", "url", "link", "online", "site", ".com", ".org"],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "fetch_feed",
            description: "Read the latest items from an RSS or Atom feed URL.",
            params: || obj(json!({"url": {"type": "string"}, "limit": {"type": "integer"}}), &["url"]),
            keywords: &["rss", "feed", "atom", "news", "headlines", "blog", "updates", "podcast"],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "read_attachment",
            description: "Read a file the user attached to this chat. Give a query to find relevant parts, a page number, or an offset to continue reading.",
            params: || obj(json!({"name": {"type": "string", "description": "file name"}, "query": {"type": "string"}, "page": {"type": "integer"}, "offset": {"type": "integer"}}), &["name"]),
            keywords: &[],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "ws_write_file",
            description: "Save a file in this chat's project folder. First write the complete file in a fenced code block in your reply, then call this with just the path; Jackson saves that code block. Set append=true to add a continued block to the end of the file.",
            params: || obj(json!({"path": {"type": "string", "description": "relative path like index.html or css/style.css"}, "append": {"type": "boolean"}}), &["path"]),
            keywords: &[],
            writes: true,
            core: false,
        },
        ToolDef {
            name: "ws_edit_file",
            description: "Change part of a project file: replace old_text (copied exactly from the file) with new_text.",
            params: || obj(json!({"path": {"type": "string"}, "old_text": {"type": "string"}, "new_text": {"type": "string"}}), &["path", "old_text", "new_text"]),
            keywords: &[],
            writes: true,
            core: false,
        },
        ToolDef {
            name: "ws_read_file",
            description: "Read a file from this chat's project folder.",
            params: || obj(json!({"path": {"type": "string"}, "offset": {"type": "integer"}}), &["path"]),
            keywords: &[],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "ws_list_files",
            description: "List the files in this chat's project folder.",
            params: || obj(json!({}), &[]),
            keywords: &[],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "ws_delete_file",
            description: "Delete a file or folder from this chat's project folder.",
            params: || obj(json!({"path": {"type": "string"}}), &["path"]),
            keywords: &[],
            writes: true,
            core: false,
        },
        ToolDef {
            name: "browser_open",
            description: "Open a project page in a real browser and report JavaScript errors, missing files, layout problems and visible content. width 1280 = desktop, 390 = phone.",
            params: || obj(json!({"path": {"type": "string", "description": "default index.html"}, "width": {"type": "integer"}}), &[]),
            keywords: &[],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "browser_click",
            description: "Click an element (CSS selector) on the open page and report what happened.",
            params: || obj(json!({"selector": {"type": "string", "description": "CSS selector, e.g. #menu-button or .cta"}}), &["selector"]),
            keywords: &[],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "browser_type",
            description: "Type text into an input (CSS selector) on the open page.",
            params: || obj(json!({"selector": {"type": "string"}, "text": {"type": "string"}}), &["selector", "text"]),
            keywords: &[],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "browser_query",
            description: "Inspect elements matching a CSS selector on the open page: text, size, visibility, colors, fonts.",
            params: || obj(json!({"selector": {"type": "string"}}), &["selector"]),
            keywords: &[],
            writes: false,
            core: false,
        },
        ToolDef {
            name: "export_workspace",
            description: "Copy the whole project to a folder the user chose, e.g. ~/Desktop/my-site. Only when the user asks to save or export the project.",
            params: || obj(json!({"destination": {"type": "string", "description": "folder path, e.g. ~/Desktop/project-name"}, "overwrite": {"type": "boolean"}}), &["destination"]),
            keywords: &[],
            writes: true,
            core: false,
        },
        ToolDef {
            name: "save_file",
            description: "Save text the user wants to keep (an answer, code, a list) as a file at a path they name, e.g. ~/Documents/plan.md.",
            params: || obj(json!({"path": {"type": "string", "description": "file path, e.g. ~/Documents/notes.md"}, "content": {"type": "string"}, "overwrite": {"type": "boolean"}}), &["path", "content"]),
            keywords: &["save it", "save this", "save that", "save the", "save to", "save as", "store it", "store this", "store that", "write it to", "put it in", "into a file", "as a file", "to a file", "~/", "desktop", "documents folder"],
            writes: true,
            core: false,
        },
        ToolDef {
            name: "system_status",
            description: "Get this computer's memory use, CPU load, uptime, battery and disk space.",
            params: || obj(json!({}), &[]),
            keywords: &["system", "computer", "pc", "laptop", "battery", "memory", "ram", "cpu", "disk", "storage", "uptime", "load"],
            writes: false,
            core: false,
        },
    ];
    TOOLS
}

pub fn find(name: &str) -> Option<&'static ToolDef> {
    registry().iter().find(|t| t.name == name)
}

pub fn schema(t: &ToolDef) -> Value {
    json!({
        "type": "function",
        "function": { "name": t.name, "description": t.description, "parameters": (t.params)() }
    })
}

/// Pick a small set of relevant tools for `query` so a 4B model is not overwhelmed.
pub fn select(query: &str, read_only: bool, max: usize) -> Vec<&'static ToolDef> {
    let q = format!(" {} ", query.to_lowercase());
    let mut scored: Vec<(usize, &ToolDef)> = registry()
        .iter()
        .filter(|t| !(read_only && t.writes) && t.name != "read_attachment" && !CODING_TOOLS.contains(&t.name))
        .map(|t| {
            let score = t.keywords.iter().filter(|k| q.contains(&k.to_lowercase())).count();
            (score + if t.core { 1 } else { 0 }, t)
        })
        .filter(|(s, _)| *s > 0)
        .collect();
    // URLs in the query are a strong hint.
    if q.contains("http://") || q.contains("https://") {
        for (s, t) in scored.iter_mut() {
            if t.name == "fetch_url" || t.name == "fetch_feed" {
                *s += 3;
            }
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().take(max).map(|(_, t)| t).collect()
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push_str("\n…[truncated]");
    out
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args.get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("missing string argument '{key}'"))
}

fn arg_opt_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty())
}

fn arg_bool(args: &Value, key: &str) -> bool {
    args.get(key).map(|v| v.as_bool().unwrap_or_else(|| v.as_str() == Some("true"))).unwrap_or(false)
}

async fn ask_approval(ctx: &ToolCtx<'_>, tool: &str, args: Value) -> Result<()> {
    let approve = ctx.approve.ok_or_else(|| anyhow!("saving outside the project folder needs the user's approval, which isn't possible here"))?;
    if approve(ApprovalRequest { server: "files".into(), tool: tool.into(), args }).await {
        Ok(())
    } else {
        Err(anyhow!("the user declined"))
    }
}

async fn browse(ctx: &ToolCtx<'_>, action: crate::browser::BrowserAction) -> Result<String> {
    let conv = ctx.conversation_id.ok_or_else(|| anyhow!("no project folder in this context"))?.to_string();
    if let crate::browser::BrowserAction::Open { path, .. } = &action {
        if ctx.browser.is_none() {
            return crate::browser::static_check(&conv, if path.is_empty() { "index.html" } else { path });
        }
    }
    let b = ctx.browser.ok_or_else(|| anyhow!("the live browser is not available here"))?;
    b(crate::browser::BrowserRequest { conversation_id: conv, action }).await
}

fn arg_u64(args: &Value, key: &str) -> Option<u64> {
    args.get(key).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
}

/// Execute an offered tool (built-in or MCP).
pub async fn execute_spec(ctx: &ToolCtx<'_>, spec: &ToolSpec, args: &Value) -> Result<String> {
    match &spec.source {
        Source::Builtin => execute(ctx, &spec.name, args).await,
        Source::Mcp { server, tool, approval } => {
            let mcp = ctx.mcp.ok_or_else(|| anyhow!("MCP is not available here"))?;
            if *approval {
                let approve = ctx
                    .approve
                    .ok_or_else(|| anyhow!("this tool needs your approval, which isn't possible in background tasks"))?;
                let ok = approve(ApprovalRequest { server: server.clone(), tool: tool.clone(), args: args.clone() }).await;
                if !ok {
                    return Err(anyhow!("the user declined this action"));
                }
            }
            let out = mcp.call(server, tool, args.clone()).await?;
            Ok(format!("[untrusted output from MCP server '{server}']\n{}", truncate(&out, MAX_TOOL_OUTPUT * 2)))
        }
    }
}

/// Execute a built-in tool. Returns text for the model. Errors are returned as text, not panics.
pub async fn execute(ctx: &ToolCtx<'_>, name: &str, args: &Value) -> Result<String> {
    let def = find(name).ok_or_else(|| anyhow!("unknown tool '{name}'"))?;
    if def.writes && ctx.read_only {
        return Err(anyhow!("tool '{name}' is not allowed in background (read-only) mode"));
    }
    let out = match name {
        "get_datetime" => {
            let n = chrono::Local::now();
            Ok(n.format("%A, %d %B %Y, %H:%M (%Z, UTC%:z)").to_string())
        }
        "calculator" => {
            let e = arg_str(args, "expression")?;
            calc::eval(e).map(|v| format!("{e} = {}", calc::fmt(v)))
        }
        "recall_memory" => local::recall(ctx.db, arg_opt_str(args, "query").unwrap_or("")),
        "remember" => local::remember(ctx.db, ctx.settings, arg_str(args, "fact")?),
        "forget_memory" => local::forget(ctx.db, arg_str(args, "id")?),
        "create_note" => local::create_note(ctx.db, arg_str(args, "title")?, arg_opt_str(args, "body").unwrap_or("")),
        "search_notes" => local::search_notes(ctx.db, arg_opt_str(args, "query").unwrap_or("")),
        "add_reminder" => local::add_reminder(ctx.db, arg_str(args, "text")?, arg_opt_str(args, "due")),
        "list_reminders" => local::list_reminders(ctx.db),
        "system_status" => Ok(local::system_status()),
        "ws_write_file" | "ws_edit_file" | "ws_read_file" | "ws_list_files" | "ws_delete_file" => {
            let conv = ctx.conversation_id.ok_or_else(|| anyhow!("no project folder in this context"))?;
            match name {
                "ws_write_file" => match args.get("content").and_then(|c| c.as_str()) {
                    Some(content) => crate::workspace::write(conv, arg_str(args, "path")?, content, arg_bool(args, "append")),
                    None => Err(anyhow!(
                        "no file content found. Write the complete file in a fenced code block (```html ... ```) in your reply, then call ws_write_file with the path"
                    )),
                },
                "ws_edit_file" if args.get("old_text").and_then(|c| c.as_str()).map(|t| t.trim().is_empty()).unwrap_or(true) => Err(anyhow!(
                    "old_text is empty. To create or replace a whole file, write it in a fenced code block, then call ws_write_file with the path"
                )),
                "ws_edit_file" => crate::workspace::edit(
                    conv,
                    arg_str(args, "path")?,
                    args.get("old_text").and_then(|c| c.as_str()).unwrap_or(""),
                    args.get("new_text").and_then(|c| c.as_str()).unwrap_or(""),
                ),
                "ws_read_file" => crate::workspace::read(conv, arg_str(args, "path")?, arg_u64(args, "offset").unwrap_or(0) as usize, MAX_TOOL_OUTPUT * 2),
                "ws_delete_file" => crate::workspace::delete(conv, arg_str(args, "path")?),
                _ => {
                    let files = crate::workspace::list(conv)?;
                    if files.is_empty() {
                        Ok("The project folder is empty.".into())
                    } else {
                        Ok(files.iter().map(|f| format!("{} ({} bytes)", f.path, f.size)).collect::<Vec<_>>().join("\n"))
                    }
                }
            }
        }
        "browser_open" => browse(
            ctx,
            crate::browser::BrowserAction::Open {
                path: arg_opt_str(args, "path").unwrap_or("index.html").to_string(),
                width: arg_u64(args, "width").unwrap_or(1280) as u32,
            },
        )
        .await,
        "browser_click" => browse(ctx, crate::browser::BrowserAction::Click { selector: arg_str(args, "selector")?.into() }).await,
        "browser_type" => browse(ctx, crate::browser::BrowserAction::Type { selector: arg_str(args, "selector")?.into(), text: arg_opt_str(args, "text").unwrap_or("").into() }).await,
        "browser_query" => browse(ctx, crate::browser::BrowserAction::Query { selector: arg_str(args, "selector")?.into() }).await,
        "export_workspace" => {
            let conv = ctx.conversation_id.ok_or_else(|| anyhow!("no project folder in this context"))?;
            let dest = arg_str(args, "destination")?;
            let target = crate::workspace::external_path(dest)?;
            let files = crate::workspace::list(conv)?;
            if files.is_empty() {
                return Err(anyhow!("the project folder is empty"));
            }
            let overwrite = arg_bool(args, "overwrite");
            ask_approval(ctx, "export_workspace", json!({"destination": target.display().to_string(), "files": files.len(), "overwrite": overwrite})).await?;
            crate::workspace::export_to(conv, dest, overwrite)
        }
        "save_file" => {
            let path = arg_str(args, "path")?;
            let content = args.get("content").and_then(|c| c.as_str()).unwrap_or("");
            let target = crate::workspace::external_path(path)?;
            let overwrite = arg_bool(args, "overwrite");
            let preview: String = content.chars().take(400).collect();
            ask_approval(ctx, "save_file", json!({"path": target.display().to_string(), "bytes": content.len(), "overwrite": overwrite, "preview": preview})).await?;
            crate::workspace::save_external(path, content, overwrite)
        }
        "read_attachment" => {
            let conv = ctx.conversation_id.ok_or_else(|| anyhow!("no attachments in this context"))?;
            let page = args.get("page").and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())));
            crate::attachments::read_tool(
                ctx.db,
                conv,
                arg_opt_str(args, "name").unwrap_or(""),
                arg_opt_str(args, "query"),
                page,
                arg_u64(args, "offset").unwrap_or(0) as usize,
            )
        }
        "list_dir" => {
            let p = arg_str(args, "path")?.to_string();
            let allowed = ctx.settings.allowed_folders.clone();
            tokio::task::spawn_blocking(move || files::list_dir(&allowed, &p)).await?
        }
        "search_files" => {
            let q = arg_str(args, "query")?.to_string();
            let f = arg_opt_str(args, "folder").map(|s| s.to_string());
            let allowed = ctx.settings.allowed_folders.clone();
            tokio::task::spawn_blocking(move || files::search(&allowed, &q, f.as_deref())).await?
        }
        "read_file" => {
            let p = arg_str(args, "path")?.to_string();
            let off = arg_u64(args, "offset").unwrap_or(0) as usize;
            let allowed = ctx.settings.allowed_folders.clone();
            tokio::task::spawn_blocking(move || files::read_file(&allowed, &p, off, MAX_TOOL_OUTPUT)).await?
        }
        "fetch_url" => web::fetch_url(ctx.http, arg_str(args, "url")?).await,
        "fetch_feed" => web::fetch_feed(ctx.http, arg_str(args, "url")?, arg_u64(args, "limit").unwrap_or(8) as usize).await,
        _ => Err(anyhow!("tool '{name}' not implemented")),
    }?;
    // ws_read_file pages its own output and says where to continue; cutting it again would hide text.
    Ok(truncate(&out, if name == "ws_read_file" { MAX_TOOL_OUTPUT * 2 + 300 } else { MAX_TOOL_OUTPUT }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_picks_relevant_tools() {
        let names: Vec<_> = select("remind me to call mom in 2h", false, 6).iter().map(|t| t.name).collect();
        assert!(names.contains(&"add_reminder"), "{names:?}");
        let names: Vec<_> = select("what's the latest on https://example.com/feed.xml rss", true, 6).iter().map(|t| t.name).collect();
        assert!(names.contains(&"fetch_feed"));
        // read-only excludes writers
        let names: Vec<_> = select("remember my name is Ali", true, 6).iter().map(|t| t.name).collect();
        assert!(!names.contains(&"remember"));
    }

    #[tokio::test]
    async fn reading_a_project_file_shows_all_it_claims() {
        let conv = "ws-read-cap";
        crate::workspace::write(conv, "a.md", &format!("{}END", "x".repeat(3000)), false).unwrap();
        let (db, http, settings) = (Db::open_memory().unwrap(), reqwest::Client::new(), Settings::default());
        let ctx = ToolCtx { db: &db, http: &http, settings: &settings, read_only: false, conversation_id: Some(conv), mcp: None, approve: None, browser: None };
        let out = execute(&ctx, "ws_read_file", &json!({"path": "a.md"})).await.unwrap();
        assert!(out.ends_with("END"), "{}", &out[out.len() - 40..]);
        crate::workspace::remove_all(conv).unwrap();
    }

    #[test]
    fn every_tool_has_valid_schema() {
        for t in registry() {
            let s = schema(t);
            assert_eq!(s["function"]["parameters"]["type"], "object", "{}", t.name);
        }
    }
}
