import { useEffect, useState } from "react";
import { FileCode2, FileImage, FileJson, FileSpreadsheet, FileText, Loader2, X } from "lucide-react";
import { api, type Attachment } from "../lib/api";
import { cx } from "./ui";

export function humanSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${(n / 1048576).toFixed(1)} MB`;
}

function KindIcon({ kind, size = 15 }: { kind: Attachment["kind"]; size?: number }) {
  switch (kind) {
    case "image":
      return <FileImage size={size} />;
    case "code":
      return <FileCode2 size={size} />;
    case "csv":
      return <FileSpreadsheet size={size} />;
    case "json":
      return <FileJson size={size} />;
    default:
      return <FileText size={size} />;
  }
}

const thumbCache = new Map<string, string>();

export function useThumb(a: Attachment | null): string | null {
  const [src, setSrc] = useState<string | null>(a ? (thumbCache.get(a.id) ?? null) : null);
  useEffect(() => {
    if (!a || a.kind !== "image" || thumbCache.has(a.id)) return;
    let alive = true;
    api
      .attachmentImage(a.id)
      .then((uri) => {
        thumbCache.set(a.id, uri);
        if (alive) setSrc(uri);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [a?.id]);
  return src;
}

function detail(a: Attachment): string {
  const parts = [a.kind === "pdf" && a.pages ? `${a.pages} pages` : a.kind.toUpperCase(), humanSize(a.size)];
  return parts.join(" · ");
}

/** A file chip, used in the composer (removable) and in sent messages. */
export function AttachmentChip({ a, onRemove, compact }: { a: Attachment; onRemove?: () => void; compact?: boolean }) {
  const thumb = useThumb(a);
  return (
    <div
      className={cx(
        "group relative flex max-w-[240px] items-center gap-2 rounded-xl border border-line bg-elev py-1.5 pl-1.5 pr-3",
        compact && "py-1",
      )}
      title={a.preview ? `${a.name}\n\n${a.preview.slice(0, 200)}` : a.name}
    >
      {thumb ? (
        <img src={thumb} alt="" className="h-8 w-8 shrink-0 rounded-lg object-cover" />
      ) : (
        <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-panel text-muted">
          <KindIcon kind={a.kind} />
        </div>
      )}
      <div className="min-w-0">
        <div className="truncate text-[12.5px] font-medium">{a.name}</div>
        <div className="truncate text-[11px] text-faint">{detail(a)}</div>
      </div>
      {onRemove && (
        <button
          onClick={onRemove}
          aria-label={`Remove ${a.name}`}
          className="absolute -right-1.5 -top-1.5 hidden h-5 w-5 items-center justify-center rounded-full border border-line bg-elev text-muted shadow-sm hover:text-fg group-hover:flex"
        >
          <X size={11} />
        </button>
      )}
    </div>
  );
}

export function PendingChip({ name, error, onDismiss }: { name: string; error?: string | null; onDismiss?: () => void }) {
  return (
    <div
      className={cx(
        "flex max-w-[300px] items-center gap-2 rounded-xl border px-2.5 py-2 text-[12px]",
        error ? "border-bad/40 bg-bad/5 text-bad" : "border-line bg-elev text-muted",
      )}
      title={error ?? name}
    >
      {error ? null : <Loader2 size={13} className="shrink-0 animate-spin" />}
      <span className="truncate">{error ? `${name}: ${error}` : `Reading ${name}…`}</span>
      {error && onDismiss && (
        <button onClick={onDismiss} aria-label="Dismiss">
          <X size={12} />
        </button>
      )}
    </div>
  );
}
