import { useEffect, useRef, useState } from "react";
import { Loader2, Play, Search, Square, Zap } from "lucide-react";
import { api, errMsg, type Detected, type Settings } from "../lib/api";
import { applyTheme } from "../lib/theme";
import { openTextFile, saveTextFile } from "../lib/files";
import { useChat } from "../lib/store";
import { Button, Field, Input, PageHeader, Row, Textarea, Toggle, cx } from "../components/ui";

function Section({ title, children, desc }: { title: string; desc?: string; children: React.ReactNode }) {
  return (
    <section className="border-t border-line py-7 first:border-t-0 first:pt-0">
      <h2 className="text-[14px] font-semibold">{title}</h2>
      {desc && <p className="mt-0.5 text-[12.5px] text-muted">{desc}</p>}
      <div className="mt-4 space-y-3.5">{children}</div>
    </section>
  );
}

function Num({ value, onChange, step = 1, min, max }: { value: number; onChange: (n: number) => void; step?: number; min?: number; max?: number }) {
  return <Input type="number" value={value} step={step} min={min} max={max} onChange={(e) => onChange(Number(e.target.value))} className="w-28" />;
}

export default function SettingsPage() {
  const [s, setS] = useState<Settings | null>(null);
  const [saved, setSaved] = useState<Settings | null>(null);
  const [detected, setDetected] = useState<Detected | null>(null);
  const [logs, setLogs] = useState<string[]>([]);
  const [showLogs, setShowLogs] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const server = useChat((st) => st.server);
  const setServer = useChat((st) => st.setServer);
  const logRef = useRef<HTMLPreElement>(null);
  const [geminiModels, setGeminiModels] = useState<string[]>([]);
  const [autostart, setAutostartState] = useState(false);
  const [deleteText, setDeleteText] = useState("");
  const [dataMsg, setDataMsg] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    api.getSettings().then((x) => {
      setS(x);
      setSaved(x);
    });
    api.serverDetect().then(setDetected);
    api.getAutostart().then(setAutostartState).catch(() => {});
  }, []);

  useEffect(() => {
    if (!showLogs) return;
    const tick = () => api.serverLogs(300).then(setLogs);
    tick();
    const iv = setInterval(tick, 1500);
    return () => clearInterval(iv);
  }, [showLogs]);

  useEffect(() => {
    if (logRef.current) logRef.current.scrollTop = logRef.current.scrollHeight;
  }, [logs]);

  if (!s) return null;
  const dirty = JSON.stringify(s) !== JSON.stringify(saved);
  const up = (p: Partial<Settings>) => setS({ ...s, ...p });

  const save = async (next = s) => {
    await api.saveSettings(next);
    setSaved(next);
    applyTheme(next.theme);
    refreshStatus();
  };

  const refreshStatus = async () => {
    try {
      setServer(await api.serverStatus());
    } catch {
      /* ignore */
    }
  };

  const start = async () => {
    setBusy("start");
    setMsg(null);
    try {
      await save();
      await api.serverStart();
      setShowLogs(true);
      // wait for health (model load can take a while)
      for (let i = 0; i < 90; i++) {
        await new Promise((r) => setTimeout(r, 1000));
        const st = await api.serverStatus();
        setServer(st);
        if (st.healthy) {
          setMsg({ ok: true, text: "Model loaded and ready." });
          break;
        }
        if (!st.managed_running) {
          setMsg({ ok: false, text: "llama-server exited. Check the logs below." });
          break;
        }
      }
      const fresh = await api.getSettings();
      setS(fresh);
      setSaved(fresh);
    } catch (e) {
      setMsg({ ok: false, text: errMsg(e) });
    }
    setBusy(null);
  };

  const stop = async () => {
    setBusy("stop");
    await api.serverStop();
    await refreshStatus();
    setBusy(null);
  };

  const test = async () => {
    setBusy("test");
    setMsg(null);
    try {
      if (dirty) await save();
      const r = await api.testInference();
      setMsg({ ok: true, text: `“${r.reply}” (${r.stats.tokens_per_second.toFixed(1)} tok/s, first token ${r.stats.ttft_ms} ms)` });
    } catch (e) {
      setMsg({ ok: false, text: errMsg(e) });
    }
    setBusy(null);
    refreshStatus();
  };

  const loadGeminiModels = async () => {
    setBusy("models");
    setMsg(null);
    try {
      const ids = await api.geminiModels(s.gemini_api_key);
      setGeminiModels(ids);
      setMsg(
        ids.length
          ? { ok: true, text: `Key works. ${ids.length} chat models available; pick one from the dropdown.` }
          : { ok: false, text: "Google returned no chat models for this key. Type a model name instead." },
      );
    } catch (e) {
      setMsg({ ok: false, text: errMsg(e) });
    }
    setBusy(null);
  };

  const models = detected?.models.filter((m) => !m.is_mmproj) ?? [];
  const mmprojs = detected?.models.filter((m) => m.is_mmproj) ?? [];

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-2xl px-8 py-8">
        <PageHeader
          title="Settings"
          actions={
            <Button variant="primary" disabled={!dirty} onClick={() => save()}>
              {dirty ? "Save changes" : "Saved"}
            </Button>
          }
        />

        <Section title="Model provider">
          <Row label="Answer with" hint="Applies to chat, dots and the daily brief after you save.">
            <select
              value={s.provider}
              onChange={(e) => {
                up({ provider: e.target.value as Settings["provider"] });
                setMsg(null);
              }}
              aria-label="Model provider"
              className="h-8 rounded-lg border border-line bg-elev px-2 text-[13px]"
            >
              <option value="local">Local model</option>
              <option value="gemini">Google Gemini</option>
            </select>
          </Row>
          {s.provider === "gemini" && (
            <>
              <p className="text-[12.5px] text-warn">
                Gemini runs in Google's cloud. Your messages, attached files, relevant memories, tool results and background dot data are sent to Google.
              </p>
              <Field label="Gemini API key" hint="Create one at aistudio.google.com/apikey. Stored unencrypted in Jackson's local database and left out of backups.">
                <Input type="password" autoComplete="off" value={s.gemini_api_key} onChange={(e) => up({ gemini_api_key: e.target.value })} />
              </Field>
              <Field label="Gemini model" hint="Load the list to see what your key can use, or type a model name.">
                <div className="flex gap-2">
                  {geminiModels.length > 0 ? (
                    <select
                      value={s.gemini_model}
                      onChange={(e) => up({ gemini_model: e.target.value })}
                      aria-label="Gemini model"
                      className="h-8.5 w-full min-w-0 rounded-lg border border-line bg-elev px-2 text-[13px]"
                    >
                      {!geminiModels.includes(s.gemini_model) && <option value={s.gemini_model}>{s.gemini_model || "Choose a model…"}</option>}
                      {geminiModels.map((m) => (
                        <option key={m} value={m}>
                          {m}
                        </option>
                      ))}
                    </select>
                  ) : (
                    <Input value={s.gemini_model} onChange={(e) => up({ gemini_model: e.target.value })} />
                  )}
                  <Button onClick={loadGeminiModels} disabled={!!busy || !s.gemini_api_key.trim()} className="shrink-0">
                    {busy === "models" ? <Loader2 size={13} className="animate-spin" /> : <Search size={13} />} Load models
                  </Button>
                  <Button onClick={test} disabled={!!busy || !s.gemini_api_key.trim()} className="shrink-0">
                    {busy === "test" ? <Loader2 size={13} className="animate-spin" /> : <Zap size={13} />} Test
                  </Button>
                </div>
              </Field>
              {msg && <div className={cx("text-[12.5px]", msg.ok ? "text-ok" : "text-bad")}>{msg.text}</div>}
            </>
          )}
        </Section>

        {s.provider === "local" && <Section title="Model server" desc="Jackson talks to llama.cpp's llama-server. Let Jackson run it for you, or connect to one you started yourself.">
          <div className="flex items-center gap-3 rounded-xl border border-line bg-panel px-3.5 py-2.5 text-[13px]">
            <span className={cx("h-2.5 w-2.5 rounded-full", server?.healthy ? "bg-ok" : server?.managed_running ? "bg-warn animate-pulse" : "bg-bad")} />
            <div className="flex-1">
              <div className="font-medium">{server?.healthy ? "Connected" : server?.managed_running ? "Starting…" : "Not connected"}</div>
              <div className="text-[12px] text-muted">
                {server?.healthy
                  ? `${server.info.model_path?.split("/").pop() ?? server.info.models?.[0] ?? "model"} · context ${server.info.n_ctx ?? "?"}`
                  : (server?.error ?? s.server_url)}
              </div>
            </div>
            {server?.managed_running ? (
              <Button size="sm" onClick={stop} disabled={!!busy}>
                {busy === "stop" ? <Loader2 size={13} className="animate-spin" /> : <Square size={12} />} Stop
              </Button>
            ) : (
              <Button size="sm" variant="primary" onClick={start} disabled={!!busy || !s.server_binary || !s.model_path}>
                {busy === "start" ? <Loader2 size={13} className="animate-spin" /> : <Play size={13} />} Start
              </Button>
            )}
            <Button size="sm" onClick={test} disabled={!!busy}>
              {busy === "test" ? <Loader2 size={13} className="animate-spin" /> : <Zap size={13} />} Test
            </Button>
          </div>
          {msg && <div className={cx("text-[12.5px]", msg.ok ? "text-ok" : "text-bad")}>{msg.text}</div>}

          <Field label="llama-server executable">
            <div className="flex gap-2">
              <Input value={s.server_binary} onChange={(e) => up({ server_binary: e.target.value })} placeholder="/path/to/llama-server" />
              <Button onClick={() => api.serverDetect().then(setDetected)} title="Scan again">
                <Search size={14} />
              </Button>
            </div>
            {detected && detected.binaries.length > 0 && (
              <div className="mt-1.5 flex flex-col gap-1">
                {detected.binaries.map((b) => (
                  <button key={b} onClick={() => up({ server_binary: b })} className={cx("truncate text-left text-[12px] hover:text-fg", s.server_binary === b ? "text-accent" : "text-faint")}>
                    {s.server_binary === b ? "● " : "○ "}
                    {b}
                  </button>
                ))}
              </div>
            )}
          </Field>

          <Field label="Model (GGUF)">
            <select value={s.model_path} onChange={(e) => up({ model_path: e.target.value })} className="h-8.5 w-full rounded-lg border border-line bg-elev px-2 text-[13px]">
              <option value="">Choose a model…</option>
              {models.map((m) => (
                <option key={m.path} value={m.path}>
                  {m.name} ({(m.size_mb / 1024).toFixed(1)} GB)
                </option>
              ))}
              {s.model_path && !models.some((m) => m.path === s.model_path) && <option value={s.model_path}>{s.model_path}</option>}
            </select>
          </Field>
          <Field label="Vision projector (optional)" hint="Only for vision models like Gemma 4 E2B. Leave empty for text-only.">
            <select value={s.mmproj_path} onChange={(e) => up({ mmproj_path: e.target.value })} className="h-8.5 w-full rounded-lg border border-line bg-elev px-2 text-[13px]">
              <option value="">None</option>
              {mmprojs.map((m) => (
                <option key={m.path} value={m.path}>
                  {m.name}
                </option>
              ))}
            </select>
          </Field>

          <div className="grid grid-cols-2 gap-x-6 gap-y-3.5 sm:grid-cols-4">
            <Field label="Context">
              <Num value={s.ctx_size} step={1024} min={1024} onChange={(n) => up({ ctx_size: n })} />
            </Field>
            <Field label="GPU layers">
              <Num value={s.gpu_layers} min={0} onChange={(n) => up({ gpu_layers: n })} />
            </Field>
            <Field label="CPU threads">
              <Num value={s.threads} min={1} onChange={(n) => up({ threads: n })} />
            </Field>
            <Field label="Port">
              <Num value={s.port} min={1024} max={65535} onChange={(n) => up({ port: n })} />
            </Field>
          </div>
          <Field label="Extra arguments" hint="Passed to llama-server as-is, e.g. --flash-attn on --cache-type-k q8_0">
            <Input value={s.extra_args} onChange={(e) => up({ extra_args: e.target.value })} />
          </Field>
          <Row label="Start the model when Jackson opens">
            <Toggle checked={s.autostart_server} onChange={(v) => up({ autostart_server: v })} />
          </Row>
          <Field label="Server URL" hint="Used when connecting to a server you run yourself.">
            <Input value={s.server_url} onChange={(e) => up({ server_url: e.target.value })} />
          </Field>
          <Field label="API key (optional)">
            <Input type="password" value={s.api_key} onChange={(e) => up({ api_key: e.target.value })} />
          </Field>
          <div>
            <button className="text-[12.5px] text-accent" onClick={() => setShowLogs(!showLogs)}>
              {showLogs ? "Hide" : "Show"} server logs
            </button>
            {showLogs && (
              <pre ref={logRef} className="mt-2 h-64 overflow-auto rounded-lg border border-line bg-panel p-2.5 font-mono text-[11px] leading-relaxed text-muted">
                {logs.length ? logs.join("\n") : "No logs yet."}
              </pre>
            )}
          </div>
        </Section>}

        <Section title="Generation" desc={s.provider === "gemini" ? "Top-k, repeat penalty and seed only apply to local models." : undefined}>
          <div className="grid grid-cols-2 gap-x-6 gap-y-3.5 sm:grid-cols-3">
            <Field label="Temperature">
              <Num value={s.temperature} step={0.05} min={0} max={2} onChange={(n) => up({ temperature: n })} />
            </Field>
            <Field label="Top-p">
              <Num value={s.top_p} step={0.05} min={0} max={1} onChange={(n) => up({ top_p: n })} />
            </Field>
            <Field label="Top-k">
              <Num value={s.top_k} min={0} onChange={(n) => up({ top_k: n })} />
            </Field>
            <Field label="Repeat penalty">
              <Num value={s.repeat_penalty} step={0.01} min={1} max={2} onChange={(n) => up({ repeat_penalty: n })} />
            </Field>
            <Field label="Max reply tokens">
              <Num value={s.max_tokens} step={128} min={64} onChange={(n) => up({ max_tokens: n })} />
            </Field>
            <Field label="Seed (-1 random)">
              <Num value={s.seed} onChange={(n) => up({ seed: n })} />
            </Field>
          </div>
          <Row label="Thinking mode" hint="Slower, sometimes smarter. Works with Qwen3-style models.">
            <Toggle checked={s.thinking} onChange={(v) => up({ thinking: v })} />
          </Row>
        </Section>

        <Section title="About you">
          <Field label="Your name">
            <Input value={s.user_name} onChange={(e) => up({ user_name: e.target.value })} placeholder="What should Jackson call you?" />
          </Field>
          <Field label="Extra instructions" hint="Added to Jackson's system prompt. Keep it short; small models follow short instructions best.">
            <Textarea rows={3} value={s.system_prompt_extra} onChange={(e) => up({ system_prompt_extra: e.target.value })} placeholder="e.g. Reply in simple English. I live in Islamabad." />
          </Field>
          <Row label="Memory" hint="Let Jackson remember facts you share.">
            <Toggle checked={s.memory_enabled} onChange={(v) => up({ memory_enabled: v })} />
          </Row>
        </Section>

        <Section title="Files" desc="Jackson can only read files inside these folders. It never edits or deletes files.">
          <Textarea
            rows={4}
            value={s.allowed_folders.join("\n")}
            onChange={(e) => up({ allowed_folders: e.target.value.split("\n").map((x) => x.trim()).filter(Boolean) })}
            className="font-mono text-[12px]"
          />
        </Section>

        <Section title="Desktop">
          <Row label="Notifications" hint="Dot results and reminders.">
            <Toggle checked={s.notifications} onChange={(v) => up({ notifications: v })} />
          </Row>
          <Row label="Theme">
            <select value={s.theme} onChange={(e) => up({ theme: e.target.value as Settings["theme"] })} className="h-8 rounded-lg border border-line bg-elev px-2 text-[13px]">
              <option value="system">System</option>
              <option value="light">Light</option>
              <option value="dark">Dark</option>
            </select>
          </Row>
          <Field
            label="Quick-ask hotkey"
            hint={
              <>
                Works on X11. On GNOME Wayland, add a custom shortcut in Settings → Keyboard → Custom Shortcuts with the command{" "}
                <code className="rounded bg-panel px-1">jackson --quick</code> (or the full path to the binary).
              </>
            }
          >
            <Input value={s.hotkey} onChange={(e) => up({ hotkey: e.target.value })} className="w-48" />
          </Field>
          <Row label="Start Jackson when I log in" hint="Starts hidden in the tray so dots and reminders keep working.">
            <Toggle
              checked={autostart}
              onChange={async (v) => {
                try {
                  await api.setAutostart(v);
                  setAutostartState(v);
                } catch (e) {
                  setDataMsg({ ok: false, text: errMsg(e) });
                }
              }}
            />
          </Row>
        </Section>

        <Section title="Your data" desc="Everything lives in one local SQLite file. Back it up, move it to another computer, or erase it.">
          <div className="flex flex-wrap gap-2">
            <Button
              onClick={async () => {
                try {
                  const json = await api.exportAllData();
                  const day = new Date().toISOString().slice(0, 10);
                  const path = await saveTextFile(`jackson-backup-${day}.json`, json);
                  if (path) setDataMsg({ ok: true, text: `Saved to ${path}` });
                } catch (e) {
                  setDataMsg({ ok: false, text: errMsg(e) });
                }
              }}
            >
              Export everything
            </Button>
            <Button
              onClick={async () => {
                try {
                  const json = await openTextFile(["json"]);
                  if (!json) return;
                  const n = await api.importData(json);
                  setDataMsg({ ok: true, text: `Imported ${n} records. Restart Jackson to refresh every view.` });
                  useChat.getState().refreshConversations();
                } catch (e) {
                  setDataMsg({ ok: false, text: errMsg(e) });
                }
              }}
            >
              Import backup
            </Button>
          </div>
          <div className="rounded-xl border border-bad/30 p-3.5">
            <div className="text-[13px] font-medium text-bad">Delete all data</div>
            <div className="mt-0.5 text-[12px] text-muted">Removes every chat, memory, note, reminder, dot and setting. This cannot be undone.</div>
            <div className="mt-2.5 flex gap-2">
              <Input value={deleteText} onChange={(e) => setDeleteText(e.target.value)} placeholder="Type DELETE to confirm" className="w-56" />
              <Button
                variant="danger"
                disabled={deleteText !== "DELETE"}
                onClick={async () => {
                  try {
                    await api.deleteAllData(deleteText);
                    setDeleteText("");
                    window.location.reload();
                  } catch (e) {
                    setDataMsg({ ok: false, text: errMsg(e) });
                  }
                }}
              >
                Delete everything
              </Button>
            </div>
          </div>
          {dataMsg && <div className={cx("text-[12.5px]", dataMsg.ok ? "text-ok" : "text-bad")}>{dataMsg.text}</div>}
        </Section>
      </div>
    </div>
  );
}
