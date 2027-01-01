//! Everything that alters a change that is there. It needs the lock of the folder (EXT-591), so two
//! programs never alter the same file, and every step reads the file again first.

use super::files::{self, io_error};
use super::model::{Change, Error, Outcome, Recovery, State, Unreadable, MAX_CHANGE};
#[cfg(test)]
use super::model::{Next, TakenBack};
use super::states;
use super::store::Store;
use crate::fsutil::{self, Replaced};
use serde_json::Value;
#[cfg(test)]
use std::collections::HashSet;
use std::io;
use std::path::PathBuf;

/// The one program that sends, as long as this value lives.
pub struct Sender {
    store: Store,
    _lock: fsutil::FileLock,
}

impl Sender {
    pub(super) fn new(store: Store, lock: fsutil::FileLock) -> Sender {
        Sender { store, _lock: lock }
    }

    /// What may be sent now: for each target its oldest open change, if that one waits (EXT-587).
    #[cfg(test)]
    pub fn next_to_send(&self, owner: &str, account: &str) -> Result<Next, Error> {
        let listing = self.store.list(owner, account)?;
        if !listing.unreadable.is_empty() {
            return Ok(Next::Blocked(listing.unreadable));
        }
        let mut targets = HashSet::new();
        let oldest = listing.changes.into_iter().filter(|c| c.state != State::Done && targets.insert(c.target.clone()));
        Ok(Next::Send(oldest.filter(|c| c.state == State::Waiting).collect()))
    }

    /// Note on the disk that `had` is being sent. Only after `Ok` may the first byte leave.
    pub fn begin(&self, had: &Change) -> Result<Change, Error> {
        if had.state != State::Waiting {
            return Err(Error::Step);
        }
        let listing = self.store.list(&had.owner, &had.account)?;
        if !listing.unreadable.is_empty() {
            return Err(Error::Blocked(listing.unreadable));
        }
        let oldest = listing.changes.iter().find(|c| c.state != State::Done && c.target == had.target);
        if oldest.is_some_and(|c| c.number < had.number) {
            return Err(Error::NotOldest);
        }
        self.step(had, State::Sending)
    }

    /// What became of a change that was being sent. A `Done` change is removed.
    pub fn outcome(&self, had: &Change, outcome: Outcome) -> Result<Change, Error> {
        if had.state != State::Sending {
            return Err(Error::Step);
        }
        match outcome {
            Outcome::Done => self.finish(had),
            Outcome::NotSent => self.step(had, State::Waiting),
            Outcome::Refused(reason) => self.step(had, State::Refused { reason }),
            Outcome::Different(now) => self.differs(had, now),
            Outcome::Lost => self.step(had, State::NotKnown { seen_there: false }),
        }
    }

    /// The server's value `now`, looked at for a change whose answer was lost. `may_repeat`: the
    /// kind does no harm when it is done twice.
    pub fn looked(&self, had: &Change, now: Value, may_repeat: bool) -> Result<Change, Error> {
        let State::NotKnown { seen_there } = had.state else { return Err(Error::Step) };
        if now == had.wanted {
            self.finish(had)
        } else if now != had.seen {
            self.differs(had, now)
        } else if may_repeat {
            self.step(had, State::Waiting)
        } else if seen_there {
            self.current(had)?;
            Ok(had.clone())
        } else {
            self.step(had, State::NotKnown { seen_there: true })
        }
    }

    /// The person wants their own value: the server's value of now is the one seen from here on
    /// (EXT-589).
    pub fn take_mine(&self, had: &Change) -> Result<Change, Error> {
        let State::Different { now } = &had.state else { return Err(Error::Step) };
        let new = Change { seen: now.clone(), state: State::Waiting, ..had.clone() };
        if files::encode(&new)?.len() > MAX_CHANGE {
            return Err(Error::TooBig);
        }
        self.write(had, new)
    }

    /// The person keeps the server's value: the change is discarded.
    pub fn keep_theirs(&self, had: &Change) -> Result<PathBuf, Error> {
        if !matches!(had.state, State::Different { .. }) {
            return Err(Error::Step);
        }
        self.discard(had)
    }

    /// The person sends a change again that the server refused (a new token may have come) or that
    /// a look found not to have arrived.
    pub fn send_again(&self, had: &Change) -> Result<Change, Error> {
        if !matches!(had.state, State::Refused { .. } | State::NotKnown { seen_there: true }) {
            return Err(Error::Step);
        }
        self.step(had, State::Waiting)
    }

    /// The person gives a change up: its file goes to the trash folder (EXT-588). Not while it is
    /// being sent.
    pub fn discard(&self, had: &Change) -> Result<PathBuf, Error> {
        if had.state == State::Sending {
            return Err(Error::Step);
        }
        let (path, _) = self.current(had)?;
        files::to_trash(&self.store.folder, &files::parts(&had.owner, &had.account)?, &path)
    }

    /// The person puts a file aside that cannot be read, so that the account goes on (EXT-590).
    pub fn put_aside(&self, owner: &str, account: &str, file: &Unreadable) -> Result<PathBuf, Error> {
        // only what is unreadable now, in this account's folder
        if !self.store.list(owner, account)?.unreadable.iter().any(|u| u.path == file.path) {
            return Err(Error::Changed { kept: None });
        }
        files::to_trash(&self.store.folder, &files::parts(owner, account)?, &file.path)
    }

    /// The start-up check: what was being sent when a program ended is `NotKnown`, and a done change
    /// whose file stayed is removed. Call it before the first `begin` of this sender.
    pub fn recover(&self, owner: &str, account: &str) -> Result<Recovery, Error> {
        let mut out = Recovery::default();
        for change in self.store.list(owner, account)?.changes {
            let done = match change.state {
                State::Sending => self.step(&change, State::NotKnown { seen_there: false }).map(|c| out.not_known.push(c)),
                State::Done => self.remove(&change),
                _ => Ok(()),
            };
            if let Err(e) = done {
                out.failed.push((change.number, e));
            }
        }
        Ok(out)
    }

    /// Take `had` back (EXT-592). `label` is the text of the opposite change.
    #[cfg(test)]
    pub fn take_back(&self, had: &Change, label: &str, now: i64) -> Result<TakenBack, Error> {
        match had.state {
            State::Done => self.store.opposite(had, label, now).map(|c| TakenBack::Waits(Box::new(c))),
            State::Sending | State::NotKnown { .. } => Err(Error::Step),
            State::Waiting | State::Refused { .. } | State::Different { .. } => self.discard(had).map(TakenBack::Discarded),
        }
    }

    fn differs(&self, had: &Change, now: Value) -> Result<Change, Error> {
        if !serde_json::to_vec(&now).is_ok_and(|b| b.len() <= MAX_CHANGE) {
            return Err(Error::TooBig);
        }
        self.step(had, State::Different { now })
    }

    /// `had` reached the server. When `Done` cannot be written (a full disk), removing the file is
    /// the same step.
    fn finish(&self, had: &Change) -> Result<Change, Error> {
        match self.step(had, State::Done) {
            Ok(done) => {
                // a file that stays says `Done` and is never sent
                let _ = self.remove(&done);
                Ok(done)
            }
            Err(Error::Io(_)) => {
                self.remove(had)?;
                Ok(Change { state: State::Done, ..had.clone() })
            }
            Err(e) => Err(e),
        }
    }

    fn step(&self, had: &Change, to: State) -> Result<Change, Error> {
        self.write(had, Change { state: to, ..had.clone() })
    }

    /// The path and bytes of the file of `had`, only while it still says exactly that.
    fn current(&self, had: &Change) -> Result<(PathBuf, Vec<u8>), Error> {
        let [o, a] = files::parts(&had.owner, &had.account)?;
        let dir = files::existing_folder(&self.store.folder, &[&o, &a])?.ok_or(Error::Gone)?;
        let path = dir.join(format!("{}.json", had.number));
        let unreadable = |why| Error::Unreadable(Unreadable { path: path.clone(), why });
        let bytes = files::read_bytes(&path).map_err(unreadable)?.ok_or(Error::Gone)?;
        if files::parse(&bytes, had.number, &had.owner, &had.account).map_err(unreadable)? != *had {
            return Err(Error::Changed { kept: None });
        }
        Ok((path, bytes))
    }

    /// Replace the file of `had` with `new`, in one step.
    fn write(&self, had: &Change, new: Change) -> Result<Change, Error> {
        if !states::allowed(&had.state, &new.state) {
            return Err(Error::Step);
        }
        let (path, old) = self.current(had)?;
        let bytes = files::encode(&new)?;
        match fsutil::replace_existing_if_unchanged_in(&self.store.folder, &path, &old, &bytes) {
            Ok(Replaced::Done) => Ok(new),
            Ok(Replaced::Changed { kept }) => Err(Error::Changed { kept }),
            Ok(Replaced::Swapped { theirs }) => Err(Error::Changed { kept: Some(theirs) }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Error::Gone),
            Err(e) => Err(io_error(e)),
        }
    }

    fn remove(&self, had: &Change) -> Result<(), Error> {
        let (path, bytes) = self.current(had)?;
        match fsutil::remove_if_unchanged_in(&self.store.folder, &path, &bytes) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Error::Changed { kept: None }),
            Err(e) => Err(io_error(e)),
        }
    }
}
