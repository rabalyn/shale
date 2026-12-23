//! The front matter of a person or group note, read **strictly** for the sync's merge by property (SYNC-135, #1443). The rest of Shale reads properties leniently
//! (`markdown::front_matter_values`); the merge writes a note, so it reads only what it can tell apart for certain and answers [`Unclear`] for everything else (a duplicate
//! key, an anchor, alias or tag, a line that is no property), which gives today's conflict copy. Every line is kept as written, with its line end, so that a note can be
//! put together again byte for byte.

use crate::markdown::{cut_yaml_comment, yaml_flow_items, yaml_scalar};

/// The front matter cannot be read for certain.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Unclear;

/// One front matter and the text below it.
pub(super) struct Front<'a> {
    /// The opening `---` line.
    pub open: &'a str,
    /// Comment and blank lines before the first key.
    pub prelude: Vec<&'a str>,
    pub entries: Vec<Entry<'a>>,
    /// The closing `---` line.
    pub close: &'a str,
    /// Everything after the closing line.
    pub body: &'a str,
}

/// One key with its lines.
pub(super) struct Entry<'a> {
    /// The key in lower case (how Shale tells keys apart) and as written.
    pub key: String,
    pub name: &'a str,
    /// The line of the key.
    pub head: &'a str,
    /// The lines that belong to the value.
    pub rest: Vec<&'a str>,
    /// Blank and comment lines after the value, which stay when the key is changed or removed.
    pub tail: Vec<&'a str>,
    pub value: Value<'a>,
}

#[derive(Clone)]
pub(super) enum Value<'a> {
    /// A single value, without quotes; `key:` alone is the empty one.
    One(String),
    /// A list of single values, or (only `identities`) of flat maps.
    Many(List<'a>),
    /// A map, a list of maps or a block: compared as text.
    Nested(String),
}

#[derive(Clone)]
pub(super) struct List<'a> {
    /// Written as `[a, b]`.
    pub flow: bool,
    /// The spaces before the dashes of a block list.
    pub indent: &'a str,
    pub items: Vec<Item<'a>>,
    /// Comment lines after the last item.
    pub foot: Vec<&'a str>,
}

#[derive(Clone)]
pub(super) struct Item<'a> {
    /// The value without quotes (of a map item: empty).
    pub value: String,
    /// The fields of a map item, without quotes.
    pub fields: Vec<(String, String)>,
    /// The item as written in a flow list, or after the dash of a block list.
    pub raw: &'a str,
    /// Comment and blank lines before the item.
    pub lead: Vec<&'a str>,
    /// The lines of the item of a block list, the dash line first; empty in a flow list.
    pub lines: Vec<&'a str>,
}

/// The line without its end.
pub(super) fn bare(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

fn gap(line: &str) -> bool {
    let t = bare(line).trim_start();
    t.is_empty() || t.starts_with('#')
}

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches(' ').len()]
}

/// Parse `text` (no byte order mark). `Ok(None)`: it has no front matter.
pub(super) fn parse(text: &str) -> Result<Option<Front<'_>>, Unclear> {
    let mut lines = text.split_inclusive('\n');
    let Some(open) = lines.next().filter(|l| l.trim_end() == "---") else { return Ok(None) };
    let mut at = open.len();
    let mut inner: Vec<&str> = vec![];
    let mut close = None;
    for l in lines {
        at += l.len();
        if l.trim() == "---" {
            // (an indented `---` would end the front matter for the rest of Shale)
            if l.trim_end() != "---" {
                return Err(Unclear);
            }
            close = Some(l);
            break;
        }
        inner.push(l);
    }
    let Some(close) = close else { return Ok(None) };
    let mut front = Front { open, prelude: vec![], entries: vec![], close, body: &text[at..] };
    let mut gaps: Vec<&str> = vec![];
    for line in inner {
        // a lone `\r` would be a line end for some readers and none for others
        if bare(line).contains(['\r', '\0']) {
            return Err(Unclear);
        }
        let first = line.chars().next().unwrap_or(' ');
        if bare(line).trim().is_empty() || first == '#' {
            gaps.push(line);
        } else if first == ' ' || first == '-' {
            let entry = front.entries.last_mut().ok_or(Unclear)?;
            entry.rest.append(&mut gaps);
            entry.rest.push(line);
        } else {
            match front.entries.last_mut() {
                Some(e) => e.tail.append(&mut gaps),
                None => front.prelude.append(&mut gaps),
            }
            front.entries.push(entry(line)?);
        }
    }
    match front.entries.last_mut() {
        Some(e) => e.tail.append(&mut gaps),
        None => front.prelude.append(&mut gaps),
    }
    for e in &mut front.entries {
        e.value = value(e.head, &e.rest, e.key == "identities")?;
    }
    let mut keys: Vec<&str> = front.entries.iter().map(|e| e.key.as_str()).collect();
    keys.sort_unstable();
    if keys.windows(2).any(|w| w[0] == w[1]) {
        return Err(Unclear);
    }
    Ok(Some(front))
}

/// The entry that starts with `line` (a key at the start of the line); its value is read when its lines are complete.
fn entry(line: &str) -> Result<Entry<'_>, Unclear> {
    let (name, after) = bare(line).split_once(':').ok_or(Unclear)?;
    let odd = name.starts_with(['\t', '"', '\'', '[', ']', '{', '}', '&', '*', '!', '|', '>', '%', '@', '`', '?', ',', '<']);
    if odd || name.trim().is_empty() || !(after.is_empty() || after.starts_with([' ', '\t'])) {
        return Err(Unclear);
    }
    Ok(Entry { key: name.trim().to_lowercase(), name: name.trim_end(), head: line, rest: vec![], tail: vec![], value: Value::One(String::new()) })
}

/// The text after `key:` without its comment.
pub(super) fn inline(head: &str) -> &str {
    cut_yaml_comment(bare(head)).split_once(':').map_or("", |(_, v)| v.trim())
}

/// A single value: well quoted or plain.
fn scalar(v: &str) -> Result<String, Unclear> {
    let v = v.trim();
    if v.starts_with(['&', '*', '!', '%', '`', ',', '{', '}', ']', '|', '>']) {
        return Err(Unclear);
    }
    if let Some(q) = v.chars().next().filter(|c| *c == '"' || *c == '\'') {
        // the quote that opens the value closes it, at its very end
        let mut chars = v.char_indices().skip(1).peekable();
        while let Some((i, c)) = chars.next() {
            if c == '\\' && q == '"' {
                chars.next();
            } else if c == q {
                if q == '\'' && chars.peek().is_some_and(|(_, n)| *n == '\'') {
                    chars.next();
                } else if i + c.len_utf8() == v.len() {
                    return Ok(yaml_scalar(v));
                } else {
                    return Err(Unclear);
                }
            }
        }
        return Err(Unclear);
    }
    if v.contains(": ") || v.ends_with(':') {
        return Err(Unclear);
    }
    Ok(v.to_string())
}

fn value<'a>(head: &'a str, rest: &[&'a str], maps: bool) -> Result<Value<'a>, Unclear> {
    let v = inline(head);
    let has_lines = rest.iter().any(|l| !gap(l));
    if matches!(v, "|" | ">" | "|-" | ">-" | "|+" | ">+") {
        // a block: its lines are text, `#` and all
        if rest.iter().any(|l| !bare(l).trim().is_empty() && !l.starts_with(' ')) {
            return Err(Unclear);
        }
        return Ok(Value::Nested(std::iter::once(v).chain(rest.iter().map(|l| bare(l).trim_end())).collect::<Vec<_>>().join("\n")));
    }
    let nested = || -> Result<Value<'a>, Unclear> {
        let mut text = vec![v.to_string()];
        for l in rest.iter().filter(|l| !gap(l)) {
            let t = cut_yaml_comment(bare(l)).trim_end();
            let last = t.rsplit([' ', '[', '{', ',']).find(|x| !x.is_empty()).unwrap_or("");
            if last.starts_with(['&', '*', '!']) || t.trim_start().starts_with("<<") {
                return Err(Unclear);
            }
            text.push(t.to_string());
        }
        Ok(Value::Nested(text.join("\n")))
    };
    if v.is_empty() {
        if !has_lines {
            return Ok(Value::One(String::new()));
        }
        return match block_list(rest, maps)? {
            Some(list) => Ok(Value::Many(list)),
            None if maps => Err(Unclear),
            None => nested(),
        };
    }
    if has_lines {
        return nested();
    }
    if v.starts_with('[') {
        let inner = v.strip_prefix('[').and_then(|x| x.strip_suffix(']')).ok_or(Unclear)?;
        let mut items = vec![];
        for raw in yaml_flow_items(inner) {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            if raw.starts_with(['[', '{']) {
                return if maps { Err(Unclear) } else { nested() };
            }
            items.push(Item { value: scalar(raw)?, fields: vec![], raw, lead: vec![], lines: vec![] });
        }
        return Ok(Value::Many(List { flow: true, indent: "  ", items, foot: vec![] }));
    }
    if v.starts_with('{') {
        return if v.ends_with('}') && !maps { nested() } else { Err(Unclear) };
    }
    Ok(Value::One(scalar(v)?))
}

/// `key: value` of a map item.
fn field(text: &str) -> Result<Option<(String, String)>, Unclear> {
    let t = cut_yaml_comment(text).trim();
    if t.starts_with(['"', '\'']) {
        return Ok(None);
    }
    match t.split_once(": ") {
        Some((k, v)) => Ok(Some((k.trim().to_lowercase(), scalar(v)?))),
        None => Ok(t.strip_suffix(':').map(|k| (k.trim().to_lowercase(), String::new()))),
    }
}

/// The lines of a block list; `None`: they are something else (a map, a nested list, a value over several lines).
fn block_list<'a>(rest: &[&'a str], maps: bool) -> Result<Option<List<'a>>, Unclear> {
    let mut list = List { flow: false, indent: "", items: vec![], foot: vec![] };
    let mut lead: Vec<&str> = vec![];
    for &line in rest {
        if gap(line) {
            lead.push(line);
            continue;
        }
        let pad = indent_of(line);
        let t = &bare(line)[pad.len()..];
        let dash = t == "-" || t.starts_with("- ");
        if list.items.is_empty() {
            if !dash {
                return Ok(None);
            }
            list.indent = pad;
        }
        if dash && pad == list.indent {
            let raw = t[1..].trim();
            if raw.starts_with(['-', '[', '{']) {
                return Ok(None);
            }
            list.items.push(Item { value: String::new(), fields: vec![], raw, lead: std::mem::take(&mut lead), lines: vec![line] });
        } else if pad.len() > list.indent.len() {
            let item = list.items.last_mut().ok_or(Unclear)?;
            item.lines.append(&mut lead);
            item.lines.push(line);
        } else {
            return Err(Unclear);
        }
    }
    list.foot = lead;
    for item in &mut list.items {
        let first = field(item.raw)?;
        match first {
            Some(f) => {
                if !maps {
                    return Ok(None);
                }
                item.fields.push(f);
                let mut at = None;
                for l in item.lines.iter().skip(1).filter(|l| !gap(l)) {
                    let pad = indent_of(l).len();
                    if *at.get_or_insert(pad) != pad {
                        return Err(Unclear);
                    }
                    item.fields.push(field(bare(l).trim())?.ok_or(Unclear)?);
                }
                let mut names: Vec<&str> = item.fields.iter().map(|(k, _)| k.as_str()).collect();
                names.sort_unstable();
                if names.windows(2).any(|w| w[0] == w[1]) {
                    return Err(Unclear);
                }
            }
            None => {
                if item.lines.iter().skip(1).any(|l| !gap(l)) {
                    return Ok(None);
                }
                item.value = scalar(cut_yaml_comment(item.raw))?;
            }
        }
    }
    Ok(Some(list))
}
