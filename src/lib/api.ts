// Typed wrappers around Tauri commands. Keep in sync with src-tauri/src/commands.rs.
import { invoke } from "@tauri-apps/api/core";

export interface Settings {
  user_name: string;
  provider: "local" | "gemini";
  gemini_api_key: string;
  gemini_model: string;
  gemini_url: string;
  server_url: string;
  api_key: string;
  autostart_server: boolean;
  server_binary: string;
  model_path: string;
  mmproj_path: string;
  port: number;
  ctx_size: number;
  gpu_layers: number;
  threads: number;
  batch_size: number;
  extra_args: string;
  temperature: number;
  top_p: number;
  top_k: number;
  repeat_penalty: number;
  max_tokens: number;
  seed: number;
  thinking: boolean;
  system_prompt_extra: string;
  allowed_folders: string[];
  hotkey: string;
  memory_enabled: boolean;
  notifications: boolean;
  theme: "system" | "light" | "dark";
  onboarded: boolean;
  mcp_servers: McpServerConfig[];
  skills_disabled: string[];
  plugins_disabled: string[];
}

export interface Attachment {
  id: string;
  conversation_id: string | null;
  message_id: string | null;
  name: string;
  kind: "text" | "code" | "pdf" | "docx" | "csv" | "json" | "html" | "image";
  mime: string;
  size: number;
  sha256: string;
  path: string;
  pages: number;
  chars: number;
  preview: string;
  created_at: string;
}

export interface StageResult {
  ok: Attachment | null;
  error: string | null;
  name: string;
}

export interface Skill {
  id: string;
  name: string;
  description: string;
  triggers: string[];
  tools: string[];
  body: string;
  source: string;
  path: string;
  enabled: boolean;
}

export interface McpServerConfig {
  name: string;
  transport: "stdio" | "http";
  command: string;
  args: string[];
  env: Record<string, string>;
  url: string;
  headers: Record<string, string>;
  enabled: boolean;
  approval: "ask" | "always";
  allow_in_dots: boolean;
  plugin: string | null;
}

export interface McpTool {
  name: string;
  description: string;
  inputSchema: unknown;
}

export interface McpEntry {
  config: McpServerConfig;
  status: { name: string; connected: boolean; connecting: boolean; error: string | null; tools: McpTool[]; server_info: { name?: string; version?: string } | null };
}

export interface WsFile {
  path: string;
  size: number;
  modified: number;
}

export interface WorkspaceInfo {
  root: string;
  preview_url: string;
  files: WsFile[];
}

export interface DotTemplate {
  title: string;
  instruction: string;
  schedule: string;
}

export interface Plugin {
  name: string;
  version: string;
  description: string;
  author: string;
  path: string;
  enabled: boolean;
  skills_dir: string | null;
  skill_count: number;
  mcp_servers: McpServerConfig[];
  dots: DotTemplate[];
}

export interface Conversation {
  id: string;
  title: string;
  pinned: boolean;
  created_at: string;
  updated_at: string;
}

export interface Stats {
  prompt_tokens: number;
  completion_tokens: number;
  tokens_per_second: number;
  elapsed_ms: number;
  ttft_ms: number;
  ctx_size?: number;
  tools_used?: string[];
  skill?: string | null;
}

export interface ToolCallJson {
  id: string;
  type: "function";
  function: { name: string; arguments: string };
}

export interface Message {
  id: string;
  conversation_id: string;
  role: "user" | "assistant" | "tool" | "system";
  content: string;
  reasoning: string;
  tool_calls: ToolCallJson[] | null;
  tool_call_id: string | null;
  name: string | null;
  stats: Stats | null;
  created_at: string;
  attachments?: Attachment[];
}

export interface Memory {
  id: string;
  content: string;
  kind: string;
  created_at: string;
  updated_at: string;
}

export interface Note {
  id: string;
  title: string;
  body: string;
  created_at: string;
  updated_at: string;
}

export interface Reminder {
  id: string;
  text: string;
  due_at: string | null;
  done: boolean;
  notified: boolean;
  created_at: string;
}

export interface Dot {
  id: string;
  title: string;
  instruction: string;
  schedule: string;
  enabled: boolean;
  builtin: string | null;
  last_run_at: string | null;
  next_run_at: string | null;
  created_at: string;
}

export interface DotRun {
  id: string;
  dot_id: string;
  started_at: string;
  finished_at: string | null;
  status: "running" | "ok" | "error";
  output: string;
  read: boolean;
}

export interface ServerStatus {
  provider: Settings["provider"];
  managed_running: boolean;
  healthy: boolean;
  error: string | null;
  info: {
    n_ctx?: number;
    model_path?: string;
    build_info?: string;
    models?: string[];
    modalities?: { vision?: boolean; audio?: boolean };
  };
}

export interface Detected {
  binaries: string[];
  models: { path: string; name: string; size_mb: number; is_mmproj: boolean }[];
}

export interface RunStarted {
  run_id: string;
  conversation_id: string;
  user_message: Message | null;
}

/** Payload of the `agent://event` event. */
export type AgentEvent = {
  run_id: string;
  conversation_id: string;
} & (
  | { kind: "start"; data: { tools: string[] } }
  | { kind: "delta"; data: string }
  | { kind: "reasoning"; data: string }
  | { kind: "tool_call"; data: { id: string; name: string; args: Record<string, unknown> } }
  | { kind: "tool_result"; data: { id: string; name: string; ok: boolean; preview: string } }
  | { kind: "done"; data: { message: Message | null; cancelled: boolean } }
  | { kind: "reset"; data: { reason: string } }
  | { kind: "skill"; data: { id: string; name: string } }
  | { kind: "approval"; data: { id: string; server: string; tool: string; args: Record<string, unknown> } }
  | { kind: "error"; data: { message: string } }
);

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),

  serverStatus: () => invoke<ServerStatus>("server_status"),
  geminiModels: (apiKey: string) => invoke<string[]>("gemini_models", { apiKey }),
  serverDetect: () => invoke<Detected>("server_detect"),
  serverStart: () => invoke<void>("server_start"),
  serverStop: () => invoke<void>("server_stop"),
  serverLogs: (tail = 400) => invoke<string[]>("server_logs", { tail }),
  testInference: () => invoke<{ reply: string; stats: Stats }>("test_inference"),

  listConversations: () => invoke<Conversation[]>("list_conversations"),
  getMessages: (conversationId: string) => invoke<Message[]>("get_messages", { conversationId }),
  renameConversation: (id: string, title: string) => invoke<void>("rename_conversation", { id, title }),
  pinConversation: (id: string, pinned: boolean) => invoke<void>("pin_conversation", { id, pinned }),
  deleteConversation: (id: string) => invoke<void>("delete_conversation", { id }),
  exportConversation: (id: string) => invoke<string>("export_conversation", { id }),
  sendMessage: (conversationId: string | null, text: string, attachmentIds: string[] = []) =>
    invoke<RunStarted>("send_message", { conversationId, text, attachmentIds }),
  rerunFrom: (conversationId: string, fromMessageId: string, newText?: string) =>
    invoke<RunStarted>("rerun_from", { conversationId, fromMessageId, newText: newText ?? null }),
  stopRun: (runId: string) => invoke<void>("stop_run", { runId }),

  listMemories: () => invoke<Memory[]>("list_memories"),
  addMemory: (content: string) => invoke<Memory>("add_memory", { content }),
  updateMemory: (id: string, content: string) => invoke<void>("update_memory", { id, content }),
  deleteMemory: (id: string) => invoke<void>("delete_memory", { id }),

  listNotes: () => invoke<Note[]>("list_notes"),
  deleteNote: (id: string) => invoke<void>("delete_note", { id }),
  listReminders: () => invoke<Reminder[]>("list_reminders"),
  addReminder: (text: string, due?: string) => invoke<string>("add_reminder", { text, due: due ?? null }),
  setReminderDone: (id: string, done: boolean) => invoke<void>("set_reminder_done", { id, done }),
  deleteReminder: (id: string) => invoke<void>("delete_reminder", { id }),

  listDots: () => invoke<Dot[]>("list_dots"),
  saveDot: (dot: Dot) => invoke<Dot>("save_dot", { dot }),
  deleteDot: (id: string) => invoke<void>("delete_dot", { id }),
  runDotNow: (id: string) => invoke<DotRun>("run_dot_now", { id }),
  listDotRuns: (dotId?: string, limit = 30) => invoke<DotRun[]>("list_dot_runs", { dotId: dotId ?? null, limit }),
  markRunsRead: (dotId?: string) => invoke<void>("mark_runs_read", { dotId: dotId ?? null }),

  exportAllData: () => invoke<string>("export_all_data"),
  importData: (json: string) => invoke<number>("import_data", { json }),
  deleteAllData: (confirm: string) => invoke<void>("delete_all_data", { confirm }),
  getAutostart: () => invoke<boolean>("get_autostart"),
  setAutostart: (enabled: boolean) => invoke<void>("set_autostart", { enabled }),

  stageAttachmentPaths: (paths: string[]) => invoke<StageResult[]>("stage_attachment_paths", { paths }),
  stageAttachmentBytes: (name: string, dataBase64: string) => invoke<Attachment>("stage_attachment_bytes", { name, dataBase64 }),
  removeStagedAttachment: (id: string) => invoke<void>("remove_staged_attachment", { id }),
  attachmentImage: (id: string) => invoke<string>("attachment_image", { id }),

  listSkills: () => invoke<Skill[]>("list_skills"),
  saveSkill: (skill: Skill) => invoke<string>("save_skill", { skill }),
  deleteSkill: (id: string) => invoke<void>("delete_skill", { id }),
  setSkillEnabled: (id: string, enabled: boolean) => invoke<void>("set_skill_enabled", { id, enabled }),

  mcpStatus: () => invoke<McpEntry[]>("mcp_status"),
  mcpSaveServers: (servers: McpServerConfig[]) => invoke<void>("mcp_save_servers", { servers }),
  mcpParseJson: (text: string) => invoke<McpServerConfig[]>("mcp_parse_json", { text }),
  mcpReconnect: (name: string) => invoke<void>("mcp_reconnect", { name }),
  mcpLogs: (tail = 300) => invoke<string[]>("mcp_logs", { tail }),
  respondApproval: (id: string, allow: boolean, always = false, server?: string) =>
    invoke<void>("respond_approval", { id, allow, always, server: server ?? null }),

  listPlugins: () => invoke<Plugin[]>("list_plugins"),
  installPlugin: (folder: string) => invoke<Plugin>("install_plugin", { folder }),
  uninstallPlugin: (name: string) => invoke<void>("uninstall_plugin", { name }),
  setPluginEnabled: (name: string, enabled: boolean) => invoke<void>("set_plugin_enabled", { name, enabled }),

  workspaceInfo: (conversationId: string) => invoke<WorkspaceInfo>("workspace_info", { conversationId }),
  workspaceRead: (conversationId: string, path: string) => invoke<string>("workspace_read", { conversationId, path }),
  workspaceTest: (conversationId: string, path?: string, width?: number) =>
    invoke<string>("workspace_test", { conversationId, path: path ?? null, width: width ?? null }),
  workspaceOpen: (conversationId: string, path: string) => invoke<void>("workspace_open", { conversationId, path }),
  workspaceExport: (conversationId: string, destination: string, overwrite: boolean) =>
    invoke<string>("workspace_export", { conversationId, destination, overwrite }),

  hideQuick: () => invoke<void>("hide_quick"),
  openMain: (conversationId?: string) => invoke<void>("open_main", { conversationId: conversationId ?? null }),
};

export function errMsg(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}
