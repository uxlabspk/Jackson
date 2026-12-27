import { useState, type ReactElement } from "react";
import { saveTextFile } from "../lib/files";
import { Brain, Check, ChevronRight, Copy, Download, Pencil, Plug, RotateCcw, ShieldQuestion, Sparkles, Wrench, X } from "lucide-react";
import { AttachmentChip } from "./Attachments";
import { useChat, type PendingApproval } from "../lib/store";
import type { Message } from "../lib/api";
import type { ArtifactKind } from "../lib/artifact";
import type { LiveRun, ToolStep } from "../lib/store";
import { Markdown } from "./Markdown";
import { Button, IconButton, Textarea, cx } from "./ui";

type FixFn = (kind: ArtifactKind, code: string, error: string) => void;

const TOOL_LABELS: Record<string, string> = {
  get_datetime: "Checked the time",
  calculator: "Calculated",
  recall_memory: "Searched memory",
  remember: "Saved to memory",
  forget_memory: "Forgot a memory",
  create_note: "Saved a note",
  search_notes: "Searched notes",
  add_reminder: "Set a reminder",
  list_reminders: "Checked reminders",
  list_dir: "Listed folder",
  search_files: "Searched files",
  read_file: "Read file",
  fetch_url: "Read web page",
  fetch_feed: "Read feed",
  system_status: "Checked system",
  read_attachment: "Read attachment",
  ws_write_file: "Wrote",
  ws_edit_file: "Edited",
  ws_read_file: "Read",
  ws_list_files: "Listed project files",
  ws_delete_file: "Deleted",
  browser_open: "Tested in browser",
  browser_click: "Clicked",
  browser_type: "Typed into",
  browser_query: "Inspected",
  export_workspace: "Saved project to",
  save_file: "Saved file",
};

function toolLabel(name: string): string {
  if (TOOL_LABELS[name]) return TOOL_LABELS[name];
  const m = /^mcp_([^_]+(?:-[^_]+)*)_(.+)$/.exec(name);
  if (m) return `${m[1]} › ${m[2].replace(/_/g, " ")}`;
  return name;
}

function humanBytes(n: number) {
  return n < 1024 ? `${n} B` : `${(n / 1024).toFixed(1)} KB`;
}

function SkillBadge({ name }: { name: string }) {
  return (
    <div className="mb-1.5 inline-flex items-center gap-1.5 rounded-full bg-accent/10 px-2 py-0.5 text-[11.5px] font-medium text-accent">
      <Sparkles size={11} /> {name}
    </div>
  );
}

export function ApprovalCard({ ap }: { ap: PendingApproval }) {
  const answer = useChat((s) => s.answerApproval);
  if (ap.server === "files") {
    const a = ap.args as { destination?: string; path?: string; files?: number; bytes?: number; overwrite?: boolean; preview?: string };
    const isExport = ap.tool === "export_workspace";
    return (
      <div className="my-2 rounded-xl border border-warn/40 bg-warn/5 p-3.5" role="alertdialog" aria-label="Approve saving files">
        <div className="flex items-center gap-2 text-[13px]">
          <ShieldQuestion size={15} className="text-warn" />
          <span>
            {isExport ? (
              <>
                Save the project ({a.files} files) to <b className="font-mono">{a.destination}</b>?
              </>
            ) : (
              <>
                Save a file to <b className="font-mono">{a.path}</b> ({humanBytes(a.bytes ?? 0)})?
              </>
            )}
            {a.overwrite && <span className="ml-1 text-bad">Existing files will be replaced.</span>}
          </span>
        </div>
        {a.preview && <pre className="mt-2 max-h-32 overflow-auto rounded-lg bg-panel p-2 font-mono text-[11.5px] text-muted">{a.preview}</pre>}
        <div className="mt-3 flex gap-2">
          <button className="rounded-lg bg-accent px-3 py-1.5 text-[12.5px] font-medium text-accent-fg hover:opacity-90" onClick={() => answer(true)}>
            Save
          </button>
          <button className="rounded-lg px-3 py-1.5 text-[12.5px] text-bad hover:bg-bad/10" onClick={() => answer(false)}>
            Cancel
          </button>
        </div>
      </div>
    );
  }
  const args = JSON.stringify(ap.args, null, 2);
  return (
    <div className="my-2 rounded-xl border border-warn/40 bg-warn/5 p-3.5" role="alertdialog" aria-label="Approve tool use">
      <div className="flex items-center gap-2 text-[13px]">
        <ShieldQuestion size={15} className="text-warn" />
        <span>
          Jackson wants to use <b>{ap.tool.replace(/_/g, " ")}</b> from <b>{ap.server}</b>
        </span>
      </div>
      {args !== "{}" && (
        <pre className="mt-2 max-h-40 overflow-auto rounded-lg bg-panel p-2 font-mono text-[11.5px] text-muted">{args}</pre>
      )}
      <div className="mt-3 flex flex-wrap gap-2">
        <button className="rounded-lg bg-accent px-3 py-1.5 text-[12.5px] font-medium text-accent-fg hover:opacity-90" onClick={() => answer(true)}>
          Allow once
        </button>
        <button className="rounded-lg border border-line bg-elev px-3 py-1.5 text-[12.5px] hover:bg-panel" onClick={() => answer(true, true)}>
          Always allow {ap.server}
        </button>
        <button className="rounded-lg px-3 py-1.5 text-[12.5px] text-bad hover:bg-bad/10" onClick={() => answer(false)}>
          Deny
        </button>
      </div>
    </div>
  );
}

function argSummary(args: Record<string, unknown>): string {
  const v = Object.values(args).filter((x) => typeof x === "string" || typeof x === "number");
  const s = v.join(" · ");
  return s.length > 70 ? s.slice(0, 70) + "…" : s;
}

function ToolChip({ step }: { step: ToolStep }) {
  const [open, setOpen] = useState(false);
  const pending = step.ok === undefined;
  return (
    <div className="text-[12.5px]">
      <button
        onClick={() => setOpen(!open)}
        className="inline-flex max-w-full items-center gap-1.5 rounded-md px-1.5 py-0.5 text-muted hover:bg-panel hover:text-fg"
      >
        <ChevronRight size={12} className={cx("transition-transform", open && "rotate-90")} />
        {pending ? (
          <span className="h-2 w-2 animate-pulse rounded-full bg-accent" />
        ) : step.ok ? (
          <Wrench size={12} />
        ) : (
          <X size={12} className="text-bad" />
        )}
        {step.name.startsWith("mcp_") && <Plug size={11} className="text-accent" />}
        <span>{step.preview?.startsWith("Ready to save") ? "Writing" : toolLabel(step.name)}</span>
        <span className="truncate text-faint">{argSummary(step.args)}</span>
      </button>
      {open && step.preview && (
        <pre className="ml-6 mt-1 max-h-60 overflow-auto whitespace-pre-wrap rounded-md border border-line bg-panel p-2 font-mono text-[11.5px] text-muted">
          {step.preview}
        </pre>
      )}
    </div>
  );
}

function Reasoning({ text, live }: { text: string; live?: boolean }) {
  const [open, setOpen] = useState(false);
  if (!text.trim()) return null;
  return (
    <div className="mb-1.5 text-[12.5px]">
      <button onClick={() => setOpen(!open)} className="inline-flex items-center gap-1.5 text-muted hover:text-fg">
        <Brain size={12} />
        {live ? "Thinking…" : "Thought process"}
        <ChevronRight size={12} className={cx("transition-transform", open && "rotate-90")} />
      </button>
      {open && <div className="mt-1 whitespace-pre-wrap border-l-2 border-line pl-3 text-muted">{text}</div>}
    </div>
  );
}

/** Turn DB rows into display items: tool-call assistant rows + tool rows become chips. */
function toSteps(messages: Message[], startIdx: number): { steps: ToolStep[]; next: number } {
  const steps: ToolStep[] = [];
  let i = startIdx;
  while (i < messages.length) {
    const m = messages[i];
    if (m.role === "assistant" && m.tool_calls) {
      for (const tc of m.tool_calls) {
        let args: Record<string, unknown> = {};
        try {
          args = JSON.parse(tc.function.arguments || "{}");
        } catch {
          /* keep empty */
        }
        steps.push({ id: tc.id, name: tc.function.name, args });
      }
      i++;
    } else if (m.role === "tool") {
      const s = steps.find((x) => x.id === m.tool_call_id);
      if (s) {
        s.ok = !m.content.startsWith("Error:");
        s.preview = m.content;
      }
      i++;
    } else break;
  }
  return { steps, next: i };
}

function UserBubble({ m, onEdit, disabled }: { m: Message; onEdit: (text: string) => void; disabled: boolean }) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(m.content);
  if (editing) {
    return (
      <div className="ml-auto w-full max-w-[85%]">
        <Textarea value={draft} onChange={(e) => setDraft(e.target.value)} rows={3} autoFocus />
        <div className="mt-1.5 flex justify-end gap-2">
          <Button size="sm" variant="ghost" onClick={() => setEditing(false)}>
            Cancel
          </Button>
          <Button
            size="sm"
            variant="primary"
            onClick={() => {
              setEditing(false);
              onEdit(draft);
            }}
          >
            Send
          </Button>
        </div>
      </div>
    );
  }
  return (
    <div className="group flex items-start justify-end gap-1">
      <div className="mt-1.5 opacity-0 group-hover:opacity-100">
        <IconButton label="Edit message" disabled={disabled} onClick={() => setEditing(true)}>
          <Pencil size={13} />
        </IconButton>
      </div>
      <div className="flex max-w-[85%] flex-col items-end gap-1.5">
        {!!m.attachments?.length && (
          <div className="flex flex-wrap justify-end gap-1.5">
            {m.attachments.map((a) => (
              <AttachmentChip key={a.id} a={a} compact />
            ))}
          </div>
        )}
        <div className="whitespace-pre-wrap rounded-2xl rounded-br-md bg-panel px-3.5 py-2 leading-relaxed">{m.content}</div>
      </div>
    </div>
  );
}

function AssistantBlock({
  m,
  steps,
  onRegenerate,
  disabled,
  onFix,
}: {
  m: Message | null;
  steps: ToolStep[];
  onRegenerate?: () => void;
  disabled: boolean;
  onFix?: FixFn;
}) {
  const [copied, setCopied] = useState(false);
  const st = m?.stats;
  return (
    <div className="group">
      {steps.length > 0 && (
        <div className="mb-1.5 space-y-0.5">
          {steps.map((s) => (
            <ToolChip key={s.id} step={s} />
          ))}
        </div>
      )}
      {m && (
        <>
          {st?.skill && <SkillBadge name={st.skill} />}
          <Reasoning text={m.reasoning} />
          <Markdown text={m.content} onFix={onFix} />
          <div className="mt-1 flex items-center gap-0.5 opacity-0 transition-opacity group-hover:opacity-100">
            <IconButton
              label="Copy"
              onClick={() => {
                navigator.clipboard.writeText(m.content);
                setCopied(true);
                setTimeout(() => setCopied(false), 1200);
              }}
            >
              {copied ? <Check size={13} /> : <Copy size={13} />}
            </IconButton>
            <IconButton label="Save reply as a file" onClick={() => saveTextFile("jackson-reply.md", m.content).catch(() => {})}>
              <Download size={13} />
            </IconButton>
            {onRegenerate && (
              <IconButton label="Regenerate" disabled={disabled} onClick={onRegenerate}>
                <RotateCcw size={13} />
              </IconButton>
            )}
            {st && st.completion_tokens > 0 && (
              <span className="ml-1.5 text-[11.5px] text-faint">
                {st.tokens_per_second.toFixed(1)} tok/s · {st.completion_tokens} tokens · {(st.elapsed_ms / 1000).toFixed(1)}s
              </span>
            )}
          </div>
        </>
      )}
    </div>
  );
}

export function MessageList({
  messages,
  live,
  onRerun,
  compact,
  onFix,
}: {
  messages: Message[];
  live: LiveRun | null;
  onRerun?: (fromId: string, text?: string) => void;
  compact?: boolean;
  onFix?: FixFn;
}) {
  const items: ReactElement[] = [];
  const busy = !!live;
  let i = 0;
  let lastUserId: string | null = null;
  while (i < messages.length) {
    const m = messages[i];
    if (m.role === "user") {
      lastUserId = m.id;
      items.push(
        <UserBubble key={m.id} m={m} disabled={busy} onEdit={(t) => onRerun?.(m.id, t)} />,
      );
      i++;
      continue;
    }
    if (m.role === "assistant" || m.role === "tool") {
      const firstId = m.id;
      const { steps, next } = toSteps(messages, i);
      i = next;
      const final = i < messages.length && messages[i].role === "assistant" && !messages[i].tool_calls ? messages[i] : null;
      if (final) i++;
      // Regenerate = drop everything after the user message and rerun.
      const userId = lastUserId;
      items.push(
        <AssistantBlock
          key={firstId}
          m={final}
          steps={steps}
          disabled={busy}
          onFix={onFix}
          onRegenerate={
            onRerun && userId
              ? () => {
                  const idx = messages.findIndex((x) => x.id === userId);
                  const after = messages[idx + 1];
                  if (after) onRerun(after.id);
                }
              : undefined
          }
        />,
      );
      continue;
    }
    i++;
  }

  return (
    <div className={cx("flex flex-col", compact ? "gap-4" : "gap-6")}>
      {items}
      {live && (
        <div>
          {live.skill && <SkillBadge name={live.skill} />}
          {live.steps.length > 0 && (
            <div className="mb-1.5 space-y-0.5">
              {live.steps.map((s) => (
                <ToolChip key={s.id} step={s} />
              ))}
            </div>
          )}
          {live.approval && <ApprovalCard ap={live.approval} />}
          <Reasoning text={live.reasoning} live={!live.text} />
          {live.text ? (
            <Markdown text={live.text} streaming />
          ) : (
            <div className="thinking flex gap-1 py-2">
              <span />
              <span />
              <span />
            </div>
          )}
        </div>
      )}
    </div>
  );
}
