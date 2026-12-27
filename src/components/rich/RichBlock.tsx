import { useEffect, useId, useRef, useState } from "react";
import { Check, Code2, Copy, Download, Eye, Maximize2, TriangleAlert, Wand2 } from "lucide-react";
import { fixMermaid } from "./mermaidFix";
import { extractSvg, sanitizeHtml, sanitizeSvg, svgDataUri } from "./sanitize";
import { useDark } from "../../lib/useDark";
import { KIND_EXT, KIND_LABEL, useArtifact, type ArtifactKind } from "../../lib/artifact";
import { saveTextFile } from "../../lib/files";
import { cx } from "../ui";

// ---------- Mermaid ----------

type MermaidApi = typeof import("mermaid").default;
let mermaidPromise: Promise<MermaidApi> | null = null;
let mermaidTheme: string | null = null;

async function getMermaid(dark: boolean): Promise<MermaidApi> {
  if (!mermaidPromise) mermaidPromise = import("mermaid").then((m) => m.default);
  const m = await mermaidPromise;
  // Always "neutral"; dark mode is applied with CSS overrides (.mermaid-wrap in styles.css),
  // because mermaid ignores theme changes after the first initialize().
  void dark;
  const theme = "neutral";
  if (mermaidTheme !== theme) {
    m.initialize({
      startOnLoad: false,
      securityLevel: "strict",
      theme,
      fontFamily: "Inter, Cantarell, system-ui, sans-serif",
      flowchart: { curve: "basis" },
      suppressErrorRendering: true,
    });
    mermaidTheme = theme;
  }
  return m;
}

// Mermaid keeps global state; serialize renders.
let renderQueue: Promise<unknown> = Promise.resolve();

export async function renderMermaid(code: string, dark: boolean, id: string): Promise<string> {
  const job = renderQueue.then(async () => {
    const m = await getMermaid(dark);
    const fixed = fixMermaid(code);
    try {
      const { svg } = await m.render(id, fixed);
      return svg;
    } finally {
      document.getElementById(id)?.remove();
      document.getElementById("d" + id)?.remove();
    }
  });
  renderQueue = job.catch(() => {});
  return job;
}

export function MermaidView({ code, onError, tall }: { code: string; onError?: (e: string | null) => void; tall?: boolean }) {
  const dark = useDark();
  const rid = "m" + useId().replace(/[^a-zA-Z0-9]/g, "");
  const [svg, setSvg] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    renderMermaid(code, dark, rid)
      .then((s) => {
        if (!alive) return;
        setSvg(sanitizeSvg(s));
        setErr(null);
        onError?.(null);
      })
      .catch((e) => {
        if (!alive) return;
        const msg = String(e?.message ?? e).split("\n").slice(0, 3).join(" ");
        setErr(msg);
        setSvg(null);
        onError?.(msg);
      });
    return () => {
      alive = false;
    };
  }, [code, dark]);

  if (err) return null;
  if (!svg) return <div className="flex h-24 items-center justify-center text-[12px] text-faint">Rendering diagram…</div>;
  return (
    <div
      className={cx("mermaid-wrap flex justify-center overflow-auto p-4 [&_svg]:h-auto [&_svg]:max-w-full", tall ? "min-h-full" : "max-h-[520px]")}
      dangerouslySetInnerHTML={{ __html: svg }}
    />
  );
}

// ---------- SVG / HTML ----------

export function SvgView({ code, tall }: { code: string; tall?: boolean }) {
  const raw = extractSvg(code);
  if (!raw) return <div className="p-4 text-[12.5px] text-bad">No &lt;svg&gt; element found.</div>;
  const clean = sanitizeSvg(raw);
  return (
    <div className={cx("flex items-center justify-center bg-[repeating-conic-gradient(var(--panel)_0%_25%,transparent_0%_50%)] bg-[length:16px_16px] p-4", tall ? "h-full" : "max-h-[480px]")}>
      <img src={svgDataUri(clean)} alt="SVG preview" className={cx("max-w-full object-contain", tall ? "max-h-full" : "max-h-[440px]")} />
    </div>
  );
}

export function HtmlView({ code, tall }: { code: string; tall?: boolean }) {
  const doc = sanitizeHtml(code);
  return (
    <iframe
      title="HTML preview"
      sandbox=""
      srcDoc={doc}
      className={cx("w-full rounded-b-xl bg-white", tall ? "h-full" : "h-80")}
    />
  );
}

// ---------- Wrapper with tabs + actions ----------

export function RichBlock({
  kind,
  code,
  lang,
  onFixRequest,
}: {
  kind: Exclude<ArtifactKind, "code">;
  code: string;
  lang?: string;
  /** Ask the model to repair a broken block (user-initiated). */
  onFixRequest?: (kind: ArtifactKind, code: string, error: string) => void;
}) {
  const [tab, setTab] = useState<"preview" | "code">("preview");
  const [copied, setCopied] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const openArtifact = useArtifact((s) => s.open);
  const ref = useRef<HTMLDivElement>(null);
  const title = KIND_LABEL[kind];

  const showCode = tab === "code" || !!err;

  return (
    <div ref={ref} className="not-prose overflow-hidden rounded-xl border border-line bg-elev">
      <div className="flex h-9 items-center gap-1 border-b border-line px-2 text-[12px]">
        <span className="px-1.5 font-medium text-muted">{title}</span>
        <div className="ml-1 flex rounded-md bg-panel p-0.5">
          {(["preview", "code"] as const).map((t) => (
            <button
              key={t}
              onClick={() => setTab(t)}
              className={cx(
                "flex items-center gap-1 rounded px-2 py-0.5",
                tab === t ? "bg-elev text-fg shadow-sm" : "text-muted hover:text-fg",
              )}
            >
              {t === "preview" ? <Eye size={12} /> : <Code2 size={12} />}
              {t === "preview" ? "Preview" : "Code"}
            </button>
          ))}
        </div>
        <div className="ml-auto flex items-center">
          <button
            className="rounded p-1.5 text-muted hover:bg-panel hover:text-fg"
            title="Copy"
            onClick={() => {
              navigator.clipboard.writeText(code);
              setCopied(true);
              setTimeout(() => setCopied(false), 1200);
            }}
          >
            {copied ? <Check size={13} /> : <Copy size={13} />}
          </button>
          <button
            className="rounded p-1.5 text-muted hover:bg-panel hover:text-fg"
            title="Save as file"
            onClick={() => saveTextFile(`jackson-${kind}.${KIND_EXT[kind]}`, code).catch(() => {})}
          >
            <Download size={13} />
          </button>
          <button
            className="rounded p-1.5 text-muted hover:bg-panel hover:text-fg"
            title="Open in side panel"
            onClick={() => openArtifact({ kind, code, lang, title })}
          >
            <Maximize2 size={13} />
          </button>
        </div>
      </div>
      {err && (
        <div className="flex items-start gap-2 border-b border-line bg-warn/5 px-3 py-2 text-[12px] text-warn">
          <TriangleAlert size={13} className="mt-0.5 shrink-0" />
          <span className="flex-1">Couldn't render this diagram: {err}</span>
          {onFixRequest && (
            <button className="flex shrink-0 items-center gap-1 font-medium text-accent" onClick={() => onFixRequest(kind, code, err)}>
              <Wand2 size={12} /> Ask Jackson to fix
            </button>
          )}
        </div>
      )}
      <div className={showCode ? "hidden" : ""}>
        {kind === "mermaid" && <MermaidView code={code} onError={setErr} />}
        {kind === "svg" && <SvgView code={code} />}
        {kind === "html" && <HtmlView code={code} />}
      </div>
      {showCode && (
        <pre className="max-h-[420px] overflow-auto px-3 py-2.5 font-mono text-[12px] leading-relaxed">
          <code>{code}</code>
        </pre>
      )}
    </div>
  );
}
