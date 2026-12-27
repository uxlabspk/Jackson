import { useMemo, useState } from "react";
import {
  Brain,
  CircleDot,
  MessageSquare,
  PanelLeftClose,
  PanelLeftOpen,
  Pin,
  PinOff,
  Plus,
  Search,
  Settings as SettingsIcon,
  Sun,
  Trash2,
  Pencil,
  Download,
  Puzzle,
} from "lucide-react";
import { saveTextFile } from "../lib/files";
import { api } from "../lib/api";
import { useChat, type Page } from "../lib/store";
import { cx } from "./ui";

function NavItem({ icon, label, active, onClick, badge }: { icon: React.ReactNode; label: string; active: boolean; onClick: () => void; badge?: number }) {
  return (
    <button
      onClick={onClick}
      className={cx(
        "flex h-8 w-full items-center gap-2.5 rounded-lg px-2.5 text-[13px] transition-colors",
        active ? "bg-elev font-medium text-fg shadow-[0_0_0_1px_var(--line)]" : "text-muted hover:bg-elev/60 hover:text-fg",
      )}
    >
      {icon}
      <span className="flex-1 text-left">{label}</span>
      {!!badge && <span className="rounded-full bg-accent px-1.5 text-[10.5px] font-semibold text-accent-fg">{badge}</span>}
    </button>
  );
}

export function StatusDot() {
  const server = useChat((s) => s.server);
  const setPage = useChat((s) => s.setPage);
  const model = server?.info?.model_path?.split("/").pop()?.replace(/\.gguf$/i, "") ?? server?.info?.models?.[0];
  return (
    <button
      onClick={() => setPage("settings")}
      className="flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left text-[12px] text-muted hover:bg-elev/60"
      title={server?.error ?? "Model server"}
    >
      <span
        className={cx(
          "h-2 w-2 shrink-0 rounded-full",
          server === null ? "bg-faint" : server.healthy ? "bg-ok" : server.managed_running ? "bg-warn animate-pulse" : "bg-bad",
        )}
      />
      <span className="truncate">
        {server === null ? "Checking…" : server.healthy ? (model ?? "Model ready") : server.managed_running ? "Loading model…" : "Model offline"}
      </span>
    </button>
  );
}

export function Sidebar({ collapsed, onToggle, unread }: { collapsed: boolean; onToggle: () => void; unread: number }) {
  const { page, setPage, conversations, currentId, openConversation, refreshConversations } = useChat();
  const [q, setQ] = useState("");
  const [renaming, setRenaming] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);

  const filtered = useMemo(
    () => conversations.filter((c) => c.title.toLowerCase().includes(q.trim().toLowerCase())),
    [conversations, q],
  );

  const go = (p: Page) => setPage(p);

  if (collapsed) {
    return (
      <aside className="flex w-13 shrink-0 flex-col items-center gap-1 border-r border-line bg-panel py-3">
        <button onClick={onToggle} className="mb-2 rounded-md p-1.5 text-muted hover:bg-elev" aria-label="Expand sidebar" title="Expand (Ctrl+B)">
          <PanelLeftOpen size={17} />
        </button>
        {(
          [
            ["chat", <MessageSquare size={17} />],
            ["brief", <Sun size={17} />],
            ["dots", <CircleDot size={17} />],
            ["memory", <Brain size={17} />],
            ["extensions", <Puzzle size={17} />],
            ["settings", <SettingsIcon size={17} />],
          ] as [Page, React.ReactNode][]
        ).map(([p, icon]) => (
          <button
            key={p}
            onClick={() => go(p)}
            aria-label={p}
            title={p}
            className={cx("rounded-md p-1.5", page === p ? "bg-elev text-fg" : "text-muted hover:bg-elev")}
          >
            {icon}
          </button>
        ))}
      </aside>
    );
  }

  return (
    <aside className="flex w-64 shrink-0 flex-col border-r border-line bg-panel">
      <div className="flex items-center justify-between px-3 pb-2 pt-3">
        <div className="flex items-center gap-2 px-1">
          <div className="flex h-6 w-6 items-center justify-center rounded-full bg-fg text-[12px] font-bold text-bg">J</div>
          <span className="text-[14px] font-semibold tracking-tight">Jackson</span>
        </div>
        <button onClick={onToggle} className="rounded-md p-1.5 text-muted hover:bg-elev" aria-label="Collapse sidebar" title="Collapse (Ctrl+B)">
          <PanelLeftClose size={16} />
        </button>
      </div>

      <div className="space-y-0.5 px-2">
        <button
          onClick={() => openConversation(null)}
          className="mb-1 flex h-8.5 w-full items-center gap-2 rounded-lg border border-line bg-elev px-2.5 text-[13px] font-medium hover:bg-bg"
          title="New chat (Ctrl+N)"
        >
          <Plus size={15} /> New chat
        </button>
        <NavItem icon={<Sun size={15} />} label="Brief" active={page === "brief"} onClick={() => go("brief")} badge={unread} />
        <NavItem icon={<CircleDot size={15} />} label="Dots" active={page === "dots"} onClick={() => go("dots")} />
        <NavItem icon={<Brain size={15} />} label="Memory & notes" active={page === "memory"} onClick={() => go("memory")} />
        <NavItem icon={<Puzzle size={15} />} label="Extensions" active={page === "extensions"} onClick={() => go("extensions")} />
      </div>

      <div className="mt-4 px-2">
        <div className="relative">
          <Search size={13} className="absolute left-2.5 top-1/2 -translate-y-1/2 text-faint" />
          <input
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Search chats"
            className="h-7.5 w-full rounded-lg bg-transparent pl-7.5 pr-2 text-[12.5px] outline-none placeholder:text-faint hover:bg-elev/60 focus:bg-elev"
          />
        </div>
      </div>

      <div className="mt-1 flex-1 overflow-y-auto px-2 pb-2">
        {filtered.length === 0 && <div className="px-2.5 py-3 text-[12.5px] text-faint">{q ? "No matches" : "No chats yet"}</div>}
        {filtered.map((c) => (
          <div
            key={c.id}
            className={cx(
              "group flex h-8 items-center rounded-lg pl-2.5 pr-1 text-[13px]",
              page === "chat" && currentId === c.id ? "bg-elev text-fg shadow-[0_0_0_1px_var(--line)]" : "text-muted hover:bg-elev/60 hover:text-fg",
            )}
          >
            {renaming === c.id ? (
              <input
                autoFocus
                defaultValue={c.title}
                className="h-6 flex-1 rounded bg-bg px-1 text-[13px] outline-none"
                onKeyDown={async (e) => {
                  if (e.key === "Enter") {
                    await api.renameConversation(c.id, (e.target as HTMLInputElement).value);
                    setRenaming(null);
                    refreshConversations();
                  }
                  if (e.key === "Escape") setRenaming(null);
                }}
                onBlur={() => setRenaming(null)}
              />
            ) : (
              <button className="flex min-w-0 flex-1 items-center gap-1.5 text-left" onClick={() => openConversation(c.id)}>
                {c.pinned && <Pin size={11} className="shrink-0 text-faint" />}
                <span className="truncate">{c.title}</span>
              </button>
            )}
            {confirmDelete === c.id ? (
              <div className="flex items-center gap-1">
                <button
                  className="rounded px-1.5 text-[11.5px] text-bad hover:bg-bad/10"
                  onClick={async () => {
                    await api.deleteConversation(c.id);
                    setConfirmDelete(null);
                    if (currentId === c.id) openConversation(null);
                    refreshConversations();
                  }}
                >
                  Delete
                </button>
                <button className="rounded px-1 text-[11.5px] text-muted hover:bg-panel" onClick={() => setConfirmDelete(null)}>
                  Cancel
                </button>
              </div>
            ) : (
              <div className="hidden items-center group-hover:flex">
                <button
                  className="rounded p-1 text-faint hover:text-fg"
                  aria-label={c.pinned ? "Unpin" : "Pin"}
                  onClick={async () => {
                    await api.pinConversation(c.id, !c.pinned);
                    refreshConversations();
                  }}
                >
                  {c.pinned ? <PinOff size={12} /> : <Pin size={12} />}
                </button>
                <button
                  className="rounded p-1 text-faint hover:text-fg"
                  aria-label="Export as Markdown"
                  title="Export as Markdown"
                  onClick={async () => {
                    const md = await api.exportConversation(c.id);
                    const name = c.title.replace(/[^\w\- ]+/g, "").trim().slice(0, 40) || "chat";
                    saveTextFile(`${name}.md`, `# ${c.title}\n\n${md}`).catch(() => {});
                  }}
                >
                  <Download size={12} />
                </button>
                <button className="rounded p-1 text-faint hover:text-fg" aria-label="Rename" onClick={() => setRenaming(c.id)}>
                  <Pencil size={12} />
                </button>
                <button className="rounded p-1 text-faint hover:text-bad" aria-label="Delete" onClick={() => setConfirmDelete(c.id)}>
                  <Trash2 size={12} />
                </button>
              </div>
            )}
          </div>
        ))}
      </div>

      <div className="border-t border-line p-2">
        <StatusDot />
        <NavItem icon={<SettingsIcon size={15} />} label="Settings" active={page === "settings"} onClick={() => go("settings")} />
      </div>
    </aside>
  );
}
