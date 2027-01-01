//! What the person asks of the waiting changes (EXT-598, EXT-599, EXT-601). Each request is one change on the disk, or takes one away;
//! a new one is always on the disk before an old one goes, so that no order of failures loses what was asked.

use super::changes::Changes;
use super::changes_undo::How;
use super::changes_value::{self as value, json_of, Target, FIELD, KIND, WAITING};
use super::kept::Stored;
use crate::list_model::{Ask, AskFail, ShownValue, State};
use crate::note_props::{format_timestamp, parse_timestamp};
use crate::waiting_changes as waiting;
use shale_source_protocol::{EntryState, ListEntry, ListValue, ValueState, MAX_LIST_RAW};

pub(super) fn fail(error: waiting::Error) -> AskFail {
    use waiting::Error as E;
    match error {
        E::Busy => AskFail::Busy,
        E::Full => AskFail::Full,
        E::TooBig => AskFail::Invalid,
        E::Gone | E::Changed { .. } => AskFail::Gone,
        E::Step | E::NotOldest => AskFail::NotYet,
        E::Blocked(_) | E::Unreadable(_) => AskFail::Unreadable,
        E::Io(text) => AskFail::NotSaved(text),
        E::Invalid | E::NotExact | E::NotAFolder(_) | E::NoFreeNumber | E::ReadBack(_) => AskFail::NotSaved(String::new()),
    }
}

/// Whether the change may have reached the server.
pub(super) fn may_have_left(change: &waiting::Change) -> bool {
    matches!(change.state, waiting::State::Sending | waiting::State::NotKnown { .. })
}

fn entries<'a>(stored: &'a Stored, list: &'a str) -> impl Iterator<Item = &'a ListEntry> {
    let lists = stored.groups.iter().flat_map(|g| g.lists.iter()).filter(move |l| l.id == list);
    lists.flat_map(|l| l.content.iter()).flat_map(|c| c.entries.iter())
}

/// What a change of an entry is worked out from.
struct Basis {
    /// the newest value: what "there is nothing to do" is judged by
    now: ListValue,
    /// what the change says was seen
    seen: ListValue,
    /// when the entry was added, as seen; none where it is not known
    added_at: Option<String>,
    label: String,
}

impl Basis {
    /// The newest value is the one seen; no time of adding is known.
    fn as_read(now: ListValue, label: String) -> Basis {
        Basis { seen: now.clone(), now, added_at: None, label }
    }
}

/// The value the row showed. The view holds the amount as a cleaned line: where that is the line of the entry as last read,
/// the server's own text is taken.
fn shown_value(shown: &ShownValue, read: &ListEntry) -> Result<ListValue, AskFail> {
    let state = match shown.state {
        State::Open => ValueState::Open,
        State::Done => ValueState::Done,
        State::Unknown => return Err(AskFail::NotPossible),
    };
    let same = |raw: &&str| shown.amount.as_deref() == Some(super::convert::line(raw, MAX_LIST_RAW).as_str());
    let raw = read.amount.as_ref().map(|a| a.raw.as_str()).filter(same);
    Ok(value::value(state, raw.map(str::to_string).or_else(|| shown.amount.clone())))
}

/// The time of adding the row showed, in the words of the server where the entry as last read still has it.
fn shown_added_at(shown: &ShownValue, read: &ListEntry) -> Option<String> {
    let at = shown.added_at?;
    let same = read.added_at.clone().filter(|text| parse_timestamp(text) == Some(at));
    Some(same.unwrap_or_else(|| format_timestamp(at)))
}

/// The entry of this name, compared without case; an open one before a done one.
fn named<'a>(stored: &'a Stored, list: &'a str, name: &str) -> Option<&'a ListEntry> {
    let lower = name.to_lowercase();
    let same = |e: &&ListEntry| e.name.to_lowercase() == lower;
    entries(stored, list).filter(same).find(|e| e.state == EntryState::Open).or_else(|| entries(stored, list).find(same))
}

impl Changes {
    pub fn ask(&mut self, ask: Ask, stored: &Stored) -> Result<(), AskFail> {
        let gives_up = matches!(ask, Ask::Discard { .. } | Ask::KeepTheirs { .. } | Ask::PutAside { .. });
        if self.no_write().is_some() && !gives_up {
            return Err(AskFail::NotWritable);
        }
        self.reload();
        match ask {
            Ask::Done { list, entry, seen } => self.tick_off(&list, &entry, &seen, stored),
            Ask::PutBack { list, entry, seen } => self.put_back(&list, &entry, &seen, stored),
            Ask::Amount { list, entry, amount, seen } => self.set_amount(&list, &entry, &amount, &seen, stored),
            Ask::Add { list, name, amount } => self.add(&list, &name, amount.as_deref(), stored),
            Ask::Undo => self.take_back_last(),
            Ask::SendAgain { change } => self.send_again(&change),
            Ask::KeepTheirs { change } => self.keep_theirs(&change),
            Ask::TakeMine { change, amount } => self.take_mine(&change, amount.as_deref(), stored),
            Ask::Choose { change, candidate } => self.choose(&change, &candidate),
            Ask::Discard { change } => self.give_up(&change),
            Ask::PutAside { file } => self.put_aside(&file),
        }
    }

    /// The changes of a target that wait, oldest first.
    pub(super) fn chain(&self, target: &Target) -> Vec<waiting::Change> {
        let text = target.text();
        self.listing.changes.iter().filter(|c| c.target == text && c.state != waiting::State::Done).cloned().collect()
    }

    fn by_id(&self, id: &str) -> Result<waiting::Change, AskFail> {
        self.listing.changes.iter().find(|c| c.id == id && c.state != waiting::State::Done).cloned().ok_or(AskFail::Gone)
    }

    fn target_of(&self, list: &str, entry: &str) -> Target {
        match entry.strip_prefix(WAITING) {
            Some(name) => Target::added(&self.server, list, name),
            None => Target::of_entry(&self.server, list, entry),
        }
    }

    /// What a change of an entry is worked out from. While a change of the person's own waits or was just taken, that is what
    /// the server holds after it; else what was read last is the newest value, and the value seen is what the row showed
    /// when the person acted (EXT-602).
    fn basis(&self, target: &Target, stored: &Stored, shown: Option<&ShownValue>) -> Result<Basis, AskFail> {
        if let Some(last) = self.chain(target).last() {
            return Ok(Basis::as_read(value::after(last).ok_or(AskFail::NotPossible)?, last.label.clone()));
        }
        if let Some(check) = self.newest_check(target) {
            return Ok(Basis::as_read(check.wanted.clone(), check.name.clone()));
        }
        let entry = entries(stored, &target.list).find(|e| Some(&e.id) == target.entry.as_ref()).ok_or(AskFail::Gone)?;
        let state = match entry.state {
            EntryState::Open => ValueState::Open,
            EntryState::Done => ValueState::Done,
            EntryState::Other(_) => return Err(AskFail::NotPossible),
        };
        let now = value::value(state, entry.amount.as_ref().map(|a| a.raw.clone()));
        let Some(shown) = shown else { return Ok(Basis::as_read(now, entry.name.clone())) };
        Ok(Basis { seen: shown_value(shown, entry)?, added_at: shown_added_at(shown, entry), now, label: entry.name.clone() })
    }

    /// Writes a new change. It is on the disk when this returns it, and only then shown and sent.
    pub(super) fn put(&mut self, target: &Target, label: &str, seen: &ListValue, wanted: &ListValue) -> Result<waiting::Change, AskFail> {
        self.put_kept(target, label, seen, None, wanted)
    }

    /// [`Changes::put`] with the time the entry was added, as seen.
    fn put_kept(&mut self, target: &Target, label: &str, seen: &ListValue, added_at: Option<&str>, wanted: &ListValue) -> Result<waiting::Change, AskFail> {
        value::protocol(target, label, seen, wanted).ok_or(AskFail::Invalid)?;
        let new = waiting::NewChange {
            owner: self.addon.clone(),
            account: self.account.clone(),
            target: target.text(),
            field: FIELD.to_string(),
            kind: KIND.to_string(),
            label: label.to_string(),
            seen: value::kept(seen, added_at),
            wanted: json_of(wanted),
        };
        let change = self.store.add(new, self.clock).map_err(fail)?;
        self.reload();
        self.pace.refresh();
        Ok(change)
    }

    pub(super) fn locked(&mut self) -> Result<(), AskFail> {
        self.lock().map_err(fail)
    }

    /// Takes one change away, into the trash of the folder.
    pub(super) fn drop_change(&mut self, change: &waiting::Change) -> Result<(), AskFail> {
        self.locked()?;
        let gone = self.sender.as_ref().map(|s| s.discard(change));
        self.reload();
        gone.unwrap_or(Err(waiting::Error::Busy)).map(drop).map_err(fail)
    }

    fn put_made(&mut self, target: &Target, label: &str, seen: &ListValue, added_at: Option<&str>, wanted: &ListValue) -> Result<(), AskFail> {
        let change = self.put_kept(target, label, seen, added_at, wanted)?;
        self.note(&change, How::Change);
        Ok(())
    }

    fn tick_off(&mut self, list: &str, entry: &str, shown: &ShownValue, stored: &Stored) -> Result<(), AskFail> {
        let target = self.target_of(list, entry);
        if target.entry.is_none() {
            return self.withdraw(&target);
        }
        let basis = self.basis(&target, stored, Some(shown))?;
        match (&basis.now.state, &basis.seen.state) {
            (ValueState::Done, _) => Ok(()),
            (ValueState::Open, ValueState::Open) => self.put_made(&target, &basis.label, &basis.seen, basis.added_at.as_deref(), &value::value(ValueState::Done, None)),
            _ => Err(AskFail::NotPossible),
        }
    }

    fn put_back(&mut self, list: &str, entry: &str, shown: &ShownValue, stored: &Stored) -> Result<(), AskFail> {
        let target = self.target_of(list, entry);
        if target.entry.is_none() {
            return if self.chain(&target).is_empty() { Err(AskFail::Gone) } else { Ok(()) };
        }
        let basis = self.basis(&target, stored, Some(shown))?;
        match (&basis.now.state, &basis.seen.state) {
            (ValueState::Open, _) => Ok(()),
            (ValueState::Done | ValueState::Absent, ValueState::Done | ValueState::Absent) => self.put_made(&target, &basis.label, &basis.seen, None, &value::value(ValueState::Open, basis.seen.amount.clone())),
            _ => Err(AskFail::NotPossible),
        }
    }

    fn set_amount(&mut self, list: &str, entry: &str, amount: &str, shown: &ShownValue, stored: &Stored) -> Result<(), AskFail> {
        let target = self.target_of(list, entry);
        let amount = Some(amount.trim().to_string()).filter(|a| !a.is_empty());
        if target.entry.is_none() {
            let label = self.chain(&target).last().map(|c| c.label.clone()).ok_or(AskFail::Gone)?;
            return self.replace_added(&target, &label, amount);
        }
        let basis = self.basis(&target, stored, Some(shown))?;
        if basis.now.state != ValueState::Open || basis.seen.state != ValueState::Open {
            return Err(AskFail::NotPossible);
        }
        // the text the box was opened with is no change either, also when somebody else changed the amount meanwhile
        if basis.now.amount == amount || basis.seen.amount == amount {
            return Ok(());
        }
        self.put_made(&target, &basis.label, &basis.seen, None, &value::value(ValueState::Open, amount))
    }

    fn add(&mut self, list: &str, name: &str, amount: Option<&str>, stored: &Stored) -> Result<(), AskFail> {
        if !stored.has_list(list) {
            return Err(AskFail::Gone);
        }
        let name = name.trim();
        if name.is_empty() {
            return Err(AskFail::Invalid);
        }
        let amount = amount.map(str::trim).filter(|a| !a.is_empty()).map(str::to_string);
        let target = Target::added(&self.server, list, name);
        if let Some(last) = self.chain(&target).last() {
            if amount.is_none() || value::after(last).is_some_and(|v| v.amount == amount) {
                return Ok(());
            }
            return self.replace_added(&target, name, amount);
        }
        let absent = value::value(ValueState::Absent, None);
        let wanted = value::value(ValueState::Open, amount.clone());
        let there = named(stored, list, name).map(|e| e.id.clone()).or_else(|| self.added_id(list, name));
        let Some(there) = there else { return self.put_made(&target, name, &absent, None, &wanted) };
        let entry = Target::of_entry(&self.server, list, &there);
        let Basis { seen, label, .. } = self.basis(&entry, stored, None)?;
        match seen.state {
            ValueState::Done => self.put_made(&entry, &label, &seen, None, &value::value(ValueState::Open, amount.or_else(|| seen.amount.clone()))),
            ValueState::Open if amount.is_none() || amount == seen.amount => Ok(()),
            ValueState::Open if !self.chain(&entry).is_empty() => self.put_made(&entry, &label, &seen, None, &wanted),
            // it is there with another amount: the add-on says so, and the person is asked (EXT-601)
            _ => self.put_made(&target, name, &absent, None, &wanted),
        }
    }

    /// Another amount for an entry that so far exists only as a waiting `add`: the new one on the disk first, then the old ones go.
    fn replace_added(&mut self, target: &Target, label: &str, amount: Option<String>) -> Result<(), AskFail> {
        let chain = self.chain(target);
        let (Some(first), Some(last)) = (chain.first(), chain.last()) else { return Err(AskFail::Gone) };
        if chain.iter().any(may_have_left) {
            return Err(AskFail::NotYet);
        }
        self.locked()?;
        let before = value::after(last).and_then(|v| v.amount);
        if before == amount {
            return Ok(());
        }
        let seen = value::value_of(&first.seen).ok_or(AskFail::NotPossible)?;
        let new = self.put(target, label, &seen, &value::value(ValueState::Open, amount))?;
        for old in &chain {
            // one that stays is seen and sent first; the new one then asks: nothing is lost
            let _ = self.drop_change(old);
            self.renamed(&old.id, &new);
        }
        self.note(&new, How::Replaced(before));
        Ok(())
    }

    /// Ticking off an entry that was added and has not left yet takes the `add` back.
    fn withdraw(&mut self, target: &Target) -> Result<(), AskFail> {
        let chain = self.chain(target);
        let Some(last) = chain.last() else { return Err(AskFail::Gone) };
        if chain.iter().any(may_have_left) {
            return Err(AskFail::NotYet);
        }
        for change in chain.iter().rev() {
            self.drop_change(change)?;
        }
        self.note(last, How::Withdrawn);
        Ok(())
    }

    fn send_again(&mut self, id: &str) -> Result<(), AskFail> {
        let change = self.by_id(id)?;
        if value::Target::of(&change).is_none_or(|t| t.server != self.server) {
            return Err(AskFail::NotPossible);
        }
        self.locked()?;
        let sent = self.sender.as_ref().map(|s| s.send_again(&change));
        self.reload();
        sent.unwrap_or(Err(waiting::Error::Busy)).map_err(fail)?;
        self.unhalt();
        Ok(())
    }

    fn keep_theirs(&mut self, id: &str) -> Result<(), AskFail> {
        let change = self.by_id(id)?;
        self.locked()?;
        let kept = self.sender.as_ref().map(|s| s.keep_theirs(&change));
        self.reload();
        kept.unwrap_or(Err(waiting::Error::Busy)).map_err(fail)?;
        self.forget(id);
        Ok(())
    }

    /// The person wants their own value after all, or the amount `amount`.
    fn take_mine(&mut self, id: &str, amount: Option<&str>, stored: &Stored) -> Result<(), AskFail> {
        let change = self.by_id(id)?;
        let waiting::State::Different { now } = &change.state else { return Err(AskFail::NotYet) };
        let mut target = Target::of(&change).filter(|t| t.server == self.server).ok_or(AskFail::NotPossible)?;
        let now = value::value_of(now).ok_or(AskFail::NotPossible)?;
        let mut mine = value::value_of(&change.wanted).ok_or(AskFail::NotPossible)?;
        if let Some(amount) = amount {
            if mine.state != ValueState::Open {
                return Err(AskFail::NotPossible);
            }
            mine.amount = Some(amount.trim().to_string()).filter(|a| !a.is_empty());
        } else if value::protocol(&target, &change.label, &now, &mine).is_some() {
            return self.send_mine(&change);
        }
        if target.entry.is_none() && now.state == ValueState::Open {
            let name = target.name.clone().unwrap_or_default();
            let entry = named(stored, &target.list, &name).ok_or(AskFail::CannotFind)?;
            target = Target::of_entry(&self.server, &target.list, &entry.id);
        }
        if mine == now {
            return self.keep_theirs(id);
        }
        self.locked()?;
        let new = self.put(&target, &change.label, &now, &mine)?;
        self.renamed(id, &new);
        self.drop_change(&change)
    }

    fn send_mine(&mut self, change: &waiting::Change) -> Result<(), AskFail> {
        self.locked()?;
        let taken = self.sender.as_ref().map(|s| s.take_mine(change));
        self.reload();
        let new = taken.unwrap_or(Err(waiting::Error::Busy)).map_err(fail)?;
        self.renamed(&change.id, &new);
        self.pace.refresh();
        Ok(())
    }

    fn choose(&mut self, id: &str, candidate: &str) -> Result<(), AskFail> {
        let change = self.by_id(id)?;
        let waiting::State::Different { now } = &change.state else { return Err(AskFail::NotYet) };
        let found = value::choices(now).and_then(|all| all.into_iter().find(|c| c.id == candidate)).ok_or(AskFail::Gone)?;
        let target = Target::of(&change).filter(|t| t.server == self.server).ok_or(AskFail::NotPossible)?;
        let wanted = value::value_of(&change.wanted).ok_or(AskFail::NotPossible)?;
        self.locked()?;
        let new = self.put(&Target::added(&self.server, &target.list, &found.name), &found.name, &value::value(ValueState::Absent, None), &wanted)?;
        self.renamed(id, &new);
        self.drop_change(&change)
    }

    fn give_up(&mut self, id: &str) -> Result<(), AskFail> {
        let change = self.by_id(id)?;
        self.drop_change(&change)?;
        self.forget(id);
        Ok(())
    }

    fn put_aside(&mut self, file: &str) -> Result<(), AskFail> {
        let bad = self.listing.unreadable.iter().find(|u| u.path.display().to_string() == file).cloned().ok_or(AskFail::Gone)?;
        self.locked()?;
        let aside = self.sender.as_ref().map(|s| s.put_aside(&self.addon, &self.account, &bad));
        self.reload();
        aside.unwrap_or(Err(waiting::Error::Busy)).map(drop).map_err(fail)
    }
}
