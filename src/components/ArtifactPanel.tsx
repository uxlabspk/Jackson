import { useEffect, useState } from "react";
import { Check, Code2, Copy, Download, Eye, X } from "lucide-react";
import { KIND_EXT, useArtifact } from "../lib/artifact";
import { saveTextFile } from "../lib/files";
import { HtmlView, MermaidView, SvgView } from "./rich/RichBlock";
import { cx } from "./ui";

/** Right-hand panel showing a diagram / SVG / HTML / long code block at full size. */
export function ArtifactPanel() {
  const { current, close } = useArtifact();
  const [tab, setTab] = useState<"preview" | "code">("preview");
  const [copied, setCopied] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    setTab(current?.kind === "code" ? "code" : "preview");
    setErr(null);
  }, [current]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && current) close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [current]);

  if (!current) return null;
  const canPreview = current.kind !== "code";

  return (
    <aside className="flex h-full w-[min(46%,720px)] min-w-[340px] shrink-0 flex-col border-l border-line bg-bg">
      <div className="flex h-12 shrink-0 items-center gap-2 border-b border-line px-3">
        <span className="truncate text-[13px] font-medium">{current.title}</span>
        {canPreview && (
          <div className="ml-2 flex rounded-md bg-panel p-0.5 text-[12px]">
            {(["preview", "code"] as const).map((t) => (
              <button
                key={t}
                onClick={() => setTab(t)}
                className={cx("flex items-center gap-1 rounded px-2 py-0.5", tab === t ? "bg-elev text-fg shadow-sm" : "text-muted hover:text-fg")}
              >
                {t === "preview" ? <Eye size={12} /> : <Code2 size={12} />}
                {t === "preview" ? "Preview" : "Code"}
              </button>
            ))}
          </div>
        )}
        <div className="ml-auto flex items-center text-muted">
          <button
            className="rounded p-1.5 hover:bg-panel hover:text-fg"
            title="Copy"
            onClick={() => {
              navigator.clipboard.writeText(current.code);
              setCopied(true);
              setTimeout(() => setCopied(false), 1200);
            }}
          >
            {copied ? <Check size={14} /> : <Copy size={14} />}
          </button>
          <button
            className="rounded p-1.5 hover:bg-panel hover:text-fg"
            title="Save as file"
            onClick={() => saveTextFile(`jackson-${current.kind}.${current.kind === "code" ? (current.lang ?? "txt") : KIND_EXT[current.kind]}`, current.code).catch(() => {})}
          >
            <Download size={14} />
          </button>
          <button className="rounded p-1.5 hover:bg-panel hover:text-fg" title="Close (Esc)" onClick={close}>
            <X size={15} />
          </button>
        </div>
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {tab === "preview" && canPreview && !err ? (
          <div className="h-full">
            {current.kind === "mermaid" && <MermaidView code={current.code} onError={setErr} tall />}
            {current.kind === "svg" && <SvgView code={current.code} tall />}
            {current.kind === "html" && <HtmlView code={current.code} tall />}
          </div>
        ) : (
          <>
            {err && <div className="border-b border-line px-4 py-2 text-[12px] text-warn">Render error: {err}</div>}
            <pre className="p-4 font-mono text-[12.5px] leading-relaxed">
              <code>{current.code}</code>
            </pre>
          </>
        )}
      </div>
    </aside>
  );
}
