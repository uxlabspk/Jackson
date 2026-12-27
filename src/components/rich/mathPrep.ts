/**
 * Normalize math delimiters for remark-math: \( \) → $ $, \[ \] → $$ $$,
 * and escape currency like "$5" so it isn't parsed as math. Code spans/blocks are left untouched.
 */
export function prepMath(md: string): string {
  const parts = md.split(/(```[\s\S]*?(?:```|$)|`[^`\n]*`)/g);
  return parts
    .map((p, i) => {
      if (i % 2 === 1) return p; // code
      return p
        .replace(/\\\[([\s\S]+?)\\\]/g, (_m, x) => `\n$$\n${x.trim()}\n$$\n`)
        // A $$…$$ alone on its line is display math: remark-math needs the fences on their own lines.
        .replace(/^[ \t]*\$\$([^\n]+?)\$\$[ \t]*$/gm, (_m, x) => `$$\n${x.trim()}\n$$`)
        .replace(/\\\(([\s\S]+?)\\\)/g, (_m, x) => `$${x}$`)
        .replace(/(^|[^\\$])\$(?=\d[\d,.]*(?:[kKmMbB]\b)?(?:\s|$|[.,;:!?)]))/g, "$1\\$");
    })
    .join("");
}
