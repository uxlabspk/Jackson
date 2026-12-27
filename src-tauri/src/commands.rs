//! Tauri commands: the typed API between the React UI and the Rust core.

use crate::agent::{self, LoopEvent};
use crate::db::{self, Conversation, Dot, DotRun, Memory, Message, Note, Reminder};
use crate::prompts;
use crate::scheduler;
use crate::server;
use crate::office::Kind;
use crate::settings::Settings;
use crate::tools;
use crate::AppState;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

type R<T> = Result<T, String>;
type St<'a> = State<'a, Arc<AppState>>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

// ---------------- settings ----------------

#[tauri::command]
pub fn get_settings(state: St) -> Settings {
    Settings::load(&state.db)
}

#[tauri::command]
pub fn save_settings(app: AppHandle, state: St, settings: Settings) -> R<()> {
    let old = Settings::load(&state.db);
    settings.save(&state.db).map_err(e)?;
    if old.hotkey != settings.hotkey {
        crate::register_hotkey(&app, &old.hotkey, &settings.hotkey);
    }
    Ok(())
}

// ---------------- server ----------------

#[derive(Serialize)]
pub struct ServerStatus {
    provider: String,
    managed_running: bool,
    healthy: bool,
    error: Option<String>,
    info: Value,
}

#[tauri::command]
pub async fn server_status(state: St<'_>) -> R<ServerStatus> {
    let s = Settings::load(&state.db);
    let managed_running = state.server.running().await;
    let (healthy, error) = match crate::llm::health(&state.http, &s).await {
        Ok(_) => (true, None),
        Err(err) => (false, Some(err.to_string())),
    };
    let info = if healthy { crate::llm::info(&state.http, &s).await.unwrap_or(json!({})) } else { json!({}) };
    Ok(ServerStatus { provider: s.provider.clone(), managed_running, healthy, error, info })
}

/// Chat models available to this Gemini key (the key may not be saved yet).
#[tauri::command]
pub async fn gemini_models(state: St<'_>, api_key: String) -> R<Vec<String>> {
    let s = Settings::load(&state.db);
    crate::llm::gemini_models(&state.http, &s.gemini_url, &api_key).await.map_err(e)
}

#[tauri::command]
pub fn server_detect() -> server::Detected {
    server::detect()
}

#[tauri::command]
pub async fn server_start(state: St<'_>) -> R<()> {
    let mut s = Settings::load(&state.db);
    // Keep the client URL in sync with the managed port.
    s.server_url = format!("http://127.0.0.1:{}", s.port);
    s.save(&state.db).map_err(e)?;
    state.server.start(&s).await.map_err(e)
}

#[tauri::command]
pub async fn server_stop(state: St<'_>) -> R<()> {
    state.server.stop().await;
    Ok(())
}

#[tauri::command]
pub fn server_logs(state: St, tail: Option<usize>) -> Vec<String> {
    state.server.logs(tail.unwrap_or(400))
}

/// One-shot test that the model answers. Returns the reply and speed.
#[tauri::command]
pub async fn test_inference(state: St<'_>) -> R<Value> {
    let s = Settings::load(&state.db);
    let msgs = vec![
        json!({"role": "system", "content": "You are Jackson. Reply in one short sentence."}),
        json!({"role": "user", "content": "Say hello and tell me you are ready."}),
    ];
    let c = crate::llm::chat_stream(&state.http, &s, &msgs, &[], Some(64), Arc::new(AtomicBool::new(false)), |_| {})
        .await
        .map_err(e)?;
    let (content, _) = agent::split_think(&c.content, &c.reasoning);
    Ok(json!({"reply": content, "stats": c.stats}))
}

// ---------------- conversations ----------------

#[tauri::command]
pub fn list_conversations(state: St) -> R<Vec<Conversation>> {
    state.db.list_conversations().map_err(e)
}

#[tauri::command]
pub fn get_messages(state: St, conversation_id: String) -> R<Vec<Message>> {
    state.db.get_messages(&conversation_id).map_err(e)
}

#[tauri::command]
pub fn rename_conversation(state: St, id: String, title: String) -> R<()> {
    state.db.rename_conversation(&id, title.trim()).map_err(e)
}

#[tauri::command]
pub fn pin_conversation(state: St, id: String, pinned: bool) -> R<()> {
    state.db.pin_conversation(&id, pinned).map_err(e)
}

#[tauri::command]
pub fn delete_conversation(state: St, id: String) -> R<()> {
    state.db.delete_conversation(&id).map_err(e)?;
    crate::workspace::remove_all(&id).map_err(e)
}

#[tauri::command]
pub fn export_conversation(state: St, id: String) -> R<String> {
    let msgs = state.db.get_messages(&id).map_err(e)?;
    let mut md = String::new();
    for m in msgs {
        match m.role.as_str() {
            "user" => md.push_str(&format!("**You:** {}\n\n", m.content)),
            "assistant" if m.tool_calls.is_none() => md.push_str(&format!("**Jackson:** {}\n\n", m.content)),
            _ => {}
        }
    }
    Ok(md)
}

fn title_from(text: &str) -> String {
    let t: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = t.chars().take(48).collect();
    if t.chars().count() > 48 {
        out.push('…');
    }
    if out.is_empty() {
        "New chat".into()
    } else {
        out
    }
}

#[derive(Serialize)]
pub struct RunStarted {
    run_id: String,
    conversation_id: String,
    user_message: Option<Message>,
}

fn insert_user(state: &AppState, conversation_id: &str, text: &str) -> R<Message> {
    let m = Message {
        id: db::new_id(),
        conversation_id: conversation_id.to_string(),
        role: "user".into(),
        content: text.to_string(),
        created_at: db::now(),
        ..Default::default()
    };
    state.db.insert_message(&m).map_err(e)?;
    Ok(m)
}

fn start_run(app: AppHandle, state: Arc<AppState>, conversation_id: String) -> String {
    let run_id = db::new_id();
    let cancel = Arc::new(AtomicBool::new(false));
    state.runs.lock().unwrap_or_else(|p| p.into_inner()).insert(run_id.clone(), cancel.clone());
    let rid = run_id.clone();
    tauri::async_runtime::spawn(async move {
        run_chat(app, state.clone(), conversation_id, rid.clone(), cancel).await;
        state.runs.lock().unwrap_or_else(|p| p.into_inner()).remove(&rid);
    });
    run_id
}

#[tauri::command]
pub fn send_message(
    app: AppHandle,
    state: St,
    conversation_id: Option<String>,
    text: String,
    attachment_ids: Option<Vec<String>>,
) -> R<RunStarted> {
    let ids = attachment_ids.unwrap_or_default();
    let mut text = text.trim().to_string();
    if text.is_empty() && ids.is_empty() {
        return Err("message is empty".into());
    }
    if text.is_empty() {
        text = "Please look at the attached file(s).".into();
    }
    let conv_id = match conversation_id {
        Some(id) if state.db.conversation_exists(&id).map_err(e)? => id,
        _ => state.db.create_conversation(&title_from(&text)).map_err(e)?.id,
    };
    let mut user = insert_user(&state, &conv_id, &text)?;
    if !ids.is_empty() {
        state.db.link_attachments(&ids, &conv_id, &user.id).map_err(e)?;
        user.attachments = state.db.conversation_attachments(&conv_id).map_err(e)?.into_iter().filter(|a| a.message_id.as_deref() == Some(&user.id)).collect();
    }
    state.db.touch_conversation(&conv_id).map_err(e)?;
    let run_id = start_run(app, state.inner().clone(), conv_id.clone());
    Ok(RunStarted { run_id, conversation_id: conv_id, user_message: Some(user) })
}

/// Drop `from_message_id` and everything after it, optionally replace with new user text, rerun.
#[tauri::command]
pub fn rerun_from(
    app: AppHandle,
    state: St,
    conversation_id: String,
    from_message_id: String,
    new_text: Option<String>,
) -> R<RunStarted> {
    state.db.truncate_from(&conversation_id, &from_message_id).map_err(e)?;
    let user = match new_text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
        Some(t) => Some(insert_user(&state, &conversation_id, &t)?),
        None => None,
    };
    let msgs = state.db.get_messages(&conversation_id).map_err(e)?;
    if msgs.last().map(|m| m.role != "user").unwrap_or(true) {
        return Err("nothing to regenerate".into());
    }
    let run_id = start_run(app, state.inner().clone(), conversation_id.clone());
    Ok(RunStarted { run_id, conversation_id, user_message: user })
}

#[tauri::command]
pub fn stop_run(state: St, run_id: String) {
    if let Some(c) = state.runs.lock().unwrap_or_else(|p| p.into_inner()).get(&run_id) {
        c.store(true, Ordering::Relaxed);
    }
}

async fn run_chat(app: AppHandle, state: Arc<AppState>, conversation_id: String, run_id: String, cancel: Arc<AtomicBool>) {
    let emit = |kind: &str, data: Value| {
        let _ = app.emit(
            "agent://event",
            json!({"run_id": run_id, "conversation_id": conversation_id, "kind": kind, "data": data}),
        );
    };
    let s = Settings::load(&state.db);
    let history = match state.db.get_messages(&conversation_id) {
        Ok(h) => h,
        Err(err) => {
            emit("error", json!({"message": err.to_string()}));
            return;
        }
    };
    let last_msg = history.iter().rev().find(|m| m.role == "user").cloned().unwrap_or_default();

    // Skill: explicit /command or best keyword match (at most one).
    let plugins = crate::plugins::load_all(&s.plugins_disabled);
    let all_skills = crate::skills::load_all(&s.skills_disabled, &crate::plugin_skill_dirs(&plugins));
    let (mut skill, last_user) = crate::skills::select(&all_skills, &last_msg.content);
    let slash = last_msg.content.trim_start().starts_with('/') && skill.is_some();
    let ws_files = crate::workspace::list(&conversation_id).unwrap_or_default();
    // Slides, documents and spreadsheets: the matching skill explains the format to the model.
    let mut office = None;
    if !slash {
        if let Some((kind, asked)) = agent::office_turn(&last_user, &history, &ws_files) {
            if let Some(sk) = all_skills.iter().find(|s| s.enabled && s.id == kind.skill_id()) {
                skill = Some(sk);
                office = asked.then_some(kind);
            }
        }
    } else if let Some(sk) = skill {
        office = [Kind::Slides, Kind::Document, Kind::Sheet].into_iter().find(|k| k.skill_id() == sk.id);
    }
    let file_skill = skill.is_some_and(crate::skills::writes_files);
    // Coding turns (including "continue" after one) keep coding mode even before any file is saved.
    let coding = !file_skill && (prompts::is_coding(&last_user, !ws_files.is_empty()) || agent::was_coding(&history));
    // Keyword skills misfire on long build specs ("minutes", "notes"…): coding turns use only an explicit /skill.
    if coding && !slash {
        skill = None;
    }
    if let Some(sk) = skill {
        emit("skill", json!({"id": sk.id, "name": sk.name}));
    }

    // Attachments in this conversation; the current turn's files go into the prompt.
    let conv_atts = state.db.conversation_attachments(&conversation_id).unwrap_or_default();
    let current_atts: Vec<_> = last_msg.attachments.clone();
    let vision = if current_atts.iter().any(|a| a.kind == "image") {
        crate::llm::info(&state.http, &s).await.ok().and_then(|i| i.pointer("/modalities/vision").and_then(|v| v.as_bool())).unwrap_or(false)
    } else {
        false
    };
    let budget = ((s.context_tokens().saturating_sub(s.max_tokens + 1600)) as f64 * 3.0 * 0.6) as usize;
    let current_user = if current_atts.is_empty() && last_user == last_msg.content {
        None
    } else {
        Some(crate::attachments::compose_user_content(&state.db, &last_user, &current_atts, vision, budget.max(2000)))
    };

    let mcp_cfgs = crate::effective_mcp_configs(&s, &plugins);
    let mcp_tools = state.mcp.all_tools().await;
    let mems = agent::relevant_memories(&state.db, &s, &last_user);
    let offered = agent::plan_turn_full(&last_user, !conv_atts.is_empty(), coding, skill, &mcp_tools, &mcp_cfgs);
    let offered_all = offered.len() >= tools::registry().len();
    // Diagram and HTML hints would only distract from writing an office file.
    let mut system = prompts::chat_system(&s, &mems, !offered.is_empty(), if file_skill { "" } else { &last_user });
    if let Some(sk) = skill {
        system.push_str(&crate::skills::prompt_section(sk));
    }
    if coding {
        system.push_str(prompts::coding_hints());
    }
    let files_mode = coding || file_skill;
    if files_mode && !ws_files.is_empty() {
        let names: Vec<String> = ws_files.iter().take(30).map(|f| f.path.clone()).collect();
        system.push_str(&format!("Project files now: {}\n", names.join(", ")));
    }
    if !conv_atts.is_empty() {
        let names: Vec<&str> = conv_atts.iter().map(|a| a.name.as_str()).collect();
        system.push_str(&format!("\nFiles attached in this chat: {}. Use read_attachment to read more of them.\n", names.join(", ")));
    }
    let messages = agent::build_chat_messages(&system, &history, s.context_tokens(), s.max_tokens, current_user);
    emit("start", json!({"tools": offered.iter().map(|t| t.name.clone()).collect::<Vec<_>>()}));

    // Approval for MCP tools: show a card in the chat and wait (max 3 minutes).
    let approve: tools::ApproveFn = {
        let app = app.clone();
        let state = state.clone();
        let run_id = run_id.clone();
        let conversation_id = conversation_id.clone();
        Box::new(move |req: tools::ApprovalRequest| {
            let app = app.clone();
            let state = state.clone();
            let run_id = run_id.clone();
            let conversation_id = conversation_id.clone();
            Box::pin(async move {
                let id = db::new_id();
                let (tx, rx) = tokio::sync::oneshot::channel();
                state.approvals.lock().unwrap_or_else(|p| p.into_inner()).insert(id.clone(), tx);
                let _ = app.emit(
                    "agent://event",
                    json!({"run_id": run_id, "conversation_id": conversation_id, "kind": "approval",
                           "data": {"id": id, "server": req.server, "tool": req.tool, "args": req.args}}),
                );
                let ok = matches!(tokio::time::timeout(std::time::Duration::from_secs(180), rx).await, Ok(Ok(true)));
                state.approvals.lock().unwrap_or_else(|p| p.into_inner()).remove(&id);
                ok
            })
        })
    };
    let browser: crate::browser::BrowserFn = {
        let app = app.clone();
        let state = state.clone();
        Box::new(move |req| {
            let app = app.clone();
            let state = state.clone();
            Box::pin(async move { state.browser.run(&app, &state.preview, req).await })
        })
    };
    // Coding turns write files and test them: more rounds and a bigger output budget (within context).
    // Files are long: a quarter of the context (3k–8k tokens), never more than what's left after the prompt.
    let coding_tokens = s.max_tokens.max((s.context_tokens() / 4).clamp(3072, 8192)).min(s.context_tokens().saturating_sub(3000).max(1024));
    let ext = agent::AgentExt {
        conversation_id: Some(&conversation_id),
        mcp: Some(&state.mcp),
        approve: Some(&approve),
        browser: Some(&browser),
        max_rounds: files_mode.then_some(agent::CODING_ROUNDS),
        max_tokens: files_mode.then_some(coding_tokens),
        file_blocks: files_mode,
        office,
    };

    let db_ref = &state.db;
    let conv = conversation_id.clone();
    let mut on = |ev: LoopEvent<'_>| match ev {
        LoopEvent::Delta(t) => emit("delta", json!(t)),
        LoopEvent::Reasoning(t) => emit("reasoning", json!(t)),
        LoopEvent::ToolCall { id, name, args } => emit("tool_call", json!({"id": id, "name": name, "args": args})),
        LoopEvent::ToolResult { id, name, ok, output } => emit(
            "tool_result",
            json!({"id": id, "name": name, "ok": ok, "preview": tools::truncate(output, 600)}),
        ),
        LoopEvent::Reset => emit("reset", json!({"reason": "retrying"})),
        LoopEvent::Step(mut m) => {
            m.id = db::new_id();
            m.conversation_id = conv.clone();
            m.created_at = db::now();
            let _ = db_ref.insert_message(&m);
        }
    };
    let mut result =
        agent::agent_loop(&state.db, &state.http, &s, messages.clone(), offered, false, &ext, cancel.clone(), &mut on).await;
    // Second chance: the model said "I can't" without trying a tool. Retry once with every tool.
    if let Ok(out) = &result {
        if !out.cancelled && out.tools_used.is_empty() && !offered_all && agent::is_refusal(&out.content) {
            emit("reset", json!({"reason": "retrying with tools"}));
            let mut msgs = messages;
            msgs[0] = json!({"role": "system", "content": prompts::chat_system(&s, &mems, true, &last_user)});
            result = agent::agent_loop(&state.db, &state.http, &s, msgs, agent::all_tools(), false, &ext, cancel, &mut on).await;
        }
    }
    match result {
        Ok(out) => {
            let mut content = out.content;
            if out.cancelled {
                if content.trim().is_empty() {
                    emit("done", json!({"message": null, "cancelled": true}));
                    return;
                }
                content.push_str("\n\n_[stopped]_");
            }
            let m = Message {
                id: db::new_id(),
                conversation_id: conversation_id.clone(),
                role: "assistant".into(),
                content,
                reasoning: out.reasoning,
                stats: Some(json!({
                    "prompt_tokens": out.stats.prompt_tokens,
                    "completion_tokens": out.stats.completion_tokens,
                    "tokens_per_second": out.stats.tokens_per_second,
                    "elapsed_ms": out.stats.elapsed_ms,
                    "ttft_ms": out.stats.ttft_ms,
                    "ctx_size": s.context_tokens(),
                    "tools_used": out.tools_used,
                    "skill": skill.map(|k| k.name.clone()),
                })),
                created_at: db::now(),
                ..Default::default()
            };
            let _ = state.db.insert_message(&m);
            let _ = state.db.touch_conversation(&conversation_id);
            emit("done", json!({"message": m, "cancelled": out.cancelled}));
        }
        Err(err) => emit("error", json!({"message": err.to_string()})),
    }
}

// ---------------- memory ----------------

#[tauri::command]
pub fn list_memories(state: St) -> R<Vec<Memory>> {
    state.db.list_memories().map_err(e)
}

#[tauri::command]
pub fn add_memory(state: St, content: String) -> R<Memory> {
    if content.trim().is_empty() {
        return Err("empty memory".into());
    }
    state.db.add_memory(&content, "fact").map_err(e)
}

#[tauri::command]
pub fn update_memory(state: St, id: String, content: String) -> R<()> {
    state.db.update_memory(&id, &content).map_err(e)
}

#[tauri::command]
pub fn delete_memory(state: St, id: String) -> R<()> {
    state.db.delete_memory(&id).map(|_| ()).map_err(e)
}

// ---------------- notes & reminders ----------------

#[tauri::command]
pub fn list_notes(state: St) -> R<Vec<Note>> {
    state.db.list_notes().map_err(e)
}

#[tauri::command]
pub fn delete_note(state: St, id: String) -> R<()> {
    state.db.delete_note(&id).map_err(e)
}

#[tauri::command]
pub fn list_reminders(state: St) -> R<Vec<Reminder>> {
    state.db.list_reminders(true).map_err(e)
}

#[tauri::command]
pub fn add_reminder(state: St, text: String, due: Option<String>) -> R<String> {
    tools::local::add_reminder(&state.db, &text, due.as_deref().filter(|d| !d.trim().is_empty())).map_err(e)
}

#[tauri::command]
pub fn set_reminder_done(state: St, id: String, done: bool) -> R<()> {
    state.db.set_reminder_done(&id, done).map_err(e)
}

#[tauri::command]
pub fn delete_reminder(state: St, id: String) -> R<()> {
    state.db.delete_reminder(&id).map_err(e)
}

// ---------------- dots ----------------

#[tauri::command]
pub fn list_dots(state: St) -> R<Vec<Dot>> {
    state.db.list_dots().map_err(e)
}

#[tauri::command]
pub fn save_dot(state: St, dot: Dot) -> R<Dot> {
    if dot.title.trim().is_empty() || dot.instruction.trim().is_empty() {
        return Err("title and instruction are required".into());
    }
    let next = scheduler::next_run(&dot.schedule, chrono::Local::now())
        .map_err(e)?
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, false));
    let existing = if dot.id.is_empty() { None } else { state.db.get_dot(&dot.id).map_err(e)? };
    let d = Dot {
        id: existing.as_ref().map(|x| x.id.clone()).unwrap_or_else(db::new_id),
        builtin: existing.as_ref().and_then(|x| x.builtin.clone()),
        last_run_at: existing.as_ref().and_then(|x| x.last_run_at.clone()),
        created_at: existing.as_ref().map(|x| x.created_at.clone()).unwrap_or_else(db::now),
        next_run_at: if dot.enabled { next } else { None },
        title: dot.title.trim().to_string(),
        instruction: dot.instruction.trim().to_string(),
        schedule: dot.schedule.trim().to_string(),
        enabled: dot.enabled,
    };
    state.db.upsert_dot(&d).map_err(e)?;
    Ok(d)
}

#[tauri::command]
pub fn delete_dot(state: St, id: String) -> R<()> {
    state.db.delete_dot(&id).map_err(e)
}

#[tauri::command]
pub async fn run_dot_now(app: AppHandle, state: St<'_>, id: String) -> R<DotRun> {
    let dot = state.db.get_dot(&id).map_err(e)?.ok_or("dot not found")?;
    scheduler::run_dot(state.inner().clone(), app, dot).await.map_err(e)
}

#[tauri::command]
pub fn list_dot_runs(state: St, dot_id: Option<String>, limit: Option<i64>) -> R<Vec<DotRun>> {
    state.db.list_dot_runs(dot_id.as_deref(), limit.unwrap_or(30)).map_err(e)
}

#[tauri::command]
pub fn mark_runs_read(state: St, dot_id: Option<String>) -> R<()> {
    state.db.mark_runs_read(dot_id.as_deref()).map_err(e)
}

// ---------------- windows ----------------

#[tauri::command]
pub fn hide_quick(app: AppHandle) {
    if let Some(w) = app.get_webview_window("quick") {
        let _ = w.hide();
    }
}

/// Open the main window, optionally on a conversation.
#[tauri::command]
pub fn open_main(app: AppHandle, conversation_id: Option<String>) {
    hide_quick(app.clone());
    crate::show_main(&app);
    if let Some(id) = conversation_id {
        let _ = app.emit_to("main", "nav://conversation", id);
    }
}

// ---------------- files & data ----------------

const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

/// Write text to a path the user picked in a save dialog.
#[tauri::command]
pub fn write_text_file(path: String, content: String) -> R<()> {
    let p = std::path::PathBuf::from(&path);
    if !p.is_absolute() || p.is_dir() {
        return Err("invalid path".into());
    }
    std::fs::write(&p, content).map_err(e)
}

/// Read a text file the user picked in an open dialog (size-capped).
#[tauri::command]
pub fn read_text_file(path: String) -> R<String> {
    let p = std::path::PathBuf::from(&path);
    let md = std::fs::metadata(&p).map_err(e)?;
    if !md.is_file() || md.len() > MAX_FILE_BYTES {
        return Err("file is missing or larger than 20 MB".into());
    }
    std::fs::read_to_string(&p).map_err(e)
}

/// Backups get copied around, so the Gemini key stays out of them.
fn redact_gemini_key(export: &mut Value) {
    let Some(rows) = export.pointer_mut("/tables/settings").and_then(|r| r.as_array_mut()) else { return };
    for row in rows.iter_mut().filter(|r| r["key"] == "settings") {
        let Some(mut s) = row["value"].as_str().and_then(|t| serde_json::from_str::<Value>(t).ok()) else { continue };
        if let Some(o) = s.as_object_mut() {
            o.remove("gemini_api_key");
        }
        row["value"] = json!(s.to_string());
    }
}

#[tauri::command]
pub fn export_all_data(state: St) -> R<String> {
    let mut v = state.db.export_all().map_err(e)?;
    redact_gemini_key(&mut v);
    serde_json::to_string_pretty(&v).map_err(e)
}

#[tauri::command]
pub fn import_data(state: St, json: String) -> R<usize> {
    let v: Value = serde_json::from_str(&json).map_err(|err| format!("invalid JSON: {err}"))?;
    let key = Settings::load(&state.db).gemini_api_key;
    let n = state.db.import_all(&v).map_err(e)?;
    // Backups don't contain the Gemini key: keep the one already on this computer.
    let mut s = Settings::load(&state.db);
    if s.gemini_api_key.is_empty() && !key.is_empty() {
        s.gemini_api_key = key;
        s.save(&state.db).map_err(e)?;
    }
    Ok(n)
}

#[tauri::command]
pub fn delete_all_data(state: St, confirm: String) -> R<()> {
    if confirm != "DELETE" {
        return Err("type DELETE to confirm".into());
    }
    state.db.delete_all().map_err(e)
}

// ---------------- autostart (XDG) ----------------

fn autostart_path() -> Option<std::path::PathBuf> {
    dirs::config_dir().map(|d| d.join("autostart").join("jackson.desktop"))
}

#[tauri::command]
pub fn get_autostart() -> bool {
    autostart_path().map(|p| p.exists()).unwrap_or(false)
}

#[tauri::command]
pub fn set_autostart(enabled: bool) -> R<()> {
    let path = autostart_path().ok_or("no config dir")?;
    if !enabled {
        if path.exists() {
            std::fs::remove_file(&path).map_err(e)?;
        }
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(e)?;
    let exe = exe.to_string_lossy();
    if exe.contains(['"', '\n', '%']) {
        return Err("unsupported executable path".into());
    }
    std::fs::create_dir_all(path.parent().unwrap()).map_err(e)?;
    let desktop = format!(
        "[Desktop Entry]\nType=Application\nName=Jackson\nComment=Local AI assistant\nExec=\"{exe}\" --hidden\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    );
    std::fs::write(&path, desktop).map_err(e)
}

// ---------------- attachments ----------------

#[derive(Serialize)]
pub struct StageResult {
    ok: Option<crate::attachments::Attachment>,
    error: Option<String>,
    name: String,
}

/// Stage files picked in a dialog or dropped on the window. Runs off the UI thread.
#[tauri::command]
pub async fn stage_attachment_paths(state: St<'_>, paths: Vec<String>) -> R<Vec<StageResult>> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        paths
            .into_iter()
            .take(10)
            .map(|p| {
                let name = std::path::Path::new(&p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(p.clone());
                match crate::attachments::ingest_path(&st.db, &p) {
                    Ok(a) => StageResult { ok: Some(a), error: None, name },
                    Err(err) => StageResult { ok: None, error: Some(err.to_string()), name },
                }
            })
            .collect()
    })
    .await
    .map_err(e)
}

/// Stage pasted data (e.g. a screenshot from the clipboard), base64-encoded.
#[tauri::command]
pub async fn stage_attachment_bytes(state: St<'_>, name: String, data_base64: String) -> R<crate::attachments::Attachment> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data_base64.trim()).map_err(|_| "invalid file data".to_string())?;
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || crate::attachments::ingest_bytes(&st.db, &name, &bytes)).await.map_err(e)?.map_err(e)
}

#[tauri::command]
pub fn remove_staged_attachment(state: St, id: String) -> R<()> {
    state.db.delete_staged_attachment(&id).map_err(e)
}

/// Image thumbnail as a data URI (images only, ≤ 8 MB).
#[tauri::command]
pub fn attachment_image(state: St, id: String) -> R<String> {
    let a = state.db.get_attachment(&id).map_err(e)?.ok_or("attachment not found")?;
    if a.kind != "image" || a.size > 8 * 1024 * 1024 {
        return Err("not a previewable image".into());
    }
    crate::attachments::data_uri(&a).map_err(e)
}

// ---------------- skills ----------------

#[tauri::command]
pub fn list_skills(state: St) -> Vec<crate::skills::Skill> {
    let s = Settings::load(&state.db);
    let plugins = crate::plugins::load_all(&s.plugins_disabled);
    crate::skills::load_all(&s.skills_disabled, &crate::plugin_skill_dirs(&plugins))
}

#[tauri::command]
pub fn save_skill(skill: crate::skills::Skill) -> R<String> {
    crate::skills::save(&skill).map_err(e)
}

#[tauri::command]
pub fn delete_skill(id: String) -> R<()> {
    crate::skills::delete(&id).map_err(e)
}

#[tauri::command]
pub fn set_skill_enabled(state: St, id: String, enabled: bool) -> R<()> {
    let mut s = Settings::load(&state.db);
    s.skills_disabled.retain(|x| x != &id);
    if !enabled {
        s.skills_disabled.push(id);
    }
    s.save(&state.db).map_err(e)
}

// ---------------- MCP ----------------

#[derive(Serialize)]
pub struct McpEntry {
    config: crate::mcp::McpServerConfig,
    status: crate::mcp::ServerStatus,
}

#[tauri::command]
pub async fn mcp_status(state: St<'_>) -> R<Vec<McpEntry>> {
    let s = Settings::load(&state.db);
    let plugins = crate::plugins::load_all(&s.plugins_disabled);
    let cfgs = crate::effective_mcp_configs(&s, &plugins);
    let statuses = state.mcp.status(&cfgs).await;
    Ok(cfgs.into_iter().zip(statuses).map(|(config, status)| McpEntry { config, status }).collect())
}

fn spawn_mcp_sync(state: Arc<AppState>, previous: Vec<crate::mcp::McpServerConfig>) {
    tauri::async_runtime::spawn(async move {
        let s = Settings::load(&state.db);
        let plugins = crate::plugins::load_all(&s.plugins_disabled);
        let cfgs = crate::effective_mcp_configs(&s, &plugins);
        state.mcp.sync(&cfgs, state.http.clone(), &previous).await;
    });
}

/// Replace the user's MCP server list (plugin servers are saved here once the user edits/enables them).
#[tauri::command]
pub async fn mcp_save_servers(state: St<'_>, servers: Vec<crate::mcp::McpServerConfig>) -> R<()> {
    let mut seen = std::collections::HashSet::new();
    for srv in &servers {
        srv.validate().map_err(|err| format!("{}: {err}", srv.name))?;
        if !seen.insert(srv.name.clone()) {
            return Err(format!("duplicate server name '{}'", srv.name));
        }
    }
    let mut s = Settings::load(&state.db);
    let plugins = crate::plugins::load_all(&s.plugins_disabled);
    let previous = crate::effective_mcp_configs(&s, &plugins);
    s.mcp_servers = servers;
    s.save(&state.db).map_err(e)?;
    spawn_mcp_sync(state.inner().clone(), previous);
    Ok(())
}

/// Parse a standard `{"mcpServers": …}` JSON blob into configs (not saved).
#[tauri::command]
pub fn mcp_parse_json(text: String) -> R<Vec<crate::mcp::McpServerConfig>> {
    crate::mcp::parse_config_json(&text).map_err(|err| format!("{err:#}"))
}

#[tauri::command]
pub async fn mcp_reconnect(state: St<'_>, name: String) -> R<()> {
    let s = Settings::load(&state.db);
    let plugins = crate::plugins::load_all(&s.plugins_disabled);
    let cfg = crate::effective_mcp_configs(&s, &plugins).into_iter().find(|c| c.name == name).ok_or("unknown server")?;
    state.mcp.connect(&cfg, state.http.clone()).await.map_err(|err| format!("{err:#}"))
}

#[tauri::command]
pub fn mcp_logs(state: St, tail: Option<usize>) -> Vec<String> {
    state.mcp.logs(tail.unwrap_or(300))
}

/// Answer an approval card. `always` switches that server to run without asking.
#[tauri::command]
pub fn respond_approval(state: St, id: String, allow: bool, always: Option<bool>, server: Option<String>) -> R<()> {
    if allow && always.unwrap_or(false) {
        if let Some(name) = server {
            let mut s = Settings::load(&state.db);
            let plugins = crate::plugins::load_all(&s.plugins_disabled);
            if let Some(mut cfg) = crate::effective_mcp_configs(&s, &plugins).into_iter().find(|c| c.name == name) {
                cfg.approval = "always".into();
                s.mcp_servers.retain(|c| c.name != name);
                s.mcp_servers.push(cfg);
                s.save(&state.db).map_err(e)?;
            }
        }
    }
    if let Some(tx) = state.approvals.lock().unwrap_or_else(|p| p.into_inner()).remove(&id) {
        let _ = tx.send(allow);
    }
    Ok(())
}

// ---------------- plugins ----------------

#[tauri::command]
pub fn list_plugins(state: St) -> Vec<crate::plugins::Plugin> {
    let s = Settings::load(&state.db);
    crate::plugins::load_all(&s.plugins_disabled)
}

#[tauri::command]
pub async fn install_plugin(state: St<'_>, folder: String) -> R<crate::plugins::Plugin> {
    let p = tokio::task::spawn_blocking(move || crate::plugins::install_from(&folder)).await.map_err(e)?.map_err(|err| format!("{err:#}"))?;
    spawn_mcp_sync(state.inner().clone(), vec![]);
    Ok(p)
}

#[tauri::command]
pub async fn uninstall_plugin(state: St<'_>, name: String) -> R<()> {
    let mut s = Settings::load(&state.db);
    // Stop and forget its servers.
    for c in s.mcp_servers.iter().filter(|c| c.plugin.as_deref() == Some(name.as_str())) {
        state.mcp.disconnect(&c.name).await;
    }
    let plugins = crate::plugins::load_all(&s.plugins_disabled);
    if let Some(p) = plugins.iter().find(|p| p.name == name) {
        for srv in &p.mcp_servers {
            state.mcp.disconnect(&srv.name).await;
        }
    }
    s.mcp_servers.retain(|c| c.plugin.as_deref() != Some(name.as_str()));
    s.plugins_disabled.retain(|x| x != &name);
    s.save(&state.db).map_err(e)?;
    crate::plugins::uninstall(&name).map_err(e)
}

#[tauri::command]
pub fn set_plugin_enabled(state: St, name: String, enabled: bool) -> R<()> {
    let mut s = Settings::load(&state.db);
    let previous = crate::effective_mcp_configs(&s, &crate::plugins::load_all(&s.plugins_disabled));
    s.plugins_disabled.retain(|x| x != &name);
    if !enabled {
        s.plugins_disabled.push(name);
    }
    s.save(&state.db).map_err(e)?;
    spawn_mcp_sync(state.inner().clone(), previous);
    Ok(())
}

// ---------------- workspace & preview ----------------

#[derive(Serialize)]
pub struct WorkspaceInfo {
    root: String,
    preview_url: String,
    files: Vec<crate::workspace::WsFile>,
}

#[tauri::command]
pub fn workspace_info(state: St, conversation_id: String) -> R<WorkspaceInfo> {
    let root = crate::workspace::root(&conversation_id).map_err(e)?;
    Ok(WorkspaceInfo {
        root: root.to_string_lossy().into(),
        preview_url: state.preview.base_url(&conversation_id),
        files: crate::workspace::list(&conversation_id).map_err(e)?,
    })
}

#[tauri::command]
pub fn workspace_read(conversation_id: String, path: String) -> R<String> {
    if crate::office::kind_of(&path).is_some() {
        return crate::workspace::read_text(&conversation_id, &path).map_err(e);
    }
    let p = crate::workspace::resolve(&conversation_id, &path).map_err(e)?;
    let md = std::fs::metadata(&p).map_err(e)?;
    if md.len() > 2 * 1024 * 1024 {
        return Err("file too large to show".into());
    }
    std::fs::read_to_string(&p).map_err(|_| "binary file".to_string())
}

/// Open an office file from the project folder in the user's own app (LibreOffice, Word…).
#[tauri::command]
pub fn workspace_open(conversation_id: String, path: String) -> R<()> {
    if crate::office::kind_of(&path).is_none() {
        return Err("only slides, documents and spreadsheets open this way".into());
    }
    let p = crate::workspace::resolve(&conversation_id, &path).map_err(e)?;
    if !p.is_file() {
        return Err(format!("{path} does not exist"));
    }
    tauri_plugin_opener::open_path(&p, None::<&str>).map_err(e)
}

/// Run the agent browser from the UI's "Test" button.
#[tauri::command]
pub async fn workspace_test(app: AppHandle, state: St<'_>, conversation_id: String, path: Option<String>, width: Option<u32>) -> R<String> {
    let req = crate::browser::BrowserRequest {
        conversation_id,
        action: crate::browser::BrowserAction::Open { path: path.unwrap_or_else(|| "index.html".into()), width: width.unwrap_or(1280) },
    };
    state.browser.run(&app, &state.preview, req).await.map_err(|err| format!("{err:#}"))
}

/// Save the project to a folder the user picked in a dialog.
#[tauri::command]
pub fn workspace_export(conversation_id: String, destination: String, overwrite: bool) -> R<String> {
    crate::workspace::export_to(&conversation_id, &destination, overwrite).map_err(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_omits_gemini_key() {
        let db = db::Db::open_memory().unwrap();
        Settings { gemini_api_key: "secret-key".into(), user_name: "Ada".into(), ..Settings::default() }.save(&db).unwrap();
        let mut v = db.export_all().unwrap();
        redact_gemini_key(&mut v);
        let t = v.to_string();
        assert!(!t.contains("secret-key"));
        assert!(t.contains("Ada"));
    }
}
