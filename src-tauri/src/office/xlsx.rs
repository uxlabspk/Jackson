//! CSV (or Markdown tables) → Excel workbook. `# Sheet: Name` lines start new sheets, cells that
//! start with `=` become live formulas. Formulas are checked against a list of known functions:
//! a bad one would make Excel call the file corrupt, and unknown functions (WEBSERVICE, DDE…) could
//! reach outside the workbook.

use super::*;

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const MAX_CELLS: usize = 200_000;

const FUNCTIONS: &[&str] = &[
    "SUM", "SUMIF", "SUMIFS", "SUMPRODUCT", "AVERAGE", "AVERAGEIF", "AVERAGEIFS", "COUNT", "COUNTA", "COUNTBLANK", "COUNTIF", "COUNTIFS",
    "MIN", "MAX", "MINIFS", "MAXIFS", "MEDIAN", "MODE", "STDEV", "STDEVP", "VAR", "VARP", "LARGE", "SMALL", "RANK", "PERCENTILE", "QUARTILE", "CORREL",
    "ROUND", "ROUNDUP", "ROUNDDOWN", "INT", "TRUNC", "MOD", "ABS", "SQRT", "POWER", "EXP", "LN", "LOG", "LOG10", "SIGN", "CEILING", "FLOOR", "PRODUCT", "PI",
    "SIN", "COS", "TAN", "ASIN", "ACOS", "ATAN", "ATAN2", "RADIANS", "DEGREES", "SUBTOTAL", "RAND", "RANDBETWEEN",
    "IF", "IFS", "IFERROR", "IFNA", "SWITCH", "AND", "OR", "NOT", "TRUE", "FALSE", "ISBLANK", "ISNUMBER", "ISTEXT", "ISERROR", "CHOOSE",
    "VLOOKUP", "HLOOKUP", "XLOOKUP", "LOOKUP", "INDEX", "MATCH", "ROW", "COLUMN", "ROWS", "COLUMNS",
    "TODAY", "NOW", "DATE", "YEAR", "MONTH", "DAY", "WEEKDAY", "WEEKNUM", "EOMONTH", "EDATE", "DATEDIF", "NETWORKDAYS", "WORKDAY", "DAYS", "HOUR", "MINUTE", "SECOND", "TIME", "DATEVALUE",
    "CONCATENATE", "CONCAT", "TEXTJOIN", "LEFT", "RIGHT", "MID", "LEN", "FIND", "SEARCH", "SUBSTITUTE", "REPLACE", "UPPER", "LOWER", "PROPER", "TRIM", "TEXT", "VALUE", "REPT", "EXACT",
    "PMT", "IPMT", "PPMT", "PV", "FV", "NPV", "IRR", "RATE", "NPER", "SLN",
];
/// Newer functions carry a prefix inside the file.
const XLFN: &[&str] = &["IFS", "SWITCH", "CONCAT", "TEXTJOIN", "MINIFS", "MAXIFS", "XLOOKUP", "DAYS", "IFNA"];

#[derive(Clone, Debug, PartialEq)]
enum Cell {
    Empty,
    Text(String),
    /// Value and number format.
    Num(f64, String),
    Bool(bool),
    Formula(String),
}

struct Sheet {
    name: String,
    rows: Vec<Vec<Cell>>,
}

/// Split a CSV line. Commas inside quotes, or inside the parentheses of a formula, don't split.
fn split_csv(line: &str, delim: char) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false; // inside a "quoted field"
    let mut in_str = false; // inside a "string" of an unquoted formula
    let mut depth = 0i32;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        let formula = !quoted && cur.trim_start().starts_with('=');
        match c {
            '"' if quoted => {
                if it.peek() == Some(&'"') {
                    cur.push('"');
                    it.next();
                } else {
                    quoted = false;
                }
            }
            '"' if formula => {
                in_str = !in_str;
                cur.push(c);
            }
            '"' if cur.trim().is_empty() => {
                cur.clear();
                quoted = true;
            }
            '(' if formula && !in_str => {
                depth += 1;
                cur.push(c);
            }
            ')' if formula && !in_str => {
                depth -= 1;
                cur.push(c);
            }
            c if c == delim && !quoted && !in_str && depth <= 0 => {
                out.push(std::mem::take(&mut cur).trim().to_string());
                depth = 0;
            }
            c => cur.push(c),
        }
    }
    out.push(cur.trim().to_string());
    out
}

fn date_serial(t: &str) -> Option<f64> {
    if t.len() != 10 {
        return None;
    }
    let d = chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d").ok()?;
    let n = (d - chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?).num_days();
    (n > 60).then_some(n as f64)
}

/// Read a cell the way a person would type it into Excel.
fn parse_cell(raw: &str) -> Cell {
    let t = raw.trim();
    if t.is_empty() {
        return Cell::Empty;
    }
    if t.starts_with('=') && t.len() > 1 {
        return Cell::Formula(t[1..].trim().to_string());
    }
    let text = || Cell::Text(plain(t));
    match t.to_uppercase().as_str() {
        "TRUE" => return Cell::Bool(true),
        "FALSE" => return Cell::Bool(false),
        _ => {}
    }
    if let Some(n) = date_serial(t) {
        return Cell::Num(n, "yyyy-mm-dd".into());
    }
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t),
    };
    let sym = ["$", "€", "£", "₹", "Rs.", "Rs", "PKR"].into_iter().find(|s| body.starts_with(s));
    let body = sym.map(|s| body[s.len()..].trim_start()).unwrap_or(body);
    let (pct, body) = match body.strip_suffix('%') {
        Some(b) => (true, b.trim_end()),
        None => (false, body),
    };
    let (int, dec) = body.split_once('.').unwrap_or((body, ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    let grouped = !int.contains(',') || int.split(',').enumerate().all(|(i, g)| digits(g) && (if i == 0 { (1..=3).contains(&g.len()) } else { (2..=3).contains(&g.len()) }));
    let bare: String = int.chars().filter(|c| *c != ',').collect();
    // Codes and phone numbers ("007", 16+ digits) stay text.
    if bare.is_empty() || !digits(&bare) || !digits(dec) || !grouped || (bare.len() > 1 && bare.starts_with('0')) || bare.len() + dec.len() > 15 || body.ends_with('.') {
        return text();
    }
    let Ok(mut v) = format!("{bare}.{dec}0").parse::<f64>() else { return text() };
    if neg {
        v = -v;
    }
    let places = |n: usize| if n == 0 { String::new() } else { format!(".{}", "0".repeat(n.min(4))) };
    if pct {
        return Cell::Num(v / 100.0, format!("0{}%", places(dec.len())));
    }
    let fmt = match sym {
        Some(s) => format!("\"{}\"#,##0{}", if s.starts_with("Rs") || s == "PKR" { format!("{s} ") } else { s.into() }, if dec.is_empty() { "" } else { ".00" }),
        None if dec.is_empty() => if int.contains(',') { "#,##0".into() } else { "General".into() },
        None => format!("#,##0{}", places(dec.len().max(if dec.len() == 1 { 1 } else { 2 }))),
    };
    Cell::Num(v, fmt)
}

fn sheet_marker(line: &str) -> Option<String> {
    let t = line.trim();
    let h = t.trim_start_matches('#');
    if h.len() == t.len() || !h.starts_with(' ') || t.len() - h.len() > 3 {
        return None;
    }
    let h = h.trim();
    let h = ["Sheet:", "sheet:", "Sheet name:"].iter().find_map(|p| h.strip_prefix(p)).unwrap_or(h);
    let name: String = plain(h).chars().filter(|c| !matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\' | '\'')).take(31).collect();
    let name = name.trim().to_string();
    (!name.is_empty()).then_some(name)
}

fn parse(source: &str) -> Vec<Sheet> {
    let mut sheets: Vec<(String, Vec<Vec<String>>)> = vec![];
    let mut delim = None;
    for line in source.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("```") || is_table_rule(t) {
            continue;
        }
        if let Some(mut name) = sheet_marker(t) {
            let base = name.clone();
            let mut n = 2;
            while sheets.iter().any(|(s, _)| s.eq_ignore_ascii_case(&name)) {
                name = format!("{} {n}", base.chars().take(27).collect::<String>());
                n += 1;
            }
            sheets.push((name, vec![]));
            delim = None;
            continue;
        }
        if sheets.is_empty() {
            sheets.push(("Sheet1".into(), vec![]));
        }
        let row = if t.starts_with('|') {
            table_row(t)
        } else {
            let d = *delim.get_or_insert_with(|| if t.contains(',') { ',' } else { ['\t', ';'].into_iter().find(|d| t.contains(*d)).unwrap_or(',') });
            split_csv(line, d)
        };
        sheets.last_mut().unwrap().1.push(row);
    }
    sheets.retain(|(_, r)| !r.is_empty());
    sheets.into_iter().map(|(name, rows)| Sheet { name, rows: rows.iter().map(|r| r.iter().map(|c| parse_cell(c)).collect()).collect() }).collect()
}

pub fn col_name(mut c: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (c % 26) as u8) as char);
        if c < 26 {
            return s;
        }
        c = c / 26 - 1;
    }
}

/// `$B$12` → (row, column), zero-based. A bare column (`B`) has no row.
fn parse_ref(t: &str) -> Option<(Option<usize>, usize)> {
    let t = t.strip_prefix('$').unwrap_or(t);
    let n = t.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    if !(1..=3).contains(&n) {
        return None;
    }
    let col = t[..n].to_ascii_uppercase().bytes().fold(0usize, |a, b| a * 26 + (b - b'A' + 1) as usize) - 1;
    if col > 16383 {
        return None;
    }
    let r = &t[n..];
    if r.is_empty() {
        return Some((None, col));
    }
    let row: usize = r.strip_prefix('$').unwrap_or(r).parse().ok()?;
    (1..=1_048_576).contains(&row).then_some((Some(row - 1), col))
}

/// A referenced range: sheet (None = same sheet), first and last (row, column).
#[derive(Debug, Clone, PartialEq)]
struct Range {
    sheet: Option<String>,
    rows: (usize, usize),
    cols: (usize, usize),
}

/// Check a formula and return it in file form, with the ranges it reads.
fn check_formula(f: &str, sheets: &[String]) -> std::result::Result<(String, Vec<Range>), String> {
    let c: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let mut ranges = vec![];
    let mut stack: Vec<bool> = vec![]; // open parentheses; true = function call
    let mut need = true; // an operand must come next
    let mut sheet: Option<String> = None;
    let mut i = 0;
    let is_word = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '$' | '_' | '.');
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if sheet.is_some() && !(ch == '$' || ch.is_ascii_alphabetic()) {
            return Err("a sheet name must be followed by a cell".into());
        }
        match ch {
            '"' => {
                let mut j = i + 1;
                loop {
                    match c.get(j) {
                        None => return Err("unclosed quote".into()),
                        Some('"') if c.get(j + 1) == Some(&'"') => j += 2,
                        Some('"') => break,
                        _ => j += 1,
                    }
                }
                if !need {
                    return Err("missing operator before text".into());
                }
                out.extend(&c[i..=j]);
                need = false;
                i = j + 1;
            }
            '\'' => {
                let j = (i + 1..c.len()).find(|&j| c[j] == '\'').ok_or("unclosed sheet name")?;
                if c.get(j + 1) != Some(&'!') || !need {
                    return Err("misplaced sheet name".into());
                }
                sheet = Some(c[i + 1..j].iter().collect());
                i = j + 2;
            }
            ch if ch.is_ascii_digit() || (ch == '.' && need) => {
                if !need {
                    return Err("missing operator before a number".into());
                }
                let j = (i..c.len()).find(|&j| !(c[j].is_ascii_digit() || c[j] == '.')).unwrap_or(c.len());
                let n: String = c[i..j].iter().collect();
                n.parse::<f64>().map_err(|_| format!("bad number {n}"))?;
                out.push_str(&n);
                need = false;
                i = j;
            }
            ch if ch == '$' || ch == '_' || ch.is_ascii_alphabetic() => {
                if !need {
                    return Err("missing operator".into());
                }
                let j = (i..c.len()).find(|&j| !is_word(c[j])).unwrap_or(c.len());
                let word: String = c[i..j].iter().collect();
                i = j;
                let next = c[j..].iter().find(|x| !x.is_whitespace());
                if next == Some(&'(') && sheet.is_none() {
                    let up = word.to_ascii_uppercase();
                    if !FUNCTIONS.contains(&up.as_str()) {
                        return Err(format!("function {up} is not supported"));
                    }
                    if XLFN.contains(&up.as_str()) {
                        out.push_str("_xlfn.");
                    }
                    out.push_str(&up);
                    out.push('(');
                    i = (j..c.len()).find(|&k| c[k] == '(').unwrap() + 1;
                    stack.push(true);
                    continue;
                }
                if c.get(j) == Some(&'!') {
                    sheet = Some(word);
                    i = j + 1;
                    continue;
                }
                if matches!(word.to_ascii_uppercase().as_str(), "TRUE" | "FALSE") {
                    out.push_str(&word.to_ascii_uppercase());
                    need = false;
                    continue;
                }
                let a = parse_ref(&word).ok_or_else(|| format!("'{word}' is not a cell"))?;
                let mut b = a;
                let mut text = word.to_ascii_uppercase();
                if c.get(i) == Some(&':') {
                    let j = (i + 1..c.len()).find(|&j| !is_word(c[j])).unwrap_or(c.len());
                    let end: String = c[i + 1..j].iter().collect();
                    b = parse_ref(&end).ok_or_else(|| format!("'{end}' is not a cell"))?;
                    text = format!("{text}:{}", end.to_ascii_uppercase());
                    i = j;
                    if a.0.is_some() != b.0.is_some() {
                        return Err(format!("bad range {text}"));
                    }
                } else if a.0.is_none() {
                    return Err(format!("'{word}' is not a cell"));
                }
                let name = match sheet.take() {
                    Some(s) => {
                        let real = sheets.iter().find(|x| x.eq_ignore_ascii_case(s.trim())).ok_or_else(|| format!("there is no sheet '{s}'"))?;
                        out.push_str(&format!("'{real}'!"));
                        Some(real.clone())
                    }
                    None => None,
                };
                out.push_str(&text);
                let (r1, r2) = (a.0.unwrap_or(0), b.0.unwrap_or(1_048_575));
                ranges.push(Range { sheet: name, rows: (r1.min(r2), r1.max(r2)), cols: (a.1.min(b.1), a.1.max(b.1)) });
                need = false;
            }
            '(' => {
                if !need {
                    return Err("missing operator before '('".into());
                }
                stack.push(false);
                out.push('(');
                i += 1;
            }
            ')' => {
                let func = stack.pop().ok_or("unbalanced parentheses")?;
                // Empty arguments are fine in calls: TODAY(), IF(a,b,)
                if need && !(func && (out.ends_with('(') || out.ends_with(','))) {
                    return Err("something is missing before ')'".into());
                }
                out.push(')');
                need = false;
                i += 1;
            }
            ',' | ';' => {
                if stack.last() != Some(&true) || (need && !(out.ends_with(',') || out.ends_with('('))) {
                    return Err("misplaced comma".into());
                }
                out.push(',');
                need = true;
                i += 1;
            }
            '%' if !need => {
                out.push('%');
                i += 1;
            }
            '+' | '-' if need => {
                out.push(ch);
                i += 1;
            }
            '+' | '-' | '*' | '/' | '^' | '&' | '=' | '<' | '>' => {
                if need {
                    return Err(format!("misplaced '{ch}'"));
                }
                out.push(ch);
                i += 1;
                if let Some(&n) = c.get(i) {
                    if (ch == '<' && matches!(n, '=' | '>')) || (ch == '>' && n == '=') {
                        out.push(n);
                        i += 1;
                    }
                }
                need = true;
            }
            _ => return Err(format!("unexpected '{ch}'")),
        }
    }
    if !stack.is_empty() {
        return Err("unbalanced parentheses".into());
    }
    if need {
        return Err("the formula is incomplete".into());
    }
    Ok((out, ranges))
}

#[derive(Clone, PartialEq, Eq, Hash, Default)]
struct Style {
    fmt: String,
    /// 0 body, 1 header, 2 total row
    role: u8,
    wrap: bool,
    right: bool,
}

#[derive(Default)]
struct Styles {
    list: Vec<Style>,
}

impl Styles {
    fn id(&mut self, s: Style) -> usize {
        match self.list.iter().position(|x| *x == s) {
            Some(i) => i + 1,
            None => {
                self.list.push(s);
                self.list.len()
            }
        }
    }

    fn xml(&self) -> String {
        let mut fmts: Vec<&str> = vec![];
        let mut xfs = String::from("<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>");
        for s in &self.list {
            let f = if s.fmt.is_empty() || s.fmt == "General" {
                0
            } else {
                164 + fmts.iter().position(|x| *x == s.fmt).unwrap_or_else(|| {
                    fmts.push(&s.fmt);
                    fmts.len() - 1
                })
            };
            let (font, fill, border) = [(0, 0, 0), (1, 2, 0), (2, 0, 1)][s.role as usize];
            let al = format!("<alignment vertical=\"{}\"{}{}/>", if s.role == 1 { "center" } else { "top" }, if s.right { " horizontal=\"right\"" } else { "" }, if s.wrap { " wrapText=\"1\"" } else { "" });
            xfs += &format!("<xf numFmtId=\"{f}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\" xfId=\"0\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\">{al}</xf>");
        }
        let nf: String = fmts.iter().enumerate().map(|(i, f)| format!("<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>", 164 + i, esc(f))).collect();
        let nf = if fmts.is_empty() { String::new() } else { format!("<numFmts count=\"{}\">{nf}</numFmts>", fmts.len()) };
        let font = |extra: &str, color: &str| format!("<font>{extra}<sz val=\"11\"/><color rgb=\"{color}\"/><name val=\"Calibri\"/><family val=\"2\"/></font>");
        format!(
            "<styleSheet xmlns=\"{NS}\">{nf}<fonts count=\"3\">{}{}{}</fonts><fills count=\"3\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill><fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF1F3A5F\"/><bgColor indexed=\"64\"/></patternFill></fill></fills><borders count=\"2\"><border><left/><right/><top/><bottom/><diagonal/></border><border><left/><right/><top style=\"thin\"><color rgb=\"FF1F3A5F\"/></top><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"{}\">{xfs}</cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>",
            font("", "FF222222"), font("<b/>", "FFFFFFFF"), font("<b/>", "FF222222"), self.list.len() + 1
        )
    }
}

fn is_total(row: &[Cell]) -> bool {
    matches!(row.iter().find(|c| **c != Cell::Empty), Some(Cell::Text(t)) if t.to_lowercase().starts_with("total") || t.to_lowercase().starts_with("grand total"))
}

/// Fill in `{row}`, `{prev}` and `{total}` (the total row of this sheet, or of the sheet named before it).
fn fill_rows(f: &str, ri: usize, sheet: usize, totals: &[(String, Option<usize>)]) -> String {
    let mut out = f.replace("{row}", &(ri + 1).to_string()).replace("{prev}", &ri.max(1).to_string());
    while let Some(at) = out.find("{total}") {
        // Sheet!C{total} or 'My sheet'!C{total}
        let head = out[..at].trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '$');
        let named = head.strip_suffix('!').and_then(|h| {
            let h = h.to_lowercase();
            totals.iter().filter(|(n, _)| h.trim_end_matches('\'').ends_with(&n.to_lowercase())).max_by_key(|(n, _)| n.len())
        });
        let Some(row) = named.unwrap_or(&totals[sheet]).1 else { break };
        out.replace_range(at..at + 7, &(row + 1).to_string());
    }
    out
}

/// A total row whose SUM starts at the first data row but stops early leaves numbers out: small
/// models miscount rows. Returns the corrected formula.
fn extend_total(f: &str, ri: usize, c: usize, rows: &[Vec<Cell>], first: usize) -> Option<String> {
    let inner = f.trim().to_ascii_uppercase();
    let (a, b) = inner.strip_prefix("SUM(")?.strip_suffix(')')?.split_once(':')?;
    let ((Some(r1), c1), (Some(r2), c2)) = (parse_ref(a.trim())?, parse_ref(b.trim())?) else { return None };
    let skipped = rows.get(r2 + 1..ri)?;
    let numbers = |r: &Vec<Cell>| matches!(r.get(c), Some(Cell::Num(..) | Cell::Formula(_)));
    let sub = |r: &Vec<Cell>| matches!(r.first(), Some(Cell::Text(t)) if t.to_lowercase().contains("total"));
    (c1 == c && c2 == c && r1 == first && r2 >= r1 && skipped.iter().any(numbers) && !rows[r1..ri].iter().any(sub)).then(|| format!("SUM({}:{}{ri})", a.trim(), col_name(c)))
}

fn show(v: f64, fmt: &str) -> String {
    if fmt == "yyyy-mm-dd" {
        return chrono::NaiveDate::from_ymd_opt(1899, 12, 30).and_then(|d| d.checked_add_signed(chrono::Duration::days(v as i64))).map(|d| d.to_string()).unwrap_or_default();
    }
    if fmt == "General" {
        return v.to_string();
    }
    let places = fmt.split_once('.').map(|(_, d)| d.chars().take_while(|c| *c == '0').count()).unwrap_or(0);
    if fmt.ends_with('%') {
        return format!("{:.*}%", places, v * 100.0);
    }
    let s = format!("{:.*}", places, v.abs());
    let (int, dec) = s.split_once('.').map(|(a, b)| (a, format!(".{b}"))).unwrap_or((&s, String::new()));
    let mut g = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            g.push(',');
        }
        g.push(c);
    }
    let sym = fmt.strip_prefix('"').and_then(|r| r.split('"').next()).unwrap_or("");
    format!("{}{sym}{g}{dec}", if v < 0.0 { "-" } else { "" })
}

pub fn build(source: &str) -> Result<Built> {
    let mut sheets = parse(source);
    let cells: usize = sheets.iter().flat_map(|s| &s.rows).map(|r| r.len()).sum();
    if cells == 0 {
        anyhow::bail!("the spreadsheet is empty; write its rows as CSV");
    }
    if cells > MAX_CELLS || sheets.iter().flat_map(|s| &s.rows).any(|r| r.len() > 1000) {
        anyhow::bail!("the spreadsheet is too large");
    }
    let names: Vec<String> = sheets.iter().map(|s| s.name.clone()).collect();
    let mut warnings = vec![];
    let mut notes = vec![];
    let mut styles = Styles::default();
    let mut p = Package::default();
    let mut html = String::new();
    // Formats given to formula columns, so totals of them (also from later sheets) look the same.
    let mut derived: std::collections::HashMap<(String, usize), String> = Default::default();
    let totals: Vec<(String, Option<usize>)> = sheets.iter().map(|s| (s.name.clone(), s.rows.iter().rposition(|r| is_total(r)))).collect();
    let mut n_formulas = 0;
    let n_sheets = sheets.len();
    for (si, sh) in sheets.iter_mut().enumerate() {
        let cols = sh.rows.iter().map(|r| r.len()).max().unwrap_or(1);
        // Header: the first of the top rows that has several cells, all text.
        let header = sh.rows.iter().take(4).position(|r| r.iter().filter(|c| **c != Cell::Empty).count() >= 2 && r.iter().all(|c| matches!(c, Cell::Text(_) | Cell::Empty)));
        // One number format per column, so 5 and 5.25 line up. Year and ID columns stay plain.
        let head_text = |c: usize| match header.and_then(|h| sh.rows[h].get(c)) {
            Some(Cell::Text(t)) => t.to_lowercase(),
            _ => String::new(),
        };
        let col_fmt: Vec<Option<String>> = (0..cols)
            .map(|c| {
                let f: Vec<&String> = sh.rows.iter().filter_map(|r| if let Some(Cell::Num(_, f)) = r.get(c) { Some(f) } else { None }).collect();
                let first = f.iter().find(|f| f.starts_with('"')).or_else(|| f.first())?;
                let same = |x: &str| x.starts_with('"') == first.starts_with('"') && x.ends_with('%') == first.ends_with('%') && (x == "yyyy-mm-dd") == (**first == "yyyy-mm-dd");
                let widest = f.iter().filter(|x| same(x)).max_by_key(|x| x.len())?;
                let large = sh.rows.iter().any(|r| matches!(r.get(c), Some(Cell::Num(v, f)) if f == "General" && v.abs() >= 1000.0));
                let label = ["year", "id", "no", "no.", "#", "code"].iter().any(|w| head_text(c).split_whitespace().any(|h| h == *w));
                Some(if *widest == "General" && large && !label { "#,##0".into() } else { (*widest).clone() })
            })
            .collect();
        for (c, f) in col_fmt.iter().enumerate() {
            derived.extend(f.clone().map(|f| ((sh.name.clone(), c), f)));
        }
        let mut xml_rows = String::new();
        let mut rows_html = String::new();
        let mut widths = vec![8usize; cols];
        let numeric: Vec<bool> = (0..cols).map(|c| sh.rows.iter().skip(header.map(|h| h + 1).unwrap_or(0)).any(|r| matches!(r.get(c), Some(Cell::Num(..) | Cell::Formula(_))))).collect();
        for (ri, row) in sh.rows.iter().enumerate() {
            let role = if header == Some(ri) { 1 } else if is_total(row) { 2 } else { 0 };
            xml_rows += &format!("<row r=\"{}\">", ri + 1);
            rows_html += &format!("<tr{}><th>{}</th>", ["", " class=h", " class=t"][role as usize], ri + 1);
            for c in 0..cols {
                let cell = row.get(c).unwrap_or(&Cell::Empty);
                let at = format!("{}{}", col_name(c), ri + 1);
                let mut style = Style { role, right: role == 1 && numeric[c], ..Default::default() };
                let mut as_text = |t: &str, style: &mut Style, widths: &mut Vec<usize>| {
                    let len = t.chars().count();
                    // A lone title cell may run over its neighbours.
                    if row.iter().filter(|c| **c != Cell::Empty).count() > 1 || cols == 1 {
                        widths[c] = widths[c].max(len.min(46));
                        style.wrap = len > 46;
                    }
                    format!("<c r=\"{at}\" s=\"{}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>", styles.id(style.clone()), esc(t))
                };
                let (x, shown, num) = match cell {
                    Cell::Empty if role > 0 => (format!("<c r=\"{at}\" s=\"{}\"/>", styles.id(style)), String::new(), false),
                    Cell::Empty => (String::new(), String::new(), false),
                    Cell::Text(t) => (as_text(t, &mut style, &mut widths), esc(t), style.right),
                    Cell::Bool(b) => (format!("<c r=\"{at}\" s=\"{}\" t=\"b\"><v>{}</v></c>", styles.id(style), u8::from(*b)), b.to_string().to_uppercase(), false),
                    Cell::Num(v, f) => {
                        let col = col_fmt[c].as_deref().unwrap_or(f);
                        // Only merge formats of the same family (a % in a money column keeps its own).
                        let fam = |x: &str| (x.starts_with('"'), x.ends_with('%'), x == "yyyy-mm-dd");
                        style.fmt = if fam(col) == fam(f) || f == "General" && !col.ends_with('%') && col != "yyyy-mm-dd" { col.to_string() } else { f.clone() };
                        let t = show(*v, &style.fmt);
                        widths[c] = widths[c].max(t.chars().count());
                        (format!("<c r=\"{at}\" s=\"{}\"><v>{v}</v></c>", styles.id(style)), esc(&t), true)
                    }
                    Cell::Formula(f) => {
                        let mut f = fill_rows(f, ri, si, &totals);
                        if let Some(fixed) = (role == 2).then(|| extend_total(&f, ri, c, &sh.rows, header.map(|h| h + 1).unwrap_or(0))).flatten() {
                            notes.push(format!("{}!{at}: ={f} left out rows, so it is now ={fixed}", sh.name));
                            f = fixed;
                        }
                        match check_formula(&f, &names) {
                            Ok((out, ranges)) => {
                                n_formulas += 1;
                                if ranges.iter().any(|r| r.sheet.as_deref().unwrap_or(&sh.name) == sh.name && (r.rows.0..=r.rows.1).contains(&ri) && (r.cols.0..=r.cols.1).contains(&c)) {
                                    warnings.push(format!("{}!{at} (={f}) includes its own cell, which is a circular reference; rows are counted from the header = row 1", sh.name));
                                }
                                // "Total spent,=Budget!C4" where row 4 isn't the total row of Budget.
                                if let [Range { sheet: Some(from), rows: (r, last), .. }] = &ranges[..] {
                                    let t = totals.iter().find(|(n, _)| n == from).and_then(|(_, t)| *t);
                                    if let (true, Some(t)) = (is_total(row) && r == last && out.ends_with(&(r + 1).to_string()) && out.starts_with('\''), t) {
                                        if t != *r {
                                            warnings.push(format!("{}!{at} is labelled a total but ={f} points at row {}; the total row of {from} is row {}", sh.name, r + 1, t + 1));
                                        }
                                    }
                                }
                                let up = out.to_uppercase();
                                let head = head_text(c);
                                style.fmt = if up.starts_with("COUNT") || up.starts_with("ROW") {
                                    "General".into()
                                } else if (head.contains('%') || head.contains("percent")) && !up.contains("*100") {
                                    "0.0%".into()
                                } else if ["TODAY", "DATE(", "EDATE", "EOMONTH", "WORKDAY"].iter().any(|d| up.starts_with(d)) {
                                    "yyyy-mm-dd".into()
                                } else {
                                    // Same format as the column, else money if it reads a money column.
                                    let read = || {
                                        let from = |r: &Range, k: usize| derived.get(&(r.sheet.clone().unwrap_or_else(|| sh.name.clone()), k)).cloned();
                                        ranges.iter().flat_map(|r| (r.cols.0..=r.cols.1.min(r.cols.0 + 50)).filter_map(|k| from(r, k)).collect::<Vec<_>>()).collect::<Vec<String>>()
                                    };
                                    let ratio = up.contains('/');
                                    col_fmt[c].clone().filter(|f| f != "yyyy-mm-dd").unwrap_or_else(|| {
                                        let r = read();
                                        r.iter().find(|f| f.starts_with('"') && !ratio).or_else(|| r.iter().find(|f| f.contains(".0") && !f.ends_with('%'))).cloned().unwrap_or_else(|| if ratio { "#,##0.00".into() } else { "General".into() })
                                    })
                                };
                                derived.entry((sh.name.clone(), c)).or_insert_with(|| style.fmt.clone());
                                widths[c] = widths[c].max(12);
                                (format!("<c r=\"{at}\" s=\"{}\"><f>{}</f></c>", styles.id(style), esc(&out)), format!("<i>={}</i>", esc(&f)), true)
                            }
                            Err(why) => {
                                warnings.push(format!("{}!{at} (={f}) is not a valid formula, so it was saved as text: {why}", sh.name));
                                let t = format!("={f}");
                                (as_text(&t, &mut style, &mut widths), esc(&t), false)
                            }
                        }
                    }
                };
                xml_rows += &x;
                rows_html += &format!("<td{}>{shown}</td>", if num { " class=n" } else { "" });
            }
            xml_rows += "</row>";
            rows_html += "</tr>";
        }
        let n = sh.rows.len();
        let pane = header.map(|h| format!("<pane ySplit=\"{0}\" topLeftCell=\"A{1}\" activePane=\"bottomLeft\" state=\"frozen\"/>", h + 1, h + 2)).unwrap_or_default();
        let last = (0..n).rev().find(|&r| !is_total(&sh.rows[r])).unwrap_or(0);
        let filter = header.filter(|h| last > h + 1).map(|h| format!("<autoFilter ref=\"A{}:{}{}\"/>", h + 1, col_name(cols - 1), last + 1)).unwrap_or_default();
        let col_xml: String = widths.iter().enumerate().map(|(i, w)| format!("<col min=\"{0}\" max=\"{0}\" width=\"{1}\" customWidth=\"1\"/>", i + 1, w + 4)).collect();
        p.add(
            &format!("xl/worksheets/sheet{}.xml", si + 1),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
            format!("<worksheet xmlns=\"{NS}\"><sheetPr><pageSetUpPr fitToPage=\"1\"/></sheetPr><dimension ref=\"A1:{}{n}\"/><sheetViews><sheetView workbookViewId=\"0\"{}>{pane}</sheetView></sheetViews><sheetFormatPr defaultRowHeight=\"15\"/><cols>{col_xml}</cols><sheetData>{xml_rows}</sheetData>{filter}<pageSetup orientation=\"landscape\" fitToHeight=\"0\"/></worksheet>", col_name(cols - 1), if si == 0 { " tabSelected=\"1\"" } else { "" }),
        );
        let letters: String = (0..cols).map(|c| format!("<th>{}</th>", col_name(c))).collect();
        html += &format!("<h3>{}</h3><table><tr><th></th>{letters}</tr>{rows_html}</table>", esc(&sh.name));
    }
    let ct = |s: &str| format!("application/vnd.openxmlformats-officedocument.spreadsheetml.{s}+xml");
    let tabs: String = names.iter().enumerate().map(|(i, n)| format!("<sheet name=\"{}\" sheetId=\"{1}\" r:id=\"rId{1}\"/>", esc(n), i + 1)).collect();
    p.add("xl/workbook.xml", &ct("sheet.main"), format!("<workbook xmlns=\"{NS}\" xmlns:r=\"{NS_R}\"><sheets>{tabs}</sheets><calcPr calcId=\"191029\" fullCalcOnLoad=\"1\"/></workbook>"));
    p.add("xl/styles.xml", &ct("styles"), styles.xml());
    let mut rels: Vec<(String, &str, String)> = (1..=n_sheets).map(|i| (format!("rId{i}"), "worksheet", format!("worksheets/sheet{i}.xml"))).collect();
    rels.push((format!("rId{}", n_sheets + 1), "styles", "styles.xml".into()));
    p.rels("xl/_rels/workbook.xml.rels", &rels);
    p.root("xl/workbook.xml", &names[0]);
    let more = warnings.len().saturating_sub(5);
    warnings.truncate(5);
    if more > 0 {
        warnings.push(format!("…and {more} more formula problems"));
    }
    let rows: usize = sheets.iter().map(|s| s.rows.len()).sum();
    let mut summary = format!("{n_sheets} sheet{}, {rows} rows", if n_sheets == 1 { "" } else { "s" });
    if !notes.is_empty() {
        notes.truncate(4);
        summary += &format!("; corrected {}", notes.join("; "));
    }
    if n_formulas > 0 {
        summary += &format!(", {n_formulas} formulas");
        html = format!("<p>Formulas calculate when you open the file.</p>{html}");
    }
    let css = "body{padding:14px;font-size:13px}p{color:#5f6b7a;margin:0 0 6px}h3{margin:14px 0 6px;font-size:14px}td,th{border:1px solid #d5dae1;padding:4px 8px;text-align:left;vertical-align:top;max-width:340px}th{background:#f1f3f6;color:#7a8594;font-weight:400;text-align:center}td.n{text-align:right}.h td{background:#1f3a5f;color:#fff;font-weight:700}.t td{font-weight:700;border-top:2px solid #1f3a5f}i{color:#2f6db5;font-style:normal;font-family:monospace;font-weight:400}";
    Ok(Built { bytes: p.finish()?, html: html_page(css, &html), summary, warnings })
}

#[cfg(test)]
mod tests {
    use super::super::tests::part;
    use super::*;

    #[test]
    fn cells_are_typed_like_excel() {
        assert_eq!(parse_cell("1200"), Cell::Num(1200.0, "General".into()));
        assert_eq!(parse_cell("$1,200.50"), Cell::Num(1200.5, "\"$\"#,##0.00".into()));
        assert_eq!(parse_cell("-3.5%"), Cell::Num(-0.035, "0.0%".into()));
        assert_eq!(parse_cell("2026-01-01"), Cell::Num(46023.0, "yyyy-mm-dd".into()));
        for t in ["007", "+923001234567", "1.2.3", "12345678901234567", "N/A", "3 kg", "1,2"] {
            assert!(matches!(parse_cell(t), Cell::Text(_)), "{t}: {:?}", parse_cell(t));
        }
        assert_eq!(show(-1234.5, "\"$\"#,##0.00"), "-$1,234.50");
        assert_eq!((col_name(0), col_name(25), col_name(26), col_name(702)), ("A".into(), "Z".into(), "AA".into(), "AAA".into()));
    }

    #[test]
    fn csv_keeps_formula_commas() {
        assert_eq!(split_csv("Total,=SUM(B2,B3),\"a, \"\"b\"\"\",=IF(A1=\"x,y\",1,2)", ','), vec!["Total", "=SUM(B2,B3)", "a, \"b\"", "=IF(A1=\"x,y\",1,2)"]);
    }

    #[test]
    fn formula_checks() {
        let sheets = vec!["Data 1".to_string()];
        let ok = |f: &str| check_formula(f, &sheets).unwrap_or_else(|e| panic!("{f}: {e}")).0;
        assert_eq!(ok("sum(b2:b5)*1.1"), "SUM(B2:B5)*1.1");
        assert_eq!(ok("IF(A1>=2;\"hi\";-B1%)"), "IF(A1>=2,\"hi\",-B1%)");
        assert_eq!(ok("'data 1'!A1+TODAY()"), "'Data 1'!A1+TODAY()");
        assert_eq!(ok("IFS(A1=1,LOG10(5),TRUE,0)"), "_xlfn.IFS(A1=1,LOG10(5),TRUE,0)");
        assert_eq!(ok("SUM(A:A)"), "SUM(A:A)");
        for bad in ["WEBSERVICE(\"http://x\")", "cmd|'/c calc'!A1", "SUM(A1", "A1+", "A1 B1", "Price*2", "[x.xlsx]S!A1", "Nope!A1", "*2", "SUM(A1,,*2)", "\"open", "HYPERLINK(\"http://x\")"] {
            assert!(check_formula(bad, &sheets).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn builds_workbook() {
        let b = build("# Sheet: Budget\nItem,Qty,Price,Total\nPen,2,$1.50,=B{row}*C{row}\nInk,1,$12,=B3*C3\nTotal,,,=SUM(D2:D{prev})\n\n# Sheet: Summary\n| Name | Value |\n|---|---|\n| All | =Budget!D4 |\n").unwrap();
        assert_eq!(b.summary, "2 sheets, 6 rows, 4 formulas");
        assert!(b.warnings.is_empty(), "{:?}", b.warnings);
        let s = part(&b.bytes, "xl/worksheets/sheet1.xml");
        assert!(s.contains("<f>B2*C2</f>") && s.contains("<f>SUM(D2:D3)</f>"));
        assert!(s.contains("ySplit=\"1\"") && s.contains("<autoFilter ref=\"A1:D3\"/>"), "total row is outside the filter: {s}");
        assert!(part(&b.bytes, "xl/worksheets/sheet2.xml").contains("<f>'Budget'!D4</f>"));
        // The total and the summary sheet both show money, like the prices they come from.
        let st = part(&b.bytes, "xl/styles.xml");
        let id = st.split("formatCode=\"&quot;$&quot;#,##0.00").next().unwrap().rsplit("numFmtId=\"").next().unwrap()[..3].to_string();
        let money = |sheet: &str, cell: &str| {
            let x = part(&b.bytes, sheet);
            let s: usize = x.split(&format!("r=\"{cell}\" s=\"")).nth(1).unwrap().split('"').next().unwrap().parse().unwrap();
            st.split("<cellXfs").nth(1).unwrap().split("<xf ").nth(s + 1).unwrap().contains(&format!("numFmtId=\"{id}\""))
        };
        assert!(money("xl/worksheets/sheet1.xml", "D4") && money("xl/worksheets/sheet2.xml", "B2"));
    }

    #[test]
    fn short_totals_are_extended_and_total_rows_found() {
        // Exactly what Qwen3.5-4B wrote: four rows of data, a total over three.
        let b = build("# Sheet: Budget\nItem,Planned\nRent,1000\nFood,300\nTransport,50\nSavings,200\nTotal,=SUM(B2:B4)\n# Sheet: Summary\nMeasure,Value\nTotal spent,=Budget!B4\nAll,=Budget!B{total}").unwrap();
        assert!(part(&b.bytes, "xl/worksheets/sheet1.xml").contains("<f>SUM(B2:B5)</f>"));
        assert!(b.summary.contains("corrected Budget!B6"), "{}", b.summary);
        assert!(b.warnings.len() == 1 && b.warnings[0].contains("row 6"), "{:?}", b.warnings);
        assert!(part(&b.bytes, "xl/worksheets/sheet2.xml").contains("<f>'Budget'!B6</f>"));
        // Subtotals and partial sums that are meant to be partial stay as written.
        let b = build("Item,V\na,1\nSubtotal,=SUM(B2:B2)\nTax,1\nTotal,=SUM(B2:B2)\n").unwrap();
        assert!(!b.summary.contains("corrected"), "{}", b.summary);
        let b = build("Item,V,W\na,1,=B{row}/B${total}\nTotal,=SUM(B2:B{prev})\n").unwrap();
        assert!(part(&b.bytes, "xl/worksheets/sheet1.xml").contains("<f>B2/B$3</f>"));
    }

    #[test]
    fn formula_problems_are_reported() {
        let b = build("a,b\n1,=SUM(B1:B2)\n2,=FOO(A1)").unwrap();
        assert!(b.warnings[0].contains("B2") && b.warnings[0].contains("circular"), "{:?}", b.warnings);
        assert!(b.warnings[1].contains("FOO"), "{:?}", b.warnings);
        assert!(part(&b.bytes, "xl/worksheets/sheet1.xml").contains("=FOO(A1)"), "kept as text");
        assert!(build("\n\n").is_err());
    }
}
