//! What the add-on remembers on this computer (ADR-0054 §3, ADR-0087, ZAM-031, ZAM-032, EXT-103): per query whether its seed
//! is done, the cursor of a seed that stopped, and the start time of the last good run; the ids of the tickets that the
//! retention deleted; and what it knows of the people of each ticket (so that the retention anonymizes without asking Zammad,
//! ZAM-048). Shale keeps them for the add-on as the documents `cursors` (a cache: without it the next run is a seed, which
//! proposes every ticket and rewrites nothing that is equal, ZAM-085), `people` and `retired` (`device/state`, EXT-485),
//! per account and vault. The add-on touches no file.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use shale_addon_sdk::{Host, HostCalls};
use shale_source_protocol::{join_entries, split_entry, DeviceState, MAX_STATE_CHANGES};
use std::collections::{BTreeMap, BTreeSet};

/// The documents the manifest declares.
pub const CURSORS: &str = "cursors";
pub const PEOPLE: &str = "people";
pub const RETIRED: &str = "retired";

/// The most bytes of the entries of one `write`, so that its line stays below the longest line.
const WRITE_BYTES: usize = 256 * 1024;
/// The most pages of one read: more than a document of the declared size can have.
const MAX_PAGES: usize = 1024;

/// One query's place in its sync.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueryState {
    /// the seed ran to its end
    pub seeded: bool,
    /// a seed that stopped: every ticket up to this id was proposed
    pub last_id: u64,
    /// the start of the last good run, seconds since 1970 by the server's clock
    pub last_ok: i64,
    /// The search text the state belongs to (ZAM-125): a query whose text changed under the same name runs completely once. `None`: a
    /// state from before this was kept, which takes the current text as the known one.
    pub text: Option<String>,
    /// How far back the state reaches, seconds since 1970: every ticket updated since then has been fetched and kept up to date, whatever
    /// the age limit and the fetch window were (ZAM-124, ZAM-125). 0: all tickets. A run that asks for older ones than this goes through the
    /// seed again.
    pub from: i64,
    /// This seed repeats a query that was complete before (the full run of ZAM-059): a ticket that has no note and was last changed before
    /// what an incremental run would have asked for (`last_ok` less the margin) is a note the person deleted, and stays gone. A first seed
    /// (a new query, a changed text, ZAM-125) has it false and fetches every ticket.
    pub repeat: bool,
    /// The start of the first run of the seed that is going (the server's clock): it is the `last_ok` of the query when the seed ends, so a
    /// ticket that changed between a stop and the run that goes on is found by the next incremental run (#1099). `None`: no seed is going,
    /// or the state is from before it was kept, in which case a seed that had stopped starts over.
    pub seed_start: Option<i64>,
}

/// Where the full run that gives every note its `zammad-state-type` stands (ZAM-059).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeRun {
    /// not run yet (also: the list of the states could not be read, so the run is still owed)
    #[default]
    Todo,
    /// the run would fetch more tickets than the account allows without asking, and the person was asked: only a yes (or "Sync now" and a
    /// yes) starts it, a no leaves the normal runs as they are
    Asked,
    /// begun: the queries are seeds that go on from their cursors until they are done
    Running,
    /// every active query went through completely with the list of the states read
    Done,
}

/// The state of one account in one vault.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountState {
    pub queries: BTreeMap<String, QueryState>,
    /// the start of the last pass over the contacts, seconds since 1970 (ZAM-062); 0: none yet, so the next run does the pass
    pub contacts_ok: i64,
    /// the start of the last pass that read every known contact one by one, for a server that refuses the search for users (ZAM-062)
    pub contacts_full: i64,
    /// the full run of ZAM-059; a state from before has none, so the first run that can read the states makes it
    pub state_types: TypeRun,
}

/// The ids of the tickets the retention deleted, on this computer (ZAM-047).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Retired {
    pub ids: BTreeSet<u64>,
}

/// What the add-on knows of the people of one ticket, kept so that the retention anonymizes without asking Zammad again (ZAM-048):
/// the names the note names, the addresses and the phone numbers its texts hold, as they are written there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TicketPeople {
    pub title: String,
    pub owner: String,
    pub customer: String,
    /// the value of the note's `people`
    pub people: Vec<String>,
    /// the Zammad user ids the ticket names as people (owner, customer and the authors it knows): the contacts that a ticket
    /// from the horizon on keeps (ZAM-048). `None`: the ticket was synced before the add-on kept them, so nothing is known
    pub users: Option<Vec<u64>>,
    /// the names to replace (three characters or more)
    pub names: Vec<String>,
    pub addresses: Vec<String>,
    pub phones: Vec<String>,
}

/// The people of the tickets of one account in one vault, by ticket id; an entry goes when its ticket is retired.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeopleStore {
    pub tickets: BTreeMap<String, TicketPeople>,
}

/// A value the host keeps as a document.
pub trait Document: Sized {
    const NAME: &'static str;
    /// What the document is, in the words of an error.
    const WHAT: &'static str;
    fn to_values(&self) -> Result<BTreeMap<String, Value>, serde_json::Error>;
    fn from_values(values: BTreeMap<String, Value>) -> Result<Self, serde_json::Error>;
}

fn of_each<T: DeserializeOwned>(values: BTreeMap<String, Value>) -> Result<BTreeMap<String, T>, serde_json::Error> {
    values.into_iter().map(|(k, v)| Ok((k, serde_json::from_value(v)?))).collect()
}

impl Document for AccountState {
    const NAME: &'static str = CURSORS;
    const WHAT: &'static str = "the sync state";
    fn to_values(&self) -> Result<BTreeMap<String, Value>, serde_json::Error> {
        Ok(BTreeMap::from([("state".to_string(), serde_json::to_value(self)?)]))
    }
    fn from_values(mut values: BTreeMap<String, Value>) -> Result<Self, serde_json::Error> {
        values.remove("state").map_or_else(|| Ok(AccountState::default()), serde_json::from_value)
    }
}

impl Document for PeopleStore {
    const NAME: &'static str = PEOPLE;
    const WHAT: &'static str = "the people of the tickets";
    fn to_values(&self) -> Result<BTreeMap<String, Value>, serde_json::Error> {
        self.tickets.iter().map(|(k, v)| Ok((k.clone(), serde_json::to_value(v)?))).collect()
    }
    fn from_values(values: BTreeMap<String, Value>) -> Result<Self, serde_json::Error> {
        Ok(PeopleStore { tickets: of_each(values)? })
    }
}

impl Document for Retired {
    const NAME: &'static str = RETIRED;
    const WHAT: &'static str = "the retired tickets";
    fn to_values(&self) -> Result<BTreeMap<String, Value>, serde_json::Error> {
        Ok(self.ids.iter().map(|id| (id.to_string(), Value::Bool(true))).collect())
    }
    fn from_values(values: BTreeMap<String, Value>) -> Result<Self, serde_json::Error> {
        let ids = values.into_keys().map(|k| k.parse::<u64>().map_err(serde::de::Error::custom)).collect::<Result<_, serde_json::Error>>()?;
        Ok(Retired { ids })
    }
}

/// A document of one account in one vault: its value, and what the host holds of it, so that a save writes what changed.
pub struct Stored<T: Document> {
    account: String,
    vault: String,
    held: BTreeMap<String, Value>,
    pub value: T,
}

fn read_all(host: &mut dyn Host, account: &str, vault: &str, document: &str) -> Result<BTreeMap<String, Value>, String> {
    let (mut all, mut after) = (BTreeMap::new(), None);
    for _ in 0..MAX_PAGES {
        let call = DeviceState::Read { account: Some(account.to_string()), vault: Some(vault.to_string()), document: document.to_string(), after };
        let page = host.device_state(&call).map_err(|e| e.message)?;
        all.extend(page.entries);
        match page.next {
            Some(next) => after = Some(next),
            None => return Ok(all),
        }
    }
    Err("the host sent no end".to_string())
}

impl<T: Document> Stored<T> {
    /// The document as the host keeps it. A damaged one is an error, never an empty one (EXT-488).
    pub fn load(host: &mut dyn Host, account: &str, vault: &str) -> Result<Stored<T>, String> {
        let failed = |e: &dyn std::fmt::Display| format!("could not read {}: {e}", T::WHAT);
        let held = read_all(host, account, vault, T::NAME).map_err(|e| failed(&e))?;
        let value = join_entries(held.clone()).map_err(|e| failed(&e)).and_then(|v| T::from_values(v).map_err(|e| failed(&e)))?;
        Ok(Stored { account: account.to_string(), vault: vault.to_string(), held, value })
    }

    /// Writes what changed. When it returns, the host has it on the disk (EXT-485).
    pub fn save(&mut self, host: &mut dyn Host) -> Result<(), String> {
        let failed = |e: &dyn std::fmt::Display| format!("could not save {}: {e}", T::WHAT);
        let values = self.value.to_values().map_err(|e| failed(&e))?;
        let now: BTreeMap<String, Value> = values.into_iter().flat_map(|(k, v)| split_entry(&k, v)).collect();
        // (parts before the heads that name them, what goes away last: a stop between two writes leaves every head with its parts)
        let held = &self.held;
        let changed = |heads: bool| now.iter().filter(move |(k, v)| k.contains('#') != heads && held.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), Some(v.clone())));
        let gone = self.held.keys().filter(|k| !now.contains_key(*k)).map(|k| (k.clone(), None));
        let changes: Vec<(String, Option<Value>)> = changed(false).chain(changed(true)).chain(gone).collect();
        let (mut set, mut remove, mut size) = (BTreeMap::new(), Vec::new(), 0);
        let mut changes = changes.into_iter().peekable();
        while let Some((key, value)) = changes.next() {
            size += key.len() + value.as_ref().map_or(0, |v| v.to_string().len());
            match value {
                Some(v) => drop(set.insert(key, v)),
                None => remove.push(key),
            }
            let next = changes.peek().map(|(k, v)| k.len() + v.as_ref().map_or(0, |v| v.to_string().len()));
            if next.is_none_or(|n| size + n > WRITE_BYTES || set.len() + remove.len() >= MAX_STATE_CHANGES) {
                let call = DeviceState::Write { account: Some(self.account.clone()), vault: Some(self.vault.clone()), document: T::NAME.to_string(), set: std::mem::take(&mut set), remove: std::mem::take(&mut remove) };
                host.device_state(&call).map_err(|e| failed(&e.message))?;
                size = 0;
            }
        }
        self.held = now;
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of a text as lower-case hex.
pub fn sha256_hex(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}
