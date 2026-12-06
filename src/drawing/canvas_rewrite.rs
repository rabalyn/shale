//! The one write Shale makes to a canvas (DRAW-017, EDIT-190): when a note is renamed or moved,
//! the `file` of the file nodes and the `[[links]]` in the `text` of the text nodes and the `label` of group nodes and edges that pointed
//! at it follow. The file is changed **as text**: only the JSON string values that change are
//! replaced, so the layout, the key order, the numbers, the escapes of every other value and the
//! unknown keys stay byte for byte as Obsidian wrote them.

use serde_json::Value;

/// How deep the scanner follows arrays and objects (the JSON parser stops at 128 before that).
const MAX_DEPTH: usize = 200;

/// What to do with the value of a node's string member: the new value, or `None` to leave it.
type Edit<'a> = &'a dyn Fn(&str) -> Option<String>;

/// One member of a JSON object: its key (decoded) and where its value is (byte range).
struct Member {
    key: String,
    start: usize,
    end: usize,
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    i
}

/// The end of the string literal that starts at `i` (a `"`).
fn skip_string(b: &[u8], i: usize) -> Result<usize, String> {
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'"' => return Ok(j + 1),
            _ => j += 1,
        }
    }
    Err("the canvas holds an unfinished string".into())
}

/// The end of the value that starts at `i`.
fn skip_value(b: &[u8], i: usize, depth: usize) -> Result<usize, String> {
    if depth > MAX_DEPTH {
        return Err("the canvas is nested too deeply".into());
    }
    match b.get(i) {
        Some(b'"') => skip_string(b, i),
        Some(b'{') => Ok(members(b, i, depth + 1)?.1),
        Some(b'[') => Ok(elements(b, i, depth + 1)?.1),
        Some(_) => {
            let mut j = i;
            while j < b.len() && !matches!(b[j], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') {
                j += 1;
            }
            Ok(j)
        }
        None => Err("the canvas ends early".into()),
    }
}

/// The members of the object that starts at `i`, and where it ends.
fn members(b: &[u8], i: usize, depth: usize) -> Result<(Vec<Member>, usize), String> {
    let mut out = Vec::new();
    let mut j = skip_ws(b, i + 1);
    if b.get(j) == Some(&b'}') {
        return Ok((out, j + 1));
    }
    loop {
        if b.get(j) != Some(&b'"') {
            return Err("the canvas holds an object that is not valid JSON".into());
        }
        let key_end = skip_string(b, j)?;
        let key = serde_json::from_slice::<String>(&b[j..key_end]).map_err(|e| e.to_string())?;
        j = skip_ws(b, key_end);
        if b.get(j) != Some(&b':') {
            return Err("the canvas holds an object that is not valid JSON".into());
        }
        let start = skip_ws(b, j + 1);
        let end = skip_value(b, start, depth)?;
        out.push(Member { key, start, end });
        j = skip_ws(b, end);
        match b.get(j) {
            Some(b',') => j = skip_ws(b, j + 1),
            Some(b'}') => return Ok((out, j + 1)),
            _ => return Err("the canvas holds an object that is not valid JSON".into()),
        }
    }
}

/// The value ranges of the array that starts at `i`, and where it ends.
fn elements(b: &[u8], i: usize, depth: usize) -> Result<(Vec<(usize, usize)>, usize), String> {
    let mut out = Vec::new();
    let mut j = skip_ws(b, i + 1);
    if b.get(j) == Some(&b']') {
        return Ok((out, j + 1));
    }
    loop {
        let end = skip_value(b, j, depth)?;
        out.push((j, end));
        j = skip_ws(b, end);
        match b.get(j) {
            Some(b',') => j = skip_ws(b, j + 1),
            Some(b']') => return Ok((out, j + 1)),
            _ => return Err("the canvas holds an array that is not valid JSON".into()),
        }
    }
}

/// The string value of the last member named `key` (the one a JSON parser keeps), with its range.
fn string_member(text: &str, members: &[Member], key: &str) -> Option<(usize, usize, String)> {
    let m = members.iter().rev().find(|m| m.key == key)?;
    if text.as_bytes().get(m.start) != Some(&b'"') {
        return None;
    }
    let value = serde_json::from_str::<String>(&text[m.start..m.end]).ok()?;
    Some((m.start, m.end, value))
}

/// The new value of the string member `key` of `node`, with its range, when `edit` changes it.
fn changed(text: &str, node: &[Member], key: &str, edit: Edit) -> Option<(usize, usize, String)> {
    let (s, e, old) = string_member(text, node, key)?;
    edit(&old).filter(|n| *n != old).map(|n| (s, e, n))
}

/// The starts of the object elements of the array member `key` of the root members `top`.
fn array_starts(b: &[u8], top: &[Member], key: &str) -> Result<Vec<usize>, String> {
    match top.iter().rev().find(|m| m.key == key) {
        Some(m) if b.get(m.start) == Some(&b'[') => Ok(elements(b, m.start, 1)?.0.into_iter().map(|(s, _)| s).filter(|s| b.get(*s) == Some(&b'{')).collect()),
        _ => Ok(Vec::new()),
    }
}

/// The canvas `text` with the changed strings replaced in place: `file_edit` gets the `file` of
/// each file node, `text_edit` the `text` of each text node and the `label` of each group node
/// and each edge (#821); each returns the new value, or `None` / the same value to leave it.
/// `Ok(None)` when nothing changed. An error when `text` is not a JSON object (nothing is
/// rewritten then).
pub fn rewrite_links(text: &str, file_edit: Edit, text_edit: &dyn Fn(&str) -> String) -> Result<Option<String>, String> {
    serde_json::from_str::<Value>(text).map_err(|e| format!("the canvas is not valid JSON: {e}"))?;
    let b = text.as_bytes();
    let root = skip_ws(b, 0);
    if b.get(root) != Some(&b'{') {
        return Err("the canvas is not a JSON object".into());
    }
    let (top, _) = members(b, root, 0)?;
    let link_edit: Edit = &|t: &str| Some(text_edit(t));
    let mut found: Vec<(usize, usize, String)> = Vec::new();
    for start in array_starts(b, &top, "nodes")? {
        let (node, _) = members(b, start, 2)?;
        let Some((_, _, kind)) = string_member(text, &node, "type") else { continue };
        let edit = match kind.as_str() {
            "file" => changed(text, &node, "file", file_edit),
            "text" => changed(text, &node, "text", link_edit),
            "group" => changed(text, &node, "label", link_edit),
            _ => None,
        };
        found.extend(edit);
    }
    for start in array_starts(b, &top, "edges")? {
        found.extend(changed(text, &members(b, start, 2)?.0, "label", link_edit));
    }
    // in file order (the edges may come before the nodes), so the replacements go from the back
    found.sort_by_key(|(s, ..)| *s);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for (s, e, new) in found {
        edits.push((s, e, serde_json::to_string(&new).map_err(|e| e.to_string())?));
    }
    if edits.is_empty() {
        return Ok(None);
    }
    let mut out = text.to_string();
    for (s, e, new) in edits.into_iter().rev() {
        out.replace_range(s..e, &new);
    }
    // never write what would not read back
    serde_json::from_str::<Value>(&out).map_err(|e| format!("the rewritten canvas is not valid JSON: {e}"))?;
    Ok(Some(out))
}
