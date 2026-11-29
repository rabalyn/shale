//! A clip's HTML as Markdown (CLIP-034 to CLIP-038). The HTML is parsed again here and only the allowlist of
//! CLIP-024 and CLIP-025 is kept: every other element is dropped (its text and allowed children stay, except
//! script-like elements, whose content goes too), every attribute but `href`, `src`, `alt` and `title` is
//! dropped, and what is written cannot add Markdown or wiki-link syntax of its own. Nothing is fetched.

use crate::social::markup::{decode_entities, md_url, read_tag};

/// Elements nested deeper than this are not kept as a tree (a flat document is not a bomb).
const MAX_DEPTH: usize = 64;
/// More nodes than this are cut off.
const MAX_NODES: usize = 200_000;

const ALLOWED: &[&str] =
    &["h1", "h2", "h3", "h4", "h5", "h6", "p", "a", "img", "ul", "ol", "li", "table", "thead", "tbody", "tfoot", "tr", "th", "td", "pre", "code", "blockquote", "em", "strong", "del", "br", "hr", "video", "details", "summary", "aside"];
const VOID: &[&str] = &["br", "hr", "img"];
/// Elements whose content is never text of the page.
const OPAQUE: &[&str] = &["script", "style", "template", "noscript", "textarea", "title", "head", "iframe", "object", "svg", "math", "select"];

/// The largest width or height of a picture that is taken as the size it was drawn at (CLIP-082); a larger or
/// a malformed number is no size.
const MAX_SIZE: u32 = 16_384;

/// The size of a picture as the page drew it, in CSS pixels: `width` and `height` both, whole numbers of digits
/// between 1 and [`MAX_SIZE`]; anything else (a sign, a unit, a fraction, zero, a number out of range, one of the
/// two missing) is no size (CLIP-082, a clip is hostile input).
fn drawn_size(width: Option<&str>, height: Option<&str>) -> Option<(u32, u32)> {
    fn number(v: &str) -> Option<u32> {
        if v.is_empty() || v.len() > 5 || !v.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        v.parse::<u32>().ok().filter(|n| (1..=MAX_SIZE).contains(n))
    }
    Some((number(width?)?, number(height?)?))
}

#[derive(Debug)]
enum Node {
    Text(String),
    /// `size` is the drawn size of an `img` (width and height), else None.
    El {
        name: &'static str,
        href: Option<String>,
        src: Option<String>,
        alt: String,
        title: String,
        size: Option<(u32, u32)>,
        kids: Vec<Node>,
    },
}

/// The tree of the allowlisted elements of `html`.
fn parse(html: &str) -> Vec<Node> {
    let mut stack: Vec<(&'static str, Node)> = Vec::new();
    let mut top: Vec<Node> = Vec::new();
    let mut rest = html;
    let mut count = 0usize;
    fn push(stack: &mut [(&'static str, Node)], top: &mut Vec<Node>, node: Node) {
        let list = match stack.last_mut() {
            Some((_, Node::El { kids, .. })) => kids,
            _ => top,
        };
        // neighbouring text is one text, so a character at the end of one piece is not taken for the end of the text
        match (list.last_mut(), node) {
            (Some(Node::Text(last)), Node::Text(t)) => last.push_str(&t),
            (_, node) => list.push(node),
        }
    }
    fn close(stack: &mut Vec<(&'static str, Node)>, top: &mut Vec<Node>) {
        if let Some((_, node)) = stack.pop() {
            push(stack, top, node);
        }
    }
    while !rest.is_empty() && count < MAX_NODES {
        let Some(p) = rest.find('<') else {
            push(&mut stack, &mut top, Node::Text(decode_entities(rest)));
            break;
        };
        if p > 0 {
            push(&mut stack, &mut top, Node::Text(decode_entities(&rest[..p])));
            count += 1;
        }
        rest = &rest[p..];
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        let Some((tag, used)) = read_tag(&rest[1..]) else {
            push(&mut stack, &mut top, Node::Text("<".into()));
            rest = &rest[1..];
            continue;
        };
        rest = &rest[1 + used..];
        if OPAQUE.contains(&tag.name.as_str()) {
            if !tag.closing {
                let end = format!("</{}", tag.name);
                let lower = rest.to_ascii_lowercase();
                rest = lower.find(&end).and_then(|e| rest[e..].find('>').map(|g| &rest[e + g + 1..])).unwrap_or("");
            }
            continue;
        }
        let Some(&name) = ALLOWED.iter().find(|a| **a == tag.name) else { continue };
        count += 1;
        if tag.closing {
            if let Some(at) = stack.iter().rposition(|(n, _)| *n == name) {
                while stack.len() > at {
                    close(&mut stack, &mut top);
                }
            }
            continue;
        }
        let attr = |k: &str| tag.attr(k).map(str::to_string);
        let size = if name == "img" { drawn_size(tag.attr("width"), tag.attr("height")) } else { None };
        let node = Node::El { name, href: attr("href"), src: attr("src"), alt: attr("alt").unwrap_or_default(), title: attr("title").unwrap_or_default(), size, kids: Vec::new() };
        if VOID.contains(&name) {
            push(&mut stack, &mut top, node);
        } else if stack.len() >= MAX_DEPTH {
            // too deep: its children are kept, the element itself is not
        } else {
            // an open li, p, td or tr ends at the next one of its kind
            let implied: &[&str] = match name {
                "li" => &["li"],
                "p" => &["p"],
                "td" | "th" => &["td", "th"],
                "tr" => &["tr"],
                _ => &[],
            };
            if let Some((top_name, _)) = stack.last() {
                if implied.contains(top_name) {
                    close(&mut stack, &mut top);
                    if name == "tr" && stack.last().is_some_and(|(n, _)| matches!(*n, "td" | "th")) {
                        close(&mut stack, &mut top);
                    }
                }
            }
            stack.push((name, node));
        }
    }
    while !stack.is_empty() {
        close(&mut stack, &mut top);
    }
    top
}

/// What an image becomes: its address, alt text and title as the page had them, and the size it was drawn at
/// when the page said one (CLIP-082). The importer decides whether the picture is embedded (CLIP-047) and how big
/// (CLIP-083) or stays a link.
pub type ImageSink<'a> = dyn FnMut(&str, &str, &str, Option<(u32, u32)>) -> String + 'a;

/// The hard line break of a `<br>` while a paragraph is built: a character no page text can carry (it is taken
/// out of the text), turned into two spaces and a line break by [`hard`] when the paragraph is whole.
const BR: char = '\u{1}';

/// Text that cannot add Markdown or wiki-link syntax of its own (CLIP-038). Only what would really take effect
/// is escaped: a backslash before punctuation, a backtick, a bracket, `*` and `_` that could open or close
/// emphasis, `<` that would start a tag, `&` that would start an entity, `$` that could open math, `~~`, `%%`
/// and `==` (comment and highlight), a `#` that would make a tag, and a `^id` that would end a line as a block
/// id. `%`, `!`, `.`, `|` and a lone `~`, `=`, `$` or `^` are text. What only matters at the start of a line is
/// left to [`guard_line_start`], a `|` to the table cell.
pub fn escape(text: &str) -> String {
    let c: Vec<char> = text.chars().filter(|c| *c != BR).collect();
    let at = |i: usize| c.get(i).copied();
    let before = |i: usize| i.checked_sub(1).and_then(|j| c.get(j).copied());
    let end = |i: usize| c[i + 1..].iter().all(|x| x.is_whitespace());
    let dollars = c.iter().filter(|x| **x == '$').count();
    let mut out = String::with_capacity(text.len());
    for i in 0..c.len() {
        let (prev, next) = (before(i), at(i + 1));
        let flank = |x: Option<char>| x.is_some_and(char::is_whitespace);
        let escape = match c[i] {
            '\\' => next.is_none_or(|n| n.is_ascii_punctuation()),
            '`' | '[' | ']' => true,
            '*' => !(flank(prev) && flank(next)),
            '_' => !((prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric)) || (flank(prev) && flank(next))),
            '<' => next.is_none_or(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?')),
            // the `!` of `<!--` too: the comment of the reader looks at the characters, not at the backslash
            '!' => prev == Some('<') && next == Some('-'),
            '&' => next.is_some_and(|n| n == '#' || n.is_ascii_alphabetic()) && c[i + 1..].iter().take(12).any(|x| *x == ';'),
            '$' => dollars > 1 || end(i),
            '~' | '%' | '=' => prev == Some(c[i]) || next == Some(c[i]) || (c[i] == '~' && end(i)),
            '#' => {
                let word: Vec<char> = c[i + 1..].iter().copied().take_while(|x| x.is_alphanumeric() || matches!(x, '_' | '-' | '/')).collect();
                prev.is_none_or(|p| !p.is_alphanumeric()) && word.iter().any(|x| !x.is_ascii_digit())
            }
            '^' => next == Some('[') || (prev.is_none_or(char::is_whitespace) && c[i + 1..].iter().collect::<String>().trim_end().chars().all(|x| x.is_ascii_alphanumeric() || x == '-') && !end(i)),
            _ => false,
        };
        if escape {
            out.push('\\');
        }
        out.push(c[i]);
    }
    out
}

/// Whether `out` ends in `c` that no backslash escapes.
fn ends_unescaped(out: &str, c: char) -> bool {
    out.strip_suffix(c).is_some_and(|rest| (rest.len() - rest.trim_end_matches('\\').len()) % 2 == 0)
}

/// Before `next` is written after `out`: a `!` that ends `out` would turn a link that starts `next` into an image.
fn guard_join(out: &mut String, next: &str) {
    if next.starts_with('[') && ends_unescaped(out, '!') {
        out.pop();
        out.push_str("\\!");
    }
}

/// A line that would start a block (list item, rule, setext underline, heading, quote, table row, ordered list
/// item) loses that meaning (CLIP-038).
fn guard_line_start(line: &str) -> String {
    let t = line.trim_start();
    let indent = &line[..line.len() - t.len()];
    let Some(first) = t.chars().next() else { return line.to_string() };
    let rest = &t[first.len_utf8()..];
    let blank_after = |s: &str| s.is_empty() || s.starts_with(char::is_whitespace);
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && matches!(t[digits..].chars().next(), Some('.' | ')')) && blank_after(&t[digits + 1..]) {
        return format!("{indent}{}\\{}", &t[..digits], &t[digits..]);
    }
    let hashes = t.chars().take_while(|c| *c == '#').count();
    let stop = match first {
        '-' | '+' => blank_after(rest) || t.trim_end().chars().all(|c| c == first),
        '=' => t.trim_end().chars().all(|c| c == '='),
        ':' => rest.starts_with(['-', ':']),
        '>' | '|' => true,
        '#' => (1..=6).contains(&hashes) && blank_after(&t[hashes..]),
        _ => false,
    };
    if stop {
        format!("{indent}\\{t}")
    } else {
        line.to_string()
    }
}

/// The hard breaks of `text` ([`BR`]) as a line that ends in two spaces (what the editor, the reader and
/// Obsidian all read as a break, unlike a backslash, which the line-based reader would show). Spaces at a break,
/// breaks one after the other and at either end are dropped: a `<br><br>` is one break, never a blank line.
fn hard(text: &str) -> String {
    if !text.contains(BR) {
        return text.to_string();
    }
    text.split(BR).map(|p| p.trim_matches([' ', '\t'])).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("  \n")
}

/// The same with a space for every break (a heading, a table cell).
fn flat(text: &str) -> String {
    squash(&text.replace(BR, " "))
}

/// Runs of white space become one space; a space at either end stays, so words of neighbouring elements do not
/// run together (the block that holds the text trims its ends).
fn squash(text: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = true;
        } else {
            if space {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
    }
    if space {
        out.push(' ');
    }
    out
}

fn raw_text(nodes: &[Node], out: &mut String) {
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::El { name: "br", .. } => out.push('\n'),
            Node::El { kids, .. } => raw_text(kids, out),
        }
    }
}

fn is_block(n: &Node) -> bool {
    matches!(n, Node::El { name, .. } if matches!(*name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "ul" | "ol" | "li" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "th" | "td" | "pre" | "blockquote" | "hr" | "video" | "details" | "aside"))
}

fn fence(text: &str, marker: char, min: usize) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        if c == marker {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    marker.to_string().repeat((longest + 1).max(min))
}

fn inline(nodes: &[Node], sink: &mut ImageSink) -> String {
    inline_of(nodes.iter(), sink)
}

fn inline_of<'a>(nodes: impl Iterator<Item = &'a Node>, sink: &mut ImageSink) -> String {
    let mut out = inline_parts(nodes, sink);
    // two neighbouring text nodes may each bring a space
    while out.contains("  ") {
        out = out.replace("  ", " ");
    }
    out
}

fn inline_parts<'a>(nodes: impl Iterator<Item = &'a Node>, sink: &mut ImageSink) -> String {
    let mut out = String::new();
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(&escape(&squash(t))),
            Node::El { name: "br", .. } => out.push(BR),
            Node::El { name: "img", src, alt, title, size, .. } => {
                let image = sink(src.as_deref().unwrap_or(""), alt, title, *size);
                guard_join(&mut out, &image);
                out.push_str(&image);
            }
            Node::El { name: "code", kids, .. } => {
                let mut text = String::new();
                raw_text(kids, &mut text);
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !text.is_empty() {
                    let f = fence(&text, '`', 1);
                    let pad = if text.starts_with('`') || text.ends_with('`') { " " } else { "" };
                    out.push_str(&format!("{f}{pad}{text}{pad}{f}"));
                }
            }
            Node::El { name: name @ ("em" | "strong" | "del"), kids, .. } => {
                let inner = inline(kids, sink);
                let mark = match *name {
                    "em" => "*",
                    "strong" => "**",
                    _ => "~~",
                };
                let edge = |c: char| c.is_whitespace() || c == BR;
                let body = inner.trim_matches(edge);
                if body.is_empty() {
                    out.push_str(&inner);
                } else {
                    // a break at the edge stays outside the marks, so no mark ends or starts a line
                    let lead = &inner[..inner.len() - inner.trim_start_matches(edge).len()];
                    let trail = &inner[inner.trim_end_matches(edge).len()..];
                    out.push_str(&format!("{lead}{mark}{body}{mark}{trail}"));
                }
            }
            Node::El { name: "a", href, kids, .. } => {
                // a picture that stays a link is not written inside the text of a link (CLIP-041): the link
                // keeps its words, and the picture's alt text when it has no other words
                let mut alts: Vec<String> = Vec::new();
                let mut inside = |src: &str, alt: &str, title: &str, size: Option<(u32, u32)>| {
                    let image = sink(src, alt, title, size);
                    if image.starts_with("![[") {
                        return image;
                    }
                    alts.push(alt.to_string());
                    String::new()
                };
                let mut text = inline(kids, &mut inside);
                if text.trim_matches(|c: char| c.is_whitespace() || c == BR).is_empty() {
                    let alt = alts.iter().map(|a| squash(a).trim().to_string()).find(|a| !a.is_empty()).unwrap_or_else(|| "image".to_string());
                    text = escape(&alt);
                }
                match href.as_deref().and_then(md_url) {
                    Some(url) if !text.trim().is_empty() => {
                        guard_join(&mut out, "[");
                        out.push_str(&format!("[{}]({url})", text.trim()));
                    }
                    _ => out.push_str(&text),
                }
            }
            Node::El { kids, .. } => out.push_str(&inline(kids, sink)),
        }
    }
    out
}

/// The blocks of a list of nodes, as Markdown without the blank lines between them.
fn blocks(nodes: &[Node], sink: &mut ImageSink) -> Vec<String> {
    let mut out = Vec::new();
    let mut run: Vec<&Node> = Vec::new();
    fn flush(run: &mut Vec<&Node>, out: &mut Vec<String>, sink: &mut ImageSink) {
        if run.is_empty() {
            return;
        }
        let text = hard(&inline_of(run.iter().copied(), sink));
        let text = text.trim();
        if !text.is_empty() {
            out.push(text.lines().map(guard_line_start).collect::<Vec<_>>().join("\n"));
        }
        run.clear();
    }
    for n in nodes {
        if !is_block(n) {
            run.push(n);
            continue;
        }
        flush(&mut run, &mut out, sink);
        let Node::El { name, kids, .. } = n else { continue };
        match *name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = usize::from(name.as_bytes()[1] - b'0');
                let text = flat(&inline(kids, sink));
                if !text.trim().is_empty() {
                    out.push(format!("{} {}", "#".repeat(level), text.trim()));
                }
            }
            "p" => {
                let text = hard(&inline(kids, sink));
                let text = text.trim();
                if !text.is_empty() {
                    out.push(text.lines().map(guard_line_start).collect::<Vec<_>>().join("\n"));
                }
            }
            "ul" | "ol" => {
                let list = list(kids, *name == "ol", sink);
                if !list.is_empty() {
                    out.push(list);
                }
            }
            "li" => out.extend(blocks(kids, sink)),
            "blockquote" => {
                let inner = blocks(kids, sink).join("\n\n");
                if !inner.is_empty() {
                    out.push(inner.lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n"));
                }
            }
            "pre" => {
                let mut text = String::new();
                raw_text(kids, &mut text);
                let text = text.trim_matches('\n');
                if !text.trim().is_empty() {
                    let f = fence(text, '`', 3);
                    out.push(format!("{f}\n{text}\n{f}"));
                }
            }
            "hr" => out.push("---".to_string()),
            "details" | "aside" => out.extend(callout(n, sink)),
            "video" => {
                let Node::El { src, alt, title, .. } = n else { continue };
                out.extend(video(kids, src.as_deref(), alt, title, sink));
            }
            "table" | "thead" | "tbody" | "tfoot" | "tr" | "th" | "td" => {
                let t = table(n, sink);
                if !t.is_empty() {
                    out.push(t);
                }
            }
            _ => {}
        }
    }
    flush(&mut run, &mut out, sink);
    out
}

/// A `details` (a fold, CLIP-084) or an `aside` (an info box, CLIP-085) of the clip as a callout: `> [!note]- Title`
/// for a fold (it starts folded, also when the page showed it open), `> [!note] Title` or `> [!warning] Title` for a
/// box (its kind is the `title` attribute: `warning`, any other value is `note`), then its content in the quote. The title
/// is the content of the first `summary` of the element, one line; a fold without one is called "Details". None when
/// there is neither a title nor content.
fn callout(node: &Node, sink: &mut ImageSink) -> Option<String> {
    let Node::El { name, title: kind, kids, .. } = node else { return None };
    let at = kids.iter().position(|k| matches!(k, Node::El { name: "summary", .. }));
    let mut title = match at.map(|i| &kids[i]) {
        Some(Node::El { kids, .. }) => flat(&inline(kids, sink)).trim().to_string(),
        _ => String::new(),
    };
    let mut body = Vec::new();
    match at {
        Some(i) => {
            body.extend(blocks(&kids[..i], sink));
            body.extend(blocks(&kids[i + 1..], sink));
        }
        None => body.extend(blocks(kids, sink)),
    }
    if title.is_empty() && body.is_empty() {
        return None;
    }
    let fold = *name == "details";
    if fold && title.is_empty() {
        title = "Details".to_string();
    }
    let mark = if !fold && kind.as_str() == "warning" { "warning" } else { "note" };
    let mut lines = vec![format!("[!{mark}]{}{}", if fold { "-" } else { "" }, if title.is_empty() { String::new() } else { format!(" {title}") })];
    lines.extend(body.join("\n\n").lines().map(str::to_string));
    Some(lines.iter().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n"))
}

/// A `video` element (CLIP-049): its poster picture (an `img` inside it, through the normal image path), then a
/// line with the title as a link to the address the page gave, and the duration when the `alt` attribute holds
/// it as whole seconds. The video itself is never fetched or kept.
fn video(kids: &[Node], src: Option<&str>, alt: &str, title: &str, sink: &mut ImageSink) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(Node::El { src: Some(poster), .. }) = kids.iter().find(|k| matches!(k, Node::El { name: "img", .. })) {
        let picture = sink(poster, "", "", None);
        if !picture.trim().is_empty() {
            out.push(picture);
        }
    }
    let title = escape(&squash(title));
    let title = if title.trim().is_empty() { "video".to_string() } else { title.trim().to_string() };
    let mut line = match src.and_then(md_url) {
        Some(url) => format!("[{title}]({url})"),
        None => title,
    };
    if let Ok(secs) = alt.trim().parse::<u64>() {
        let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
        line.push_str(&if h > 0 { format!(" ({h}:{m:02}:{s:02})") } else { format!(" ({m}:{s:02})") });
    }
    out.push(line);
    out
}

fn list(items: &[Node], ordered: bool, sink: &mut ImageSink) -> String {
    let mut lines = Vec::new();
    let mut number = 0;
    for item in items {
        let Node::El { name: "li", kids, .. } = item else {
            // a stray node in a list: nested lists keep their place, the rest is dropped
            if let Node::El { name: "ul" | "ol", .. } = item {
                let nested = blocks(std::slice::from_ref(item), sink).join("\n");
                lines.extend(nested.lines().map(|l| format!("  {l}")));
            }
            continue;
        };
        number += 1;
        let marker = if ordered { format!("{number}. ") } else { "- ".to_string() };
        let body = blocks(kids, sink).join("\n");
        let mut first = true;
        for l in body.lines() {
            if first {
                lines.push(format!("{marker}{l}"));
                first = false;
            } else {
                lines.push(format!("{}{l}", " ".repeat(marker.len())));
            }
        }
        if first {
            number -= 1;
        }
    }
    lines.join("\n")
}

fn rows<'a>(node: &'a Node, out: &mut Vec<&'a [Node]>) {
    if let Node::El { name, kids, .. } = node {
        match *name {
            "tr" => out.push(kids),
            "table" | "thead" | "tbody" | "tfoot" => kids.iter().for_each(|k| rows(k, out)),
            _ => {}
        }
    }
}

fn table(node: &Node, sink: &mut ImageSink) -> String {
    let mut found = Vec::new();
    rows(node, &mut found);
    let cells: Vec<Vec<String>> = found
        .iter()
        .map(|cells| {
            cells
                .iter()
                .filter_map(|c| match c {
                    Node::El { name: "td" | "th", kids, .. } => Some(flat(&inline(kids, sink)).trim().replace('|', "\\|")),
                    _ => None,
                })
                .collect()
        })
        .filter(|r: &Vec<String>| !r.is_empty())
        .collect();
    let width = cells.iter().map(Vec::len).max().unwrap_or(0);
    if width == 0 {
        return String::new();
    }
    let line = |row: &[String]| {
        let mut cols: Vec<&str> = row.iter().map(String::as_str).collect();
        cols.resize(width, "");
        format!("| {} |", cols.join(" | "))
    };
    let mut out = vec![line(&cells[0]), format!("|{}", " --- |".repeat(width))];
    out.extend(cells[1..].iter().map(|r| line(r)));
    out.join("\n")
}

/// The Markdown of a clip's HTML (CLIP-034 to CLIP-038). `sink` is asked for every image.
pub fn to_markdown(html: &str, sink: &mut ImageSink) -> String {
    blocks(&parse(html), sink).join("\n\n")
}
