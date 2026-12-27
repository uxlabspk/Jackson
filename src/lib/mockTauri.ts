/**
 * Browser-only fake of the Tauri IPC so the UI can be developed/screenshotted without
 * the Rust backend: open http://127.0.0.1:1420/#/demo (add "-dark", "-setup" or "-settings").
 * Never loaded inside the real app.
 */
import { SAMPLE } from "../pages/Gallery";

const now = new Date().toISOString();
const settings = {
  user_name: "Muhammad", provider: location.hash.includes("gemini") ? "gemini" : "local", gemini_api_key: "demo", gemini_model: "gemini-flash-latest", gemini_url: "", server_url: "http://127.0.0.1:8080", api_key: "", autostart_server: true,
  server_binary: "/home/user/llama.cpp/llama-server", model_path: "/home/user/.models/Qwen3.5-4B-Q4_K_M.gguf",
  mmproj_path: "", port: 8080, ctx_size: 8192, gpu_layers: 99, threads: 6, batch_size: 512, extra_args: "",
  temperature: 0.6, top_p: 0.9, top_k: 20, repeat_penalty: 1.05, max_tokens: 1024, seed: -1, thinking: false,
  system_prompt_extra: "", allowed_folders: ["~/Documents", "~/Downloads"], hotkey: "Super+J",
  memory_enabled: true, notifications: true, theme: "system",
  onboarded: !location.hash.includes("setup"),
};
const conv = (id: string, title: string, pinned = false) => ({ id, title, pinned, created_at: now, updated_at: now });
const messages = [
  { id: "u1", conversation_id: "c1", role: "user", content: "How does a web request work? Draw it.", reasoning: "", tool_calls: null, tool_call_id: null, name: null, stats: null, created_at: now },
  { id: "a0", conversation_id: "c1", role: "assistant", content: "", reasoning: "", tool_calls: [{ id: "t1", type: "function", function: { name: "get_datetime", arguments: "{}" } }], tool_call_id: null, name: null, stats: null, created_at: now },
  { id: "t1r", conversation_id: "c1", role: "tool", content: "Saturday, 26 December 2026, 19:40", reasoning: "", tool_calls: null, tool_call_id: "t1", name: "get_datetime", stats: null, created_at: now },
  { id: "a1", conversation_id: "c1", role: "assistant", content: SAMPLE, reasoning: "", tool_calls: null, tool_call_id: null, name: null,
    stats: { prompt_tokens: 1450, completion_tokens: 312, tokens_per_second: 10.2, elapsed_ms: 30500, ttft_ms: 900, ctx_size: 8192 }, created_at: now },
];

const att = (id: string, name: string, kind: string, size: number, pages = 0) => ({
  id, conversation_id: "c1", message_id: "u1", name, kind, mime: "", size, sha256: "", path: "", pages, chars: 1000, preview: "Quarterly report…", created_at: now,
});
(messages[0] as Record<string, unknown>).attachments = [att("f1", "Q3-report.pdf", "pdf", 482000, 12), att("f2", "notes.md", "text", 2300)];
(messages[3] as { stats: Record<string, unknown> }).stats.skill = "Study buddy";
const skills = [
  { id: "email-writer", name: "Email writer", description: "Write clear, friendly emails.", triggers: ["email"], tools: [], body: "When writing an email…", source: "user", path: "", enabled: true },
  { id: "study-buddy", name: "Study buddy", description: "Teach a topic step by step with a diagram and a quick quiz.", triggers: ["teach me"], tools: [], body: "Teach like a tutor…", source: "user", path: "", enabled: true },
  { id: "meeting-notes", name: "Meeting notes", description: "Turn rough meeting notes into decisions and action items.", triggers: ["meeting"], tools: ["create_note"], body: "Format…", source: "user", path: "", enabled: false },
  { id: "slides", name: "Slides", description: "Create PowerPoint slide decks (.pptx) from a topic, notes or a document.", triggers: [], tools: ["ws_write_file"], body: "Write the deck as Markdown…", source: "user", path: "", enabled: true },
  { id: "github-helper:pr-review", name: "PR review", description: "Review a pull request diff for bugs.", triggers: [], tools: [], body: "…", source: "github-helper", path: "", enabled: true },
];
const srv = (name: string, extra: Record<string, unknown>) => ({ name, transport: "stdio", command: "npx", args: [], env: {}, url: "", headers: {}, enabled: true, approval: "ask", allow_in_dots: false, plugin: null, ...extra });
const mcp = [
  { config: srv("filesystem", { args: ["-y", "@modelcontextprotocol/server-filesystem", "~/Documents"] }), status: { name: "filesystem", connected: true, connecting: false, error: null, server_info: null,
    tools: [{ name: "read_text_file", description: "Read a file as text", inputSchema: {} }, { name: "list_directory", description: "List a directory", inputSchema: {} }, { name: "search_files", description: "Search files by pattern", inputSchema: {} }] } },
  { config: srv("weather", { transport: "http", url: "http://127.0.0.1:3000/mcp", approval: "always", allow_in_dots: true }), status: { name: "weather", connected: true, connecting: false, error: null, server_info: null, tools: [{ name: "get_forecast", description: "Forecast for a city", inputSchema: {} }] } },
  { config: srv("github-helper-github", { plugin: "github-helper", enabled: false }), status: { name: "github-helper-github", connected: false, connecting: false, error: null, server_info: null, tools: [] } },
];
const plugins = [{ name: "github-helper", version: "1.0.0", description: "Review PRs and triage issues.", author: "you", path: "", enabled: true, skills_dir: "", skill_count: 1, mcp_servers: [mcp[2].config], dots: [{ title: "Open PRs digest", instruction: "List open PRs", schedule: "weekdays@09:00" }] }];

const handlers: Record<string, (a: Record<string, unknown>) => unknown> = {
  list_skills: () => skills,
  mcp_status: () => mcp,
  list_plugins: () => plugins,
  mcp_logs: () => ["[filesystem] connected: 3 tools", "[weather] connected: 1 tools"],
  attachment_image: () => { throw "no image"; },
  workspace_info: () => ({ root: "~/.jackson/chat/c1", preview_url: "http://127.0.0.1:8765/", files: [
    { path: "index.html", size: 1962, modified: 0 }, { path: "script.js", size: 724, modified: 0 }, { path: "style.css", size: 1864, modified: 0 }] }),
  workspace_read: () => "<!doctype html>\n<html>…</html>",
  workspace_open: () => null,
  workspace_test: () => "Page /index.html (1280px wide), title \"Bakery\"\nJavaScript errors: none\nLayout: fits the window width",
  get_settings: () => settings,
  save_settings: () => null,
  gemini_models: () => ["gemini-flash-latest", "gemini-helium"],
  server_status: () => ({ provider: settings.provider, managed_running: true, healthy: true, error: null, info: { n_ctx: 8192, model_path: settings.model_path } }),
  server_detect: () => ({ binaries: [settings.server_binary], models: [{ path: settings.model_path, name: "Qwen3.5-4B-Q4_K_M.gguf", size_mb: 2600, is_mmproj: false }] }),
  server_logs: () => ["llama server listening at http://127.0.0.1:8080"],
  list_conversations: () => [conv("c1", "How does a web request work?", true), conv("c2", "Tea recipe flowchart"), conv("c3", "Reminder to call mom")],
  get_messages: () => messages,
  list_dots: () => [{ id: "d1", title: "Daily brief", instruction: "Write my brief", schedule: "daily@08:00", enabled: true, builtin: "brief", last_run_at: now, next_run_at: now, created_at: now }],
  list_dot_runs: () => [],
  list_reminders: () => [],
  list_memories: () => [],
  list_notes: () => [],
  get_autostart: () => false,
};

let cb = 0;
(window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
  transformCallback: () => ++cb,
  unregisterCallback: () => {},
  convertFileSrc: (p: string) => p,
  metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
  invoke: async (cmd: string, args: Record<string, unknown>) => {
    if (cmd.startsWith("plugin:event|")) return cb;
    const h = handlers[cmd];
    if (!h) throw `demo: ${cmd} not mocked`;
    return h(args ?? {});
  },
};
(window as unknown as { __TAURI_EVENT_PLUGIN_INTERNALS__: unknown }).__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
