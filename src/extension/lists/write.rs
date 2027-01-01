//! One change and one look, as the host asks them (EXT-593 to EXT-597): [`write`] runs `lists/write` with the one permit to write, and types what came back,
//! trusting its own broker over the helper about whether anything left; [`look`] runs `lists/look`, which has no permit and can write nothing. Neither waits.
//!
//! The caller keeps one change of an account out at a time and runs no look of that account meanwhile; the clock that says an answer is late is the caller's.

use super::round::parsed;
use super::Link;
use crate::extension::host::Pending;
use crate::extension::net::NetService;
use crate::extension::net_write::WritePermit;
use serde_json::Value;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ListCandidate, ListChange, ListValue, ListsChangeParams, ListsFailure, ListsLooked, ListsWritten, LISTS_LOOK, LISTS_WRITE};
use std::time::Duration;

/// How a change ended (EXT-595).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The wanted value is there; for an `add` the id of the entry, where the add-on names it.
    Done(Option<String>),
    /// Someone else changed it, and this is the value of now.
    Different(ListValue),
    Refused(ListsFailure),
    /// Certain that no writing request left.
    NotSent,
    /// A writing request may have left.
    NotKnown,
    /// Several known things fit the name of an `add`; nothing was written.
    Choose(Vec<ListCandidate>),
}

enum State {
    Out(Pending, WritePermit),
    Over(Outcome),
}

/// A change that was asked. Dropping it ends its permit.
pub struct Writing {
    change: ListChange,
    state: State,
}

impl Writing {
    /// The outcome, once the add-on answered.
    pub fn poll(&mut self) -> Option<Outcome> {
        let answer = match &self.state {
            State::Over(outcome) => return Some(outcome.clone()),
            State::Out(pending, _) => pending.wait(Duration::ZERO)?,
        };
        Some(self.end(answer.ok()))
    }

    /// Takes the answer as late: the permit ends now.
    pub fn give_up(&mut self) -> Outcome {
        self.end(None)
    }

    fn end(&mut self, answer: Option<Value>) -> Outcome {
        let outcome = match std::mem::replace(&mut self.state, State::Over(Outcome::NotSent)) {
            State::Over(outcome) => outcome,
            // the permit ends before its use is read, so nothing can use it after
            State::Out(_, permit) => outcome_of(&self.change, answer, permit.end()),
        };
        self.state = State::Over(outcome.clone());
        outcome
    }
}

/// The typed result of an answer (EXT-595): `used` is what the broker knows.
fn outcome_of(change: &ListChange, answer: Option<Value>, used: bool) -> Outcome {
    let lost = if used { Outcome::NotKnown } else { Outcome::NotSent };
    match answer.and_then(parsed::<ListsWritten>).filter(|a| a.answers(change).is_ok()) {
        Some(ListsWritten::Done { entry }) => Outcome::Done(entry),
        Some(ListsWritten::Different { now }) => Outcome::Different(now),
        Some(ListsWritten::Refused { failed }) => Outcome::Refused(failed),
        // "nothing was written" cannot be true of a used permit
        Some(ListsWritten::Choose { candidates }) if !used => Outcome::Choose(candidates),
        Some(ListsWritten::Choose { .. } | ListsWritten::NotSent | ListsWritten::NotKnown | ListsWritten::Other) | None => lost,
    }
}

/// Asks for `change` of `account`. `negotiated`: the running helper and the host both list `shared-lists-write`. Without it, without a form in the manifest, with
/// a change that is not valid or with another change of the account out, nothing is asked and the outcome is `NotSent`.
pub fn write(link: &dyn Link, net: &NetService, negotiated: bool, account: &str, change: &ListChange) -> Writing {
    let state = match ask_params(negotiated, account, change).and_then(|params| net.permit_write(account).map(|permit| (params, permit))) {
        Some((params, permit)) => {
            link.allow_account(account);
            State::Out(link.request(LISTS_WRITE, params), permit)
        }
        None => State::Over(Outcome::NotSent),
    };
    Writing { change: change.clone(), state }
}

fn ask_params(negotiated: bool, account: &str, change: &ListChange) -> Option<Value> {
    let params = ListsChangeParams { account: account.to_string(), change: change.clone() };
    (negotiated && params.validate().is_ok()).then(|| serde_json::to_value(&params).ok()).flatten()
}

/// What a look found (EXT-597).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Looked {
    /// The value of now; for an `add` with the id of the entry it is of, where the add-on names it.
    Now(ListValue, Option<String>),
    Failed(ListsFailure),
    /// Not asked, or no usable answer.
    Unanswered,
}

/// A look that was asked.
pub struct Looking {
    out: Result<Pending, Looked>,
}

impl Looking {
    /// What was found, once the add-on answered.
    pub fn poll(&mut self) -> Option<Looked> {
        let answer = match &self.out {
            Err(over) => return Some(over.clone()),
            Ok(pending) => pending.wait(Duration::ZERO)?,
        };
        let looked = match answer.ok().and_then(parsed::<ListsLooked>) {
            Some(ListsLooked { now: Some(now), entry, .. }) => Looked::Now(now, entry),
            Some(ListsLooked { failed: Some(failed), .. }) => Looked::Failed(failed),
            _ => Looked::Unanswered,
        };
        self.out = Err(looked.clone());
        Some(looked)
    }
}

/// Asks for the value of now of what `change` of `account` names; it has no permit, so it can cause no writing request.
pub fn look(link: &dyn Link, negotiated: bool, account: &str, change: &ListChange) -> Looking {
    let out = match ask_params(negotiated, account, change) {
        Some(params) => {
            link.allow_account(account);
            Ok(link.request(LISTS_LOOK, params))
        }
        None => Err(Looked::Unanswered),
    };
    Looking { out }
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
