import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArrowDown, CalendarClock, Network, Newspaper, Presentation, Sigma, TriangleAlert, X } from "lucide-react";
import { useChat } from "../lib/store";
import { MessageList } from "../components/MessageList";
import { Composer } from "../components/Composer";
import { ArtifactPanel } from "../components/ArtifactPanel";
import { WorkspacePanel } from "../components/WorkspacePanel";
import { api } from "../lib/api";
import { FolderCode } from "lucide-react";
import { useArtifact, type ArtifactKind } from "../lib/artifact";

const STARTERS = [
  { icon: <FolderCode size={15} />, text: "Build me a landing page for a coffee shop and test it" },
  { icon: <Network size={15} />, text: "Draw a flowchart of how a web request reaches a server" },
  { icon: <Presentation size={15} />, text: "Make a 6-slide presentation about renewable energy" },
  { icon: <Sigma size={15} />, text: "Explain the quadratic formula with the math written out" },
  { icon: <CalendarClock size={15} />, text: "Remind me to stretch in 45 minutes" },
  { icon: <Newspaper size={15} />, text: "What's on the Hacker News front page? https://hnrss.org/frontpage" },
];

function greeting() {
  const h = new Date().getHours();
  return h < 5 ? "Up late?" : h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening";
}

export default function ChatPage() {
  const { messages, live, send, stop, rerun, currentId, lastError, clearError, server, setPage } = useChat();
  const scroller = useRef<HTMLDivElement>(null);
  const [atBottom, setAtBottom] = useState(true);
  const closeArtifact = useArtifact((s) => s.close);
  const artifactOpen = useArtifact((s) => !!s.current);
  const { showWorkspace, setShowWorkspace, workspaceRev } = useChat();
  const [hasWorkspace, setHasWorkspace] = useState(false);
  useEffect(() => {
    if (!currentId) return setHasWorkspace(false);
    api.workspaceInfo(currentId).then((i) => setHasWorkspace(i.files.length > 0)).catch(() => setHasWorkspace(false));
  }, [currentId, workspaceRev]);
  const onFix = useCallback(
    (kind: ArtifactKind, _code: string, error: string) => {
      const lang = kind === "code" ? "" : kind;
      send(`That ${lang} block failed to render with this error: ${error}\nReply with only a corrected \`\`\`${lang} code block.`);
    },
    [send],
  );

  const lastStats = [...messages].reverse().find((m) => m.stats)?.stats;
  const contextUsed = lastStats?.ctx_size ? lastStats.prompt_tokens / lastStats.ctx_size : undefined;

  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && atBottom) el.scrollTop = el.scrollHeight;
  }, [messages, live?.text, live?.steps.length, live?.reasoning]);

  useEffect(() => {
    setAtBottom(true);
    closeArtifact();
  }, [currentId]);

  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    setAtBottom(el.scrollHeight - el.scrollTop - el.clientHeight < 60);
  };

  const offline = server !== null && !server.healthy;
  const gemini = server?.provider === "gemini";
  const empty = messages.length === 0 && !live;

  return (
    <div className="flex h-full">
    <div className="relative flex h-full min-w-0 flex-1 flex-col">
      {hasWorkspace && !showWorkspace && (
        <button
          onClick={() => setShowWorkspace(true)}
          className="absolute right-4 top-3 z-10 flex items-center gap-1.5 rounded-lg border border-line bg-elev px-2.5 py-1.5 text-[12.5px] text-muted shadow-sm hover:text-fg"
          title="Show the project preview"
        >
          <FolderCode size={14} /> Project
        </button>
      )}
      <div ref={scroller} onScroll={onScroll} className="relative flex-1 overflow-y-auto">
        <div className="mx-auto w-full max-w-3xl px-6 pb-6 pt-8">
          {empty ? (
            <div className="flex min-h-[60vh] flex-col justify-center">
              <h1 className="text-[26px] font-semibold tracking-tight">{greeting()}.</h1>
              <p className="mt-1 text-[15px] text-muted">I'm Jackson. {gemini ? "I'm using Google Gemini right now." : "I run entirely on this computer."} How can I help?</p>
              <div className="mt-7 grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
                {STARTERS.map((s) => (
                  <button
                    key={s.text}
                    onClick={() => send(s.text)}
                    className="flex items-start gap-2.5 rounded-xl border border-line bg-elev px-3.5 py-3 text-left text-[13px] text-muted transition-colors hover:border-accent/50 hover:text-fg"
                  >
                    <span className="mt-0.5 text-faint">{s.icon}</span>
                    {s.text}
                  </button>
                ))}
              </div>
            </div>
          ) : (
            <MessageList messages={messages} live={live} onRerun={(id, t) => rerun(id, t)} onFix={onFix} />
          )}
        </div>
      </div>

      <div className="relative mx-auto w-full max-w-3xl px-6 pb-5">
        {!atBottom && (
          <button
            onClick={() => scroller.current?.scrollTo({ top: scroller.current.scrollHeight, behavior: "smooth" })}
            className="absolute -top-11 left-1/2 flex h-8 w-8 -translate-x-1/2 items-center justify-center rounded-full border border-line bg-elev text-muted shadow hover:text-fg"
            aria-label="Scroll to bottom"
          >
            <ArrowDown size={15} />
          </button>
        )}
        {lastError && (
          <div className="mb-2 flex items-start gap-2 rounded-xl border border-bad/30 bg-bad/5 px-3 py-2 text-[12.5px] text-bad">
            <TriangleAlert size={14} className="mt-0.5 shrink-0" />
            <span className="flex-1 break-words">{lastError}</span>
            <button onClick={clearError} aria-label="Dismiss">
              <X size={14} />
            </button>
          </div>
        )}
        {offline && !lastError && (
          <div className="mb-2 flex items-center justify-between rounded-xl border border-line bg-panel px-3 py-2 text-[12.5px] text-muted">
            <span>{gemini ? "Gemini isn't set up yet." : "The local model isn't running."}</span>
            <button className="font-medium text-accent" onClick={() => setPage("settings")}>
              {gemini ? "Add your key in Settings →" : "Start it in Settings →"}
            </button>
          </div>
        )}
        <Composer onSend={send} onStop={stop} busy={!!live} contextUsed={contextUsed} autoFocusKey={currentId} />
        <div className="mt-1.5 text-center text-[11px] text-faint">{gemini ? "Chats are sent to Google Gemini." : "Jackson runs locally."} Jackson can make mistakes. Check important facts.</div>
      </div>
    </div>
    {artifactOpen ? <ArtifactPanel /> : showWorkspace && currentId ? <WorkspacePanel conversationId={currentId} /> : null}
    </div>
  );
}
