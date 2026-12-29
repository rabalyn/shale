//! The namespaced layer over the keyring (EXT-049, ADR-0056 decision 14.2): a secret of a source
//! is named `shale-addon/<addon-id>/<account>/<name>`, whatever the source (a built-in one under
//! the addon id `shale`, an extension under its own id), so two sources never share an entry and
//! one id can be listed, cleared and left alone as a whole.
//!
//! Only the host reads these entries (EXT-018): this module is not part of the protocol, there is no
//! `secret/get` for an extension, and the host adds a secret to a connection itself.
//!
//! The entries Shale kept before the layer (`shale-mail`, `shale-social`, `shale-caldav`,
//! `shale-matrix`) are still found: a lookup that finds nothing under the new name reads the old
//! one, writes it under the new name (read back, as every store does) and only then clears the old
//! entry, so a keyring that refuses the new entry keeps the secret where it was.

use super::{backend, NoAnswer};
use crate::registry::{Error, Key};
use crate::secret::Secret;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

/// The most characters of an account.
const MAX_ACCOUNT: usize = 512;

/// The entry `name`, or that the keyring did not answer. No legacy entry is looked for: an entry under this layer only.
pub fn find(name: &Name) -> Result<Option<Secret>, NoAnswer> {
    let (app, account, user) = name.triple();
    backend::find(&app, account, user)
}

/// Where a secret is: the addon, the account of the source and the name of the secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    /// `<addon-id>/<name>`
    key: Key,
    account: String,
}

/// The name an entry had before the layer: the app, server and user of the keyring triple.
#[derive(Debug, Clone, Copy)]
pub struct Legacy<'a> {
    pub app: &'a str,
    pub server: &'a str,
    pub user: &'a str,
}

impl Name {
    /// The name of a secret; the addon id and the name follow the rules of a registry key, the
    /// account (the server and user of the source, an id of Shale's) is any text of 1 to 512 characters.
    pub fn new(addon: &str, account: &str, name: &str) -> Result<Name, Error> {
        let key = Key::new(addon, name)?;
        if account.is_empty() || account.chars().count() > MAX_ACCOUNT || account.contains('\0') {
            return Err(Error::Refused("the account of a secret is 1 to 512 characters without a NUL".into()));
        }
        Ok(Name { key, account: account.to_string() })
    }

    #[cfg(test)]
    pub fn addon(&self) -> &str {
        self.key.addon()
    }

    #[cfg(test)]
    pub fn name(&self) -> &str {
        self.key.name()
    }

    /// The name as it is told to a person and shown in the keyring: `shale-addon/<id>/<account>/<name>`.
    #[cfg(test)]
    pub fn keyring_name(&self) -> String {
        format!("shale-addon/{}/{}/{}", self.key.addon(), self.account, self.key.name())
    }

    /// The keyring triple (app, server, user); the app holds the addon id, so no id shares an entry with another.
    fn triple(&self) -> (String, &str, &str) {
        (format!("shale-addon/{}", self.key.addon()), &self.account, self.key.name())
    }

    /// The name of the entry for the guard of the puts (see [`stored`]).
    pub fn slot(&self) -> String {
        let (app, account, user) = self.triple();
        slot(&app, account, user)
    }
}

/// The name of a keyring entry, made of its triple, as [`stored`] and [`removed_unless_put_since`] know it.
pub fn slot(app: &str, server: &str, user: &str) -> String {
    format!("{app}\0{server}\0{user}")
}

/// When each entry was last put (CFG-096, #1547): the number of the put, from [`stamp`]. The deletion of an entry that a removed account left (`leaving.rs`) compares it with the
/// number of its own note, so a secret that is stored again after the account was removed is not deleted by the note, also when the deletion is already running. One lock for the
/// process, keyed by the entry's name (so tests of other names do not meet); a put and a deletion hold it while they use the keyring, so they never interleave.
static PUTS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A new number, greater than every one before. Making a note takes only this, never the lock: the window does not wait for a keyring.
pub fn stamp() -> u64 {
    COUNTER.fetch_add(1, Ordering::SeqCst) + 1
}

fn puts() -> MutexGuard<'static, Option<HashMap<String, u64>>> {
    PUTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs `store` (which puts the entry `slot` into the keyring) while it holds the lock of the puts; a store that worked is numbered after it was done.
pub fn stored(slot: &str, store: impl FnOnce() -> bool) -> bool {
    let mut guard = puts();
    let ok = store();
    if ok {
        guard.get_or_insert_with(HashMap::new).insert(slot.to_string(), stamp());
    }
    ok
}

/// Runs `remove` (which deletes the entry `slot`) while it holds the lock, unless the entry was put after the note numbered `since` was made. Whether it ran.
pub fn removed_unless_put_since(slot: &str, since: u64, remove: impl FnOnce()) -> bool {
    let guard = puts();
    if guard.as_ref().and_then(|m| m.get(slot)).is_some_and(|put| *put > since) {
        return false;
    }
    remove();
    true
}

/// The secret, if the keyring has it. An entry under the old name is moved to the new one first.
pub fn get(name: &Name, legacy: Option<Legacy>) -> Option<Secret> {
    let (app, account, user) = name.triple();
    if let Some(s) = backend::lookup(&app, account, user) {
        return Some(s);
    }
    let l = legacy?;
    // the move holds the lock of the puts and looks again: a deletion that ran in between has taken both names, and a put has made the new one
    let _guard = puts();
    if let Some(s) = backend::lookup(&app, account, user) {
        return Some(s);
    }
    let s = backend::lookup(l.app, l.server, l.user)?;
    if backend::store(&app, account, user, s.expose()) {
        backend::clear(l.app, l.server, l.user);
    }
    Some(s)
}

/// Put the secret into the keyring under the new name, and remove the old entry once it is there.
/// False when that did not work (no keyring, or the unlock was refused): nothing was changed.
pub fn put(name: &Name, legacy: Option<Legacy>, secret: &str) -> bool {
    let (app, account, user) = name.triple();
    stored(&name.slot(), || {
        if !backend::store(&app, account, user, secret) {
            return false;
        }
        if let Some(l) = legacy {
            backend::clear(l.app, l.server, l.user);
        }
        true
    })
}

/// Remove the secret, under the new name and the old one.
pub fn remove(name: &Name, legacy: Option<Legacy>) {
    let _guard = puts();
    clear_both(name, legacy);
}

/// [`remove`] for the secret of an account that was removed, unless it was put again after the note numbered `since` was made (CFG-096, #1547). Whether it ran.
pub fn remove_unless_put_since(name: &Name, legacy: Option<Legacy>, since: u64) -> bool {
    removed_unless_put_since(&name.slot(), since, || clear_both(name, legacy))
}

/// The two clears, without the lock (the caller holds it).
fn clear_both(name: &Name, legacy: Option<Legacy>) {
    let (app, account, user) = name.triple();
    backend::clear(&app, account, user);
    if let Some(l) = legacy {
        backend::clear(l.app, l.server, l.user);
    }
}

#[cfg(test)]
mod tests;
