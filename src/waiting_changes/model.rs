//! The types of a waiting change.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// The version of the files that this program writes and reads.
pub(super) const VERSION: u32 = 1;
/// A change as it waits, and each value that is added to it later, is at most this big (EXT-585).
pub const MAX_CHANGE: usize = 64 * 1024;
/// Changes of one account (EXT-585).
pub const MAX_CHANGES: usize = 1000;
/// The longest text of a server's reason or of an error of the system, in bytes.
pub const MAX_TEXT: usize = 500;
/// A file is read up to here. It is larger than [`MAX_CHANGE`] because a change that is
/// `Different` holds the server's value beside the two of its own.
pub(super) const MAX_FILE: usize = 3 * MAX_CHANGE;
/// The longest name of an owner or an account, in bytes.
pub(super) const MAX_NAME: usize = 1024;

/// One change that waits (EXT-585). The values are compared and never interpreted; the caller puts
/// no password, token or address of a server into any of them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub version: u32,
    /// Random.
    pub id: String,
    /// The order, and the name of the file.
    pub number: u64,
    pub owner: String,
    pub account: String,
    /// The one thing at the server.
    pub target: String,
    pub field: String,
    /// A kind the owner knows.
    pub kind: String,
    /// A line of text for the person.
    pub label: String,
    pub seen: Value,
    pub wanted: Value,
    pub created: i64,
    pub state: State,
}

/// What the caller gives for a new change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewChange {
    pub owner: String,
    pub account: String,
    pub target: String,
    pub field: String,
    pub kind: String,
    pub label: String,
    pub seen: Value,
    pub wanted: Value,
}

/// Where a change stands (EXT-586).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum State {
    Waiting,
    Sending,
    Refused {
        reason: Reason,
    },
    /// The server has another value than the one seen: the person decides (EXT-589).
    Different {
        now: Value,
    },
    /// The answer was lost. `seen_there`: a look found the value seen still there, and the kind may
    /// not be repeated by itself, so the person may send it again.
    NotKnown {
        seen_there: bool,
    },
    /// The server has it. The file is removed; one that stays is never sent.
    Done,
}

/// Why the server refused.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    NotAllowed,
    NotThere,
    NotAccepted,
    Other,
}

/// The server's reason, with its own text cut to [`MAX_TEXT`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Reason {
    pub why: Refusal,
    pub text: String,
    /// The text was longer.
    pub cut: bool,
}

impl Reason {
    pub fn new(why: Refusal, text: &str) -> Reason {
        let (text, cut) = cut(text, MAX_TEXT);
        Reason { why, text, cut }
    }
}

/// `text` up to `max` bytes, at a character, and whether something was left out.
pub(super) fn cut(text: &str, max: usize) -> (String, bool) {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_string(), end < text.len())
}

/// What became of a change that was being sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// It certainly did not leave this computer.
    NotSent,
    Refused(Reason),
    /// The server has this value.
    Different(Value),
    /// The answer was lost.
    Lost,
}

/// A file that is there and cannot be used (EXT-590).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub path: PathBuf,
    pub why: Why,
}

/// Why a file cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Link,
    NotAFile,
    TooBig,
    Io(String),
    Damaged,
    Newer,
    /// The file names another owner, account or number than its place.
    WrongPlace,
    /// A `.json` file whose name is no number.
    BadName,
}

/// The files of one account: the changes in their order, and what cannot be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub changes: Vec<Change>,
    pub unreadable: Vec<Unreadable>,
}

/// What may be sent now (EXT-587, EXT-590).
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// The oldest open change of each target whose oldest one waits.
    Send(Vec<Change>),
    /// Nothing of this account, while these files are there.
    Blocked(Vec<Unreadable>),
}

/// What the start-up check did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recovery {
    /// Changes that were being sent: now `NotKnown`.
    pub not_known: Vec<Change>,
    /// Changes, by number, that could not be written or removed. They are not sent.
    pub failed: Vec<(u64, Error)>,
}

/// What taking back did (EXT-592).
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TakenBack {
    /// The opposite change waits now.
    Waits(Box<Change>),
    /// The change had not reached the server: it is in the trash.
    Discarded(PathBuf),
}

/// Why something was not done. In every case nothing was lost and nothing may be sent for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// An owner, account or target that is empty or too long.
    Invalid,
    /// A value that would not come back from the file as it is.
    NotExact,
    TooBig,
    /// The account has [`MAX_CHANGES`].
    Full,
    /// Another program sends.
    Busy,
    /// The file is not there.
    Gone,
    /// The file is not what the caller saw. `kept`: another program's version was kept there.
    Changed {
        kept: Option<PathBuf>,
    },
    /// The state does not allow this.
    Step,
    /// An older change of the target is still open.
    NotOldest,
    Blocked(Vec<Unreadable>),
    Unreadable(Unreadable),
    /// A file or a link is where a folder should be.
    NotAFolder(PathBuf),
    /// No free number or name.
    NoFreeNumber,
    /// The new file did not read back as written.
    ReadBack(PathBuf),
    /// The system's text.
    Io(String),
}
