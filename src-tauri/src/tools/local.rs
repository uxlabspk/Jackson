//! Tools backed by Jackson's own database plus local system info.

use crate::db::Db;
use crate::settings::Settings;
use anyhow::{anyhow, bail, Result};
use chrono::{Duration, Local, NaiveDateTime, TimeZone};

/// Relevance score: shared lowercase words (len >= 3) between query and text.
pub fn score(query: &str, text: &str) -> usize {
    let t = text.to_lowercase();
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .filter(|w| t.contains(w))
        .count()
}

pub fn recall(db: &Db, query: &str) -> Result<String> {
    let mems = db.list_memories()?;
    if mems.is_empty() {
        return Ok("No memories saved yet.".into());
    }
    let mut ranked: Vec<_> = mems.iter().map(|m| (score(query, &m.content), m)).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    let picked: Vec<_> = if query.trim().is_empty() || ranked[0].0 == 0 {
        ranked.into_iter().take(10).collect()
    } else {
        ranked.into_iter().filter(|(s, _)| *s > 0).take(10).collect()
    };
    Ok(picked
        .iter()
        .map(|(_, m)| format!("- [{}] {}", &m.id[..8], m.content))
        .collect::<Vec<_>>()
        .join("\n"))
}

pub fn remember(db: &Db, s: &Settings, fact: &str) -> Result<String> {
    if !s.memory_enabled {
        bail!("memory is disabled in settings");
    }
    let fact = fact.trim();
    if fact.is_empty() || fact.len() > 500 {
        bail!("fact must be 1-500 characters");
    }
    let existing = db.list_memories()?;
    if existing.iter().any(|m| m.content.eq_ignore_ascii_case(fact)) {
        return Ok("Already remembered.".into());
    }
    db.add_memory(fact, "fact")?;
    Ok(format!("Remembered: {fact}"))
}

pub fn forget(db: &Db, id: &str) -> Result<String> {
    let id = id.trim().trim_start_matches('[').trim_end_matches(']');
    let mems = db.list_memories()?;
    let m = mems
        .iter()
        .find(|m| m.id == id || m.id.starts_with(id) && id.len() >= 6)
        .ok_or_else(|| anyhow!("no memory with id {id}"))?;
    db.delete_memory(&m.id)?;
    Ok(format!("Forgot: {}", m.content))
}

pub fn create_note(db: &Db, title: &str, body: &str) -> Result<String> {
    if title.trim().is_empty() {
        bail!("title required");
    }
    let n = db.add_note(title, body)?;
    Ok(format!("Saved note '{}'.", n.title))
}

pub fn search_notes(db: &Db, query: &str) -> Result<String> {
    let notes = db.list_notes()?;
    if notes.is_empty() {
        return Ok("No notes yet.".into());
    }
    let mut ranked: Vec<_> = notes
        .iter()
        .map(|n| (score(query, &format!("{} {}", n.title, n.body)) * 2 + score(query, &n.title), n))
        .collect();
    if !query.trim().is_empty() {
        ranked.retain(|(s, _)| *s > 0);
        ranked.sort_by(|a, b| b.0.cmp(&a.0));
    }
    if ranked.is_empty() {
        return Ok(format!("No notes match '{query}'."));
    }
    Ok(ranked
        .iter()
        .take(6)
        .map(|(_, n)| {
            let body: String = n.body.chars().take(300).collect();
            format!("## {} ({})\n{body}", n.title, &n.updated_at[..10])
        })
        .collect::<Vec<_>>()
        .join("\n\n"))
}

/// Parse "YYYY-MM-DD HH:MM", "YYYY-MM-DDTHH:MM", "HH:MM" (today/tomorrow), or "in 30m/2h/1d".
pub fn parse_due(s: &str, now: chrono::DateTime<Local>) -> Result<chrono::DateTime<Local>> {
    let s = s.trim().to_lowercase();
    if let Some(rest) = s.strip_prefix("in ") {
        let rest = rest.trim().replace(' ', "");
        let (num, unit): (String, String) = rest.chars().partition(|c| c.is_ascii_digit());
        let n: i64 = num.parse().map_err(|_| anyhow!("bad relative time '{s}'"))?;
        let d = match unit.trim_end_matches('s') {
            "m" | "min" | "minute" => Duration::minutes(n),
            "h" | "hr" | "hour" => Duration::hours(n),
            "d" | "day" => Duration::days(n),
            "w" | "week" => Duration::weeks(n),
            _ => bail!("bad unit in '{s}'"),
        };
        return Ok(now + d);
    }
    for f in ["%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(&s, f) {
            return Local
                .from_local_datetime(&n)
                .earliest()
                .ok_or_else(|| anyhow!("invalid local time"));
        }
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d") {
        let n = d.and_hms_opt(9, 0, 0).unwrap();
        return Local.from_local_datetime(&n).earliest().ok_or_else(|| anyhow!("invalid local time"));
    }
    if let Ok(t) = chrono::NaiveTime::parse_from_str(&s, "%H:%M") {
        let mut dt = Local
            .from_local_datetime(&now.date_naive().and_time(t))
            .earliest()
            .ok_or_else(|| anyhow!("invalid local time"))?;
        if dt <= now {
            dt += Duration::days(1);
        }
        return Ok(dt);
    }
    bail!("could not understand due time '{s}'. Use 'YYYY-MM-DD HH:MM' or 'in 2h'")
}

pub fn add_reminder(db: &Db, text: &str, due: Option<&str>) -> Result<String> {
    let due_at = match due {
        Some(d) => Some(parse_due(d, Local::now())?),
        None => None,
    };
    let r = db.add_reminder(
        text,
        due_at.map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, false)),
    )?;
    Ok(match due_at {
        Some(d) => format!("Reminder set: '{}' at {}", r.text, d.format("%a %d %b %H:%M")),
        None => format!("Reminder added: '{}'", r.text),
    })
}

pub fn list_reminders(db: &Db) -> Result<String> {
    let rs = db.list_reminders(false)?;
    if rs.is_empty() {
        return Ok("No open reminders.".into());
    }
    Ok(rs
        .iter()
        .map(|r| {
            let due = r
                .due_at
                .as_deref()
                .and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok())
                .map(|d| d.with_timezone(&Local).format(" (due %a %d %b %H:%M)").to_string())
                .unwrap_or_default();
            format!("- {}{due}", r.text)
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

pub fn system_status() -> String {
    let mut out = vec![];
    if let Some(mi) = read("/proc/meminfo") {
        let get = |k: &str| {
            mi.lines()
                .find(|l| l.starts_with(k))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0)
        };
        let total = get("MemTotal:") / 1048576.0;
        let avail = get("MemAvailable:") / 1048576.0;
        out.push(format!("Memory: {:.1} GB used of {:.1} GB", total - avail, total));
    }
    if let Some(l) = read("/proc/loadavg") {
        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        out.push(format!(
            "CPU load (1/5/15 min): {} on {cpus} threads",
            l.split_whitespace().take(3).collect::<Vec<_>>().join(" ")
        ));
    }
    if let Some(u) = read("/proc/uptime") {
        if let Some(secs) = u.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()) {
            let s = secs as u64;
            out.push(format!("Uptime: {}h {}m", s / 3600, (s % 3600) / 60));
        }
    }
    if let Ok(rd) = std::fs::read_dir("/sys/class/power_supply") {
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if e.file_name().to_string_lossy().starts_with("BAT") {
                let cap = read(&format!("{}/capacity", p.display())).unwrap_or_default();
                let st = read(&format!("{}/status", p.display())).unwrap_or_default();
                out.push(format!("Battery: {cap}% ({st})"));
            }
        }
    }
    // Disk usage of home via `df` with fixed arguments (no model input reaches argv).
    if let Some(home) = dirs::home_dir() {
        if let Ok(o) = std::process::Command::new("df").arg("-h").arg("--output=used,size,pcent").arg(&home).output() {
            if let Some(line) = String::from_utf8_lossy(&o.stdout).lines().nth(1) {
                let p: Vec<_> = line.split_whitespace().collect();
                if p.len() == 3 {
                    out.push(format!("Disk (home): {} used of {} ({})", p[0], p[1], p[2]));
                }
            }
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn due_parsing() {
        let now = Local.with_ymd_and_hms(2026, 1, 10, 12, 0, 0).unwrap();
        assert_eq!(parse_due("in 30m", now).unwrap(), now + Duration::minutes(30));
        assert_eq!(parse_due("in 2 hours", now).unwrap(), now + Duration::hours(2));
        assert_eq!(parse_due("2026-01-11 08:15", now).unwrap().format("%d %H:%M").to_string(), "11 08:15");
        assert_eq!(parse_due("09:00", now).unwrap().format("%d").to_string(), "11");
        assert_eq!(parse_due("13:00", now).unwrap().format("%d").to_string(), "10");
        assert!(parse_due("someday", now).is_err());
    }

    #[test]
    fn memory_tools() {
        let db = Db::open_memory().unwrap();
        let s = Settings::default();
        remember(&db, &s, "User's name is Ali.").unwrap();
        remember(&db, &s, "User prefers tea over coffee.").unwrap();
        assert_eq!(remember(&db, &s, "user's name is ali.").unwrap(), "Already remembered.");
        let r = recall(&db, "what drink do I prefer, tea?").unwrap();
        assert!(r.contains("tea"));
        assert!(!r.contains("Ali"));
    }
}
