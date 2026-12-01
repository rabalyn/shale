//! DokuWiki syntax to Markdown, the block part (IMP-080, IMP-085): headings, lists, code, tables, quotes, rules and the
//! containers of the wrap, note and folded plugins. The text of every line goes through [`Inline`].
//!
//! The text is hostile (an imported wiki can hold anything): every pass is linear in the size of the page, the matching of
//! container tags is one pass with a stack, and containers nest to a fixed depth.

use super::inline::{Cx, Finding, Inline};
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

/// How deep containers (`<WRAP>`, `<note>`, `++++`) nest; a deeper one is written as text.
const MAX_NEST: usize = 12;

/// One page as Markdown.
pub struct Converted {
    pub body: String,
    pub tags: Vec<String>,
    pub findings: Vec<Finding>,
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a fixed pattern"))
}

/// Convert the text of the page `cx.id`.
pub fn convert(text: &str, cx: &Cx) -> Converted {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = text.split('\n').map(String::from).collect();
    let mut inl = Inline::new(cx);
    let mut out = blocks(&lines, &mut inl, 0);
    if !inl.footnotes.is_empty() {
        out.push(String::new());
        for (i, note) in inl.footnotes.clone().iter().enumerate() {
            out.push(format!("[^{}]: {}", i + 1, note.replace('\n', " ")));
        }
    }
    Converted { body: tidy(&out), tags: inl.tags, findings: inl.findings }
}

/// The lines joined: no blank line at the ends, never more than one in a row, one line break at the end.
fn tidy(lines: &[String]) -> String {
    let mut out: Vec<&str> = Vec::new();
    for l in lines {
        if l.trim().is_empty() {
            if out.last().is_some_and(|p| !p.is_empty()) {
                out.push("");
            }
        } else {
            out.push(l.trim_end_matches([' ', '\t']).trim_end_matches('\r'));
        }
    }
    while out.last() == Some(&"") {
        out.pop();
    }
    if out.is_empty() {
        String::new()
    } else {
        format!("{}\n", out.join("\n"))
    }
}

/// A blank line unless the output ends with one (or is empty).
fn blank(out: &mut Vec<String>) {
    if out.last().is_some_and(|l| !l.is_empty()) {
        out.push(String::new());
    }
}

/// A fence that no line of `body` can end.
fn fence_for(body: &str) -> String {
    let mut longest = 0;
    for l in body.lines() {
        let n = l.trim_start().chars().take_while(|c| *c == '`').count();
        longest = longest.max(n);
    }
    "`".repeat((longest + 1).max(3))
}

fn fenced(out: &mut Vec<String>, lang: &str, body: &str) {
    blank(out);
    let fence = fence_for(body);
    out.push(format!("{fence}{lang}"));
    out.extend(body.trim_end_matches('\n').split('\n').map(String::from));
    out.push(fence);
    out.push(String::new());
}

// ---------------------------------------------------------------- containers

/// A `<WRAP …>`, `<note …>`, `<block …>`, `<div …>` or `<box …>` tag, opening or closing.
struct Token {
    start: usize,
    end: usize,
    closing: bool,
    name: String,
    attrs: String,
}

fn container_tokens(line: &str) -> Vec<Token> {
    static TOKEN: OnceLock<Regex> = OnceLock::new();
    re(&TOKEN, r"(?i)<(/?)(wrap|note|block|div|box)\b([^>]*)>")
        .captures_iter(line)
        .map(|c| {
            let m = c.get(0).expect("whole match");
            Token { start: m.start(), end: m.end(), closing: &c[1] == "/", name: c[2].to_ascii_lowercase(), attrs: c[3].trim().to_string() }
        })
        .collect()
}

/// For every opening tag (line, index on the line) its closing tag, matched with one pass and a stack.
fn container_pairs(lines: &[String]) -> HashMap<(usize, usize), (usize, usize)> {
    let mut pairs = HashMap::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut in_code = false;
    for (i, line) in lines.iter().enumerate() {
        let lower = line.to_ascii_lowercase();
        // the inside of a code block holds no tag of ours
        if !in_code && is_verbatim_open(&lower) && !lower.contains("</") {
            in_code = true;
            continue;
        }
        if in_code {
            if lower.contains("</code>") || lower.contains("</file>") || lower.contains("</php>") || lower.contains("</html>") || lower.contains("</nowiki>") || lower.contains("</mermaid>") {
                in_code = false;
            }
            continue;
        }
        for (k, t) in container_tokens(line).iter().enumerate() {
            if !t.closing {
                stack.push((i, k));
            } else if let Some(open) = stack.pop() {
                pairs.insert(open, (i, k));
            }
        }
    }
    pairs
}

fn is_verbatim_open(lower: &str) -> bool {
    static OPEN: OnceLock<Regex> = OnceLock::new();
    re(&OPEN, r"^\s*<(code|file|php|html|mermaid|nowiki)(\s[^>]*)?>").is_match(lower)
}

/// The callout type of a container, or `None` when it only lays out (and is written without a box).
fn callout_kind(name: &str, attrs: &str) -> Option<&'static str> {
    let words: Vec<String> = attrs.split_whitespace().map(|w| w.to_ascii_lowercase()).collect();
    let has = |w: &str| words.iter().any(|x| x == w);
    match name {
        "note" => Some(if has("tip") {
            "tip"
        } else if has("important") {
            "important"
        } else if has("warning") {
            "warning"
        } else {
            "note"
        }),
        "wrap" => ["info", "tip", "important", "warning", "danger", "alert", "help", "todo", "download"].iter().find(|k| has(k)).map(|k| match *k {
            "alert" => "danger",
            "help" => "question",
            "download" => "note",
            other => other,
        }),
        _ => None,
    }
}

/// For every opening `++++ Title|` line its closing `++++` line.
fn fold_pairs(lines: &[String]) -> HashMap<usize, usize> {
    let mut pairs = HashMap::new();
    let mut stack = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t == "++++" {
            if let Some(open) = stack.pop() {
                pairs.insert(open, i);
            }
        } else if t.starts_with("++++") {
            stack.push(i);
        }
    }
    pairs
}

// ---------------------------------------------------------------- the blocks

fn blocks(lines: &[String], inl: &mut Inline, depth: usize) -> Vec<String> {
    static VERBATIM: OnceLock<Regex> = OnceLock::new();
    static HEADING: OnceLock<Regex> = OnceLock::new();
    static LIST: OnceLock<Regex> = OnceLock::new();
    static QUOTE: OnceLock<Regex> = OnceLock::new();
    let verbatim = re(&VERBATIM, r"(?i)^\s*<(code|file|php|html|mermaid|nowiki)(\s[^>]*)?>");
    let heading = re(&HEADING, r"^(={2,6})\s*(.*?)\s*=*\s*$");
    let list = re(&LIST, r"^((?:  |\t)[ \t]*)([*-])[ \t]+(.*)$");
    let quote = re(&QUOTE, r"^(>+)\s?(.*)$");
    let containers = if depth < MAX_NEST { container_pairs(lines) } else { HashMap::new() };
    let folds = if depth < MAX_NEST { fold_pairs(lines) } else { HashMap::new() };
    // the tags that were searched for and not found: a later one cannot find its end either
    let mut unclosed: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let mut widths: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].as_str();
        let is_list = list.is_match(line);
        if !is_list && !widths.is_empty() {
            widths.clear();
            blank(&mut out);
        }
        // code and other verbatim blocks
        if let Some(c) = verbatim.captures(line) {
            let tag = c[1].to_ascii_lowercase();
            if !unclosed.contains(&tag) {
                let attrs = c.get(2).map_or("", |m| m.as_str()).trim().to_string();
                let first = &line[c.get(0).expect("whole match").end()..];
                let close = format!("</{tag}>");
                let mut body = String::new();
                let (mut j, mut cur, mut found) = (i, first.to_string(), None);
                loop {
                    if let Some(p) = cur.to_ascii_lowercase().find(&close) {
                        body.push_str(&cur[..p]);
                        found = Some((j, cur[p + close.len()..].to_string()));
                        break;
                    }
                    body.push_str(&cur);
                    j += 1;
                    if j >= lines.len() {
                        break;
                    }
                    body.push('\n');
                    cur = lines[j].clone();
                }
                match found {
                    Some((end, tail)) => {
                        let body = body.strip_prefix('\n').unwrap_or(&body).to_string();
                        let lang = match tag.as_str() {
                            "code" => attrs.split_whitespace().next().filter(|l| *l != "-" && l.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '#' | '.'))).unwrap_or("").to_string(),
                            "mermaid" => "mermaid".to_string(),
                            "php" | "html" => {
                                inl.finding_once(Finding::Lossy(format!("`<{tag}>` blocks (they run or insert code in DokuWiki) are kept as code")));
                                tag.clone()
                            }
                            _ => String::new(),
                        };
                        fenced(&mut out, &lang, &body);
                        if !tail.trim().is_empty() {
                            out.push(inl.line(&tail, false));
                        }
                        i = end + 1;
                        continue;
                    }
                    None => unclosed.push(tag),
                }
            }
        }
        // containers: <WRAP>, <note>
        if depth < MAX_NEST {
            let tokens = container_tokens(line);
            if let Some(open) = tokens.first().filter(|t| !t.closing && line[..t.start].trim().is_empty()) {
                if let Some(&(j, k)) = containers.get(&(i, 0)) {
                    let close_tok = &container_tokens(&lines[j])[k];
                    let mut body: Vec<String> = Vec::new();
                    if j == i {
                        body.push(line[open.end..close_tok.start].to_string());
                    } else {
                        body.push(line[open.end..].to_string());
                        body.extend(lines[i + 1..j].iter().cloned());
                        body.push(lines[j][..close_tok.start].to_string());
                    }
                    let tail = lines[j][close_tok.end..].to_string();
                    let inner = blocks(&body, inl, depth + 1);
                    match callout_kind(&open.name, &open.attrs) {
                        Some(kind) => {
                            blank(&mut out);
                            out.push(format!("> [!{kind}]"));
                            for l in inner.iter().skip_while(|l| l.is_empty()) {
                                out.push(if l.is_empty() { ">".to_string() } else { format!("> {l}") });
                            }
                            while out.last().is_some_and(|l| l == ">") {
                                out.pop();
                            }
                            out.push(String::new());
                        }
                        None => {
                            inl.finding_once(Finding::Lossy(format!(
                                "the layout of `<{}{}>` (columns, width, alignment) is dropped, its text stays",
                                open.name.to_uppercase(),
                                if open.attrs.is_empty() { String::new() } else { format!(" {}", open.attrs) }
                            )));
                            out.extend(inner);
                        }
                    }
                    if !tail.trim().is_empty() {
                        out.push(inl.line(&tail, false));
                    }
                    i = j + 1;
                    continue;
                }
            }
        }
        // the folded plugin: `++++ Title|` … `++++`
        if depth < MAX_NEST {
            if let Some(&end) = folds.get(&i) {
                let title = line.trim().trim_start_matches('+').trim().trim_end_matches('|').trim();
                let inner = blocks(&lines[i + 1..end], inl, depth + 1);
                blank(&mut out);
                out.push("<details>".into());
                out.push(format!("<summary>{}</summary>", if title.is_empty() { "…".to_string() } else { inl.line(title, false) }));
                out.push(String::new());
                out.extend(inner);
                out.push(String::new());
                out.push("</details>".into());
                out.push(String::new());
                i = end + 1;
                continue;
            }
        }
        // a table
        if line.starts_with('^') || line.starts_with('|') {
            let mut rows = Vec::new();
            let mut j = i;
            while j < lines.len() && (lines[j].starts_with('^') || lines[j].starts_with('|')) {
                rows.push(lines[j].trim().to_string());
                j += 1;
            }
            table(&mut out, &rows, inl);
            i = j;
            continue;
        }
        // headings
        if let Some(c) = heading.captures(line).filter(|c| !c[2].is_empty()) {
            let level = 7 - c[1].len();
            blank(&mut out);
            out.push(format!("{} {}", "#".repeat(level), inl.line(&c[2], false)));
            out.push(String::new());
            i += 1;
            continue;
        }
        // a rule
        if line.trim().len() >= 4 && line.trim().chars().all(|c| c == '-') && !line.starts_with(' ') {
            blank(&mut out);
            out.push("---".into());
            out.push(String::new());
            i += 1;
            continue;
        }
        // lists
        if let Some(c) = list.captures(line) {
            let indent: usize = c[1].chars().map(|ch| if ch == '\t' { 2 } else { 1 }).sum();
            let level = (indent / 2).clamp(1, widths.len() + 1);
            if widths.is_empty() {
                blank(&mut out);
            }
            widths.truncate(level - 1);
            let pad: usize = widths.iter().sum();
            let (marker, width) = if &c[2] == "*" { ("-", 2) } else { ("1.", 3) };
            widths.push(width);
            out.push(format!("{}{marker} {}", " ".repeat(pad), inl.line(&c[3], false)));
            i += 1;
            continue;
        }
        // preformatted text: lines that start with two spaces or a tab
        if line.starts_with("  ") || line.starts_with('\t') {
            let mut body = Vec::new();
            let mut j = i;
            while j < lines.len() && (lines[j].starts_with("  ") || lines[j].starts_with('\t')) && !list.is_match(&lines[j]) {
                body.push(lines[j].strip_prefix("  ").or_else(|| lines[j].strip_prefix('\t')).unwrap_or(&lines[j]).to_string());
                j += 1;
            }
            if !body.is_empty() {
                fenced(&mut out, "", &body.join("\n"));
                i = j;
                continue;
            }
        }
        // quotes
        if let Some(c) = quote.captures(line) {
            if out.last().is_some_and(|l| !l.is_empty() && !l.starts_with('>')) {
                blank(&mut out);
            }
            out.push(format!("{} {}", ">".repeat(c[1].len()), inl.line(&c[2], false)).trim_end().to_string());
            i += 1;
            // a line that is not a quote ends it
            if lines.get(i).is_none_or(|n| !quote.is_match(n)) {
                out.push(String::new());
            }
            continue;
        }
        // text
        if line.trim().is_empty() {
            out.push(String::new());
        } else {
            let text = inl.line(line, false);
            if text.trim().is_empty() {
                // a line that held only a `{{tag>…}}` or a macro
            } else {
                out.push(escape_start(&text));
            }
        }
        i += 1;
    }
    out
}

/// A line of text that would start a list, a heading or a quote in Markdown is written so that it does not.
fn escape_start(text: &str) -> String {
    static START: OnceLock<Regex> = OnceLock::new();
    let r = re(&START, r"^(\s*)([#>+\-]|\d+[.)])(\s|$)");
    match r.captures(text) {
        Some(c) if &c[2] == "-" || &c[2] == "+" || &c[2] == "#" || &c[2] == ">" => format!("{}\\{}", &c[1], &text[c[1].len()..]),
        Some(c) => {
            let at = c[1].len() + c[2].len() - 1;
            format!("{}\\{}", &text[..at], &text[at..])
        }
        None => text.to_string(),
    }
}

// ---------------------------------------------------------------- tables

struct Cell {
    text: String,
    header: bool,
    colspan: usize,
    rowspan: usize,
    /// a `:::` cell: part of the cell above it
    covered: bool,
    align: Option<&'static str>,
}

/// The cells of one row: the separators `^` and `|` outside of links, images and literal text.
fn cells_of(row: &str) -> Vec<(bool, String)> {
    let b: Vec<char> = row.chars().collect();
    let mut seps: Vec<(usize, bool)> = Vec::new();
    let (mut link, mut image, mut literal) = (0usize, 0usize, false);
    let mut i = 0;
    while i < b.len() {
        let pair = (b[i], b.get(i + 1).copied());
        match pair {
            ('[', Some('[')) => {
                link += 1;
                i += 2;
                continue;
            }
            (']', Some(']')) if link > 0 => {
                link -= 1;
                i += 2;
                continue;
            }
            ('{', Some('{')) => {
                image += 1;
                i += 2;
                continue;
            }
            ('}', Some('}')) if image > 0 => {
                image -= 1;
                i += 2;
                continue;
            }
            ('%', Some('%')) => {
                literal = !literal;
                i += 2;
                continue;
            }
            _ => {}
        }
        if (b[i] == '|' || b[i] == '^') && link == 0 && image == 0 && !literal {
            seps.push((i, b[i] == '^'));
        }
        i += 1;
    }
    let mut cells = Vec::new();
    for (k, (at, header)) in seps.iter().enumerate() {
        let to = seps.get(k + 1).map_or(b.len(), |n| n.0);
        let text: String = b[at + 1..to].iter().collect();
        // the text after the last separator is no cell unless it holds something
        if k + 1 == seps.len() && text.trim().is_empty() {
            break;
        }
        cells.push((*header, text));
    }
    cells
}

fn table(out: &mut Vec<String>, rows: &[String], inl: &mut Inline) {
    let mut grid: Vec<Vec<Cell>> = Vec::new();
    let mut owner: Vec<Option<(usize, usize)>> = Vec::new();
    let mut merged = false;
    for (r, row) in rows.iter().enumerate() {
        let mut cells: Vec<Cell> = Vec::new();
        for (header, raw) in cells_of(row) {
            if raw.is_empty() && !cells.is_empty() {
                // two separators with nothing between: the cell before spans one more column
                if let Some(prev) = cells.last_mut() {
                    prev.colspan += 1;
                }
                merged = true;
                continue;
            }
            let (lead, trail) = (raw.len() - raw.trim_start().len(), raw.len() - raw.trim_end().len());
            let align = match (lead >= 2, trail >= 2) {
                (true, true) => Some("center"),
                (true, false) => Some("right"),
                (false, true) => Some("left"),
                _ => None,
            };
            let text = raw.trim().to_string();
            let covered = text == ":::";
            if covered {
                // the column this cell is in: the cells before it, with their spans
                let col: usize = cells.iter().map(|c| c.colspan).sum();
                if let Some(Some((or, oc))) = owner.get(col).copied() {
                    if let Some(above) = grid.get_mut(or).and_then(|g| g.get_mut(oc)) {
                        above.rowspan += 1;
                    }
                }
                merged = true;
            }
            cells.push(Cell { text, header, colspan: 1, rowspan: 1, covered, align });
        }
        // who owns which column now (the spans of this row are final)
        let mut col = 0;
        for (c, cell) in cells.iter().enumerate() {
            if owner.len() < col + cell.colspan {
                owner.resize(col + cell.colspan, None);
            }
            if !cell.covered {
                for slot in owner.iter_mut().skip(col).take(cell.colspan) {
                    *slot = Some((r, c));
                }
            }
            col += cell.colspan;
        }
        grid.push(cells);
    }
    blank(out);
    if merged {
        inl.finding_once(Finding::Lossy("a table with merged cells (colspan, rowspan) is written as an HTML table; the text of its cells stays Markdown".into()));
        out.push("<table>".into());
        for row in &grid {
            let mut line = String::from("<tr>");
            for cell in row.iter().filter(|c| !c.covered) {
                let tag = if cell.header { "th" } else { "td" };
                let span = format!("{}{}", if cell.colspan > 1 { format!(" colspan=\"{}\"", cell.colspan) } else { String::new() }, if cell.rowspan > 1 { format!(" rowspan=\"{}\"", cell.rowspan) } else { String::new() });
                line.push_str(&format!("<{tag}{span}>{}</{tag}>", inl.line(&cell.text, false)));
            }
            line.push_str("</tr>");
            out.push(line);
        }
        out.push("</table>".into());
        out.push(String::new());
        return;
    }
    let width = grid.iter().map(Vec::len).max().unwrap_or(0);
    if width == 0 {
        return;
    }
    let header_row = grid.first().is_some_and(|r| r.iter().any(|c| c.header));
    let aligns: Vec<Option<&'static str>> = (0..width).map(|c| grid.first().and_then(|r| r.get(c)).and_then(|cell| cell.align)).collect();
    let mut text_rows: Vec<Vec<String>> = Vec::new();
    for (r, row) in grid.iter().enumerate() {
        let mut cells: Vec<String> = row
            .iter()
            .map(|c| {
                let t = inl.line(&c.text, true);
                if c.header && (r > 0 || !header_row) && !t.is_empty() {
                    format!("**{t}**")
                } else {
                    t
                }
            })
            .collect();
        cells.resize(width, String::new());
        text_rows.push(cells);
    }
    let line = |cells: &[String]| format!("|{}|", cells.iter().map(|c| format!(" {c} ")).collect::<Vec<_>>().join("|"));
    let (head, rest) = if header_row { (text_rows[0].clone(), &text_rows[1..]) } else { (vec![String::new(); width], &text_rows[..]) };
    out.push(line(&head));
    out.push(format!(
        "|{}|",
        aligns
            .iter()
            .map(|a| match a {
                Some("center") => " :---: ",
                Some("right") => " ---: ",
                Some("left") => " :--- ",
                _ => " --- ",
            })
            .collect::<Vec<_>>()
            .join("|")
    ));
    for r in rest {
        out.push(line(r));
    }
    out.push(String::new());
}
