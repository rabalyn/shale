//! The services a started add-on is served (EXT-055, EXT-057, EXT-101 to EXT-103, #1020): one [`Services`] per started add-on, the
//! [`ServiceHandler`] of its host. It routes `vault/propose` (the proposals wait for the UI thread that owns the vault, which
//! writes them with [`Services::apply`]), `vault/list` and `vault/retire` (the add-on's own notes, below each account's own folder)
//! and `vault/state` (small per-vault values), each only to an add-on that negotiated the feature of the method (EXT-094). The
//! files of a proposal come through the add-on's own connection into the host's spool (`http/request` with `to_blob`).
//!
//! What the services need of the open vault (its folder, the addons folder setting) is bound when a vault is open
//! ([`Services::bind`], every frame, changing nothing while the vault stays) and dropped when none is: an add-on asks for a service
//! with no vault open gets an error, and a proposal that waited for a vault that is closed now is dropped with it.

use super::page::name_of;
use crate::addons::layout_note::collide::Claim;
use crate::addons::layout_note::files::Fetch;
use crate::addons::layout_note::Families;
use crate::extension::chat::services::ChatServices;
use crate::extension::net::NetService;
use crate::extension::services::binding::{Asked, Binding, Works};
use crate::extension::services::clicks::Clicks;
use crate::extension::services::device_state::DeviceStore;
use crate::extension::services::folders::AccountFolders;
use crate::extension::services::ledger::Ledger;
use crate::extension::services::net::NetFetch;
use crate::extension::services::propose::{uses_links, Grant, Propose, Pumped};
use crate::extension::services::spool::Spool;
use crate::extension::services::state::StateService;
use crate::extension::services::vault::VaultService;
use crate::extension::services::{Dispatch, ServiceHandler};
use crate::git::TreeLock;
use crate::vault::Vault;
use serde_json::Value;
use shale_source_protocol::framing::{Message, Request, RpcError, INTERNAL_ERROR};
use shale_source_protocol::{feature, methods, Manifest, NoteLayout, PendingProposal};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};

/// The most bytes of one file of a proposal (EXT-101): a file over it is refused, whatever the account's own cap says (the add-on
/// sends a file over the account's cap as a `too_big` entry with no request).
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is bound while a vault is open.
struct Bound {
    root: PathBuf,
    addons_folder: String,
    dispatch: Arc<Dispatch>,
    propose: Option<Arc<Propose>>,
    vault: Option<Arc<VaultService>>,
    /// The number of this binding of the services to the vault (EXT-410): the requests that reach this dispatch are answered only while it is the bound one.
    binding: Arc<Binding>,
}

impl Bound {
    /// The vault is closed or another one opened: the writer of the vault's layout notes stops after the note it is writing (EXT-118), and the binding
    /// is closed, so nothing that reaches these services is answered any more, whatever its run (EXT-410).
    fn stop(&self) {
        self.binding.close();
        if let Some(p) = &self.propose {
            p.close();
        }
    }

    /// The services are given up for good (not kept for the same vault to come back): the ledger accepts nothing more and never rewrites its file, so it
    /// cannot replace what the ledger of the next binding of the same file holds (EXT-410).
    fn give_up(&self) {
        self.stop();
        if let Some(ledger) = self.propose.as_ref().and_then(|p| p.ledger()) {
            ledger.close();
        }
    }
}

/// The services of one started add-on.
pub struct Services {
    id: String,
    /// The families of the manifest's `note_layout` and `note_layouts`: an add-on that declares one proposes layout notes and lists and
    /// retires them (EXT-095, EXT-102, EXT-111).
    layout: Option<Families>,
    folders: Arc<AccountFolders>,
    net: Arc<NetService>,
    spool: Arc<Spool>,
    /// Set when the add-on wrote a value of `vault/state`: the window reads the vault's settings again.
    changed: Arc<AtomicBool>,
    bound: Mutex<Option<Bound>>,
    /// The services of the vault that was closed: when the same vault is opened again they are taken back, with what was not written yet
    /// (EXT-118); another vault drops them.
    parked: Mutex<Option<Bound>>,
    /// The runs and retentions that go on and the binding they were started with (EXT-410); the gate of every dispatch asks it.
    works: Arc<Works>,
    /// The requests only a chat add-on sends (`account/session`, `net/allow`, EXT-171, EXT-172): they need no vault, so they are answered before one is asked for.
    chat: Mutex<Option<Arc<ChatServices>>>,
    /// The vault's lock of the window (SYNC-013), which the writes of the notes hold; the window sets it once, before it writes anything.
    tree: Mutex<TreeLock>,
    /// Set for an add-on whose new notes come only from a click (EXT-324): a proposal that makes a note is taken only in the vault of its click.
    clicks: Mutex<Option<Arc<Clicks>>>,
    /// The documents of an add-on that declares `[[state]]` (EXT-485); they need no vault.
    device: Mutex<Option<Arc<DeviceStore>>>,
    /// The source folders are being moved (ADDON-028): nothing is written or retired until it goes on.
    paused: AtomicBool,
}

impl Services {
    /// The services of add-on `id`. `net` is its connection service, whose `to_blob` answers go into `spool` (EXT-101).
    pub fn new(id: &str, manifest: Option<&Manifest>, net: Arc<NetService>, spool: Arc<Spool>) -> Arc<Services> {
        net.set_spool(Arc::clone(&spool), MAX_FILE_BYTES);
        net.limit_to_reads(manifest);
        // what a write that ended badly left of its downloads goes with the start of the add-on
        let _ = std::fs::remove_dir_all(spool.dir().with_file_name("addon-scratch"));
        // the core splits a layout note into parts only with the layout of the add-on that wrote it, so a rewrite by the host (a rename that points a link at another file) is no
        // edit of it (OWN-013, #1409); stopping the add-on does not take the layout away, it is still the right one for the notes it wrote
        if let Some(m) = manifest {
            crate::addons::layout_note::rewrite::register(id, &m.layouts());
        }
        Arc::new(Services {
            id: id.to_string(),
            layout: manifest.and_then(Families::of),
            folders: AccountFolders::new(&name_of(id)),
            net,
            spool,
            changed: Arc::new(AtomicBool::new(false)),
            bound: Mutex::new(None),
            parked: Mutex::new(None),
            works: Arc::new(Works::default()),
            chat: Mutex::new(None),
            tree: Mutex::new(TreeLock::unbound()),
            clicks: Mutex::new(None),
            device: Mutex::new(None),
            paused: AtomicBool::new(false),
        })
    }

    /// Where this add-on's documents are kept (EXT-487): set once after [`Services::new`], for an add-on that declares any.
    pub fn set_device_state(&self, data_root: &std::path::Path, manifest: Option<&Manifest>) {
        let declared = manifest.map(|m| m.state.as_slice()).unwrap_or_default();
        *lock(&self.device) = (!declared.is_empty()).then(|| Arc::new(crate::extension::takeover::with_old_files(data_root, &self.id, DeviceStore::new(data_root, &self.id, declared))));
    }

    /// `device/state`: only for an add-on with `[[state]]` that named the feature (EXT-485, EXT-486).
    fn device_state(&self, request: &Request, features: &[String]) -> Result<Value, RpcError> {
        let store = lock(&self.device).clone();
        match store {
            Some(s) if features.iter().any(|f| f == feature::DEVICE_STATE) => s.handle(&request.params),
            _ => Err(RpcError::new(shale_source_protocol::framing::METHOD_NOT_FOUND, format!("the host does not offer {} without the {} feature", request.method, feature::DEVICE_STATE))),
        }
    }

    /// The private folder for the downloads of the notes: next to the spool, outside the vault.
    fn scratch(&self) -> PathBuf {
        self.spool.dir().with_file_name("addon-scratch")
    }

    /// The vault's lock of the window: the notes of this add-on are written inside a hold of it (SYNC-013, #1377), also by the writers that run already.
    pub fn set_tree(&self, tree: TreeLock) {
        for bound in [&self.bound, &self.parked] {
            if let Some(b) = lock(bound).as_ref() {
                if let Some(p) = &b.propose {
                    p.set_tree(tree.clone());
                }
                if let Some(v) = &b.vault {
                    v.set_tree(tree.clone());
                }
            }
        }
        *lock(&self.tree) = tree;
    }

    /// The window says every frame whether the source folders are being moved or were moved by a newer Shale (ADDON-028, #1389): the proposals wait,
    /// the notes of the writer queue are not started, a retirement is refused with an error the add-on can repeat.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
        for bound in [&self.bound, &self.parked] {
            if let Some(b) = lock(bound).as_ref() {
                if let Some(p) = &b.propose {
                    p.set_paused(paused);
                }
                if let Some(v) = &b.vault {
                    v.set_paused(paused);
                }
            }
        }
    }

    /// The add-on is a chat add-on: its session and run-time host requests are answered by `chat` (EXT-171, EXT-172).
    pub fn set_chat(&self, chat: Arc<ChatServices>) {
        *lock(&self.chat) = Some(chat);
    }

    /// The add-on makes a note only after a click: `clicks` knows them, and a proposal of a new note that no click in the bound vault asked for is refused (EXT-324).
    pub fn set_clicks(&self, clicks: Arc<Clicks>) {
        *lock(&self.clicks) = Some(clicks);
    }

    /// The features of protocol 1.1 the host serves this add-on beyond the accounts' (EXT-094, EXT-101 to EXT-103): the add-on's `hello`
    /// lists them too to use them.
    pub fn features(&self) -> Vec<&'static str> {
        let mut features = vec![feature::VAULT_STATE, feature::HTTP_BLOB, feature::HTTP_READ];
        if self.layout.is_some() {
            features.extend([feature::VAULT_LAYOUT, feature::VAULT_RETIRE, feature::VAULT_FAMILIES]);
        }
        if lock(&self.device).is_some() {
            features.push(feature::DEVICE_STATE);
        }
        features
    }

    /// The folders of the accounts' notes, by account id, as their records name them (an empty one: the add-on's own, EXT-038).
    pub fn set_account_folders(&self, folders: HashMap<String, String>) {
        self.folders.set(folders);
    }

    /// The folders the person chose for the families, by family name (`addons.<id>.folders.<family>`, the folder of an address book, EXT-111).
    pub fn set_family_folders(&self, folders: HashMap<String, String>) {
        self.folders.set_families(folders);
    }

    /// The folders that other add-ons and the core sources write into: a family folder of this add-on may not lie inside or hold one (EXT-120).
    pub fn set_other_folders(&self, claims: Vec<Claim>) {
        self.folders.set_others(claims);
    }

    /// Binds the services to the open vault at `root` with its addons folder setting, or to none. Nothing changes while the vault and
    /// the setting stay the same.
    pub fn bind(&self, root: Option<&Path>, addons_folder: &str) {
        let mut bound = lock(&self.bound);
        let mut parked = lock(&self.parked);
        let Some(root) = root else {
            // the vault is closed: the writer stops after the note it is writing, what is unwritten waits for the same vault (EXT-118)
            if let Some(b) = bound.take() {
                b.stop();
                if let Some(other) = parked.replace(b) {
                    other.give_up();
                }
            }
            return;
        };
        if bound.as_ref().is_some_and(|b| b.root == root && b.addons_folder == addons_folder) {
            return;
        }
        // what is given up closes its ledger before `make` opens one for the same file again (a changed addons folder is the same vault, EXT-410)
        if let Some(old) = bound.take() {
            old.give_up();
        }
        let back = match parked.take() {
            Some(b) if b.root == root && b.addons_folder == addons_folder => Some(b),
            Some(other) => {
                other.give_up();
                None
            }
            None => None,
        };
        let now = back.unwrap_or_else(|| self.make(root, addons_folder));
        // (a binding that is taken back is a new one: a run of the earlier time is not served by it)
        self.works.open(&now.binding);
        *bound = Some(now);
    }

    /// The ledger of this add-on's accepted and not yet written proposals in the vault at `root` (EXT-289): a file of the vault's device-local folder,
    /// never in a folder that travels with a synced vault.
    fn open_ledger(&self, root: &Path) -> Ledger {
        let name = format!("{}.jsonl", crate::fsutil::portable_name(&self.id, 100));
        let path = crate::device_local::local_dir(root).join("addon-ledger").join(name);
        match crate::device_local::write_path(root, &path) {
            Ok(checked) => Ledger::open(&checked),
            Err(e) => Ledger::unusable(&path, &e.to_string()),
        }
    }

    /// The run of `account` begins (EXT-410): the services remember the binding it was started with, with the ledger of that vault, from before its
    /// request leaves until [`Services::run_ended`]. Returns the proposals of `account` that the host accepted and has not written yet, to name to the
    /// add-on at this run (feature `sync-pending`, EXT-289). Nothing is remembered and nothing named while no vault is open. Call it once, when the run
    /// starts, after the caller has seen that no run and no retention of the account is going, and start the run then.
    pub fn pending(&self, account: &str) -> Vec<PendingProposal> {
        let bound = lock(&self.bound);
        let Some(b) = bound.as_ref() else { return Vec::new() };
        let ledger = b.propose.as_ref().and_then(|p| p.ledger());
        self.works.begin(account, &b.binding, ledger.clone());
        ledger.map(|l| l.begin_run(account)).unwrap_or_default()
    }

    /// The retention of `account` is about to be asked of the add-on (`usage/prune`, EXT-410): the binding it is started with is remembered until
    /// [`Services::retention_ended`]. Call it before the request leaves, and only when no run and no retention of the account is going.
    pub fn begin_retention(&self, account: &str) {
        if let Some(b) = lock(&self.bound).as_ref() {
            self.works.begin(account, &b.binding, None);
        }
    }

    /// The retention of `account` is over, or it could not be started (EXT-410).
    pub fn retention_ended(&self, account: &str) {
        self.works.end(account);
    }

    /// The accounts whose run or retention was started for an earlier binding than the bound one (all of them when no vault is bound): the scheduler asks
    /// each to stop (EXT-410). They are named again at every call until they have ended.
    pub fn left(&self) -> Vec<String> {
        let now = lock(&self.bound).as_ref().map(|b| b.binding.number());
        self.works.left(now)
    }

    /// A request of the host that was sent under an earlier binding than the bound one is still open (EXT-411): the vault requests of the add-on are refused
    /// with `STALE_ACTION` meanwhile, so a sync or a retention in the vault that is bound now waits until it has ended (EXT-412). A request of the bound binding is no reason.
    pub fn earlier_open(&self) -> bool {
        let now = lock(&self.bound).as_ref().map(|b| b.binding.number());
        self.works.other_open(now)
    }

    /// The add-on has not answered a request about its caches yet (`usage`, `usage/clear`): it would refuse a run as busy, so a run waits (EXT-412).
    pub fn caches_open(&self) -> bool {
        self.works.caches_open()
    }

    /// The run of `account` is over, `clean` when it ended well, had no more pages, was not cancelled and had no error (EXT-289): the entries it was told to
    /// propose again and did not are dropped then, and stay after any other run. Only an add-on that negotiated `sync-pending` is told them, so the caller
    /// passes `clean` false for one that did not. The end is told to the ledger of the vault the run was started for, and `clean` counts only while that
    /// vault is still the bound one (EXT-410): a run that was left ended on the other vault's items. A run that was never begun changes nothing.
    pub fn run_ended(&self, account: &str, clean: bool) {
        let Some(work) = self.works.end(account) else { return };
        let bound = lock(&self.bound).as_ref().is_some_and(|b| b.binding.number() == work.binding);
        if let Some(ledger) = work.ledger {
            ledger.end_run(account, clean && bound);
        }
    }

    /// What the person is to be told about the ledgers of this add-on (a damaged one that was set aside, one that cannot be read), once.
    pub fn take_notices(&self) -> Vec<String> {
        lock(&self.bound).as_ref().and_then(|b| b.propose.as_ref()).and_then(|p| p.ledger()).map(|l| l.take_notices()).unwrap_or_default()
    }

    /// The gate of the dispatch of one binding (EXT-410): a request for `vault/propose`, `vault/list`, `vault/retire` or `vault/state` is answered only
    /// while `binding` is the bound one and the run or retention of the account it names was started with it. It is the dispatch's own, so the vault the
    /// route then serves is the one that was checked.
    fn gate(&self, binding: &Arc<Binding>) -> impl Fn(&Request) -> Result<(), RpcError> + Send + Sync + 'static {
        let (works, binding) = (Arc::clone(&self.works), Arc::clone(binding));
        move |request: &Request| {
            if !matches!(request.method.as_str(), methods::VAULT_PROPOSE | methods::VAULT_LIST | methods::VAULT_RETIRE | methods::VAULT_STATE) {
                return Ok(());
            }
            works.admits(request.params.get("account").and_then(Value::as_str), &binding)
        }
    }

    fn make(&self, root: &Path, addons_folder: &str) -> Bound {
        let fetch: Arc<dyn Fetch> = Arc::new(NetFetch { net: Arc::clone(&self.net), spool: Arc::clone(&self.spool) });
        let propose = match Propose::build(&self.id, Arc::clone(&self.folders), self.layout.clone().map(|l| (l, Some(fetch), MAX_FILE_BYTES))) {
            Ok(p) => {
                p.set_ledger(Arc::new(self.open_ledger(root)));
                p.set_tree(lock(&self.tree).clone());
                p.set_scratch(self.scratch());
                p.set_paused(self.paused.load(Ordering::SeqCst));
                Some(p)
            }
            Err(why) => {
                tracing::warn!("the add-on {} cannot propose notes: {why}", self.id);
                None
            }
        };
        let binding = Arc::new(Binding::default());
        let mut dispatch = Dispatch::new().only_when(self.gate(&binding)).route_feature(methods::VAULT_STATE, feature::VAULT_STATE, StateService::with_flag(root, &self.id, Arc::clone(&self.changed)).route());
        if let Some(p) = &propose {
            dispatch = dispatch.route(methods::VAULT_PROPOSE, p.route()).gate_param(methods::VAULT_PROPOSE, "layout", feature::VAULT_LAYOUT).gate_param(methods::VAULT_PROPOSE, "family", feature::VAULT_FAMILIES).gate_when(
                methods::VAULT_PROPOSE,
                "a link value",
                feature::VAULT_FAMILIES,
                uses_links,
            );
        }
        let mut vault_service = None;
        if let Some(families) = &self.layout {
            let vault = VaultService::new(root, addons_folder, Arc::clone(&self.folders), families.clone());
            vault.set_tree(lock(&self.tree).clone());
            vault.set_paused(self.paused.load(Ordering::SeqCst));
            vault.set_binding(Arc::clone(&binding));
            vault_service = Some(Arc::clone(&vault));
            dispatch = dispatch
                .route_feature(methods::VAULT_LIST, feature::VAULT_RETIRE, vault.route_list())
                .route_feature(methods::VAULT_RETIRE, feature::VAULT_RETIRE, vault.route_retire())
                .gate_param(methods::VAULT_LIST, "family", feature::VAULT_FAMILIES)
                .gate_param(methods::VAULT_RETIRE, "family", feature::VAULT_FAMILIES);
        }
        Bound { root: root.to_path_buf(), addons_folder: addons_folder.to_string(), dispatch: Arc::new(dispatch), propose, vault: vault_service, binding }
    }

    /// The call of every frame, on the thread that owns `vault` (EXT-057, EXT-118): hands what `grant` allows to the background writer, writes the
    /// whole notes that fit in the frame's budget and takes what the writer has finished. Nothing is written while the services are not bound to
    /// this vault. The outcomes say what became of each (EXT-098, EXT-101).
    pub fn pump(&self, vault: &mut Vault, grant: Grant) -> Pumped {
        let (propose, addons_folder) = match lock(&self.bound).as_ref().filter(|b| b.root == vault.root) {
            Some(b) => (b.propose.clone(), b.addons_folder.clone()),
            None => return Pumped { idle: true, ..Pumped::default() },
        };
        let Some(propose) = propose else { return Pumped { idle: true, ..Pumped::default() } };
        propose.set_grant(grant);
        propose.pump(vault, &addons_folder)
    }

    /// [`Services::pump`] until everything covered is written (tests only: they have no frames).
    #[cfg(test)]
    pub fn apply(&self, vault: &mut Vault, grant: Grant) -> Vec<crate::extension::services::propose::Outcome> {
        let (propose, addons_folder) = match lock(&self.bound).as_ref().filter(|b| b.root == vault.root) {
            Some(b) => (b.propose.clone(), b.addons_folder.clone()),
            None => return Vec::new(),
        };
        let Some(propose) = propose else { return Vec::new() };
        propose.set_grant(grant);
        propose.apply(vault, &addons_folder)
    }

    /// The notes written and the notes handed to the writer in the batch it is writing (EXT-118); none while it writes nothing.
    pub fn progress(&self) -> Option<(usize, usize)> {
        lock(&self.bound).as_ref().and_then(|b| b.propose.as_ref()).and_then(|p| p.progress())
    }

    /// The folders (vault-relative, resolved) that held proposals want to write into and `grant` does not cover: the person is asked about
    /// them (EXT-020, EXT-033, EXT-120).
    pub fn held_folders(&self, grant: &Grant) -> Vec<String> {
        let bound = lock(&self.bound);
        bound.as_ref().and_then(|b| b.propose.as_ref().map(|p| p.held_folders(&b.addons_folder, grant))).unwrap_or_default()
    }

    /// Every folder the add-on writes into for `accounts`, accounts and families, vault-relative and resolved (EXT-120); none while no vault
    /// is open.
    pub fn write_folders(&self, accounts: &[String]) -> Vec<String> {
        let bound = lock(&self.bound);
        bound.as_ref().and_then(|b| b.propose.as_ref().map(|p| p.write_folders(&b.addons_folder, accounts))).unwrap_or_default()
    }

    /// The families of the add-on that are address books (EXT-114): the matching of their contacts is the host's (EXT-115).
    pub fn address_books(&self) -> Vec<NoteLayout> {
        let Some(families) = &self.layout else { return Vec::new() };
        families.names().into_iter().filter_map(|n| families.get(Some(n)).ok()).filter(|l| l.address_book.is_some()).cloned().collect()
    }

    /// Whether every note the add-on proposed is written: nothing waits in the queue (EXT-112, EXT-115).
    pub fn all_written(&self) -> bool {
        lock(&self.bound).as_ref().and_then(|b| b.propose.as_ref()).is_none_or(|p| p.waiting() == 0)
    }

    /// Whether the add-on wrote a value of `vault/state` since the last call.
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::SeqCst)
    }
}

impl ServiceHandler for Services {
    fn take_over(&self, request: Request, accounts: &HashSet<String>, features: &[String], out: &Sender<Message>) -> Option<Request> {
        let chat = lock(&self.chat).clone();
        match chat {
            Some(c) => c.take_over(request, accounts, features, out),
            None => Some(request),
        }
    }

    fn handle(&self, request: &Request, accounts: &HashSet<String>, features: &[String]) -> Result<Value, RpcError> {
        if ChatServices::handles(&request.method) {
            let chat = lock(&self.chat).clone();
            return match chat {
                Some(c) => c.handle(request, accounts, features),
                None => Err(RpcError::new(shale_source_protocol::framing::METHOD_NOT_FOUND, format!("the host does not offer {} to this add-on", request.method))),
            };
        }
        if request.method == methods::DEVICE_STATE {
            return self.device_state(request, features);
        }
        // (the vault is looked at together with what serves it: a vault that is bound after this line gets nothing of this request)
        let bound = lock(&self.bound).as_ref().map(|b| (b.root.clone(), Arc::clone(&b.dispatch)));
        match bound {
            Some((root, d)) => {
                if request.method == methods::VAULT_PROPOSE {
                    if let Some(clicks) = lock(&self.clicks).as_ref() {
                        clicks.check(&root, &request.params)?;
                    }
                }
                d.handle(request, accounts, features)
            }
            None => Err(RpcError::new(INTERNAL_ERROR, "no vault is open: the notes of an add-on have nowhere to go")),
        }
    }

    /// Every request of the host but `ssp/ping` and `tasks/cancel` (which belong to no action) is remembered with the account its params name and the number of
    /// the binding that is bound now, taken while `bound` is held, so a bind is before or after it (EXT-411). `sync` and `usage/prune` are remembered too: their
    /// run is, but the second entry keeps a late request refused when the window stopped waiting.
    fn asked(&self, method: &str, params: &Value) -> Option<Asked> {
        if matches!(method, methods::PING | methods::TASKS_CANCEL) {
            return None;
        }
        let bound = lock(&self.bound);
        let number = bound.as_ref().map_or(0, |b| b.binding.number());
        if matches!(method, methods::USAGE | methods::USAGE_CLEAR) {
            return Some(self.works.ask_caches(number));
        }
        Some(self.works.ask(params.get("account").and_then(Value::as_str), number))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::zammad_fixture::item;
    use crate::extension::services::propose::Outcome;
    use serde_json::json;
    use shale_source_protocol::framing::{Id, METHOD_NOT_FOUND};
    use shale_source_protocol::VaultPropose;
    use test_dir::TestDir;

    fn manifest() -> Manifest {
        toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the Zammad add-on reads")
    }

    fn services(dir: &TestDir, with_layout: bool) -> Arc<Services> {
        let spool = Arc::new(Spool::new(&dir.join("spool")).unwrap());
        let manifest = manifest();
        Services::new("zammad", with_layout.then_some(&manifest), Arc::new(NetService::new()), spool)
    }

    fn request(method: &str, params: Value) -> Request {
        Request { id: Id::Number(1), method: method.to_string(), params }
    }

    fn features(all: &[&str]) -> Vec<String> {
        all.iter().map(|f| (*f).to_string()).collect()
    }

    fn work() -> HashSet<String> {
        HashSet::from(["Work".to_string()])
    }

    // spec: EXT-094, EXT-101, EXT-102, EXT-103, EXT-095, EXT-111
    #[test]
    fn ext_103_the_host_announces_the_services_it_serves_by_the_manifest_of_the_add_on() {
        let d = TestDir::new("services-features");
        assert_eq!(services(&d, false).features(), [feature::VAULT_STATE, feature::HTTP_BLOB, feature::HTTP_READ], "state, blobs and big answers need no layout");
        assert_eq!(services(&d, true).features(), [feature::VAULT_STATE, feature::HTTP_BLOB, feature::HTTP_READ, feature::VAULT_LAYOUT, feature::VAULT_RETIRE, feature::VAULT_FAMILIES], "a layout adds the notes and their retirement");
    }

    // spec: EXT-485
    #[test]
    fn ext_485_the_services_answer_device_state_without_a_vault_and_only_for_the_feature() {
        let d = TestDir::new("services-device-state");
        let s = services(&d, true);
        let mut declaring = manifest();
        declaring.state = vec![shale_source_protocol::StateDecl { id: "people".into(), kind: shale_source_protocol::StateKind::Data, max_size: 4096 }];
        let read = request(methods::DEVICE_STATE, json!({"op": "read", "document": "people"}));
        let named = [feature::DEVICE_STATE.to_string()];
        let call = |features: &[String]| s.handle(&read, &HashSet::new(), features);
        s.set_device_state(&d, Some(&Manifest { state: Vec::new(), ..manifest() }));
        assert_eq!(call(&named).unwrap_err().code, METHOD_NOT_FOUND, "nothing declared");
        assert!(!s.features().contains(&feature::DEVICE_STATE));
        s.set_device_state(&d, Some(&declaring));
        assert!(s.features().contains(&feature::DEVICE_STATE));
        assert_eq!(call(&[]).unwrap_err().code, METHOD_NOT_FOUND, "the add-on did not name the feature");
        assert_eq!(call(&named).unwrap(), json!({}));
    }

    // spec: EXT-055, EXT-103, EXT-094, EXT-095
    #[test]
    fn ext_055_a_request_gets_an_answer_only_with_a_vault_open_and_only_for_a_feature_the_add_on_negotiated() {
        let d = TestDir::new("services-bind");
        let s = services(&d, true);
        let get = request(methods::VAULT_STATE, json!({"op": "get", "key": "k"}));
        assert_eq!(s.handle(&get, &work(), &features(&[feature::VAULT_STATE])).unwrap_err().code, INTERNAL_ERROR, "no vault is open");
        s.bind(Some(&d), "addons");
        let set = request(methods::VAULT_STATE, json!({"op": "set", "key": "k", "value": 3}));
        s.handle(&set, &work(), &features(&[feature::VAULT_STATE])).unwrap();
        assert!(s.take_changed() && !s.take_changed(), "the window is told once that the vault's settings changed");
        assert_eq!(s.handle(&get, &work(), &features(&[feature::VAULT_STATE])).unwrap(), json!({"value": 3}));
        assert_eq!(s.handle(&get, &work(), &features(&[])).unwrap_err().code, METHOD_NOT_FOUND, "an add-on that did not negotiate vault-state gets none");
        let list = request(methods::VAULT_LIST, json!({"account": "Work"}));
        assert_eq!(s.handle(&list, &work(), &features(&[feature::VAULT_RETIRE])).unwrap()["notes"], json!([]));
        assert_eq!(s.handle(&list, &work(), &features(&[])).unwrap_err().code, METHOD_NOT_FOUND);
        // a vault that closes takes the services with it
        s.bind(None, "addons");
        assert_eq!(s.handle(&get, &work(), &features(&[feature::VAULT_STATE])).unwrap_err().code, INTERNAL_ERROR);
    }

    // spec: EXT-057, EXT-096, ZAM-045, EXT-033
    #[test]
    fn ext_057_the_proposals_of_an_account_are_written_below_its_own_folder_within_what_the_person_granted() {
        let d = TestDir::new("services-apply");
        let s = services(&d, true);
        s.bind(Some(&d), "addons");
        s.set_account_folders(HashMap::from([("Work".to_string(), "Zammad-Tickets".to_string())]));
        let propose = |id: u64| {
            let p = VaultPropose { account: "Work".into(), id: id.to_string(), title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(item(id, "Printer")), family: None };
            s.handle(&request(methods::VAULT_PROPOSE, serde_json::to_value(p).unwrap()), &work(), &features(&[feature::VAULT_LAYOUT])).unwrap()
        };
        assert_eq!(propose(7)["status"], json!("waiting"), "no grant yet: the proposal is held");
        let mut v = Vault::open(&d).unwrap();
        assert!(s.apply(&mut v, Grant::default()).is_empty(), "nothing is written without a grant");
        let out = s.apply(&mut v, Grant { folders: vec!["addons".into()] });
        let [Outcome::Layout { account, path, .. }] = &out[..] else { panic!("one note: {out:?}") };
        assert_eq!(account, "Work");
        assert!(crate::vault::rel_to_string(path).starts_with("addons/Zammad-Tickets/2026/10/"), "{path:?}");
        // a vault other than the bound one is never written
        let other = TestDir::new("services-apply-other");
        let mut o = Vault::open(&other).unwrap();
        propose(8);
        assert!(s.apply(&mut o, Grant { folders: vec!["addons".into()] }).is_empty());
        // the gate on `layout`: an add-on that did not negotiate the feature is refused
        let p = VaultPropose { account: "Work".into(), id: "9".into(), title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(item(9, "Scanner")), family: None };
        let refused = s.handle(&request(methods::VAULT_PROPOSE, serde_json::to_value(p).unwrap()), &work(), &features(&[]));
        assert_eq!(refused.unwrap_err().code, METHOD_NOT_FOUND);
    }

    // spec: EXT-312
    #[test]
    fn ext_312_an_update_proposal_makes_no_note_and_a_note_that_the_person_deleted_stays_deleted() {
        use shale_source_protocol::LayoutProposal;
        let d = TestDir::new("services-update-only");
        let s = services(&d, true);
        s.bind(Some(&d), "addons");
        let grant = Grant { folders: vec!["addons".into()] };
        let send = |update: bool| {
            let layout = LayoutProposal { update_only: update, ..item(5, "Printer") };
            let p = VaultPropose { account: "Work".into(), id: "5".into(), title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(layout), family: None };
            s.handle(&request(methods::VAULT_PROPOSE, serde_json::to_value(p).unwrap()), &work(), &features(&[feature::VAULT_LAYOUT])).unwrap();
        };
        let mut v = Vault::open(&d).unwrap();
        // an update of a note that was never made makes none, and says so
        send(true);
        let out = s.apply(&mut v, grant.clone());
        assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.contains("an update does not make it")), "{out:?}");
        // a proposal that is no update makes it (the click of Follow), and an update then changes it where it is
        send(false);
        let out = s.apply(&mut v, grant.clone());
        let [Outcome::Layout { path, .. }] = &out[..] else { panic!("one note: {out:?}") };
        let file = d.join(path);
        assert!(file.is_file());
        send(true);
        let out = s.apply(&mut v, grant.clone());
        assert!(matches!(&out[..], [Outcome::Layout { .. }]), "{out:?}");
        // the person deletes the note: the next update does not make it again
        std::fs::remove_file(&file).unwrap();
        send(true);
        let out = s.apply(&mut v, grant);
        assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.contains("not there any more")), "{out:?}");
        assert!(!file.exists(), "nothing was written");
    }

    // spec: EXT-118
    #[test]
    fn ext_118_a_vault_that_is_closed_keeps_what_waits_for_the_same_vault_and_drops_it_with_another() {
        let d = TestDir::new("services-switch");
        let s = services(&d, true);
        s.bind(Some(&d), "addons");
        let propose = |id: u64| {
            let p = VaultPropose { account: "Work".into(), id: id.to_string(), title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(item(id, "Printer")), family: None };
            s.handle(&request(methods::VAULT_PROPOSE, serde_json::to_value(p).unwrap()), &work(), &features(&[feature::VAULT_LAYOUT])).unwrap()
        };
        propose(1);
        let mut v = Vault::open(&d).unwrap();
        let allowed = Grant { folders: vec!["addons".into()] };
        assert!(s.pump(&mut v, Grant::default()).idle, "held for the grant");
        assert_eq!(s.held_folders(&Grant::default()), ["addons/Zammad"]);
        // closed and opened again: the proposal waits still, and a request meanwhile has nowhere to go
        s.bind(None, "addons");
        assert!(s.held_folders(&Grant::default()).is_empty() && s.progress().is_none());
        assert!(s.pump(&mut v, allowed.clone()).outcomes.is_empty(), "nothing is written while no vault is open");
        s.bind(Some(&d), "addons");
        assert_eq!(s.held_folders(&Grant::default()), ["addons/Zammad"], "what was unwritten goes to the next writer of the same vault");
        assert_eq!(s.apply(&mut v, allowed.clone()).len(), 1);
        // another vault: what waits is dropped with the vault that was closed
        propose(2);
        s.bind(None, "addons");
        let other = TestDir::new("services-switch-other");
        s.bind(Some(&other), "addons");
        assert!(s.held_folders(&Grant::default()).is_empty(), "the proposal of the first vault is not written into the second");
        let mut o = Vault::open(&other).unwrap();
        assert!(s.apply(&mut o, allowed).is_empty());
    }

    fn two_families() -> Manifest {
        use crate::addons::layout_note::{contact_layout, zammad_layout};
        let mut m = manifest();
        m.note_layout = Some(zammad_layout());
        m.note_layouts = vec![contact_layout()];
        m
    }

    // spec: EXT-112, EXT-113, EXT-094
    #[test]
    fn ext_112_an_add_on_that_did_not_negotiate_the_feature_is_refused_a_family_and_a_link_and_works_on_its_main_family() {
        use crate::addons::layout_note::zammad_fixture::{contact_item, contact_link};
        let d = TestDir::new("services-families");
        let m = two_families();
        let spool = Arc::new(Spool::new(&d.join("spool")).unwrap());
        let s = Services::new("zammad", Some(&m), Arc::new(NetService::new()), spool);
        s.bind(Some(&d), "addons");
        let layout_only = features(&[feature::VAULT_LAYOUT, feature::VAULT_RETIRE]);
        let both = features(&[feature::VAULT_LAYOUT, feature::VAULT_RETIRE, feature::VAULT_FAMILIES]);
        // a family in a proposal, a listing or a retirement
        let contact = request(methods::VAULT_PROPOSE, json!({"account": "Work", "id": "7", "family": "contact", "layout": contact_item(7, "Julia Agent", &[])}));
        assert_eq!(s.handle(&contact, &work(), &layout_only).unwrap_err().code, METHOD_NOT_FOUND);
        assert_eq!(s.handle(&contact, &work(), &both).unwrap()["status"], json!("waiting"));
        for (method, params) in [(methods::VAULT_LIST, json!({"account": "Work", "family": "contact"})), (methods::VAULT_RETIRE, json!({"account": "Work", "id": "7", "family": "contact", "mode": "trash"}))] {
            assert_eq!(s.handle(&request(method, params.clone()), &work(), &layout_only).unwrap_err().code, METHOD_NOT_FOUND, "{method}");
            assert!(s.handle(&request(method, params), &work(), &both).is_ok(), "{method}");
        }
        // a link value inside a layout
        let mut ticket = item(8, "Printer");
        ticket.keys.push(shale_source_protocol::LayoutKey { key: "customer".into(), value: shale_source_protocol::KeyValue::Link(contact_link(7, "Julia Agent")) });
        let linked = request(methods::VAULT_PROPOSE, json!({"account": "Work", "id": "8", "layout": ticket}));
        assert_eq!(s.handle(&linked, &work(), &layout_only).unwrap_err().code, METHOD_NOT_FOUND);
        assert_eq!(s.handle(&linked, &work(), &both).unwrap()["status"], json!("waiting"));
        // the main family works as before, with or without the feature
        let plain = request(methods::VAULT_PROPOSE, json!({"account": "Work", "id": "9", "layout": item(9, "Scanner")}));
        assert!(s.handle(&plain, &work(), &layout_only).is_ok());
        assert!(s.handle(&request(methods::VAULT_LIST, json!({"account": "Work"})), &work(), &layout_only).is_ok());
        // the three held proposals are written in the order they came, each by its family
        let mut v = Vault::open(&d).unwrap();
        let out = s.apply(&mut v, Grant { folders: vec!["addons".into()] });
        let families: Vec<&str> = out.iter().map(|o| if let Outcome::Layout { family, .. } = o { family.as_str() } else { "refused" }).collect();
        assert_eq!(families, ["contact", "default", "default"], "{out:?}");
        // the person's choice of the folder of a family reaches the services
        s.set_family_folders(HashMap::from([("contact".to_string(), "Kontakte".to_string())]));
        let again = request(methods::VAULT_PROPOSE, json!({"account": "Work", "id": "10", "family": "contact", "layout": contact_item(10, "Max", &[])}));
        s.handle(&again, &work(), &both).unwrap();
        let out = s.apply(&mut v, Grant { folders: vec!["addons".into()] });
        assert!(matches!(&out[..], [Outcome::Layout { path, .. }] if crate::vault::rel_to_string(path).starts_with("addons/Kontakte/")), "{out:?}");
    }

    // spec: EXT-289
    #[test]
    fn ext_289_a_proposal_that_was_accepted_and_not_written_is_named_at_the_next_run_after_a_restart_and_only_a_clean_run_drops_the_rest() {
        let d = TestDir::new("services-ledger");
        let propose = |s: &Services, id: u64| {
            let p = VaultPropose { account: "Work".into(), id: id.to_string(), title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(item(id, "Printer")), family: None };
            s.handle(&request(methods::VAULT_PROPOSE, serde_json::to_value(p).unwrap()), &work(), &features(&[feature::VAULT_LAYOUT])).unwrap()
        };
        let s = services(&d, true);
        assert!(s.pending("Work").is_empty(), "no vault is open: nothing is named");
        s.bind(Some(&d), "addons");
        assert_eq!(propose(&s, 7)["status"], json!("waiting"));
        propose(&s, 8);
        // Shale ends before anything was written: the ledger is a file of the vault's local folder, not of the vault's notes
        assert!(crate::device_local::local_dir(&d).join("addon-ledger").join("zammad.jsonl").is_file());
        drop(s);
        let s = services(&d, true);
        s.bind(Some(&d), "addons");
        let ids = |l: Vec<PendingProposal>| l.into_iter().map(|p| (p.family, p.id)).collect::<Vec<_>>();
        assert_eq!(ids(s.pending("Work")), [(None, "7".to_string()), (None, "8".to_string())], "the next run is told to propose both again");
        // the run was not clean (or the add-on does not know the feature, and the caller says not clean): nothing is dropped
        s.run_ended("Work", false);
        // the next run is told both again, proposes 7 again and not 8 (the ticket is gone) and is clean: 8 is dropped, 7 waits to be written
        assert_eq!(s.pending("Work").len(), 2, "nothing was dropped");
        propose(&s, 7);
        s.run_ended("Work", true);
        assert!(s.pending("Work").is_empty(), "7 is waited for in this session, 8 is gone");
        let mut v = Vault::open(&d).unwrap();
        assert_eq!(s.apply(&mut v, Grant { folders: vec!["addons".into()] }).len(), 1, "the proposal of 7 is written");
        s.run_ended("Work", true);
        drop(s);
        let s = services(&d, true);
        s.bind(Some(&d), "addons");
        assert!(s.pending("Work").is_empty(), "written and dropped: the ledger is empty after another restart");
    }

    // spec: EXT-289
    #[test]
    fn ext_289_a_ledger_that_cannot_be_read_refuses_the_proposals_of_the_add_on_and_tells_the_person() {
        let d = TestDir::new("services-ledger-broken");
        let file = crate::device_local::local_dir(&d).join("addon-ledger").join("zammad.jsonl");
        std::fs::create_dir_all(&file).unwrap();
        let s = services(&d, true);
        s.bind(Some(&d), "addons");
        let p = VaultPropose { account: "Work".into(), id: "7".into(), title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(item(7, "Printer")), family: None };
        let refused = s.handle(&request(methods::VAULT_PROPOSE, serde_json::to_value(p).unwrap()), &work(), &features(&[feature::VAULT_LAYOUT])).unwrap_err();
        assert!(refused.message.contains("cannot be read"), "{}", refused.message);
        assert!(file.is_dir(), "left as it is");
        assert_eq!(s.take_notices().len(), 1);
        assert!(s.take_notices().is_empty());
        assert!(s.all_written());
    }
}

#[cfg(test)]
#[path = "services_run_tests.rs"]
mod run_tests;

#[cfg(test)]
#[path = "action_vault_tests.rs"]
mod action_vault_tests;
