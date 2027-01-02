//! The question below an entry that somebody else changed (EXT-601): both values side by side and one
//! row for each answer, so that arrows and Enter reach them. Keep theirs stands first.

use super::adding;
use super::rows::Extra;
use super::text;
use crate::i18n::{tr, tr_args};
use crate::list_model::*;

/// A value as words: ticked off, not in the list, the amount.
pub fn value(v: &Value) -> String {
    let amount = v.amount.as_deref().map(text::clean).filter(|a| !a.is_empty());
    match v.state {
        None => tr("shared-lists-not-in-list"),
        Some(State::Done) => match amount {
            Some(amount) => format!("{} · {amount}", text::state(State::Done)),
            None => text::state(State::Done),
        },
        Some(_) => amount.unwrap_or_else(|| tr("shared-lists-no-amount")),
    }
}

fn choice(words: String, ask: Ask) -> Extra {
    Extra::Choice(words, ask)
}

/// The words of the question and of the two usual answers.
fn words_of(mine: &PendingChange, now: &Value) -> (String, String, String) {
    if mine.op == Op::Done && now.state == Some(State::Open) {
        // the same amount on both sides: it is the time of adding that differs (KOW-009)
        let question = if now.amount == mine.seen.amount { tr("shared-lists-added-again") } else { tr("shared-lists-still-needed") };
        (question, tr("shared-lists-still-needed-keep"), tr("shared-lists-still-needed-take"))
    } else if mine.op == Op::Amount && now.state == Some(State::Done) {
        (tr("shared-lists-put-back-question"), tr("shared-lists-put-back-keep"), tr("shared-lists-put-back-take"))
    } else {
        (tr("shared-lists-changed-there"), tr("shared-lists-keep-theirs"), tr("shared-lists-take-mine"))
    }
}

fn different(entry: &Entry, mine: &PendingChange, now: &Value, writable: bool) -> Vec<Extra> {
    let (question, keep, take) = words_of(mine, now);
    let mut theirs = tr_args("shared-lists-theirs", &[("value", &value(now))]);
    if let Some(who) = entry.added_by.as_deref().filter(|who| !text::clean(who).is_empty()) {
        theirs = format!("{theirs} · {}", text::added_by(who));
    }
    let yours = tr_args("shared-lists-yours", &[("value", &value(&mine.wanted))]);
    let change = mine.id.clone();
    let mut out = vec![Extra::Words(question), Extra::Sides(theirs, yours), choice(keep, Ask::KeepTheirs { change: change.clone() })];
    if !writable {
        return out;
    }
    out.push(choice(take, Ask::TakeMine { change: change.clone(), amount: None }));
    let both = now.amount.as_deref().zip(mine.wanted.amount.as_deref()).filter(|_| mine.wanted.state == Some(State::Open) && now.state == Some(State::Open));
    if let Some(sum) = both.and_then(|(theirs, mine)| adding::add_up(theirs, mine)) {
        let words = tr_args("shared-lists-add-up", &[("amount", &sum)]);
        out.push(Extra::Choice(words, Ask::TakeMine { change, amount: Some(sum) }));
    }
    out
}

fn which_one(mine: &PendingChange, found: &[Candidate], writable: bool) -> Vec<Extra> {
    let change = mine.id.clone();
    let mut out = vec![Extra::Words(tr("shared-lists-which-one"))];
    if writable {
        let chosen = |c: &Candidate| Extra::Choice(text::name(&c.name), Ask::Choose { change: change.clone(), candidate: c.id.clone() });
        out.extend(found.iter().map(chosen));
    }
    out.push(choice(tr("shared-lists-discard"), Ask::Discard { change }));
    out
}

/// The rows below `entry`; none when nothing has to be asked.
pub fn question(entry: &Entry, waiting: &Waiting) -> Vec<Extra> {
    let Some(pending) = &entry.pending else { return Vec::new() };
    let Some(mine) = waiting.changes.iter().find(|c| c.id == pending.change) else { return Vec::new() };
    let writable = waiting.no_write.is_none();
    match &pending.status {
        Status::Different { now } => different(entry, mine, now, writable),
        Status::Choose(found) => which_one(mine, found, writable),
        _ => Vec::new(),
    }
}
