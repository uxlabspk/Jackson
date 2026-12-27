import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { ChevronRight, FolderInput, Loader2, Package, Pencil, Plug, Plus, RefreshCw, Sparkles, Trash2 } from "lucide-react";
import { api, errMsg, type McpEntry, type McpServerConfig, type Plugin, type Skill } from "../lib/api";
import { Button, Empty, Field, IconButton, Input, PageHeader, Textarea, Toggle, cx } from "../components/ui";

type Tab = "skills" | "mcp" | "plugins";

// ---------------- Skills ----------------

const blankSkill = (): Skill => ({ id: "", name: "", description: "", triggers: [], tools: [], body: "", source: "user", path: "", enabled: true });

function SkillEditor({ initial, onClose, onSaved }: { initial: Skill; onClose: () => void; onSaved: () => void }) {
  const [s, setS] = useState(initial);
  const [err, setErr] = useState<string | null>(null);
  const [readOnly, setReadOnly] = useState(initial.source !== "user");
  return (
    <div className="rounded-2xl border border-line bg-elev p-5">
      <div className="grid gap-3.5 sm:grid-cols-2">
        <Field label="Name">
          <Input value={s.name} onChange={(e) => setS({ ...s, name: e.target.value })} placeholder="e.g. Recipe helper" disabled={readOnly} />
        </Field>
        <Field label="Trigger words" hint="Comma-separated. The skill turns on when a message contains one.">
          <Input value={s.triggers.join(", ")} onChange={(e) => setS({ ...s, triggers: e.target.value.split(",").map((x) => x.trim()).filter(Boolean) })} placeholder="recipe, cook, dinner" disabled={readOnly} />
        </Field>
      </div>
      <div className="mt-3.5 space-y-3.5">
        <Field label="When should Jackson use it?">
          <Input value={s.description} onChange={(e) => setS({ ...s, description: e.target.value })} placeholder="Suggest recipes from ingredients. Use when the user asks what to cook." disabled={readOnly} />
        </Field>
        <Field label="Instructions" hint="Short numbered steps work best with small models.">
          <Textarea rows={8} value={s.body} onChange={(e) => setS({ ...s, body: e.target.value })} className="font-mono text-[12.5px]" disabled={readOnly} />
        </Field>
        <Field label="Always offer these tools (optional)" hint="Comma-separated tool names, e.g. create_note, add_reminder">
          <Input value={s.tools.join(", ")} onChange={(e) => setS({ ...s, tools: e.target.value.split(",").map((x) => x.trim()).filter(Boolean) })} disabled={readOnly} />
        </Field>
      </div>
      {readOnly && <div className="mt-3 text-[12px] text-muted">This skill comes from the “{s.source}” plugin and is read-only.</div>}
      {err && <div className="mt-3 text-[12.5px] text-bad">{err}</div>}
      <div className="mt-5 flex justify-end gap-2">
        <Button variant="ghost" onClick={onClose}>
          {readOnly ? "Close" : "Cancel"}
        </Button>
        {readOnly ? (
          <Button
            variant="primary"
            onClick={() => {
              setS({ ...s, id: "", source: "user", name: `${s.name} (copy)` });
              setErr(null);
              setReadOnly(false);
            }}
          >
            Make an editable copy
          </Button>
        ) : (
          <Button
            variant="primary"
            onClick={async () => {
              try {
                await api.saveSkill(s);
                onSaved();
                onClose();
              } catch (e) {
                setErr(errMsg(e));
              }
            }}
          >
            Save skill
          </Button>
        )}
      </div>
    </div>
  );
}

function SkillsTab() {
  const [skills, setSkills] = useState<Skill[]>([]);
  const [editing, setEditing] = useState<Skill | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);
  const load = () => api.listSkills().then(setSkills).catch(() => {});
  useEffect(() => {
    load();
  }, []);
  return (
    <div>
      <div className="mb-4 flex items-center justify-between gap-4">
        <p className="text-[13px] text-muted">
          Skills are reusable instructions. Jackson picks one automatically, or you can type <code className="rounded bg-panel px-1">/name</code>. They're
          plain <code className="rounded bg-panel px-1">SKILL.md</code> files, compatible with Claude skills.
        </p>
        {!editing && (
          <Button variant="primary" onClick={() => setEditing(blankSkill())}>
            <Plus size={14} /> New skill
          </Button>
        )}
      </div>
      {editing && (
        <div className="mb-5">
          <SkillEditor initial={editing} onClose={() => setEditing(null)} onSaved={load} />
        </div>
      )}
      {skills.length === 0 ? (
        <Empty icon={<Sparkles size={28} />} title="No skills yet" />
      ) : (
        <div className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-elev">
          {skills.map((s) => (
            <div key={s.id} className="flex items-center gap-3 px-4 py-3">
              <Sparkles size={15} className={s.enabled ? "text-accent" : "text-faint"} />
              <button className="min-w-0 flex-1 text-left" onClick={() => setEditing(s)}>
                <div className="flex items-center gap-2">
                  <span className="font-medium">{s.name}</span>
                  <code className="text-[11.5px] text-faint">/{s.id}</code>
                  {s.source !== "user" && <span className="rounded bg-panel px-1.5 text-[11px] text-muted">{s.source}</span>}
                </div>
                <div className="truncate text-[12.5px] text-muted">{s.description}</div>
              </button>
              <IconButton label="Edit" onClick={() => setEditing(s)}>
                <Pencil size={13} />
              </IconButton>
              {s.source === "user" &&
                (confirm === s.id ? (
                  <button
                    className="rounded px-2 py-1 text-[12px] text-bad hover:bg-bad/10"
                    onClick={async () => {
                      await api.deleteSkill(s.id);
                      setConfirm(null);
                      load();
                    }}
                  >
                    Confirm
                  </button>
                ) : (
                  <IconButton label="Delete" onClick={() => setConfirm(s.id)}>
                    <Trash2 size={13} />
                  </IconButton>
                ))}
              <Toggle
                checked={s.enabled}
                label={`Enable ${s.name}`}
                onChange={async (v) => {
                  await api.setSkillEnabled(s.id, v);
                  load();
                }}
              />
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

// ---------------- MCP ----------------

const blankServer = (): McpServerConfig => ({
  name: "",
  transport: "stdio",
  command: "",
  args: [],
  env: {},
  url: "",
  headers: {},
  enabled: true,
  approval: "ask",
  allow_in_dots: false,
  plugin: null,
});

const kvToText = (o: Record<string, string>) => Object.entries(o).map(([k, v]) => `${k}=${v}`).join("\n");
const textToKv = (t: string) =>
  Object.fromEntries(
    t
      .split("\n")
      .map((l) => l.trim())
      .filter((l) => l.includes("="))
      .map((l) => [l.slice(0, l.indexOf("=")).trim(), l.slice(l.indexOf("=") + 1).trim()]),
  );

function ServerEditor({ initial, onCancel, onSave }: { initial: McpServerConfig; onCancel: () => void; onSave: (c: McpServerConfig) => Promise<void> }) {
  const [c, setC] = useState(initial);
  const [args, setArgs] = useState(initial.args.join("\n"));
  const [env, setEnv] = useState(kvToText(initial.env));
  const [headers, setHeaders] = useState(kvToText(initial.headers));
  const [err, setErr] = useState<string | null>(null);
  return (
    <div className="rounded-2xl border border-line bg-elev p-5">
      <div className="grid gap-3.5 sm:grid-cols-2">
        <Field label="Name">
          <Input value={c.name} onChange={(e) => setC({ ...c, name: e.target.value.replace(/[^\w-]/g, "-") })} placeholder="filesystem" disabled={!!initial.name} />
        </Field>
        <Field label="Connection">
          <select value={c.transport} onChange={(e) => setC({ ...c, transport: e.target.value as "stdio" | "http" })} className="h-8.5 w-full rounded-lg border border-line bg-elev px-2 text-[13px]">
            <option value="stdio">Local command (stdio)</option>
            <option value="http">Remote URL (Streamable HTTP)</option>
          </select>
        </Field>
      </div>
      <div className="mt-3.5 space-y-3.5">
        {c.transport === "stdio" ? (
          <>
            <Field label="Command" hint="Run directly, never through a shell.">
              <Input value={c.command} onChange={(e) => setC({ ...c, command: e.target.value })} placeholder="npx" className="font-mono" />
            </Field>
            <Field label="Arguments (one per line)">
              <Textarea rows={3} value={args} onChange={(e) => setArgs(e.target.value)} placeholder={"-y\n@modelcontextprotocol/server-filesystem\n/home/me/Documents"} className="font-mono text-[12px]" />
            </Field>
            <Field label="Environment (KEY=value per line)">
              <Textarea rows={2} value={env} onChange={(e) => setEnv(e.target.value)} className="font-mono text-[12px]" />
            </Field>
          </>
        ) : (
          <>
            <Field label="URL">
              <Input value={c.url} onChange={(e) => setC({ ...c, url: e.target.value })} placeholder="http://127.0.0.1:3000/mcp" className="font-mono" />
            </Field>
            <Field label="Headers (Name=value per line)">
              <Textarea rows={2} value={headers} onChange={(e) => setHeaders(e.target.value)} placeholder="Authorization=Bearer …" className="font-mono text-[12px]" />
            </Field>
          </>
        )}
        <Field label="Before using a tool">
          <select value={c.approval} onChange={(e) => setC({ ...c, approval: e.target.value as "ask" | "always" })} className="h-8.5 w-full rounded-lg border border-line bg-elev px-2 text-[13px]">
            <option value="ask">Ask me every time (recommended)</option>
            <option value="always">Always allow</option>
          </select>
        </Field>
        <label className="flex items-center gap-2 text-[13px]">
          <input type="checkbox" checked={c.allow_in_dots} onChange={(e) => setC({ ...c, allow_in_dots: e.target.checked })} className="accent-[var(--accent)]" />
          Allow in background dots <span className="text-faint">(only works with “Always allow”)</span>
        </label>
      </div>
      {err && <div className="mt-3 text-[12.5px] text-bad">{err}</div>}
      <div className="mt-5 flex justify-end gap-2">
        <Button variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
        <Button
          variant="primary"
          onClick={async () => {
            try {
              await onSave({ ...c, args: args.split("\n").map((a) => a.trim()).filter(Boolean), env: textToKv(env), headers: textToKv(headers) });
            } catch (e) {
              setErr(errMsg(e));
            }
          }}
        >
          Save server
        </Button>
      </div>
    </div>
  );
}

function McpTab() {
  const [entries, setEntries] = useState<McpEntry[]>([]);
  const [editing, setEditing] = useState<McpServerConfig | null>(null);
  const [importing, setImporting] = useState(false);
  const [json, setJson] = useState("");
  const [open_, setOpen] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [logs, setLogs] = useState<string[] | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);

  const load = () => api.mcpStatus().then(setEntries).catch((e) => setErr(errMsg(e)));
  useEffect(() => {
    load();
    const iv = setInterval(load, 2500);
    return () => clearInterval(iv);
  }, []);

  /** Persist the effective list (plugin servers are copied into settings once edited; uninstall removes them). */
  const saveAll = async (configs: McpServerConfig[]) => {
    setErr(null);
    await api.mcpSaveServers(configs);
    await load();
  };
  const configs = entries.map((e) => e.config);
  const upsert = async (c: McpServerConfig) => {
    const rest = configs.filter((x) => x.name !== c.name);
    await saveAll([...rest, c]);
    setEditing(null);
  };

  return (
    <div>
      <div className="mb-4 flex items-center justify-between gap-4">
        <p className="text-[13px] text-muted">
          MCP servers give Jackson new tools (files, GitHub, databases, home automation…). Jackson offers only the few tools relevant to each message.
        </p>
        <div className="flex shrink-0 gap-2">
          <Button onClick={() => setImporting(!importing)}>Paste JSON</Button>
          <Button variant="primary" onClick={() => setEditing(blankServer())}>
            <Plus size={14} /> Add server
          </Button>
        </div>
      </div>
      {importing && (
        <div className="mb-5 rounded-2xl border border-line bg-elev p-4">
          <Field label='Standard MCP config, e.g. from Claude Desktop: {"mcpServers": {…}}'>
            <Textarea rows={6} value={json} onChange={(e) => setJson(e.target.value)} className="font-mono text-[12px]" placeholder={'{\n  "mcpServers": {\n    "filesystem": { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "/home/me/Documents"] }\n  }\n}'} />
          </Field>
          <div className="mt-3 flex justify-end gap-2">
            <Button variant="ghost" onClick={() => setImporting(false)}>
              Cancel
            </Button>
            <Button
              variant="primary"
              onClick={async () => {
                try {
                  const parsed = await api.mcpParseJson(json);
                  const merged = [...configs.filter((c) => !parsed.some((p) => p.name === c.name)), ...parsed];
                  await saveAll(merged);
                  setImporting(false);
                  setJson("");
                } catch (e) {
                  setErr(errMsg(e));
                }
              }}
            >
              Import
            </Button>
          </div>
        </div>
      )}
      {editing && (
        <div className="mb-5">
          <ServerEditor initial={editing} onCancel={() => setEditing(null)} onSave={upsert} />
        </div>
      )}
      {err && <div className="mb-3 text-[12.5px] text-bad">{err}</div>}
      {entries.length === 0 ? (
        <Empty icon={<Plug size={28} />} title="No MCP servers">
          Add one, or paste a config from Claude Desktop or another MCP app.
        </Empty>
      ) : (
        <div className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-elev">
          {entries.map(({ config: c, status: st }) => (
            <div key={c.name}>
              <div className="flex items-center gap-3 px-4 py-3">
                <span
                  className={cx(
                    "h-2 w-2 shrink-0 rounded-full",
                    !c.enabled ? "bg-line" : st.connected ? "bg-ok" : st.connecting ? "animate-pulse bg-warn" : st.error ? "bg-bad" : "bg-faint",
                  )}
                />
                <button className="min-w-0 flex-1 text-left" onClick={() => setOpen(open_ === c.name ? null : c.name)}>
                  <div className="flex items-center gap-2">
                    <ChevronRight size={13} className={cx("text-faint transition-transform", open_ === c.name && "rotate-90")} />
                    <span className="font-medium">{c.name}</span>
                    {c.plugin && <span className="rounded bg-panel px-1.5 text-[11px] text-muted">plugin: {c.plugin}</span>}
                    <span className="text-[11.5px] text-faint">
                      {!c.enabled
                        ? "off"
                        : st.connected
                          ? `${st.tools.length} tools${c.approval === "always" ? " · always allowed" : ""}`
                          : st.connecting
                            ? "connecting…"
                            : st.error
                              ? "error"
                              : "not connected"}
                    </span>
                  </div>
                  <div className="truncate pl-5 font-mono text-[11.5px] text-muted">{c.transport === "stdio" ? [c.command, ...c.args].join(" ") : c.url}</div>
                </button>
                <IconButton label="Reconnect" onClick={() => api.mcpReconnect(c.name).catch((e) => setErr(errMsg(e))).finally(load)}>
                  <RefreshCw size={13} />
                </IconButton>
                <IconButton label="Edit" onClick={() => setEditing(c)}>
                  <Pencil size={13} />
                </IconButton>
                {!c.plugin &&
                  (confirm === c.name ? (
                    <button
                      className="rounded px-2 py-1 text-[12px] text-bad hover:bg-bad/10"
                      onClick={async () => {
                        await saveAll(configs.filter((x) => x.name !== c.name));
                        setConfirm(null);
                      }}
                    >
                      Confirm
                    </button>
                  ) : (
                    <IconButton label="Remove" onClick={() => setConfirm(c.name)}>
                      <Trash2 size={13} />
                    </IconButton>
                  ))}
                <Toggle checked={c.enabled} label={`Enable ${c.name}`} onChange={(v) => upsert({ ...c, enabled: v }).catch((e) => setErr(errMsg(e)))} />
              </div>
              {open_ === c.name && (
                <div className="border-t border-line bg-panel/50 px-4 py-3 text-[12.5px]">
                  {st.error && <div className="mb-2 whitespace-pre-wrap break-words text-bad">{st.error}</div>}
                  {st.tools.length === 0 ? (
                    <div className="text-muted">{st.connected ? "This server has no tools." : "Connect to see its tools."}</div>
                  ) : (
                    <ul className="space-y-1">
                      {st.tools.map((t) => (
                        <li key={t.name}>
                          <code className="text-fg">{t.name}</code> <span className="text-muted">{t.description.slice(0, 140)}</span>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              )}
            </div>
          ))}
        </div>
      )}
      <div className="mt-4">
        <button className="text-[12.5px] text-accent" onClick={async () => setLogs(logs ? null : await api.mcpLogs())}>
          {logs ? "Hide" : "Show"} MCP logs
        </button>
        {logs && (
          <pre className="mt-2 h-56 overflow-auto rounded-lg border border-line bg-panel p-2.5 font-mono text-[11px] text-muted">{logs.join("\n") || "No logs yet."}</pre>
        )}
      </div>
    </div>
  );
}

// ---------------- Plugins ----------------

function PluginsTab() {
  const [plugins, setPlugins] = useState<Plugin[]>([]);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);
  const load = () => api.listPlugins().then(setPlugins).catch(() => {});
  useEffect(() => {
    load();
  }, []);
  return (
    <div>
      <div className="mb-4 flex items-center justify-between gap-4">
        <p className="text-[13px] text-muted">
          A plugin is a folder with a <code className="rounded bg-panel px-1">plugin.json</code> that bundles skills, MCP servers and dot templates. Plugins
          can't run code by themselves: their MCP servers stay off until you turn them on.
        </p>
        <Button
          variant="primary"
          disabled={busy}
          onClick={async () => {
            const dir = await open({ directory: true, multiple: false }).catch(() => null);
            if (!dir || Array.isArray(dir)) return;
            setBusy(true);
            setMsg(null);
            try {
              const p = await api.installPlugin(dir);
              setMsg({ ok: true, text: `Installed ${p.name} ${p.version}: ${p.skill_count} skills, ${p.mcp_servers.length} MCP servers, ${p.dots.length} dot templates.` });
              load();
            } catch (e) {
              setMsg({ ok: false, text: errMsg(e) });
            }
            setBusy(false);
          }}
        >
          {busy ? <Loader2 size={14} className="animate-spin" /> : <FolderInput size={14} />} Install from folder
        </Button>
      </div>
      {msg && <div className={cx("mb-3 text-[12.5px]", msg.ok ? "text-ok" : "text-bad")}>{msg.text}</div>}
      {plugins.length === 0 ? (
        <Empty icon={<Package size={28} />} title="No plugins installed">
          See docs/PLUGINS.md for the format.
        </Empty>
      ) : (
        <div className="space-y-3">
          {plugins.map((p) => (
            <div key={p.name} className="rounded-2xl border border-line bg-elev p-4">
              <div className="flex items-start gap-3">
                <Package size={18} className={cx("mt-0.5", p.enabled ? "text-accent" : "text-faint")} />
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span className="font-medium">{p.name}</span>
                    <span className="text-[11.5px] text-faint">v{p.version}</span>
                    {p.author && <span className="text-[11.5px] text-faint">by {p.author}</span>}
                  </div>
                  <div className="text-[12.5px] text-muted">{p.description}</div>
                  <div className="mt-1.5 flex flex-wrap gap-1.5 text-[11.5px]">
                    {p.skill_count > 0 && <span className="rounded-full bg-panel px-2 py-0.5">{p.skill_count} skills</span>}
                    {p.mcp_servers.map((s) => (
                      <span key={s.name} className="rounded-full bg-panel px-2 py-0.5">
                        MCP: {s.name}
                      </span>
                    ))}
                    {p.dots.length > 0 && <span className="rounded-full bg-panel px-2 py-0.5">{p.dots.length} dot templates</span>}
                  </div>
                </div>
                {confirm === p.name ? (
                  <button
                    className="rounded px-2 py-1 text-[12px] text-bad hover:bg-bad/10"
                    onClick={async () => {
                      await api.uninstallPlugin(p.name);
                      setConfirm(null);
                      load();
                    }}
                  >
                    Uninstall
                  </button>
                ) : (
                  <IconButton label="Uninstall" onClick={() => setConfirm(p.name)}>
                    <Trash2 size={13} />
                  </IconButton>
                )}
                <Toggle
                  checked={p.enabled}
                  label={`Enable ${p.name}`}
                  onChange={async (v) => {
                    await api.setPluginEnabled(p.name, v);
                    load();
                  }}
                />
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export default function ExtensionsPage() {
  const [tab, setTab] = useState<Tab>(() => (location.hash.includes("mcp") ? "mcp" : location.hash.includes("plugins") ? "plugins" : "skills"));
  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-4xl px-8 py-8">
        <PageHeader title="Extensions" subtitle="Teach Jackson new skills and connect it to other tools." />
        <div className="mb-5 flex gap-1 border-b border-line">
          {(
            [
              ["skills", "Skills", <Sparkles size={14} />],
              ["mcp", "MCP servers", <Plug size={14} />],
              ["plugins", "Plugins", <Package size={14} />],
            ] as [Tab, string, React.ReactNode][]
          ).map(([t, label, icon]) => (
            <button
              key={t}
              onClick={() => setTab(t)}
              className={cx(
                "-mb-px flex items-center gap-1.5 border-b-2 px-3 pb-2 text-[13px]",
                tab === t ? "border-accent font-medium text-fg" : "border-transparent text-muted hover:text-fg",
              )}
            >
              {icon}
              {label}
            </button>
          ))}
        </div>
        {tab === "skills" && <SkillsTab />}
        {tab === "mcp" && <McpTab />}
        {tab === "plugins" && <PluginsTab />}
      </div>
    </div>
  );
}
