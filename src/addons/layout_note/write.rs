//! One layout proposal written into the vault (EXT-096 to EXT-101): find the note by its identity (EXT-099), plan which
//! sections are new or changed, run the files of those (EXT-101), merge (EXT-097), keep the person's version as a copy when
//! they edited an owned part (EXT-098) and write the note below the add-on's account folder with the vault's checked
//! paths. Runs on the background writer of the add-on's notes (EXT-118), which holds no `Vault`: it works on the vault's folder and
//! hands the final text back, so the window keeps its index in step.

use super::files::{self, Fetch, Target};
use super::find::{self, Index};
use super::merge::{merge, plan, Options};
use super::parse::Existing;
use super::scalar::identity_text;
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
}

/// The result of one write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The note, vault-relative.
    pub path: PathBuf,
    pub change: Change,
    /// Copies of the person's version that were kept (EXT-098).
    pub conflicts: u32,
    /// Files that were not saved because they repeat an earlier one (EXT-101).
    pub files_skipped: u32,
    /// What the note holds now when this write wrote it (`New`, `Changed`): the window puts it into the vault's index (EXT-118).
    pub text: Option<String>,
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
    // an index kept across batches may name a note that is gone or moved since (the person moved it, a retirement trashed it): the folder is
    // scanned again, once, and what it finds is the truth (EXT-118)
    let mut existing_path = index.get(&identity).cloned();
    if let Some(gone) = existing_path.clone().filter(|p| !p.is_file()) {
        index.forget(&identity, &gone);
        if let Some(scan) = ctx.rescan {
            *index = scan();
        }
        existing_path = index.get(&identity).cloned().filter(|p| p.is_file());
    }
    let old_text = match &existing_path {
        Some(p) => Some(crate::fsutil::read_to_string(p).map_err(|e| format!("could not read {}: {e}", p.display()))?),
        None => None,
    };
    let existing = old_text.as_deref().and_then(|t| Existing::parse(layout, t));
    // (a part after the first only appends its sections to the note the first part wrote: the note must be there)
    if ctx.item.is_some() && existing_path.is_none() {
        return Err("a part after the first of a note needs the note its first part wrote".into());
    }
    let opts = Options { append: ctx.item.is_some(), ..Options::default() };
    let plan = plan(layout, proposal, existing.as_ref(), &opts);
    let rel_of = |abs: &Path| abs.strip_prefix(root).map(Path::to_path_buf).map_err(|_| format!("{} is not in the vault", abs.display()));
    if plan.frozen {
        let path = rel_of(existing_path.as_deref().unwrap_or(root))?;
        return Ok(Written { path, change: Change::Frozen, conflicts: 0, files_skipped: 0, text: None });
    }
    // the note's place comes first: its files folder is named like it (ADR-0058 §3)
    let place_abs = match &existing_path {
        Some(p) => p.clone(),
        None => root.join(find::new_path(root, ctx.account, month, &proposal.name, folder_value.as_deref(), files::longest_file(proposal))?),
    };
    let note_name = place_abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (dir, rel_dir) = find::files_dir(root, ctx.account, month, folder_value.as_deref(), &note_name);
    let target = Target { root, dir: &dir, rel_dir: &rel_dir, max_bytes: ctx.max_file_bytes };
    let done = files::run(ctx.fetch, &target, proposal, &plan.fetch)?;
    let (resolved, files_skipped) = (done.resolved, done.skipped);
    let merged = merge(layout, proposal, existing.as_ref(), &resolved, &opts);
    if old_text.as_deref() == Some(merged.text.as_str()) {
        return Ok(Written { path: rel_of(&place_abs)?, change: Change::Unchanged, conflicts: 0, files_skipped, text: None });
    }
    let place_rel = rel_of(&place_abs)?;
    // the person changed what the add-on owns: their version is kept as a copy (EXT-098)
    let mut conflicts = 0;
    if let (Some(old), true) = (&old_text, merged.edited) {
        let copy = crate::git::numbered_name(&place_abs, &format!("my edit {}", crate::git::stamp_now()), |p| p.exists());
        crate::fsutil::ensure_no_links(root, &copy).map_err(|e| format!("could not keep your version as {}: {e}", copy.display()))?;
        crate::fsutil::create_new(&copy, old.as_bytes()).map_err(|e| format!("could not keep your version as {}: {e}", copy.display()))?;
        conflicts = 1;
    }
    let abs = crate::vault::abs_checked_in(root, &place_rel).map_err(|e| format!("{}: {e}", place_rel.display()))?;
    // a note the add-on makes has `created:` and `modified:` when it is made (VAULT-069): from the source (the ticket's own `created:` and
    // `updated:`), else the month folder, else now; the add-on keeps owning the keys it names, the dates are the host's
    let mut text = merged.text;
    let change = if old_text.is_some() {
        crate::fsutil::write_atomic_in(root, &abs, text.as_bytes()).map_err(|e| format!("could not write {}: {e}", place_rel.display()))?;
        Change::Changed
    } else {
        if let Some(stamped) = crate::note_props::stamp(&place_rel, &text, None, crate::time::now()) {
            // the same proposal over the stamped note: its keys in the order of the layout and the fingerprint of what it owns now (`created:` may be
            // an owned key), so a later proposal that changes nothing makes the same text and writes nothing
            text = Existing::parse(layout, &stamped).map_or(stamped.clone(), |e| merge(layout, proposal, Some(&e), &resolved, &opts).text);
        }
        if let Some(dir) = abs.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        }
        crate::fsutil::create_new(&abs, text.as_bytes()).map_err(|e| format!("could not write {}: {e}", place_rel.display()))?;
        Change::New
    };
    index.insert(identity, place_abs);
    Ok(Written { path: place_rel, change, conflicts, files_skipped, text: Some(text) })
}
