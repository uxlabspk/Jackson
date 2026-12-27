import { useEffect, useState } from "react";
import { ArrowRight, CheckCircle2, Loader2, Play, Zap } from "lucide-react";
import { api, errMsg, type Detected, type Settings } from "../lib/api";
import { useChat } from "../lib/store";
import { Button, Field, Input, cx } from "./ui";

type Step = 0 | 1 | 2 | 3;

/** First-launch wizard: name → model server → test reply → tips. */
export function Onboarding({ initial, onDone }: { initial: Settings; onDone: () => void }) {
  const [step, setStep] = useState<Step>(0);
  const [s, setS] = useState<Settings>(initial);
  const [detected, setDetected] = useState<Detected | null>(null);
  const [mode, setMode] = useState<"managed" | "external">("managed");
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);
  const [test, setTest] = useState<string | null>(null);
  const setServer = useChat((x) => x.setServer);

  useEffect(() => {
    api.serverDetect().then(setDetected).catch(() => {});
  }, []);

  const finish = async () => {
    await api.saveSettings({ ...s, onboarded: true });
    onDone();
  };

  const startServer = async () => {
    setBusy(true);
    setStatus(null);
    try {
      await api.saveSettings(s);
      await api.serverStart();
      for (let i = 0; i < 120; i++) {
        await new Promise((r) => setTimeout(r, 1000));
        const st = await api.serverStatus();
        setServer(st);
        if (st.healthy) {
          setStatus({ ok: true, text: "Model loaded." });
          setS(await api.getSettings());
          setStep(2);
          break;
        }
        if (!st.managed_running) {
          setStatus({ ok: false, text: "llama-server stopped while loading. Check Settings → Model server → logs." });
          break;
        }
        setStatus({ ok: true, text: `Loading model… ${i + 1}s` });
      }
    } catch (e) {
      setStatus({ ok: false, text: errMsg(e) });
    }
    setBusy(false);
  };

  const checkExternal = async () => {
    setBusy(true);
    setStatus(null);
    try {
      await api.saveSettings(s);
      const st = await api.serverStatus();
      setServer(st);
      if (st.healthy) setStep(2);
      else setStatus({ ok: false, text: st.error ?? "Server not reachable." });
    } catch (e) {
      setStatus({ ok: false, text: errMsg(e) });
    }
    setBusy(false);
  };

  const runTest = async () => {
    setBusy(true);
    setTest(null);
    setStatus(null);
    try {
      const r = await api.testInference();
      setTest(`“${r.reply}”: ${r.stats.tokens_per_second.toFixed(1)} tokens/s`);
    } catch (e) {
      setStatus({ ok: false, text: errMsg(e) });
    }
    setBusy(false);
  };

  const models = detected?.models.filter((m) => !m.is_mmproj) ?? [];

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/30 p-6 backdrop-blur-[2px]">
      <div role="dialog" aria-modal="true" aria-label="Set up Jackson" className="w-full max-w-lg rounded-2xl border border-line bg-bg p-7 shadow-2xl">
        <div className="mb-6 flex items-center gap-1.5">
          {[0, 1, 2, 3].map((i) => (
            <div key={i} className={cx("h-1 flex-1 rounded-full transition-colors", i <= step ? "bg-accent" : "bg-line")} />
          ))}
        </div>

        {step === 0 && (
          <div>
            <div className="mb-4 flex h-11 w-11 items-center justify-center rounded-full bg-fg text-[18px] font-bold text-bg">J</div>
            <h2 className="text-[20px] font-semibold tracking-tight">Hi, I'm Jackson.</h2>
            <p className="mt-1.5 text-[13.5px] leading-relaxed text-muted">
              Your private assistant. By default I run fully on this computer: no accounts, no cloud. I can chat, draw diagrams, keep notes and reminders, and run
              background “dots” that watch things for you.
            </p>
            <div className="mt-5">
              <Field label="What should I call you?">
                <Input autoFocus value={s.user_name} onChange={(e) => setS({ ...s, user_name: e.target.value })} placeholder="Your name (optional)" />
              </Field>
            </div>
          </div>
        )}

        {step === 1 && (
          <div>
            <h2 className="text-[18px] font-semibold tracking-tight">Connect a model</h2>
            <p className="mt-1 text-[13px] text-muted">I use llama.cpp. I found these on your computer.</p>
            <div className="mt-4 flex rounded-lg bg-panel p-0.5 text-[12.5px]">
              {(["managed", "external"] as const).map((m) => (
                <button
                  key={m}
                  onClick={() => setMode(m)}
                  className={cx("flex-1 rounded-md py-1.5", mode === m ? "bg-elev font-medium shadow-sm" : "text-muted")}
                >
                  {m === "managed" ? "Run it for me" : "I run llama-server myself"}
                </button>
              ))}
            </div>
            {mode === "managed" ? (
              <div className="mt-4 space-y-3.5">
                <Field label="llama-server">
                  <select
                    value={s.server_binary}
                    onChange={(e) => setS({ ...s, server_binary: e.target.value })}
                    className="h-8.5 w-full rounded-lg border border-line bg-elev px-2 text-[12.5px]"
                  >
                    <option value="">{detected?.binaries.length ? "Choose…" : "None found. Install llama.cpp first."}</option>
                    {detected?.binaries.map((b) => (
                      <option key={b} value={b}>
                        {b.replace(/^\/home\/[^/]+/, "~")}
                      </option>
                    ))}
                  </select>
                </Field>
                <Field label="Model" hint="Recommended: Qwen3.5-4B (smartest) or Gemma-4-E2B (fastest).">
                  <select
                    value={s.model_path}
                    onChange={(e) => setS({ ...s, model_path: e.target.value })}
                    className="h-8.5 w-full rounded-lg border border-line bg-elev px-2 text-[12.5px]"
                  >
                    <option value="">Choose…</option>
                    {models.map((m) => (
                      <option key={m.path} value={m.path}>
                        {m.name} ({(m.size_mb / 1024).toFixed(1)} GB)
                      </option>
                    ))}
                  </select>
                </Field>
              </div>
            ) : (
              <div className="mt-4">
                <Field label="Server URL">
                  <Input value={s.server_url} onChange={(e) => setS({ ...s, server_url: e.target.value })} />
                </Field>
              </div>
            )}
          </div>
        )}

        {step === 2 && (
          <div>
            <h2 className="text-[18px] font-semibold tracking-tight">Say hello</h2>
            <p className="mt-1 text-[13px] text-muted">Let's make sure the model answers.</p>
            <div className="mt-5 rounded-xl border border-line bg-panel p-4 text-[13.5px]">
              {test ? (
                <div className="flex items-start gap-2">
                  <CheckCircle2 size={16} className="mt-0.5 shrink-0 text-ok" />
                  <span>{test}</span>
                </div>
              ) : (
                <span className="text-muted">{busy ? "Thinking…" : "Press Test to get a reply."}</span>
              )}
            </div>
          </div>
        )}

        {step === 3 && (
          <div>
            <h2 className="text-[18px] font-semibold tracking-tight">You're all set{s.user_name ? `, ${s.user_name}` : ""}.</h2>
            <ul className="mt-4 space-y-2.5 text-[13px] text-muted">
              <li>
                <b className="text-fg">Ask for visuals.</b> Try “draw a flowchart of…” or “make an SVG icon of…”.
              </li>
              <li>
                <b className="text-fg">Dots</b> run on a schedule and report to your <b className="text-fg">Brief</b>.
              </li>
              <li>
                <b className="text-fg">Quick ask:</b> on GNOME, bind <code className="rounded bg-panel px-1">jackson --quick</code> to a key in Settings → Keyboard.
              </li>
              <li>
                <b className="text-fg">Shortcuts:</b> Ctrl+N new chat, Ctrl+B sidebar, Ctrl+, settings.
              </li>
            </ul>
          </div>
        )}

        {status && <div className={cx("mt-4 text-[12.5px]", status.ok ? "text-muted" : "text-bad")}>{status.text}</div>}

        <div className="mt-7 flex items-center justify-between">
          <button className="text-[12.5px] text-faint hover:text-fg" onClick={finish}>
            {step === 3 ? "" : "Skip setup"}
          </button>
          <div className="flex gap-2">
            {step === 0 && (
              <Button variant="primary" onClick={() => setStep(1)}>
                Continue <ArrowRight size={14} />
              </Button>
            )}
            {step === 1 &&
              (mode === "managed" ? (
                <Button variant="primary" onClick={startServer} disabled={busy || !s.server_binary || !s.model_path}>
                  {busy ? <Loader2 size={14} className="animate-spin" /> : <Play size={14} />} Start model
                </Button>
              ) : (
                <Button variant="primary" onClick={checkExternal} disabled={busy}>
                  {busy ? <Loader2 size={14} className="animate-spin" /> : null} Connect
                </Button>
              ))}
            {step === 2 && (
              <>
                <Button onClick={runTest} disabled={busy}>
                  {busy ? <Loader2 size={14} className="animate-spin" /> : <Zap size={14} />} Test
                </Button>
                <Button variant="primary" onClick={() => setStep(3)} disabled={!test}>
                  Continue <ArrowRight size={14} />
                </Button>
              </>
            )}
            {step === 3 && (
              <Button variant="primary" onClick={finish}>
                Start chatting
              </Button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
