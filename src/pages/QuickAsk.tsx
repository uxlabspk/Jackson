import { useEffect, useRef } from "react";
import { listen } from "@tauri-apps/api/event";
import { Maximize2, X } from "lucide-react";
import { api, type AgentEvent } from "../lib/api";
import { useChat } from "../lib/store";
import { applyTheme } from "../lib/theme";
import { MessageList } from "../components/MessageList";
import { Composer } from "../components/Composer";

/** Compact always-on-top window toggled by the hotkey / `jackson --quick`. */
export default function QuickAsk() {
  const { messages, live, send, stop, handleEvent, currentId, lastError, openConversation } = useChat();
  const scroller = useRef<HTMLDivElement>(null);
  const focusKey = useRef(0);

  useEffect(() => {
    api.getSettings().then((s) => applyTheme(s.theme)).catch(() => {});
    const un1 = listen<AgentEvent>("agent://event", (e) => handleEvent(e.payload));
    const un2 = listen("quick://focus", () => {
      focusKey.current++;
      document.querySelector("textarea")?.focus();
    });
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !useChat.getState().live) api.hideQuick();
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") {
        e.preventDefault();
        openConversation(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      un1.then((f) => f());
      un2.then((f) => f());
    };
  }, []);

  useEffect(() => {
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [messages, live?.text, live?.steps.length]);

  const hasContent = messages.length > 0 || !!live;

  return (
    <div className="flex h-full flex-col overflow-hidden rounded-xl border border-line bg-bg">
      <div data-tauri-drag-region className="flex h-9 shrink-0 items-center justify-between border-b border-line px-3">
        <div data-tauri-drag-region className="flex items-center gap-2 text-[12.5px] font-medium">
          <div className="flex h-4.5 w-4.5 items-center justify-center rounded-full bg-fg text-[10px] font-bold text-bg">J</div>
          Ask Jackson
        </div>
        <div className="flex items-center gap-1 text-muted">
          {currentId && (
            <button className="rounded p-1 hover:bg-panel hover:text-fg" title="Open in Jackson" onClick={() => api.openMain(currentId)}>
              <Maximize2 size={13} />
            </button>
          )}
          <button className="rounded p-1 hover:bg-panel hover:text-fg" title="Close (Esc)" onClick={() => api.hideQuick()}>
            <X size={14} />
          </button>
        </div>
      </div>
      {hasContent && (
        <div ref={scroller} className="flex-1 overflow-y-auto px-4 py-3 text-[13.5px]">
          <MessageList messages={messages} live={live} compact />
        </div>
      )}
      {lastError && <div className="px-4 pb-1 text-[12px] text-bad">{lastError}</div>}
      <div className={hasContent ? "p-2.5 pt-0" : "flex flex-1 flex-col justify-center p-3"}>
        <Composer onSend={send} onStop={stop} busy={!!live} placeholder="Ask anything… (Esc to close, Ctrl+N new)" autoFocusKey={focusKey.current} />
      </div>
    </div>
  );
}
