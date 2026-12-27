import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Loader2, RefreshCw, Sun } from "lucide-react";
import { api, errMsg, type Dot, type DotRun, type Reminder } from "../lib/api";
import { ago, clock } from "../lib/time";
import { Markdown } from "../components/Markdown";
import { Button, Empty, PageHeader, cx } from "../components/ui";
import { useChat } from "../lib/store";

export default function BriefPage() {
  const [dots, setDots] = useState<Dot[]>([]);
  const [runs, setRuns] = useState<DotRun[]>([]);
  const [reminders, setReminders] = useState<Reminder[]>([]);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const setPage = useChat((s) => s.setPage);

  const load = async () => {
    const [d, r, rem] = await Promise.all([api.listDots(), api.listDotRuns(undefined, 60), api.listReminders()]);
    setDots(d);
    setRuns(r);
    setReminders(rem.filter((x) => !x.done));
  };

  useEffect(() => {
    load().then(() => api.markRunsRead());
    const un = listen("dots://changed", load);
    const un2 = listen("reminders://due", load);
    return () => {
      un.then((f) => f());
      un2.then((f) => f());
    };
  }, []);

  const briefDot = dots.find((d) => d.builtin === "brief");
  const brief = runs.find((r) => r.dot_id === briefDot?.id && r.status !== "running");
  const briefRunning = runs.some((r) => r.dot_id === briefDot?.id && r.status === "running");
  const titleOf = (id: string) => dots.find((d) => d.id === id)?.title ?? "Dot";

  // latest run per non-brief dot
  const seen = new Set<string>();
  const updates = runs.filter((r) => {
    if (r.dot_id === briefDot?.id || r.status === "running" || seen.has(r.dot_id)) return false;
    seen.add(r.dot_id);
    return true;
  });

  const generate = async () => {
    if (!briefDot) return;
    setBusy(true);
    setErr(null);
    try {
      await api.runDotNow(briefDot.id);
    } catch (e) {
      setErr(errMsg(e));
    }
    setBusy(false);
    load();
  };

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-3xl px-8 py-8">
        <PageHeader
          title="Brief"
          subtitle={brief ? `Written ${ago(brief.started_at)}` : "Your daily summary from Jackson."}
          actions={
            <Button onClick={generate} disabled={busy || briefRunning}>
              {busy || briefRunning ? <Loader2 size={14} className="animate-spin" /> : <RefreshCw size={14} />}
              {brief ? "Refresh" : "Write my brief"}
            </Button>
          }
        />
        {err && <div className="mb-4 text-[12.5px] text-bad">{err}</div>}

        {brief ? (
          <div className={cx("rounded-2xl border border-line bg-elev px-6 py-5", brief.status === "error" && "border-bad/40")}>
            {brief.status === "error" ? <div className="text-[13px] text-bad">{brief.output}</div> : <Markdown text={brief.output} />}
          </div>
        ) : (
          <Empty icon={<Sun size={28} />} title="No brief yet">
            Jackson writes one every morning at 08:00 (change it in Dots). Press “Write my brief” to make one now.
          </Empty>
        )}

        {reminders.length > 0 && (
          <section className="mt-9">
            <h2 className="mb-2 text-[13px] font-semibold text-muted">Reminders</h2>
            <div className="divide-y divide-line rounded-xl border border-line bg-elev">
              {reminders.slice(0, 8).map((r) => (
                <label key={r.id} className="flex cursor-pointer items-center gap-3 px-4 py-2.5 text-[13px]">
                  <input
                    type="checkbox"
                    className="accent-[var(--accent)]"
                    onChange={async () => {
                      await api.setReminderDone(r.id, true);
                      load();
                    }}
                  />
                  <span className="flex-1">{r.text}</span>
                  {r.due_at && <span className="text-[12px] text-faint">{clock(r.due_at)}</span>}
                </label>
              ))}
            </div>
          </section>
        )}

        <section className="mt-9">
          <div className="mb-2 flex items-center justify-between">
            <h2 className="text-[13px] font-semibold text-muted">Latest from your dots</h2>
            <button className="text-[12.5px] text-accent" onClick={() => setPage("dots")}>
              Manage dots →
            </button>
          </div>
          {updates.length === 0 ? (
            <div className="text-[13px] text-faint">Nothing yet. Add a dot to have Jackson watch something for you.</div>
          ) : (
            <div className="space-y-3">
              {updates.map((r) => (
                <div key={r.id} className="rounded-xl border border-line bg-elev px-5 py-4">
                  <div className="mb-1.5 flex items-center gap-2 text-[12px]">
                    {!r.read && <span className="h-1.5 w-1.5 rounded-full bg-accent" />}
                    <span className="font-medium">{titleOf(r.dot_id)}</span>
                    <span className="text-faint">{ago(r.started_at)}</span>
                  </div>
                  {r.status === "error" ? <div className="text-[13px] text-bad">{r.output}</div> : <Markdown text={r.output} />}
                </div>
              ))}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
