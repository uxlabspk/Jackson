//! Files written as fenced code blocks in the model's reply:
//!
//! ````text
//! ```html index.html
//! <!doctype html>…
//! ```
//! ````
//!
//! Small models escape HTML/JS badly inside JSON tool arguments (llama-server then fails with
//! "Failed to parse tool call arguments as JSON"). Writing files as plain fenced blocks avoids
//! JSON entirely. Jackson extracts them and saves them as if `ws_write_file` had been called.

#[derive(Debug, Clone, PartialEq)]
pub struct FileBlock {
    pub path: String,
    pub content: String,
    pub append: bool,
    /// The block never closed (reply ended mid-file).
    pub truncated: bool,
}

const EXTS: &[&str] = &[
    "html", "htm", "css", "js", "mjs", "cjs", "ts", "tsx", "jsx", "json", "svg", "md", "txt", "xml", "py", "rs", "go",
    "java", "c", "h", "cpp", "sh", "yaml", "yml", "toml", "csv", "webmanifest", "ini", "sql", "vue", "svelte", "php", "rb",
    "pptx", "docx", "xlsx",
];

/// Is `s` a plausible relative file path like `index.html` or `css/style.css`?
pub fn looks_like_path(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.len() > 120 || s.starts_with('/') || s.contains("..") || s.contains("://") {
        return false;
    }
    if !s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/')) {
        return false;
    }
    match s.rsplit_once('.') {
        Some((stem, ext)) => !stem.is_empty() && !stem.ends_with('/') && EXTS.contains(&ext.to_ascii_lowercase().as_str()),
        None => false,
    }
}

/// Find a file name in a fence info string: ```html index.html, ```html:index.html,
/// ```index.html, ```html title="index.html", ```css file=css/style.css
fn path_from_info(info: &str) -> Option<String> {
    let cleaned = info.replace(['"', '\'', '`', '(', ')', ','], " ");
    cleaned
        .split(|c: char| c.is_whitespace() || c == ':' || c == '=')
        .map(|t| t.trim().trim_start_matches("./"))
        .find(|t| looks_like_path(t))
        .map(|t| t.to_string())
}

/// Find a file name on a line just above a fence: `index.html`, **index.html**, ### index.html,
/// File: index.html, `css/style.css`:
fn path_from_label(line: &str) -> Option<String> {
    let mut l = line.trim();
    for p in ["#", "*", "-", ">", "`"] {
        l = l.trim_start_matches(p).trim_start();
    }
    let lower = l.to_lowercase();
    for p in ["file name:", "filename:", "file:", "path:", "create", "update"] {
        if lower.starts_with(p) {
            l = l[p.len()..].trim_start();
            break;
        }
    }
    let l = l.trim_end_matches([':', '*', '`', ' ']).trim_start_matches(['*', '`']).trim_start_matches("./");
    looks_like_path(l).then(|| l.to_string())
}

fn is_fence(line: &str) -> Option<&str> {
    let t = line.trim_start();
    t.strip_prefix("```").map(|rest| rest.trim_start_matches('`').trim())
}

/// A reply split into prose and code blocks (named or not), in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    Text(String),
    Code { lang: String, path: Option<String>, content: String, append: bool, truncated: bool, raw: String },
}

/// Split a reply into text and fenced code segments, detecting file names.
pub fn segments(text: &str) -> Vec<Segment> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<Segment> = vec![];
    let mut buf: Vec<&str> = vec![];
    let mut i = 0;
    while i < lines.len() {
        let Some(info) = is_fence(lines[i]) else {
            buf.push(lines[i]);
            i += 1;
            continue;
        };
        let mut path = path_from_info(info);
        if path.is_none() {
            // Label line just above (skipping one blank line) is consumed into the block.
            let mut k = buf.len();
            let mut skipped = 0;
            while k > 0 && skipped <= 1 {
                k -= 1;
                if buf[k].trim().is_empty() {
                    skipped += 1;
                    continue;
                }
                if let Some(p) = path_from_label(buf[k]) {
                    path = Some(p);
                    buf.truncate(k);
                }
                break;
            }
        }
        if !buf.is_empty() {
            out.push(Segment::Text(buf.join("\n")));
            buf.clear();
        }
        // The Markdown source of a document may itself contain code blocks (```python … ```).
        let nests = path.as_deref().or(Some(info)).map(|p| p.ends_with("docx") || p.ends_with("pptx")).unwrap_or(false);
        let mut j = i + 1;
        let mut inner = false;
        while j < lines.len() {
            match is_fence(lines[j]) {
                Some("") if inner => inner = false,
                Some("") => break,
                Some(_) if nests => inner = true,
                _ => {}
            }
            j += 1;
        }
        let closed = j < lines.len();
        let mut content = lines[i + 1..j.min(lines.len())].join("\n");
        if closed {
            content.push('\n');
        }
        let end = if closed { j + 1 } else { lines.len() };
        let lower = info.to_lowercase();
        let lang = info.split(|c: char| c.is_whitespace() || c == ':').next().unwrap_or("").to_lowercase();
        let lang = if looks_like_path(&lang) { lang.rsplit('.').next().unwrap_or("").to_string() } else { lang };
        out.push(Segment::Code {
            lang,
            path,
            content,
            append: ["continue", "continued", "append"].iter().any(|w| lower.contains(w)),
            truncated: !closed,
            raw: lines[i..end].join("\n"),
        });
        i = end;
    }
    if !buf.is_empty() {
        out.push(Segment::Text(buf.join("\n")));
    }
    out
}

/// Extract named file blocks. Returns (prose without those blocks, files).
/// Blocks without a file name stay in the prose untouched.
pub fn extract(text: &str) -> (String, Vec<FileBlock>) {
    let lines: Vec<&str> = text.lines().collect();
    let mut prose: Vec<&str> = vec![];
    let mut files = vec![];
    let mut i = 0;
    while i < lines.len() {
        let Some(info) = is_fence(lines[i]) else {
            prose.push(lines[i]);
            i += 1;
            continue;
        };
        // Name from the info string, or from a label line just above (skipping one blank line).
        let mut label_idx: Option<usize> = None;
        let mut path = path_from_info(info);
        if path.is_none() {
            let mut k = prose.len();
            let mut skipped = 0;
            while k > 0 && skipped <= 1 {
                k -= 1;
                if prose[k].trim().is_empty() {
                    skipped += 1;
                    continue;
                }
                if let Some(p) = path_from_label(prose[k]) {
                    path = Some(p);
                    label_idx = Some(k);
                }
                break;
            }
        }
        // Find the closing fence.
        let mut j = i + 1;
        while j < lines.len() && !(is_fence(lines[j]).map(|r| r.is_empty()).unwrap_or(false)) {
            j += 1;
        }
        let closed = j < lines.len();
        match path {
            Some(p) => {
                let lower = info.to_lowercase();
                let append = ["continue", "continued", "append"].iter().any(|w| lower.contains(w));
                let mut content = lines[i + 1..j.min(lines.len())].join("\n");
                if closed {
                    content.push('\n');
                }
                if let Some(li) = label_idx {
                    prose.truncate(li);
                }
                files.push(FileBlock { path: p, content, append, truncated: !closed });
                i = if closed { j + 1 } else { lines.len() };
            }
            None => {
                let end = if closed { j + 1 } else { lines.len() };
                prose.extend_from_slice(&lines[i..end]);
                i = end;
            }
        }
    }
    let prose = prose.join("\n").trim().to_string();
    (prose, files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_string_names() {
        let t = "Here you go:\n```html index.html\n<!doctype html>\n<p class=\"x\">Hi</p>\n```\n\n```css:style.css\nbody{}\n```\nDone.";
        let (prose, f) = extract(t);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].path, "index.html");
        assert_eq!(f[0].content, "<!doctype html>\n<p class=\"x\">Hi</p>\n");
        assert_eq!(f[1].path, "style.css");
        assert!(!f[0].truncated && !f[0].append);
        assert_eq!(prose, "Here you go:\n\nDone.");
    }

    #[test]
    fn label_lines_and_unnamed_blocks() {
        let t = "**index.html**\n```html\n<h1>A</h1>\n```\n### js/app.js\n\n```javascript\nconsole.log(1)\n```\nRun this:\n```bash\nnpm start\n```";
        let (prose, f) = extract(t);
        assert_eq!(f.iter().map(|x| x.path.as_str()).collect::<Vec<_>>(), vec!["index.html", "js/app.js"]);
        assert!(prose.contains("```bash\nnpm start\n```"), "unnamed blocks stay: {prose}");
        assert!(!prose.contains("index.html") && !prose.contains("app.js"), "labels removed: {prose}");
    }

    #[test]
    fn truncated_and_continued() {
        let (_, f) = extract("```html index.html\n<html>\n<body>");
        assert!(f[0].truncated);
        assert_eq!(f[0].content, "<html>\n<body>");
        let (_, f) = extract("```html index.html (continued)\n</body></html>\n```");
        assert!(f[0].append);
    }

    #[test]
    fn segments_keep_order_and_langs() {
        let seg = segments("Plan:\n```html\n<p>a</p>\n```\nthen\n```css style.css\nb{}\n```");
        assert_eq!(seg.len(), 4);
        assert!(matches!(&seg[1], Segment::Code { lang, path: None, content, .. } if lang == "html" && content == "<p>a</p>\n"));
        assert!(matches!(&seg[3], Segment::Code { path: Some(p), .. } if p == "style.css"));
    }

    #[test]
    fn document_blocks_may_contain_code_blocks() {
        let seg = segments("```docx guide.docx\n# Guide\n```python\nx = 1\n```\nEnd\n```\nDone");
        assert!(matches!(&seg[0], Segment::Code { path: Some(p), content, truncated: false, .. } if p == "guide.docx" && content.ends_with("End\n")), "{seg:?}");
        assert_eq!(seg[1], Segment::Text("Done".into()));
    }

    #[test]
    fn rejects_bad_paths() {
        for bad in ["../x.html", "/etc/passwd.txt", "http://a.com/x.js", "README", "x.exe"] {
            assert!(!looks_like_path(bad), "{bad}");
        }
        assert!(looks_like_path("css/site.min.css"));
        let (_, f) = extract("```html ../../evil.html\nx\n```");
        assert!(f.is_empty());
    }
}
