//! Managed llama-server process: detect, start, stop, capture logs. No shell involved.

use crate::settings::Settings;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

const MAX_LOG_LINES: usize = 1500;

#[derive(Default)]
pub struct ServerManager {
    child: tokio::sync::Mutex<Option<Child>>,
    logs: Arc<Mutex<VecDeque<String>>>,
}

#[derive(Serialize, Debug)]
pub struct Detected {
    pub binaries: Vec<String>,
    pub models: Vec<ModelFile>,
}

#[derive(Serialize, Debug)]
pub struct ModelFile {
    pub path: String,
    pub name: String,
    pub size_mb: u64,
    pub is_mmproj: bool,
}

fn push_log(logs: &Arc<Mutex<VecDeque<String>>>, line: String) {
    let mut l = logs.lock().unwrap_or_else(|e| e.into_inner());
    if l.len() >= MAX_LOG_LINES {
        l.pop_front();
    }
    l.push_back(line);
}

pub fn detect() -> Detected {
    let home = dirs::home_dir().unwrap_or_default();
    let mut bins: Vec<PathBuf> = vec![];
    // open-webui managed builds: ~/.config/open-webui/llama.cpp/<build>/.assets/<hash>/llama-<build>/llama-server
    let owui = home.join(".config/open-webui/llama.cpp");
    if let Ok(builds) = std::fs::read_dir(&owui) {
        let mut builds: Vec<_> = builds.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        builds.sort();
        builds.reverse(); // newest build first
        for b in builds {
            if let Ok(hashes) = std::fs::read_dir(b.join(".assets")) {
                for h in hashes.filter_map(|e| e.ok()) {
                    if let Ok(inner) = std::fs::read_dir(h.path()) {
                        for i in inner.filter_map(|e| e.ok()) {
                            bins.push(i.path().join("llama-server"));
                        }
                    }
                }
            }
        }
    }
    for p in [
        home.join(".unsloth/llama.cpp/llama-server"),
        home.join(".unsloth/llama.cpp/build/bin/llama-server"),
        home.join("llama.cpp/build/bin/llama-server"),
        home.join(".local/bin/llama-server"),
        PathBuf::from("/usr/local/bin/llama-server"),
        PathBuf::from("/usr/bin/llama-server"),
    ] {
        bins.push(p);
    }
    if let Ok(path) = std::env::var("PATH") {
        for d in path.split(':') {
            bins.push(Path::new(d).join("llama-server"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    let binaries: Vec<String> = bins
        .into_iter()
        .filter(|p| p.is_file())
        .filter_map(|p| std::fs::canonicalize(&p).ok())
        .filter(|p| seen.insert(p.clone()))
        .map(|p| p.to_string_lossy().to_string())
        .collect();

    let mut models = vec![];
    for d in [home.join(".models"), home.join("models"), home.join("Models"), home.join(".cache/llama.cpp")] {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.filter_map(|e| e.ok()) {
                let p = e.path();
                let name = e.file_name().to_string_lossy().to_string();
                if !name.to_lowercase().ends_with(".gguf") || name.starts_with("ggml-vocab") {
                    continue;
                }
                let size_mb = e.metadata().map(|m| m.len() / 1_048_576).unwrap_or(0);
                models.push(ModelFile {
                    path: p.to_string_lossy().to_string(),
                    is_mmproj: name.to_lowercase().contains("mmproj"),
                    name,
                    size_mb,
                });
            }
        }
    }
    models.sort_by(|a, b| a.is_mmproj.cmp(&b.is_mmproj).then(a.name.cmp(&b.name)));
    Detected { binaries, models }
}

/// Build argv for llama-server. Validates inputs; never passes through a shell.
pub fn build_args(s: &Settings) -> Result<Vec<String>> {
    let model = Path::new(&s.model_path);
    if !model.is_file() {
        bail!("model file not found: {}", s.model_path);
    }
    if !(1024..=262144).contains(&s.ctx_size) {
        bail!("context size must be between 1024 and 262144");
    }
    let mut a: Vec<String> = vec![
        "--model".into(),
        s.model_path.clone(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        s.port.to_string(),
        "--ctx-size".into(),
        s.ctx_size.to_string(),
        "--n-gpu-layers".into(),
        s.gpu_layers.to_string(),
        "--threads".into(),
        s.threads.clamp(1, 256).to_string(),
        "--batch-size".into(),
        s.batch_size.clamp(32, 8192).to_string(),
        "--jinja".into(),
        "--parallel".into(),
        "1".into(),
    ];
    if !s.mmproj_path.trim().is_empty() {
        if !Path::new(&s.mmproj_path).is_file() {
            bail!("mmproj file not found: {}", s.mmproj_path);
        }
        a.push("--mmproj".into());
        a.push(s.mmproj_path.clone());
    }
    if !s.api_key.trim().is_empty() {
        a.push("--api-key".into());
        a.push(s.api_key.trim().into());
    }
    for tok in s.extra_args.split_whitespace() {
        if tok == "--host" || tok.starts_with("--host=") {
            bail!("--host cannot be overridden; Jackson binds llama-server to 127.0.0.1");
        }
        if tok.chars().any(|c| matches!(c, ';' | '|' | '&' | '`' | '$' | '>' | '<' | '\n')) {
            bail!("invalid character in extra argument '{tok}'");
        }
        a.push(tok.to_string());
    }
    Ok(a)
}

impl ServerManager {
    pub async fn start(&self, s: &Settings) -> Result<()> {
        self.stop().await;
        let bin = Path::new(&s.server_binary);
        if !bin.is_file() {
            bail!("llama-server binary not found: {}", s.server_binary);
        }
        let args = build_args(s)?;
        push_log(&self.logs, format!("$ {} {}", s.server_binary, args.join(" ")));
        let mut cmd = Command::new(bin);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(dir) = bin.parent() {
            // Shared libs (libggml*.so) usually sit next to the binary.
            cmd.current_dir(dir);
            let ld = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
            cmd.env("LD_LIBRARY_PATH", format!("{}:{ld}", dir.display()));
        }
        let mut child = cmd.spawn().context("failed to start llama-server")?;
        for stream in [
            child.stdout.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
            child.stderr.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let logs = self.logs.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stream).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    push_log(&logs, line);
                }
            });
        }
        *self.child.lock().await = Some(child);
        Ok(())
    }

    pub async fn stop(&self) {
        if let Some(mut c) = self.child.lock().await.take() {
            let _ = c.kill().await;
            push_log(&self.logs, "[jackson] llama-server stopped".into());
        }
    }

    /// Whether our managed child is alive. Reports exit status if it died.
    pub async fn running(&self) -> bool {
        let mut g = self.child.lock().await;
        if let Some(c) = g.as_mut() {
            match c.try_wait() {
                Ok(None) => return true,
                Ok(Some(st)) => {
                    push_log(&self.logs, format!("[jackson] llama-server exited: {st}"));
                    *g = None;
                }
                Err(_) => {}
            }
        }
        false
    }

    pub fn logs(&self, tail: usize) -> Vec<String> {
        let l = self.logs.lock().unwrap_or_else(|e| e.into_inner());
        l.iter().rev().take(tail).rev().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn args_validation() {
        let mut s = Settings::default();
        s.model_path = "/nonexistent.gguf".into();
        assert!(build_args(&s).is_err());
        let tmp = std::env::temp_dir().join("jackson-fake.gguf");
        std::fs::write(&tmp, b"x").unwrap();
        s.model_path = tmp.to_string_lossy().into();
        let a = build_args(&s).unwrap();
        assert!(a.windows(2).any(|w| w[0] == "--host" && w[1] == "127.0.0.1"));
        s.extra_args = "--host 0.0.0.0".into();
        assert!(build_args(&s).is_err());
        s.extra_args = "--flash-attn on; rm -rf ~".into();
        assert!(build_args(&s).is_err());
        s.extra_args = "--flash-attn on --cache-type-k q8_0".into();
        assert!(build_args(&s).unwrap().contains(&"q8_0".to_string()));
    }
}
