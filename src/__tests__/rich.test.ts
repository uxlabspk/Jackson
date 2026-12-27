import { describe, expect, it } from "vitest";
import { fixMermaid, looksLikeMermaid } from "../components/rich/mermaidFix";
import { prepMath } from "../components/rich/mathPrep";
import { LIVE_CODE_TAIL, liveView, richKind } from "../components/Markdown";

describe("fixMermaid", () => {
  it("quotes labels with parentheses and special characters", () => {
    const out = fixMermaid("flowchart TD\n  A[DNS lookup (UDP)] --> B{Cache hit?}");
    expect(out).toContain('A["DNS lookup (UDP)"]');
    expect(out).toContain("B{Cache hit?}");
  });
  it("adds a direction to bare graph and strips nested fences", () => {
    expect(fixMermaid("```mermaid\ngraph\nA-->B\n```")).toBe("graph TD\nA-->B");
  });
  it("leaves already-quoted labels and non-flowcharts alone", () => {
    const q = 'flowchart LR\n  A["x (y)"] --> B';
    expect(fixMermaid(q)).toBe(q);
    const seq = "sequenceDiagram\n  A->>B: hi (there)";
    expect(fixMermaid(seq)).toBe(seq);
  });
  it("quotes edge labels with parentheses", () => {
    expect(fixMermaid("graph TD\nA -->|yes (cached)| B")).toContain('|"yes (cached)"|');
  });
  it("detects untagged mermaid", () => {
    expect(looksLikeMermaid("sequenceDiagram\nA->>B: x")).toBe(true);
    expect(looksLikeMermaid("def f(): pass")).toBe(false);
  });
});

describe("prepMath", () => {
  it("converts LaTeX delimiters", () => {
    expect(prepMath("so \\(x^2\\) and")).toBe("so $x^2$ and");
    expect(prepMath("\\[a+b\\]")).toContain("$$\na+b\n$$");
  });
  it("turns single-line $$ into display math", () => {
    expect(prepMath("$$\\frac{1}{2}$$")).toBe("$$\n\\frac{1}{2}\n$$");
  });
  it("escapes currency but not math starting with a digit", () => {
    expect(prepMath("costs $5 and $10.")).toBe("costs \\$5 and \\$10.");
    expect(prepMath("$2x+1$")).toBe("$2x+1$");
  });
  it("does not touch code", () => {
    const code = "```bash\necho $5 \\(x\\)\n```";
    expect(prepMath(code)).toBe(code);
    expect(prepMath("`$5`")).toBe("`$5`");
  });
});

describe("richKind", () => {
  it("classifies fenced blocks", () => {
    expect(richKind("mermaid", "graph TD")).toBe("mermaid");
    expect(richKind("svg", "<svg></svg>")).toBe("svg");
    expect(richKind("xml", '<?xml version="1.0"?><svg viewBox="0 0 1 1"></svg>')).toBe("svg");
    expect(richKind("html", "<div>hi</div>")).toBe("html");
    expect(richKind(undefined, "flowchart LR\nA-->B")).toBe("mermaid");
    expect(richKind("python", "print(1)")).toBeNull();
    expect(richKind("html", "just text")).toBeNull();
  });
});

import { repairFences } from "../components/rich/fences";

describe("repairFences", () => {
  it("closes an unclosed svg block after </svg> so prose stays prose", () => {
    const md = '```svg\n<svg viewBox="0 0 1 1">\n</svg>\n\nThis is a sun.';
    expect(repairFences(md)).toBe('```svg\n<svg viewBox="0 0 1 1">\n</svg>\n```\n\nThis is a sun.');
  });
  it("closes other unclosed blocks at the end", () => {
    expect(repairFences("```python\nprint(1)")).toBe("```python\nprint(1)\n```");
  });
  it("leaves balanced fences alone", () => {
    const md = "```js\nx\n```\ntext\n```mermaid\ngraph TD\n```";
    expect(repairFences(md)).toBe(md);
  });
});

describe("liveView", () => {
  it("shows only the tail of long streaming code blocks", () => {
    const body = Array.from({ length: 200 }, (_, i) => `<p>line ${i}</p>`).join("\n");
    const out = liveView("Here it is:\n```html index.html\n" + body);
    expect(out).toContain("Here it is:");
    expect(out).toContain("```html index.html");
    expect(out).toContain(`… ${200 - LIVE_CODE_TAIL} lines above …`);
    expect(out).toContain("<p>line 199</p>");
    expect(out).not.toContain("<p>line 10</p>");
    expect(out.split("\n").length).toBeLessThan(LIVE_CODE_TAIL + 5);
  });
  it("leaves short blocks and prose alone, and handles closed blocks", () => {
    const t = "Intro\n```js\nconst a = 1;\n```\nDone.";
    expect(liveView(t)).toBe(t);
    const long = "```css\n" + Array.from({ length: 40 }, (_, i) => `.c${i}{}`).join("\n") + "\n```\nAfter";
    const v = liveView(long);
    expect(v.endsWith("```\nAfter")).toBe(true);
    expect(v).toContain(".c39{}");
  });
});
