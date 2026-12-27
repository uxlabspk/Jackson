//! Local static server for workspace previews: `http://127.0.0.1:<port>/<token>/<conversation>/<path>`.
//! The random token keeps other local software and web pages from guessing URLs.
//! It also receives probe reports from the agent browser at `POST /__jackson_report`.

use crate::workspace;
use anyhow::Result;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

type Waiters = Arc<Mutex<HashMap<String, oneshot::Sender<Value>>>>;

pub struct PreviewServer {
    pub port: u16,
    pub token: String,
    waiters: Waiters,
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "txt" | "md" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

async fn respond(sock: &mut TcpStream, code: u16, reason: &str, ctype: &str, body: &[u8], head_only: bool) {
    let hdr = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = sock.write_all(hdr.as_bytes()).await;
    if !head_only {
        let _ = sock.write_all(body).await;
    }
}

async fn handle(mut sock: TcpStream, token: String, waiters: Waiters) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let (head, body_start) = loop {
        let n = match tokio::time::timeout(std::time::Duration::from_secs(10), sock.read(&mut tmp)).await {
            Ok(Ok(n)) if n > 0 => n,
            _ => return,
        };
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break (String::from_utf8_lossy(&buf[..p]).to_string(), p + 4);
        }
        if buf.len() > 64 * 1024 {
            return;
        }
    };
    let mut lines = head.lines();
    let req = lines.next().unwrap_or("");
    let mut parts = req.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let path_only = target.split(['?', '#']).next().unwrap_or("/");

    if method == "POST" && path_only == "/__jackson_report" {
        let len: usize = head
            .lines()
            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)))
            .unwrap_or(0)
            .min(2 * 1024 * 1024);
        while buf.len() < body_start + len {
            match sock.read(&mut tmp).await {
                Ok(n) if n > 0 => buf.extend_from_slice(&tmp[..n]),
                _ => break,
            }
        }
        if let Ok(v) = serde_json::from_slice::<Value>(&buf[body_start..(body_start + len).min(buf.len())]) {
            if let Some(id) = v.get("id").and_then(|i| i.as_str()) {
                if let Some(tx) = waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(id) {
                    let _ = tx.send(v);
                }
            }
        }
        respond(&mut sock, 204, "No Content", "text/plain", b"", false).await;
        return;
    }
    if method != "GET" && method != "HEAD" {
        respond(&mut sock, 405, "Method Not Allowed", "text/plain", b"method not allowed", false).await;
        return;
    }
    let head_only = method == "HEAD";
    let decoded = percent_decode(path_only);
    let mut segs = decoded.trim_start_matches('/').splitn(3, '/');
    let (tok, conv, rel) = (segs.next().unwrap_or(""), segs.next().unwrap_or(""), segs.next().unwrap_or(""));
    if tok != token {
        respond(&mut sock, 404, "Not Found", "text/plain", b"not found", head_only).await;
        return;
    }
    // Viewport emulation: /<token>/__frame/<conv>/<page>?w=390&probe=<id> wraps the page in an
    // iframe of that width, so CSS media queries behave like on a real phone.
    if conv == "__frame" {
        let (fconv, fpage) = rel.split_once('/').unwrap_or((rel, ""));
        let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
        let param = |k: &str| query.split('&').find_map(|kv| kv.strip_prefix(&format!("{k}="))).map(percent_decode);
        let w: u32 = param("w").and_then(|v| v.parse().ok()).unwrap_or(1280).clamp(320, 1920);
        let probe: String = param("probe").unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        let page: String = if fpage.is_empty() { "index.html".into() } else { fpage.to_string() };
        if workspace::resolve(fconv, &page).is_err() {
            respond(&mut sock, 403, "Forbidden", "text/plain", b"forbidden", head_only).await;
            return;
        }
        let page_attr = page.replace(['"', '<', '>'], "");
        let html = format!(
            "<!doctype html><html><head><meta charset=utf-8><style>html,body{{margin:0;background:#888}}iframe{{display:block;border:0;background:#fff;width:{w}px;height:100vh}}</style></head>\
             <body><iframe id=\"__jframe\" src=\"/{token}/{fconv}/{page_attr}?__jprobe={probe}\"></iframe></body></html>"
        );
        respond(&mut sock, 200, "OK", "text/html; charset=utf-8", html.as_bytes(), head_only).await;
        return;
    }
    let rel = if rel.is_empty() || rel.ends_with('/') { format!("{rel}index.html") } else { rel.to_string() };
    let file = match workspace::resolve(conv, &rel) {
        Ok(p) if p.is_dir() => p.join("index.html"),
        Ok(p) => p,
        Err(_) => {
            respond(&mut sock, 403, "Forbidden", "text/plain", b"forbidden", head_only).await;
            return;
        }
    };
    // Office files are binary: `?preview` shows the page built alongside them.
    if target.split_once('?').map(|(_, q)| q.split('&').any(|p| p == "preview")).unwrap_or(false) {
        if let Ok(html) = workspace::office_preview(conv, &rel) {
            respond(&mut sock, 200, "OK", "text/html; charset=utf-8", html.as_bytes(), head_only).await;
            return;
        }
    }
    match tokio::fs::read(&file).await {
        Ok(bytes) => respond(&mut sock, 200, "OK", content_type(&rel), &bytes, head_only).await,
        Err(_) => {
            let msg = format!("<!doctype html><title>Not found</title><p style='font-family:sans-serif'>404: {rel} does not exist in this workspace.</p>");
            respond(&mut sock, 404, "Not Found", "text/html; charset=utf-8", msg.as_bytes(), head_only).await
        }
    }
}

impl PreviewServer {
    pub async fn start() -> Result<Arc<PreviewServer>> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let token = crate::db::new_id().replace('-', "")[..16].to_string();
        let waiters: Waiters = Arc::new(Mutex::new(HashMap::new()));
        let srv = Arc::new(PreviewServer { port, token: token.clone(), waiters: waiters.clone() });
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                tokio::spawn(handle(sock, token.clone(), waiters.clone()));
            }
        });
        Ok(srv)
    }

    pub fn frame_url(&self, conversation_id: &str, page: &str, width: u32, probe: &str) -> String {
        format!("http://127.0.0.1:{}/{}/__frame/{}/{}?w={}&probe={}", self.port, self.token, conversation_id, page, width, probe)
    }

    pub fn base_url(&self, conversation_id: &str) -> String {
        format!("http://127.0.0.1:{}/{}/{}/", self.port, self.token, conversation_id)
    }

    /// Register a probe id; the returned receiver fires when the page posts its report.
    pub fn expect_report(&self, id: &str) -> oneshot::Receiver<Value> {
        let (tx, rx) = oneshot::channel();
        self.waiters.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), tx);
        rx
    }

    pub fn cancel_report(&self, id: &str) {
        self.waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn get(url: &str) -> (u16, String) {
        let r = reqwest::get(url).await.unwrap();
        (r.status().as_u16(), r.text().await.unwrap_or_default())
    }

    #[tokio::test]
    async fn serves_workspace_with_token_only() {
        let id = "preview-test";
        workspace::write(id, "index.html", "<h1>Hi</h1>", false).unwrap();
        workspace::write(id, "css/a.css", "h1{}", false).unwrap();
        let s = PreviewServer::start().await.unwrap();
        let base = s.base_url(id);
        assert_eq!(get(&base).await, (200, "<h1>Hi</h1>".into()));
        assert_eq!(get(&format!("{base}css/a.css")).await.0, 200);
        assert_eq!(get(&format!("{base}nope.js")).await.0, 404);
        assert_eq!(get(&format!("{base}..%2F..%2Fetc%2Fpasswd")).await.0, 403);
        assert_eq!(get(&format!("http://127.0.0.1:{}/wrongtoken/{id}/", s.port)).await.0, 404);
        let (code, frame) = get(&s.frame_url(id, "index.html", 390, "abc")).await;
        assert_eq!(code, 200);
        assert!(frame.contains("width:390px") && frame.contains("index.html?__jprobe=abc"), "{frame}");
        // report endpoint
        let rx = s.expect_report("p1");
        reqwest::Client::new()
            .post(format!("http://127.0.0.1:{}/__jackson_report", s.port))
            .body(r#"{"id":"p1","title":"T"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(rx.await.unwrap()["title"], "T");
        workspace::remove_all(id).unwrap();
    }
}
