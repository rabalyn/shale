//! Adding and listing, which every program may do.

use super::files::{self, io_error};
use super::model::{Change, Error, Listing, NewChange, State, MAX_CHANGE, MAX_CHANGES, VERSION};
use super::sender::Sender;
use crate::fsutil;
use std::path::{Path, PathBuf};

/// The waiting changes below one folder. It keeps nothing in memory: the files are the truth.
#[derive(Clone, Debug)]
pub struct Store {
    pub(super) folder: PathBuf,
}

impl Store {
    pub fn new(folder: impl Into<PathBuf>) -> Store {
        Store { folder: folder.into() }
    }

    /// The changes of an account and the files that cannot be read. An error is never "nothing".
    pub fn list(&self, owner: &str, account: &str) -> Result<Listing, Error> {
        let [o, a] = files::parts(owner, account)?;
        match files::existing_folder(&self.folder, &[&o, &a])? {
            Some(dir) => files::load(&dir, owner, account),
            None => Ok(Listing::default()),
        }
    }

    /// Write a new waiting change (EXT-584). Only after `Ok` may it be sent or shown as waiting.
    pub fn add(&self, new: NewChange, now: i64) -> Result<Change, Error> {
        if new.target.is_empty() {
            return Err(Error::Invalid);
        }
        let [o, a] = files::parts(&new.owner, &new.account)?;
        let dir = files::made_folder(&self.folder, &[&o, &a])?;
        if files::count(&dir)? >= MAX_CHANGES {
            return Err(Error::Full);
        }
        let number = files::claim(&dir)?;
        let change = Change {
            version: VERSION,
            id: crate::random::random_hex(16),
            number,
            owner: new.owner,
            account: new.account,
            target: new.target,
            field: new.field,
            kind: new.kind,
            label: new.label,
            seen: new.seen,
            wanted: new.wanted,
            created: now,
            state: State::Waiting,
        };
        write_new(&dir, &change)?;
        files::tidy_claims(&dir, number);
        Ok(change)
    }

    /// The change that undoes one that is done (EXT-592): seen is what was written, wanted is what
    /// was there before.
    #[cfg(test)]
    pub fn opposite(&self, done: &Change, label: &str, now: i64) -> Result<Change, Error> {
        if done.state != State::Done {
            return Err(Error::Step);
        }
        let new = NewChange {
            owner: done.owner.clone(),
            account: done.account.clone(),
            target: done.target.clone(),
            field: done.field.clone(),
            kind: done.kind.clone(),
            label: label.to_string(),
            seen: done.wanted.clone(),
            wanted: done.seen.clone(),
        };
        self.add(new, now)
    }

    /// The lock of the folder, which whoever sends or alters a change holds (EXT-591).
    pub fn sender(&self) -> Result<Sender, Error> {
        let root = files::made_folder(&self.folder, &[])?;
        let lock = root.join(files::LOCK);
        fsutil::ensure_no_links(&root, &lock).map_err(io_error)?;
        match fsutil::try_lock_file(&lock).map_err(io_error)? {
            Some(held) => Ok(Sender::new(self.clone(), held)),
            None => Err(Error::Busy),
        }
    }
}

/// Make the file of `change` new and read it back.
fn write_new(dir: &Path, change: &Change) -> Result<(), Error> {
    let bytes = files::encode(change)?;
    if bytes.len() > MAX_CHANGE {
        return Err(Error::TooBig);
    }
    let path = dir.join(format!("{}.json", change.number));
    fsutil::create_new_private(&path, &bytes).map_err(io_error)?;
    match files::read_bytes(&path) {
        Ok(Some(back)) if back == bytes => Ok(()),
        // the program that sends may have taken it already
        Ok(Some(back)) if files::parse(&back, change.number, &change.owner, &change.account).is_ok_and(|c| c.id == change.id) => Ok(()),
        // what is there stays: nothing is moved or removed that this program does not understand
        _ => Err(Error::ReadBack(path)),
    }
}
