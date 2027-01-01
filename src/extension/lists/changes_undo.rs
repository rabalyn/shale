//! Taking back (EXT-600): the changes the person made in this run of Shale, newest first. One that still waits is discarded; one that is
//! done gets the opposite change, which is compared with the server like any other, so that a change of somebody else is never undone.

use super::changes::Changes;
use super::changes_ask::may_have_left;
use super::changes_value::{self as value, Target};
use crate::list_model::AskFail;
use crate::waiting_changes as waiting;
use shale_source_protocol::{ListValue, ValueState};

/// How a change of the person came about.
#[derive(Clone, Debug)]
pub enum How {
    Change,
    /// It took the place of a waiting `add` that had this amount.
    Replaced(Option<String>),
    /// A waiting `add` was taken back by ticking it off.
    Withdrawn,
}

/// One thing the person did.
#[derive(Clone, Debug)]
pub struct Made {
    /// The id of its change; for a withdrawn `add` the one it had.
    pub id: String,
    pub target: Target,
    pub name: String,
    pub seen: ListValue,
    pub wanted: ListValue,
    pub how: How,
    /// The id the server gave an added entry, once a reading showed it.
    pub entry: Option<String>,
}

/// The values of the change that undoes one from `seen` to `wanted`.
fn opposite(seen: &ListValue, wanted: &ListValue) -> (ListValue, ListValue) {
    match (&seen.state, &wanted.state) {
        (ValueState::Open, ValueState::Done) => (value::value(ValueState::Done, seen.amount.clone()), value::value(ValueState::Open, seen.amount.clone())),
        (ValueState::Open, _) => (wanted.clone(), seen.clone()),
        _ => (value::value(ValueState::Open, wanted.amount.clone()), value::value(ValueState::Done, None)),
    }
}

impl Changes {
    pub(super) fn note(&mut self, change: &waiting::Change, how: How) {
        let (Some(target), Some(seen), Some(wanted)) = (Target::of(change), value::value_of(&change.seen), value::value_of(&change.wanted)) else { return };
        let entry = target.entry.clone();
        self.undo.push(Made { id: change.id.clone(), target, name: change.label.clone(), seen, wanted, how, entry });
    }

    /// A change took the place of another one: what was made then is this one now.
    pub(super) fn renamed(&mut self, old: &str, new: &waiting::Change) {
        let (Some(target), Some(seen), Some(wanted)) = (Target::of(new), value::value_of(&new.seen), value::value_of(&new.wanted)) else { return };
        for made in self.undo.iter_mut().filter(|m| m.id == old) {
            made.id = new.id.clone();
            made.entry = target.entry.clone();
            (made.target, made.name, made.seen, made.wanted) = (target.clone(), new.label.clone(), seen.clone(), wanted.clone());
        }
    }

    /// A change was given up: there is nothing of it to take back.
    pub(super) fn forget(&mut self, id: &str) {
        self.undo.retain(|m| m.id != id);
    }

    pub(super) fn take_back_last(&mut self) -> Result<(), AskFail> {
        let made = self.undo.last().cloned().ok_or(AskFail::NothingToUndo)?;
        let at = self.undo.len() - 1;
        let waits = self.listing.changes.iter().find(|c| c.id == made.id && c.state != waiting::State::Done).cloned();
        match (&made.how, waits) {
            (How::Withdrawn, _) => {
                if !self.chain(&made.target).is_empty() {
                    return Err(AskFail::NotPossible);
                }
                let new = self.put(&made.target, &made.name, &made.seen, &made.wanted)?;
                // what was done to the entry before it was taken back is that of the new change
                self.renamed(&made.id, &new);
            }
            (_, Some(change)) => self.take_back_waiting(&made, &change)?,
            (_, None) => self.take_back_done(&made)?,
        }
        self.undo.remove(at);
        Ok(())
    }

    fn take_back_waiting(&mut self, made: &Made, change: &waiting::Change) -> Result<(), AskFail> {
        if may_have_left(change) {
            return Err(AskFail::NotYet);
        }
        if let How::Replaced(before) = &made.how {
            self.locked()?;
            let seen = value::value_of(&change.seen).ok_or(AskFail::NotPossible)?;
            let new = self.put(&made.target, &made.name, &seen, &value::value(ValueState::Open, before.clone()))?;
            self.renamed(&made.id, &new);
            // the entry at `at` was renamed with the rest and is removed by the caller
        }
        self.drop_change(change)
    }

    fn take_back_done(&mut self, made: &Made) -> Result<(), AskFail> {
        // which entry the server made for an added one is taken from a reading, never guessed
        let entry = made.target.entry.clone().or_else(|| made.entry.clone()).ok_or(AskFail::CannotFind)?;
        let target = Target::of_entry(&made.target.server, &made.target.list, &entry);
        let (seen, wanted) = match &made.how {
            How::Replaced(before) => (made.wanted.clone(), value::value(ValueState::Open, before.clone())),
            _ => opposite(&made.seen, &made.wanted),
        };
        if target.server != self.server {
            return Err(AskFail::NotPossible);
        }
        self.put(&target, &made.name, &seen, &wanted).map(drop)
    }
}
