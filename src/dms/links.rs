//! Paperless links in notes (DMS-057 to DMS-062, ADR-0061, #972): a link is recognised by the configured base address and the
//! aliases (never by anything else, so no request goes to another address, DMS-061); it opens in the system browser, has a
//! context menu with Download and Copy address (DMS-058), and shows a preview on hover (DMS-059): one read of the document, kept
//! for the session, made on a background task. The views (`editor.rs`, `reader.rs`) only say what is under the pointer through the
//! egui context; the window (`app/dms.rs`) publishes the settings, starts the reads and carries out the menu.

use super::client::{Client, Error, Names};
use super::settings::PaperlessVault;
use crate::busy::{Busy, Job, Key};
use crate::secret::Secret;
use eframe::egui::{self, Pos2, RichText, Ui};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The read of one document for a preview as a task of the busy registry (DMS-059).
pub const PAPERLESS_PREVIEW: Key = Key::new("paperless-preview");
/// How long a failed read is not tried again (DMS-059): an unreachable server is not asked on every frame of a hover.
const RETRY_AFTER: Duration = Duration::from_secs(60);
/// How long the names of correspondents, types and tags are kept.
const NAMES_TTL: Duration = Duration::from_secs(300);

// ---------------------------------------------------------------------------------------------
// Recognising a link

/// What recognises a Paperless link: the base address of the server and its aliases (DMS-025, DMS-057).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Recogniser {
    base: String,
    aliases: Vec<String>,
}

/// A recognised link: the document and which address of the server it uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Doc {
    pub(crate) id: u64,
    /// the link names an alias, not the base address (the rewrite changes these, DMS-060)
    pub(crate) alias: bool,
    /// how many bytes of the address name the server
    server_len: usize,
}

impl Recogniser {
    /// The recogniser of a vault's settings; `None` without a server (DMS-030).
    pub(crate) fn of(s: &PaperlessVault) -> Option<Recogniser> {
        s.is_configured().then(|| Recogniser { base: s.url.trim_end_matches('/').to_string(), aliases: s.aliases.iter().map(|a| a.trim_end_matches('/').to_string()).collect() })
    }

    pub(crate) fn base(&self) -> &str {
        &self.base
    }

    /// The aliases, as they are kept.
    pub(crate) fn aliases(&self) -> &[String] {
        &self.aliases
    }

    /// The document an address names, when it is `<base or alias>/documents/<id>` with `/details` or nothing after it, and a
    /// query or fragment at most (DMS-057). The scheme and the host are compared without regard to case, the path as it is;
    /// any other address, also one that only starts like the server's (`https://paperless.example.evil.test`, a user name
    /// before an `@`), is none of ours (DMS-061).
    pub(crate) fn recognise(&self, url: &str) -> Option<Doc> {
        std::iter::once((&self.base, false)).chain(self.aliases.iter().map(|a| (a, true))).find_map(|(addr, alias)| document_after(url, addr).map(|id| Doc { id, alias, server_len: addr.len() }))
    }

    /// The address of a recognised link on the base address of the server: what the rewrite of a server move writes (DMS-060).
    pub(crate) fn on_base(&self, url: &str, doc: &Doc) -> String {
        format!("{}{}", self.base, &url[doc.server_len..])
    }
}

/// The id of the document `url` names below the server address `addr`.
fn document_after(url: &str, addr: &str) -> Option<u64> {
    let head = url.get(..addr.len())?;
    // scheme and host are not case sensitive, the path is
    let origin = addr.find("://").map(|i| i + 3 + addr[i + 3..].find('/').unwrap_or(addr.len() - i - 3))?;
    if !head.get(..origin)?.eq_ignore_ascii_case(&addr[..origin]) || head.get(origin..)? != &addr[origin..] {
        return None;
    }
    let rest = url[addr.len()..].strip_prefix("/documents/")?;
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    if digits == 0 || digits > 10 {
        return None;
    }
    let tail = rest[digits..].split(['?', '#']).next().unwrap_or("");
    if !matches!(tail, "" | "/" | "/details" | "/details/") {
        return None;
    }
    super::client::id_of(&Value::from(rest[..digits].parse::<u64>().ok()?))
}

// ---------------------------------------------------------------------------------------------
// The preview

/// What a preview shows of a document: plain lines, from the fields of DMS-014 and the names of the ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Preview {
    pub(crate) title: String,
    /// `YYYY-MM-DD` or empty
    pub(crate) created: String,
    pub(crate) correspondent: String,
    pub(crate) document_type: String,
    pub(crate) tags: Vec<String>,
}

impl Preview {
    /// The line under the title: created date, correspondent and type (what is known).
    pub(crate) fn detail(&self) -> String {
        [self.created.as_str(), self.correspondent.as_str(), self.document_type.as_str()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
    }
}

/// Where the preview of one document stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Peek {
    Loading,
    Ready(Preview),
    /// the read failed: the hover shows the link's own text and no error (DMS-059)
    Failed,
}

/// A list of names read at a time.
type Kept = Vec<(Names, Instant, BTreeMap<u64, String>)>;

/// The names of correspondents, document types and tags, each list kept for a while.
#[derive(Default)]
pub(crate) struct NameLists(Mutex<Kept>);

impl NameLists {
    /// The names of `kind`, with the ids in `need` among them: from the kept list while it is fresh and knows them all, else read
    /// again. An error leaves the names out (the preview then shows what it has).
    fn get(&self, client: &Client, kind: Names, need: &[u64]) -> BTreeMap<u64, String> {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, at, names)) = kept.iter().find(|(k, ..)| *k == kind) {
            if at.elapsed() < NAMES_TTL && need.iter().all(|i| names.contains_key(i)) {
                return names.clone();
            }
        }
        match client.names(kind) {
            Ok(names) => {
                kept.retain(|(k, ..)| *k != kind);
                kept.push((kind, Instant::now(), names.clone()));
                names
            }
            Err(_) => BTreeMap::new(),
        }
    }
}

/// Read a document for its preview (DMS-059): one `GET /api/documents/<id>/` with the fields of the search, then the names of the
/// correspondent, the type and the tags it has (kept for a while); nothing else is asked.
pub(crate) fn preview_of(client: &Client, names: &NameLists, id: u64) -> Result<Preview, Error> {
    let hit = client.document(id)?;
    let correspondent = hit.correspondent.map(|c| names.get(client, Names::Correspondents, &[c]).remove(&c).unwrap_or_default()).unwrap_or_default();
    let document_type = hit.document_type.map(|t| names.get(client, Names::DocumentTypes, &[t]).remove(&t).unwrap_or_default()).unwrap_or_default();
    let tags = if hit.tags.is_empty() {
        Vec::new()
    } else {
        let all = names.get(client, Names::Tags, &hit.tags);
        hit.tags.iter().filter_map(|t| all.get(t).cloned()).collect()
    };
    Ok(Preview { title: hit.title, created: hit.created, correspondent, document_type, tags })
}

/// What the window and the views share about previews: what was read, and the ids that are wanted.
#[derive(Clone, Default)]
pub(crate) struct Shared(Arc<Mutex<Inner>>);

#[derive(Default)]
struct Inner {
    /// the address of the server the entries were read from
    base: String,
    cache: HashMap<u64, (Peek, Instant)>,
    queue: Vec<u64>,
}

impl Shared {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The preview of a document for a hover: what is kept; when nothing is, or a read failed a minute ago, the read is asked for
    /// (the window starts it) and the answer is `Loading`.
    pub(crate) fn want(&self, id: u64, now: Instant) -> Peek {
        let mut i = self.inner();
        match i.cache.get(&id) {
            Some((Peek::Failed, at)) if now.duration_since(*at) >= RETRY_AFTER => {}
            Some((peek, _)) => return peek.clone(),
            None => {}
        }
        i.cache.insert(id, (Peek::Loading, now));
        i.queue.push(id);
        Peek::Loading
    }

    fn take_queue(&self) -> Vec<u64> {
        std::mem::take(&mut self.inner().queue)
    }

    fn settle(&self, id: u64, peek: Peek, now: Instant) {
        self.inner().cache.insert(id, (peek, now));
    }

    /// Follow the server of the settings: the entries of another address (or of none) are forgotten.
    fn follow(&self, base: &str) {
        let mut i = self.inner();
        if i.base != base {
            i.base = base.to_string();
            i.cache.clear();
            i.queue.clear();
        }
    }

    /// The kept entry of a document, without asking for it.
    #[cfg(all(test, unix))]
    pub(crate) fn peek(&self, id: u64) -> Option<Peek> {
        self.inner().cache.get(&id).map(|(p, _)| p.clone())
    }
}

/// What reads a document for a preview, on the worker.
pub(crate) type Fetcher = Arc<dyn Fn(u64) -> Result<Preview, Error> + Send + Sync>;

/// The fetcher of a real server: the token is asked on the worker (the keyring may be slow).
pub(crate) fn server_fetcher(base: String, token: impl Fn() -> Option<Secret> + Send + Sync + 'static) -> Fetcher {
    let names = NameLists::default();
    Arc::new(move |id| {
        let token = token().ok_or_else(|| Error::Setup("there is no token on this computer yet".into()))?;
        preview_of(&Client::new(&base, token)?, &names, id)
    })
}

/// The previews of the window: the shared state, the reads that run, and what reads.
#[derive(Default)]
pub(crate) struct Previews {
    pub(crate) shared: Shared,
    fetcher: Option<Fetcher>,
    base: String,
    jobs: Vec<(u64, Job<Result<Preview, Error>>)>,
}

impl Previews {
    /// Follow the vault's settings (DMS-030): without a server nothing is read; the fetcher is made again only when the address
    /// changes.
    pub(crate) fn follow(&mut self, s: &PaperlessVault) {
        let base = if s.is_configured() { s.url.trim_end_matches('/').to_string() } else { String::new() };
        if base == self.base && (base.is_empty() || self.fetcher.is_some()) {
            return;
        }
        self.shared.follow(&base);
        self.jobs.clear();
        self.fetcher = (!base.is_empty()).then(|| {
            let for_token = base.clone();
            server_fetcher(base.clone(), move || crate::secrets::paperless_secret(&for_token))
        });
        self.base = base;
    }

    /// Tests: a server answered by `fetcher` for `base`.
    #[cfg(all(test, unix))]
    pub(crate) fn set_fetcher(&mut self, base: &str, fetcher: Fetcher) {
        self.shared.follow(base);
        self.jobs.clear();
        self.base = base.to_string();
        self.fetcher = Some(fetcher);
    }

    /// Every frame: start the reads the views asked for and take in the ones that have ended (DMS-059). Without a server the
    /// asks end as failed ones at once, and nothing is requested.
    pub(crate) fn pump(&mut self, busy: &Busy, ctx: &egui::Context) {
        let now = Instant::now();
        for id in self.shared.take_queue() {
            let Some(fetch) = self.fetcher.clone() else {
                self.shared.settle(id, Peek::Failed, now);
                continue;
            };
            let c = ctx.clone();
            match busy.spawn_quiet(PAPERLESS_PREVIEW.with(&id.to_string()), "Reading a Paperless document for its preview…", move || fetch(id), move || c.request_repaint()) {
                Some(job) => self.jobs.push((id, job)),
                None => self.shared.settle(id, Peek::Failed, now),
            }
        }
        let mut waiting = Vec::new();
        for (id, job) in std::mem::take(&mut self.jobs) {
            match job.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => waiting.push((id, job)),
                Ok(Ok(Ok(p))) => self.shared.settle(id, Peek::Ready(p), now),
                Err(_) | Ok(Ok(Err(_))) | Ok(Err(_)) => self.shared.settle(id, Peek::Failed, now),
            }
        }
        if !waiting.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.jobs = waiting;
    }

    /// A read is running (a settling test waits for it, `busy_jobs`).
    #[cfg(test)]
    pub(crate) fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }
}

// ---------------------------------------------------------------------------------------------
// What the views ask through the egui context

fn known_id() -> egui::Id {
    egui::Id::unique("dms-links-known")
}

fn shared_id() -> egui::Id {
    egui::Id::unique("dms-links-shared")
}

/// The window says what recognises a link and where the previews are kept (every frame, before the views are drawn).
pub(crate) fn publish(ctx: &egui::Context, rec: Option<Recogniser>, shared: &Shared) {
    ctx.data_mut(|d| {
        d.insert_temp(known_id(), rec);
        d.insert_temp(shared_id(), shared.clone());
    });
}

/// The document a link names, when the vault has a Paperless server and the address is its (DMS-057, DMS-061).
pub(crate) fn recognise_in(ctx: &egui::Context, url: &str) -> Option<Doc> {
    ctx.data(|d| d.get_temp::<Option<Recogniser>>(known_id()).flatten()).and_then(|r| r.recognise(url))
}

/// The preview of a recognised link for its tooltip (DMS-059): asks for the read the first time.
pub(crate) fn peek_in(ctx: &egui::Context, doc: &Doc) -> Peek {
    match ctx.data(|d| d.get_temp::<Shared>(shared_id())) {
        Some(shared) => {
            let peek = shared.want(doc.id, Instant::now());
            if peek == Peek::Loading {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
            peek
        }
        None => Peek::Failed,
    }
}

/// The lines of a preview in a tooltip: the document's title, its date, correspondent and type, and its tags; while it is read a
/// muted line; when the read failed the link's own text, and no error (DMS-059).
pub(crate) fn preview_ui(ui: &mut Ui, peek: &Peek, label: &str) {
    match peek {
        Peek::Loading => {
            ui.label(RichText::new("Reading the document from Paperless…").color(crate::theme::palette().muted));
        }
        Peek::Failed => {
            ui.label(RichText::new(label).strong());
        }
        Peek::Ready(p) => {
            ui.label(RichText::new(if p.title.is_empty() { label } else { p.title.as_str() }).strong());
            let detail = p.detail();
            if !detail.is_empty() {
                ui.label(RichText::new(detail).color(crate::theme::palette().text));
            }
            if !p.tags.is_empty() {
                ui.label(RichText::new(p.tags.join(" · ")).color(crate::theme::palette().muted));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The context menu of a link (DMS-058)

/// What an item of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Open,
    Download,
    CopyAddress,
}

/// An item that was chosen, with the link and the note it is in.
#[derive(Clone, Debug)]
pub(crate) struct Pick {
    pub(crate) choice: Choice,
    pub(crate) rel: PathBuf,
    pub(crate) url: String,
}

pub(crate) const OPEN: &str = "Open in your browser";
pub(crate) const DOWNLOAD: &str = "Download the PDF into the vault";
pub(crate) const COPY_ADDRESS: &str = "Copy address";

#[derive(Clone)]
struct Open {
    pos: Pos2,
    rel: PathBuf,
    url: String,
    /// the pass it was opened in: the click that opened it does not close it
    pass: u64,
    /// when the menu key opened it
    keys: Option<crate::clickable::menu_key::Keys>,
}

fn menu_id() -> egui::Id {
    egui::Id::unique("dms-link-menu")
}

/// Open the menu at `pos` on the recognised link `url` of the note `rel` (a right click in the editor or the reading view).
pub(crate) fn open_menu(ctx: &egui::Context, pos: Pos2, rel: &Path, url: &str) {
    let pass = ctx.cumulative_pass_nr();
    // a click that stands for a key: the menu has the keyboard (TXT-013)
    let keys = crate::clickable::menu_key::by_key(ctx).then(|| crate::clickable::menu_key::Keys::new(ctx));
    ctx.data_mut(|d| d.insert_temp(menu_id(), Some(Open { pos, rel: rel.to_path_buf(), url: url.to_string(), pass, keys })));
    ctx.request_repaint();
}

/// [`open_menu`] for the menu key: the first entry gets the keyboard (UX-003).
pub(crate) fn open_menu_by_key(ctx: &egui::Context, pos: Pos2, rel: &Path, url: &str) {
    let keys = crate::clickable::menu_key::Keys::new(ctx);
    open_menu(ctx, pos, rel, url);
    ctx.data_mut(|d| {
        if let Some(open) = d.get_temp_mut_or_default::<Option<Open>>(menu_id()) {
            open.keys = Some(keys);
        }
    });
}

/// Whether the menu is open.
#[cfg(all(test, unix))]
pub(crate) fn menu_is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Option<Open>>(menu_id()).flatten().is_some())
}

fn close_menu(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(menu_id(), None::<Open>));
}

/// Draw the menu if it is open; the item that was chosen closes it and is returned. A click elsewhere or Escape closes it.
pub(crate) fn show_menu(ctx: &egui::Context) -> Option<Pick> {
    let open = ctx.data(|d| d.get_temp::<Option<Open>>(menu_id()).flatten())?;
    let (mut choice, mut chose_text) = (None, false);
    let mut keys = open.keys;
    let area = egui::Area::new(menu_id().with("area")).order(egui::Order::Foreground).fixed_pos(open.pos).constrain(true).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_min_width(180.0);
            ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                let first = ui.button(OPEN).on_hover_text(&open.url);
                if let Some(k) = &mut keys {
                    k.give(ui, &first);
                }
                if first.clicked() {
                    choice = Some(Choice::Open);
                }
                if ui.button(DOWNLOAD).on_hover_text("Saves the archived PDF in the media folder; the link stays beside the file").clicked() {
                    choice = Some(Choice::Download);
                }
                if ui.button(COPY_ADDRESS).clicked() {
                    choice = Some(Choice::CopyAddress);
                }
                chose_text = crate::text_select::more_entries(ui) | crate::editor::menu::popup::more_entries(ui);
            });
        });
    });
    let pressed_outside = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()).is_some_and(|p| !area.response.rect.contains(p) && !crate::editor::menu::popup::on_popup(ctx, p));
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if choice.is_some() || chose_text || escape || (pressed_outside && ctx.cumulative_pass_nr() != open.pass) {
        close_menu(ctx);
        if let Some(k) = keys {
            k.give_back(ctx);
        }
    } else {
        ctx.data_mut(|d| d.insert_temp(menu_id(), Some(Open { keys, ..open.clone() })));
    }
    choice.map(|choice| Pick { choice, rel: open.rel, url: open.url })
}

#[cfg(all(test, unix))]
#[path = "links_tests.rs"]
mod tests;
