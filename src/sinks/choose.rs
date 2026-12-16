//! The plan of a push from the vault (EXT-134): the host chooses with its own publishing rules and hands the helper the result, so the add-on
//! never sees a note that is not chosen and never opens a vault file. The notes are the ones the rules choose (the note property of the
//! sink wins, XWIKI-001); a file only when a chosen note embeds or links it and it may leave the vault (SITE-003 to SITE-005, SITE-096); a
//! diagram is drawn by the host and offered as a `render` entry beside its note.

use super::plan::{memory_entry, Content, HashCache, LeftOut, Plan, PlanEntry};
use super::settings::SinkSettings;
use super::{homes, outside};
use crate::publish_rules::{choice, files, rules};
use crate::vault::{rel_to_string, FileKind, Vault};
use crate::vault_state::{PublishSettings, VaultSettings};
use shale_source_protocol::{EntryKind, SinkChoose, SinkDecl, SinkEntry, SinkRead};
use std::collections::HashSet;
use std::path::Path;

/// What the host draws for a fenced block: the format (`svg` or `png`) and the bytes, or none when it cannot (the helper then writes the source).
pub type Render<'a> = &'a dyn Fn(&str, &str) -> Option<(&'static str, Vec<u8>)>;

/// The languages of the fenced blocks the host draws pictures of; the number of a block is its place among the blocks of its language.
pub const DRAWN: [&str; 1] = ["mermaid"];

/// The plan of a run and what is said of the choice.
#[derive(Debug, Default)]
pub struct Built {
    pub plan: Plan,
    /// How many notes the rules chose.
    pub chosen: usize,
    /// Private notes the rules would take but whose kind is not ticked (SITE-056).
    pub held_back: usize,
    /// Plain words about what was left out or written plainly, with the note it is in.
    pub warnings: Vec<String>,
}

/// The rules of a sink that wants the whole vault: every note, also the private kinds (the person said yes once, EXT-133).
fn whole_vault() -> PublishSettings {
    PublishSettings { all_notes: true, private_types: rules::PRIVATE_TYPES.iter().map(|t| rules::kind_of(t).to_string()).collect(), ..PublishSettings::default() }
}

/// A line without its block quote marks (`> `, also nested): a diagram in a callout is a fenced block of its lines (XWIKI-069).
fn unquote(line: &str) -> &str {
    let mut rest = line;
    while let Some(after) = rest.trim_start_matches(' ').strip_prefix('>') {
        rest = after.strip_prefix(' ').unwrap_or(after);
    }
    rest
}

/// The fenced code blocks of a note, as language and source, in order: a line of three or more backticks or tildes opens one (the first word of
/// the line after them is the language) and a line of the same fence closes it; one that never closes ends with the note.
pub fn fences(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut open: Option<(char, usize, String, Vec<&str>)> = None;
    for line in text.lines().map(unquote) {
        let t = line.trim_start_matches(' ');
        let fence = t.chars().next().filter(|c| *c == '`' || *c == '~').map(|c| (c, t.chars().take_while(|x| *x == c).count()));
        match (&mut open, fence) {
            (None, Some((c, n))) if n >= 3 && line.len() - t.len() <= 3 => {
                let lang = t[n..].split_whitespace().next().unwrap_or("").to_lowercase();
                open = Some((c, n, lang, Vec::new()));
            }
            (Some((c, n, _, _)), Some((fc, fnn))) if fc == *c && fnn >= *n && t[fnn..].trim().is_empty() => {
                if let Some((_, _, lang, body)) = open.take() {
                    out.push((lang, body.join("\n")));
                }
            }
            (Some((_, _, _, body)), _) => body.push(line),
            _ => {}
        }
    }
    if let Some((_, _, lang, body)) = open {
        out.push((lang, body.join("\n")));
    }
    out
}

fn wants(decl: &SinkDecl, kind: &SinkRead) -> bool {
    // a manifest that names nothing gets the notes
    if decl.reads.is_empty() {
        return *kind == SinkRead::Notes;
    }
    decl.reads.contains(kind)
}

/// The hash that stands for the picture of a diagram (MERM-025): of the renderer's version and the source, never of the bytes, which depend on the
/// fonts of the computer. A new Shale that draws differently has another version, so each diagram is sent once more. An empty version is the source alone.
fn source_hash(version: &str, source: &str) -> String {
    if version.is_empty() {
        return crate::digest::sha256_hex(source.as_bytes());
    }
    crate::digest::sha256_hex(format!("{version}\n{source}").as_bytes())
}

/// The pictures the host draws for the diagrams of a note: their `render` entries and the numbers that were drawn; one that cannot be drawn is
/// said in `warnings` and stays its source.
pub(super) fn renders_of(text: &str, key: &str, render: Render, render_version: &str, warnings: &mut Vec<String>) -> (Vec<PlanEntry>, HashSet<u32>) {
    let mut renders: Vec<PlanEntry> = Vec::new();
    let mut drawn: HashSet<u32> = HashSet::new();
    let mut count: Vec<(String, u32)> = Vec::new();
    for (language, source) in fences(text) {
        if !DRAWN.contains(&language.as_str()) {
            continue;
        }
        let n = match count.iter_mut().find(|(l, _)| *l == language) {
            Some((_, n)) => {
                *n += 1;
                *n
            }
            None => {
                count.push((language.clone(), 1));
                1
            }
        };
        match render(&language, &source) {
            Some((format, bytes)) => {
                drawn.insert(n);
                let entry = SinkEntry {
                    key: key.to_string(),
                    kind: EntryKind::Render,
                    size: 0,
                    sha256: String::new(),
                    title: format!("{language} {n}"),
                    block: Some(n),
                    source_sha256: Some(source_hash(render_version, &source)),
                    format: Some(format.to_string()),
                };
                renders.push(memory_entry(entry, bytes));
            }
            None => warnings.push(format!("{key}: the {language} block {n} cannot be drawn and stays as its source")),
        }
    }
    (renders, drawn)
}

/// What the function that makes the tree of a note (EXT-149) is told: the keys the tree may name, the diagrams the host drew and the page keys the sink reads.
pub struct DocInputs<'a> {
    pub notes: &'a HashSet<String>,
    pub files: &'a HashSet<String>,
    pub drawn: &'a HashSet<u32>,
    pub page_keys: &'a [String],
}

/// Makes the tree of one note as JSON and the warnings about what could not be mapped; it is a shell function (the readers it uses are features).
pub type MakeDoc<'a> = &'a dyn Fn(&Vault, &Path, &str, &DocInputs) -> (Vec<u8>, Vec<String>);

/// What a plan needs beside the render function for a sink that takes the document tree: the function that makes a tree, and the version of the
/// drawing the hash of a picture covers (MERM-025; empty: the source alone).
#[derive(Clone, Copy, Default)]
pub struct Docs<'a> {
    pub make: Option<MakeDoc<'a>>,
    pub render_version: &'a str,
}

/// The keys of the files that the notes `chosen` show and that may leave the vault (a link or an embed inside a comment is none: the vault's links skip comments).
fn files_shown(vault: &Vault, chosen: &[std::path::PathBuf]) -> HashSet<String> {
    let mut out = HashSet::new();
    for rel in chosen {
        for t in vault.notes.get(rel).map(|n| n.resolved.iter().flatten()).into_iter().flatten() {
            if vault.file(t).map(|f| f.kind) == Some(FileKind::Other) && files::file_allowed(t) && files::active_content(&vault.abs(t)).is_none() {
                out.insert(rel_to_string(t));
            }
        }
    }
    out
}

/// Works out the plan of sink `decl` for `vault` with its settings. Reads the vault and its files, never writes (SITE-059). `render` draws the
/// blocks of [`DRAWN`]; `cache` remembers hashes by size and modified time.
#[cfg(test)]
pub fn build(vault: &Vault, vault_settings: &VaultSettings, sink: &SinkSettings, decl: &SinkDecl, render: Render, cache: &mut HashCache) -> Result<Built, String> {
    build_with(vault, vault_settings, sink, decl, render, Docs::default(), cache)
}

/// [`build`], with `make_doc` for a sink whose notes are the document tree (`note_form = "blocks"`, EXT-149): the copy of a note is then the JSON of its
/// tree and its size and hash are those of that JSON, so the status follows what is sent.
pub fn build_with(vault: &Vault, vault_settings: &VaultSettings, sink: &SinkSettings, decl: &SinkDecl, render: Render, docs: Docs, cache: &mut HashCache) -> Result<Built, String> {
    let rules = if decl.choose == SinkChoose::All {
        if !sink.all_confirmed {
            return Err("this sink sends every note of the vault: say yes to that in Settings → Publishing first".into());
        }
        whole_vault()
    } else {
        sink.rules.clone()
    };
    let mut chosen = choice::choice_by(vault, vault_settings, &rules, decl.note_property.as_deref().unwrap_or(""));
    // a sink that says where its home folders are gets the notes of their union only (EXT-152); none, or an empty one, is the whole vault
    let homes = decl.home_keys.as_deref().map(|keys| homes::homes_of(keys, &sink.values));
    if let Some(homes) = &homes {
        chosen.chosen.retain(|r| homes::holds(homes, r));
        chosen.held_back.retain(|r| homes::holds(homes, r));
    }
    let mut built = Built { chosen: chosen.chosen.len(), held_back: chosen.held_back.len(), ..Built::default() };
    let (notes, file_kind) = (wants(decl, &SinkRead::Notes), wants(decl, &SinkRead::Files));
    let blocks_form = decl.note_form == shale_source_protocol::NoteForm::Blocks;
    let (make_doc, render_version) = (docs.make.filter(|_| blocks_form), docs.render_version);
    // a tree may name only what is in the plan: the keys of the chosen notes and of the files they show that may leave the vault
    let notes_all: HashSet<String> = chosen.chosen.iter().map(|r| rel_to_string(r)).collect();
    let files_all = if make_doc.is_some() && file_kind { files_shown(vault, &chosen.chosen) } else { HashSet::new() };
    let mut items: Vec<PlanEntry> = Vec::new();
    let mut refused: Vec<LeftOut> = Vec::new();
    let mut files_seen: HashSet<&Path> = HashSet::new();
    for rel in &chosen.chosen {
        let key = rel_to_string(rel);
        let Some(note) = vault.notes.get(rel) else { continue };
        if notes {
            // the text a sink may read: without the check line, the person's versions and the comments (OWN-020, EXT-159). A note with a marker that has no
            // partner, or a comment that never closes, is not sent in any form; the diagrams are drawn from this text, so a diagram in a comment is none
            let gated = if make_doc.is_some() { super::stripped::gate(&note.text) } else { super::stripped::gate_file(&note.text) };
            let gated = match gated {
                Ok(g) => g,
                Err(reason) => {
                    // in the plan's list of what is left out, so that a push of only this note says why, and the result says it once
                    refused.push(LeftOut { key, reason });
                    continue;
                }
            };
            let (renders, drawn) = renders_of(&gated.text, &key, render, render_version, &mut built.warnings);
            let title = rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let entry = SinkEntry { key: key.clone(), kind: EntryKind::Note, size: 0, sha256: String::new(), title, block: None, source_sha256: None, format: None };
            match make_doc {
                Some(make) => {
                    let (json, warnings) = make(vault, rel, &note.text, &DocInputs { notes: &notes_all, files: &files_all, drawn: &drawn, page_keys: &decl.page_keys });
                    built.warnings.extend(warnings.into_iter().map(|w| format!("{key}: {w}")));
                    items.push(memory_entry(entry, json));
                }
                // a note that holds a check line, a block of the person's or a comment is sent without them, and its hash is the hash of what is sent (OWN-020, EXT-159)
                None => {
                    let changed = gated.text != note.text;
                    if changed {
                        built.warnings.extend(super::stripped::words(gated.left).map(|w| format!("{key}: {w}")));
                        items.push(memory_entry(entry, gated.text.into_bytes()));
                    } else {
                        match cache.hash(&vault.abs(rel)) {
                            Ok((size, sha256)) => items.push(PlanEntry { entry: SinkEntry { size, sha256, ..entry }, content: Content::File(vault.abs(rel)) }),
                            Err(why) => built.warnings.push(format!("{key} is not sent: {why}")),
                        }
                    }
                }
            }
            items.extend(renders);
        }
        if file_kind {
            for target in note.resolved.iter().flatten() {
                if files_seen.contains(target.as_path()) || vault.file(target).map(|f| f.kind) != Some(FileKind::Other) || !files::file_allowed(target) {
                    continue;
                }
                files_seen.insert(target.as_path());
                let abs = vault.abs(target);
                if let Some(why) = files::active_content(&abs) {
                    built.warnings.push(format!("{} is not sent: {why}", rel_to_string(target)));
                    continue;
                }
                match cache.hash(&abs) {
                    Ok((size, sha256)) => {
                        let title = target.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        items.push(PlanEntry { entry: SinkEntry { key: rel_to_string(target), kind: EntryKind::File, size, sha256, title, block: None, source_sha256: None, format: None }, content: Content::File(abs) });
                    }
                    Err(why) => built.warnings.push(format!("{} is not sent: {why}", rel_to_string(target))),
                }
            }
        }
    }
    built.plan = Plan::build(items, &decl.limits)?;
    built.plan.left_out.extend(refused);
    // the notes with the sink's property that left the homes, by key and hash (EXT-156)
    if let (Some(homes), Some(property), true) = (&homes, decl.note_property.as_deref(), notes) {
        let ctx = outside::Ctx { vault, decl, render, render_version, make_doc, rules: &rules, vault_settings, notes: &notes_all, files: &files_all };
        (built.plan.outside, built.plan.outside_truncated) = outside::of(&ctx, homes, property, cache, &mut built.warnings);
    }
    // the files each chosen note shows, for a push of only some notes (EXT-151)
    if file_kind {
        for rel in &chosen.chosen {
            for target in vault.notes.get(rel).map(|n| n.resolved.iter().flatten()).into_iter().flatten() {
                built.plan.show(&rel_to_string(rel), &rel_to_string(target));
            }
        }
    }
    Ok(built)
}
