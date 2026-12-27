//! SQLite storage. One connection behind a mutex; all queries are short.

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Mutex;
pub use crate::attachments::Attachment;

const MIGRATIONS: &[&str] = &[
    // v1
    r#"
    CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE conversations (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, pinned INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
    CREATE TABLE messages (
        id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        role TEXT NOT NULL, content TEXT NOT NULL DEFAULT '', reasoning TEXT NOT NULL DEFAULT '',
        tool_calls TEXT, tool_call_id TEXT, name TEXT, stats TEXT, created_at TEXT NOT NULL);
    CREATE INDEX idx_messages_conv ON messages(conversation_id, created_at);
    CREATE TABLE memories (
        id TEXT PRIMARY KEY, content TEXT NOT NULL, kind TEXT NOT NULL DEFAULT 'fact',
        created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
    CREATE TABLE notes (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, body TEXT NOT NULL,
        created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
    CREATE TABLE reminders (
        id TEXT PRIMARY KEY, text TEXT NOT NULL, due_at TEXT, done INTEGER NOT NULL DEFAULT 0,
        notified INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
    CREATE TABLE dots (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, instruction TEXT NOT NULL, schedule TEXT NOT NULL,
        enabled INTEGER NOT NULL DEFAULT 1, builtin TEXT, last_run_at TEXT, next_run_at TEXT,
        created_at TEXT NOT NULL);
    CREATE TABLE dot_runs (
        id TEXT PRIMARY KEY, dot_id TEXT NOT NULL REFERENCES dots(id) ON DELETE CASCADE,
        started_at TEXT NOT NULL, finished_at TEXT, status TEXT NOT NULL, output TEXT NOT NULL DEFAULT '',
        read INTEGER NOT NULL DEFAULT 0);
    CREATE INDEX idx_dot_runs ON dot_runs(dot_id, started_at);
    "#,
    // v2: attachments
    r#"
    CREATE TABLE attachments (
        id TEXT PRIMARY KEY, conversation_id TEXT, message_id TEXT, name TEXT NOT NULL, kind TEXT NOT NULL,
        mime TEXT NOT NULL, size INTEGER NOT NULL, sha256 TEXT NOT NULL, path TEXT NOT NULL, pages INTEGER NOT NULL DEFAULT 0,
        chars INTEGER NOT NULL DEFAULT 0, preview TEXT NOT NULL DEFAULT '', text TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL);
    CREATE INDEX idx_att_msg ON attachments(message_id);
    CREATE INDEX idx_att_conv ON attachments(conversation_id);
    "#,
];

pub fn now() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn data_dir() -> PathBuf {
    // Unit tests never touch the real data dir.
    #[cfg(test)]
    return std::env::temp_dir().join(format!("jackson-test-{}", std::process::id()));
    // JACKSON_DATA_DIR lets integration tests (and portable installs) use another location.
    #[allow(unreachable_code)]
    if let Ok(d) = std::env::var("JACKSON_DATA_DIR") {
        return PathBuf::from(d);
    }
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("jackson")
}

pub struct Db {
    conn: Mutex<Connection>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub pinned: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Message {
    pub id: String,
    pub conversation_id: String,
    pub role: String,
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Option<Value>,
    pub tool_call_id: Option<String>,
    pub name: Option<String>,
    pub stats: Option<Value>,
    pub created_at: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Memory {
    pub id: String,
    pub content: String,
    pub kind: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Reminder {
    pub id: String,
    pub text: String,
    pub due_at: Option<String>,
    pub done: bool,
    pub notified: bool,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Dot {
    pub id: String,
    pub title: String,
    pub instruction: String,
    pub schedule: String,
    pub enabled: bool,
    pub builtin: Option<String>,
    pub last_run_at: Option<String>,
    pub next_run_at: Option<String>,
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DotRun {
    pub id: String,
    pub dot_id: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub status: String,
    pub output: String,
    pub read: bool,
}

fn json_opt(s: Option<String>) -> Option<Value> {
    s.and_then(|s| serde_json::from_str(&s).ok())
}

impl Db {
    pub fn open(path: &PathBuf) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).context("create data dir")?;
        }
        let conn = Connection::open(path).context("open sqlite")?;
        Self::init(conn)
    }

    pub fn open_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=3000;")?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate() {
            let v = (i + 1) as i64;
            if v > version {
                conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {v}; COMMIT;"))
                    .with_context(|| format!("migration v{v}"))?;
            }
        }
        let db = Db { conn: Mutex::new(conn) };
        db.seed()?;
        Ok(db)
    }

    fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn seed(&self) -> Result<()> {
        let c = self.c();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM dots WHERE builtin='brief'", [], |r| r.get(0))?;
        if n == 0 {
            c.execute(
                "INSERT INTO dots (id,title,instruction,schedule,enabled,builtin,created_at) VALUES (?1,?2,?3,?4,1,'brief',?5)",
                params![
                    new_id(),
                    "Daily brief",
                    "Write my short morning brief: today's date, reminders due, what my other dots found, and anything worth my attention.",
                    "daily@08:00",
                    now()
                ],
            )?;
        }
        Ok(())
    }

    // ---------- settings ----------
    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .c()
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.c().execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---------- conversations ----------
    pub fn list_conversations(&self) -> Result<Vec<Conversation>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT id,title,pinned,created_at,updated_at FROM conversations ORDER BY pinned DESC, updated_at DESC LIMIT 500",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Conversation {
                id: r.get(0)?,
                title: r.get(1)?,
                pinned: r.get::<_, i64>(2)? != 0,
                created_at: r.get(3)?,
                updated_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn create_conversation(&self, title: &str) -> Result<Conversation> {
        let t = now();
        let conv = Conversation {
            id: new_id(),
            title: title.to_string(),
            pinned: false,
            created_at: t.clone(),
            updated_at: t,
        };
        self.c().execute(
            "INSERT INTO conversations(id,title,pinned,created_at,updated_at) VALUES(?1,?2,0,?3,?4)",
            params![conv.id, conv.title, conv.created_at, conv.updated_at],
        )?;
        Ok(conv)
    }

    pub fn conversation_exists(&self, id: &str) -> Result<bool> {
        let n: i64 = self.c().query_row("SELECT COUNT(*) FROM conversations WHERE id=?1", [id], |r| r.get(0))?;
        Ok(n > 0)
    }

    pub fn rename_conversation(&self, id: &str, title: &str) -> Result<()> {
        self.c().execute("UPDATE conversations SET title=?2 WHERE id=?1", params![id, title])?;
        Ok(())
    }

    pub fn pin_conversation(&self, id: &str, pinned: bool) -> Result<()> {
        self.c().execute("UPDATE conversations SET pinned=?2 WHERE id=?1", params![id, pinned as i64])?;
        Ok(())
    }

    pub fn touch_conversation(&self, id: &str) -> Result<()> {
        self.c().execute("UPDATE conversations SET updated_at=?2 WHERE id=?1", params![id, now()])?;
        Ok(())
    }

    pub fn delete_conversation(&self, id: &str) -> Result<()> {
        self.c().execute("DELETE FROM conversations WHERE id=?1", [id])?;
        self.cleanup_orphan_attachments()?;
        Ok(())
    }

    // ---------- messages ----------
    pub fn insert_message(&self, m: &Message) -> Result<()> {
        self.c().execute(
            "INSERT INTO messages(id,conversation_id,role,content,reasoning,tool_calls,tool_call_id,name,stats,created_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                m.id,
                m.conversation_id,
                m.role,
                m.content,
                m.reasoning,
                m.tool_calls.as_ref().map(|v| v.to_string()),
                m.tool_call_id,
                m.name,
                m.stats.as_ref().map(|v| v.to_string()),
                m.created_at
            ],
        )?;
        Ok(())
    }

    pub fn get_messages(&self, conversation_id: &str) -> Result<Vec<Message>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT id,conversation_id,role,content,reasoning,tool_calls,tool_call_id,name,stats,created_at
             FROM messages WHERE conversation_id=?1 ORDER BY created_at, rowid",
        )?;
        let rows = st.query_map([conversation_id], |r| {
            Ok(Message {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                role: r.get(2)?,
                content: r.get(3)?,
                reasoning: r.get(4)?,
                tool_calls: json_opt(r.get(5)?),
                tool_call_id: r.get(6)?,
                name: r.get(7)?,
                stats: json_opt(r.get(8)?),
                created_at: r.get(9)?,
                attachments: vec![],
            })
        })?;
        let mut msgs: Vec<Message> = rows.collect::<Result<_, _>>()?;
        drop(st);
        drop(c);
        let atts = self.conversation_attachments(conversation_id)?;
        if !atts.is_empty() {
            for m in msgs.iter_mut() {
                m.attachments = atts.iter().filter(|a| a.message_id.as_deref() == Some(&m.id)).cloned().collect();
            }
        }
        Ok(msgs)
    }

    /// Delete a message and everything after it in the same conversation (used by regenerate/edit).
    pub fn truncate_from(&self, conversation_id: &str, message_id: &str) -> Result<()> {
        let c = self.c();
        let rowid: Option<i64> = c
            .query_row(
                "SELECT rowid FROM messages WHERE id=?1 AND conversation_id=?2",
                params![message_id, conversation_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(rowid) = rowid {
            c.execute(
                "DELETE FROM messages WHERE conversation_id=?1 AND rowid>=?2",
                params![conversation_id, rowid],
            )?;
        }
        drop(c);
        self.cleanup_orphan_attachments()?;
        Ok(())
    }

    // ---------- attachments ----------
    fn row_att(r: &rusqlite::Row) -> rusqlite::Result<Attachment> {
        Ok(Attachment {
            id: r.get(0)?,
            conversation_id: r.get(1)?,
            message_id: r.get(2)?,
            name: r.get(3)?,
            kind: r.get(4)?,
            mime: r.get(5)?,
            size: r.get(6)?,
            sha256: r.get(7)?,
            path: r.get(8)?,
            pages: r.get(9)?,
            chars: r.get(10)?,
            preview: r.get(11)?,
            created_at: r.get(12)?,
        })
    }

    const ATT_COLS: &'static str =
        "id,conversation_id,message_id,name,kind,mime,size,sha256,path,pages,chars,preview,created_at";

    pub fn insert_attachment(&self, a: &Attachment, text: &str) -> Result<()> {
        self.c().execute(
            "INSERT INTO attachments(id,conversation_id,message_id,name,kind,mime,size,sha256,path,pages,chars,preview,text,created_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![a.id, a.conversation_id, a.message_id, a.name, a.kind, a.mime, a.size, a.sha256, a.path, a.pages, a.chars, a.preview, text, a.created_at],
        )?;
        Ok(())
    }

    pub fn get_attachment(&self, id: &str) -> Result<Option<Attachment>> {
        Ok(self
            .c()
            .query_row(&format!("SELECT {} FROM attachments WHERE id=?1", Self::ATT_COLS), [id], Self::row_att)
            .optional()?)
    }

    pub fn attachment_text(&self, id: &str) -> Result<String> {
        Ok(self.c().query_row("SELECT text FROM attachments WHERE id=?1", [id], |r| r.get(0))?)
    }

    pub fn conversation_attachments(&self, conversation_id: &str) -> Result<Vec<Attachment>> {
        let c = self.c();
        let mut st = c.prepare(&format!(
            "SELECT {} FROM attachments WHERE conversation_id=?1 ORDER BY created_at, rowid",
            Self::ATT_COLS
        ))?;
        let rows = st.query_map([conversation_id], Self::row_att)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Attach staged (unlinked) attachments to a sent message.
    pub fn link_attachments(&self, ids: &[String], conversation_id: &str, message_id: &str) -> Result<usize> {
        let c = self.c();
        let mut n = 0;
        for id in ids {
            n += c.execute(
                "UPDATE attachments SET conversation_id=?2, message_id=?3 WHERE id=?1 AND message_id IS NULL",
                params![id, conversation_id, message_id],
            )?;
        }
        Ok(n)
    }

    /// Remove a staged attachment (not yet sent) and its file.
    pub fn delete_staged_attachment(&self, id: &str) -> Result<()> {
        if let Some(a) = self.get_attachment(id)? {
            if a.message_id.is_none() {
                self.c().execute("DELETE FROM attachments WHERE id=?1", [id])?;
                let _ = std::fs::remove_file(&a.path);
            }
        }
        Ok(())
    }

    /// Delete attachments whose message or conversation no longer exists, and stale staged ones (>1 day).
    pub fn cleanup_orphan_attachments(&self) -> Result<usize> {
        let paths: Vec<String> = {
            let c = self.c();
            let cutoff = (chrono::Local::now() - chrono::Duration::days(1)).to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
            let mut st = c.prepare(
                "SELECT path FROM attachments WHERE (message_id IS NOT NULL AND message_id NOT IN (SELECT id FROM messages))
                 OR (message_id IS NULL AND created_at < ?1)",
            )?;
            let v = st.query_map([&cutoff], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
            c.execute(
                "DELETE FROM attachments WHERE (message_id IS NOT NULL AND message_id NOT IN (SELECT id FROM messages))
                 OR (message_id IS NULL AND created_at < ?1)",
                [&cutoff],
            )?;
            v
        };
        for p in &paths {
            let _ = std::fs::remove_file(p);
        }
        Ok(paths.len())
    }

    // ---------- memories ----------
    pub fn list_memories(&self) -> Result<Vec<Memory>> {
        let c = self.c();
        let mut st = c.prepare("SELECT id,content,kind,created_at,updated_at FROM memories ORDER BY updated_at DESC")?;
        let rows = st.query_map([], |r| {
            Ok(Memory {
                id: r.get(0)?,
                content: r.get(1)?,
                kind: r.get(2)?,
                created_at: r.get(3)?,
                updated_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn add_memory(&self, content: &str, kind: &str) -> Result<Memory> {
        let t = now();
        let m = Memory {
            id: new_id(),
            content: content.trim().to_string(),
            kind: kind.to_string(),
            created_at: t.clone(),
            updated_at: t,
        };
        self.c().execute(
            "INSERT INTO memories(id,content,kind,created_at,updated_at) VALUES(?1,?2,?3,?4,?5)",
            params![m.id, m.content, m.kind, m.created_at, m.updated_at],
        )?;
        Ok(m)
    }

    pub fn update_memory(&self, id: &str, content: &str) -> Result<()> {
        self.c().execute(
            "UPDATE memories SET content=?2, updated_at=?3 WHERE id=?1",
            params![id, content.trim(), now()],
        )?;
        Ok(())
    }

    pub fn delete_memory(&self, id: &str) -> Result<bool> {
        Ok(self.c().execute("DELETE FROM memories WHERE id=?1", [id])? > 0)
    }

    // ---------- notes ----------
    pub fn list_notes(&self) -> Result<Vec<Note>> {
        let c = self.c();
        let mut st = c.prepare("SELECT id,title,body,created_at,updated_at FROM notes ORDER BY updated_at DESC LIMIT 1000")?;
        let rows = st.query_map([], |r| {
            Ok(Note {
                id: r.get(0)?,
                title: r.get(1)?,
                body: r.get(2)?,
                created_at: r.get(3)?,
                updated_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn add_note(&self, title: &str, body: &str) -> Result<Note> {
        let t = now();
        let n = Note {
            id: new_id(),
            title: title.trim().to_string(),
            body: body.to_string(),
            created_at: t.clone(),
            updated_at: t,
        };
        self.c().execute(
            "INSERT INTO notes(id,title,body,created_at,updated_at) VALUES(?1,?2,?3,?4,?5)",
            params![n.id, n.title, n.body, n.created_at, n.updated_at],
        )?;
        Ok(n)
    }

    pub fn delete_note(&self, id: &str) -> Result<()> {
        self.c().execute("DELETE FROM notes WHERE id=?1", [id])?;
        Ok(())
    }

    // ---------- reminders ----------
    pub fn list_reminders(&self, include_done: bool) -> Result<Vec<Reminder>> {
        let c = self.c();
        let sql = if include_done {
            "SELECT id,text,due_at,done,notified,created_at FROM reminders ORDER BY done, due_at IS NULL, due_at LIMIT 500"
        } else {
            "SELECT id,text,due_at,done,notified,created_at FROM reminders WHERE done=0 ORDER BY due_at IS NULL, due_at LIMIT 500"
        };
        let mut st = c.prepare(sql)?;
        let rows = st.query_map([], |r| {
            Ok(Reminder {
                id: r.get(0)?,
                text: r.get(1)?,
                due_at: r.get(2)?,
                done: r.get::<_, i64>(3)? != 0,
                notified: r.get::<_, i64>(4)? != 0,
                created_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn add_reminder(&self, text: &str, due_at: Option<String>) -> Result<Reminder> {
        let r = Reminder {
            id: new_id(),
            text: text.trim().to_string(),
            due_at,
            done: false,
            notified: false,
            created_at: now(),
        };
        self.c().execute(
            "INSERT INTO reminders(id,text,due_at,done,notified,created_at) VALUES(?1,?2,?3,0,0,?4)",
            params![r.id, r.text, r.due_at, r.created_at],
        )?;
        Ok(r)
    }

    pub fn set_reminder_done(&self, id: &str, done: bool) -> Result<()> {
        self.c().execute("UPDATE reminders SET done=?2 WHERE id=?1", params![id, done as i64])?;
        Ok(())
    }

    pub fn mark_reminder_notified(&self, id: &str) -> Result<()> {
        self.c().execute("UPDATE reminders SET notified=1 WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn delete_reminder(&self, id: &str) -> Result<()> {
        self.c().execute("DELETE FROM reminders WHERE id=?1", [id])?;
        Ok(())
    }

    // ---------- dots ----------
    fn row_dot(r: &rusqlite::Row) -> rusqlite::Result<Dot> {
        Ok(Dot {
            id: r.get(0)?,
            title: r.get(1)?,
            instruction: r.get(2)?,
            schedule: r.get(3)?,
            enabled: r.get::<_, i64>(4)? != 0,
            builtin: r.get(5)?,
            last_run_at: r.get(6)?,
            next_run_at: r.get(7)?,
            created_at: r.get(8)?,
        })
    }

    pub fn list_dots(&self) -> Result<Vec<Dot>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT id,title,instruction,schedule,enabled,builtin,last_run_at,next_run_at,created_at
             FROM dots ORDER BY builtin IS NULL, created_at",
        )?;
        let rows = st.query_map([], Self::row_dot)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn get_dot(&self, id: &str) -> Result<Option<Dot>> {
        Ok(self
            .c()
            .query_row(
                "SELECT id,title,instruction,schedule,enabled,builtin,last_run_at,next_run_at,created_at FROM dots WHERE id=?1",
                [id],
                Self::row_dot,
            )
            .optional()?)
    }

    pub fn upsert_dot(&self, d: &Dot) -> Result<()> {
        self.c().execute(
            "INSERT INTO dots(id,title,instruction,schedule,enabled,builtin,last_run_at,next_run_at,created_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET title=excluded.title, instruction=excluded.instruction,
               schedule=excluded.schedule, enabled=excluded.enabled, next_run_at=excluded.next_run_at",
            params![
                d.id,
                d.title,
                d.instruction,
                d.schedule,
                d.enabled as i64,
                d.builtin,
                d.last_run_at,
                d.next_run_at,
                d.created_at
            ],
        )?;
        Ok(())
    }

    pub fn set_dot_times(&self, id: &str, last_run_at: Option<&str>, next_run_at: Option<&str>) -> Result<()> {
        self.c().execute(
            "UPDATE dots SET last_run_at=COALESCE(?2,last_run_at), next_run_at=?3 WHERE id=?1",
            params![id, last_run_at, next_run_at],
        )?;
        Ok(())
    }

    pub fn delete_dot(&self, id: &str) -> Result<()> {
        self.c().execute("DELETE FROM dots WHERE id=?1 AND builtin IS NULL", [id])?;
        Ok(())
    }

    pub fn insert_dot_run(&self, r: &DotRun) -> Result<()> {
        self.c().execute(
            "INSERT INTO dot_runs(id,dot_id,started_at,finished_at,status,output,read) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![r.id, r.dot_id, r.started_at, r.finished_at, r.status, r.output, r.read as i64],
        )?;
        Ok(())
    }

    pub fn finish_dot_run(&self, id: &str, status: &str, output: &str) -> Result<()> {
        self.c().execute(
            "UPDATE dot_runs SET finished_at=?2, status=?3, output=?4 WHERE id=?1",
            params![id, now(), status, output],
        )?;
        Ok(())
    }

    pub fn list_dot_runs(&self, dot_id: Option<&str>, limit: i64) -> Result<Vec<DotRun>> {
        let c = self.c();
        let map = |r: &rusqlite::Row| {
            Ok(DotRun {
                id: r.get(0)?,
                dot_id: r.get(1)?,
                started_at: r.get(2)?,
                finished_at: r.get(3)?,
                status: r.get(4)?,
                output: r.get(5)?,
                read: r.get::<_, i64>(6)? != 0,
            })
        };
        let base = "SELECT id,dot_id,started_at,finished_at,status,output,read FROM dot_runs";
        let rows: Vec<DotRun> = match dot_id {
            Some(d) => {
                let mut st = c.prepare(&format!("{base} WHERE dot_id=?1 ORDER BY started_at DESC LIMIT ?2"))?;
                let v = st.query_map(params![d, limit], map)?.collect::<Result<_, _>>()?;
                v
            }
            None => {
                let mut st = c.prepare(&format!("{base} ORDER BY started_at DESC LIMIT ?1"))?;
                let v = st.query_map(params![limit], map)?.collect::<Result<_, _>>()?;
                v
            }
        };
        Ok(rows)
    }

    pub fn mark_runs_read(&self, dot_id: Option<&str>) -> Result<()> {
        match dot_id {
            Some(d) => self.c().execute("UPDATE dot_runs SET read=1 WHERE dot_id=?1", [d])?,
            None => self.c().execute("UPDATE dot_runs SET read=1", [])?,
        };
        Ok(())
    }

    /// Latest successful output of every non-brief dot since `since` (RFC3339).
    pub fn latest_dot_outputs_since(&self, since: &str) -> Result<Vec<(String, String, String)>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT d.title, r.output, r.started_at FROM dot_runs r JOIN dots d ON d.id=r.dot_id
             WHERE d.builtin IS NULL AND r.status='ok' AND r.started_at>=?1
             AND r.started_at=(SELECT MAX(started_at) FROM dot_runs WHERE dot_id=r.dot_id AND status='ok')
             ORDER BY r.started_at DESC",
        )?;
        let rows = st.query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// Tables included in export/import, in foreign-key-safe order.
/// (Attachments are excluded: their files live on disk; exports carry text-only conversations.)
pub const DATA_TABLES: &[&str] = &["settings", "conversations", "messages", "memories", "notes", "reminders", "dots", "dot_runs"];

impl Db {
    fn columns(c: &Connection, table: &str) -> Result<Vec<String>> {
        let mut st = c.prepare(&format!("PRAGMA table_info({table})"))?;
        let cols = st.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<Vec<_>, _>>()?;
        Ok(cols)
    }

    /// Dump every data table as JSON: { "version": 1, "tables": { name: [rows] } }.
    pub fn export_all(&self) -> Result<Value> {
        let c = self.c();
        let mut tables = serde_json::Map::new();
        for t in DATA_TABLES {
            let cols = Self::columns(&c, t)?;
            let mut st = c.prepare(&format!("SELECT * FROM {t}"))?;
            let rows = st
                .query_map([], |r| {
                    let mut o = serde_json::Map::new();
                    for (i, col) in cols.iter().enumerate() {
                        let v: rusqlite::types::Value = r.get(i)?;
                        let j = match v {
                            rusqlite::types::Value::Null => Value::Null,
                            rusqlite::types::Value::Integer(n) => Value::from(n),
                            rusqlite::types::Value::Real(f) => Value::from(f),
                            rusqlite::types::Value::Text(s) => Value::from(s),
                            rusqlite::types::Value::Blob(_) => Value::Null,
                        };
                        o.insert(col.clone(), j);
                    }
                    Ok(Value::Object(o))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            tables.insert(t.to_string(), Value::Array(rows));
        }
        Ok(serde_json::json!({ "app": "jackson", "version": 1, "exported_at": now(), "tables": tables }))
    }

    /// Merge an export into this database (rows with the same id are replaced). Returns rows imported.
    pub fn import_all(&self, data: &Value) -> Result<usize> {
        if data.get("app").and_then(|a| a.as_str()) != Some("jackson") {
            anyhow::bail!("not a Jackson export file");
        }
        let tables = data.get("tables").and_then(|t| t.as_object()).context("missing tables")?;
        let mut c = self.c();
        let tx = c.transaction()?;
        // The built-in brief is unique: let the imported one replace ours.
        let imports_brief = tables
            .get("dots")
            .and_then(|d| d.as_array())
            .map(|rows| rows.iter().any(|r| r.get("builtin").and_then(|b| b.as_str()) == Some("brief")))
            .unwrap_or(false);
        if imports_brief {
            tx.execute("DELETE FROM dots WHERE builtin='brief'", [])?;
        }
        let mut n = 0;
        for t in DATA_TABLES {
            let Some(rows) = tables.get(*t).and_then(|r| r.as_array()) else { continue };
            let cols = Self::columns(&tx, t)?;
            for row in rows {
                let Some(obj) = row.as_object() else { continue };
                // Only known columns: never interpolate untrusted names into SQL.
                let keys: Vec<&String> = cols.iter().filter(|c| obj.contains_key(*c)).collect();
                if keys.is_empty() {
                    continue;
                }
                let sql = format!(
                    "INSERT OR REPLACE INTO {t} ({}) VALUES ({})",
                    keys.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(","),
                    (1..=keys.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",")
                );
                let vals: Vec<rusqlite::types::Value> = keys
                    .iter()
                    .map(|k| match &obj[*k] {
                        Value::Null => rusqlite::types::Value::Null,
                        Value::Bool(b) => rusqlite::types::Value::Integer(*b as i64),
                        Value::Number(x) => x
                            .as_i64()
                            .map(rusqlite::types::Value::Integer)
                            .unwrap_or_else(|| rusqlite::types::Value::Real(x.as_f64().unwrap_or(0.0))),
                        Value::String(s) => rusqlite::types::Value::Text(s.clone()),
                        other => rusqlite::types::Value::Text(other.to_string()),
                    })
                    .collect();
                tx.execute(&sql, rusqlite::params_from_iter(vals))?;
                n += 1;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// Erase all user data (keeps schema) and re-seed the built-in brief.
    pub fn delete_all(&self) -> Result<()> {
        // Remove only the attachment files this database knows about.
        let paths: Vec<String> = {
            let c = self.c();
            let mut st = c.prepare("SELECT path FROM attachments")?;
            let v = st.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
            v
        };
        for p in &paths {
            let _ = std::fs::remove_file(p);
        }
        {
            let c = self.c();
            for t in DATA_TABLES.iter().rev() {
                c.execute(&format!("DELETE FROM {t}"), [])?;
            }
            c.execute("DELETE FROM attachments", [])?;
        }
        self.seed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_import_roundtrip() {
        let a = Db::open_memory().unwrap();
        let c = a.create_conversation("x").unwrap();
        a.insert_message(&Message { id: new_id(), conversation_id: c.id.clone(), role: "user".into(), content: "hi".into(), created_at: now(), ..Default::default() }).unwrap();
        a.add_memory("likes tea", "fact").unwrap();
        a.set_setting("settings", "{}").unwrap();
        let dump = a.export_all().unwrap();
        let b = Db::open_memory().unwrap();
        b.delete_all().unwrap();
        let n = b.import_all(&dump).unwrap();
        assert!(n >= 4);
        assert_eq!(b.get_messages(&c.id).unwrap()[0].content, "hi");
        assert_eq!(b.list_memories().unwrap().len(), 1);
        assert_eq!(b.list_dots().unwrap().len(), 1);
        assert!(b.import_all(&serde_json::json!({"app": "other"})).is_err());
        b.delete_all().unwrap();
        assert!(b.list_conversations().unwrap().is_empty());
        assert_eq!(b.list_dots().unwrap().len(), 1, "brief re-seeded");
    }

    #[test]
    fn migrations_and_seed() {
        let db = Db::open_memory().unwrap();
        let dots = db.list_dots().unwrap();
        assert_eq!(dots.len(), 1);
        assert_eq!(dots[0].builtin.as_deref(), Some("brief"));
    }

    #[test]
    fn conversation_roundtrip_and_truncate() {
        let db = Db::open_memory().unwrap();
        let c = db.create_conversation("hi").unwrap();
        let mut ids = vec![];
        for i in 0..3 {
            let m = Message {
                id: new_id(),
                conversation_id: c.id.clone(),
                role: "user".into(),
                content: format!("m{i}"),
                created_at: now(),
                ..Default::default()
            };
            ids.push(m.id.clone());
            db.insert_message(&m).unwrap();
        }
        assert_eq!(db.get_messages(&c.id).unwrap().len(), 3);
        db.truncate_from(&c.id, &ids[1]).unwrap();
        let left = db.get_messages(&c.id).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].content, "m0");
        db.delete_conversation(&c.id).unwrap();
        assert!(db.get_messages(&c.id).unwrap().is_empty());
    }
}
