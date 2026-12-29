//! The keyring entries that a removed account leaves behind, and when they go (CFG-096, SEC-011, #1547).
//!
//! Removing an account only **notes** which entries are to go ([`Leaving`], owned by the window). They are deleted after a save after which the settings file is known to hold the
//! settings (`SaveOutcome::in_file`), and only those that no entry of the settings uses then ([`Leaving::settle`]), on one job ([`Deletion::run`]): the file first, the keyring second.
//! A save that fails, a file that does not parse, read-only settings and no settings path settle nothing, and the notes wait for the next save that goes through; an account that is in
//! the settings again (from the file, which another program changed, or added again) drops its note. A secret that is stored again after the note was made is never deleted by it
//! (`addon::remove_unless_put_since`), also when the deletion already runs. If Shale ends in between, an unused entry may stay; never the other way round.

//!
//! **The Paperless token** (#1549) belongs to the settings of a vault (`.shale/settings.json`), not to `config.toml`: its note ([`Kind::Paperless`]) is settled by a different save,
//! the vault's ([`Leaving::settle_vault`]; `settle` leaves these notes waiting and `settle_vault` leaves all the others). The entry is per server, so before it goes the other known
//! vaults are looked at on the job ([`Deletion::run`], a vault may be on a slow drive), and the file of the vault itself again: one that names the same server, or that cannot be judged,
//! keeps the token and the person is told. A token that is still there after its removal is told too.

use super::{addon, clear_login_secret, mail_name, paperless_clear, paperless_lookup, social_name, MailSecret, LOGIN_APP, LOGIN_FIELD, PAPERLESS};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
    /// The token of the Paperless server `server` that the settings of the vault at `vault` named (DMS-011); settled by the vault's save, not by `config.toml`'s.
    Paperless { vault: PathBuf, server: String },
}

impl Kind {
    /// Is it settled by the save of a vault's settings (and not by the one of `config.toml`)?
    fn of_vault(&self) -> bool {
        matches!(self, Kind::Paperless { .. })
    }
}

/// What the settings of another known vault say about a server (`Judge`): only `Unused` lets the token go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Its settings were read and do not name the server, or the folder has no settings file.
    Unused,
    /// Its settings name the server.
    Uses,
    /// Its folder is not there.
    Missing,
    /// Its settings file cannot be read or parsed, or is a link or too big.
    Unreadable,
    /// Settings of it wait in `pending-settings/` for a start.
    Pending,
}

/// Looks at the settings of the vault at the first path, which may be on a slow or missing drive (so it runs on the job): does it name the server?
pub type Judge = Arc<dyn Fn(&Path, &str) -> Verdict + Send + Sync>;

/// Another known vault, and what the person is told when it keeps the token, made on the window's thread (the language is that thread's) for each reason.
#[derive(Debug, Clone)]
pub struct Other {
    pub root: PathBuf,
    pub told: Vec<(Verdict, String)>,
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
pub struct Deletion {
    notes: Vec<Note>,
    /// For the Paperless notes: the other known vaults and the way to judge them.
    others: Vec<Other>,
    judge: Option<Judge>,
    /// For the Paperless notes: what the person is told when the entry of a server is still there after it was removed.
    not_removed: Vec<(String, String)>,
}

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
    /// The notes of a vault's Paperless token wait: they are not settled here but by [`settle_vault`](Self::settle_vault).
    pub fn settle(&mut self, in_use: impl Fn(&Kind) -> bool) -> Option<Deletion> {
        let (vault_notes, mine): (Vec<Note>, Vec<Note>) = std::mem::take(&mut self.0).into_iter().partition(|n| n.kind.of_vault());
        self.0 = vault_notes;
        let going: Vec<Note> = mine.into_iter().filter(|n| !in_use(&n.kind)).collect();
        (!going.is_empty()).then_some(Deletion { notes: going, others: Vec::new(), judge: None, not_removed: Vec::new() })
    }

    /// The Paperless token of server `server` of the vault at `vault` was given up (the server was removed, its address changed or moved, DMS-011): it goes when the vault's settings
    /// file holds the settings, if they do not name the server then and no other known vault does.
    pub fn note_paperless(&mut self, vault: &Path, server: &str) {
        if !server.is_empty() {
            self.note(Kind::Paperless { vault: vault.to_path_buf(), server: server.to_string() });
        }
    }

    /// Is a note waiting for the save of a vault's settings? Nothing is read or made: the window's tick asks this before it does any work.
    pub fn has_vault_notes(&self) -> bool {
        self.0.iter().any(|n| n.kind.of_vault())
    }

    /// Call it when the settings file of the vault at `root` holds its settings: takes the Paperless notes of that vault (and no other note), drops those that `in_use` says the settings
    /// use again, and returns the rest to delete. `others` is asked only when something is to be deleted: the vaults to look at (this one's file first, then the other known vaults),
    /// with what is told for each reason. `not_removed` gives the words for a server whose entry stays although it was removed; it is called here, on the window's thread.
    pub fn settle_vault(&mut self, root: &Path, in_use: impl Fn(&Kind) -> bool, others: impl FnOnce() -> Vec<Other>, not_removed: impl Fn(&str) -> String, judge: Judge) -> Option<Deletion> {
        let (mine, rest): (Vec<Note>, Vec<Note>) = std::mem::take(&mut self.0).into_iter().partition(|n| matches!(&n.kind, Kind::Paperless { vault, .. } if vault == root));
        self.0 = rest;
        let going: Vec<Note> = mine.into_iter().filter(|n| !in_use(&n.kind)).collect();
        (!going.is_empty()).then(|| {
            let words = going.iter().filter_map(|n| match &n.kind {
                Kind::Paperless { server, .. } => Some((server.clone(), not_removed(server))),
                _ => None,
            });
            Deletion { not_removed: words.collect(), notes: going, others: others(), judge: Some(judge) }
        })
    }

    /// The vault at `root` is left and its settings are not in the file (they wait in `pending-settings/`): its notes are dropped, the tokens stay. An unused entry may stay,
    /// never the other way round.
    pub fn drop_vault(&mut self, root: &Path) {
        self.0.retain(|n| !matches!(&n.kind, Kind::Paperless { vault, .. } if vault == root));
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
    /// Deletes the entries. Talks to the keyring, which may ask for a password, and looks at other vaults: run it on a job, never on the window's thread.
    pub fn run(self) {
        for note in &self.notes {
            note.delete(&self);
        }
    }

    /// The accounts that are to be deleted (tests).
    #[cfg(test)]
    pub fn kinds(&self) -> Vec<Kind> {
        self.notes.iter().map(|n| n.kind.clone()).collect()
    }
}

impl Note {
    /// Deletes the entries of the account, each unless it was put again after the note was made.
    fn delete(&self, deletion: &Deletion) {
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
            Kind::Paperless { server, .. } => {
                if let Some(keeps) = deletion.judge.as_ref().and_then(|judge| deletion.others.iter().find_map(|o| keeping(judge, o, server))) {
                    super::notice(keeps);
                    return;
                }
                addon::removed_unless_put_since(&addon::slot(PAPERLESS, server, "token"), since, || {
                    paperless_clear(server);
                    // the stores do not say whether a removal worked: an entry that can still be read stayed, and the person is told
                    if paperless_lookup(server).is_some() {
                        if let Some((_, words)) = deletion.not_removed.iter().find(|(s, _)| s == server) {
                            super::notice(words.clone());
                        }
                    }
                });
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

/// What the person is told when `other` keeps the token of `server` (its words for the reason), or none when it does not.
fn keeping(judge: &Judge, other: &Other, server: &str) -> Option<String> {
    let verdict = judge(&other.root, server);
    if verdict == Verdict::Unused {
        return None;
    }
    // (a reason that was not made ready has no words: the token stays all the same, told in the plainest way)
    Some(other.told.iter().find(|(v, _)| *v == verdict).map_or_else(|| format!("The Paperless token of {server} stays in the keyring: the vault {} may use it.", other.root.display()), |(_, words)| words.clone()))
}

#[cfg(test)]
mod tests;
