//! `lists/overview` (KOW-017, KOW-023): the households of the person and their shopping lists.

use crate::account::AccountConfig;
use crate::net::{get, Failure, Net};
use crate::version;
use crate::wire::{self, Household};
use serde_json::Value;
use shale_source_protocol::{ListGroup, ListHead, ListsOverview, MAX_LISTS};
use std::collections::BTreeMap;

/// The households of the person; their people are remembered, for who added an entry.
pub fn households(net: &dyn Net, account: &AccountConfig) -> Result<Vec<Household>, Failure> {
    let answer = get(net, &account.id, account.base.api("household"))?;
    let households = wire::households(&answer).ok_or(Failure::NotKitchenOwl)?;
    let mut people = account.people();
    people.asked = true;
    people.names = households.iter().flat_map(|h| h.people.iter().cloned()).collect();
    Ok(households)
}

/// The one request that reads the lists of a household with what is on them.
pub fn of_household(net: &dyn Net, account: &AccountConfig, household: u64) -> Result<Value, Failure> {
    let tail = format!("household/{household}/shoppinglist?recent_limit={}", wire::MAX_RECENT);
    let answer = get(net, &account.id, account.base.api(&tail)).map_err(Failure::of_household)?;
    if answer.is_array() {
        Ok(answer)
    } else {
        Err(Failure::NotKitchenOwl)
    }
}

/// The id of a list: its household and its number, so that reading it needs no earlier overview.
pub fn list_id(household: u64, list: u64) -> String {
    format!("{household}.{list}")
}

/// The group of a household with at most `room` lists; its answer goes into `answers`. A refused token fails the whole account.
fn group(net: &dyn Net, account: &AccountConfig, household: Household, room: usize, answers: &mut BTreeMap<u64, Value>) -> Result<ListGroup, Failure> {
    let id = household.id;
    let mut group = ListGroup { id: id.to_string(), name: household.name, lists: Vec::new(), failed: None };
    match of_household(net, account, id) {
        Ok(answer) => {
            group.lists = wire::shoppinglists(&answer).unwrap_or_default().iter().take(room).map(|l| ListHead { id: list_id(id, l.id), name: l.name(), url: None }).collect();
            answers.insert(id, answer);
        }
        Err(Failure::RefusedKey) => return Err(Failure::RefusedKey),
        Err(failure) => group.failed = Some(failure.failure()),
    }
    Ok(group)
}

fn groups(net: &dyn Net, account: &AccountConfig) -> Result<Vec<ListGroup>, Failure> {
    account.take_answers();
    version::ask(net, account)?;
    let mut room = MAX_LISTS;
    let mut answers = BTreeMap::new();
    let mut groups = Vec::new();
    for household in households(net, account)? {
        let group = group(net, account, household, room, &mut answers)?;
        room -= group.lists.len();
        groups.push(group);
    }
    account.keep_answers(answers);
    Ok(groups)
}

pub fn overview(net: &dyn Net, account: &AccountConfig) -> ListsOverview {
    match groups(net, account) {
        Ok(groups) => ListsOverview { groups, failed: None },
        Err(failure) => ListsOverview { groups: Vec::new(), failed: Some(failure.failure()) },
    }
}

#[cfg(test)]
#[path = "lists_tests.rs"]
mod tests;
