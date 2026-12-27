//! The agent's browser: a hidden WebKit window (same engine as the preview) driven through
//! the preview server. An injected probe script collects console errors, failed resources,
//! layout and accessibility facts, and POSTs them back as a JSON report.

use crate::preview::PreviewServer;
use crate::workspace;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

#[derive(Clone, Debug)]
pub enum BrowserAction {
    Open { path: String, width: u32 },
    Click { selector: String },
    Type { selector: String, text: String },
    Query { selector: String },
}

#[derive(Clone, Debug)]
pub struct BrowserRequest {
    pub conversation_id: String,
    pub action: BrowserAction,
}

pub type BrowserFn = Box<dyn Fn(BrowserRequest) -> Pin<Box<dyn Future<Output = Result<String>> + Send>> + Send + Sync>;

/// Injected into every page the agent browser loads.
pub const PROBE_JS: &str = r#"
(() => {
  if (window.__jackson) return;
  const S = { logs: [], errors: [], failed: [] };
  window.__jackson = S;
  const push = (a, v) => { if (a.length < 40) a.push(String(v).slice(0, 300)); };
  const fmt = (x) => { try { return typeof x === 'object' ? JSON.stringify(x) : String(x); } catch (_) { return String(x); } };
  for (const k of ['log', 'info', 'warn', 'error']) {
    const orig = console[k];
    console[k] = function (...a) { push(S.logs, k + ': ' + a.map(fmt).join(' ')); if (k === 'error') push(S.errors, a.map(fmt).join(' ')); try { orig.apply(console, a); } catch (_) {} };
  }
  window.addEventListener('error', (e) => {
    const t = e.target;
    if (t && t !== window && (t.src || t.href)) push(S.failed, (t.tagName || '').toLowerCase() + ' ' + (t.src || t.href));
    else push(S.errors, (e.message || 'Script error') + (e.filename ? ' (' + e.filename.split('/').pop() + ':' + e.lineno + ')' : ''));
  }, true);
  window.addEventListener('unhandledrejection', (e) => push(S.errors, 'Unhandled promise rejection: ' + fmt(e.reason && e.reason.message || e.reason)));

  const probeId = () => new URLSearchParams(location.search).get('__jprobe') || sessionStorage.getItem('__jprobe');
  const text = (el) => (el && (el.innerText || el.textContent) || '').replace(/\s+/g, ' ').trim();
  window.__jacksonReport = (id, extra) => {
    sessionStorage.removeItem('__jprobe');
    const d = document, b = d.body || d.documentElement;
    const r = {
      id, url: location.pathname, title: d.title, lang: d.documentElement.lang,
      viewport: innerWidth, scrollWidth: Math.max(b.scrollWidth, d.documentElement.scrollWidth), height: d.documentElement.scrollHeight,
      hasViewportMeta: !!d.querySelector('meta[name=viewport]'),
      headings: [...d.querySelectorAll('h1,h2,h3')].slice(0, 15).map(h => h.tagName.toLowerCase() + ': ' + text(h).slice(0, 80)),
      links: [...d.querySelectorAll('a[href]')].slice(0, 40).map(a => a.getAttribute('href')),
      buttons: [...d.querySelectorAll('button, input[type=submit], [role=button]')].slice(0, 15).map(x => text(x).slice(0, 40) || x.value || '(no label)'),
      imgsNoAlt: [...d.querySelectorAll('img:not([alt])')].length,
      images: d.images.length, brokenImages: [...d.images].filter(i => i.complete && i.naturalWidth === 0).map(i => i.getAttribute('src')).slice(0, 10),
      forms: d.forms.length, elements: d.getElementsByTagName('*').length,
      overflowing: [...d.querySelectorAll('body *')].filter(el => el.getBoundingClientRect().right > innerWidth + 2).slice(0, 5)
        .map(el => el.tagName.toLowerCase() + (el.id ? '#' + el.id : '') + (el.className && typeof el.className === 'string' ? '.' + el.className.trim().split(/\s+/)[0] : '')),
      text: text(b).slice(0, 2000),
      logs: S.logs, errors: S.errors, failed: S.failed,
      ...(extra || {}),
    };
    fetch('/__jackson_report', { method: 'POST', body: JSON.stringify(r) }).catch(() => {});
  };
  // Report once: shortly after load, or 6 s after the HTML is parsed if remote images/CDN scripts
  // keep 'load' from firing (offline or slow network).
  let reported = false;
  const auto = (extra) => { if (reported) return; const id = probeId(); if (id) { reported = true; window.__jacksonReport(id, extra); } };
  window.addEventListener('load', () => setTimeout(() => auto(), 600));
  const slow = () => setTimeout(() => auto({ stillLoading: [...document.images].filter(i => !i.complete).map(i => i.getAttribute('src'))
    .concat([...document.querySelectorAll('script[src],link[rel=stylesheet]')].filter(e => /^https?:/.test(e.src || e.href)).map(e => e.src || e.href)).slice(0, 6) }), 6000);
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', slow); else slow();
})();
"#;

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// JavaScript to run an action in the current page and report back with `id`.
pub fn action_js(id: &str, action: &BrowserAction) -> Result<String> {
    let idq = js_str(id);
    Ok(match action {
        BrowserAction::Click { selector } => format!(
            r#"(() => {{ const id = {idq}; sessionStorage.setItem('__jprobe', id);
              const el = document.querySelector({sel}); let r;
              if (!el) r = 'No element matches ' + {sel};
              else {{ el.scrollIntoView({{block: 'center'}}); el.click(); r = 'Clicked <' + el.tagName.toLowerCase() + '> ' + (el.innerText || el.value || '').trim().slice(0, 60); }}
              setTimeout(() => window.__jacksonReport && window.__jacksonReport(id, {{ action: r }}), 700); }})()"#,
            sel = js_str(selector)
        ),
        BrowserAction::Type { selector, text } => format!(
            r#"(() => {{ const id = {idq}; const el = document.querySelector({sel}); let r;
              if (!el) r = 'No element matches ' + {sel};
              else {{ el.focus(); el.value = {txt}; el.dispatchEvent(new Event('input', {{bubbles: true}})); el.dispatchEvent(new Event('change', {{bubbles: true}})); r = 'Typed into <' + el.tagName.toLowerCase() + '>'; }}
              setTimeout(() => window.__jacksonReport(id, {{ action: r }}), 400); }})()"#,
            sel = js_str(selector),
            txt = js_str(text)
        ),
        BrowserAction::Query { selector } => format!(
            r#"(() => {{ const id = {idq}; const els = [...document.querySelectorAll({sel})].slice(0, 5);
              const q = els.map(el => {{ const cs = getComputedStyle(el), r = el.getBoundingClientRect();
                return {{ tag: el.tagName.toLowerCase(), text: (el.innerText || '').trim().slice(0, 120),
                  size: Math.round(r.width) + 'x' + Math.round(r.height), visible: r.width > 0 && r.height > 0 && cs.visibility !== 'hidden' && cs.display !== 'none',
                  color: cs.color, background: cs.backgroundColor, font: cs.fontSize + ' ' + cs.fontFamily.split(',')[0], display: cs.display,
                  html: el.outerHTML.slice(0, 200) }}; }});
              window.__jacksonReport(id, {{ query: {sel}, matches: document.querySelectorAll({sel}).length, results: q }}); }})()"#,
            sel = js_str(selector)
        ),
        BrowserAction::Open { .. } => bail!("open is not an in-page action"),
    })
}

fn local_ref(href: &str) -> Option<String> {
    let h = href.trim();
    if h.is_empty() || h.starts_with('#') || h.contains("://") || h.starts_with("//") || h.starts_with("data:") || h.starts_with("mailto:") || h.starts_with("tel:") || h.starts_with("javascript:") {
        return None;
    }
    Some(h.split(['?', '#']).next().unwrap_or(h).trim_start_matches("./").to_string())
}

/// Resolve `href` relative to the page path within the workspace.
fn join_rel(page: &str, href: &str) -> String {
    if let Some(abs) = href.strip_prefix('/') {
        return abs.to_string();
    }
    let dir = page.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
    let joined = format!("{dir}{href}");
    let mut parts: Vec<&str> = vec![];
    for seg in joined.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "" | "." => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn missing_local(conv: &str, page: &str, hrefs: &[String]) -> Vec<String> {
    let mut out = vec![];
    for h in hrefs {
        if let Some(l) = local_ref(h) {
            let rel = join_rel(page, &l);
            let rel = if rel.is_empty() || rel.ends_with('/') { format!("{rel}index.html") } else { rel };
            match workspace::resolve(conv, &rel) {
                Ok(p) if p.exists() => {}
                _ => out.push(h.clone()),
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Turn a probe report into concise text for a small model.
pub fn summarize(r: &Value, conv: &str, page: &str) -> String {
    let arr = |k: &str| -> Vec<String> {
        r.get(k).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default()
    };
    let mut out = vec![];
    if let Some(a) = r.get("action").and_then(|a| a.as_str()) {
        out.push(format!("Action: {a}"));
    }
    out.push(format!(
        "Page {} ({}px wide), title \"{}\"",
        r.get("url").and_then(|u| u.as_str()).unwrap_or(page),
        r.get("viewport").and_then(|v| v.as_u64()).unwrap_or(0),
        r.get("title").and_then(|t| t.as_str()).unwrap_or("")
    ));
    if let Some(q) = r.get("query").and_then(|q| q.as_str()) {
        out.push(format!("Query `{q}`: {} matches", r.get("matches").and_then(|m| m.as_u64()).unwrap_or(0)));
        if let Some(res) = r.get("results").and_then(|x| x.as_array()) {
            for x in res {
                out.push(format!("- {}", x));
            }
        }
        return out.join("\n");
    }
    // Tauri's own scripts are denied in this window by design; that's not the page's fault.
    let errors: Vec<String> = arr("errors").into_iter().filter(|e| !e.contains("agentbrowser")).collect();
    if errors.is_empty() {
        out.push("JavaScript errors: none".into());
    } else {
        out.push(format!("JavaScript errors ({}):", errors.len()));
        out.extend(errors.iter().take(8).map(|e| format!("  ✗ {e}")));
    }
    let failed = arr("failed");
    if !failed.is_empty() {
        out.push(format!("Failed to load: {}", failed.join(", ")));
    }
    let loading = arr("stillLoading");
    if r.get("stillLoading").is_some() {
        out.push(format!(
            "Still loading after 6 s (internet resources are slow or unavailable offline){}. Prefer local CSS/SVG over CDNs and remote images.",
            if loading.is_empty() { String::new() } else { format!(": {}", loading.join(", ")) }
        ));
    }
    let broken = arr("brokenImages");
    if !broken.is_empty() {
        out.push(format!("Broken images: {}", broken.join(", ")));
    }
    let missing = missing_local(conv, page, &arr("links"));
    if !missing.is_empty() {
        out.push(format!("Links to missing files: {}", missing.join(", ")));
    }
    let vw = r.get("viewport").and_then(|v| v.as_u64()).unwrap_or(0);
    let sw = r.get("scrollWidth").and_then(|v| v.as_u64()).unwrap_or(0);
    if vw > 0 && sw > vw + 2 {
        let culprits = arr("overflowing");
        out.push(format!(
            "Layout: page is {sw}px wide but the window is {vw}px (horizontal scrolling){}",
            if culprits.is_empty() { String::new() } else { format!("; too wide: {}", culprits.join(", ")) }
        ));
    } else {
        out.push("Layout: fits the window width".into());
    }
    if !r.get("hasViewportMeta").and_then(|v| v.as_bool()).unwrap_or(true) {
        out.push("Missing <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"> (bad on phones)".into());
    }
    let no_alt = r.get("imgsNoAlt").and_then(|v| v.as_u64()).unwrap_or(0);
    if no_alt > 0 {
        out.push(format!("Accessibility: {no_alt} images without alt text"));
    }
    let heads = arr("headings");
    if heads.is_empty() {
        out.push("Headings: none".into());
    } else {
        out.push(format!("Headings: {}", heads.join(" | ")));
    }
    let buttons = arr("buttons");
    if !buttons.is_empty() {
        out.push(format!("Buttons: {}", buttons.join(", ")));
    }
    let logs: Vec<String> = arr("logs").into_iter().filter(|l| !l.starts_with("error:")).take(5).collect();
    if !logs.is_empty() {
        out.push(format!("Console: {}", logs.join(" / ")));
    }
    let text = r.get("text").and_then(|t| t.as_str()).unwrap_or("");
    out.push(format!("Visible text (start): {}", text.chars().take(600).collect::<String>()));
    out.join("\n")
}

/// Fallback when no live browser is available (tests, headless): check files and references.
pub fn static_check(conv: &str, page: &str) -> Result<String> {
    let p = workspace::resolve(conv, page)?;
    let html = std::fs::read_to_string(&p).map_err(|_| anyhow!("{page} does not exist in the workspace"))?;
    let mut refs = vec![];
    for attr in ["src=\"", "href=\"", "src='", "href='"] {
        let q = attr.chars().last().unwrap();
        let mut rest = html.as_str();
        while let Some(i) = rest.find(attr) {
            rest = &rest[i + attr.len()..];
            if let Some(j) = rest.find(q) {
                refs.push(rest[..j].to_string());
                rest = &rest[j..];
            }
        }
    }
    let missing = missing_local(conv, page, &refs);
    let title = html.split("<title>").nth(1).and_then(|t| t.split("</title>").next()).unwrap_or("").trim().to_string();
    let lower = html.to_lowercase();
    let mut out = vec![format!("Static check of {page} (live browser unavailable), title \"{title}\"")];
    out.push(if missing.is_empty() { "All local files referenced exist.".into() } else { format!("Missing files referenced: {}", missing.join(", ")) });
    for tag in ["html", "body", "head"] {
        if lower.contains(&format!("<{tag}")) && !lower.contains(&format!("</{tag}>")) {
            out.push(format!("Unclosed <{tag}> tag"));
        }
    }
    if !lower.contains("name=\"viewport\"") && !lower.contains("name='viewport'") {
        out.push("Missing viewport meta tag".into());
    }
    let text = html2text::from_read(html.as_bytes(), 120).unwrap_or_default();
    out.push(format!("Text (start): {}", text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(500).collect::<String>()));
    Ok(out.join("\n"))
}

// ---------------- live (Tauri) implementation ----------------

/// Window calls (build, navigate, eval) block until the UI thread answers. Run them off the async
/// runtime with a deadline, so a busy or hung UI can never freeze the agent loop.
pub const UI_CALL_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn on_ui<F>(f: F) -> Result<()>
where
    F: FnOnce() -> Result<()> + Send + 'static,
{
    match tokio::time::timeout(UI_CALL_TIMEOUT, tokio::task::spawn_blocking(f)).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => Err(anyhow!("browser task failed: {e}")),
        Err(_) => Err(anyhow!("the browser window did not respond within {} s", UI_CALL_TIMEOUT.as_secs())),
    }
}

/// Result for the model when the live browser can't be used: say so once, plus the static check.
fn unresponsive(conv: &str, page: &str, e: &anyhow::Error) -> String {
    let fallback = static_check(conv, page).unwrap_or_default();
    format!("Live browser unavailable ({e}). Don't retry browser tools this turn.\n{fallback}")
}

pub struct LiveBrowser {
    lock: tokio::sync::Mutex<Option<(String, String)>>, // current (conversation, page)
}

impl Default for LiveBrowser {
    fn default() -> Self {
        LiveBrowser { lock: tokio::sync::Mutex::new(None) }
    }
}

const LABEL: &str = "agentbrowser";

impl LiveBrowser {
    fn window(app: &tauri::AppHandle, first_url: &str, width: u32) -> Result<tauri::WebviewWindow> {
        use tauri::Manager;
        if let Some(w) = app.get_webview_window(LABEL) {
            return Ok(w);
        }
        let url: tauri::Url = first_url.parse()?;
        let w = tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::External(url))
            .title("Jackson's browser")
            .inner_size(width as f64, 800.0)
            // A never-shown GTK window has no size (innerWidth = 0), which breaks layout checks.
            // Show it without focus, then minimize: it keeps a real viewport but stays out of the way.
            .visible(true)
            .focused(false)
            .skip_taskbar(true)
            .initialization_script_for_all_frames(PROBE_JS)
            // Own WebKit context (separate web process): a busy chat window can't stall test pages.
            .data_directory(crate::db::data_dir().join("agentbrowser"))
            .build()?;
        let _ = w.minimize();
        Ok(w)
    }

    pub async fn run(&self, app: &tauri::AppHandle, preview: &PreviewServer, req: BrowserRequest) -> Result<String> {
        let mut cur = self.lock.lock().await;
        let id = crate::db::new_id();
        let conv = req.conversation_id.clone();
        let (page, rx) = match &req.action {
            BrowserAction::Open { path, width } => {
                let rel = workspace::clean_rel(if path.trim().is_empty() { "index.html" } else { path })?;
                let rel = rel.to_string_lossy().replace('\\', "/");
                if !workspace::resolve(&conv, &rel)?.exists() {
                    bail!("{rel} does not exist in the workspace. Create it with ws_write_file first");
                }
                let width = (*width).clamp(320, 1920);
                // The page runs inside an iframe of the requested width (see preview.rs).
                let url = preview.frame_url(&conv, &rel, width, &id);
                let rx = preview.expect_report(&id);
                let app2 = app.clone();
                let opened = on_ui(move || {
                    let existed = { use tauri::Manager; app2.get_webview_window(LABEL).is_some() };
                    let w = Self::window(&app2, &url, 1920.min(width.max(1280)))?;
                    if existed {
                        w.navigate(url.parse()?)?;
                    }
                    Ok(())
                })
                .await;
                if let Err(e) = opened {
                    preview.cancel_report(&id);
                    return Ok(unresponsive(&conv, &rel, &e));
                }
                *cur = Some((conv.clone(), rel.clone()));
                (rel, rx)
            }
            action => {
                let (c, p) = cur.clone().ok_or_else(|| anyhow!("no page is open; call browser_open first"))?;
                if c != conv {
                    bail!("no page is open in this chat; call browser_open first");
                }
                use tauri::Manager;
                let w = app.get_webview_window(LABEL).ok_or_else(|| anyhow!("browser closed; call browser_open again"))?;
                let rx = preview.expect_report(&id);
                // Run inside the page's iframe (same origin as the wrapper).
                let code = action_js(&id, action)?;
                let script = format!(
                    "(() => {{ const f = document.getElementById('__jframe'); const W = f ? f.contentWindow : window; W.eval({}); }})()",
                    js_str(&code)
                );
                if let Err(e) = on_ui(move || Ok(w.eval(script)?)).await {
                    preview.cancel_report(&id);
                    return Ok(unresponsive(&conv, &p, &e));
                }
                (p, rx)
            }
        };
        match tokio::time::timeout(Duration::from_secs(15), rx).await {
            Ok(Ok(report)) => {
                // Navigation (e.g. a clicked link) changes the current page.
                if let Some(u) = report.get("url").and_then(|u| u.as_str()) {
                    let prefix = format!("/{}/{}/", preview.token, conv);
                    if let Some(rel) = u.strip_prefix(&prefix) {
                        *cur = Some((conv.clone(), if rel.is_empty() { "index.html".into() } else { rel.to_string() }));
                    }
                }
                Ok(summarize(&report, &conv, &page))
            }
            _ => {
                preview.cancel_report(&id);
                // Fall back to a static check so the agent still gets something useful.
                let fallback = static_check(&conv, &page).unwrap_or_default();
                Ok(format!("The page did not report back within 15 s (it may be stuck in a loop or very slow). Don't open it again unless you changed the code.\n{fallback}"))
            }
        }
    }
}

pub fn request_json(req: &BrowserRequest) -> Value {
    match &req.action {
        BrowserAction::Open { path, width } => json!({"action": "open", "path": path, "width": width}),
        BrowserAction::Click { selector } => json!({"action": "click", "selector": selector}),
        BrowserAction::Type { selector, .. } => json!({"action": "type", "selector": selector}),
        BrowserAction::Query { selector } => json!({"action": "query", "selector": selector}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarize_reports_slow_resources() {
        let r = json!({"title": "T", "viewport": 1280, "scrollWidth": 1280, "stillLoading": ["https://cdn.tailwindcss.com/"]});
        let s = summarize(&r, "c", "index.html");
        assert!(s.contains("Still loading after 6 s") && s.contains("cdn.tailwindcss.com"), "{s}");
        assert!(!summarize(&json!({"title": "T"}), "c", "index.html").contains("Still loading"));
    }

    #[test]
    fn summarize_flags_problems() {
        let conv = "browser-test";
        workspace::write(conv, "index.html", "<a href='about.html'>x</a>", false).unwrap();
        workspace::write(conv, "css/site.css", "", false).unwrap();
        let r = json!({
            "url": "/tok/browser-test/index.html", "title": "Shop", "viewport": 390, "scrollWidth": 620,
            "hasViewportMeta": false, "headings": ["h1: Welcome"], "links": ["about.html", "css/site.css", "https://x.com", "#top"],
            "buttons": ["Buy"], "imgsNoAlt": 2, "brokenImages": [], "overflowing": ["div.hero"],
            "errors": ["ReferenceError: foo is not defined (script.js:3)"], "failed": ["script js/app.js"], "logs": [], "text": "Welcome to the shop"
        });
        let s = summarize(&r, conv, "index.html");
        assert!(s.contains("ReferenceError"));
        assert!(s.contains("Failed to load: script js/app.js"));
        assert!(s.contains("Links to missing files: about.html"));
        assert!(!s.contains("css/site.css"));
        assert!(s.contains("620px wide but the window is 390px") && s.contains("div.hero"));
        assert!(s.contains("viewport") && s.contains("2 images without alt"));
        workspace::remove_all(conv).unwrap();
    }

    #[test]
    fn static_fallback_and_paths() {
        let conv = "browser-static";
        workspace::write(conv, "index.html", "<html><head><title>Hi</title><link href=\"style.css\"></head><body><script src=\"app.js\"></script></body></html>", false).unwrap();
        workspace::write(conv, "style.css", "", false).unwrap();
        let s = static_check(conv, "index.html").unwrap();
        assert!(s.contains("Missing files referenced: app.js"), "{s}");
        assert_eq!(join_rel("blog/post.html", "../img/a.png"), "img/a.png");
        assert_eq!(join_rel("index.html", "/css/x.css"), "css/x.css");
        assert!(action_js("i", &BrowserAction::Click { selector: "a[href=\"x\"]".into() }).unwrap().contains(r#""a[href=\"x\"]""#));
        workspace::remove_all(conv).unwrap();
    }
}
