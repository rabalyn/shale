//! The retention of the Zammad tickets (ZAM-046 to ZAM-049, EXT-102): the **decision half**. The host's scheduled cleanup asks
//! with `usage/prune {id, months, action, account, vault}`; the add-on lists the account's notes with `vault/list` (identity keys and
//! `zammad-updated-at`, never any text), decides which are older than the limit, and asks the host to act with `vault/retire`:
//! `trash` for delete (ZAM-047), `replace` for anonymize (ZAM-048) with the anonymized owned keys and the `[from, to]` pairs that
//! the host applies to the whole note. **This crate has no path into the vault, so `vault/retire` is the only way it removes
//! anything** (ZAM-036, ZAM-122). The ids of deleted tickets are kept on this computer so that no run fetches them again (ZAM-047,
//! ZAM-049).
//!
//! The add-on never reads the person's text, and the retention does not need Zammad: at each sync the add-on keeps, in its own data
//! folder, what it knows of the people of each ticket (the names, the addresses and the phone numbers its texts hold, `state::PeopleStore`),
//! and anonymizes from that, as the note did before. An entry goes when its ticket is retired. Only a ticket synced before this store
//! existed has no entry; for it the retention asks Zammad once.

use crate::account::AccountConfig;
use crate::client::{Article, Client, Ticket};
use crate::clock::{iso_utc, months_before, parse_iso_utc};
use crate::note::PersonName;
use crate::note::{self, name_of, one_line};
use crate::people::FAMILY;
use crate::state::{sha256_hex, PeopleStore, Retired, Stored, TicketPeople};
use crate::sync::{known_of, list_family, list_notes, user_ids, People};
use serde_json::json;
use shale_addon_sdk::host::{request, Host};
use shale_addon_sdk::HostCalls;
use shale_source_protocol::{methods, BodyKind, DeviceState, KeyValue, LayoutKey, LayoutProposal, PruneAction, RetireMode, Usage, VaultRetire, VaultRetired, VaultState, VaultStateValue};
use std::collections::BTreeSet;

/// The front matter key that marks an anonymized note: the sync never fetches or rewrites it again (ZAM-048).
pub const ANONYMIZED: &str = "zammad-anonymized";
/// The key of the vault's salt of the pseudonyms in `vault/state` (EXT-103).
const SALT_KEY: &str = "salt";
/// The id of the cache of the tickets in the host's data usage (EXT-058), which `usage/prune` and `usage/clear` name.
pub const CACHE_ID: &str = "tickets";
/// What the retention says when the host asked it to stop (`tasks/cancel` with the key of the account's sync, EXT-410): the vault it was started for was left.
pub const CANCELLED: &str = "the retention was cancelled";

/// The cache row of the data usage (EXT-016, EXT-058): what the add-on keeps, with the retention the host's cleanup drives.
pub fn usage(host: &mut dyn Host) -> Result<Vec<Usage>, String> {
    let bytes = host.device_state(&DeviceState::Size).map_err(|e| e.message)?.bytes.unwrap_or(0);
    Ok(vec![Usage { id: CACHE_ID.into(), label: "Zammad tickets".into(), bytes, retention: true }])
}

// ---------------------------------------------------------------- the decision

/// A note the retention may touch: its ticket, last update and whether it is anonymized already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub id: u64,
    /// the ticket's last update, seconds since 1970; None when the note has no readable date
    pub updated: Option<i64>,
    pub anonymized: bool,
}

/// The notes of an account as the host lists them.
pub fn candidates(host: &mut dyn Host, account: &str) -> Result<Vec<Candidate>, String> {
    Ok(list_notes(host, account)?.iter().filter_map(known_of).map(|(id, k)| Candidate { id, updated: parse_iso_utc(&k.updated_at), anonymized: k.anonymized }).collect())
}

impl Candidate {
    /// Whether the retention touches the note: older than the limit, and not an anonymized note that it would only anonymize
    /// again (ZAM-048).
    pub fn due(&self, cutoff: i64, action: &PruneAction) -> bool {
        self.updated.is_some_and(|u| u < cutoff) && !(self.anonymized && *action == PruneAction::Anonymize)
    }
}

/// What a run of the retention did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    /// how many notes the host retired
    pub retired: u64,
    /// the first thing that went wrong, after every note was tried (what was done before it stays done)
    pub first_error: Option<String>,
}

/// The salt of the pseudonyms of this vault, made once and kept by the host in the vault's state (it travels with the vault, so
/// a person has the same pseudonym on every computer, and no other vault has it).
fn vault_salt(host: &mut dyn Host) -> Result<String, String> {
    let got: VaultStateValue = request(host, methods::VAULT_STATE, &VaultState::Get { key: SALT_KEY.into() }).map_err(|e| e.message)?;
    if let Some(s) = got.value.as_ref().and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        return Ok(s.trim().to_string());
    }
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("the system has no random numbers for the salt: {e}"))?;
    let fresh: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let _: VaultStateValue = request(host, methods::VAULT_STATE, &VaultState::Set { key: SALT_KEY.into(), value: json!(fresh) }).map_err(|e| e.message)?;
    Ok(fresh)
}

fn fail(out: &mut Pruned, e: String) {
    out.first_error.get_or_insert(e);
}

/// What one run of the retention is for.
pub struct Prune<'a> {
    pub account: &'a str,
    /// the opaque id of the vault, which names the add-on's state of the account (EXT-103)
    pub vault: &'a str,
    /// the account's settings, for a ticket that has to be asked for in Zammad
    pub settings: &'a AccountConfig,
    pub months: u32,
    pub action: &'a PruneAction,
    pub now: i64,
    /// the host speaks the families (`vault-families`, EXT-112): the contact notes come with the tickets (ZAM-048)
    pub contacts: bool,
}

/// Run the retention of one account: every ticket note older than `months` is deleted (moved to the trash by the host) or anonymized
/// as `action` says (ZAM-046 to ZAM-048); then the contact notes that no ticket from the horizon on names go to the trash with either
/// action. The first error is kept after every note was tried. The host's `tasks/cancel` stops it before the next note (EXT-410): what was retired stays
/// retired and recorded, and the error says it was cancelled.
pub fn prune(host: &mut dyn Host, job: &Prune) -> Result<Pruned, String> {
    if !matches!(job.action, PruneAction::Delete | PruneAction::Anonymize) {
        return Err(format!("{:?} is not something the retention does", job.action.as_str()));
    }
    let cutoff = months_before(job.now, job.months);
    let date = iso_utc(job.now)[..10].to_string();
    let all = candidates(host, job.account)?;
    let due: Vec<Candidate> = all.iter().filter(|c| c.due(cutoff, job.action)).cloned().collect();
    let mut out = Pruned::default();
    // (a stored document that is damaged stops the run, #1394: not read as empty and written over)
    let mut retired: Stored<Retired> = Stored::load(host, job.account, job.vault)?;
    let mut store: Stored<PeopleStore> = Stored::load(host, job.account, job.vault)?;
    // the tickets the host retired: they name no one any more
    let mut done: BTreeSet<u64> = BTreeSet::new();
    let mut stopped = false;
    // the ids of a delete are kept before any note goes: a stop in between leaves no ticket that the next run would fetch again (ZAM-047)
    let mut noted: Vec<u64> = Vec::new();
    if *job.action == PruneAction::Delete {
        noted = due.iter().map(|c| c.id).filter(|id| retired.value.ids.insert(*id)).collect();
        retired.save(host)?;
    }
    if !due.is_empty() {
        let salt = if *job.action == PruneAction::Anonymize { vault_salt(host)? } else { String::new() };
        let mut asked: Option<Result<Client, String>> = None;
        let mut people = People::default();
        for c in due {
            if host.cancelled() {
                stopped = true;
                fail(&mut out, CANCELLED.to_string());
                break;
            }
            let key = c.id.to_string();
            let params = match job.action {
                PruneAction::Anonymize => {
                    let known = match store.value.tickets.get(&key) {
                        Some(k) => Ok(k.clone()),
                        // a ticket synced before the add-on kept the people of its tickets: Zammad is asked once
                        None => {
                            let client = asked.get_or_insert_with(|| Client::new(job.account, &job.settings.url).map_err(|e| e.to_string()));
                            match client {
                                Ok(client) => ask_people(host, client, &mut people, c.id),
                                Err(e) => Err(format!("nothing is known of its people and Zammad cannot be asked: {e}")),
                            }
                        }
                    };
                    match known {
                        Ok(k) => {
                            let (text, replace_pairs) = anonymized(&k, &salt, &date);
                            VaultRetire { account: job.account.to_string(), id: key.clone(), family: None, mode: RetireMode::Replace, text: Some(text), replace_pairs }
                        }
                        Err(e) => {
                            fail(&mut out, format!("Ticket {}: {e}", c.id));
                            continue;
                        }
                    }
                }
                _ => VaultRetire { account: job.account.to_string(), id: key.clone(), family: None, mode: RetireMode::Trash, text: None, replace_pairs: vec![] },
            };
            match request::<VaultRetired>(host, methods::VAULT_RETIRE, &params) {
                Ok(answer) => {
                    if answer.found {
                        out.retired += 1;
                        done.insert(c.id);
                    }
                }
                Err(e) => fail(&mut out, format!("Ticket {}: {}", c.id, e.message)),
            }
        }
    }
    // the contacts come with the tickets (ZAM-048), from the people the tickets name as they are now
    let naming: Vec<&Candidate> = all.iter().filter(|c| !c.anonymized && !done.contains(&c.id)).collect();
    if job.contacts && !stopped {
        prune_contacts(host, job.account, &naming, &store.value, &mut out);
    }
    // the tickets are retired: what is kept of their people goes
    for id in &done {
        store.value.tickets.remove(&id.to_string());
    }
    // what was not deleted is not retired
    for id in noted.iter().filter(|id| !done.contains(id)) {
        retired.value.ids.remove(id);
    }
    for saved in [retired.save(host), store.save(host)] {
        if let Err(e) = saved {
            fail(&mut out, e);
        }
    }
    Ok(out)
}

/// The contact notes of the account that no ticket from the horizon on names go to the trash (ZAM-048): the add-on keeps per ticket the
/// Zammad user ids it names (`TicketPeople::users`) and lists the contacts with `vault/list` for the family `contact`, so it reads no
/// note. A ticket with no readable date counts as one from the horizon on (it is in `naming`), and so does a ticket synced before the
/// add-on kept its users: nothing is known of its people, so no contact is trashed at all. A contact is **not** recorded as retired:
/// the sync writes it again when a ticket names the person again.
fn prune_contacts(host: &mut dyn Host, account: &str, naming: &[&Candidate], store: &PeopleStore, out: &mut Pruned) {
    let mut named: BTreeSet<u64> = BTreeSet::new();
    for c in naming {
        match store.tickets.get(&c.id.to_string()).and_then(|k| k.users.as_ref()) {
            Some(users) => named.extend(users),
            None => return,
        }
    }
    if host.cancelled() {
        return fail(out, CANCELLED.to_string());
    }
    let listed = match list_family(host, account, Some(FAMILY)) {
        Ok(l) => l,
        Err(e) => return fail(out, format!("The contacts: {e}")),
    };
    let ids = user_ids(&listed);
    for id in ids.difference(&named) {
        if host.cancelled() {
            return fail(out, CANCELLED.to_string());
        }
        let params = VaultRetire { account: account.to_string(), id: id.to_string(), family: Some(FAMILY.into()), mode: RetireMode::Trash, text: None, replace_pairs: vec![] };
        match request::<VaultRetired>(host, methods::VAULT_RETIRE, &params) {
            Ok(answer) => out.retired += u64::from(answer.found),
            Err(e) => fail(out, format!("Contact {id}: {}", e.message)),
        }
    }
}

// ---------------------------------------------------------------- what is known of the people

/// What the add-on keeps of the people of a ticket (ZAM-048): the names the note names, and the addresses and phone numbers that
/// the texts of the ticket hold as they are written, so that the retention replaces them without reading a note or asking Zammad.
/// `owner` and `customer` as the sync read them (`None`: not readable, the entry keeps what it had in `previous`).
pub fn scan_people(ticket: &Ticket, articles: &[Article], owner: &PersonName, customer: &PersonName, previous: Option<&TicketPeople>) -> TicketPeople {
    let pick = |now: &PersonName, before: &str| match now {
        Some(n) => n.clone().unwrap_or_default(),
        None => before.to_string(),
    };
    let owner = pick(owner, previous.map_or("", |p| p.owner.as_str()));
    let customer = pick(customer, previous.map_or("", |p| p.customer.as_str()));
    let authors: Vec<String> = articles.iter().map(|a| name_of(&a.from)).collect();
    let people = note::people_of(Some(&customer).filter(|c| !c.is_empty()).map(String::as_str), Some(&owner).filter(|o| !o.is_empty()).map(String::as_str), &authors);
    let named: Vec<String> = people.iter().cloned().chain([owner.clone(), customer.clone()]).filter(|n| !n.is_empty()).collect();
    let names: Vec<String> = known_names(&named, articles).into_iter().collect();
    let title = one_line(&ticket.title);
    let (mut addresses, mut phones) = (BTreeSet::new(), BTreeSet::new());
    replace_addresses(&title, "", &mut addresses);
    replace_phones(&title, "", &mut phones);
    for a in articles {
        for text in [&a.from, &a.to, &a.cc, &a.subject, &a.body] {
            replace_addresses(text, "", &mut addresses);
        }
        replace_phones_in(&a.body, &note::body_kind(&a.content_type), "", &mut phones);
    }
    TicketPeople { title, owner, customer, people, users: None, names, addresses: addresses.into_iter().collect(), phones: phones.into_iter().collect() }
}

/// The people of a ticket from Zammad: for a ticket that has no entry (it was synced before the add-on kept them).
fn ask_people(host: &mut dyn Host, client: &Client, people: &mut People, id: u64) -> Result<TicketPeople, String> {
    let ticket = client.ticket(host, id).map_err(|e| format!("nothing is known of its people and it could not be read in Zammad: {e}"))?;
    let articles = client.articles(host, id).map_err(|e| format!("nothing is known of its people and its articles could not be read in Zammad: {e}"))?;
    let mut lacked = Vec::new();
    let owner = people.name(client, host, ticket.raw["owner_id"].as_u64(), &mut lacked).map_err(|e| e.to_string())?;
    let customer = people.name(client, host, ticket.raw["customer_id"].as_u64(), &mut lacked).map_err(|e| e.to_string())?;
    Ok(scan_people(&ticket, &articles, &owner, &customer, None))
}

// ---------------------------------------------------------------- anonymizing
// ---------------------------------------------------------------- anonymizing

/// The pseudonym of a name, an address or a number: `Person-` and six hex digits of a hash with the vault's salt, the same
/// everywhere in the vault for the same value (ZAM-048).
pub fn pseudonym(salt: &str, value: &str) -> String {
    format!("Person-{}", &sha256_hex(&format!("{salt}\0{}", value.trim().to_lowercase()))[..6])
}

/// Replace every address (`name@host.tld`) by its pseudonym; what was replaced is added to `found`.
pub fn replace_addresses(text: &str, salt: &str, found: &mut BTreeSet<String>) -> String {
    let b = text.as_bytes();
    let local = |c: u8| c.is_ascii_alphanumeric() || b"._%+-'".contains(&c);
    let domain = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    let (mut out, mut last, mut i) = (String::new(), 0, 0);
    while i < b.len() {
        if b[i] != b'@' {
            i += 1;
            continue;
        }
        let mut start = i;
        while start > last && local(b[start - 1]) {
            start -= 1;
        }
        let mut end = i + 1;
        while end < b.len() && domain(b[end]) {
            end += 1;
        }
        while end > i + 1 && b[end - 1] == b'.' {
            end -= 1;
        }
        let host = &text[i + 1..end];
        if start < i && host.contains('.') && !host.starts_with('.') {
            out.push_str(&text[last..start]);
            out.push_str(&pseudonym(salt, &text[start..end]));
            found.insert(text[start..end].to_string());
            last = end;
        }
        i = end.max(i + 1);
    }
    out.push_str(&text[last..]);
    out
}

/// Replace a phone number (starts with `+` or `0`, at least seven digits) by its pseudonym; what was replaced is added to `found`.
pub fn replace_phones(line: &str, salt: &str, found: &mut BTreeSet<String>) -> String {
    let chars: Vec<char> = line.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < chars.len() {
        let starts = (chars[i] == '+' || chars[i] == '0') && (i == 0 || !chars[i - 1].is_alphanumeric());
        if starts {
            let mut end = i + 1;
            while end < chars.len() && (chars[end].is_ascii_digit() || matches!(chars[end], ' ' | '-' | '/' | '(' | ')')) {
                end += 1;
            }
            while end > i && !chars[end - 1].is_ascii_digit() {
                end -= 1;
            }
            let digits: String = chars[i..end].iter().filter(|c| c.is_ascii_digit()).collect();
            if digits.len() >= 7 {
                out.push_str(&pseudonym(salt, &digits));
                found.insert(chars[i..end].iter().collect());
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// A body's phone numbers replaced: in the text of an HTML body only, never inside a tag (an address of a link is no phone).
fn replace_phones_in(body: &str, kind: &BodyKind, salt: &str, found: &mut BTreeSet<String>) -> String {
    if *kind != BodyKind::Html {
        return replace_phones(body, salt, found);
    }
    let (mut out, mut rest) = (String::new(), body);
    while let Some(open) = rest.find('<') {
        out.push_str(&replace_phones(&rest[..open], salt, found));
        match rest[open..].find('>') {
            Some(close) => {
                out.push_str(&rest[open..open + close + 1]);
                rest = &rest[open + close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(&replace_phones(rest, salt, found));
    out
}

fn unquote(v: &str) -> &str {
    v.trim().trim_matches(|c| c == '"' || c == '\'')
}

/// The names and addresses a ticket knows of its people (ZAM-048): the owner, the customer and the people of the note (their
/// names; a bare address or a login is no name), and the `from`, `to` and `cc` entries of the articles that have a name in front
/// of an address. A name of less than three characters would also be found inside other words and is left out.
pub fn known_names(people: &[String], articles: &[Article]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut add = |raw: &str| {
        let raw = unquote(raw);
        let name = name_of(raw);
        for part in name.split(" via ") {
            let part = unquote(part);
            if part.chars().count() >= 3 && !part.contains('@') {
                names.insert(part.to_string());
            }
        }
    };
    people.iter().for_each(|p| add(p));
    for a in articles {
        for header in [&a.from, &a.to, &a.cc] {
            unquote(header).split(',').filter(|c| c.contains('<')).for_each(&mut add);
        }
    }
    names
}

/// What the anonymizing replaces: the salt, the names (longest first, so a long name is not hurt by a shorter one inside it) and what
/// it replaced on the way, which becomes the pairs for the person's part.
struct Anon<'a> {
    salt: &'a str,
    names: Vec<String>,
    addresses: BTreeSet<String>,
    phones: BTreeSet<String>,
}

impl Anon<'_> {
    /// Addresses first, so that a name in front of one is found by itself; then the names.
    fn text(&mut self, text: &str) -> String {
        let mut work = replace_addresses(text, self.salt, &mut self.addresses);
        for n in &self.names {
            work = work.replace(n.as_str(), &pseudonym(self.salt, n));
        }
        work
    }

    /// A title or a heading: its phone numbers too.
    fn line(&mut self, text: &str) -> String {
        let work = self.text(text);
        replace_phones(&work, self.salt, &mut self.phones)
    }

    /// The pairs the host applies to the person's part: the names, the links to them (a link to a person that the pseudonym made
    /// a dead link becomes plain text), the addresses and the phone numbers, longest first.
    fn pairs(&self) -> Vec<[String; 2]> {
        let mut out: Vec<[String; 2]> = Vec::new();
        for n in &self.names {
            out.push([format!("[[{n}]]"), pseudonym(self.salt, n)]);
            out.push([n.clone(), pseudonym(self.salt, n)]);
        }
        for a in &self.addresses {
            out.push([a.clone(), pseudonym(self.salt, a)]);
        }
        for p in &self.phones {
            let digits: String = p.chars().filter(char::is_ascii_digit).collect();
            out.push([p.clone(), pseudonym(self.salt, &digits)]);
        }
        out.sort_by(|a, b| b[0].chars().count().cmp(&a[0].chars().count()).then_with(|| a[0].cmp(&b[0])));
        out.dedup_by(|a, b| a[0] == b[0]);
        out
    }
}

/// The anonymized owned parts of a ticket and the pairs for the note (ZAM-048), from what is kept of its people: the owned keys
/// that name a person (`owner`, `customer`, `people`) and the title become pseudonyms, `zammad-anonymized: <date>` marks the note so
/// that no run touches it again, and the pairs (the names, the links to them, the addresses and the phone numbers, longest first)
/// are what the host applies to **the whole note**, the article sections and the person's part alike (EXT-102): the add-on does not
/// keep the text of the articles, so it cannot send them anonymized. The files go with the note's own links (the host, ZAM-120).
pub fn anonymized(k: &TicketPeople, salt: &str, date: &str) -> (LayoutProposal, Vec<[String; 2]>) {
    let mut names = k.names.clone();
    names.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
    let mut anon = Anon { salt, names, addresses: k.addresses.iter().cloned().collect(), phones: k.phones.iter().cloned().collect() };
    let mut p = LayoutProposal::default();
    let mut key = |name: &str, value: KeyValue| p.keys.push(LayoutKey { key: name.into(), value });
    if !k.title.is_empty() {
        key("title", KeyValue::Text(anon.line(&k.title)));
    }
    if !k.owner.is_empty() {
        key("owner", KeyValue::Text(anon.text(&k.owner)));
    }
    if !k.customer.is_empty() {
        key("customer", KeyValue::Text(anon.text(&k.customer)));
    }
    if !k.people.is_empty() {
        key("people", KeyValue::List(k.people.iter().map(|n| anon.text(n)).collect()));
    }
    key(ANONYMIZED, KeyValue::Text(date.into()));
    p.title = anon.line(&k.title);
    let pairs = anon.pairs();
    (p, pairs)
}

#[cfg(test)]
#[path = "retention_tests.rs"]
mod tests;
