//! New mail for the notification center (NOTIF-091 to NOTIF-097, ADR-0046): which stored messages
//! arrived in this run, in the folders the person chose.
//!
//! The index has no "new" list, so each folder has a mark: the newest local id it had when the
//! store was opened (or when the folder was first synced). A message stored after the mark that is
//! still unseen is new; the mark then moves up to the newest id, seen or not, so a message is
//! looked at once. What was in the store at the start is never announced, so a restart does not
//! ping the old inbox, and the first sync of a new account does not either.

use crate::config::MailAccount;
use crate::mail::db::{FolderRow, MessageSummary};
use crate::mail::imap_client::decode_mutf7;
use crate::mail::store::{MailStore, Reader};
use std::collections::{HashMap, HashSet};

/// The most messages looked at per folder in one pass (a flood is announced as far as this).
const MOST: usize = 200;

/// A new message, as the notification center needs it. Only ids and the words a notification may
/// show (NOTIF-093): never the body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The account's id (as in the config) and its name for the window.
    pub account: String,
    pub account_name: String,
    /// The folder as the server spells it, and as it is shown.
    pub folder: String,
    pub label: String,
    /// The local id of the message in the index.
    pub message: i64,
    /// The sender's name.
    pub who: Option<String>,
    /// The subject, left out for an encrypted mail.
    pub subject: Option<String>,
    /// The dedup key (NOTIF-092).
    pub key: String,
}

/// What the view remembers between looks.
#[derive(Default)]
pub struct Fresh {
    /// Per folder id: the newest local id that was announced or skipped. None: not taken yet.
    marks: Option<HashMap<i64, i64>>,
    /// Folders that no sync has finished yet; their first sync is the old mail (NOTIF-097).
    unsynced: HashSet<i64>,
    /// Something changed in the index since the last look.
    pub due: bool,
    /// Found and not yet taken by the notification center.
    pub found: Vec<Notice>,
}

/// Is the folder one the person chose for `account` (NOTIF-091, NOTIF-094)? Without a list: the
/// Inbox. A list names folders as the server spells them or as they read.
pub fn chosen(account: &MailAccount, folder: &FolderRow) -> bool {
    if account.notify_folders.is_empty() {
        return folder.name.eq_ignore_ascii_case("INBOX");
    }
    let shown = decode_mutf7(&folder.name);
    account.notify_folders.iter().any(|n| n.eq_ignore_ascii_case(&folder.name) || n.eq_ignore_ascii_case(&shown))
}

/// Ticks or unticks `folder` in the account's list of chosen folders (NOTIF-098). An empty list means
/// the Inbox, so it is written out first; a list that is only the Inbox is stored as empty again, and
/// "no folder at all" is stored as one empty name, which matches nothing.
pub fn set_chosen(account: &mut MailAccount, folder: &FolderRow, on: bool) {
    let mut list: Vec<String> = if account.notify_folders.is_empty() { vec!["INBOX".into()] } else { account.notify_folders.iter().filter(|n| !n.is_empty()).cloned().collect() };
    let shown = decode_mutf7(&folder.name);
    list.retain(|n| !(n.eq_ignore_ascii_case(&folder.name) || n.eq_ignore_ascii_case(&shown)));
    if on {
        list.push(folder.name.clone());
    }
    account.notify_folders = match list.as_slice() {
        [] => vec![String::new()],
        [only] if only.eq_ignore_ascii_case("INBOX") => vec![],
        _ => list,
    };
}

/// The key of a message (NOTIF-092): the account and its Message-ID, else the folder and UID.
pub fn key(m: &MessageSummary) -> String {
    if m.message_id.is_empty() {
        format!("mail:{}:{}:{}:{}", m.account, m.folder_id, m.uidvalidity, m.uid)
    } else {
        format!("mail:{}:{}", m.account, m.message_id)
    }
}

/// Is the mail encrypted, or can that not be told (no file)? Then its subject stays out (NOTIF-093).
fn hides_subject(store: &MailStore, m: &MessageSummary) -> bool {
    use crate::mail::crypto::{classify, Structure};
    match store.read_raw(m) {
        Ok(raw) => matches!(classify(&raw), Structure::Encrypted { .. } | Structure::InlineEncrypted { .. } | Structure::Mixed { .. }),
        Err(_) => true,
    }
}

impl Fresh {
    /// Takes the marks: everything stored now is old (NOTIF-097). Called when the store is opened
    /// and after its index was rebuilt (the ids start over), before any sync can add mail.
    pub fn snapshot(&mut self, r: &Reader) {
        let newest = r.max_ids().unwrap_or_default();
        let folders = r.folders(None).unwrap_or_default();
        // an empty folder has the mark 0: what comes into it is new
        self.marks = Some(folders.iter().map(|f| (f.id, newest.get(&f.id).copied().unwrap_or(0))).collect());
        self.unsynced = folders.iter().filter(|f| f.uidnext.is_none()).map(|f| f.id).collect();
        self.found.clear();
        self.due = false;
    }

    /// Looks for new messages in the chosen folders of `accounts` and queues them in `found`.
    pub fn look(&mut self, store: &MailStore, r: &Reader, accounts: &[MailAccount]) {
        self.due = false;
        let Some(marks) = self.marks.as_mut() else { return };
        let Ok(folders) = r.folders(None) else { return };
        let Ok(newest) = r.max_ids() else { return };
        for f in &folders {
            let Some(account) = accounts.iter().find(|a| a.id == f.account) else { continue };
            let top = newest.get(&f.id).copied().unwrap_or(0);
            if f.uidnext.is_none() {
                // the first sync of the folder has not finished: what it brings is old mail
                self.unsynced.insert(f.id);
                marks.insert(f.id, top);
                continue;
            }
            if self.unsynced.remove(&f.id) || !marks.contains_key(&f.id) {
                marks.insert(f.id, top);
                continue;
            }
            let after = marks.get(&f.id).copied().unwrap_or(0);
            if top <= after {
                continue;
            }
            marks.insert(f.id, top);
            if !chosen(account, f) {
                continue;
            }
            let label = crate::mail::ui::folder_label(f);
            let account_name = if account.name.trim().is_empty() { account.id.clone() } else { account.name.clone() };
            for m in r.messages_after(f.id, after, MOST).unwrap_or_default() {
                if m.is_seen() || m.gone_on_server {
                    continue;
                }
                let who = Some(crate::mail::display_name(&m.from)).filter(|w| !w.is_empty());
                let subject = Some(m.subject.trim().to_string()).filter(|s| !s.is_empty() && !hides_subject(store, &m));
                self.found.push(Notice { account: account.id.clone(), account_name: account_name.clone(), folder: f.name.clone(), label: label.clone(), message: m.id, who, subject, key: key(&m) });
            }
        }
    }
}
