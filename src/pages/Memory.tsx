import { useEffect, useState } from "react";
import { Brain, Check, NotebookPen, Pencil, Plus, Trash2, BellRing } from "lucide-react";
import { api, errMsg, type Memory, type Note, type Reminder } from "../lib/api";
import { clock } from "../lib/time";
import { Markdown } from "../components/Markdown";
import { Button, Empty, IconButton, Input, PageHeader, cx } from "../components/ui";

type Tab = "memory" | "notes" | "reminders";

function MemoryTab() {
  const [items, setItems] = useState<Memory[]>([]);
  const [draft, setDraft] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const [editText, setEditText] = useState("");
  const load = () => api.listMemories().then(setItems);
  useEffect(() => {
    load();
  }, []);
  return (
    <div>
      <form
        className="mb-4 flex gap-2"
        onSubmit={async (e) => {
          e.preventDefault();
          if (!draft.trim()) return;
          await api.addMemory(draft);
          setDraft("");
          load();
        }}
      >
        <Input value={draft} onChange={(e) => setDraft(e.target.value)} placeholder="Add something Jackson should know, e.g. “I work as a data analyst.”" />
        <Button variant="primary" type="submit">
          <Plus size={14} /> Add
        </Button>
      </form>
      {items.length === 0 ? (
        <Empty icon={<Brain size={28} />} title="Nothing remembered yet">
          Jackson saves lasting facts you share in chat. You can see, edit and delete everything here.
        </Empty>
      ) : (
        <div className="divide-y divide-line rounded-xl border border-line bg-elev">
          {items.map((m) => (
            <div key={m.id} className="group flex items-center gap-3 px-4 py-2.5 text-[13px]">
              {editing === m.id ? (
                <>
                  <Input value={editText} onChange={(e) => setEditText(e.target.value)} autoFocus />
                  <IconButton
                    label="Save"
                    onClick={async () => {
                      await api.updateMemory(m.id, editText);
                      setEditing(null);
                      load();
                    }}
                  >
                    <Check size={14} />
                  </IconButton>
                </>
              ) : (
                <>
                  <span className="flex-1">{m.content}</span>
                  <span className="text-[11.5px] text-faint">{clock(m.updated_at)}</span>
                  <div className="flex opacity-0 group-hover:opacity-100">
                    <IconButton
                      label="Edit"
                      onClick={() => {
                        setEditing(m.id);
                        setEditText(m.content);
                      }}
                    >
                      <Pencil size={13} />
                    </IconButton>
                    <IconButton
                      label="Delete"
                      onClick={async () => {
                        await api.deleteMemory(m.id);
                        load();
                      }}
                    >
                      <Trash2 size={13} />
                    </IconButton>
                  </div>
                </>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function NotesTab() {
  const [notes, setNotes] = useState<Note[]>([]);
  const [open, setOpen] = useState<string | null>(null);
  const load = () => api.listNotes().then(setNotes);
  useEffect(() => {
    load();
  }, []);
  if (notes.length === 0)
    return (
      <Empty icon={<NotebookPen size={28} />} title="No notes yet">
        Ask Jackson to “note down…” in chat and it will appear here.
      </Empty>
    );
  return (
    <div className="space-y-2">
      {notes.map((n) => (
        <div key={n.id} className="group rounded-xl border border-line bg-elev">
          <div className="flex items-center gap-3 px-4 py-2.5">
            <button className="flex-1 text-left text-[13px] font-medium" onClick={() => setOpen(open === n.id ? null : n.id)}>
              {n.title}
            </button>
            <span className="text-[11.5px] text-faint">{clock(n.updated_at)}</span>
            <IconButton
              label="Delete note"
              className="opacity-0 group-hover:opacity-100"
              onClick={async () => {
                await api.deleteNote(n.id);
                load();
              }}
            >
              <Trash2 size={13} />
            </IconButton>
          </div>
          {open === n.id && (
            <div className="border-t border-line px-4 py-3">
              <Markdown text={n.body || "_(empty)_"} />
            </div>
          )}
        </div>
      ))}
    </div>
  );
}

function RemindersTab() {
  const [items, setItems] = useState<Reminder[]>([]);
  const [text, setText] = useState("");
  const [due, setDue] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const load = () => api.listReminders().then(setItems);
  useEffect(() => {
    load();
  }, []);
  return (
    <div>
      <form
        className="mb-1 flex gap-2"
        onSubmit={async (e) => {
          e.preventDefault();
          if (!text.trim()) return;
          try {
            await api.addReminder(text, due ? due.replace("T", " ") : undefined);
            setText("");
            setDue("");
            setErr(null);
            load();
          } catch (e2) {
            setErr(errMsg(e2));
          }
        }}
      >
        <Input value={text} onChange={(e) => setText(e.target.value)} placeholder="Remind me to…" />
        <input type="datetime-local" value={due} onChange={(e) => setDue(e.target.value)} className="h-8.5 rounded-lg border border-line bg-elev px-2 text-[13px]" />
        <Button variant="primary" type="submit">
          <Plus size={14} /> Add
        </Button>
      </form>
      {err && <div className="mb-2 text-[12.5px] text-bad">{err}</div>}
      <div className="mt-3">
        {items.length === 0 ? (
          <Empty icon={<BellRing size={28} />} title="No reminders">
            You'll get a desktop notification when one is due.
          </Empty>
        ) : (
          <div className="divide-y divide-line rounded-xl border border-line bg-elev">
            {items.map((r) => (
              <div key={r.id} className="group flex items-center gap-3 px-4 py-2.5 text-[13px]">
                <input
                  type="checkbox"
                  checked={r.done}
                  className="accent-[var(--accent)]"
                  onChange={async (e) => {
                    await api.setReminderDone(r.id, e.target.checked);
                    load();
                  }}
                />
                <span className={cx("flex-1", r.done && "text-faint line-through")}>{r.text}</span>
                {r.due_at && <span className="text-[11.5px] text-faint">{clock(r.due_at)}</span>}
                <IconButton
                  label="Delete"
                  className="opacity-0 group-hover:opacity-100"
                  onClick={async () => {
                    await api.deleteReminder(r.id);
                    load();
                  }}
                >
                  <Trash2 size={13} />
                </IconButton>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

export default function MemoryPage() {
  const [tab, setTab] = useState<Tab>("memory");
  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-3xl px-8 py-8">
        <PageHeader title="Memory & notes" subtitle="Stored on this computer. If you use Gemini, relevant items are sent to Google with your chats." />
        <div className="mb-5 flex gap-1 border-b border-line">
          {(
            [
              ["memory", "Memory"],
              ["notes", "Notes"],
              ["reminders", "Reminders"],
            ] as [Tab, string][]
          ).map(([t, label]) => (
            <button
              key={t}
              onClick={() => setTab(t)}
              className={cx("-mb-px border-b-2 px-3 pb-2 text-[13px]", tab === t ? "border-accent font-medium text-fg" : "border-transparent text-muted hover:text-fg")}
            >
              {label}
            </button>
          ))}
        </div>
        {tab === "memory" && <MemoryTab />}
        {tab === "notes" && <NotesTab />}
        {tab === "reminders" && <RemindersTab />}
      </div>
    </div>
  );
}
