/**
 * Small models often emit almost-valid Mermaid. These deterministic fixes repair the
 * most common mistakes before rendering. Pure function, unit-tested.
 */
export function fixMermaid(src: string): string {
  let s = src.replace(/\r\n/g, "\n").trim();
  // Strip stray code fences / language tags the model may have nested.
  s = s.replace(/^```(?:mermaid)?\s*/i, "").replace(/```\s*$/, "").trim();
  // "graph" without direction → default top-down.
  s = s.replace(/^(graph|flowchart)\s*$/im, "$1 TD");
  // Smart quotes and arrows written with unicode.
  s = s.replace(/[“”]/g, '"').replace(/[‘’]/g, "'").replace(/→/g, "-->");

  const firstLine = s.split("\n", 1)[0].trim().toLowerCase();
  if (/^(graph|flowchart)\b/.test(firstLine)) {
    // Quote node labels that contain characters Mermaid's flowchart parser chokes on.
    // Matches id[label], id(label), id{label} where label is not already quoted.
    s = s.replace(
      /(\b[\w-]+)(\[|\(|\{)([^\]\)\}"\n]*[(),:;#&<>/'%][^\]\)\}"\n]*)(\]|\)|\})/g,
      (_m, id: string, open: string, label: string, close: string) => {
        const pairs: Record<string, string> = { "[": "]", "(": ")", "{": "}" };
        if (pairs[open] !== close) return _m;
        return `${id}${open}"${label.replace(/"/g, "'").trim()}"${close}`;
      },
    );
    // Edge labels with pipes containing quotes: -->|"x"| is fine; -->|x (y)| needs quoting.
    s = s.replace(/\|([^|"\n]*[()][^|"\n]*)\|/g, (_m, l: string) => `|"${l.trim()}"|`);
  }
  return s;
}

/** Quick heuristic: does a fenced block look like Mermaid even if untagged? */
export function looksLikeMermaid(code: string): boolean {
  return /^\s*(graph|flowchart|sequenceDiagram|classDiagram|stateDiagram(-v2)?|erDiagram|gantt|pie|mindmap|timeline|journey|gitGraph|quadrantChart|xychart-beta)\b/.test(
    code,
  );
}
