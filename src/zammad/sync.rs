//! The sync of one account into one vault (ADR-0054 §3): the seed, the incremental run by the range
//! query, one note per ticket, never a deletion (ZAM-036). It is a function of a client, the
//! account's settings and a folder, so the tests run it against the pretend server and a temporary
//! vault; the background task, the schedule and the device check are `job.rs`.
//!
//! The people the tickets name get their notes in the contacts book while the tickets are written
//! (`people.rs`, ZAM-061, ZAM-062); at the end of a run they are matched with the own address book
//! (`matching.rs`, ZAM-063 to ZAM-065).
//!
//! What it leaves for later phases: the marks of a ticket that vanished or was merged (ZAM-042,
//! ZAM-043) and the refresh of the known open tickets (ZAM-041). A ticket that the by-id call finds gone while it is
//! being written is counted as `vanished` and its note is not touched.

use super::account::ZammadAccount;
use super::attachments::{self, Files};
use super::client::{Client, Error, Ticket};
use super::matching;
use super::note::{self, ArticleIn, Att, Existing, TicketIn};
use super::people::Book;
use super::query::{self, Hit};
use super::state::{AccountState, QueryState};
use crate::addons::layout::{self, Month};
use crate::addons::source_path;
use crate::busy::Cancel;
use crate::fsutil;
use crate::source_folders::Source;
use crate::vault_state::{BookKind, VaultSettings};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// Tickets asked for per page of a search.
const PER_PAGE: usize = 100;
/// The state is written after this many tickets, so a stop loses little.
const SAVE_EVERY: usize = 25;
/// How many of the errors of a run the result keeps (it is shown in the settings).
const KEEP_ERRORS: usize = 5;
/// The most the front matter is read of a note when the folder is indexed.
pub(super) const HEADER_BYTES: usize = 16_384;
/// How deep below the folder a note is looked for.
const MAX_DEPTH: usize = 8;
/// The part of the name of a conflict copy that says whose version it holds.
pub(super) const MY_EDIT: &str = " (my edit ";

/// What a run did (ZAM-035). Nothing in it is a ticket's title or a name (ZAM-009).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunResult {
    pub new: u32,
    pub changed: u32,
    pub unchanged: u32,
    pub failed: u32,
    /// attachments written
    pub files: u32,
    /// repeated signature logos left out
    pub logos: u32,
    /// attachments over the cap, linked back to Zammad
    pub too_big: u32,
    /// tickets that were gone when they were asked for (a later phase marks them)
    pub vanished: u32,
    /// tickets left alone: older than the horizon, retired or anonymized (ZAM-049)
    pub skipped: u32,
    /// conflict copies of notes the person had edited (ZAM-039)
    pub conflicts: u32,
    /// contact notes written: new ones and changed ones (ZAM-061, ZAM-062)
    pub contacts: u32,
    /// contact notes whose link to the own address book changed (ZAM-065)
    pub matched: u32,
    /// the contacts book is used and the vault's settings have no address book of kind `zammad`: the window adds it (ZAM-060)
    pub new_book: bool,
    /// what the token could not read: "users", "tags", "attachments" (ZAM-008)
    pub lacked: Vec<String>,
    /// the first errors, in words
    pub errors: Vec<String>,
    pub cancelled: bool,
    /// the run found no failure: the sync points moved on (ZAM-032)
    pub clean: bool,
    /// the seed would fetch this many tickets, more than the account allows without asking (ZAM-031)
    pub ask: Option<u64>,
    /// the run did not start or stop at once: why
    pub stopped: Option<String>,
}

impl RunResult {
    fn error(&mut self, e: impl Into<String>) {
        if self.errors.len() < KEEP_ERRORS {
            self.errors.push(e.into());
        }
    }

    fn lack(&mut self, what: &str) {
        if !self.lacked.iter().any(|l| l == what) {
            self.lacked.push(what.to_string());
        }
    }

    /// The result in one line for the settings (ZAM-035).
    pub fn line(&self) -> String {
        let mut parts = vec![format!("{} new", self.new), format!("{} changed", self.changed), format!("{} unchanged", self.unchanged)];
        if self.files > 0 {
            parts.push(format!("{} files", self.files));
        }
        if self.too_big > 0 {
            parts.push(format!("{} files too big", self.too_big));
        }
        if self.logos > 0 {
            parts.push(format!("{} repeated logos left out", self.logos));
        }
        if self.vanished > 0 {
            parts.push(format!("{} gone", self.vanished));
        }
        if self.skipped > 0 {
            parts.push(format!("{} skipped (older than the limit, or removed by the retention)", self.skipped));
        }
        if self.conflicts > 0 {
            parts.push(format!("{} conflict copies", self.conflicts));
        }
        if self.contacts > 0 {
            parts.push(format!("{} contacts written", self.contacts));
        }
        if self.matched > 0 {
            parts.push(format!("{} contacts matched with your address book", self.matched));
        }
        if self.failed > 0 {
            parts.push(format!("{} failed", self.failed));
        }
        let mut line = parts.join(", ");
        if !self.lacked.is_empty() {
            line.push_str(&format!(". The token could not read: {}", self.lacked.join(", ")));
        }
        line
    }

    /// Something went wrong that the person should be told once (ZAM-035).
    pub fn failed_run(&self) -> bool {
        self.stopped.is_some() || self.failed > 0 || !self.errors.is_empty()
    }
}

/// What a run needs.
pub(crate) struct Run<'a> {
    pub(crate) account: &'a ZammadAccount,
    pub(crate) client: &'a Client,
    pub(crate) root: &'a Path,
    /// the vault's settings: they name the addons folder, below which the account's folder lies (ADDON-002)
    pub(crate) settings: &'a VaultSettings,
    /// where this device keeps the state of the account in this vault
    pub(crate) state_path: &'a Path,
    /// the person said yes to a seed over the limit
    pub(crate) confirmed: bool,
    pub(crate) cancel: &'a Cancel,
    /// a ticket last updated before this time (seconds since 1970) is not fetched (ZAM-049); None: every ticket
    pub(crate) horizon: Option<i64>,
}

/// The notes below a folder, the folders of the files (`data/`) left out; the folders are read in name order.
pub(super) fn notes_below(dir: &Path, top: bool, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        // (a link to a folder is not followed: the walk stays inside the folder)
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        if meta.is_dir() {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if depth < MAX_DEPTH && !(top && name == attachments::DATA) {
                notes_below(&p, false, depth + 1, out);
            }
        } else if meta.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
            out.push(p);
        }
    }
}

/// The notes of an account in its folder and the folders below it (`<YYYY>/<MM>/`, or where the person
/// moved them), by ticket id: found by their front matter, so a note that the person renamed or moved
/// is still the note (ZAM-050).
fn index(dir: &Path, account: &str) -> HashMap<u64, PathBuf> {
    index_where(dir, |get| {
        if get("type").as_deref() != Some("zammad-ticket") || get("zammad-account").as_deref() != Some(account) {
            return None;
        }
        get("zammad-id").and_then(|v| v.parse().ok())
    })
}

/// The notes below a folder by the id that `id_of` reads from their front matter (it is given the first value of a
/// key), the first note in name order for an id; the copy of a note the person edited is not the note.
pub(super) fn index_where(dir: &Path, id_of: impl Fn(&dyn Fn(&str) -> Option<String>) -> Option<u64>) -> HashMap<u64, PathBuf> {
    let mut out = HashMap::new();
    let mut files = Vec::new();
    notes_below(dir, true, 0, &mut files);
    for p in files {
        // the copy of a note the person edited (ZAM-039) is not the note
        if p.file_name().is_some_and(|n| n.to_string_lossy().contains(MY_EDIT)) {
            continue;
        }
        let Ok(mut f) = crate::fsutil::open_read(&p) else { continue };
        let mut buf = Vec::new();
        if (&mut f).take(HEADER_BYTES as u64).read_to_end(&mut buf).is_err() {
            continue;
        }
        let text = String::from_utf8_lossy(&buf);
        let values = crate::markdown::front_matter_values(&text);
        let get = |k: &str| values.iter().find(|(key, _)| key == k).and_then(|(_, v)| v.first().cloned());
        if let Some(id) = id_of(&get) {
            out.entry(id).or_insert(p);
        }
    }
    out
}

/// The name of a person from the user record, as far as the token could read it.
fn person(v: &Value) -> Option<String> {
    let text = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
    let name = [text("firstname"), text("lastname")].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
    [name, text("name"), text("login")].into_iter().find(|n| !n.is_empty())
}

/// What is known of the people of a run: a user is asked for once, and a user the tickets name gets a note in the
/// contacts book (ZAM-061) when it is first read.
struct People {
    names: HashMap<u64, Option<String>>,
    /// the contacts book; None when its folder is refused (the names stay text)
    book: Option<Book>,
}

impl People {
    /// The name of a user: `Some(None)` for no user (the system user, an id that is not set), `None`
    /// when the token may not read users (the note keeps the name it has).
    fn name(&mut self, client: &Client, id: Option<u64>, result: &mut RunResult) -> Result<Option<Option<String>>, Error> {
        let Some(id) = id.filter(|id| *id > 1) else { return Ok(Some(None)) };
        if let Some(n) = self.names.get(&id) {
            return Ok(Some(n.clone()));
        }
        match client.user(id) {
            Ok(v) => {
                let n = person(&v);
                if let (Some(book), Some(name)) = (self.book.as_mut(), n.as_deref()) {
                    book.write(&v, name, &mut result.contacts)?;
                }
                self.names.insert(id, n.clone());
                Ok(Some(n))
            }
            Err(Error::Status { code: 403 | 404, .. }) => {
                result.lack("users");
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }
}

/// How many users a page of the search for changed users holds.
const USERS_PER_PAGE: usize = 100;
/// The pass that reads every known contact one by one (the fallback of `People::refresh`) runs at most this often.
const FULL_PASS_SECS: i64 = 86_400;

impl People {
    /// The contacts the run did not read for a ticket are brought up to date, so that a change in Zammad that moves
    /// no ticket's `updated_at` (a phone number, a department, a deactivation) reaches the note (ZAM-062). **Not one
    /// request per contact per run:** the users changed since the last pass (and `margin` seconds before it, for a
    /// clock that is off) are asked for by one search (`Client::users_since`). A server that refuses that search gets
    /// the pass over every known contact instead, at most once a day (`contacts_full`). A token that may not read users
    /// changes nothing; a user that is gone (404) keeps the note.
    fn refresh(&mut self, client: &Client, cancel: &Cancel, state: &mut AccountState, margin: i64, result: &mut RunResult) -> Result<(), Error> {
        let Some(book) = self.book.as_mut() else { return Ok(()) };
        let now = crate::time::now();
        if state.contacts_ok > 0 {
            match client.users_since(state.contacts_ok - margin, USERS_PER_PAGE) {
                Ok(list) => {
                    for v in list {
                        if cancel.is_cancelled() {
                            result.cancelled = true;
                            return Ok(());
                        }
                        let Some(id) = v["id"].as_u64().filter(|id| book.has(*id) && !self.names.contains_key(id)) else { continue };
                        if let Some(name) = person(&v) {
                            book.write(&v, &name, &mut result.contacts)?;
                        }
                        self.names.insert(id, person(&v));
                    }
                    state.contacts_ok = now;
                    return Ok(());
                }
                Err(Error::Status { code: 403, .. }) => {
                    result.lack("users");
                    return Ok(());
                }
                Err(e @ (Error::Unauthorized | Error::Network(_))) => return Err(e),
                // (the search does not take the range: the contacts one by one, below)
                Err(_) => {}
            }
        }
        if state.contacts_ok > 0 && state.contacts_full > 0 && now - state.contacts_full < FULL_PASS_SECS {
            return Ok(());
        }
        for id in book.ids().into_iter().filter(|id| !self.names.contains_key(id)) {
            if cancel.is_cancelled() {
                result.cancelled = true;
                return Ok(());
            }
            match client.user(id) {
                Ok(v) => {
                    if let Some(name) = person(&v) {
                        book.write(&v, &name, &mut result.contacts)?;
                    }
                }
                Err(Error::Status { code: 403, .. }) => {
                    result.lack("users");
                    return Ok(());
                }
                Err(Error::Status { code: 404, .. }) => {}
                Err(e) => return Err(e),
            }
        }
        (state.contacts_ok, state.contacts_full) = (now, now);
        Ok(())
    }
}

/// The value of an id field of a ticket (`owner_id`).
fn id_of(t: &Ticket, key: &str) -> Option<u64> {
    t.raw[key].as_u64()
}

/// What became of one ticket.
enum Outcome {
    New,
    Changed,
    Unchanged,
    Vanished,
    /// an anonymized note: the sync never rewrites it (ZAM-048)
    Skipped,
}

struct Ctx<'a> {
    run: &'a Run<'a>,
    folder: String,
    notes: HashMap<u64, PathBuf>,
    people: People,
    extra: Vec<String>,
}

impl Ctx<'_> {
    /// Write the note of one ticket (a new one, or the update of its note).
    fn ticket(&mut self, hit: &Hit, result: &mut RunResult) -> Result<Outcome, Error> {
        let t = &hit.ticket;
        let name = &self.run.account.name;
        let existing_path = self.notes.get(&t.id).cloned();
        let old_text = match &existing_path {
            Some(p) => Some(fsutil::read_to_string(p).map_err(|e| Error::Setup(format!("could not read {}: {e}", p.display())))?),
            None => None,
        };
        let existing = old_text.as_deref().and_then(Existing::parse);
        if existing.as_ref().is_some_and(|e| e.first(super::retention::ANONYMIZED).is_some()) {
            return Ok(Outcome::Skipped);
        }
        let known: Vec<String> = existing.as_ref().map(Existing::queries).unwrap_or_default();
        // the ticket is as the note has it (ZAM-034): only the queries that found it may be new
        let same = existing.as_ref().is_some_and(|e| !t.updated_at.is_empty() && e.updated_at() == t.updated_at);
        let new_queries = hit.queries.iter().any(|q| !known.contains(q));
        if same && !new_queries {
            return Ok(Outcome::Unchanged);
        }
        let base = self.run.account.base();
        let mut input = TicketIn { account: name, base_url: &base, ticket: t, tags: None, queries: &hit.queries, extra: &self.extra, owner: None, customer: None, links: None, articles: None };
        let tags: Option<Vec<String>>;
        let articles: Vec<ArticleIn>;
        let (mut owner, mut customer) = (None, None);
        let mut new_path: Option<PathBuf> = None;
        // (when only the list of queries changes, the articles, the tags and the names stay as they are)
        if !same {
            let list = match self.run.client.articles(t.id) {
                Ok(l) => l,
                Err(Error::Removed) => return Ok(Outcome::Vanished),
                Err(e) => return Err(e),
            };
            tags = match self.run.client.tags(t.id) {
                Ok(v) => Some(v),
                Err(Error::Status { code: 403, .. }) => {
                    result.lack("tags");
                    None
                }
                Err(Error::Status { code: 404, .. } | Error::Removed) => return Ok(Outcome::Vanished),
                Err(e) => return Err(e),
            };
            // the note's place comes first: its files folder is named like it (ADR-0058 §3)
            let month = Self::month(t);
            let place = match &existing_path {
                Some(p) => p.clone(),
                None => self.new_path(t, month, attachments::longest_file(&list)),
            };
            let note_name = place.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // the people of the articles that Zammad knows (the system user is 1, which `People::name` leaves out)
            let authors: Vec<u64> = list.iter().filter_map(|a| a.created_by_id).collect();
            let (files_dir, files_rel) = attachments::dir_of(self.run.root, &self.folder, month, &t.number, &note_name);
            let files = Files { client: self.run.client, root: self.run.root, dir: &files_rel, max_bytes: self.run.account.max_file_bytes() };
            let mut seen = attachments::logos_seen(&files_dir);
            new_path = Some(place);
            let mut built = Vec::new();
            for a in list {
                let atts: Vec<Att> = if existing.as_ref().is_some_and(|e| e.has_current(&a)) {
                    vec![]
                } else {
                    let f = files.article(t.id, &a, &mut seen)?;
                    result.files += f.files;
                    result.logos += f.logos;
                    result.too_big += f.too_big;
                    if f.lacked {
                        result.lack("attachments");
                    }
                    f.atts
                };
                built.push(ArticleIn { article: a, atts });
            }
            articles = built;
            owner = self.people.name(self.run.client, id_of(t, "owner_id"), result)?;
            customer = self.people.name(self.run.client, id_of(t, "customer_id"), result)?;
            for id in authors {
                self.people.name(self.run.client, Some(id), result)?;
            }
            input.links = self.people.book.as_ref().map(Book::links);
            input.tags = tags.as_deref();
            input.articles = Some(&articles);
        }
        // a name the token could not read (or that was not asked for) stays as the note has it
        input.owner = owner.take().unwrap_or_else(|| existing.as_ref().and_then(|e| e.first("owner")));
        input.customer = customer.take().unwrap_or_else(|| existing.as_ref().and_then(|e| e.first("customer")));
        let text = note::render(&input, existing.as_ref());
        if old_text.as_deref() == Some(text.as_str()) {
            return Ok(Outcome::Unchanged);
        }
        // (a ticket without a note is always fetched above, so its place is made there)
        let path = match (existing_path, new_path) {
            (Some(p), _) | (None, Some(p)) => p,
            (None, None) => self.new_path(t, Self::month(t), 0),
        };
        // the person changed what the sync owns: their version is kept as a copy (ZAM-039)
        if let (Some(old), Some(e)) = (&old_text, &existing) {
            if e.edited() {
                let copy = crate::gitsync::numbered_name(&path, &format!("my edit {}", crate::gitsync::stamp_now()), |p| p.exists());
                crate::vault::write_path(&self.run.root, &copy).map_err(|e| Error::Setup(format!("could not keep your version as {}: {e}", copy.display())))?;
                fsutil::create_new(&copy, old.as_bytes()).map_err(|e| Error::Setup(format!("could not keep your version as {}: {e}", copy.display())))?;
                result.conflicts += 1;
            }
        }
        // a link in the date folders below the account folder leads out of the vault: nothing is made or written behind it (SEC-047)
        if let Some(dir) = path.parent() {
            crate::vault::write_path(&self.run.root, dir).map_err(|e| Error::Setup(format!("could not make {}: {e}", dir.display())))?;
            std::fs::create_dir_all(dir).map_err(|e| Error::Setup(format!("could not make {}: {e}", dir.display())))?;
        }
        fsutil::write_atomic_in(&self.run.root, &path, text.as_bytes()).map_err(|e| Error::Setup(format!("could not write {}: {e}", path.display())))?;
        self.notes.insert(t.id, path);
        Ok(if old_text.is_some() { Outcome::Changed } else { Outcome::New })
    }

    /// The month of the ticket's creation, which dates its note and its files (ZAM-050, ADDON-010); a ticket
    /// without a readable creation time (Zammad always gives one) has no date of its own: the month it is first written in (`kept_month`).
    fn month(t: &Ticket) -> Month {
        note::month_of_created(t.raw["created_at"].as_str().unwrap_or("")).unwrap_or_else(|| layout::kept_month(None, crate::time::now()))
    }

    /// The path of the note of a ticket that has none: `<folder>/<YYYY>/<MM>/<number> <title>.md` of its creation
    /// month, a number added when the name is taken (ZAM-050, ADDON-013). On Windows only the title is shortened
    /// when the path of the note or of its longest file would pass 260 characters (ADDON-026); `longest_file` is
    /// the length of that file's name.
    fn new_path(&self, t: &Ticket, month: Month, longest_file: usize) -> PathBuf {
        let title = t.title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>();
        let number = fsutil::portable_name(&t.number, 40);
        let prefix = if number.trim().is_empty() { format!("ticket {} ", t.id) } else { format!("{number} ") };
        let title = fsutil::portable_name(title.trim(), fsutil::MADE_NAME_MAX.saturating_sub(3 + prefix.len()));
        let dir = Path::new(&self.folder);
        let notes = self.run.root.join(layout::notes_dir(dir, None, month).unwrap_or_else(|_| dir.to_path_buf()));
        let name = if title.trim().is_empty() { format!("{}.md", prefix.trim_end()) } else { layout::fit_name(layout::platform_limit(), &notes, &self.run.root.join(layout::data_dir(dir, month)), longest_file, &prefix, &title, ".md") };
        notes.join(layout::free_name(&notes, &name, false))
    }
}

/// Run the sync of one account (ZAM-030 to ZAM-040). It never deletes anything (ZAM-036).
pub(crate) fn run(run: &Run, mut progress: impl FnMut(usize, usize)) -> RunResult {
    let mut result = RunResult::default();
    let account = run.account;
    let queries = match query::runnable(&account.queries) {
        Ok(q) => q,
        Err(m) => {
            result.stopped = Some(m.to_string());
            return result;
        }
    };
    // the folder is below the addons folder and checked on every run, on the resolved path: a folder that escapes it
    // (a name with `..`, a link that leads out) stops the run, names the setting and writes nothing (ZAM-045, ADDON-006)
    let folder = match source_path(run.root, run.settings, Source::ZammadTickets, &account.folder) {
        Ok(p) => crate::vault::rel_to_string(p.as_path()),
        Err(e) => {
            result.stopped = Some(e.to_string());
            return result;
        }
    };
    let mut state = AccountState::load(run.state_path);
    // a seed that would fetch many tickets asks first (ZAM-031)
    if !run.confirmed && account.ask_above > 0 {
        let mut total = 0;
        for q in queries.iter().filter(|q| !state.queries.get(&q.name).is_some_and(|s| s.seeded)) {
            match run.client.count(&q.text) {
                Ok(n) => total += n,
                Err(e) => {
                    result.stopped = Some(format!("The query “{}” could not be counted: {e}", q.name));
                    return result;
                }
            }
        }
        if total > u64::from(account.ask_above) {
            result.ask = Some(total);
            return result;
        }
    }
    // the tickets of every query: a seed in full, from its cursor on; a later run what changed since the last good start
    let mut found: Vec<(&str, Vec<Ticket>)> = Vec::new();
    let mut starts: HashMap<String, i64> = HashMap::new();
    let mut failed_queries: BTreeSet<String> = BTreeSet::new();
    for q in &queries {
        let qs = state.queries.get(&q.name).cloned().unwrap_or_default();
        let text = if qs.seeded { query::since(&q.text, qs.last_ok - account.margin_secs()) } else { q.text.clone() };
        match run.client.search_all(&text, PER_PAGE) {
            Ok(s) => {
                starts.insert(q.name.clone(), s.server_time.unwrap_or_else(crate::time::now));
                let tickets = if qs.seeded { s.tickets } else { s.tickets.into_iter().filter(|t| t.id > qs.last_id).collect() };
                found.push((q.name.as_str(), tickets));
            }
            Err(e) => {
                failed_queries.insert(q.name.clone());
                result.failed += 1;
                result.error(format!("The query “{}” failed: {e}", q.name));
                if matches!(e, Error::Unauthorized | Error::Network(_)) {
                    result.stopped = Some(failed_text(&e));
                    return result;
                }
            }
        }
    }
    let mut hits = query::merge_hits(found);
    hits.sort_by_key(|h| h.ticket.id);
    let dir = run.root.join(&folder);
    // the contacts book is below the addons folder too and checked on every run: when it is refused the tickets are
    // still written, the people stay names, and the run says why (ZAM-060, ADDON-006)
    let (book_folder, book_missing) = contacts_folder(run.settings);
    let book = match source_path(run.root, run.settings, Source::ZammadContacts, &book_folder) {
        Ok(p) => Some(Book::open(run.root, &crate::vault::rel_to_string(p.as_path()), &account.name).with_user_id_field(&account.user_id_field)),
        Err(e) => {
            result.error(e.to_string());
            None
        }
    };
    let mut ctx = Ctx { run, folder: folder.clone(), notes: index(&dir, &account.name), people: People { names: HashMap::new(), book }, extra: account.extra_fields.clone() };
    let total = hits.len();
    let retired = super::retention::Retired::load(&super::retention::retired_path(run.state_path)).ids;
    // a query whose seed or run had a failed ticket does not move its points on (ZAM-032)
    let mut frozen: BTreeSet<String> = failed_queries.clone();
    let mut cursors: HashMap<String, u64> = HashMap::new();
    for (i, hit) in hits.iter().enumerate() {
        progress(i, total);
        if run.cancel.is_cancelled() {
            result.cancelled = true;
            break;
        }
        // a ticket older than the horizon, or one the retention deleted, is not fetched (ZAM-047, ZAM-049)
        let old = run.horizon.is_some_and(|h| crate::zammad::client::parse_iso_utc(&hit.ticket.updated_at).is_some_and(|u| u < h));
        let outcome = if old || retired.contains(&hit.ticket.id) { Ok(Outcome::Skipped) } else { ctx.ticket(hit, &mut result) };
        match outcome {
            Ok(o) => {
                match o {
                    Outcome::Skipped => result.skipped += 1,
                    Outcome::New => result.new += 1,
                    Outcome::Changed => result.changed += 1,
                    Outcome::Unchanged => result.unchanged += 1,
                    Outcome::Vanished => result.vanished += 1,
                }
                for q in &hit.queries {
                    if !frozen.contains(q) {
                        cursors.insert(q.clone(), hit.ticket.id);
                    }
                }
            }
            Err(e) => {
                result.failed += 1;
                result.error(format!("Ticket {}: {e}", hit.ticket.number));
                frozen.extend(hit.queries.iter().cloned());
                if matches!(e, Error::Unauthorized | Error::Network(_)) {
                    result.stopped = Some(failed_text(&e));
                    break;
                }
            }
        }
        if (i + 1) % SAVE_EVERY == 0 {
            apply_cursors(&mut state, &cursors);
            if let Err(e) = state.save(run.state_path) {
                result.error(e);
            }
        }
    }
    progress(total, total);
    if !result.cancelled && result.stopped.is_none() {
        if let Err(e) = ctx.people.refresh(run.client, run.cancel, &mut state, account.margin_secs(), &mut result) {
            result.error(format!("The contacts: {e}"));
            if matches!(e, Error::Unauthorized | Error::Network(_)) {
                result.stopped = Some(failed_text(&e));
            }
        }
    }
    // the contacts are matched with the own address book after every run that ended, also when no contact was written, because
    // an own note may have changed (ZAM-065); the own notes are only read (ZAM-067)
    if !result.cancelled && result.stopped.is_none() {
        if let Some(book) = ctx.people.book.as_ref() {
            match match_book(run.root, run.settings, account, book) {
                Ok(n) => result.matched += n,
                Err(e) => result.error(format!("The matching with your address book: {e}")),
            }
        }
    }
    result.new_book = book_missing && ctx.people.book.as_ref().is_some_and(Book::any);
    apply_cursors(&mut state, &cursors);
    // a query whose run reached its end without a failure moves its points on
    let ended = !result.cancelled && result.stopped.is_none();
    for q in &queries {
        if ended && !frozen.contains(&q.name) {
            if let Some(&start) = starts.get(&q.name) {
                state.queries.insert(q.name.clone(), QueryState { seeded: true, last_id: 0, last_ok: start });
            }
        }
    }
    result.clean = ended && frozen.is_empty();
    if let Err(e) = state.save(run.state_path) {
        result.error(e);
    }
    result
}

/// Match the contact notes of `book` with the own address book of the vault, as the account says (ZAM-065); how many notes changed.
fn match_book(root: &Path, settings: &VaultSettings, account: &ZammadAccount, book: &Book) -> Result<u32, Error> {
    let own = matching::read_own(root, &matching::own_folders(settings), &account.own_id_property);
    matching::run(&own, &book.paths())
}

/// The matching alone, without a sync: the window runs it when a note of the own address book changed (ZAM-065). Nothing is
/// asked of Zammad; a contacts folder that fails the check on use (ADDON-006) is an error.
pub(crate) fn rematch(root: &Path, settings: &VaultSettings, account: &ZammadAccount) -> Result<u32, Error> {
    let (folder, _) = contacts_folder(settings);
    let path = source_path(root, settings, Source::ZammadContacts, &folder).map_err(|e| Error::Setup(e.to_string()))?;
    let book = Book::open(root, &crate::vault::rel_to_string(path.as_path()), &account.name);
    match_book(root, settings, account, &book)
}

/// The folder setting of the contacts book (relative to the addons folder) and whether the vault has no book of kind
/// `zammad` yet, so that the default folder is used and the window adds the book (ZAM-060).
pub(super) fn contacts_folder(settings: &VaultSettings) -> (String, bool) {
    match settings.books().into_iter().find(|b| b.kind == BookKind::Zammad) {
        Some(b) => (b.folder.trim().trim_matches('/').to_string(), false),
        None => (crate::gitsync::ignore::ZAMMAD_CONTACTS.to_string(), true),
    }
}

fn failed_text(e: &Error) -> String {
    super::account::failure_text(e)
}

/// The cursor of a seed that has not ended: every ticket up to its id was written.
fn apply_cursors(state: &mut AccountState, cursors: &HashMap<String, u64>) {
    for (name, id) in cursors {
        let qs = state.queries.entry(name.clone()).or_default();
        if !qs.seeded {
            qs.last_id = qs.last_id.max(*id);
        }
    }
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
