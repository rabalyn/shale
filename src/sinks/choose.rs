//! The plan of a push from the vault (EXT-134): the host chooses with its own publishing rules and hands the helper the result, so the add-on
//! never sees a note that is not chosen and never opens a vault file. The notes are the ones the rules choose (the note property of the
//! sink wins, XWIKI-001); a file only when a chosen note embeds or links it and it may leave the vault (SITE-003 to SITE-005, SITE-096); a
//! diagram is drawn by the host and offered as a `render` entry beside its note.

use super::plan::{memory_entry, Content, HashCache, Plan, PlanEntry};
use super::settings::SinkSettings;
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

/// The fenced code blocks of a note, as language and source, in order: a line of three or more backticks or tildes opens one (the first word of
/// the line after them is the language) and a line of the same fence closes it; one that never closes ends with the note.
pub fn fences(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut open: Option<(char, usize, String, Vec<&str>)> = None;
    for line in text.lines() {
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

/// Works out the plan of sink `decl` for `vault` with its settings. Reads the vault and its files, never writes (SITE-059). `render` draws the
/// blocks of [`DRAWN`]; `cache` remembers hashes by size and modified time.
pub fn build(vault: &Vault, vault_settings: &VaultSettings, sink: &SinkSettings, decl: &SinkDecl, render: Render, cache: &mut HashCache) -> Result<Built, String> {
    let rules = if decl.choose == SinkChoose::All {
        if !sink.all_confirmed {
            return Err("this sink sends every note of the vault: say yes to that in Settings → Publishing first".into());
        }
        whole_vault()
    } else {
        sink.rules.clone()
    };
    let chosen = choice::choice_by(vault, vault_settings, &rules, decl.note_property.as_deref().unwrap_or(""));
    let mut built = Built { chosen: chosen.chosen.len(), held_back: chosen.held_back.len(), ..Built::default() };
    let (notes, file_kind) = (wants(decl, &SinkRead::Notes), wants(decl, &SinkRead::Files));
    let mut items: Vec<PlanEntry> = Vec::new();
    let mut files_seen: HashSet<&Path> = HashSet::new();
    for rel in &chosen.chosen {
        let key = rel_to_string(rel);
        let Some(note) = vault.notes.get(rel) else { continue };
        if notes {
            match cache.hash(&vault.abs(rel)) {
                Ok((size, sha256)) => {
                    let title = rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    items.push(PlanEntry { entry: SinkEntry { key: key.clone(), kind: EntryKind::Note, size, sha256, title, block: None, source_sha256: None, format: None }, content: Content::File(vault.abs(rel)) });
                }
                Err(why) => built.warnings.push(format!("{key} is not sent: {why}")),
            }
            let mut count: Vec<(String, u32)> = Vec::new();
            for (language, source) in fences(&note.text) {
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
                        let entry = SinkEntry {
                            key: key.clone(),
                            kind: EntryKind::Render,
                            size: 0,
                            sha256: String::new(),
                            title: format!("{language} {n}"),
                            block: Some(n),
                            source_sha256: Some(crate::digest::sha256_hex(source.as_bytes())),
                            format: Some(format.to_string()),
                        };
                        items.push(memory_entry(entry, bytes));
                    }
                    None => built.warnings.push(format!("{key}: the {language} block {n} cannot be drawn and stays as its source")),
                }
            }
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
    Ok(built)
}
