//! Jackson — local proactive AI agent. App wiring: state, plugins, tray, hotkey, scheduler.

pub mod agent;
pub mod attachments;
pub mod browser;
pub mod preview;
pub mod office;
pub mod workspace;
pub mod commands;
pub mod db;
pub mod fileblocks;
pub mod llm;
pub mod mcp;
pub mod plugins;
pub mod prompts;
pub mod scheduler;
pub mod server;
pub mod settings;
pub mod skills;
pub mod tools;

use settings::Settings;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub struct AppState {
    pub db: db::Db,
    pub http: reqwest::Client,
    pub server: server::ServerManager,
    pub runs: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub dot_lock: tokio::sync::Mutex<()>,
    pub mcp: mcp::McpManager,
    pub approvals: Mutex<HashMap<String, tokio::sync::oneshot::Sender<bool>>>,
    pub preview: Arc<preview::PreviewServer>,
    pub browser: browser::LiveBrowser,
}

/// User-configured MCP servers plus servers bundled by enabled plugins (user entries win).
pub fn effective_mcp_configs(s: &Settings, plugins: &[plugins::Plugin]) -> Vec<mcp::McpServerConfig> {
    let mut v = s.mcp_servers.clone();
    for p in plugins.iter().filter(|p| p.enabled) {
        for srv in &p.mcp_servers {
            if !v.iter().any(|x| x.name == srv.name) {
                v.push(srv.clone());
            }
        }
    }
    // Servers of disabled plugins never run.
    v.retain(|c| c.plugin.as_ref().map(|pn| plugins.iter().any(|p| &p.name == pn && p.enabled)).unwrap_or(true));
    v
}

pub fn plugin_skill_dirs(plugins: &[plugins::Plugin]) -> Vec<(String, std::path::PathBuf)> {
    plugins
        .iter()
        .filter(|p| p.enabled)
        .filter_map(|p| p.skills_dir.as_ref().map(|d| (p.name.clone(), std::path::PathBuf::from(d))))
        .collect()
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn toggle_quick(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("quick") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
        } else {
            let _ = w.center();
            let _ = w.show();
            let _ = w.set_focus();
            let _ = app.emit_to("quick", "quick://focus", ());
        }
    }
}

pub fn register_hotkey(app: &AppHandle, old: &str, new: &str) {
    let gs = app.global_shortcut();
    if !old.trim().is_empty() {
        let _ = gs.unregister(old);
    }
    if !new.trim().is_empty() {
        if let Err(e) = gs.register(new) {
            eprintln!("could not register hotkey '{new}': {e} (on Wayland, bind `jackson --quick` in system settings)");
        }
    }
}

fn handle_args(app: &AppHandle, args: &[String]) {
    if args.iter().any(|a| a == "--quick" || a == "--toggle") {
        toggle_quick(app);
    } else if args.iter().any(|a| a == "--hidden") {
        // started in background (autostart); stay in tray
    } else {
        show_main(app);
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Jackson", true, None::<&str>)?;
    let quick = MenuItem::with_id(app, "quick", "Quick ask", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quick, &quit])?;
    let mut b = TrayIconBuilder::with_id("jackson")
        .tooltip("Jackson")
        .menu(&menu)
        .on_menu_event(|app, ev| match ev.id().as_ref() {
            "open" => show_main(app),
            "quick" => toggle_quick(app),
            "quit" => {
                let state = app.state::<Arc<AppState>>().inner().clone();
                tauri::async_runtime::block_on(state.server.stop());
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    b.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let db = db::Db::open(&db::data_dir().join("jackson.db")).expect("failed to open database");
    let http = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(5))
        .build()
        .expect("http client");
    let state = Arc::new(AppState {
        db,
        http,
        server: server::ServerManager::default(),
        runs: Mutex::new(HashMap::new()),
        dot_lock: tokio::sync::Mutex::new(()),
        mcp: mcp::McpManager::default(),
        approvals: Mutex::new(HashMap::new()),
        preview: tauri::async_runtime::block_on(preview::PreviewServer::start()).expect("preview server"),
        browser: browser::LiveBrowser::default(),
    });
    if let Err(e) = skills::seed().and_then(|_| skills::seed_office()) {
        eprintln!("could not seed skills: {e}");
    }
    let _ = state.db.cleanup_orphan_attachments();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| handle_args(app, &args)))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle_quick(app);
                    }
                })
                .build(),
        )
        .manage(state.clone())
        .setup(move |app| {
            let handle = app.handle().clone();
            if let Err(e) = build_tray(&handle) {
                eprintln!("tray unavailable: {e}");
            }
            let mut s = Settings::load(&state.db);
            if s.server_binary.is_empty() && s.model_path.is_empty() {
                // First launch: pre-select the newest detected llama-server and a recommended model.
                let d = server::detect();
                if let Some(b) = d.binaries.first() {
                    s.server_binary = b.clone();
                }
                let pick = |needle: &str| {
                    d.models.iter().find(|m| !m.is_mmproj && m.name.to_lowercase().contains(needle)).map(|m| m.path.clone())
                };
                if let Some(m) = pick("qwen3.5-4b")
                    .or_else(|| pick("qwen3-4b"))
                    .or_else(|| pick("gemma-4-e2b"))
                    .or_else(|| d.models.iter().find(|m| !m.is_mmproj).map(|m| m.path.clone()))
                {
                    s.model_path = m;
                }
                let _ = s.save(&state.db);
            }
            register_hotkey(&handle, "", &s.hotkey);
            if s.autostart_server && !s.server_binary.is_empty() && !s.model_path.is_empty() {
                let st = state.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = st.server.start(&s).await {
                        eprintln!("autostart llama-server failed: {e}");
                    }
                });
            }
            scheduler::spawn(state.clone(), handle.clone());
            {
                // Connect enabled MCP servers in the background.
                let st = state.clone();
                let s2 = Settings::load(&st.db);
                tauri::async_runtime::spawn(async move {
                    let plugins = plugins::load_all(&s2.plugins_disabled);
                    let cfgs = effective_mcp_configs(&s2, &plugins);
                    st.mcp.sync(&cfgs, st.http.clone(), &[]).await;
                });
            }
            let args: Vec<String> = std::env::args().collect();
            if args.iter().any(|a| a == "--hidden") {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }
            if args.iter().any(|a| a == "--quick") {
                toggle_quick(&handle);
            }
            // Diagnostic: `jackson --selftest-browser <dir>` opens <dir>/index.html in the agent
            // browser, prints the report and exits.
            if let Some(i) = args.iter().position(|a| a == "--selftest-browser") {
                let dir = args.get(i + 1).cloned().unwrap_or_default();
                let st = state.clone();
                let h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    let conv = "selftest";
                    let _ = workspace::remove_all(conv);
                    if let Ok(rd) = std::fs::read_dir(&dir) {
                        for e in rd.filter_map(|e| e.ok()) {
                            if let Ok(t) = std::fs::read_to_string(e.path()) {
                                let _ = workspace::write(conv, &e.file_name().to_string_lossy(), &t, false);
                            }
                        }
                    }
                    let open = browser::BrowserRequest { conversation_id: conv.into(), action: browser::BrowserAction::Open { path: "index.html".into(), width: 1280 } };
                    println!("=== OPEN 1280 ===\n{}", st.browser.run(&h, &st.preview, open).await.unwrap_or_else(|e| format!("ERROR {e:#}")));
                    let phone = browser::BrowserRequest { conversation_id: conv.into(), action: browser::BrowserAction::Open { path: "index.html".into(), width: 390 } };
                    println!("=== OPEN 390 ===\n{}", st.browser.run(&h, &st.preview, phone).await.unwrap_or_else(|e| format!("ERROR {e:#}")));
                    let click = browser::BrowserRequest { conversation_id: conv.into(), action: browser::BrowserAction::Click { selector: "button".into() } };
                    println!("=== CLICK button ===\n{}", st.browser.run(&h, &st.preview, click).await.unwrap_or_else(|e| format!("ERROR {e:#}")));
                    let q = browser::BrowserRequest { conversation_id: conv.into(), action: browser::BrowserAction::Query { selector: "h1".into() } };
                    println!("=== QUERY h1 ===\n{}", st.browser.run(&h, &st.preview, q).await.unwrap_or_else(|e| format!("ERROR {e:#}")));
                    let _ = workspace::remove_all(conv);
                    h.exit(0);
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Keep running in the tray so dots keep working.
                api.prevent_close();
                let _ = window.hide();
            }
            if let WindowEvent::Focused(false) = event {
                if window.label() == "quick" {
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::server_status,
            commands::server_detect,
            commands::gemini_models,
            commands::server_start,
            commands::server_stop,
            commands::server_logs,
            commands::test_inference,
            commands::list_conversations,
            commands::get_messages,
            commands::rename_conversation,
            commands::pin_conversation,
            commands::delete_conversation,
            commands::export_conversation,
            commands::send_message,
            commands::rerun_from,
            commands::stop_run,
            commands::list_memories,
            commands::add_memory,
            commands::update_memory,
            commands::delete_memory,
            commands::list_notes,
            commands::delete_note,
            commands::list_reminders,
            commands::add_reminder,
            commands::set_reminder_done,
            commands::delete_reminder,
            commands::list_dots,
            commands::save_dot,
            commands::delete_dot,
            commands::run_dot_now,
            commands::list_dot_runs,
            commands::mark_runs_read,
            commands::hide_quick,
            commands::open_main,
            commands::write_text_file,
            commands::read_text_file,
            commands::export_all_data,
            commands::import_data,
            commands::delete_all_data,
            commands::get_autostart,
            commands::set_autostart,
            commands::stage_attachment_paths,
            commands::stage_attachment_bytes,
            commands::remove_staged_attachment,
            commands::attachment_image,
            commands::list_skills,
            commands::save_skill,
            commands::delete_skill,
            commands::set_skill_enabled,
            commands::mcp_status,
            commands::mcp_save_servers,
            commands::mcp_parse_json,
            commands::mcp_reconnect,
            commands::mcp_logs,
            commands::respond_approval,
            commands::list_plugins,
            commands::install_plugin,
            commands::uninstall_plugin,
            commands::set_plugin_enabled,
            commands::workspace_info,
            commands::workspace_read,
            commands::workspace_test,
            commands::workspace_open,
            commands::workspace_export,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Jackson");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            let state = handle.state::<Arc<AppState>>().inner().clone();
            tauri::async_runtime::block_on(async {
                state.server.stop().await;
                state.mcp.shutdown_all().await;
            });
        }
    });
}
