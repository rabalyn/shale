//! The one-time move of existing vaults into the addons folder (ADDON-020 to ADDON-024, ADDON-027
//! to ADDON-029, ADR-0058 §5). **The one module that moves a note of a source** (ADDON-024): the
//! sync and the other code of a source never move, trash or delete one, and a test scans for it.
//!
//! - [`plan`] finds the notes (by the settings and by type) and the files that go with each;
//! - [`journal`] is the record in the vault's device-local state that lets the next start resume; **it is written before each step** (ADDON-043);
//! - [`open_links`] is the list of notes whose links could not be rewritten, tried again at every start and with Move now (ADDON-042);
//! - this file runs the plan: each note to `<source>/<YYYY>/<MM>/`, each file to `<source>/data/<YYYY>/<MM>/<note> files/`,
//!   a file another note embeds copied, never an overwrite (DATA-013), a failed step named and tried again. The files move
//!   one by one, each with its line in the journal, and the vault is scanned and **every link rewritten once at the end** with the
//!   routine of rename (VAULT-013, VAULT-016), not once per note (ADDON-038). A crash before that pass leaves red path links that the
//!   next run repairs first.
//!
//! The run is a function of the vault's folder ([`run`]), made for a background job (JOB-001): it
//! looks at the cancel token between two notes and reports progress. The window decides when it runs,
//! holds the syncs back, makes the commit and writes the marker ([`MOVE_VERSION`], ADDON-027).

pub mod consent;
pub mod journal;
pub mod open_links;
pub mod plan;
pub mod preview;
pub mod retry;

use self::journal::Journal;
use self::open_links::Open;
use self::plan::{FileMove, Item};
use self::retry::Retry;
use crate::addons::layout;
use crate::addons::path::addon_path;
use crate::busy::Cancel;
use crate::git::TreeGuard;
use crate::source_folders::Source;
use crate::vault::{rel_to_string, LinkSnapshot, Vault};
use crate::vault_state::VaultSettings;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The version of the move that the vault's settings hold once the files are moved (ADDON-027): a Shale that
/// finds a higher one in a vault knows the vault is laid out in a way it does not (ADDON-028).
pub const MOVE_VERSION: u32 = 1;

/// The subject of the commit, or of the history snapshot, that holds the move (ADDON-023).
pub const COMMIT_SUBJECT: &str = "Move source folders into addons/";

/// What the move needs to know of the settings; the window collects it.
#[derive(Clone, Debug)]
pub struct Inputs {
    pub settings: VaultSettings,
    /// `chat_archive_folder`: always below the addons folder, never an old vault folder (ADDON-039).
    pub chat: String,
    /// The web clipper's folder below the addons folder, when the clip target is this vault (ADDON-039).
    pub clips: Option<String>,
    /// The folder of the last saved post (`last_social_folder`), vault-relative until the move.
    pub social: String,
}

/// A note or file that stays where it is, and why (ADDON-022).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unmoved {
    pub path: PathBuf,
    pub why: String,
}

/// What a run did.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub notes: usize,
    pub files: usize,
    /// Files copied, not moved, because another note embeds them (counted in `files` too).
    pub copied: usize,
    pub unmoved: Vec<Unmoved>,
    /// Where each moved note and file went: (from, to), vault-relative; the window follows its open tabs with it.
    pub moves: Vec<(PathBuf, PathBuf)>,
    /// The originals of the files in `moves` that were copied, not moved: they stay for good, so no open buffer follows them (#1372).
    pub kept: Vec<PathBuf>,
    /// The notes whose links were rewritten.
    pub rewritten: Vec<PathBuf>,
    /// Problems with links that are not in the list of open links (a drawing that could not be rewritten, an original that could not be removed), with the reason.
    pub link_problems: Vec<Unmoved>,
    /// The notes whose links still name an old place after the run, with the reason (kept in the device-local state and tried again, ADDON-042).
    pub open_links: Vec<Open>,
    /// The list of open links was damaged and was kept as this file (ADDON-042).
    pub open_broken: Option<PathBuf>,
    pub cancelled: bool,
    /// The files that could not be moved and are tried again (kept in the device-local state).
    pub retry: Vec<Retry>,
    /// An interrupted run was found and taken up again (ADDON-023).
    pub resumed: bool,
    /// The Import dialog's memory of the last folders is cleared: it was a vault folder, and is now a free subfolder.
    pub forget_import_folders: bool,
    /// Nothing of the sources is left outside the addons folder: the marker is written (ADDON-027).
    pub complete: bool,
}

impl Report {
    /// The line the person reads (ADDON-020, ADDON-022, ADDON-042).
    pub fn line(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        // a run that only tried the open links again does not say "Moved 0 notes"
        if self.notes > 0 || self.files > 0 || self.open_links.is_empty() || !self.unmoved.is_empty() || self.cancelled {
            let mut s = format!("Moved {} note{} and {} file{} into the addons folder", self.notes, plural(self.notes), self.files, plural(self.files));
            if self.copied > 0 {
                s.push_str(&format!(" ({} copied because another note uses {})", self.copied, if self.copied == 1 { "it" } else { "them" }));
            }
            parts.push(s);
        }
        if self.resumed {
            parts.push("An interrupted move was taken up again first".into());
        }
        if self.cancelled {
            parts.push("Cancelled; the rest is moved the next time".into());
        }
        if !self.unmoved.is_empty() {
            let names: Vec<String> = self.unmoved.iter().take(3).map(|u| format!("“{}” ({})", rel_to_string(&u.path), u.why)).collect();
            let more = self.unmoved.len().saturating_sub(3);
            parts.push(format!(
                "{} could not be moved and stay{} where {}: {}{}. They are tried again at the next start, or with Move now",
                self.unmoved.len(),
                if self.unmoved.len() == 1 { "s" } else { "" },
                if self.unmoved.len() == 1 { "it is" } else { "they are" },
                names.join(", "),
                if more > 0 { format!(" and {more} more") } else { String::new() }
            ));
        }
        if !self.open_links.is_empty() {
            let notes: Vec<&Path> = {
                let mut seen: Vec<&Path> = Vec::new();
                for o in &self.open_links {
                    if !seen.contains(&o.note.as_path()) {
                        seen.push(o.note.as_path());
                    }
                }
                seen
            };
            let names: Vec<String> = notes
                .iter()
                .take(3)
                .map(|n| {
                    let why = self.open_links.iter().find(|o| o.note == *n).map(|o| o.why.as_str()).unwrap_or_default();
                    format!("“{}” ({})", rel_to_string(n), why)
                })
                .collect();
            let more = notes.len().saturating_sub(3);
            parts.push(format!(
                "The links in {} note{} could not all be updated: {}{}. They are tried again at the next start, or with Move now, and nothing else waits for them",
                notes.len(),
                plural(notes.len()),
                names.join(", "),
                if more > 0 { format!(" and {more} more") } else { String::new() }
            ));
        }
        if !self.link_problems.is_empty() {
            parts.push(format!("The links of {} note{} could not all be updated", self.link_problems.len(), plural(self.link_problems.len())));
        }
        if let Some(kept) = &self.open_broken {
            parts.push(format!("The list of open links was damaged and was kept as {}", kept.display()));
        }
        parts.join(". ")
    }

    /// Nothing was moved, copied or left behind, and no link is open.
    pub fn is_idle(&self) -> bool {
        self.notes == 0 && self.files == 0 && self.unmoved.is_empty() && !self.cancelled && self.open_links.is_empty() && self.open_broken.is_none()
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// Whether the vault's settings say that a newer Shale moved the sources (ADDON-028): this one does not know
/// that layout and writes nothing into the sources.
pub fn needs_update(settings: &VaultSettings) -> bool {
    settings.addons_moved > MOVE_VERSION
}

/// Whether the move has run in this vault (ADDON-027): the old folders are no source folders any more.
pub fn is_moved(settings: &VaultSettings) -> bool {
    settings.addons_moved >= MOVE_VERSION
}

/// `2026-12-01 Hello` → (`2026-12-01 `, `Hello`); a name without a date has no prefix.
fn split_date(stem: &str) -> (&str, &str) {
    let b = stem.as_bytes();
    let dated = b.len() > 11 && b[..10].iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() }) && b[10] == b' ';
    if dated {
        stem.split_at(11)
    } else {
        ("", stem)
    }
}

/// Run the move in the vault at `root`: find what is outside the addons folder (a vault can be moved again and again: a run that finds
/// nothing does nothing) and move it. `skip` are notes with unsaved edits in the window: they stay and are named. The cancel token is looked at
/// between two notes; `progress(done, total)` is called before each. An interrupted earlier run is taken up first (ADDON-023).
pub fn run(tree: &TreeGuard, root: &Path, inputs: &Inputs, skip: &HashSet<PathBuf>, cancel: &Cancel, progress: &dyn Fn(usize, usize)) -> Result<Report, String> {
    // the list of open links first: one that cannot be read stops the run before anything is opened or changed (ADDON-042)
    let loaded = open_links::load(root)?;
    let (mut journal, left) = Journal::open(root).map_err(|e| format!("The journal of the move could not be written: {e}"))?;
    let mut vault = Vault::open_existing(root).map_err(|e| format!("The vault could not be read: {e}"))?;
    let mut report = Report { resumed: !left.done.is_empty() || !left.copies.is_empty() || left.removed > 0, open_broken: loaded.broken.clone(), ..Default::default() };
    let before = loaded.entries.clone();
    let mut open = loaded.entries;
    // the interrupted run may have moved a note of the list and stopped before it wrote the list again
    move_entries(&mut open, &left.done);
    // originals of files that crossed a mount, removed at the end when the copy is there and no link names them (ADDON-042)
    let mut originals: Vec<(PathBuf, PathBuf)> = Vec::new();
    if !left.done.is_empty() || !left.copies.is_empty() {
        // a note that cannot be rewritten becomes an open entry: it blocks nothing, the next start tries again (ADDON-042)
        let repaired = repair_links(tree, &mut vault, &left.done, &left.copies);
        for c in repaired.rewritten {
            if !report.rewritten.contains(&c) {
                report.rewritten.push(c);
            }
        }
        for e in repaired.open {
            open_links::add(&mut open, e);
        }
        originals.extend(left.done.iter().cloned());
    }
    // the open links of earlier runs, tried again
    follow_open(tree, &mut vault, &mut open, &mut originals, &mut report);
    // the links as they are before the first file moves; the one pass at the end rewrites them (ADDON-038)
    let snapshot = vault.link_snapshot();
    let mut batch = Batch::default();
    // the files that the last run could not move or did not reach, with the notes that did move: tried again first
    for r in files_left(root, &left) {
        let f = FileMove { from: r.from.clone(), copy: r.copy };
        if !vault.notes.contains_key(&r.note) {
            continue;
        }
        match move_file(tree, &mut vault, &mut journal, &r.note, &f, &r.files_dir, &mut batch) {
            Ok(Some(target)) => {
                report.files += 1;
                report.copied += usize::from(f.copy);
                if f.copy {
                    report.kept.push(f.from.clone());
                }
                report.moves.push((f.from.clone(), target));
            }
            Ok(None) => {}
            Err(e) => {
                report.unmoved.push(Unmoved { path: f.from.clone(), why: e.to_string() });
                report.retry.push(r);
            }
        }
    }
    let plan = plan::make(&vault, inputs);
    let total = plan.items.len();
    for (i, item) in plan.items.iter().enumerate() {
        if cancel.is_cancelled() {
            report.cancelled = true;
            break;
        }
        progress(i, total);
        if skip.contains(&item.from) {
            report.unmoved.push(Unmoved { path: item.from.clone(), why: "it has unsaved edits".into() });
            continue;
        }
        move_item(tree, &mut vault, inputs, item, &mut journal, &mut report, &mut batch);
    }
    #[cfg(test)]
    {
        if crash_before_links() {
            return Err("stopped before the links were rewritten".into());
        }
    }
    // an entry that stayed open names its note and its new place where they are now, when this run moved them (ADDON-042)
    move_entries(&mut open, &batch.moves);
    finish(tree, &mut vault, snapshot, batch, &mut report, &mut open, &mut originals);
    remove_originals(tree, &mut vault, &originals, &open, &mut report);
    // the old folder of a source that has one (the saved posts), once nothing of it is left outside the addons folder; the chat
    // and clip settings are global and always below the addons folder, so they name no old folder (ADDON-039)
    let after = plan::make(&vault, inputs);
    for old in &plan.olds {
        if after.items.iter().any(|i| i.source == old.source) {
            continue;
        }
        remove_empty_folders(root, Path::new(&old.folder));
    }
    // the folders the moved chat and clip notes left empty
    let moved_from: HashSet<&Path> = plan.items.iter().filter(|i| matches!(i.source, Source::Chat | Source::Clips)).map(|i| i.from.as_path()).collect();
    for (from, _) in report.moves.iter().filter(|(from, _)| moved_from.contains(from.as_path())) {
        remove_empty_parents(root, from);
    }
    report.forget_import_folders = report.notes > 0 && !report.cancelled;
    report.complete = !report.cancelled && after.items.is_empty() && report.unmoved.is_empty();
    // the list of open links is written and synced before the journal goes: when it cannot be kept, the journal stays (ADDON-042)
    if open != before || report.open_broken.is_some() {
        open_links::write(root, &open).map_err(|e| format!("The list of open links could not be kept: {e}. The journal is kept and the next start tries again."))?;
    }
    report.open_links = open;
    retry::write(root, &report.retry).map_err(|e| format!("The list of what could not be moved could not be kept: {e}"))?;
    journal.finish();
    Ok(report)
}

/// The files to take up before the plan, each once: those of the list of the last run ([`retry`]) and those that go with a note an interrupted run moved
/// and that it had not reached (ADDON-043: the plan does not look at a note below the addons folder). Not one whose new file is there already: its links
/// and its original are the repair's ([`repair_links`], [`remove_originals`]), and a second copy must not be made.
fn files_left(root: &Path, left: &journal::Left) -> Vec<Retry> {
    let is_there =
        |r: &Retry| left.done.iter().any(|(from, to)| *from == r.from && root.join(to).is_file()) || left.copies.iter().any(|(from, to, note)| *from == r.from && note.as_ref().is_none_or(|n| *n == r.note) && root.join(to).is_file());
    let mut out: Vec<Retry> = Vec::new();
    for r in retry::read(root).into_iter().chain(left.files.iter().cloned()) {
        if !is_there(&r) && !out.iter().any(|o| o.note == r.note && o.from == r.from) {
            out.push(r);
        }
    }
    out
}

/// What the run moved on disk and has not told the links of yet (ADDON-038).
#[derive(Default)]
pub(in crate::addons) struct Batch {
    /// Notes and files that changed their path: (from, to). Every link to `from` is made to point at `to`.
    pub(in crate::addons) moves: Vec<(PathBuf, PathBuf)>,
    /// Files copied for a moved note whose original stays: (the note, from, the copy). Only that note's links follow.
    copies: Vec<(PathBuf, PathBuf, PathBuf)>,
    /// The files that crossed a mount, as (original, copy): the original is removed once the copy is there with the same bytes and no link names it.
    removals: Vec<(PathBuf, PathBuf)>,
}

/// The one pass after the files moved: scan the vault once, rewrite every link to a moved note or file (VAULT-016), point the moved
/// notes at the copies of the files others embed. A note that could not be rewritten becomes an entry of the open links (ADDON-042); the
/// originals of the files that crossed a mount are handed on to [`remove_originals`] (ADDON-038).
fn finish(tree: &TreeGuard, vault: &mut Vault, snapshot: LinkSnapshot, batch: Batch, report: &mut Report, open: &mut Vec<Open>, originals: &mut Vec<(PathBuf, PathBuf)>) {
    if batch.moves.is_empty() && batch.copies.is_empty() && batch.removals.is_empty() {
        return;
    }
    let targets = snapshot.targets();
    let update = vault.finish_moves(tree, snapshot, &batch.moves, true);
    for c in update.changed {
        if !report.rewritten.contains(&c) {
            report.rewritten.push(c);
        }
    }
    let moved: HashMap<&Path, &Path> = batch.moves.iter().map(|(f, t)| (f.as_path(), t.as_path())).collect();
    let crossed: HashSet<&Path> = batch.removals.iter().map(|(f, _)| f.as_path()).collect();
    for (note, from, copy) in &batch.copies {
        if let Err(e) = retarget(tree, vault, note, from, copy) {
            // (a note that is gone since is no failure)
            if e.kind() != io::ErrorKind::NotFound {
                let was = batch.moves.iter().find(|(_, t)| t == note).map(|(f, _)| f.clone()).unwrap_or_else(|| note.clone());
                open_links::add(open, Open { note: note.clone(), old: from.clone(), new: copy.clone(), was, cross: false, why: e.to_string() });
            }
        }
    }
    for (path, why) in std::mem::take(&mut vault.failed_rewrites) {
        let mut recorded = false;
        if vault.has_linker(&path) {
            for (src, wants) in &targets {
                if moved.get(src.as_path()).map_or(src.as_path(), |t| *t) != path.as_path() {
                    continue;
                }
                for w in wants {
                    if let Some(t) = moved.get(w.as_path()) {
                        open_links::add(open, Open { note: path.clone(), old: w.clone(), new: t.to_path_buf(), was: src.clone(), cross: crossed.contains(w.as_path()), why: why.clone() });
                        recorded = true;
                    }
                }
            }
        }
        if !recorded {
            report.link_problems.push(Unmoved { path, why });
        }
    }
    originals.extend(batch.removals.iter().cloned());
}

/// Whether a note or drawing of the vault has a link that resolves to `path`.
fn is_named(vault: &Vault, path: &Path) -> bool {
    vault.notes.values().map(|n| &**n).chain(vault.drawings.values()).any(|n| n.resolved.iter().flatten().any(|r| r.as_path() == path))
}

/// A file that was to be moved loses its original only when its copy is there with the same bytes and no link names the original: a note still
/// pointing at it, or an open entry for it, keeps it (ADDON-042). An original that is not removed now is tried again by a later run.
fn remove_originals(tree: &TreeGuard, vault: &mut Vault, candidates: &[(PathBuf, PathBuf)], open: &[Open], report: &mut Report) {
    if tree.covers(&vault.root).is_err() {
        return;
    }
    let mut removed = false;
    for (from, to) in candidates {
        let (a, b) = (vault.root.join(from), vault.root.join(to));
        if from == to || !a.is_file() || !b.is_file() || crate::git::drives::refuse_write(&vault.root, &a).is_err() || open.iter().any(|o| o.old == *from) || is_named(vault, from) || !same_bytes(&a, &b).unwrap_or(false) {
            continue;
        }
        match fs::remove_file(&a) {
            Ok(()) => removed = true,
            Err(e) => report.link_problems.push(Unmoved { path: from.clone(), why: format!("the original could not be removed: {e}") }),
        }
    }
    if removed {
        vault.rescan();
    }
}

/// Let the entries follow the files of `moves` (from, to): the note and its new place are named where they are now; `was` stays.
fn move_entries(open: &mut [Open], moves: &[(PathBuf, PathBuf)]) {
    for e in open {
        if let Some((_, t)) = moves.iter().find(|(f, _)| *f == e.note) {
            e.note = t.clone();
        }
        if let Some((_, t)) = moves.iter().find(|(f, _)| *f == e.new) {
            e.new = t.clone();
        }
    }
}

/// Try the open links of earlier runs again (ADDON-042). An entry is dropped when it was rewritten, when no link names the old path any more (the person
/// changed it), or when nothing is left to follow. Every other entry stays with its reason, and nothing is rewritten that could be a wrong target:
/// not a link to a place that is not there any more, and not a link to an old place that holds something else now.
/// A note that was renamed or removed since is looked for: the links that still name the old path are repaired wherever they are, and an entry is made
/// for each note that cannot be rewritten. A note with an entry of its own for that old path is not among them: its entry says where its link goes.
fn follow_open(tree: &TreeGuard, vault: &mut Vault, open: &mut Vec<Open>, originals: &mut Vec<(PathBuf, PathBuf)>, report: &mut Report) {
    let mut kept: Vec<Open> = Vec::new();
    let rewritten = |report: &mut Report, list: Vec<PathBuf>| {
        for c in list {
            if !report.rewritten.contains(&c) {
                report.rewritten.push(c);
            }
        }
    };
    let own: HashSet<(PathBuf, PathBuf)> = open.iter().map(|e| (e.note.clone(), e.old.clone())).collect();
    for mut e in std::mem::take(open) {
        let (old, new) = (vault.root.join(&e.old), vault.root.join(&e.new));
        if !vault.has_linker(&e.note) {
            // gone or renamed since: a rename does not repair the red links of the note, so the notes that still name the old place are looked for;
            // not when the old file is still there (a copy: other notes embed the original on purpose), unless it is the original of a file that
            // crossed a mount and the copy is the same
            if new.is_file() && (!old.is_file() || (e.cross && same_bytes(&old, &new).unwrap_or(false))) {
                let naming: Vec<PathBuf> = vault.notes.keys().chain(vault.drawings.keys()).filter(|p| vault.names_old(p, p, &e.old) && !own.contains(&((*p).clone(), e.old.clone()))).cloned().collect();
                for note in naming {
                    let r = vault.repair_moved_scoped(tree, &[(e.old.clone(), e.new.clone())], &[], Some(&note));
                    rewritten(report, r.rewritten);
                    for f in r.failed {
                        open_links::add(&mut kept, Open { note: f.note.clone(), old: e.old.clone(), new: e.new.clone(), was: f.note, cross: e.cross, why: f.why });
                    }
                }
            }
            if e.cross {
                originals.push((e.old.clone(), e.new.clone()));
            }
            continue;
        }
        let names = vault.names_old(&e.note, &e.was, &e.old);
        if !new.is_file() {
            if names {
                e.why = format!("“{}” is not there any more (moved again or removed), so nothing is pointed at it; the entry is kept", rel_to_string(&e.new));
                kept.push(e);
            }
            continue;
        }
        if old.is_file() && !same_bytes(&old, &new).unwrap_or(false) {
            // something else lies at the old place, or the new file was edited since a copy: nothing is rewritten, and the person is told while the link names it
            if names {
                e.why = format!("“{}” and “{}” differ; point the link at the one you mean", rel_to_string(&e.old), rel_to_string(&e.new));
                kept.push(e);
            }
            continue;
        }
        let r = vault.repair_moved_scoped(tree, &[(e.old.clone(), e.new.clone())], &[(e.note.clone(), e.was.clone())], Some(&e.note));
        match r.failed.into_iter().next() {
            Some(f) => {
                e.why = f.why;
                kept.push(e);
            }
            None if r.rewritten.is_empty() && vault.names_old(&e.note, &e.was, &e.old) => {
                e.why = format!("a link to “{}” could not be pointed at “{}”; the entry is kept", rel_to_string(&e.old), rel_to_string(&e.new));
                kept.push(e);
            }
            None => {
                rewritten(report, r.rewritten);
                if e.cross {
                    originals.push((e.old.clone(), e.new.clone()));
                }
            }
        }
    }
    *open = kept;
}

/// What [`repair_links`] found.
#[derive(Default)]
pub(crate) struct Repaired {
    /// Notes that could not be rewritten, as open links.
    pub(crate) open: Vec<Open>,
    pub(crate) rewritten: Vec<PathBuf>,
}

/// After an interrupted run (the files moved, the links may not have followed): every link that names a moved path by its old place is
/// pointed at the new place with the journal's pairs, so two files of the same name in different notes keep their own (ADDON-038); what is
/// still red then is fixed with the file's name (LINK-012), as the window does when it opens such a note. A note that could not be rewritten is
/// returned as an open link, not as a failure that stops the run (ADDON-042). The originals of files that crossed a mount are not removed here:
/// the run does it once no link names them ([`remove_originals`]). A file that was copied because another note embeds it has a `copy` line, not a
/// `done` line: its original always stays and only the note it was copied for is pointed at the copy.
pub(crate) fn repair_links(tree: &TreeGuard, vault: &mut Vault, done: &[(PathBuf, PathBuf)], copies: &[(PathBuf, PathBuf, Option<PathBuf>)]) -> Repaired {
    let mut out = Repaired::default();
    let was_of = |note: &Path| done.iter().find(|(_, t)| t == note).map(|(f, _)| f.clone()).unwrap_or_else(|| note.to_path_buf());
    let r = vault.repair_moved(tree, done);
    out.rewritten = r.rewritten;
    for f in r.failed {
        for (old, new) in f.pairs {
            let cross = vault.root.join(&old).is_file() && vault.root.join(&new).is_file();
            open_links::add(&mut out.open, Open { was: was_of(&f.note), note: f.note.clone(), old, new, cross, why: f.why.clone() });
        }
    }
    // the moved note of a copy points at the copy (the retarget a crash skipped); a note that already does has no link left to change
    for (from, copy, note) in copies {
        if let Some(note) = note.as_ref().filter(|_| vault.root.join(copy).is_file()) {
            // (a note that is gone since is no failure: the vault would never get out of it)
            match retarget(tree, vault, note, from, copy) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => open_links::add(&mut out.open, Open { was: was_of(note), note: note.clone(), old: from.clone(), new: copy.clone(), cross: false, why: e.to_string() }),
            }
        }
    }
    let red: Vec<PathBuf> = vault.notes.iter().filter(|(_, n)| n.resolved.iter().any(Option::is_none)).map(|(p, _)| p.clone()).collect();
    for rel in red {
        let _ = vault.auto_fix_links(tree, &rel);
    }
    out
}

/// Take the empty folders below `folder` away, and `folder` itself when nothing is left in it. Only empty folders go; a folder
/// that holds anything stays whole.
fn remove_empty_folders(root: &Path, folder: &Path) {
    let abs = root.join(folder);
    if let Ok(read) = fs::read_dir(&abs) {
        for e in read.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                remove_empty_folders(root, &folder.join(e.file_name()));
            }
        }
    }
    // an empty folder may be the place of a drive that is away: it stays (DATA-064)
    if crate::git::drives::refuse_move(root, &abs).is_ok() {
        let _ = fs::remove_dir(&abs);
    }
}

/// Take the folders a note left away, from its folder up, while they are empty (never the vault itself).
fn remove_empty_parents(root: &Path, rel: &Path) {
    let mut dir = rel.parent();
    while let Some(d) = dir.filter(|d| !d.as_os_str().is_empty()) {
        if fs::remove_dir(root.join(d)).is_err() {
            break;
        }
        dir = d.parent();
    }
}

/// Move one note with its files, or record why it stays.
pub(in crate::addons) fn move_item(tree: &TreeGuard, vault: &mut Vault, inputs: &Inputs, item: &Item, journal: &mut Journal, report: &mut Report, batch: &mut Batch) {
    let stays = |report: &mut Report, path: &Path, why: String| report.unmoved.push(Unmoved { path: path.to_path_buf(), why });
    let root = vault.root.clone();
    let setting = item.source.setting_name();
    let checked = |value: &str| addon_path(&root, &inputs.settings.addons_folder, setting, value).map(|p| p.into_path_buf()).map_err(|e| e.to_string());
    let (notes_src, data_src) = match (checked(&item.notes_value), checked(&item.data_value)) {
        (Ok(n), Ok(d)) => (n, d),
        (Err(why), _) | (_, Err(why)) => return stays(report, &item.from, why),
    };
    let dir = match layout::notes_dir(&notes_src, None, item.month) {
        Ok(d) => d,
        Err(r) => return stays(report, &item.from, format!("{setting}: {r}")),
    };
    let data = layout::data_dir(&data_src, item.month);
    let stem = item.from.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (prefix, title) = split_date(&stem);
    let longest = item.files.iter().filter_map(|f| f.from.file_name()).map(|n| n.to_string_lossy().encode_utf16().count()).max().unwrap_or(0);
    let fitted = layout::fit_name(layout::platform_limit(), &root.join(&dir), &root.join(&data), longest, prefix, title, ".md");
    let name = layout::free_name(&root.join(&dir), &fitted, false);
    let to = dir.join(&name);
    // the record comes before the change: a line that cannot be written means the note is not moved (ADDON-043)
    let files_dir = layout::item_files_dir(&data_src, item.month, &name);
    if let Err(e) = journal.moving_note(&item.from, &to, &files_dir, &item.files) {
        return stays(report, &item.from, format!("the journal could not be written, so it was not moved: {e}"));
    }
    match vault.move_only(tree, &item.from, &to) {
        Ok(()) => {
            report.notes += 1;
            report.moves.push((item.from.clone(), to.clone()));
            batch.moves.push((item.from.clone(), to.clone()));
        }
        Err(e) => return stays(report, &item.from, e.to_string()),
    }
    for f in &item.files {
        match move_file(tree, vault, journal, &to, f, &files_dir, batch) {
            Ok(Some(target)) => {
                report.files += 1;
                if f.copy {
                    report.copied += 1;
                    report.kept.push(f.from.clone());
                }
                report.moves.push((f.from.clone(), target));
            }
            // the file went with an earlier note (it is gone from where the plan saw it)
            Ok(None) => {}
            Err(e) => {
                stays(report, &f.from, e.to_string());
                report.retry.push(Retry { note: to.clone(), files_dir: files_dir.clone(), from: f.from.clone(), copy: f.copy });
            }
        }
    }
}

/// Move `f` into `files_dir` (a folder of the vault, made when needed) or copy it when another note embeds it; the links
/// follow in the pass at the end ([`finish`]), told by `batch`. `note` is the moved note that gets the copy. Returns where it went;
/// None when it is not there to move.
pub(in crate::addons) fn move_file(tree: &TreeGuard, vault: &mut Vault, journal: &mut Journal, note: &Path, f: &FileMove, files_dir: &Path, batch: &mut Batch) -> io::Result<Option<PathBuf>> {
    let root = vault.root.clone();
    if !root.join(&f.from).is_file() {
        return Ok(None);
    }
    let name = f.from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let target = files_dir.join(layout::free_name(&root.join(files_dir), &name, false));
    if !f.copy {
        // the record comes first: when the line cannot be written the file is not moved (ADDON-043)
        journal.moving(&f.from, &target)?;
        // an atomic rename that never replaces, where the file system allows it; across a mount inside the vault (or an equivalent
        // refusal) the file is copied, checked and its source removed (ADR-0058 §5.4, owner decision 2026-12-02)
        let renamed = if rename_is_forced_to_fail() { Err(io::Error::from(io::ErrorKind::CrossesDevices)) } else { vault.move_only(tree, &f.from, &target) };
        match renamed {
            Ok(()) => {
                // from here on the file takes part in the link pass, whatever fails afterwards (ADDON-042)
                batch.moves.push((f.from.clone(), target.clone()));
                return Ok(Some(target));
            }
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
            Err(e) => return Err(e),
        }
    }
    // a file another note embeds, or one that cannot be renamed: copied, checked, and only then given its name
    let abs = vault.abs_checked(&target)?;
    if let Some(dir) = abs.parent() {
        crate::vault::write_path(&root, dir)?;
        crate::fsutil::make_dirs_in(&root, dir)?;
    }
    let tmp_rel = PathBuf::from(format!("{}{}", rel_to_string(&target), journal::TMP_SUFFIX));
    journal.copying(&tmp_rel)?;
    let tmp = root.join(&tmp_rel);
    crate::fsutil::copy_new(&root.join(&f.from), &tmp)?;
    if !same_bytes(&root.join(&f.from), &tmp)? {
        let _ = fs::remove_file(&tmp);
        return Err(io::Error::other("the copy differs from the original, so it was not kept"));
    }
    // the record comes before the copy takes its name; a line that cannot be written leaves nothing but the partial copy, which is removed
    let recorded = if f.copy { journal.copied(&f.from, &target, note) } else { journal.done(&f.from, &target) };
    let named = recorded.and_then(|()| crate::fsutil::rename_noreplace(&tmp, &abs));
    if let Err(e) = named {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    // the note and, for a file that was to be moved, every note that linked it, point at the copy in the pass at the end; the original of a
    // copied file stays, the other loses its source only then ([`finish`])
    if f.copy {
        batch.copies.push((note.to_path_buf(), f.from.clone(), target.clone()));
    } else {
        batch.moves.push((f.from.clone(), target.clone()));
        batch.removals.push((f.from.clone(), target.clone()));
    }
    Ok(Some(target))
}

#[cfg(test)]
thread_local! {
    /// A test makes the rename of a file fail as a mount would, to take the fallback (ADDON-022).
    pub(super) static FORCE_COPY_FALLBACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn rename_is_forced_to_fail() -> bool {
    FORCE_COPY_FALLBACK.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    /// A test stops the run after the files moved and before the links are rewritten, as a crash would (ADDON-038).
    pub(super) static CRASH_BEFORE_LINKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn crash_before_links() -> bool {
    CRASH_BEFORE_LINKS.with(std::cell::Cell::get)
}

#[cfg(not(test))]
fn rename_is_forced_to_fail() -> bool {
    false
}

/// Whether two files hold the same bytes (the size first, then in blocks).
fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    use io::Read;
    let (mut fa, mut fb) = (crate::fsutil::open_read(a)?, crate::fsutil::open_read(b)?);
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let n = fa.read(&mut ba)?;
        if n == 0 {
            return Ok(true);
        }
        fb.read_exact(&mut bb[..n])?;
        if ba[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

/// Point the links of the note `note` that resolve to `old` at `new`, in the form the routine of rename writes
/// (VAULT-016); no other note is touched.
fn retarget(tree: &TreeGuard, vault: &mut Vault, note: &Path, old: &Path, new: &Path) -> io::Result<()> {
    let Some(n) = vault.notes.get(note) else { return Ok(()) };
    let text = n.text.clone();
    let mut edits: Vec<(std::ops::Range<usize>, String)> = n
        .links
        .iter()
        .zip(&n.resolved)
        .filter(|(_, r)| r.as_deref() == Some(old))
        .map(|(l, _)| {
            let written = vault.link_text_for(&crate::markdown::written_target(&text, l), new, note);
            (l.target_range.clone(), crate::markdown::replace_target(&text, l, &written))
        })
        .collect();
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let stale = std::cell::Cell::new(false);
    vault.edit_note(tree, note, |current| {
        // the edit may run again when another program saved the note meanwhile: this run says whether it is stale
        stale.set(false);
        let mut out = current.to_string();
        // only when the note is still what the edits were made from
        if current != text {
            stale.set(true);
            return None;
        }
        for (range, new_text) in &edits {
            out.replace_range(range.clone(), new_text);
        }
        // a rewrite by the host is no edit of a part the rule of the person's own text keeps (OWN-013)
        Some(crate::note_rules::rewritten(current, &out))
    })?;
    if stale.get() {
        // not followed, so it must be listed, not forgotten
        return Err(io::Error::other("it was changed by another program meanwhile"));
    }
    Ok(())
}
