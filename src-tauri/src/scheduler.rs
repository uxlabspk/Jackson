//! Dots: scheduled background tasks + reminder notifications.

use crate::agent::{self, LoopEvent};
use crate::db::{self, Dot, DotRun};
use crate::prompts;
use crate::settings::Settings;
use crate::tools;
use crate::AppState;
use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Datelike, Duration, Local, NaiveTime, TimeZone, Weekday};
use serde_json::json;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;

fn parse_hm(s: &str) -> Result<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").map_err(|_| anyhow!("bad time '{s}', use HH:MM"))
}

fn parse_weekday(s: &str) -> Result<Weekday> {
    s.trim().parse::<Weekday>().map_err(|_| anyhow!("bad weekday '{s}'"))
}

fn at(day: chrono::NaiveDate, t: NaiveTime) -> Option<DateTime<Local>> {
    Local.from_local_datetime(&day.and_time(t)).earliest()
}

/// Schedules: `manual`, `every:30m|2h|1d`, `daily@08:00`, `weekdays@09:00`, `weekly:mon@09:00`.
pub fn next_run(schedule: &str, after: DateTime<Local>) -> Result<Option<DateTime<Local>>> {
    let s = schedule.trim().to_lowercase();
    if s == "manual" || s.is_empty() {
        return Ok(None);
    }
    if let Some(iv) = s.strip_prefix("every:") {
        let (num, unit): (String, String) = iv.chars().partition(|c| c.is_ascii_digit());
        let n: i64 = num.parse().map_err(|_| anyhow!("bad interval '{iv}'"))?;
        let d = match unit.as_str() {
            "m" => Duration::minutes(n),
            "h" => Duration::hours(n),
            "d" => Duration::days(n),
            _ => bail!("bad interval unit in '{iv}' (use m, h or d)"),
        };
        if d < Duration::minutes(5) {
            bail!("interval must be at least 5 minutes");
        }
        return Ok(Some(after + d));
    }
    let (kind, time) = s.split_once('@').ok_or_else(|| anyhow!("unknown schedule '{schedule}'"))?;
    let t = parse_hm(time)?;
    let today = after.date_naive();
    let matches = |d: chrono::NaiveDate| -> Result<bool> {
        Ok(match kind {
            "daily" => true,
            "weekdays" => d.weekday().number_from_monday() <= 5,
            k if k.starts_with("weekly:") => d.weekday() == parse_weekday(&k[7..])?,
            _ => bail!("unknown schedule '{schedule}'"),
        })
    };
    for i in 0..8 {
        let d = today + Duration::days(i);
        if matches(d)? {
            if let Some(dt) = at(d, t) {
                if dt > after {
                    return Ok(Some(dt));
                }
            }
        }
    }
    Ok(None)
}

fn fmt(dt: DateTime<Local>) -> String {
    dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

fn parse_ts(s: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Local))
}

fn plain_preview(md: &str, n: usize) -> String {
    let s: String = md
        .lines()
        .map(|l| l.trim().trim_start_matches(['#', '-', '*', '>', ' ']).replace("**", ""))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    s.chars().take(n).collect()
}

pub fn notify(app: &AppHandle, s: &Settings, title: &str, body: &str) {
    if !s.notifications {
        return;
    }
    let _ = app.notification().builder().title(title).body(body).show();
}

async fn build_brief(state: &AppState, s: &Settings, cancel: Arc<AtomicBool>) -> Result<String> {
    let since = fmt(Local::now() - Duration::hours(26));
    let mut ctx = String::new();
    let now = Local::now();
    let reminders = state.db.list_reminders(false)?;
    let due_today: Vec<_> = reminders
        .iter()
        .filter(|r| {
            r.due_at
                .as_deref()
                .and_then(parse_ts)
                .map(|d| d.date_naive() <= now.date_naive())
                .unwrap_or(true)
        })
        .take(10)
        .collect();
    ctx.push_str("Reminders (due today or undated):\n");
    if due_today.is_empty() {
        ctx.push_str("- none\n");
    }
    for r in due_today {
        let when = r.due_at.as_deref().and_then(parse_ts).map(|d| d.format(" at %H:%M").to_string()).unwrap_or_default();
        ctx.push_str(&format!("- {}{when}\n", r.text));
    }
    ctx.push_str("\nBackground task results:\n");
    let outs = state.db.latest_dot_outputs_since(&since)?;
    if outs.is_empty() {
        ctx.push_str("- none\n");
    }
    for (title, output, _) in outs {
        ctx.push_str(&format!("### {title}\n{}\n", tools::truncate(&output, 700)));
    }
    let mems = agent::relevant_memories(&state.db, s, "goals interests work plans");
    if !mems.is_empty() {
        ctx.push_str("\nAbout the user:\n");
        for m in mems {
            ctx.push_str(&format!("- {m}\n"));
        }
    }
    let messages = vec![
        json!({"role": "system", "content": prompts::brief_system(s)}),
        json!({"role": "user", "content": format!("Context:\n{ctx}\nWrite the brief now.")}),
    ];
    let comp = crate::llm::chat_stream(&state.http, s, &messages, &[], Some(500), cancel, |_| {}).await?;
    let (content, _) = agent::split_think(&comp.content, &comp.reasoning);
    Ok(content)
}

/// Run one dot now. Runs are serialized so the local model is never overloaded.
pub async fn run_dot(state: Arc<AppState>, app: AppHandle, dot: Dot) -> Result<DotRun> {
    let _guard = state.dot_lock.lock().await;
    let s = Settings::load(&state.db);
    let run = DotRun {
        id: db::new_id(),
        dot_id: dot.id.clone(),
        started_at: db::now(),
        finished_at: None,
        status: "running".into(),
        output: String::new(),
        read: false,
    };
    state.db.insert_dot_run(&run)?;
    let _ = app.emit("dots://changed", json!({"dot_id": dot.id, "status": "running"}));

    let cancel = Arc::new(AtomicBool::new(false));
    let result: Result<String> = if dot.builtin.as_deref() == Some("brief") {
        build_brief(&state, &s, cancel).await
    } else {
        let mut offered = tools::specs(tools::select(&dot.instruction, true, agent::MAX_TOOLS_OFFERED));
        if offered.is_empty() {
            offered = tools::specs(tools::select("time", true, 1));
        }
        // MCP tools only from servers the user allowed in background tasks (no approval possible here).
        let plugins = crate::plugins::load_all(&s.plugins_disabled);
        let cfgs = crate::effective_mcp_configs(&s, &plugins);
        offered.extend(agent::select_mcp(&dot.instruction, &state.mcp.all_tools().await, &cfgs, true));
        let messages = vec![
            json!({"role": "system", "content": prompts::dot_system(&s)}),
            json!({"role": "user", "content": format!("Task: {}", dot.instruction)}),
        ];
        let mut sink = |_: LoopEvent<'_>| {};
        let ext = agent::AgentExt { conversation_id: None, mcp: Some(&state.mcp), ..Default::default() };
        agent::agent_loop(&state.db, &state.http, &s, messages, offered, true, &ext, cancel, &mut sink)
            .await
            .map(|o| o.content)
    };

    let now = Local::now();
    let next = next_run(&dot.schedule, now).ok().flatten().map(fmt);
    state.db.set_dot_times(&dot.id, Some(&fmt(now)), next.as_deref())?;
    let (status, output) = match result {
        Ok(o) if !o.trim().is_empty() => ("ok", o),
        Ok(_) => ("ok", "Nothing new.".to_string()),
        Err(e) => ("error", format!("{e}")),
    };
    state.db.finish_dot_run(&run.id, status, &output)?;
    let quiet = status == "ok" && output.trim().trim_end_matches('.').eq_ignore_ascii_case("nothing new");
    if !quiet {
        let title = if status == "ok" { dot.title.clone() } else { format!("{} failed", dot.title) };
        notify(&app, &s, &title, &plain_preview(&output, 200));
    }
    let _ = app.emit("dots://changed", json!({"dot_id": dot.id, "status": status}));
    Ok(DotRun { finished_at: Some(db::now()), status: status.into(), output, ..run })
}

async fn tick(state: &Arc<AppState>, app: &AppHandle) -> Result<()> {
    let now = Local::now();
    for dot in state.db.list_dots()? {
        if !dot.enabled {
            continue;
        }
        let next = dot.next_run_at.as_deref().and_then(parse_ts);
        match next {
            None => {
                if let Ok(Some(n)) = next_run(&dot.schedule, now) {
                    state.db.set_dot_times(&dot.id, None, Some(&fmt(n)))?;
                }
            }
            Some(n) if n <= now => {
                // If the server is down, retry in 10 minutes instead of recording a failure.
                let s = Settings::load(&state.db);
                if crate::llm::health(&state.http, &s).await.is_err() {
                    state.db.set_dot_times(&dot.id, None, Some(&fmt(now + Duration::minutes(10))))?;
                    continue;
                }
                if let Err(e) = run_dot(state.clone(), app.clone(), dot.clone()).await {
                    eprintln!("dot {} failed: {e}", dot.title);
                }
            }
            _ => {}
        }
    }
    let s = Settings::load(&state.db);
    for r in state.db.list_reminders(false)? {
        if r.notified {
            continue;
        }
        if let Some(due) = r.due_at.as_deref().and_then(parse_ts) {
            if due <= now {
                notify(app, &s, "Reminder", &r.text);
                state.db.mark_reminder_notified(&r.id)?;
                let _ = app.emit("reminders://due", json!({"id": r.id, "text": r.text}));
            }
        }
    }
    Ok(())
}

pub fn spawn(state: Arc<AppState>, app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        // Give the UI and a managed server a moment to come up.
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        let mut iv = tokio::time::interval(std::time::Duration::from_secs(30));
        loop {
            iv.tick().await;
            if let Err(e) = tick(&state, &app).await {
                eprintln!("scheduler tick error: {e}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schedules() {
        // Saturday 10 Jan 2026 12:00
        let now = Local.with_ymd_and_hms(2026, 1, 10, 12, 0, 0).unwrap();
        assert_eq!(next_run("manual", now).unwrap(), None);
        assert_eq!(next_run("every:90m", now).unwrap(), Some(now + Duration::minutes(90)));
        assert!(next_run("every:1m", now).is_err());
        let d = next_run("daily@08:00", now).unwrap().unwrap();
        assert_eq!(d.format("%d %H:%M").to_string(), "11 08:00");
        let d = next_run("daily@13:30", now).unwrap().unwrap();
        assert_eq!(d.format("%d %H:%M").to_string(), "10 13:30");
        let d = next_run("weekdays@09:00", now).unwrap().unwrap();
        assert_eq!(d.format("%a %d").to_string(), "Mon 12");
        let d = next_run("weekly:wed@07:15", now).unwrap().unwrap();
        assert_eq!(d.format("%a %d %H:%M").to_string(), "Wed 14 07:15");
        assert!(next_run("hourly", now).is_err());
        assert!(next_run("daily@25:00", now).is_err());
    }
}
