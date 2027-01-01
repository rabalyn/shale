//! Drawings of the Obsidian Excalidraw plugin: `Name.excalidraw.md`.
//!
//! Such a file is markdown: front matter, a `## Text Elements` section with every text as
//! `text ^id`, and the scene in a `## Drawing` block, either as plain ```` ```json ```` or as
//! ```` ```compressed-json ```` (LZ-String, base64, split into lines of 256 characters).
//! Rules taken from the plugin (2.x):
//! - when it loads a file, the text in `## Text Elements` wins over the text in the scene;
//! - text ids are found with `\s\^(.{8})\n+`, so they must be exactly 8 characters.
//!
//! - a file may have `## Element Links` with one `id: link` line per element; a line there wins
//!   over the link in the scene and over a `link ^id` line below `## Text Elements`.
//!
//! So Shale reads the scene, applies the section's texts and links, and on save writes the scene
//! back in the same form (compressed stays compressed), regenerates `## Text Elements`, changes
//! the lines of `## Element Links` whose links changed, and keeps every other part of the file
//! (front matter, notes, `## Embedded Files`).

use crate::drawing::Scene;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// `name` with the ASCII suffix `suffix` (any case) cut off, if it ends with it.
pub fn strip_suffix_ci<'a>(name: &'a str, suffix: &str) -> Option<&'a str> {
    let cut = name.len().checked_sub(suffix.len())?;
    (name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(suffix)).then(|| &name[..cut])
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A drawing of the Obsidian Excalidraw plugin (`*.excalidraw.md`).
pub fn is_plugin_file(p: &Path) -> bool {
    strip_suffix_ci(&file_name(p), ".excalidraw.md").is_some()
}

/// Any drawing Shale opens in the drawing view: `*.excalidraw`, `*.excalidraw.md`, or an
/// Obsidian canvas (`*.canvas`, shown read-only).
pub fn is_drawing_path(p: &Path) -> bool {
    let n = file_name(p);
    strip_suffix_ci(&n, ".excalidraw").is_some() || strip_suffix_ci(&n, ".excalidraw.md").is_some() || crate::drawing::canvas::is_canvas_path(p)
}

/// The drawing's name without `.excalidraw` / `.excalidraw.md` / `.canvas`.
pub fn drawing_stem(name: &str) -> &str {
    strip_suffix_ci(name, ".excalidraw.md").or_else(|| strip_suffix_ci(name, ".excalidraw")).or_else(|| strip_suffix_ci(name, ".canvas")).unwrap_or(name)
}

// ---------------------------------------------------------------------------------------------
// The file layout

/// Where the scene data sits in the file.
struct Block {
    start: usize,
    end: usize,
    compressed: bool,
}

/// A drawing heading directly followed by its fenced data, as the plugin writes it.
struct Candidate {
    head: usize,
    block: Block,
}

fn candidate(text: &str, head: usize) -> Option<Candidate> {
    let after = text[head + "# Drawing\n".len()..].trim_start_matches('\n');
    let at = text.len() - after.len();
    let (start, compressed) = if after.starts_with("```compressed-json\n") { (at + "```compressed-json\n".len(), true) } else { (at + after.starts_with("```json\n").then_some("```json\n".len())?, false) };
    let end = start + text[start..].find("```")?;
    Some(Candidate { head, block: Block { start, end, compressed } })
}

/// Whether the candidate at `i` is a text of the drawing that looks like the data. `later` is the
/// data of the last candidates, the last one first: it has the candidate in a text, or knows the
/// ` ^id` that follows it.
fn among_the_texts(text: &str, found: &[Candidate], later: &[(usize, Option<Value>)], i: usize) -> bool {
    let c = &found[i];
    let Some(next) = found.get(i + 1) else { return false };
    let part = &text[c.head..c.block.end];
    let mark = marks(&text[c.block.end..next.head]).first().map(|m| m.id);
    // the last data can't be read: the ` ^id` line is enough
    if mark.is_some() && later.first().is_some_and(|(_, data)| data.is_none()) {
        return true;
    }
    let mut elements = later.iter().filter(|(at, _)| *at > i).filter_map(|(_, data)| data.as_ref()?.get("elements")?.as_array()).flatten();
    elements.any(|e| scene_text(e).is_some_and(|t| t.contains(part)) || (mark.is_some() && e.get("id").and_then(Value::as_str) == mark))
}

fn find_block(text: &str) -> Option<Block> {
    // the headings `# Drawing` or `## Drawing`, at the start of a line
    let heads: Vec<usize> = text.match_indices("# Drawing\n").map(|(i, _)| i).filter(|&i| matches!(&text[text[..i].rfind('\n').map(|j| j + 1).unwrap_or(0)..i], "" | "#")).collect();
    // a text may hold such a heading, even with a whole fenced block: take the first that is none
    // (notes below the data may hold one too)
    let found: Vec<Candidate> = heads.iter().filter_map(|&head| candidate(text, head)).collect();
    // (a few of the last are enough to know the texts, and bound the work on a made-up file)
    let later: Vec<(usize, Option<Value>)> = (1..found.len()).rev().take(4).map(|i| (i, block_value(text, &found[i].block).ok())).collect();
    match (0..found.len()).find(|&i| !among_the_texts(text, &found, &later, i)) {
        Some(i) => {
            let b = &found[i].block;
            Some(Block { start: b.start, end: b.end, compressed: b.compressed })
        }
        None => first_fence(text, *heads.first()?),
    }
}

/// The first fenced data block after the heading at `head`.
fn first_fence(text: &str, head: usize) -> Option<Block> {
    let after = &text[head..];
    let (fence, compressed) = match (after.find("```compressed-json\n"), after.find("```json\n")) {
        (Some(c), Some(j)) if j < c => (j + "```json\n".len(), false),
        (Some(c), _) => (c + "```compressed-json\n".len(), true),
        (None, Some(j)) => (j + "```json\n".len(), false),
        (None, None) => return None,
    };
    let start = head + fence;
    let end = start + text[start..].find("```")?;
    Some(Block { start, end, compressed })
}

/// Where the lines below the `## Text Elements` heading start.
fn text_elements_start(text: &str) -> Option<usize> {
    ["\n## Text Elements\n", "\n# Text Elements\n"].iter().filter_map(|h| text.find(h).map(|i| i + h.len())).min()
}

/// A ` ^12345678` line end in a text section: where the text before it ends, the id, and where
/// the line break after it is.
struct Mark<'a> {
    text_end: usize,
    id: &'a str,
    newline: usize,
}

/// The plugin's rule: whitespace, `^`, 8 characters, a line break.
fn marks(body: &str) -> Vec<Mark<'_>> {
    let mark = |(caret, _): (usize, &str)| {
        let space = body[..caret].chars().next_back().filter(|c| c.is_whitespace())?;
        let (len, last) = body[caret + 1..].char_indices().nth(7)?;
        let newline = caret + 1 + len + last.len_utf8();
        body[newline..].starts_with('\n').then(|| Mark { text_end: caret - space.len_utf8(), id: &body[caret + 1..newline], newline })
    };
    body.match_indices('^').filter_map(mark).collect()
}

/// The text of every text element and the link of every other element that has one, by id, of
/// the elements that are not deleted: what the text section holds.
fn written_texts(data: &Value) -> HashMap<&str, &str> {
    let elements = data.get("elements").and_then(Value::as_array).into_iter().flatten();
    let live = elements.filter(|e| !e.get("isDeleted").and_then(Value::as_bool).unwrap_or(false));
    live.filter_map(|e| {
        let is_text = e.get("type").and_then(Value::as_str) == Some("text");
        let text = if is_text { scene_text(e) } else { e.get("link").and_then(Value::as_str).filter(|l| !l.is_empty()) };
        Some((e.get("id")?.as_str()?, text?))
    })
    .collect()
}

/// Where the marks stand whose text is, unchanged, what the data has for their id: start → marks.
fn unchanged_starts(body: &str, marks: &[Mark], written: &HashMap<&str, &str>) -> HashMap<usize, Vec<usize>> {
    let mut starts: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut tried: HashMap<&str, usize> = HashMap::new();
    for (i, m) in marks.iter().enumerate() {
        let Some(text) = written.get(m.id) else { continue };
        // (a few places per id are enough, and bound the work on a made-up file)
        let n = tried.entry(m.id).or_default();
        *n += 1;
        if *n <= 16 && body[..m.text_end].ends_with(text) {
            starts.entry(m.text_end - text.len()).or_default().push(i);
        }
    }
    starts
}

/// Where the heading lines of the parts that follow the texts start, in order.
fn section_headings(body: &str) -> Vec<usize> {
    let line_start = |i: usize| body[..i].rfind('\n').map_or(0, |j| j + 1);
    let found = ["# Element Links\n", "# Embedded Files\n"].iter().flat_map(|h| body.match_indices(h).map(|(i, _)| i));
    let mut lines: Vec<usize> = found.filter(|&i| matches!(&body[line_start(i)..i], "" | "#")).map(line_start).collect();
    lines.sort_unstable();
    lines
}

/// The `## Text Elements` section: its byte range and the text of each id in it.
struct TextSection {
    start: usize,
    end: usize,
    texts: HashMap<String, String>,
}

/// Walk the section from its start, one text after the other, so that nothing behind its end is
/// looked at. A text the data has unchanged is taken whole, whatever it holds. Otherwise a heading
/// ends the section, or the text was edited in the file and goes up to the next ` ^id`.
/// Returns the texts and where the section ends in `body`.
fn walk_texts(body: &str, data: &Value) -> (HashMap<String, String>, usize) {
    let marks = marks(body);
    let written = written_texts(data);
    let unchanged = unchanged_starts(body, &marks, &written);
    let headings = section_headings(body);
    let mut texts = HashMap::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let (mut pos, mut next) = (0, 0);
    loop {
        let first = body.len() - body[pos..].trim_start_matches('\n').len();
        // the longest of the unchanged texts that start here
        let whole = (pos..=first).filter_map(|at| unchanged.get(&at).map(|m| (at, m))).flat_map(|(at, m)| m.iter().map(move |&i| (at, i))).filter(|&(_, i)| !seen.contains(marks[i].id)).max_by_key(|&(_, i)| marks[i].text_end);
        if let Some((at, i)) = whole {
            let m = &marks[i];
            texts.insert(m.id.to_string(), body[at..m.text_end].to_string());
            seen.insert(m.id);
            pos = m.newline;
            continue;
        }
        let heading = headings.get(headings.partition_point(|&at| at < first)).copied();
        if heading == Some(first) {
            return (texts, first);
        }
        while next < marks.len() && marks[next].newline <= pos {
            next += 1;
        }
        let Some(m) = marks.get(next) else { return (texts, heading.unwrap_or(body.len())) };
        // a heading before the mark is part of the text only if the mark is that of a text still to come
        if let Some(heading) = heading.filter(|&at| at < m.text_end) {
            if !written.contains_key(m.id) || seen.contains(m.id) {
                return (texts, heading);
            }
        }
        texts.insert(m.id.to_string(), body[pos.min(m.text_end)..m.text_end].trim_start_matches('\n').to_string());
        seen.insert(m.id);
        pos = m.newline;
    }
}

/// `data` is the drawing data of the same file.
fn text_section(text: &str, block_start: usize, data: &Value) -> Option<TextSection> {
    let head = text_elements_start(text)?;
    if head > block_start {
        return None;
    }
    // at the latest, the section ends at the drawing (with its `%%`)
    let drawing_head = text[..block_start].rfind("# Drawing\n").map(|i| text[..i].rfind('\n').map(|j| j + 1).unwrap_or(0)).unwrap_or(block_start);
    let mut limit = drawing_head.max(head);
    if text[head..limit].ends_with("%%\n") {
        limit -= 3;
    }
    let (texts, end) = walk_texts(&text[head..limit], data);
    Some(TextSection { start: head, end: head + end, texts })
}

/// Where the parts of a plugin drawing after its texts are: from the end of the text section to
/// the drawing data. The whole text if it has no drawing data.
pub fn after_texts(text: &str) -> std::ops::Range<usize> {
    let Some(block) = find_block(text) else { return 0..text.len() };
    let data = block_value(text, &block).unwrap_or_default();
    text_section(text, block.start, &data).map_or(0, |s| s.end)..block.start
}

/// The drawing data of the block.
fn block_value(text: &str, block: &Block) -> Result<Value, String> {
    let data = &text[block.start..block.end];
    let json = if block.compressed { lz_string::decompress_from_base64(data).ok_or("the compressed drawing data could not be unpacked")? } else { data.to_string() };
    serde_json::from_str(&json).map_err(|e| format!("the drawing data is not valid: {e}"))
}

/// Where the lines of `## Element Links` are: after its heading, up to the next part the plugin
/// writes. None if the file has no such section after the texts (from `first`): a heading above
/// `## Text Elements` the plugin does not read, one among the texts belongs to a text.
fn element_links_section(text: &str, block_start: usize, first: usize) -> Option<(usize, usize)> {
    let drawing_head = text[..block_start].rfind("# Drawing\n").map(|i| text[..i].rfind('\n').map(|j| j + 1).unwrap_or(0))?;
    // the last heading line: a leftover of an earlier save may stand above
    let before = &text[..drawing_head];
    let (at, heading) = before.rmatch_indices("# Element Links\n").find(|(i, _)| *i >= first && matches!(&before[before[..*i].rfind('\n').map(|j| j + 1).unwrap_or(0)..*i], "" | "#"))?;
    let start = at + heading.len();
    let mut end = drawing_head;
    if text[start..end].ends_with("%%\n") {
        end -= 3;
    }
    for marker in ["\n## Embedded Files\n", "\n# Embedded Files\n", "\n## Embedded files\n", "\n# Embedded files\n"] {
        if let Some(i) = text[start - 1..end].find(marker) {
            end = end.min(start + i);
        }
    }
    Some((start, end.max(start)))
}

/// An `## Element Links` line as the plugin reads it: 8 characters, `:`, the link.
fn link_entry(line: &str) -> Option<(&str, &str)> {
    let colon = line.char_indices().nth(8).filter(|(_, c)| *c == ':')?.0;
    let link = line[colon + 1..].trim_end_matches('\n').trim_start();
    (!link.is_empty()).then(|| (&line[..colon], link))
}

/// Id and link of every element that is not deleted and has one, in scene order.
fn element_links(value: &Value) -> Vec<(&str, &str)> {
    let elements = value.get("elements").and_then(Value::as_array).into_iter().flatten();
    let live = elements.filter(|e| !e.get("isDeleted").and_then(Value::as_bool).unwrap_or(false));
    live.filter_map(|e| Some((e.get("id")?.as_str()?, e.get("link")?.as_str().filter(|l| !l.is_empty())?))).collect()
}

/// A link with a line break or another control character can't be written into a markdown line:
/// it would split the line and could reach into other parts of the file. It stays in the scene
/// data only, where the plugin reads it too.
fn link_is_one_line(link: &str) -> bool {
    !link.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

/// Whether a link can stand in an `id: link` line: one line, no space at its start (it would be
/// read away), and no
/// ` ^12345678` at its end, which the plugin takes for the id of a text.
fn link_fits_its_line(link: &str) -> bool {
    let end: Vec<char> = format!(" {link}").chars().rev().take(10).collect();
    let block_id = end.len() == 10 && end[8] == '^' && end[9].is_whitespace();
    !link.is_empty() && link.trim_start() == link && link_is_one_line(link) && !block_id
}

/// The `## Element Links` lines with the changes from `old` to `new` links. Lines of unchanged
/// links and lines Shale doesn't understand stay as they are. `renamed` holds the ids `fix_ids`
/// replaced.
fn changed_element_links(body: &str, old: &[(&str, &str)], new: &[(&str, &str)], renamed: &HashMap<String, String>) -> String {
    let now = |id| renamed.get(id).map(String::as_str).unwrap_or(id);
    let old: HashMap<&str, &str> = old.iter().map(|&(id, link)| (now(id), link)).collect();
    let links: HashMap<&str, &str> = new.iter().copied().collect();
    let changed = |id: &str| old.get(id) != links.get(id);
    let mut written: HashSet<&str> = HashSet::new();
    let mut out = String::with_capacity(body.len());
    let mut dropped = false;
    for line in body.split_inclusive('\n') {
        // the blank line after a dropped line goes with it
        if std::mem::take(&mut dropped) && line == "\n" {
            continue;
        }
        match link_entry(line) {
            Some((id, _)) if now(id) != id || changed(now(id)) => match links.get_key_value(now(id)) {
                Some((&id, &link)) if link_fits_its_line(link) && written.insert(id) => out.push_str(&format!("{id}: {link}\n")),
                _ => dropped = true,
            },
            _ => out.push_str(line),
        }
    }
    for &(id, link) in new.iter().filter(|(id, link)| changed(id) && !written.contains(id) && link_fits_its_line(link)) {
        out.push_str(&format!("{id}: {link}\n\n"));
    }
    out
}

/// Give elements the links of `## Element Links`, which win in the plugin.
fn apply_element_links(value: &mut Value, body: &str) {
    let links: HashMap<&str, &str> = body.split_inclusive('\n').filter_map(link_entry).collect();
    let Some(elements) = value.get_mut("elements").and_then(Value::as_array_mut) else { return };
    for e in elements.iter_mut().filter(|e| !e.get("isDeleted").and_then(Value::as_bool).unwrap_or(false)) {
        let Some(link) = e.get("id").and_then(Value::as_str).and_then(|id| links.get(id)) else { continue };
        if let Some(obj) = e.as_object_mut() {
            obj.insert("link".into(), Value::String(link.to_string()));
        }
    }
}

/// The text of a text element as it was typed (the plugin keeps that in `rawText`).
fn scene_text(scene: &Value) -> Option<&str> {
    scene.get("rawText").or_else(|| scene.get("originalText")).or_else(|| scene.get("text")).and_then(|v| v.as_str())
}

/// Read a plugin drawing. Errors say what is wrong, so the editor can show it (read-only).
pub fn read(text: &str) -> Result<Scene, String> {
    if text.len() > crate::limits::MAX_DRAWING_FILE_BYTES {
        return Err("this drawing file is too large to open".to_string());
    }
    let text = &text.replace("\r\n", "\n");
    let block = find_block(text).ok_or("this .excalidraw.md file has no drawing data (no `## Drawing` block)")?;
    let mut value = block_value(text, &block)?;
    if value.get("elements").and_then(Value::as_array).is_some_and(|a| a.len() > crate::limits::MAX_DRAWING_ELEMENTS) {
        return Err(format!("this drawing has more than {} elements, it is too large to open", crate::limits::MAX_DRAWING_ELEMENTS));
    }
    // the texts in `## Text Elements` win (they may have been edited as markdown)
    let section = text_section(text, block.start, &value);
    let end = section.as_ref().map(|s| s.end);
    if let Some(TextSection { texts, .. }) = section {
        if let Some(elements) = value.get_mut("elements").and_then(|v| v.as_array_mut()) {
            for el in elements.iter_mut().filter(|el| el.get("type").and_then(|t| t.as_str()) == Some("text")) {
                let Some(id) = el.get("id").and_then(|v| v.as_str()).map(str::to_string) else { continue };
                let Some(new) = texts.get(&id) else { continue };
                if scene_text(el) == Some(new.as_str()) {
                    continue;
                }
                let obj = el.as_object_mut().expect("element is an object");
                if obj.contains_key("rawText") {
                    obj.insert("rawText".into(), Value::String(new.clone()));
                }
                obj.insert("originalText".into(), Value::String(new.clone()));
                obj.insert("text".into(), Value::String(new.clone()));
            }
        }
    }
    if let Some((s, e)) = end.and_then(|end| element_links_section(text, block.start, end)) {
        apply_element_links(&mut value, &text[s..e]);
    }
    let mut scene: Scene = serde_json::from_value(value).map_err(|e| format!("the drawing data is not valid: {e}"))?;
    scene.embedded = crate::drawing::pictures::embedded_files(text);
    Ok(scene)
}

/// A stable 8-character id (letters and digits) for an id the plugin can't use.
fn short_id(old: &str, taken: &HashSet<String>) -> String {
    const A: &[u8] = b"1234567890abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut salt = 0u64;
    loop {
        let mut h: u64 = 0xcbf29ce484222325 ^ salt;
        for b in old.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        let id: String = (0..8).map(|i| A[((h >> (i * 7)) % A.len() as u64) as usize] as char).collect();
        if !taken.contains(&id) {
            return id;
        }
        salt += 1;
    }
}

fn plugin_id_ok(id: &str) -> bool {
    id.len() == 8 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Give text elements and linked elements 8-character ids, changing every reference to them.
/// Returns old id → new id.
fn fix_ids(value: &mut Value) -> HashMap<String, String> {
    let Some(elements) = value.get("elements").and_then(|v| v.as_array()) else { return HashMap::new() };
    let taken: HashSet<String> = elements.iter().filter_map(|e| e.get("id").and_then(|v| v.as_str()).map(str::to_string)).collect();
    let mut map: HashMap<String, String> = HashMap::new();
    let mut used = taken.clone();
    for e in elements {
        let Some(id) = e.get("id").and_then(|v| v.as_str()) else { continue };
        let is_text = e.get("type").and_then(|t| t.as_str()) == Some("text");
        let has_link = e.get("link").and_then(|l| l.as_str()).is_some_and(|l| !l.is_empty());
        if (is_text || has_link) && !plugin_id_ok(id) {
            let new = short_id(id, &used);
            used.insert(new.clone());
            map.insert(id.to_string(), new);
        }
    }
    if map.is_empty() {
        return map;
    }
    fn walk(v: &mut Value, map: &HashMap<String, String>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o.iter_mut() {
                    if matches!(k.as_str(), "id" | "containerId" | "elementId" | "frameId") {
                        if let Some(new) = x.as_str().and_then(|s| map.get(s)) {
                            *x = Value::String(new.clone());
                            continue;
                        }
                    }
                    walk(x, map);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| walk(x, map)),
            _ => {}
        }
    }
    if let Some(elements) = value.get_mut("elements") {
        walk(elements, &map);
    }
    map
}

/// The `## Text Elements` body for a scene (as the plugin writes it).
fn section_for(value: &Value) -> String {
    let mut out = String::new();
    let live = value.get("elements").and_then(|v| v.as_array()).into_iter().flatten().filter(|e| !e.get("isDeleted").and_then(|d| d.as_bool()).unwrap_or(false));
    let live: Vec<&Value> = live.collect();
    for e in live.iter().filter(|e| e.get("type").and_then(|t| t.as_str()) == Some("text")) {
        let id = e.get("id").and_then(|v| v.as_str()).unwrap_or_default();
        out.push_str(&format!("{} ^{id}\n\n", scene_text(e).unwrap_or_default()));
    }
    for e in live.iter().filter(|e| e.get("type").and_then(|t| t.as_str()) != Some("text")) {
        if let Some(link) = e.get("link").and_then(|l| l.as_str()).filter(|l| !l.is_empty() && link_is_one_line(l)) {
            let id = e.get("id").and_then(|v| v.as_str()).unwrap_or_default();
            out.push_str(&format!("{link} ^{id}\n\n"));
        }
    }
    out
}

/// Data for the drawing block: compressed like the plugin (256-character lines with a blank
/// line between them) or as plain JSON.
fn block_data(json: &str, compressed: bool) -> String {
    if !compressed {
        // three backticks in a text or link would end the block; in JSON they only occur in strings
        return format!("{}\n", json.replace("```", "\\u0060\\u0060\\u0060"));
    }
    let packed = lz_string::compress_to_base64(json);
    let lines: Vec<&str> = packed.as_bytes().chunks(256).map(|c| std::str::from_utf8(c).expect("base64 is ASCII")).collect();
    format!("{}\n", lines.join("\n\n"))
}

/// `part` of the file before the drawing data, with `## Element Links` following the scene.
fn with_element_links(original: &str, block_start: usize, texts_end: Option<usize>, part: &str, value: &Value, renamed: &HashMap<String, String>) -> String {
    let Some((s, e)) = texts_end.and_then(|end| element_links_section(original, block_start, end)) else { return part.to_string() };
    // what the file says now; a file that can't be read has no links to compare with
    let before = read(original).ok().and_then(|scene| serde_json::to_value(scene).ok()).unwrap_or_default();
    let lines = changed_element_links(&original[s..e], &element_links(&before), &element_links(value), renamed);
    // `part` ends at the drawing data, so the section sits at the same distance from its end
    let in_part = |at: usize| part.len().checked_sub(block_start - at);
    let (Some(s), Some(e)) = (in_part(s), in_part(e)) else { return part.to_string() };
    format!("{}{lines}{}", &part[..s], &part[e..])
}

/// A file read with `\n` line ends, and the way back to its own bytes (DRAW-008): what is kept of it keeps its line ends, what is
/// written anew takes those of the part it replaces.
pub(super) struct Ends<'a> {
    raw: &'a str,
    /// the file with every `\r\n` as `\n`, to work on
    pub(super) lf: String,
    /// the places in `lf` of the line ends that had a `\r`
    returns: Vec<usize>,
}

impl<'a> Ends<'a> {
    pub(super) fn new(raw: &'a str) -> Ends<'a> {
        let returns = raw.match_indices("\r\n").enumerate().map(|(n, (at, _))| at - n).collect();
        Ends { raw, lf: raw.replace("\r\n", "\n"), returns }
    }

    /// The bytes of the file that are at `part` of `lf`.
    pub(super) fn kept(&self, part: std::ops::Range<usize>) -> &'a str {
        let at = |lf: usize| lf + self.returns.partition_point(|&p| p < lf);
        &self.raw[at(part.start)..at(part.end)]
    }

    /// `new` (with `\n` line ends) to stand for `part` of `lf`: a line that the part has as well, in the same order, stays as it was,
    /// any other one ends as most lines of the part do (of the file, when the part has no line end).
    pub(super) fn rewritten(&self, part: std::ops::Range<usize>, new: &str) -> String {
        if self.returns.is_empty() {
            return new.to_string();
        }
        let old = self.kept(part);
        let of = if old.contains('\n') { old } else { self.raw };
        let returned = of.matches("\r\n").count() * 2 > of.matches('\n').count();
        let bare = |l: &str| l.strip_suffix('\n').map_or_else(|| (l.to_string(), false), |t| (t.strip_suffix('\r').unwrap_or(t).to_string(), true));
        let old: Vec<&str> = old.split_inclusive('\n').collect();
        let olds: Vec<(String, bool)> = old.iter().map(|l| bare(l)).collect();
        let (mut out, mut next) = (String::with_capacity(new.len()), 0);
        for line in new.split_inclusive('\n') {
            let (text, ended) = bare(line);
            // (an empty line says little: it is only looked for right here)
            let ahead = if text.is_empty() { 2 } else { 32 };
            match olds.iter().skip(next).take(ahead).position(|o| o.0 == text && o.1 == ended) {
                Some(found) => {
                    out.push_str(old[next + found]);
                    next += found + 1;
                }
                None => {
                    out.push_str(&text);
                    if ended {
                        out.push_str(if returned { "\r\n" } else { "\n" });
                    }
                }
            }
        }
        out
    }
}

/// The file text for `scene`, keeping everything of `original` except the texts, the changed
/// links and the data.
pub fn write(original: &str, scene: &Scene) -> Result<String, String> {
    let ends = Ends::new(original);
    let original = ends.lf.as_str();
    let mut value = serde_json::to_value(scene).map_err(|e| e.to_string())?;
    let renamed = fix_ids(&mut value);
    let json = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    let block = find_block(original).ok_or("this .excalidraw.md file has no drawing data")?;
    let mut out = String::with_capacity(original.len() + json.len());
    // where the old texts are is told by the old data
    let section = text_section(original, block.start, &block_value(original, &block).unwrap_or_default());
    let (from, end) = match &section {
        Some(t) => {
            out.push_str(ends.kept(0..t.start));
            out.push_str(&ends.rewritten(t.start..t.end, &section_for(&value)));
            (t.end, Some(t.end))
        }
        None => (0, None),
    };
    let between = with_element_links(original, block.start, end, &original[from..block.start], &value, &renamed);
    out.push_str(&ends.rewritten(from..block.start, &between));
    out.push_str(&ends.rewritten(block.start..block.end, &block_data(&json, block.compressed)));
    out.push_str(ends.kept(block.end..original.len()));
    Ok(out)
}

/// A new plugin drawing file (as version 2 of the plugin makes them), compressed.
pub fn new_file(scene: &Scene) -> String {
    let template =
        "---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\n==⚠  Switch to EXCALIDRAW VIEW in the MORE OPTIONS menu of this document. ⚠==\n\n\n# Excalidraw Data\n\n## Text Elements\n%%\n## Drawing\n```compressed-json\n```\n%%";
    write(template, scene).expect("the template has a drawing block")
}

// ---------------------------------------------------------------------------------------------
// LZ-String (https://github.com/pieroxy/lz-string, MIT), the base64 variant the plugin uses.
// Works on UTF-16 code units, like JavaScript strings.

pub mod lz_string {
    use std::collections::{HashMap, HashSet};

    const KEY: &[u8; 65] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/=";

    struct Bits {
        out: Vec<u8>,
        val: u32,
        pos: u32,
    }

    impl Bits {
        fn push(&mut self, bit: u32) {
            self.val = (self.val << 1) | bit;
            if self.pos == 5 {
                self.pos = 0;
                self.out.push(KEY[self.val as usize]);
                self.val = 0;
            } else {
                self.pos += 1;
            }
        }
        fn write(&mut self, mut value: u32, n: u32) {
            for _ in 0..n {
                self.push(value & 1);
                value >>= 1;
            }
        }
    }

    pub fn compress_to_base64(input: &str) -> String {
        let units: Vec<u16> = input.encode_utf16().collect();
        let mut dict: HashMap<Vec<u16>, u32> = HashMap::new();
        let mut to_create: HashSet<Vec<u16>> = HashSet::new();
        let mut w: Vec<u16> = Vec::new();
        let (mut enlarge_in, mut dict_size, mut num_bits) = (2u32, 3u32, 2u32);
        let mut b = Bits { out: Vec::new(), val: 0, pos: 0 };

        let emit_w = |w: &Vec<u16>, b: &mut Bits, dict: &HashMap<Vec<u16>, u32>, to_create: &mut HashSet<Vec<u16>>, enlarge_in: &mut u32, num_bits: &mut u32| {
            if to_create.contains(w) {
                if w[0] < 256 {
                    b.write(0, *num_bits);
                    b.write(w[0] as u32, 8);
                } else {
                    b.write(1, *num_bits);
                    b.write(w[0] as u32, 16);
                }
                *enlarge_in -= 1;
                if *enlarge_in == 0 {
                    *enlarge_in = 1 << *num_bits;
                    *num_bits += 1;
                }
                to_create.remove(w);
            } else {
                b.write(dict[w], *num_bits);
            }
            *enlarge_in -= 1;
            if *enlarge_in == 0 {
                *enlarge_in = 1 << *num_bits;
                *num_bits += 1;
            }
        };

        for &c in &units {
            let c = vec![c];
            if !dict.contains_key(&c) {
                dict.insert(c.clone(), dict_size);
                dict_size += 1;
                to_create.insert(c.clone());
            }
            let mut wc = w.clone();
            wc.extend_from_slice(&c);
            if dict.contains_key(&wc) {
                w = wc;
            } else {
                emit_w(&w, &mut b, &dict, &mut to_create, &mut enlarge_in, &mut num_bits);
                dict.insert(wc, dict_size);
                dict_size += 1;
                w = c;
            }
        }
        if !w.is_empty() {
            emit_w(&w, &mut b, &dict, &mut to_create, &mut enlarge_in, &mut num_bits);
        }
        b.write(2, num_bits);
        // flush the last character
        loop {
            b.val <<= 1;
            if b.pos == 5 {
                b.out.push(KEY[b.val as usize]);
                break;
            }
            b.pos += 1;
        }
        let mut s = String::from_utf8(b.out).expect("base64 is ASCII");
        while !s.len().is_multiple_of(4) {
            s.push('=');
        }
        s
    }

    pub fn decompress_from_base64(input: &str) -> Option<String> {
        decompress_capped(input, crate::limits::MAX_DECODED_BYTES / 2)
    }

    /// Unpack at most `cap` UTF-16 units; more is `None`.
    pub fn decompress_capped(input: &str, cap: usize) -> Option<String> {
        let mut rev = [255u8; 256];
        for (i, &k) in KEY.iter().enumerate() {
            rev[k as usize] = i as u8;
        }
        let vals: Vec<u32> = input.bytes().filter(|b| !b.is_ascii_whitespace()).map(|b| rev[b as usize]).map(|v| if v == 255 { u32::MAX } else { v as u32 }).collect();
        if vals.contains(&u32::MAX) {
            return None;
        }
        if vals.is_empty() {
            return Some(String::new());
        }
        let length = vals.len();
        let next = |i: usize| vals.get(i).copied().unwrap_or(0);
        let (mut val, mut position, mut index) = (next(0), 32u32, 1usize);
        let read = |n: u32, val: &mut u32, position: &mut u32, index: &mut usize| -> u32 {
            let mut bits = 0;
            for p in 0..n {
                let resb = *val & *position;
                *position >>= 1;
                if *position == 0 {
                    *position = 32;
                    *val = next(*index);
                    *index += 1;
                }
                if resb > 0 {
                    bits |= 1 << p;
                }
            }
            bits
        };
        // Every dictionary entry is a range of the output: a new character is written to the output at once, and
        // an entry "previous + first unit of the next" is the previous entry's range one unit longer (the next
        // entry is written right behind it). So the dictionary holds two numbers per entry, not a copy.
        let mut dict: Vec<(usize, usize)> = vec![(0, 0); 3];
        let (mut enlarge_in, mut num_bits) = (4u32, 3u32);
        let c = match read(2, &mut val, &mut position, &mut index) {
            0 => read(8, &mut val, &mut position, &mut index),
            1 => read(16, &mut val, &mut position, &mut index),
            _ => return Some(String::new()),
        };
        let mut result: Vec<u16> = vec![c as u16];
        dict.push((0, 1));
        let mut w = (0usize, 1usize);
        loop {
            if index > length {
                return None;
            }
            let c = read(num_bits, &mut val, &mut position, &mut index) as usize;
            let mut fresh = None;
            match c {
                0 | 1 => {
                    let unit = read(if c == 0 { 8 } else { 16 }, &mut val, &mut position, &mut index);
                    if result.len() >= cap {
                        return None;
                    }
                    fresh = Some((result.len(), 1));
                    result.push(unit as u16);
                    dict.push((result.len() - 1, 1));
                    enlarge_in -= 1;
                }
                2 => return String::from_utf16(&result).ok(),
                _ => {}
            }
            if enlarge_in == 0 {
                enlarge_in = 1 << num_bits;
                num_bits += 1;
            }
            let entry = if let Some(entry) = fresh {
                entry
            } else if (3..dict.len()).contains(&c) {
                let (start, len) = dict[c];
                if result.len() + len > cap {
                    return None;
                }
                let at = result.len();
                result.extend_from_within(start..start + len);
                (at, len)
            } else if c == dict.len() {
                if result.len() + w.1 + 1 > cap {
                    return None;
                }
                let at = result.len();
                result.extend_from_within(w.0..w.0 + w.1);
                result.push(result[w.0]);
                (at, w.1 + 1)
            } else {
                return None;
            };
            dict.push((w.0, w.1 + 1));
            enlarge_in -= 1;
            w = entry;
            if enlarge_in == 0 {
                enlarge_in = 1 << num_bits;
                num_bits += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drawing made with the Obsidian Excalidraw plugin 2.x (a rectangle and an ellipse,
    /// labelled "rectangle" and "circle"), compressed, exactly as the plugin saved it.
    const PLUGIN_FILE: &str = include_str!("../testdata/plugin-drawing.excalidraw.md");

    /// Change a text the way the drawing editor does (text, originalText and the plugin's rawText).
    fn set_text(e: &mut crate::drawing::Element, t: &str) {
        e.text = Some(t.into());
        e.extra.insert("originalText".into(), t.into());
        if e.extra.contains_key("rawText") {
            e.extra.insert("rawText".into(), t.into());
        }
    }

    fn data_of(text: &str) -> String {
        let b = find_block(text).unwrap();
        text[b.start..b.end].chars().filter(|c| !c.is_whitespace()).collect()
    }

    // spec: DRAW-007
    #[test]
    fn lz_string_matches_the_plugin() {
        // unpacking the plugin's data and packing it again gives exactly the plugin's bytes
        let packed = data_of(PLUGIN_FILE);
        let json = lz_string::decompress_from_base64(&packed).expect("unpacks");
        assert!(json.starts_with('{') && json.contains("\"elements\""));
        assert_eq!(lz_string::compress_to_base64(&json), packed);
        for s in ["", "a", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "Hörsaal ß € 😀 \u{0301}", &"abc".repeat(5000)] {
            assert_eq!(lz_string::decompress_from_base64(&lz_string::compress_to_base64(s)).as_deref(), Some(s), "{s:.20}");
        }
        assert_eq!(lz_string::decompress_from_base64("not base64 !"), None);
    }

    // spec: DRAW-007, VAULT-002
    #[test]
    fn plugin_files_are_drawings() {
        for (name, yes) in [("A.excalidraw.md", true), ("a b.Excalidraw.MD", true), ("A.excalidraw", true), ("A.md", false), ("excalidraw.md", false)] {
            assert_eq!(is_drawing_path(Path::new(name)), yes, "{name}");
        }
        assert!(is_plugin_file(Path::new("x/A.excalidraw.md")) && !is_plugin_file(Path::new("A.excalidraw")));
        assert_eq!(drawing_stem("Plan.excalidraw.md"), "Plan");
        assert_eq!(drawing_stem("Plan.excalidraw"), "Plan");
        let scene = read(PLUGIN_FILE).unwrap();
        let texts: Vec<_> = scene.live().filter(|e| e.kind == "text").map(|e| e.text.clone().unwrap_or_default()).collect();
        assert_eq!(texts.len(), 2);
        assert!(texts.contains(&"rectangle".to_string()) && texts.contains(&"circle".to_string()));
        assert!(scene.live().any(|e| e.kind == "rectangle") && scene.live().any(|e| e.kind == "ellipse"));
    }

    // spec: DRAW-008
    #[test]
    fn saving_keeps_the_plugin_layout() {
        let scene = read(PLUGIN_FILE).unwrap();
        // unchanged scene: same front matter, same sections, compressed again, same scene
        let out = write(PLUGIN_FILE, &scene).unwrap();
        assert!(out.starts_with("---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n"));
        assert!(out.contains("## Text Elements\nrectangle ^R6pddU5W\n\ncircle ^ICcJd7uc\n\n%%\n## Drawing\n```compressed-json\n"));
        assert!(out.ends_with("```\n%%"));
        assert!(data_of(&out).len() > 100 && out.lines().all(|l| l.len() <= 256));
        let again = read(&out).unwrap();
        assert_eq!(again.live().count(), scene.live().count());
        // a changed label is written into the section too (the plugin reads it from there)
        let mut s2 = scene.clone();
        let t = s2.elements.iter_mut().find(|e| e.text.as_deref() == Some("circle")).unwrap();
        set_text(t, "Kreis ⚪");
        let out = write(PLUGIN_FILE, &s2).unwrap();
        assert!(out.contains("Kreis ⚪ ^ICcJd7uc\n\n"));
        assert!(!out.contains("circle ^"));
        assert_eq!(read(&out).unwrap().live().filter(|e| e.text.as_deref() == Some("Kreis ⚪")).count(), 1);
        // a plain-JSON file stays plain JSON
        let plain = PLUGIN_FILE.replace("```compressed-json\n", "```json\n");
        let plain = plain.replace(&PLUGIN_FILE[find_block(PLUGIN_FILE).unwrap().start..find_block(PLUGIN_FILE).unwrap().end], &format!("{}\n", scene.to_json()));
        let out = write(&plain, &scene).unwrap();
        assert!(out.contains("```json\n{") && read(&out).is_ok());
    }

    // spec: DRAW-008
    #[test]
    fn section_text_wins_and_ids_get_eight_characters() {
        // text edited in Obsidian's markdown view: the section differs from the scene
        let edited = PLUGIN_FILE.replace("rectangle ^R6pddU5W", "Rechteck\nzwei Zeilen ^R6pddU5W");
        let scene = read(&edited).unwrap();
        assert!(scene.live().any(|e| e.text.as_deref() == Some("Rechteck\nzwei Zeilen")));
        // a new label made by Shale (long id, bound to a shape) gets an 8-character id everywhere
        let mut s = read(PLUGIN_FILE).unwrap();
        let shape = s.elements.iter().find(|e| e.kind == "rectangle").unwrap().id.clone();
        let mut t = s.elements.iter().find(|e| e.kind == "text").unwrap().clone();
        t.id = "a-very-long-shale-id_1".into();
        set_text(&mut t, "new");
        t.extra.insert("containerId".into(), shape.clone().into());
        s.elements.push(t);
        let out = write(PLUGIN_FILE, &s).unwrap();
        assert!(!out.contains("a-very-long-shale-id_1"));
        let back = read(&out).unwrap();
        let new = back.live().find(|e| e.text.as_deref() == Some("new")).unwrap();
        assert!(plugin_id_ok(&new.id));
        assert!(out.contains(&format!("new ^{}\n\n", new.id)));
        assert_eq!(new.extra.get("containerId").and_then(|v| v.as_str()), Some(shape.as_str()));
        // the same scene always gets the same ids (no churn between saves)
        assert_eq!(write(PLUGIN_FILE, &s).unwrap(), out);
    }

    // spec: DRAW-021, DRAW-008
    #[test]
    fn a_line_or_arrow_label_survives_saving_a_plugin_file() {
        for kind in ["arrow", "line"] {
            let mut s = read(PLUGIN_FILE).unwrap();
            let mut label = s.elements.iter().find(|e| e.text.as_deref() == Some("circle")).unwrap().clone();
            label.id = "ARRLABL1".into();
            set_text(&mut label, "flows");
            label.extra.insert("containerId".into(), serde_json::json!("ARROW001"));
            let mut arrow = s.elements.iter().find(|e| e.kind == "rectangle").unwrap().clone();
            arrow.id = "ARROW001".into();
            arrow.kind = kind.into();
            arrow.points = vec![[0.0, 0.0], [100.0, 0.0]];
            arrow.extra.insert("boundElements".into(), serde_json::json!([{"id": "ARRLABL1", "type": "text"}]));
            s.elements.push(arrow);
            s.elements.push(label);
            let out = write(PLUGIN_FILE, &s).unwrap();
            assert!(out.contains("flows ^ARRLABL1\n"), "{kind}");
            let again = read(&out).unwrap();
            let t = again.elements.iter().find(|e| e.id == "ARRLABL1").unwrap();
            assert_eq!(t.text.as_deref(), Some("flows"));
            assert_eq!(t.extra["containerId"], serde_json::json!("ARROW001"));
            let a = again.elements.iter().find(|e| e.id == "ARROW001").unwrap();
            assert!(a.extra["boundElements"].as_array().unwrap().iter().any(|b| b["id"] == "ARRLABL1" && b["type"] == "text"));
        }
    }

    // spec: DRAW-008, DATA-007
    #[test]
    fn broken_plugin_files_are_errors() {
        assert!(read("# just a note\n").is_err());
        assert!(read("## Drawing\n```compressed-json\n!!!\n```\n").is_err());
        assert!(read("## Drawing\n```json\n{not json\n```\n").is_err());
        let fresh = new_file(&Scene::default());
        assert!(read(&fresh).unwrap().elements.is_empty());
        assert!(fresh.contains("excalidraw-plugin: parsed") && fresh.contains("```compressed-json\n"));
    }

    // spec: DRAW-007
    #[test]
    fn a_drawing_without_texts_keeps_its_embedded_files_when_it_is_written() {
        let scene = Scene::parse(r#"{"type":"excalidraw","version":2,"elements":[]}"#).unwrap();
        let file = new_file(&scene).replace("\n%%\n## Drawing", "\n## Embedded Files\nf1: [[@Pics/a.png]]\n\n%%\n## Drawing");
        let again = write(&file, &read(&file).unwrap()).unwrap();
        assert!(again.contains("## Text Elements\n## Embedded Files\nf1: [[@Pics/a.png]]\n\n%%"), "{again}");
    }

    // spec: SEC-045
    #[test]
    fn sec_045_the_unpacker_keeps_to_an_output_cap_and_a_long_run_stays_fast() {
        let run = "ab".repeat(30_000);
        let packed = lz_string::compress_to_base64(&run);
        let started = std::time::Instant::now();
        assert_eq!(lz_string::decompress_capped(&packed, run.len()).as_deref(), Some(run.as_str()));
        assert_eq!(lz_string::decompress_capped(&packed, run.len() - 1), None, "more than the cap is refused");
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        // a text of one repeated unit is the shape whose entries grow by one unit each
        let aaa = "a".repeat(100_000);
        let packed = lz_string::compress_to_base64(&aaa);
        assert_eq!(lz_string::decompress_capped(&packed, 1000), None);
        assert_eq!(lz_string::decompress_from_base64(&packed).as_deref(), Some(aaa.as_str()));
    }

    // spec: SEC-045
    #[test]
    fn sec_045_a_drawing_file_over_the_size_cap_is_refused() {
        let big = "x".repeat(crate::limits::MAX_DRAWING_FILE_BYTES + 1);
        assert!(read(&big).unwrap_err().contains("too large"));
    }

    // spec: SEC-059
    #[test]
    fn sec_059_a_drawing_with_too_many_elements_is_refused() {
        let el = r#"{"id":"a","type":"rectangle"},"#;
        let many = format!("## Drawing\n```json\n{{\"elements\":[{}{}]}}\n```\n", el.repeat(crate::limits::MAX_DRAWING_ELEMENTS), el.trim_end_matches(','));
        assert!(read(&many).unwrap_err().contains("too large to open"));
    }

    // spec: SHAPE-064
    // Files saved by other programs after moving, rewiring, duplicating, ungrouping and deleting a
    // port (src/testdata/shapes/): the reader still sees the labels, groups and bindings.
    #[test]
    fn shape_064_labels_groups_and_bindings_survive_other_programs() {
        use super::super::connect::binding_of;
        use crate::drawing::Element;
        let read = |name: &str, text: &str| Scene::from_file_text(std::path::Path::new(name), text).unwrap();
        let before = read("a.excalidraw.md", include_str!("../testdata/shapes/before.excalidraw.md"));
        let made = ["TX-1.hdmi-out>RX-1.hdmi-in", "TX-1.lan>RX-1.bus", "TX-1.lan>RX-1.bus", "->-"];
        assert_eq!(shape_facts(&before), (vec!["RX-1:bus,hdmi-in".into(), "TX-1:hdmi-in,hdmi-out,lan".into(), "TX-1:hdmi-in,hdmi-out,lan".into()], made.map(String::from).to_vec()));
        // after: one TX-1 ungrouped ("loose" ports), RX-1 twice copied, one LAN port deleted
        let devices: Vec<String> = ["RX-1:bus,hdmi-in", "RX-1:bus,hdmi-in", "RX-1:bus,hdmi-in", "TX-1:hdmi-in,hdmi-out"].map(String::from).to_vec();
        let plugin = ["TX-1.hdmi-out>loose.hdmi-in", "->RX-1.bus", "->-", "->-", "loose.hdmi-out>RX-1.hdmi-in"];
        let editor = ["TX-1.hdmi-out>loose.hdmi-in", "->RX-1.bus", "loose.lan>RX-1.bus", "->-", "loose.hdmi-out>RX-1.hdmi-in"];
        for (name, text, cables) in [
            ("b.excalidraw.md", include_str!("../testdata/shapes/obsidian-plugin-2.25.3.excalidraw.md"), plugin),
            ("b.excalidraw", include_str!("../testdata/shapes/obsidian-plugin-2.25.3.excalidraw"), plugin),
            ("c.excalidraw", include_str!("../testdata/shapes/excalidraw-0.18.1.excalidraw"), editor),
        ] {
            let scene = read(name, text);
            assert_eq!(shape_facts(&scene), (devices.clone(), cables.map(String::from).to_vec()), "{name}");
            let body = scene.elements.iter().find(|e| e.extra.get("customData").is_some_and(|c| c["shale"]["article"] == "TX-1")).unwrap();
            assert_eq!(body.extra["customData"]["other-tool"]["list"][2]["deep"], true, "{name}");
            if name.ends_with(".md") {
                assert_eq!(body.extra["link"], "https://example.com/tx-1");
                assert!(scene.embedded.iter().any(|(id, target)| id.starts_with("f1f1") && target.contains("Pasted Image")));
            }
        }

        /// Sorted "article:ports" per group, and every arrow as "device.port>device.port".
        fn shape_facts(scene: &Scene) -> (Vec<String>, Vec<String>) {
            let label = |e: &Element, key: &str| e.extra.get("customData").and_then(|c| c["shale"][key].as_str()).map(str::to_string);
            let group = |e: &Element| e.extra.get("groupIds").and_then(|g| g[0].as_str()).map(str::to_string);
            let article = |port: &Element| group(port).and_then(|g| scene.live().filter(|e| group(e).as_ref() == Some(&g)).find_map(|e| label(e, "article")));
            let mut devices: Vec<String> = scene
                .live()
                .filter_map(|body| Some((label(body, "article")?, group(body)?)))
                .map(|(a, g)| {
                    let mut ports: Vec<String> = scene.live().filter(|e| group(e).as_ref() == Some(&g)).filter_map(|e| label(e, "port")).collect();
                    ports.sort();
                    format!("{a}:{}", ports.join(","))
                })
                .collect();
            devices.sort();
            let end = |arrow: &Element, key: &str| {
                let port = binding_of(arrow, key).and_then(|(id, _)| scene.live().find(|e| e.id == id));
                port.and_then(|p| Some(format!("{}.{}", article(p).unwrap_or("loose".into()), label(p, "port")?))).unwrap_or("-".into())
            };
            let cables = scene.live().filter(|e| e.kind == "arrow").map(|a| format!("{}>{}", end(a, "startBinding"), end(a, "endBinding"))).collect();
            (devices, cables)
        }
    }

    /// A plugin file with one rectangle per (id, link in the drawing data) and these sections.
    fn linked_file(rects: &[(&str, Option<&str>)], sections: &str) -> String {
        let elements: Vec<Value> = rects.iter().map(|(id, link)| serde_json::json!({"id": id, "type": "rectangle", "x": 0, "y": 0, "width": 10, "height": 10, "link": link})).collect();
        let data = serde_json::json!({"type": "excalidraw", "version": 2, "elements": elements});
        format!("# Excalidraw Data\n\n## Text Elements\n{sections}%%\n## Drawing\n```json\n{data}\n```\n%%")
    }

    /// Everything before the drawing data.
    fn head_of(file: &str) -> &str {
        &file[..find_block(file).unwrap().start]
    }

    fn set_link(scene: &mut Scene, id: &str, link: Option<&str>) {
        let e = scene.elements.iter_mut().find(|e| e.id == id).unwrap();
        e.extra.insert("link".into(), link.map_or(Value::Null, Value::from));
    }

    fn links(file: &str) -> Vec<(String, String)> {
        let value = serde_json::to_value(read(file).unwrap()).unwrap();
        element_links(&value).into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    const SECTION: &str = "## Element Links\nAAAAaaaa: https://a.example\n\nsome other line\n\nBBBBbbbb:   [[B]]  \n\nCCCCcccc: https://c.example\n\nZZZZzzzz: https://nobody.example\n\n## Embedded Files\nf1: [[p.png]]\n\n";
    const RECTS: [(&str, Option<&str>); 4] = [("AAAAaaaa", Some("https://a.example")), ("BBBBbbbb", Some("[[B]]  ")), ("CCCCcccc", Some("https://c.example")), ("DDDDdddd", None)];

    // spec: DRAW-008
    #[test]
    fn draw_008_changed_links_reach_element_links() {
        let file = linked_file(&RECTS, SECTION);
        let mut scene = read(&file).unwrap();
        set_link(&mut scene, "AAAAaaaa", Some("https://changed.example"));
        set_link(&mut scene, "DDDDdddd", Some("https://added.example"));
        scene.elements.iter_mut().find(|e| e.id == "CCCCcccc").unwrap().is_deleted = true;
        let mut copy = scene.elements[0].clone();
        copy.id = "a-long-id-of-a-copy1".into();
        scene.elements.push(copy);
        let out = write(&file, &scene).unwrap();
        let copy_id = read(&out).unwrap().elements[4].id.clone();
        let section = format!("## Element Links\nAAAAaaaa: https://changed.example\n\nsome other line\n\nBBBBbbbb:   [[B]]  \n\nZZZZzzzz: https://nobody.example\n\nDDDDdddd: https://added.example\n\n{copy_id}: https://changed.example\n\n## Embedded Files\nf1: [[p.png]]\n\n%%\n");
        assert!(out.contains(&section), "{out}");
        // a removed link loses its line, also when the line was the only one
        let mut scene = read(&file).unwrap();
        set_link(&mut scene, "AAAAaaaa", None);
        let out = write(&file, &scene).unwrap();
        assert!(out.contains("## Element Links\nsome other line\n\nBBBBbbbb:"), "{out}");
        assert_eq!(links(&out).len(), 2);
        // renaming a note reaches the section too
        let out = crate::drawing::rewrite_link_texts(Path::new("a.excalidraw.md"), &file, &|t| t.replace("[[B]]", "[[New]]")).unwrap().unwrap();
        assert!(out.contains("BBBBbbbb: [[New]]  \n\nCCCCcccc: https://c.example\n"), "{out}");
    }

    // spec: DRAW-008
    #[test]
    fn draw_008_unchanged_links_keep_their_bytes() {
        let file = linked_file(&RECTS, SECTION);
        let out = write(&file, &read(&file).unwrap()).unwrap();
        let lines = "https://a.example ^AAAAaaaa\n\n[[B]]   ^BBBBbbbb\n\nhttps://c.example ^CCCCcccc\n\n";
        assert_eq!(head_of(&out), head_of(&file).replace("## Text Elements\n", &format!("## Text Elements\n{lines}")));
        assert_eq!(write(&out, &read(&out).unwrap()).unwrap(), out);
        // Windows line ends are read the same way, and stay
        assert_eq!(write(&file.replace('\n', "\r\n"), &read(&file).unwrap()).unwrap(), out.replace('\n', "\r\n"));
        // without the section the links stay below `## Text Elements`, and none is made
        let plain = linked_file(&RECTS, "");
        let mut scene = read(&plain).unwrap();
        set_link(&mut scene, "AAAAaaaa", Some("https://changed.example"));
        let out = write(&plain, &scene).unwrap();
        assert!(out.contains("https://changed.example ^AAAAaaaa\n\n") && !out.contains("Element Links"), "{out}");
    }

    // spec: DRAW-008
    #[test]
    fn draw_008_a_file_keeps_its_line_ends_on_disk_through_edit_undo_and_a_save_without_change() {
        use crate::app::{Options, ShaleApp};
        let lf = linked_file(&RECTS, SECTION);
        // as Shale writes it, with the line ends of Windows
        let crlf = write(&lf, &read(&lf).unwrap()).unwrap().replace('\n', "\r\n");
        let dir = test_dir::TestDir::new("draw-crlf");
        let rel = std::path::Path::new("P.excalidraw.md");
        std::fs::write(dir.join(rel), &crlf).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.open(rel, false);
        let on_disk = || std::fs::read_to_string(dir.join(rel)).unwrap();
        let doc = app.drawings.get_mut(rel).unwrap();
        doc.changed();
        app.flush_all().unwrap();
        assert_eq!(on_disk(), crlf, "a save without a change");
        let doc = app.drawings.get_mut(rel).unwrap();
        doc.ed.selection = vec!["AAAAaaaa".into()];
        doc.delete_selection();
        app.flush_all().unwrap();
        let edited = on_disk();
        assert!(edited != crlf && !edited.replace("\r\n", "").contains('\n'), "every line still ends as before: {edited:?}");
        app.drawings.get_mut(rel).unwrap().undo();
        app.flush_all().unwrap();
        let undone = on_disk();
        assert!(!undone.replace("\r\n", "").contains('\n'), "{undone:?}");
        let texts = |f: &str| f.split_once("%%").unwrap().0.to_string();
        assert_eq!(texts(&undone), texts(&crlf), "what stands before the data is as before");
    }

    // spec: DRAW-008
    #[test]
    fn draw_008_in_a_file_with_mixed_line_ends_only_what_is_written_anew_changes() {
        let lf = linked_file(&RECTS, SECTION);
        let saved = write(&lf, &read(&lf).unwrap()).unwrap();
        // the lines above the texts end as on Windows, the rest does not
        let (head, rest) = saved.split_once("## Text Elements").unwrap();
        let mixed = format!("{}## Text Elements{rest}", head.replace('\n', "\r\n"));
        assert_eq!(write(&mixed, &read(&mixed).unwrap()).unwrap(), mixed, "byte for byte");
        let mut scene = read(&mixed).unwrap();
        set_link(&mut scene, "AAAAaaaa", Some("https://changed.example"));
        let out = write(&mixed, &scene).unwrap();
        let (new_head, new_rest) = out.split_once("## Text Elements").unwrap();
        assert_eq!(new_head, head.replace('\n', "\r\n"), "the head keeps its bytes");
        assert!(!new_rest.contains('\r') && new_rest.contains("https://changed.example ^AAAAaaaa\n"), "{new_rest:?}");
        // the other way round: one Windows line in the texts stays one, its neighbours stay as they are
        let one = saved.replace("some other line\n", "some other line\r\n");
        let mut scene = read(&one).unwrap();
        set_link(&mut scene, "AAAAaaaa", Some("https://changed.example"));
        let out = write(&one, &scene).unwrap();
        assert!(out.contains("some other line\r\n") && out.matches('\r').count() == 1, "{out:?}");
    }

    // spec: DRAW-008
    #[test]
    fn draw_008_element_links_win_when_reading() {
        for heading in ["## Element Links", "# Element Links"] {
            let section = format!("https://old.example ^AAAAaaaa\n\n{heading}\nAAAAaaaa: https://first.example\n\nAAAAaaaa: https://last.example\n\nBBBBbbbb:\n\n");
            let file = linked_file(&[("AAAAaaaa", Some("https://data.example")), ("BBBBbbbb", Some("https://b.example"))], &section);
            let want = vec![("AAAAaaaa".to_string(), "https://last.example".to_string()), ("BBBBbbbb".into(), "https://b.example".into())];
            assert_eq!(links(&file), want, "{heading}");
            // saved without a change, both lines stay
            assert!(write(&file, &read(&file).unwrap()).unwrap().contains(&section[section.find(heading).unwrap()..]));
        }
    }

    // spec: DRAW-008
    #[test]
    fn draw_008_a_hostile_link_cannot_leave_its_line() {
        let file = linked_file(&RECTS, SECTION);
        let hostile = ["x\n## Drawing\n```json\n{}\n```", "x\r\n## Embedded Files", "x\u{2028}y", "x\n\nBBBBbbbb: https://evil.example", "x ^BBBBbbbb", "^BBBBbbbb", "   "];
        for link in hostile {
            let mut scene = read(&file).unwrap();
            set_link(&mut scene, "AAAAaaaa", Some(link));
            let out = write(&file, &scene).unwrap();
            assert!(out.contains("## Element Links\nsome other line\n\nBBBBbbbb:   [[B]]  \n\n"), "{link:?}: {out}");
            assert_eq!(out.matches("\n## Drawing\n").count(), 1, "{link:?}");
            assert!(!out.contains("\nBBBBbbbb: https://evil.example"), "{link:?}");
            // the drawing data still has it
            let back = read(&out).unwrap();
            assert_eq!(back.elements[0].extra["link"], link, "{link:?}");
            assert_eq!(back.elements[1].extra["link"], "[[B]]  ");
        }
        // a heading in a link stays text
        let mut scene = read(&file).unwrap();
        set_link(&mut scene, "AAAAaaaa", Some("# Element Links"));
        let out = write(&file, &scene).unwrap();
        assert_eq!(links(&out)[0].1, "# Element Links");
        assert_eq!(write(&out, &read(&out).unwrap()).unwrap(), out);
    }

    // spec: DRAW-008
    #[test]
    fn draw_008_a_saved_drawing_reads_back_with_the_links_of_the_scene() {
        let new = ["https://new.example", "x\n## Drawing", "  spaced", "x ^BBBBbbbb", "# Drawing", "## Drawing", "# Element Links", "## Text Elements", "```json"];
        for heading in ["## Element Links", "# Element Links"] {
            let section = SECTION.replace("## Element Links", heading);
            let below = linked_file(&RECTS, &section);
            // the plugin reads the section only below the text elements
            let above = below.replace(&format!("## Text Elements\n{section}"), &format!("{section}## Text Elements\n"));
            for file in [above.clone(), below, linked_file(&RECTS, "")] {
                for link in new {
                    let mut scene = read(&file).unwrap();
                    set_link(&mut scene, "AAAAaaaa", Some(link));
                    set_link(&mut scene, "CCCCcccc", None);
                    set_link(&mut scene, "DDDDdddd", Some(link));
                    let value = serde_json::to_value(&scene).unwrap();
                    let want: Vec<(String, String)> = element_links(&value).into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
                    let out = write(&file, &scene).unwrap();
                    assert_eq!(links(&out), want, "{link:?}: {out}");
                    assert_eq!(write(&out, &read(&out).unwrap()).unwrap(), out, "{link:?}");
                    assert!(file != above || out.contains(&format!("{section}## Text Elements\n")), "{link:?}: {out}");
                }
            }
        }
    }

    /// A drawing as Shale saves it, with these two texts and, with `links`, a link and its section.
    fn texts_file(first: &str, second: &str, links: bool, compressed: bool) -> String {
        let text = |id: &str, t: &str| serde_json::json!({"id": id, "type": "text", "x": 0, "y": 0, "width": 10, "height": 10, "text": t, "rawText": t, "originalText": t});
        let link = links.then_some("https://real.example");
        let rect = serde_json::json!({"id": "RECTaaaa", "type": "rectangle", "x": 0, "y": 0, "width": 10, "height": 10, "link": link});
        let scene: Scene = serde_json::from_value(serde_json::json!({"type": "excalidraw", "version": 2, "elements": [text("TEXTaaaa", first), text("TEXTbbbb", second), rect]})).unwrap();
        let section = if links { "## Element Links\nRECTaaaa: https://real.example\n\n" } else { "" };
        let fence = if compressed { "compressed-json" } else { "json" };
        write(&format!("# Excalidraw Data\n\n## Text Elements\n{section}%%\n## Drawing\n```{fence}\n```\n%%"), &scene).unwrap()
    }

    fn texts(file: &str) -> Vec<String> {
        read(file).unwrap().elements.iter().filter(|e| e.kind == "text").map(|e| e.text.clone().unwrap_or_default()).collect()
    }

    const HAZARDS: [&str; 14] = [
        "## Element Links",
        "# Element Links",
        "## Embedded Files",
        "# Embedded Files",
        "## Drawing",
        "# Drawing",
        "%%",
        "## Text Elements",
        "word ^12345678",
        "word ^12345678\n",
        "```json",
        "## Drawing\n```json\n{}\n```",
        "## Drawing\n```json\n{}\n```\n%%",
        "## Element Links\nRECTaaaa: https://fake.example",
    ];

    // spec: DRAW-035
    #[test]
    fn draw_035_a_text_holding_a_heading_line_is_saved_whole() {
        let all = HAZARDS.join("\n");
        for hazard in HAZARDS.iter().copied().chain([all.as_str()]) {
            let text = format!("a\n{hazard}\nb");
            for (first, second) in [(text.as_str(), "tail"), ("head", text.as_str())] {
                for (links, compressed) in [(false, false), (true, false), (true, true)] {
                    let file = texts_file(first, second, links, compressed);
                    assert_eq!(texts(&file), [first, second], "{hazard:?} {links}: {file}");
                    let again = write(&file, &read(&file).unwrap()).unwrap();
                    assert_eq!(again, file, "{hazard:?} {links}");
                    let want = links.then(|| ("RECTaaaa".to_string(), "https://real.example".to_string()));
                    assert_eq!(self::links(&again), Vec::from_iter(want), "{hazard:?}: {file}");
                    // changing the texts leaves nothing of the old ones
                    let mut scene = read(&file).unwrap();
                    for e in scene.elements.iter_mut().filter(|e| e.kind == "text") {
                        set_text(e, "new");
                    }
                    let out = write(&file, &scene).unwrap();
                    assert_eq!(head_of(&out).matches("new ^").count(), 2, "{hazard:?}: {out}");
                    assert!(!head_of(&out).contains("\nb ^") && !head_of(&out).contains("\na\n"), "{hazard:?}: {out}");
                }
            }
        }
    }

    // spec: DRAW-035
    #[test]
    fn draw_035_a_text_edited_in_the_file_still_wins_with_a_heading_in_it() {
        for hazard in ["## Element Links", "## Embedded Files"] {
            let file = texts_file(&format!("a\n{hazard}\nb"), "tail", true, false);
            // only the section, not the data (there the line break is written as `\n`)
            let edited = file.replacen(&format!("a\n{hazard}\nb ^"), &format!("edited\n{hazard}\nb ^"), 1);
            assert_eq!(texts(&edited), [format!("edited\n{hazard}\nb"), "tail".to_string()], "{edited}");
            assert_eq!(links(&edited).len(), 1);
            // an edited text that starts with a heading ends the section: the data's texts
            // count, and what stands in the file stays there
            let edited = file.replacen(&format!("a\n{hazard}\nb ^"), &format!("{hazard}\nb ^"), 1);
            assert_eq!(texts(&edited), [format!("a\n{hazard}\nb"), "tail".to_string()], "{edited}");
            let out = write(&edited, &read(&edited).unwrap()).unwrap();
            let kept = &edited[text_elements_start(&edited).unwrap()..edited.find("%%\n## Drawing").unwrap()];
            assert!(out.contains(kept), "{out}");
        }
    }

    // spec: DRAW-035
    #[test]
    fn draw_035_leftovers_of_an_earlier_save_stay_and_do_not_grow_or_win() {
        for (hazard, links) in [("## Element Links", false), ("## Element Links", true), ("## Embedded Files", true)] {
            let first = format!("a\n{hazard}\nb");
            let good = texts_file(&first, "tail", links, false);
            // Shale up to 0.9.0 took the line in the text for the end of the section, so each
            // save left what followed it behind once more
            let from = good.find(&format!("{hazard}\nb ^")).unwrap();
            let to = good.find("%%\n## Drawing").unwrap();
            let rest = &good[from..to];
            let stale = format!("{}{rest}{rest}{}", &good[..to], &good[to..]);
            assert_eq!(texts(&stale), [first.as_str(), "tail"], "{stale}");
            assert_eq!(write(&stale, &read(&stale).unwrap()).unwrap(), stale);
            let mut scene = read(&stale).unwrap();
            set_text(&mut scene.elements[1], "new tail");
            let out = write(&stale, &scene).unwrap();
            assert_eq!(texts(&out), [first.as_str(), "new tail"], "{out}");
            assert_eq!(out.matches("tail ^TEXTbbbb").count(), stale.matches("tail ^TEXTbbbb").count(), "the leftovers stay as they are: {out}");
            assert_eq!(self::links(&out).len(), usize::from(links), "{out}");
        }
    }

    // spec: DRAW-035
    #[test]
    fn draw_035_a_text_is_not_an_embedded_file() {
        let fake = "a\n## Embedded Files\nf2: [[@Pics/fake.png]]\nb";
        let file = texts_file(fake, "tail", false, false).replace("%%\n## Drawing", "## Embedded Files\nf1: [[@Pics/real.png]]\n\n%%\n## Drawing");
        assert_eq!(read(&file).unwrap().embedded, [("f1".to_string(), "@Pics/real.png".to_string())], "{file}");
        let done = [("@Pics/fake.png".to_string(), std::path::PathBuf::from("copies").join("fake.png")), ("@Pics/real.png".to_string(), std::path::PathBuf::from("copies").join("real.png"))];
        let out = crate::drawing::pictures::relink_embedded(&file, &done).unwrap();
        assert_eq!(texts(&out), [fake, "tail"], "{out}");
        assert!(out.contains("f2: [[@Pics/fake.png]]\nb ^TEXTaaaa") && !out.contains("f1: [[@Pics/real.png]]"), "{out}");
    }

    /// `texts_file` of a text with a heading line and `second`, and the same file as Shale up to
    /// 0.9.0 left it after two saves: the rest of the texts twice more behind the section.
    fn with_leftovers(first: &str, second: &str, links: bool) -> (String, String) {
        let good = texts_file(first, second, links, false);
        let from = good.find("## Element Links\nb").unwrap();
        let section = |f: &str| f.find("## Element Links\nRECTaaaa").filter(|_| links).or_else(|| f.find("%%\n## Drawing")).unwrap();
        let to = section(&good);
        let rest = good[from..to].to_string();
        (format!("{}{rest}{rest}{}", &good[..to], &good[to..]), rest)
    }

    // spec: DRAW-035
    #[test]
    fn draw_035_a_text_edited_in_the_file_wins_over_a_leftover() {
        let first = "a\n## Element Links\nb";
        for second in ["tail", first] {
            let (stale, rest) = with_leftovers(first, second, false);
            let line = format!("{second} ^TEXTbbbb");
            let edited = stale.replacen(&line, "edited ^TEXTbbbb", 1);
            assert_eq!(texts(&edited), [first, "edited"], "{edited}");
            let out = write(&edited, &read(&edited).unwrap()).unwrap();
            assert_eq!(write(&out, &read(&out).unwrap()).unwrap(), out, "a second save changes nothing");
            assert!(out.contains(&format!("{rest}{rest}")), "the leftovers stay byte for byte: {out}");
        }
    }

    // spec: DRAW-035
    #[test]
    fn draw_035_a_deleted_text_does_not_take_a_leftover_with_it() {
        let first = "a\n## Element Links\nb";
        let (stale, rest) = with_leftovers(first, "tail", false);
        for remove in [false, true] {
            let mut scene = read(&stale).unwrap();
            if remove {
                scene.elements.retain(|e| e.id != "TEXTbbbb");
            } else {
                scene.elements.iter_mut().find(|e| e.id == "TEXTbbbb").unwrap().is_deleted = true;
            }
            let out = write(&stale, &scene).unwrap();
            assert!(out.contains(&format!("{rest}{rest}")), "{remove}: {out}");
            assert_eq!(write(&out, &read(&out).unwrap()).unwrap(), out, "{remove}");
        }
    }

    // spec: DRAW-035, DRAW-008
    #[test]
    fn draw_035_the_sections_behind_a_leftover_stay_and_get_the_link() {
        let first = "a\n## Element Links\nb";
        let (stale, rest) = with_leftovers(first, "tail", true);
        let pictures = "## Embedded Files\nf1: [[@Pics/real.png]]\n\n";
        let stale = stale.replace("%%\n## Drawing", &format!("{pictures}%%\n## Drawing"));
        let edited = stale.replacen("tail ^TEXTbbbb", "edited ^TEXTbbbb", 1);
        let mut scene = read(&edited).unwrap();
        set_link(&mut scene, "RECTaaaa", Some("https://new.example"));
        let out = write(&edited, &scene).unwrap();
        assert_eq!(texts(&out), [first, "edited"], "{out}");
        assert_eq!(links(&out), [("RECTaaaa".to_string(), "https://new.example".to_string())], "{out}");
        assert!(out.contains("## Element Links\nRECTaaaa: https://new.example\n") && out.contains(pictures), "{out}");
        assert!(out.contains(&format!("{rest}{rest}")), "{out}");
        assert_eq!(read(&out).unwrap().embedded, [("f1".to_string(), "@Pics/real.png".to_string())]);
    }

    // spec: DRAW-035
    #[test]
    fn draw_035_notes_below_the_data_do_not_make_a_text_the_drawing() {
        let block = "## Drawing\n```json\n{}\n```\n%%";
        let first = format!("a\n{block}\nb");
        let file = texts_file(&first, "tail", false, false);
        let noted = format!("{}my notes ^abcd1234\n", file.strip_suffix("%%").unwrap());
        for noted in [noted.clone(), format!("{noted}\n{block}\n")] {
            assert_eq!(texts(&noted), [first.as_str(), "tail"], "{noted}");
            assert_eq!(write(&noted, &read(&noted).unwrap()).unwrap(), noted);
        }
    }
}
