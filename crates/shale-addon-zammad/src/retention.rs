//! The retention of the Zammad tickets (ZAM-046 to ZAM-049, EXT-102): the **decision half**. The host's scheduled cleanup asks
//! with `usage/prune {id, months, action}`; the add-on lists its notes with `vault/list` (identity keys and `zammad-updated-at`,
//! never any text), decides which are older than the limit, and asks the host to act with `vault/retire`: `trash` for delete
//! (ZAM-047), `replace` for anonymize (ZAM-048) with the anonymized owned parts and the `[from, to]` pairs that the host
//! applies to the person's part too. The host trashes, moves a file another note links to into `addons/shared/` (ZAM-119,
//! ZAM-120) and merges; **this crate has no path into the vault, so `vault/retire` is the only way it removes anything**
//! (ZAM-036, ZAM-122). The ids of deleted tickets are kept on this computer so that no run fetches them again (ZAM-047, ZAM-049).
//!
//! An anonymized note needs the names of the people of the ticket, and the add-on never reads the person's text, so it asks Zammad
//! for the ticket again (its articles and the two users) and works the anonymized parts and the pairs out of that.

use crate::account::AccountConfig;
use crate::client::{Article, Client, Ticket};
use crate::clock::{iso_utc, months_before, parse_iso_utc, Zone};
use crate::host::{request, Host};
use crate::note::{self, name_of, ArticleFiles, ArticleIn, TicketIn};
use crate::state::{path_of, retired_path, sha256_hex, Accounts, Retired};
use crate::sync::{known_of, list_notes, People};
use serde_json::json;
use shale_source_protocol::{methods, BodyKind, KeyValue, LayoutKey, LayoutProposal, PruneAction, RetireMode, Usage, VaultRetire, VaultRetired, VaultState, VaultStateValue};
use std::collections::BTreeSet;
use std::path::Path;

/// The front matter key that marks an anonymized note: the sync never fetches or rewrites it again (ZAM-048).
pub const ANONYMIZED: &str = "zammad-anonymized";
/// The key of the vault's salt of the pseudonyms in `vault/state` (EXT-103).
const SALT_KEY: &str = "salt";
/// The id of the cache of an account's tickets in the host's data usage (EXT-058): `tickets:<account>`.
const CACHE_PREFIX: &str = "tickets:";
/// The keys of a ticket that carry nothing of a person: they are not in the anonymized parts, so the note keeps them as they are
/// (a key that the proposal does not name keeps the note's value, EXT-096).
const PLAIN_KEYS: [&str; 13] = ["type", "zammad-account", "zammad-id", "zammad-url", "number", "state", "priority", "group", "zammad-queries", "zammad-updated-at", "created", "updated", "closed"];

/// The cache rows of the data usage (EXT-016, EXT-058): one per account served, with the retention the host's cleanup drives.
pub fn usage(dir: &Path) -> Vec<Usage> {
    Accounts::read(dir).accounts.keys().map(|account| Usage { id: format!("{CACHE_PREFIX}{account}"), label: format!("Zammad tickets of {account}"), bytes: crate::state::size_of(dir, account), retention: true }).collect()
}

/// The account a cache id of [`usage`] names.
pub fn account_of_cache(id: &str) -> Option<&str> {
    id.strip_prefix(CACHE_PREFIX).filter(|a| !a.is_empty())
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

/// Run the retention of the account that the cache id `cache` names: every ticket note older than `months` is deleted (moved to
/// the trash by the host) or anonymized as `action` says (ZAM-046 to ZAM-048). The first error is kept after every note was tried.
pub fn prune(host: &mut dyn Host, dir: &Path, cache: &str, months: u32, action: &PruneAction, now: i64) -> Result<Pruned, String> {
    if !matches!(action, PruneAction::Delete | PruneAction::Anonymize) {
        return Err(format!("{:?} is not something the retention does", action.as_str()));
    }
    let account = account_of_cache(cache).ok_or_else(|| format!("{cache:?} is not a cache of this add-on"))?.to_string();
    let remembered = Accounts::read(dir).accounts.remove(&account).ok_or_else(|| format!("this add-on has not served an account called {account:?}"))?;
    let cutoff = months_before(now, months);
    let date = iso_utc(now)[..10].to_string();
    let due: Vec<Candidate> = candidates(host, &account)?.into_iter().filter(|c| c.due(cutoff, action)).collect();
    let mut out = Pruned::default();
    if due.is_empty() {
        return Ok(out);
    }
    let retired_file = retired_path(&path_of(dir, &account, &remembered.vault));
    let mut retired = Retired::load(&retired_file);
    let ctx = match action {
        PruneAction::Anonymize => Some(Anonymizing { client: Client::new(&account, &remembered.settings.url).map_err(|e| e.to_string())?, settings: &remembered.settings, salt: vault_salt(host)?, date, zone: Zone::utc() }),
        _ => None,
    };
    let mut people = People::default();
    for c in due {
        let params = match &ctx {
            Some(ctx) => match anonymized(host, ctx, &mut people, c.id) {
                Ok((text, replace_pairs)) => VaultRetire { account: account.clone(), id: c.id.to_string(), mode: RetireMode::Replace, text: Some(text), replace_pairs },
                Err(e) => {
                    fail(&mut out, format!("Ticket {}: {e}", c.id));
                    continue;
                }
            },
            None => VaultRetire { account: account.clone(), id: c.id.to_string(), mode: RetireMode::Trash, text: None, replace_pairs: vec![] },
        };
        match request::<VaultRetired>(host, methods::VAULT_RETIRE, &params) {
            Ok(done) => {
                if done.found {
                    out.retired += 1;
                    if matches!(params.mode, RetireMode::Trash) {
                        retired.ids.insert(c.id);
                    }
                }
            }
            Err(e) => fail(&mut out, format!("Ticket {}: {}", c.id, e.message)),
        }
    }
    if let Err(e) = retired.save(&retired_file) {
        fail(&mut out, e);
    }
    Ok(out)
}

fn fail(out: &mut Pruned, e: String) {
    out.first_error.get_or_insert(e);
}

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

/// What the anonymizing of a run needs besides the ticket.
struct Anonymizing<'a> {
    client: Client,
    settings: &'a AccountConfig,
    salt: String,
    /// the day, `YYYY-MM-DD`, that `zammad-anonymized` carries
    date: String,
    zone: Zone,
}

/// The anonymized owned parts of a ticket and the pairs for the rest of its note (ZAM-048): the ticket is read from Zammad again
/// for the people it names. Names, addresses and phone numbers become stable pseudonyms; the files are dropped (the host removes the
/// note's own links to them, ZAM-120); `zammad-anonymized: <date>` marks the note so that no run touches it again.
fn anonymized(host: &mut dyn Host, ctx: &Anonymizing, people: &mut People, id: u64) -> Result<(LayoutProposal, Vec<[String; 2]>), String> {
    let (client, salt) = (&ctx.client, ctx.salt.as_str());
    let ticket: Ticket = client.ticket(host, id).map_err(|e| format!("it could not be read in Zammad to anonymize it: {e}"))?;
    let articles = client.articles(host, id).map_err(|e| format!("its articles could not be read in Zammad to anonymize it: {e}"))?;
    let mut lacked = Vec::new();
    let owner = people.name(client, host, ticket.raw["owner_id"].as_u64(), &mut lacked).map_err(|e| e.to_string())?;
    let customer = people.name(client, host, ticket.raw["customer_id"].as_u64(), &mut lacked).map_err(|e| e.to_string())?;
    let ins: Vec<ArticleIn> = articles.iter().map(|a| ArticleIn { article: a.clone(), files: ArticleFiles::default() }).collect();
    let base = client.base().to_string();
    let input = TicketIn { account: "", base_url: &base, ticket: &ticket, tags: None, queries: &[], extra: &ctx.settings.extra_fields, owner: owner.clone(), customer: customer.clone(), articles: Some(&ins), zone: &ctx.zone };
    let mut p = note::proposal(&input);
    p.keys.retain(|k| !PLAIN_KEYS.contains(&k.key.as_str()));
    // the names of the people: those the note names in `people`, the owner and the customer, and the headers of the articles
    let named: Vec<String> = p.keys.iter().filter_map(|k| (k.key == "people").then_some(&k.value)).flat_map(|v| if let KeyValue::List(l) = v { l.clone() } else { vec![] }).chain(owner.flatten()).chain(customer.flatten()).collect();
    let mut names: Vec<String> = known_names(&named, &articles).into_iter().collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
    let mut anon = Anon { salt, names, addresses: BTreeSet::new(), phones: BTreeSet::new() };
    for k in &mut p.keys {
        match &mut k.value {
            KeyValue::Text(t) => *t = if k.key == "title" { anon.line(t) } else { anon.text(t) },
            KeyValue::List(l) => l.iter_mut().for_each(|t| *t = anon.text(t)),
            _ => {}
        }
    }
    p.keys.push(LayoutKey { key: ANONYMIZED.into(), value: KeyValue::Text(ctx.date.clone()) });
    p.late_keys.clear();
    p.title = anon.line(&p.title);
    for s in &mut p.sections {
        s.heading = anon.line(&s.heading);
        // the block: the names and addresses go; the files of the article go with its `attachments` line
        s.block = s.block.iter().enumerate().filter(|(_, l)| !l.starts_with("attachments:")).map(|(i, l)| if i == 0 { l.clone() } else { anon.text(l) }).collect();
        let text = anon.text(&s.body.text);
        s.body.text = replace_phones_in(&text, &s.body.kind, salt, &mut anon.phones);
    }
    p.name = String::new();
    p.month = String::new();
    let pairs = anon.pairs();
    Ok((p, pairs))
}

#[cfg(test)]
#[path = "retention_tests.rs"]
mod tests;
