//! The sync of one account into one vault (ADR-0054 §3, EXT-105): the seed, the incremental run by the range query, one
//! proposal per ticket, never a deletion (ZAM-036). It is a function of a host (EXT-106), the account's settings and the
//! add-on's own state file, so the tests run it against the fake host; the schedule, the device check and the one-run-at-a-time
//! rule are the host's (EXT-105), the merge and the writing of a note too (EXT-097).
//!
//! The add-on never reads a note. What it knows of one is what `vault/list` says: its identity keys, `zammad-updated-at`,
//! `zammad-queries` and `zammad-anonymized` (EXT-102), and that is enough to leave a ticket alone that is as the note has it (ZAM-034).
//!
//! What it leaves for later phases: the marks of a ticket that vanished or was merged (ZAM-042, ZAM-043), the refresh of the
//! known open tickets (ZAM-041) and the people's notes (ZAM-061 to ZAM-067). A ticket that the by-id call finds gone while it
//! is being proposed is counted as `vanished` and its note is not touched.

use crate::account::{failure_text, AccountConfig};
use crate::attachments;
use crate::client::{Client, Error, Ticket};
use crate::clock::{months_before, now, parse_iso_utc, Zone};
use crate::host::{notify, request, Host};
use crate::note::{self, ArticleIn, PersonName, TicketIn};
use crate::query::{self, Hit};
use crate::retention::scan_people;
use crate::state::{people_path, retired_path, AccountState, PeopleStore, QueryState, Retired};
use serde_json::Value;
use shale_source_protocol::{methods, KeyValue, ListedNote, TaskProgress, VaultList, VaultListed, VaultPropose, VaultProposed};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

/// Tickets asked for per page of a search.
const PER_PAGE: usize = 100;
/// The state is written after this many tickets, so a stop loses little.
const SAVE_EVERY: usize = 25;
/// How many of the errors of a run the result keeps.
const KEEP_ERRORS: usize = 5;
/// More pages of `vault/list` than this end the list (a guard against a host that never stops).
const MAX_LIST_PAGES: usize = 10_000;

/// What a run did (ZAM-035). Nothing in it is a ticket's title or a name (ZAM-009).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunResult {
    /// tickets the host had no note for
    pub new: u32,
    /// tickets proposed that the host had a note for
    pub changed: u32,
    /// tickets as the note has them: not fetched again
    pub unchanged: u32,
    pub failed: u32,
    /// files the run listed for the host to fetch
    pub files: u32,
    /// attachments over the cap, linked back to Zammad
    pub too_big: u32,
    /// repeated signature logos the host left out
    pub logos: u32,
    /// tickets that were gone when they were asked for (a later phase marks them)
    pub vanished: u32,
    /// tickets left alone: older than the horizon, retired or anonymized (ZAM-049)
    pub skipped: u32,
    /// conflict copies of notes the person had edited (ZAM-039)
    pub conflicts: u32,
    /// what the token could not read: "users", "tags" (ZAM-008)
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

    /// Something went wrong that the person should be told once (ZAM-035).
    pub fn failed_run(&self) -> bool {
        self.stopped.is_some() || self.failed > 0 || !self.errors.is_empty()
    }
}

/// What a run needs.
pub struct Run<'a> {
    /// the account's id, as the host names it in every request
    pub account: &'a str,
    pub settings: &'a AccountConfig,
    /// where this device keeps the state of the account in this vault (`state::path_of`)
    pub state_path: &'a Path,
    pub zone: &'a Zone,
    /// the person said yes to a seed over the limit
    pub confirmed: bool,
    /// the time of the run, seconds since 1970 (the horizon of ZAM-049 counts back from it)
    pub now: i64,
}

/// What `vault/list` knows of the note of a ticket.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    pub updated_at: String,
    pub queries: Vec<String>,
    /// an anonymized note: the sync never rewrites it (ZAM-048)
    pub anonymized: bool,
}

fn text_of(v: &KeyValue) -> String {
    match v {
        KeyValue::Text(s) | KeyValue::Quoted(s) => s.clone(),
        KeyValue::Number(n) => n.to_string(),
        KeyValue::Bool(b) => b.to_string(),
        KeyValue::List(l) => l.join(", "),
        KeyValue::Link(_) | KeyValue::Links(_) | KeyValue::Unknown => String::new(),
    }
}

/// The identity and the list keys of a listed note: its ticket id and what the sync needs to know of it.
pub fn known_of(note: &ListedNote) -> Option<(u64, Known)> {
    let get = |k: &str| note.keys.iter().find(|n| n.key == k).map(|n| &n.value);
    let id = get("zammad-id").and_then(|v| text_of(v).trim().parse::<u64>().ok())?;
    let queries = match get("zammad-queries") {
        Some(KeyValue::List(l)) => l.clone(),
        Some(v) => vec![text_of(v)],
        None => vec![],
    };
    Some((id, Known { updated_at: get("zammad-updated-at").map(text_of).unwrap_or_default(), queries, anonymized: get("zammad-anonymized").is_some_and(|v| !v.is_empty()) }))
}

/// Every note of the account as `vault/list` answers, page after page (EXT-102): what the host holds of the account's tickets.
pub fn list_notes(host: &mut dyn Host, account: &str) -> Result<Vec<ListedNote>, String> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_LIST_PAGES {
        let page: VaultListed = request(host, methods::VAULT_LIST, &VaultList { account: account.to_string(), family: None, cursor: cursor.clone() }).map_err(|e| e.message)?;
        out.extend(page.notes);
        match page.next {
            Some(next) if cursor.as_deref() != Some(next.as_str()) => cursor = Some(next),
            _ => break,
        }
    }
    Ok(out)
}

/// The name of a person from the user record, as far as the token could read it.
fn person(v: &Value) -> Option<String> {
    let text = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
    let name = [text("firstname"), text("lastname")].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
    [name, text("name"), text("login")].into_iter().find(|n| !n.is_empty())
}

/// What is known of the people of a run: a user is asked for once.
#[derive(Default)]
pub struct People {
    names: HashMap<u64, Option<String>>,
}

impl People {
    /// The name of a user: `Some(None)` for no user (the system user, an id that is not set), `None` when the token may not
    /// read users (the note keeps the name it has).
    pub fn name(&mut self, client: &Client, host: &mut dyn Host, id: Option<u64>, lacked: &mut Vec<String>) -> Result<PersonName, Error> {
        let Some(id) = id.filter(|id| *id > 1) else { return Ok(Some(None)) };
        if let Some(n) = self.names.get(&id) {
            return Ok(Some(n.clone()));
        }
        match client.user(host, id) {
            Ok(v) => {
                let n = person(&v);
                self.names.insert(id, n.clone());
                Ok(Some(n))
            }
            Err(Error::Status { code: 403 | 404, .. }) => {
                if !lacked.iter().any(|l| l == "users") {
                    lacked.push("users".into());
                }
                Ok(None)
            }
            Err(e) => Err(e),
        }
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
    client: &'a Client,
    people: People,
    /// what is kept of the people of each ticket, for the retention (ZAM-048)
    store: PeopleStore,
}

impl Ctx<'_> {
    /// Propose the note of one ticket (a new one, or the update of its note: the host decides which).
    fn ticket(&mut self, host: &mut dyn Host, hit: &Hit, known: Option<&Known>, result: &mut RunResult) -> Result<Outcome, Error> {
        let t = &hit.ticket;
        if known.is_some_and(|k| k.anonymized) {
            return Ok(Outcome::Skipped);
        }
        // the ticket is as the note has it (ZAM-034): only the queries that found it may be new
        let same = known.is_some_and(|k| !t.updated_at.is_empty() && k.updated_at == t.updated_at);
        let new_queries = hit.queries.iter().any(|q| !known.is_some_and(|k| k.queries.contains(q)));
        if same && !new_queries {
            return Ok(Outcome::Unchanged);
        }
        let settings = self.run.settings;
        let base = self.client.base().to_string();
        let url = note::ticket_url(&base, t.id);
        let mut input = TicketIn { account: self.run.account, base_url: &base, ticket: t, tags: None, queries: &hit.queries, extra: &settings.extra_fields, owner: None, customer: None, articles: None, zone: self.run.zone };
        let tags: Option<Vec<String>>;
        let articles: Vec<ArticleIn>;
        // (when only the list of queries changes, the articles, the tags and the names stay as they are: the keys are left out)
        if !same {
            let list = match self.client.articles(host, t.id) {
                Ok(l) => l,
                Err(Error::Removed) => return Ok(Outcome::Vanished),
                Err(e) => return Err(e),
            };
            tags = match self.client.tags(host, t.id) {
                Ok(v) => Some(v),
                Err(Error::Status { code: 403, .. }) => {
                    result.lack("tags");
                    None
                }
                Err(Error::Status { code: 404, .. } | Error::Removed) => return Ok(Outcome::Vanished),
                Err(e) => return Err(e),
            };
            input.owner = self.people.name(self.client, host, id_of(t, "owner_id"), &mut result.lacked)?;
            input.customer = self.people.name(self.client, host, id_of(t, "customer_id"), &mut result.lacked)?;
            // what the retention will need to anonymize this ticket without asking Zammad again (ZAM-048)
            let key = t.id.to_string();
            let known = scan_people(t, &list, &input.owner, &input.customer, self.store.tickets.get(&key));
            self.store.tickets.insert(key, known);
            let mut built = Vec::new();
            for a in list {
                let files = attachments::files(self.client, t.id, &a, settings.max_file_bytes(), &url);
                result.files += files.files.len() as u32;
                result.too_big += files.too_big.len() as u32;
                built.push(ArticleIn { article: a, files });
            }
            articles = built;
            input.tags = tags.as_deref();
            input.articles = Some(&articles);
        }
        for part in note::parts(note::proposal(&input)) {
            let params = VaultPropose { account: self.run.account.to_string(), id: t.id.to_string(), title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(part), family: None };
            let answer: VaultProposed = request(host, methods::VAULT_PROPOSE, &params).map_err(|e| Error::Setup(format!("the host did not take the note: {}", e.message)))?;
            result.conflicts += answer.conflicts;
            result.logos += answer.files_skipped;
        }
        Ok(if known.is_some() { Outcome::Changed } else { Outcome::New })
    }
}

/// Run the sync of one account (ZAM-030 to ZAM-040). It never deletes anything (ZAM-036).
pub fn run(host: &mut dyn Host, run: &Run) -> RunResult {
    let mut result = RunResult::default();
    let settings = run.settings;
    let queries = match query::runnable(&settings.queries) {
        Ok(q) => q,
        Err(m) => {
            result.stopped = Some(m.to_string());
            return result;
        }
    };
    let client = match Client::new(run.account, &settings.url) {
        Ok(c) => c,
        Err(e) => {
            result.stopped = Some(failure_text(&e));
            return result;
        }
    };
    let mut state = AccountState::load(run.state_path);
    // a seed that would fetch many tickets asks first (ZAM-031)
    if !run.confirmed && settings.ask_above > 0 {
        let mut total = 0;
        for q in queries.iter().filter(|q| !state.queries.get(&q.name).is_some_and(|s| s.seeded)) {
            match client.count(host, &q.text) {
                Ok(n) => total += n,
                Err(e) => {
                    result.stopped = Some(format!("The query “{}” could not be counted: {e}", q.name));
                    return result;
                }
            }
        }
        if total > u64::from(settings.ask_above) {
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
        let text = if qs.seeded { query::since(&q.text, qs.last_ok - settings.margin_secs()) } else { q.text.clone() };
        match client.search_all(host, &text, PER_PAGE) {
            Ok(s) => {
                starts.insert(q.name.clone(), s.server_time.unwrap_or_else(now));
                let tickets = if qs.seeded { s.tickets } else { s.tickets.into_iter().filter(|t| t.id > qs.last_id).collect() };
                found.push((q.name.as_str(), tickets));
            }
            Err(e) => {
                failed_queries.insert(q.name.clone());
                result.failed += 1;
                result.error(format!("The query “{}” failed: {e}", q.name));
                if matches!(e, Error::Unauthorized | Error::Network(_)) {
                    result.stopped = Some(failure_text(&e));
                    return result;
                }
            }
        }
    }
    let mut hits = query::merge_hits(found);
    hits.sort_by_key(|h| h.ticket.id);
    // what the host holds of the account's notes: only needed when there is a ticket to look at
    let notes: HashMap<u64, Known> = if hits.is_empty() { HashMap::new() } else { list_notes(host, run.account).unwrap_or_default().iter().filter_map(known_of).collect() };
    let people_file = people_path(run.state_path);
    let mut ctx = Ctx { run, client: &client, people: People::default(), store: PeopleStore::load(&people_file) };
    let total = hits.len();
    let retired = Retired::load(&retired_path(run.state_path)).ids;
    let horizon = settings.horizon_months.map(|m| months_before(run.now, m));
    // a query whose seed or run had a failed ticket does not move its points on (ZAM-032)
    let mut frozen: BTreeSet<String> = failed_queries.clone();
    let mut cursors: HashMap<String, u64> = HashMap::new();
    let task = format!("sync-{}", run.account);
    for (i, hit) in hits.iter().enumerate() {
        progress(host, &task, i, total);
        if host.cancelled() {
            result.cancelled = true;
            break;
        }
        // a ticket older than the horizon, or one the retention deleted, is not fetched (ZAM-047, ZAM-049)
        let old = horizon.is_some_and(|h| parse_iso_utc(&hit.ticket.updated_at).is_some_and(|u| u < h));
        let outcome = if old || retired.contains(&hit.ticket.id) { Ok(Outcome::Skipped) } else { ctx.ticket(host, hit, notes.get(&hit.ticket.id), &mut result) };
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
                    result.stopped = Some(failure_text(&e));
                    break;
                }
            }
        }
        if (i + 1) % SAVE_EVERY == 0 {
            apply_cursors(&mut state, &cursors);
            if let Err(e) = state.save(run.state_path).and(ctx.store.save(&people_file)) {
                result.error(e);
            }
        }
    }
    if !result.cancelled {
        progress(host, &task, total, total);
    }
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
    if let Err(e) = state.save(run.state_path).and(ctx.store.save(&people_file)) {
        result.error(e);
    }
    result
}

/// The progress of the run, which the host lists as a busy job that the person can cancel (EXT-015).
fn progress(host: &mut dyn Host, key: &str, done: usize, total: usize) {
    notify(host, methods::PROGRESS, &TaskProgress { key: key.to_string(), label: "Syncing Zammad tickets".into(), step: Some(format!("{done} of {total}")), cancellable: true });
}

/// The cursor of a seed that has not ended: every ticket up to its id was proposed.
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
