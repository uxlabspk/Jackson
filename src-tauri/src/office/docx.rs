//! Markdown → Word document (A4, real heading/list/table styles, page numbers).

use super::*;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// Text width on A4 with 1-inch margins, in twentieths of a point.
const TEXT_W: usize = 9026;

fn runs(text: &str, bold: bool, links: &mut Vec<String>) -> String {
    let mut x = String::new();
    for r in inline(text) {
        let mut p = String::new();
        if r.link.is_some() {
            p.push_str("<w:rStyle w:val=\"Hyperlink\"/>");
        }
        if r.code {
            p.push_str("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/>");
        }
        if r.bold || bold {
            p.push_str("<w:b/>");
        }
        if r.italic {
            p.push_str("<w:i/>");
        }
        let run = format!("<w:r>{}<w:t xml:space=\"preserve\">{}</w:t></w:r>", if p.is_empty() { p } else { format!("<w:rPr>{p}</w:rPr>") }, esc(&r.text));
        match r.link {
            Some(u) => {
                links.push(u);
                x.push_str(&format!("<w:hyperlink r:id=\"rIdL{}\">{run}</w:hyperlink>", links.len()));
            }
            None => x.push_str(&run),
        }
    }
    x
}

fn para(style: &str, extra: &str, body: &str) -> String {
    format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/>{extra}</w:pPr>{body}</w:p>")
}

fn table(rows: &[Vec<String>], links: &mut Vec<String>) -> String {
    let widths = column_widths(rows, TEXT_W);
    let num = numeric_columns(rows);
    let mut x = format!("<w:tbl><w:tblPr><w:tblStyle w:val=\"JacksonTable\"/><w:tblW w:w=\"{TEXT_W}\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/><w:tblLook w:val=\"0020\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"0\" w:lastColumn=\"0\" w:noHBand=\"1\" w:noVBand=\"1\"/></w:tblPr><w:tblGrid>");
    for w in &widths {
        x.push_str(&format!("<w:gridCol w:w=\"{w}\"/>"));
    }
    x.push_str("</w:tblGrid>");
    for (i, r) in rows.iter().enumerate() {
        x.push_str(&format!("<w:tr><w:trPr><w:cantSplit/>{}</w:trPr>", if i == 0 { "<w:tblHeader/>" } else { "" }));
        for (c, cell) in r.iter().enumerate() {
            let jc = if num[c] { "<w:jc w:val=\"right\"/>" } else { "" };
            x.push_str(&format!("<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/></w:tcPr>{}</w:tc>", widths[c], para("TableText", jc, &runs(cell, i == 0, links))));
        }
        x.push_str("</w:tr>");
    }
    // Word needs a paragraph between a table and whatever follows it.
    x + "</w:tbl>" + &para("TableText", "", "")
}

fn styles() -> String {
    let style = |id: &str, name: &str, next: &str, ppr: &str, rpr: &str| {
        format!("<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"{next}\"/><w:qFormat/><w:pPr>{ppr}</w:pPr><w:rPr>{rpr}</w:rPr></w:style>")
    };
    let head = |n: usize, size: usize, before: usize| {
        style(
            &format!("Heading{n}"),
            &format!("heading {n}"),
            "Normal",
            &format!("<w:keepNext/><w:keepLines/><w:spacing w:before=\"{before}\" w:after=\"100\" w:line=\"240\" w:lineRule=\"auto\"/><w:outlineLvl w:val=\"{}\"/>", n - 1),
            &format!("<w:b/><w:color w:val=\"1F3A5F\"/><w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>"),
        )
    };
    let mut s = format!("<w:styles xmlns:w=\"{W}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:eastAsia=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/><w:lang w:val=\"en-US\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"140\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>");
    s += &style("Title", "Title", "Normal", "<w:keepNext/><w:spacing w:before=\"0\" w:after=\"80\" w:line=\"240\" w:lineRule=\"auto\"/>", "<w:b/><w:color w:val=\"1F3A5F\"/><w:sz w:val=\"52\"/><w:szCs w:val=\"52\"/>");
    s += &style("Subtitle", "Subtitle", "Normal", "<w:spacing w:before=\"0\" w:after=\"280\"/>", "<w:color w:val=\"5F6B7A\"/><w:sz w:val=\"26\"/><w:szCs w:val=\"26\"/>");
    for (n, size, before) in [(1, 32, 320), (2, 26, 240), (3, 23, 200), (4, 22, 160)] {
        s += &head(n, size, before);
    }
    s += &style("ListParagraph", "List Paragraph", "ListParagraph", "<w:spacing w:after=\"60\"/>", "");
    s += &style("Quote", "Quote", "Normal", "<w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:space=\"12\" w:color=\"B8C4D6\"/></w:pBdr><w:ind w:left=\"360\" w:right=\"360\"/>", "<w:i/><w:color w:val=\"44505F\"/>");
    s += &style("Code", "Code", "Code", "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F3F5F8\"/><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/>", "<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/><w:sz w:val=\"19\"/><w:szCs w:val=\"19\"/>");
    s += &style("TableText", "Table Text", "TableText", "<w:spacing w:before=\"40\" w:after=\"40\" w:line=\"240\" w:lineRule=\"auto\"/>", "<w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/>");
    s += &style("Footer", "footer", "Footer", "<w:jc w:val=\"center\"/>", "<w:color w:val=\"7A8594\"/><w:sz w:val=\"18\"/>");
    s += "<w:style w:type=\"character\" w:styleId=\"Hyperlink\"><w:name w:val=\"Hyperlink\"/><w:rPr><w:color w:val=\"0B5CAD\"/><w:u w:val=\"single\"/></w:rPr></w:style>";
    let line = |side: &str| format!("<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"C9D1DC\"/>");
    s += &format!("<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar><w:left w:w=\"108\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style><w:style w:type=\"table\" w:styleId=\"JacksonTable\"><w:name w:val=\"Jackson Table\"/><w:basedOn w:val=\"TableNormal\"/><w:tblPr><w:tblBorders>{}{}{}</w:tblBorders></w:tblPr><w:tblStylePr w:type=\"firstRow\"><w:rPr><w:b/><w:color w:val=\"1F3A5F\"/></w:rPr><w:tcPr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"E8EDF4\"/></w:tcPr></w:tblStylePr></w:style></w:styles>", line("top"), line("bottom"), line("insideH"));
    s
}

/// Bullets are list 1; every numbered list gets its own number so it restarts correctly.
fn numbering(starts: &[usize]) -> String {
    let lvl = |i: usize, fmt: &str, text: &str| format!("<w:lvl w:ilvl=\"{i}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>", 500 + i * 400);
    let bullets: String = (0..4).map(|i| lvl(i, "bullet", ["•", "–", "•", "–"][i])).collect();
    let nums: String = (0..4).map(|i| lvl(i, ["decimal", "lowerLetter", "lowerRoman", "decimal"][i], &format!("%{}.", i + 1))).collect();
    let mut s = format!("<w:numbering xmlns:w=\"{W}\"><w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>{bullets}</w:abstractNum><w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/>{nums}</w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>");
    for (i, st) in starts.iter().enumerate() {
        s.push_str(&format!("<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"{st}\"/></w:lvlOverride></w:num>", i + 2));
    }
    s + "</w:numbering>"
}

pub fn build(source: &str) -> Result<Built> {
    let blocks = parse_blocks(source);
    if blocks.is_empty() {
        anyhow::bail!("the document is empty; write its text as Markdown");
    }
    // A single `#` at the top is the title, and `##` then becomes Heading 1.
    let titled = matches!(blocks[0], Block::Heading(1, _)) && blocks.iter().filter(|b| matches!(b, Block::Heading(1, _))).count() == 1;
    // "# Title", "## Subtitle", then everything under "###".
    let sub_heading = titled && matches!((blocks.get(1), blocks.get(2)), (Some(Block::Heading(2, _)), Some(Block::Heading(3, _)))) && blocks.iter().filter(|b| matches!(b, Block::Heading(2, _))).count() == 1;
    let shift = usize::from(titled) + usize::from(sub_heading);
    let mut body = String::new();
    let mut html = String::new();
    let mut links = vec![];
    let mut starts: Vec<usize> = vec![];
    let mut words = 0;
    let mut in_list = false;
    for (i, b) in blocks.iter().enumerate() {
        let was_list = std::mem::replace(&mut in_list, matches!(b, Block::Item { .. }));
        match b {
            Block::Heading(1, t) if titled && i == 0 => {
                words += plain(t).split_whitespace().count();
                body += &para("Title", "", &runs(t, false, &mut links));
                html += &format!("<h1 class=t>{}</h1>", html_inline(t));
            }
            Block::Heading(2, t) if sub_heading => {
                words += plain(t).split_whitespace().count();
                body += &para("Subtitle", "", &runs(t, false, &mut links));
                html += &format!("<p class=s>{}</p>", html_inline(t));
            }
            Block::Heading(l, t) => {
                let l = (l - shift).clamp(1, 4);
                words += plain(t).split_whitespace().count();
                body += &para(&format!("Heading{l}"), "", &runs(t, false, &mut links));
                html += &format!("<h{l}>{}</h{l}>", html_inline(t));
            }
            Block::Para(t) => {
                words += plain(t).split_whitespace().count();
                let sub = titled && i == 1 && t.chars().count() <= 120 && matches!(blocks.get(2), Some(Block::Heading(..)));
                body += &para(if sub { "Subtitle" } else { "Normal" }, "", &runs(t, false, &mut links));
                html += &format!("<p{}>{}</p>", if sub { " class=s" } else { "" }, html_inline(t));
            }
            Block::Item { level, number, text } => {
                words += plain(text).split_whitespace().count();
                let id = match number {
                    None => 1,
                    Some(n) => {
                        if starts.is_empty() || (*level == 0 && (!was_list || *n == 1)) {
                            starts.push(*n);
                        }
                        starts.len() + 1
                    }
                };
                body += &para("ListParagraph", &format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{id}\"/></w:numPr>"), &runs(text, false, &mut links));
                let mark = number.map(|n| format!("{n}.")).unwrap_or_else(|| "•".into());
                html += &format!("<p class=li style=\"margin-left:{}px\"><span>{mark}</span>{}</p>", level * 22, html_inline(text));
            }
            Block::Table(rows) => {
                words += rows.iter().flatten().map(|c| c.split_whitespace().count()).sum::<usize>();
                body += &table(rows, &mut links);
                html += &html_table(rows);
            }
            Block::Quote(t) => {
                words += plain(t).split_whitespace().count();
                body += &para("Quote", "", &runs(t, false, &mut links));
                html += &format!("<blockquote>{}</blockquote>", html_inline(t));
            }
            Block::Code(t) => {
                for l in t.lines() {
                    body += &para("Code", "", &format!("<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(l)));
                }
                body += &para("TableText", "", "");
                html += &format!("<pre>{}</pre>", esc(t));
            }
            Block::PageBreak => {
                body += "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";
                html += "<hr>";
            }
        }
    }
    let title = match &blocks[0] {
        Block::Heading(_, t) => plain(t),
        _ => String::new(),
    };
    let ct = |s: &str| format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{s}+xml");
    let mut p = Package::default();
    p.add(
        "word/document.xml",
        &ct("document.main"),
        format!("<w:document xmlns:w=\"{W}\" xmlns:r=\"{NS_R}\"><w:body>{body}<w:sectPr><w:footerReference w:type=\"default\" r:id=\"rId3\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"),
    );
    p.add("word/styles.xml", &ct("styles"), styles());
    p.add("word/numbering.xml", &ct("numbering"), numbering(&starts));
    p.add(
        "word/footer1.xml",
        &ct("footer"),
        format!("<w:ftr xmlns:w=\"{W}\">{}</w:ftr>", para("Footer", "", "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>")),
    );
    let mut rels: Vec<(String, &str, String)> = vec![
        ("rId1".into(), "styles", "styles.xml".into()),
        ("rId2".into(), "numbering", "numbering.xml".into()),
        ("rId3".into(), "footer", "footer1.xml".into()),
    ];
    rels.extend(links.into_iter().enumerate().map(|(i, u)| (format!("rIdL{}", i + 1), "hyperlink", u)));
    p.rels("word/_rels/document.xml.rels", &rels);
    p.root("word/document.xml", &title);
    let css = "body{background:#e9ebee;padding:20px}main{background:#fff;max-width:780px;margin:auto;padding:64px 72px;font-size:15px;line-height:1.5;box-shadow:0 1px 4px #0002}\
        h1,h2,h3,h4{color:#1f3a5f;margin:1.2em 0 .3em;line-height:1.2}h1{font-size:21px}h2{font-size:18px}h3{font-size:16px}h4{font-size:15px}h1.t{font-size:34px;margin-top:0}.s{color:#5f6b7a;font-size:17px;margin-bottom:24px}\
        p{margin:0 0 10px}.li{padding-left:24px;margin-bottom:4px}.li span{display:inline-block;width:20px;margin-left:-20px}table{width:100%;margin:8px 0 16px;font-size:14px}th{background:#e8edf4;color:#1f3a5f;text-align:left}\
        th.n{text-align:right}td,th{padding:5px 8px;border-bottom:1px solid #c9d1dc;border-top:1px solid #c9d1dc}blockquote{margin:0 0 12px;padding-left:14px;border-left:3px solid #b8c4d6;font-style:italic;color:#44505f}\
        pre{background:#f3f5f8;padding:10px;white-space:pre-wrap;font-size:13px}hr{border:0;border-top:1px dashed #b8c4d6;margin:28px 0}";
    Ok(Built { bytes: p.finish()?, html: html_page(css, &format!("<main>{html}</main>")), summary: format!("{words} words"), warnings: vec![] })
}

#[cfg(test)]
mod tests {
    use super::super::tests::part;
    use super::*;

    #[test]
    fn builds_document() {
        let b = build("# Plan & Scope\nFor the team\n\n## Goals\n1. One\n2. Two\n\nText with **bold** and [site](https://a.com/?x=1&y=2).\n\n1. Again\n\n| Item | Cost |\n|---|---|\n| A | 10 |").unwrap();
        let d = part(&b.bytes, "word/document.xml");
        assert!(d.contains("w:val=\"Title\"") && d.contains("Plan &amp; Scope") && d.contains("w:val=\"Subtitle\""));
        assert!(d.contains("w:val=\"Heading1\""), "## is Heading 1 under a title");
        assert!(d.contains("<w:numId w:val=\"2\"/>") && d.contains("<w:numId w:val=\"3\"/>"), "second numbered list restarts");
        assert!(d.contains("<w:b/>") && d.contains("<w:tblHeader/>"));
        assert!(part(&b.bytes, "word/_rels/document.xml.rels").contains("https://a.com/?x=1&amp;y=2"));
        assert!(build("  \n").is_err());
        let d = part(&build("# T\n## Sub\n### One\ntext\n### Two\ntext").unwrap().bytes, "word/document.xml");
        assert!(d.contains("w:val=\"Subtitle\"") && d.contains("w:val=\"Heading1\"") && !d.contains("w:val=\"Heading2\""));
    }

    #[test]
    fn preview_escapes_html() {
        let b = build("# <script>alert(1)</script>\n\n| <img src=x> |\n").unwrap();
        assert!(!b.html.contains("<script") && !b.html.contains("<img"));
    }
}
