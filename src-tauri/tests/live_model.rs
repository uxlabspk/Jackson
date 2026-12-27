//! Live tests against a real llama-server. Skipped unless JACKSON_TEST_URL is set, e.g.
//!   JACKSON_TEST_URL=http://127.0.0.1:8090 cargo test --test live_model -- --nocapture --test-threads=1
use jackson_lib::{agent, db::Db, prompts, settings::Settings, tools};
#[allow(unused_imports)]
use serde_json::Value;
use serde_json::json;
use std::sync::{atomic::AtomicBool, Arc};

fn setup() -> Option<(Db, reqwest::Client, Settings)> {
    let url = std::env::var("JACKSON_TEST_URL").ok()?;
    let mut s = Settings::default();
    s.server_url = url;
    s.temperature = 0.3;
    Some((Db::open_memory().unwrap(), reqwest::Client::new(), s))
}

async fn ask(db: &Db, http: &reqwest::Client, s: &Settings, q: &str) -> agent::LoopOutput {
    let offered = tools::specs(tools::select(q, false, agent::MAX_TOOLS_OFFERED));
    let sys = prompts::chat_system(s, &[], !offered.is_empty(), q);
    let msgs = vec![json!({"role":"system","content":sys}), json!({"role":"user","content":q})];
    let mut log = |ev: agent::LoopEvent<'_>| {
        if let agent::LoopEvent::ToolCall { name, args, .. } = ev {
            println!("  -> tool {name} {args}");
        }
    };
    let t = std::time::Instant::now();
    let out = agent::agent_loop(db, http, s, msgs, offered, false, &agent::AgentExt::default(), Arc::new(AtomicBool::new(false)), &mut log)
        .await
        .expect("agent loop");
    println!("Q: {q}\nA: {}\n  [{:.1}s, {:.1} tok/s, tools {:?}]\n", out.content, t.elapsed().as_secs_f64(), out.stats.tokens_per_second, out.tools_used);
    out
}

#[tokio::test]
async fn live_plain_chat() {
    let Some((db, http, s)) = setup() else { return };
    let out = ask(&db, &http, &s, "Hi! In one sentence, who are you?").await;
    assert!(!out.content.trim().is_empty());
}

#[tokio::test]
async fn live_calculator_tool() {
    let Some((db, http, s)) = setup() else { return };
    let out = ask(&db, &http, &s, "Calculate 18% of 2450, then add 7.5% tax to that result.").await;
    assert!(out.tools_used.contains(&"calculator".to_string()), "model did not use calculator");
    assert!(out.content.contains("474"), "expected 474.07…: {}", out.content);
}

#[tokio::test]
async fn live_reminder_and_memory_tools() {
    let Some((db, http, s)) = setup() else { return };
    let out = ask(&db, &http, &s, "Remind me to call my mom in 2 hours.").await;
    assert!(out.tools_used.contains(&"add_reminder".to_string()));
    assert_eq!(db.list_reminders(false).unwrap().len(), 1);
    let out = ask(&db, &http, &s, "Please remember that I prefer green tea over coffee.").await;
    assert!(out.tools_used.contains(&"remember".to_string()));
    assert!(!db.list_memories().unwrap().is_empty());
}

#[tokio::test]
async fn live_datetime_tool() {
    let Some((db, http, s)) = setup() else { return };
    let out = ask(&db, &http, &s, "What day of the week is it today?").await;
    let today = chrono::Local::now().format("%A").to_string();
    assert!(out.content.contains(&today), "expected {today}: {}", out.content);
}

#[tokio::test]
async fn live_dot_feed_readonly() {
    let Some((db, http, s)) = setup() else { return };
    let instruction = "Read the RSS feed https://hnrss.org/frontpage and list the 3 most interesting headlines.";
    let offered = tools::specs(tools::select(instruction, true, agent::MAX_TOOLS_OFFERED));
    assert!(offered.iter().all(|t| !t.writes));
    let msgs = vec![
        json!({"role":"system","content":prompts::dot_system(&s)}),
        json!({"role":"user","content":format!("Task: {instruction}")}),
    ];
    let mut sink = |_: agent::LoopEvent<'_>| {};
    let out = agent::agent_loop(&db, &http, &s, msgs, offered, true, &agent::AgentExt::default(), Arc::new(AtomicBool::new(false)), &mut sink)
        .await
        .expect("dot run");
    println!("DOT OUTPUT:\n{}\n[tools {:?}]", out.content, out.tools_used);
    assert!(out.tools_used.contains(&"fetch_feed".to_string()));
}

/// Extract the first fenced block with the given language.
fn fenced<'a>(text: &'a str, lang: &str) -> Option<&'a str> {
    let start = text.find(&format!("```{lang}"))? + 3 + lang.len();
    let rest = &text[start..];
    // Small models sometimes omit the closing fence; the UI repairs that (src/components/rich/fences.ts).
    let end = rest.find("```").unwrap_or(rest.len());
    Some(rest[..end].trim())
}

#[tokio::test]
async fn live_mermaid_diagram() {
    let Some((db, http, s)) = setup() else { return };
    let q = "Draw a flowchart of how to make a cup of tea.";
    assert!(agent::plan_tools(q).is_empty(), "visual request should offer no tools");
    let sys = prompts::chat_system(&s, &[], false, q);
    let msgs = vec![json!({"role":"system","content":sys}), json!({"role":"user","content":q})];
    let mut sink = |_: agent::LoopEvent<'_>| {};
    let out = agent::agent_loop(&db, &http, &s, msgs, vec![], false, &agent::AgentExt::default(), Arc::new(AtomicBool::new(false)), &mut sink).await.unwrap();
    println!("MERMAID REPLY:\n{}\n", out.content);
    let block = fenced(&out.content, "mermaid").expect("reply should contain a ```mermaid block");
    assert!(block.starts_with("flowchart") || block.starts_with("graph"), "{block}");
    assert!(block.contains("-->"));
}

#[tokio::test]
async fn live_svg_icon() {
    let Some((db, http, s)) = setup() else { return };
    let q = "Make a simple SVG icon of a sun.";
    let sys = prompts::chat_system(&s, &[], false, q);
    let msgs = vec![json!({"role":"system","content":sys}), json!({"role":"user","content":q})];
    let mut sink = |_: agent::LoopEvent<'_>| {};
    let out = agent::agent_loop(&db, &http, &s, msgs, vec![], false, &agent::AgentExt::default(), Arc::new(AtomicBool::new(false)), &mut sink).await.unwrap();
    println!("SVG REPLY:\n{}\n", out.content);
    let block = fenced(&out.content, "svg").or_else(|| fenced(&out.content, "xml")).expect("reply should contain an svg block");
    assert!(block.contains("<svg") && block.contains("</svg>"));
}


fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// Ask about an attached PDF; the excerpt + page labels must ground the answer.
#[tokio::test]
async fn live_pdf_attachment_qa() {
    let Some((db, http, s)) = setup() else { return };
    std::env::set_var("JACKSON_DATA_DIR", std::env::temp_dir().join("jackson-live-test"));
    let a = jackson_lib::attachments::ingest_path(&db, &fixture("sample.pdf")).unwrap();
    let conv = db.create_conversation("pdf").unwrap();
    db.link_attachments(&[a.id.clone()], &conv.id, "m1").unwrap();
    let q = "What is the project's internal codename, and on which page is it mentioned?";
    let content = jackson_lib::attachments::compose_user_content(&db, q, &[a], false, 6000);
    let offered = agent::plan_turn(q, true, None, &[], &[]);
    let sys = prompts::chat_system(&s, &[], true, q);
    let msgs = vec![json!({"role":"system","content":sys}), json!({"role":"user","content":content})];
    let ext = agent::AgentExt { conversation_id: Some(&conv.id), mcp: None, approve: None, ..Default::default() };
    let mut sink = |_: agent::LoopEvent<'_>| {};
    let out = agent::agent_loop(&db, &http, &s, msgs, offered, false, &ext, Arc::new(AtomicBool::new(false)), &mut sink).await.unwrap();
    println!("PDF ANSWER: {}\n[tools {:?}]", out.content, out.tools_used);
    assert!(out.content.to_uppercase().contains("BLUE HERON"));
    assert!(out.content.contains('3'), "should cite page 3");
}

#[tokio::test]
async fn live_skill_email_writer() {
    let Some((db, http, s)) = setup() else { return };
    let skill = jackson_lib::skills::Skill {
        id: "email-writer".into(), name: "Email writer".into(), description: "Write emails".into(), enabled: true,
        body: "When writing an email:\n1. Write a subject line, greeting, 2 short paragraphs and a sign-off.\n2. Put the email in a ```text block so it is easy to copy.".into(),
        ..Default::default()
    };
    let (sel, msg) = jackson_lib::skills::select(std::slice::from_ref(&skill), "/email-writer ask my landlord to fix the heater");
    assert!(sel.is_some());
    let mut sys = prompts::chat_system(&s, &[], false, &msg);
    sys.push_str(&jackson_lib::skills::prompt_section(&skill));
    let msgs = vec![json!({"role":"system","content":sys}), json!({"role":"user","content":msg})];
    let mut sink = |_: agent::LoopEvent<'_>| {};
    let out = agent::agent_loop(&db, &http, &s, msgs, vec![], false, &agent::AgentExt::default(), Arc::new(AtomicBool::new(false)), &mut sink).await.unwrap();
    println!("EMAIL: {}", out.content);
    assert!(out.content.contains("```text") || out.content.contains("```"), "skill asked for a text block");
    assert!(out.content.to_lowercase().contains("subject"));
}

/// The model must pick and call an MCP tool from the echo test server.
#[tokio::test]
async fn live_mcp_tool_call() {
    let Some((db, http, s)) = setup() else { return };
    let cfg = jackson_lib::mcp::McpServerConfig {
        name: "echo".into(), transport: "stdio".into(), command: "python3".into(), args: vec![fixture("echo_mcp.py")],
        env: Default::default(), url: String::new(), headers: Default::default(), enabled: true,
        approval: "always".into(), allow_in_dots: false, plugin: None,
    };
    let mgr = jackson_lib::mcp::McpManager::default();
    mgr.connect(&cfg, http.clone()).await.unwrap();
    let q = "Use the echo server's add tool to add 1234 and 4321.";
    let offered = agent::plan_turn(q, false, None, &mgr.all_tools().await, &[cfg]);
    println!("offered: {:?}", offered.iter().map(|t| &t.name).collect::<Vec<_>>());
    let sys = prompts::chat_system(&s, &[], true, q);
    let msgs = vec![json!({"role":"system","content":sys}), json!({"role":"user","content":q})];
    let ext = agent::AgentExt { conversation_id: None, mcp: Some(&mgr), approve: None, ..Default::default() };
    let mut sink = |ev: agent::LoopEvent<'_>| { if let agent::LoopEvent::ToolCall { name, args, .. } = ev { println!("  -> {name} {args}"); } };
    let out = agent::agent_loop(&db, &http, &s, msgs, offered, false, &ext, Arc::new(AtomicBool::new(false)), &mut sink).await.unwrap();
    mgr.shutdown_all().await;
    println!("MCP ANSWER: {}\n[tools {:?}]", out.content, out.tools_used);
    assert!(out.tools_used.iter().any(|t| t == "mcp_echo_add"));
    assert!(out.content.contains("5555") || out.content.contains("5,555"));
}

/// Real-world MCP server from npm (needs network once). Run with JACKSON_TEST_REAL_MCP=1.
#[tokio::test]
async fn real_filesystem_mcp_server() {
    if std::env::var("JACKSON_TEST_REAL_MCP").is_err() { return; }
    let dir = std::env::temp_dir().join("jackson-fs-mcp");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hello.txt"), "hi from jackson").unwrap();
    let cfg = jackson_lib::mcp::McpServerConfig {
        name: "filesystem".into(), transport: "stdio".into(), command: "npx".into(),
        args: vec!["-y".into(), "@modelcontextprotocol/server-filesystem".into(), dir.to_string_lossy().into()],
        env: Default::default(), url: String::new(), headers: Default::default(), enabled: true,
        approval: "ask".into(), allow_in_dots: false, plugin: None,
    };
    let mgr = jackson_lib::mcp::McpManager::default();
    if let Err(e) = mgr.connect(&cfg, reqwest::Client::new()).await {
        panic!("connect failed: {e}\nlogs:\n{}", mgr.logs(50).join("\n"));
    }
    let tools = mgr.all_tools().await;
    println!("server-filesystem tools: {:?}", tools.iter().map(|t| &t.1.name).collect::<Vec<_>>());
    let read = tools.iter().find(|t| t.1.name == "read_text_file" || t.1.name == "read_file").expect("read tool").1.name.clone();
    let out = mgr.call("filesystem", &read, json!({"path": dir.join("hello.txt").to_string_lossy()})).await.unwrap();
    assert!(out.contains("hi from jackson"), "{out}");
    mgr.shutdown_all().await;
}

async fn coding_turn(
    db: &Db, http: &reqwest::Client, s: &Settings, conv: &str, approve: &jackson_lib::tools::ApproveFn,
    history: &mut Vec<serde_json::Value>, q: &str,
) -> agent::LoopOutput {
    history.push(json!({"role": "user", "content": q}));
    assert!(prompts::is_coding(q, jackson_lib::workspace::has_files(conv)));
    let offered = agent::plan_turn_full(q, false, true, None, &[], &[]);
    let mut sys = prompts::chat_system(s, &[], true, q);
    sys.push_str(prompts::coding_hints());
    let mut msgs = vec![json!({"role": "system", "content": sys})];
    msgs.extend(history.iter().cloned());
    let ext = agent::AgentExt {
        conversation_id: Some(conv), approve: Some(approve),
        max_rounds: Some(agent::CODING_ROUNDS), max_tokens: Some(s.max_tokens.max((s.ctx_size / 4).clamp(3072, 8192)).min(s.ctx_size - 3000)),
        file_blocks: true,
        ..Default::default()
    };
    let mut sink = |ev: agent::LoopEvent<'_>| match ev {
        agent::LoopEvent::Reset => println!("  [reset: retrying after server JSON error]"),
        agent::LoopEvent::ToolCall { name, args, .. } => println!("  -> {name} {}", args.to_string().chars().take(140).collect::<String>()),
        agent::LoopEvent::ToolResult { ok, output, .. } => println!("     {} {}", if ok { "ok" } else { "ERR" }, output.lines().next().unwrap_or("")),
        _ => {}
    };
    let t = std::time::Instant::now();
    let out = agent::agent_loop(db, http, s, msgs, offered, false, &ext, Arc::new(AtomicBool::new(false)), &mut sink).await.unwrap();
    println!("Q: {q}\nA: {}\n[{:.0}s, tools {:?}]\n", out.content, t.elapsed().as_secs_f64(), out.tools_used);
    history.push(json!({"role": "assistant", "content": out.content}));
    out
}

/// End-to-end coding: build a page in the chat workspace, test it, iterate, export with approval.
/// Uses the static browser fallback (the live WebKit browser needs the app; see `--selftest-browser`).
#[tokio::test]
async fn live_coding_workspace() {
    let Some((db, http, mut s)) = setup() else { return };
    s.ctx_size = std::env::var("JACKSON_TEST_CTX").ok().and_then(|v| v.parse().ok()).unwrap_or(16384);
    std::env::set_var("JACKSON_WORKSPACE_DIR", std::env::temp_dir().join("jackson-live-ws"));
    let conv = db.create_conversation("site").unwrap();
    let _ = jackson_lib::workspace::remove_all(&conv.id);
    let approve: jackson_lib::tools::ApproveFn = Box::new(|req| {
        println!("  [approval requested] {} {}", req.tool, req.args);
        Box::pin(async { true })
    });
    let mut h = vec![];
    let out = coding_turn(&db, &http, &s, &conv.id, &approve, &mut h,
        "Create a simple landing page for a coffee shop called Bean There: a hero section with a call-to-action button, a small menu section, and a footer. Use index.html and style.css, then test it.").await;
    let files = jackson_lib::workspace::list(&conv.id).unwrap();
    println!("files: {:?}", files.iter().map(|f| (&f.path, f.size)).collect::<Vec<_>>());
    assert!(files.iter().any(|f| f.path == "index.html"), "index.html must exist");
    let html = jackson_lib::workspace::read(&conv.id, "index.html", 0, 100_000).unwrap();
    assert!(html.contains("Bean There"));
    assert!(out.tools_used.iter().any(|t| t == "browser_open"), "the agent should test its page");
    let check = jackson_lib::browser::static_check(&conv.id, "index.html").unwrap();
    println!("final static check:\n{check}");
    assert!(check.contains("All local files referenced exist"), "{check}");

    let out2 = coding_turn(&db, &http, &s, &conv.id, &approve, &mut h, "Make the hero background dark brown and the button text white.").await;
    assert!(out2.tools_used.iter().any(|t| t == "ws_edit_file" || t == "ws_write_file"), "should modify files");

    let dest = format!("~/Music/jackson-live-export-{}", std::process::id());
    let out3 = coding_turn(&db, &http, &s, &conv.id, &approve, &mut h, &format!("I'm happy with it. Save the project to {dest}")).await;
    assert!(out3.tools_used.iter().any(|t| t == "export_workspace"));
    let target = jackson_lib::workspace::external_path(&dest).unwrap();
    assert!(target.join("index.html").exists(), "exported index.html missing");
    std::fs::remove_dir_all(target).ok();
    jackson_lib::workspace::remove_all(&conv.id).ok();
}

/// A long build spec (set JACKSON_TEST_SPEC to a file holding it). Checks that the write handshake
/// produces a real file instead of looping on ws_write_file calls, and that "continue" stays in coding mode.
#[tokio::test]
async fn live_long_spec_site() {
    let Some((db, http, mut s)) = setup() else { return };
    let Ok(spec_path) = std::env::var("JACKSON_TEST_SPEC") else { return };
    let spec = std::fs::read_to_string(spec_path).unwrap();
    s.ctx_size = std::env::var("JACKSON_TEST_CTX").ok().and_then(|v| v.parse().ok()).unwrap_or(32768);
    std::env::set_var("JACKSON_WORKSPACE_DIR", std::env::temp_dir().join("jackson-live-ws"));
    let conv = db.create_conversation("spec").unwrap();
    let _ = jackson_lib::workspace::remove_all(&conv.id);
    let approve: jackson_lib::tools::ApproveFn = Box::new(|_| Box::pin(async { false }));
    let mut h = vec![];
    coding_turn(&db, &http, &s, &conv.id, &approve, &mut h, &spec).await;
    let files = jackson_lib::workspace::list(&conv.id).unwrap();
    println!("files: {:?}", files.iter().map(|f| (&f.path, f.size)).collect::<Vec<_>>());
    let html = jackson_lib::workspace::read(&conv.id, "index.html", 0, 200_000).expect("index.html must exist");
    assert!(html.to_lowercase().contains("<html") && html.len() > 2000, "index.html too small: {} chars", html.len());
    let check = jackson_lib::browser::static_check(&conv.id, "index.html").unwrap();
    println!("static check:\n{check}");
    jackson_lib::workspace::remove_all(&conv.id).ok();
}

/// Slides, a spreadsheet and a document from one-line requests, as `run_chat` sets them up.
/// Files are left in the temp folder for inspection. JACKSON_TEST_OFFICE picks one (pptx, xlsx or docx).
#[tokio::test]
async fn live_office_files() {
    use jackson_lib::{office, skills, workspace};
    let Some((db, http, mut s)) = setup() else { return };
    s.ctx_size = std::env::var("JACKSON_TEST_CTX").ok().and_then(|v| v.parse().ok()).unwrap_or(8192);
    let base = std::env::temp_dir().join("jackson-live-office");
    std::env::set_var("JACKSON_WORKSPACE_DIR", base.join("ws"));
    std::env::set_var("JACKSON_DATA_DIR", base.join("data"));
    skills::seed_office().unwrap();
    let all = skills::load_all(&[], &[]);
    let only = std::env::var("JACKSON_TEST_OFFICE").unwrap_or_default();
    for (q, follow) in [
        ("Create a 5-slide presentation about the water cycle for school kids", "Add one more slide with three quiz questions"),
        ("Make an Excel monthly budget with rent, food, transport and savings, planned vs actual, with totals", "Add a row for internet: planned 40, actual 35"),
        ("Write a one-page Word document: a proposal to start a book club at work", "Change the title to 'Pages at Work'"),
    ] {
        let kind = prompts::wants_office(q).unwrap();
        if !only.is_empty() && only != kind.ext() {
            continue;
        }
        let sk = all.iter().find(|x| x.id == kind.skill_id()).unwrap();
        let conv = format!("live-{}", kind.ext());
        workspace::remove_all(&conv).unwrap();
        let mut history = vec![];
        for (turn, q) in [q, follow].into_iter().enumerate() {
            history.push(json!({"role": "user", "content": q}));
            let offered = agent::plan_turn(q, false, Some(sk), &[], &[]);
            let mut sys = prompts::chat_system(&s, &[], true, "") + &skills::prompt_section(sk);
            let files = workspace::list(&conv).unwrap();
            if !files.is_empty() {
                sys.push_str(&format!("Project files now: {}\n", files.iter().map(|f| f.path.clone()).collect::<Vec<_>>().join(", ")));
            }
            let mut msgs = vec![json!({"role": "system", "content": sys})];
            msgs.extend(history.iter().cloned());
            let ext = agent::AgentExt {
                conversation_id: Some(&conv), file_blocks: true, max_rounds: Some(agent::CODING_ROUNDS),
                max_tokens: Some(3072), office: (turn == 0).then_some(kind), ..Default::default()
            };
            let mut sink = |ev: agent::LoopEvent<'_>| match ev {
                agent::LoopEvent::Reset => println!("  [reset]"),
                agent::LoopEvent::ToolCall { name, args, .. } => println!("  -> {name} {}", args.to_string().chars().take(300).collect::<String>()),
                agent::LoopEvent::ToolResult { ok, output, .. } => println!("     {ok} {}", output.chars().take(300).collect::<String>()),
                _ => {}
            };
            let t = std::time::Instant::now();
            let out = agent::agent_loop(&db, &http, &s, msgs, offered, false, &ext, Arc::new(AtomicBool::new(false)), &mut sink).await.unwrap();
            println!("Q: {q}\nA: {}\n[{:.0}s, {:?}]", out.content, t.elapsed().as_secs_f64(), out.tools_used);
            history.push(json!({"role": "assistant", "content": out.content}));
            let files = workspace::list(&conv).unwrap();
            assert!(files.iter().any(|f| office::kind_of(&f.path) == Some(kind)), "no {} file: {files:?}", kind.ext());
            for f in &files {
                println!("---- {} ({} bytes)\n{}\n----", f.path, f.size, workspace::read_text(&conv, &f.path).unwrap_or_default());
            }
        }
    }
}
