//! A clip's HTML as Markdown (CLIP-034 to CLIP-038). The HTML is parsed again here and only the allowlist of
//! CLIP-024 and CLIP-025 is kept: every other element is dropped (its text and allowed children stay, except
//! script-like elements, whose content goes too), every attribute but `href`, `src`, `alt` and `title` is
//! dropped, and what is written cannot add Markdown or wiki-link syntax of its own. Nothing is fetched.

use crate::social::markup::{decode_entities, md_url, read_tag};

/// Elements nested deeper than this are not kept as a tree (a flat document is not a bomb).
const MAX_DEPTH: usize = 64;
/// More nodes than this are cut off.
const MAX_NODES: usize = 200_000;

const ALLOWED: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6", "p", "a", "img", "ul", "ol", "li", "table", "thead", "tbody", "tfoot", "tr", "th", "td", "pre", "code", "blockquote", "em", "strong", "del", "br", "hr", "video"];
const VOID: &[&str] = &["br", "hr", "img"];
/// Elements whose content is never text of the page.
const OPAQUE: &[&str] = &["script", "style", "template", "noscript", "textarea", "title", "head", "iframe", "object", "svg", "math", "select"];

#[derive(Debug)]
enum Node {
    Text(String),
    El { name: &'static str, href: Option<String>, src: Option<String>, alt: String, title: String, kids: Vec<Node> },
}

/// The tree of the allowlisted elements of `html`.
fn parse(html: &str) -> Vec<Node> {
    let mut stack: Vec<(&'static str, Node)> = Vec::new();
    let mut top: Vec<Node> = Vec::new();
    let mut rest = html;
    let mut count = 0usize;
    fn push(stack: &mut [(&'static str, Node)], top: &mut Vec<Node>, node: Node) {
        match stack.last_mut() {
            Some((_, Node::El { kids, .. })) => kids.push(node),
            _ => top.push(node),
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
        let node = Node::El { name, href: attr("href"), src: attr("src"), alt: attr("alt").unwrap_or_default(), title: attr("title").unwrap_or_default(), kids: Vec::new() };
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

/// What an image becomes: its address, alt text and title as the page had them. The importer decides whether
/// the picture is embedded (CLIP-047) or stays a link.
pub type ImageSink<'a> = dyn FnMut(&str, &str, &str) -> String + 'a;

/// Text that cannot add Markdown or wiki-link syntax of its own (CLIP-038).
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '$' | '~' | '%' | '#' | '{' | '}' | '^' | '!') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A line that would start a block (list item, rule, setext underline, heading) loses that meaning.
fn guard_line_start(line: &str) -> String {
    let t = line.trim_start();
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    let numbered = digits > 0 && matches!(t[digits..].chars().next(), Some('.' | ')'));
    if numbered {
        let indent = line.len() - t.len();
        return format!("{}{}\\{}", &line[..indent], &t[..digits], &t[digits..]);
    }
    match t.chars().next() {
        Some(c @ ('-' | '+' | '=' | ':')) => {
            let indent = line.len() - t.len();
            format!("{}\\{c}{}", &line[..indent], &t[1..])
        }
        _ => line.to_string(),
    }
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
    matches!(n, Node::El { name, .. } if matches!(*name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "ul" | "ol" | "li" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "th" | "td" | "pre" | "blockquote" | "hr" | "video"))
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
    let mut out = inline_parts(nodes, sink);
    // two neighbouring text nodes may each bring a space
    while out.contains("  ") {
        out = out.replace("  ", " ");
    }
    out
}

fn inline_parts(nodes: &[Node], sink: &mut ImageSink) -> String {
    let mut out = String::new();
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(&escape(&squash(t))),
            Node::El { name: "br", .. } => out.push_str("\\\n"),
            Node::El { name: "img", src, alt, title, .. } => out.push_str(&sink(src.as_deref().unwrap_or(""), alt, title)),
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
                let body = inner.trim();
                if body.is_empty() {
                    out.push_str(&inner);
                } else {
                    out.push_str(&format!("{mark}{body}{mark}"));
                }
            }
            Node::El { name: "a", href, kids, .. } => {
                let text = inline(kids, sink);
                match href.as_deref().and_then(md_url) {
                    Some(url) if !text.trim().is_empty() => out.push_str(&format!("[{}]({url})", text.trim())),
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
        let text = inline_refs(run, sink);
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
                let text = squash(&inline(kids, sink));
                if !text.trim().is_empty() {
                    out.push(format!("{} {}", "#".repeat(level), text.trim()));
                }
            }
            "p" => {
                let text = inline(kids, sink);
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

/// A `video` element (CLIP-049): its poster picture (an `img` inside it, through the normal image path), then a
/// line with the title as a link to the address the page gave, and the duration when the `alt` attribute holds
/// it as whole seconds. The video itself is never fetched or kept.
fn video(kids: &[Node], src: Option<&str>, alt: &str, title: &str, sink: &mut ImageSink) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(Node::El { src: Some(poster), .. }) = kids.iter().find(|k| matches!(k, Node::El { name: "img", .. })) {
        let picture = sink(poster, "", "");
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

fn inline_refs(run: &[&Node], sink: &mut ImageSink) -> String {
    // the run holds inline nodes only; render them one by one in order
    let mut out = String::new();
    for n in run {
        out.push_str(&inline(std::slice::from_ref(*n), sink));
    }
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
                    Node::El { name: "td" | "th", kids, .. } => Some(squash(&inline(kids, sink)).trim().replace('\n', " ")),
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
