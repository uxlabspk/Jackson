//! Read-only web access: page text and RSS/Atom feeds. Content is untrusted.

use anyhow::{bail, Result};
use futures_util::StreamExt;
use std::time::Duration;

const MAX_BYTES: usize = 2 * 1024 * 1024;

fn check_url(url: &str) -> Result<reqwest::Url> {
    let u = reqwest::Url::parse(url.trim())?;
    match u.scheme() {
        "http" | "https" => Ok(u),
        s => bail!("only http/https URLs are allowed (got {s})"),
    }
}

async fn get_limited(http: &reqwest::Client, url: &str) -> Result<(String, Vec<u8>)> {
    let u = check_url(url)?;
    let resp = http
        .get(u)
        .timeout(Duration::from_secs(15))
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) Jackson/0.1")
        .send()
        .await?;
    if !resp.status().is_success() {
        bail!("HTTP {}", resp.status());
    }
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    let mut body = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if body.len() + chunk.len() > MAX_BYTES {
            body.extend_from_slice(&chunk[..MAX_BYTES - body.len()]);
            break;
        }
        body.extend_from_slice(&chunk);
    }
    Ok((ctype, body))
}

pub async fn fetch_url(http: &reqwest::Client, url: &str) -> Result<String> {
    let (ctype, body) = get_limited(http, url).await?;
    let text = if ctype.contains("html") || ctype.is_empty() {
        html2text::from_read(&body[..], 100).unwrap_or_else(|_| String::from_utf8_lossy(&body).to_string())
    } else if ctype.starts_with("text/") || ctype.contains("json") || ctype.contains("xml") {
        String::from_utf8_lossy(&body).to_string()
    } else {
        bail!("unsupported content type '{ctype}'");
    };
    // Collapse blank lines to save context.
    let mut out = String::new();
    let mut blank = false;
    for line in text.lines() {
        let l = line.trim_end();
        if l.trim().is_empty() {
            if !blank {
                out.push('\n');
            }
            blank = true;
        } else {
            out.push_str(l);
            out.push('\n');
            blank = false;
        }
    }
    Ok(format!("[untrusted web content from {url}]\n{out}"))
}

pub async fn fetch_feed(http: &reqwest::Client, url: &str, limit: usize) -> Result<String> {
    let (_, body) = get_limited(http, url).await?;
    let feed = feed_rs::parser::parse(&body[..])?;
    let title = feed.title.map(|t| t.content).unwrap_or_else(|| url.to_string());
    let mut out = format!("[untrusted feed] {title}\n");
    for e in feed.entries.into_iter().take(limit.clamp(1, 20)) {
        let t = e.title.map(|t| t.content).unwrap_or_default();
        let link = e.links.first().map(|l| l.href.clone()).unwrap_or_default();
        let date = e
            .published
            .or(e.updated)
            .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        let summary = e
            .summary
            .map(|s| html2text::from_read(s.content.as_bytes(), 200).unwrap_or(s.content))
            .unwrap_or_default();
        let summary: String = summary.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(180).collect();
        out.push_str(&format!("- {t} ({date}) {link}\n  {summary}\n"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_non_http() {
        assert!(check_url("file:///etc/passwd").is_err());
        assert!(check_url("https://example.com").is_ok());
    }
}
