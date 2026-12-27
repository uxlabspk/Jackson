//! Markdown → PowerPoint deck. `# ` is the deck title, `## ` starts a slide, `### ` makes columns.
//! Text sits in real layout placeholders, so the deck stays easy to edit. Long slides are shrunk,
//! then split, instead of overflowing.

use super::*;

const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
/// English Metric Units per point; slides are 960 × 540 pt (16:9).
const PT: usize = 12700;
const LEFT: usize = 60;
const WIDTH: usize = 840;
const TOP: usize = 128;
const HEIGHT: usize = 360;
const GAP: usize = 36;
/// Indent per list level; wide enough for "10." at the largest size.
const INDENT: usize = 28;
const SIZES: [usize; 6] = [28, 24, 22, 20, 18, 16];

struct Theme {
    names: &'static [&'static str],
    dark: &'static str,
    accents: [&'static str; 6],
}

const THEMES: &[Theme] = &[
    Theme { names: &["navy", "blue", "ocean", "corporate", "default"], dark: "1B2A49", accents: ["2F6DB5", "E08E2B", "3A9188", "B5475B", "7A62B3", "6B7A8F"] },
    Theme { names: &["forest", "green", "nature"], dark: "1E3B2F", accents: ["3B8258", "D9A227", "3F7CAC", "B4532A", "7D6B91", "6C7F73"] },
    Theme { names: &["sunset", "warm", "orange", "red"], dark: "4A2320", accents: ["C4532D", "E0A030", "4F7D8C", "8C3B4A", "7B8B4F", "8C7468"] },
    Theme { names: &["plum", "purple", "violet"], dark: "33234F", accents: ["7550B0", "D9822B", "3C8D9E", "B8457A", "5E8C4A", "7B7391"] },
    Theme { names: &["mono", "minimal", "black", "dark", "gray", "grey"], dark: "202327", accents: ["4A5058", "C2572B", "3E7CB1", "7A8450", "8A5A83", "8A9099"] },
];

#[derive(Default, Clone, Debug)]
struct Slide {
    title: String,
    /// Section divider or deck title: dark, large text, `body` is the subtitle.
    cover: bool,
    section: bool,
    body: Vec<Block>,
    notes: Vec<String>,
}

struct Deck {
    theme: usize,
    slides: Vec<Slide>,
}

/// "Slide 3: Results" → "Results"
fn clean_title(t: &str) -> String {
    let t = plain(t);
    let low = t.to_lowercase();
    if let Some(rest) = low.strip_prefix("slide ") {
        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        let tail = &t[t.len() - rest.len() + digits..];
        if digits > 0 && tail.trim_start().starts_with([':', '-', '–', '.']) {
            return tail.trim_start().trim_start_matches([':', '-', '–', '.']).trim().to_string();
        }
    }
    t.trim().to_string()
}

fn parse(source: &str) -> Deck {
    let mut theme = 0;
    let mut meta_title = None;
    let mut subtitle = None;
    let mut text = String::new();
    let mut lines = source.trim_start().lines().peekable();
    let front = lines.peek().map(|l| l.trim() == "---").unwrap_or(false);
    let mut in_front = false;
    for (i, l) in lines.enumerate() {
        if front && l.trim() == "---" && (i == 0 || in_front) {
            in_front = i == 0;
            continue;
        }
        let (k, v) = l.split_once(':').map(|(k, v)| (k.trim().to_lowercase(), v.trim().trim_matches(['"', '\'']))).unwrap_or_default();
        if k == "theme" && v.len() < 40 {
            let v = v.to_lowercase();
            theme = THEMES.iter().position(|t| t.names.iter().any(|n| v.contains(n))).unwrap_or(0);
            continue;
        }
        if in_front {
            match k.as_str() {
                "title" => meta_title = Some(v.to_string()),
                "subtitle" => subtitle = Some(v.to_string()),
                _ => {}
            }
            continue;
        }
        // Notes always start their own paragraph, even right under a bullet.
        if is_notes(l).is_some() {
            text.push('\n');
        }
        text.push_str(l);
        text.push('\n');
    }
    let blocks = parse_lines(&text, false);
    let level = |b: &Block| if let Block::Heading(l, _) = b { Some(*l) } else { None };
    let has_title = meta_title.is_some() || (level(blocks.first().unwrap_or(&Block::PageBreak)) == Some(1) && blocks.iter().skip(1).any(|b| level(b).is_some()));
    // Slides normally start at `##`; cope with decks that only use `#` or only `###`.
    let rest = blocks.iter().skip(usize::from(has_title && meta_title.is_none()));
    let slide_level = if blocks.iter().any(|b| level(b) == Some(2)) { 2 } else { rest.filter_map(level).min().unwrap_or(1) };
    let mut slides: Vec<Slide> = vec![];
    if let Some(t) = meta_title {
        slides.push(Slide { title: clean_title(&t), cover: true, ..Default::default() });
    }
    let mut noting = false;
    for (i, b) in blocks.into_iter().enumerate() {
        match b {
            Block::Heading(l, t) if l <= slide_level => {
                noting = false;
                let title = clean_title(&t);
                // Front matter plus the same `# title` again: one cover, not two.
                if slides.len() == 1 && slides[0].cover && slides[0].title == title {
                    continue;
                }
                slides.push(Slide { title, cover: has_title && i == 0 && slides.is_empty(), ..Default::default() });
            }
            Block::PageBreak => {}
            b => {
                if slides.is_empty() {
                    slides.push(Slide::default());
                }
                let s = slides.last_mut().unwrap();
                if let Block::Para(t) = &b {
                    if let Some(n) = is_notes(t) {
                        noting = true;
                        s.notes.extend((!n.is_empty()).then(|| plain(n)));
                        continue;
                    }
                }
                match b {
                    Block::Para(t) | Block::Item { text: t, .. } | Block::Quote(t) if noting => s.notes.push(plain(&t)),
                    b => s.body.push(b),
                }
            }
        }
    }
    if let (Some(sub), Some(s)) = (subtitle, slides.first_mut()) {
        if s.cover && s.body.is_empty() {
            s.body.push(Block::Para(sub));
        }
    }
    // Points written as plain lines, without "- ": show them as the bullets they are.
    for s in slides.iter_mut().filter(|s| !s.cover) {
        let lines = s.body.iter().filter(|b| matches!(b, Block::Para(_))).count();
        if lines >= 2 && s.body.iter().all(|b| matches!(b, Block::Para(_) | Block::Quote(_))) {
            for b in s.body.iter_mut() {
                if let Block::Para(t) = b {
                    *b = Block::Item { level: 0, number: None, text: std::mem::take(t) };
                }
            }
        }
    }
    let n = slides.len();
    for (i, s) in slides.iter_mut().enumerate() {
        // A heading with nothing under it divides the deck.
        if !s.cover && s.body.is_empty() && n > 1 {
            s.cover = true;
            s.section = true;
        }
        // A cover with a table or many points is really a content slide.
        if i == 0 && s.cover && (s.body.len() > 4 || s.body.iter().any(|b| matches!(b, Block::Table(_) | Block::Code(_) | Block::Heading(..)))) {
            s.cover = false;
        }
    }
    Deck { theme, slides }
}

fn is_notes(line: &str) -> Option<&str> {
    let t = line.trim().trim_start_matches(['*', '_', '>', ' ']);
    let low = t.to_lowercase();
    ["speaker notes:", "speaker note:", "notes:", "note:"]
        .iter()
        .find(|p| low.starts_with(*p))
        .map(|p| t[p.len()..].trim_start_matches(['*', '_']).trim())
}

// ---------------- text fitting ----------------

#[derive(Clone, Debug)]
struct Para {
    text: String,
    level: usize,
    bullet: Option<Option<usize>>,
    bold: bool,
    italic: bool,
    mono: bool,
}

fn paras(blocks: &[Block]) -> Vec<Para> {
    let base = Para { text: String::new(), level: 0, bullet: None, bold: false, italic: false, mono: false };
    let mut out = vec![];
    for b in blocks {
        match b {
            Block::Heading(_, t) => out.push(Para { text: t.clone(), bold: true, ..base.clone() }),
            Block::Para(t) => out.push(Para { text: t.clone(), ..base.clone() }),
            Block::Item { level, number, text } => out.push(Para { text: text.clone(), level: *level, bullet: Some(*number), ..base.clone() }),
            Block::Quote(t) => out.push(Para { text: t.clone(), italic: true, ..base.clone() }),
            Block::Code(t) => out.extend(t.lines().map(|l| Para { text: l.to_string(), mono: true, ..base.clone() })),
            _ => {}
        }
    }
    out
}

fn para_size(p: &Para, size: usize) -> usize {
    if p.mono { size.min(16) } else { size - 2 * p.level.min(2) }
}

/// Estimated height in points (average glyph is about half the font size wide).
fn height(ps: &[Para], width: usize, size: usize) -> usize {
    ps.iter()
        .map(|p| {
            let sz = para_size(p, size);
            let w = width.saturating_sub(if p.bullet.is_some() { INDENT * (p.level + 1) } else { 0 }).max(60);
            let per_line = (w * 100 / (sz * if p.mono { 60 } else { 51 })).max(1);
            let n = plain(&p.text).chars().count().max(1);
            n.div_ceil(per_line) * sz * 12 / 10 + if p.mono { 0 } else { 8 }
        })
        .sum()
}

fn fit(ps: &[Para], width: usize, h: usize) -> Option<usize> {
    SIZES.into_iter().find(|s| height(ps, width, *s) <= h)
}

// ---------------- laid-out slides ----------------

enum Shape {
    Text { x: usize, y: usize, w: usize, h: usize, size: usize, paras: Vec<Para> },
    Table { x: usize, y: usize, w: usize, size: usize, rows: Vec<Vec<String>>, heights: Vec<usize> },
}

struct Page {
    title: String,
    cover: bool,
    section: bool,
    subtitle: String,
    shapes: Vec<Shape>,
    notes: Vec<String>,
}

fn row_height(row: &[String], widths: &[usize], size: usize) -> usize {
    let lines = row
        .iter()
        .zip(widths)
        .map(|(c, w)| plain(c).chars().count().max(1).div_ceil((w.saturating_sub(14) * 100 / (size * 53)).max(1)))
        .max()
        .unwrap_or(1);
    lines * size * 12 / 10 + 12
}

fn layout(s: &Slide) -> Vec<Page> {
    let page = |shapes| Page { title: s.title.clone(), cover: false, section: false, subtitle: String::new(), shapes, notes: vec![] };
    let mut pages: Vec<Page> = vec![];
    if s.cover {
        let sub = paras(&s.body).into_iter().map(|p| p.text).collect::<Vec<_>>().join("\n");
        pages.push(Page { cover: true, section: s.section, subtitle: sub, ..page(vec![]) });
    } else {
        // `###` groups become columns (2 to 4); text before the first one goes above them.
        let first = s.body.iter().position(|b| matches!(b, Block::Heading(..)));
        let groups: Vec<&[Block]> = first
            .map(|f| {
                let idx: Vec<usize> = (f..s.body.len()).filter(|&i| matches!(s.body[i], Block::Heading(..))).collect();
                idx.iter().enumerate().map(|(k, &a)| &s.body[a..idx.get(k + 1).copied().unwrap_or(s.body.len())]).collect()
            })
            .unwrap_or_default();
        let has_table = s.body.iter().any(|b| matches!(b, Block::Table(_)));
        let columns = (2..=4).contains(&groups.len()) && !has_table;
        let mut done = false;
        if columns {
            let lead = paras(&s.body[..first.unwrap()]);
            let lead_h = if lead.is_empty() { 0 } else { height(&lead, WIDTH, 20) + 8 };
            let w = (WIDTH - GAP * (groups.len() - 1)) / groups.len();
            let cols: Vec<Vec<Para>> = groups.iter().map(|g| paras(g)).collect();
            let avail = HEIGHT.saturating_sub(lead_h);
            // One size for all columns.
            let size = [24, 22, 20, 18, 16, 14].into_iter().find(|z| cols.iter().all(|c| height(c, w, *z) <= avail));
            if let Some(size) = size {
                let mut shapes: Vec<Shape> = cols
                    .into_iter()
                    .enumerate()
                    .map(|(i, paras)| Shape::Text { x: LEFT + i * (w + GAP), y: TOP + lead_h, w, h: avail, size, paras })
                    .collect();
                if !lead.is_empty() {
                    shapes.push(Shape::Text { x: LEFT, y: TOP, w: WIDTH, h: lead_h, size: 20, paras: lead });
                }
                pages.push(page(shapes));
                done = true;
            }
        }
        if !done {
            // Flow text and tables down the slide, starting a new one when it is full.
            let mut y = 0;
            let mut shapes = vec![];
            let mut i = 0;
            while i < s.body.len() {
                if let Block::Table(rows) = &s.body[i] {
                    i += 1;
                    let size = if rows[0].len() > 6 { 12 } else if rows.len() > 9 { 14 } else { 16 };
                    let widths = column_widths(rows, WIDTH);
                    let hs: Vec<usize> = rows.iter().map(|r| row_height(r, &widths, size)).collect();
                    let mut from = 1;
                    loop {
                        let mut to = from;
                        let mut h = hs[0];
                        while to < rows.len() && y + h + hs[to] <= HEIGHT {
                            h += hs[to];
                            to += 1;
                        }
                        // Doesn't fit under the text above: move to a fresh slide. Always place at least one row.
                        if y > 0 && to < rows.len() && (to == from || hs.iter().sum::<usize>() <= HEIGHT) {
                            pages.push(page(std::mem::take(&mut shapes)));
                            y = 0;
                            continue;
                        }
                        if to == from && to < rows.len() {
                            h += hs[to];
                            to += 1;
                        }
                        let pick = |v: usize| v == 0 || (from..to).contains(&v);
                        shapes.push(Shape::Table {
                            x: LEFT,
                            y: TOP + y,
                            w: WIDTH,
                            size,
                            rows: rows.iter().enumerate().filter(|(k, _)| pick(*k)).map(|(_, r)| r.clone()).collect(),
                            heights: hs.iter().enumerate().filter(|(k, _)| pick(*k)).map(|(_, h)| *h).collect(),
                        });
                        y += h + 16;
                        if to >= rows.len() {
                            break;
                        }
                        from = to;
                        pages.push(page(std::mem::take(&mut shapes)));
                        y = 0;
                    }
                    continue;
                }
                let end = (i..s.body.len()).find(|&k| matches!(s.body[k], Block::Table(_))).unwrap_or(s.body.len());
                let mut ps = paras(&s.body[i..end]);
                // Leave room for a following table when the text is short.
                let next_table = end < s.body.len();
                i = end;
                // Once text is split, the remaining parts keep the same size.
                let mut cap = if next_table { 20 } else { SIZES[0] };
                while !ps.is_empty() {
                    let room = HEIGHT.saturating_sub(y);
                    let (n, size) = match fit(&ps, WIDTH, room) {
                        Some(sz) => (ps.len(), sz.min(cap)),
                        None if y > 0 => {
                            pages.push(page(std::mem::take(&mut shapes)));
                            y = 0;
                            continue;
                        }
                        None => {
                            // Split evenly at 20 pt; don't strand sub-points or a lone heading.
                            let total = height(&ps, WIDTH, 20);
                            let share = total / total.div_ceil(room.max(1)).max(1);
                            let fits = (1..=ps.len()).take_while(|&n| height(&ps[..n], WIDTH, 20) <= room).last().unwrap_or(1);
                            let mut n = (1..=fits).find(|&n| height(&ps[..n], WIDTH, 20) >= share).unwrap_or(fits);
                            while n > 1 && n < ps.len() && (ps[n].level > 0 || ps[n - 1].bold) {
                                n -= 1;
                            }
                            cap = 20;
                            (n, 20)
                        }
                    };
                    let rest = ps.split_off(n);
                    let h = height(&ps, WIDTH, size);
                    let last = rest.is_empty() && !next_table;
                    shapes.push(Shape::Text { x: LEFT, y: TOP + y, w: WIDTH, h: if last { room.max(h) } else { h }, size, paras: std::mem::replace(&mut ps, rest) });
                    y += h + 12;
                    if !ps.is_empty() {
                        pages.push(page(std::mem::take(&mut shapes)));
                        y = 0;
                    }
                }
            }
            if !shapes.is_empty() || pages.is_empty() {
                pages.push(page(shapes));
            }
        }
        for p in pages.iter_mut().skip(1) {
            p.title.push_str(" (cont.)");
        }
    }
    pages[0].notes = s.notes.clone();
    pages
}

// ---------------- XML ----------------

fn xfrm(tag: &str, x: usize, y: usize, w: usize, h: usize) -> String {
    format!("<{tag}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></{tag}>", x * PT, y * PT, w * PT, h * PT)
}

struct Links(Vec<String>);

fn runs(text: &str, size: Option<usize>, extra: (bool, bool, bool), color: &str, links: &mut Links) -> String {
    let mut x = String::new();
    for r in inline(text) {
        let mut at = String::from(" lang=\"en-US\"");
        if let Some(s) = size {
            at.push_str(&format!(" sz=\"{}\"", s * 100));
        }
        if r.bold || extra.0 {
            at.push_str(" b=\"1\"");
        }
        if r.italic || extra.1 {
            at.push_str(" i=\"1\"");
        }
        let mut inner = if color.is_empty() { String::new() } else { format!("<a:solidFill><a:schemeClr val=\"{color}\"/></a:solidFill>") };
        // Text boxes and tables don't inherit the slide's font, so it is always named.
        inner.push_str(if r.code || extra.2 { "<a:latin typeface=\"Consolas\"/><a:cs typeface=\"Consolas\"/>" } else { "<a:latin typeface=\"+mn-lt\"/>" });
        if let Some(u) = r.link {
            links.0.push(u);
            inner.push_str(&format!("<a:hlinkClick r:id=\"rIdL{}\"/>", links.0.len()));
        }
        x.push_str(&format!("<a:r><a:rPr{at} dirty=\"0\">{inner}</a:rPr><a:t>{}</a:t></a:r>", esc(&r.text)));
    }
    x
}

fn text_body(ps: &[Para], size: usize, links: &mut Links) -> String {
    let mut x = String::from("<p:txBody><a:bodyPr><a:normAutofit/></a:bodyPr><a:lstStyle/>");
    let mut number = false;
    for p in ps {
        let mar = INDENT * PT;
        let ppr = match p.bullet {
            None => {
                number = false;
                let sp = if p.mono { "<a:spcBef><a:spcPts val=\"0\"/></a:spcBef>" } else { "" };
                format!("<a:pPr marL=\"0\" indent=\"0\">{sp}<a:buNone/></a:pPr>")
            }
            Some(None) => {
                number = false;
                format!("<a:pPr marL=\"{}\" lvl=\"{}\" indent=\"-{mar}\"/>", mar * (p.level + 1), p.level)
            }
            Some(Some(n)) => {
                let start = if number || n == 1 { String::new() } else { format!(" startAt=\"{n}\"") };
                number = p.level == 0;
                format!("<a:pPr marL=\"{}\" lvl=\"{}\" indent=\"-{mar}\"><a:buFont typeface=\"+mj-lt\"/><a:buAutoNum type=\"arabicPeriod\"{start}/></a:pPr>", mar * (p.level + 1), p.level)
            }
        };
        x.push_str(&format!("<a:p>{ppr}{}</a:p>", runs(&p.text, Some(para_size(p, size)), (p.bold, p.italic, p.mono), if p.bold { "accent1" } else { "tx1" }, links)));
    }
    x + "</p:txBody>"
}

fn placeholder(id: usize, name: &str, ph: &str, sppr: &str, body: &str) -> String {
    format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr>{}</p:cNvSpPr><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr>{sppr}</p:spPr>{body}</p:sp>", if ph.is_empty() { "" } else { "<a:spLocks noGrp=\"1\"/>" })
}

const TREE: &str = "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>";
const SLD_NUM: &str = "<a:p><a:fld id=\"{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}\" type=\"slidenum\"><a:rPr lang=\"en-US\"/><a:t>‹#›</a:t></a:fld><a:endParaRPr lang=\"en-US\"/></a:p>";

#[allow(clippy::too_many_arguments)]
fn table_xml(id: usize, x: usize, y: usize, w: usize, size: usize, rows: &[Vec<String>], heights: &[usize], links: &mut Links) -> String {
    let widths = column_widths(rows, w);
    let num = numeric_columns(rows);
    let mut t = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Table {id}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\"/><a:tblGrid>",
        xfrm("p:xfrm", x, y, w, heights.iter().sum())
    );
    for c in &widths {
        t.push_str(&format!("<a:gridCol w=\"{}\"/>", c * PT));
    }
    t.push_str("</a:tblGrid>");
    for (i, r) in rows.iter().enumerate() {
        t.push_str(&format!("<a:tr h=\"{}\">", heights[i] * PT));
        for (c, cell) in r.iter().enumerate() {
            let algn = if num[c] { " algn=\"r\"" } else { "" };
            let none = |s: &str| format!("<a:{s} w=\"0\"><a:noFill/></a:{s}>");
            let line = "<a:lnB w=\"9525\"><a:solidFill><a:srgbClr val=\"D5DAE1\"/></a:solidFill></a:lnB>";
            let fill = if i == 0 { "<a:solidFill><a:schemeClr val=\"tx2\"/></a:solidFill>" } else { "<a:noFill/>" };
            t.push_str(&format!(
                "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr{algn}/>{}<a:endParaRPr lang=\"en-US\" sz=\"{}\"/></a:p></a:txBody><a:tcPr marL=\"88900\" marR=\"88900\" marT=\"63500\" marB=\"63500\" anchor=\"ctr\">{}{}{}{line}{fill}</a:tcPr></a:tc>",
                runs(cell, Some(size), (i == 0, false, false), if i == 0 { "bg1" } else { "tx1" }, links),
                size * 100, none("lnL"), none("lnR"), none("lnT"),
            ));
        }
        t.push_str("</a:tr>");
    }
    t + "</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
}

/// Slide XML and the layout number it uses.
fn slide_xml(p: &Page, links: &mut Links) -> (String, usize) {
    let simple = |text: &str, links: &mut Links, size: Option<usize>| {
        let ps: String = text.split('\n').map(|t| format!("<a:p>{}</a:p>", runs(t, size, (false, false, false), "", links))).collect();
        format!("<p:txBody><a:bodyPr><a:normAutofit/></a:bodyPr><a:lstStyle/>{ps}</p:txBody>")
    };
    let long = p.title.chars().count();
    let mut x = String::new();
    let layout = if p.cover {
        let size = if long > 70 { Some(32) } else if long > 40 { Some(38) } else { None };
        x += &placeholder(2, "Title", if p.section { "<p:ph type=\"title\"/>" } else { "<p:ph type=\"ctrTitle\"/>" }, "", &simple(&p.title, links, size));
        if !p.subtitle.is_empty() {
            x += &placeholder(3, "Subtitle", if p.section { "<p:ph type=\"body\" idx=\"1\"/>" } else { "<p:ph type=\"subTitle\" idx=\"1\"/>" }, "", &simple(&p.subtitle, links, None));
        }
        if p.section { 3 } else { 1 }
    } else {
        let size = if long > 90 { Some(22) } else if long > 55 { Some(26) } else { None };
        x += &placeholder(2, "Title", "<p:ph type=\"title\"/>", "", &simple(&p.title, links, size));
        let texts = p.shapes.iter().filter(|s| matches!(s, Shape::Text { .. })).count();
        let two = texts == 2 && p.shapes.len() == 2 && matches!(p.shapes[1], Shape::Text { x, .. } if x > LEFT);
        let mut n = 0;
        for (i, s) in p.shapes.iter().enumerate() {
            let id = i + 3;
            match s {
                Shape::Text { x: sx, y, w, h, size, paras } => {
                    n += 1;
                    let ph = match (n, two) {
                        (1, _) => "<p:ph idx=\"1\"/>",
                        (2, true) => "<p:ph sz=\"half\" idx=\"2\"/>",
                        _ => "",
                    };
                    let whole = *y == TOP && (two || (*w == WIDTH && *h == HEIGHT));
                    let geo = if whole && !ph.is_empty() { String::new() } else { xfrm("a:xfrm", *sx, *y, *w, *h) + if ph.is_empty() { "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>" } else { "" } };
                    let mut body = text_body(paras, *size, links);
                    if ph.is_empty() {
                        // Plain text boxes don't inherit the placeholder's bullets and margins.
                        body = body
                            .replace("<a:bodyPr>", "<a:bodyPr wrap=\"square\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\">")
                            .replace(&format!("indent=\"-{}\"/>", INDENT * PT), &format!("indent=\"-{}\"><a:spcBef><a:spcPts val=\"800\"/></a:spcBef><a:buClr><a:schemeClr val=\"accent1\"/></a:buClr><a:buFont typeface=\"Arial\"/><a:buChar char=\"•\"/></a:pPr>", INDENT * PT));
                    }
                    x += &placeholder(id, &format!("Content {n}"), ph, &geo, &body);
                }
                Shape::Table { x: sx, y, w, size, rows, heights } => x += &table_xml(id, *sx, *y, *w, *size, rows, heights, links),
            }
        }
        x += &placeholder(90, "Slide Number", "<p:ph type=\"sldNum\" sz=\"quarter\" idx=\"12\"/>", "", &format!("<p:txBody><a:bodyPr/><a:lstStyle/>{SLD_NUM}</p:txBody>"));
        if n == 0 { 5 } else if two { 4 } else { 2 }
    };
    (format!("<p:sld {NS}><p:cSld><p:spTree>{TREE}{x}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"), layout)
}

fn theme_xml(t: &Theme) -> String {
    let c = |n: &str, v: &str| format!("<a:{n}><a:srgbClr val=\"{v}\"/></a:{n}>");
    let acc: String = t.accents.iter().enumerate().map(|(i, v)| c(&format!("accent{}", i + 1), v)).collect();
    let font = "<a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>";
    let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let ln = format!("<a:ln w=\"9525\">{fill}</a:ln>");
    let eff = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    format!(
        "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Jackson\"><a:themeElements><a:clrScheme name=\"Jackson\">{}{}{}{}{acc}{}{}</a:clrScheme><a:fontScheme name=\"Jackson\"><a:majorFont>{font}</a:majorFont><a:minorFont>{font}</a:minorFont></a:fontScheme><a:fmtScheme name=\"Jackson\"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst><a:lnStyleLst>{ln}{ln}{ln}</a:lnStyleLst><a:effectStyleLst>{eff}{eff}{eff}</a:effectStyleLst><a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>",
        c("dk1", "24292F"), c("lt1", "FFFFFF"), c("dk2", t.dark), c("lt2", "EEF1F5"), c("hlink", t.accents[0]), c("folHlink", t.accents[4])
    )
}

fn empty_body(style: &str, anchor: &str) -> String {
    format!("<p:txBody><a:bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"{anchor}\"><a:normAutofit/></a:bodyPr><a:lstStyle>{style}</a:lstStyle><a:p><a:r><a:rPr lang=\"en-US\"/><a:t>Click to edit</a:t></a:r></a:p></p:txBody>")
}

const CLR_MAP: &str = "bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"";

fn sld_num(idx: &str) -> String {
    let style = "<a:lvl1pPr algn=\"r\"><a:defRPr sz=\"1200\"><a:solidFill><a:srgbClr val=\"7A8594\"/></a:solidFill></a:defRPr></a:lvl1pPr>";
    placeholder(90, "Slide Number", &format!("<p:ph type=\"sldNum\" sz=\"quarter\"{idx}/>"), &(xfrm("a:xfrm", 800, 500, 100, 20) + "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>"), &format!("<p:txBody><a:bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"ctr\"/><a:lstStyle>{style}</a:lstStyle>{SLD_NUM}</p:txBody>"))
}

fn master_xml() -> String {
    let rect = "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>";
    let title = placeholder(2, "Title", "<p:ph type=\"title\"/>", &(xfrm("a:xfrm", LEFT, 40, WIDTH, 72) + rect), &empty_body("", "b"));
    let body = placeholder(3, "Body", "<p:ph type=\"body\" idx=\"1\"/>", &(xfrm("a:xfrm", LEFT, TOP, WIDTH, HEIGHT) + rect), &empty_body("", "t"));
    let lvls: String = (0..9)
        .map(|i| format!("<a:lvl{}pPr marL=\"{}\" indent=\"-{}\" algn=\"l\"><a:lnSpc><a:spcPct val=\"100000\"/></a:lnSpc><a:spcBef><a:spcPts val=\"800\"/></a:spcBef><a:buClr><a:schemeClr val=\"accent1\"/></a:buClr><a:buFont typeface=\"Arial\"/><a:buChar char=\"{}\"/><a:defRPr sz=\"{}\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+mn-lt\"/></a:defRPr></a:lvl{}pPr>", i + 1, INDENT * PT * (i + 1), INDENT * PT, if i % 2 == 0 { "•" } else { "–" }, [2400, 2200, 2000, 1800][i.min(3)], i + 1))
        .collect();
    let ids: String = (1..=5).map(|i| format!("<p:sldLayoutId id=\"{}\" r:id=\"rId{i}\"/>", 2147483648u64 + i)).collect();
    format!(
        "<p:sldMaster {NS}><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{TREE}{title}{body}{}</p:spTree></p:cSld><p:clrMap {CLR_MAP}/><p:sldLayoutIdLst>{ids}</p:sldLayoutIdLst><p:txStyles><p:titleStyle><a:lvl1pPr algn=\"l\"><a:lnSpc><a:spcPct val=\"95000\"/></a:lnSpc><a:buNone/><a:defRPr sz=\"3200\" b=\"1\"><a:solidFill><a:schemeClr val=\"tx2\"/></a:solidFill><a:latin typeface=\"+mj-lt\"/></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle>{lvls}</p:bodyStyle><p:otherStyle><a:defPPr><a:defRPr lang=\"en-US\"/></a:defPPr></p:otherStyle></p:txStyles></p:sldMaster>",
        sld_num(" idx=\"4\"")
    )
}

/// 1 title, 2 content, 3 section, 4 two columns, 5 title only.
fn layout_xml(n: usize) -> String {
    let (ty, name) = [("title", "Title Slide"), ("obj", "Title and Content"), ("secHead", "Section Header"), ("twoObj", "Two Content"), ("titleOnly", "Title Only")][n - 1];
    let dark = n == 1 || n == 3;
    let white = |size: usize, bold: bool, color: &str| format!("<a:lvl1pPr marL=\"0\" indent=\"0\" algn=\"l\"><a:buNone/><a:defRPr sz=\"{size}\" b=\"{}\"><a:solidFill>{color}</a:solidFill></a:defRPr></a:lvl1pPr>", u8::from(bold));
    let bg1 = "<a:schemeClr val=\"bg1\"/>";
    let soft = "<a:schemeClr val=\"bg1\"><a:alpha val=\"80000\"/></a:schemeClr>";
    let shapes = if dark {
        let (t, s) = if n == 1 { ("ctrTitle", "subTitle") } else { ("title", "body") };
        let size = if n == 1 { 4800 } else { 4000 };
        placeholder(2, "Title", &format!("<p:ph type=\"{t}\"/>"), &xfrm("a:xfrm", 80, 130, 800, 160), &empty_body(&white(size, true, bg1), "b"))
            + &placeholder(3, "Subtitle", &format!("<p:ph type=\"{s}\" idx=\"1\"/>"), &xfrm("a:xfrm", 80, 306, 800, 110), &empty_body(&white(2200, false, soft), "t"))
    } else {
        let half = (WIDTH - GAP) / 2;
        let plain_body = "<p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang=\"en-US\"/><a:t>Click to edit</a:t></a:r></a:p></p:txBody>";
        let mut x = placeholder(2, "Title", "<p:ph type=\"title\"/>", "", plain_body);
        match n {
            2 => x += &placeholder(3, "Content", "<p:ph idx=\"1\"/>", "", plain_body),
            4 => {
                x += &placeholder(3, "Content 1", "<p:ph sz=\"half\" idx=\"1\"/>", &xfrm("a:xfrm", LEFT, TOP, half, HEIGHT), plain_body);
                x += &placeholder(4, "Content 2", "<p:ph sz=\"half\" idx=\"2\"/>", &xfrm("a:xfrm", LEFT + half + GAP, TOP, half, HEIGHT), plain_body);
            }
            _ => {}
        }
        x + &sld_num(" idx=\"12\"")
    };
    let bg = if dark { "<p:bg><p:bgPr><a:solidFill><a:schemeClr val=\"tx2\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>" } else { "" };
    format!("<p:sldLayout {NS} type=\"{ty}\" preserve=\"1\"><p:cSld name=\"{name}\">{bg}<p:spTree>{TREE}{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>")
}

fn notes_shapes(text: Option<&[String]>) -> String {
    let body = match text {
        Some(ps) => format!("<p:txBody><a:bodyPr/><a:lstStyle/>{}</p:txBody>", ps.iter().map(|t| format!("<a:p><a:r><a:rPr lang=\"en-US\"/><a:t>{}</a:t></a:r></a:p>", esc(t))).collect::<String>()),
        None => "<p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang=\"en-US\"/><a:t>Notes</a:t></a:r></a:p></p:txBody>".into(),
    };
    let geo = |x: usize, y: usize, w: usize, h: usize| if text.is_some() { String::new() } else { xfrm("a:xfrm", x, y, w, h) + "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>" };
    let img = format!("<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\"{}/></p:nvPr></p:nvSpPr><p:spPr>{}</p:spPr></p:sp>", if text.is_some() { "" } else { " idx=\"2\"" }, geo(54, 60, 432, 243));
    format!("{TREE}{img}{}", placeholder(3, "Notes", if text.is_some() { "<p:ph type=\"body\" idx=\"1\"/>" } else { "<p:ph type=\"body\" sz=\"quarter\" idx=\"3\"/>" }, &geo(54, 330, 432, 330), &body))
}

pub fn build(source: &str) -> Result<Built> {
    let deck = parse(source);
    let pages: Vec<Page> = deck.slides.iter().flat_map(layout).collect();
    if pages.is_empty() {
        anyhow::bail!("the deck is empty; write it as Markdown with '# Title' and '## Slide title' headings");
    }
    if pages.len() > 100 {
        anyhow::bail!("that is {} slides; keep decks under 100", pages.len());
    }
    let theme = &THEMES[deck.theme];
    let ct = |s: &str| format!("application/vnd.openxmlformats-officedocument.presentationml.{s}+xml");
    let theme_ct = "application/vnd.openxmlformats-officedocument.theme+xml";
    let has_notes = pages.iter().any(|p| !p.notes.is_empty());
    let mut p = Package::default();
    let n = pages.len();
    let ids: String = (0..n).map(|i| format!("<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 256 + i, i + 10)).collect();
    let nm = if has_notes { "<p:notesMasterIdLst><p:notesMasterId r:id=\"rId2\"/></p:notesMasterIdLst>" } else { "" };
    p.add("ppt/presentation.xml", &ct("presentation.main"), format!("<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>{nm}<p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx=\"12192000\" cy=\"6858000\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>"));
    let mut rels: Vec<(String, &str, String)> = vec![("rId1".into(), "slideMaster", "slideMasters/slideMaster1.xml".into()), ("rId3".into(), "theme", "theme/theme1.xml".into())];
    if has_notes {
        rels.push(("rId2".into(), "notesMaster", "notesMasters/notesMaster1.xml".into()));
    }
    rels.extend((0..n).map(|i| (format!("rId{}", i + 10), "slide", format!("slides/slide{}.xml", i + 1))));
    p.rels("ppt/_rels/presentation.xml.rels", &rels);
    p.add("ppt/theme/theme1.xml", theme_ct, theme_xml(theme));
    p.add("ppt/slideMasters/slideMaster1.xml", &ct("slideMaster"), master_xml());
    let mut mrels: Vec<(String, &str, String)> = (1..=5).map(|i| (format!("rId{i}"), "slideLayout", format!("../slideLayouts/slideLayout{i}.xml"))).collect();
    mrels.push(("rId6".into(), "theme", "../theme/theme1.xml".into()));
    p.rels("ppt/slideMasters/_rels/slideMaster1.xml.rels", &mrels);
    for i in 1..=5 {
        p.add(&format!("ppt/slideLayouts/slideLayout{i}.xml"), &ct("slideLayout"), layout_xml(i));
        p.rels(&format!("ppt/slideLayouts/_rels/slideLayout{i}.xml.rels"), &[("rId1".into(), "slideMaster", "../slideMasters/slideMaster1.xml".into())]);
    }
    if has_notes {
        p.add("ppt/theme/theme2.xml", theme_ct, theme_xml(theme));
        p.add("ppt/notesMasters/notesMaster1.xml", &ct("notesMaster"), format!("<p:notesMaster {NS}><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{}</p:spTree></p:cSld><p:clrMap {CLR_MAP}/></p:notesMaster>", notes_shapes(None)));
        p.rels("ppt/notesMasters/_rels/notesMaster1.xml.rels", &[("rId1".into(), "theme", "../theme/theme2.xml".into())]);
    }
    let mut html = String::new();
    for (i, page) in pages.iter().enumerate() {
        let k = i + 1;
        let mut links = Links(vec![]);
        let (xml, layout) = slide_xml(page, &mut links);
        p.add(&format!("ppt/slides/slide{k}.xml"), &ct("slide"), xml);
        let mut r: Vec<(String, &str, String)> = vec![("rId1".into(), "slideLayout", format!("../slideLayouts/slideLayout{layout}.xml"))];
        r.extend(links.0.into_iter().enumerate().map(|(j, u)| (format!("rIdL{}", j + 1), "hyperlink", u)));
        if !page.notes.is_empty() {
            r.push(("rId2".into(), "notesSlide", format!("../notesSlides/notesSlide{k}.xml")));
            p.add(&format!("ppt/notesSlides/notesSlide{k}.xml"), &ct("notesSlide"), format!("<p:notes {NS}><p:cSld><p:spTree>{}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>", notes_shapes(Some(&page.notes))));
            p.rels(&format!("ppt/notesSlides/_rels/notesSlide{k}.xml.rels"), &[("rId1".into(), "notesMaster", "../notesMasters/notesMaster1.xml".into()), ("rId2".into(), "slide", format!("../slides/slide{k}.xml"))]);
        }
        p.rels(&format!("ppt/slides/_rels/slide{k}.xml.rels"), &r);
        html += &page_html(page, k);
    }
    p.root("ppt/presentation.xml", &pages[0].title);
    // cqw units scale the slide text with the panel: 100cqw is 960 pt.
    let css = format!(
        "body{{background:#e9ebee;padding:16px}}section{{container-type:inline-size;max-width:960px;margin:0 auto 6px}}.d{{position:relative;aspect-ratio:16/9;background:#fff;box-shadow:0 1px 4px #0003;overflow:hidden}}\
         .d>*{{position:absolute;margin:0}}.c{{background:#{0};color:#fff}}h2{{color:#{0};left:6.25%;width:87.5%;top:7.4%;height:13.3%;display:flex;align-items:flex-end;font-size:3.33cqw;line-height:1.05}}\
         .c h2{{color:#fff;left:8.3%;width:83%;top:24%;height:30%;font-size:4.8cqw}}.sub{{left:8.3%;width:83%;top:57%;font-size:2.3cqw;opacity:.8}}.d p{{margin:0 0 .83cqw;line-height:1.2}}.d p.b::before{{content:'•';color:#{1};position:absolute;margin-left:-2.9cqw}}\
         .d p.h{{color:#{1};font-weight:700}}.d table{{line-height:1.2}}.d th{{background:#{0};color:#fff;text-align:left}}.d th.n{{text-align:right}}.d td,.d th{{padding:.5cqw .73cqw;border-bottom:1px solid #d5dae1}}.k{{right:6.25%;bottom:4%;font-size:1.25cqw;color:#7a8594}}\
         .nt{{max-width:960px;margin:0 auto 16px;font-size:12.5px;color:#5f6b7a;white-space:pre-wrap}}",
        theme.dark, theme.accents[0]
    );
    let summary = format!("{n} slide{}", if n == 1 { "" } else { "s" });
    Ok(Built { bytes: p.finish()?, html: html_page(&css, &html), summary, warnings: vec![] })
}

fn page_html(p: &Page, k: usize) -> String {
    let mut h = format!("<section><div class=\"d{}\"><h2>{}</h2>", if p.cover { " c" } else { "" }, esc(&p.title));
    if !p.subtitle.is_empty() {
        h += &format!("<div class=sub>{}</div>", html_inline(&p.subtitle).replace('\n', "<br>"));
    }
    let pct = |v: usize, of: usize| format!("{:.2}%", v as f64 * 100.0 / of as f64);
    let cq = |v: usize| format!("{:.2}cqw", v as f64 / 9.6);
    for s in &p.shapes {
        match s {
            Shape::Text { x, y, w, size, paras, .. } => {
                h += &format!("<div style=\"left:{};top:{};width:{}\">", pct(*x, 960), pct(*y, 540), pct(*w, 960));
                for q in paras {
                    let mark = match q.bullet {
                        Some(Some(n)) => format!("<span style=\"position:absolute;margin-left:-2.9cqw\">{n}.</span>"),
                        _ => String::new(),
                    };
                    let cls = if q.bold { "h" } else if q.bullet == Some(None) { "b" } else { "" };
                    let mut st = format!("font-size:{}", cq(para_size(q, *size)));
                    if q.bullet.is_some() {
                        st += &format!(";padding-left:{}", cq(INDENT * (q.level + 1)));
                    }
                    if q.italic {
                        st += ";font-style:italic";
                    }
                    if q.mono {
                        st += ";font-family:monospace;white-space:pre-wrap;margin:0";
                    }
                    h += &format!("<p class=\"{cls}\" style=\"{st}\">{mark}{}</p>", html_inline(&q.text));
                }
                h += "</div>";
            }
            Shape::Table { x, y, w, size, rows, .. } => {
                h += &format!("<div style=\"left:{};top:{};width:{};font-size:{}\">{}</div>", pct(*x, 960), pct(*y, 540), pct(*w, 960), cq(*size), html_table(rows).replace("<table>", "<table style=\"width:100%\">"));
            }
        }
    }
    if !p.cover {
        h += &format!("<div class=k>{k}</div>");
    }
    h += "</div></section>";
    h + &if p.notes.is_empty() { "<div class=nt></div>".to_string() } else { format!("<div class=nt>Notes: {}</div>", esc(&p.notes.join("\n"))) }
}

#[cfg(test)]
mod tests {
    use super::super::tests::part;
    use super::*;

    const DECK: &str = "Theme: forest\n# Solar & Wind\nA short tour\n\n---\n## Slide 2: Why now\n- Costs fell **80%**\n  - since 2010\n- Grid ready\nNotes: Mention the chart.\n\n## Compare\n### Solar\n- Day\n### Wind\n- Night\n\n## Part two\n\n## Costs\n| Type | $/MWh |\n|---|---|\n| Solar | 30 |\n";

    #[test]
    fn builds_deck() {
        let b = build(DECK).unwrap();
        assert_eq!(b.summary, "5 slides");
        assert!(part(&b.bytes, "ppt/slides/slide1.xml").contains("Solar &amp; Wind"));
        let s2 = part(&b.bytes, "ppt/slides/slide2.xml");
        assert!(s2.contains("<a:t>Why now</a:t>") && s2.contains("b=\"1\"") && !s2.contains("Mention"));
        assert!(part(&b.bytes, "ppt/notesSlides/notesSlide2.xml").contains("Mention the chart."));
        assert!(part(&b.bytes, "ppt/slides/_rels/slide3.xml.rels").contains("slideLayout4"), "two columns");
        assert!(part(&b.bytes, "ppt/slides/_rels/slide4.xml.rels").contains("slideLayout3"), "section divider");
        assert!(part(&b.bytes, "ppt/slides/slide5.xml").contains("<a:tbl>"));
        assert!(part(&b.bytes, "ppt/theme/theme1.xml").contains("1E3B2F"));
    }

    #[test]
    fn long_content_splits_instead_of_overflowing() {
        let bullets: String = (0..30).map(|i| format!("- Point {i} with a reasonably long explanation that wraps on the slide when shown\n")).collect();
        let rows: String = (0..40).map(|i| format!("| r{i} | {i} |\n")).collect();
        let d = parse(&format!("# T\nx\n## Many\n{bullets}\n## Big\n| a | b |\n|--|--|\n{rows}"));
        for s in &d.slides {
            for p in layout(s) {
                for sh in &p.shapes {
                    let bottom = match sh {
                        Shape::Text { y, size, paras, w, .. } => y + height(paras, *w, *size),
                        Shape::Table { y, heights, .. } => y + heights.iter().sum::<usize>(),
                    };
                    assert!(bottom <= TOP + HEIGHT, "{} overflows: {bottom}", p.title);
                }
            }
        }
        let many = layout(&d.slides[1]);
        assert!(many.len() > 1 && many[1].title.ends_with("(cont.)"));
        let shown: usize = layout(&d.slides[2]).iter().flat_map(|p| &p.shapes).map(|s| if let Shape::Table { rows, .. } = s { rows.len() - 1 } else { 0 }).sum();
        assert_eq!(shown, 40, "no rows lost");
    }

    #[test]
    fn plain_lines_become_bullets() {
        let d = parse("# T\nsub\n## A\nOne point.\nAnother point.\n> Quote\n## Quiz\n1. Why?\n   (Answer: heat)");
        assert_eq!(d.slides[1].body.len(), 3);
        assert!(matches!(&d.slides[1].body[1], Block::Item { text, .. } if text == "Another point."));
        assert!(matches!(&d.slides[2].body[..], [Block::Item { text, .. }] if text == "Why? (Answer: heat)"));
    }

    #[test]
    fn copes_with_other_heading_styles() {
        assert_eq!(parse("# A\nsub\n# B\n- x\n# C\n- y").slides.len(), 3);
        assert_eq!(parse("---\ntitle: Deck\ntheme: purple\n---\n# Deck\n## B\n- x").slides.len(), 2);
        assert_eq!(parse("## A\n- x\n## B\n- y").slides.iter().filter(|s| s.cover).count(), 0);
        assert_eq!(clean_title("Slide 12 - Results"), "Results");
        assert_eq!(clean_title("Slide rules"), "Slide rules");
        assert!(build("").is_err());
    }
}
