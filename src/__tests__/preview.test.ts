import { describe, expect, it } from "vitest";
import { pickPage, previewUrl } from "../lib/preview";

const f = (path: string, modified: number) => ({ path, modified, size: 1 });

describe("project panel preview", () => {
  it("shows a new office file and keeps the current web page otherwise", () => {
    expect(pickPage([f("index.html", 1), f("deck.pptx", 2)], "index.html")).toBe("deck.pptx");
    expect(pickPage([f("about.html", 1), f("index.html", 1), f("style.css", 3)], "about.html")).toBe("about.html");
    expect(pickPage([f("about.html", 1), f("index.html", 1)], "gone.html")).toBe("index.html");
    expect(pickPage([], "index.html")).toBe("index.html");
  });

  it("asks for the preview page of office files", () => {
    expect(previewUrl("http://x/", "my deck.pptx", 2)).toBe("http://x/my%20deck.pptx?preview&r=2");
    expect(previewUrl("http://x/", "a/index.html", 0)).toBe("http://x/a/index.html?r=0");
  });
});
