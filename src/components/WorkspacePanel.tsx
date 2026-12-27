import { useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Code2, ExternalLink, Eye, FileCode2, FolderDown, Loader2, Monitor, RefreshCw, ScanSearch, Smartphone, X } from "lucide-react";
import { api, errMsg, type WorkspaceInfo } from "../lib/api";
import { useChat } from "../lib/store";
import { canPreview, isOffice, pickPage, previewUrl } from "../lib/preview";
import { humanSize } from "./Attachments";
import { SidePanel } from "./SidePanel";
import { cx } from "./ui";

/** Right panel: live preview + files of this chat's project folder (~/.jackson/chat/<id>). */
export function WorkspacePanel({ conversationId }: { conversationId: string }) {
  const rev = useChat((s) => s.workspaceRev);
  const close = () => useChat.getState().setShowWorkspace(false);
  const [info, setInfo] = useState<WorkspaceInfo | null>(null);
  const [tab, setTab] = useState<"preview" | "code">("preview");
  const [device, setDevice] = useState<"desktop" | "phone">("desktop");
  const [page, setPage] = useState("index.html");
  const [file, setFile] = useState<string | null>(null);
  const [code, setCode] = useState("");
  const [reload, setReload] = useState(0);
  const [report, setReport] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const [msg, setMsg] = useState<{ ok: boolean; text: string; dest?: string } | null>(null);
  const frame = useRef<HTMLIFrameElement>(null);

  const load = () =>
    api
      .workspaceInfo(conversationId)
      .then((i) => {
        setInfo(i);
        setPage((p) => pickPage(i.files, p));
      })
      .catch(() => {});

  useEffect(() => {
    load();
    setReload((r) => r + 1);
  }, [conversationId, rev]);

  useEffect(() => {
    if (tab === "code" && file) api.workspaceRead(conversationId, file).then(setCode).catch((e) => setCode(errMsg(e)));
  }, [tab, file, rev]);

  const pages = info?.files.filter((f) => canPreview(f.path)) ?? [];
  const url = info ? previewUrl(info.preview_url, page, reload) : "";
  const office = isOffice(page);

  const openPage = () =>
    office
      ? api.workspaceOpen(conversationId, page).catch((e) => setMsg({ ok: false, text: errMsg(e) }))
      : openUrl(url).catch(() => {});

  const test = async () => {
    setTesting(true);
    setReport(null);
    try {
      setReport(await api.workspaceTest(conversationId, page, device === "phone" ? 390 : 1280));
    } catch (e) {
      setReport(errMsg(e));
    }
    setTesting(false);
  };

  const save = async (dest?: string, overwrite = false) => {
    const target = dest ?? (await open({ directory: true, multiple: false, title: "Save project to…" }).catch(() => null));
    if (!target || Array.isArray(target)) return;
    try {
      setMsg({ ok: true, text: await api.workspaceExport(conversationId, target, overwrite) });
    } catch (e) {
      const t = errMsg(e);
      setMsg({ ok: false, text: t.split(". Ask the user")[0], dest: t.includes("already contains") ? target : undefined });
    }
  };

  const empty = info && info.files.length === 0;

  return (
    <SidePanel>
      <div className="flex h-12 shrink-0 items-center gap-1.5 border-b border-line px-3">
        <span className="mr-1 text-[13px] font-medium">Project</span>
        <div className="flex rounded-md bg-panel p-0.5 text-[12px]">
          {(["preview", "code"] as const).map((t) => (
            <button
              key={t}
              onClick={() => setTab(t)}
              className={cx("flex items-center gap-1 rounded px-2 py-0.5", tab === t ? "bg-elev text-fg shadow-sm" : "text-muted hover:text-fg")}
            >
              {t === "preview" ? <Eye size={12} /> : <Code2 size={12} />}
              {t === "preview" ? "Preview" : "Files"}
            </button>
          ))}
        </div>
        {tab === "preview" && !office && (
          <div className="ml-1 flex rounded-md bg-panel p-0.5">
            <button title="Desktop" onClick={() => setDevice("desktop")} className={cx("rounded p-1", device === "desktop" ? "bg-elev text-fg shadow-sm" : "text-muted")}>
              <Monitor size={13} />
            </button>
            <button title="Phone (390px)" onClick={() => setDevice("phone")} className={cx("rounded p-1", device === "phone" ? "bg-elev text-fg shadow-sm" : "text-muted")}>
              <Smartphone size={13} />
            </button>
          </div>
        )}
        <div className="ml-auto flex items-center text-muted">
          <button className="rounded p-1.5 hover:bg-panel hover:text-fg" title="Reload" onClick={() => { load(); setReload((r) => r + 1); }}>
            <RefreshCw size={14} />
          </button>
          {!office && (
            <button className="rounded p-1.5 hover:bg-panel hover:text-fg disabled:opacity-40" title="Test in Jackson's browser" disabled={!!empty || testing} onClick={test}>
              {testing ? <Loader2 size={14} className="animate-spin" /> : <ScanSearch size={14} />}
            </button>
          )}
          <button className="rounded p-1.5 hover:bg-panel hover:text-fg disabled:opacity-40" title={office ? "Open in your office app" : "Open in your browser"} disabled={!!empty} onClick={openPage}>
            <ExternalLink size={14} />
          </button>
          <button className="rounded p-1.5 hover:bg-panel hover:text-fg disabled:opacity-40" title="Save project to a folder…" disabled={!!empty} onClick={() => save()}>
            <FolderDown size={14} />
          </button>
          <button className="rounded p-1.5 hover:bg-panel hover:text-fg" title="Close" onClick={close}>
            <X size={15} />
          </button>
        </div>
      </div>

      {pages.length > 1 && tab === "preview" && (
        <div className="flex gap-1 overflow-x-auto border-b border-line px-3 py-1.5 text-[12px]">
          {pages.map((p) => (
            <button key={p.path} onClick={() => setPage(p.path)} className={cx("shrink-0 rounded px-2 py-0.5", p.path === page ? "bg-panel text-fg" : "text-muted hover:text-fg")}>
              {p.path}
            </button>
          ))}
        </div>
      )}

      {msg && (
        <div className={cx("flex items-center gap-2 border-b border-line px-3 py-2 text-[12px]", msg.ok ? "text-ok" : "text-bad")}>
          <span className="flex-1 break-words">{msg.text}</span>
          {msg.dest && (
            <button className="shrink-0 rounded border border-line px-2 py-0.5 text-fg hover:bg-panel" onClick={() => save(msg.dest, true)}>
              Overwrite
            </button>
          )}
          <button onClick={() => setMsg(null)} aria-label="Dismiss">
            <X size={12} />
          </button>
        </div>
      )}

      {report && (
        <div className="max-h-56 overflow-auto border-b border-line bg-panel/60 px-3 py-2">
          <div className="mb-1 flex items-center justify-between text-[11.5px] font-medium text-muted">
            Browser test ({device === "phone" ? "phone" : "desktop"})
            <button onClick={() => setReport(null)} aria-label="Close report">
              <X size={12} />
            </button>
          </div>
          <pre className="whitespace-pre-wrap font-mono text-[11.5px] leading-relaxed">{report}</pre>
        </div>
      )}

      <div className="min-h-0 flex-1 overflow-hidden">
        {empty ? (
          <div className="flex h-full flex-col items-center justify-center p-8 text-center text-[13px] text-muted">
            <FileCode2 size={26} className="mb-2 text-faint" />
            No files yet. Ask Jackson to build something, e.g. “create a landing page for my bakery” or “make slides about our spring menu”.
            <div className="mt-2 font-mono text-[11px] text-faint">{info?.root}</div>
          </div>
        ) : tab === "preview" ? (
          <div className={cx("h-full overflow-auto", device === "phone" && !office ? "flex justify-center bg-panel py-4" : "")}>
            {info && (
              <iframe
                ref={frame}
                key={`${page}-${reload}`}
                title="Project preview"
                src={url}
                sandbox="allow-scripts allow-forms allow-modals allow-same-origin"
                className={cx("bg-white", device === "phone" && !office ? "h-[760px] w-[390px] rounded-2xl border border-line shadow-lg" : "h-full w-full")}
              />
            )}
          </div>
        ) : (
          <div className="flex h-full">
            <div className="w-48 shrink-0 overflow-y-auto border-r border-line py-1 text-[12.5px]">
              {info?.files.map((f) => (
                <button
                  key={f.path}
                  onClick={() => setFile(f.path)}
                  className={cx("flex w-full items-center justify-between gap-2 px-3 py-1 text-left", file === f.path ? "bg-panel text-fg" : "text-muted hover:text-fg")}
                >
                  <span className="truncate font-mono">{f.path}</span>
                  <span className="shrink-0 text-[10.5px] text-faint">{humanSize(f.size)}</span>
                </button>
              ))}
              <div className="px-3 pt-3 font-mono text-[10.5px] break-all text-faint">{info?.root}</div>
            </div>
            <pre className="min-w-0 flex-1 overflow-auto p-3 font-mono text-[12px] leading-relaxed">
              {file ? code : <span className="text-faint">Select a file</span>}
            </pre>
          </div>
        )}
      </div>
    </SidePanel>
  );
}
