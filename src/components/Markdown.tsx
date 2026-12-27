import { createContext, isValidElement, memo, useContext, useState, type ReactNode } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import rehypeKatex from "rehype-katex";
import rehypeHighlight from "rehype-highlight";
import "katex/dist/katex.min.css";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Check, Copy, Maximize2 } from "lucide-react";
import { RichBlock } from "./rich/RichBlock";
import { looksLikeMermaid } from "./rich/mermaidFix";
import { prepMath } from "./rich/mathPrep";
import { repairFences } from "./rich/fences";
import { useArtifact, type ArtifactKind } from "../lib/artifact";

/** Lets rich blocks ask the chat to repair them, without prop-drilling. */
export const RichContext = createContext<{ onFix?: (kind: ArtifactKind, code: string, error: string) => void; streaming?: boolean }>({});

export function textOf(node: ReactNode): string {
  if (node == null || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(textOf).join("");
  if (isValidElement(node)) return textOf((node.props as { children?: ReactNode }).children);
  return "";
}

/** Decide whether a fenced block should become a live preview. */
export function richKind(lang: string | undefined, code: string): "mermaid" | "svg" | "html" | null {
  const l = (lang ?? "").toLowerCase();
  if (l === "mermaid" || l === "mmd") return "mermaid";
  if (l === "svg" || ((l === "xml" || l === "") && /^\s*(<\?xml[^>]*>\s*)?<svg[\s>]/i.test(code))) return "svg";
  if ((l === "html" || l === "htm") && /<(html|body|div|section|main|style|button|table|h1|p)\b/i.test(code)) return "html";
  if (!l && looksLikeMermaid(code)) return "mermaid";
  return null;
}

function CodeBlock({ children, lang, raw }: { children: ReactNode; lang?: string; raw: string }) {
  const [copied, setCopied] = useState(false);
  const openArtifact = useArtifact((s) => s.open);
  const lines = raw.split("\n").length;
  return (
    <div className="group relative overflow-hidden rounded-xl border border-line bg-panel">
      <div className="flex h-8 items-center justify-between border-b border-line/70 px-3 text-[11.5px] text-faint">
        <span className="font-mono">{lang ?? "text"}</span>
        <div className="flex items-center gap-0.5">
          {lines > 12 && (
            <button className="rounded p-1 hover:bg-elev hover:text-fg" title="Open in side panel" onClick={() => openArtifact({ kind: "code", code: raw, lang, title: lang ?? "Code" })}>
              <Maximize2 size={12} />
            </button>
          )}
          <button
            className="flex items-center gap-1 rounded px-1.5 py-1 hover:bg-elev hover:text-fg"
            onClick={() => {
              navigator.clipboard.writeText(raw);
              setCopied(true);
              setTimeout(() => setCopied(false), 1200);
            }}
            aria-label="Copy code"
          >
            {copied ? <Check size={12} /> : <Copy size={12} />}
            {copied ? "Copied" : "Copy"}
          </button>
        </div>
      </div>
      <pre className="overflow-x-auto px-3.5 py-3 font-mono">
        <code className="hljs">{children}</code>
      </pre>
    </div>
  );
}

function Code({ className, children }: { className?: string; children?: ReactNode }) {
  const ctx = useContext(RichContext);
  const m = /language-([\w+-]+)/.exec(className ?? "");
  const raw = textOf(children).replace(/\n$/, "");
  const isBlock = !!m || raw.includes("\n");
  if (!isBlock) return <code>{children}</code>;
  const kind = richKind(m?.[1], raw);
  // While streaming, the last block may be incomplete: show code until the reply finishes.
  if (kind && !ctx.streaming) return <RichBlock kind={kind} code={raw} lang={m?.[1]} onFixRequest={ctx.onFix} />;
  return (
    <CodeBlock lang={m?.[1]} raw={raw}>
      {children}
    </CodeBlock>
  );
}

const components: Components = {
  a: ({ href, children }) => (
    <a
      onClick={(e) => {
        e.preventDefault();
        if (href && /^https?:\/\//.test(href)) openUrl(href).catch(() => {});
      }}
      title={href}
    >
      {children}
    </a>
  ),
  pre: ({ children }) => <>{children}</>,
  code: Code,
  img: ({ alt }) => <span className="text-faint">[image: {alt}]</span>,
  table: ({ children }) => (
    <div className="overflow-x-auto rounded-lg border border-line">
      <table>{children}</table>
    </div>
  ),
};

const remarkPlugins = [remarkGfm, [remarkMath, { singleDollarTextMath: true }]] as never[];
const rehypePlugins = [
  [rehypeKatex, { throwOnError: false, strict: "ignore", trust: false }],
  [rehypeHighlight, { detect: false, ignoreMissing: true }],
] as never[];

// Highlighting the whole reply on every streamed chunk is quadratic: skip it until the reply is done.
const streamingRehypePlugins = [[rehypeKatex, { throwOnError: false, strict: "ignore", trust: false }]] as never[];

export const LIVE_CODE_TAIL = 14;

/**
 * Bound the work per streamed update: inside code blocks longer than LIVE_CODE_TAIL lines, show
 * only a line count and the last lines. The full reply renders normally once streaming ends.
 */
export function liveView(text: string): string {
  const lines = text.split("\n");
  const out: string[] = [];
  let block: string[] | null = null;
  const flush = () => {
    if (!block) return;
    if (block.length > LIVE_CODE_TAIL) {
      out.push(`… ${block.length - LIVE_CODE_TAIL} lines above …`, ...block.slice(-LIVE_CODE_TAIL));
    } else out.push(...block);
  };
  for (const l of lines) {
    const fence = /^\s*```/.test(l);
    if (block) {
      if (fence && l.trim() === "```") {
        flush();
        out.push(l);
        block = null;
      } else block.push(l);
    } else {
      out.push(l);
      if (fence) block = [];
    }
  }
  flush();
  return out.join("\n");
}

export const Markdown = memo(function Markdown({
  text,
  streaming,
  onFix,
}: {
  text: string;
  streaming?: boolean;
  onFix?: (kind: ArtifactKind, code: string, error: string) => void;
}) {
  return (
    <RichContext.Provider value={{ onFix, streaming }}>
      <div className={"prose-j" + (streaming ? " caret" : "")}>
        <ReactMarkdown remarkPlugins={remarkPlugins} rehypePlugins={streaming ? streamingRehypePlugins : rehypePlugins} components={components} skipHtml>
          {prepMath(streaming ? liveView(text) : repairFences(text))}
        </ReactMarkdown>
      </div>
    </RichContext.Provider>
  );
});
