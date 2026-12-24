//! What the window does with the index of the forge add-on (FRG-202, FRG-204, FRG-206, FRG-212, #1336): the host keeps the index as a generic file of envelopes and payloads
//! (`services::index`, fed by `changes`, EXT-021); here it is decoded into the typed snapshot of `forge::index`, and the sources that read the snapshot are registered: `g:` in
//! the search over everything, the `[[g ` completion and the chips of notes.
//!
//! * **The snapshot** is made on a worker, once for a run of changes of the index ([`Gate`] joins the asks that come while it works), read through a [`Reader`]; the
//!   window thread only takes the `Arc` of the result. An index that holds nothing the contract allows gives an empty snapshot: every item in it runs through the `check` of its type first, and
//!   the index is read one collection at a time, so the lock the window takes in a frame is never held for the whole of it.
//! * **The sources** are registered while the add-on is on, has an account and its manifest says so ([`sync_sources`], called every frame, which does something only when what it
//!   is given changed); with the add-on off or no account there is no source, no completion and no chip, and the links of notes are what they were.
//! * **The server search** ([`remote_tick`]) fills in below the local hits after a pause in typing, one account at a time and at most one request in flight (`forge::search::Remote`).

use super::app::IndexHandle;
use super::chat::link::link_for;
use super::forge::{answer_of, item_in, ForgeLink};
use super::host::Pending;
use crate::forge::chip::{self, Chips};
use crate::forge::completion::{self, LabelStyle, Links};
use crate::forge::index::{self, Raw, Snapshot, Thing, MAX_ENTRIES};
use crate::forge::search::{self, Remote, RemoteRow};
use crate::forge::{AccountEntry, Ci, Item, ItemKind, ItemState, ADDON};
use crate::picker::Hit;
use crate::search_sources::AddonSearch;
use serde::Deserialize;
use shale_source_protocol::{ForgeItem, ForgeItemKind, ForgeListAnswer, ForgeRepo, ForgeSearchParams, Payload, FORGE_SEARCH};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- decoding the index

/// Where the worker reads the index from, one collection at a time: the lock of the index is held for the items of one collection and not for all of them, so the window, which
/// takes the same lock in a frame, waits for at most the items of one repository (at most 5000, FRG-201) and not for the 40000 of two full accounts.
pub trait Reader: Send + Sync {
    /// The `(account, collection)` of every collection.
    fn keys(&self) -> Vec<(String, String)>;
    /// The items of one collection.
    fn items(&self, account: &str, collection: &str) -> Vec<shale_source_protocol::Item>;
}

impl Reader for IndexHandle {
    fn keys(&self) -> Vec<(String, String)> {
        self.with(|ix| ix.collection_keys())
    }

    fn items(&self, account: &str, collection: &str) -> Vec<shale_source_protocol::Item> {
        self.with(|ix| ix.items_of(account, collection))
    }
}

/// The repository's own item as the window's type: its name as the title, its page as the address.
fn repo_item(r: &ForgeRepo) -> Item {
    Item {
        id: String::new(),
        title: r.full_name.clone(),
        state: ItemState::Open,
        labels: Vec::new(),
        author: String::new(),
        assignees: Vec::new(),
        updated: crate::forge::parse_time(&r.updated).unwrap_or(0),
        comments: 0,
        ci: Ci::None,
        url: r.url.clone(),
        head: String::new(),
        sha: String::new(),
        duration_s: None,
    }
}

/// The item of the index as the snapshot's input: the payload must be what the contract says (JSON of a [`ForgeItem`], or of a [`ForgeRepo`] for the item `repo`), pass its own `check`
/// and say the same account, repository and number as the index's address of it does. Anything else is dropped.
fn raw_of(account: &str, item: &shale_source_protocol::Item) -> Option<Raw> {
    let Some(Payload::Other(value)) = &item.payload else { return None };
    if item.id == "repo" {
        let repo = ForgeRepo::deserialize(value).ok()?;
        repo.check().ok()?;
        if repo.account != account || repo.full_name != item.collection {
            return None;
        }
        return Some(Raw { account: account.to_string(), repo: repo.full_name.clone(), thing: Thing::Repo, item: repo_item(&repo) });
    }
    let fi = ForgeItem::deserialize(value).ok()?;
    fi.check().ok()?;
    let thing = match fi.kind {
        ForgeItemKind::Issue => Thing::Issue,
        ForgeItemKind::Pull => Thing::Pull,
        ForgeItemKind::Commit => Thing::Commit,
        ForgeItemKind::Run | ForgeItemKind::Unknown => return None,
    };
    if fi.account != account || fi.repo != item.collection || item.id != format!("{}/{}", fi.kind.as_str(), fi.id) {
        return None;
    }
    Some(Raw { account: account.to_string(), repo: fi.repo.clone(), thing, item: item_in(&fi) })
}

/// What the index holds that the snapshot may read, in a fixed order (the order of a map is not one): the lock of the index is taken for the keys, and then for one
/// collection at a time; the checking and the decoding are done outside it.
pub fn read_raws(reader: &dyn Reader) -> Vec<Raw> {
    let mut out: Vec<Raw> = Vec::new();
    for (account, collection) in reader.keys() {
        out.extend(reader.items(&account, &collection).iter().filter_map(|item| raw_of(&account, item)));
        if out.len() >= MAX_ENTRIES {
            break;
        }
    }
    out.sort_by(|a, b| (&a.account, &a.repo, a.thing, &a.item.id).cmp(&(&b.account, &b.repo, b.thing, &b.item.id)));
    out.truncate(MAX_ENTRIES);
    out
}

// ---------------------------------------------------------------- the worker

/// The asks for a snapshot that came while a worker runs are one more run, not one each (the index changes in batches of a sync).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Gate {
    running: bool,
    decode: bool,
    rebuild: bool,
}

impl Gate {
    /// Someone wants a new snapshot (`decode`: the index changed; else only the accounts did). True when a worker is to be started for it.
    pub fn ask(&mut self, decode: bool) -> bool {
        self.decode |= decode;
        self.rebuild = true;
        !std::mem::replace(&mut self.running, true)
    }

    /// The worker looks for work: what it is to do (`decode`), or none (and it is no longer running).
    pub fn take(&mut self) -> Option<bool> {
        if !self.decode && !self.rebuild {
            self.running = false;
            return None;
        }
        let decode = self.decode;
        (self.decode, self.rebuild) = (false, false);
        Some(decode)
    }
}

#[derive(Default)]
struct Shared {
    gate: Gate,
    /// the add-on is on and has an account: there is a snapshot
    on: bool,
    handle: Option<&'static dyn Reader>,
    raws: Arc<Vec<Raw>>,
    accounts: Vec<AccountEntry>,
}

fn shared() -> &'static Mutex<Shared> {
    static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
    SHARED.get_or_init(Default::default)
}

fn start_worker() {
    crate::jobs::run(work, |_| crate::jobs::wake_window());
}

/// The worker: makes snapshots while somebody asks for one.
fn work() {
    loop {
        let (decode, accounts, raws, handle) = {
            let mut sh = lock(shared());
            let Some(decode) = sh.gate.take() else { return };
            (decode, sh.accounts.clone(), Arc::clone(&sh.raws), sh.handle)
        };
        let raws = match handle.filter(|_| decode) {
            Some(reader) => Arc::new(read_raws(reader)),
            None => raws,
        };
        let snapshot = Snapshot::build(&raws, &accounts, index::next_number());
        tracing::debug!(entries = snapshot.len(), number = snapshot.number, "a snapshot of the forge index was made");
        let mut sh = lock(shared());
        // (a worker that ends after the add-on was switched off keeps nothing: switching on reads the index again)
        if sh.on {
            sh.raws = raws;
            index::install(Some(Arc::new(snapshot)));
            crate::search_sources::late_hits_arrived();
        }
    }
}

/// The index of the forge add-on changed (a batch came, or it was loaded): a new snapshot is made on a worker. Another add-on's index is not asked about.
pub fn index_changed(addon: &str, handle: &'static IndexHandle) {
    if addon != ADDON {
        return;
    }
    changed(handle);
}

/// The one state is the process's, and a process of Shale has one window. The tests run many windows in one process, and each frame of each of them says its own accounts (mostly none,
/// which drops the snapshot): while a test holds the [`OnlyThisThread`] of its thread, only what comes from that thread is heard.
#[cfg(test)]
static ONLY: Mutex<Option<std::thread::ThreadId>> = Mutex::new(None);

#[cfg(test)]
struct OnlyThisThread;

#[cfg(test)]
impl OnlyThisThread {
    fn new() -> OnlyThisThread {
        *lock(&ONLY) = Some(std::thread::current().id());
        OnlyThisThread
    }
}

#[cfg(test)]
impl Drop for OnlyThisThread {
    fn drop(&mut self) {
        *lock(&ONLY) = None;
    }
}

/// Whether the caller may say what the state is (in the program always).
fn heard() -> bool {
    #[cfg(test)]
    let heard = !lock(&ONLY).is_some_and(|only| only != std::thread::current().id());
    #[cfg(not(test))]
    let heard = true;
    heard
}

/// [`index_changed`] for the reader of the forge add-on's index. While the add-on is off nothing is asked and nothing is kept but where to read: switching it on reads the index again.
fn changed(handle: &'static dyn Reader) {
    if !heard() {
        return;
    }
    let start = {
        let mut sh = lock(shared());
        sh.handle = Some(handle);
        sh.on && sh.gate.ask(true)
    };
    if start {
        start_worker();
    }
}

/// The accounts of the window and whether the add-on is on, as of this frame: a change makes a new snapshot (an account that was removed takes its items out; a first account
/// brings the snapshot), the add-on being off drops it. Nothing happens in a frame where they are what they were.
pub fn sync_state(on: bool, accounts: &[AccountEntry]) {
    if !heard() {
        return;
    }
    let on = on && !accounts.is_empty();
    let start = {
        let mut sh = lock(shared());
        let changed_accounts = sh.accounts != accounts;
        if changed_accounts {
            sh.accounts = accounts.to_vec();
        }
        let turned_on = on && !sh.on;
        let turned_off = !on && sh.on;
        sh.on = on;
        if changed_accounts || turned_off {
            search_closed();
        }
        if !on {
            if !changed_accounts && !turned_off {
                return;
            }
            if sh.raws.is_empty() && index::current().is_none() {
                return;
            }
            sh.raws = Arc::default();
            index::install(None);
            crate::search_sources::late_hits_arrived();
            return;
        }
        // a snapshot is made again for new accounts, and when the add-on comes on the index is always read again: batches that came while it was off were not decoded
        let handle_known = sh.handle.is_some();
        (changed_accounts || turned_on) && sh.gate.ask(turned_on && handle_known)
    };
    if start {
        start_worker();
    }
}

// ---------------------------------------------------------------- the sources

/// What the window asks for, as of this frame.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Wanted {
    /// the add-on is on and has an account
    pub on: bool,
    /// the prefix of `[[` that the manifest declares (`link_assist`); none: no completion
    pub prefix: Option<String>,
    /// the prefix the person chose in Settings instead
    pub chosen: Option<String>,
    /// the setting for the label of a link (`link_label`)
    pub label: String,
}

fn last_wanted() -> &'static Mutex<Option<Wanted>> {
    static LAST: OnceLock<Mutex<Option<Wanted>>> = OnceLock::new();
    LAST.get_or_init(Default::default)
}

/// How the forge source is named in menus and the palette (EXT-434).
const SHOWN: crate::link_prefix::Shown = crate::link_prefix::Shown { name: "Forges", icon: "forge" };

/// Registers or takes back the sources that read the snapshot: the chips of notes, the `[[g ` completion and the style of its labels. It does something only when `wanted` is not
/// what it was last time (a registration moves the number of the registry, which makes an open list again).
pub fn sync_sources(wanted: &Wanted) {
    let mut last = lock(last_wanted());
    if last.as_ref() == Some(wanted) {
        return;
    }
    completion::set_style(LabelStyle::parse(&wanted.label));
    if wanted.on {
        crate::link_chip::register(ADDON, Arc::new(Chips));
    } else {
        crate::link_chip::unregister(ADDON);
    }
    match wanted.prefix.as_deref().filter(|_| wanted.on) {
        Some(prefix) => crate::link_prefix::register(ADDON, SHOWN, prefix, wanted.chosen.as_deref(), Arc::new(Links::default())),
        None => {
            crate::link_prefix::unregister(ADDON);
        }
    }
    if !wanted.on {
        lock(remote()).clear();
    }
    *last = Some(wanted.clone());
}

/// The remote search of `g:`: shared by the worker of the search (which says what is typed and reads the rows) and the window (which asks the server).
fn remote() -> &'static Mutex<Remote> {
    static REMOTE: OnceLock<Mutex<Remote>> = OnceLock::new();
    REMOTE.get_or_init(Default::default)
}

/// The search of the add-on in the search over everything (`g:`, FRG-202): from the snapshot, with Shale's own matcher, and with the rows of the server for the same text after them.
/// It runs on the worker of the search and costs one pass of the matcher over the entries for a text, never one in a frame of the window. With the add-on off or no account there is
/// no snapshot and so no hit.
pub struct ForgeSearch {
    group: &'static str,
}

/// The search of the add-on for `group` (the name of its group of hits), for an add-on that has a window of its own (`view_sources::has_window`); none for the others.
pub fn own_search(addon: &str, group: &'static str) -> Option<Arc<dyn AddonSearch>> {
    (addon == ADDON).then(|| Arc::new(ForgeSearch { group }) as Arc<dyn AddonSearch>)
}

/// A line of the search for one item: its tag and title, the glyph of its state, the repository and the author, and what a pick opens. The words of a state are not
/// in it: it is made on the worker of the search, which does not know the language of the window.
struct Line<'a> {
    thing: Thing,
    account: &'a str,
    repo: &'a str,
    id: &'a str,
    state: ItemState,
    author: &'a str,
}

fn hit_of(group: &'static str, line: &Line, title: String) -> Hit {
    let id = if line.thing == Thing::Repo { String::new() } else { line.id.to_string() };
    let r = crate::forge::ForgeRef::new(line.account, line.repo, line.thing.kind());
    let who = if line.author.is_empty() { String::new() } else { format!(" · {}", line.author) };
    Hit::new(group, title, format!("{} {}{who}", chip::glyph(line.state), line.repo), crate::app::Action::open_forge_item(r, id))
}

impl AddonSearch for ForgeSearch {
    /// A search of notes and everything else (no prefix of this source): from the snapshot only, never a server's rows.
    fn run(&self, text: &str, limit: usize) -> Vec<Hit> {
        self.run_chosen(text, limit, false)
    }

    /// `chosen`: the person chose this source alone (`g:`, or the list narrowed to it): the rows the server gave for exactly this text follow the local ones. Running a search never
    /// changes what is asked of the server: the views that are drawn say it ([`remote_drive`]), whoever runs a search for whatever list (FRG-202).
    fn run_chosen(&self, text: &str, limit: usize, chosen: bool) -> Vec<Hit> {
        let Some(snap) = index::current() else { return Vec::new() };
        let mut hits: Vec<Hit> = search::local(&snap, text, limit)
            .into_iter()
            .map(|f| {
                let e = &snap.entries()[f.at];
                let line = Line { thing: e.thing, account: &e.account, repo: &e.repo, id: &e.id, state: e.state, author: &e.author };
                hit_of(self.group, &line, format!("{} {}", e.long_tag(), e.title).trim().to_string())
            })
            .collect();
        // the server's rows for this very text come after the local ones, those the snapshot has already left out
        let room = limit.saturating_sub(hits.len());
        let remote_rows: Vec<RemoteRow> = if chosen { lock(remote()).rows_for(text).to_vec() } else { Vec::new() };
        let known = |row: &RemoteRow| snap.entries().iter().any(|e| e.account == row.account && e.repo == row.repo && e.thing == row.thing && e.id == row.item.id);
        hits.extend(remote_rows.iter().filter(|row| !known(row)).take(room).map(|row| {
            let line = Line { thing: row.thing, account: &row.account, repo: &row.repo, id: &row.item.id, state: row.item.state, author: &row.item.author };
            hit_of(self.group, &line, format!("{} {}", row_tag(row), row.item.title).trim().to_string())
        }));
        hits
    }
}

/// `owner/name#12` for a row of the server.
fn row_tag(row: &RemoteRow) -> String {
    match row.thing {
        Thing::Issue | Thing::Pull => format!("{}#{}", row.repo, row.item.id),
        Thing::Commit => format!("{}@{}", row.repo, row.item.id.chars().take(7).collect::<String>()),
        Thing::Repo => row.repo.clone(),
    }
}

// ---------------------------------------------------------------- the server search

/// The search of one text as the window asks it: the accounts that are still to be asked, the answers so far and the request in flight.
struct Job {
    generation: u64,
    left: Vec<String>,
    asking: Option<(String, Pending)>,
    rows: Vec<RemoteRow>,
    failed: bool,
}

fn job_cell() -> &'static Mutex<Option<Job>> {
    static JOB: OnceLock<Mutex<Option<Job>>> = OnceLock::new();
    JOB.get_or_init(Default::default)
}

/// Every frame, without waiting: the answer that is in, the next account, or the request that is due (the pause after the last key is over, at most one request in flight).
/// `accounts` are the ids of the accounts to search; `now` is the clock of the window. Asks for a repaint through `jobs::wake_window` when rows were kept.
pub fn remote_tick(link: &dyn ForgeLink, accounts: &[String], now: Instant) {
    let mut job = lock(job_cell());
    if job.is_none() {
        let due = lock(remote()).due(now);
        match due {
            Some((generation, _)) if accounts.is_empty() => lock(remote()).failed(generation),
            Some((generation, text)) => {
                let mut left: Vec<String> = accounts.to_vec();
                left.reverse();
                *job = Some(Job { generation, left, asking: None, rows: Vec::new(), failed: false });
                ask_next(link, &mut job, &text);
            }
            None => {}
        }
        return;
    }
    step(link, &mut job);
}

/// Sends the request for the next account of the job, or finishes the job when there is none.
fn ask_next(link: &dyn ForgeLink, job: &mut Option<Job>, text: &str) {
    let Some(j) = job.as_mut() else { return };
    // the person typed on: this search is of no use any more
    if !lock(remote()).is_current(j.generation) {
        let generation = j.generation;
        *job = None;
        lock(remote()).answered(generation, Vec::new());
        return;
    }
    match j.left.pop() {
        Some(account) => {
            let params = ForgeSearchParams { account: account.clone(), query: text.to_string(), kind: None, page: 1 };
            match serde_json::to_value(&params) {
                Ok(value) => j.asking = Some((account, link.request(FORGE_SEARCH, value))),
                Err(_) => j.failed = true,
            }
        }
        None => {
            let (generation, rows, failed) = (j.generation, std::mem::take(&mut j.rows), j.failed);
            *job = None;
            if failed && rows.is_empty() {
                lock(remote()).failed(generation);
            } else if lock(remote()).answered(generation, rows) {
                crate::search_sources::late_hits_arrived();
                crate::jobs::wake_window();
            }
        }
    }
}

/// One step of a job that is running: look at the answer of the request in flight, and go on to the next account.
fn step(link: &dyn ForgeLink, job: &mut Option<Job>) {
    let Some(j) = job.as_mut() else { return };
    let Some((account, pending)) = j.asking.take() else { return ask_next_of(link, job) };
    match pending.wait(Duration::ZERO) {
        None => j.asking = Some((account, pending)),
        Some(Ok(value)) => {
            match answer_of::<ForgeListAnswer>(value) {
                Some(answer) => j.rows.extend(answer.items.iter().filter_map(|fi| {
                    let kind = match fi.kind {
                        ForgeItemKind::Issue => ItemKind::Issue,
                        ForgeItemKind::Pull => ItemKind::Pull,
                        ForgeItemKind::Commit => ItemKind::Commit,
                        ForgeItemKind::Run | ForgeItemKind::Unknown => return None,
                    };
                    RemoteRow::of(&account, &fi.repo, kind, item_in(fi))
                })),
                None => j.failed = true,
            }
            ask_next_of(link, job);
        }
        Some(Err(_)) => {
            j.failed = true;
            ask_next_of(link, job);
        }
    }
}

/// [`ask_next`] for the text the job was started for (the text of the request is not kept in the job: the typed text is the one of the generation).
fn ask_next_of(link: &dyn ForgeLink, job: &mut Option<Job>) {
    let text = lock(remote()).current_text();
    ask_next(link, job, &text);
}

/// How often the window looks for the answer of a request that is out: the link does not wake it.
pub const JOB_POLL: Duration = Duration::from_millis(250);

/// The search was closed (or a plain one is typed): what waits for the server is dropped, the job that runs ends with its next step and no row stays (FRG-202).
pub fn search_closed() {
    let job = lock(job_cell()).take();
    let mut r = lock(remote());
    r.cancel();
    // (the request that was out is no longer in flight: its answer is not waited for)
    if let Some(job) = job {
        r.failed(job.generation);
    }
}

/// The key of the add-on's source in the search over everything.
fn own_key() -> crate::registry::Key {
    crate::registry::Key::new(ADDON, "items").expect("the add-on's id and `items` make a key")
}

/// What the views that are drawn say is asked (`search_sources::take_search_drawn`): when it is this add-on's source with a text, the server search is for that text (the
/// same text again changes nothing) and its request is due after the pause; anything else (no view, another source, a plain search) drops what waits. Only this decides what is
/// asked: a search that something else runs for another list changes nothing (FRG-202).
pub fn remote_drive(link: &dyn ForgeLink, accounts: &[String], now: Instant, drawn: Option<(crate::registry::Key, String)>) {
    match drawn.filter(|(key, _)| *key == own_key()) {
        Some((_, text)) => {
            lock(remote()).typed(&text, now);
            remote_tick(link, accounts, now);
        }
        None => search_closed(),
    }
}

/// [`remote_drive`] with the real link of the add-on: what the window calls in a frame.
pub fn remote_tick_real(accounts: &[String], now: Instant, drawn: Option<(crate::registry::Key, String)>) {
    let link = link_for(ADDON);
    remote_drive(&*link, accounts, now, drawn);
}

/// When the window should be drawn again for the server search: for the pause, and while a request is out (its answer wakes nobody); none when nothing waits.
pub fn remote_wake_in(now: Instant) -> Option<Duration> {
    let job = lock(job_cell()).is_some();
    let pause = lock(remote()).wake_in(now);
    match (job, pause) {
        (true, Some(p)) => Some(p.min(JOB_POLL)),
        (true, None) => Some(JOB_POLL),
        (false, p) => p,
    }
}

#[cfg(test)]
#[path = "forge_index_tests.rs"]
mod tests;
