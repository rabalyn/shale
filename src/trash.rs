//! The trash of a vault (VAULT-017, VAULT-056 to VAULT-056): what is in `.trash/<date>/`, and the
//! automatic emptying of the days that are older than the vault setting `trash_empty_days`.
//! Moving to the trash and restoring one item are in `vault.rs` ([`crate::vault::move_to_trash`],
//! [`crate::vault::Vault::restore`]); the Trash view is in `app/trash_ui.rs`.

use crate::fsutil;
use crate::git::TreeGuard;
use crate::git::TreeLock;
use crate::time::{civil_from_days, days_from_civil, days_in_month};
use crate::vault::rel_to_string;
use crate::vault::{trash_origin, TRASH_DIR};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Days a date folder of the trash is kept by default (VAULT-058).
pub const DEFAULT_KEEP_DAYS: u32 = 30;

/// The most items the Trash view lists; a trash with more shows the newest of them.
pub const MAX_LISTED: usize = 5000;

/// The day number (see `time`) of a date folder name `YYYY-MM-DD`; None for any other name
/// or a date that does not exist.
pub fn day_number(name: &str) -> Option<i64> {
    let b = name.as_bytes();
    if b.len() != 10 || !b.iter().enumerate().all(|(i, x)| if i == 4 || i == 7 { *x == b'-' } else { x.is_ascii_digit() }) {
        return None;
    }
    let (y, m, d) = (name[..4].parse::<i32>().ok()?, name[5..7].parse::<u32>().ok()?, name[8..].parse::<u32>().ok()?);
    ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then(|| days_from_civil(y, m, d))
}

/// The name of the date folder of day number `day`.
pub fn day_name(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The name of the manifest in a date folder of the trash (VAULT-059): which folders were moved to the trash whole,
/// and where each came from. It is Shale's, never an item.
pub const MANIFEST: &str = ".shale-trash.json";

/// One folder of a day that was moved to the trash whole (VAULT-059).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct FolderEntry {
    /// Where it is in the date folder, `/`-separated (with the ` (2)` of a name that was taken)
    pub trashed: String,
    /// Where it came from in the vault, `/`-separated
    pub orig: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Manifest {
    folders: Vec<FolderEntry>,
}

/// A `/`-separated path of plain names only (no `..`, no root, no empty part, no `\`): what a manifest
/// may name (never git's or Shale's own folder), as it is read from a file that may have been made by anything (SEC-047).
fn plain_rel(s: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = s.split('/').collect();
    let ok = parts.iter().all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains(['\\', ':', '\0']) && !crate::vault::is_reserved_name(p));
    ok.then(|| parts.iter().collect())
}

/// The folders of the manifest of the date folder `day_dir` that are still there as real folders (never a link):
/// where each is in the day and where it came from. A manifest that cannot be read or parsed has none: its
/// folders are listed by their files.
fn read_manifest(day_dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    let Some(text) = fsutil::read_small_to_string(day_dir.join(MANIFEST), 1 << 20) else { return Vec::new() };
    let Ok(m) = serde_json::from_str::<Manifest>(&text) else { return Vec::new() };
    m.folders.iter().filter_map(|f| Some((plain_rel(&f.trashed)?, plain_rel(&f.orig)?))).filter(|(trashed, _)| fs::symlink_metadata(day_dir.join(trashed)).is_ok_and(|m| m.is_dir())).collect()
}

/// The biggest manifest that is read.
const MANIFEST_MAX: u64 = 1 << 20;

/// The manifest at `path` as it is on disk: its bytes (`None`: there is none) and its entries as they are stored (the folders that are gone included). A manifest that
/// is there and cannot be parsed, or is over its limit, is **not replaced**: it is kept beside as `.shale-trash.json.broken-…` and a new one starts (#1433).
fn stored_state(root: &Path, path: &Path) -> io::Result<(Option<Vec<u8>>, Vec<FolderEntry>)> {
    let bytes = match crate::limits::read_capped(path, MANIFEST_MAX) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((None, Vec::new())),
        // over the limit (the only `InvalidData` of the read)
        Err(e) if e.kind() == io::ErrorKind::InvalidData => return fsutil::keep_beside(root, path, "a manifest of the trash").map(|_| (None, Vec::new())),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice::<Manifest>(&bytes) {
        Ok(m) => Ok((Some(bytes), m.folders)),
        Err(_) => fsutil::keep_beside(root, path, "a manifest of the trash").map(|_| (None, Vec::new())),
    }
}

/// Change the manifest of the date folder `day_rel` (`.trash/<date>`, relative to the vault `root`) (#1433): it is read once, `change` makes the new entries from
/// exactly the entries of that read (`None`: nothing to change; none left: the manifest is removed) and the file is replaced only if it still holds the bytes that
/// were read (`vault::write_file_bytes`; the removal only if it still holds them too). When another program saved it meanwhile its version stays and the change is
/// made on it (so `change` may run more than once), at most `NOTE_TRIES` times in all; then the answer is an error and nothing was written.
fn change_manifest(tree: &TreeGuard, root: &Path, day_rel: &Path, mut change: impl FnMut(Vec<FolderEntry>) -> Option<Vec<FolderEntry>>) -> io::Result<()> {
    let rel = day_rel.join(MANIFEST);
    let path = root.join(&rel);
    for _ in 0..crate::vault::NOTE_TRIES {
        let (read, stored) = stored_state(root, &path)?;
        let Some(folders) = change(stored) else { return Ok(()) };
        if folders.is_empty() {
            let Some(read) = &read else { return Ok(()) };
            match fsutil::read(&path) {
                Ok(now) if now != *read => continue,
                Ok(_) => {
                    return match fs::remove_file(&path) {
                        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                        _ => Ok(()),
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        let text = serde_json::to_string_pretty(&Manifest { folders }).map_err(io::Error::other)?;
        if crate::vault::write_file_bytes(tree, root, &rel, read.as_deref(), text.as_bytes())? == crate::vault::BytesWrite::Written {
            return Ok(());
        }
    }
    Err(io::Error::other("the manifest of the trash was changed by another program again and again; nothing was written"))
}

/// A folder was moved to the trash whole (VAULT-059): `day_rel` is `.trash/<date>` (relative to the vault `root`),
/// `trashed` its path in that day and `orig` its path in the vault. Best effort: when the manifest cannot be written
/// the folder is listed by its files, as before. The manifest is text: a folder whose path is not valid UTF-8 gets no entry, because the text with U+FFFD is the
/// path of another folder, whose own entry it would replace (SYNC-148).
pub fn note_folder(tree: &TreeGuard, root: &Path, day_rel: &Path, trashed: &Path, orig: &Path) {
    if trashed.to_str().is_none() || orig.to_str().is_none() {
        return;
    }
    let trashed = rel_to_string(trashed);
    let entry = FolderEntry { trashed: trashed.clone(), orig: rel_to_string(orig) };
    let done = change_manifest(tree, root, day_rel, |mut entries| {
        entries.retain(|e| e.trashed != trashed);
        entries.push(entry.clone());
        Some(entries)
    });
    if let Err(e) = done {
        tracing::warn!("the manifest of the trash was not written: {e}");
    }
}

/// Something left the date folder `day_rel` (a restore): drop the manifest entries of folders that are gone, remove
/// the manifest when none is left, and the date folder when nothing else is in it (VAULT-059, VAULT-057).
pub fn tidy_day(tree: &TreeGuard, root: &Path, day_rel: &Path) {
    let day_dir = root.join(day_rel);
    let done = change_manifest(tree, root, day_rel, |stored| {
        let keep: Vec<FolderEntry> = stored.iter().filter(|e| plain_rel(&e.trashed).is_some_and(|t| fs::symlink_metadata(day_dir.join(t)).is_ok_and(|m| m.is_dir()))).cloned().collect();
        (keep.len() != stored.len()).then_some(keep)
    });
    if let Err(e) = done {
        tracing::warn!("the manifest of the trash was not written: {e}");
    }
    if fs::read_dir(&day_dir).is_ok_and(|rd| rd.flatten().all(|e| e.file_name() == MANIFEST)) {
        let _ = fs::remove_file(day_dir.join(MANIFEST));
        let _ = fs::remove_dir(&day_dir);
    }
}

/// What is in a folder that was moved to the trash whole (VAULT-059).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Whole {
    /// What is in it, listed like the items of the trash, each with the path it restores to
    pub children: Vec<Item>,
    /// How many files, links and empty folders are in it, and their size
    pub count: usize,
    pub bytes: u64,
}

/// One thing in the dated trash: a file, a link, a folder that is empty, or (with a manifest, VAULT-059) a folder
/// that was moved to the trash whole. A folder without a manifest is listed by what is in it (each file restores
/// to its own place, which brings the folder back).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Where it is, relative to the vault: `.trash/<date>/<path>`.
    pub rel: PathBuf,
    /// Where it came from, relative to the vault: `<path>`.
    pub orig: PathBuf,
    /// The day it was moved to the trash (day number).
    pub day: i64,
    /// An empty folder, or a folder that was moved whole.
    pub is_dir: bool,
    /// The size of a file or link (a folder moved whole: see `whole`).
    pub bytes: u64,
    /// A folder that was moved to the trash whole, and what is in it.
    pub whole: Option<Whole>,
}

/// The date folders of the trash, newest first. A trash that is a link, or a date folder that is one, is not looked into
/// (SEC-047); anything else in `.trash/` (an old entry directly in it) is not a date folder.
fn day_folders(root: &Path) -> Vec<(i64, PathBuf)> {
    let trash = root.join(TRASH_DIR);
    if fsutil::ensure_no_links(root, &trash).is_err() {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(&trash) else { return Vec::new() };
    let mut days: Vec<(i64, PathBuf)> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink())).filter_map(|e| Some((day_number(e.file_name().to_str()?)?, e.path()))).collect();
    days.sort_by_key(|(d, _)| std::cmp::Reverse(*d));
    days
}

/// What is in the dated trash of the vault at `root`, newest day first and by path within a day, at most
/// [`MAX_LISTED`] items (the files of a folder moved whole count each). Links are listed as items and never
/// followed (VAULT-008). A folder named by the manifest of its day is one item with what is in it (VAULT-059).
pub fn list(root: &Path) -> Vec<Item> {
    /// The entries of `dir` as items, appended to `out`. `base`: inside a folder moved whole, where that
    /// folder is in the trash and where it came from; `wholes`: the folders of the day moved whole (trash path, origin).
    fn collect(root: &Path, dir: &Path, day: i64, base: Option<&(PathBuf, PathBuf)>, wholes: &[(PathBuf, PathBuf)], left: &mut usize, out: &mut Vec<Item>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().filter(|e| e.file_name() != MANIFEST).collect();
        entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
        for e in entries {
            if *left == 0 {
                return;
            }
            let path = e.path();
            let Ok(rel) = path.strip_prefix(root).map(Path::to_path_buf) else { continue };
            let Ok(t) = e.file_type() else { continue };
            let is_dir = t.is_dir() && !t.is_symlink();
            let orig = match base {
                Some((trashed, orig)) => rel.strip_prefix(trashed).ok().map(|rest| orig.join(rest)),
                None => trash_origin(&rel),
            };
            let Some(orig) = orig else { continue };
            if let Some((_, whole_orig)) = wholes.iter().find(|(w, _)| *w == rel).filter(|_| is_dir) {
                let inner = (rel.clone(), whole_orig.clone());
                let mut children = Vec::new();
                *left = left.saturating_sub(1);
                collect(root, &path, day, Some(&inner), &[], left, &mut children);
                let (count, bytes) = (children.len(), children.iter().map(|c| c.bytes).sum());
                out.push(Item { rel, orig: whole_orig.clone(), day, is_dir: true, bytes: 0, whole: Some(Whole { children, count, bytes }) });
            } else if is_dir {
                let before = out.len();
                collect(root, &path, day, base, wholes, left, out);
                if out.len() == before && fs::read_dir(&path).is_ok_and(|mut r| r.next().is_none()) {
                    *left = left.saturating_sub(1);
                    out.push(Item { rel, orig, day, is_dir: true, bytes: 0, whole: None });
                }
            } else {
                *left = left.saturating_sub(1);
                let bytes = e.metadata().map_or(0, |m| m.len());
                out.push(Item { rel, orig, day, is_dir: false, bytes, whole: None });
            }
        }
    }
    let mut out = Vec::new();
    let mut left = MAX_LISTED;
    for (day, dir) in day_folders(root) {
        let wholes: Vec<(PathBuf, PathBuf)> = read_manifest(&dir).into_iter().filter_map(|(trashed, orig)| Some((dir.strip_prefix(root).ok()?.join(trashed), orig))).collect();
        collect(root, &dir, day, None, &wholes, &mut left, &mut out);
        if left == 0 {
            break;
        }
    }
    out
}

/// What is in the trash altogether: how many files, links and empty folders, and their size (the dated
/// folders only, like [`list`] and [`empty_all`], but without a limit). Links are not followed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub items: usize,
    pub bytes: u64,
}

/// [`Totals`] of the trash of the vault at `root`.
pub fn totals(root: &Path) -> Totals {
    /// `top`: the date folder itself, which is nothing when it is empty
    fn walk(dir: &Path, top: bool, t: &mut Totals) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut empty = true;
        for e in rd.flatten().filter(|e| e.file_name() != MANIFEST) {
            empty = false;
            match e.file_type() {
                Ok(ft) if ft.is_dir() && !ft.is_symlink() => walk(&e.path(), false, t),
                _ => {
                    t.items += 1;
                    t.bytes += e.metadata().map_or(0, |m| m.len());
                }
            }
        }
        if empty && !top {
            t.items += 1;
        }
    }
    let mut t = Totals::default();
    for (_, dir) in day_folders(root) {
        walk(&dir, true, &mut t);
    }
    t
}

/// What [`empty_old`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Emptied {
    /// The date folders that were removed, with everything in them.
    pub days: Vec<String>,
    /// The first folder that could not be removed, and why; the others were still tried.
    pub error: Option<String>,
    /// Where the buttons were drawn, by name (the tests click them)
    pub rects: Vec<(String, eframe::egui::Rect)>,
}

/// Remove the date folders of the trash that are `keep_days` or more days before `today` (a day number) with
/// everything in them, for good (VAULT-058). `keep_days` 0 is off: nothing is removed. A date folder of today or of a
/// later day, an old entry directly in `.trash/` and anything that is not a date folder stay. A link is removed
/// as a link and never followed. Each date folder is removed under the lock on the vault's files (`tree`, SYNC-146), taken for that folder only; see [`empty_all`].
pub fn empty_old(root: &Path, keep_days: u32, today: i64, tree: &TreeLock, left: &AtomicBool) -> Emptied {
    if keep_days == 0 {
        return Emptied::default();
    }
    empty_days(root, tree, left, |day| today - day >= i64::from(keep_days))
}

/// Remove every date folder of the trash with everything in it, for good (VAULT-060): what [`list`] shows and
/// [`totals`] counts. An old entry directly in `.trash/` and anything that is not a date folder stay. A link is
/// removed as a link and never followed. The job takes the lock on the vault's files (`tree`) for one date folder at a time, waits for it in steps and stops
/// when `left` says that the vault was left (SYNC-146): the folders that were not emptied are named in `error` and are still in the trash.
pub fn empty_all(root: &Path, tree: &TreeLock, left: &AtomicBool) -> Emptied {
    empty_days(root, tree, left, |_| true)
}

/// Remove the date folders whose day number `due` accepts, with everything in them, each under the lock on the vault's files.
fn empty_days(root: &Path, tree: &TreeLock, left: &AtomicBool, due: impl Fn(i64) -> bool) -> Emptied {
    let mut done = Emptied::default();
    for (day, dir) in day_folders(root) {
        if !due(day) {
            continue;
        }
        let Some(held) = tree.hold_in_steps(left) else {
            done.error.get_or_insert_with(|| "the vault was left before it was done; what is left is still in the trash".to_string());
            break;
        };
        if let Err(e) = held.covers(root) {
            done.error.get_or_insert_with(|| e.to_string());
            break;
        }
        match fs::remove_dir_all(&dir) {
            Ok(()) => done.days.push(day_name(day)),
            Err(e) => {
                done.error.get_or_insert_with(|| format!("{}: {e}", dir.display()));
            }
        }
    }
    done
}

/// How many days are left until the date folder of `day` is emptied: None when the setting is off, 0 on the day itself.
pub fn days_left(day: i64, keep_days: u32, today: i64) -> Option<i64> {
    (keep_days > 0).then(|| (day + i64::from(keep_days) - today).max(0))
}

/// Where the "Empty trash now" button is (VAULT-060): nothing asked, counting what would go, or asking.
#[derive(Default)]
pub enum Confirm {
    #[default]
    Idle,
    /// The trash is being counted on a thread
    Counting(std::sync::mpsc::Receiver<Result<Totals, String>>),
    /// The question is on the screen, with what is in the trash
    Asking(Totals),
}

/// The Trash tab's state (VAULT-056, VAULT-059, VAULT-060).
#[derive(Default)]
pub struct View {
    pub items: Vec<Item>,
    /// The list is read (false: read it before it is drawn)
    pub loaded: bool,
    /// A message of the last restore that did not work, or of the list.
    pub error: Option<String>,
    /// The folders (by their path in the trash) that are open to show what is in them
    pub open: std::collections::HashSet<PathBuf>,
    pub confirm: Confirm,
    /// Where the buttons were drawn, by name (the tests click them)
    pub rects: Vec<(String, eframe::egui::Rect)>,
}

impl View {
    /// Read the list again.
    pub fn refresh(&mut self, root: &Path) {
        self.items = list(root);
        self.loaded = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time;
    use crate::vault::Vault;
    use test_dir::TestDir;

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    /// `.trash/<day>/<rest>` as the code builds it.
    fn trashed(day: &str, rest: &str) -> PathBuf {
        Path::new(TRASH_DIR).join(day).join(rest)
    }

    // spec: VAULT-056
    #[test]
    fn vault_056_the_list_has_the_newest_day_first_and_only_what_the_dated_trash_holds() {
        let d = TestDir::new("trash-list");
        let outside = TestDir::new("trash-list-outside");
        put(&outside, "Behind.md", "x\n");
        put(&d, ".trash/2026-11-14/a/Note.md", "x\n");
        put(&d, ".trash/2026-11-10/Old.md", "x\n");
        fs::create_dir_all(d.join(".trash/2026-11-14/Empty folder")).unwrap();
        put(&d, ".trash/Direct.md", "x\n");
        put(&d, ".trash/not-a-date/x.md", "x\n");
        put(&d, ".trash/2026-13-45/y.md", "x\n");
        crate::fsutil::must_link(&outside.join("Behind.md"), &d.join(".trash/2026-11-14/Link.md"));
        crate::fsutil::must_link(&outside, &d.join(".trash/2026-11-14/Linked folder"));
        let shown: Vec<(PathBuf, PathBuf, bool)> = list(&d).into_iter().map(|i| (i.rel, i.orig, i.is_dir)).collect();
        let (new, old) = ("2026-11-14", "2026-11-10");
        assert_eq!(
            shown,
            [
                (trashed(new, "a/Note.md"), Path::new("a").join("Note.md"), false),
                (trashed(new, "Empty folder"), PathBuf::from("Empty folder"), true),
                (trashed(new, "Link.md"), PathBuf::from("Link.md"), false),
                (trashed(new, "Linked folder"), PathBuf::from("Linked folder"), false),
                (trashed(old, "Old.md"), PathBuf::from("Old.md"), false),
            ],
            "newest day first, then by name; an old entry directly in .trash and a folder that is no date are not listed; a link is an item and is not followed"
        );
        assert_eq!(list(&d)[0].day, day_number(new).unwrap());
    }

    // spec: VAULT-056
    #[test]
    fn vault_056_a_trash_folder_that_is_a_link_is_not_looked_into() {
        let d = TestDir::new("trash-link");
        let outside = TestDir::new("trash-link-outside");
        put(&outside, "2000-01-01/Elsewhere.md", "x\n");
        crate::fsutil::must_link(&outside, &d.join(".trash"));
        assert!(list(&d).is_empty());
        assert_eq!(empty_old(&d, 30, time::today(), &no_lock(), &stay()), Emptied::default());
        assert!(outside.join("2000-01-01/Elsewhere.md").exists(), "nothing behind the link was removed");
    }

    // spec: VAULT-056
    #[test]
    fn vault_056_the_days_left_count_down_to_the_day_it_is_emptied() {
        let day = day_number("2026-11-15").unwrap();
        assert_eq!(days_left(day, 30, day), Some(30));
        assert_eq!(days_left(day, 30, day + 29), Some(1));
        assert_eq!(days_left(day, 30, day + 30), Some(0));
        assert_eq!(days_left(day, 30, day + 99), Some(0), "late is not negative");
        assert_eq!(days_left(day, 0, day), None, "off: never");
        assert_eq!(day_number("2026-02-29"), None, "no such day");
        assert_eq!(day_name(day), "2026-11-15");
    }

    // spec: VAULT-057
    #[test]
    fn vault_057_restore_puts_an_item_back_at_its_old_path_and_the_links_to_it_work_again() {
        let d = TestDir::new("trash-restore");
        put(&d, "Notes/Plan.md", "# Plan\n");
        put(&d, "Index.md", "See [[Plan]]\n");
        let mut v = Vault::open(&d).unwrap();
        let plan = Path::new("Notes").join("Plan.md");
        assert_eq!(v.backlinks(&plan).len(), 1);
        v.trash(crate::git::TreeGuard::shared_test(), &plan).unwrap();
        assert!(v.resolve("Plan", Some(Path::new("Index.md"))).is_none(), "while it is in the trash the link finds nothing");
        let items = list(&d);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].orig, plan);
        assert_eq!(v.restore(crate::git::TreeGuard::shared_test(), &items[0].rel).unwrap(), plan);
        assert_eq!(fs::read_to_string(d.join(&plan)).unwrap(), "# Plan\n");
        assert_eq!(v.resolve("Plan", Some(Path::new("Index.md"))), Some(plan.clone()), "the link finds it again");
        assert_eq!(v.backlinks(&plan).len(), 1);
        assert!(list(&d).is_empty(), "nothing is left in the trash, and no empty folder of it");
        assert!(!d.join(TRASH_DIR).join(items[0].rel.components().nth(1).unwrap()).exists(), "the day folder is gone with its last item");
    }

    // spec: VAULT-057
    #[test]
    fn vault_057_restore_when_the_path_is_taken_replaces_nothing_and_the_item_stays() {
        let d = TestDir::new("trash-taken");
        put(&d, "a/Note.md", "the old one\n");
        let mut v = Vault::open(&d).unwrap();
        let note = Path::new("a").join("Note.md");
        v.trash(crate::git::TreeGuard::shared_test(), &note).unwrap();
        put(&d, "a/Note.md", "the new one\n");
        v.rescan();
        let item = list(&d).remove(0);
        let e = v.restore(crate::git::TreeGuard::shared_test(), &item.rel).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{e}");
        assert!(e.to_string().contains("already there"), "{e}");
        assert_eq!(fs::read_to_string(d.join(&note)).unwrap(), "the new one\n", "the file in the way is untouched");
        assert_eq!(fs::read_to_string(d.join(&item.rel)).unwrap(), "the old one\n", "the trashed copy is still in the trash");
        assert_eq!(list(&d), [item]);
    }

    // spec: VAULT-058
    #[test]
    fn vault_058_a_day_is_emptied_when_it_is_the_set_number_of_days_old_by_a_frozen_clock() {
        let d = TestDir::new("trash-empty");
        let _clock = time::pin_now(time::parse_fake_now("2026-11-15T10:00:00").unwrap());
        let today = time::today();
        for age in [0, 1, 29, 30, 31, 100] {
            put(&d, &format!(".trash/{}/Age {age}.md", day_name(today - age)), "x\n");
        }
        put(&d, ".trash/Direct.md", "x\n");
        put(&d, ".trash/not-a-date/x.md", "x\n");
        put(&d, &format!(".trash/{}/Future.md", day_name(today + 5)), "x\n");
        let done = empty_old(&d, 30, today, &no_lock(), &stay());
        assert_eq!(done.days, [day_name(today - 30), day_name(today - 31), day_name(today - 100)], "the days that are 30 or more days old, newest first");
        assert_eq!(done.error, None);
        let left: Vec<String> = list(&d).iter().map(|i| i.orig.to_string_lossy().into_owned()).collect();
        assert_eq!(left, ["Future.md", "Age 0.md", "Age 1.md", "Age 29.md"], "today, newer and 29 days old stay, also a day ahead of the clock");
        assert!(d.join(".trash/Direct.md").exists() && d.join(".trash/not-a-date/x.md").exists(), "only date folders are emptied");
        // a shorter time, a day later: the clock moves on
        let _later = time::pin_now(time::now() + 86_400);
        let done = empty_old(&d, 1, time::today(), &no_lock(), &stay());
        assert_eq!(done.days, [day_name(today), day_name(today - 1), day_name(today - 29)], "everything up to yesterday, as the day has changed");
    }

    // spec: VAULT-058
    #[test]
    fn vault_058_with_the_setting_turned_off_nothing_is_emptied() {
        let d = TestDir::new("trash-off");
        put(&d, ".trash/2000-01-01/Old.md", "x\n");
        assert_eq!(empty_old(&d, 0, time::today(), &no_lock(), &stay()), Emptied::default());
        assert!(d.join(".trash/2000-01-01/Old.md").exists());
        assert_eq!(empty_old(&d, 30, time::today(), &no_lock(), &stay()).days, ["2000-01-01"], "and with a number of days it goes");
    }

    // spec: VAULT-058
    #[test]
    fn vault_058_emptying_a_day_never_follows_a_link_in_it() {
        let d = TestDir::new("trash-empty-link");
        let outside = TestDir::new("trash-empty-link-outside");
        put(&outside, "Behind.md", "x\n");
        put(&d, ".trash/2000-01-01/Old.md", "x\n");
        crate::fsutil::must_link(&outside, &d.join(".trash/2000-01-01/Linked folder"));
        assert_eq!(empty_old(&d, 30, time::today(), &no_lock(), &stay()).days, ["2000-01-01"]);
        assert!(!d.join(".trash/2000-01-01").exists());
        assert!(outside.join("Behind.md").exists(), "what the link pointed at is untouched");
    }

    // spec: CFG-092
    #[test]
    fn cfg_092_the_default_is_thirty_days_and_not_written_off_is_kept() {
        use crate::vault_state::VaultSettings;
        let s = VaultSettings::default();
        assert_eq!(s.trash_empty_days, 30);
        assert!(!serde_json::to_string(&s).unwrap().contains("trash_empty_days"), "the default is left out of the file");
        let off = VaultSettings { trash_empty_days: 0, ..Default::default() };
        let text = serde_json::to_string(&off).unwrap();
        assert!(text.contains("\"trash_empty_days\":0"), "{text}");
        assert_eq!(serde_json::from_str::<VaultSettings>(&text).unwrap().trash_empty_days, 0);
        assert_eq!(serde_json::from_str::<VaultSettings>("{}").unwrap().trash_empty_days, 30, "a file without it reads as the default");
        assert_eq!(serde_json::from_str::<VaultSettings>("{\"trash_empty_days\":7}").unwrap().trash_empty_days, 7);
    }

    /// The only date folder of `root` (made by the trashing of today).
    fn day_dir(root: &Path) -> PathBuf {
        day_folders(root).remove(0).1
    }

    // spec: VAULT-059
    #[test]
    fn vault_059_a_folder_trashed_whole_is_one_item_with_its_origin_even_when_its_name_was_taken() {
        let d = TestDir::new("trash-whole");
        put(&d, "proj/a.md", "aa\n");
        put(&d, "proj/deep/b.md", "bbb\n");
        let mut v = Vault::open(&d).unwrap();
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("proj")).unwrap();
        put(&d, "proj/c.md", "c\n");
        v.rescan();
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("proj")).unwrap();
        let items = list(&d);
        assert_eq!(items.len(), 2, "one item per folder, not one per file: {items:?}");
        for item in &items {
            assert_eq!(item.orig, Path::new("proj"), "both came from proj, also the one that is `proj (2)` in the trash");
            assert!(item.is_dir && item.whole.is_some());
        }
        let first = items.iter().find(|i| i.rel.ends_with("proj")).unwrap();
        let second = items.iter().find(|i| i.rel.ends_with("proj (2)")).unwrap();
        let (w1, w2) = (first.whole.as_ref().unwrap(), second.whole.as_ref().unwrap());
        assert_eq!((w1.count, w1.bytes), (2, 7), "{w1:?}");
        assert_eq!((w2.count, w2.bytes), (1, 2));
        let origs: Vec<PathBuf> = w1.children.iter().map(|c| c.orig.clone()).collect();
        assert_eq!(origs, [Path::new("proj").join("a.md"), Path::new("proj").join("deep").join("b.md")], "the files of a folder name the place they restore to");
        // the folder of the second one is put back first; the first then finds its name taken and stays
        assert_eq!(v.restore_to(crate::git::TreeGuard::shared_test(), &second.rel, &second.orig).unwrap(), Path::new("proj"));
        assert_eq!(fs::read_to_string(d.join("proj").join("c.md")).unwrap(), "c\n");
        let e = v.restore_to(crate::git::TreeGuard::shared_test(), &first.rel, &first.orig).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{e}");
        assert_eq!(list(&d).len(), 1, "it stays in the trash");
    }

    // spec: VAULT-059, VAULT-057
    #[test]
    fn vault_059_the_manifest_goes_with_the_last_folder_and_the_day_with_the_manifest() {
        let d = TestDir::new("trash-manifest-tidy");
        put(&d, "proj/a.md", "a\n");
        put(&d, "other/b.md", "b\n");
        let mut v = Vault::open(&d).unwrap();
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("proj")).unwrap();
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("other")).unwrap();
        let day = day_dir(&d);
        let manifest = || fs::read_to_string(day.join(MANIFEST)).unwrap();
        assert!(manifest().contains("proj") && manifest().contains("other"), "{}", manifest());
        let items = list(&d);
        let proj = items.iter().find(|i| i.orig == Path::new("proj")).unwrap();
        v.restore_to(crate::git::TreeGuard::shared_test(), &proj.rel, &proj.orig).unwrap();
        assert!(!manifest().contains("proj") && manifest().contains("other"), "the folder that is back is forgotten: {}", manifest());
        // a file out of a folder that is whole: the folder stays while something is in it, and is forgotten when it is empty
        let other = list(&d).remove(0);
        let child = other.whole.as_ref().unwrap().children[0].clone();
        assert_eq!(v.restore_to(crate::git::TreeGuard::shared_test(), &child.rel, &child.orig).unwrap(), Path::new("other").join("b.md"));
        assert!(!day.exists(), "the folder, the manifest and the day are gone with the last file");
        assert!(list(&d).is_empty());
    }

    // spec: VAULT-059
    #[test]
    fn vault_059_a_trash_without_a_manifest_or_with_a_bad_one_lists_files_as_before() {
        let d = TestDir::new("trash-manifest-bad");
        let outside = TestDir::new("trash-manifest-outside");
        // an entry of an older Shale: no manifest
        put(&d, ".trash/2026-11-14/old/Note.md", "x\n");
        // a day whose manifest is not JSON, one that names what is not there, one that climbs out, one that names a link
        put(&d, ".trash/2026-11-13/garbage/Note.md", "x\n");
        put(&d, ".trash/2026-11-13/.shale-trash.json", "{ not json");
        put(&d, ".trash/2026-11-12/real/Note.md", "x\n");
        put(&d, ".trash/2026-11-12/.shale-trash.json", r#"{"folders":[{"trashed":"gone","orig":"gone"},{"trashed":"real","orig":"../../escape"},{"trashed":"../2026-11-13","orig":"x"}]}"#);
        put(&d, ".trash/2026-11-11/.shale-trash.json", r#"{"folders":[{"trashed":"link","orig":"link"}]}"#);
        put(&outside, "Behind.md", "x\n");
        crate::fsutil::must_link(&outside, &d.join(".trash/2026-11-11/link"));
        let items = list(&d);
        let shown: Vec<(PathBuf, bool)> = items.iter().map(|i| (i.orig.clone(), i.whole.is_some())).collect();
        let note = |dir: &str| (Path::new(dir).join("Note.md"), false);
        assert_eq!(shown, [note("old"), note("garbage"), note("real"), (PathBuf::from("link"), false)], "no folder is whole: nothing in a manifest is believed that is not a plain folder of its day; the manifest file is no item");
        assert!(!items.iter().any(|i| i.rel.ends_with(MANIFEST)));
    }

    // spec: VAULT-060
    #[test]
    fn vault_060_totals_count_files_links_and_empty_folders_and_their_size() {
        let d = TestDir::new("trash-totals");
        let outside = TestDir::new("trash-totals-outside");
        put(&outside, "Big.md", "0123456789");
        put(&d, ".trash/2026-11-14/a/One.md", "12345\n");
        put(&d, ".trash/2026-11-14/Two.md", "ab\n");
        fs::create_dir_all(d.join(".trash/2026-11-14/Empty")).unwrap();
        crate::fsutil::must_link(&outside, &d.join(".trash/2026-11-14/Linked"));
        put(&d, ".trash/2026-11-14/.shale-trash.json", "{}");
        fs::create_dir_all(d.join(".trash/2026-11-10")).unwrap();
        put(&d, ".trash/Direct.md", "not counted\n");
        let t = totals(&d);
        assert_eq!(t.items, 4, "One, Two, the empty folder and the link; not the manifest, the empty day or Direct.md");
        assert!(t.bytes >= 9, "{t:?}");
        assert_eq!(totals(&TestDir::new("trash-totals-none")), Totals::default());
    }

    // spec: VAULT-060
    #[test]
    fn vault_060_empty_all_removes_every_day_but_not_what_is_no_day_and_never_follows_a_link() {
        let d = TestDir::new("trash-empty-all");
        let outside = TestDir::new("trash-empty-all-outside");
        put(&outside, "Behind.md", "x\n");
        let today = time::today();
        put(&d, &format!(".trash/{}/Today.md", day_name(today)), "x\n");
        put(&d, &format!(".trash/{}/Future.md", day_name(today + 3)), "x\n");
        put(&d, ".trash/2000-01-01/Old.md", "x\n");
        put(&d, ".trash/2000-01-01/.shale-trash.json", "{}");
        crate::fsutil::must_link(&outside, &d.join(".trash/2000-01-01/Linked"));
        put(&d, ".trash/Direct.md", "x\n");
        put(&d, ".trash/not-a-date/x.md", "x\n");
        let done = empty_all(&d, &no_lock(), &stay());
        assert_eq!(done.error, None);
        assert_eq!(done.days.len(), 3, "every day, today's and a day ahead of the clock too: {:?}", done.days);
        assert!(list(&d).is_empty());
        assert!(d.join(".trash/Direct.md").exists() && d.join(".trash/not-a-date/x.md").exists());
        assert!(outside.join("Behind.md").exists(), "what the link pointed at is untouched");
        assert_eq!(empty_all(&d, &no_lock(), &stay()), Emptied::default(), "nothing more to do");
    }

    /// A lock that no vault has, and a vault that was not left: the way the older tests empty the trash.
    fn no_lock() -> TreeLock {
        TreeLock::default()
    }

    fn stay() -> AtomicBool {
        AtomicBool::new(false)
    }

    /// The date folders of `.trash/` that are there.
    fn days_there(root: &Path) -> Vec<String> {
        let mut found: Vec<String> = fs::read_dir(root.join(TRASH_DIR)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        found.sort();
        found
    }

    // spec: SYNC-146, VAULT-060
    #[test]
    fn sync_146_the_trash_is_emptied_one_date_folder_at_a_time_under_the_lock_and_the_lock_is_free_after_each() {
        let d = TestDir::new("trash-held-steps");
        put(&d, ".trash/2000-01-01/Old.md", "x\n");
        put(&d, ".trash/2000-01-02/Old.md", "x\n");
        let tree = TreeLock::for_vault(&d);
        let takes = tree.takes();
        // the break: take the lock once for the whole job (move `hold_in_steps` out of the loop of `empty_days`)
        let done = empty_all(&d, &tree, &stay());
        assert_eq!(done.error, None);
        assert_eq!(done.days.len(), 2);
        assert_eq!(tree.takes() - takes, 2, "once for each date folder");
        assert!(tree.try_hold().is_some(), "and let go at the end");
    }

    // spec: SYNC-146, VAULT-060
    #[test]
    fn sync_146_a_job_that_finds_the_lock_held_removes_nothing_until_it_is_let_go() {
        let d = TestDir::new("trash-held-wait");
        put(&d, ".trash/2000-01-01/Old.md", "x\n");
        put(&d, ".trash/2000-01-02/Old.md", "x\n");
        let tree = TreeLock::for_vault(&d);
        let sync = tree.try_hold().unwrap();
        let (job_tree, job_root) = (tree.clone(), d.to_path_buf());
        let job = std::thread::spawn(move || empty_all(&job_root, &job_tree, &stay()));
        crate::ui_test_support::poll_until("the job waits for the lock", || tree.waits() >= 1);
        // the break: remove the date folders before the lock is taken
        assert_eq!(days_there(&d), ["2000-01-01", "2000-01-02"], "nothing was removed while the lock was held");
        drop(sync);
        let done = job.join().unwrap();
        assert_eq!((done.error, done.days.len()), (None, 2));
        assert!(days_there(&d).is_empty());
    }

    // spec: SYNC-146, VAULT-060
    #[test]
    fn sync_146_a_job_stops_when_the_vault_is_left_and_names_what_it_did_not_empty() {
        let d = TestDir::new("trash-held-left");
        put(&d, ".trash/2000-01-01/Old.md", "x\n");
        let tree = TreeLock::for_vault(&d);
        let sync = tree.try_hold().unwrap();
        let left = AtomicBool::new(true);
        // the break: leave out the look at `left` in `hold_in_steps` (the job then waits as long as the lock is held)
        let done = empty_old(&d, 30, time::today(), &tree, &left);
        assert!(done.error.is_some_and(|e| e.contains("still in the trash")) && done.days.is_empty());
        assert_eq!(days_there(&d), ["2000-01-01"]);
        drop(sync);
    }

    // spec: SYNC-146
    #[test]
    fn sync_146_the_lock_of_another_vault_empties_nothing() {
        let (d, other) = (TestDir::new("trash-held-this"), TestDir::new("trash-held-other"));
        put(&d, ".trash/2000-01-01/Old.md", "x\n");
        let done = empty_all(&d, &TreeLock::for_vault(&other), &stay());
        assert!(done.error.is_some() && done.days.is_empty());
        assert_eq!(days_there(&d), ["2000-01-01"]);
    }
    // ----- the manifest of a day, saved by another program meanwhile (DATA-032, VAULT-059, #1433) -----

    fn entry(trashed: &str) -> FolderEntry {
        FolderEntry { trashed: trashed.into(), orig: format!("from/{trashed}") }
    }

    fn manifest_text(entries: &[FolderEntry]) -> String {
        serde_json::to_string_pretty(&Manifest { folders: entries.to_vec() }).unwrap()
    }

    fn manifest_of(path: &Path) -> Vec<String> {
        serde_json::from_slice::<Manifest>(&fs::read(path).unwrap()).unwrap().folders.into_iter().map(|e| e.trashed).collect()
    }

    // spec: DATA-032, VAULT-059
    #[test]
    fn data_032_a_manifest_that_another_program_saves_meanwhile_keeps_its_entries_and_gets_the_new_one() {
        use crate::vault::race_tests::{hidden_in, saves, their_moments};
        for plain in [false, true] {
            let d = TestDir::new(&format!("trash-manifest-race-{plain}"));
            let day_rel = Path::new(".trash").join("2026-01-02");
            let day = d.join(&day_rel);
            fs::create_dir_all(&day).unwrap();
            if !plain && !shale_fsio::exchange_supported(&day) {
                continue;
            }
            let file = day.join(MANIFEST);
            fs::write(&file, manifest_text(&[entry("a")])).unwrap();
            // the break: in `change_manifest` replace the `write_file_bytes(...)` call by `fsutil::write_atomic_in(root, &path, text.as_bytes())?` (the unchecked write): their entry is gone
            let armed = their_moments(&file, &[saves(&manifest_text(&[entry("a"), entry("t")]))], plain, 0);
            note_folder(crate::git::TreeGuard::shared_test(), &d, &day_rel, Path::new("b"), Path::new("from/b"));
            drop(armed);
            assert_eq!(manifest_of(&file), ["a", "t", "b"], "plain {plain}");
            assert!(hidden_in(&day).is_empty());
        }
    }

    // spec: DATA-032, VAULT-059
    #[test]
    fn data_032_a_manifest_that_cannot_be_parsed_is_kept_beside_and_a_new_one_is_started() {
        let d = TestDir::new("trash-manifest-broken");
        let day_rel = Path::new(".trash").join("2026-01-02");
        let day = d.join(&day_rel);
        fs::create_dir_all(&day).unwrap();
        fs::write(day.join(MANIFEST), "{ not json").unwrap();
        // the break: in `stored_state` answer the unparsable manifest with `Ok((None, Vec::new()))` and no `fsutil::keep_beside` call: it is replaced and its text is gone
        note_folder(crate::git::TreeGuard::shared_test(), &d, &day_rel, Path::new("b"), Path::new("from/b"));
        assert_eq!(manifest_of(&day.join(MANIFEST)), ["b"]);
        let kept: Vec<PathBuf> = fs::read_dir(&day).unwrap().map(|e| e.unwrap().path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(&format!("{MANIFEST}.broken-"))).collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(fs::read_to_string(&kept[0]).unwrap(), "{ not json");
    }

    // spec: DATA-032, VAULT-059, SEC-056
    #[test]
    fn data_032_a_manifest_that_cannot_be_parsed_is_not_moved_through_a_linked_trash() {
        let d = TestDir::new("trash-manifest-link");
        let behind = TestDir::new("trash-manifest-link-behind");
        let day_rel = Path::new(".trash").join("2026-01-02");
        fs::create_dir_all(behind.join("2026-01-02")).unwrap();
        fs::write(behind.join("2026-01-02").join(MANIFEST), "{ not json").unwrap();
        if !crate::test_links::link_dir(&behind, &d.join(".trash")) {
            return;
        }
        // the break: in `fsutil::keep_beside` delete the `ensure_no_links(root, path)?` line: the manifest behind the link is renamed (the write of a new one is refused by `write_file_bytes` anyway), so `names` no longer holds only the manifest
        assert!(change_manifest(crate::git::TreeGuard::shared_test(), &d, &day_rel, |mut e| {
            e.push(entry("b"));
            Some(e)
        })
        .is_err());
        let names: Vec<String> = fs::read_dir(behind.join("2026-01-02")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, [MANIFEST], "nothing was moved or written behind the link");
        assert_eq!(fs::read_to_string(behind.join("2026-01-02").join(MANIFEST)).unwrap(), "{ not json");
    }

    // spec: DATA-032, VAULT-059
    #[test]
    fn data_032_the_manifest_is_removed_only_when_it_still_holds_what_was_read() {
        let d = TestDir::new("trash-manifest-remove");
        let day_rel = Path::new(".trash").join("2026-01-02");
        let day = d.join(&day_rel);
        fs::create_dir_all(&day).unwrap();
        let file = day.join(MANIFEST);
        fs::write(&file, manifest_text(&[entry("a")])).unwrap();
        let theirs = manifest_text(&[entry("a"), entry("t")]);
        let mut runs = 0;
        // another program saves in the moment between the read and the removal (here: while the change is worked out)
        // the break: in `change_manifest` delete the `Ok(now) if now != *read => continue` arm (the manifest of the other program is removed)
        change_manifest(crate::git::TreeGuard::shared_test(), &d, &day_rel, |_| {
            runs += 1;
            if runs == 1 {
                fs::write(&file, &theirs).unwrap();
                Some(Vec::new())
            } else {
                None
            }
        })
        .unwrap();
        assert_eq!(runs, 2, "the change is made again on their version");
        assert_eq!(fs::read_to_string(&file).unwrap(), theirs, "their manifest stays");
        // unchanged: removed
        change_manifest(crate::git::TreeGuard::shared_test(), &d, &day_rel, |_| Some(Vec::new())).unwrap();
        assert!(!file.exists());
    }
}
