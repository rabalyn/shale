//! Messages that wait for their account, and the acts of the person that end an account (CHAT-575, #1495): see [`super::super::undelivered`].
//!
//! * An account that **drops out of the list** (the settings file was edited, damaged, rolled back or synced) takes nothing with it: `drop_out` moves its held messages and
//!   its unconfirmed ones to the waiting entries of the file, says so once, and keeps what is typed in its boxes in memory.
//! * The same Matrix user who **signs in again** (a new account id) gets them back: `home_of`, `follow_users`.
//! * Only the person's own **Remove, Sign out or Forget** deletes: `begin_end` counts what would go and asks first (`waiting_ui::end_dialog`), `account_removed` deletes
//!   (in `state/undelivered.rs`).
//! * What waits is shown (`waiting_entries`, `waiting_ui`) and told once per account after a start (`announce_waiting`).

use super::undelivered::NOTICE_WAIT;
use super::*;
use crate::chat::composer::BoxRef;
use crate::chat::undelivered::{Entry, Who};
use std::collections::{HashMap, HashSet};

/// The acts of the person that end an account (CHAT-104, CHAT-226, CHAT-227).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// the demo account, or one that the client does not have
    Remove,
    SignOut,
    Forget,
}

/// The question that such an act asks first (CHAT-575).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    pub account: String,
    pub act: Act,
}

/// What an act would delete (CHAT-575).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// messages that were sent and wait, are held, or were handed over and not confirmed, each once
    pub messages: usize,
    /// boxes with typed text that is not one of those messages
    pub boxes: usize,
    /// the files that were not given to the client yet
    pub files: Vec<String>,
}

impl Counts {
    pub fn is_empty(&self) -> bool {
        self.messages == 0 && self.boxes == 0 && self.files.is_empty()
    }
}

/// What the window remembers about waiting messages and the questions of the person.
#[derive(Default)]
pub struct Waiting {
    /// the accounts that dropped out of the settings in this run, with their user IDs: a new sign-in of the same user gets their boxes
    gone: HashMap<String, String>,
    /// the window "Messages that wait for their account" is open
    pub(crate) open: bool,
    /// the waiting message whose deletion is asked (its `Restored::id`)
    pub(crate) delete: Option<u64>,
    /// the offered message (#1541) whose deletion is asked above its box
    pub(crate) delete_offered: Option<u64>,
    /// the question of an act that would delete something
    pub(crate) removal: Option<Removal>,
    /// by account id: the clock of the window when its waiting messages were first seen (the notice waits for the accounts of the start)
    seen: HashMap<String, f64>,
    /// the accounts whose waiting messages were told in this run
    told: HashSet<String>,
    /// a failed write was told, and none succeeded since
    pub(super) write_told: bool,
}

impl Waiting {
    /// The person ended the account: nothing about it is remembered.
    pub(super) fn forget(&mut self, account: &str) {
        self.gone.remove(account);
        self.seen.remove(account);
        self.told.remove(account);
        if self.removal.as_ref().is_some_and(|r| r.account == account) {
            self.removal = None;
        }
    }

    /// The account of an old id was found again under a new one: the mapping of its drafts is done.
    pub(super) fn forget_gone(&mut self, account: &str) {
        self.gone.remove(account);
    }
}

fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 {
        one
    } else {
        many
    }
}

/// What happens to waiting messages when their account is there again.
fn kept_sentence(n: usize) -> String {
    format!("{} kept and {} back to {} when the account is there again.", plural(n, "It is", "They are"), plural(n, "goes", "go"), plural(n, "its box", "their boxes"))
}

/// The notice of an account that dropped out: its user, how many messages are kept, which files are lost (CHAT-575).
fn dropped_notice(user: &str, n: usize, files: &[String]) -> String {
    let mut text = String::new();
    if n > 0 {
        text = format!("{n} {} for {user} {} not sent: this account is not in the settings any more. {}", plural(n, "message", "messages"), plural(n, "was", "were"), kept_sentence(n));
    }
    if !files.is_empty() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&format!(
            "The {} {} {} not sent because {user} is not in the settings any more; add {} again.",
            plural(files.len(), "file", "files"),
            files.join(", "),
            plural(files.len(), "was", "were"),
            plural(files.len(), "it", "them")
        ));
    }
    text
}

impl ChatState {
    /// Whose message and where, as far as this window knows it now (CHAT-575).
    pub(super) fn who(&self, chat: &ChatRef) -> Who {
        let a = self.account(&chat.account);
        Who { user: a.map(|a| a.entry.user_id.clone()).filter(|u| !u.is_empty()), room_name: a.and_then(|a| a.rooms.get(&chat.room)).map(|r| r.name.clone()) }
    }

    /// An account is not in the list of accounts any more, and no act of the person did that (CHAT-575): nothing it holds is lost or sent. Its held messages and the ones
    /// it did not confirm become waiting entries of the file (written at once), the files that were not given are named in the notice, and the text typed in its boxes
    /// stays in memory. Call it while the account is still in `accounts`.
    pub(super) fn drop_out(&mut self, id: &str) {
        let Some(user) = self.account(id).map(|a| a.entry.user_id.clone()) else { return };
        // (what waited for the add-on's answer about its ID is not asked about any more: the entries wait for their account as for any other, EXT-414)
        self.unconfirmed.forget_account(id);
        let taken = self.hold.take_account(id);
        let held: Vec<Entry> = taken.iter().map(|h| Entry::from_held(h, false).named(self.who(&h.chat))).collect();
        let n = self.undelivered.account_gone(id, held);
        let files = self.files.unsent_names(id);
        if !user.is_empty() {
            self.waiting.gone.insert(id.to_string(), user.clone());
        }
        self.waiting.told.insert(id.to_string());
        if n > 0 || !files.is_empty() {
            self.messages.push(dropped_notice(&user, n, &files));
        }
    }

    /// The listed account that a waiting entry belongs to: its own id (not when the entry records another user: an edited file may have given the id to someone else), or,
    /// when that id is not listed, the one listed account of the same Matrix user, demo with demo and real with real (the person signed in again). Never an empty user, never
    /// one of two accounts of the same user. The index in `accounts`. `None`: the entry waits.
    pub(super) fn home_of(&self, e: &Entry) -> Option<usize> {
        if let Some(i) = self.accounts.iter().position(|a| a.entry.id == e.account) {
            return e.user.as_deref().is_none_or(|u| u == self.accounts[i].entry.user_id).then_some(i);
        }
        self.listed_user(e.user.as_deref()?, e.account == crate::chat::fake::entry().id)
    }

    /// The one listed account of this Matrix user (compared exactly), when there is exactly one, of the same kind (demo or real).
    fn listed_user(&self, user: &str, demo: bool) -> Option<usize> {
        if user.is_empty() {
            return None;
        }
        let mut same = self.accounts.iter().enumerate().filter(|(_, a)| a.entry.user_id == user && a.entry.demo == demo);
        let first = same.next()?.0;
        same.next().is_none().then_some(first)
    }

    /// The text typed in the boxes of an account that dropped out moves to the account of the same user that signed in again under a new id (CHAT-575).
    pub(super) fn follow_users(&mut self) {
        let demo_id = crate::chat::fake::entry().id;
        let moves: Vec<(String, String)> = self
            .waiting
            .gone
            .iter()
            .filter(|(old, _)| !self.accounts.iter().any(|a| a.entry.id == **old))
            .filter_map(|(old, user)| self.listed_user(user, *old == demo_id).map(|i| (old.clone(), self.accounts[i].entry.id.clone())))
            .collect();
        for (old, new) in moves {
            self.composer.rename_account(&old, &new);
            self.waiting.gone.remove(&old);
        }
        // (an account that came back under its own id needs no mapping)
        let accounts = &self.accounts;
        self.waiting.gone.retain(|old, _| !accounts.iter().any(|a| a.entry.id == *old));
    }

    /// The messages that wait because no listed account is theirs (CHAT-575): the id of each, and the entry. In the order of the file.
    pub fn waiting_entries(&self) -> Vec<(u64, &Entry)> {
        self.undelivered.restored.iter().filter(|r| self.home_of(&r.entry).is_none()).map(|r| (r.id, &r.entry)).collect()
    }

    /// Tell once per account, some time after a start, that messages wait for an account that is not in the settings (CHAT-575). The accounts of a start arrive
    /// one after the other, so nothing is said at once ([`NOTICE_WAIT`] of the window's clock).
    pub(super) fn announce_waiting(&mut self) {
        let mut groups: Vec<(String, Option<String>, usize)> = vec![];
        for (_, e) in self.waiting_entries() {
            match groups.iter_mut().find(|g| g.0 == e.account) {
                Some(g) => g.2 += 1,
                None => groups.push((e.account.clone(), e.user.clone(), 1)),
            }
        }
        self.waiting.seen.retain(|id, _| groups.iter().any(|g| g.0 == *id));
        self.waiting.told.retain(|id| groups.iter().any(|g| g.0 == *id));
        for (account, user, n) in groups {
            let since = *self.waiting.seen.entry(account.clone()).or_insert(self.clock);
            if self.clock >= since + NOTICE_WAIT && self.waiting.told.insert(account) {
                let who = user.unwrap_or_else(|| "an account that is not known".to_string());
                self.messages.push(format!("{n} {} for {who} {} for an account that is not in the settings. {} Nothing is sent by itself.", plural(n, "message", "messages"), plural(n, "waits", "wait"), kept_sentence(n)));
            }
        }
    }

    /// What an act that ends this account would delete (CHAT-575): the messages that were sent and wait, are held or were handed over and not confirmed (each once), the boxes
    /// with typed text that is not one of those messages (a message that came back sits in its box), and the files that were not given to the client yet.
    pub fn end_counts(&self, account: &str) -> Counts {
        let messages = self.undelivered_list(true, false).iter().filter(|e| e.account == account).count();
        let placed: Vec<BoxRef> = self.undelivered.restored.iter().filter(|r| r.entry.account == account && r.placed_at.is_some()).map(|r| r.entry.boxref()).collect();
        let boxes = self.composer.boxes_with_text(account).into_iter().filter(|b| !placed.contains(b)).count();
        Counts { messages, boxes, files: self.files.unsent_names(account) }
    }

    /// An act of the person is about to end this account (CHAT-575). `true`: nothing would be deleted, act at once. `false`: the question is asked (`waiting_ui::end_dialog`),
    /// and the act waits for its answer.
    pub fn begin_end(&mut self, account: &str, act: Act) -> bool {
        self.take_loaded_in();
        if self.end_counts(account).is_empty() {
            return true;
        }
        self.waiting.removal = Some(Removal { account: account.to_string(), act });
        false
    }

    /// The person confirmed: the held messages of the account must not go out while its sign-out runs, so they go back to their boxes like Undo does (CHAT-575). Nothing is
    /// deleted yet: that is `account_removed`, when the client has said that it is done.
    pub fn give_back_held(&mut self, account: &str) {
        for held in self.hold.take_account(account) {
            self.put_back_held(&held);
        }
    }

    /// The person deletes one waiting message in the window (CHAT-575): exactly the one with this id (it may be gone already), from the file too. The text that its box
    /// holds in memory goes when it is still the same.
    pub fn delete_waiting(&mut self, id: u64) {
        self.waiting.delete = None;
        let Some(e) = self.undelivered.delete_waiting(id) else { return };
        let b = e.boxref();
        if self.account(&e.account).is_none() && self.composer.text(&b) == e.text {
            self.composer.draft(&b).text.clear();
        }
        if let Err(why) = self.try_flush() {
            self.write_failed(&why);
            self.messages.push(format!("The message is deleted here, but the file could not be changed ({why}): it can come back at the next start."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-575
    #[test]
    fn chat_575_the_notice_of_a_drop_out_names_the_user_the_number_and_the_files() {
        assert_eq!(dropped_notice("@ada:example.org", 2, &[]), "2 messages for @ada:example.org were not sent: this account is not in the settings any more. They are kept and go back to their boxes when the account is there again.");
        assert_eq!(dropped_notice("@ada:example.org", 1, &[]), "1 message for @ada:example.org was not sent: this account is not in the settings any more. It is kept and goes back to its box when the account is there again.");
        let files = dropped_notice("@ada:example.org", 0, &["a.pdf".into(), "b.png".into()]);
        assert_eq!(files, "The files a.pdf, b.png were not sent because @ada:example.org is not in the settings any more; add them again.");
    }
}
