/**
 * Small models sometimes forget the closing ``` of a code block. If the last fence is
 * unclosed, close it right after the natural end of the content (</svg>, </html>) so
 * any prose that follows renders as text. Otherwise close it at the end of the message.
 */
export function repairFences(md: string): string {
  const lines = md.split("\n");
  let openIdx = -1;
  let lang = "";
  for (let i = 0; i < lines.length; i++) {
    const m = /^\s*```\s*([\w+-]*)\s*$/.exec(lines[i]);
    if (!m) continue;
    if (openIdx === -1) {
      openIdx = i;
      lang = m[1].toLowerCase();
    } else {
      openIdx = -1;
    }
  }
  if (openIdx === -1) return md;
  const endTag = lang === "svg" || lang === "xml" ? /<\/svg>\s*$/i : lang === "html" ? /<\/html>\s*$/i : null;
  if (endTag) {
    for (let i = lines.length - 1; i > openIdx; i--) {
      if (endTag.test(lines[i])) {
        lines.splice(i + 1, 0, "```");
        return lines.join("\n");
      }
    }
  }
  return md.replace(/\s*$/, "") + "\n```";
}
