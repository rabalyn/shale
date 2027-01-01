//! The journal of a rename or move and its repair at the next start (VAULT-075, #1429).
//!
//! Before anything moves, one small file says what is about to happen: the move, every file that goes with it and every link that
//! has to change (which note, how the link is written, which file it must point to). No note text is in it. It lies in this
//! device's data folder ([`default_base`]), in a folder per vault, never in the vault: another device would find it there. It is
//! written and synced before the rename; when it cannot be written, nothing moves. A move that ended removes it.
//!
//! One that is found at the next start belongs to a move that was interrupted. What happened is read from the disk, file by file,
//! and the links that the move itself had planned are finished with the checked writes of the rename (VAULT-016). The repair moves,
//! copies and deletes no file of the vault. A journal that cannot be read, is damaged, is of a newer version or of another vault is
//! told and left as it is, and a new move never writes over a journal.

use super::{is_relative_link, moved_path, name_key, normalize_path, rel_to_string, reserved_part, FormulaStep, LinkUpdate, Vault};
use crate::git::TreeGuard;
use crate::i18n::tr_args;
use crate::people::waiting::store;
use crate::vault_path::VaultPath;
use crate::{fsutil, markdown};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The version of the journal that this Shale writes, and the newest it reads.
const VERSION: u64 = 1;

#[derive(Serialize, Deserialize, Debug)]
struct Record {
    version: u64,
    /// the folder of the vault, and its ID when it has one (SYNC-031)
    vault: String,
    id: Option<String>,
    from: String,
    to: String,
    /// every file that moves: (where it was, where it goes)
    files: Vec<(String, String)>,
    links: Vec<Link>,
    /// the formula SVGs that follow their notes (VAULT-049)
    #[serde(default)]
    formulas: Vec<Formula>,
    /// the waiting files of address books that follow (PPL-067)
    #[serde(default)]
    waiting: Vec<Waiting>,
    /// the move renames the addons folder, and the vault setting that names it has to follow (ADDON-008); an older Shale skips this field
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    addons_folder: bool,
}

/// A waiting file at `file`, at `to_file` afterwards, that names the note `was` and has to name `now`.
#[derive(Serialize, Deserialize, Debug)]
struct Waiting {
    file: String,
    to_file: String,
    was: String,
    now: String,
    /// a hash of the note's text before the move, when the index had it
    before: Option<u64>,
}

/// A formula SVG that is at `at` once its note moved, gets the name `to` and names `new_note` then.
#[derive(Serialize, Deserialize, Debug)]
struct Formula {
    at: String,
    to: String,
    old_note: String,
    new_note: String,
}

/// A link that has to point to `want` after the move, in the note that was at `was` and goes to `now`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
struct Link {
    was: String,
    now: String,
    /// the target as the note writes it
    written: String,
    want: String,
    /// a hash of the note's text before the move, to know whether it was rewritten since
    before: u64,
}

/// What the repair has to say.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    /// the links of these notes were finished
    Finished(Vec<PathBuf>),
    /// both files are there; both are kept
    Two(PathBuf, PathBuf),
    /// a folder whose files are partly in the old and partly in the new folder
    Split(PathBuf, PathBuf),
    /// a note whose links could not be written, with the reason
    Failed(PathBuf, String),
    /// a waiting value that could not follow its note: (the note, why)
    Waiting(PathBuf, String),
    /// a formula SVG that could not be finished: (the file, why, the journal that is kept)
    Formula(PathBuf, String, PathBuf),
    /// the journal is left as it is: (the journal file, what is wrong with it)
    Unreadable(PathBuf, String),
    Damaged(PathBuf),
    Newer(PathBuf),
    OtherVault(PathBuf),
}

impl Notice {
    /// The words with the notes they name as links (NOTIF-178).
    pub(crate) fn said(&self) -> crate::messages::Message {
        use crate::messages::{Message, Target};
        let message = Message::new(self.message());
        let note = |p: &Path| Target::Note(p.to_path_buf());
        match self {
            Notice::Finished(notes) => notes.iter().fold(message, |m, n| m.link(rel_to_string(n), note(n))),
            Notice::Two(a, b) | Notice::Split(a, b) => message.link(rel_to_string(a), note(a)).link(rel_to_string(b), note(b)),
            Notice::Failed(n, _) | Notice::Waiting(n, _) | Notice::Formula(n, _, _) => message.open(note(n)),
            // a journal in the data folder: nothing of the vault to open
            Notice::Unreadable(..) | Notice::Damaged(_) | Notice::Newer(_) | Notice::OtherVault(_) => message,
        }
    }

    /// The words for the person.
    pub(crate) fn message(&self) -> String {
        let shown = |p: &Path| p.display().to_string();
        match self {
            Notice::Finished(notes) => {
                let names = notes.iter().map(|n| rel_to_string(n)).collect::<Vec<_>>().join(", ");
                tr_args("move-journal-finished", &[("notes", names.as_str())])
            }
            Notice::Two(a, b) => tr_args("move-journal-two", &[("old", rel_to_string(a).as_str()), ("new", rel_to_string(b).as_str())]),
            Notice::Split(a, b) => tr_args("move-journal-split", &[("old", rel_to_string(a).as_str()), ("new", rel_to_string(b).as_str())]),
            Notice::Failed(note, why) => tr_args("move-journal-failed", &[("note", rel_to_string(note).as_str()), ("why", why.as_str())]),
            Notice::Waiting(note, why) => tr_args("move-journal-waiting", &[("note", rel_to_string(note).as_str()), ("why", why.as_str())]),
            Notice::Formula(svg, why, journal) => tr_args("move-journal-formula", &[("file", rel_to_string(svg).as_str()), ("why", why.as_str()), ("journal", shown(journal).as_str())]),
            Notice::Unreadable(file, why) => tr_args("move-journal-unreadable", &[("file", shown(file).as_str()), ("why", why.as_str())]),
            Notice::Damaged(file) => tr_args("move-journal-damaged", &[("file", shown(file).as_str())]),
            Notice::Newer(file) => tr_args("move-journal-newer", &[("file", shown(file).as_str())]),
            Notice::OtherVault(file) => tr_args("move-journal-other-vault", &[("file", shown(file).as_str())]),
        }
    }
}

/// What the repair did.
#[derive(Debug, Default)]
pub(crate) struct Recovery {
    pub rewritten: Vec<PathBuf>,
    pub notices: Vec<Notice>,
}

/// `<data folder>/shale/moves`: where the journals are.
pub(crate) fn default_base() -> PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("moves")
}

/// FNV-1a: the same from one build to the next.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// The folder of the journals of the vault at `root`: named after its path .
/// The stored form of the path is what is named: the window, a command and a test may open one vault by different spellings (a link on the
/// way, a short Windows name, `/var` on macOS), and every one of them has to find the same journals.
fn folder_of(base: &Path, root: &Path) -> PathBuf {
    base.join(format!("{:016x}", hash(&stored_form(root).to_string_lossy())))
}

fn stored_form(root: &Path) -> PathBuf {
    crate::known_vaults::canonical(root)
}

/// The journals of the vault at `root`, the oldest number first.
pub(crate) fn journals(base: &Path, root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder_of(base, root)) else { return Vec::new() };
    let number = |p: &Path| p.extension().is_some_and(|e| e == "json").then(|| p.file_stem()?.to_str()?.parse::<u32>().ok()).flatten();
    let mut found: Vec<(u32, PathBuf)> = entries.filter_map(|e| e.ok()).filter_map(|e| Some((number(&e.path())?, e.path()))).collect();
    found.sort();
    found.into_iter().map(|(_, p)| p).collect()
}

/// Write `record` as a new journal, synced; never over one that is there.
fn write_record(base: &Path, root: &Path, record: &Record) -> io::Result<PathBuf> {
    let folder = folder_of(base, root);
    fsutil::ensure_private_dir(&folder)?;
    let bytes = serde_json::to_vec(record)?;
    for n in 1..1000u32 {
        let path = folder.join(format!("{n}.json"));
        match fsutil::create_new_private(&path, &bytes) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many journals of interrupted moves"))
}

/// Where a file that was to move is now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Old,
    New,
    Both,
    Neither,
}

impl Vault {
    /// [`Vault::rename`] with a journal of it below `base` (VAULT-075): written first, removed when the move ended with every link
    /// written, every formula SVG followed and every waiting value of the address books `books` following (PPL-067), or when nothing
    /// moved. When it cannot be written, nothing is moved. What an earlier move left of the waiting values is done first.
    pub(crate) fn rename_journaled(&mut self, tree: &TreeGuard, base: &Path, books: &[String], from: &Path, to: &Path, update_links: bool) -> io::Result<LinkUpdate> {
        let (done, over) = self.rename_noted(tree, base, books, (from, to), update_links, false)?;
        if let Some(journal) = over {
            let _ = fs::remove_file(journal);
        }
        done
    }

    /// [`Vault::rename_journaled`] of the addons folder (ADDON-008). The journal of a move that is over is not removed but returned:
    /// the caller removes it once the setting that names the folder is saved. Until then the next start makes the setting follow.
    pub(crate) fn rename_addons_folder(&mut self, tree: &TreeGuard, base: &Path, books: &[String], from: &Path, to: &Path, update_links: bool) -> io::Result<(LinkUpdate, Option<PathBuf>)> {
        let (done, over) = self.rename_noted(tree, base, books, (from, to), update_links, true)?;
        match done {
            Ok(changed) => Ok((changed, over)),
            // nothing moved: the setting stays, and so no journal of it
            Err(e) => {
                if let Some(journal) = over {
                    let _ = fs::remove_file(journal);
                }
                Err(e)
            }
        }
    }

    /// The journaled rename of `from` to `to`: what the rename said, and the journal when it is done with and can go.
    fn rename_noted(&mut self, tree: &TreeGuard, base: &Path, books: &[String], (from, to): (&Path, &Path), update_links: bool, addons_folder: bool) -> io::Result<(io::Result<LinkUpdate>, Option<PathBuf>)> {
        tree.covers(&self.root)?;
        self.abs_checked(from)?;
        self.abs_checked(to)?;
        // before a journal is written or a waiting file followed (DATA-064)
        crate::git::drives::refuse_move(&self.root, &self.abs(from))?;
        crate::git::drives::refuse_move(&self.root, &self.abs(to))?;
        self.settle_waiting(tree, base);
        if update_links {
            // (before the journal: the links of a note that can be read now are in it)
            self.try_unread_again();
        }
        let (old, new) = (self.abs(from), self.abs(to));
        // the rename refuses anyway
        let case_only = fsutil::is_case_only_rename(&old, &new);
        if !case_only && (new.exists() || !old.exists()) {
            return Ok((self.rename(tree, from, to, update_links), None));
        }
        let waiting = self.waiting_record(books, from, to);
        // only the letter case changes: links are read without it, the path in a waiting file is not
        if case_only && waiting.is_empty() && !addons_folder {
            return Ok((self.rename(tree, from, to, update_links), None));
        }
        let formulas = if case_only { Vec::new() } else { self.formulas_of_rename(from, to, update_links) };
        let mut record = self.move_record(from, to, update_links && !case_only, &formulas);
        record.waiting = waiting;
        record.addons_folder = addons_folder;
        let journal = write_record(base, &self.root, &record).map_err(|e| io::Error::new(e.kind(), tr_args("move-journal-unwritable", &[("why", e.to_string().as_str())])))?;
        let done = if case_only { self.rename(tree, from, to, update_links) } else { self.relocate_with(tree, from, to, update_links, formulas) };
        // a failed rename can still have happened (a broken connection): the journal goes only when the disk shows that it did not
        let untouched = !case_only && old.symlink_metadata().is_ok() && new.symlink_metadata().is_err();
        let followed = self.follow_waiting(tree, &record).is_empty();
        let finished = done.as_ref().is_ok_and(|u| u.formula_failures.is_empty()) && self.failed_rewrites.is_empty() && followed;
        // the notes left to the window (VAULT-072) still have their old links: until it has saved them the journal is what finishes them
        let left = self.claims.as_ref().is_some_and(|c| c.any_left());
        if (finished && !left) || (done.is_err() && untouched) {
            return Ok((done, Some(journal)));
        }
        if let Some(claims) = self.claims.as_ref().filter(|_| finished) {
            claims.keep_journal(journal);
        }
        Ok((done, None))
    }

    /// The waiting files that follow when `from` becomes `to`.
    fn waiting_record(&self, books: &[String], from: &Path, to: &Path) -> Vec<Waiting> {
        store::follows(&self.root, books, from, to)
            .into_iter()
            .map(|f| Waiting { before: self.notes.get(&f.was).map(|n| hash(&n.text)), file: rel_to_string(&f.file), to_file: rel_to_string(&f.to_file), was: rel_to_string(&f.was), now: rel_to_string(&f.now) })
            .collect()
    }

    /// Let the waiting files of `record` follow the notes that did move, as the disk shows it. The notes whose file failed.
    fn follow_waiting(&self, tree: &TreeGuard, record: &Record) -> Vec<(PathBuf, String)> {
        let mut failed = Vec::new();
        for w in &record.waiting {
            // a note that was not there (a value of a missing note below a folder): where the folder is
            let at = match self.at(&w.was, &w.now) {
                At::Neither => self.at(&record.from, &record.to),
                at => at,
            };
            let moved = match at {
                At::New => true,
                // two notes: the values stay with the old path unless that one is another note
                At::Both => self.is_the_moved_note(w, &w.now) && !self.is_the_moved_note(w, &w.was),
                At::Old | At::Neither => false,
            };
            if moved {
                let f = store::Follow { file: w.file.clone().into(), to_file: w.to_file.clone().into(), was: w.was.clone().into(), now: w.now.clone().into() };
                if let Err(e) = store::follow(tree, &self.root, &f) {
                    failed.push((f.now, e.to_string()));
                }
            }
        }
        failed
    }

    /// Whether the note at `rel` is the one the waiting file of `w` is about: the text it had before the move, or one of its identities.
    fn is_the_moved_note(&self, w: &Waiting, rel: &str) -> bool {
        let Some(n) = self.notes.get(Path::new(rel)) else { return false };
        let ids = store::identities_in(&self.root, Path::new(&w.file));
        w.before == Some(hash(&n.text)) || store::identities(&n.text).iter().any(|i| ids.contains(i))
    }

    /// Finish what interrupted moves left of the waiting values (PPL-067), and nothing else; the journals stay for [`Vault::recover_moves`].
    pub(crate) fn settle_waiting(&self, tree: &TreeGuard, base: &Path) {
        if tree.covers(&self.root).is_err() {
            return;
        }
        for journal in journals(base, &self.root) {
            if let Ok(record) = self.read_record(&journal) {
                // (a failure is told by the next start, which has the journal)
                self.follow_waiting(tree, &record);
            }
        }
    }

    /// What the rename of `from` to `to` is going to do, from the index as it is.
    fn move_record(&self, from: &Path, to: &Path, update_links: bool, formulas: &[FormulaStep]) -> Record {
        let is_dir = self.abs(from).is_dir();
        let moved = |p: &Path| moved_path(p, from, to, is_dir);
        let files = if is_dir { self.files.iter().filter_map(|f| moved(&f.rel).map(|new| (rel_to_string(&f.rel), rel_to_string(&new)))).collect() } else { vec![(rel_to_string(from), rel_to_string(to))] };
        let mut links: Vec<Link> = Vec::new();
        let mut seen: HashSet<Link> = HashSet::new();
        let renamed: HashMap<&Path, &Path> = formulas.iter().filter(|f| f.to != f.svg).map(|f| (f.svg.as_path(), f.to.as_path())).collect();
        for (src, n) in self.linkers().filter(|_| update_links) {
            let now = moved(src);
            let before = hash(&n.text);
            for (l, r) in n.links.iter().zip(&n.resolved) {
                let Some(r) = r else { continue };
                let mut target = moved(r);
                if let Some(to) = renamed.get(target.as_deref().unwrap_or(r)) {
                    target = Some(to.to_path_buf());
                }
                // neither end moves: the link stays right
                if target.is_none() && now.is_none() {
                    continue;
                }
                let link = Link { was: rel_to_string(src), now: rel_to_string(now.as_deref().unwrap_or(src)), written: markdown::written_target(&n.text, l), want: rel_to_string(target.as_deref().unwrap_or(r)), before };
                if seen.insert(link.clone()) {
                    links.push(link);
                }
            }
        }
        Record {
            version: VERSION,
            vault: self.root.to_string_lossy().into_owned(),
            id: crate::git::history::vault_id(&self.root),
            from: rel_to_string(from),
            to: rel_to_string(to),
            files,
            links,
            formulas: formulas.iter().map(|f| Formula { at: rel_to_string(&f.svg), to: rel_to_string(&f.to), old_note: rel_to_string(&f.old_note), new_note: rel_to_string(&f.new_note) }).collect(),
            waiting: Vec::new(),
            addons_folder: false,
        }
    }

    /// Finish what the interrupted moves of this vault had planned (VAULT-075). The index must be fresh from the disk.
    /// `follow` makes the setting of the addons folder name the new folder of a move that renamed it (ADDON-008) and says whether that is saved.
    pub(crate) fn recover_moves_with(&mut self, tree: &TreeGuard, base: &Path, follow: &mut dyn FnMut(&str, &str) -> bool) -> Recovery {
        let mut out = Recovery::default();
        if tree.covers(&self.root).is_err() {
            return out;
        }
        for journal in journals(base, &self.root) {
            match self.read_record(&journal) {
                Ok(record) => {
                    // the setting goes with the folder, and the journal stays until it is saved
                    let settled = !record.addons_folder || self.at(&record.from, &record.to) != At::New || follow(&record.from, &record.to);
                    self.finish_record(tree, &journal, &record, !settled, &mut out);
                }
                Err(notice) => out.notices.push(notice),
            }
        }
        if !out.rewritten.is_empty() {
            out.notices.insert(0, Notice::Finished(out.rewritten.clone()));
        }
        out
    }

    #[cfg(test)]
    pub(crate) fn recover_moves(&mut self, tree: &TreeGuard, base: &Path) -> Recovery {
        self.recover_moves_with(tree, base, &mut |_, _| true)
    }

    /// The journal at `journal`, checked: its version, its vault and every path in it.
    fn read_record(&self, journal: &Path) -> Result<Record, Notice> {
        let file = || journal.to_path_buf();
        let text = fsutil::read_to_string(journal).map_err(|e| Notice::Unreadable(file(), e.to_string()))?;
        let value: serde_json::Value = serde_json::from_str(&text).map_err(|_| Notice::Damaged(file()))?;
        match value.get("version").and_then(serde_json::Value::as_u64) {
            Some(v) if v > VERSION => return Err(Notice::Newer(file())),
            Some(VERSION) => {}
            _ => return Err(Notice::Damaged(file())),
        }
        let record: Record = serde_json::from_value(value).map_err(|_| Notice::Damaged(file()))?;
        let other_id = record.id.is_some() && record.id != crate::git::history::vault_id(&self.root);
        if stored_form(Path::new(&record.vault)) != stored_form(&self.root) || other_id {
            return Err(Notice::OtherVault(file()));
        }
        let pairs = record.files.iter().flat_map(|(a, b)| [a, b]);
        let links = record.links.iter().flat_map(|l| [&l.was, &l.now, &l.want]);
        let formulas = record.formulas.iter().flat_map(|f| [&f.at, &f.to, &f.old_note, &f.new_note]);
        let waiting = record.waiting.iter().flat_map(|w| [&w.file, &w.to_file, &w.was, &w.now]);
        let no_waiting_file = record.waiting.iter().flat_map(|w| [&w.file, &w.to_file]).any(|f| store::book_of_file(Path::new(f)).is_none());
        if no_waiting_file || [&record.from, &record.to].into_iter().chain(pairs).chain(links).chain(formulas).chain(waiting).any(|p| !self.stays_inside(p)) {
            return Err(Notice::Damaged(file()));
        }
        Ok(record)
    }

    /// Whether the path `p` of a journal names a file of the vault: relative, no `..`, not the vault itself, not of git or Shale, and
    /// through no link (SEC-047). A drive that is away makes no journal wrong: what is written is asked again then (DATA-064).
    fn stays_inside(&self, p: &str) -> bool {
        let p = Path::new(p);
        VaultPath::new(p).is_ok_and(|v| v.as_path() == p) && reserved_part(p).is_none() && !p.as_os_str().is_empty() && fsutil::ensure_no_links(&self.root, self.abs(p).parent().unwrap_or(&self.root)).is_ok()
    }

    fn at(&self, was: &str, now: &str) -> At {
        // where only the letter case differs, a file system that ignores it says yes to both: the names in the folders decide
        let exact = was != now && name_key(was) == name_key(now);
        let there = |p: &str| if exact { self.named_so(Path::new(p)) } else { self.abs(Path::new(p)).symlink_metadata().is_ok() };
        match (there(was), there(now)) {
            (true, false) => At::Old,
            (false, true) => At::New,
            (true, true) => At::Both,
            (false, false) => At::Neither,
        }
    }

    /// Whether `rel` is there with exactly these names.
    fn named_so(&self, rel: &Path) -> bool {
        let mut dir = self.root.clone();
        rel.components().all(|c| {
            let found = fs::read_dir(&dir).is_ok_and(|d| d.flatten().any(|e| e.file_name() == c.as_os_str()));
            dir.push(c);
            found
        })
    }

    /// Finish the links of one interrupted move and remove its journal, unless a choice of the person or a failed write is left.
    fn finish_record(&mut self, tree: &TreeGuard, journal: &Path, record: &Record, unsettled: bool, out: &mut Recovery) {
        // where every file that was to move is, by the place it goes to
        let at: HashMap<&str, At> = record.files.iter().map(|(was, now)| (now.as_str(), self.at(was, now))).collect();
        let has = |a: At| at.values().any(|x| *x == a);
        let mut keep = unsettled || has(At::Both);
        for (was, now) in &record.files {
            if at[now.as_str()] == At::Both {
                out.notices.push(Notice::Two(was.into(), now.into()));
            }
        }
        if has(At::Old) && has(At::New) {
            out.notices.push(Notice::Split(record.from.clone().into(), record.to.clone().into()));
        }
        // no file is where it was or where it was to go (a folder that is not there now): nothing can be told, the journal stays
        keep |= !at.is_empty() && at.values().all(|x| *x == At::Neither);
        // the formulas first: their links are finished with the others
        for f in record.formulas.iter().filter(|_| has(At::New)) {
            let done = match at.get(f.new_note.as_str()) {
                Some(At::New) => self.finish_formula(tree, f),
                // that part of a folder did not move, or both notes are there: the formula is left as it is
                Some(At::Old | At::Both) => continue,
                _ => Err(crate::i18n::tr("move-journal-formula-no-note")),
            };
            if let Err(why) = done {
                keep = true;
                out.notices.push(Notice::Formula(f.at.clone().into(), why, journal.to_path_buf()));
            }
        }
        // nothing moved: no link is touched
        let links = if has(At::New) { &record.links[..] } else { &[] };
        let mut by_note: BTreeMap<&str, Vec<&Link>> = BTreeMap::new();
        for link in links {
            // the note where it is now; one of which two are there is left as it is
            let note = match at.get(link.now.as_str()) {
                _ if link.was == link.now => &link.now,
                Some(At::New) => &link.now,
                Some(At::Old) => &link.was,
                _ => continue,
            };
            let target_there = match at.get(link.want.as_str()) {
                Some(state) => *state == At::New,
                None => self.abs(Path::new(&link.want)).is_file(),
            };
            if target_there {
                by_note.entry(note).or_default().push(link);
            }
        }
        for (note, wanted) in by_note {
            let note = PathBuf::from(note);
            match self.finish_links(tree, &note, &wanted) {
                Ok(true) => out.rewritten.push(note),
                Ok(false) => {}
                Err(e) => {
                    keep = true;
                    out.notices.push(Notice::Failed(note, e.to_string()));
                }
            }
        }
        for (note, why) in self.follow_waiting(tree, record) {
            keep = true;
            out.notices.push(Notice::Waiting(note, why));
        }
        if !keep {
            let _ = fs::remove_file(journal);
        }
    }

    /// Finish one formula SVG: its name, the links that name it and its `source=`. Nothing is replaced; a file that is not the
    /// formula of the note is left as it is.
    fn finish_formula(&mut self, tree: &TreeGuard, f: &Formula) -> Result<(), String> {
        let (at, to) = (Path::new(&f.at), Path::new(&f.to));
        let (old, new) = (Path::new(&f.old_note), Path::new(&f.new_note));
        let there = |v: &Vault, p: &Path| v.abs(p).symlink_metadata().is_ok();
        let renames = at != to;
        let here = match (there(self, at), renames && there(self, to)) {
            (true, true) => return Err(tr_args("move-journal-formula-two", &[("new", f.to.as_str())])),
            (true, false) => at,
            (false, true) => to,
            (false, false) => return Err(crate::i18n::tr("move-journal-formula-gone")),
        };
        let source = fsutil::read(self.abs(here)).ok().and_then(|b| crate::math::svg::read(&b)).map(|s| s.source);
        if source.as_deref() != Some(f.old_note.as_str()) && source.as_deref() != Some(f.new_note.as_str()) {
            return Err(crate::i18n::tr("move-journal-formula-changed"));
        }
        if renames && here == at {
            self.relocate_files(tree, at, to, true).map_err(|e| e.to_string())?;
            if !std::mem::take(&mut self.failed_rewrites).is_empty() {
                return Err(crate::i18n::tr("move-journal-formula-links"));
            }
        }
        if renames {
            self.link_red_names(tree, at, to).map_err(|e| e.to_string())?;
        }
        if source.as_deref() == Some(f.old_note.as_str()) {
            let (read, bytes) = self.formula_with_source(to, old, new)?;
            self.write_formula(tree, to, (old, new), read, bytes)?;
        }
        Ok(())
    }

    /// Point the red links that still name `old`, a formula SVG that is at `new` now, to it: by its file name alone, or by its path
    /// as the repair reads one (the name holds the date and the note's name, so a red link of that name means this file).
    fn link_red_names(&mut self, tree: &TreeGuard, old: &Path, new: &Path) -> io::Result<()> {
        let (path, name) = (name_key(&rel_to_string(old)), name_key(&old.file_name().unwrap_or_default().to_string_lossy()));
        let mut found = Vec::new();
        for (note, n) in self.linkers() {
            let dir = note.parent().unwrap_or(Path::new(""));
            let mut edits = Vec::new();
            for (l, _) in n.links.iter().zip(&n.resolved).filter(|(_, r)| r.is_none()) {
                let t = l.target.trim();
                let names = if t.contains('/') {
                    let is = |p: Option<String>| p.is_some_and(|p| name_key(&p) == path);
                    is(normalize_path(Path::new(""), t.trim_start_matches('/'))) || (is_relative_link(t) && is(normalize_path(dir, t)))
                } else {
                    name_key(t) == name
                };
                if names {
                    let written = self.link_text_for(&markdown::written_target(&n.text, l), new, note);
                    edits.push((l.target_range.clone(), markdown::replace_target(&n.text, l, &written), new.to_path_buf()));
                }
            }
            if !edits.is_empty() {
                found.push((note.clone(), n.text.clone(), edits));
            }
        }
        for (note, text, edits) in found {
            self.write_link_edits(tree, &note, &text, edits)?;
        }
        Ok(())
    }

    /// Make the links of `note` that the journal names point where they should, where they do not already. Whether the note changed.
    fn finish_links(&mut self, tree: &TreeGuard, note: &Path, wanted: &[&Link]) -> io::Result<bool> {
        let Some(n) = self.notes.get(note).map(|n| &**n).or_else(|| self.drawings.get(note)) else { return Ok(false) };
        let text = n.text.clone();
        // a note that changed since (the move rewrote part of it, or the person wrote in it): a link that already leads to a file
        // of the journal is left alone, even when another link was written the same way before
        let untouched = wanted.iter().all(|w| w.before == hash(&text));
        let done = |r: &Path| !untouched && wanted.iter().any(|w| Path::new(&w.want) == r);
        let mut edits = Vec::new();
        for (l, r) in n.links.iter().zip(&n.resolved) {
            let written = markdown::written_target(&text, l);
            let Some(link) = wanted.iter().find(|w| w.written == written) else { continue };
            let want = PathBuf::from(&link.want);
            if r.as_ref() != Some(&want) && !r.as_deref().is_some_and(done) {
                let new = self.link_text_for(&written, &want, note);
                edits.push((l.target_range.clone(), markdown::replace_target(&text, l, &new), want));
            }
        }
        if edits.is_empty() {
            return Ok(false);
        }
        self.write_link_edits(tree, note, &text, edits)
    }
}

/// The journal of the move `from` to `to` as the move writes it, with nothing moved: a move that is about to be interrupted (tests).
#[cfg(test)]
pub(crate) fn plan_for_test(vault: &Vault, base: &Path, from: &str, to: &str) {
    let formulas = vault.formulas_of_rename(Path::new(from), Path::new(to), true);
    let record = vault.move_record(Path::new(from), Path::new(to), true, &formulas);
    write_record(base, &vault.root, &record).expect("the journal");
}

/// A file where the folder of the journals of `vault` should be, so that none can be written; the file, to remove again (tests).
#[cfg(test)]
pub(crate) fn block_for_test(vault: &Vault, base: &Path) -> PathBuf {
    let place = folder_of(base, &vault.root);
    fs::create_dir_all(base).expect("the folder of the journals");
    fs::write(&place, "in the way").expect("the file in the way");
    place
}

#[cfg(test)]
#[path = "move_journal_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "move_journal_waiting_tests.rs"]
mod waiting_tests;
