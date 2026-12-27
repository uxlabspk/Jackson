import type { WsFile } from "./api";

export const isOffice = (path: string) => /\.(pptx|docx|xlsx)$/i.test(path);
export const canPreview = (path: string) => isOffice(path) || path.endsWith(".html");

/** Page to show in the project panel: the current one if it still exists, unless an office file is the newest change. */
export function pickPage(files: WsFile[], current: string): string {
  const pages = files.filter((f) => canPreview(f.path));
  if (!pages.length) return current;
  const newest = files.reduce((a, b) => (b.modified > a.modified ? b : a));
  if (isOffice(newest.path)) return newest.path;
  if (pages.some((p) => p.path === current)) return current;
  return (pages.find((p) => p.path === "index.html") ?? pages[0]).path;
}

export function previewUrl(base: string, page: string, reload: number): string {
  const path = page.split("/").map(encodeURIComponent).join("/");
  return `${base}${path}?${isOffice(page) ? "preview&" : ""}r=${reload}`;
}
