//! Skills: Claude-compatible `SKILL.md` folders with YAML-ish frontmatter.
//!
//! ```text
//! ---
//! name: email-writer
//! description: Write clear, friendly emails. Use when the user asks to draft or reply to an email.
//! triggers: email, reply, draft, inbox        (Jackson extension, optional)
//! tools: create_note                          (Jackson extension, optional: always offer these tools)
//! ---
//! Instructions in Markdown…
//! ```
//! At most one skill is injected per turn (small-model friendly).

use crate::db;
use crate::tools::local::score;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_BODY_CHARS: usize = 2400;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Skill {
    /// Unique id: folder name, or `plugin:folder` for plugin skills.
    pub id: String,
    pub name: String,
    pub description: String,
    pub triggers: Vec<String>,
    pub tools: Vec<String>,
    pub body: String,
    /// "user" or the plugin name.
    pub source: String,
    pub path: String,
    pub enabled: bool,
}

pub fn dir() -> PathBuf {
    db::data_dir().join("skills")
}

fn list_field(v: &str) -> Vec<String> {
    v.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Parse a SKILL.md file's text.
pub fn parse(id: &str, text: &str) -> Result<Skill> {
    let text = text.trim_start_matches('\u{feff}');
    let mut sk = Skill { id: id.to_string(), name: id.to_string(), enabled: true, ..Default::default() };
    let body = if let Some(rest) = text.strip_prefix("---") {
        let end = rest.find("\n---").context("frontmatter is not closed with ---")?;
        let fm = &rest[..end];
        let mut last_key = String::new();
        for line in fm.lines() {
            if line.trim().is_empty() {
                continue;
            }
            // YAML list continuation: "  - item"
            if let Some(item) = line.trim().strip_prefix("- ") {
                match last_key.as_str() {
                    "triggers" => sk.triggers.push(item.trim().to_string()),
                    "tools" | "allowed-tools" => sk.tools.push(item.trim().to_string()),
                    _ => {}
                }
                continue;
            }
            let Some((k, v)) = line.split_once(':') else { continue };
            let k = k.trim().to_lowercase();
            let v = v.trim().trim_matches('"').trim_matches('\'');
            last_key = k.clone();
            match k.as_str() {
                "name" => sk.name = v.to_string(),
                "description" => sk.description = v.to_string(),
                "triggers" | "keywords" => sk.triggers.extend(list_field(v)),
                "tools" | "allowed-tools" => sk.tools.extend(list_field(v)),
                _ => {}
            }
        }
        rest[end + 4..].trim_start_matches(['-', '\n', '\r']).to_string()
    } else {
        text.to_string()
    };
    sk.body = body.trim().to_string();
    if sk.description.trim().is_empty() {
        bail!("skill '{id}' needs a description in its frontmatter");
    }
    Ok(sk)
}

pub fn render(sk: &Skill) -> String {
    let mut s = format!("---\nname: {}\ndescription: {}\n", sk.name.trim(), sk.description.trim().replace('\n', " "));
    if !sk.triggers.is_empty() {
        s.push_str(&format!("triggers: {}\n", sk.triggers.join(", ")));
    }
    if !sk.tools.is_empty() {
        s.push_str(&format!("tools: {}\n", sk.tools.join(", ")));
    }
    s.push_str("---\n\n");
    s.push_str(sk.body.trim());
    s.push('\n');
    s
}

/// Load all skills in `root` (each subfolder with a SKILL.md).
pub fn load_dir(root: &Path, source: &str, id_prefix: &str) -> Vec<Skill> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(root) else { return out };
    for e in rd.filter_map(|e| e.ok()) {
        let p = e.path().join("SKILL.md");
        if !p.is_file() {
            continue;
        }
        let folder = e.file_name().to_string_lossy().to_string();
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        match parse(&format!("{id_prefix}{folder}"), &text) {
            Ok(mut sk) => {
                sk.source = source.to_string();
                sk.path = p.to_string_lossy().to_string();
                out.push(sk);
            }
            Err(err) => eprintln!("skipping skill {}: {err}", p.display()),
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// User skills + skills from enabled plugins, with enabled flags applied.
pub fn load_all(disabled: &[String], plugin_skill_dirs: &[(String, PathBuf)]) -> Vec<Skill> {
    let mut all = load_dir(&dir(), "user", "");
    for (plugin, d) in plugin_skill_dirs {
        all.extend(load_dir(d, plugin, &format!("{plugin}:")));
    }
    for s in all.iter_mut() {
        s.enabled = !disabled.contains(&s.id);
    }
    all
}

fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() {
        "skill".into()
    } else {
        s.chars().take(48).collect()
    }
}

/// Create or update a user skill. Returns its id.
pub fn save(sk: &Skill) -> Result<String> {
    if sk.name.trim().is_empty() || sk.description.trim().is_empty() {
        bail!("name and description are required");
    }
    if sk.id.contains(':') {
        bail!("plugin skills are read-only; copy it to make your own");
    }
    let id = if sk.id.trim().is_empty() { slug(&sk.name) } else { slug(&sk.id) };
    let folder = dir().join(&id);
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("SKILL.md"), render(sk))?;
    Ok(id)
}

pub fn delete(id: &str) -> Result<()> {
    if id.contains(':') || id.contains('/') || id.contains("..") || id.is_empty() {
        bail!("only your own skills can be deleted");
    }
    let folder = dir().join(id);
    if folder.join("SKILL.md").is_file() {
        std::fs::remove_dir_all(folder)?;
    }
    Ok(())
}

/// Write starter skills on first run.
pub fn seed() -> Result<()> {
    let marker = dir().join(".seeded");
    if marker.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir())?;
    let starters = [
        Skill {
            name: "Email writer".into(),
            description: "Write clear, friendly emails. Use when the user asks to write, draft, reply to or polish an email.".into(),
            triggers: vec!["email".into(), "e-mail".into(), "reply to".into(), "draft".into()],
            body: "When writing an email:\n1. If the purpose or recipient is unclear, ask one short question first.\n2. Write a subject line, a greeting, 2-4 short paragraphs, and a sign-off.\n3. Keep sentences short and polite. Match the user's tone (formal or casual).\n4. Put the email in a ```text block so it is easy to copy.\n5. End with one line offering to make it shorter, warmer or more formal.".into(),
            ..Default::default()
        },
        Skill {
            name: "Study buddy".into(),
            description: "Teach a topic step by step with a diagram and a quick quiz. Use when the user wants to learn, understand or study something.".into(),
            triggers: vec!["teach me".into(), "help me learn".into(), "study".into(), "help me understand".into(), "quiz me".into()],
            body: "Teach like a patient tutor:\n1. Start with a one-sentence intuition.\n2. Explain the key idea in 3-5 short bullet points.\n3. Show it visually with one small ```mermaid diagram when it helps.\n4. Give one concrete everyday example.\n5. End with a 2-question quiz (multiple choice) and put the answers at the very end under **Answers**.".into(),
            ..Default::default()
        },
        Skill {
            name: "Meeting notes".into(),
            description: "Turn rough meeting notes or a transcript into clean notes with decisions and action items, and save them. Use for meeting notes, minutes or transcripts.".into(),
            triggers: vec!["meeting".into(), "minutes".into(), "transcript".into(), "action items".into()],
            tools: vec!["create_note".into(), "add_reminder".into()],
            body: "Format the result as:\n## Summary (2-3 sentences)\n## Decisions (bullets)\n## Action items (\"- [ ] owner: task (due)\")\nThen save it with create_note (title: 'Meeting: <topic> <date>'). If an action item has a clear due time for the user, offer to add a reminder.".into(),
            ..Default::default()
        },
    ];
    for s in &starters {
        save(s)?;
    }
    std::fs::write(marker, "")?;
    Ok(())
}

const FILE_TOOLS: [&str; 3] = ["ws_write_file", "ws_edit_file", "ws_read_file"];

/// Office skills, added once to new and existing installs (deleting one keeps it deleted).
/// They have no triggers: `office::intent` recognises requests for a file more precisely.
pub fn seed_office() -> Result<()> {
    let marker = dir().join(".seeded-office");
    if marker.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir())?;
    let make = |name: &str, description: &str, body: &str| Skill {
        name: name.into(),
        description: description.into(),
        tools: FILE_TOOLS.iter().map(|t| t.to_string()).collect(),
        body: body.into(),
        ..Default::default()
    };
    for s in [
        make("Slides", "Create PowerPoint slide decks (.pptx) from a topic, notes or a document.", SLIDES),
        make("Documents", "Create Word documents (.docx) such as reports, proposals and letters.", DOCUMENTS),
        make("Spreadsheets", "Create Excel spreadsheets (.xlsx) with formulas, such as budgets and trackers.", SPREADSHEETS),
    ] {
        // Don't replace a skill of the user's own that has the same name.
        if !dir().join(slug(&s.name)).exists() {
            save(&s)?;
        }
    }
    std::fs::write(marker, "")?;
    Ok(())
}

const SLIDES: &str = "You make real PowerPoint files. Write the deck as Markdown in ONE code block that starts with ```pptx and a short file name; Jackson converts and saves it:

```pptx solar-basics.pptx
Theme: navy
# Deck title
One-line subtitle

## A headline that states the point
- Short point, under 12 words
- Another point
Notes: what to say on this slide

## Two options compared
### Option A
- Point
### Option B
- Point

## The numbers
| Item | Cost |
|---|---|
| Panels | $1,500 |
```

Rules:
- Each `## ` starts a slide. Use 6 to 10 slides unless the user gives a number.
- 3 to 5 bullets per slide. Vary the slides: bullets, `###` columns (2 to 4), tables, a `> ` quote.
- Themes: navy, forest, sunset, plum, mono.
- Images and charts are not supported; use a table for numbers.
- Never invent statistics, quotes or sources. Use the user's facts, or say in the notes what to fill in.
- To change a deck: ws_read_file, then ws_edit_file with the same file name.
- After saving, reply with one or two sentences. Don't repeat the slides.";

const DOCUMENTS: &str = "You make real Word files. Write the document as Markdown in ONE code block that starts with ```docx and a short file name; Jackson converts and saves it:

```docx project-proposal.docx
# Document title
One-line subtitle

## First section
A paragraph with **bold** text.

- Bullet
1. Numbered step

| Item | Cost |
|---|---|
| Design | $500 |
```

Rules:
- One `# ` title, `## ` for sections, `### ` for sub-sections.
- Write full, finished paragraphs, not an outline. Match the length the user asks for.
- Use tables for comparisons, `> ` for quotes, and a line with \\newpage for a page break. Images are not supported.
- Never invent facts, names or figures. Put missing details in [square brackets] and tell the user.
- To change a document: ws_read_file, then ws_edit_file with the same file name.
- After saving, reply with one or two sentences. Don't repeat the document.";

const SPREADSHEETS: &str = "You make real Excel files. Write the workbook as CSV in ONE code block that starts with ```xlsx and a short file name; Jackson converts and saves it:

```xlsx monthly-budget.xlsx
# Sheet: Budget
Item,Planned,Actual,Difference
Rent,1000,1000,=B{row}-C{row}
Food,300,340,=B{row}-C{row}
Total,=SUM(B2:B{prev}),=SUM(C2:C{prev}),=B{row}-C{row}
# Sheet: Summary
Measure,Value
Total spent,=Budget!C{total}
```

Rules:
- The first line of a sheet is the header and is row 1, so data starts at row 2.
- Use formulas for everything that can be calculated; never work out totals yourself. Don't count rows: write {row} for the current row, {prev} for the row above and {total} for a sheet's Total row.
- Write plain numbers (1200), money as $1200, percentages as 15%, dates as 2026-01-31. Put text that contains commas in \"quotes\".
- Standard Excel functions only. Charts, colours and macros are not supported.
- If the user gave no numbers, use a few clearly labelled example rows and say so.
- To change a workbook: ws_read_file, then ws_edit_file with the same file name.
- After saving, reply with one or two sentences. Don't repeat the table.";

/// Does this skill create files? Its turns use the project folder like coding turns do.
pub fn writes_files(sk: &Skill) -> bool {
    sk.tools.iter().any(|t| t == "ws_write_file")
}

/// Pick the skill for this turn: explicit `/id` or `/name` prefix wins, else best keyword match.
/// Returns the skill and the message with the slash command stripped.
pub fn select<'a>(skills: &'a [Skill], message: &str) -> (Option<&'a Skill>, String) {
    let enabled: Vec<&Skill> = skills.iter().filter(|s| s.enabled).collect();
    let msg = message.trim();
    if let Some(rest) = msg.strip_prefix('/') {
        let (cmd, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let cmd_l = cmd.to_lowercase();
        if let Some(sk) = enabled
            .iter()
            .find(|s| s.id.to_lowercase() == cmd_l || slug(&s.name) == cmd_l || s.id.rsplit(':').next() == Some(cmd_l.as_str()))
        {
            return (Some(sk), tail.trim().to_string());
        }
    }
    let q = format!(" {} ", msg.to_lowercase());
    let mut best: Option<(usize, &Skill)> = None;
    for s in enabled {
        let trig = s.triggers.iter().filter(|t| q.contains(&format!(" {}", t.to_lowercase()))).count();
        let desc = score(msg, &format!("{} {}", s.name, s.description));
        let total = trig * 3 + desc;
        // A trigger hit, or a strong description overlap, is required.
        if (trig > 0 || desc >= 3) && best.map(|(b, _)| total > b).unwrap_or(true) {
            best = Some((total, s));
        }
    }
    (best.map(|(_, s)| s), msg.to_string())
}

/// System-prompt section for an active skill.
pub fn prompt_section(sk: &Skill) -> String {
    let body: String = sk.body.chars().take(MAX_BODY_CHARS).collect();
    format!("\nActive skill: {}. Follow these instructions:\n{}\n", sk.name, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_claude_style_skill() {
        let t = "---\nname: pdf-helper\ndescription: \"Work with PDFs. Use when the user mentions PDF files.\"\nallowed-tools:\n  - read_attachment\n---\n\n# PDF\nDo things.";
        let s = parse("pdf-helper", t).unwrap();
        assert_eq!(s.name, "pdf-helper");
        assert!(s.description.starts_with("Work with PDFs"));
        assert_eq!(s.tools, vec!["read_attachment"]);
        assert_eq!(s.body, "# PDF\nDo things.");
        assert!(parse("x", "---\nname: x\n---\nbody").is_err(), "description required");
    }

    #[test]
    fn render_roundtrip() {
        let s = Skill { name: "A".into(), description: "Does a".into(), triggers: vec!["foo".into(), "bar baz".into()], tools: vec!["calculator".into()], body: "Body".into(), ..Default::default() };
        let p = parse("a", &render(&s)).unwrap();
        assert_eq!((p.name, p.description, p.triggers, p.tools, p.body), (s.name, s.description, s.triggers, s.tools, s.body));
    }

    #[test]
    fn selection() {
        let mk = |id: &str, desc: &str, trig: &[&str]| Skill {
            id: id.into(),
            name: id.into(),
            description: desc.into(),
            triggers: trig.iter().map(|s| s.to_string()).collect(),
            enabled: true,
            ..Default::default()
        };
        let skills = vec![
            mk("email-writer", "Write emails", &["email", "reply to"]),
            mk("study-buddy", "Teach topics", &["teach me", "explain"]),
        ];
        let (s, m) = select(&skills, "/study-buddy photosynthesis");
        assert_eq!(s.unwrap().id, "study-buddy");
        assert_eq!(m, "photosynthesis");
        assert_eq!(select(&skills, "can you write an email to my boss").0.unwrap().id, "email-writer");
        assert!(select(&skills, "what's the weather").0.is_none());
        let mut off = skills.clone();
        off[0].enabled = false;
        assert!(select(&off, "write an email").0.is_none());
        // unknown slash command: message untouched
        let (s, m) = select(&skills, "/unknown hello");
        assert!(s.is_none());
        assert_eq!(m, "/unknown hello");
    }

    #[test]
    fn office_skills_fit_the_prompt_and_their_examples_build() {
        for (body, kind) in [(SLIDES, crate::office::Kind::Slides), (DOCUMENTS, crate::office::Kind::Document), (SPREADSHEETS, crate::office::Kind::Sheet)] {
            assert!(body.chars().count() <= MAX_BODY_CHARS, "{} chars", body.chars().count());
            let example = crate::fileblocks::segments(body)
                .into_iter()
                .find_map(|s| match s {
                    crate::fileblocks::Segment::Code { path: Some(p), content, .. } if crate::office::kind_of(&p) == Some(kind) => Some(content),
                    _ => None,
                })
                .expect("example block");
            let b = crate::office::build(kind, &example).unwrap();
            assert!(b.warnings.is_empty(), "{:?}", b.warnings);
        }
    }

    #[test]
    fn save_seed_delete() {
        seed().unwrap();
        seed_office().unwrap();
        let all = load_all(&[], &[]);
        for id in ["slides", "documents", "spreadsheets"] {
            let sk = all.iter().find(|s| s.id == id).unwrap_or_else(|| panic!("{id}"));
            assert!(writes_files(sk) && sk.body.contains("```"), "survives the SKILL.md round trip");
        }
        assert!(all.iter().any(|s| s.id == "email-writer"));
        let id = save(&Skill { name: "My Skill!".into(), description: "d".into(), body: "b".into(), ..Default::default() }).unwrap();
        assert_eq!(id, "my-skill");
        delete(&id).unwrap();
        assert!(delete("../etc").is_err());
        assert!(save(&Skill { id: "plug:x".into(), name: "x".into(), description: "d".into(), ..Default::default() }).is_err());
    }
}
