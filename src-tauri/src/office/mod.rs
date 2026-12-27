//! Office files without an office suite: the model writes plain text (Markdown for slides and
//! documents, CSV for spreadsheets) and Jackson builds the real `.pptx`, `.docx` or `.xlsx`.
//!
//! The text travels like any other workspace file (see `fileblocks.rs`), so small models never
//! have to escape it into JSON. The source is kept next to the file and is what gets edited later.

pub mod docx;
pub mod pptx;
pub mod xlsx;

use anyhow::Result;
use std::io::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Slides,
    Document,
    Sheet,
}

impl Kind {
    pub fn ext(self) -> &'static str {
        match self {
            Kind::Slides => "pptx",
            Kind::Document => "docx",
            Kind::Sheet => "xlsx",
        }
    }

    /// Id of the starter skill that teaches the model this format.
    pub fn skill_id(self) -> &'static str {
        match self {
            Kind::Slides => "slides",
            Kind::Document => "documents",
            Kind::Sheet => "spreadsheets",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Kind::Sheet => "CSV",
            _ => "Markdown",
        }
    }

    /// Sent once when the model answered without producing the file.
    pub fn nudge(self) -> String {
        let e = self.ext();
        format!(
            "No {e} file was saved. Write the complete content as {} in one fenced code block that starts with ```{e} short-name.{e}. Jackson turns it into the real file. Make sensible assumptions instead of asking questions.",
            self.source()
        )
    }
}

pub fn kind_of(path: &str) -> Option<Kind> {
    match path.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "pptx" => Some(Kind::Slides),
        "docx" => Some(Kind::Document),
        "xlsx" => Some(Kind::Sheet),
        _ => None,
    }
}

/// What to write for `path`, for the "now send the content" step.
pub fn content_hint(path: &str) -> &'static str {
    match kind_of(path) {
        Some(Kind::Sheet) => " as CSV",
        Some(_) => " as Markdown",
        None => "",
    }
}

/// Ends the result of a clean save, so the model doesn't write the file again.
pub const DONE: &str = "The file is complete. Now tell the user in one or two sentences; don't write it again.";

pub struct Built {
    pub bytes: Vec<u8>,
    /// Self-contained preview page (no scripts).
    pub html: String,
    /// e.g. "8 slides".
    pub summary: String,
    /// Problems the model should fix or tell the user about.
    pub warnings: Vec<String>,
}

/// Small models often repeat the file name as the first line of the block.
fn drop_name_line(source: &str) -> &str {
    let t = source.trim_start_matches(['\n', '\r', '\u{feff}']);
    let (first, rest) = t.split_once('\n').unwrap_or((t, ""));
    let name = first.trim().trim_matches(['#', '*', '`', ' ']);
    if kind_of(name).is_some() && !name.contains(' ') { rest } else { source }
}

pub fn build(kind: Kind, source: &str) -> Result<Built> {
    let source = drop_name_line(source);
    match kind {
        Kind::Slides => pptx::build(source),
        Kind::Document => docx::build(source),
        Kind::Sheet => xlsx::build(source),
    }
}

/// File name for a block the model didn't name, from its first heading.
pub fn default_name(kind: Kind, source: &str) -> String {
    let title = source.lines().find_map(|l| l.trim().strip_prefix('#')).unwrap_or("").trim_start_matches('#').trim();
    let title = title.strip_prefix("Sheet:").unwrap_or(title);
    let slug = title
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|p| !p.is_empty())
        .take(6)
        .collect::<Vec<_>>()
        .join("-");
    let stem = if slug.is_empty() { kind.skill_id() } else { &slug };
    format!("{stem}.{}", kind.ext())
}

// ---------------- does the user want a file? ----------------

const VERBS: &[&str] = &[
    "create", "make", "build", "generate", "write", "draft", "prepare", "produce", "design", "turn", "convert", "export",
    "need", "want", "give", "put",
];

/// Phrases that name a file type. The flag marks words that also have everyday meanings.
const NOUNS: &[(&str, Kind, bool)] = &[
    ("slide deck", Kind::Slides, false),
    ("pitch deck", Kind::Slides, false),
    ("deck", Kind::Slides, true),
    ("slides", Kind::Slides, false),
    ("slideshow", Kind::Slides, false),
    ("presentation", Kind::Slides, false),
    ("powerpoint", Kind::Slides, false),
    ("ppt", Kind::Slides, false),
    ("pptx", Kind::Slides, false),
    ("word document", Kind::Document, false),
    ("word doc", Kind::Document, false),
    ("word file", Kind::Document, false),
    ("docx", Kind::Document, false),
    ("document", Kind::Document, true),
    ("spreadsheet", Kind::Sheet, false),
    ("excel", Kind::Sheet, false),
    ("excels", Kind::Sheet, false),
    ("xlsx", Kind::Sheet, false),
    ("workbook", Kind::Sheet, false),
];

/// The office file this message asks Jackson to create, if any. "Summarize this presentation" and
/// "how do I make slides?" are not requests for a file.
pub fn intent(message: &str) -> Option<Kind> {
    intent_at(message).map(|(k, _)| k)
}

/// Like `intent`, with the word position of the match (to compare with other request types).
pub fn intent_at(message: &str) -> Option<(Kind, usize)> {
    let lower = message.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let is_verb = |w: &str| VERBS.contains(&w);
    if matches!(words.first(), Some(&("how" | "why" | "what"))) && !lower.contains("for me") {
        return None;
    }
    for i in 0..words.len() {
        // Prefer the most specific phrase at this position ("slide deck" before "deck").
        let hit = NOUNS.iter().find(|(n, _, _)| {
            let parts: Vec<&str> = n.split(' ').collect();
            words[i..].starts_with(&parts)
        });
        let Some((_, kind, vague)) = hit else { continue };
        let before = &words[i.saturating_sub(12)..i];
        // "this deck", "my spreadsheet": about an existing file, unless it's what gets made ("make my slides").
        if let Some(d) = before.iter().rposition(|w| !matches!(*w, "word" | "powerpoint" | "excel" | "slide")) {
            let refers = matches!(before[d], "this" | "that" | "these" | "those" | "the" | "my" | "your" | "attached" | "existing");
            let made = d > 0 && matches!(before[d - 1], "make" | "create" | "build" | "generate" | "prepare" | "design" | "draft");
            if refers && !made {
                continue;
            }
        }
        if before.iter().any(|w| is_verb(w)) {
            return Some((*kind, i));
        }
        // "Slides about photosynthesis"
        let next = words[i + 1..].iter().take(2).any(|w| matches!(*w, "about" | "on" | "for" | "covering"));
        if i <= 2 && !vague && next && !before.iter().any(|w| matches!(*w, "summarize" | "summarise" | "read" | "open" | "find")) {
            return Some((*kind, i));
        }
    }
    None
}

/// Word position of the first website-like request word, for messages that mention both.
pub fn wins_over(message: &str, other_words: &[&str]) -> bool {
    let Some((_, at)) = intent_at(message) else { return false };
    let lower = message.to_lowercase();
    let other = other_words.iter().filter_map(|w| lower.find(w)).min();
    match other {
        // The file named first is the thing being built ("slides about landing pages").
        Some(pos) => at <= lower[..pos].split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).count(),
        None => true,
    }
}

// ---------------- shared Markdown model ----------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(usize, String),
    Para(String),
    Item { level: usize, number: Option<usize>, text: String },
    Table(Vec<Vec<String>>),
    Quote(String),
    Code(String),
    PageBreak,
}

/// Inline Markdown: **bold**, *italic*, `code`, [text](url).
pub fn inline(text: &str) -> Vec<Run> {
    let c: Vec<char> = text.chars().collect();
    let mut out: Vec<Run> = vec![];
    let mut cur = Run::default();
    let find = |from: usize, pat: &[char]| (from..c.len().saturating_sub(pat.len() - 1)).find(|&i| c[i..].starts_with(pat));
    let word = |i: Option<usize>| i.and_then(|i| c.get(i)).map(|x| x.is_alphanumeric()).unwrap_or(false);
    let space = |i: usize| c.get(i).map(|x| x.is_whitespace()).unwrap_or(true);
    let mut i = 0;
    while i < c.len() {
        let flush = |cur: &mut Run, out: &mut Vec<Run>| {
            if !cur.text.is_empty() {
                out.push(cur.clone());
                cur.text.clear();
            }
        };
        match c[i] {
            '\\' if c.get(i + 1).map(|n| n.is_ascii_punctuation()).unwrap_or(false) => {
                cur.text.push(c[i + 1]);
                i += 2;
            }
            '`' => match find(i + 1, &['`']) {
                Some(e) => {
                    flush(&mut cur, &mut out);
                    out.push(Run { text: c[i + 1..e].iter().collect(), code: true, ..cur.clone() });
                    i = e + 1;
                }
                None => {
                    cur.text.push('`');
                    i += 1;
                }
            },
            m @ ('*' | '_') => {
                let double = c.get(i + 1) == Some(&m);
                let n = if double { 2 } else { 1 };
                let open = if double { cur.bold } else { cur.italic };
                // A marker closes an open span, or opens one that is closed later. `_` inside words is literal.
                let inside_word = m == '_' && word(i.checked_sub(1)) && word(Some(i + n));
                let can_open = !open && !space(i + n) && find(i + n + 1, &[m, m][..n]).is_some();
                if !inside_word && (open || can_open) {
                    flush(&mut cur, &mut out);
                    if double {
                        cur.bold = !cur.bold;
                    } else {
                        cur.italic = !cur.italic;
                    }
                } else {
                    cur.text.extend(std::iter::repeat_n(m, n));
                }
                i += n;
            }
            '[' => {
                let link = find(i + 1, &[']', '(']).and_then(|m| find(m + 2, &[')']).map(|e| (m, e)));
                match link {
                    Some((m, e)) => {
                        let url: String = c[m + 2..e].iter().collect();
                        flush(&mut cur, &mut out);
                        let ok = ["http://", "https://", "mailto:"].iter().any(|p| url.starts_with(p));
                        out.push(Run { text: c[i + 1..m].iter().collect(), link: ok.then(|| url.trim().to_string()), ..cur.clone() });
                        i = e + 1;
                    }
                    None => {
                        cur.text.push('[');
                        i += 1;
                    }
                }
            }
            ch => {
                cur.text.push(ch);
                i += 1;
            }
        }
    }
    if !cur.text.is_empty() {
        out.push(cur);
    }
    out
}

/// Text without inline markers.
pub fn plain(text: &str) -> String {
    inline(text).into_iter().map(|r| r.text).collect()
}

/// Cells of a `| a | b |` row (`\|` is a literal bar).
pub fn table_row(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = if t.ends_with('|') && !t.ends_with("\\|") { &t[..t.len() - 1] } else { t };
    let mut cells = vec![String::new()];
    let mut esc = false;
    for ch in t.chars() {
        match ch {
            '|' if !esc => cells.push(String::new()),
            '|' => {
                let cell = cells.last_mut().unwrap();
                cell.pop();
                cell.push('|');
            }
            _ => cells.last_mut().unwrap().push(ch),
        }
        esc = ch == '\\';
    }
    cells.iter().map(|c| c.trim().replace("<br>", " ").replace("<br/>", " ")).collect()
}

/// `|---|:--:|`
pub fn is_table_rule(line: &str) -> bool {
    let t = line.trim();
    t.contains('-') && t.contains('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

pub fn parse_blocks(source: &str) -> Vec<Block> {
    parse_lines(source, true)
}

/// `join`: consecutive text lines form one paragraph, as in Markdown. Slides keep them apart.
pub fn parse_lines(source: &str, join: bool) -> Vec<Block> {
    let lines: Vec<&str> = source.lines().collect();
    let mut out: Vec<Block> = vec![];
    // Consecutive text lines join the paragraph (or list item) above them.
    let mut open = false;
    let mut i = 0;
    while i < lines.len() {
        let raw = lines[i];
        let t = raw.trim();
        i += 1;
        if t.is_empty() {
            open = false;
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            let mark = &t[..3];
            let mut code = vec![];
            while i < lines.len() && !lines[i].trim().starts_with(mark) {
                code.push(lines[i]);
                i += 1;
            }
            i += 1;
            out.push(Block::Code(code.join("\n")));
            open = false;
            continue;
        }
        if t.starts_with('|') && t.len() > 1 {
            let mut rows = vec![];
            let mut j = i - 1;
            while j < lines.len() && lines[j].trim().starts_with('|') {
                if !is_table_rule(lines[j]) {
                    rows.push(table_row(lines[j]));
                }
                j += 1;
            }
            i = j;
            let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            rows.iter_mut().for_each(|r| r.resize(cols, String::new()));
            if !rows.is_empty() {
                out.push(Block::Table(rows));
            }
            open = false;
            continue;
        }
        if matches!(t.to_lowercase().as_str(), "\\newpage" | "\\pagebreak" | "<!-- pagebreak -->" | "[pagebreak]") {
            out.push(Block::PageBreak);
            open = false;
            continue;
        }
        if t.starts_with("<!--") || (t.len() >= 3 && ["-", "*", "_"].iter().any(|m| t.replace(' ', "").chars().all(|c| m.starts_with(c)))) {
            open = false;
            continue;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            out.push(Block::Heading(hashes, t[hashes..].trim().trim_end_matches('#').trim().to_string()));
            open = false;
            continue;
        }
        if let Some(q) = t.strip_prefix('>') {
            let q = q.trim_start_matches('>').trim();
            match out.last_mut() {
                Some(Block::Quote(p)) if open => {
                    p.push(' ');
                    p.push_str(q);
                }
                _ => out.push(Block::Quote(q.to_string())),
            }
            open = true;
            continue;
        }
        let indent: usize = raw.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum();
        let bullet = ["- ", "* ", "+ ", "• ", "– "].iter().find_map(|p| t.strip_prefix(p)).map(|r| (None, r));
        let numbered = || {
            let d = t.chars().take_while(|c| c.is_ascii_digit()).count();
            let rest = &t[d..];
            ((1..=3).contains(&d)).then(|| rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))).flatten().map(|r| (t[..d].parse().ok(), r))
        };
        if let Some((number, rest)) = bullet.or_else(numbered) {
            let text = rest.trim();
            let text = match (text.strip_prefix("[ ] "), text.strip_prefix("[x] ").or_else(|| text.strip_prefix("[X] "))) {
                (Some(r), _) => format!("☐ {r}"),
                (_, Some(r)) => format!("☒ {r}"),
                _ => text.to_string(),
            };
            // Two to four spaces per level, never more than one level deeper than the item above.
            let max = match out.last() {
                Some(Block::Item { level, .. }) => level + 1,
                _ => 0,
            };
            out.push(Block::Item { level: indent.div_ceil(3).min(max).min(3), number, text });
            open = true;
            continue;
        }
        match out.last_mut() {
            Some(Block::Para(p) | Block::Item { text: p, .. } | Block::Quote(p)) if open && (join || indent > 0) => {
                p.push(' ');
                p.push_str(t);
            }
            _ => out.push(Block::Para(t.to_string())),
        }
        open = true;
    }
    out
}

/// Right-align a table column when most of its body cells are numbers.
pub fn numeric_columns(rows: &[Vec<String>]) -> Vec<bool> {
    let cols = rows.first().map(|r| r.len()).unwrap_or(0);
    (0..cols)
        .map(|c| {
            let body: Vec<&str> = rows.iter().skip(1).map(|r| r[c].trim()).filter(|t| !t.is_empty()).collect();
            let num = body.iter().filter(|t| t.chars().any(|c| c.is_ascii_digit()) && t.chars().filter(|c| c.is_alphabetic()).count() <= 2 && t.len() <= 16).count();
            !body.is_empty() && num * 3 >= body.len() * 2
        })
        .collect()
}

/// Column widths proportional to content, summing to `total`.
pub fn column_widths(rows: &[Vec<String>], total: usize) -> Vec<usize> {
    let cols = rows.first().map(|r| r.len()).unwrap_or(1).max(1);
    let want: Vec<usize> = (0..cols).map(|c| rows.iter().map(|r| plain(&r[c]).chars().count()).max().unwrap_or(0).clamp(6, 40)).collect();
    let sum: usize = want.iter().sum();
    let mut w: Vec<usize> = want.iter().map(|x| total * x / sum).collect();
    let used: usize = w.iter().sum();
    *w.last_mut().unwrap() += total - used;
    w
}

// ---------------- XML / zip / HTML helpers ----------------

/// Escape for XML text and attributes; drops characters XML 1.0 forbids.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\u{fffe}' | '\u{ffff}' => {}
            c if (c as u32) < 32 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => o.push(c),
        }
    }
    o
}

const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
pub const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Collects package parts, then writes the zip with `[Content_Types].xml` first.
#[derive(Default)]
pub struct Package {
    parts: Vec<(String, String, String)>,
}

impl Package {
    /// `ctype` is the content type (empty for `.rels`, which has a default).
    pub fn add(&mut self, path: &str, ctype: &str, xml: impl AsRef<str>) {
        self.parts.push((path.to_string(), ctype.to_string(), format!("{XML}{}", xml.as_ref())));
    }

    /// Relationships of a part: (id, type suffix or full URL, target). http targets are external.
    pub fn rels(&mut self, path: &str, rels: &[(String, &str, String)]) {
        let mut x = String::from("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
        for (id, ty, target) in rels {
            let ty = if ty.starts_with("http") { ty.to_string() } else { format!("{NS_R}/{ty}") };
            let ext = if ty.ends_with("/hyperlink") { " TargetMode=\"External\"" } else { "" };
            x.push_str(&format!("<Relationship Id=\"{id}\" Type=\"{ty}\" Target=\"{}\"{ext}/>", esc(target)));
        }
        x.push_str("</Relationships>");
        self.add(path, "", x);
    }

    /// Root relationships and document properties shared by all three formats.
    pub fn root(&mut self, main: &str, title: &str) {
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        self.add(
            "docProps/core.xml",
            "application/vnd.openxmlformats-package.core-properties+xml",
            format!("<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>{}</dc:title><dcterms:created xsi:type=\"dcterms:W3CDTF\">{now}</dcterms:created></cp:coreProperties>", esc(title)),
        );
        self.rels(
            "_rels/.rels",
            &[
                ("rId1".into(), "officeDocument", main.to_string()),
                ("rId2".into(), "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties", "docProps/core.xml".into()),
            ],
        );
    }

    pub fn finish(self) -> Result<Vec<u8>> {
        let mut types = String::from("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>");
        for (p, t, _) in self.parts.iter().filter(|p| !p.1.is_empty()) {
            types.push_str(&format!("<Override PartName=\"/{p}\" ContentType=\"{t}\"/>"));
        }
        types.push_str("</Types>");
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("[Content_Types].xml", opt)?;
        z.write_all(format!("{XML}{types}").as_bytes())?;
        for (p, _, xml) in &self.parts {
            z.start_file(p.as_str(), opt)?;
            z.write_all(xml.as_bytes())?;
        }
        Ok(z.finish()?.into_inner())
    }
}

/// Inline runs as HTML (previews).
pub fn html_inline(text: &str) -> String {
    inline(text)
        .iter()
        .map(|r| {
            let mut t = esc(&r.text);
            if r.code {
                t = format!("<code>{t}</code>");
            }
            if r.italic {
                t = format!("<i>{t}</i>");
            }
            if r.bold {
                t = format!("<b>{t}</b>");
            }
            if r.link.is_some() {
                t = format!("<u>{t}</u>");
            }
            t
        })
        .collect()
}

pub fn html_table(rows: &[Vec<String>]) -> String {
    let num = numeric_columns(rows);
    let mut h = String::from("<table>");
    for (i, r) in rows.iter().enumerate() {
        let tag = if i == 0 { "th" } else { "td" };
        h.push_str("<tr>");
        for (c, cell) in r.iter().enumerate() {
            let cls = if num[c] { " class=n" } else { "" };
            h.push_str(&format!("<{tag}{cls}>{}</{tag}>", html_inline(cell)));
        }
        h.push_str("</tr>");
    }
    h + "</table>"
}

/// Preview page: no scripts, no external resources.
pub fn html_page(css: &str, body: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=utf-8><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">\
         <style>*{{box-sizing:border-box}}body{{margin:0;font-family:Calibri,Carlito,sans-serif;color:#222}}table{{border-collapse:collapse}}.n{{text-align:right}}{css}</style></head><body>{body}</body></html>"
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Read;

    pub fn part(bytes: &[u8], name: &str) -> String {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        z.by_name(name).unwrap_or_else(|_| panic!("{name} missing")).read_to_string(&mut s).unwrap();
        s
    }

    #[test]
    fn detects_requests_for_files() {
        for (q, k) in [
            ("Create a slide deck about photosynthesis", Kind::Slides),
            ("make a 6-slide PowerPoint presentation on our Q3 results", Kind::Slides),
            ("turn my notes into slides", Kind::Slides),
            ("Slides about the French revolution", Kind::Slides),
            ("make my slides for tomorrow's talk on solar power", Kind::Slides),
            ("write a Word document with a project proposal", Kind::Document),
            ("draft a one page document on remote work policy", Kind::Document),
            ("I need a spreadsheet to track expenses", Kind::Sheet),
            ("create a monthly budget in Excel", Kind::Sheet),
        ] {
            assert_eq!(intent(q), Some(k), "{q}");
        }
        for q in [
            "summarize this presentation",
            "read the document and write a summary",
            "what does this Excel file say?",
            "how do I make a pivot table in Excel?",
            "write documentation for this function",
            "find the slides about marketing",
            "what's the time",
            "build an image slider",
        ] {
            assert_eq!(intent(q), None, "{q}");
        }
        assert!(wins_over("create a presentation about landing page design", &["landing page"]));
        assert!(!wins_over("build a landing page and later a presentation", &["landing page"]));
    }

    #[test]
    fn inline_markdown() {
        let r = inline("a **b** *c* `d_e` [x](https://e.com) snake_case 2 * 3 * 4");
        assert_eq!(r[1], Run { text: "b".into(), bold: true, ..Default::default() });
        assert!(r[3].italic && r[3].text == "c");
        assert!(r[5].code && r[5].text == "d_e");
        assert_eq!(r[7].link.as_deref(), Some("https://e.com"));
        assert_eq!(r[8].text, " snake_case 2 * 3 * 4");
        assert_eq!(inline("[x](javascript:alert(1))")[0].link, None);
        assert_eq!(plain("**Total:** 5 * 2"), "Total: 5 * 2");
        assert_eq!(plain("**unclosed"), "**unclosed");
    }

    #[test]
    fn blocks() {
        let b = parse_blocks("# T\nline one\nline two\n\n- a\n  - b\n1. x\n\n> q\n\n| a | b |\n|---|---|\n| 1 |\n\n---\n```py\ncode\n```");
        assert_eq!(b[1], Block::Para("line one line two".into()));
        assert_eq!(b[3], Block::Item { level: 1, number: None, text: "b".into() });
        assert_eq!(b[4], Block::Item { level: 0, number: Some(1), text: "x".into() });
        assert_eq!(b[6], Block::Table(vec![vec!["a".into(), "b".into()], vec!["1".into(), "".into()]]));
        assert_eq!(b[7], Block::Code("code".into()));
        assert_eq!(b.len(), 8);
    }

    #[test]
    fn names_and_escaping() {
        assert_eq!(default_name(Kind::Slides, "# Solar Power: 101!\nx"), "solar-power-101.pptx");
        assert_eq!(default_name(Kind::Sheet, "a,b"), "spreadsheets.xlsx");
        assert_eq!(esc("a<b>&\"\u{1}"), "a&lt;b&gt;&amp;&quot;");
        assert_eq!(kind_of("x/Deck.PPTX"), Some(Kind::Slides));
        assert_eq!(kind_of("notes.md"), None);
        assert_eq!(drop_name_line("\nbudget.xlsx\na,b"), "a,b");
        assert_eq!(drop_name_line("# My deck.pptx notes\nx"), "# My deck.pptx notes\nx");
    }
}
