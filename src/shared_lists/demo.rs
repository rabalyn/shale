//! Made-up shared lists for `--view shared-lists` and its pictures: the people Anna, Ben, Carl and Dana, two lists, no server
//! and no add-on; the pictures come from the pack the caller read. Nothing is read and nothing goes out.

use crate::i18n::Unit::{self, Kg, Piece, G, L};
use crate::icon_pack::Pack;
use crate::list_model::*;
use std::sync::Arc;

/// The id of the made-up add-on.
pub const ADDON: &str = "demo";

/// A time the pictures show: it does not move with the clock.
const READ_AT: i64 = 1_790_000_000;

pub struct Demo {
    account: Arc<Account>,
    generation: u64,
    pack: Option<Arc<Pack>>,
}

/// An entry of the long list: name, amount (empty for none) and its unit, section, the name of its picture, who added it.
type Row = (&'static str, &'static str, Unit, &'static str, &'static str, &'static str);

const SECTIONS: [(&str, &str); 6] = [("fruit", "Fruit and vegetables"), ("bread", "Bread and cereals"), ("cold", "Cold shelf"), ("pantry", "Pantry"), ("drinks", "Drinks"), ("home", "Household")];

const SHOPPING: [Row; 36] = [
    ("Apples", "6", Piece, "fruit", "apple", "Anna"),
    ("Bananas", "5", Piece, "fruit", "banana", "Ben"),
    ("Carrots", "500", G, "fruit", "carrot", "Anna"),
    ("Tomatoes", "1", Kg, "fruit", "tomato", "Carl"),
    ("Potatoes", "2", Kg, "fruit", "potato", "Dana"),
    ("Onions", "", Piece, "fruit", "onion", "Anna"),
    ("Garlic", "", Piece, "fruit", "garlic", "Ben"),
    ("Lettuce", "1", Piece, "fruit", "lettuce", "Dana"),
    ("Cucumber", "2", Piece, "fruit", "cucumber", "Carl"),
    ("Mushrooms", "250", G, "fruit", "mushroom", "Anna"),
    ("Broccoli", "1", Piece, "fruit", "broccoli", "Ben"),
    ("Bread", "1", Piece, "bread", "bread", "Anna"),
    ("Oat flakes", "750", G, "bread", "cereal", "Dana"),
    ("Flour", "1", Kg, "bread", "flour", "Carl"),
    ("Butter", "250", G, "cold", "butter", "Anna"),
    ("Cheese", "300", G, "cold", "cheese", "Ben"),
    ("Yogurt", "4", Piece, "cold", "yogurt", "Dana"),
    ("Eggs", "10", Piece, "cold", "eggs", "Anna"),
    ("Tofu", "400", G, "cold", "tofu", "Carl"),
    ("Pasta", "1", Kg, "pantry", "pasta", "Ben"),
    ("Olive oil", "0.5", L, "pantry", "olive_oil", "Anna"),
    ("Honey", "1", Piece, "pantry", "honey", "Dana"),
    ("Strawberry jam", "", Piece, "pantry", "jam", "Carl"),
    ("Ketchup", "1", Piece, "pantry", "ketchup", "Ben"),
    ("Sugar", "1", Kg, "pantry", "sugar", "Anna"),
    ("Something sweet for the long journey on Saturday, whatever looks good", "", Piece, "pantry", "cookies", "Dana"),
    ("Water", "6", Piece, "drinks", "water", "Carl"),
    ("Peppermint tea", "2", Piece, "drinks", "tea", "Anna"),
    ("Orange juice", "2", L, "drinks", "", "Ben"),
    ("Toilet paper", "1", Piece, "home", "toilet_paper", "Dana"),
    ("Soap", "2", Piece, "home", "soap", "Anna"),
    ("Toothpaste", "1", Piece, "home", "toothpaste", "Ben"),
    ("Sponges", "3", Piece, "home", "sponge", "Carl"),
    ("Bin bags", "", Piece, "home", "trash_bag", "Dana"),
    ("Candles", "4", Piece, "", "candle", "Anna"),
    ("Something without a picture", "", Piece, "", "", "Ben"),
];

/// What was bought recently: the name and its picture.
const BOUGHT: [(&str, &str); 4] = [("Oranges", "orange"), ("Grapes", "grapes"), ("Shampoo", "shampoo"), ("Avocado", "avocado")];

fn entry(id: String, name: &str, amount: Option<(&str, Unit)>, who: &str) -> Entry {
    let amount = amount.map(|(n, unit)| Amount { raw: crate::i18n::amount(n, unit), number: Some((n.to_string(), unit)) });
    Entry { id, name: name.to_string(), state: State::Open, amount, section: None, picture: None, added_by: Some(who.to_string()), added_at: Some(READ_AT), done_at: None, pending: None }
}

fn list(id: &str, name: &str, content: Content) -> List {
    List { id: id.to_string(), name: name.to_string(), url: None, content: Some(content), read_at: Some(READ_AT), failed: None }
}

/// A text that is there, or none for an empty one.
fn some(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

fn shopping() -> Content {
    let open = SHOPPING.iter().enumerate().map(|(i, (name, amount, unit, section, picture, who))| {
        let amount = (!amount.is_empty()).then_some((*amount, *unit));
        Entry { section: some(section), picture: some(picture), ..entry(format!("e{i}"), name, amount, who) }
    });
    let bought = BOUGHT.iter().enumerate().map(|(i, (name, picture))| Entry { state: State::Done, picture: some(picture), added_by: None, added_at: None, ..entry(format!("b{i}"), name, None, "") });
    let sections = SECTIONS.map(|(id, name)| Section { id: id.to_string(), name: name.to_string() }).to_vec();
    Content { sections, entries: open.chain(bought).collect(), more: 0 }
}

fn trip() -> Content {
    let entries = vec![entry("t1".to_string(), "Tent", Some(("1", Piece)), "Dana"), entry("t2".to_string(), "Map", None, "Anna"), entry("t3".to_string(), "Sun cream", None, "Ben")];
    Content { sections: Vec::new(), entries, more: 0 }
}

/// One change that waits to be sent and one that somebody else got in the way of, so that the pictures show them.
fn waiting(content: &mut Content) -> Waiting {
    let value = |amount: &str| Value { state: Some(State::Open), amount: Some(amount.to_string()) };
    let change = |id: &str, name: &str, seen: &str, wanted: &str, status: Status| PendingChange {
        id: id.to_string(),
        list: "l1".to_string(),
        list_name: Some("Shopping".to_string()),
        name: name.to_string(),
        op: Op::Amount,
        seen: value(seen),
        wanted: value(wanted),
        at: READ_AT,
        status,
    };
    let there = Value { state: Some(State::Open), amount: Some("8".to_string()) };
    let changes = vec![change("c1", "Bananas", "5", "7", Status::Waiting), change("c2", "Apples", "6", "10", Status::Different { now: there })];
    for c in &changes {
        if let Some(entry) = content.entries.iter_mut().find(|e| e.name == c.name) {
            entry.pending = Some(EntryPending { wanted: c.wanted.clone(), status: c.status.clone(), change: c.id.clone(), count: 1 });
        }
    }
    Waiting { changes, ..Waiting::default() }
}

impl Demo {
    /// The made-up lists, with the pictures of `pack` when there is one.
    pub fn new(pack: Option<Pack>) -> Demo {
        let mut lists = vec![list("l1", "Shopping", shopping()), list("l2", "Trip", trip())];
        let waiting = lists[0].content.as_mut().map(waiting).unwrap_or_default();
        let group = Group { id: "g1".to_string(), name: "Flat".to_string(), failed: None, lists };
        let key = Key { addon: ADDON.to_string(), account: "anna".to_string() };
        let account = Account { key, source: "Demo lists".to_string(), name: "Anna".to_string(), groups: vec![group], read_at: Some(READ_AT), reading: false, failed: None, waiting };
        Demo { account: Arc::new(account), generation: 1, pack: pack.map(Arc::new) }
    }
}

impl Source for Demo {
    fn offers(&self) -> Vec<Offer> {
        vec![Offer { addon: ADDON.to_string(), name: "Demo lists".to_string(), icon: "shopping-cart".to_string() }]
    }

    fn accounts(&self, addon: &str) -> Vec<Arc<Account>> {
        (addon == ADDON).then(|| self.account.clone()).into_iter().collect()
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn in_view(&mut self, _: &Key, _: &[String]) {}

    fn refresh(&mut self, _: &Key) {}

    fn pack(&self, _: &str) -> Option<Arc<Pack>> {
        self.pack.clone()
    }

    fn open_account(&mut self, _: &Key) {}

    /// Done at once, in memory: nothing waits and nothing goes out.
    fn change(&mut self, _: &Key, ask: Ask) -> Result<(), AskFail> {
        super::demo_change::apply(Arc::make_mut(&mut self.account), ask)?;
        self.generation += 1;
        Ok(())
    }
}
