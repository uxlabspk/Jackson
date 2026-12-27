import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));

import { useChat } from "../lib/store";
import type { AgentEvent } from "../lib/api";

const ev = (kind: string, data: unknown): AgentEvent => ({ run_id: "r1", conversation_id: "c1", kind, data }) as AgentEvent;

describe("chat store", () => {
  beforeEach(() => {
    invoke.mockReset();
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "send_message")
        return { run_id: "r1", conversation_id: "c1", user_message: { id: "u1", conversation_id: "c1", role: "user", content: "hi" } };
      if (cmd === "get_messages") return [{ id: "u1", role: "user", content: "hi" }, { id: "a1", role: "assistant", content: "Hello!" }];
      if (cmd === "list_conversations") return [{ id: "c1", title: "hi", pinned: false }];
      return null;
    });
    useChat.setState({ currentId: null, messages: [], live: null, lastError: null });
  });

  it("streams deltas, tool steps, reset and done", async () => {
    await useChat.getState().send("hi");
    const st = useChat.getState();
    expect(st.currentId).toBe("c1");
    expect(st.messages).toHaveLength(1);
    expect(st.live?.runId).toBe("r1");

    st.handleEvent(ev("delta", "Let me "));
    st.handleEvent(ev("delta", "check"));
    expect(useChat.getState().live?.text).toBe(""); // deltas are batched
    await new Promise((r) => setTimeout(r, 120));
    expect(useChat.getState().live?.text).toBe("Let me check");
    st.handleEvent(ev("tool_call", { id: "t1", name: "calculator", args: { expression: "1+1" } }));
    expect(useChat.getState().live?.text).toBe("");
    st.handleEvent(ev("tool_result", { id: "t1", name: "calculator", ok: true, preview: "1+1 = 2" }));
    expect(useChat.getState().live?.steps[0]).toMatchObject({ ok: true, preview: "1+1 = 2" });
    st.handleEvent(ev("delta", "I can't"));
    st.handleEvent(ev("reset", { reason: "x" }));
    expect(useChat.getState().live?.text).toBe("");
    st.handleEvent(ev("delta", "2"));

    st.handleEvent(ev("done", { message: null, cancelled: false }));
    expect(useChat.getState().live).toBeNull();
    await vi.waitFor(() => expect(useChat.getState().messages).toHaveLength(2));
  });

  it("flushes buffered text before other events, in order", async () => {
    await useChat.getState().send("hi");
    const st = useChat.getState();
    st.handleEvent(ev("reasoning", "hmm"));
    st.handleEvent(ev("delta", "partial"));
    st.handleEvent(ev("approval", { server: "s", tool: "t", args: {} }));
    expect(useChat.getState().live).toMatchObject({ text: "partial", reasoning: "hmm" });
    st.handleEvent(ev("delta", "dropped"));
    st.handleEvent(ev("reset", {}));
    await new Promise((r) => setTimeout(r, 120));
    expect(useChat.getState().live?.text).toBe(""); // reset clears buffered text too
  });

  it("ignores events from other runs", async () => {
    await useChat.getState().send("hi");
    useChat.getState().handleEvent({ ...ev("delta", "x"), run_id: "other" } as AgentEvent);
    expect(useChat.getState().live?.text).toBe("");
  });

  it("surfaces errors and clears the live run", async () => {
    await useChat.getState().send("hi");
    useChat.getState().handleEvent(ev("error", { message: "server down" }));
    expect(useChat.getState().live).toBeNull();
    expect(useChat.getState().lastError).toBe("server down");
  });

  it("reports send failures", async () => {
    invoke.mockRejectedValueOnce("message is empty");
    await useChat.getState().send("   ");
    expect(useChat.getState().lastError).toBe("message is empty");
  });
});
