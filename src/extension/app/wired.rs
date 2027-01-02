//! What a running add-on reports reaches the app's registries (EXT-014, EXT-015, EXT-016, EXT-021, EXT-058, EXT-091, #1027): one
//! [`Wired`] per add-on that is installed and switched on, made and dropped by [`AddonsApp::pump`](super::AddonsApp::pump)
//! on the UI thread.
//!
//! * **The index** (EXT-021): written from the `changes` the host drains, loaded from the add-on's data folder when the add-on
//!   is wired (so it is searched before the helper ever starts, and while it is stopped) and saved there on a thread of its
//!   own; the add-on is a source of the search over everything (`<id>/items`, its name as the group, the prefix letter of its
//!   manifest if it names one).
//! * **Notifications** (EXT-014): built from the index, from a registered source `<id>/<group>` with its policy
//!   (`notifications.extensions`, EXT-063), handed back as [`Post`]s for the bus with the target of EXT-051.
//! * **Long tasks** (EXT-015): `progress` is a busy task; Cancel sends `tasks/cancel`.
//! * **Caches** (EXT-016): the caches the add-on reports with `usage` are registered in the data usage under
//!   `<id>/<cache id>` while the add-on is wired; Clear asks the add-on.
//! * **Views, panel, open action and sign-in dialog** (EXT-090, EXT-017): a main view for each family of the add-on (its manifest's
//!   and the families of the items of its index), its panel when the manifest declares the action `panel`, the open action that a
//!   search hit or a notification runs, and the sign-in dialog when its manifest has a sign-in flow; `addon_ui::register` registers
//!   them, `addon_ui` draws them.
//!
//! Every registration is taken back when the add-on is switched off or removed, and nothing a registry stored for it is
//! touched (EXT-050).

use super::page::name_of;
use crate::addon_ui::family_notes::NoteScope;
use crate::addon_ui::register::{Facets, Registered};
use crate::addon_ui::view::OpenItem;
use crate::app::Action;
use crate::busy::Busy;
use crate::data_usage::caches::{addon_cache, register_live as register_cache, unregister_live as unregister_cache, AddonCache};
use crate::data_usage::{CacheStats, Freed};
use crate::extension::chat::inbox::{inbox_for, ChatInbox, Inbound};
use crate::extension::chat::rooms_parts::RoomsParts;
use crate::extension::check::Incoming;
use crate::extension::host::{Host, Pending, Requester, Status};
use crate::extension::services::index::Index;
use crate::extension::services::notify::{notifications, ExtNotification};
use crate::extension::services::tasks::Tasks;
use crate::extension::services::usage::Caches;
use crate::notify::sources::{register_live as register_source, unregister_live as unregister_source, NotifySource, Source};
use crate::notify::{Incoming as BusItem, SourcePolicy, Target};
use crate::open_sources::OpenOp;
use crate::picker::Hit;
use crate::registry::{leak_str, Key, Payload};
use crate::search_sources::{register_live as register_search, unregister_live as unregister_search, AddonSearch, Gate, NoteFilter, SearchSource, Searches, NO_PREFIX};
use serde_json::json;
use shale_source_protocol::{methods, Manifest, UsageClear};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// The largest index file that is read at start; a bigger one is not an index of ours and
/// the add-on starts with an empty one, which its next sync fills.
const MAX_INDEX_FILE: u64 = 256 * 1024 * 1024;

/// How long Clear of an add-on's cache waits for the add-on.
const CLEAR_WAIT: Duration = Duration::from_secs(60);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A notification of an add-on for the bus of the window: the item, and whether the bus is asked not to hold it for the
/// source's quiet time (an urgent one, EXT-014).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    pub incoming: BusItem,
    pub immediate: bool,
}

// ---------------------------------------------------------------- the index as a source of the search

/// The index of one add-on, shared with the worker of the search (EXT-021). One per add-on id for the whole run: a source
/// that is registered again finds the same one.
pub struct IndexHandle {
    addon: String,
    name: String,
    group: &'static str,
    index: Mutex<Index>,
    /// The open action of the add-on while it is registered: a hit that is picked opens its item in the view of its family
    /// (the registry that has it is the UI thread's, so the handle is kept here for the search worker, EXT-090).
    open: Mutex<Option<OpenOp>>,
    /// The notes of a layout-note add-on that its search reads besides the index (EXT-282); none for an add-on without a `note_layout`
    /// and while it is not wired. The window sets it every frame, the search worker reads it.
    /// What the scope was made from (`family_notes::search_key`), so the window makes it again only when that changes.
    scope: Mutex<(String, Option<Arc<NoteScope>>)>,
    /// The search of an add-on that has a window of its own (`view_sources::has_window`): it replaces the generic search of the index, which opens the generic view of a family
    /// (FRG-202); none for the others.
    own: Mutex<Option<Arc<dyn AddonSearch>>>,
}

impl IndexHandle {
    /// Sets the notes the search of the add-on reads (EXT-282): `make` runs only when `key` is not the one the scope was made for.
    pub fn set_scope(&self, key: String, make: impl FnOnce() -> Option<NoteScope>) {
        let mut held = lock(&self.scope);
        if held.0 != key {
            *held = (key, make().map(Arc::new));
        }
    }

    /// Reads the index (the views draw from it, EXT-017).
    pub fn with<R>(&self, f: impl FnOnce(&Index) -> R) -> R {
        f(&lock(&self.index))
    }
}

impl AddonSearch for IndexHandle {
    fn notes(&self) -> Option<Arc<dyn NoteFilter>> {
        lock(&self.scope).1.clone().map(|s| s as Arc<dyn NoteFilter>)
    }

    fn run(&self, text: &str, limit: usize) -> Vec<Hit> {
        self.run_chosen(text, limit, false)
    }

    fn run_chosen(&self, text: &str, limit: usize, chosen: bool) -> Vec<Hit> {
        let own = lock(&self.own).clone();
        if let Some(own) = own {
            return own.run_chosen(text, limit, chosen);
        }
        let index = lock(&self.index);
        index
            .search(None, text, limit)
            .into_iter()
            .filter_map(|h| {
                let item = index.get(&h.item.account, &h.item.collection, &h.item.id)?;
                let title = if item.envelope.title.trim().is_empty() { h.item.id.clone() } else { item.envelope.title.clone() };
                let who = item.envelope.authors.first().and_then(|p| p.name.as_deref().or(p.address.as_deref()));
                let detail = match who {
                    Some(who) => format!("{} · {who}", h.item.collection),
                    None => h.item.collection.clone(),
                };
                // a pick opens the item in the view of its family; an add-on that has no view (it is not wired) says what was found
                let open = *lock(&self.open);
                let action = match open {
                    Some(op) => Action::open_source(op, Payload::opaque(OpenItem { addon: self.addon.clone(), item: h.item.clone() })),
                    None => Action::Toast(format!("{title} ({})", self.name)),
                };
                Some(Hit::new(self.group, title, detail, action))
            })
            .collect()
    }
}

fn index_handles() -> &'static Mutex<HashMap<String, &'static IndexHandle>> {
    static HANDLES: OnceLock<Mutex<HashMap<String, &'static IndexHandle>>> = OnceLock::new();
    HANDLES.get_or_init(Default::default)
}

fn handle_for(addon: &str) -> &'static IndexHandle {
    let mut handles = lock(index_handles());
    handles.entry(addon.to_string()).or_insert_with(|| {
        let name = name_of(addon);
        Box::leak(Box::new(IndexHandle { addon: addon.to_string(), group: leak_str(&name), name, index: Mutex::new(Index::new()), open: Mutex::new(None), scope: Mutex::new((String::new(), None)), own: Mutex::new(None) }))
    })
}

// ---------------------------------------------------------------- a cache of an add-on

struct Link {
    requester: Requester,
    bytes: u64,
    /// set when a clear worked: the add-on is asked for its caches again
    refresh: Arc<AtomicBool>,
}

/// One cache an add-on reported, as the data usage measures and clears it (EXT-016). One per cache key for the whole run.
struct CacheHandle {
    id: String,
    link: Mutex<Option<Link>>,
}

impl AddonCache for CacheHandle {
    fn stats(&self) -> Result<CacheStats, String> {
        match &*lock(&self.link) {
            Some(link) => Ok(CacheStats { bytes: link.bytes, ..CacheStats::default() }),
            None => Err("the add-on is not switched on".to_string()),
        }
    }

    fn clear(&self) -> Result<Freed, String> {
        let (requester, bytes, refresh) = match &*lock(&self.link) {
            Some(l) => (l.requester.clone(), l.bytes, Arc::clone(&l.refresh)),
            None => return Err("the add-on is not switched on".to_string()),
        };
        let params = serde_json::to_value(UsageClear { id: self.id.clone() }).map_err(|e| e.to_string())?;
        match requester.request(methods::USAGE_CLEAR, params).wait(CLEAR_WAIT) {
            Some(Ok(_)) => {
                if let Some(link) = lock(&self.link).as_mut() {
                    link.bytes = 0;
                }
                refresh.store(true, Ordering::Relaxed);
                Ok(Freed { bytes, entries: 0 })
            }
            Some(Err(e)) => Err(e.message),
            None => Err("the add-on did not answer in time".to_string()),
        }
    }
}

fn cache_handle(key: &Key) -> &'static CacheHandle {
    static HANDLES: OnceLock<Mutex<HashMap<Key, &'static CacheHandle>>> = OnceLock::new();
    let mut handles = lock(HANDLES.get_or_init(Default::default));
    handles.entry(key.clone()).or_insert_with(|| Box::leak(Box::new(CacheHandle { id: key.name().to_string(), link: Mutex::new(None) })))
}

// ---------------------------------------------------------------- the index file

#[derive(Default)]
struct WriterState {
    next: Option<Vec<u8>>,
    running: bool,
}

/// Writes the index file on a thread of its own, one write at a time and the newest bytes last (a write waits for none).
struct Writer {
    path: PathBuf,
    state: Arc<Mutex<WriterState>>,
    /// the newest writing thread: dropping the writer waits for it, so no write (and no `create_dir_all`) outlives the add-on
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Writer {
    fn new(path: PathBuf) -> Writer {
        Writer { path, state: Arc::default(), thread: Mutex::new(None) }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let handle = lock(&self.thread).take();
        if let Some(handle) = handle {
            // a write in flight ends first (the thread also writes what was submitted last); a panic of it is of no use here
            let _ = handle.join();
        }
    }
}

impl Writer {
    fn submit(&self, bytes: Vec<u8>) {
        let mut st = lock(&self.state);
        st.next = Some(bytes);
        if st.running {
            return;
        }
        st.running = true;
        drop(st);
        let (state, path) = (Arc::clone(&self.state), self.path.clone());
        let spawned = std::thread::Builder::new().name("addon-index".into()).spawn(move || loop {
            let bytes = {
                let mut st = lock(&state);
                match st.next.take() {
                    Some(b) => b,
                    None => {
                        st.running = false;
                        return;
                    }
                }
            };
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = crate::fsutil::write_atomic(&path, &bytes) {
                // an index that cannot be written is built again by the next sync
                tracing::warn!("the index of an add-on could not be saved: {e}");
            }
        });
        match spawned {
            // the thread it replaces has ended (it set `running` to false before it returned)
            Ok(handle) => *lock(&self.thread) = Some(handle),
            Err(_) => {
                lock(&self.state).running = false;
                tracing::warn!("could not start the thread that saves the index of an add-on");
            }
        }
    }
}

fn load_index(path: &std::path::Path) -> Index {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_INDEX_FILE) {
        tracing::warn!("the index file of an add-on is too big to read: {}", path.display());
        return Index::new();
    }
    Index::load(path).unwrap_or_else(|e| {
        tracing::warn!("the index of an add-on could not be read, it starts empty: {e}");
        Index::new()
    })
}

// ---------------------------------------------------------------- one add-on

/// What the app keeps for one add-on that is installed and switched on.
pub(super) struct Wired {
    id: String,
    handle: &'static IndexHandle,
    /// What the manifest says it draws, and the actions it declares (EXT-013, EXT-059).
    facets: Facets,
    actions: Vec<shale_source_protocol::Action>,
    composes: bool,
    /// The note families of the manifest and the names of its item families: the view of a layout-note add-on lists its notes (EXT-119).
    notes: Option<(crate::addons::layout_note::Families, Vec<String>)>,
    registered: Registered,
    search_key: Option<Key>,
    notify_keys: Vec<Key>,
    tasks: Tasks,
    caches: Caches,
    /// the caches that are registered, with the label each was registered with
    cache_keys: BTreeMap<Key, (String, bool)>,
    usage: Option<Pending>,
    usage_asked: bool,
    refresh: Arc<AtomicBool>,
    writer: Writer,
    dirty: bool,
    last_save: Option<Instant>,
    /// Where the chat notifications of this add-on wait for the source of their account (EXT-170).
    chat: Arc<ChatInbox>,
    /// The parts of a room list wait here until the last one is there, before the inbox and the index see the list (EXT-309).
    room_parts: RoomsParts,
}

impl Wired {
    /// Wires add-on `id`: its index is loaded from `index_path` (unless this run holds it already) and it becomes a source of
    /// the search; `prefix` is the letter its manifest names; its views, panel, open action and dialog are registered (EXT-090).
    pub(super) fn attach(id: &str, index_path: PathBuf, prefix: Option<char>, busy: Busy, manifest: Option<&Manifest>) -> Wired {
        let handle = handle_for(id);
        {
            let mut index = lock(&handle.index);
            // (a rowless index can still hold sync tokens or keep out an account removed in this session)
            if *index == Index::default() {
                *index = load_index(&index_path);
            }
        }
        // an add-on with a window of its own searches its index itself and decodes it into the snapshot of that window (FRG-202, FRG-212)
        let own_window = crate::addon_ui::register::has_window(id);
        *lock(&handle.own) = own_window.then(|| crate::extension::forge_index::own_search(id, handle.group)).flatten();
        if own_window {
            crate::extension::forge_index::index_changed(id, handle);
        }
        let search_key = Key::new(id, "items").ok().and_then(|key| {
            let src = SearchSource { key: key.clone(), group: handle.group, word: leak_str(key.as_str()), prefix: prefix.unwrap_or(NO_PREFIX), prefix_setting: None, gate: Gate::Always, how: Searches::Addon(handle) };
            match register_search(src) {
                Ok(_) => Some(key),
                Err(e) => {
                    tracing::warn!("the items of an add-on are not searched: {e}");
                    None
                }
            }
        });
        let facets = Facets {
            families: manifest.into_iter().flat_map(|m| m.families.iter().map(|f| f.as_str().to_string())).collect(),
            panel: manifest.is_some_and(|m| m.actions.iter().any(|a| a.id == crate::extension::services::panels::PANEL_ACTION)),
            sign_in: manifest.is_some_and(|m| m.capabilities.oauth),
        };
        let mut wired = Wired {
            id: id.to_string(),
            handle,
            actions: manifest.map(|m| m.actions.clone()).unwrap_or_default(),
            composes: manifest.is_some_and(|m| m.capabilities.compose),
            notes: manifest.and_then(crate::addons::layout_note::Families::of).map(|f| (f, manifest.map(|m| m.families.iter().map(|f| f.as_str().to_string()).collect()).unwrap_or_default())),
            facets,
            registered: Registered::default(),
            search_key,
            notify_keys: Vec::new(),
            tasks: Tasks::new(id, busy),
            caches: Caches::new(id),
            cache_keys: BTreeMap::new(),
            usage: None,
            usage_asked: false,
            refresh: Arc::new(AtomicBool::new(false)),
            writer: Writer::new(index_path),
            dirty: false,
            last_save: None,
            chat: inbox_for(id),
            room_parts: RoomsParts::default(),
        };
        wired.sync_views();
        wired
    }

    /// Registers the views of the families of the manifest and of the index, the panel, the open action and the dialog that are not
    /// registered yet (EXT-090); the open action is told to the search's handle.
    fn sync_views(&mut self) {
        let mut facets = self.facets.clone();
        // (an add-on that has a window of its own draws its items there: the families of its index get no generic view, EXT-017)
        if !crate::addon_ui::register::has_window(&self.id) {
            facets.families.extend(lock(&self.handle.index).families());
        }
        self.registered.sync(&self.id, &facets);
        *lock(&self.handle.open) = self.registered.open_op();
    }

    pub(super) fn index(&self) -> &'static IndexHandle {
        self.handle
    }

    pub(super) fn actions(&self) -> &[shale_source_protocol::Action] {
        &self.actions
    }

    pub(super) fn notes(&self) -> Option<(&crate::addons::layout_note::Families, &[String])> {
        self.notes.as_ref().map(|(f, items)| (f, items.as_slice()))
    }

    pub(super) fn composes(&self) -> bool {
        self.composes && self.actions.iter().any(|a| a.id == crate::extension::services::panels::COMPOSE_ACTION)
    }

    /// The keys of the views and of the panel that are registered for this add-on.
    pub(super) fn registered(&self) -> &Registered {
        &self.registered
    }

    /// Takes back what [`Wired::attach`] and the add-on's reports registered, and saves the index.
    pub(super) fn detach(mut self) {
        self.save_now();
        self.registered.detach();
        *lock(&self.handle.open) = None;
        *lock(&self.handle.own) = None;
        self.handle.set_scope("detached".to_string(), || None);
        if let Some(key) = &self.search_key {
            unregister_search(key);
        }
        for key in &self.notify_keys {
            unregister_source(key);
        }
        for key in std::mem::take(&mut self.cache_keys).into_keys() {
            unregister_cache(&key);
            *lock(&cache_handle(&key).link) = None;
        }
        self.tasks.finish_all();
    }

    /// No long task of the add-on is going: a safe point to stop its helper (EXT-172).
    pub(super) fn idle(&self) -> bool {
        self.tasks.len() == 0
    }

    /// The run of the task `key` ended: it leaves the busy list at the next frame (EXT-058).
    pub(super) fn end_task(&mut self, key: &str) {
        self.tasks.end(key);
    }

    /// An account was removed (FRG-010): its items and its tokens leave the index, which is saved without the helper's help, and a batch of it that comes later is ignored.
    pub(super) fn forget_account(&mut self, account: &str) {
        lock(&self.handle.index).forget(account);
        self.dirty = true;
        self.save_now();
        // (the snapshot the window searches and draws chips from is made from the index: the removed account leaves it too)
        if crate::addon_ui::register::has_window(&self.id) {
            crate::extension::forge_index::index_changed(&self.id, self.handle);
        }
        self.sync_views();
    }

    /// Removes an account from the saved index while the add-on is not wired, and from the index in memory that a later wiring of it takes up again (FRG-010).
    pub(super) fn forget_detached_account(id: &str, path: &std::path::Path, account: &str) {
        if let Some(handle) = lock(index_handles()).get(id).copied() {
            lock(&handle.index).forget(account);
        }
        if let Err(e) = Index::forget_in_file(path, account) {
            tracing::warn!("the index of an add-on could not be cleaned of a removed account: {e}");
        }
    }

    /// An account runs again: the batches of it are taken again.
    pub(super) fn readmit_account(&self, account: &str) {
        lock(&self.handle.index).readmit(account);
    }

    /// Asks the add-on for its caches again (the data usage is opened).
    pub(super) fn refresh_usage(&mut self) {
        self.usage_asked = false;
    }

    fn save_now(&mut self) {
        if !self.dirty {
            return;
        }
        match lock(&self.handle.index).to_bytes() {
            Ok(bytes) => {
                self.writer.submit(bytes);
                self.dirty = false;
            }
            Err(e) => tracing::warn!("the index of an add-on could not be written: {e}"),
        }
    }

    /// Every frame, on the UI thread, without waiting: what the host drained goes to the index, the busy list, the notification
    /// bus and the data usage.
    pub(super) fn process(&mut self, host: Option<&Host>, now: Instant, save_every: Duration) -> Vec<Post> {
        let mut posts = Vec::new();
        match host {
            Some(host) => {
                let status = host.status();
                // (a room list that came in parts is one message here, at its last part, for the chat and for the index alike, EXT-309)
                let incoming = {
                    let drained = host.drain();
                    self.room_parts.feed(host.starts(), drained, host.take_dropped_rooms())
                };
                if !incoming.is_empty() {
                    self.tasks.absorb(&incoming, now);
                    let changed = incoming.iter().any(|i| matches!(i, Incoming::Changes(_) | Incoming::ChatRooms(_)));
                    // what is for the chat (the timelines, the room list and the notices) goes to the source of its account (EXT-170)
                    for i in &incoming {
                        match i {
                            Incoming::Timeline(c) => self.chat.push(Inbound::Timeline(c.clone())),
                            Incoming::ChatRooms(r) => self.chat.push(Inbound::Rooms(r.clone())),
                            Incoming::Chat(n) => self.chat.push(Inbound::Notice(n.clone())),
                            // what the forge add-on refreshed waits for the source of the forge views (EXT-304)
                            Incoming::Forge(c) if self.id == crate::forge::ADDON => crate::extension::forge::push_changed(c.clone()),
                            Incoming::Changes(_) | Incoming::Progress(_) | Incoming::Notify(_) | Incoming::Forge(_) => {}
                        }
                    }
                    self.dirty |= changed;
                    if changed && crate::addon_ui::register::has_window(&self.id) {
                        crate::extension::forge_index::index_changed(&self.id, self.handle);
                    }
                    // the index takes each batch in the order it came, so a notification finds the item of the batch before it
                    let found = notifications(&self.id, &incoming, &mut lock(&self.handle.index));
                    posts.extend(found.into_iter().filter_map(|n| self.post_of(n)));
                    // a family the index has now gets its view (EXT-090)
                    if changed {
                        self.sync_views();
                    }
                }
                self.tasks.settle();
                for cancel in self.tasks.cancel_requests() {
                    if let Ok(params) = serde_json::to_value(&cancel) {
                        // (no answer is waited for: the task ends when the add-on stops reporting it)
                        let _ = host.request(methods::TASKS_CANCEL, params);
                    }
                }
                self.tasks.expire(now);
                let alive = matches!(status, Status::Running | Status::Starting);
                if !alive && self.tasks.len() > 0 {
                    self.tasks.finish_all();
                }
                self.usage(host, status == Status::Running);
            }
            None => {
                self.room_parts.clear();
                if self.tasks.len() > 0 {
                    self.tasks.finish_all();
                }
                self.usage = None;
            }
        }
        if self.dirty && self.last_save.is_none_or(|t| now.saturating_duration_since(t) >= save_every) {
            self.last_save = Some(now);
            self.save_now();
        }
        posts
    }

    /// The caches: the answer to the last `usage` is taken, and the add-on is asked while it runs and has not been asked yet.
    fn usage(&mut self, host: &Host, running: bool) {
        if let Some(answer) = self.usage.as_ref().and_then(|p| p.wait(Duration::ZERO)) {
            self.usage = None;
            match answer {
                Ok(value) => match self.caches.update(&value) {
                    Ok(()) => self.sync_caches(host.requester()),
                    Err(e) => tracing::warn!("{}: {e}", self.id),
                },
                Err(e) => tracing::warn!("{}: usage: {}", self.id, e.message),
            }
        }
        if self.refresh.swap(false, Ordering::Relaxed) {
            self.usage_asked = false;
        }
        if !running {
            self.usage_asked = false;
        } else if !self.usage_asked && self.usage.is_none() {
            self.usage_asked = true;
            self.usage = Some(host.request(methods::USAGE, json!({})));
        }
    }

    /// Registers the caches the add-on reported, takes back the ones it does not report any more, and hands each its size.
    fn sync_caches(&mut self, requester: Requester) {
        let owner = name_of(&self.id);
        for c in self.caches.list() {
            let handle = cache_handle(&c.key);
            *lock(&handle.link) = Some(Link { requester: requester.clone(), bytes: c.bytes, refresh: Arc::clone(&self.refresh) });
            if self.cache_keys.get(&c.key).is_some_and(|(label, retention)| *label == c.label && *retention == c.retention) {
                continue;
            }
            if self.cache_keys.remove(&c.key).is_some() {
                unregister_cache(&c.key);
            }
            let desc = addon_cache(c.key.clone(), leak_str(&format!("{owner}: {}", c.label)), handle, c.retention);
            match register_cache(desc) {
                Ok(_) => {
                    self.cache_keys.insert(c.key.clone(), (c.label.clone(), c.retention));
                }
                Err(e) => tracing::warn!("a cache of an add-on is not listed: {e}"),
            }
        }
        let reported: Vec<&Key> = self.caches.list().iter().map(|c| &c.key).collect();
        let dropped: Vec<Key> = self.cache_keys.keys().filter(|k| !reported.contains(k)).cloned().collect();
        for key in dropped {
            self.cache_keys.remove(&key);
            unregister_cache(&key);
            *lock(&cache_handle(&key).link) = None;
        }
    }

    /// The bus's item for a notification, with its source registered when it is the first of its group (EXT-014, EXT-044).
    fn post_of(&mut self, n: ExtNotification) -> Option<Post> {
        let source = match Source::of_key(&n.source) {
            Some(s) => s,
            None => {
                let group = n.source.name().replace(['-', '_'], " ");
                let label = if n.source.name() == "notify" { name_of(&self.id) } else { format!("{}: {group}", name_of(&self.id)) };
                let desc = NotifySource {
                    key: n.source.clone(),
                    label: leak_str(&label),
                    plural: "new items",
                    // (the policy of an add-on's source is its entry of `notifications.extensions`, EXT-063)
                    policy: |_| SourcePolicy::default(),
                    sound: None,
                    bundle_target: |_, items| items.first().map_or(Target::Tasks, |i| i.target.clone()),
                };
                match register_source(desc) {
                    Ok(s) => {
                        self.notify_keys.push(n.source.clone());
                        s
                    }
                    Err(e) => {
                        tracing::warn!("a notification of an add-on is not shown: {e}");
                        return None;
                    }
                }
            }
        };
        let incoming = BusItem {
            source,
            place: n.place,
            who: n.who,
            title: n.title,
            count: 1,
            target: Target::Extension { source: n.source, data: json!({"account": n.item.account, "collection": n.item.collection, "item": n.item.id}) },
            keys: vec![n.key],
        };
        Some(Post { incoming, immediate: n.immediate })
    }
}

impl super::AddonsApp {
    /// The words of the actions the wired add-ons declare are made again from their manifests, which are read in the
    /// language of the window (LANG-028): the window calls it when the language changed.
    pub fn relabel_wired(&mut self) {
        for (id, wired) in &mut self.wired {
            wired.actions = self.env.installer.manifest(id).map(|m| m.actions).unwrap_or_default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_dir::TestDir;

    // spec: EXT-091
    #[test]
    fn ext_091_dropping_the_writer_waits_for_the_index_write_so_nothing_is_written_after_the_folder_is_gone() {
        let dir = TestDir::new("wired-writer");
        let path = dir.join("shale").join("addons").join("x").join("index.json");
        for round in 0..20u8 {
            let writer = Writer::new(path.clone());
            writer.submit(vec![round]);
            drop(writer);
            assert_eq!(std::fs::read(&path).unwrap(), vec![round], "the write ended before the drop returned");
        }
    }
}
