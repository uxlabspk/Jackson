import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { CircleDot, Pencil, Play, Plus, Trash2, Loader2 } from "lucide-react";
import { api, errMsg, type Dot, type DotRun } from "../lib/api";
import { ago, clock, until } from "../lib/time";
import { Markdown } from "../components/Markdown";
import { Button, Empty, Field, IconButton, Input, PageHeader, Textarea, Toggle, cx } from "../components/ui";

type Kind = "manual" | "every" | "daily" | "weekdays" | "weekly";
const DAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

interface SchedForm {
  kind: Kind;
  n: number;
  unit: "m" | "h";
  time: string;
  day: string;
}

function parseSchedule(s: string): SchedForm {
  const f: SchedForm = { kind: "daily", n: 2, unit: "h", time: "08:00", day: "mon" };
  if (s === "manual") return { ...f, kind: "manual" };
  let m = /^every:(\d+)([mhd])$/.exec(s);
  if (m) return { ...f, kind: "every", n: m[2] === "d" ? Number(m[1]) * 24 : Number(m[1]), unit: m[2] === "m" ? "m" : "h" };
  m = /^(daily|weekdays)@(\d\d:\d\d)$/.exec(s);
  if (m) return { ...f, kind: m[1] as Kind, time: m[2] };
  m = /^weekly:(\w+)@(\d\d:\d\d)$/.exec(s);
  if (m) return { ...f, kind: "weekly", day: m[1], time: m[2] };
  return f;
}

function buildSchedule(f: SchedForm): string {
  switch (f.kind) {
    case "manual":
      return "manual";
    case "every":
      return `every:${Math.max(f.unit === "m" ? 5 : 1, f.n)}${f.unit}`;
    case "daily":
      return `daily@${f.time}`;
    case "weekdays":
      return `weekdays@${f.time}`;
    case "weekly":
      return `weekly:${f.day}@${f.time}`;
  }
}

export function describeSchedule(s: string): string {
  const f = parseSchedule(s);
  switch (f.kind) {
    case "manual":
      return "Manual only";
    case "every":
      return `Every ${f.n}${f.unit === "m" ? " min" : f.n === 1 ? " hour" : " hours"}`;
    case "daily":
      return `Daily at ${f.time}`;
    case "weekdays":
      return `Weekdays at ${f.time}`;
    case "weekly":
      return `${f.day[0].toUpperCase() + f.day.slice(1)}days at ${f.time}`;
  }
}

const TEMPLATES: { title: string; instruction: string; schedule: string }[] = [
  {
    title: "Tech headlines",
    instruction: "Read the RSS feed https://hnrss.org/frontpage and list the 5 most interesting headlines with one line each.",
    schedule: "daily@07:30",
  },
  {
    title: "Computer health",
    instruction: "Check system status. Report only if memory use is above 85%, disk is above 90% full, or battery is below 20%. Otherwise reply: Nothing new.",
    schedule: "every:2h",
  },
  {
    title: "Downloads watch",
    instruction: "List ~/Downloads and point out large files (over 500 MB) or installers I might want to clean up.",
    schedule: "weekly:fri@17:00",
  },
];

const blank = (): Dot => ({
  id: "",
  title: "",
  instruction: "",
  schedule: "daily@08:00",
  enabled: true,
  builtin: null,
  last_run_at: null,
  next_run_at: null,
  created_at: "",
});

function DotEditor({ initial, onClose, onSaved }: { initial: Dot; onClose: () => void; onSaved: () => void }) {
  const [d, setD] = useState<Dot>(initial);
  const [templates, setTemplates] = useState(TEMPLATES);
  useEffect(() => {
    api
      .listPlugins()
      .then((ps) => setTemplates([...TEMPLATES, ...ps.filter((p) => p.enabled).flatMap((p) => p.dots)]))
      .catch(() => {});
  }, []);
  const [sf, setSf] = useState<SchedForm>(parseSchedule(initial.schedule));
  const [err, setErr] = useState<string | null>(null);
  const save = async () => {
    try {
      await api.saveDot({ ...d, schedule: buildSchedule(sf) });
      onSaved();
      onClose();
    } catch (e) {
      setErr(errMsg(e));
    }
  };
  return (
    <div className="rounded-2xl border border-line bg-elev p-5">
      {!initial.id && (
        <div className="mb-4 flex flex-wrap gap-1.5">
          {templates.map((t) => (
            <button
              key={t.title}
              onClick={() => {
                setD({ ...d, title: t.title, instruction: t.instruction });
                setSf(parseSchedule(t.schedule));
              }}
              className="rounded-full border border-line px-2.5 py-1 text-[12px] text-muted hover:border-accent/50 hover:text-fg"
            >
              {t.title}
            </button>
          ))}
        </div>
      )}
      <div className="space-y-3.5">
        <Field label="Name">
          <Input value={d.title} onChange={(e) => setD({ ...d, title: e.target.value })} placeholder="e.g. Morning news" disabled={!!d.builtin} />
        </Field>
        <Field label="What should Jackson do?" hint="Dots can read files, feeds, web pages, notes and reminders. They never change anything.">
          <Textarea
            rows={3}
            value={d.instruction}
            onChange={(e) => setD({ ...d, instruction: e.target.value })}
            placeholder="e.g. Read https://example.com/feed.xml and summarize new posts."
          />
        </Field>
        <Field label="When">
          <div className="flex flex-wrap items-center gap-2">
            <select
              value={sf.kind}
              onChange={(e) => setSf({ ...sf, kind: e.target.value as Kind })}
              className="h-8.5 rounded-lg border border-line bg-elev px-2 text-[13px]"
            >
              <option value="daily">Every day</option>
              <option value="weekdays">Weekdays</option>
              <option value="weekly">Once a week</option>
              <option value="every">Repeat every…</option>
              <option value="manual">Only when I run it</option>
            </select>
            {sf.kind === "weekly" && (
              <select value={sf.day} onChange={(e) => setSf({ ...sf, day: e.target.value })} className="h-8.5 rounded-lg border border-line bg-elev px-2 text-[13px]">
                {DAYS.map((x) => (
                  <option key={x} value={x}>
                    {x[0].toUpperCase() + x.slice(1)}
                  </option>
                ))}
              </select>
            )}
            {["daily", "weekdays", "weekly"].includes(sf.kind) && (
              <input type="time" value={sf.time} onChange={(e) => setSf({ ...sf, time: e.target.value })} className="h-8.5 rounded-lg border border-line bg-elev px-2 text-[13px]" />
            )}
            {sf.kind === "every" && (
              <>
                <Input type="number" min={1} value={sf.n} onChange={(e) => setSf({ ...sf, n: Number(e.target.value) })} className="w-20" />
                <select value={sf.unit} onChange={(e) => setSf({ ...sf, unit: e.target.value as "m" | "h" })} className="h-8.5 rounded-lg border border-line bg-elev px-2 text-[13px]">
                  <option value="m">minutes</option>
                  <option value="h">hours</option>
                </select>
              </>
            )}
          </div>
        </Field>
      </div>
      {err && <div className="mt-3 text-[12.5px] text-bad">{err}</div>}
      <div className="mt-5 flex justify-end gap-2">
        <Button variant="ghost" onClick={onClose}>
          Cancel
        </Button>
        <Button variant="primary" onClick={save}>
          {initial.id ? "Save" : "Create dot"}
        </Button>
      </div>
    </div>
  );
}

export default function DotsPage() {
  const [dots, setDots] = useState<Dot[]>([]);
  const [runs, setRuns] = useState<DotRun[]>([]);
  const [editing, setEditing] = useState<Dot | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [running, setRunning] = useState<Set<string>>(new Set());
  const [confirmDel, setConfirmDel] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const load = async () => {
    const [d, r] = await Promise.all([api.listDots(), api.listDotRuns(undefined, 100)]);
    setDots(d);
    setRuns(r);
    setRunning(new Set(r.filter((x) => x.status === "running").map((x) => x.dot_id)));
  };

  useEffect(() => {
    load();
    const un = listen("dots://changed", load);
    return () => {
      un.then((f) => f());
    };
  }, []);

  const runNow = async (d: Dot) => {
    setErr(null);
    setRunning((s) => new Set(s).add(d.id));
    setSelected(d.id);
    try {
      await api.runDotNow(d.id);
    } catch (e) {
      setErr(errMsg(e));
    }
    load();
  };

  const toggle = async (d: Dot, enabled: boolean) => {
    await api.saveDot({ ...d, enabled });
    load();
  };

  const sel = dots.find((d) => d.id === selected);
  const selRuns = runs.filter((r) => r.dot_id === selected);

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-4xl px-8 py-8">
        <PageHeader
          title="Dots"
          subtitle="Standing tasks Jackson runs on its own and reports back on."
          actions={
            !editing && (
              <Button variant="primary" onClick={() => setEditing(blank())}>
                <Plus size={15} /> New dot
              </Button>
            )
          }
        />
        {editing && (
          <div className="mb-6">
            <DotEditor initial={editing} onClose={() => setEditing(null)} onSaved={load} />
          </div>
        )}
        {err && <div className="mb-3 text-[12.5px] text-bad">{err}</div>}

        {dots.length === 0 ? (
          <Empty icon={<CircleDot size={28} />} title="No dots yet">
            Create one to have Jackson watch feeds, folders or your system for you.
          </Empty>
        ) : (
          <div className="divide-y divide-line overflow-hidden rounded-2xl border border-line bg-elev">
            {dots.map((d) => {
              const last = runs.find((r) => r.dot_id === d.id);
              const isRunning = running.has(d.id);
              return (
                <div key={d.id} className={cx("flex items-center gap-4 px-4 py-3.5", selected === d.id && "bg-panel/60")}>
                  <button className="min-w-0 flex-1 text-left" onClick={() => setSelected(selected === d.id ? null : d.id)}>
                    <div className="flex items-center gap-2">
                      <span className={cx("h-2 w-2 rounded-full", !d.enabled ? "bg-line" : last?.status === "error" ? "bg-bad" : "bg-ok")} />
                      <span className="font-medium">{d.title}</span>
                      {d.builtin && <span className="rounded bg-panel px-1.5 text-[11px] text-muted">built-in</span>}
                    </div>
                    <div className="mt-0.5 truncate pl-4 text-[12.5px] text-muted">{d.instruction}</div>
                    <div className="mt-1 pl-4 text-[11.5px] text-faint">
                      {describeSchedule(d.schedule)}
                      {d.enabled && d.next_run_at && <> · next {until(d.next_run_at)}</>}
                      {d.last_run_at && <> · last ran {ago(d.last_run_at)}</>}
                    </div>
                  </button>
                  <div className="flex items-center gap-1">
                    <IconButton label="Run now" onClick={() => runNow(d)} disabled={isRunning}>
                      {isRunning ? <Loader2 size={14} className="animate-spin" /> : <Play size={14} />}
                    </IconButton>
                    <IconButton label="Edit" onClick={() => setEditing(d)}>
                      <Pencil size={13} />
                    </IconButton>
                    {!d.builtin &&
                      (confirmDel === d.id ? (
                        <button
                          className="rounded px-2 py-1 text-[12px] text-bad hover:bg-bad/10"
                          onClick={async () => {
                            await api.deleteDot(d.id);
                            setConfirmDel(null);
                            load();
                          }}
                        >
                          Confirm
                        </button>
                      ) : (
                        <IconButton label="Delete" onClick={() => setConfirmDel(d.id)}>
                          <Trash2 size={13} />
                        </IconButton>
                      ))}
                    <div className="ml-2">
                      <Toggle checked={d.enabled} onChange={(v) => toggle(d, v)} label={`Enable ${d.title}`} />
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )}

        {sel && (
          <div className="mt-8">
            <h2 className="mb-3 text-[14px] font-semibold">{sel.title}: history</h2>
            {selRuns.length === 0 && <div className="text-[13px] text-muted">No runs yet. Press ▶ to run it now.</div>}
            <div className="space-y-3">
              {selRuns.map((r) => (
                <div key={r.id} className="rounded-xl border border-line bg-elev p-4">
                  <div className="mb-2 flex items-center gap-2 text-[11.5px] text-faint">
                    <span className={cx("font-medium", r.status === "error" ? "text-bad" : r.status === "running" ? "text-warn" : "text-ok")}>
                      {r.status}
                    </span>
                    <span>{clock(r.started_at)}</span>
                  </div>
                  {r.status === "running" ? (
                    <div className="text-[13px] text-muted">Working…</div>
                  ) : (
                    <Markdown text={r.output} />
                  )}
                </div>
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
