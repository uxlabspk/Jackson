import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, type AgentEvent, type Settings } from "./lib/api";
import { useChat } from "./lib/store";
import { applyTheme } from "./lib/theme";
import { Sidebar } from "./components/Sidebar";
import ChatPage from "./pages/Chat";
import BriefPage from "./pages/Brief";
import DotsPage from "./pages/Dots";
import MemoryPage from "./pages/Memory";
import SettingsPage from "./pages/Settings";
import ExtensionsPage from "./pages/Extensions";
import { Onboarding } from "./components/Onboarding";

export default function App() {
  const { page, setPage, refreshConversations, handleEvent, setServer, openConversation } = useChat();
  const [collapsed, setCollapsed] = useState(false);
  const [unread, setUnread] = useState(0);
  const [setup, setSetup] = useState<Settings | null>(null);

  useEffect(() => {
    refreshConversations();
    if (window.location.hash.startsWith("#/demo")) openConversation("c1");
    api
      .getSettings()
      .then((s) => {
        applyTheme(window.location.hash.includes("dark") ? "dark" : s.theme);
        if (window.location.hash.includes("settings")) setPage("settings");
        if (window.location.hash.includes("ext")) setPage("extensions");
        if (!s.onboarded) setSetup(s);
      })
      .catch(() => {});
    const un1 = listen<AgentEvent>("agent://event", (e) => handleEvent(e.payload));
    const un2 = listen<string>("nav://conversation", (e) => openConversation(e.payload));
    const refreshUnread = () =>
      api
        .listDotRuns(undefined, 50)
        .then((runs) => setUnread(runs.filter((r) => !r.read && r.status !== "running").length))
        .catch(() => {});
    refreshUnread();
    const un3 = listen("dots://changed", refreshUnread);

    let alive = true;
    const poll = async () => {
      try {
        const s = await api.serverStatus();
        if (alive) setServer(s);
      } catch {
        if (alive) setServer(null);
      }
    };
    poll();
    const iv = setInterval(poll, 8000);

    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      const k = e.key.toLowerCase();
      if (k === "n") {
        e.preventDefault();
        openConversation(null);
      } else if (k === "b") {
        e.preventDefault();
        setCollapsed((c) => !c);
      } else if (k === ",") {
        e.preventDefault();
        setPage("settings");
      } else if (["1", "2", "3", "4", "5"].includes(k)) {
        e.preventDefault();
        setPage((["chat", "brief", "dots", "memory", "extensions"] as const)[Number(k) - 1]);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      alive = false;
      clearInterval(iv);
      window.removeEventListener("keydown", onKey);
      [un1, un2, un3].forEach((u) => u.then((f) => f()));
    };
  }, []);

  useEffect(() => {
    if (page === "brief") setUnread(0);
  }, [page]);

  return (
    <div className="flex h-full">
      <Sidebar collapsed={collapsed} onToggle={() => setCollapsed(!collapsed)} unread={unread} />
      <main className="min-w-0 flex-1">
        {page === "chat" && <ChatPage />}
        {page === "brief" && <BriefPage />}
        {page === "dots" && <DotsPage />}
        {page === "memory" && <MemoryPage />}
        {page === "extensions" && <ExtensionsPage />}
        {page === "settings" && <SettingsPage />}
      </main>
      {setup && <Onboarding initial={setup} onDone={() => setSetup(null)} />}
    </div>
  );
}
