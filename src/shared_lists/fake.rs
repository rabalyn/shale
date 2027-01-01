//! A source for the tests: made-up accounts, lists of a club and of a workshop, some without amounts.

use crate::list_model::*;
use crate::{i18n, icon_pack};
use std::sync::Arc;

#[derive(Default)]
pub struct Fake {
    pub accounts: Vec<Account>,
    shared: Vec<Arc<Account>>,
    generation: u64,
    /// what `in_view` was told in the last frame
    pub seen: Vec<(Key, Vec<String>)>,
    pub refreshed: Vec<Key>,
    pub opened: Vec<Key>,
    /// what was asked for, and the answer the next requests get instead of being taken
    pub asked: Vec<(Key, Ask)>,
    pub fail: Option<AskFail>,
    pub dismissed: Vec<Key>,
}

pub fn key(account: &str) -> Key {
    Key { addon: "lists".to_string(), account: account.to_string() }
}

pub fn entry(id: &str, name: &str, section: Option<&str>, state: State) -> Entry {
    Entry { id: id.to_string(), name: name.to_string(), state, amount: None, section: section.map(str::to_string), picture: None, added_by: None, added_at: None, done_at: None, pending: None }
}

fn section(id: &str, name: &str) -> Section {
    Section { id: id.to_string(), name: name.to_string() }
}

fn list(id: &str, name: &str, content: Content) -> List {
    List { id: id.to_string(), name: name.to_string(), url: None, content: Some(content), read_at: None, failed: None }
}

fn group(id: &str, name: &str, lists: Vec<List>) -> Group {
    Group { id: id.to_string(), name: name.to_string(), failed: None, lists }
}

fn empty() -> Content {
    Content { sections: Vec::new(), entries: Vec::new(), more: 0 }
}

fn match_day() -> Content {
    let mut water = entry("e1", "Water", Some("s1"), State::Open);
    water.amount = Some(Amount { raw: "6 bottles".to_string(), number: Some(("6".to_string(), i18n::Unit::Piece)) });
    water.added_by = Some("Ben".to_string());
    water.added_at = Some(1_700_000_000);
    water.picture = Some("bottle".to_string());
    let entries = vec![water, entry("e2", "Crème fraîche", Some("s1"), State::Open), entry("e3", "Balls", Some("s2"), State::Unknown), entry("e4", "Tape", Some("nowhere"), State::Open), entry("e5", "Cups", Some("s1"), State::Done)];
    Content { sections: vec![section("s1", "Drinks"), section("s2", "Kit")], entries, more: 0 }
}

/// Anna's account: two groups, three lists, the first with every kind of row.
pub fn club() -> Fake {
    let mut first = list("l1", "Match day", match_day());
    first.url = Some("https://example.org/lists/1".to_string());
    let saw = Content { entries: vec![entry("t1", "Saw", None, State::Open)], ..empty() };
    let groups = vec![group("g1", "Club", vec![first, list("l2", "Trip", empty())]), group("g2", "Workshop", vec![list("l3", "Tools", saw)])];
    let anna = Account { key: key("anna"), source: "Lists".to_string(), name: "Anna".to_string(), groups, read_at: Some(1_700_000_000), reading: false, failed: None, waiting: Default::default() };
    let mut fake = Fake { accounts: vec![anna], ..Fake::default() };
    fake.publish();
    fake
}

impl Fake {
    /// Changes the data and says so.
    pub fn change(&mut self, edit: impl FnOnce(&mut Vec<Account>)) {
        edit(&mut self.accounts);
        self.publish();
    }

    fn publish(&mut self) {
        self.shared = self.accounts.iter().cloned().map(Arc::new).collect();
        self.generation += 1;
    }

    /// The content of the first list.
    pub fn first(accounts: &mut [Account]) -> &mut Content {
        accounts[0].groups[0].lists[0].content.get_or_insert_with(empty)
    }
}

impl Source for Fake {
    fn offers(&self) -> Vec<Offer> {
        vec![Offer { addon: "lists".to_string(), name: "Lists".to_string(), icon: "list".to_string() }]
    }

    fn accounts(&self, addon: &str) -> Vec<Arc<Account>> {
        self.shared.iter().filter(|a| a.key.addon == addon).cloned().collect()
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn in_view(&mut self, key: &Key, lists: &[String]) {
        self.seen.retain(|(k, _)| k != key);
        self.seen.push((key.clone(), lists.to_vec()));
    }

    fn refresh(&mut self, key: &Key) {
        self.refreshed.push(key.clone());
    }

    fn pack(&self, _addon: &str) -> Option<Arc<icon_pack::Pack>> {
        None
    }

    fn open_account(&mut self, key: &Key) {
        self.opened.push(key.clone());
    }

    /// Writes the request down; a test changes the data itself.
    fn change(&mut self, key: &Key, ask: Ask) -> Result<(), AskFail> {
        if let Some(fail) = &self.fail {
            return Err(fail.clone());
        }
        self.asked.push((key.clone(), ask));
        Ok(())
    }

    fn dismiss(&mut self, key: &Key) {
        self.dismissed.push(key.clone());
    }
}
