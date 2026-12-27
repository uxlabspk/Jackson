# Jackson: plan

Jackson is a local, proactive personal agent for Linux desktops, inspired by Claude Duet and ChatGPT dots.
It runs fully offline on llama.cpp with a small model (Qwen3.5-4B or Gemma-4-E2B).

## 1. What Jackson does (product scope)

| Capability | Inspired by | Jackson version |
|---|---|---|
| Chat with an agent that uses tools | both | Streaming chat. The agent loop calls local tools (files, notes, memory, web fetch, RSS, calculator, time, system status). |
| **Dots**: standing tasks that run on their own | ChatGPT dots | User-defined tasks with a schedule (`daily@08:00`, `every:90m`, `weekdays@09:00`, `manual`). A background scheduler runs each one with **read-only** tools, stores the result, and sends a desktop notification. |
| **Daily brief** | Claude Duet | A built-in dot. Each morning it collects the latest results from other dots, due reminders, recent notes and relevant memories into a short brief. |
| Memory | both | Local facts about the user. They can be inspected, edited and deleted, and only relevant ones go into prompts. |
| Always available | both | A tray icon and a global hotkey (`Super+J` by default) that toggles a compact quick-ask window. The app keeps running in the tray, so dots still fire. |
| Voice (later phase) | both | Push-to-talk using whisper.cpp `whisper-server` for STT and Piper for TTS, both free and local, both optional. |
| Screen/vision (later phase) | dots | Gemma-4-E2B with mmproj (already in `~/.models`) to answer questions about a screenshot or image. |

Non-goals: cloud APIs (except opt-in Gemini, chosen in Settings), accounts, telemetry, arbitrary shell execution by the model.

## 2. Target machine (verified 2026-12-26)

- Fedora 45, kernel 7.3, AMD Ryzen 5 7430U (12 threads), 16 GB RAM, Radeon iGPU (RADV RENOIR, Vulkan, about 8 GB shared).
- llama-server builds found:
  - `~/.config/open-webui/llama.cpp/b12977/.assets/*/llama-b12977/llama-server` (build 12977, Vulkan). **Preferred.**
  - `~/.unsloth/llama.cpp/llama-server` (build 12246, Vulkan).
- Models in `~/.models/`: `Qwen3.5-4B-Q4_K_M.gguf`, `gemma-4-E2B-it-Q4_K_M.gguf` (+ `gemma-4-e2b-it.BF16-mmproj.gguf`), `Qwen3-0.6B-Q4_K_M.gguf`, others.
- Toolchain: Node 24, npm, Rust/cargo 1.100, webkit2gtk-4.1, gtk3. Tauri v2 crates are cached.

## 3. Stack (all free/open source)

- **Desktop**: Tauri v2 (Rust backend, WebKitGTK frontend). Small binary and low idle RAM.
- **Frontend**: React 19, TypeScript, Vite, Tailwind CSS v4, Zustand, react-markdown + remark-gfm, lucide-react.
- **Backend**: Rust with tokio, reqwest (streaming SSE), rusqlite (bundled SQLite), feed-rs (RSS/Atom), html2text, chrono.
- **Tauri plugins**: notification, global-shortcut.
- **Inference**: llama.cpp `llama-server`, OpenAI-compatible `/v1/chat/completions` with `--jinja` so Qwen and Gemma use native tool calling.

## 4. Architecture

```
┌──────────── React UI (src/) ─────────────┐
│ Chat · Dots · Brief · Memory · Settings  │
│ Quick-ask window (#/quick)               │
└───────────── invoke() / events ──────────┘
               │
┌──────────── Rust core (src-tauri/src/) ──┐
│ commands.rs   Tauri commands (typed API) │
│ agent.rs      agent loop: prompt → LLM → │
│               tool calls → LLM … (≤4)    │
│ llm.rs        llama-server client (SSE)  │
│ server.rs     managed llama-server proc  │
│ tools/        tool registry + impls      │
│ scheduler.rs  dots runner (30 s tick)    │
│ db.rs         SQLite + migrations        │
│ prompts.rs    compact prompts            │
│ tray.rs       tray + global hotkey       │
└──────────────────────────────────────────┘
               │ HTTP 127.0.0.1:8080
         llama-server (Vulkan or CPU)
```

The agent lives in Rust, not the webview, so dots keep running when the window is hidden.

### Event protocol (Rust → UI)
Event `agent://event`, payload `{ run_id, conversation_id, kind, data }`, where `kind` is one of
`delta` (text), `reasoning` (thinking text), `tool_call` ({name, args}), `tool_result` ({name, ok, preview}), `done` ({message_id, stats}), `error` ({message}).

### Making a 4B model reliable
1. **Compact system prompt** (under 400 tokens), and thinking off by default (`chat_template_kwargs.enable_thinking=false`). Thinking can be turned on in Settings.
2. **Tool routing**: send only about 6 relevant tools per request. Keyword routing picks them, and a core set is always included.
3. **Bounded loop**: at most 4 tool rounds. Tool outputs are truncated to about 1,500 chars.
4. **Context budget**: keep recent messages within `ctx_size - max_tokens - 512` (estimated at 3.5 chars per token). Older turns are dropped and the system prompt is kept.
5. **Fallback**: if the model writes a JSON tool call in plain text, parse it. On HTTP or tool errors, recover with a plain-text answer.
6. **Deterministic tools** for math (own expression parser), time, and file search, so the model never guesses these.
7. **Relevant memory only**: rank memories by keyword overlap and inject the top 5.

### Security
- Tools read files **only inside user-allowed folders** (default `~/Documents`, `~/Downloads`, `~/Desktop`), after canonicalizing the path and checking its prefix.
- Write tools are limited to Jackson's own DB (notes, reminders, memory). No shell tool. No deleting files.
- Dots run in **read-only mode**: no memory or note writes.
- `fetch_url` and `fetch_feed`: http/https only, 2 MB cap, 15 s timeout. Fetched content is wrapped as untrusted data in the prompt.
- Managed server binds to `127.0.0.1`. Arguments are passed as an argv vector, never through a shell.
- Strict CSP.

## 5. Data model (SQLite, `~/.local/share/jackson/jackson.db`)

- `settings(key PK, value JSON)`
- `conversations(id, title, pinned, created_at, updated_at)`
- `messages(id, conversation_id, role, content, reasoning, tool_calls JSON, tool_call_id, name, created_at)`
- `memories(id, content, kind, created_at, updated_at)`
- `notes(id, title, body, created_at, updated_at)`
- `reminders(id, text, due_at, done, created_at)`
- `dots(id, title, instruction, schedule, enabled, builtin, last_run_at, next_run_at, created_at)`
- `dot_runs(id, dot_id, started_at, finished_at, status, output, read)`

## 6. Phases

### Phase 1: Core (MVP, this session)
- Scaffold Tauri + React + Tailwind.
- SQLite with migrations; settings.
- Managed llama-server (auto-detect binary and models, start/stop, logs, health) plus attach to an external server.
- Streaming chat with the tool-calling agent loop, stop generation, persisted conversations.
- Tools: datetime, calculator, list_dir, read_file, search_files, fetch_url, fetch_feed, memory (remember/recall/forget), notes (create/search), reminders (add/list), system_status.
- Dots: CRUD, scheduler, run now, run history, notifications. Built-in Daily Brief.
- UI: sidebar (conversations), Chat, Dots, Brief, Memory, Settings (server + model + inference + folders).
- Tray and global hotkey quick-ask window.

### Phase 2: Polish and reliability
- Onboarding wizard, conversation search/rename/pin/export, message regenerate/edit.
- Light/dark theme toggle, keyboard shortcuts, scroll-to-bottom.
- Rust unit tests for tools, parser, schedule; Vitest for the UI store; mock llama-server integration test.

### Phase 3: Voice
- Optional whisper.cpp `whisper-server` (STT) and Piper (TTS), each configured by path.
- Push-to-talk in quick-ask, and spoken brief.

### Phase 4: Vision and screen
- Gemma-4-E2B + mmproj, image attach, "what's on my screen" via `grim`/xdg-desktop-portal screenshot.

### Phase 5: Integrations (read-only first)
- Local calendar `.ics` files, IMAP inbox summary (optional, credentials stored locally), Git repo status dot, local file-change watch dot.

### Phase 5b: Extensions (skills, MCP, plugins) and attachments
- **Attachments**: attach files with drag-drop, paste or the picker.
  - Text, code, Markdown, CSV and JSON are read directly. HTML is converted to text. PDF uses `pdftotext` (page-aware), falling back to the `pdf-extract` crate. DOCX is unzipped from `word/document.xml`.
  - Images go to the model as `image_url` only when the server reports vision; otherwise Jackson says the current model can't see images.
  - Long documents are chunked, and only the chunks that best match the question are sent (lexical retrieval with page labels). A `read_attachment` tool lets the model read more.
- **Skills**: Claude-compatible folders `~/.local/share/jackson/skills/<name>/SKILL.md`, with frontmatter `name`, `description`, and optional `triggers` and `tools`.
  - Jackson injects at most **one** skill per turn, chosen with `/skill` or by keyword match, so prompts stay small.
- **MCP**: hand-written JSON-RPC client.
  - Transports: stdio (argv, no shell) and Streamable HTTP (JSON or SSE replies, `Mcp-Session-Id`).
  - MCP tools appear as `mcp_<server>_<tool>`, and only the top 3 by relevance are offered per turn.
  - Each server has an approval mode: `ask` (an approval card appears in chat) or `always`.
  - MCP tools never run in dots unless the server is set to `allow_in_dots` and `always`.
  - Standard `{"mcpServers": {…}}` JSON can be imported.
- **Plugins**: `~/.local/share/jackson/plugins/<name>/plugin.json` bundles skills, MCP servers (disabled until the user enables them) and dot templates. They are installed by copying a folder. Plugins can't run code of their own; only MCP servers the user enables run.

### Phase 5d: Office files
- **Slides, documents, spreadsheets**: the model writes Markdown (`.pptx`, `.docx`) or CSV (`.xlsx`) in a fenced block; Rust builds the real file. No office suite, Python or cloud service is needed.
- Three starter skills (`slides`, `documents`, `spreadsheets`) teach the format. The user can edit, disable or delete them.
- Not supported yet: images and charts inside files, and reading or editing existing `.pptx`/`.xlsx` files.

### Phase 6: Packaging
- `npm run tauri build`: RPM for Fedora, plus docs.

## 7. Run instructions (dev)

```bash
cd /home/muhammad/Music/test
npm install
npm run tauri dev
```
In Settings → Server, pick the llama-server binary and a model, then press Start. Or point Jackson at an already running server on `http://127.0.0.1:8080`.

Recommended manual server:
```bash
LLAMA=~/.config/open-webui/llama.cpp/b12977/.assets/*/llama-b12977/llama-server
$LLAMA -m ~/.models/Qwen3.5-4B-Q4_K_M.gguf --host 127.0.0.1 --port 8080 \
  -c 8192 -ngl 99 --jinja -t 6
```
