//! Per-chat coding workspace at `~/.jackson/chat/<conversation_id>/`.
//! All agent file tools are confined here; writing elsewhere goes through
//! `export_to` / `save_external`, which the chat asks the user to approve.

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use std::path::{Component, Path, PathBuf};

pub const MAX_FILE_BYTES: usize = 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_FILES: usize = 500;

pub fn base() -> PathBuf {
    #[cfg(test)]
    return std::env::temp_dir().join(format!("jackson-ws-test-{}", std::process::id()));
    #[allow(unreachable_code)]
    if let Ok(d) = std::env::var("JACKSON_WORKSPACE_DIR") {
        return PathBuf::from(d);
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".jackson").join("chat")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn root(conversation_id: &str) -> Result<PathBuf> {
    if !valid_id(conversation_id) {
        bail!("invalid workspace id");
    }
    Ok(base().join(conversation_id))
}

/// Normalize a model-supplied relative path. Rejects absolute paths, `..`, and hidden segments.
pub fn clean_rel(rel: &str) -> Result<PathBuf> {
    let rel = rel.trim().trim_start_matches("./").replace('\\', "/");
    let rel = rel.trim_start_matches('/');
    if rel.is_empty() {
        bail!("file path is empty");
    }
    let mut out = PathBuf::new();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(s) => {
                let s = s.to_string_lossy();
                if s.starts_with('.') && s != ".htaccess" {
                    bail!("hidden files/folders are not allowed: {s}");
                }
                if s.len() > 120 {
                    bail!("path segment too long");
                }
                out.push(&*s);
            }
            Component::CurDir => {}
            _ => bail!("path must stay inside the workspace (no '..' or absolute paths)"),
        }
    }
    if out.components().count() > 8 {
        bail!("path is nested too deeply");
    }
    Ok(out)
}

/// Absolute path inside the workspace, verified after resolving symlinks of existing parents.
pub fn resolve(conversation_id: &str, rel: &str) -> Result<PathBuf> {
    let root = root(conversation_id)?;
    let p = root.join(clean_rel(rel)?);
    // Walk up (staying within the root) to the nearest existing ancestor; a symlinked folder
    // inside the workspace must not lead outside it.
    if root.exists() {
        let croot = std::fs::canonicalize(&root)?;
        let mut anc = p.parent().map(|x| x.to_path_buf());
        while let Some(a) = anc.clone() {
            if !a.starts_with(&root) {
                break;
            }
            if a.exists() {
                if !std::fs::canonicalize(&a)?.starts_with(&croot) {
                    bail!("path escapes the workspace");
                }
                break;
            }
            anc = a.parent().map(|x| x.to_path_buf());
        }
    }
    if p.is_symlink() {
        bail!("symlinks are not allowed in the workspace");
    }
    Ok(p)
}

#[derive(Serialize, Clone, Debug)]
pub struct WsFile {
    pub path: String,
    pub size: u64,
    pub modified: i64,
}

pub fn list(conversation_id: &str) -> Result<Vec<WsFile>> {
    let root = root(conversation_id)?;
    let mut out = vec![];
    if !root.exists() {
        return Ok(out);
    }
    let mut stack = vec![root.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)?.filter_map(|e| e.ok()) {
            let ft = e.file_type()?;
            if ft.is_symlink() || e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if ft.is_dir() {
                stack.push(e.path());
            } else if ft.is_file() {
                let md = e.metadata()?;
                out.push(WsFile {
                    path: e.path().strip_prefix(&root).unwrap_or(&e.path()).to_string_lossy().replace('\\', "/"),
                    size: md.len(),
                    modified: md
                        .modified()
                        .ok()
                        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0),
                });
            }
            if out.len() > MAX_FILES {
                break;
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

pub fn has_files(conversation_id: &str) -> bool {
    list(conversation_id).map(|l| !l.is_empty()).unwrap_or(false)
}

fn check_quota(conversation_id: &str, adding: u64) -> Result<()> {
    let files = list(conversation_id)?;
    if files.len() >= MAX_FILES {
        bail!("workspace is full ({MAX_FILES} files)");
    }
    let total: u64 = files.iter().map(|f| f.size).sum();
    if total + adding > MAX_TOTAL_BYTES {
        bail!("workspace is over 50 MB");
    }
    Ok(())
}

/// Hidden companion of an office file: its text source (`src`), preview page (`html`) or the hash
/// of the file as Jackson last built it (`sum`).
fn office_part(conversation_id: &str, rel: &str, part: &str) -> Result<PathBuf> {
    Ok(root(conversation_id)?.join(".office").join(format!("{}.{part}", clean_rel(rel)?.to_string_lossy())))
}

fn hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Build a `.pptx`, `.docx` or `.xlsx` from its text source and keep that source for later edits.
fn write_office(conversation_id: &str, rel: &str, kind: crate::office::Kind, source: &str) -> Result<String> {
    if source.len() > MAX_FILE_BYTES {
        bail!("file would exceed 1 MB");
    }
    let p = resolve(conversation_id, rel)?;
    let built = crate::office::build(kind, source)?;
    check_quota(conversation_id, built.bytes.len() as u64)?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // The user may have edited the file in their office app: never overwrite that work.
    let mut kept = String::new();
    let sum = office_part(conversation_id, rel, "sum")?;
    if let (Ok(now), Ok(before)) = (std::fs::read(&p), std::fs::read_to_string(&sum)) {
        if hash(&now) != before {
            let stem = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let copy = (1..)
                .map(|n| p.with_file_name(format!("{stem}-edited{}.{}", if n == 1 { String::new() } else { format!("-{n}") }, kind.ext())))
                .find(|c| !c.exists())
                .unwrap();
            std::fs::rename(&p, &copy)?;
            kept = format!(" The user had changed the old file, so it was kept as {}; tell them.", copy.file_name().unwrap_or_default().to_string_lossy());
        }
    }
    std::fs::write(&p, &built.bytes)?;
    std::fs::create_dir_all(sum.parent().unwrap_or(&sum))?;
    std::fs::write(&sum, hash(&built.bytes))?;
    std::fs::write(office_part(conversation_id, rel, "src")?, source)?;
    std::fs::write(office_part(conversation_id, rel, "html")?, &built.html)?;
    let mut out = format!("Saved {} ({}). The user sees a preview.{kept}", clean_rel(rel)?.to_string_lossy(), built.summary);
    if built.warnings.is_empty() {
        out.push(' ');
        out.push_str(crate::office::DONE);
    } else {
        out.push_str(&format!("\nFix these with ws_edit_file:\n- {}", built.warnings.join("\n- ")));
    }
    Ok(out)
}

/// Text of a workspace file; for office files, the source Jackson built them from.
pub fn read_text(conversation_id: &str, rel: &str) -> Result<String> {
    if crate::office::kind_of(rel).is_some() {
        let p = office_part(conversation_id, rel, "src")?;
        return std::fs::read_to_string(p).map_err(|_| anyhow!("{rel} does not exist, or was not made by Jackson"));
    }
    std::fs::read_to_string(resolve(conversation_id, rel)?).map_err(|_| anyhow!("{rel} does not exist"))
}

/// Preview page of an office file.
pub fn office_preview(conversation_id: &str, rel: &str) -> Result<String> {
    Ok(std::fs::read_to_string(office_part(conversation_id, rel, "html")?)?)
}

pub fn write(conversation_id: &str, rel: &str, content: &str, append: bool) -> Result<String> {
    if let Some(kind) = crate::office::kind_of(rel) {
        let mut before = if append { read_text(conversation_id, rel).unwrap_or_default() } else { String::new() };
        // Asked to continue, small models often write the whole file again: replace, don't duplicate.
        let first = |t: &str| t.lines().map(str::trim).find(|l| l.starts_with("# ")).map(str::to_lowercase);
        if first(&before).is_some() && first(&before) == first(content) {
            before.clear();
        }
        return write_office(conversation_id, rel, kind, &format!("{before}{}{content}", if before.is_empty() || before.ends_with('\n') { "" } else { "\n" }));
    }
    let p = resolve(conversation_id, rel)?;
    let existing = if append && p.is_file() { std::fs::metadata(&p)?.len() as usize } else { 0 };
    if existing + content.len() > MAX_FILE_BYTES {
        bail!("file would exceed 1 MB");
    }
    check_quota(conversation_id, content.len() as u64)?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if append {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p)?;
        f.write_all(content.as_bytes())?;
    } else {
        std::fs::write(&p, content)?;
    }
    let size = std::fs::metadata(&p)?.len();
    let lines = std::fs::read_to_string(&p).map(|t| t.lines().count()).unwrap_or(0);
    Ok(format!(
        "{} {} ({} lines, {} bytes).",
        if append { "Appended to" } else { "Saved" },
        clean_rel(rel)?.to_string_lossy(),
        lines,
        size
    ))
}

/// Replace one exact occurrence of `old` with `new` (small-model-friendly editing).
pub fn edit(conversation_id: &str, rel: &str, old: &str, new: &str) -> Result<String> {
    let p = resolve(conversation_id, rel)?;
    let text = read_text(conversation_id, rel).map_err(|_| anyhow!("{rel} does not exist; create it with ws_write_file"))?;
    if old.is_empty() {
        bail!("old_text is empty");
    }
    let count = text.matches(old).count();
    let updated = match count {
        1 => text.replacen(old, new, 1),
        0 => {
            // Tolerate whitespace differences (models often re-indent).
            let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
            let target = norm(old);
            let lines: Vec<&str> = text.lines().collect();
            let n_old = old.lines().count().max(1);
            let hit = (0..lines.len().saturating_sub(n_old - 1)).find(|&i| norm(&lines[i..i + n_old].join("\n")) == target);
            match hit {
                Some(i) => {
                    let mut v: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
                    v.splice(i..i + n_old, new.lines().map(|s| s.to_string()));
                    let mut s = v.join("\n");
                    if text.ends_with('\n') {
                        s.push('\n');
                    }
                    s
                }
                None => bail!("old_text was not found in {rel}. Read the file with ws_read_file and copy the exact text"),
            }
        }
        n => bail!("old_text appears {n} times in {rel}; include more surrounding text so it is unique"),
    };
    if let Some(kind) = crate::office::kind_of(rel) {
        return write_office(conversation_id, rel, kind, &updated);
    }
    if updated.len() > MAX_FILE_BYTES {
        bail!("file would exceed 1 MB");
    }
    std::fs::write(&p, &updated)?;
    Ok(format!("Edited {rel}."))
}

pub fn read(conversation_id: &str, rel: &str, offset: usize, max: usize) -> Result<String> {
    let text = read_text(conversation_id, rel)?;
    let total = text.chars().count();
    let chunk: String = text.chars().skip(offset).take(max).collect();
    let end = offset + chunk.chars().count();
    let mut out = format!("{rel} (chars {offset}-{end} of {total}):\n{chunk}");
    if end < total {
        out.push_str(&format!("\n[more: ws_read_file offset={end}]"));
    }
    Ok(out)
}

pub fn delete(conversation_id: &str, rel: &str) -> Result<String> {
    let p = resolve(conversation_id, rel)?;
    if p.is_dir() {
        std::fs::remove_dir_all(&p)?;
    } else if p.is_file() {
        std::fs::remove_file(&p)?;
        for part in ["src", "html", "sum"] {
            let _ = std::fs::remove_file(office_part(conversation_id, rel, part)?);
        }
    } else {
        bail!("{rel} does not exist");
    }
    Ok(format!("Deleted {rel}."))
}

pub fn remove_all(conversation_id: &str) -> Result<()> {
    let r = root(conversation_id)?;
    if r.starts_with(base()) && r.exists() {
        std::fs::remove_dir_all(r)?;
    }
    Ok(())
}

/// Expand `~` and validate a destination chosen by the user/model for writing outside the sandbox.
/// Must be inside the home directory and not inside hidden/system folders.
pub fn external_path(dest: &str) -> Result<PathBuf> {
    let home = dirs::home_dir().context("no home directory")?;
    let d = dest.trim();
    if d.is_empty() {
        bail!("destination is empty");
    }
    let p = if d == "~" {
        home.clone()
    } else if let Some(r) = d.strip_prefix("~/") {
        home.join(r)
    } else if Path::new(d).is_absolute() {
        PathBuf::from(d)
    } else {
        // Relative names go to the Desktop, e.g. "my-site" → ~/Desktop/my-site.
        home.join("Desktop").join(d)
    };
    let mut norm = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => bail!("'..' is not allowed in the destination"),
            Component::CurDir => {}
            other => norm.push(other.as_os_str()),
        }
    }
    if !norm.starts_with(&home) || norm == home {
        bail!("destination must be a folder inside your home directory, e.g. ~/Desktop/my-project");
    }
    let first = norm.strip_prefix(&home).ok().and_then(|r| r.components().next()).map(|c| c.as_os_str().to_string_lossy().to_string());
    if first.map(|f| f.starts_with('.')).unwrap_or(true) {
        bail!("writing into hidden folders like ~/.config or ~/.ssh is not allowed");
    }
    // Resolve existing ancestors (symlinks) and re-check.
    let mut anc = Some(norm.clone());
    while let Some(a) = anc {
        if a.exists() {
            let c = std::fs::canonicalize(&a)?;
            if !c.starts_with(std::fs::canonicalize(&home)?) {
                bail!("destination resolves outside your home directory");
            }
            break;
        }
        anc = a.parent().map(|x| x.to_path_buf());
    }
    Ok(norm)
}

/// Copy the workspace into `dest`. Existing files are only replaced when `overwrite` is set.
pub fn export_to(conversation_id: &str, dest: &str, overwrite: bool) -> Result<String> {
    let files = list(conversation_id)?;
    if files.is_empty() {
        bail!("the workspace is empty; nothing to save");
    }
    // "Save it as ~/Documents/talk.pptx": one file under that name, not a folder called talk.pptx.
    if let Some(kind) = crate::office::kind_of(dest) {
        let same: Vec<&WsFile> = files.iter().filter(|f| crate::office::kind_of(&f.path) == Some(kind)).collect();
        let name = dest.rsplit('/').next().unwrap_or(dest);
        let pick = same.iter().find(|f| f.path == name).or_else(|| same.iter().max_by_key(|f| f.modified));
        let Some(f) = pick else { bail!("there is no .{} file in this project", kind.ext()) };
        return save_external_bytes(dest, &std::fs::read(root(conversation_id)?.join(&f.path))?, overwrite);
    }
    let target = external_path(dest)?;
    let root = root(conversation_id)?;
    let clashes: Vec<&WsFile> = files.iter().filter(|f| target.join(&f.path).exists()).collect();
    if !clashes.is_empty() && !overwrite {
        bail!(
            "{} already contains {} of these files (e.g. {}). Ask the user whether to overwrite, then call again with overwrite=true",
            target.display(),
            clashes.len(),
            clashes[0].path
        );
    }
    for f in &files {
        let to = target.join(&f.path);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(root.join(&f.path), &to)?;
    }
    Ok(format!("Saved {} files to {}.", files.len(), target.display()))
}

/// Write one file outside the workspace (e.g. "save that snippet to ~/Documents/notes.md").
pub fn save_external(path: &str, content: &str, overwrite: bool) -> Result<String> {
    match crate::office::kind_of(path) {
        // Text saved under an office name becomes a real office file.
        Some(kind) => save_external_bytes(path, &crate::office::build(kind, content)?.bytes, overwrite),
        None => save_external_bytes(path, content.as_bytes(), overwrite),
    }
}

fn save_external_bytes(path: &str, content: &[u8], overwrite: bool) -> Result<String> {
    let p = external_path(path)?;
    if p.is_dir() {
        bail!("{} is a folder; give a file name", p.display());
    }
    if p.exists() && !overwrite {
        bail!("{} already exists. Ask the user whether to overwrite, then call again with overwrite=true", p.display());
    }
    if content.len() > 5 * MAX_FILE_BYTES {
        bail!("content too large");
    }
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&p, content)?;
    Ok(format!("Saved {} ({} bytes).", p.display(), content.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_files_are_built_edited_and_protected() {
        let c = "ws-office";
        let _ = remove_all(c);
        let m = write(c, "talk.pptx", "# Talk\nHi\n## One\n- a", false).unwrap();
        assert!(m.contains("2 slides"), "{m}");
        let file = root(c).unwrap().join("talk.pptx");
        assert!(std::fs::read(&file).unwrap().starts_with(b"PK"));
        assert_eq!(list(c).unwrap().len(), 1, "source and preview stay hidden");
        assert!(write(c, "talk.pptx", "## Two\n- b", true).unwrap().contains("3 slides"));
        assert!(write(c, "talk.pptx", "# Talk\nHi\n## One\n- a\n## Two\n- b", true).unwrap().contains("3 slides"), "a full rewrite is not appended");
        assert!(edit(c, "talk.pptx", "- b", "- better").unwrap().contains("3 slides"));
        assert!(read(c, "talk.pptx", 0, 500).unwrap().contains("- better"));
        assert!(office_preview(c, "talk.pptx").unwrap().contains("better"));
        // Changed in PowerPoint or LibreOffice: the user's version is kept.
        std::fs::write(&file, b"PK user edit").unwrap();
        assert!(write(c, "talk.pptx", "## New\n- c", false).unwrap().contains("talk-edited.pptx"));
        assert_eq!(std::fs::read(file.with_file_name("talk-edited.pptx")).unwrap(), b"PK user edit");
        // A broken source reports the problem and leaves the file alone.
        assert!(write(c, "talk.pptx", " ", false).is_err());
        assert!(read(c, "talk.pptx", 0, 500).unwrap().contains("## New"));
        delete(c, "talk.pptx").unwrap();
        assert!(read(c, "talk.pptx", 0, 10).is_err());
        remove_all(c).unwrap();
    }

    #[test]
    fn sandbox_paths() {
        assert!(clean_rel("../x").is_err());
        assert!(clean_rel("/etc/passwd").is_ok_and(|p| p == Path::new("etc/passwd")));
        assert!(clean_rel(".git/config").is_err());
        assert!(clean_rel("css/style.css").is_ok());
        assert!(root("../../etc").is_err());
    }

    #[test]
    fn write_edit_read_list_delete() {
        let id = "conv-test-1";
        write(id, "index.html", "<h1>Hello</h1>\n<p>old</p>\n", false).unwrap();
        write(id, "css/style.css", "body{}", false).unwrap();
        write(id, "css/style.css", "\nh1{color:red}", true).unwrap();
        assert!(read(id, "css/style.css", 0, 100).unwrap().contains("h1{color:red}"));
        edit(id, "index.html", "<p>old</p>", "<p>new</p>").unwrap();
        // whitespace-tolerant edit
        edit(id, "index.html", "  <h1>Hello</h1>  ", "<h1>Hi</h1>").unwrap();
        let t = read(id, "index.html", 0, 1000).unwrap();
        assert!(t.contains("<h1>Hi</h1>") && t.contains("<p>new</p>"), "{t}");
        assert!(edit(id, "index.html", "missing", "x").is_err());
        let files = list(id).unwrap();
        assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["css/style.css", "index.html"]);
        delete(id, "css").unwrap();
        assert_eq!(list(id).unwrap().len(), 1);
        assert!(write(id, "big.txt", &"x".repeat(MAX_FILE_BYTES + 1), false).is_err());
        remove_all(id).unwrap();
        assert!(!has_files(id));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escape_blocked() {
        let id = "conv-test-symlink";
        write(id, "a.txt", "x", false).unwrap();
        std::os::unix::fs::symlink("/etc", root(id).unwrap().join("evil")).unwrap();
        assert!(write(id, "evil/passwd", "x", false).is_err());
        assert!(read(id, "evil/passwd", 0, 10).is_err());
        remove_all(id).unwrap();
    }

    #[test]
    fn external_destinations() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(external_path("~/Desktop/site").unwrap(), home.join("Desktop/site"));
        assert_eq!(external_path("my-site").unwrap(), home.join("Desktop/my-site"));
        assert!(external_path("~/.ssh/x").is_err());
        assert!(external_path("~/.config").is_err());
        assert!(external_path("/etc/x").is_err());
        assert!(external_path("~/Desktop/../.ssh").is_err());
        assert!(external_path("~").is_err());
    }

    #[test]
    fn export_refuses_to_clobber() {
        let id = "conv-test-export";
        write(id, "index.html", "<p>x</p>", false).unwrap();
        let dest_rel = format!("Music/jackson-export-test-{}", std::process::id());
        let dest = dirs::home_dir().unwrap().join(&dest_rel);
        let r = export_to(id, &format!("~/{dest_rel}"), false).unwrap();
        assert!(r.contains("Saved 1 files"));
        assert!(export_to(id, &format!("~/{dest_rel}"), false).is_err());
        assert!(export_to(id, &format!("~/{dest_rel}"), true).is_ok());
        assert!(save_external(&format!("~/{dest_rel}/note.md"), "hello", false).is_ok());
        assert!(save_external(&format!("~/{dest_rel}/note.md"), "hello", false).is_err());
        std::fs::remove_dir_all(dest).unwrap();
        remove_all(id).unwrap();
    }
}
