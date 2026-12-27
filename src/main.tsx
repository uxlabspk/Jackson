import React from "react";
import ReactDOM from "react-dom/client";
import "./styles.css";
import App from "./App";
import QuickAsk from "./pages/QuickAsk";
import Gallery from "./pages/Gallery";
import { applyTheme } from "./lib/theme";

applyTheme(window.location.hash.includes("dark") ? "dark" : "system");
if (window.location.hash.startsWith("#/demo")) {
  await import("./lib/mockTauri");
  if (window.location.hash.includes("ws")) {
    const { useChat } = await import("./lib/store");
    setTimeout(() => useChat.setState({ showWorkspace: true }), 500);
  }
  if (window.location.hash.includes("approval")) {
    const { useChat } = await import("./lib/store");
    setTimeout(() => {
      useChat.setState({
        live: {
          runId: "r1", conversationId: "c1", text: "", reasoning: "", skill: "Study buddy",
          steps: [{ id: "s1", name: "read_attachment", args: { name: "Q3-report.pdf", query: "revenue" }, ok: true, preview: "(page 4) Revenue grew 12%…" }],
          approval: { id: "a1", server: "filesystem", tool: "write_file", args: { path: "~/Documents/summary.md", content: "# Q3 summary…" } },
        },
      });
    }, 600);
  }
}
const isQuick = window.location.hash.startsWith("#/quick");
const isGallery = window.location.hash.startsWith("#/gallery");

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>{isGallery ? <Gallery /> : isQuick ? <QuickAsk /> : <App />}</React.StrictMode>,
);
