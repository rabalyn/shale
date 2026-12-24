//! The `[[d ` completion of Paperless-ngx documents (DMS-031 to DMS-038, DMS-065, ADR-0061, #969): after `[[`, the configured
//! prefix and a blank, a title search runs on a background worker 250 ms after the last key, for at least two characters; the
//! first pages of the last queries are kept for a minute, an answer to an older query than the one typed is dropped, and the
//! list (under a "Paperless" header, eight rows in sight, the further pages as the person scrolls near its end, or one muted
//! line) is drawn by the host. Nothing is ever asked without a configured server and the prefix (DMS-005, DMS-031).

use super::client::{Client, Error, Hit, Names, Page};
use super::search::{self, Named, Place};
use super::settings::PaperlessVault;
use crate::link_pages::{self, Feed, Rest, Scroll};
use crate::link_prefix::{LONG_WIDTH, MAX_ROWS};
use crate::secret::Secret;
use crate::theme;
use eframe::egui::{self, text::LayoutJob, RichText, TextFormat, Ui};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The wait after the last key before the server is asked (DMS-032).
pub(crate) const DEBOUNCE: Duration = Duration::from_millis(250);
/// The fewest characters after the prefix that are searched for (DMS-032).
pub(crate) const MIN_CHARS: usize = 2;
/// The most queries the cache keeps (DMS-035).
pub(crate) const CACHE_QUERIES: usize = 32;
/// How long an answer stays in the cache (DMS-035).
pub(crate) const CACHE_TTL: Duration = Duration::from_secs(60);

/// One document of the list: what is shown and what a pick needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) id: u64,
    /// one plain line
    pub(crate) title: String,
    /// created date, correspondent and document type, one plain line (may be empty)
    pub(crate) detail: String,
}

impl Row {
    /// The words of the row for a screen reader and the list (DMS-038): the title, then the details.
    pub(crate) fn label(&self) -> String {
        if self.detail.is_empty() {
            self.title.clone()
        } else {
            format!("{} · {}", self.title, self.detail)
        }
    }
}

/// What asks the server for one page (from 1) of the rows of a query, on the worker: `Err` is the short words of the muted
/// line (DMS-036).
pub(crate) type Backend = Arc<dyn Fn(&str, u32) -> Result<Page<Row>, String> + Send + Sync>;

/// The text after `[[` is a Paperless query: it starts with the prefix and a blank; what follows the blank is returned
/// (DMS-031). `[[dfoo` is a note named `dfoo`, `[[ d` and `[[p ` are not Paperless.
pub(crate) fn typed_after_prefix<'a>(q: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        return None;
    }
    let head = q.get(..prefix.len())?;
    let rest = q.get(prefix.len()..)?.strip_prefix(' ')?;
    head.eq_ignore_ascii_case(prefix).then_some(rest)
}

/// The Markdown a pick writes (DMS-037): a plain link to the details page. The label is the title without `[`, `]` and line breaks.
/// Picking with the download default or Alt+Shift+L (DMS-039, DMS-040, #970) changes what is written here and nowhere else.
pub(crate) fn pick_text(row: &Row, base: &str) -> String {
    let label: String = row.title.chars().filter(|c| !matches!(c, '[' | ']')).collect();
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    let label = if label.is_empty() { format!("Document {}", row.id) } else { label };
    format!("[{label}]({base}/documents/{}/details)", row.id)
}

/// The name of this link source, and its owner in the registry of link sources (`link_prefix`, EXT-434).
pub(crate) const NAME: &str = "Paperless";
pub(crate) const OWNER: &str = "paperless";

/// The words of an error for the muted line (DMS-036): never the server's own text (SEC-041).
pub(crate) fn short_words(e: &Error) -> String {
    match e {
        Error::Unauthorized => "token refused".into(),
        Error::Forbidden => "token may not search".into(),
        Error::Unsupported => "not supported (needs Paperless-ngx 3.x)".into(),
        Error::Throttled => "server busy, try again".into(),
        Error::Server(_) => "server problem".into(),
        Error::NotFound => "address not found".into(),
        Error::Network(m) if m.contains("certificate") => "certificate not trusted".into(),
        Error::Network(_) => "unreachable".into(),
        Error::Parse(_) => "unexpected answer".into(),
        Error::Setup(_) => "check the address and token in the settings".into(),
        _ => "failed".into(),
    }
}

/// The names of correspondents and document types, kept for a minute.
type NameCache = Mutex<Option<(Instant, BTreeMap<u64, String>, BTreeMap<u64, String>)>>;

/// The names of the tags, kept for a minute; only a search of several words reads them (DMS-068).
type TagCache = Mutex<Option<(Instant, BTreeMap<u64, String>)>>;

/// The backend of a real server: `token` is asked on the worker for every search (the keyring may be slow). The names of the
/// correspondents and types are read once a minute (or when a hit names one the cache does not know).
pub(crate) fn server_backend(base: String, token: impl Fn() -> Option<Secret> + Send + Sync + 'static) -> Backend {
    backend_keeping(base, token, CACHE_TTL)
}

/// [`server_backend`] that keeps the names for `kept`.
pub(crate) fn backend_keeping(base: String, token: impl Fn() -> Option<Secret> + Send + Sync + 'static, kept: Duration) -> Backend {
    let names: NameCache = Mutex::new(None);
    let tags: TagCache = Mutex::new(None);
    let place: Mutex<Place> = Mutex::default();
    Arc::new(move |query, page| {
        let token = token().ok_or_else(|| "no token yet (Settings → Add-ons → Paperless)".to_string())?;
        let client = Client::new(&base, token).map_err(|e| short_words(&e))?;
        // (asked for only for a text whose searches are not known yet, DMS-068)
        let plan = || {
            let named = search::wants_names(query).then(|| {
                let (correspondents, types) = names_for(&client, &names, &[], true, kept);
                Named { correspondents, types, tags: tags_for(&client, &tags, kept) }
            });
            search::plan(query, named.as_ref())
        };
        let found = search::run(plan, &place, query, page, |s, at| client.search(&s.filter, &s.words, at)).map_err(|e| short_words(&e))?;
        let (correspondents, types) = names_for(&client, &names, &found.items, false, kept);
        let row = |h: &Hit| {
            let parts = [Some(h.created.clone()).filter(|c| !c.is_empty()), h.correspondent.and_then(|c| correspondents.get(&c).cloned()), h.document_type.and_then(|t| types.get(&t).cloned())];
            Row { id: h.id, title: h.title.clone(), detail: parts.into_iter().flatten().collect::<Vec<_>>().join(" · ") }
        };
        Ok(Page { items: found.items.iter().map(row).collect(), more: found.more })
    })
}

/// The names of the tags; an error leaves them out.
fn tags_for(client: &Client, cache: &TagCache, kept: Duration) -> BTreeMap<u64, String> {
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, tags)) = guard.as_ref().filter(|(at, _)| at.elapsed() < kept) {
        return tags.clone();
    }
    let Ok(tags) = client.names(Names::Tags) else { return BTreeMap::new() };
    *guard = Some((Instant::now(), tags.clone()));
    tags
}

/// The names the hits need (`all`: the names themselves are needed): from the cache while it is fresh and knows every id, else
/// read again; an error leaves them out.
fn names_for(client: &Client, cache: &NameCache, hits: &[Hit], all: bool, kept: Duration) -> (BTreeMap<u64, String>, BTreeMap<u64, String>) {
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    let known = |c: &BTreeMap<u64, String>, t: &BTreeMap<u64, String>| hits.iter().all(|h| h.correspondent.is_none_or(|i| c.contains_key(&i)) && h.document_type.is_none_or(|i| t.contains_key(&i)));
    if let Some((at, c, t)) = guard.as_ref() {
        if at.elapsed() < kept && known(c, t) {
            return (c.clone(), t.clone());
        }
    }
    if !all && hits.iter().all(|h| h.correspondent.is_none() && h.document_type.is_none()) {
        return Default::default();
    }
    match (client.names(Names::Correspondents), client.names(Names::DocumentTypes)) {
        (Ok(c), Ok(t)) => {
            *guard = Some((Instant::now(), c.clone(), t.clone()));
            (c, t)
        }
        _ => Default::default(),
    }
}

/// What the worker sends back.
struct Answer {
    generation: u64,
    query: String,
    page: u32,
    result: Result<Page<Row>, String>,
}

/// Where the search of the current query stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// nothing typed that is searched (outside a `[[d `, or fewer than two characters)
    Idle,
    /// the last key was less than 250 ms ago
    Waiting,
    /// the worker is asking
    Searching,
    /// the rows or the error of this query are in
    Done,
}

/// The state of the completion of one text box.
pub(crate) struct Completion {
    prefix: String,
    /// the address of the server; empty: no server, no request, no list (DMS-005, DMS-030)
    base: String,
    backend: Option<Backend>,
    /// the query typed after the prefix, trimmed; none outside a `[[d `
    typed: Option<String>,
    changed_at: Instant,
    generation: u64,
    phase: Phase,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    /// searches started and not answered yet
    inflight: usize,
    /// (query, when it was answered, the first page), the oldest first
    cache: VecDeque<(String, Instant, Page<Row>)>,
    pub(crate) rows: Vec<Row>,
    /// the ids of `rows`, so that no document is listed twice
    listed: HashSet<u64>,
    /// where the search goes on: the cursor is the number of the next page
    feed: Feed,
    /// a further page of this query is out (one of an older query does not hold the next one back)
    loading: bool,
    scroll: Scroll,
    /// the muted line of a failed search (DMS-036)
    pub(crate) error: Option<String>,
    pub(crate) sel: usize,
    /// the list was on screen in the last frame
    pub(crate) open: bool,
    /// Alt+Shift+L was pressed for this pick: the other of link and download (DMS-039)
    pub(crate) flip: bool,
}

impl Default for Completion {
    fn default() -> Self {
        let (tx, rx) = channel();
        Completion {
            prefix: String::new(),
            base: String::new(),
            backend: None,
            typed: None,
            changed_at: Instant::now(),
            generation: 0,
            phase: Phase::Idle,
            tx,
            rx,
            inflight: 0,
            cache: VecDeque::new(),
            rows: Vec::new(),
            listed: HashSet::new(),
            feed: Feed::default(),
            loading: false,
            scroll: Scroll::default(),
            error: None,
            sel: 0,
            open: false,
            flip: false,
        }
    }
}

impl Completion {
    /// Follow the vault's settings (DMS-030): without a server nothing is configured; the backend is made again only when the
    /// address changes.
    pub(crate) fn configure(&mut self, s: &PaperlessVault) {
        if !s.is_configured() {
            self.forget_server();
            return;
        }
        if self.base != s.url || self.backend.is_none() {
            let base = s.url.clone();
            let for_token = base.clone();
            self.set_server(&base, s.prefix_or_default(), server_backend(base.clone(), move || crate::secrets::paperless_secret(&for_token)));
        } else {
            self.prefix = s.prefix_or_default().to_lowercase();
        }
    }

    /// A server answered by `backend` (tests give a pretend one).
    pub(crate) fn set_server(&mut self, base: &str, prefix: &str, backend: Backend) {
        self.forget_server();
        self.base = base.trim_end_matches('/').to_string();
        self.prefix = prefix.to_lowercase();
        self.backend = Some(backend);
    }

    fn forget_server(&mut self) {
        if self.backend.is_none() && self.base.is_empty() && self.cache.is_empty() {
            self.prefix.clear();
            return;
        }
        self.backend = None;
        self.base.clear();
        self.prefix.clear();
        self.cache.clear();
        self.reset();
    }

    /// Nothing is typed for the completion any more: answers on their way are stale.
    fn reset(&mut self) {
        self.generation += 1;
        self.typed = None;
        self.phase = Phase::Idle;
        self.rows.clear();
        self.listed.clear();
        self.feed = Feed::default();
        self.loading = false;
        self.scroll.top();
        self.error = None;
        self.sel = 0;
    }

    /// The text after `[[` is a query for this server (DMS-031); what follows the prefix. None without a server.
    pub(crate) fn context<'a>(&self, q: &'a str) -> Option<&'a str> {
        self.backend.as_ref()?;
        typed_after_prefix(q, &self.prefix)
    }

    /// A search is on its way (a settling test waits for it, `busy_jobs`).
    #[cfg(test)]
    pub(crate) fn busy(&self) -> bool {
        self.inflight > 0
    }

    pub(crate) fn base(&self) -> &str {
        &self.base
    }

    #[cfg(all(test, unix))]
    pub(crate) fn phase(&self) -> Phase {
        self.phase
    }

    /// The cache holds a fresh first page for `query`.
    fn cached(&self, query: &str, now: Instant) -> Option<&Page<Row>> {
        self.cache.iter().find(|(q, at, _)| q == query && now.duration_since(*at) < CACHE_TTL).map(|(_, _, page)| page)
    }

    fn remember(&mut self, query: String, page: Page<Row>, now: Instant) {
        self.cache.retain(|(q, at, _)| *q != query && now.duration_since(*at) < CACHE_TTL);
        self.cache.push_back((query, now, page));
        while self.cache.len() > CACHE_QUERIES {
            self.cache.pop_front();
        }
    }

    /// How many queries the cache holds.
    #[cfg(all(test, unix))]
    pub(crate) fn cache_len(&self) -> usize {
        self.cache.len()
    }

    /// Once a frame: take the answers that came in, follow the typed text (`None` outside a `[[d `), and start the search when
    /// the wait of 250 ms after the last key is over (DMS-032, DMS-033, DMS-035).
    pub(crate) fn poll(&mut self, typed: Option<&str>, now: Instant, ctx: &egui::Context) {
        while let Ok(a) = self.rx.try_recv() {
            self.inflight = self.inflight.saturating_sub(1);
            if a.page == 1 {
                self.first_page(a, now);
            } else {
                self.further_page(a);
            }
            ctx.request_repaint();
        }
        let typed = typed.filter(|_| self.backend.is_some()).map(|t| t.trim().to_string());
        if typed != self.typed {
            self.reset();
            self.changed_at = now;
            if let Some(t) = &typed {
                if t.chars().count() >= MIN_CHARS {
                    if let Some(page) = self.cached(t, now).cloned() {
                        self.show_first(page);
                        self.phase = Phase::Done;
                    } else {
                        self.phase = Phase::Waiting;
                    }
                }
            }
            self.typed = typed;
        }
        if self.phase == Phase::Waiting {
            let waited = now.duration_since(self.changed_at);
            match (waited >= DEBOUNCE, self.typed.clone()) {
                (true, Some(query)) => {
                    self.phase = Phase::Searching;
                    self.start(query, 1, ctx);
                }
                _ => ctx.request_repaint_after(DEBOUNCE.saturating_sub(waited)),
            }
        }
    }

    /// Takes the rows of a first page as the list.
    fn show_first(&mut self, page: Page<Row>) {
        self.rows.clear();
        self.listed.clear();
        self.append(page.items);
        self.feed = Feed::first(page.more.then(|| "2".to_string()), false);
        self.sel = 0;
    }

    /// Adds below the rows what is not listed yet; how many came.
    fn append(&mut self, rows: Vec<Row>) -> usize {
        let before = self.rows.len();
        let listed = &mut self.listed;
        self.rows.extend(rows.into_iter().filter(|r| listed.insert(r.id)));
        self.rows.len() - before
    }

    fn first_page(&mut self, a: Answer, now: Instant) {
        if let Ok(page) = &a.result {
            self.remember(a.query.clone(), page.clone(), now);
        }
        // an answer to an older query than the one typed is dropped (DMS-033)
        if a.generation != self.generation || self.phase != Phase::Searching {
            return;
        }
        self.phase = Phase::Done;
        match a.result {
            Ok(page) => {
                self.show_first(page);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// A further page goes below the rows; one for another query is dropped, a failed one leaves the rows as they are (DMS-065).
    fn further_page(&mut self, a: Answer) {
        let sent = a.page.to_string();
        if a.generation != self.generation || self.feed.next() != Some(&sent) {
            return;
        }
        self.loading = false;
        match a.result {
            Ok(page) => {
                let next = page.more.then(|| (a.page.saturating_add(1)).to_string());
                let new = self.append(page.items);
                self.feed.answered(&sent, next, false, new);
            }
            Err(_) => self.feed.fail(),
        }
    }

    /// The person moved near the end: the next page is asked for, one that failed again.
    fn more(&mut self, ctx: &egui::Context) {
        if !self.rest().can_ask() {
            return;
        }
        let next = self.feed.next().and_then(|n| n.parse().ok());
        if let (Some(query), Some(page)) = (self.typed.clone(), next) {
            self.feed.retry();
            self.loading = true;
            self.start(query, page, ctx);
            ctx.request_repaint();
        }
    }

    /// What there is after the rows (DMS-065); nothing to say before the first page or for a list without a row.
    pub(crate) fn rest(&self) -> Rest {
        if self.phase != Phase::Done || self.error.is_some() {
            return Rest::Unknown;
        }
        if self.loading {
            return Rest::Loading;
        }
        match Feed::rest(std::iter::once(&self.feed)) {
            Rest::All if self.rows.is_empty() => Rest::Unknown,
            rest => rest,
        }
    }

    /// One row down or up, around the ends; not around the end of rows of which more are coming. A step near the end asks for
    /// the next page.
    pub(crate) fn step(&mut self, down: bool, ctx: &egui::Context) {
        let n = self.rows.len();
        if n == 0 {
            // (nothing to go to, but there may be more to look at, DMS-067)
            if down {
                self.more(ctx);
            }
            return;
        }
        let coming = matches!(self.rest(), Rest::More | Rest::Loading | Rest::Failed);
        self.sel = match down {
            true if coming && self.sel + 1 >= n => n - 1,
            true => (self.sel + 1) % n,
            false => (self.sel + n - 1) % n,
        };
        self.scroll.reveal(self.sel);
        if link_pages::near_end(self.sel, n) {
            self.more(ctx);
        }
    }

    /// Ask the server on a worker thread (`jobs::run`: a panic still answers, as an error).
    fn start(&mut self, query: String, page: u32, ctx: &egui::Context) {
        let Some(backend) = self.backend.clone() else { return };
        self.inflight += 1;
        let (tx, ctx, generation) = (self.tx.clone(), ctx.clone(), self.generation);
        let q = query.clone();
        crate::jobs::run(
            move || backend(&q, page),
            move |r| {
                let result = r.unwrap_or_else(|_| Err("failed".into()));
                let _ = tx.send(Answer { generation, query, page, result });
                ctx.request_repaint();
            },
        );
    }

    /// The words of the list when there are no rows (DMS-036): what is going on or why nothing is shown.
    pub(crate) fn status_line(&self) -> Option<String> {
        if let Some(e) = &self.error {
            return Some(format!("Paperless: {e}"));
        }
        if !self.rows.is_empty() {
            return None;
        }
        Some(
            match self.phase {
                Phase::Idle => "Paperless: type at least two characters of the title",
                Phase::Waiting | Phase::Searching => "Paperless: searching…",
                // (the documents looked at did not hold the quoted words, and the server has more, DMS-067)
                Phase::Done if self.rest().can_ask() => "Paperless: none found yet",
                Phase::Done => "Paperless: no document found",
            }
            .into(),
        )
    }

    /// Draw the list at `pos` (DMS-034, DMS-038): the header, the rows or one muted line. Only text is drawn: what the server said
    /// never renders as markup. Returns the row clicked.
    pub(crate) fn popup(&mut self, ui: &Ui, id: egui::Id, pos: egui::Pos2, search: Option<&mut String>) -> (Option<usize>, egui::Rect) {
        let mut clicked = None;
        let mut near = false;
        let p = theme::palette();
        let switch = crate::keys::link_switch(ui.ctx()).hint().map(|k| format!(" · {k}: the other of link and download")).unwrap_or_default();
        let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(260.0);
                ui.label(RichText::new(NAME).small().color(p.muted));
                if let Some(query) = search {
                    crate::link_prefix::search_field(ui, id, query);
                }
                near |= self.draw_rows(ui, &mut clicked);
                if let Some(line) = self.status_line() {
                    ui.label(RichText::new(line).small().color(p.muted));
                }
                near |= self.rest().show(ui);
                ui.label(RichText::new(format!("↑↓ or Ctrl+J/K to move · Enter or click to pick{switch} · Esc to close")).small().color(p.faint));
                if self.flip {
                    ui.label(RichText::new("This pick does the other one of link and download").small().color(p.muted));
                }
            });
        });
        // (a short list has nothing to scroll: the wheel over it still says that the person looks for more)
        if self.rows.len() <= MAX_ROWS && self.scroll.wheel(ui.ctx(), area.response.rect, self.rows.len(), self.rest().can_ask()) {
            near = true;
        }
        if near {
            self.more(ui.ctx());
        }
        (clicked, area.response.rect)
    }

    /// The rows: all of them, or for a long list the ones in sight. True when the person scrolled near the end.
    fn draw_rows(&mut self, ui: &mut Ui, clicked: &mut Option<usize>) -> bool {
        let n = self.rows.len();
        if n <= MAX_ROWS {
            for i in 0..n {
                self.draw_row(ui, i, false, clicked);
            }
            return false;
        }
        ui.set_width(LONG_WIDTH.min(ui.ctx().content_rect().width() - 40.0).max(200.0));
        let height = crate::link_pages::row_height(ui);
        let can_ask = self.rest().can_ask();
        let mut scroll = std::mem::take(&mut self.scroll);
        let near = scroll.show(ui, (n, MAX_ROWS, height, can_ask), |ui, range| {
            for i in range {
                self.draw_row(ui, i, true, clicked);
            }
        });
        self.scroll = scroll;
        near
    }

    /// One row, title and details; `one_line`: cut to the width of a long list.
    fn draw_row(&self, ui: &mut Ui, i: usize, one_line: bool, clicked: &mut Option<usize>) {
        let Some(row) = self.rows.get(i) else { return };
        let p = theme::palette();
        let mut job = LayoutJob::default();
        let font = egui::TextStyle::Body.resolve(ui.style());
        job.append(&row.title, 0.0, TextFormat { font_id: font.clone(), color: p.text, ..Default::default() });
        if !row.detail.is_empty() {
            job.append(&format!("  {}", row.detail), 0.0, TextFormat { font_id: egui::FontId::new(font.size * 0.85, font.family.clone()), color: p.muted, ..Default::default() });
        }
        let button = egui::Button::selectable(i == self.sel, job);
        let r = ui.add(if one_line { button.truncate().min_size(egui::vec2(0.0, crate::link_pages::row_height(ui))) } else { button });
        // the words a screen reader reads: the title and its details, plain text
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::MenuItem, true, i == self.sel, row.label()));
        if r.clicked() {
            *clicked = Some(i);
        }
    }
}

#[cfg(all(test, unix))]
#[path = "completion_tests.rs"]
mod tests;
