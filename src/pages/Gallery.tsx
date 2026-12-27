import { useEffect } from "react";
import { Markdown } from "../components/Markdown";
import { ArtifactPanel } from "../components/ArtifactPanel";
import { applyTheme } from "../lib/theme";
import { useArtifact } from "../lib/artifact";

/** Dev page (#/gallery, #/gallery-dark): renders every rich block type without the backend. */
export const SAMPLE = `Here is how a request flows:

\`\`\`mermaid
flowchart TD
  A[Browser] --> B[DNS lookup (UDP)]
  B --> C{Cache hit?}
  C -->|yes| D[Return IP]
  C -->|no| E[Ask root server]
  E --> D
  D --> F[TCP + TLS handshake]
  F --> G[Server responds]
\`\`\`

A coffee cup icon:

\`\`\`svg
<svg viewBox="0 0 200 200"><rect x="40" y="70" width="100" height="90" rx="14" fill="#8B5A2B"/><path d="M140 90 h18 a18 18 0 0 1 0 36 h-18" fill="none" stroke="#8B5A2B" stroke-width="10"/><path d="M70 30 q10 15 0 30 M100 30 q10 15 0 30" stroke="#999" stroke-width="5" fill="none"/></svg>
\`\`\`

A tiny landing page:

\`\`\`html
<div style="font-family:sans-serif;padding:24px;background:#f5f3ff"><h1 style="color:#4f46e5">Jackson</h1><p>Your local assistant.</p><button style="padding:8px 16px;border-radius:8px;background:#4f46e5;color:white;border:0">Get started</button><script>alert(1)</script></div>
\`\`\`

The quadratic formula is $x = \\frac{-b \\pm \\sqrt{b^2-4ac}}{2a}$, and prices like $5 stay as text.

$$\\int_0^1 x^2\\,dx = \\frac{1}{3}$$

\`\`\`python
def greet(name: str) -> str:
    # say hello
    return f"Hello, {name}!"
\`\`\`

| Model | Speed | Notes |
|---|---|---|
| Qwen3.5-4B | 10 tok/s | smartest |
| Gemma-4-E2B | ? | fastest |
`;

export default function Gallery() {
  const dark = window.location.hash.includes("dark");
  const open = useArtifact((s) => s.open);
  useEffect(() => {
    applyTheme(dark ? "dark" : "light");
    if (window.location.hash.includes("panel")) {
      open({ kind: "mermaid", title: "Diagram", code: "sequenceDiagram\n  Browser->>Server: GET /\n  Server-->>Browser: 200 OK" });
    }
  }, []);
  return (
    <div className="flex h-full bg-bg">
      <div className="min-w-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-3xl px-6 py-8">
          <Markdown text={SAMPLE} onFix={() => {}} />
        </div>
      </div>
      <ArtifactPanel />
    </div>
  );
}
