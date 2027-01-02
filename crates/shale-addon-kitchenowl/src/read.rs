//! `lists/read` (KOW-017, KOW-018, KOW-023): one request for each household of the lists asked for, however many entries there are,
//! and none for a household that the overview right before has read.
//! Lists that would not fit the answer are left for later (EXT-563).

use crate::account::AccountConfig;
use crate::lists::{households, of_household};
use crate::net::{Failure, Net};
use crate::version;
use crate::wire::{self, Shopping};
use serde_json::Value;
use shale_source_protocol::{ListRead, ListsRead};
use std::collections::BTreeMap;

/// The most bytes of the lists of one answer, below the 1 MiB of EXT-563.
const MAX_ANSWER_BYTES: usize = 900_000;

/// The household and the number of a list's id.
pub(crate) fn parts(id: &str) -> Option<(u64, u64)> {
    let (household, list) = id.split_once('.')?;
    Some((household.parse().ok()?, list.parse().ok()?))
}

/// Asks for the people once when someone who added an entry is not known. Without them the entry names nobody.
fn learn_people(net: &dyn Net, account: &AccountConfig, list: &Shopping<'_>) {
    let ask = {
        let people = account.people();
        !people.asked && list.unknown_creator(&people.names)
    };
    if ask && households(net, account).is_err() {
        account.people().asked = true;
    }
}

/// One list from the answer about its household.
fn one(net: &dyn Net, account: &AccountConfig, id: &str, number: u64, answer: &Result<Value, Failure>) -> ListRead {
    let failed = |failure: &Failure| ListRead { id: id.to_string(), content: None, failed: Some(failure.failure()) };
    let answer = match answer {
        Ok(answer) => answer,
        Err(failure) => return failed(failure),
    };
    let lists = wire::shoppinglists(answer).unwrap_or_default();
    match lists.iter().find(|l| l.id == number) {
        Some(list) => {
            learn_people(net, account, list);
            let content = wire::content(list, &account.people().names);
            ListRead { id: id.to_string(), content: Some(content), failed: None }
        }
        None => failed(&Failure::Gone(None)),
    }
}

/// The lists of an answer as far as they fit, the others for later.
fn fill(net: &dyn Net, account: &AccountConfig, wanted: &[String]) -> Result<ListsRead, Failure> {
    let mut answers: BTreeMap<u64, Result<Value, Failure>> = account.take_answers().into_iter().map(|(household, answer)| (household, Ok(answer))).collect();
    let mut out = ListsRead { lists: Vec::new(), later: Vec::new(), failed: None };
    let mut bytes = 0;
    for id in wanted {
        if !out.later.is_empty() {
            out.later.push(id.clone());
            continue;
        }
        let read = match parts(id) {
            Some((household, number)) => {
                let answer = answers.entry(household).or_insert_with(|| of_household(net, account, household));
                if *answer == Err(Failure::RefusedKey) {
                    return Err(Failure::RefusedKey);
                }
                one(net, account, id, number, answer)
            }
            None => ListRead { id: id.clone(), content: None, failed: Some(Failure::Gone(None).failure()) },
        };
        let size = serde_json::to_string(&read).map_or(MAX_ANSWER_BYTES, |s| s.len());
        if !out.lists.is_empty() && bytes + size > MAX_ANSWER_BYTES {
            out.later.push(id.clone());
        } else {
            bytes += size;
            out.lists.push(read);
        }
    }
    Ok(out)
}

pub fn read(net: &dyn Net, account: &AccountConfig, wanted: &[String]) -> ListsRead {
    version::known(net, account).and_then(|_| fill(net, account, wanted)).unwrap_or_else(|failure| ListsRead { lists: Vec::new(), later: Vec::new(), failed: Some(failure.failure()) })
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
