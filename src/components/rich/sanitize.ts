import DOMPurify from "dompurify";

/** Sanitize SVG markup: no scripts, no event handlers, no external references. */
export function sanitizeSvg(svg: string): string {
  const clean = DOMPurify.sanitize(svg, {
    USE_PROFILES: { svg: true, svgFilters: true },
    ADD_TAGS: ["style"],
    FORBID_TAGS: ["script", "foreignObject", "iframe", "object", "embed"],
    FORBID_ATTR: ["onload", "onclick", "onerror", "onmouseover"],
  });
  return clean;
}

/** Extract the first <svg>…</svg> element from model text (models sometimes add prose or XML headers). */
export function extractSvg(text: string): string | null {
  const m = /<svg[\s\S]*<\/svg>/i.exec(text);
  if (!m) return null;
  let svg = m[0];
  if (!/xmlns=/.test(svg)) svg = svg.replace(/<svg/i, '<svg xmlns="http://www.w3.org/2000/svg"');
  return svg;
}

/** Encode SVG as a data URI for <img>, where scripts can never run. */
export function svgDataUri(svg: string): string {
  return "data:image/svg+xml;base64," + btoa(unescape(encodeURIComponent(svg)));
}

/** Sanitize an HTML document for a script-less sandboxed preview. */
export function sanitizeHtml(html: string): string {
  return DOMPurify.sanitize(html, {
    WHOLE_DOCUMENT: true,
    ADD_TAGS: ["style"],
    FORBID_TAGS: ["script", "iframe", "object", "embed", "base", "form"],
    ALLOWED_URI_REGEXP: /^(?:data:image\/|#)/i,
  });
}
