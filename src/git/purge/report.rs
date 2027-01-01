//! What a purge of the history could not clean, and the lasting report of it (CHAT-571).
//!
//! A search of the history by block id finds versions of notes that hold the block id of a deleted message and are not cleaned: a version that cannot be read as text, that
//! cannot be written back in its encoding, that starts with two byte order marks, that is larger than the limit of the search, a chat note with that block id that is not known
//! to be the same note, or a copy of the message's block that no rule takes out. Each is a [`Remain`]: the note, the number of versions, the reason. They are said, never passed
//! over: a run with remains is never clean, and a deletion that is finished except for them leaves the queue **with a report** that stays on the device until the person dismisses
//! it. The report names notes and counts, never a text of a message and never an event id.
//!
//! The report is its own file next to the queue (`report.json`), written atomically, read tolerantly (a file that is missing or damaged is no report) and set aside as
//! `report.json.damaged-N` before a new one is written over it; it is limited in length.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// The file of the report, in the folder of the queue.
const FILE: &str = "report.json";

/// The report keeps at most this many remains and this many paths; the others are counted in `more`.
const MAX_ITEMS: usize = 200;

/// A name of a note in the report is cut to this many characters.
const MAX_NAME: usize = 300;

/// The one lock of the read-change-write of the report: the job of a purge and a sync are two threads of one process.
static REPORT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Why a version holding a block id was not cleaned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// the bytes cannot be read as text (damaged UTF-8, UTF-16, binary)
    Undecodable,
    /// the cleaned text cannot be written back in the encoding of the file (it is never written in another one)
    Unencodable,
    /// the file starts with two byte order marks
    TwoMarks,
    /// the version is larger than the limit of the search and was not read
    TooLarge,
    /// a chat note that holds a message with this block id and is not known to be the same note (another room, account or day, or a field that tells it is missing)
    OtherIdentity,
    /// a quoted, an indented or a hand-made copy of the message's block
    Copy,
    /// the version is in the history of the remote, which this device does not rewrite (it is not what decides whether a rewrite of the remote is believed)
    InRemote,
    /// the file is still in the vault with the text; it is not changed there
    InVault,
    /// a quote of the message with the same id, from a note that is not known to be the same
    UnknownQuote,
    /// a quote that shows the text of the message, which a rewrite taken in from another device does not change
    QuoteKept,
    /// the version holds the message and cannot be cleaned of the blocks of the person's below it for sure (a check line that is foreign, damaged or cut)
    Unclear,
    /// an old version of the note is still in the repository after the collection: git keeps it for a stash, an annotated tag or a pack that is kept (CHAT-573), or something outside of the branches names it
    /// (CHAT-590)
    KeptByGit,
    /// a note, file or folder of the vault that could not be read, so it is not known whether it holds the deleted text (CHAT-578)
    NotRead,
    /// a note or file of the vault that holds the message and could not be changed or removed (it was saved by another program meanwhile, the write failed, or it is not Shale's to change)
    NotChanged,
    /// a folder of the vault that could not be listed, or a drive in it that is away, so the notes in it were not looked through (CHAT-578, CHAT-586)
    FolderUnlisted,
    /// the file of a deleted message was kept because a note or file that cannot be read, or is on a drive that is away, may use it (SEC-033, CHAT-586)
    FileKept,
    /// a note of the vault of today that cannot be read as text and may hold the message (CHAT-578); not a version of the history
    FileUndecodable,
    /// a note of the vault of today whose cleaned text its encoding cannot hold (CHAT-578); not a version of the history
    FileUnencodable,
    /// a note of the vault that Shale's own reading failed on (DATA-034): it was not changed, and is tried again (CHAT-578)
    ReadFailed,
    /// the version keeps an older draft of the person's text below a deleted message, because no note that holds the message was found (CHAT-577)
    NoNoteFound,
}

impl Reason {
    /// What the reason says to a person, after "because".
    pub fn words(self) -> &'static str {
        match self {
            Reason::Undecodable => "it cannot be read as text",
            Reason::Unencodable => "it cannot be written back in the encoding of the file",
            Reason::TwoMarks => "it starts with two byte order marks",
            Reason::TooLarge => "it is larger than the limit of the search and was not read",
            Reason::OtherIdentity => "it holds a message with the same id but is not known to be the same note",
            Reason::Copy => "it holds a copy of the message's block that Shale does not change",
            Reason::InRemote => "it is in the history of the remote, which this device does not rewrite",
            Reason::InVault => "the file is still in the vault with it; delete or edit it there",
            Reason::UnknownQuote => "it quotes a message with the same id from a note that is not known to be the same",
            Reason::QuoteKept => "it quotes the message with its text, which a rewrite from another device does not change",
            Reason::Unclear => "its check line cannot be read for sure, so what the person wrote below the message is not cleaned",
            Reason::KeptByGit => "git still keeps an old version of it after the clean-up (a stash, an annotated tag, a pack that is kept, git's index or a commit outside of the branches holds it, a part of the repository is missing, or git is older than 2.47)",
            Reason::NotRead => "it could not be read, so it is not known whether the deleted text is in it",
            Reason::NotChanged => "it could not be changed or removed, so what was deleted may still be in it",
            Reason::FolderUnlisted => "this folder could not be listed or is not connected, so the notes in it were not looked through",
            Reason::FileKept => "a note or file that cannot be read or is not connected may use it, so it was kept",
            Reason::FileUndecodable => "it cannot be read as text and may hold the deleted text",
            Reason::FileUnencodable => "the cleaned text cannot be written in its encoding",
            Reason::ReadFailed => "Shale had an error while reading it, so it was not changed",
            Reason::NoNoteFound => "no note that holds the message was found, so it is not known what you hold below it and an older draft of it was kept",
        }
    }
}

/// Versions of one note that hold a deleted message's block id and were not cleaned, for one reason.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Remain {
    /// the name of the note as a person reads it
    pub note: String,
    /// how many versions of it (distinct contents)
    pub versions: usize,
    pub reason: Reason,
}

impl Remain {
    /// One sentence for the settings and the toast: notes and counts, never a text. A file of the vault as it is today has no count: its name, then what is the matter.
    pub fn words(&self) -> String {
        let n = &self.note;
        match self.reason {
            Reason::NotRead => format!("“{n}” could not be read, so it is not known whether it holds the deleted text"),
            Reason::NotChanged => format!("“{n}” could not be changed or removed, so what was deleted may still be in it"),
            Reason::FolderUnlisted => format!("The folder “{n}” could not be listed or is not connected, so the notes in it were not looked through"),
            Reason::FileKept => format!("The file “{n}” was kept because a note or drawing that cannot be read or is not connected may use it"),
            Reason::FileUndecodable => format!("“{n}” cannot be read as text and may hold the deleted text; it was left as it is"),
            Reason::ReadFailed => format!("“{n}” was not changed: Shale had an error while reading it (its file is as it was, and the deletion is tried again)"),
            Reason::FileUnencodable => format!("“{n}” was left as it is: the cleaned text cannot be written in its encoding"),
            _ => format!("{} version(s) of “{}” were not cleaned because {}", self.versions, n, self.reason.words()),
        }
    }
}

/// `remains` with the entries of the same note and reason made one (the larger count: the same version may be found by two runs).
pub fn merge_remains(into: &mut Vec<Remain>, more: &[Remain]) {
    for r in more {
        match into.iter_mut().find(|x| x.note == r.note && x.reason == r.reason) {
            Some(x) => x.versions = x.versions.max(r.versions),
            None => into.push(r.clone()),
        }
    }
    into.sort();
}

/// The report of what the purges of the history could not clean, on the device.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Seconds since 1970 of the last run that added to it.
    #[serde(default)]
    pub time: i64,
    #[serde(default)]
    pub remains: Vec<Remain>,
    /// Paths of deleted messages that cannot be searched on this system (SEC-032), as a person reads them.
    #[serde(default)]
    pub refused: Vec<String>,
    /// How many more entries there were than the report holds.
    #[serde(default)]
    pub more: usize,
}

impl Report {
    /// The lines the settings show.
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.remains.iter().map(Remain::words).collect();
        if !self.refused.is_empty() {
            lines.push(format!("{} path(s) of deleted chat messages cannot be searched in the history: {}", self.refused.len(), self.refused.join(", ")));
        }
        if self.more > 0 {
            lines.push(format!("{} more entries are not listed", self.more));
        }
        lines
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The report, or none when there is none or the file is damaged or cannot be read (the settings then show nothing; nothing is written over it by this).
pub fn read(dir: &Path) -> Option<Report> {
    let bytes = crate::fsutil::read(file(dir)).ok()?;
    serde_json::from_slice::<Report>(&bytes).ok().filter(|r| !r.remains.is_empty() || !r.refused.is_empty())
}

/// The report as a writer needs it: none is an empty one; a file that is damaged is set aside as `report.json.damaged-N` and the report starts new; one that cannot be read is an error.
fn read_to_write(dir: &Path) -> io::Result<Report> {
    let path = file(dir);
    let bytes = match crate::fsutil::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Report::default()),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice(&bytes) {
        Ok(r) => Ok(r),
        Err(_) => {
            let aside = (1..).map(|n| dir.join(format!("{FILE}.damaged-{n}"))).find(|p| std::fs::symlink_metadata(p).is_err()).expect("a free name");
            crate::fsutil::rename_noreplace(&path, &aside)?;
            Ok(Report::default())
        }
    }
}

/// Add what a run could not clean to the report (the same note and reason keep the larger count; the same path is listed once), at the time `now`. Written atomically, before the
/// deletions that it is about leave the queue.
pub fn write(dir: &Path, remains: &[Remain], refused: &[String], now: i64) -> io::Result<()> {
    if remains.is_empty() && refused.is_empty() {
        return Ok(());
    }
    let _lock = REPORT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut report = read_to_write(dir)?;
    merge_remains(&mut report.remains, &remains.iter().map(|r| Remain { note: r.note.chars().take(MAX_NAME).collect(), ..r.clone() }).collect::<Vec<_>>());
    for p in refused {
        let p: String = p.chars().take(MAX_NAME).collect();
        if !report.refused.contains(&p) {
            report.refused.push(p);
        }
    }
    let (kept, dropped) = (report.remains.len().min(MAX_ITEMS), report.remains.len().saturating_sub(MAX_ITEMS));
    report.remains.truncate(kept);
    let dropped_paths = report.refused.len().saturating_sub(MAX_ITEMS);
    report.refused.truncate(MAX_ITEMS);
    report.more += dropped + dropped_paths;
    report.time = now;
    crate::fsutil::ensure_private_dir(dir)?;
    crate::fsutil::write_atomic(&file(dir), &serde_json::to_vec_pretty(&report).map_err(io::Error::other)?)
}

/// The person dismissed the report: the file is removed. Nothing to remove is fine.
pub fn dismiss(dir: &Path) -> io::Result<()> {
    let _lock = REPORT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    match std::fs::remove_file(file(dir)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remain(note: &str, versions: usize, reason: Reason) -> Remain {
        Remain { note: note.into(), versions, reason }
    }

    // spec: CHAT-571
    #[test]
    fn chat_571_the_report_is_merged_limited_read_tolerantly_and_a_damaged_one_is_set_aside() {
        // the break: in `write` add the counts of the same note and reason instead of keeping the larger one, or leave out the `truncate`, or in `read_to_write` write over a damaged file
        let d = test_dir::TestDir::new("purge-report-unit");
        assert_eq!(read(&d), None, "no file, no report");
        write(&d, &[], &[], 1).unwrap();
        assert_eq!(read(&d), None, "nothing to say writes nothing");
        write(&d, &[remain("a.md", 2, Reason::Copy)], &["Notes/x.png".to_string()], 5).unwrap();
        write(&d, &[remain("a.md", 1, Reason::Copy), remain("a.md", 1, Reason::TooLarge)], &["Notes/x.png".to_string()], 6).unwrap();
        let r = read(&d).unwrap();
        assert_eq!((r.time, r.remains.clone(), r.refused.clone()), (6, vec![remain("a.md", 1, Reason::TooLarge), remain("a.md", 2, Reason::Copy)], vec!["Notes/x.png".to_string()]));
        assert_eq!(r.lines().len(), 3, "{:?}", r.lines());
        // a long one is cut and says how many are left out
        let many: Vec<Remain> = (0..MAX_ITEMS + 7).map(|i| remain(&format!("note {i:04}.md"), 1, Reason::Undecodable)).collect();
        write(&d, &many, &[], 7).unwrap();
        let r = read(&d).unwrap();
        assert_eq!((r.remains.len(), r.more), (MAX_ITEMS, 9), "the two of before and the seven more do not fit");
        // a damaged file is no report, and is set aside before a new one is written
        fs_write_bad(&d);
        assert_eq!(read(&d), None);
        write(&d, &[remain("b.md", 1, Reason::TwoMarks)], &[], 8).unwrap();
        assert_eq!(read(&d).unwrap().remains, vec![remain("b.md", 1, Reason::TwoMarks)]);
        assert!(d.join("report.json.damaged-1").exists(), "what was damaged is kept");
        dismiss(&d).unwrap();
        assert_eq!(read(&d), None);
        dismiss(&d).unwrap();
    }

    fn fs_write_bad(d: &Path) {
        std::fs::write(d.join(FILE), b"{ not json").unwrap();
    }
}
