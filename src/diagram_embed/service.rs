//! The service of the embeds and the exports (EXT-362, EXT-388): **what a frame asks is answered from memory, and the work is done on jobs.**
//!
//! [`Service::look`] is what the editor, the reading view and the other places that show an embed call each frame. It looks the file up in a table (no file is read, no session started), says
//! whether the page is [`Seen::Ready`], on its way, or failed with a sentence, and, only for an embed that the caller says is visible (`Want::visible`: the reading view looks at the screen; the editor says it of every embed it plans, which for a note that is not sliced is all of them, and leans on the bounds below), queues a job when what it knows is not
//! of the file as the vault's index sees it now (the modification time) or of the add-on as it is now (its version). At most [`MAX_RUNNING`] jobs run at a time and at most [`MAX_QUEUED`] wait; an
//! embed that does not fit the queue asks again at its next frame. The job reads the file (within the limit of its format), digests it, and looks the page up in the cache by digest, add-on and
//! version; only a miss opens a session in the helper ([`PageSource::fetch`]). The page that was shown stays until its new one is there, a file that cannot be read again is a failure, and an embed
//! that failed is **not tried again until the file or the add-on changes**. Nothing here asks for a frame: a job wakes the window once when it is done.
//!
//! [`Service::get_blocking`] is the same pipeline for an export: it blocks the thread it is called on (never the window's), looks at its `cancelled` function, and uses the same cache, so a
//! diagram that is in a note twice, or in an embed and an export, opens one session. [`Service::cancel_all`] ends what runs and drops what waits (the vault is left, the window is closed).
//! Nothing here writes, moves or removes a file of the vault.

use super::cache::{Bounds, PageCache, PageKey};
use super::embedded::Embedded;
use super::source::{Ask, Claim, PageSel, PageSource, Usable};
use crate::busy::Cancel;
use crate::i18n::tr_args;
use eframe::egui::Context;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};
use std::time::SystemTime;

/// How many jobs run at the same time.
pub const MAX_RUNNING: usize = 2;

/// How many jobs wait for their turn; an embed that does not fit asks again at its next frame.
pub const MAX_QUEUED: usize = 16;

/// How many embeds the table remembers (the one used longest ago goes first).
pub const MAX_RECORDS: usize = 512;

/// What the service asks of the window for one embed.
pub struct Want<'a> {
    /// The file's path in the vault.
    pub rel: &'a Path,
    pub abs: &'a Path,
    /// The modification time of the file as the vault's index has it: a change of it is what makes the page be read again, nothing is polled.
    pub stamp: Option<SystemTime>,
    pub page: &'a PageSel,
    /// The caller says the embed is to be shown now. Only such an embed starts a job.
    pub visible: bool,
}

/// What an embed (or an export) shows now.
#[derive(Clone)]
pub enum Seen {
    /// No usable format claims the file (or there is no add-on at all): it is what it always was.
    Unclaimed,
    /// An add-on claims the file and cannot open it now: the sentence of EXT-365.
    Unavailable(String),
    /// On its way, or waiting for the embed to come on the screen.
    Loading,
    /// The sentence that says why not.
    Failed(String),
    Ready(Arc<Embedded>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Idle,
    Queued,
    Running,
}

/// What a read of the file was made for.
struct Settled {
    stamp: Option<SystemTime>,
    addon: String,
    version: String,
}

struct Record {
    page: PageSel,
    settled: Option<Settled>,
    shown: Option<Arc<Embedded>>,
    failed: Option<String>,
    busy: Busy,
    used: u64,
    /// The page was not kept: too many large diagrams were shown at once. It is tried again when the embed was not looked at for a while, or the file or the add-on changed.
    crowded: bool,
}

/// A job that waits or runs.
#[derive(Clone)]
struct Pending {
    rel: PathBuf,
    abs: PathBuf,
    page: PageSel,
    usable: Usable,
    stamp: Option<SystemTime>,
}

struct State {
    cache: PageCache,
    records: HashMap<PathBuf, Vec<Record>>,
    queue: VecDeque<Pending>,
    running: usize,
    tick: u64,
    cancel: Cancel,
}

/// The numbers the service holds to.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub running: usize,
    pub queued: usize,
    pub records: usize,
    /// What the pages that are shown may hold together, the cache and the embeds counted once for each page (a page that both hold is one page).
    pub held: Bounds,
    /// An embed that was looked at in the last this many looks is on the screen: its page is never let go to make room.
    pub recent: u64,
}

impl Limits {
    pub const STANDARD: Limits = Limits { running: MAX_RUNNING, queued: MAX_QUEUED, records: MAX_RECORDS, held: Bounds { pages: 96, items: 150_000, bytes: 384 << 20 }, recent: 1024 };

    /// How many looks ago an embed was still on the screen: never less than twice the table, because a frame looks at every embed of a note once, and a note with as many diagrams as the table holds must not
    /// find its own pages old.
    fn recent_looks(&self) -> u64 {
        self.recent.max(self.records as u64 * 2)
    }
}

struct Inner {
    source: RwLock<Option<Arc<dyn PageSource>>>,
    state: Mutex<State>,
    limits: Limits,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn source(&self) -> Option<Arc<dyn PageSource>> {
        self.source.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The embeds of the window and the exports, with their cache. A handle: a clone is the same service.
#[derive(Clone)]
pub struct Service {
    inner: Arc<Inner>,
}

/// The result of the work of one job.
enum Done {
    Page(Arc<Embedded>),
    /// The page is there but there is no room for it among the pages that are shown.
    Crowded,
    Failed(String),
    Cancelled,
}

impl Service {
    pub fn new(bounds: Bounds, limits: Limits) -> Service {
        let state = State { cache: PageCache::new(bounds), records: HashMap::new(), queue: VecDeque::new(), running: 0, tick: 0, cancel: Cancel::default() };
        Service { inner: Arc::new(Inner { source: RwLock::new(None), state: Mutex::new(state), limits }) }
    }

    /// The service the window runs: the bounds of the cache and the limits of the jobs of this module.
    pub fn standard() -> Service {
        Service::new(Bounds::STANDARD, Limits::STANDARD)
    }

    /// Where the pages come from; none: no file is claimed. Set by the shell when the registry of the formats is made.
    pub fn set_source(&self, source: Option<Arc<dyn PageSource>>) {
        *self.inner.source.write().unwrap_or_else(|e| e.into_inner()) = source;
    }

    /// What the formats say about `rel` (a look at the name).
    pub fn claim(&self, rel: &Path) -> Claim {
        self.inner.source().map_or(Claim::Unclaimed, |s| s.claim(rel))
    }

    /// What an embed shows now (see the top of the file). Called each frame: it takes the lock of the table and reads nothing.
    pub fn look(&self, ctx: &Context, want: &Want) -> Seen {
        let Some(source) = self.inner.source() else { return Seen::Unclaimed };
        let usable = match source.claim(want.rel) {
            Claim::Unclaimed => return Seen::Unclaimed,
            Claim::Unavailable(why) => return Seen::Unavailable(why),
            Claim::Usable(usable) => usable,
        };
        let mut guard = self.inner.lock();
        let st = &mut *guard;
        st.tick += 1;
        let tick = st.tick;
        let (most, recent) = (self.inner.limits.records, self.inner.limits.recent_looks());
        // (a table that is full of embeds that are on the screen has no room: this one is not tried, and says so)
        let Some(rec) = record(&mut st.records, (want.abs, want.page), (most, tick, recent)) else { return Seen::Failed(crate::i18n::tr("diagram-embed-too-many")) };
        let away = tick.saturating_sub(rec.used);
        rec.used = tick;
        let crowded_for_long = rec.crowded && away > recent;
        let current = !crowded_for_long && rec.settled.as_ref().is_some_and(|s| s.stamp == want.stamp && s.addon == usable.addon && s.version == usable.version);
        let seen = match (&rec.shown, &rec.failed) {
            (Some(page), _) => Seen::Ready(Arc::clone(page)),
            (None, Some(why)) if current => Seen::Failed(why.clone()),
            _ => Seen::Loading,
        };
        let starts = !current && rec.busy == Busy::Idle && want.visible && st.queue.len() < self.inner.limits.queued;
        if starts {
            if let Some(rec) = find(&mut st.records, want.abs, want.page) {
                rec.busy = Busy::Queued;
            }
            st.queue.push_back(Pending { rel: want.rel.to_path_buf(), abs: want.abs.to_path_buf(), page: want.page.clone(), usable, stamp: want.stamp });
            pump(&self.inner, st, ctx);
        }
        seen
    }

    /// The page for an export: the same cache and the same session as an embed uses, **blocking this thread** (which must not be the window's) until the page is there, `cancelled` says
    /// so, or the helper gives up (EXT-360). `Seen::Loading` is never the answer.
    pub fn get_blocking(&self, rel: &Path, abs: &Path, page: &PageSel, cancelled: &dyn Fn() -> bool) -> Seen {
        let Some(source) = self.inner.source() else { return Seen::Unclaimed };
        let usable = match source.claim(rel) {
            Claim::Unclaimed => return Seen::Unclaimed,
            Claim::Unavailable(why) => return Seen::Unavailable(why),
            Claim::Usable(usable) => usable,
        };
        let pending = Pending { rel: rel.to_path_buf(), abs: abs.to_path_buf(), page: page.clone(), usable, stamp: None };
        match resolve(&self.inner, source.as_ref(), &pending, cancelled) {
            Done::Page(page) => Seen::Ready(page),
            Done::Failed(why) => Seen::Failed(why),
            Done::Cancelled | Done::Crowded => Seen::Failed(crate::i18n::tr("diagram-embed-cancelled")),
        }
    }

    /// Whether a usable format claims the file, without asking the helper.
    pub fn claims(&self, rel: &Path) -> bool {
        self.inner.source().is_some_and(|source| matches!(source.claim(rel), Claim::Usable(_)))
    }

    /// Ends what runs and drops what waits (the vault is left, the window closes): the sessions of the jobs are cancelled and closed. What is cached stays.
    pub fn cancel_all(&self) {
        let mut st = self.inner.lock();
        st.cancel.cancel();
        st.cancel = Cancel::default();
        let waiting: Vec<Pending> = st.queue.drain(..).collect();
        for p in waiting {
            if let Some(rec) = find(&mut st.records, &p.abs, &p.page) {
                rec.busy = Busy::Idle;
            }
        }
    }

    /// How many jobs run and wait, and how many pages the cache holds, for a test.
    #[cfg(test)]
    pub fn counts(&self) -> (usize, usize, usize) {
        let st = self.inner.lock();
        (st.running, st.queue.len(), st.cache.len())
    }
}

fn find<'a>(records: &'a mut HashMap<PathBuf, Vec<Record>>, abs: &Path, page: &PageSel) -> Option<&'a mut Record> {
    records.get_mut(abs)?.iter_mut().find(|r| r.page == *page)
}

/// The record of an embed, made when there is none. When the table is full the one used longest ago goes (and the record of an embed that is busy stays), but **not when it was looked at in the last
/// `recent` looks**: it is on the screen, and throwing it away would make every frame start the work again. Then there is no record.
fn record<'a>(records: &'a mut HashMap<PathBuf, Vec<Record>>, (abs, page): (&Path, &PageSel), (most, tick, recent): (usize, u64, u64)) -> Option<&'a mut Record> {
    if find(records, abs, page).is_none() {
        if records.values().map(Vec::len).sum::<usize>() >= most && !forget_oldest(records, tick, recent) {
            return None;
        }
        records.entry(abs.to_path_buf()).or_default().push(Record { page: page.clone(), settled: None, shown: None, failed: None, busy: Busy::Idle, used: 0, crowded: false });
    }
    find(records, abs, page)
}

/// Forgets the record that was looked at longest ago and is not busy; false when there is none, or it was looked at within `recent` looks of `tick`.
fn forget_oldest(records: &mut HashMap<PathBuf, Vec<Record>>, tick: u64, recent: u64) -> bool {
    let oldest = records.iter().flat_map(|(path, list)| list.iter().filter(|r| r.busy == Busy::Idle).map(move |r| (r.used, path.clone(), r.page.clone()))).min_by_key(|(used, _, _)| *used);
    let Some((_, path, page)) = oldest.filter(|(used, _, _)| tick.saturating_sub(*used) > recent) else { return false };
    if let Some(list) = records.get_mut(&path) {
        list.retain(|r| r.page != page);
        if list.is_empty() {
            records.remove(&path);
        }
    }
    true
}

/// Starts queued jobs while there is room.
fn pump(inner: &Arc<Inner>, st: &mut State, ctx: &Context) {
    while st.running < inner.limits.running {
        let Some(pending) = st.queue.pop_front() else { return };
        let Some(source) = inner.source() else {
            if let Some(rec) = find(&mut st.records, &pending.abs, &pending.page) {
                rec.busy = Busy::Idle;
            }
            continue;
        };
        if let Some(rec) = find(&mut st.records, &pending.abs, &pending.page) {
            rec.busy = Busy::Running;
        }
        st.running += 1;
        let cancel = st.cancel.clone();
        let (for_work, for_done, ctx) = (Arc::clone(inner), Arc::clone(inner), ctx.clone());
        let (job, finished) = (pending.clone(), pending);
        crate::jobs::run(move || resolve(&for_work, source.as_ref(), &job, &|| cancel.is_cancelled()), move |done| finish(&for_done, &finished, done, &ctx));
    }
}

/// The work of a job: read the file, digest it, and take the page from the cache or from the helper.
fn resolve(inner: &Inner, source: &dyn PageSource, job: &Pending, cancelled: &dyn Fn() -> bool) -> Done {
    let bytes = match crate::limits::read_capped(&job.abs, job.usable.max_bytes) {
        Ok(bytes) => bytes,
        Err(e) => return Done::Failed(tr_args("diagram-embed-read", &[("why", e.to_string().as_str())])),
    };
    if cancelled() {
        return Done::Cancelled;
    }
    let key = PageKey { digest: crate::digest::sha256_hex(&bytes), addon: job.usable.addon.clone(), version: job.usable.version.clone(), page: job.page.clone() };
    if let Some(hit) = inner.lock().cache.get(&key) {
        return Done::Page(hit);
    }
    let ask = Ask { rel: job.rel.clone(), bytes: Arc::new(bytes), page: job.page.clone() };
    match source.fetch(&ask, cancelled) {
        _ if cancelled() => Done::Cancelled,
        Ok(fetched) => {
            let page = Arc::new(Embedded::new(fetched));
            inner.lock().cache.insert(key, Arc::clone(&page));
            Done::Page(page)
        }
        Err(why) => Done::Failed(why),
    }
}

/// The items, the bytes and the pages that the cache and the embeds hold together, each page once.
fn held_by(st: &State, extra: &Arc<Embedded>) -> Bounds {
    let mut seen: HashSet<*const Embedded> = HashSet::new();
    let mut total = Bounds { pages: 0, items: 0, bytes: 0 };
    let shown = st.records.values().flatten().filter_map(|r| r.shown.as_ref());
    for page in st.cache.pages().chain(shown).chain(std::iter::once(extra)) {
        if seen.insert(Arc::as_ptr(page)) {
            total = Bounds { pages: total.pages + 1, items: total.items.saturating_add(page.cost().items), bytes: total.bytes.saturating_add(page.cost().bytes) };
        }
    }
    total
}

/// Makes room for `page` among the pages that are held: while the bounds of `limits.held` are over, the page of the embed that was looked at longest ago (and not in the last
/// `limits.recent` looks) and that nothing else holds is let go (that embed is asked for again when it is looked at); false when nothing can be let go and it is still over.
fn make_room(st: &mut State, limits: &Limits, page: &Arc<Embedded>) -> bool {
    loop {
        let held = held_by(st, page);
        if held.pages <= limits.held.pages && held.items <= limits.held.items && held.bytes <= limits.held.bytes {
            return true;
        }
        let (tick, cache) = (st.tick, &st.cache);
        let oldest = st
            .records
            .iter()
            .flat_map(|(path, list)| list.iter().filter(|r| r.used.saturating_add(limits.recent_looks()) < tick && r.shown.as_ref().is_some_and(|p| !cache.holds(p))).map(move |r| (r.used, path.clone(), r.page.clone())))
            .min_by_key(|(used, _, _)| *used);
        let Some((_, path, at)) = oldest else { return false };
        if let Some(rec) = find(&mut st.records, &path, &at) {
            rec.shown = None;
            rec.settled = None;
        }
    }
}

/// A job ended (also by a panic): its embed has the page or the sentence, and the next job starts.
fn finish(inner: &Arc<Inner>, job: &Pending, done: Result<Done, String>, ctx: &Context) {
    {
        let mut st = inner.lock();
        st.running = st.running.saturating_sub(1);
        // a page that arrives needs room among the pages that are held: the ones of embeds that were not looked at for a while are let go, and when that is not enough the page is not kept
        let done = match done {
            Ok(Done::Page(page)) if !make_room(&mut st, &inner.limits, &page) => Ok(Done::Crowded),
            other => other,
        };
        if let Some(rec) = find(&mut st.records, &job.abs, &job.page) {
            rec.busy = Busy::Idle;
            let settled = Settled { stamp: job.stamp, addon: job.usable.addon.clone(), version: job.usable.version.clone() };
            rec.crowded = false;
            match done {
                Ok(Done::Page(page)) => {
                    rec.shown = Some(page);
                    rec.failed = None;
                    rec.settled = Some(settled);
                }
                Ok(Done::Crowded) => {
                    rec.shown = None;
                    rec.failed = Some(crate::i18n::tr("diagram-embed-too-many"));
                    rec.crowded = true;
                    rec.settled = Some(settled);
                }
                Ok(Done::Failed(why)) | Err(why) => {
                    rec.shown = None;
                    rec.failed = Some(why);
                    rec.settled = Some(settled);
                }
                Ok(Done::Cancelled) => {}
            }
        }
        pump(inner, &mut st, ctx);
    }
    ctx.request_repaint();
}

static GLOBAL: OnceLock<Service> = OnceLock::new();

#[cfg(test)]
thread_local! {
    static TEST: std::cell::RefCell<Option<Service>> = const { std::cell::RefCell::new(None) };
}

/// The service of this process: the one the window, the editor, the reading view and the exports share, so that they share the cache. A test that needs its own has [`use_service`].
pub fn service() -> Service {
    #[cfg(test)]
    if let Some(own) = TEST.with(|t| t.borrow().clone()) {
        return own;
    }
    GLOBAL.get_or_init(Service::standard).clone()
}

/// While the guard lives, [`service`] gives `own` on this thread (a test of an export or of the editor with its own source and its own cache).
#[cfg(test)]
pub struct UseService;

#[cfg(test)]
impl Drop for UseService {
    fn drop(&mut self) {
        TEST.with(|t| *t.borrow_mut() = None);
    }
}

#[cfg(test)]
pub fn use_service(own: Service) -> UseService {
    TEST.with(|t| *t.borrow_mut() = Some(own));
    UseService
}
