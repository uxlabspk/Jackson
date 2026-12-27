import { create } from "zustand";
import { api, errMsg, type AgentEvent, type Conversation, type Message, type ServerStatus } from "./api";

export type Page = "chat" | "brief" | "dots" | "memory" | "extensions" | "settings";

export interface PendingApproval {
  id: string;
  server: string;
  tool: string;
  args: Record<string, unknown>;
}

export interface ToolStep {
  id: string;
  name: string;
  args: Record<string, unknown>;
  ok?: boolean;
  preview?: string;
}

export interface LiveRun {
  runId: string;
  conversationId: string;
  text: string;
  reasoning: string;
  steps: ToolStep[];
  error?: string;
  skill?: string;
  approval?: PendingApproval | null;
}

interface ChatState {
  page: Page;
  conversations: Conversation[];
  currentId: string | null;
  messages: Message[];
  live: LiveRun | null;
  lastError: string | null;
  server: ServerStatus | null;
  /** Bumped whenever the agent changes workspace files (panel refreshes). */
  workspaceRev: number;
  showWorkspace: boolean;
  setShowWorkspace: (v: boolean) => void;
  setPage: (p: Page) => void;
  refreshConversations: () => Promise<void>;
  openConversation: (id: string | null) => Promise<void>;
  send: (text: string, attachmentIds?: string[]) => Promise<boolean>;
  answerApproval: (allow: boolean, always?: boolean) => Promise<void>;
  rerun: (fromMessageId: string, newText?: string) => Promise<void>;
  stop: () => Promise<void>;
  handleEvent: (ev: AgentEvent) => void;
  setServer: (s: ServerStatus | null) => void;
  clearError: () => void;
}

const FLUSH_MS = 80;
const pending: { runId: string | null; text: string; reasoning: string; timer: ReturnType<typeof setTimeout> | null } = {
  runId: null,
  text: "",
  reasoning: "",
  timer: null,
};

type Get = () => ChatState;
type Set = (p: Partial<ChatState>) => void;

/** Apply buffered stream text to the live run in one state update. */
function flushPending(get: Get, set: Set) {
  if (pending.timer) clearTimeout(pending.timer);
  pending.timer = null;
  const live = get().live;
  if (live && live.runId === pending.runId && (pending.text || pending.reasoning)) {
    set({ live: { ...live, text: live.text + pending.text, reasoning: live.reasoning + pending.reasoning } });
  }
  pending.text = "";
  pending.reasoning = "";
}

export const useChat = create<ChatState>((set, get) => ({
  page: "chat",
  conversations: [],
  currentId: null,
  messages: [],
  live: null,
  lastError: null,
  server: null,
  workspaceRev: 0,
  showWorkspace: false,
  setShowWorkspace: (showWorkspace) => set({ showWorkspace }),

  setPage: (page) => set({ page }),
  setServer: (server) => set({ server }),
  clearError: () => set({ lastError: null }),

  refreshConversations: async () => {
    try {
      set({ conversations: await api.listConversations() });
    } catch (e) {
      set({ lastError: errMsg(e) });
    }
  },

  openConversation: async (id) => {
    set({ currentId: id, page: "chat", lastError: null, showWorkspace: false });
    if (!id) {
      set({ messages: [] });
      return;
    }
    try {
      const messages = await api.getMessages(id);
      if (get().currentId === id) set({ messages });
    } catch (e) {
      set({ lastError: errMsg(e) });
    }
  },

  send: async (text, attachmentIds = []) => {
    if (get().live) return false;
    set({ lastError: null });
    try {
      const r = await api.sendMessage(get().currentId, text, attachmentIds);
      const isNew = r.conversation_id !== get().currentId;
      set((s) => ({
        currentId: r.conversation_id,
        messages: isNew ? (r.user_message ? [r.user_message] : []) : r.user_message ? [...s.messages, r.user_message] : s.messages,
        live: { runId: r.run_id, conversationId: r.conversation_id, text: "", reasoning: "", steps: [] },
      }));
      if (isNew) get().refreshConversations();
      return true;
    } catch (e) {
      set({ lastError: errMsg(e) });
      return false;
    }
  },

  answerApproval: async (allow, always = false) => {
    const live = get().live;
    const ap = live?.approval;
    if (!live || !ap) return;
    set({ live: { ...live, approval: null } });
    await api.respondApproval(ap.id, allow, always, ap.server);
  },

  rerun: async (fromMessageId, newText) => {
    const cid = get().currentId;
    if (!cid || get().live) return;
    try {
      const r = await api.rerunFrom(cid, fromMessageId, newText);
      const messages = await api.getMessages(cid);
      set({ messages, live: { runId: r.run_id, conversationId: cid, text: "", reasoning: "", steps: [] }, lastError: null });
    } catch (e) {
      set({ lastError: errMsg(e) });
    }
  },

  stop: async () => {
    const live = get().live;
    if (live) await api.stopRun(live.runId);
  },

  handleEvent: (ev) => {
    // Tokens arrive ~15-60/s; re-rendering the reply per token freezes the window on long files.
    // Buffer them and flush about 12 times a second (or before any other event, to keep order).
    if (ev.kind === "delta" || ev.kind === "reasoning") {
      if (get().live?.runId !== ev.run_id) return;
      if (pending.runId !== ev.run_id) {
        pending.text = "";
        pending.reasoning = "";
      }
      pending.runId = ev.run_id;
      if (ev.kind === "delta") pending.text += ev.data;
      else pending.reasoning += ev.data;
      if (!pending.timer) pending.timer = setTimeout(() => flushPending(get, set), FLUSH_MS);
      return;
    }
    flushPending(get, set);
    const live = get().live;
    if (!live || live.runId !== ev.run_id) return;
    switch (ev.kind) {
      case "skill":
        set({ live: { ...live, skill: ev.data.name } });
        break;
      case "approval":
        set({ live: { ...live, approval: ev.data } });
        break;
      case "reset":
        // Backend is retrying (e.g. with tools after a refusal): drop the streamed text.
        set({ live: { ...live, text: "", reasoning: "" } });
        break;
      case "tool_call":
        // Text before a tool call is usually a preamble; tool chips replace it.
        set({ live: { ...live, text: "", steps: [...live.steps, { id: ev.data.id, name: ev.data.name, args: ev.data.args }] } });
        break;
      case "tool_result":
        if (ev.data.ok && /^(ws_write_file|ws_edit_file|ws_delete_file)$/.test(ev.data.name)) {
          set((st) => ({ workspaceRev: st.workspaceRev + 1, showWorkspace: true }));
        }
        set({
          live: {
            ...live,
            steps: live.steps.map((s) => (s.id === ev.data.id ? { ...s, ok: ev.data.ok, preview: ev.data.preview } : s)),
          },
        });
        break;
      case "done": {
        const cid = live.conversationId;
        set({ live: null });
        if (get().currentId === cid) {
          api.getMessages(cid).then((messages) => {
            if (get().currentId === cid) set({ messages });
          });
        }
        get().refreshConversations();
        break;
      }
      case "error":
        set({ live: null, lastError: ev.data.message });
        if (get().currentId === live.conversationId) {
          api.getMessages(live.conversationId).then((messages) => set({ messages }));
        }
        break;
    }
  },
}));
