//! The template file (TPL-001, TPL-002, TPL-063): a Markdown note in `templates/notes/` whose own
//! `template:` block of the front matter is taken out, the limits it is read with, and the list of
//! templates a vault has with the problems of those it cannot use. Text of a stranger's vault: nothing
//! here fails on bad input, it names the file and says why.

use crate::markdown::{yaml_flow_items, yaml_scalar};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

/// The folder of the vault's own templates, with `/` (beside `templates/tex/`).
pub const NOTES_DIR: &str = crate::vault::TEMPLATE_FOLDERS[0];
/// The folders below `templates/notes/` that say the kind of their templates (TPL-002).
pub const NEW_NOTES_DIR: &str = "New notes";
pub const DROP_IN_DIR: &str = "Drop-in";
pub const CAPTURE_DIR: &str = "Capture";
/// The most a template file may be: the limit of an add-on's template (EXT-127, TPL-063).
pub const MAX_BYTES: usize = 256 * 1024;
/// The most templates one vault is read for, and the deepest folder: a vault from a stranger.
const MAX_FILES: usize = 500;
const MAX_DEPTH: usize = 6;

/// What a template is for (TPL-002).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NewNote,
    Insert,
    Capture,
}

impl Kind {
    fn parse(word: &str) -> Option<Kind> {
        match word.trim() {
            "new-note" => Some(Kind::NewNote),
            "insert" => Some(Kind::Insert),
            "capture" => Some(Kind::Capture),
            _ => None,
        }
    }

    /// The kind of a template that says none (TPL-002): the nearest folder of its id named `Drop-in` or `Capture` (in any case) says it,
    /// else it makes a new note.
    fn of_folder(id: &str) -> Kind {
        id.split('/').rev().skip(1).find_map(|f| [(DROP_IN_DIR, Kind::Insert), (CAPTURE_DIR, Kind::Capture)].into_iter().find(|(name, _)| f.eq_ignore_ascii_case(name))).map_or(Kind::NewNote, |(_, kind)| kind)
    }
}

/// A template, read: the text that is expanded has no `template:` block (TPL-002).
#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    /// the path below `templates/notes/` without `.md`, with `/`; for a shipped one `<addon-id>/<id>` (TPL-040)
    pub id: String,
    /// the menu text: `name`, else the file name without `.md`
    pub name: String,
    pub kinds: Vec<Kind>,
    /// the capture key (TPL-031)
    pub key: Option<String>,
    /// the default folder of a new note, vault-relative with `/`
    pub folder: Option<String>,
    /// the file name pattern, `{{title}}` when the template has none
    pub filename: String,
    /// does the template set its own `filename`? Then that is the whole file name, without the vault's date prefix (TPL-090)
    pub own_filename: bool,
    /// the target of a capture (TPL-032), the keys of its `capture:` block
    pub capture: BTreeMap<String, String>,
    /// `template-origin`: the shipped template this is the person's copy of (TPL-022)
    pub origin: Option<String>,
    /// `template-base`: the SHA-256 of that shipped original when the copy was made
    pub base: Option<String>,
    /// the front matter without the keys of the template and the body: what is expanded
    pub text: String,
    /// what in the `template:` block was ignored (an unknown key, a kind that does not exist)
    pub warnings: Vec<String>,
}

impl Template {
    /// Is it a drop-in (TPL-103): inserted into the open note, not captured?
    pub fn is_drop_in(&self) -> bool {
        self.kinds.contains(&Kind::Insert) && !self.kinds.contains(&Kind::Capture)
    }

    /// Read the template `id` from its file's text. An error is the reason it cannot be used.
    pub fn parse(id: &str, text: &str) -> Result<Template, String> {
        if text.len() > MAX_BYTES {
            return Err(format!("it is larger than {} KB", MAX_BYTES / 1024));
        }
        if text.contains('\0') {
            return Err("it contains a NUL character".into());
        }
        let fence = crate::markdown::front_matter_lines(text);
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        if fence == 0 && lines.first().is_some_and(|l| l.trim() == "---") {
            return Err("its front matter is never closed with a --- line".into());
        }
        let (front, body) = lines.split_at(fence.min(lines.len()));
        let inner: &[&str] = if front.len() >= 2 { &front[1..front.len() - 1] } else { &[] };
        let mut kept: Vec<&str> = Vec::new();
        let mut block: Vec<&str> = Vec::new();
        let (mut origin, mut base) = (None, None);
        let mut in_block = false;
        for l in inner {
            let top_key = if l.starts_with(char::is_whitespace) || l.trim().is_empty() { None } else { l.split_once(':').map(|(k, _)| k.trim_end()) };
            let value = || l.split_once(':').map(|(_, v)| yaml_scalar(v)).filter(|v| !v.is_empty());
            match top_key {
                Some("template") => {
                    in_block = true;
                    block.push(l);
                }
                Some(k) => {
                    in_block = false;
                    match k {
                        "template-origin" => origin = value(),
                        "template-base" => base = value(),
                        _ => kept.push(l),
                    }
                }
                None if in_block => block.push(l),
                None => kept.push(l),
            }
        }
        let meta = parse_block(&block)?;
        let mut out = String::new();
        if kept.iter().any(|l| !l.trim().is_empty()) {
            out.push_str(front[0]);
            kept.iter().for_each(|l| out.push_str(l));
            out.push_str(front[front.len() - 1]);
        }
        body.iter().for_each(|l| out.push_str(l));
        let stem = id.rsplit('/').next().unwrap_or(id).to_string();
        let mut t = Template {
            id: id.to_string(),
            name: meta.name.filter(|n| !n.trim().is_empty()).unwrap_or(stem),
            kinds: if meta.kinds.is_empty() { vec![Kind::of_folder(id)] } else { meta.kinds },
            key: meta.key,
            folder: meta.folder,
            own_filename: meta.filename.is_some(),
            filename: meta.filename.unwrap_or_else(|| "{{title}}".into()),
            capture: meta.capture,
            origin,
            base,
            text: out,
            warnings: meta.warnings,
        };
        // what a capture (TPL-031, TPL-032) will need: a key of letters and digits, and a target that exists
        if let Some(k) = t.key.as_ref().filter(|k| !k.chars().all(char::is_alphanumeric)) {
            t.warnings.push(format!("the key “{k}” is not made of letters and digits"));
        }
        if let Some(target) = t.capture.get("target").filter(|v| !matches!(v.as_str(), "new-note" | "heading" | "journal")) {
            t.warnings.push(format!("the capture target “{target}” is not known (new-note, heading or journal)"));
        }
        Ok(t)
    }
}

#[derive(Default)]
struct Block {
    name: Option<String>,
    kinds: Vec<Kind>,
    key: Option<String>,
    folder: Option<String>,
    filename: Option<String>,
    capture: BTreeMap<String, String>,
    warnings: Vec<String>,
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start().len()
}

/// The lines of the `template:` block (its first line included): `key: value` pairs, a list of
/// `- item` lines or a flow list for `kind`, and one more level for `capture`.
fn parse_block(lines: &[&str]) -> Result<Block, String> {
    let mut b = Block::default();
    let rows: Vec<&str> = lines.iter().skip(1).copied().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).collect();
    let top = rows.first().map_or(0, |l| indent(l));
    let mut current: Option<String> = None;
    let mut items: Vec<String> = Vec::new();
    for l in rows {
        let t = l.trim();
        if indent(l) > top || (current.is_some() && t.starts_with("- ")) {
            // a deeper line: an item of the list above, or a key of the `capture:` mapping
            match (current.as_deref(), t.strip_prefix("- ")) {
                (Some("kind"), Some(item)) => items.push(yaml_scalar(item)),
                (Some("capture"), None) => match t.split_once(':') {
                    Some((k, v)) => {
                        b.capture.insert(k.trim().to_string(), yaml_scalar(v));
                    }
                    None => return Err(format!("the line “{t}” of its template: block is not “key: value”")),
                },
                _ => b.warnings.push(format!("the line “{t}” of its template: block is not used")),
            }
            continue;
        }
        flush_list(&mut b, current.take(), &mut items);
        let Some((k, v)) = t.split_once(':') else { return Err(format!("the line “{t}” of its template: block is not “key: value”")) };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "name" => b.name = Some(yaml_scalar(v)),
            "key" => b.key = Some(yaml_scalar(v)).filter(|s| !s.is_empty()),
            "folder" => b.folder = Some(yaml_scalar(v)).filter(|s| !s.is_empty()),
            "filename" => b.filename = Some(yaml_scalar(v)).filter(|s| !s.is_empty()),
            "kind" if !v.is_empty() => {
                let listed = v.strip_prefix('[').and_then(|r| r.strip_suffix(']'));
                let mut words: Vec<String> = listed.map_or_else(|| vec![yaml_scalar(v)], |inner| yaml_flow_items(inner).into_iter().map(yaml_scalar).collect());
                set_kinds(&mut b, &mut words);
            }
            "capture" if v.starts_with('{') => {
                for pair in yaml_flow_items(v.trim_start_matches('{').trim_end_matches('}')) {
                    if let Some((ck, cv)) = pair.split_once(':') {
                        b.capture.insert(ck.trim().to_string(), yaml_scalar(cv));
                    }
                }
            }
            "kind" | "capture" => current = Some(k.to_string()),
            _ => b.warnings.push(format!("the key “{k}” of its template: block is not known and is ignored")),
        }
    }
    flush_list(&mut b, current.take(), &mut items);
    Ok(b)
}

/// The items of a block list that ended: the kinds of `kind:`.
fn flush_list(b: &mut Block, key: Option<String>, items: &mut Vec<String>) {
    if key.as_deref() == Some("kind") {
        set_kinds(b, items);
    }
    items.clear();
}

fn set_kinds(b: &mut Block, words: &mut Vec<String>) {
    for w in words.drain(..) {
        match Kind::parse(&w) {
            Some(k) if !b.kinds.contains(&k) => b.kinds.push(k),
            Some(_) => {}
            None => b.warnings.push(format!("the kind “{w}” is not known (new-note, insert or capture) and is ignored")),
        }
    }
}

/// A template file that is not used, or used with something ignored: the list of the Settings page (TPL-001, TPL-002).
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// the template's id (its path below `templates/notes/`)
    pub id: String,
    pub reason: String,
    /// the template is offered anyway (something in it was ignored)
    pub usable: bool,
}

/// What a vault has: its templates in path order, and what is wrong with some files.
#[derive(Debug, Default)]
pub struct Found {
    pub templates: Vec<Template>,
    pub problems: Vec<Problem>,
}

/// The text of a file with the limits of untrusted text (TPL-063): at most 256 KB, UTF-8, no NUL.
pub fn read_limited(path: &Path) -> Result<String, String> {
    let file = crate::fsutil::open_read(path).map_err(|e| format!("it cannot be read: {e}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| format!("it cannot be read: {e}"))?;
    if bytes.len() > MAX_BYTES {
        return Err(format!("it is larger than {} KB", MAX_BYTES / 1024));
    }
    let mut text = String::from_utf8(bytes).map_err(|_| "it is not valid UTF-8".to_string())?;
    if text.contains('\0') {
        return Err("it contains a NUL character".into());
    }
    // a byte order mark in front of the template is no part of its text: a new note made of it would hold the mark in its middle (#1479)
    crate::vault::strip_mark(&mut text);
    Ok(text)
}

/// The templates of the vault at `root`: every `.md` file below `templates/notes/` (links are not followed, hidden names and
/// other extensions are not templates).
pub fn read_vault(root: &Path) -> Found {
    let mut found = Found::default();
    walk(&root.join(NOTES_DIR), "", 0, &mut found);
    found
}

fn walk(dir: &Path, prefix: &str, depth: usize, found: &mut Found) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = read.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else { continue };
        if name.starts_with('.') || meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if depth < MAX_DEPTH {
                walk(&e.path(), &format!("{prefix}{name}/"), depth + 1, found);
            }
            continue;
        }
        let Some(stem) = name.len().checked_sub(3).filter(|&i| name.is_char_boundary(i) && name[i..].eq_ignore_ascii_case(".md")).map(|i| &name[..i]) else { continue };
        let id = format!("{prefix}{stem}");
        if found.templates.len() + found.problems.iter().filter(|p| !p.usable).count() >= MAX_FILES {
            found.problems.push(Problem { id, reason: format!("more than {MAX_FILES} templates: this one is not read"), usable: false });
            return;
        }
        match read_limited(&e.path()).and_then(|text| Template::parse(&id, &text)) {
            Ok(t) => {
                found.problems.extend(t.warnings.iter().map(|w| Problem { id: id.clone(), reason: w.clone(), usable: true }));
                found.templates.push(t);
            }
            Err(reason) => found.problems.push(Problem { id, reason, usable: false }),
        }
    }
}
