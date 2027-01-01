//! `lists/look` and `lists/write` (EXT-595 to EXT-597, KOW-006, KOW-009, KOW-025, KOW-026): read right before, compare with what the
//! person saw, at most one writing request, then read again. When in doubt nothing is written.

use crate::account::AccountConfig;
use crate::call::{self, Call, Sent};
use crate::clean;
use crate::lists::of_household;
use crate::matching::{self, Found, Item};
use crate::net::{get, Failure, Net};
use crate::read::parts;
use crate::{amount, version, wire};
use serde_json::Value;
use shale_source_protocol::{ChangeOp, ListCandidate, ListChange, ListValue, ListsFailure, ListsLooked, ListsReason, ListsWritten, ValueState};
use shale_source_protocol::{MAX_LIST_CANDIDATES, MAX_LIST_NAME, MAX_LIST_RAW};

/// The longest name the server keeps whole (KOW-006).
const MAX_NAME: usize = 128;

/// The most items of a household that are compared.
pub const MAX_ITEMS: usize = 10_000;

/// What ends a change before its writing request is the answer itself.
type Step<T> = Result<T, ListsWritten>;

/// The entry asked for: by the number of its item, or a new one by its name in lower case.
enum Which {
    Id(u64),
    Name(String),
}

impl Which {
    fn is(&self, row: &Value) -> bool {
        match self {
            Which::Id(id) => row["id"].as_u64() == Some(*id),
            Which::Name(name) => row["name"].as_str().is_some_and(|n| n.trim().to_lowercase() == *name),
        }
    }
}

/// What is on a list and what was recently bought, as the server has it now.
struct Rows {
    open: Vec<Value>,
    recent: Vec<Value>,
}

/// The amount of a text as the reading code gives it, so that it compares with what the person saw.
fn normal(text: Option<&str>) -> Option<String> {
    text.and_then(amount::read).map(|a| a.raw)
}

fn value(state: ValueState, row: Option<&Value>) -> ListValue {
    ListValue { state, amount: normal(row.and_then(|r| r["description"].as_str())) }
}

impl Rows {
    fn value(&self, which: &Which) -> Option<ListValue> {
        if let Some(row) = self.open.iter().find(|r| which.is(r)) {
            return Some(value(ValueState::Open, Some(row)));
        }
        self.recent.iter().find(|r| which.is(r)).map(|row| value(ValueState::Done, Some(row)))
    }

    /// The id of the entry `which` stands for, as the host knows it.
    fn id(&self, which: &Which) -> Option<String> {
        let id = match which {
            Which::Id(id) => Some(*id),
            Which::Name(_) => self.open.iter().chain(&self.recent).find(|r| which.is(r)).and_then(|r| r["id"].as_u64()),
        };
        id.map(|id| id.to_string())
    }

    /// Whether the open entry was added at another time than the one seen, so it was ticked off and added again since
    /// (KOW-009). Where either time is not known, it was not.
    fn added_again(&self, which: &Which, seen: Option<&str>) -> bool {
        let there = self.open.iter().find(|r| which.is(r)).and_then(|r| wire::time(&r["created_at"]));
        seen.filter(|at| !at.is_empty()).zip(there).is_some_and(|(seen, there)| seen != there)
    }

    /// Whether the amount of an open entry is longer than what is compared.
    fn cut(&self, which: &Which) -> bool {
        let row = self.open.iter().find(|r| which.is(r));
        row.and_then(|r| r["description"].as_str()).is_some_and(|d| clean::line(d, usize::MAX).chars().count() > MAX_LIST_RAW)
    }
}

/// The list of a change.
struct Target<'a> {
    net: &'a dyn Net,
    account: &'a AccountConfig,
    household: u64,
    list: u64,
}

impl<'a> Target<'a> {
    fn of(net: &'a dyn Net, account: &'a AccountConfig, list: &str) -> Result<Target<'a>, Failure> {
        version::known(net, account)?;
        let (household, list) = parts(list).ok_or(Failure::Gone(None))?;
        Ok(Target { net, account, household, list })
    }

    fn rows(&self) -> Result<Rows, Failure> {
        let answer = of_household(self.net, self.account, self.household)?;
        let lists = answer.as_array().ok_or(Failure::NotKitchenOwl)?;
        let list = lists.iter().find(|l| l["id"].as_u64() == Some(self.list)).ok_or(Failure::Gone(None))?;
        let rows = |key: &str| list[key].as_array().cloned().ok_or(Failure::NotKitchenOwl);
        Ok(Rows { open: rows("items")?, recent: rows("recentItems")? })
    }

    /// All items of the household. One that cannot be read could be the one meant, so it fails the whole answer.
    fn items(&self) -> Result<Vec<Item>, Failure> {
        let url = self.account.base.api(&format!("household/{}/item", self.household));
        let answer = get(self.net, &self.account.id, url).map_err(Failure::of_household)?;
        let items = answer.as_array().ok_or(Failure::NotKitchenOwl)?;
        if items.len() > MAX_ITEMS {
            return Err(Failure::TooBig);
        }
        let item = |v: &Value| Some(Item { id: v["id"].as_u64()?, name: v["name"].as_str()?.to_string() });
        items.iter().map(item).collect::<Option<Vec<_>>>().ok_or(Failure::NotKitchenOwl)
    }

    /// The value of now (KOW-026): a known item that is not on the list is done, an unknown one absent.
    fn value_of(&self, rows: &Rows, which: &Which) -> Result<ListValue, Failure> {
        if let Some(found) = rows.value(which) {
            return Ok(found);
        }
        let known = match which {
            Which::Id(id) => self.items()?.iter().any(|i| i.id == *id),
            Which::Name(_) => false,
        };
        Ok(value(if known { ValueState::Done } else { ValueState::Absent }, None))
    }

    /// Sends the one writing request and reads again: "ok" is never believed. With `named`, a done change says
    /// which entry it ended in (for an `add`, which names none).
    fn send(&self, request: Call<'_>, which: &Which, wanted: &ListValue, named: bool) -> ListsWritten {
        match call::send(self.net, self.account, request) {
            Sent::Answered => {}
            Sent::Refused(failure) => return ListsWritten::Refused { failed: failure.failure() },
            Sent::NotSent => return ListsWritten::NotSent,
            Sent::NotKnown => return ListsWritten::NotKnown,
        }
        match self.rows().and_then(|rows| Ok((self.value_of(&rows, which)?, rows))) {
            // ticking off wants the state only, the amount stays with the bought thing
            Ok((now, rows)) if now == *wanted || (now.state == ValueState::Done && wanted.state == ValueState::Done) => ListsWritten::Done { entry: named.then(|| rows.id(which)).flatten() },
            Ok((now, _)) => ListsWritten::Different { now },
            Err(_) => ListsWritten::NotKnown,
        }
    }
}

/// A refusal of the add-on itself; the host has the words for the reason.
fn refused(reason: ListsReason) -> ListsWritten {
    ListsWritten::Refused { failed: ListsFailure { reason, text: None } }
}

/// A failure before the writing request left.
fn before(failure: Failure) -> ListsWritten {
    match failure {
        Failure::Offline | Failure::Certificate => ListsWritten::NotSent,
        Failure::TooBig => refused(ListsReason::TooMany),
        other => ListsWritten::Refused { failed: other.failure() },
    }
}

/// An entry that is open already: without an amount wanted, or with the same, there is nothing to do.
fn open_already(now: ListValue, wanted: &ListValue, entry: Option<String>) -> ListsWritten {
    if wanted.amount.is_none() || now.amount == wanted.amount {
        ListsWritten::Done { entry }
    } else {
        ListsWritten::Different { now }
    }
}

/// The name of an item as it can be sent: letter for letter, when the server then finds this item and no other. The server compares
/// ignoring case only, cuts a long name and strips spaces.
fn sendable<'i>(items: &[Item], item: &'i Item) -> Step<&'i str> {
    let name = item.name.as_str();
    let lower = name.to_lowercase();
    let twin = items.iter().any(|o| o.id != item.id && o.name.trim().to_lowercase() == lower);
    if twin || name != name.trim() || name.chars().count() > MAX_NAME {
        Err(refused(ListsReason::NameNotClear))
    } else {
        Ok(name)
    }
}

fn candidates(fits: &[&Item]) -> ListsWritten {
    let shown = |item: &&Item| {
        let name = clean::line(&item.name, MAX_LIST_NAME);
        ListCandidate { id: item.id.to_string(), name: if name.is_empty() { format!("#{}", item.id) } else { name } }
    };
    ListsWritten::Choose { candidates: fits.iter().take(MAX_LIST_CANDIDATES).map(shown).collect() }
}

/// The amount wanted, as it was typed (KOW-007); None for an empty one.
fn typed_amount(change: &ListChange) -> Option<&str> {
    change.wanted.amount.as_deref().filter(|a| normal(Some(a)).is_some())
}

fn add(target: &Target<'_>, change: &ListChange, wanted: &ListValue) -> Step<ListsWritten> {
    let typed = change.name.as_deref().unwrap_or_default().trim();
    if typed.chars().count() > MAX_NAME {
        return Err(refused(ListsReason::NameTooLong));
    }
    let rows = target.rows().map_err(before)?;
    let items = target.items().map_err(before)?;
    let (name, which) = match matching::find(&items, typed) {
        Found::Several(fits) => return Ok(candidates(&fits)),
        Found::One(item) => {
            let which = Which::Id(item.id);
            if let Some(now) = rows.value(&which).filter(|v| v.state == ValueState::Open) {
                return Ok(open_already(now, wanted, Some(item.id.to_string())));
            }
            (sendable(&items, item)?, which)
        }
        Found::Nothing => (typed, Which::Name(typed.to_lowercase())),
    };
    let request = Call::Add { list: target.list, name, amount: typed_amount(change) };
    Ok(target.send(request, &which, wanted, true))
}

/// The number of an entry's id, only as this add-on writes it.
fn number(entry: Option<&str>) -> Result<u64, Failure> {
    let entry = entry.unwrap_or_default();
    entry.parse::<u64>().ok().filter(|n| n.to_string() == entry).ok_or(Failure::Gone(None))
}

fn reopen(target: &Target<'_>, change: &ListChange, id: u64, wanted: &ListValue) -> Step<ListsWritten> {
    let items = target.items().map_err(before)?;
    let item = items.iter().find(|i| i.id == id).ok_or_else(|| before(Failure::Gone(None)))?;
    let request = Call::Add { list: target.list, name: sendable(&items, item)?, amount: typed_amount(change) };
    Ok(target.send(request, &Which::Id(id), wanted, false))
}

/// `done`, `amount` and `reopen`: the entry is there by its number.
fn of_entry(target: &Target<'_>, change: &ListChange, wanted: &ListValue) -> Step<ListsWritten> {
    let id = number(change.entry.as_deref()).map_err(before)?;
    let which = Which::Id(id);
    let rows = target.rows().map_err(before)?;
    let now = target.value_of(&rows, &which).map_err(before)?;
    let seen = ListValue { state: change.seen.state.clone(), amount: normal(change.seen.amount.as_deref()) };
    let there = match &change.op {
        ChangeOp::Done if now.state == ValueState::Done => return Ok(ListsWritten::Done { entry: None }),
        ChangeOp::Amount if now == *wanted => return Ok(ListsWritten::Done { entry: None }),
        ChangeOp::Reopen if now.state == ValueState::Open => return Ok(open_already(now, wanted, None)),
        // the server forgets the amount of a bought thing after 20 newer ones; another amount is somebody's later change
        ChangeOp::Reopen if now.amount.is_none() => now.state == seen.state,
        // an entry ticked off and added again since may look the same, and is not the one seen
        ChangeOp::Done => now == seen && !rows.added_again(&which, change.seen_added_at.as_deref()),
        _ => now == seen,
    };
    if !there {
        return Ok(ListsWritten::Different { now });
    }
    match &change.op {
        ChangeOp::Done => {
            let request = Call::TickOff { list: target.list, item: id, at: target.net.now_millis() };
            Ok(target.send(request, &which, wanted, false))
        }
        ChangeOp::Amount if rows.cut(&which) => Err(refused(ListsReason::AmountTooLong)),
        ChangeOp::Amount => {
            let request = Call::Amount { list: target.list, item: id, text: typed_amount(change).unwrap_or_default() };
            Ok(target.send(request, &which, wanted, false))
        }
        // an item that is not there has no name to send
        ChangeOp::Reopen if now.state == ValueState::Done => reopen(target, change, id, wanted),
        _ => Err(before(Failure::Gone(None))),
    }
}

/// `lists/write`.
pub fn write(net: &dyn Net, account: &AccountConfig, change: &ListChange) -> ListsWritten {
    let wanted = ListValue { state: change.wanted.state.clone(), amount: normal(change.wanted.amount.as_deref()) };
    let target = match Target::of(net, account, &change.list) {
        Ok(target) => target,
        Err(failure) => return before(failure),
    };
    let done = match &change.op {
        ChangeOp::Add => add(&target, change, &wanted),
        _ => of_entry(&target, change, &wanted),
    };
    // what an overview read before the change is not shown after it
    account.take_answers();
    done.unwrap_or_else(|answer| answer)
}

/// The value of now, and for an `add` that fits one known thing the id of that.
fn now_of(net: &dyn Net, account: &AccountConfig, change: &ListChange) -> Result<(ListValue, Option<String>), Failure> {
    let target = Target::of(net, account, &change.list)?;
    let rows = target.rows()?;
    if change.op != ChangeOp::Add {
        return Ok((target.value_of(&rows, &Which::Id(number(change.entry.as_deref())?))?, None));
    }
    let items = target.items()?;
    Ok(match matching::find(&items, change.name.as_deref().unwrap_or_default()) {
        Found::One(item) => (rows.value(&Which::Id(item.id)).unwrap_or_else(|| value(ValueState::Done, None)), Some(item.id.to_string())),
        // several or none: sending again asks the person or makes the item
        Found::Several(_) | Found::Nothing => (value(ValueState::Absent, None), None),
    })
}

/// `lists/look`: reads only.
pub fn look(net: &dyn Net, account: &AccountConfig, change: &ListChange) -> ListsLooked {
    match now_of(net, account, change) {
        Ok((now, entry)) => ListsLooked { now: Some(now), failed: None, entry },
        Err(failure) => ListsLooked { now: None, failed: Some(failure.failure()), entry: None },
    }
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
