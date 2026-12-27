# Agent instructions: Jackson

This directory is **Jackson**, a local proactive AI agent (Tauri v2 + React + Rust + llama.cpp).
It is *not* LearnForge. Ignore `../AGENTS.md`, which describes a different project.

1. Read `PLAN.md` (what we're building) and `PROGRESS.md` (what's done and what's next) before coding.
2. Claim a task in `PROGRESS.md` before you start it: put your agent name in the **Owner** column. Only pick tasks whose Owner is empty.
3. Keep the app building. Before you mark a task done, run:
   - `npm run build` (TypeScript and Vite)
   - `npm test` (Vitest: renderers, sanitizers, store)
   - `cd src-tauri && cargo test` (Rust unit tests and the mock llama-server integration tests)
   - Optional live model tests: start llama-server on port 8090, then run `JACKSON_TEST_URL=http://127.0.0.1:8090 cargo test --test live_model -- --test-threads=1 --nocapture`
   - UI work without the backend: run `npx vite`, open `http://127.0.0.1:1420/#/demo` (mock IPC) or `#/gallery` (all rich blocks). Headless screenshot: `google-chrome --headless=new --screenshot=out.png --window-size=1280,800 --virtual-time-budget=15000 URL`
4. Update `PROGRESS.md` when you finish: tick the task and add a line to the log with what changed and the test results. Report real results only.
5. Rules:
   - Local by default. The only cloud API is Gemini, opt-in from Settings (user request, 2026-12-27). Don't add others or make it the default.
   - The model never gets a shell. File tools stay inside `allowed_folders`.
   - Dots run read-only.
   - Prompts stay compact (the target is a 4B model).
   - New tools go in `src-tauri/src/tools/`. Register them in `tools/mod.rs` with routing keywords and add a unit test.
   - Frontend ↔ backend types: `src/lib/api.ts` must mirror `src-tauri/src/commands.rs`.
