//! One layout proposal written into the vault (EXT-096 to EXT-101): find the note by its identity (EXT-099), plan which
//! sections are new or changed, run the files of those (EXT-101), merge (EXT-097), keep the person's version as a copy when
//! they edited an owned part (EXT-098) and write the note below the add-on's account folder with the vault's checked
//! paths. Runs on the background writer of the add-on's notes (EXT-118), which holds no `Vault`: it works on the vault's folder and
//! hands the final text back, so the window keeps its index in step.
//!
//! The files of the sections that changed are fetched first, with no lock and with nothing written into the vault; then the vault's lock is
//! taken, the note is found and read again, planned again on that text, the files are placed, the person's version is kept when they edited an
//! owned part and the note is written, all in one hold (#1377). A note that changed meanwhile is merged as it is now, never as it was.

use super::files::{self, Fetch, Fetched, Placed, Target};
use super::find::{self, Index};
use super::merge::{merge, plan, Options, Plan};
use super::parse::Existing;
use super::scalar::identity_text;
use crate::addons::layout::Month;
use crate::git::TreeGuard;
use crate::media::dedup::Reuse;
use shale_source_protocol::{LayoutProposal, NoteLayout};
use std::path::{Path, PathBuf};

/// What the write needs to know beyond the proposal.
pub struct Ctx<'a> {
    pub layout: &'a NoteLayout,
    /// The account's folder, vault-relative and already checked (ADDON-006).
    pub account: &'a Path,
    /// Runs a file request; `None`: the add-on has no connection for files, so a proposal that needs a file is refused.
    pub fetch: Option<&'a dyn Fetch>,
    /// The account's cap per file, in bytes.
    pub max_file_bytes: u64,
    /// The account and the id of the item when the proposal is a part after the first (EXT-096): it names no identity, and the
    /// note it appends to must be there already.
    pub item: Option<(&'a str, &'a str)>,
    /// Scans the family's folder again, for an index that names a note that is gone (EXT-118); none: the entry is only dropped.
    pub rescan: Option<&'a dyn Fn() -> Index>,
    /// Takes the vault's lock (SYNC-013) for the write: the note is read again, merged and written inside one hold, never during a download
    /// (EXT-097, #1377). It may wait, and says why when it gives up (the writer's epoch is over).
    pub hold: &'a dyn Fn() -> Result<TreeGuard, String>,
    /// A folder of Shale outside the vault where the downloads wait for the lock (#1377); the write makes a folder of its own below it and removes it.
    pub scratch: &'a Path,
    /// The texts that Shale's reading failed on (DATA-034): a note that holds one is never written over, nor are files placed for it.
    pub failed: &'a crate::vault::FailedTexts,
}

/// How often the note is read and planned again when it changed, or needs a file that was not fetched, between the fetch and the write.
pub const ROUNDS: usize = 3;

/// A lock that is free, for the tests that write without a window (a test that wants a held lock builds its own).
#[cfg(test)]
pub fn free_hold() -> Result<TreeGuard, String> {
    Ok(crate::git::TreeLock::default().hold())
}

/// What became of the note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    New,
    Changed,
    /// The finished text is the note's text: nothing is written.
    Unchanged,
    /// The note has the frozen key: nothing is written (ZAM-048).
    Frozen,
    /// The note's check line was written by a newer Shale: nothing is written, and the person is told once per run how many notes were left (OWN-003).
    Foreign,
}

/// The result of one write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The note, vault-relative.
    pub path: PathBuf,
    pub change: Change,
    /// The places where the person's version was kept: a block below a part, or a copy of the whole note (OWN-009, OWN-019, EXT-098).
    pub conflicts: u32,
    /// Files that were not saved because they repeat an earlier one (EXT-101).
    pub files_skipped: u32,
    /// What the note holds now when this write wrote it (`New`, `Changed`): the window puts it into the vault's index (EXT-118).
    pub text: Option<String>,
}

/// What the vault holds for the identity right now: the note and its text.
struct Located {
    path: Option<PathBuf>,
    text: Option<String>,
}

/// Whether `text` carries the identity (a note that lost its front matter, or is another note now, does not).
fn carries(layout: &NoteLayout, text: &str, identity: &[String]) -> bool {
    find::identity_of(layout, &crate::markdown::front_matter_values(text)).is_some_and(|i| i == identity)
}

/// The note of `identity` as the vault holds it now. The note the index names is read, and it must still carry the identity: a note that is
/// gone, lost its front matter or is another note now is forgotten, the family's folder is scanned once, and what the scan finds is the truth
/// (EXT-118). A file that is not found is no reason to replace it: the new note gets a free name and the old file stays as it is (#1390).
fn locate(layout: &NoteLayout, ctx: &Ctx, index: &mut Index, identity: &[String]) -> Result<Located, String> {
    let mut rescanned = false;
    loop {
        let known = index.get(identity).cloned();
        if let Some(p) = &known {
            // read as a note: the text has no byte order mark, so its front matter is seen (#1479)
            match crate::vault::read_note_file(p).map(|(text, _)| text) {
                Ok(text) if carries(layout, &text, identity) => return Ok(Located { path: Some(p.clone()), text: Some(text) }),
                Ok(_) => index.forget(identity, p),
                Err(_) if !p.is_file() => index.forget(identity, p),
                Err(e) => return Err(format!("could not read {}: {e}", p.display())),
            }
        }
        match (known.is_some() && !rescanned, ctx.rescan) {
            (true, Some(scan)) => {
                *index = scan();
                rescanned = true;
            }
            _ => return Ok(Located { path: None, text: None }),
        }
    }
}

/// A note that holds a text Shale's reading failed on is refused (DATA-034): an `Err`, so the proposal stays in the ledger and is written when the note reads again.
fn refuse_failed(ctx: &Ctx, root: &Path, found: &Located) -> Result<(), String> {
    match (&found.path, &found.text) {
        (Some(path), Some(text)) => ctx.failed.refuse(&path.strip_prefix(root).unwrap_or(path).display().to_string(), text),
        _ => Ok(()),
    }
}

/// Copy the note `note` whole, as it is now (`old`), beside it as `Name (conflict …).md` (OWN-019), the name of a conflict copy of the sync, so that everything that skips conflict
/// copies skips this one. A copy of the same bytes that is there already (a write that crashed after the copy) is the copy: no second one is made (OWN-018). The caller
/// holds the vault's lock.
pub fn keep_copy(tree: &TreeGuard, root: &Path, note: &Path, old: &str) -> Result<(), String> {
    tree.covers(root).map_err(|e| e.to_string())?;
    let name = note.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let same = |dir: &Path| {
        std::fs::read_dir(dir).into_iter().flatten().flatten().any(|f| {
            let n = f.file_name().to_string_lossy().into_owned();
            crate::conflict::original_of(&n).is_some_and(|(_, base)| base == name) && crate::fsutil::read(f.path()).is_ok_and(|b| b == old.as_bytes())
        })
    };
    if note.parent().is_some_and(same) {
        return Ok(());
    }
    let copy = crate::git::conflict_name(note, &crate::git::stamp_now(), |p| p.exists());
    crate::vault::write_path(root, &copy).map_err(|e| format!("could not keep your version as {}: {e}", copy.display()))?;
    crate::fsutil::create_new(&copy, old.as_bytes()).map_err(|e| format!("could not keep your version as {}: {e}", copy.display()))
}

/// The note as read, planned and placed.
struct Prepared {
    path: Option<PathBuf>,
    old_text: Option<String>,
    existing: Option<Existing>,
    opts: Options,
    plan: Plan,
    place_abs: PathBuf,
    dir: PathBuf,
    rel_dir: String,
}

/// What one write works on.
struct Job<'a> {
    root: &'a Path,
    ctx: &'a Ctx<'a>,
    proposal: &'a LayoutProposal,
    identity: Vec<String>,
    /// What names the item among all of the vault, for the record of its files (EXT-415).
    item: String,
    month: Month,
    folder_value: Option<String>,
}

fn prepare(job: &Job, found: Located) -> Result<Prepared, String> {
    let Job { root, ctx, proposal, month, .. } = *job;
    let folder_value = job.folder_value.as_deref();
    let layout = ctx.layout;
    let Located { path, text } = found;
    // (a note that carries the identity but is no note of the layout is left as it is, never replaced, #1393)
    let existing = match &text {
        Some(t) => Some(Existing::parse(layout, t).ok_or_else(|| format!("{} carries the identity of this item but is not a note of the layout: it is left as it is", path.as_deref().unwrap_or(root).display()))?),
        None => None,
    };
    // (a part after the first only appends its sections to the note the first part wrote: the note must be there)
    if ctx.item.is_some() && path.is_none() {
        return Err("a part after the first of a note needs the note its first part wrote".into());
    }
    // (an update makes no note: one that is not there now, because the person deleted or moved it away, stays as it is, EXT-312)
    if proposal.update_only && path.is_none() {
        return Err("the note is not there any more: an update does not make it again".into());
    }
    let opts = Options { append: ctx.item.is_some(), ..Options::default() };
    let plan = plan(layout, proposal, existing.as_ref(), &opts);
    // the note's place comes first: its files folder is named like it (ADR-0058 §3)
    let place_abs = match &path {
        Some(p) => p.clone(),
        None => root.join(find::new_path(root, ctx.account, month, &proposal.name, folder_value, files::longest_file(proposal))?),
    };
    let note_name = place_abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (dir, rel_dir) = find::files_dir(root, ctx.account, month, folder_value, &note_name);
    Ok(Prepared { path, old_text: text, existing, opts, plan, place_abs, dir, rel_dir })
}

enum Attempt {
    Done(Written),
    /// The note changed since it was read, or needs a file that was not fetched: read it again.
    Again,
}

/// Write the note of `proposal` (checked against the layout already). `index` finds the note of an item and learns the
/// notes of this batch.
pub fn write(root: &Path, ctx: &Ctx, index: &mut Index, proposal: &LayoutProposal) -> Result<Written, String> {
    let layout = ctx.layout;
    let identity = match ctx.item {
        Some((account, id)) => find::identity_of_ids(layout, account, id).ok_or("layout: the identity cannot be told from the account and the id")?,
        None => find::identity_of_proposal(layout, proposal).ok_or("layout: the proposal names no identity")?,
    };
    let month = find::parse_month(&proposal.month).ok_or("layout: the month is not YYYY-MM")?;
    let folder_value = layout.files_folder_key.as_deref().and_then(|k| proposal.keys.iter().find(|x| x.key == k)).and_then(|k| identity_text(&k.value));
    let item = serde_json::json!([crate::vault::rel_to_string(ctx.account), layout.family_name(), identity]).to_string();
    let job = Job { root, ctx, proposal, identity, item, month, folder_value };
    let mut got = Fetched::new(ctx.scratch)?;
    for _ in 0..ROUNDS {
        // no lock: what the plan needs is downloaded (SYNC-013), and nothing is written into the vault
        let found = locate(layout, ctx, index, &job.identity)?;
        refuse_failed(ctx, root, &found)?;
        let p = prepare(&job, found)?;
        // what the files may link in the vault is read here too, outside the lock (IMP-101, #1531): under it a file is only linked after one `stat`
        let mut reuse = Reuse::Never;
        if !p.plan.frozen {
            let target = Target { root, dir: &p.dir, rel_dir: &p.rel_dir, item: &job.item, max_bytes: ctx.max_file_bytes };
            files::fetch(ctx.fetch, &target, proposal, &p.plan.fetch, &mut got)?;
            reuse = files::prove(&target, proposal, &p.plan.fetch, &got);
        }
        // the lock: the note is read again and planned on what it holds now
        let guard = (ctx.hold)()?;
        if let Attempt::Done(w) = commit(&guard, &job, index, &got, &reuse)? {
            return Ok(w);
        }
    }
    Err("the note changed again and again while its files were fetched: nothing was written, the next run tries again".into())
}

/// Replace the note `rel`, which held the bytes `read` when it was merged, with `text` in the form `form` of that read (a byte order mark or an encoding, #1479),
/// **only if it still holds `read`** (`vault::replace_file_bytes`, #1432). The comparison is with the bytes that were read, never with the text encoded again: the text has
/// no mark, so its bytes would never match a marked file. False: another program saved it since, its version stays and nothing was written (the caller reads it
/// again). A note that was deleted meanwhile is an error and is not made again: nothing is written, and the next run decides as it does for any note it does not find.
fn replace_note(tree: &TreeGuard, root: &Path, rel: &Path, read: &[u8], text: &str, form: Option<crate::vault::NoteForm>) -> Result<bool, String> {
    let bytes = crate::vault::encode_note(text, form).map_err(|e| format!("could not write {}: {e}", rel.display()))?;
    match crate::vault::replace_file_bytes(tree, root, rel, read, &bytes) {
        Ok(crate::vault::BytesWrite::Written) => Ok(true),
        Ok(crate::vault::BytesWrite::Changed { .. }) => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(format!("{} was deleted while it was written: nothing was written", rel.display())),
        Err(e) => Err(format!("could not write {}: {e}", rel.display())),
    }
}

/// The part of [`write`] that holds the vault's lock (`tree` is the proof, and it must be the lock of this vault, SYNC-145): read again, plan again, place the
/// files, keep the person's version, write the note.
fn commit(tree: &TreeGuard, job: &Job, index: &mut Index, got: &Fetched, reuse: &Reuse) -> Result<Attempt, String> {
    let Job { root, ctx, proposal, .. } = *job;
    tree.covers(root).map_err(|e| e.to_string())?;
    let layout = ctx.layout;
    let found = locate(layout, ctx, index, &job.identity)?;
    // (read again under the lock: nothing is placed, kept or written for a note whose text failed)
    refuse_failed(ctx, root, &found)?;
    let p = prepare(job, found)?;
    let rel_of = |abs: &Path| abs.strip_prefix(root).map(Path::to_path_buf).map_err(|_| format!("{} is not in the vault", abs.display()));
    if p.plan.frozen {
        let path = rel_of(p.path.as_deref().unwrap_or(root))?;
        return Ok(Attempt::Done(Written { path, change: if p.plan.foreign { Change::Foreign } else { Change::Frozen }, conflicts: 0, files_skipped: 0, text: None }));
    }
    let target = Target { root, dir: &p.dir, rel_dir: &p.rel_dir, item: &job.item, max_bytes: ctx.max_file_bytes };
    let done = match files::place(tree, &target, proposal, &p.plan.fetch, got, reuse)? {
        Placed::Done(d) => d,
        Placed::Missing => return Ok(Attempt::Again),
    };
    let (resolved, files_skipped) = (done.resolved, done.skipped);
    let merged = merge(layout, proposal, p.existing.as_ref(), &resolved, &p.opts);
    if p.old_text.as_deref() == Some(merged.text.as_str()) {
        return Ok(Attempt::Done(Written { path: rel_of(&p.place_abs)?, change: Change::Unchanged, conflicts: 0, files_skipped, text: None }));
    }
    let place_rel = rel_of(&p.place_abs)?;
    let mut conflicts = 0;
    // the bytes of the note on disk that were compared and their form (a byte order mark or an encoding), which the write keeps (#1479)
    let mut on_disk = None;
    if let Some(old) = &p.old_text {
        // what is on disk right now is what was merged: a note saved since is read again, never replaced
        let now = crate::vault::read_note_bytes(&p.place_abs).map_err(|e| format!("could not read {}: {e}", place_rel.display()))?;
        if now.text != *old {
            return Ok(Attempt::Again);
        }
        on_disk = Some((now.bytes, now.form));
        // a part of unknown state is replaced: the note is copied whole first, in its own write (OWN-017, OWN-018)
        if merged.copy {
            keep_copy(tree, root, &p.place_abs, old)?;
            conflicts = 1;
        }
        conflicts += merged.blocks;
    }
    let abs = crate::vault::abs_checked_in(root, &place_rel).map_err(|e| format!("{}: {e}", place_rel.display()))?;
    // a note the add-on makes has `created:` and `modified:` when it is made (VAULT-069): from the source (the ticket's own `created:` and
    // `updated:`), else the month folder, else now; the add-on keeps owning the keys it names, the dates are the host's
    let mut text = merged.text;
    let change = if let Some((read, form)) = &on_disk {
        // only if the note still holds the bytes that were merged: a save in the moment since the comparison above is not replaced (#1432)
        if !replace_note(tree, root, &place_rel, read, &text, *form)? {
            return Ok(Attempt::Again);
        }
        Change::Changed
    } else {
        if let Some(stamped) = crate::note_props::stamp(&place_rel, &text, None, crate::time::now()) {
            // the same proposal over the stamped note: its keys in the order of the layout and the fingerprint of what it owns now (`created:` may be
            // an owned key), so a later proposal that changes nothing makes the same text and writes nothing
            // (the stamped note is Shale's: every part of it is, OWN-017)
            let opts = Options { trust: true, ..p.opts.clone() };
            text = Existing::parse(layout, &stamped).map_or(stamped.clone(), |e| merge(layout, proposal, Some(&e), &resolved, &opts).text);
        }
        if let Some(dir) = abs.parent() {
            crate::fsutil::make_dirs_in(root, dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        }
        // a note that holds a NUL is never written (#1487)
        crate::vault::check_note_text(&text).map_err(|e| format!("could not write {}: {e}", place_rel.display()))?;
        crate::fsutil::create_new(&abs, text.as_bytes()).map_err(|e| format!("could not write {}: {e}", place_rel.display()))?;
        Change::New
    };
    index.insert(job.identity.clone(), p.place_abs);
    Ok(Attempt::Done(Written { path: place_rel, change, conflicts, files_skipped, text: Some(text) }))
}
