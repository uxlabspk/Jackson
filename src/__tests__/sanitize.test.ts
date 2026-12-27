// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { extractSvg, sanitizeHtml, sanitizeSvg, svgDataUri } from "../components/rich/sanitize";

describe("SVG sanitizer", () => {
  it("removes scripts, handlers and foreignObject", () => {
    const dirty = '<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"><script>alert(2)</script><foreignObject><div>x</div></foreignObject><circle r="5" onclick="evil()"/></svg>';
    const clean = sanitizeSvg(dirty);
    expect(clean).not.toMatch(/script|onload|onclick|foreignObject|alert/i);
    expect(clean).toContain("<circle");
  });
  it("extracts svg from surrounding prose and adds xmlns", () => {
    const s = extractSvg('Here you go:\n<svg viewBox="0 0 10 10"><rect width="5" height="5"/></svg>\nEnjoy');
    expect(s).toMatch(/^<svg xmlns="http:\/\/www.w3.org\/2000\/svg"/);
    expect(extractSvg("no svg here")).toBeNull();
  });
  it("encodes unicode safely", () => {
    expect(svgDataUri("<svg><text>☕ café</text></svg>")).toMatch(/^data:image\/svg\+xml;base64,/);
  });
});

describe("HTML sanitizer", () => {
  it("strips scripts, iframes, forms and external URLs but keeps styles", () => {
    const out = sanitizeHtml('<style>h1{color:red}</style><h1 onclick="x()">Hi</h1><script>alert(1)</script><iframe src="https://evil"></iframe><img src="https://tracker/x.png"><form action="https://x"><input></form>');
    expect(out).toContain("<style>");
    expect(out).toContain("<h1>Hi</h1>");
    expect(out).not.toMatch(/script|iframe|onclick|https:|<form/i);
  });
});
