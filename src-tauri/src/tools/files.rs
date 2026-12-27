//! Read-only file access restricted to user-allowed folders.

use anyhow::{anyhow, bail, Result};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_READ_BYTES: u64 = 4 * 1024 * 1024;
const MAX_GREP_BYTES: u64 = 256 * 1024;
const TEXT_EXT: &[&str] = &[
    "txt", "md", "markdown", "rs", "py", "js", "ts", "tsx", "jsx", "json", "toml", "yaml", "yml", "csv", "html", "css",
    "c", "h", "cpp", "hpp", "java", "go", "sh", "ini", "cfg", "conf", "log", "xml", "sql", "tex", "org", "rst",
];

pub fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    if p == "~" {
        return dirs::home_dir().unwrap_or_default();
    }
    if let Some(rest) = p.strip_prefix("~/") {
        return dirs::home_dir().unwrap_or_default().join(rest);
    }
    PathBuf::from(p)
}

fn display(p: &Path) -> String {
    let s = p.to_string_lossy().to_string();
    if let Some(h) = dirs::home_dir() {
        let h = h.to_string_lossy().to_string();
        if let Some(rest) = s.strip_prefix(&h) {
            return format!("~{rest}");
        }
    }
    s
}

fn allowed_roots(allowed: &[String]) -> Vec<PathBuf> {
    allowed.iter().filter_map(|a| fs::canonicalize(expand(a)).ok()).collect()
}

/// Canonicalize `p` and ensure it lives inside one of the allowed roots.
pub fn resolve(allowed: &[String], p: &str) -> Result<PathBuf> {
    let roots = allowed_roots(allowed);
    if roots.is_empty() {
        bail!("no allowed folders are configured (Settings → Files)");
    }
    let mut path = expand(p);
    if path.is_relative() {
        // Interpret relative paths against the first allowed root.
        path = roots[0].join(path);
    }
    let canon = fs::canonicalize(&path).map_err(|_| anyhow!("path not found: {}", display(&path)))?;
    if roots.iter().any(|r| canon.starts_with(r)) {
        Ok(canon)
    } else {
        bail!(
            "access denied: {} is outside allowed folders ({})",
            display(&canon),
            roots.iter().map(|r| display(r)).collect::<Vec<_>>().join(", ")
        )
    }
}

pub fn list_dir(allowed: &[String], p: &str) -> Result<String> {
    let dir = resolve(allowed, p)?;
    if !dir.is_dir() {
        bail!("{} is not a folder", display(&dir));
    }
    let mut entries: Vec<(bool, String, u64)> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok())
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| {
            let md = e.metadata().ok();
            let is_dir = md.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            (is_dir, e.file_name().to_string_lossy().to_string(), md.map(|m| m.len()).unwrap_or(0))
        })
        .collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    let total = entries.len();
    let mut out = format!("{} ({total} items)\n", display(&dir));
    for (is_dir, name, size) in entries.into_iter().take(150) {
        if is_dir {
            out.push_str(&format!("[dir] {name}/\n"));
        } else {
            out.push_str(&format!("{name} ({})\n", human(size)));
        }
    }
    if total > 150 {
        out.push_str(&format!("… and {} more\n", total - 150));
    }
    Ok(out)
}

fn human(n: u64) -> String {
    let n = n as f64;
    if n < 1024.0 {
        format!("{n} B")
    } else if n < 1024.0 * 1024.0 {
        format!("{:.1} KB", n / 1024.0)
    } else if n < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", n / 1048576.0)
    } else {
        format!("{:.1} GB", n / 1073741824.0)
    }
}

fn is_text_ext(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| TEXT_EXT.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn read_file(allowed: &[String], p: &str, offset: usize, max_chars: usize) -> Result<String> {
    let path = resolve(allowed, p)?;
    let md = fs::metadata(&path)?;
    if md.is_dir() {
        return list_dir(allowed, p);
    }
    if md.len() > MAX_READ_BYTES {
        bail!("file is too large ({}); limit is 4 MB", human(md.len()));
    }
    let bytes = fs::read(&path)?;
    if bytes.iter().take(8000).any(|&b| b == 0) {
        bail!("{} looks like a binary file; only text files can be read", display(&path));
    }
    let text = String::from_utf8_lossy(&bytes);
    let total = text.chars().count();
    let chunk: String = text.chars().skip(offset).take(max_chars).collect();
    let end = offset + chunk.chars().count();
    let mut out = format!("{} (chars {offset}-{end} of {total})\n---\n{chunk}", display(&path));
    if end < total {
        out.push_str(&format!("\n---\n[more: call read_file with offset={end}]"));
    }
    Ok(out)
}

pub fn search(allowed: &[String], query: &str, folder: Option<&str>) -> Result<String> {
    let q = query.trim().to_lowercase();
    if q.len() < 2 {
        bail!("query too short");
    }
    let roots = match folder {
        Some(f) => vec![resolve(allowed, f)?],
        None => allowed_roots(allowed),
    };
    let mut name_hits: Vec<String> = vec![];
    let mut content_hits: Vec<String> = vec![];
    let mut visited = 0usize;
    let mut stack: Vec<(PathBuf, usize)> = roots.into_iter().map(|r| (r, 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            visited += 1;
            if visited > 20000 || name_hits.len() + content_hits.len() >= 25 {
                break;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" || name == "target" || name == "__pycache__" {
                continue;
            }
            let path = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if depth < 6 {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if name.to_lowercase().contains(&q) {
                name_hits.push(display(&path));
                continue;
            }
            if is_text_ext(&path) {
                if let Ok(md) = e.metadata() {
                    if md.len() <= MAX_GREP_BYTES {
                        if let Ok(text) = fs::read_to_string(&path) {
                            if let Some((ln, line)) =
                                text.lines().enumerate().find(|(_, l)| l.to_lowercase().contains(&q))
                            {
                                let snippet: String = line.trim().chars().take(140).collect();
                                content_hits.push(format!("{}:{}: {snippet}", display(&path), ln + 1));
                            }
                        }
                    }
                }
            }
        }
    }
    if name_hits.is_empty() && content_hits.is_empty() {
        return Ok(format!("No files matching '{query}' found."));
    }
    let mut out = String::new();
    if !name_hits.is_empty() {
        out.push_str("Filename matches:\n");
        for h in &name_hits {
            out.push_str(&format!("- {h}\n"));
        }
    }
    if !content_hits.is_empty() {
        out.push_str("Content matches:\n");
        for h in &content_hits {
            out.push_str(&format!("- {h}\n"));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_blocks_escape() {
        let tmp = std::env::temp_dir().join(format!("jackson-test-{}", crate::db::new_id()));
        fs::create_dir_all(tmp.join("sub")).unwrap();
        fs::write(tmp.join("sub/hello.txt"), "line one\nfind the needle here\n").unwrap();
        let allowed = vec![tmp.join("sub").to_string_lossy().to_string()];
        assert!(read_file(&allowed, &tmp.join("sub/hello.txt").to_string_lossy(), 0, 100).is_ok());
        assert!(read_file(&allowed, &tmp.join("sub/../sub/hello.txt").to_string_lossy(), 0, 100).is_ok());
        assert!(list_dir(&allowed, &tmp.to_string_lossy()).is_err());
        assert!(read_file(&allowed, "/etc/passwd", 0, 100).is_err());
        let s = search(&allowed, "needle", None).unwrap();
        assert!(s.contains("hello.txt:2"), "{s}");
        fs::remove_dir_all(&tmp).ok();
    }
}
