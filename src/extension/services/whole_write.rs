//! A whole-note proposal written into the vault (EXT-057, OWN-001 to OWN-019, #1396): the note of the id is found again by what it says of itself (`source`, `source_id`)
//! anywhere below the add-on's folder of the account, so a note the person moved or renamed there is still the note and is updated where it is; a note that is gone is made
//! again; the text is read again under the one write of the vault (`edit_note`), merged by [`whole::merge`] (the rule of the person's own text), and the copy of the whole note,
//! when the rule asks for one, is written first. The caller holds the vault's lock.

use super::propose::{clean_tag, day_text};
use super::whole::{self, Foreign, Version};
use crate::addons::layout_note::find;
use crate::git::TreeGuard;
use crate::import::{self, Item, Options, Source};
use crate::vault::Vault;
use shale_source_protocol::VaultPropose;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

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

/// What a note says of itself: the extension and the id it was made for.
fn identity(note: &Path) -> Option<(String, String)> {
    let front = find::read_front(note)?;
    Some((value_of(&front, "source")?, value_of(&front, "source_id")?))
}

fn value_of(front: &[(String, Vec<String>)], key: &str) -> Option<String> {
    front.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.first()).map(|v| whole::plain(v))
}

/// The notes below an add-on's folder by what they say of themselves, read once and kept for a few seconds: a batch of proposals reads the folder once, not once for
/// each of them (the cost of n proposals would be n times the notes). A note that is made is entered at once; one that is moved or gone is found out when it is used.
type Index = HashMap<(String, String), Vec<PathBuf>>;
static INDEXES: OnceLock<Mutex<HashMap<PathBuf, (Instant, Index)>>> = OnceLock::new();
const INDEX_FOR: Duration = Duration::from_secs(5);

fn with_index<R>(source_abs: &Path, f: impl FnOnce(&mut Index) -> R) -> R {
    let mut all = INDEXES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let entry = all.entry(source_abs.to_path_buf()).or_insert_with(|| (Instant::now(), Index::new()));
    if entry.1.is_empty() || entry.0.elapsed() > INDEX_FOR {
        let mut paths = vec![];
        find::notes_below(source_abs, true, 0, &[], &mut paths);
        let mut index = Index::new();
        for p in paths.into_iter().filter(|p| !find::is_conflict_copy(p)) {
            if let Some(id) = identity(&p) {
                index.entry(id).or_default().push(p);
            }
        }
        *entry = (Instant::now(), index);
    }
    f(&mut entry.1)
}

/// The note below `source` that says it is the note of `id` of `extension`; a copy of a note is never it. **When the person made two** (they duplicated the note), the first by
/// path is the one that is updated and the other stays untouched: it is theirs. A path of the index that is not what it was (moved, gone, another note now) is dropped and the
/// folder is read again once.
fn find_note(root: &Path, source_abs: &Path, extension: &str, id: &str) -> Option<PathBuf> {
    let key = (extension.to_string(), id.to_string());
    for _ in 0..2 {
        let (hit, stale) = with_index(source_abs, |ix| {
            let Some(paths) = ix.get_mut(&key) else { return (None, false) };
            paths.sort();
            match paths.iter().position(|p| p.is_file() && identity(p).as_ref() == Some(&key)) {
                Some(i) => (Some(paths[i].clone()), false),
                None => (None, true),
            }
        });
        if let Some(p) = hit {
            return p.strip_prefix(root).ok().map(Path::to_path_buf);
        }
        if !stale {
            // not in what was read a moment ago: it is new
            return None;
        }
        // what the index named is moved or gone: the folder is read again, once
        INDEXES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).remove(source_abs);
    }
    None
}

/// A note that is made enters the index at once.
fn entered(source_abs: &Path, extension: &str, id: &str, note: PathBuf) {
    with_index(source_abs, |ix| ix.entry((extension.to_string(), id.to_string())).or_default().push(note));
}

/// Write the note: the vault path, whether it replaced a note that was there, and the hash of the text the host left (what the next proposal compares with).
pub fn write(tree: &TreeGuard, vault: &mut Vault, job: Job) -> Result<(PathBuf, bool, String), String> {
    let Job { root, source, notes, addons_folder, extension, p, utc, known } = job;
    let tags: Vec<String> = p.tags.iter().map(|t| clean_tag(t)).filter(|t| !t.is_empty()).collect();
    // a control character of the add-on's words, a NUL too, becomes U+FFFD before anything is made of them, so the check line, the hash that is kept and
    // the note all come from the same text (#1487, EXT-492)
    let (title_words, body_words) = (std::borrow::Cow::Owned::<str>(crate::remote_text::one_line_controls(&p.title)), crate::remote_text::replace_controls(&p.text));
    let version = Version { title: &title_words, text: &body_words, tags: &tags };
    let front = import::front(&[("imported", day_text(crate::time::now())), ("source", import::yaml(extension)), ("source_id", import::yaml(&p.id))], &tags);
    // the person may have moved or renamed it: it is found by what it says; the person may have deleted it: then it is made again
    // (the note the host wrote at that path is trusted only while it says it is this note: the person may have moved it and put another file there)
    let held = known.as_ref().filter(|(rel, _)| identity(&root.join(rel)) == Some((extension.to_string(), p.id.clone()))).cloned();
    let found = held.as_ref().map(|(rel, _)| rel.clone()).or_else(|| find_note(root, &root.join(source), extension, &p.id));
    if let Some(rel) = found {
        let note = root.join(&rel);
        let mine = held.map(|(_, h)| h);
        let (mut why, mut foreign) = (None, false);
        let mut left: Option<String> = None;
        let changed = vault.edit_note(tree, &rel, |old| {
            // the edit runs again when another program saved the note meanwhile (#1430): what an earlier run left is not this run's answer
            (foreign, why, left) = (false, None, None);
            // the host kept the hash of what it left in it: for a note **without** a line, nobody edited it since (OWN-017 b); a value in the line always wins
            let proven = mine.as_deref() == Some(crate::digest::sha256_hex(old.as_bytes()).as_str());
            match whole::merge(old, &version, proven) {
                Err(Foreign) => {
                    foreign = true;
                    None
                }
                Ok(made) => {
                    if made.copy {
                        if let Err(e) = crate::addons::layout_note::write::keep_copy(tree, root, &note, old) {
                            why = Some(e);
                            return None;
                        }
                    }
                    left = Some(made.text.clone());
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
        // what is compared next time is the text that was handed over, not what is read later: a change made in between is an edit
        let hash = left.map(|t| crate::digest::sha256_hex(t.as_bytes())).unwrap_or_default();
        return Ok((rel, true, hash));
    }
    let title = import::safe_title(&format!("{} {}", day_text(utc), title_words.trim()));
    let text = whole::new_note(&front, &version);
    let item = Item { source: Source::Markdown { name: format!("{title}.md"), text, lift: false }, include: true, title, att_on: vec![], already: None, people: vec![], continues: None };
    let options = Options { folder: notes, addons_folder: addons_folder.to_string(), ..Default::default() };
    let done = import::import(tree, vault, &[item], &options);
    match done.notes.into_iter().next() {
        Some(path) => {
            // no hash is kept: the note has its check line, which is what the next proposal compares with
            entered(&root.join(source), extension, &p.id, root.join(&path));
            Ok((path, false, String::new()))
        }
        None => Err(done.errors.join("; ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shale_fsio::fault::{self, Fault, Step};
    use std::fs;

    fn proposal(text: &str) -> VaultPropose {
        VaultPropose { account: "a".into(), id: "t1".into(), title: "One".into(), text: text.into(), tags: vec![], time: None, folder: None, layout: None, family: None }
    }

    fn job<'a>(root: &'a Path, p: &'a VaultPropose) -> Job<'a> {
        Job { root, source: Path::new("addons"), notes: PathBuf::from("addons").join("zammad"), addons_folder: "addons", extension: "zammad", p, utc: 0, known: None }
    }

    // spec: EXT-057, OWN-009, DATA-003
    #[test]
    fn ext_057_a_whole_note_that_the_person_saved_between_the_read_and_the_replace_is_merged_again_and_keeps_both_texts() {
        let d = test_dir::TestDir::new("whole-race");
        if !shale_fsio::exchange_supported(&d) {
            return;
        }
        let root: &Path = &d;
        let mut v = Vault::open(root).unwrap();
        let (rel, replaced, _) = write(crate::git::TreeGuard::shared_test(), &mut v, job(root, &proposal("first"))).unwrap();
        assert!(!replaced);
        let abs = d.join(&rel);
        let mut typed = fs::read_to_string(&abs).unwrap();
        typed.push_str("\nTyped by the person.\n");
        fs::write(&abs, &typed).unwrap();
        v.rescan();
        // the person saves again in the moment between the read of `edit_note` and its replace
        let more = format!("{typed}Typed meanwhile.\n");
        let at = abs.clone();
        // the break: in `Vault::edit_note` write with `fsutil::write_atomic_in` (the unchecked write): "Typed meanwhile." is gone
        let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::write(&at, &more).unwrap())));
        let (rel2, replaced, hash) = write(crate::git::TreeGuard::shared_test(), &mut v, job(root, &proposal("second"))).unwrap();
        drop(armed);
        assert!(replaced && rel2 == rel);
        let now = fs::read_to_string(&abs).unwrap();
        assert!(now.contains("second") && !now.contains("first") && now.contains("Typed by the person.") && now.contains("Typed meanwhile."), "{now}");
        assert_eq!(hash, crate::digest::sha256_hex(now.as_bytes()), "the hash is of the text of the run that was written, not of the first one");
    }

    // spec: EXT-057, DATA-008, #1487
    #[test]
    fn data_008_a_whole_note_with_a_nul_in_the_words_of_the_add_on_is_written_with_the_replacement_character_and_its_hash_is_of_that_text() {
        let d = test_dir::TestDir::new("whole-nul");
        let root: &Path = &d;
        let mut v = Vault::open(root).unwrap();
        // the break: in `write` build the `Version` from `p.text` instead of `body_words`: the new note and the replace are refused, and `unwrap` fails
        let (rel, replaced, _) = write(crate::git::TreeGuard::shared_test(), &mut v, job(root, &proposal("one\0two"))).unwrap();
        assert!(!replaced);
        let abs = d.join(&rel);
        assert!(fs::read_to_string(&abs).unwrap().contains("one\u{fffd}two"));
        let (rel2, replaced, hash) = write(crate::git::TreeGuard::shared_test(), &mut v, job(root, &proposal("one\0three"))).unwrap();
        assert!(replaced && rel2 == rel);
        let bytes = fs::read(&abs).unwrap();
        assert!(!bytes.contains(&0) && String::from_utf8_lossy(&bytes).contains("one\u{fffd}three"));
        assert_eq!(hash, crate::digest::sha256_hex(&bytes), "the hash is of the text that was written, with the replacement character");
    }

    // spec: EXT-492
    #[test]
    fn ext_492_a_whole_note_keeps_no_control_character_of_the_add_on_but_tab_and_line_ends() {
        let d = test_dir::TestDir::new("whole-controls");
        let root: &Path = &d;
        let mut v = Vault::open(root).unwrap();
        let (rel, _, _) = write(crate::git::TreeGuard::shared_test(), &mut v, job(root, &proposal("a\u{7}b\u{1b}[c\u{85}d\te\u{c}f\ng"))).unwrap();
        let note = fs::read_to_string(d.join(&rel)).unwrap();
        assert!(note.contains("a\u{fffd}b\u{fffd}[c\u{fffd}d\te\nf\ng"), "{note:?}");
    }
}
