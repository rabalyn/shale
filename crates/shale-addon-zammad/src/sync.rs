//! The sync of one account into one vault (ADR-0054 §3, EXT-105): the seed, the incremental run by the range query, one
//! proposal per ticket, never a deletion (ZAM-036). It is a function of a host (EXT-106), the account's settings and the
//! add-on's own state file, so the tests run it against the fake host; the schedule, the device check and the one-run-at-a-time
//! rule are the host's (EXT-105), the merge and the writing of a note too (EXT-097).
//!
//! The add-on never reads a note. What it knows of one is what `vault/list` says: its identity keys, `zammad-updated-at`,
//! `zammad-queries` and `zammad-anonymized` (EXT-102), and that is enough to leave a ticket alone that is as the note has it (ZAM-034).
//!
//! The people the tickets name get a contact note each (`people.rs`, ZAM-061), proposed when the person is first read in a run,
//! so before the ticket that names them and the host finds the link target in the same batch (EXT-112, EXT-113); at the end of a
//! run that went through, the contacts that no ticket read are brought up to date (`People::refresh`, ZAM-062). Without the
//! families (`Run::contacts`) no contact is written and the people are text.
//!
//! What it leaves for later phases: the marks of a ticket that vanished or was merged (ZAM-042, ZAM-043) and the refresh of the
//! known open tickets (ZAM-041). A ticket that the by-id call finds gone while it is being proposed is counted as `vanished` and
//! its note is not touched.

use crate::account::{failure_text, AccountConfig, MARGIN_SECS};
use crate::attachments;
use crate::client::{Client, Error, Ticket};
use crate::clock::{now, parse_iso_utc, Zone};
use crate::note::{self, ArticleIn, PersonName, TicketIn};
use crate::people::{person_name, Contacts, FAMILY};
use crate::query::{self, Hit, Query};
use crate::retention::scan_people;
use crate::state::{AccountState, PeopleStore, QueryState, Retired, Stored, TypeRun};
use crate::state_type::StateTypes;
use serde_json::Value;
use shale_addon_sdk::host::{notify, request, Host};
use shale_source_protocol::{methods, KeyValue, ListedNote, PendingProposal, TaskProgress, VaultList, VaultListed, VaultPropose, VaultProposed};
use std::collections::{BTreeSet, HashMap};

/// Tickets asked for per page of a search.
const PER_PAGE: usize = 100;
/// The state is written after this many tickets, so a stop loses little.
const SAVE_EVERY: usize = 25;
/// How many of the errors of a run the result keeps.
const KEEP_ERRORS: usize = 5;
/// More pages of `vault/list` than this end the list (a guard against a host that never stops).
const MAX_LIST_PAGES: usize = 10_000;
/// How many users a page of the search for changed users holds.
const USERS_PER_PAGE: usize = 100;
/// The pass that reads every known contact one by one (the fallback of `People::refresh`) runs at most this often.
const FULL_PASS_SECS: i64 = 86_400;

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
    /// contact notes proposed (the host writes those that changed, ZAM-061)
    pub contacts: u32,
    /// tickets that were gone when they were asked for (a later phase marks them)
    pub vanished: u32,
    /// tickets left alone: older than the age limit or the fetch window although the server delivered them, retired or anonymized (ZAM-124, ZAM-049)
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
    /// the vault's opaque id: Shale keeps the state of the account per vault (`state.rs`, EXT-103)
    pub vault: &'a str,
    pub zone: &'a Zone,
    /// the person said yes to a seed over the limit
    pub confirmed: bool,
    /// the person started the run by hand ("Sync now"): a full run for the state types that they said no to is asked again (ZAM-059)
    pub manual: bool,
    /// the time of the run, seconds since 1970 (the age limit of ZAM-124 and the horizon of ZAM-049 count back from it)
    pub now: i64,
    /// the host speaks the families and the retirement (`vault-families`, `vault-retire`, EXT-111, EXT-112): the people of the tickets
    /// get contact notes and the tickets link to them. Without it no contact is written and the people are text (ZAM-062).
    pub contacts: bool,
    /// the proposals the host accepted and has not written yet (feature `sync-pending`, EXT-289): these tickets and contacts are proposed again whatever the
    /// sync points say, also when the ticket is as the note has it, since a later part of the note may be the one that is missing. Empty when the host did
    /// not name any or did not negotiate the feature.
    pub pending: &'a [PendingProposal],
}

/// The ids of the tickets (the main family) and of the contacts (the family `contact`, by Zammad user id) of the pending proposals; an entry of another
/// family, or whose id is no number, is not one of ours.
fn pending_ids(pending: &[PendingProposal]) -> (BTreeSet<u64>, BTreeSet<u64>) {
    let (mut tickets, mut contacts) = (BTreeSet::new(), BTreeSet::new());
    for p in pending {
        let Ok(id) = p.id.trim().parse::<u64>() else { continue };
        match p.family.as_deref() {
            None => tickets.insert(id),
            Some(f) if f == FAMILY => contacts.insert(id),
            Some(_) => false,
        };
    }
    (tickets, contacts)
}

/// What `vault/list` knows of the note of a ticket.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    pub updated_at: String,
    pub queries: Vec<String>,
    /// an anonymized note: the sync never rewrites it (ZAM-048)
    pub anonymized: bool,
    /// the note's `zammad-state-type`, when it has one (ZAM-059)
    pub state_type: Option<String>,
}

pub(crate) fn text_of(v: &KeyValue) -> String {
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
    Some((
        id,
        Known {
            updated_at: get("zammad-updated-at").map(text_of).unwrap_or_default(),
            queries,
            anonymized: get("zammad-anonymized").is_some_and(|v| !v.is_empty()),
            state_type: get("zammad-state-type").map(text_of).filter(|t| !t.is_empty()),
        },
    ))
}

/// The Zammad user ids of the contact notes a `vault/list` of the family `contact` answered.
pub fn user_ids(notes: &[ListedNote]) -> BTreeSet<u64> {
    notes.iter().filter_map(|n| n.keys.iter().find(|k| k.key == "zammad-user-id")).filter_map(|k| text_of(&k.value).trim().parse().ok()).collect()
}

/// Every note of the account as `vault/list` answers, page after page (EXT-102): what the host holds of the account's tickets.
pub fn list_notes(host: &mut dyn Host, account: &str) -> Result<Vec<ListedNote>, String> {
    list_family(host, account, None)
}

/// The notes of one family of the account as `vault/list` answers (EXT-112); none: the main family, the tickets.
pub fn list_family(host: &mut dyn Host, account: &str, family: Option<&str>) -> Result<Vec<ListedNote>, String> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_LIST_PAGES {
        let page: VaultListed = request(host, methods::VAULT_LIST, &VaultList { account: account.to_string(), family: family.map(str::to_string), cursor: cursor.clone() }).map_err(|e| e.message)?;
        out.extend(page.notes);
        match page.next {
            Some(next) if cursor.as_deref() != Some(next.as_str()) => cursor = Some(next),
            _ => break,
        }
    }
    Ok(out)
}

/// What is known of the people of a run: a user is asked for once, and a user the tickets name gets a contact note, proposed when the
/// user is first read, so before the ticket that names the person (ZAM-061, EXT-112).
#[derive(Default)]
pub struct People<'a> {
    names: HashMap<u64, Option<String>>,
    /// the contacts; none when the host does not speak families, or in the retention, which writes none
    pub contacts: Option<Contacts<'a>>,
}

fn lack(lacked: &mut Vec<String>) {
    if !lacked.iter().any(|l| l == "users") {
        lacked.push("users".into());
    }
}

impl People<'_> {
    /// The name of a user: `Some(None)` for no user (the system user, an id that is not set), `None` when the token may not
    /// read users (the note keeps the name it has). A user that is read for the first time gets a contact when there are contacts.
    pub fn name(&mut self, client: &Client, host: &mut dyn Host, id: Option<u64>, lacked: &mut Vec<String>) -> Result<PersonName, Error> {
        let Some(id) = id.filter(|id| *id > 1) else { return Ok(Some(None)) };
        if let Some(n) = self.names.get(&id) {
            return Ok(Some(n.clone()));
        }
        match client.user(host, id) {
            Ok(v) => Ok(Some(self.read(host, id, &v)?)),
            Err(Error::Status { code: 403 | 404, .. }) => {
                lack(lacked);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// A user record as it was read: its name is kept and its contact proposed.
    fn read(&mut self, host: &mut dyn Host, id: u64, v: &Value) -> Result<Option<String>, Error> {
        let n = person_name(v);
        if let (Some(contacts), Some(name)) = (self.contacts.as_mut(), n.as_deref()) {
            contacts.write(host, v, name)?;
        }
        self.names.insert(id, n.clone());
        Ok(n)
    }

    /// The contacts the run did not read for a ticket are brought up to date, so that a change in Zammad that moves no ticket's
    /// `updated_at` (a phone number, a department, a deactivation) reaches the note (ZAM-062). **Not one request per contact per run:**
    /// the users changed since the last pass (and `margin` seconds before it, for a clock that is off) are asked for by one search
    /// (`Client::users_since`), and only those that have a contact note (`vault/list` of the family, once, and only when a user changed or the pass over every contact runs) get a proposal. A server that
    /// refuses that search gets the pass over every known contact instead, at most once a day (`contacts_full`); the first pass of a
    /// device is that one. A token that may not read users changes nothing; a user that is gone (404) keeps the note.
    fn refresh(&mut self, client: &Client, host: &mut dyn Host, run: &Run, state: &mut AccountState, result: &mut RunResult) -> Result<(), Error> {
        let (account, margin, now) = (run.account, MARGIN_SECS, run.now);
        if self.contacts.is_none() {
            return Ok(());
        }
        if state.contacts_ok > 0 {
            match client.users_since(host, state.contacts_ok - margin, USERS_PER_PAGE) {
                Ok(list) => {
                    // (the host's list of the contacts is read only when a user changed: a run that finds nothing scans no folder, #1077)
                    let known = if list.is_empty() {
                        BTreeSet::new()
                    } else {
                        // (a host that cannot list the contacts has nothing the run could bring up to date)
                        let Ok(listed) = list_family(host, account, Some(FAMILY)) else { return Ok(()) };
                        user_ids(&listed)
                    };
                    for v in list {
                        if host.cancelled() {
                            result.cancelled = true;
                            return Ok(());
                        }
                        let Some(id) = v["id"].as_u64().filter(|id| known.contains(id) && !self.names.contains_key(id)) else { continue };
                        self.read(host, id, &v)?;
                    }
                    state.contacts_ok = now;
                    return Ok(());
                }
                Err(Error::Status { code: 403, .. }) => {
                    lack(&mut result.lacked);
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
        let Ok(listed) = list_family(host, account, Some(FAMILY)) else { return Ok(()) };
        let todo: Vec<u64> = user_ids(&listed).into_iter().filter(|id| !self.names.contains_key(id)).collect();
        for id in todo {
            if host.cancelled() {
                result.cancelled = true;
                return Ok(());
            }
            match client.user(host, id) {
                Ok(v) => {
                    self.read(host, id, &v)?;
                }
                Err(Error::Status { code: 403, .. }) => {
                    lack(&mut result.lacked);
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
    client: &'a Client,
    people: People<'a>,
    /// what is kept of the people of each ticket, for the retention (ZAM-048)
    store: Stored<PeopleStore>,
    /// the types of the states, when the server's list could be read (ZAM-059)
    types: Option<StateTypes>,
    /// per query that repeats a complete one (ZAM-059): the time before which a ticket without a note is a note that was deleted; empty when
    /// the host could not list the notes, because then "no note" is not known
    keep_gone: HashMap<String, i64>,
    /// the full run of ZAM-059 is going: a note that lacks `zammad-state-type` is proposed although its ticket is as it was
    full: bool,
}

impl Ctx<'_> {
    /// Propose the note of one ticket (a new one, or the update of its note: the host decides which).
    ///
    /// `forced`: the host accepted a proposal of this ticket and did not write it (EXT-289): it is proposed in full again, also when the ticket is as the
    /// note has it. A ticket that no query found (`hit.queries` empty) keeps the queries its note has.
    fn ticket(&mut self, host: &mut dyn Host, hit: &Hit, known: Option<&Known>, forced: bool, result: &mut RunResult) -> Result<Outcome, Error> {
        let t = &hit.ticket;
        if known.is_some_and(|k| k.anonymized) {
            return Ok(Outcome::Skipped);
        }
        let queries: Vec<String> = if hit.queries.is_empty() { known.map(|k| k.queries.clone()).unwrap_or_default() } else { hit.queries.clone() };
        // the ticket is as the note has it (ZAM-034): only the queries that found it may be new, and in the full run of ZAM-059 a note
        // that lacks the type of its state (a ticket of a type that is not known gets none)
        let same = known.is_some_and(|k| !t.updated_at.is_empty() && k.updated_at == t.updated_at);
        let new_queries = queries.iter().any(|q| !known.is_some_and(|k| k.queries.contains(q)));
        // a ticket of queries that were complete, which has no note and is older than an incremental run would ask for: the person deleted the note
        if known.is_none() && !forced && !hit.queries.is_empty() {
            let updated = parse_iso_utc(&t.updated_at);
            if hit.queries.iter().all(|q| self.keep_gone.get(q).is_some_and(|floor| updated.is_some_and(|u| u < *floor))) {
                return Ok(Outcome::Skipped);
            }
        }
        let state_type = self.types.as_ref().and_then(|types| types.of(t));
        let lacks_type = self.full && state_type.is_some() && known.is_some_and(|k| k.state_type.is_none());
        if same && !new_queries && !lacks_type && !forced {
            return Ok(Outcome::Unchanged);
        }
        let settings = self.run.settings;
        let base = self.client.base().to_string();
        let url = note::ticket_url(&base, t.id);
        let mut input = TicketIn {
            account: self.run.account,
            base_url: &base,
            ticket: t,
            tags: None,
            queries: &queries,
            extra: &settings.extra_fields,
            owner: None,
            customer: None,
            state_type,
            owner_id: None,
            customer_id: None,
            links: None,
            articles: None,
            zone: self.run.zone,
        };
        let tags: Option<Vec<String>>;
        let articles: Vec<ArticleIn>;
        // (when only the list of queries changes, the articles, the tags and the names stay as they are: the keys are left out)
        if !same || forced {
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
            // the people are read before the ticket is proposed: each gets a contact note, so the host finds the link target (EXT-112)
            (input.owner_id, input.customer_id) = (id_of(t, "owner_id"), id_of(t, "customer_id"));
            input.owner = self.people.name(self.client, host, input.owner_id, &mut result.lacked)?;
            input.customer = self.people.name(self.client, host, input.customer_id, &mut result.lacked)?;
            // the authors of the articles that Zammad knows (the system user is 1, which `People::name` leaves out)
            for id in list.iter().filter_map(|a| a.created_by_id) {
                self.people.name(self.client, host, Some(id), &mut result.lacked)?;
            }
            // what the retention will need to anonymize this ticket without asking Zammad again (ZAM-048)
            let mut kept = scan_people(t, &list, &input.owner, &input.customer, self.store.value.tickets.get(&t.id.to_string()));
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
            input.links = self.people.contacts.as_ref().map(|c| &c.links);
            kept.users = Some(note::users_named(&input));
            self.store.value.tickets.insert(t.id.to_string(), kept);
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

/// The documents a run reads before it does anything: one that is damaged stops the run and is not read as empty (#1394, EXT-488).
struct Kept {
    state: Stored<AccountState>,
    people: Stored<PeopleStore>,
    retired: BTreeSet<u64>,
}

fn kept_of(host: &mut dyn Host, run: &Run) -> Result<Kept, String> {
    let state = Stored::load(host, run.account, run.vault)?;
    let people = Stored::load(host, run.account, run.vault)?;
    let retired: Stored<Retired> = Stored::load(host, run.account, run.vault)?;
    Ok(Kept { state, people, retired: retired.value.ids })
}

/// The people of the tickets first, then the points: a stop between the two writes makes the next run fetch the tickets again
/// instead of going on without their people.
fn save_points(host: &mut dyn Host, people: &mut Stored<PeopleStore>, stored: &mut Stored<AccountState>, state: &AccountState) -> Result<(), String> {
    people.save(host)?;
    stored.value = state.clone();
    stored.save(host)
}

/// A seed that would fetch many tickets asks first (ZAM-031): whether the run ends here, with the question or with why the tickets could not be counted.
fn asks_first(host: &mut dyn Host, client: &Client, queries: &[&Query], state: &AccountState, begun: bool, run: &Run, result: &mut RunResult) -> bool {
    let settings = run.settings;
    let cutoff = settings.cutoff(run.now);
    if !run.confirmed && settings.ask_above > 0 {
        let mut total = 0;
        // (a full run that goes on is not counted, whether or not the list can be read now: a `repeat` flag is only saved after its question was answered or not needed)
        for q in queries.iter().filter(|q| !state.queries.get(&q.name).is_some_and(|s| s.seeded || (!begun && s.repeat))) {
            match client.count(host, &query::limited(&q.text, cutoff)) {
                Ok(n) => total += n,
                Err(e) => {
                    result.stopped = Some(format!("The query “{}” could not be counted: {e}", q.name));
                    return true;
                }
            }
        }
        if total > u64::from(settings.ask_above) {
            result.ask = Some(total);
            return true;
        }
    }
    false
}

/// The question of the full run (ZAM-059) is put once: the next run that is not confirmed leaves the notes as they are. Only that it was
/// asked is saved, nothing of what this run changed in the state; a state that cannot be saved asks again.
fn remember_the_question(host: &mut dyn Host, stored: &mut Stored<AccountState>, begun: bool, result: &RunResult) {
    if begun && result.ask.is_some() {
        stored.value.state_types = TypeRun::Asked;
        let _ = stored.save(host);
    }
}

/// Adds the tickets whose proposals the host accepted and did not write (EXT-289) to `hits`: they are proposed again whatever the sync points say, and one
/// that no query found now is asked for by its id. A ticket that is gone (404) is not proposed again, and the host drops it after a clean run. `false`: the
/// run stops here.
fn fetch_pending_tickets(host: &mut dyn Host, client: &Client, forced: &BTreeSet<u64>, hits: &mut Vec<Hit>, result: &mut RunResult) -> bool {
    let missing: Vec<u64> = forced.iter().filter(|id| !hits.iter().any(|h| h.ticket.id == **id)).copied().collect();
    for id in missing {
        if host.cancelled() {
            result.cancelled = true;
            break;
        }
        match client.ticket(host, id) {
            Ok(ticket) => hits.push(Hit { ticket, queries: Vec::new() }),
            Err(Error::Removed) => {}
            Err(e) => {
                result.failed += 1;
                result.error(format!("Ticket {id}, which the vault had not written yet: {e}"));
                if matches!(e, Error::Unauthorized | Error::Network(_)) {
                    result.stopped = Some(failure_text(&e));
                    return false;
                }
            }
        }
    }
    true
}

/// Proposes the contacts again whose proposals the host accepted and did not write, before the tickets that name them (EXT-112); a user that is gone or that
/// the token may not read is not proposed again. `false`: the run stops here.
fn propose_pending_contacts(host: &mut dyn Host, client: &Client, people: &mut People, ids: BTreeSet<u64>, result: &mut RunResult) -> bool {
    if people.contacts.is_none() {
        return true;
    }
    for id in ids {
        if host.cancelled() {
            result.cancelled = true;
            break;
        }
        match client.user(host, id) {
            Ok(v) => {
                if let Err(e) = people.read(host, id, &v) {
                    result.failed += 1;
                    result.error(format!("The contact {id}, which the vault had not written yet: {e}"));
                    if matches!(e, Error::Unauthorized | Error::Network(_)) {
                        result.stopped = Some(failure_text(&e));
                        return false;
                    }
                }
            }
            Err(Error::Status { code: 403, .. }) => lack(&mut result.lacked),
            Err(Error::Status { code: 404, .. }) => {}
            Err(e) => {
                result.failed += 1;
                result.error(format!("The contact {id}, which the vault had not written yet: {e}"));
                if matches!(e, Error::Unauthorized | Error::Network(_)) {
                    result.stopped = Some(failure_text(&e));
                    return false;
                }
            }
        }
    }
    true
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
    let mut kept = match kept_of(host, run) {
        Ok(k) => k,
        Err(why) => {
            result.stopped = Some(why);
            return result;
        }
    };
    let mut state = kept.state.value.clone();
    // the oldest ticket this run wants (the age limit, the fetch window: the narrower wins, ZAM-124, ZAM-049), and how far back the
    // state of each query reaches: a query whose text changed, or that now reaches back further, is a seed again (ZAM-125)
    let cutoff = settings.cutoff(run.now);
    for q in &queries {
        align(state.queries.entry(q.name.clone()).or_default(), q.text.trim(), cutoff.unwrap_or(0));
    }
    // the type of each state (ZAM-059): read once; a list that cannot be read goes on without the key
    let types = StateTypes::read(&client, host);
    let begun = begin_full_run(&mut state, &queries, types.is_some(), run);
    if asks_first(host, &client, &queries, &state, begun, run, &mut result) {
        remember_the_question(host, &mut kept.state, begun, &result);
        return result;
    }
    let Some(Found { found, starts, reached, failed: failed_queries }) = search_queries(host, &client, &queries, &mut state, cutoff, &mut result) else { return result };
    let mut hits = query::merge_hits(found);
    let (forced, forced_contacts) = pending_ids(run.pending);
    if !fetch_pending_tickets(host, &client, &forced, &mut hits, &mut result) {
        return result;
    }
    hits.sort_by_key(|h| h.ticket.id);
    // what the host holds of the account's notes: only needed when there is a ticket to look at
    let listed = if hits.is_empty() { Ok(Vec::new()) } else { list_notes(host, run.account) };
    let list_failed = listed.is_err();
    let notes: HashMap<u64, Known> = listed.unwrap_or_default().iter().filter_map(known_of).collect();
    // the queries that repeat a complete one skip the tickets that have no note and are older than an incremental run would have asked for
    let keep_gone: HashMap<String, i64> = if list_failed { HashMap::new() } else { queries.iter().filter_map(|q| state.queries.get(&q.name).filter(|s| s.repeat && !s.seeded).map(|s| (q.name.clone(), s.last_ok - MARGIN_SECS))).collect() };
    let people = People { contacts: run.contacts.then(|| Contacts::new(run.account, &settings.user_id_field, run.zone, run.now)), ..People::default() };
    let full = types.is_some() && state.state_types == TypeRun::Running;
    let mut ctx = Ctx { run, client: &client, people, store: kept.people, types, keep_gone, full };
    if !propose_pending_contacts(host, &client, &mut ctx.people, forced_contacts, &mut result) {
        return result;
    }
    let total = hits.len();
    let mut unsaved = false;
    let retired = kept.retired;
    // a query whose seed or run had a failed ticket does not move its points on (ZAM-032)
    let mut frozen: BTreeSet<String> = failed_queries.clone();
    let mut cursors: HashMap<String, u64> = HashMap::new();
    let task = shale_source_protocol::sync_task_key(run.account);
    for (i, hit) in hits.iter().enumerate() {
        progress(host, &task, i, total);
        if host.cancelled() {
            result.cancelled = true;
            break;
        }
        // a ticket the retention deleted, or one older than the age limit and the fetch window, is not fetched and its note is left alone: the
        // search asks for the range (ZAM-124, ZAM-049), but a server without an index may not apply it (ZAM-019, ZAM-047)
        let is_forced = forced.contains(&hit.ticket.id);
        // (a ticket whose proposal the host did not write is proposed whatever its age, which was no reason to leave it out when it was accepted)
        let old = !is_forced && cutoff.is_some_and(|c| parse_iso_utc(&hit.ticket.updated_at).is_some_and(|u| u < c));
        let outcome = if old || retired.contains(&hit.ticket.id) { Ok(Outcome::Skipped) } else { ctx.ticket(host, hit, notes.get(&hit.ticket.id), is_forced, &mut result) };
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
            // (a run that cannot keep what it has done does not go on as if it had)
            if let Err(e) = save_points(host, &mut ctx.store, &mut kept.state, &state) {
                result.stopped = Some(e);
                unsaved = true;
                break;
            }
        }
    }
    if !result.cancelled {
        progress(host, &task, total, total);
    }
    apply_cursors(&mut state, &cursors);
    // a query whose run reached its end without a failure moves its points on
    let ended = !result.cancelled && result.stopped.is_none();
    // the contacts that no ticket read are brought up to date at the end of a run that went through (ZAM-062)
    if ended {
        if let Err(e) = ctx.people.refresh(&client, host, run, &mut state, &mut result) {
            result.error(format!("The contacts: {e}"));
        }
    }
    result.contacts = ctx.people.contacts.as_ref().map_or(0, |c| c.written);
    if ended {
        end_points(&mut state, &queries, &starts, &reached, &frozen, list_failed);
    }
    result.clean = ended && frozen.is_empty();
    if !unsaved {
        if let Err(e) = save_points(host, &mut ctx.store, &mut kept.state, &state) {
            result.clean = false;
            result.stopped.get_or_insert(e);
        }
    }
    result
}

/// The points after a run that went through: every query without a failed ticket moves its own on, and the full run is over when all did.
fn end_points(state: &mut AccountState, queries: &[&Query], starts: &HashMap<String, i64>, reached: &HashMap<String, i64>, frozen: &BTreeSet<String>, list_failed: bool) {
    for q in queries {
        if !frozen.contains(&q.name) {
            if let Some(&start) = starts.get(&q.name) {
                let before = state.queries.get(&q.name).cloned().unwrap_or_default();
                let from = reached.get(&q.name).copied().unwrap_or(before.from);
                // a seed ends at the start of its first run, so what changed meanwhile is found by the next incremental run (#1099)
                let last_ok = if before.seeded { start } else { before.seed_start.unwrap_or(start) };
                state.queries.insert(q.name.clone(), QueryState { seeded: true, last_id: 0, last_ok, text: Some(q.text.trim().to_string()), from, repeat: false, seed_start: None });
            }
        }
    }
    // the full run is over when every active query went through to its end; without the list of the states it is still owed
    if frozen.is_empty() && state.state_types == TypeRun::Running && queries.iter().all(|q| state.queries.get(&q.name).is_some_and(|s| s.seeded)) {
        // (a run that could not list the notes could not tell a deleted note from a missing one: it is owed again)
        state.state_types = if list_failed { TypeRun::Todo } else { TypeRun::Done };
    }
}

/// The full run of ZAM-059, at the start of a run: every active query becomes a seed again when this is the first run that can read the
/// list of the states (or the person asks again after a no). Whether it begins now. `types_known`: the list was read.
fn begin_full_run(state: &mut AccountState, queries: &[&Query], types_known: bool, run: &Run) -> bool {
    // a full run in the middle that cannot read the list goes on as an ordinary seed and must not end as done: it is owed again at once
    if !types_known && state.state_types == TypeRun::Running {
        state.state_types = TypeRun::Todo;
    }
    // a seed that stopped under a version that did not keep its start has no point to go on from: it starts over (#1099)
    for q in queries {
        if let Some(qs) = state.queries.get_mut(&q.name).filter(|s| !s.seeded && s.last_id > 0 && s.seed_start.is_none()) {
            qs.last_id = 0;
        }
    }
    // the full run that gives every note the type of its state: the first run that can read the list makes every active query a seed
    // again (resumable, ZAM-031), after a yes when it is big; a no (`Asked`) leaves the normal runs as they are
    // (a no is asked again by "Sync now", and a yes runs it)
    let begun = types_known && (state.state_types == TypeRun::Todo || (state.state_types == TypeRun::Asked && (run.confirmed || run.manual)));
    if begun {
        for q in queries {
            let qs = state.queries.entry(q.name.clone()).or_default();
            // (the old `last_ok` stays until the seed ends: it says which tickets the notes are up to date for)
            qs.repeat |= qs.seeded;
            (qs.seeded, qs.last_id, qs.seed_start) = (false, 0, None);
        }
        state.state_types = TypeRun::Running;
    }
    begun
}

/// What the searches of the queries found (ZAM-030): the tickets of each, when each search started, how far back each reaches, and the
/// queries whose search failed.
struct Found<'q> {
    found: Vec<(&'q str, Vec<Ticket>)>,
    starts: HashMap<String, i64>,
    reached: HashMap<String, i64>,
    failed: BTreeSet<String>,
}

/// The tickets of every query: a seed in full, from its cursor on; a later run what changed since the last good start. None when the run
/// has to stop (`result.stopped` says why).
fn search_queries<'q>(host: &mut dyn Host, client: &Client, queries: &[&'q Query], state: &mut AccountState, cutoff: Option<i64>, result: &mut RunResult) -> Option<Found<'q>> {
    let mut found: Vec<(&str, Vec<Ticket>)> = Vec::new();
    let mut starts: HashMap<String, i64> = HashMap::new();
    // a query whose incremental run asks only from the limit on, because the last good run is older than it: what lies between is not kept
    // up to date, so the state reaches back only as far as this run asked
    let mut reached: HashMap<String, i64> = HashMap::new();
    let mut failed_queries: BTreeSet<String> = BTreeSet::new();
    for &q in queries {
        let qs = state.queries.get(&q.name).cloned().unwrap_or_default();
        let text = if qs.seeded {
            let from = (qs.last_ok - MARGIN_SECS).max(cutoff.unwrap_or(i64::MIN));
            if from > qs.last_ok {
                reached.insert(q.name.clone(), from);
            }
            query::since(&q.text, from)
        } else {
            query::limited(&q.text, cutoff)
        };
        match client.search_all(host, &text, PER_PAGE) {
            Ok(s) => {
                let start = s.server_time.unwrap_or_else(now);
                starts.insert(q.name.clone(), start);
                // the first run of a seed keeps its start: it is the point the query goes on from when the seed ends (#1099)
                if !qs.seeded && qs.seed_start.is_none() {
                    if let Some(st) = state.queries.get_mut(&q.name) {
                        st.seed_start = Some(start);
                    }
                }
                // a seed that goes on takes the tickets after its cursor, and those that changed since it began, which it passed before
                let changed_since = qs.seed_start.map(|t| t - MARGIN_SECS);
                let tickets = if qs.seeded { s.tickets } else { s.tickets.into_iter().filter(|t| t.id > qs.last_id || changed_since.is_some_and(|f| parse_iso_utc(&t.updated_at).is_some_and(|u| u >= f))).collect() };
                found.push((q.name.as_str(), tickets));
            }
            Err(e) => {
                failed_queries.insert(q.name.clone());
                result.failed += 1;
                result.error(format!("The query “{}” failed: {e}", q.name));
                if matches!(e, Error::Unauthorized | Error::Network(_)) {
                    result.stopped = Some(failure_text(&e));
                    return None;
                }
            }
        }
    }
    Some(Found { found, starts, reached, failed: failed_queries })
}

/// Makes the state of a query fit the query as it is now (ZAM-125): a state that knows no text (none yet, or from before the text was
/// kept) takes the current text and reach as the known ones, so that nothing runs again for that; a state of another text, or one that
/// reaches back less far than this run wants (`reach`, 0: all tickets), is forgotten, so the query is a seed again with its cursor from the
/// start. A narrower window changes nothing.
fn align(qs: &mut QueryState, text: &str, reach: i64) {
    match qs.text.as_deref() {
        None => {
            qs.text = Some(text.to_string());
            qs.from = reach;
        }
        Some(known) if known != text || reach < qs.from => *qs = QueryState { text: Some(text.to_string()), from: reach, ..QueryState::default() },
        Some(_) => {}
    }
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
