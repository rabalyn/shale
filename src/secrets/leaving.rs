//! The keyring entries that a removed account leaves behind, and when they go (CFG-096, SEC-011, #1547).
//!
//! Removing an account only **notes** which entries are to go ([`Leaving`], owned by the window). They are deleted after a save after which the settings file is known to hold the
//! settings (`SaveOutcome::in_file`), and only those that no entry of the settings uses then ([`Leaving::settle`]), on one job ([`Deletion::run`]): the file first, the keyring second.
//! A save that fails, a file that does not parse, read-only settings and no settings path settle nothing, and the notes wait for the next save that goes through; an account that is in
//! the settings again (from the file, which another program changed, or added again) drops its note. A secret that is stored again after the note was made is never deleted by it
//! (`addon::remove_unless_put_since`), also when the deletion already runs. If Shale ends in between, an unused entry may stay; never the other way round.

use super::{addon, clear_login_secret, mail_name, social_name, MailSecret, LOGIN_APP, LOGIN_FIELD};

/// What a note is about: the account whose entries are to go, as the settings name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A mail account: the password, the refresh token and the client secret.
    Mail { id: String },
    /// A social account (the server as stored in `social::Account::server`, and the handle).
    Social { server: String, handle: String },
    /// A login of the registry (EXT-194).
    Login { id: String },
    /// An account of an add-on, with the names of its secret fields.
    Addon { addon: String, account: String, fields: Vec<String> },
}

/// One account whose entries are to go, and the number (from `addon::stamp`) of the moment it was removed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Note {
    kind: Kind,
    stamp: u64,
}

/// The notes of the removed accounts that wait for a save that holds the settings in the file.
#[derive(Debug, Default)]
pub struct Leaving(Vec<Note>);

/// The notes that no setting uses any more: what is left to delete, on a job.
#[derive(Debug)]
pub struct Deletion(Vec<Note>);

impl Leaving {
    /// The mail account `id` was removed.
    pub fn note_mail(&mut self, id: &str) {
        self.note(Kind::Mail { id: id.to_string() });
    }

    /// The social account of `server` and `handle` was removed (or moved to another server: the entry under the old address goes).
    pub fn note_social(&mut self, server: &str, handle: &str) {
        self.note(Kind::Social { server: server.to_string(), handle: handle.to_string() });
    }

    /// The login `id` was removed.
    pub fn note_login(&mut self, id: &str) {
        self.note(Kind::Login { id: id.to_string() });
    }

    /// The account `account` of add-on `addon` was removed; `fields` are the secret fields of its manifest (none: nothing is noted).
    pub fn note_addon_account(&mut self, addon: &str, account: &str, fields: Vec<String>) {
        if !fields.is_empty() {
            self.note(Kind::Addon { addon: addon.to_string(), account: account.to_string(), fields });
        }
    }

    /// A second note of the same account replaces the first, with the newer number. Only the counter is taken: the window never waits for a keyring.
    fn note(&mut self, kind: Kind) {
        self.0.retain(|n| n.kind != kind);
        self.0.push(Note { kind, stamp: addon::stamp() });
    }

    /// Call it when the settings file holds the settings now: takes every note, drops those of an account that `in_use` says the settings use (its secrets stay), and returns the rest to
    /// delete; none when nothing is left.
    pub fn settle(&mut self, in_use: impl Fn(&Kind) -> bool) -> Option<Deletion> {
        let going: Vec<Note> = std::mem::take(&mut self.0).into_iter().filter(|n| !in_use(&n.kind)).collect();
        (!going.is_empty()).then_some(Deletion(going))
    }

    /// How many notes wait (tests).
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.0.len()
    }

    /// The accounts the notes are about (tests).
    #[cfg(test)]
    pub fn kinds(&self) -> Vec<Kind> {
        self.0.iter().map(|n| n.kind.clone()).collect()
    }
}

impl Deletion {
    /// Deletes the entries. Talks to the keyring, which may ask for a password: run it on a job, never on the window's thread.
    pub fn run(self) {
        self.0.iter().for_each(Note::delete);
    }

    /// The accounts that are to be deleted (tests).
    #[cfg(test)]
    pub fn kinds(&self) -> Vec<Kind> {
        self.0.iter().map(|n| n.kind.clone()).collect()
    }
}

impl Note {
    /// Deletes the entries of the account, each unless it was put again after the note was made.
    fn delete(&self) {
        let since = self.stamp;
        match &self.kind {
            Kind::Mail { id } => {
                for kind in [MailSecret::Password, MailSecret::RefreshToken, MailSecret::ClientSecret] {
                    if let Some((name, old)) = mail_name(id, kind) {
                        addon::remove_unless_put_since(&name, Some(old.legacy()), since);
                    }
                }
            }
            Kind::Social { server, handle } => {
                if let Some((name, old)) = social_name(server, handle) {
                    addon::remove_unless_put_since(&name, Some(old.legacy()), since);
                }
            }
            Kind::Login { id } => {
                addon::removed_unless_put_since(&addon::slot(LOGIN_APP, id, LOGIN_FIELD), since, || clear_login_secret(id));
            }
            Kind::Addon { addon: addon_id, account, fields } => {
                for field in fields {
                    if let Ok(name) = addon::Name::new(addon_id, account, field) {
                        addon::remove_unless_put_since(&name, None, since);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
