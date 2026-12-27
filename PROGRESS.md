# Jackson: progress tracker

> Shared state for every agent working on Jackson. Read `AGENTS.md` first.
> Claim a task by writing your name in **Owner** before you start. Tick it and add a log line when you're done.

## Status at a glance
- **Phase 1 (Core MVP): done.**
- **Phase 2 (polish, rich rendering, tests): done**, except 2.7 (summarization), 2.10 (icon) and virtualization (part of 2.9).
- **Phase 5b (attachments, skills, MCP, plugins): done.**
- **Phase 5c (coding workspace + agent browser): done.**
- Next up: the rest of Phase 2, then Phase 3 (voice).

## Code map
| Area | Files |
|---|---|
| App wiring, tray, hotkey, single-instance (`--quick`) | `src-tauri/src/lib.rs` |
| Tauri commands (UI API) | `src-tauri/src/commands.rs` ↔ `src/lib/api.ts` |
| Agent loop (tool rounds, text tool-call fallback, history pruning) | `src-tauri/src/agent.rs` |
| llama-server client (SSE streaming, tools, stats) | `src-tauri/src/llm.rs` |
| Managed llama-server (detect/start/stop/logs) | `src-tauri/src/server.rs` |
| Dots scheduler + daily brief + reminder notifications | `src-tauri/src/scheduler.rs` |
| Tools | `src-tauri/src/tools/{mod,calc,files,web,local}.rs` |
| SQLite schema + queries | `src-tauri/src/db.rs` (DB at `~/.local/share/jackson/jackson.db`) |
| Prompts | `src-tauri/src/prompts.rs` |
| Settings | `src-tauri/src/settings.rs` ↔ `src/pages/Settings.tsx` |
| UI state | `src/lib/store.ts` (zustand) |
| UI pages | `src/pages/{Chat,Brief,Dots,Memory,Settings,QuickAsk}.tsx` |
| UI components | `src/components/{Sidebar,MessageList,Composer,Markdown,ArtifactPanel,Onboarding,ui}.tsx` |
| Rich rendering (Mermaid, SVG, HTML, math, fence repair, sanitizers) | `src/components/rich/*` |
| Side panel for diagrams, SVG, HTML and long code | `src/lib/artifact.ts`, `src/components/ArtifactPanel.tsx` |
| Save/open file helpers (dialog plugin) | `src/lib/files.ts` |
| Dev pages without the backend | `#/gallery[-dark][-panel]` (`src/pages/Gallery.tsx`) and `#/demo[-dark][-setup][-settings]` (`src/lib/mockTauri.ts`) |
| Attachments (extract, store, retrieval excerpts, `read_attachment`) | `src-tauri/src/attachments.rs`, UI `src/components/Attachments.tsx` + `Composer.tsx` |
| Skills (`SKILL.md` loader/selector/seed) | `src-tauri/src/skills.rs` |
| MCP client (stdio + Streamable HTTP) + manager | `src-tauri/src/mcp.rs` |
| Plugins (`plugin.json` bundles) | `src-tauri/src/plugins.rs`, docs `docs/PLUGINS.md`, example `examples/plugins/daily-learning` |
| Tool plumbing (`ToolSpec`, MCP specs, approval callback) | `src-tauri/src/tools/mod.rs`, `agent::{plan_turn, select_mcp, AgentExt}` |
| Extensions UI (Skills / MCP / Plugins tabs) | `src/pages/Extensions.tsx` |
| Coding workspace (`~/.jackson/chat/<id>/`, sandbox, export, save_external) | `src-tauri/src/workspace.rs` |
| Preview server (127.0.0.1 + token, `__frame` viewport emulation, report endpoint) | `src-tauri/src/preview.rs` |
| Agent browser (hidden WebKit window, probe JS, summarize, static fallback) | `src-tauri/src/browser.rs` |
| Project panel UI | `src/components/WorkspacePanel.tsx`, `src/lib/preview.ts` |
| Office files (`.pptx`, `.docx`, `.xlsx` builders, request detection) | `src-tauri/src/office/{mod,pptx,docx,xlsx}.rs`; try one with `cargo run --example office_build -- deck.md deck.pptx` |
| Tests | `src/__tests__/*.test.ts` (Vitest), `src-tauri/tests/mock_server.rs` (scripted fake llama-server), `src-tauri/tests/live_model.rs` (real model) |

## Phase 1: Core MVP ✅
| # | Task | Owner | Status |
|---|---|---|---|
| 1.1 | Scaffold Tauri v2 + React 19 + Vite + Tailwind v4 | claude | ✅ |
| 1.2 | SQLite schema/migrations, settings persistence | claude | ✅ |
| 1.3 | llama-server client: streaming, tool calls, reasoning, stats, cancel | claude | ✅ |
| 1.4 | Managed llama-server: auto-detect binaries/models, start/stop, logs, 127.0.0.1 only | claude | ✅ |
| 1.5 | Agent loop: ≤4 rounds, ≤3 calls/round, tool routing (≤6 tools), text tool-call fallback, `<think>` split | claude | ✅ |
| 1.6 | Tools: datetime, calculator, memory (remember/recall/forget), notes, reminders, list_dir/search_files/read_file (sandboxed), fetch_url, fetch_feed, system_status | claude | ✅ |
| 1.7 | Dots: CRUD, schedules (`manual`, `every:Nm/h`, `daily@`, `weekdays@`, `weekly:day@`), 30 s scheduler, read-only runs, notifications, run history | claude | ✅ |
| 1.8 | Daily brief (built-in dot, 08:00), Brief page | claude | ✅ |
| 1.9 | Chat UI: streaming, tool chips, reasoning fold, stop, edit, regenerate, copy, stats, context meter | claude | ✅ |
| 1.10 | Sidebar: conversations, search, pin, rename, delete (with confirm), collapse (Ctrl+B) | claude | ✅ |
| 1.11 | Memory & notes page (memories CRUD, notes, reminders) | claude | ✅ |
| 1.12 | Settings page (server, generation, profile, folders, desktop) | claude | ✅ |
| 1.13 | Tray icon, close-to-tray, quick-ask window, global hotkey, `jackson --quick` | claude | ✅ |

## Phase 2: Polish and reliability
| # | Task | Owner | Status |
|---|---|---|---|
| 2.1 | First-launch onboarding wizard: detect binary/model → start → test reply | claude | ✅ |
| 2.2 | Export conversation to Markdown file (backend `export_conversation` exists; add save dialog via `tauri-plugin-dialog`) | claude | ✅ |
| 2.3 | Full data export/import (JSON of all tables) and "delete all data" with confirm | claude | ✅ |
| 2.4 | Vitest for `store.ts` event handling; screenshots via headless Chrome of `#/demo` and `#/gallery`; no Playwright yet | claude | ✅ |
| 2.5 | Mock llama-server (tiny Rust/axum or Node script that replays SSE incl. tool_calls) + integration test of `agent_loop` that runs in CI without a model | claude | ✅ |
| 2.6 | Better tool routing: fallback "second chance". If the model answers "I can't" and no tools were offered, retry with the full read-only tool set | claude | ✅ |
| 2.7 | Conversation summarization when history is pruned (one extra call, cached in `conversations.summary`) | | ☐ |
| 2.8 | Autostart on login (`~/.config/autostart/jackson.desktop` with `--hidden`) toggle in Settings | claude | ✅ |
| 2.9 | Memoize messages (done: Markdown is memoized per message). Virtualize long lists (not done) | claude | 🟡 partial |
| 2.11 | Rich chat rendering: Mermaid diagrams, SVG preview, HTML preview, KaTeX math, syntax highlighting, artifact side panel | claude | ✅ |
| 2.10 | Proper app icon (current one is a generated placeholder) | | ☐ |

## Phase 5b: Extensions and attachments
| # | Task | Owner | Status |
|---|---|---|---|
| X.1 | Attachments: extract (txt/code/md/csv/json/html/pdf/docx/images), store, link to messages, retrieval into prompt, `read_attachment` tool | claude | ✅ |
| X.2 | Attachment UI: picker, drag-drop (Tauri), paste images, chips, thumbnails | claude | ✅ |
| X.3 | Skills: SKILL.md loader, seeded examples, auto/`/slash` selection, editor UI | claude | ✅ |
| X.4 | MCP client: stdio + streamable HTTP, tools/list + tools/call, manager, routing, approval flow | claude | ✅ |
| X.5 | MCP UI: servers list/status/tools, add/edit, JSON import, approval cards | claude | ✅ |
| X.6 | Plugins: plugin.json bundles (skills + MCP + dot templates), install/uninstall/enable | claude | ✅ |

## Phase 5c: Coding workspace + agent browser
| # | Task | Owner | Status |
|---|---|---|---|
| W.1 | Per-chat workspace `~/.jackson/chat/<id>/` + sandboxed file tools (write/append/edit/read/list/delete) | claude | ✅ |
| W.2 | Local preview server (127.0.0.1, secret token, no-store) + report endpoint | claude | ✅ |
| W.3 | Agent browser (hidden WebKit window): open/click/query → errors, failed resources, links, layout, a11y; static fallback | claude | ✅ |
| W.4 | Export workspace / save content to user folder (approval card, path safety) | claude | ✅ |
| W.5 | Coding mode: prompts, more rounds/tokens, arg compaction, cut-off detection | claude | ✅ |
| W.6 | Workspace panel UI: preview (desktop/mobile), files, code view, test, open in browser, save to folder | claude | ✅ |

## Phase 5d: Office files (slides, documents, spreadsheets)
| # | Task | Owner | Status |
|---|---|---|---|
| O.1 | Builders: Markdown → `.pptx` / `.docx`, CSV → `.xlsx` (formulas, sheets), pure Rust | claude | 🟡 |
| O.2 | Skills `slides`, `documents`, `spreadsheets`; intent routing; save through the workspace handshake | claude | 🟡 |
| O.3 | Project panel: preview and open office files | claude | 🟡 |

## Phase 3: Voice (free/local)
| # | Task | Owner | Status |
|---|---|---|---|
| 3.1 | STT via whisper.cpp `whisper-server` (managed like llama-server; settings for binary + ggml model) | | ☐ |
| 3.2 | Mic capture in webview (MediaRecorder → WAV/16 kHz) → `transcribe` command | | ☐ |
| 3.3 | TTS via Piper (binary + `.onnx` voice), `speak` command, play in webview | | ☐ |
| 3.4 | Push-to-talk in Quick Ask + "read my brief aloud" | | ☐ |

## Phase 4: Vision and screen
| # | Task | Owner | Status |
|---|---|---|---|
| 4.1 | Image attachments in chat (send as `image_url` data URI when server `modalities.vision` is true; otherwise explain the limit) | | ☐ |
| 4.2 | "Look at my screen": screenshot via xdg-desktop-portal (ashpd crate) → vision model (Gemma-4-E2B + mmproj) | | ☐ |

## Phase 5: Integrations (read-only first)
| # | Task | Owner | Status |
|---|---|---|---|
| 5.1 | Local calendar: read `.ics` files/URLs → `calendar_today` tool + brief section | | ☐ |
| 5.2 | IMAP inbox summary tool (credentials stored locally, read-only) | | ☐ |
| 5.3 | Git repos status tool (`git` with fixed args on allowed folders) | | ☐ |
| 5.4 | Weather via Open-Meteo (free, no key) tool | | ☐ |

## Phase 6: Packaging
| # | Task | Owner | Status |
|---|---|---|---|
| 6.1 | `npm run tauri build` → RPM; verify install on Fedora | | ☐ |
| 6.2 | README with setup and screenshots | | ☐ |

## Rich rendering: how it works (Phase 2.11)
- Fenced blocks become live previews once the reply finishes. While a reply is still streaming they show as code (`Markdown streaming` prop).
- ```` ```mermaid ```` is lazy-loaded (`mermaid` chunk). It runs `fixMermaid()` first, which quotes labels containing ()/:; etc. and adds a missing direction. Renders are serialized. Output goes through DOMPurify with the svg profile (no foreignObject or scripts).
  - Dark mode uses CSS overrides (`.mermaid-wrap` in `styles.css`), because Mermaid 13 ignores re-initialize and theme directives.
  - If rendering fails, the user sees the code plus an **Ask Jackson to fix** button that sends the error back to the model. This is a user-initiated repair, at most one per click.
- ```` ```svg ```` (or xml that starts with `<svg`) is sanitized, then shown as an `<img src="data:image/svg+xml">`, so scripts can never run.
- ```` ```html ```` is sanitized (no scripts, forms or external URLs) and shown in `<iframe sandbox="">`. It renders static HTML and CSS only, by design.
- Math: `remark-math` + `rehype-katex`. `prepMath()` converts `\( \)`/`\[ \]`, turns single-line `$$…$$` into display math, and escapes currency (`$5`).
- `repairFences()` closes a code fence the model forgot (seen with Qwen3.5-4B on SVG).
- Prompt side: `prompts::render_hints(query)` adds Mermaid/SVG/HTML/math instructions **only** when the query looks visual or mathematical. `agent::plan_tools()` offers **no tools** for pure visual requests.
- Every block has Preview/Code tabs, Copy, Save as file, and Open in side panel.

## Extensions: how it works (Phase 5b)
- **Data dirs** (under `~/.local/share/jackson/`): `attachments/` (copies of attached files), `skills/<id>/SKILL.md`, `plugins/<name>/`. Unit tests use a temp dir (`db::data_dir()` with `cfg(test)`); integration tests can set `JACKSON_DATA_DIR`.
- **Attachments**:
  - Files are staged when added (`stage_attachment_paths` / `stage_attachment_bytes`), linked to the user message by `send_message(attachment_ids)`, and saved in the `attachments` table (DB migration v2).
  - Files from the current turn go into the prompt as `<attachment>` excerpts, sized to the context budget. Long documents are chunked per page and the chunks that best match the question are chosen. Older turns show only `[attached: names]`, and the model can call `read_attachment(name, query|page|offset)` to read more.
  - Images go to the model only if `/props` reports `modalities.vision`; otherwise the model is told it can't see them.
  - Staged files that are never sent are cleaned up after a day, and so are orphans left by deleted messages.
- **Skills**:
  - `skills::select()`: a `/id` prefix wins. Otherwise a skill is chosen when a trigger word matches, or when the description overlaps the message by at least 3 words.
  - At most one skill per turn; its instructions (up to 2,400 chars) go into the system prompt, and any `tools:` it lists are always offered.
  - Three starter skills are created on first run (`.seeded` marker).
- **MCP**:
  - Server configs live in `settings.mcp_servers`. Plugin servers are merged in by `effective_mcp_configs()`, and user entries win on name clashes.
  - Enabled servers connect at startup and whenever the list is saved (`McpManager::sync`).
  - Tools are named `mcp_<server>_<tool>`. Up to 3 are offered per turn, or 5 when the message names the server.
  - Approval goes `ApproveFn` → `agent://event` of kind `approval` → `respond_approval`, and times out after 180 s (treated as a denial).
  - Tool output is labeled untrusted. Dots get MCP tools only from servers set to `always` + `allow_in_dots`.
- **Plugins**: installing copies the folder (no symlinks, limits of 20 MB and 500 files). Their MCP servers start disabled. Disabling or uninstalling a plugin stops its servers. Plugin skills are read-only (the UI offers "Make an editable copy").

## Coding workspace + agent browser: how it works (Phase 5c)
- **Workspace**: each chat has a project folder at `~/.jackson/chat/<conversation_id>/` (override with `JACKSON_WORKSPACE_DIR`; unit tests use a temp dir).
  - Tools: `ws_write_file` (with `append`), `ws_edit_file` (exact match, then a whitespace-tolerant fallback), `ws_read_file`, `ws_list_files`, `ws_delete_file`.
  - Paths are relative only: no `..`, no hidden files, no symlinks out of the folder (tested). Limits: 1 MB per file, 50 MB / 500 files per workspace.
  - The workspace is deleted with its chat.
- **Coding mode** (`prompts::is_coding`): turned on by web words (website, landing page, html…), or always once the chat has project files.
  - Adds `coding_hints()`, offers the coding toolset (`agent::coding_tools`), allows 10 rounds, and raises max tokens to ≥3072 (capped by context).
  - Coding tools are never keyword-routed in normal chats.
- **File contents never go through JSON** (`fileblocks.rs`, `agent_loop`):
  - `ws_write_file` takes *only a path*. Jackson fills in the content from the matching named block, else the next unnamed block in that reply, else an unclaimed block from an earlier round (FIFO).
  - **Handshake** (what Qwen3.5-4B actually does): it calls `ws_write_file("index.html")` before writing anything. The call is deferred with the reply "Ready to save index.html, send it in one code block". The next round offers **no tools**, so the model replies with text, and that reply's code block is saved under the awaited path.
  - Up to 2 re-asks if no block arrives. `CODING_ROUNDS` = 14 to cover the extra handshake rounds. If the step limit runs out, the reply lists the saved files instead of coming back empty.
  - Named blocks (```` ```html index.html ````, a `**index.html**` label above the block, …) are saved even without a call.
  - Why: small models break JSON when escaping whole files, and llama-server then returns HTTP 500 "Failed to parse tool call arguments as JSON", killing the turn.
  - A first attempt that removed `ws_write_file` entirely failed live: Qwen3.5-4B kept calling tools, abused `ws_edit_file` with an empty `old_text`, and then claimed success. Keep a path-only write tool.
  - `ws_edit_file` with an empty `old_text` is rejected with guidance.
  - Guard: if a coding turn ends while the project folder is still empty, the model gets one nudge (`prompts::NO_FILES_SAVED`).
  - A block cut off by the token limit is saved, and the model is told to continue with ```` ```html index.html (continued) ````, which appends.
- **Recovery from that server error**: `agent::is_tool_json_error` → `LoopEvent::Reset` (the UI drops the streamed text) plus a nudge to use fenced blocks, up to 2 retries per turn.
- **Context savers**:
  - `agent::compact_args_for` replaces file contents in tool-call history with `[N chars, saved]`: always for file writes over 200 chars, and for any argument over 1,200 chars.
  - When output hits the length limit mid-call (`finish_reason=length` with invalid JSON), the call isn't run and the model is told to write in parts.
- **Preview**: `PreviewServer` serves `http://127.0.0.1:<random>/<token>/<conv>/<path>` with no-store caching. The UI iframe needs CSP `frame-src http://127.0.0.1:*` (set in `tauri.conf.json`).
- **Agent browser** (`LiveBrowser`):
  - The window (label `agentbrowser`) is created visible + unfocused, then minimized. A never-shown GTK window has 0px width, which breaks layout checks. It's in no capability, so Tauri commands are denied inside it.
  - `PROBE_JS` runs in all frames, hooks console/errors/failed resources, and POSTs a report to `/__jackson_report` keyed by a probe id.
  - Width emulation goes through `/<token>/__frame/<conv>/<page>?w=390`: an iframe of that width, so media queries behave as on a phone.
  - Actions (click/type/query) are `eval`'d inside that iframe. Reports time out after 15 s, falling back to a static check.
  - Diagnostic: `target/debug/jackson --selftest-browser <dir>` prints reports for open (1280 and 390), click and query.
- **Saving outside the sandbox**: `export_workspace(destination)` and `save_file(path, content)` both show an approval card first.
  - Destinations must be inside home and not in hidden folders.
  - A bare name goes to `~/Desktop/<name>`.
  - Existing files are never replaced unless `overwrite`, which the card warns about.
  - From the UI, the Project panel's **Save to folder** uses a folder dialog with no approval step, and asks before overwriting. Every assistant reply also has a "Save reply as a file" button.

## Office files: how it works (Phase 5d)
- **Same path as code files**: `ws_write_file("deck.pptx")` or a ```` ```pptx deck.pptx ```` block. `workspace::write` sees the extension and calls `office::build`. Handshake, prefill, append and cut-off handling are the ones from Phase 5c.
- **Source is kept** in the hidden `.office/` folder of the workspace (`.src` text, `.html` preview, `.sum` hash). `ws_read_file` and `ws_edit_file` work on the source and rebuild the file. If the user changed the file in their office app, that version is renamed to `<name>-edited.<ext>` before a rebuild.
- **Routing**: `office::intent` detects requests to *create* a file (not "summarize this presentation"). `agent::office_turn` also covers follow-ups in chats that only have office files. It selects the skill by id, so the three skills have no triggers. A skill that lists `ws_write_file` in `tools:` gets file mode. If the skill is disabled, the feature is off.
- **Slides**: `# ` title, `## ` slide, `### ` columns, tables, `Notes:`, `Theme:`. Text is shrunk to 16 pt at most, then split into "(cont.)" slides.
- **Spreadsheets**: formulas are parsed and only known functions pass (no WEBSERVICE, HYPERLINK, DDE or external files); invalid ones are saved as text and reported to the model. `{row}`, `{prev}`, `{total}` save the model from counting rows. A Total row whose SUM stops early is extended, and the reply says so (Qwen3.5-4B got this wrong in the first live run).
- Formulas have no cached values: Excel and LibreOffice calculate on open, but simple viewers may show them blank.

## Known issues / notes
- **Wayland hotkey:** the Tauri global shortcut only fires under X11/XWayland focus. On GNOME Wayland, bind a custom shortcut to `jackson --quick` (single-instance forwards it). The Settings page explains this.
- **Speed (measured):** Qwen3.5-4B Q4_K_M on Vulkan (Radeon 7430U iGPU), llama.cpp b12977: about **10 tok/s** generation. A plain reply takes about 2–6 s. One tool round takes about 12–25 s because the prompt is reprocessed. Gemma-4-E2B should be faster; not measured yet.
- Thinking mode is off by default (`chat_template_kwargs.enable_thinking=false`) for speed.
- Mid-conversation nudges use the `user` role, not `system`, because Qwen templates reject non-leading system messages.
- `dist/` must exist for `cargo build` (tauri `frontendDist`). Run `npm run build` once.
- The main JS bundle is about 975 kB, mostly highlight.js (common languages) + KaTeX + react-markdown. Mermaid is split out and lazy-loaded. That's fine for a desktop app loading from disk; could be trimmed later.
- The HTML preview does not run JavaScript. The iframe inherits the app CSP (`script-src 'self'`) and is sandboxed. Running JS would need a separate isolated webview.
- `live_model.rs` tests report "ok" without running when `JACKSON_TEST_URL` is unset. Don't count those as real runs. `real_filesystem_mcp_server` also needs `JACKSON_TEST_REAL_MCP=1`.
- Scanned (image-only) PDFs are rejected with "no readable text". OCR is not implemented (could use `tesseract` CLI later).
- Data export (Settings → Your data) does not include attachments or skills/plugins (those are files on disk).
- Agent browser: on GNOME a minimized "Jackson's browser" window exists while testing (no taskbar entry). Screenshots for vision models are not implemented yet. JS-heavy pages that never fire `load` hit the 15 s timeout and get a static check instead.
- Coding speed on the 7430U iGPU: building a 3-file landing page took about 195 s; a change request about 65 s. Use ctx 16384 for coding (Settings → Context) so files and history fit.
- MCP: only tools are supported. Resources, prompts, sampling and OAuth are not; server→client requests get a -32601 reply. For remote servers that need OAuth, put a bearer token in the headers.

## Log
- **2026-12-26 (claude):** Phase 1 implemented.
  - `npm run build` passes.
  - `cargo build` is clean with no warnings.
  - `cargo test`: 17 unit tests pass.
  - Live tests against Qwen3.5-4B (llama-server b12977, Vulkan, port 8090) all pass: `live_plain_chat`, `live_calculator_tool` (474.075 ✔), `live_reminder_and_memory_tools`, `live_datetime_tool`, `live_dot_feed_readonly` (fetched HN RSS).
  - `npm run tauri dev` launches: window, tray and DB created, no errors.
  - First launch pre-selects the newest detected llama-server and Qwen3.5-4B.
  - Not verified: UI visuals (no screenshot taken) and the global hotkey on Wayland.
- **2026-12-26 (claude):** Phase 2 work.
  - Rich rendering added: Mermaid, SVG, HTML preview, KaTeX math, syntax highlighting, side panel and fence repair.
  - Also added: onboarding wizard; Markdown export per chat; full JSON export/import; delete-all (type DELETE); autostart toggle (XDG); second-chance tool retry on refusals; no tools for visual requests.
  - Bug found and fixed: importing a backup duplicated the built-in Daily Brief dot.
  - Results: `npm run build` ✅. `vitest`: 21/21 ✅. `cargo test`: 19 unit tests + 7 mock-server tests ✅. `cargo build` clean.
  - Live tests on Qwen3.5-4B (port 8090, Vulkan): 7/7 ✅, including `live_mermaid_diagram` (valid flowchart with `-->`) and `live_svg_icon` (valid sun SVG). On the first run the SVG reply had no closing fence; `repairFences()` was added for that.
  - Visual check: headless-Chrome screenshots of `#/gallery`, `#/gallery-dark`, `#/gallery-panel`, `#/demo`, `#/demo-dark`, `#/demo-setup`, `#/demo-settings` look right. Two bugs found and fixed: the toggle knob overflowed, and fields showed a double focus ring.
  - Not verified: drawing inside the real Tauri/WebKitGTK window. The screenshots were taken in Chrome, which uses a different engine.
- **2026-12-26 (claude):** Phase 5b: attachments, skills, MCP and plugins.
  - Backend:
    - New modules `attachments.rs`, `skills.rs`, `mcp.rs` and `plugins.rs`. DB migration v2 adds attachments.
    - Tools refactored onto a single `ToolSpec` type covering built-in and MCP tools, with an approval callback.
    - New commands for staging files, skills CRUD, MCP status/save/import/reconnect/logs/approval, and plugin install/uninstall/enable.
  - Frontend: Extensions page (Skills, MCP servers, Plugins tabs); composer with attach button, Tauri drag-drop, pasted images and a `/skill` picker; attachment chips in messages; skill badge; MCP approval card; plugin dot templates on the Dots page.
  - Bugs found and fixed:
    - Chunks could span pages, so a page citation could be wrong. Chunks now break at page boundaries.
    - The first `npx` start of a real MCP server took more than 60 s and timed out. The initialize timeout is now 180 s.
  - Tests:
    - `npm run build` ✅. Vitest 21/21 ✅. `cargo build` clean.
    - `cargo test`: 32 unit tests ✅ (new: skills parse/select/seed, plugins install/validation, MCP config/naming, attachments chunking/retrieval/real PDF+DOCX fixtures). 13 mock-server tests ✅ (new: MCP stdio client against `tests/fixtures/echo_mcp.py`, Streamable HTTP with session IDs, agent→MCP with approval always/allowed/denied, bad command).
    - **Real MCP server**: `@modelcontextprotocol/server-filesystem` 2.6.0 via npx connected, listed 18 tools and read a file ✅.
    - **Live Qwen3.5-4B** ✅: `live_pdf_attachment_qa` answered "BLUE HERON … Page 3"; `live_skill_email_writer` produced a subject line and a ```text block; `live_mcp_tool_call` chose `mcp_echo_add(1234, 4321)` and got 5555.
  - Visual check in headless Chrome via `#/demo-ext`, `#/demo-ext-mcp` and `#/demo-approval`. Fixed: a button label wrapped, and the attachment tool chip showed a raw name.
  - Not verified in the real WebKitGTK window: drag-drop of files from Nautilus, and the native file dialogs.
- **2026-12-26 (claude):** Phase 5c: coding workspace + agent browser.
  - Added `workspace.rs`, `preview.rs` and `browser.rs`; 11 new tools; workspace commands (info/read/test/export); Project panel UI; file-save approval card; "Save reply as a file" button; `--selftest-browser`.
  - Bugs found and fixed:
    - The sandbox ancestor check walked above a not-yet-created workspace and rejected every first write.
    - A hidden GTK window reported a 0px viewport. Fixed by showing it unfocused and then minimizing.
    - Resizing a minimized window was ignored. Fixed with the iframe viewport emulation.
    - Tauri's notification script throws permission errors inside the agent window; these are filtered from reports.
  - Tests: `npm run build` ✅. Vitest 21/21 ✅. `cargo test`: 40 unit tests ✅ (workspace sandbox incl. symlink escape, export no-clobber, external path rules, preview server token/traversal/frame, browser summarize/static fallback) + 13 mock-server tests ✅.
  - **Real agent browser** (`--selftest-browser` on a page with planted bugs): caught the ReferenceError with file:line, the failed image, the missing link target, the missing viewport meta and alt text. Flagged `div.wide` overflow only at 390px. The click changed the h1, and query returned computed styles ✅.
  - **Live Qwen3.5-4B, 16k ctx** (`live_coding_workspace`, static-check browser) ✅:
    - Built index.html + style.css + script.js and tested it, with all references resolving (195 s).
    - A change request recovered from a failed exact edit via `ws_read_file` → `ws_edit_file` (65 s).
    - "Save the project to ~/Music/…" called `export_workspace`, the approval appeared, and 3 files were copied (29 s).
  - Not verified: the model driving the *live* WebKit browser inside the running app (the live browser and the model loop were each tested separately).
- **2026-12-26 (claude):** Fix for a user-reported llama-server 500 "Failed to parse tool call arguments as JSON" while coding.
  - Root cause: the model escaped a whole HTML file inside JSON tool arguments badly; llama-server's parser failed, and the turn died.
  - Fix: file contents never go through JSON (path-only `ws_write_file` + code blocks + handshake). The server error triggers a reset plus a nudge (≤2 retries). Empty-folder "done" claims get one nudge.
  - Also fixed a test race: `delete_all` removed the whole attachments dir; it now deletes only files it knows.
  - Tests:
    - `cargo test` 45 unit ✅. Mock 20 ✅ (new: exact user error → recovery, 3× error → clear failure, named blocks + test, truncated block → continuation, path-only call takes preceding/earlier blocks, empty-folder nudge, handshake call→block with no tools offered in the content round). Vitest 21 ✅. Build ✅.
    - Live Qwen3.5-4B at **8k ctx**: attempt 1 (no write tool) FAILED (edit abuse + false "done"); attempt 2 (path-only, error on missing block) FAILED (10 premature calls); attempt 3 (handshake) **passed**: 3 files built + tested (316 s), edit with read-retry (77 s), export with approval (27 s).
- **2026-12-27 (claude):** Fix for a user report: with MiniCPM5-2B at 32k ctx, a long build spec (17.7k chars) produced no files, and "continue" called the time/calculator tools.
  - Root causes (from the saved conversation):
    - In the write handshake's content round, the model kept calling `ws_write_file` or promising to write the file instead of sending a code block. Its XML-style tool call then leaked into the reply as text.
    - "continue" was not recognised as coding (no coding words, no files saved yet), so the core time/calculator tools were offered.
    - The keyword-matched "Meeting notes" skill was injected into a website spec.
  - Fixes:
    - The content round now prefills the assistant turn with ```` ```ext path ````, which forces the code block; it falls back to no prefill if the server refuses it.
    - `agent::was_coding` keeps coding mode on follow-ups.
    - Coding turns only use an explicit `/skill`.
    - XML tool calls (`<function name=…>`, `<function=…>`) are parsed, and stripped from final answers.
    - The coding reply budget is ctx/4, clamped to 3k–8k tokens.
    - An identical read-only call with an identical result gets a "nothing changed" note, and after 3 repeats the model must answer.
  - Tests: `cargo test` 47 unit ✅, 22 mock ✅ (new: prefill sent and continuation saved without stray fences, repeat guard). Vitest 21 ✅. Build ✅.
  - Live MiniCPM5-2B Q4_K_M, 32k ctx, port 8090, the user's exact spec (`live_long_spec_site`, opt-in via `JACKSON_TEST_SPEC`):
    - Before the repeat guard: index.html saved (17,001 bytes), then 12 identical `browser_open` calls (792 s).
    - After: list → write → saved index.html (13,280 bytes, 436 lines) → tested at 1280 and 390 px → answer (725 s).
    - Static check: all referenced local files exist. Not verified: whether the page meets the spec's acceptance checklist (visual or behavioural).
- **2026-12-27 (claude):** Fix for a user report: the chat froze mid-file while streaming a long page, and the turn never finished.
  - Root causes (from the saved conversation, with the model server idle):
    - **Render cost**: every streamed token re-rendered the whole reply with syntax highlighting. Measured on the real 19 kB `index.html` (Node/jsdom, `renderToString`): 49.3 ms per update, growing with length. The chat window fell behind and looked stuck.
    - **Agent hang**: the browser's window calls (build/navigate/eval) block until the UI thread answers and had no timeout (only the page report did). The last `browser_open` never returned.
    - **15 s timeouts**: the probe reported only on `load`, which waits for remote images and CDN scripts (the page used the Tailwind CDN and Unsplash images).
  - Fixes:
    - Store batches delta/reasoning events (80 ms flush, flushed before any other event).
    - Streaming Markdown skips highlighting; code blocks over 14 lines show "… N lines above …" plus the tail (`liveView`). The full render happens when the reply finishes. Now 1.3 ms per update on the same file.
    - Browser window calls run in `spawn_blocking` with a 10 s deadline (`on_ui`); a failure returns the static check plus "don't retry".
    - The agent browser gets its own WebKit data directory, so it uses a separate web process from the chat UI.
    - The probe also reports 6 s after DOMContentLoaded and lists still-loading remote resources.
  - Tests: Vitest 24 ✅ (new: batching/order, liveView). `cargo test` 48 unit ✅ (new: slow-resource summary), 22 mock ✅. Build ✅. Clippy: 2 existing warnings.
  - Not verified: a live run in the real Tauri window (separate web process, UI-call timeout under a real hang).
- **2026-12-27 (claude):** Gemini as an optional provider (user request; local stays the default).
  - Settings → Model provider: local/Gemini switch, API key, model list from the key, test. `settings.rs` (`provider`, `gemini_*`), `llm.rs` (request body, thought signatures, parallel calls sharing an index, error text), command `gemini_models`.
  - Prompt budget is 65,536 tokens on Gemini; replies get 8,192 extra tokens because thinking counts towards the limit. The status poll never calls Google.
  - The key is stored unencrypted in the local database, left out of exports, and kept on import.
  - Tests: Vitest 24 ✅. `cargo test` 52 unit ✅, 23 mock ✅ (new: Gemini parallel tool calls and signatures). Build ✅.
  - Not verified: a live reply from Gemini (no API key available).
- **2026-12-27 (claude):** User report: "Load models" didn't fill the Gemini model dropdown. Replaced the `<datalist>` (filters by the current text, weak WebKitGTK support) with a real `<select>` once models load; an empty list now says so. Tests: Vitest 24 ✅, `cargo test` 52 unit ✅, 23 mock ✅, build ✅; the click was checked in headless Chrome with mock data, not in WebKitGTK or with a real key.
- **2026-12-27 (claude):** Resizable side panel (user request). New `src/components/SidePanel.tsx` wraps `ArtifactPanel` and `WorkspacePanel`: drag the left edge, double-click to reset, arrow keys when focused. Width is shared and kept in localStorage; panel and chat each keep at least 340 px.
  - Tests: Vitest 24 ✅, `cargo test` 52 unit ✅, 23 mock ✅, build ✅. Drag over a preview iframe checked in headless Chrome (549 → 698 → 397 px, clamped at 804 and 340). Not checked in the real WebKitGTK window.
