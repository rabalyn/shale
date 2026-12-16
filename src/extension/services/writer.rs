//! The background writer of an add-on's layout notes (EXT-118, #1058). After Allow a held backlog of hundreds of tickets used to be written on
//! the UI thread in one frame, each new note followed by a full scan of the vault, and the window froze for minutes. Now a thread writes them:
//! the UI thread hands the proposals over ([`Shared::hand_over`]), takes the outcomes that are finished ([`Shared::take`]) and keeps the
//! vault's index in step for each written note; the thread never touches `Vault`, `ShaleApp` or egui.
//!
//! What the thread owns is a **snapshot** ([`Snapshot`]): the vault's folder, the addons folder, the layout support of the add-on and the
//! shared [`AccountFolders`] (a table behind a `Mutex`, resolved at every write, so a rename in Settings is seen by the next note, ADDON-006). The
//! grant lives in the queue ([`Shared`]) and is read for each note. The per-family [`Index`] belongs to the thread alone (no lock): it is kept
//! across batches, dropped when the folders changed (a folder renamed, an account removed) and when the writer has been idle for [`INDEX_KEEP`].
//!
//! The queue lives in [`Shared`], which the [`Propose`](super::propose::Propose) of the add-on in the vault keeps; a [`Writer`] is the thread on
//! it. Dropping a writer (the vault is closed or another one opened) stops the thread **after the note it is writing**; what is unwritten stays
//! in the queue for the next writer of the same vault and is dropped with the queue otherwise.

use super::folders::AccountFolders;
use super::ledger::{Key, Ledger};
use super::propose::{Grant, Outcome};
use crate::addons::layout_note::files::Fetch;
use crate::addons::layout_note::find::Index;
use crate::addons::layout_note::write::{self as layout_write};
use crate::addons::layout_note::{check as layout_check, collide, link, Families};
use crate::addons::path::addon_path;
use crate::git::{TreeGuard, TreeLock};
use shale_source_protocol::{LayoutProposal, NoteLayout, VaultPropose};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long an idle writer keeps the indexes of the families: a person may move or add notes between two syncs, so what an index knew is
/// scanned again after a pause (EXT-118).
pub const INDEX_KEEP: Duration = Duration::from_secs(30);

/// What a layout proposal needs: the manifest's families, and the way to run the file requests of a proposal.
pub struct LayoutSupport {
    pub families: Families,
    pub fetch: Option<Arc<dyn Fetch>>,
    pub max_file_bytes: u64,
}

/// What became of one proposal, and the text the note holds now when the write wrote it (the window puts it into the vault's index).
pub struct Finished {
    pub outcome: Outcome,
    pub text: Option<String>,
}

#[derive(Default)]
struct Queue {
    /// Proposals handed over and not started, in the order they were sent (EXT-112).
    work: VecDeque<VaultPropose>,
    /// Finished and not taken by the window yet.
    done: VecDeque<Finished>,
    /// A note is being written (by the thread of the epoch that took it).
    busy: bool,
    /// The epoch of the thread that may work; a thread of another epoch ends after its note.
    epoch: u64,
    /// How many proposals were handed over and how many of them are finished, since the queue was last empty (the progress of EXT-015).
    total: usize,
    finished: usize,
    grant: Grant,
}

/// The queue between the window and the writer thread, with the one lock that guards it (never held while a note is written).
#[derive(Default)]
pub struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
    /// The source folders are being moved, or were moved by a newer Shale (ADDON-028): the writer starts no note, the proposals wait (#1389).
    paused: AtomicBool,
    /// How many times a family folder was scanned (the family index is scanned once across batches, EXT-118).
    scans: AtomicUsize,
    /// Counts the demands that the indexes be made again (a test stands in for a pause of [`INDEX_KEEP`]).
    expired: AtomicU64,
    /// How often the writer found the vault's lock taken.
    #[cfg(test)]
    lock_waits: AtomicUsize,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    /// Hands `items` to the writer, under `grant` (what the person allowed now).
    pub fn hand_over(&self, items: Vec<VaultPropose>, grant: &Grant) {
        let mut q = lock(&self.q);
        q.total += items.len();
        q.work.extend(items);
        q.grant = grant.clone();
        self.cv.notify_all();
    }

    /// Pauses the writer (no new note is started) or lets it go on; what waits stays queued and is written when it goes on (ADDON-028, #1389).
    pub fn set_paused(&self, paused: bool) {
        let _q = lock(&self.q);
        if self.paused.swap(paused, Ordering::SeqCst) != paused {
            self.cv.notify_all();
        }
    }

    /// Whether the writer is paused.
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    /// Whether a proposal waits to be written.
    pub fn has_work(&self) -> bool {
        !lock(&self.q).work.is_empty()
    }

    /// The grant of the person changed.
    pub fn set_grant(&self, grant: &Grant) {
        let mut q = lock(&self.q);
        if q.grant != *grant {
            q.grant = grant.clone();
        }
    }

    /// Up to `max` finished outcomes, the oldest first. When nothing is left to write or to take, the progress starts again.
    pub fn take(&self, max: usize) -> Vec<Finished> {
        let mut q = lock(&self.q);
        let n = max.min(q.done.len());
        let out: Vec<Finished> = q.done.drain(..n).collect();
        if q.work.is_empty() && !q.busy && q.done.is_empty() {
            q.total = 0;
            q.finished = 0;
        }
        out
    }

    /// How many proposals the writer holds: not started, being written, or finished and not taken.
    pub fn outstanding(&self) -> usize {
        let q = lock(&self.q);
        q.work.len() + q.done.len() + usize::from(q.busy)
    }

    /// The finished and the handed-over proposals of the batch being written; none while nothing is. Never waits for a note.
    pub fn progress(&self) -> Option<(usize, usize)> {
        let q = lock(&self.q);
        (q.total > 0).then_some((q.finished, q.total))
    }

    /// The indexes of the writer are made again for the next note, as after a pause of [`INDEX_KEEP`].
    #[cfg(test)]
    pub fn expire_indexes(&self) {
        self.expired.fetch_add(1, Ordering::SeqCst);
    }

    /// How often a family folder was scanned by the writer.
    #[cfg(test)]
    pub fn scans(&self) -> usize {
        self.scans.load(Ordering::SeqCst)
    }

    /// The writer found the vault's lock taken (counted for the tests).
    #[cfg(test)]
    fn note_lock_wait(&self) {
        let _q = lock(&self.q);
        self.lock_waits.fetch_add(1, Ordering::SeqCst);
        self.cv.notify_all();
    }

    /// Waits until the writer stands at the vault's lock (`true`) or has finished a note without it (`false`); it panics after `limit`.
    #[cfg(test)]
    pub fn wait_for_the_lock_or_a_note(&self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        let mut q = lock(&self.q);
        while self.lock_waits.load(Ordering::SeqCst) == 0 && q.done.is_empty() {
            let left = end.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the writer came neither to the lock nor to a note in {limit:?}");
            q = self.cv.wait_timeout(q, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        q.done.is_empty()
    }

    /// Waits until the writer has finished a note, or has nothing to write; a test helper (DEV-041), not a sleep: it panics after `limit`.
    #[cfg(test)]
    pub fn wait_for_progress(&self, limit: Duration) {
        let end = Instant::now() + limit;
        let mut q = lock(&self.q);
        while q.done.is_empty() && (!q.work.is_empty() || q.busy) {
            let left = end.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the writer did not finish in {limit:?}");
            q = self.cv.wait_timeout(q, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// What the thread works on: the snapshot of the vault and the add-on.
pub struct Snapshot {
    /// The folder of the vault.
    pub root: PathBuf,
    pub addons_folder: String,
    pub folders: Arc<AccountFolders>,
    pub layout: Option<Arc<LayoutSupport>>,
    /// The vault's lock of the window (SYNC-013): a note is written inside one hold of it (#1377).
    pub tree: TreeLock,
    /// Where the downloads of a note wait for the lock: outside the vault, next to the spool.
    pub scratch: PathBuf,
    /// The proposals accepted and not written yet (EXT-289): a note that was written leaves it, a refused one stays.
    pub ledger: Option<Arc<Ledger>>,
    /// The texts that Shale's reading failed on (DATA-034): a note that holds one is refused, and the proposal stays in the ledger.
    pub failed: crate::vault::FailedTexts,
}

/// The thread that writes the layout notes of one add-on in one vault; dropping it stops the thread after the note it is writing.
pub struct Writer {
    shared: Arc<Shared>,
    epoch: u64,
}

impl Writer {
    /// Starts a thread that writes what `shared` holds, and stops the thread before it, if any.
    pub fn start(shared: &Arc<Shared>, snapshot: Snapshot) -> Writer {
        let epoch = {
            let mut q = lock(&shared.q);
            q.epoch += 1;
            shared.cv.notify_all();
            q.epoch
        };
        let theirs = Arc::clone(shared);
        let built = std::thread::Builder::new().name("addon-writer".into()).spawn(move || run(&theirs, &snapshot, epoch));
        if let Err(e) = built {
            tracing::warn!("the writer of the add-on's notes did not start: {e}");
        }
        Writer { shared: Arc::clone(shared), epoch }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let mut q = lock(&self.shared.q);
        if q.epoch == self.epoch {
            q.epoch += 1;
        }
        self.shared.cv.notify_all();
    }
}

/// The indexes of the families and what they were made for.
struct Indexes {
    by_family: HashMap<(PathBuf, String), Index>,
    /// The generation of the folders when the indexes were made.
    generation: u64,
    expired: u64,
    idle_since: Option<Instant>,
}

fn run(shared: &Shared, snap: &Snapshot, epoch: u64) {
    let mut indexes = Indexes { by_family: HashMap::new(), generation: snap.folders.generation(), expired: 0, idle_since: None };
    loop {
        let (p, grant) = {
            let mut q = lock(&shared.q);
            loop {
                if q.epoch != epoch {
                    return;
                }
                if !q.busy && !shared.paused() {
                    if let Some(p) = q.work.pop_front() {
                        q.busy = true;
                        break (p, q.grant.clone());
                    }
                    indexes.idle_since.get_or_insert_with(Instant::now);
                }
                q = shared.cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let expired = shared.expired.load(Ordering::SeqCst);
        if indexes.idle_since.take().is_some_and(|since| since.elapsed() >= INDEX_KEEP) || indexes.generation != snap.folders.generation() || indexes.expired != expired {
            indexes.by_family.clear();
            indexes.generation = snap.folders.generation();
            indexes.expired = expired;
        }
        let id = p.id.clone();
        let finished = crate::jobs::catch(|| write_one(shared, snap, epoch, &grant, &mut indexes.by_family, &p)).unwrap_or_else(|why| Finished { outcome: Outcome::Refused { id, why }, text: None });
        // the note is written (or was as it should be, or is frozen): its entry leaves the ledger; a refusal, whatever the reason, leaves it (EXT-289)
        if let Some(ledger) = &snap.ledger {
            ledger.settle(&Key::of(&p), matches!(finished.outcome, Outcome::Layout { .. } | Outcome::Written { .. }));
        }
        let mut q = lock(&shared.q);
        q.done.push_back(finished);
        q.finished += 1;
        q.busy = false;
        shared.cv.notify_all();
    }
}

fn index_of<'a>(shared: &Shared, indexes: &'a mut HashMap<(PathBuf, String), Index>, root: &Path, layout: &NoteLayout, folder: &Path, skip: &[PathBuf]) -> &'a mut Index {
    indexes.entry((folder.to_path_buf(), layout.family_name().to_string())).or_insert_with(|| {
        shared.scans.fetch_add(1, Ordering::SeqCst);
        Index::scan(&root.join(folder), layout, skip)
    })
}

/// The folder of a family's notes for an account (vault-relative): checked against the grant and on the resolved path (ADDON-006, EXT-120); a
/// folder that fails refuses the writes of that family and names the setting.
fn family_folder(snap: &Snapshot, grant: &Grant, layout: &NoteLayout, account: &str) -> Result<PathBuf, String> {
    let typed = snap.folders.family(layout, account);
    // a folder that lies inside or holds the folder of another add-on or a core source is refused at every use (EXT-120)
    if let Some(why) = snap.folders.overlap(layout, account) {
        return Err(why);
    }
    let setting = collide::setting_of(layout);
    let folder = addon_path(&snap.root, &snap.addons_folder, &setting, &typed).map(|p| p.into_path_buf()).map_err(|e| e.to_string())?;
    if !grant.covers(&crate::vault::rel_to_string(&folder)) {
        return Err("the person has not allowed this add-on to write there".into());
    }
    Ok(folder)
}

/// The folders (absolute) of the other families that lie below `layout`'s: the scan of this family leaves them out (EXT-111).
fn skipped(snap: &Snapshot, support: &LayoutSupport, layout: &NoteLayout, account: &str) -> Vec<PathBuf> {
    let others = snap.folders.others(layout, &support.families, account);
    others.iter().filter_map(|f| addon_path(&snap.root, &snap.addons_folder, "Family folder", f).ok()).map(|p| snap.root.join(p.into_path_buf())).collect()
}

/// The proposal with its links made text or wiki links by the notes of the families as they are now, the notes written earlier included
/// (EXT-113); a link whose family folder fails the check is text.
fn with_links(shared: &Shared, snap: &Snapshot, support: &LayoutSupport, grant: &Grant, account: &str, parts: &LayoutProposal, indexes: &mut HashMap<(PathBuf, String), Index>) -> LayoutProposal {
    link::resolve(parts, &mut |l| {
        let layout = support.families.get(l.family.as_deref()).ok()?;
        let folder = family_folder(snap, grant, layout, account).ok()?;
        let index = index_of(shared, indexes, &snap.root, layout, &folder, &skipped(snap, support, layout, account));
        link::target(&snap.root, layout, index, l)
    })
}

/// How long the writer waits for the vault's lock before it looks at its epoch again.
const HOLD_STEP: Duration = Duration::from_millis(250);

/// The vault's lock for one note: the writer may wait for it (a sync or a save holds it for a while), but it ends when its epoch is over (the
/// vault was closed), so a closed vault is never kept open by a held lock. Nothing is written then; the answer says why (#1377).
fn hold_tree(shared: &Shared, tree: &TreeLock, epoch: u64) -> Result<TreeGuard, String> {
    loop {
        // (a free lock is taken whatever the epoch: the note in hand is written, the thread stops after it)
        if let Some(guard) = tree.try_hold() {
            return Ok(guard);
        }
        #[cfg(test)]
        shared.note_lock_wait();
        if lock(&shared.q).epoch != epoch {
            return Err("the vault was closed before the note was written: nothing was written".into());
        }
        if let Some(guard) = tree.hold_for(HOLD_STEP) {
            return Ok(guard);
        }
    }
}

fn write_one(shared: &Shared, snap: &Snapshot, epoch: u64, grant: &Grant, indexes: &mut HashMap<(PathBuf, String), Index>, p: &VaultPropose) -> Finished {
    let mut round = 0;
    loop {
        // the count of moves, noted before the folder is worked out: when it is another one under the lock, a folder was renamed or moved while the writer waited, and the
        // folder, the list of folders to skip and the index are worked out again; the folder is never made at the old place (SYNC-145)
        let tries = Tries { noted: snap.tree.moves(), moved: std::cell::Cell::new(false) };
        let finished = write_once(shared, snap, epoch, grant, indexes, p, &tries);
        round += 1;
        if !tries.moved.get() || round >= layout_write::ROUNDS {
            return finished;
        }
        indexes.clear();
    }
}

/// What one try of [`write_one`] knows about the moves: the count noted before the folder was worked out, and whether the lock was taken with another count.
struct Tries {
    noted: u64,
    moved: std::cell::Cell<bool>,
}

/// One try of [`write_one`]: `tries.moved` is set when the lock was taken and the count of moves was not `tries.noted` any more, so nothing was written.
fn write_once(shared: &Shared, snap: &Snapshot, epoch: u64, grant: &Grant, indexes: &mut HashMap<(PathBuf, String), Index>, p: &VaultPropose, tries: &Tries) -> Finished {
    let refused = |why: String| Finished { outcome: Outcome::Refused { id: p.id.clone(), why }, text: None };
    let (Some(support), Some(parts)) = (&snap.layout, &p.layout) else { return refused("the manifest of this add-on has no note_layout".into()) };
    let layout = match support.families.get(p.family.as_deref()) {
        Ok(l) => l,
        Err(why) => return refused(why),
    };
    let folder = match family_folder(snap, grant, layout, &p.account) {
        Ok(a) => a,
        Err(why) => return refused(why),
    };
    let linked;
    let parts = if link::has_links(parts) {
        linked = with_links(shared, snap, support, grant, &p.account, parts, indexes);
        &linked
    } else {
        parts
    };
    let skip = skipped(snap, support, layout, &p.account);
    let item = layout_check::is_part(layout, parts).then_some((p.account.as_str(), p.id.as_str()));
    let rescan = || {
        shared.scans.fetch_add(1, Ordering::SeqCst);
        Index::scan(&snap.root.join(&folder), layout, &skip)
    };
    let index = index_of(shared, indexes, &snap.root, layout, &folder, &skip);
    let hold = || {
        let guard = hold_tree(shared, &snap.tree, epoch)?;
        if guard.moves() != tries.noted {
            tries.moved.set(true);
            return Err("a folder of the vault was renamed or moved meanwhile: nothing was written, the note is worked out again".to_string());
        }
        Ok(guard)
    };
    let ctx = layout_write::Ctx { layout, account: &folder, fetch: support.fetch.as_deref(), max_file_bytes: support.max_file_bytes, item, rescan: Some(&rescan), hold: &hold, scratch: &snap.scratch, failed: &snap.failed };
    match layout_write::write(&snap.root, &ctx, index, parts) {
        Ok(w) => Finished {
            outcome: Outcome::Layout { account: p.account.clone(), family: layout.family_name().to_string(), id: p.id.clone(), path: w.path, change: w.change, conflicts: w.conflicts, files_skipped: w.files_skipped },
            text: w.text,
        },
        Err(why) => refused(why),
    }
}
