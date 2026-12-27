//! Plugins: declarative bundles of skills, MCP servers and dot templates.
//!
//! ```text
//! <data>/plugins/<name>/plugin.json
//! {
//!   "name": "github-helper", "version": "1.0.0", "description": "…",
//!   "skills": "skills",                       // folder of SKILL.md folders (default "skills")
//!   "mcpServers": { "github": { "command": "npx", "args": [...] } },
//!   "dots": [ { "title": "…", "instruction": "…", "schedule": "daily@09:00" } ]
//! }
//! ```
//! Plugins never run code themselves. Their MCP servers start disabled until the user enables them.

use crate::db;
use crate::mcp::{self, McpServerConfig};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

const MAX_PLUGIN_BYTES: u64 = 20 * 1024 * 1024;
const MAX_FILES: usize = 500;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DotTemplate {
    pub title: String,
    pub instruction: String,
    #[serde(default = "default_schedule")]
    pub schedule: String,
}

fn default_schedule() -> String {
    "daily@08:00".into()
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Plugin {
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub path: String,
    pub enabled: bool,
    pub skills_dir: Option<String>,
    pub skill_count: usize,
    pub mcp_servers: Vec<McpServerConfig>,
    pub dots: Vec<DotTemplate>,
}

pub fn dir() -> PathBuf {
    db::data_dir().join("plugins")
}

/// Read and validate a plugin folder.
pub fn load_one(folder: &Path) -> Result<Plugin> {
    let manifest = folder.join("plugin.json");
    let alt = folder.join(".claude-plugin").join("plugin.json");
    let mpath = if manifest.is_file() { manifest } else if alt.is_file() { alt } else { bail!("no plugin.json in {}", folder.display()) };
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&mpath)?).context("plugin.json is not valid JSON")?;
    let name = v.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
    if !mcp::valid_name(&name) {
        bail!("plugin name must be 1-32 letters, digits, '-' or '_'");
    }
    let skills_rel = v.get("skills").and_then(|s| s.as_str()).unwrap_or("skills");
    if skills_rel.contains("..") || Path::new(skills_rel).is_absolute() {
        bail!("skills path must stay inside the plugin folder");
    }
    let sdir = folder.join(skills_rel);
    let skill_count = if sdir.is_dir() {
        std::fs::read_dir(&sdir).map(|rd| rd.filter_map(|e| e.ok()).filter(|e| e.path().join("SKILL.md").is_file()).count()).unwrap_or(0)
    } else {
        0
    };
    let mut servers = vec![];
    if let Some(ms) = v.get("mcpServers") {
        let wrapped = serde_json::json!({ "mcpServers": ms }).to_string();
        for mut s in mcp::parse_config_json(&wrapped)? {
            s.name = format!("{name}-{}", s.name).chars().take(32).collect();
            s.enabled = false; // user must opt in to running plugin commands
            s.plugin = Some(name.clone());
            servers.push(s);
        }
    }
    let dots: Vec<DotTemplate> = v.get("dots").and_then(|d| serde_json::from_value(d.clone()).ok()).unwrap_or_default();
    Ok(Plugin {
        name,
        version: v.get("version").and_then(|x| x.as_str()).unwrap_or("0.0.0").into(),
        description: v.get("description").and_then(|x| x.as_str()).unwrap_or("").into(),
        author: v
            .get("author")
            .map(|a| a.get("name").and_then(|n| n.as_str()).or(a.as_str()).unwrap_or("").to_string())
            .unwrap_or_default(),
        path: folder.to_string_lossy().into(),
        enabled: true,
        skills_dir: if skill_count > 0 { Some(sdir.to_string_lossy().into()) } else { None },
        skill_count,
        mcp_servers: servers,
        dots,
    })
}

pub fn load_all(disabled: &[String]) -> Vec<Plugin> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(dir()) {
        for e in rd.filter_map(|e| e.ok()) {
            if !e.path().is_dir() {
                continue;
            }
            match load_one(&e.path()) {
                Ok(mut p) => {
                    p.enabled = !disabled.contains(&p.name);
                    out.push(p);
                }
                Err(err) => eprintln!("skipping plugin {}: {err}", e.path().display()),
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn copy_tree(src: &Path, dst: &Path, budget: &mut (u64, usize)) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let ft = e.file_type()?;
        let name = e.file_name();
        let n = name.to_string_lossy();
        if n == ".git" || n == "node_modules" {
            continue;
        }
        let to = dst.join(&name);
        if ft.is_symlink() {
            continue; // never follow links out of the plugin
        } else if ft.is_dir() {
            copy_tree(&e.path(), &to, budget)?;
        } else if ft.is_file() {
            budget.0 += e.metadata()?.len();
            budget.1 += 1;
            if budget.0 > MAX_PLUGIN_BYTES || budget.1 > MAX_FILES {
                bail!("plugin is too large (limit 20 MB / 500 files)");
            }
            std::fs::copy(e.path(), to)?;
        }
    }
    Ok(())
}

/// Install by copying a folder into the plugins dir. Replaces an existing plugin of the same name.
pub fn install_from(folder: &str) -> Result<Plugin> {
    let src = PathBuf::from(folder);
    let p = load_one(&src)?;
    let dst = dir().join(&p.name);
    let tmp = dir().join(format!(".installing-{}", p.name));
    let _ = std::fs::remove_dir_all(&tmp);
    copy_tree(&src, &tmp, &mut (0, 0)).inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&tmp);
    })?;
    let _ = std::fs::remove_dir_all(&dst);
    std::fs::rename(&tmp, &dst)?;
    load_one(&dst)
}

pub fn uninstall(name: &str) -> Result<()> {
    if !mcp::valid_name(name) {
        bail!("invalid plugin name");
    }
    let d = dir().join(name);
    if d.is_dir() {
        std::fs::remove_dir_all(d)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_load_uninstall() {
        let src = std::env::temp_dir().join(format!("jackson-plugin-src-{}", db::new_id()));
        std::fs::create_dir_all(src.join("skills/hello")).unwrap();
        std::fs::write(
            src.join("plugin.json"),
            r#"{"name":"demo","version":"1.2.0","description":"Demo plugin",
                "mcpServers":{"echo":{"command":"python3","args":["server.py"]}},
                "dots":[{"title":"Daily quote","instruction":"Give me a quote","schedule":"daily@07:00"}]}"#,
        )
        .unwrap();
        std::fs::write(src.join("skills/hello/SKILL.md"), "---\nname: hello\ndescription: Say hello nicely.\n---\nBe warm.").unwrap();
        let p = install_from(src.to_str().unwrap()).unwrap();
        assert_eq!(p.name, "demo");
        assert_eq!(p.skill_count, 1);
        assert_eq!(p.mcp_servers[0].name, "demo-echo");
        assert!(!p.mcp_servers[0].enabled, "plugin servers start disabled");
        assert_eq!(p.dots[0].title, "Daily quote");
        let all = load_all(&["demo".into()]);
        assert!(!all.iter().find(|x| x.name == "demo").unwrap().enabled);
        let skills = crate::skills::load_dir(Path::new(p.skills_dir.as_ref().unwrap()), "demo", "demo:");
        assert_eq!(skills[0].id, "demo:hello");
        uninstall("demo").unwrap();
        assert!(load_all(&[]).iter().all(|x| x.name != "demo"));
        assert!(uninstall("../x").is_err());
        std::fs::remove_dir_all(src).ok();
    }

    #[test]
    fn rejects_bad_manifests() {
        let src = std::env::temp_dir().join(format!("jackson-plugin-bad-{}", db::new_id()));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("plugin.json"), r#"{"name":"../evil"}"#).unwrap();
        assert!(load_one(&src).is_err());
        std::fs::write(src.join("plugin.json"), r#"{"name":"ok","skills":"../../etc"}"#).unwrap();
        assert!(load_one(&src).is_err());
        std::fs::remove_dir_all(src).ok();
    }
}
