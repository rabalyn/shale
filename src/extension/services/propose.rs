//! `vault/propose` (EXT-020, EXT-033, EXT-057): an extension never writes into the vault. It proposes a note; the
//! service checks the proposal and queues it, and the host writes it through the import pipeline into the extension's folder below the
//! addons folder, in the dated layout of ADR-0058, with the path checks of ADDON-006 applied by the host and not trusted to the extension.
//!
//! Who writes (EXT-118, #1058): a **layout note** (below) is written by a background writer ([`super::writer`]), so a held backlog written after
//! Allow never freezes the window; a **whole note** is written by [`Propose::pump`] on the UI thread, which owns the vault, within a budget of
//! [`WHOLE_BUDGET`] per frame and at least one. [`Propose::pump`] is the one call of the frame: it hands the covered layout proposals over,
//! writes the whole notes that fit, takes the outcomes the writer has finished and keeps the vault's index in step for each written note.
//!
//! The first write per extension asks, and so does a write into a folder the person has not allowed (EXT-120): a [`Grant`] names
//! vault-relative folders, a proposal whose resolved folder the grant does not cover is held (the answer says `waiting`),
//! [`Propose::held_folders`] tells the UI which folders to ask about, and the proposals into covered folders are written meanwhile.
//! Where a grant is stored (the settings, #990) and the dialog that asks are not here.
//!
//! The personal-data rules of the vault (publishing, the push check) need nothing here: they treat everything below
//! the addons folder as source data without per-extension code (ADR-0058).
//!
//! An add-on whose manifest declares a `note_layout` (EXT-095, feature `vault-layout`) proposes the owned parts of a note
//! (`layout`, EXT-096). The proposal is checked against the layout, held for the grant like any other, and written by
//! [`crate::addons::layout_note`]: found by its identity keys, merged into the person's note, its changed sections' files
//! fetched and written with the media dedup (EXT-097 to EXT-101).
//!
//! An add-on may declare several **families** of notes (EXT-111): a proposal names its family (`family`, none: the main one, EXT-112), is
//! checked and written by that family's layout below that family's folder, and the proposals are written in the order they were sent, so a
//! note that names another (a link, EXT-113) finds it when it was proposed first.

use super::folders::AccountFolders;
use super::ledger::{Key, Ledger};
use super::writer::{Finished, LayoutSupport, Shared, Snapshot, Writer};
use crate::addons::layout;
use crate::addons::layout_note::files::Fetch;
use crate::addons::layout_note::write::Change;
use crate::addons::layout_note::{check as layout_check, find, link, Families};
use crate::addons::path::{addon_path, check_relative};
use crate::git::{TreeGuard, TreeLock};
use crate::vault::Vault;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{LayoutProposal, ProposeStatus, VaultPropose, VaultProposed};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The most proposals that wait; more are refused (a flood is not trusted).
pub const MAX_QUEUE: usize = 1000;

/// How long one frame writes whole notes on the UI thread (EXT-118): as many as fit, and at least one.
pub const WHOLE_BUDGET: Duration = Duration::from_millis(8);

/// How long one frame takes finished outcomes into the vault's index (EXT-118): as many as fit, and at least one.
const TAKE_BUDGET: Duration = Duration::from_millis(8);

/// What the person allowed an extension to write (EXT-033, EXT-120): the vault folders, as the question named them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grant {
    /// The vault-relative folders the extension may write into (and below them); none: it may write nothing.
    pub folders: Vec<String>,
}

/// A vault-relative folder in one form: `/` between the parts, no `.` or empty part, no slash at the ends; none when a part is `..` or nothing is
/// left.
pub fn normalized(folder: &str) -> Option<String> {
    let parts: Vec<&str> = folder.split(['/', '\\']).map(str::trim).filter(|p| !p.is_empty() && *p != ".").collect();
    (!parts.is_empty() && !parts.contains(&"..")).then(|| parts.join("/"))
}

impl Grant {
    /// Whether the vault-relative, resolved `folder` is one the grant names or lies below one (EXT-120): the dated folders and the files folder of
    /// a family lie below its folder. A grant that names nothing covers nothing.
    pub fn covers(&self, folder: &str) -> bool {
        let Some(folder) = normalized(folder) else { return false };
        self.folders.iter().filter_map(|f| normalized(f)).any(|f| folder == f || folder.strip_prefix(f.as_str()).is_some_and(|rest| rest.starts_with('/')))
    }
}

/// The vault-relative folder of `typed`, a folder below the addons folder as the settings name it.
fn vault_folder(addons_folder: &str, typed: &str) -> String {
    format!("{}/{}", addons_folder.trim().trim_matches('/'), typed.trim().trim_matches('/'))
}

/// What became of one proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Written to `path` (vault-relative); `replaced`: it replaced the note the same id made before.
    Written { id: String, path: PathBuf, replaced: bool },
    /// A layout note (EXT-096): written, kept as it is, or left alone; with what the write counted (EXT-098, EXT-101). `account` is
    /// the account the note is of, so the window adds what was counted to the account's last result (ZAM-035), and `family` the family
    /// (EXT-111: its name, `default` for a main family that names none), so the window can add the book of an address-book family
    /// (EXT-114).
    Layout { account: String, family: String, id: String, path: PathBuf, change: Change, conflicts: u32, files_skipped: u32 },
    /// Not written, with the proposal's account and identity, whether it was an update (EXT-312) and the reason in words.
    Refused { account: String, id: String, update_only: bool, why: String },
}

impl Outcome {
    pub(super) fn refused(p: &VaultPropose, why: String) -> Self {
        Self::Refused { account: p.account.clone(), id: p.id.clone(), update_only: p.layout.as_ref().is_some_and(|layout| layout.update_only), why }
    }
}

/// What one call of the frame did ([`Propose::pump`]).
#[derive(Debug, Default)]
pub struct Pumped {
    /// The outcomes taken this frame, in the order they were written.
    pub outcomes: Vec<Outcome>,
    /// Something was written and nothing that the grant covers waits any more: the window scans the vault in the background once (EXT-118).
    pub batch_done: bool,
    /// Nothing covered waits, in the writer or here: only held proposals may be left.
    pub idle: bool,
}

/// What the held proposals were sorted under: they are sorted again when one of these changes (EXT-118).
#[derive(Debug, Clone, PartialEq, Eq)]
struct HeldKey {
    grant: Grant,
    folders: u64,
    addons_folder: String,
}

#[derive(Default)]
struct State {
    /// What the person allowed, set by the window before every [`Propose::pump`].
    grant: Grant,
    /// Proposed and not sorted yet, or a whole note that waits for the frame budget; first in, first out.
    incoming: VecDeque<VaultPropose>,
    /// The proposals into folders the grant does not cover (EXT-120), in order: sorted under `held_key`, and looked at again only when that
    /// changes, so a big held backlog costs nothing per frame (EXT-118).
    held: Vec<VaultPropose>,
    held_key: Option<HeldKey>,
    /// The folders `held` wants to write into.
    held_folders: BTreeSet<String>,
    /// The note each proposed id made and the hash of the text the host left in it, so the same id again replaces it, and keeps the person's
    /// version as a copy when the note is not what the host left (#1377).
    written: HashMap<String, (PathBuf, String)>,
    /// The thread that writes the layout notes, once something was handed over.
    writer: Option<Writer>,
    /// Something was written since the last batch ended.
    wrote: bool,
}

/// The parts of [`LayoutSupport`] as the app hands them to [`Propose::build`]: the families, the way to run the file requests, the cap per file.
pub type LayoutParts = (Families, Option<Arc<dyn Fetch>>, u64);

/// The proposals of one extension.
pub struct Propose {
    extension: String,
    /// The folder of each account's notes below the addons folder: the account's own, else the extension's (the manifest's
    /// default, or the person's rename, EXT-038, ZAM-045).
    folders: Arc<AccountFolders>,
    /// The manifest's `note_layout` and what the files of a proposal need; none: the add-on writes whole notes only.
    layout: Option<Arc<LayoutSupport>>,
    state: Mutex<State>,
    /// The vault's lock of the window (SYNC-013): every note is written inside a hold of it (#1377).
    tree: Mutex<TreeLock>,
    /// The folder outside the vault where the downloads of a note wait for the lock (#1377).
    scratch: Mutex<PathBuf>,
    /// The queue of the writer (EXT-118); it stays with the proposals while the writer thread is stopped and started again.
    shared: Arc<Shared>,
    /// The proposals accepted and not written yet, on this computer (EXT-289, #1390); none in a test that does not look at it.
    ledger: Mutex<Option<Arc<Ledger>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(INVALID_PARAMS, why)
}

/// `a-z`, digits, `-` and `_` only, so a tag never breaks the front matter.
pub(super) fn clean_tag(tag: &str) -> String {
    tag.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect::<String>().trim_matches('-').to_string()
}

/// `YYYY-MM-DD` of the UTC instant `utc` (seconds), in this computer's time zone.
pub(super) fn day_text(utc: i64) -> String {
    let (days, _) = crate::time::utc_to_local(utc);
    let (y, m, d) = crate::time::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Whether the params of a `vault/propose` carry a link value (EXT-113): a `link` or `links` among the values of the layout's keys. An add-on
/// that did not negotiate `vault-families` is refused it.
pub fn uses_links(params: &Value) -> bool {
    let layout = params.get("layout");
    ["keys", "late_keys"].iter().filter_map(|k| layout.and_then(|l| l.get(*k)).and_then(Value::as_array)).flatten().any(|key| matches!(key.pointer("/value/type").and_then(Value::as_str), Some("link" | "links")))
}

impl Propose {
    /// `folder` is the extension's folder below the addons folder; a folder that is not a plain relative one is refused.
    /// Built for tests only: the app builds its proposals with [`Propose::build`], with the folders it shares with the retirement.
    #[cfg(test)]
    pub fn new(extension: &str, folder: &str) -> Result<Arc<Propose>, String> {
        Propose::build(extension, AccountFolders::new(folder), None)
    }

    /// The proposals of an extension whose accounts' folders are `folders` (the add-on's own folder is checked now, each account's
    /// each time it is used, ADDON-006) and, for an add-on whose manifest declares a `note_layout`, the layout, the way to run the
    /// file requests and the cap per file. The app builds it with the folders it shares with the retirement (EXT-102).
    pub fn build(extension: &str, folders: Arc<AccountFolders>, layout: Option<LayoutParts>) -> Result<Arc<Propose>, String> {
        check_relative(folders.own()).map_err(|r| format!("the folder of {extension}: {r}"))?;
        let layout = layout.map(|(families, fetch, max_file_bytes)| Arc::new(LayoutSupport { families, fetch, max_file_bytes }));
        Ok(Arc::new(Propose {
            extension: extension.to_string(),
            folders,
            layout,
            state: Mutex::new(State::default()),
            tree: Mutex::new(TreeLock::unbound()),
            scratch: Mutex::new(crate::userdirs::temp_dir().join("shale-addon-scratch")),
            shared: Arc::new(Shared::default()),
            ledger: Mutex::new(None),
        }))
    }

    /// [`Propose::new`] for an add-on whose manifest declares a `note_layout` (EXT-095): it may propose layout notes.
    /// `fetch` runs the file requests of a proposal (through the account's `http/request`, into the host's spool, EXT-101)
    /// and `max_file_bytes` is the account's cap per file.
    /// Built for tests only, like [`Propose::new`].
    #[cfg(test)]
    pub fn with_layout(extension: &str, folder: &str, layout: shale_source_protocol::NoteLayout, fetch: Option<Arc<dyn Fetch>>, max_file_bytes: u64) -> Result<Arc<Propose>, String> {
        Propose::with_families(extension, AccountFolders::new(folder), vec![layout], fetch, max_file_bytes)
    }

    /// [`Propose::with_layout`] for several families (EXT-111), the main one first, with the folders `folders` (the tests set the folders
    /// the person chose). Built for tests only, like [`Propose::new`].
    #[cfg(test)]
    pub fn with_families(extension: &str, folders: Arc<AccountFolders>, layouts: Vec<shale_source_protocol::NoteLayout>, fetch: Option<Arc<dyn Fetch>>, max_file_bytes: u64) -> Result<Arc<Propose>, String> {
        Propose::with_tree(extension, folders, layouts, fetch, max_file_bytes, TreeLock::default())
    }

    /// [`Propose::with_families`] with the vault's lock `tree` of the window, which a test holds to see that nothing is written meanwhile.
    /// Built for tests only, like [`Propose::new`].
    #[cfg(test)]
    pub fn with_tree(extension: &str, folders: Arc<AccountFolders>, layouts: Vec<shale_source_protocol::NoteLayout>, fetch: Option<Arc<dyn Fetch>>, max_file_bytes: u64, tree: TreeLock) -> Result<Arc<Propose>, String> {
        let families = Families::new(layouts).ok_or("an add-on with a layout declares at least one family")?;
        let propose = Propose::build(extension, folders, Some((families, fetch, max_file_bytes)))?;
        propose.set_tree(tree);
        Ok(propose)
    }

    /// The source folders are being moved or were moved by a newer Shale: no note is written until it goes on (ADDON-028, #1389).
    pub fn set_paused(&self, paused: bool) {
        self.shared.set_paused(paused);
    }

    /// The vault's lock of the window, which every note is written under (SYNC-013); until the window tells it, a lock of its own.
    pub fn set_tree(&self, tree: TreeLock) {
        *lock(&self.tree) = tree;
    }

    /// The ledger of the proposals accepted and not written yet (EXT-289): every proposal is recorded in it before `vault/propose` is answered, and
    /// goes from it when its note was written. The app sets it before the first proposal; until then none is kept.
    pub fn set_ledger(&self, ledger: Arc<Ledger>) {
        *lock(&self.ledger) = Some(ledger);
    }

    /// The ledger, when there is one.
    pub fn ledger(&self) -> Option<Arc<Ledger>> {
        lock(&self.ledger).clone()
    }

    /// The folder outside the vault for the downloads of the notes (next to the spool); until the app tells it, one in the system's temporary folder.
    pub fn set_scratch(&self, scratch: PathBuf) {
        *lock(&self.scratch) = scratch;
    }

    fn tree(&self) -> TreeLock {
        lock(&self.tree).clone()
    }

    /// The function a [`Dispatch`](super::Dispatch) routes `vault/propose` to.
    pub fn route(self: &Arc<Self>) -> impl Fn(&Value) -> Result<Value, RpcError> + Send + Sync + 'static {
        let me = Arc::clone(self);
        move |params| me.propose(params).and_then(|r| serde_json::to_value(r).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string())))
    }

    /// Checks and queues one proposal. The answer is `queued`, or `waiting` while the person has granted no folder (a proposal into a folder the grant does not
    /// cover is held later, at the write, EXT-120).
    pub fn propose(&self, params: &Value) -> Result<VaultProposed, RpcError> {
        let p: VaultPropose = serde_json::from_value(params.clone()).map_err(|e| invalid(e.to_string()))?;
        p.validate().map_err(|e| invalid(e.to_string()))?;
        if let Some(l) = &p.layout {
            self.check_layout(&p, l)?;
        }
        if let Some(free) = p.folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            check_relative(free).map_err(|r| invalid(format!("vault.folder: {r}")))?;
        }
        if self.waiting() >= MAX_QUEUE {
            return Err(RpcError::new(INTERNAL_ERROR, "too many proposals wait to be written"));
        }
        // the proposal is on disk before it is answered (EXT-289): when it cannot be recorded it is refused, with the reason in words, and the
        // add-on keeps its sync point where it was; this is done outside the queue's lock, so the window never waits for the disk
        if let Some(ledger) = self.ledger() {
            ledger.accept(&Key::of(&p)).map_err(|why| RpcError::new(INTERNAL_ERROR, why))?;
        }
        let mut state = lock(&self.state);
        let status = if !state.grant.folders.is_empty() { ProposeStatus::Queued } else { ProposeStatus::Waiting };
        state.incoming.push_back(p);
        Ok(VaultProposed { status, conflicts: 0, files_skipped: 0 })
    }

    /// A layout proposal needs the layout of its family in the manifest, which it must keep to (EXT-095, EXT-096, EXT-112): a family the
    /// add-on does not declare is refused naming the declared ones. Where the add-on lists the account and the item among the identity keys
    /// (the first and the last), they must be the ones of the proposal. A link names a family of the same add-on and all its identity keys
    /// (EXT-113).
    fn check_layout(&self, p: &VaultPropose, l: &LayoutProposal) -> Result<(), RpcError> {
        let Some(support) = &self.layout else { return Err(invalid("vault.layout: the manifest of this add-on has no note_layout")) };
        let layout = support.families.get(p.family.as_deref()).map_err(|why| invalid(format!("vault.family: {why}")))?;
        for target in link::links(l).into_iter().filter(|t| t.family.is_some()) {
            let family = target.family.as_deref().unwrap_or_default();
            let theirs = support.families.get(Some(family)).map_err(|why| invalid(format!("layout: a link names a family of another add-on or none that exists: {why}")))?;
            if !link::names_the_identity(theirs, target) {
                return Err(invalid(format!("layout: the link {:?} does not name exactly the identity keys {:?} of the family {family:?}", target.label, theirs.identity_keys)));
            }
        }
        // a part after the first names no identity key: the note is the one of the proposal's account and id (EXT-096)
        if layout_check::is_part(layout, l) {
            return layout_check::check_part(layout, l).map_err(invalid);
        }
        layout_check::check(layout, l).map_err(invalid)?;
        let Some(identity) = find::identity_of_proposal(layout, l) else { return Err(invalid("vault.layout: no identity")) };
        if identity.len() >= 2 && identity.first().map(String::as_str) != Some(p.account.as_str()) {
            return Err(invalid("vault.layout: the account key of the proposal is not the account it names"));
        }
        if identity.last().map(String::as_str) != Some(p.id.as_str()) {
            return Err(invalid("vault.layout: the id key of the proposal is not the id it names"));
        }
        Ok(())
    }

    /// How many proposals wait: held, not sorted, in the writer's queue or being written, or finished and not taken (the matching of the
    /// contacts waits until none does, EXT-115, EXT-118).
    pub fn waiting(&self) -> usize {
        let state = lock(&self.state);
        state.incoming.len() + state.held.len() + self.shared.outstanding()
    }

    /// The notes the writer has finished and the notes handed to it in this batch, for the busy list (EXT-118); none while it has nothing to
    /// write. Never waits for a note.
    pub fn progress(&self) -> Option<(usize, usize)> {
        self.shared.progress()
    }

    /// The folders (vault-relative, resolved, once each) that held proposals want to write into and `grant` does not cover: the UI asks about
    /// them (EXT-020, EXT-033, EXT-120). What was held under the same grant and folders is not looked at again (EXT-118).
    pub fn held_folders(&self, addons_folder: &str, grant: &Grant) -> Vec<String> {
        let state = lock(&self.state);
        let uncovered = |p: &VaultPropose| self.target(addons_folder, p).filter(|f| !grant.covers(f));
        let key = HeldKey { grant: grant.clone(), folders: self.folders.generation(), addons_folder: addons_folder.to_string() };
        let mut out: Vec<String> = if state.held_key.as_ref() == Some(&key) { state.held_folders.iter().cloned().collect() } else { state.held.iter().filter_map(uncovered).collect() };
        out.extend(state.incoming.iter().filter_map(uncovered));
        out.sort();
        out.dedup();
        out
    }

    /// Every folder the extension writes into for `accounts` (none: the extension's own folder): the folder of each account and the folder of
    /// each family for each account, vault-relative and resolved as the writes resolve them, once each (EXT-120).
    pub fn write_folders(&self, addons_folder: &str, accounts: &[String]) -> Vec<String> {
        let none = [String::new()];
        let accounts = if accounts.is_empty() { &none[..] } else { accounts };
        let mut out = Vec::new();
        for account in accounts {
            out.push(self.folders.of(account));
            if let Some(support) = &self.layout {
                out.extend(support.families.names().into_iter().filter_map(|n| support.families.get(Some(n)).ok()).map(|l| self.folders.family(l, account)));
            }
        }
        let mut out: Vec<String> = out.iter().filter_map(|f| normalized(&vault_folder(addons_folder, f))).collect();
        out.sort();
        out.dedup();
        out
    }

    /// The person's answer: the folders the extension may write into. What waits and is covered is written on the next [`Propose::pump`].
    pub fn set_grant(&self, grant: Grant) {
        lock(&self.state).grant = grant;
    }

    /// The vault is closed or another one opened (EXT-118): the writer stops after the note it is writing. What it has not written stays here
    /// and goes to the next writer when the same vault is open again; the proposals are dropped with the vault otherwise.
    pub fn close(&self) {
        lock(&self.state).writer = None;
    }

    /// The vault-relative folder `p` is written into, as the settings resolve it now (EXT-120): an account's folder with the free subfolder of a
    /// whole note, or the folder of a family for the account. None when the proposal names a family the add-on does not declare, or a layout it
    /// has none of (the write refuses it).
    fn target(&self, addons_folder: &str, p: &VaultPropose) -> Option<String> {
        let typed = match &p.layout {
            Some(_) => {
                let layout = self.layout.as_ref()?.families.get(p.family.as_deref()).ok()?;
                self.folders.family(layout, &p.account)
            }
            None => match p.folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
                Some(free) => format!("{}/{free}", self.folders.of(&p.account)),
                None => self.folders.of(&p.account),
            },
        };
        normalized(&vault_folder(addons_folder, &typed))
    }

    /// The call of every frame, on the thread that owns `vault` (EXT-118): it never waits for a layout note to be written.
    ///
    /// 1. Sorts what was proposed since the last frame (what is held is not looked at again while the grant and the folders stay the same):
    ///    a proposal whose folder the grant does not cover is **held**, not refused (EXT-120), and asks through [`Propose::held_folders`] while
    ///    the covered ones go on.
    /// 2. Hands the covered layout proposals to the writer thread, started now when it is not there.
    /// 3. Writes the covered whole notes, each into `<addons folder>/<extension folder>[/<free>]/<YYYY>/<MM>/<YYYY-MM-DD Title>.md` with
    ///    `imported`, `source` and `source_id` in its front matter, as many as fit in [`WHOLE_BUDGET`] and at least one; the rest wait.
    /// 4. Takes the outcomes the writer has finished, in order, and puts each written note into the vault's index (`Vault::index_written`), so
    ///    the write is not seen as an outside change (DATA-002).
    pub fn pump(&self, vault: &mut Vault, addons_folder: &str) -> Pumped {
        self.pump_within(vault, addons_folder, WHOLE_BUDGET)
    }

    /// [`Propose::pump`] with the budget for the whole notes `whole_budget`.
    pub fn pump_within(&self, vault: &mut Vault, addons_folder: &str, whole_budget: Duration) -> Pumped {
        let start = Instant::now();
        let grant = {
            let mut s = lock(&self.state);
            let key = HeldKey { grant: s.grant.clone(), folders: self.folders.generation(), addons_folder: addons_folder.to_string() };
            if s.held_key.as_ref() != Some(&key) {
                // the grant or a folder changed: what was held is sorted again, ahead of what came later
                let held = std::mem::take(&mut s.held);
                for p in held.into_iter().rev() {
                    s.incoming.push_front(p);
                }
                s.held_folders.clear();
                s.held_key = Some(key);
            }
            s.grant.clone()
        };
        let mut incoming = std::mem::take(&mut lock(&self.state).incoming);
        let mut outcomes = Vec::new();
        if !incoming.is_empty() {
            let (mut held, mut folders, mut to_writer, mut rest, mut whole) = (Vec::new(), BTreeSet::new(), Vec::new(), VecDeque::new(), 0);
            for p in incoming.drain(..) {
                if let Some(folder) = self.target(addons_folder, &p).filter(|f| !grant.covers(f)) {
                    folders.insert(folder);
                    held.push(p);
                } else if p.layout.is_some() {
                    to_writer.push(p);
                } else if whole > 0 && start.elapsed() >= whole_budget {
                    rest.push_back(p);
                } else if self.shared.paused() {
                    // the source folders are being moved (ADDON-028): the note waits, it is not refused (#1389)
                    rest.push_back(p);
                } else if let Some(tree) = self.tree().try_hold_for(&vault.root) {
                    outcomes.push(self.write_whole(vault, addons_folder, &grant, &p, &tree));
                    whole += 1;
                } else {
                    // the vault's lock is held (a sync, a save): the window never waits for it, the note waits for the next frame (#1377)
                    rest.push_back(p);
                }
            }
            let mut s = lock(&self.state);
            s.held.extend(held);
            s.held_folders.extend(folders);
            // what waits for the next frame goes ahead of what was proposed meanwhile
            rest.append(&mut s.incoming);
            s.incoming = rest;
            if !to_writer.is_empty() {
                self.shared.hand_over(to_writer, &grant);
            }
        }
        {
            // the writer starts with the first proposal handed over, and again after the vault was closed and opened (EXT-118)
            let mut s = lock(&self.state);
            // (before the window has told the lock of this vault, what was handed over waits: it is not refused)
            if s.writer.is_none() && self.shared.has_work() && self.tree().is_for(&vault.root) {
                let snapshot = Snapshot {
                    root: vault.root.clone(),
                    addons_folder: addons_folder.to_string(),
                    folders: Arc::clone(&self.folders),
                    layout: self.layout.clone(),
                    tree: self.tree(),
                    scratch: lock(&self.scratch).clone(),
                    ledger: self.ledger(),
                    failed: vault.failed_texts(),
                };
                s.writer = Some(Writer::start(&self.shared, snapshot));
            }
        }
        self.shared.set_grant(&grant);
        // the outcomes the writer has finished, as many as fit in the budget and at least one
        let mut taken = 0;
        loop {
            let chunk = self.shared.take(16);
            if chunk.is_empty() {
                break;
            }
            for Finished { outcome, text } in chunk {
                if let (Outcome::Layout { path, .. }, Some(text)) = (&outcome, &text) {
                    vault.index_written(path, text);
                }
                outcomes.push(outcome);
                taken += 1;
            }
            if start.elapsed() >= TAKE_BUDGET && taken > 0 {
                break;
            }
        }
        let mut s = lock(&self.state);
        s.wrote |= outcomes.iter().any(|o| !matches!(o, Outcome::Refused { .. }));
        let idle = s.incoming.iter().all(|p| self.target(addons_folder, p).is_some_and(|f| !grant.covers(&f))) && self.shared.outstanding() == 0;
        let batch_done = idle && std::mem::take(&mut s.wrote);
        drop(s);
        // nothing waits: the ledger's dead lines are written away (EXT-289)
        if idle {
            if let Some(ledger) = self.ledger() {
                ledger.compact();
            }
        }
        Pumped { outcomes, batch_done, idle }
    }

    /// Writes everything that is covered and waits, and waits for the writer to finish it: [`Propose::pump`] until it is idle, then a scan of
    /// the vault, as the window does in the background. For tests, which have no frames (DEV-041); it does not sleep, it waits for the writer.
    #[cfg(test)]
    pub fn apply(&self, vault: &mut Vault, addons_folder: &str) -> Vec<Outcome> {
        let mut out = Vec::new();
        loop {
            let pumped = self.pump(vault, addons_folder);
            out.extend(pumped.outcomes);
            if pumped.idle {
                break;
            }
            self.wait_for_writer(test_dir::HANG_GUARD);
        }
        if !out.is_empty() {
            vault.rescan();
        }
        out
    }

    /// Waits until the writer has finished a note or has nothing to write (tests only): it panics after `limit`.
    #[cfg(test)]
    pub fn wait_for_writer(&self, limit: Duration) {
        self.shared.wait_for_progress(limit);
    }

    /// Waits until the writer stands at the vault's lock (`true`) or has finished a note without it (`false`); tests only.
    #[cfg(test)]
    pub fn wait_for_the_lock_or_a_note(&self, limit: Duration) -> bool {
        self.shared.wait_for_the_lock_or_a_note(limit)
    }

    /// The writer makes its indexes again for the next note, as after a pause (a test of EXT-118).
    #[cfg(test)]
    pub fn expire_indexes(&self) {
        self.shared.expire_indexes();
    }

    /// How often the writer scanned a family folder (a test of EXT-118).
    #[cfg(test)]
    pub fn scans(&self) -> usize {
        self.shared.scans()
    }

    /// One whole note, written here (EXT-057): a replacement of the note the same id made before, or a new note by the import pipeline.
    fn write_whole(&self, vault: &mut Vault, addons_folder: &str, grant: &Grant, p: &VaultPropose, tree: &TreeGuard) -> Outcome {
        let key = format!("{}\u{1f}{}", p.account, p.id);
        let known = lock(&self.state).written.get(&key).cloned();
        let outcome = match self.write(vault, addons_folder, grant, p, known, tree) {
            Ok((path, replaced, left)) => {
                lock(&self.state).written.insert(key, (path.clone(), left));
                Outcome::Written { id: p.id.clone(), path, replaced }
            }
            Err(why) => Outcome::refused(p, why),
        };
        // a written note leaves the ledger; a refused one stays in it (EXT-289)
        if let Some(ledger) = self.ledger() {
            ledger.settle(&Key::of(p), matches!(outcome, Outcome::Written { .. }));
        }
        outcome
    }

    fn write(&self, vault: &mut Vault, addons_folder: &str, grant: &Grant, p: &VaultPropose, known: Option<(PathBuf, String)>, tree: &TreeGuard) -> Result<(PathBuf, bool, String), String> {
        tree.covers(&vault.root).map_err(|e| e.to_string())?;
        let free = p.folder.as_deref().map(str::trim).filter(|f| !f.is_empty());
        let setting = "Add-on folder";
        let root = vault.root.clone();
        let folder = self.folders.of(&p.account);
        let source = addon_path(&root, addons_folder, setting, &folder).map_err(|e| e.to_string())?.into_path_buf();
        let target = match free {
            // the free subfolder is checked on the resolved path together with the account's folder (ADDON-006)
            Some(free) => addon_path(&root, addons_folder, setting, &format!("{folder}/{free}")).map_err(|e| e.to_string())?.into_path_buf(),
            None => source.clone(),
        };
        // the grant is checked against the resolved folder (EXT-120)
        if !grant.covers(&crate::vault::rel_to_string(&target)) {
            return Err("the person has not allowed this add-on to write there".into());
        }
        let utc = p.time.map(|ms| ms.div_euclid(1000)).unwrap_or_else(crate::time::now);
        let notes = layout::notes_dir(&source, free, layout::month_of(utc)).map_err(|r| format!("{setting}: {r}"))?;
        // the note: found again by what it says of itself, merged by the rule of the person's own text (OWN-001), written under the one write of the vault (`whole_write`)
        super::whole_write::write(tree, vault, super::whole_write::Job { root: &root, source: &source, notes, addons_folder, extension: &self.extension, p, utc, known })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::collide;
    use crate::extension::services::testkit::{answer, host, invoke};
    use crate::extension::services::Dispatch;
    use serde_json::json;
    use shale_source_protocol::framing::Message;
    use shale_source_protocol::methods;

    fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("ext-propose-{tag}"));
        (Vault::open(&d).unwrap(), d)
    }

    fn proposal(id: &str, title: &str, text: &str) -> Value {
        json!({"account": "a", "id": id, "title": title, "text": text, "tags": ["Open Ticket", "x"], "time": 1_000_040_000_000_i64})
    }

    fn rel(path: &std::path::Path) -> String {
        crate::vault::rel_to_string(path)
    }

    // spec: EXT-057, EXT-020
    #[test]
    fn ext_057_a_proposal_through_the_host_waits_for_the_grant_and_is_then_written_below_the_extension_folder() {
        let (mut v, dir) = vault("flow");
        let propose = Propose::new("zammad", "Zammad").unwrap();
        let handler = Arc::new(Dispatch::new().route(methods::VAULT_PROPOSE, propose.route()));
        let sent = vec![Message::request(7, methods::VAULT_PROPOSE, proposal("t1", "Printer broken", "The printer **does not** work."))];
        let (h, rx) = host("zammad", Some(handler), sent);
        h.allow_account("a");
        invoke(&h);
        assert_eq!(answer(&rx).unwrap(), json!({"status": "waiting"}));
        assert!(!propose.held_folders("addons", &Grant::default()).is_empty() && propose.waiting() == 1);
        assert!(propose.apply(&mut v, "addons").is_empty(), "nothing is written without a grant");
        assert_eq!(propose.waiting(), 1, "and it is still held");
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        assert!(propose.held_folders("addons", &Grant { folders: vec!["addons".into()] }).is_empty());
        let out = propose.apply(&mut v, "addons");
        let [Outcome::Written { id, path, replaced: false }] = &out[..] else { panic!("one written note: {out:?}") };
        assert_eq!(id, "t1");
        let shown = rel(path);
        assert!(shown.starts_with("addons/Zammad/2001/09/") && shown.ends_with("Printer broken.md"), "{shown}");
        let text = std::fs::read_to_string(dir.join(path)).unwrap();
        assert!(text.contains("source: \"zammad\"") && text.contains("source_id: \"t1\"") && text.contains("imported: "), "{text}");
        assert!(text.contains("tags: [Open-Ticket, x]") && text.contains("# Printer broken") && text.contains("**does not**"), "{text}");
        assert!(crate::source_folders::is_imported(&text), "the note is marked as source data (IMP-076)");
        assert_eq!(propose.waiting(), 0);
        drop(h);
    }

    // spec: EXT-005, EXT-057
    #[test]
    fn ext_005_a_proposal_for_a_foreign_account_is_refused_and_nothing_is_queued_or_written() {
        let (mut v, _dir) = vault("foreign");
        let propose = Propose::new("zammad", "Zammad").unwrap();
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        let handler = Arc::new(Dispatch::new().route(methods::VAULT_PROPOSE, propose.route()));
        let sent = vec![Message::request(7, methods::VAULT_PROPOSE, proposal("t1", "Mine", "x")), Message::request(8, methods::VAULT_PROPOSE, json!({"account": "other", "id": "t2", "title": "Theirs", "text": "x"}))];
        let (h, rx) = host("zammad", Some(handler), sent);
        h.allow_account("a");
        invoke(&h);
        assert_eq!(answer(&rx).unwrap(), json!({"status": "queued"}));
        assert_eq!(answer(&rx).unwrap_err().code, INVALID_PARAMS);
        assert_eq!(propose.waiting(), 1);
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Written { id, .. }] if id == "t1"), "{out:?}");
    }

    // spec: EXT-057
    #[test]
    fn ext_057_the_same_id_again_replaces_its_note_and_a_deleted_note_is_written_new() {
        let (mut v, dir) = vault("replace");
        let propose = Propose::new("zammad", "Zammad").unwrap();
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        assert_eq!(propose.propose(&proposal("t1", "One", "first")).unwrap().status, ProposeStatus::Queued);
        let Outcome::Written { path: first, .. } = propose.apply(&mut v, "addons").remove(0) else { panic!("written") };
        propose.propose(&proposal("t1", "One", "second")).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(out, vec![Outcome::Written { id: "t1".into(), path: first.clone(), replaced: true }]);
        assert!(std::fs::read_to_string(dir.join(&first)).unwrap().contains("second"));
        std::fs::remove_file(dir.join(&first)).unwrap();
        propose.propose(&proposal("t1", "One", "third")).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Written { replaced: false, .. }]), "{out:?}");
    }

    // spec: EXT-057
    #[test]
    fn ext_057_a_bad_proposal_is_refused_with_the_field_and_a_path_is_never_taken_from_it() {
        let propose = Propose::new("zammad", "Zammad").unwrap();
        for bad in [
            json!({}),
            json!("text"),
            json!({"account": "a", "id": "i", "title": " ", "text": "x"}),
            json!({"account": "a", "id": "i", "title": "t", "text": "x", "folder": "../escape"}),
            json!({"account": "a", "id": "i", "title": "t", "text": "x", "folder": "/abs"}),
        ] {
            assert_eq!(propose.propose(&bad).unwrap_err().code, INVALID_PARAMS, "{bad}");
        }
        assert_eq!(propose.waiting(), 0);
        assert!(Propose::new("x", "../out").is_err() && Propose::new("x", "").is_err());
        let (mut v, dir) = vault("path");
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        propose.propose(&json!({"account": "a", "id": "i", "title": "t", "text": "x", "path": "../../outside.md"})).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Written { .. }]));
        assert!(!dir.join("..").join("..").join("outside.md").exists());
    }

    // spec: EXT-033, EXT-057, EXT-120
    #[test]
    fn ext_120_covers_checks_the_resolved_folder_of_every_write_family_folders_included() {
        let (mut v, _dir) = vault("limit");
        let propose = Propose::new("zammad", "Zammad").unwrap();
        propose.set_grant(Grant { folders: vec!["addons/Zammad/Open/".into()] });
        let with = |id: &str, folder: Option<&str>| {
            let mut p = proposal(id, "T", "x");
            if let Some(f) = folder {
                p["folder"] = json!(f);
            }
            p
        };
        for (id, folder) in [("a", None), ("b", Some("Closed")), ("c", Some("Open")), ("d", Some("Open/Sub")), ("e", Some("Opened"))] {
            propose.propose(&with(id, folder)).unwrap();
        }
        let out = propose.apply(&mut v, "addons");
        let written: Vec<&str> = out.iter().filter_map(|o| if let Outcome::Written { id, .. } = o { Some(id.as_str()) } else { None }).collect();
        assert_eq!(written, ["c", "d"], "what the grant covers is written meanwhile: {out:?}");
        assert!(out.iter().all(|o| matches!(o, Outcome::Written { .. })), "a write outside is held, not refused: {out:?}");
        let Outcome::Written { path, .. } = &out[1] else { panic!("d is written: {out:?}") };
        assert!(rel(path).starts_with("addons/Zammad/Open/Sub/2001/09/"), "{}", rel(path));
        assert_eq!(propose.waiting(), 3, "a, b and e wait");
        let grant = Grant { folders: vec!["addons/Zammad/Open/".into()] };
        assert_eq!(propose.held_folders("addons", &grant), ["addons/Zammad", "addons/Zammad/Closed", "addons/Zammad/Opened"]);
        // a grant with no folders covers nothing, and a folder with a `..` is never covered
        propose.set_grant(Grant::default());
        propose.propose(&with("f", Some("Open"))).unwrap();
        assert!(propose.apply(&mut v, "addons").is_empty());
        assert_eq!(propose.waiting(), 4);
        assert!(!Grant::default().covers("addons/Zammad") && !grant.covers("addons/Zammad/Open/../Closed") && !grant.covers(""));
        assert!(grant.covers("addons/Zammad/Open") && grant.covers("addons//Zammad/./Open/2001/09") && !grant.covers("addons/Zammad/Opened"));
    }

    // spec: EXT-057
    #[test]
    fn ext_057_the_queue_is_bounded_and_the_addons_folder_setting_is_checked_each_time() {
        let propose = Propose::new("zammad", "Zammad").unwrap();
        for i in 0..MAX_QUEUE {
            propose.propose(&proposal(&format!("t{i}"), "T", "x")).unwrap();
        }
        assert_eq!(propose.propose(&proposal("over", "T", "x")).unwrap_err().code, INTERNAL_ERROR);
        let (mut v, _dir) = vault("setting");
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        // an addons folder setting that is not usable refuses every proposal and writes nothing
        let out = propose.apply(&mut v, "../outside");
        assert_eq!(out.len(), MAX_QUEUE);
        assert!(out.iter().all(|o| matches!(o, Outcome::Refused { .. })));
    }

    // ---------------------------------------------------------------- layout notes (EXT-096 to EXT-101)

    use crate::addons::layout_note::zammad_fixture::{sample, section};
    use crate::addons::layout_note::zammad_layout;
    use shale_source_protocol::{FileRequest, HttpRequest, KeyValue, LayoutKey, TooBigFile};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A fake for the file requests: the bytes by address (`None`: the source does not give it), the calls counted.
    #[derive(Default)]
    struct FakeFetch {
        bodies: Mutex<HashMap<String, Option<Vec<u8>>>>,
        calls: AtomicUsize,
    }

    impl FakeFetch {
        fn with(list: &[(&str, Option<&[u8]>)]) -> Arc<FakeFetch> {
            let f = FakeFetch::default();
            *lock(&f.bodies) = list.iter().map(|(u, b)| (u.to_string(), b.map(<[u8]>::to_vec))).collect();
            Arc::new(f)
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl Fetch for FakeFetch {
        fn fetch(&self, request: &HttpRequest, _max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.bodies).get(&request.url).cloned().ok_or_else(|| format!("no file at {}", request.url))
        }
    }

    fn file(key: &str, section: &str, name: &str, url: &str, size: Option<u64>) -> FileRequest {
        FileRequest {
            key: key.into(),
            section: section.into(),
            name: name.into(),
            display: None,
            picture: name.ends_with(".png"),
            content_id: None,
            url_tail: None,
            size,
            skip_repeat_below: None,
            request: HttpRequest { account: "Work".into(), method: "GET".into(), url: url.into(), headers: vec![], body: None, follow: true, to_blob: true, from_input: None, from_output: None, tail_bytes: None },
        }
    }

    fn layout_params(p: &LayoutProposal) -> Value {
        json!({"account": "Work", "id": "4711", "layout": p})
    }

    fn layout_propose(fetch: Option<Arc<FakeFetch>>) -> Arc<Propose> {
        let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), fetch.map(|f| f as Arc<dyn Fetch>), 1_000_000).unwrap();
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        propose
    }

    fn written(out: &[Outcome]) -> (&PathBuf, Change, u32, u32) {
        match out {
            [Outcome::Layout { path, change, conflicts, files_skipped, .. }] => (path, *change, *conflicts, *files_skipped),
            other => panic!("one layout note: {other:?}"),
        }
    }

    // spec: EXT-096, EXT-099
    #[test]
    fn ext_096_a_layout_proposal_is_held_for_the_grant_and_then_written_below_the_account_folder_in_its_month() {
        let (mut v, dir) = vault("layout-flow");
        let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), None, 1000).unwrap();
        let handler = Arc::new(Dispatch::new().route(methods::VAULT_PROPOSE, propose.route()));
        let sent = vec![Message::request(7, methods::VAULT_PROPOSE, layout_params(&sample()))];
        let (h, rx) = host("zammad", Some(handler), sent);
        h.allow_account("Work");
        invoke(&h);
        assert_eq!(answer(&rx).unwrap(), json!({"status": "waiting"}));
        assert!(propose.apply(&mut v, "addons").is_empty(), "nothing is written without a grant");
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        let out = propose.apply(&mut v, "addons");
        let (path, change, conflicts, skipped) = written(&out);
        assert_eq!((change, conflicts, skipped), (Change::New, 0, 0));
        assert_eq!(rel(path), "addons/Zammad/2026/10/20264711 Printer.md");
        let text = std::fs::read_to_string(dir.join(path)).unwrap();
        assert!(text.starts_with("---\ntype: zammad-ticket\nzammad-account: Work\nzammad-id: 4711\nnumber: \"20264711\"\n") && text.contains("zammad-hash: ") && crate::own::line::without_line(&text).ends_with("## My notes\n"), "{text}");
        drop(h);
    }

    // spec: EXT-094, EXT-096
    #[test]
    fn ext_096_a_layout_proposal_from_an_add_on_without_a_layout_or_against_it_is_refused() {
        let plain = Propose::new("zammad", "Zammad").unwrap();
        assert_eq!(plain.propose(&layout_params(&sample())).unwrap_err().code, INVALID_PARAMS, "the manifest has no note_layout");
        let propose = layout_propose(None);
        propose.propose(&layout_params(&sample())).unwrap();
        let mut foreign = sample();
        foreign.keys.push(LayoutKey { key: "rating".into(), value: KeyValue::Text("5".into()) });
        assert!(propose.propose(&layout_params(&foreign)).unwrap_err().message.contains("rating"), "a key the add-on does not own");
        let mut other_account = sample();
        other_account.keys.iter_mut().find(|k| k.key == "zammad-account").unwrap().value = KeyValue::Text("Other".into());
        assert!(propose.propose(&layout_params(&other_account)).unwrap_err().message.contains("account"));
        assert!(propose.propose(&json!({"account": "Work", "id": "99", "layout": sample()})).unwrap_err().message.contains("id"));
        let mut with_text = layout_params(&sample());
        with_text["text"] = json!("a text of its own");
        assert_eq!(propose.propose(&with_text).unwrap_err().code, INVALID_PARAMS, "the layout carries its own title and text");
        assert_eq!(propose.waiting(), 1, "only the good one waits");
    }

    // spec: EXT-099, DATA-022
    // the break: in `find::notes_below` delete the look at `is_save_leftover`: the hidden file sorts first and gets the update
    #[test]
    fn ext_099_an_update_goes_into_the_note_and_not_into_the_hidden_file_of_an_interrupted_save() {
        let (mut v, dir) = vault("layout-hidden");
        let propose = layout_propose(None);
        propose.propose(&layout_params(&sample())).unwrap();
        let out = propose.apply(&mut v, "addons");
        let note = dir.join(written(&out).0);
        let hidden = note.with_file_name(format!(".shale-swap-1-1-0-0000000000000000-{}", note.file_name().unwrap().to_string_lossy()));
        std::fs::copy(&note, &hidden).unwrap();
        let left = std::fs::read(&hidden).unwrap();
        let mut again = sample();
        again.keys.iter_mut().find(|k| k.key == "title").unwrap().value = KeyValue::Text("Printer is back".into());
        again.title = "Printer is back".into();
        // (an add-on that starts after the crash: nothing is remembered of the first write)
        let propose = layout_propose(None);
        propose.propose(&layout_params(&again)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let (path, change, ..) = written(&out);
        assert_eq!((change, dir.join(path)), (Change::Changed, note.clone()));
        assert!(std::fs::read_to_string(&note).unwrap().contains("title: Printer is back\n"));
        assert_eq!(std::fs::read(&hidden).unwrap(), left, "what the save left is settled by its own step, not written to");
    }

    // spec: EXT-099, ADDON-012
    #[test]
    fn ext_099_the_note_is_found_by_its_identity_where_the_person_put_it_and_a_conflict_copy_is_never_the_note() {
        let (mut v, dir) = vault("layout-find");
        let propose = layout_propose(None);
        propose.propose(&layout_params(&sample())).unwrap();
        let out = propose.apply(&mut v, "addons");
        let first = dir.join(written(&out).0);
        // the person moves and renames it, and a copy of an earlier version lies next to it
        let moved = dir.join("addons/Zammad/Archive/Mine.md");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&first, &moved).unwrap();
        std::fs::copy(&moved, dir.join("addons/Zammad/Archive/Mine (my edit 2026-12-01 1000).md")).unwrap();
        let mut again = sample();
        again.keys.iter_mut().find(|k| k.key == "title").unwrap().value = KeyValue::Text("Printer is back".into());
        again.title = "Printer is back".into();
        propose.propose(&layout_params(&again)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let (path, change, ..) = written(&out);
        assert_eq!((change, rel(path).as_str()), (Change::Changed, "addons/Zammad/Archive/Mine.md"), "updated where it is, the name stays");
        assert!(!first.exists(), "never moved back, no second note");
        assert!(std::fs::read_to_string(&moved).unwrap().contains("title: Printer is back\n"));
        // the same proposal again changes nothing
        propose.propose(&layout_params(&again)).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(written(&out).1, Change::Unchanged);
    }

    // spec: EXT-099
    #[test]
    fn ext_099_the_name_is_frozen_at_creation_a_taken_name_gets_a_number_and_the_month_is_the_proposals() {
        let (mut v, _dir) = vault("layout-name");
        let propose = layout_propose(None);
        propose.propose(&layout_params(&sample())).unwrap();
        // two other items with the same name hint, one in the same month and one in another
        let item = |id: u64, month: &str| {
            let mut p = sample();
            for (k, value) in [("zammad-id", KeyValue::Number(id.into())), ("number", KeyValue::Quoted(format!("2026{id}")))] {
                p.keys.iter_mut().find(|x| x.key == k).unwrap().value = value;
            }
            p.name = "20264711 Printer".into();
            p.month = month.into();
            json!({"account": "Work", "id": id.to_string(), "layout": p})
        };
        propose.propose(&item(4712, "2026-10")).unwrap();
        propose.propose(&item(4713, "2025-02")).unwrap();
        let out = propose.apply(&mut v, "addons");
        let paths: Vec<String> = out.iter().map(|o| if let Outcome::Layout { path, .. } = o { rel(path) } else { panic!("{o:?}") }).collect();
        assert_eq!(paths[0], "addons/Zammad/2026/10/20264711 Printer.md");
        assert!(paths[1].starts_with("addons/Zammad/2026/10/20264711 Printer") && paths[1] != paths[0] && paths[1].ends_with(".md"), "a taken name gets a number: {paths:?}");
        assert_eq!(paths[2], "addons/Zammad/2025/02/20264711 Printer.md");
        // a name hint that changes later does not rename the note
        let mut renamed = sample();
        renamed.name = "20264711 Other title".into();
        propose.propose(&layout_params(&renamed)).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(rel(written(&out).0), paths[0]);
    }

    // spec: EXT-098
    #[test]
    fn ext_098_a_person_edit_of_an_owned_part_is_kept_in_a_block_below_it_and_a_text_of_the_persons_part_is_not() {
        let (mut v, dir) = vault("layout-conflict");
        let propose = layout_propose(None);
        propose.propose(&layout_params(&sample())).unwrap();
        let out = propose.apply(&mut v, "addons");
        let note = dir.join(written(&out).0);
        let original = std::fs::read_to_string(&note).unwrap();
        // text under the person's heading: kept, no copy
        std::fs::write(&note, format!("{original}my own thoughts\n")).unwrap();
        let mut changed = sample();
        changed.sections[0].body.text = "The printer works again.".into();
        propose.propose(&layout_params(&changed)).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!((written(&out).1, written(&out).2), (Change::Changed, 0));
        assert!(std::fs::read_to_string(&note).unwrap().contains("## My notes\n\nmy own thoughts\n\n<!-- shale: check 1 "));
        // an edit of an owned part that the source then changes: the new version, and the person's version in a block below it (OWN-009)
        let edited = std::fs::read_to_string(&note).unwrap().replace("works again", "was fixed by me");
        std::fs::write(&note, &edited).unwrap();
        changed.sections[0].body.text = "Third text.".into();
        propose.propose(&layout_params(&changed)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let (_, change, conflicts, _) = written(&out);
        assert_eq!((change, conflicts), (Change::Changed, 1));
        let copies: Vec<String> = std::fs::read_dir(note.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(" (conflict ") || n.contains(" (my edit ")).collect();
        assert!(copies.is_empty(), "a block, no copy of the note: {copies:?}");
        let text = std::fs::read_to_string(&note).unwrap();
        let at = |n: &str| text.find(n).unwrap_or_else(|| panic!("{n}: {text}"));
        assert!(at("Third text.") < at("<!-- shale: mine -->") && at("<!-- shale: mine -->") < at("was fixed by me") && at("was fixed by me") < at("<!-- /shale: mine -->"), "{text}");
        assert!(text.contains("my own thoughts\n\n<!-- shale: check 1 "), "{text}");
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_file_is_fetched_only_when_its_section_is_new_or_changed_and_written_below_the_files_folder() {
        let (mut v, dir) = vault("layout-files");
        let fetch = FakeFetch::with(&[("https://z.example/f/1", Some(&b"PNGDATA1"[..]))]);
        let propose = layout_propose(Some(Arc::clone(&fetch)));
        let mut p = sample();
        p.files = vec![file("f1", "1", "shot.png", "https://z.example/f/1", Some(8))];
        let go = |p: &LayoutProposal, v: &mut Vault| {
            propose.propose(&layout_params(p)).unwrap();
            propose.apply(v, "addons")
        };
        let out = go(&p, &mut v);
        let (path, change, ..) = written(&out);
        assert_eq!((change, fetch.calls()), (Change::New, 1));
        let files = "addons/Zammad/data/2026/10/20264711 Printer files/shot.png";
        assert_eq!(std::fs::read(dir.join(files)).unwrap(), b"PNGDATA1");
        let note = dir.join(path);
        let text = std::fs::read_to_string(&note).unwrap();
        assert!(text.contains(&format!("The printer is broken.\n\n- ![[{files}]]\n\n## My notes")), "{text}");
        // the same proposal: the section is kept, the file is not asked for again
        assert_eq!((written(&go(&p, &mut v)).1, fetch.calls()), (Change::Unchanged, 1));
        // the section changes: it is rewritten, but the file is there with its size, so it is not downloaded again
        p.sections[0].body.text = "Changed.".into();
        let out = go(&p, &mut v);
        assert_eq!((written(&out).1, fetch.calls()), (Change::Changed, 1));
        assert!(std::fs::read_to_string(&note).unwrap().contains(&format!("Changed.\n\n- ![[{files}]]\n")));
        // a file whose size the source does not say is downloaded again when its section changes, into the same file
        p.files[0].size = None;
        p.sections[0].body.text = "Changed twice.".into();
        assert_eq!((written(&go(&p, &mut v)).1, fetch.calls()), (Change::Changed, 2));
        assert_eq!(std::fs::read_dir(dir.join("addons/Zammad/data/2026/10/20264711 Printer files")).unwrap().count(), 1, "the same bytes are the same file, not a second one");
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_new_section_fetches_only_its_own_files_and_a_placeholder_puts_the_link_in_the_text() {
        let (mut v, dir) = vault("layout-new-section");
        let fetch = FakeFetch::with(&[("https://z.example/f/1", Some(&b"AAAA"[..])), ("https://z.example/f/2", Some(&b"BBBB"[..]))]);
        let propose = layout_propose(Some(Arc::clone(&fetch)));
        let mut p = sample();
        p.files = vec![file("f1", "1", "one.txt", "https://z.example/f/1", None)];
        propose.propose(&layout_params(&p)).unwrap();
        propose.apply(&mut v, "addons");
        assert_eq!(fetch.calls(), 1);
        p.sections.push(section("2", "See {{file:f2}} here"));
        p.files.push(file("f2", "2", "two.png", "https://z.example/f/2", None));
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(fetch.calls(), 2, "section 1 is kept: only the new section's file is asked for");
        let text = std::fs::read_to_string(dir.join(written(&out).0)).unwrap();
        let dir_rel = "addons/Zammad/data/2026/10/20264711 Printer files";
        assert!(text.contains(&format!("The printer is broken.\n\n- [[{dir_rel}/one.txt]]\n\n## 2. ")) && text.contains(&format!("See ![[{dir_rel}/two.png]] here\n\n## My notes")), "{text}");
        assert!(!text.contains("- ![[addons/Zammad/data/2026/10/20264711 Printer files/two.png]]"), "a file in the text is not listed below it too");
    }

    // spec: EXT-101, ZAM-054
    #[test]
    fn ext_101_a_small_file_that_repeats_an_earlier_one_of_the_item_is_left_out_and_counted() {
        let (mut v, dir) = vault("layout-logo");
        let logo = &b"\x89PNG tiny logo"[..];
        let fetch = FakeFetch::with(&[("https://z.example/l/1", Some(logo)), ("https://z.example/l/2", Some(logo)), ("https://z.example/l/3", Some(&b"other bytes"[..]))]);
        let propose = layout_propose(Some(Arc::clone(&fetch)));
        let mut p = sample();
        p.sections = vec![section("1", "a"), section("2", "b"), section("3", "c")];
        p.files = (1..=3).map(|i| FileRequest { skip_repeat_below: Some(10_000), ..file(&format!("l{i}"), &i.to_string(), &format!("logo{i}.png"), &format!("https://z.example/l/{i}"), None) }).collect();
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let (path, _, _, skipped) = written(&out);
        assert_eq!(skipped, 1, "the second logo is the first one again");
        let text = std::fs::read_to_string(dir.join(path)).unwrap();
        assert!(text.contains("logo1.png]]") && !text.contains("logo2.png") && text.contains("logo3.png]]"), "{text}");
        let folder = dir.join("addons/Zammad/data/2026/10/20264711 Printer files");
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 2);
    }

    // spec: EXT-101, DATA-021
    // the break: in `files::seen_in` delete the look at `is_save_leftover`
    #[test]
    fn ext_101_what_an_interrupted_write_left_of_a_small_picture_is_not_the_picture() {
        let (mut v, dir) = vault("layout-logo-left");
        let logo = &b"\x89PNG tiny logo"[..];
        let folder = dir.join("addons/Zammad/data/2026/10/20264711 Printer files");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(".shale-tmp-1-1"), logo).unwrap();
        let propose = layout_propose(Some(FakeFetch::with(&[("https://z.example/l/1", Some(logo))])));
        let mut p = sample();
        p.sections = vec![section("1", "a")];
        p.files = vec![FileRequest { skip_repeat_below: Some(10_000), ..file("l1", "1", "logo1.png", "https://z.example/l/1", None) }];
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let (path, _, _, skipped) = written(&out);
        assert_eq!(skipped, 0, "the picture is not there yet");
        assert!(std::fs::read_to_string(dir.join(path)).unwrap().contains("logo1.png]]"));
        assert_eq!(std::fs::read(folder.join("logo1.png")).unwrap(), logo);
    }

    // spec: EXT-101, ZAM-121, IMP-102, IMP-103
    #[test]
    fn ext_101_a_file_whose_bytes_the_vault_holds_is_linked_with_its_name_and_not_stored_again() {
        let (mut v, dir) = vault("layout-dedup");
        let data: Vec<u8> = (0..6000u32).map(|i| (i % 251) as u8).collect();
        let old = std::path::Path::new("z_media/2026/11/261101_old.pdf");
        std::fs::create_dir_all(dir.join("z_media/2026/11")).unwrap();
        std::fs::write(dir.join(old), &data).unwrap();
        crate::media::dedup::record(dir.path(), old);
        let fetch = FakeFetch::with(&[("https://z.example/f/1", Some(&data[..]))]);
        let propose = layout_propose(Some(fetch));
        let mut p = sample();
        p.files = vec![file("f1", "1", "report.pdf", "https://z.example/f/1", None)];
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let text = std::fs::read_to_string(dir.join(written(&out).0)).unwrap();
        assert!(text.contains("\n\n- [[z_media/2026/11/261101_old.pdf|report.pdf]]\n"), "{text}");
        assert!(!dir.join("addons/Zammad/data").exists(), "no files folder for it");
    }

    // spec: EXT-101, ZAM-053
    #[test]
    fn ext_101_a_file_over_the_cap_is_a_line_with_the_address_and_asks_for_nothing_and_a_file_the_source_does_not_give_is_left_out() {
        let (mut v, dir) = vault("layout-big");
        let fetch = FakeFetch::with(&[("https://z.example/f/gone", None)]);
        let propose = layout_propose(Some(Arc::clone(&fetch)));
        let mut p = sample();
        p.too_big = vec![TooBigFile { key: "big".into(), section: "1".into(), name: "big: one.csv".into(), size: 31_200_000, url: "https://z.example/#ticket/zoom/4711".into() }];
        p.files = vec![file("gone", "1", "gone.png", "https://z.example/f/gone", None)];
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let text = std::fs::read_to_string(dir.join(written(&out).0)).unwrap();
        assert!(text.contains("The printer is broken.\n\n- Not downloaded: big: one.csv, 31.2 MB, [open in Zammad](https://z.example/#ticket/zoom/4711)\n\n## My notes"), "{text}");
        assert!(!text.contains("gone.png") && fetch.calls() == 1, "{text}");
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_failed_request_writes_nothing_so_the_next_run_tries_again_and_no_connection_refuses_a_file() {
        let (mut v, dir) = vault("layout-fail");
        let propose = layout_propose(Some(FakeFetch::with(&[])));
        let mut p = sample();
        p.files = vec![file("f1", "1", "shot.png", "https://z.example/f/1", None)];
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.contains("no file at")), "{out:?}");
        assert!(!dir.join("addons/Zammad").exists(), "no note, no folder");
        let no_net = layout_propose(None);
        no_net.propose(&layout_params(&p)).unwrap();
        let out = no_net.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.contains("no connection")), "{out:?}");
    }

    // spec: EXT-033, EXT-096
    #[test]
    fn ext_033_a_layout_proposal_outside_the_granted_folders_is_refused() {
        let (mut v, _dir) = vault("layout-grant");
        let propose = layout_propose(None);
        propose.set_grant(Grant { folders: vec!["addons/Open".into()] });
        propose.propose(&layout_params(&sample())).unwrap();
        assert!(propose.apply(&mut v, "addons").is_empty(), "held, not refused");
        assert_eq!((propose.waiting(), propose.held_folders("addons", &Grant { folders: vec!["addons/Open".into()] })), (1, vec!["addons/Zammad".to_string()]));
        // the folder of the family, resolved, is what the grant must name
        propose.set_grant(Grant { folders: vec!["addons/Zammad".into()] });
        assert_eq!(rel(written(&propose.apply(&mut v, "addons")).0), "addons/Zammad/2026/10/20264711 Printer.md");
        assert_eq!(propose.waiting(), 0);
    }

    // ---------------------------------------------------------------- families (EXT-111 to EXT-114)

    use crate::addons::layout_note::contact_layout;
    use crate::addons::layout_note::zammad_fixture::{contact_item, contact_link};

    fn families_propose(folders: Arc<AccountFolders>) -> Arc<Propose> {
        let propose = Propose::with_families("zammad", folders, vec![zammad_layout(), contact_layout()], None, 1_000_000).unwrap();
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        propose
    }

    fn contact_params(id: u64, name: &str, emails: &[&str]) -> Value {
        json!({"account": "Work", "id": id.to_string(), "family": "contact", "layout": contact_item(id, name, emails)})
    }

    fn ticket_with(customer: Option<shale_source_protocol::NoteLink>, people: Vec<shale_source_protocol::NoteLink>) -> Value {
        let mut p = sample();
        if let Some(c) = customer {
            p.keys.push(LayoutKey { key: "customer".into(), value: KeyValue::Link(c) });
        }
        p.keys.push(LayoutKey { key: "people".into(), value: KeyValue::Links(people) });
        layout_params(&p)
    }

    fn laid(out: &[Outcome]) -> Vec<(String, String, PathBuf)> {
        out.iter()
            .map(|o| match o {
                Outcome::Layout { family, id, path, .. } => (family.clone(), id.clone(), path.clone()),
                other => panic!("a layout note: {other:?}"),
            })
            .collect()
    }

    // spec: EXT-112, EXT-111, EXT-108
    #[test]
    fn ext_112_a_proposal_is_checked_and_written_by_the_layout_of_its_family_and_an_unknown_family_is_refused() {
        let (mut v, dir) = vault("family-check");
        let propose = families_propose(AccountFolders::new("Zammad"));
        propose.propose(&contact_params(7, "Julia Agent", &["julia@acme.example"])).unwrap();
        propose.propose(&layout_params(&sample())).unwrap();
        let out = propose.apply(&mut v, "addons");
        let notes = laid(&out);
        assert_eq!((notes[0].0.as_str(), rel(&notes[0].2).as_str()), ("contact", "addons/Zammad-Kontakte/2026/12/Julia Agent.md"), "below the folder of its family, in its own month");
        assert_eq!((notes[1].0.as_str(), rel(&notes[1].2).as_str()), ("default", "addons/Zammad/2026/10/20264711 Printer.md"), "none means the main family, below the account's folder");
        let contact = std::fs::read_to_string(dir.join(&notes[0].2)).unwrap();
        assert!(
            contact.starts_with("---\ntype: zammad-contact\nzammad-account: Work\nzammad-user-id: 7\nname: Julia Agent\nemails: [julia@acme.example]\nzammad-updated-at: ")
                && !contact.contains("zammad-hash")
                && crate::own::line::without_line(&contact).ends_with("# Julia Agent\n\n## My notes\n"),
            "{contact}"
        );
        // checked by the layout of its family: a contact's keys are no ticket's, and a ticket's no contact's
        let mut as_main = contact_params(8, "Max", &[]);
        as_main.as_object_mut().unwrap().remove("family");
        assert!(propose.propose(&as_main).unwrap_err().message.contains("owns"), "the main family does not own `name`");
        let mut ticket_as_contact = layout_params(&sample());
        ticket_as_contact["family"] = json!("contact");
        assert!(propose.propose(&ticket_as_contact).is_err());
        // a family the add-on does not declare is refused, naming the declared ones
        let mut unknown = contact_params(9, "Max", &[]);
        unknown["family"] = json!("orders");
        let err = propose.propose(&unknown).unwrap_err();
        assert_eq!(err.code, INVALID_PARAMS);
        assert!(err.message.contains("orders") && err.message.contains("default, contact"), "{}", err.message);
        assert_eq!(propose.waiting(), 0, "nothing of the refused ones is queued");
        // the same proposal again changes nothing: the family has no fingerprint and compares the finished text
        propose.propose(&contact_params(7, "Julia Agent", &["julia@acme.example"])).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Layout { change: Change::Unchanged, conflicts: 0, .. }]), "{out:?}");
        // an edit of an owned key of a contact is no conflict (there is no hash to tell it by), and while the source says nothing new the person's value stays (OWN-009)
        let edited = std::fs::read_to_string(dir.join(&notes[0].2)).unwrap().replace("name: Julia Agent", "name: Julia A.");
        std::fs::write(dir.join(&notes[0].2), edited).unwrap();
        propose.propose(&contact_params(7, "Julia Agent", &["julia@acme.example"])).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Layout { change: Change::Unchanged, conflicts: 0, .. }]), "{out:?}");
        assert!(std::fs::read_to_string(dir.join(&notes[0].2)).unwrap().contains("name: Julia A.\n"), "the source did not change the name: the person's value stays");
        // the source changed the name: the new one is written and the person's value goes into a block (OWN-010), still no conflict copy
        propose.propose(&contact_params(7, "Julia Agent-Meyer", &["julia@acme.example"])).unwrap();
        let out = propose.apply(&mut v, "addons");
        // (`conflicts` counts the blocks made too, EXT-098: the one block of the person's old value)
        assert!(matches!(&out[..], [Outcome::Layout { change: Change::Changed, conflicts: 1, .. }]), "{out:?}");
        let now = std::fs::read_to_string(dir.join(&notes[0].2)).unwrap();
        assert!(now.contains("name: Julia Agent-Meyer\n"), "{now}");
        // the old value is inside a block, and nowhere else in the note
        let (open, close) = (now.find(crate::own::blocks::OPEN).expect("a block was made"), now.find(crate::own::blocks::CLOSE).expect("the block is closed"));
        assert!(open < close && now[open..close].contains("Julia A."), "the old value is in the block: {now}");
        assert!(!format!("{}{}", &now[..open], &now[close..]).contains("Julia A."), "and outside it nowhere: {now}");
        // no copy of the note is beside it
        let beside: Vec<String> = std::fs::read_dir(dir.join(&notes[0].2).parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("(conflict") || n.contains("(my edit")).collect();
        assert!(beside.is_empty(), "no copy file: {beside:?}");
    }

    // spec: EXT-112, EXT-113
    #[test]
    fn ext_112_the_proposals_of_an_account_are_written_in_the_order_they_were_sent_across_families() {
        let (mut v, dir) = vault("family-order");
        let propose = families_propose(AccountFolders::new("Zammad"));
        let julia = || contact_link(7, "Julia Agent");
        // the ticket before the contact it names: the person is text; the contact then the ticket: a link
        propose.propose(&ticket_with(Some(julia()), vec![julia()])).unwrap();
        propose.propose(&contact_params(7, "Julia Agent", &["julia@acme.example"])).unwrap();
        let mut second = sample();
        for (k, value) in [("zammad-id", KeyValue::Number(4712.into())), ("number", KeyValue::Quoted("20264712".into()))] {
            second.keys.iter_mut().find(|x| x.key == k).unwrap().value = value;
        }
        second.name = "20264712 Second".into();
        second.keys.push(LayoutKey { key: "customer".into(), value: KeyValue::Link(julia()) });
        second.keys.push(LayoutKey { key: "people".into(), value: KeyValue::Links(vec![julia(), contact_link(99, "Nobody Known")]) });
        propose.propose(&json!({"account": "Work", "id": "4712", "layout": second})).unwrap();
        let out = propose.apply(&mut v, "addons");
        let notes = laid(&out);
        assert_eq!(notes.iter().map(|n| (n.0.as_str(), n.1.as_str())).collect::<Vec<_>>(), [("default", "4711"), ("contact", "7"), ("default", "4712")], "in the order they were sent");
        let first = std::fs::read_to_string(dir.join(&notes[0].2)).unwrap();
        assert!(first.contains("customer: Julia Agent\n") && first.contains("people: [Julia Agent]\n") && !first.contains("[["), "the contact was not there yet: text, as today: {first}");
        let link = "[[addons/Zammad-Kontakte/2026/12/Julia Agent|Julia Agent]]";
        let after = std::fs::read_to_string(dir.join(&notes[2].2)).unwrap();
        assert!(after.contains(&format!("customer: \"{link}\"\n")) && after.contains(&format!("people: [\"{link}\", Nobody Known]\n")), "the contact written earlier in the batch is found: {after}");
        // the first ticket is not repaired when its target appears later, and written again it resolves again
        assert_eq!(std::fs::read_to_string(dir.join(&notes[0].2)).unwrap(), first);
        propose.propose(&ticket_with(Some(julia()), vec![julia()])).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(laid(&out)[0].2, notes[0].2, "the same note");
        let again = std::fs::read_to_string(dir.join(&notes[0].2)).unwrap();
        assert!(again.contains(&format!("customer: \"{link}\"\n")) && again.contains(&format!("people: [\"{link}\"]\n")), "{again}");
        // two notes with the identity: no link, the label as text
        std::fs::create_dir_all(dir.join("addons/Zammad-Kontakte/Copy")).unwrap();
        std::fs::copy(dir.join(&notes[1].2), dir.join("addons/Zammad-Kontakte/Copy/Julia twin.md")).unwrap();
        // (the writer keeps its indexes across batches, EXT-118: a note the person added is seen after a pause, which the test stands in for)
        propose.expire_indexes();
        propose.propose(&ticket_with(Some(julia()), vec![])).unwrap();
        propose.apply(&mut v, "addons");
        assert!(std::fs::read_to_string(dir.join(&notes[0].2)).unwrap().contains("customer: Julia Agent\n"), "a link to the wrong note is worse than text");
    }

    // spec: EXT-113
    #[test]
    fn ext_113_a_link_to_a_family_the_add_on_does_not_declare_or_with_other_identity_keys_is_refused() {
        let propose = families_propose(AccountFolders::new("Zammad"));
        let mut other = contact_link(7, "Julia");
        other.family = Some("someone-elses".into());
        let err = propose.propose(&ticket_with(Some(other), vec![])).unwrap_err();
        assert_eq!(err.code, INVALID_PARAMS);
        assert!(err.message.contains("someone-elses") && err.message.contains("another add-on"), "{}", err.message);
        let mut wrong_keys = contact_link(7, "Julia");
        wrong_keys.keys[1].key = "zammad-id".into();
        assert!(propose.propose(&ticket_with(None, vec![wrong_keys])).unwrap_err().message.contains("identity keys"));
        // a link with no family is text and needs no family
        let text = shale_source_protocol::NoteLink { label: "Robot".into(), family: None, keys: vec![] };
        propose.propose(&ticket_with(Some(text), vec![])).unwrap();
        assert_eq!(propose.waiting(), 1);
    }

    // spec: EXT-038
    // spec: EXT-111, ADDON-006
    #[test]
    fn ext_111_a_family_folder_the_person_chose_is_used_and_one_that_fails_the_check_writes_nothing_for_that_family_only() {
        let (mut v, dir) = vault("family-folder");
        let folders = AccountFolders::new("Zammad");
        folders.set_families(HashMap::from([("contact".to_string(), "Kontakte/Zammad".to_string())]));
        let propose = families_propose(Arc::clone(&folders));
        propose.propose(&contact_params(7, "Julia Agent", &[])).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(rel(&laid(&out)[0].2), "addons/Kontakte/Zammad/2026/12/Julia Agent.md", "the person's folder, shared by every account");
        // a folder that is not usable stops that family's writes with a refusal that names the setting; the ticket is written as before
        folders.set_families(HashMap::from([("contact".to_string(), "../outside".to_string())]));
        propose.propose(&contact_params(8, "Max", &[])).unwrap();
        propose.propose(&layout_params(&sample())).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[0], Outcome::Refused { why, .. } if why.contains("Address book folder")), "{out:?}");
        assert!(matches!(&out[1], Outcome::Layout { family, .. } if family == "default"), "{out:?}");
        assert!(!dir.join("outside").exists() && !dir.join("addons/outside").exists());
        // a subfolder of the account's folder: the scan of the ticket's family leaves it out
        let mut sub = contact_layout();
        sub.folder = None;
        sub.subfolder = Some("People".into());
        sub.address_book = None;
        let propose = Propose::with_families("zammad", AccountFolders::new("Zammad"), vec![zammad_layout(), sub], None, 1000).unwrap();
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        propose.propose(&contact_params(5, "Sub Person", &[])).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(rel(&laid(&out)[0].2), "addons/Zammad/People/2026/12/Sub Person.md", "below the account's folder");
        let mut odd = sample();
        odd.keys.iter_mut().find(|k| k.key == "zammad-id").unwrap().value = KeyValue::Number(5.into());
        propose.propose(&json!({"account": "Work", "id": "5", "layout": odd})).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Layout { change: Change::New, .. }]), "the contact note of the subfolder is not read as the ticket 5: {out:?}");
    }

    // spec: EXT-120, EXT-111
    #[test]
    fn ext_120_a_family_folder_inside_or_holding_the_folder_of_another_add_on_or_a_core_source_writes_nothing_for_that_family() {
        let (mut v, dir) = vault("family-claims");
        let folders = AccountFolders::new("Zammad");
        folders.set_others(vec![collide::Claim { owner: "the add-on Paper".into(), folder: "Kontakte/Paper".into() }, collide::Claim { owner: "Shale's chat archive".into(), folder: "Zammad-Work/Chat".into() }]);
        let propose = families_propose(Arc::clone(&folders));
        // the contacts of the manifest's folder are free, so the contact and the ticket are written
        propose.propose(&contact_params(1, "Julia", &[])).unwrap();
        propose.propose(&layout_params(&sample())).unwrap();
        assert!(propose.apply(&mut v, "addons").iter().all(|o| matches!(o, Outcome::Layout { .. })));
        // the person's folder lies inside another add-on's, and the ticket's account folder holds a core source's: each refused, naming its setting
        folders.set_families(HashMap::from([("contact".to_string(), "Kontakte/Paper/Zammad".to_string())]));
        propose.propose(&contact_params(2, "Max", &[])).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.starts_with("Address book folder") && why.contains("lies inside") && why.contains("the add-on Paper")), "{out:?}");
        assert!(!dir.join("addons/Kontakte/Paper/Zammad").exists(), "nothing is written there");
        folders.set_families(HashMap::new());
        folders.set(HashMap::from([("Work".to_string(), "Zammad-Work".to_string())]));
        propose.propose(&layout_params(&sample())).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.starts_with("Account folder") && why.contains("holds") && why.contains("Shale's chat archive")), "{out:?}");
        // another folder frees it again
        folders.set(HashMap::from([("Work".to_string(), "Zammad-Free".to_string())]));
        propose.propose(&layout_params(&sample())).unwrap();
        assert!(matches!(&propose.apply(&mut v, "addons")[..], [Outcome::Layout { .. }]));
    }

    // spec: EXT-114
    #[test]
    fn ext_114_a_proposal_of_an_address_book_family_that_names_a_key_of_the_matching_is_refused() {
        let propose = families_propose(AccountFolders::new("Zammad"));
        let mut p = contact_item(7, "Julia", &[]);
        p.keys.push(LayoutKey { key: "own-contact".into(), value: KeyValue::Text("[[Mine/Julia]]".into()) });
        let err = propose.propose(&json!({"account": "Work", "id": "7", "family": "contact", "layout": p})).unwrap_err();
        assert!(err.message.contains("own-contact"), "{}", err.message);
    }
}
