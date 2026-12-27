import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowUp, Paperclip, Sparkles, Square, Upload } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errMsg, type Attachment, type Skill } from "../lib/api";
import { AttachmentChip, PendingChip } from "./Attachments";
import { cx } from "./ui";

const FILE_EXTS = ["pdf", "docx", "txt", "md", "markdown", "csv", "tsv", "json", "html", "htm", "xml", "png", "jpg", "jpeg", "webp", "gif",
  "py", "js", "ts", "tsx", "jsx", "rs", "go", "java", "c", "cpp", "h", "cs", "rb", "php", "sh", "sql", "yaml", "yml", "toml", "ini", "log"];

interface Pending {
  key: string;
  name: string;
  error?: string | null;
}

function fileToBase64(f: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result).split(",")[1] ?? "");
    r.onerror = () => reject(r.error);
    r.readAsDataURL(f);
  });
}

export function Composer({
  onSend,
  onStop,
  busy,
  disabled,
  placeholder = "Ask Jackson anything…",
  contextUsed,
  autoFocusKey,
  allowAttachments = true,
}: {
  onSend: (text: string, attachmentIds: string[]) => Promise<boolean> | void;
  onStop: () => void;
  busy: boolean;
  disabled?: boolean;
  placeholder?: string;
  /** 0..1 fraction of context used by the last request */
  contextUsed?: number;
  autoFocusKey?: unknown;
  allowAttachments?: boolean;
}) {
  const [text, setText] = useState("");
  const [files, setFiles] = useState<Attachment[]>([]);
  const [pending, setPending] = useState<Pending[]>([]);
  const [dragging, setDragging] = useState(false);
  const [skills, setSkills] = useState<Skill[]>([]);
  const [pick, setPick] = useState(0);
  const ref = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    ref.current?.focus();
  }, [autoFocusKey]);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 220) + "px";
  }, [text]);

  useEffect(() => {
    api.listSkills().then(setSkills).catch(() => {});
  }, []);

  // ---- attachments ----
  const stagePaths = async (paths: string[]) => {
    if (!paths.length) return;
    const keys = paths.map((p) => ({ key: p + Math.random(), name: p.split(/[\\/]/).pop() ?? p }));
    setPending((x) => [...x, ...keys]);
    try {
      const res = await api.stageAttachmentPaths(paths);
      setFiles((f) => [...f, ...res.filter((r) => r.ok).map((r) => r.ok!)]);
      const errs = res.filter((r) => r.error).map((r, i) => ({ key: `e${Date.now()}${i}`, name: r.name, error: r.error }));
      setPending((x) => [...x.filter((p) => !keys.some((k) => k.key === p.key)), ...errs]);
    } catch (e) {
      setPending((x) => [...x.filter((p) => !keys.some((k) => k.key === p.key)), { key: `e${Date.now()}`, name: "file", error: errMsg(e) }]);
    }
  };

  const stageBrowserFiles = async (list: File[]) => {
    for (const f of list) {
      const key = f.name + Math.random();
      const name = f.name || `pasted-${new Date().toISOString().slice(11, 19).replace(/:/g, "")}.png`;
      setPending((x) => [...x, { key, name }]);
      try {
        const a = await api.stageAttachmentBytes(name, await fileToBase64(f));
        setFiles((x) => [...x, a]);
        setPending((x) => x.filter((p) => p.key !== key));
      } catch (e) {
        setPending((x) => x.map((p) => (p.key === key ? { ...p, error: errMsg(e) } : p)));
      }
    }
  };

  useEffect(() => {
    if (!allowAttachments || !("__TAURI_INTERNALS__" in window)) return;
    let unlisten: (() => void) | undefined;
    import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((ev) => {
          const p = ev.payload;
          if (p.type === "enter" || p.type === "over") setDragging(true);
          else if (p.type === "leave") setDragging(false);
          else if (p.type === "drop") {
            setDragging(false);
            stagePaths(p.paths);
          }
        }),
      )
      .then((u) => (unlisten = u))
      .catch(() => {});
    return () => unlisten?.();
  }, [allowAttachments]);

  const pickFiles = async () => {
    const sel = await open({ multiple: true, directory: false, filters: [{ name: "Supported files", extensions: FILE_EXTS }] }).catch(() => null);
    if (!sel) return;
    stagePaths(Array.isArray(sel) ? sel : [sel]);
  };

  const removeFile = (a: Attachment) => {
    setFiles((f) => f.filter((x) => x.id !== a.id));
    api.removeStagedAttachment(a.id).catch(() => {});
  };

  // ---- slash skill picker ----
  const slash = /^\/([\w:-]*)$/.exec(text);
  const matches = useMemo(() => {
    if (!slash) return [];
    const q = slash[1].toLowerCase();
    return skills.filter((s) => s.enabled && (s.id.toLowerCase().includes(q) || s.name.toLowerCase().includes(q))).slice(0, 6);
  }, [slash?.[1], skills]);
  useEffect(() => setPick(0), [slash?.[1]]);

  const chooseSkill = (s: Skill) => {
    setText(`/${s.id} `);
    ref.current?.focus();
  };

  const stillReading = pending.some((p) => !p.error);
  const submit = async () => {
    const t = text.trim();
    if ((!t && files.length === 0) || busy || disabled || stillReading) return;
    const ids = files.map((f) => f.id);
    const ok = await onSend(t, ids);
    if (ok !== false) {
      setText("");
      setFiles([]);
      setPending([]);
    }
  };

  return (
    <div className="relative">
      {matches.length > 0 && (
        <div className="absolute bottom-full left-0 right-0 mb-2 overflow-hidden rounded-xl border border-line bg-elev shadow-lg" role="listbox">
          <div className="border-b border-line px-3 py-1.5 text-[11px] font-medium text-faint">Skills</div>
          {matches.map((s, i) => (
            <button
              key={s.id}
              role="option"
              aria-selected={i === pick}
              onMouseDown={(e) => {
                e.preventDefault();
                chooseSkill(s);
              }}
              className={cx("flex w-full items-start gap-2.5 px-3 py-2 text-left", i === pick ? "bg-panel" : "hover:bg-panel/60")}
            >
              <Sparkles size={14} className="mt-0.5 shrink-0 text-accent" />
              <div className="min-w-0">
                <div className="text-[13px] font-medium">
                  /{s.id} <span className="font-normal text-muted">{s.name !== s.id ? `· ${s.name}` : ""}</span>
                </div>
                <div className="truncate text-[12px] text-muted">{s.description}</div>
              </div>
            </button>
          ))}
        </div>
      )}
      <div
        className={cx(
          "rounded-2xl border bg-elev p-2 shadow-[0_1px_8px_rgba(0,0,0,0.04)] transition-colors focus-within:border-accent/60",
          dragging ? "border-accent border-dashed bg-accent/5" : "border-line",
        )}
      >
        {dragging && (
          <div className="flex items-center justify-center gap-2 py-5 text-[13px] text-accent">
            <Upload size={16} /> Drop files to attach
          </div>
        )}
        {(files.length > 0 || pending.length > 0) && !dragging && (
          <div className="flex flex-wrap gap-2 px-1 pb-2 pt-1">
            {files.map((a) => (
              <AttachmentChip key={a.id} a={a} onRemove={() => removeFile(a)} />
            ))}
            {pending.map((p) => (
              <PendingChip key={p.key} name={p.name} error={p.error} onDismiss={() => setPending((x) => x.filter((y) => y.key !== p.key))} />
            ))}
          </div>
        )}
        <textarea
          ref={ref}
          value={text}
          rows={1}
          onChange={(e) => setText(e.target.value)}
          onPaste={(e) => {
            if (!allowAttachments) return;
            const fs = Array.from(e.clipboardData.files);
            if (fs.length) {
              e.preventDefault();
              stageBrowserFiles(fs);
            }
          }}
          onKeyDown={(e) => {
            if (matches.length) {
              if (e.key === "ArrowDown") {
                e.preventDefault();
                setPick((p) => (p + 1) % matches.length);
                return;
              }
              if (e.key === "ArrowUp") {
                e.preventDefault();
                setPick((p) => (p - 1 + matches.length) % matches.length);
                return;
              }
              if (e.key === "Enter" || e.key === "Tab") {
                e.preventDefault();
                chooseSkill(matches[pick]);
                return;
              }
            }
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              submit();
            }
            if (e.key === "Escape" && busy) onStop();
          }}
          placeholder={placeholder}
          className={cx(
            "block max-h-56 w-full resize-none bg-transparent px-2 py-1.5 text-[14px] leading-relaxed outline-none placeholder:text-faint",
            dragging && "hidden",
          )}
        />
        <div className="flex items-center justify-between pl-0.5">
          <div className="flex items-center gap-1 text-[11.5px] text-faint">
            {allowAttachments && (
              <button
                onClick={pickFiles}
                className="rounded-lg p-1.5 text-muted hover:bg-panel hover:text-fg"
                aria-label="Attach files"
                title="Attach files (or drag & drop, or paste an image)"
              >
                <Paperclip size={16} />
              </button>
            )}
            <button
              onClick={() => {
                setText("/");
                ref.current?.focus();
              }}
              className="rounded-lg p-1.5 text-muted hover:bg-panel hover:text-fg"
              aria-label="Use a skill"
              title="Use a skill (type /)"
            >
              <Sparkles size={15} />
            </button>
            {contextUsed !== undefined && contextUsed > 0 && (
              <span title="Context window used by the last request" className={cx("ml-1", contextUsed > 0.85 && "text-warn")}>
                Context {Math.round(contextUsed * 100)}%
              </span>
            )}
          </div>
          {busy ? (
            <button
              onClick={onStop}
              aria-label="Stop generating"
              title="Stop (Esc)"
              className="flex h-8 w-8 items-center justify-center rounded-full bg-fg text-bg hover:opacity-85"
            >
              <Square size={12} fill="currentColor" />
            </button>
          ) : (
            <button
              onClick={submit}
              disabled={(!text.trim() && files.length === 0) || disabled || stillReading}
              aria-label="Send"
              title={stillReading ? "Still reading files…" : "Send (Enter)"}
              className="flex h-8 w-8 items-center justify-center rounded-full bg-accent text-accent-fg transition-opacity hover:opacity-90 disabled:opacity-30"
            >
              <ArrowUp size={16} strokeWidth={2.4} />
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
