//! What a request does to the made-up lists of [`super::demo`]: it is applied at once, in memory.

use crate::list_model::*;

fn content<'a>(account: &'a mut Account, list: &str) -> Result<&'a mut Content, AskFail> {
    let lists = account.groups.iter_mut().flat_map(|g| g.lists.iter_mut());
    lists.into_iter().find(|l| l.id == list).and_then(|l| l.content.as_mut()).ok_or(AskFail::Gone)
}

/// Gives the entry `entry` a state, an amount or both; its waiting change is answered by that.
fn set(account: &mut Account, list: &str, entry: &str, state: Option<State>, amount: Option<&str>) -> Result<(), AskFail> {
    let found = content(account, list)?.entries.iter_mut().find(|e| e.id == entry).ok_or(AskFail::Gone)?;
    if let Some(state) = state {
        found.state = state;
    }
    if let Some(amount) = amount {
        found.amount = (!amount.trim().is_empty()).then(|| Amount { raw: amount.trim().to_string(), number: None });
    }
    let answered = found.pending.take().map(|p| p.change);
    account.waiting.changes.retain(|c| Some(&c.id) != answered.as_ref());
    Ok(())
}

fn add(account: &mut Account, list: &str, name: String, amount: Option<String>) -> Result<(), AskFail> {
    let entries = &mut content(account, list)?.entries;
    let id = format!("new{}", entries.len());
    let amount = amount.map(|raw| Amount { raw, number: None });
    entries.push(Entry { id, name, state: State::Open, amount, section: None, picture: None, added_by: None, added_at: None, done_at: None, pending: None });
    Ok(())
}

/// Takes the waiting change `id` away, keeping theirs, or giving the entry `amount` first.
fn answer(account: &mut Account, id: &str, mine: Option<Option<String>>) -> Result<(), AskFail> {
    let at = account.waiting.changes.iter().position(|c| c.id == id).ok_or(AskFail::Gone)?;
    let change = account.waiting.changes.remove(at);
    let now = match &change.status {
        Status::Different { now } => now.clone(),
        _ => change.seen.clone(),
    };
    let amount = match mine {
        Some(other) => other.or(change.wanted.amount),
        None => now.amount,
    };
    let lists = account.groups.iter_mut().flat_map(|g| g.lists.iter_mut());
    let entries = lists.filter(|l| l.id == change.list).filter_map(|l| l.content.as_mut()).flat_map(|c| c.entries.iter_mut());
    for entry in entries.into_iter().filter(|e| e.pending.as_ref().is_some_and(|p| p.change == id)) {
        entry.pending = None;
        entry.amount = amount.clone().map(|raw| Amount { raw, number: None });
    }
    Ok(())
}

pub(super) fn apply(account: &mut Account, ask: Ask) -> Result<(), AskFail> {
    match ask {
        Ask::Done { list, entry, .. } => set(account, &list, &entry, Some(State::Done), None),
        Ask::PutBack { list, entry, .. } => set(account, &list, &entry, Some(State::Open), None),
        Ask::Amount { list, entry, amount, .. } => set(account, &list, &entry, None, Some(&amount)),
        Ask::Add { list, name, amount } => add(account, &list, name, amount),
        Ask::KeepTheirs { change } | Ask::Discard { change } => answer(account, &change, None),
        Ask::TakeMine { change, amount } => answer(account, &change, Some(amount)),
        Ask::SendAgain { .. } | Ask::Choose { .. } | Ask::PutAside { .. } => Err(AskFail::NotPossible),
        Ask::Undo => Err(AskFail::NothingToUndo),
    }
}
