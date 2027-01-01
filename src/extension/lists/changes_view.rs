//! What the view sees of the waiting changes (EXT-599): each in the account's list of them, and on its entry the value wanted. A reading that
//! comes in never removes or hides one. A change the server took stays on its entry until its reading is in.

use super::changes::Changes;
use super::changes_value::{self as value, Target};
use super::convert::line;
use super::kept::Stored;
use crate::list_model as view;
use crate::waiting_changes as waiting;
use shale_source_protocol::{ChangeOp, ValueState, MAX_LIST_NAME, MAX_LIST_RAW};

fn file_why(why: &waiting::Why) -> view::FileWhy {
    match why {
        waiting::Why::Link => view::FileWhy::Link,
        waiting::Why::NotAFile => view::FileWhy::NotAFile,
        waiting::Why::TooBig => view::FileWhy::TooBig,
        waiting::Why::Io(text) => view::FileWhy::Io(text.clone()),
        waiting::Why::Damaged => view::FileWhy::Damaged,
        waiting::Why::Newer => view::FileWhy::Newer,
        waiting::Why::WrongPlace => view::FileWhy::WrongPlace,
        waiting::Why::BadName => view::FileWhy::BadName,
    }
}

impl Changes {
    pub fn overlay(&self, account: &mut view::Account, stored: &Stored) {
        let open = self.listing.changes.iter().filter(|c| c.state != waiting::State::Done);
        account.waiting = view::Waiting {
            no_write: self.no_write(),
            changes: open.filter_map(|c| self.shown(c, stored)).collect(),
            unreadable: self.listing.unreadable.iter().map(|u| view::BadFile { file: u.path.display().to_string(), why: file_why(&u.why) }).collect(),
            notices: self.notices.clone(),
            other_sends: self.busy,
            can_undo: !self.undo.is_empty(),
        };
        // what was taken is older than what waits, so that added entries keep their order
        self.mark_taken(account);
        self.mark_entries(account);
    }

    /// Puts on an entry the value the server took and no reading has shown yet, unless a change of it waits.
    fn mark_taken(&self, account: &mut view::Account) {
        for check in &self.checks {
            let target = check.now_about();
            if !self.newest_check(&target).is_some_and(|newest| std::ptr::eq(newest, check)) {
                continue;
            }
            let texts = [target.text(), Target::added(&self.server, &target.list, &check.name).text()];
            if self.listing.changes.iter().any(|c| c.state != waiting::State::Done && texts.contains(&c.target)) {
                continue;
            }
            let pending = view::EntryPending { wanted: value::view_value(&check.wanted), status: view::Status::Sending, change: check.made.clone(), count: 1 };
            put_on(account, &target, &check.name, pending);
        }
    }

    fn status(&self, change: &waiting::Change, target: &Target) -> view::Status {
        if target.server != self.server {
            return view::Status::OtherAddress;
        }
        match &change.state {
            waiting::State::Waiting | waiting::State::Done => view::Status::Waiting,
            waiting::State::Sending => view::Status::Sending,
            waiting::State::NotKnown { seen_there } => view::Status::NotKnown { can_send_again: *seen_there },
            waiting::State::Refused { reason } => view::Status::Refused(value::why_of(reason)),
            waiting::State::Different { now } => match (value::choices(now), value::value_of(now)) {
                (Some(found), _) => view::Status::Choose(found.into_iter().map(|c| view::Candidate { id: c.id, name: line(&c.name, MAX_LIST_NAME) }).collect()),
                (None, Some(now)) => view::Status::Different { now: value::view_value(&now) },
                (None, None) => view::Status::Different { now: view::Value { state: Some(view::State::Unknown), amount: None } },
            },
        }
    }

    fn shown(&self, change: &waiting::Change, stored: &Stored) -> Option<view::PendingChange> {
        let target = Target::of(change)?;
        let seen = value::value_of(&change.seen)?;
        let wanted = value::value_of(&change.wanted)?;
        let op = match value::protocol(&target, &change.label, &seen, &wanted).map(|c| c.op) {
            _ if target.entry.is_none() => view::Op::Add,
            Some(ChangeOp::Done) => view::Op::Done,
            Some(ChangeOp::Amount) => view::Op::Amount,
            _ if wanted.state == ValueState::Done => view::Op::Done,
            _ => view::Op::PutBack,
        };
        let list_name = stored.groups.iter().flat_map(|g| g.lists.iter()).find(|l| l.id == target.list).map(|l| line(&l.name, MAX_LIST_NAME));
        let status = self.status(change, &target);
        Some(view::PendingChange { id: change.id.clone(), list: target.list, list_name, name: line(&change.label, MAX_LIST_NAME), op, seen: value::view_value(&seen), wanted: value::view_value(&wanted), at: change.created, status })
    }

    /// Puts on each entry what waits for it; an entry that is not there yet, or not any more, is made.
    fn mark_entries(&self, account: &mut view::Account) {
        let mut targets: Vec<(&str, Vec<&waiting::Change>)> = Vec::new();
        for change in self.listing.changes.iter().filter(|c| c.state != waiting::State::Done) {
            match targets.iter_mut().find(|(t, _)| *t == change.target) {
                Some((_, chain)) => chain.push(change),
                None => targets.push((&change.target, vec![change])),
            }
        }
        for (_, chain) in targets {
            let (Some(oldest), Some(newest)) = (chain.first(), chain.last()) else { continue };
            let (Some(target), Some(wanted)) = (Target::of(oldest), value::after(newest)) else { continue };
            if target.server != self.server {
                continue;
            }
            let pending = view::EntryPending { wanted: value::view_value(&wanted), status: self.status(oldest, &target), change: oldest.id.clone(), count: chain.len() };
            put_on(account, &target, &newest.label, pending);
        }
    }
}

fn put_on(account: &mut view::Account, target: &Target, label: &str, pending: view::EntryPending) {
    let lists = account.groups.iter_mut().flat_map(|g| g.lists.iter_mut());
    if let Some(content) = lists.into_iter().find(|l| l.id == target.list).and_then(|l| l.content.as_mut()) {
        mark(content, target, label, pending);
    }
}

fn mark(content: &mut view::Content, target: &Target, label: &str, pending: view::EntryPending) {
    let at = match &target.entry {
        Some(id) => content.entries.iter().position(|e| &e.id == id),
        None => {
            let named = |e: &view::Entry| e.pending.is_none() && Some(e.name.to_lowercase()) == target.name;
            content.entries.iter().position(|e| named(e) && e.state == view::State::Open).or_else(|| content.entries.iter().position(named))
        }
    };
    match at {
        Some(at) => content.entries[at].pending = Some(pending),
        None => {
            let amount = pending.wanted.amount.as_deref().map(|a| view::Amount { raw: line(a, MAX_LIST_RAW), number: None });
            let state = pending.wanted.state.unwrap_or(view::State::Unknown);
            content.entries.push(view::Entry { id: target.shown_id(), name: line(label, MAX_LIST_NAME), state, amount, section: None, picture: None, added_by: None, added_at: None, done_at: None, pending: Some(pending) });
        }
    }
}
