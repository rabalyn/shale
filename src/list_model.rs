//! The data of shared lists as the host gives it and the views see it (EXT-570, #1783). It knows no
//! protocol and no add-on.
//! Every string from outside is content: shown as it is, never translated or read as Markdown.

use crate::{i18n, icon_pack};
use std::sync::Arc;

/// One account of one add-on; opaque to the view.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub addon: String,
    pub account: String,
}

/// Why something could not be read (EXT-569).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Offline,
    RefusedKey,
    Forbidden,
    Gone,
    TooOld,
    TooNew,
    /// the add-on refused a change for one of these (EXT-569)
    NameTooLong,
    AmountTooLong,
    NameNotClear,
    TooMany,
    /// the words of the server, or nothing
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub key: Key,
    pub source: String,
    pub name: String,
    pub groups: Vec<Group>,
    pub read_at: Option<i64>,
    pub reading: bool,
    pub failed: Option<Why>,
    /// what the person changed and the server does not have yet, and whether it can be changed at all
    pub waiting: Waiting,
}

/// The changes of one account that wait (EXT-598 to EXT-601).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Waiting {
    /// why nothing can be changed here; none: it can
    pub no_write: Option<NoWrite>,
    /// every change that waits, oldest first, also those of lists that are gone
    pub changes: Vec<PendingChange>,
    /// files that cannot be read; while there is one, nothing of the account is sent
    pub unreadable: Vec<BadFile>,
    /// what is to be said once
    pub notices: Vec<Notice>,
    /// another Shale holds the lock and sends
    pub other_sends: bool,
    /// there is a change of this run to take back
    pub can_undo: bool,
}

/// Why an account cannot be written to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoWrite {
    /// the add-on has no way to write
    NotOffered,
    /// the running helper does not know how
    TooOld,
}

/// A value of an entry, as seen or wanted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    /// none: not in the list
    pub state: Option<State>,
    pub amount: Option<String>,
}

/// One of several known things that fit a typed name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub name: String,
}

/// Where a change that waits stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Sending,
    /// the answer was lost; with `can_send_again` the person may send it again
    NotKnown {
        can_send_again: bool,
    },
    /// somebody else changed it: this is the value of now
    Different {
        now: Value,
    },
    /// several things fit the name of an entry that was added
    Choose(Vec<Candidate>),
    Refused(Why),
    /// made for another address of the server; it is never sent to this one
    OtherAddress,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Done,
    PutBack,
    Amount,
}

/// One change that waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingChange {
    /// what the person's requests name it by
    pub id: String,
    pub list: String,
    /// none: the list is gone
    pub list_name: Option<String>,
    /// the name of the entry
    pub name: String,
    pub op: Op,
    pub seen: Value,
    pub wanted: Value,
    pub at: i64,
    pub status: Status,
}

/// What an entry shows beside what the server has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryPending {
    /// the value after all changes that wait for this entry
    pub wanted: Value,
    /// where the oldest of them stands, which the others wait for
    pub status: Status,
    /// its [`PendingChange::id`]
    pub change: String,
    pub count: usize,
}

/// Why a waiting change's file cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileWhy {
    Link,
    NotAFile,
    TooBig,
    /// the system's words
    Io(String),
    Damaged,
    Newer,
    WrongPlace,
    BadName,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadFile {
    /// its path, which also names it in [`Ask::PutAside`]
    pub file: String,
    pub why: FileWhy,
}

/// Something to say to the person, until [`Source::dismiss`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// the server took the change, and the list does not show it
    NotAsWanted { list: String, name: String },
    /// nothing more is sent to the account, or to the list
    Stopped { list: Option<String>, why: Why },
}

/// What the row of an entry showed when the person acted on it: an act works on the entry as it was drawn (EXT-602).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownValue {
    pub state: State,
    pub amount: Option<String>,
    /// none: not known, or a change of the person's own has touched the entry since
    pub added_at: Option<i64>,
}

impl Entry {
    /// What a row of this entry shows of its value: while a change waits, the wanted one; a tick keeps the amount.
    pub fn shown(&self) -> ShownValue {
        let read = self.amount.as_ref().map(|a| a.raw.clone());
        match &self.pending {
            None => ShownValue { state: self.state, amount: read, added_at: self.added_at },
            Some(p) => {
                let amount = if p.wanted.state == Some(State::Done) { read } else { p.wanted.amount.clone() };
                ShownValue { state: p.wanted.state.unwrap_or(self.state), amount, added_at: None }
            }
        }
    }
}

/// What the person asks. `entry` is an [`Entry::id`], `change` a [`PendingChange::id`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Done {
        list: String,
        entry: String,
        seen: ShownValue,
    },
    PutBack {
        list: String,
        entry: String,
        seen: ShownValue,
    },
    /// an empty text takes the amount away
    Amount {
        list: String,
        entry: String,
        amount: String,
        /// what the row showed when the box was opened
        seen: ShownValue,
    },
    Add {
        list: String,
        name: String,
        amount: Option<String>,
    },
    /// takes the last change of this run back
    Undo,
    SendAgain {
        change: String,
    },
    KeepTheirs {
        change: String,
    },
    /// `amount`: another one than the person's first, for "add up"
    TakeMine {
        change: String,
        amount: Option<String>,
    },
    Choose {
        change: String,
        candidate: String,
    },
    Discard {
        change: String,
    },
    PutAside {
        file: String,
    },
}

/// Why a request was not done. What was typed is not lost by the model: the view keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskFail {
    NotWritable,
    /// it could not be kept on the disk; the system's words, or none
    NotSaved(String),
    /// another Shale sends and holds the lock
    Busy,
    /// it is being sent or its answer is lost: not yet
    NotYet,
    /// the entry, list or change is not there (any more)
    Gone,
    /// a file that cannot be read stands in the way
    Unreadable,
    /// a name or amount that is too long or has characters that cannot be sent
    Invalid,
    /// this cannot be done to such an entry
    NotPossible,
    /// too many changes wait
    Full,
    NothingToUndo,
    /// which entry the server made for the added one is not known
    CannotFind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub failed: Option<Why>,
    pub lists: Vec<List>,
}

/// `content: None, failed: None` is never read; `content: Some` with `failed: Some` is the last good
/// state with the reason beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    pub id: String,
    pub name: String,
    pub url: Option<String>,
    pub content: Option<Content>,
    pub read_at: Option<i64>,
    pub failed: Option<Why>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub sections: Vec<Section>,
    pub entries: Vec<Entry>,
    /// how many entries the server holds beyond these
    pub more: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    Done,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Amount {
    pub raw: String,
    pub number: Option<(String, i18n::Unit)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub state: State,
    pub amount: Option<Amount>,
    pub section: Option<String>,
    pub picture: Option<String>,
    pub added_by: Option<String>,
    pub added_at: Option<i64>,
    pub done_at: Option<i64>,
    /// what the person changed here and waits to be sent; an entry that so far exists only as such has an id of its own
    pub pending: Option<EntryPending>,
}

/// One entry of the ribbon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub addon: String,
    pub name: String,
    pub icon: String,
}

/// Where the lists come from. Nothing here waits.
pub trait Source {
    fn offers(&self) -> Vec<Offer>;
    /// cheap: from memory
    fn accounts(&self, addon: &str) -> Vec<Arc<Account>>;
    /// moves when anything above changed
    fn generation(&self) -> u64;
    /// called each frame for what is on the screen
    fn in_view(&mut self, key: &Key, lists: &[String]);
    /// by hand, asks at once
    fn refresh(&mut self, key: &Key);
    /// none also when the setting switches pictures off
    fn pack(&self, addon: &str) -> Option<Arc<icon_pack::Pack>>;
    /// the way to the account for a refused key
    fn open_account(&mut self, key: &Key);
    /// Does what the person asks. The change is on the disk when this returns `Ok`, and only then shown and sent (EXT-598).
    fn change(&mut self, _key: &Key, _ask: Ask) -> Result<(), AskFail> {
        Err(AskFail::NotWritable)
    }
    /// The notices of an account were seen.
    fn dismiss(&mut self, _key: &Key) {}
}
