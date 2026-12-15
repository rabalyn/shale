//! A whole-note proposal written into the vault (EXT-057, OWN-001 to OWN-019, #1396): the note of the id is found again by what it says of itself (`source`, `source_id`)
//! anywhere below the add-on's folder of the account, so a note the person moved or renamed there is still the note and is updated where it is; a note that is gone is made
//! again; the text is read again under the one write of the vault (`edit_note`), merged by [`whole::merge`] (the rule of the person's own text), and the copy of the whole note,
//! when the rule asks for one, is written first. The caller holds the vault's lock.

use super::propose::{clean_tag, day_text};
use super::whole::{self, Foreign, Version};
use crate::addons::layout_note::find;
use crate::import::{self, Item, Options, Source};
use crate::vault::Vault;
use shale_source_protocol::VaultPropose;
use std::path::{Path, PathBuf};

/// What one write needs.
pub struct Job<'a> {
    pub root: &'a Path,
    /// The add-on's folder of the account, vault relative: where its notes are looked for.
    pub source: &'a Path,
    /// Where a new note goes (the dated folder, vault relative).
    pub notes: PathBuf,
    pub addons_folder: &'a str,
    pub extension: &'a str,
    pub p: &'a VaultPropose,
    pub utc: i64,
    /// The note the host wrote for this id in this session and the hash of the text it left in it.
    pub known: Option<(PathBuf, String)>,
}

/// The note below `source` that says it is the note of `id` of `extension`; a copy of a note is never it. The first by path when there are several.
fn find_note(root: &Path, source: &Path, extension: &str, id: &str) -> Option<PathBuf> {
    let mut all = vec![];
    find::notes_below(source, true, 0, &[], &mut all);
    all.into_iter()
        .filter(|p| !find::is_conflict_copy(p))
        .find(|p| find::read_front(p).is_some_and(|f| value_of(&f, "source").as_deref() == Some(extension) && value_of(&f, "source_id").as_deref() == Some(id)))
        .and_then(|p| p.strip_prefix(root).ok().map(Path::to_path_buf))
}

fn value_of(front: &[(String, Vec<String>)], key: &str) -> Option<String> {
    front.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.first().cloned())
}

/// Write the note: the vault path, whether it replaced a note that was there, and the hash of the text the host left (what the next proposal compares with).
pub fn write(vault: &mut Vault, job: Job) -> Result<(PathBuf, bool, String), String> {
    let Job { root, source, notes, addons_folder, extension, p, utc, known } = job;
    let tags: Vec<String> = p.tags.iter().map(|t| clean_tag(t)).filter(|t| !t.is_empty()).collect();
    let version = Version { extension, id: &p.id, title: &p.title, text: &p.text, tags: &tags };
    let front = import::front(&[("imported", day_text(crate::time::now())), ("source", import::yaml(extension)), ("source_id", import::yaml(&p.id))], &tags);
    // the person may have moved or renamed it: it is found by what it says; the person may have deleted it: then it is made again
    let held = known.as_ref().filter(|(rel, _)| root.join(rel).is_file()).cloned();
    let found = held.as_ref().map(|(rel, _)| rel.clone()).or_else(|| find_note(root, &root.join(source), extension, &p.id));
    if let Some(rel) = found {
        let note = root.join(&rel);
        let mine = held.map(|(_, h)| h);
        let (mut why, mut foreign) = (None, false);
        let changed = vault.edit_note(&rel, |old| {
            // the host kept the hash of what it left in it: nobody edited it since (OWN-017 b)
            let proven = mine.as_deref() == Some(crate::digest::sha256_hex(old.as_bytes()).as_str());
            match whole::merge(old, &version, proven) {
                Err(Foreign) => {
                    foreign = true;
                    None
                }
                Ok(made) => {
                    if made.copy {
                        if let Err(e) = crate::addons::layout_note::write::keep_copy(root, &note, old) {
                            why = Some(e);
                            return None;
                        }
                    }
                    Some(made.text)
                }
            }
        });
        if foreign {
            return Err(format!("{} was written by a newer Shale and is left as it is: update Shale", crate::vault::rel_to_string(&rel)));
        }
        if let Some(why) = why {
            return Err(why);
        }
        changed.map_err(|e| format!("could not replace the note: {e}"))?;
        let on_disk = crate::fsutil::read_to_string(&note).map(|t| crate::digest::sha256_hex(t.as_bytes())).unwrap_or_default();
        return Ok((rel, true, on_disk));
    }
    let title = import::safe_title(&format!("{} {}", day_text(utc), p.title.trim()));
    let text = whole::new_note(&front, &version);
    let item = Item { source: Source::Markdown { name: format!("{title}.md"), text, lift: false }, include: true, title, att_on: vec![], already: None, people: vec![], continues: None };
    let options = Options { folder: notes, addons_folder: addons_folder.to_string(), ..Default::default() };
    let done = import::import(vault, &[item], &options);
    match done.notes.into_iter().next() {
        Some(path) => {
            // what the import left on disk is what the next proposal compares with (the import may add properties of its own)
            let on_disk = crate::fsutil::read_to_string(root.join(&path)).map(|t| crate::digest::sha256_hex(t.as_bytes())).unwrap_or_default();
            Ok((path, false, on_disk))
        }
        None => Err(done.errors.join("; ")),
    }
}
