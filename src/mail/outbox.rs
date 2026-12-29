//! Drafts and the outbox on disk (ADR-0010, MAIL-130 to MAIL-136): a text the person wrote is
//! never lost, and a mail is never sent twice or by accident.
//!
//! ```text
//! <mail store>/drafts/<account>/<id>.eml    the draft as a message (for other programs)
//!                              <id>.json    the fields as typed (the commit point of a save)
//!                              <id>.att/    the attachments, copied here when they are added
//! <mail store>/outbox/<account>/<id>.eml    exactly the bytes that are sent (and appended to Sent)
//!                              <id>.json    state, error, envelope, send-after time, the draft fields
//!                              <id>.att/    the attachments (to edit the mail again)
//! ```
//!
//! Every file is written through `fsutil` (temp, fsync, rename) and nothing is ever deleted: what
//! leaves a folder goes to `<mail store>/.trash/<date>/…` by `rename_noreplace`.
//!
//! The states of an outbox entry, every change one atomic write of its JSON:
//! `Queued → Sending → Sent`, `Sending → Failed` (definitely not sent), `Sending → Unsure` (the end of
//! the message was written and the answer never came; also what a crash in `Sending` becomes at the
//! next start), `Failed → Queued` (Retry), `Unsure → Queued` (Send again: only the person does this),
//! `Queued → Undone` (Undo send, then the draft is written back and the outbox files go to the trash).
//! `Sending` is written before the first byte goes to the network, from `Queued` only, under a lock.

use crate::fsutil;
use crate::mail::compose::{Att, BuildOptions, Built, Draft};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

type Result<T> = std::result::Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The state of an outbox entry.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Queued,
    Sending,
    Sent,
    Failed,
    Unsure,
    Undone,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Queued => "waiting to be sent",
            State::Sending => "sending…",
            State::Sent => "sent",
            State::Failed => "not sent",
            State::Unsure => "may have been sent",
            State::Undone => "taken back",
        }
    }
}

/// One mail in the outbox.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub version: u32,
    pub id: String,
    pub account: String,
    pub state: State,
    pub error: Option<String>,
    pub created: i64,
    /// It is not sent before this time (seconds since 1970): the undo window.
    pub send_after: i64,
    pub sent_at: Option<i64>,
    pub message_id: String,
    pub from: String,
    pub recipients: Vec<String>,
    pub subject: String,
    /// The local Sent copy and the append are recorded (or not needed).
    pub copy_done: bool,
    /// The draft this came from, for editing it again.
    pub draft: Draft,
    /// Only in the answer of [`Outbox::queue`], never on disk (MAIL-257): the mail is queued, but the draft's files could not be put away (the first reason).
    /// Files of the draft stay in `drafts/`; the start-up check puts them away.
    #[serde(skip)]
    pub draft_left: Option<String>,
}

/// A draft in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftInfo {
    pub id: String,
    pub account: String,
    pub subject: String,
    pub to: String,
    /// The sender address the draft was written with (to name an account that is not in the settings, MAIL-255).
    pub from: String,
    pub saved: i64,
    pub attachments: usize,
}

#[derive(Serialize, Deserialize)]
struct DraftFile {
    version: u32,
    saved: i64,
    draft: Draft,
}

/// One attachment file that is being replaced (MAIL-215), kept in `<id>.attrepl` next to the draft or mail.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct ReplaceRecord {
    /// The file in `<id>.att/`.
    file: String,
    /// The attachment's name as the person knows it.
    name: String,
    /// Where the old file goes, relative to the mail store.
    trash: String,
}

/// An attachment that a cut-off replacement left missing (MAIL-216).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttAlert {
    pub file: String,
    pub name: String,
    pub trash: PathBuf,
    /// The old version is still in the trash.
    pub trash_present: bool,
}

impl AttAlert {
    pub fn message(&self) -> String {
        let tail = if self.trash_present { format!("The previous version is in the trash at {}.", self.trash.display()) } else { "The previous version is not in the trash any more.".to_string() };
        format!("The attachment “{}” is missing: Shale stopped while replacing it. {tail}", self.name)
    }
}

/// What a start-up check found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recovery {
    /// Mails that were in `Sending` when the program ended: now `Unsure`.
    pub unsure: Vec<String>,
    /// Undone mails whose draft was written back (or already was) and whose outbox files were put away.
    pub undone_finished: usize,
    /// Drafts of a mail that is in the outbox (the program ended while queuing): put away.
    pub drafts_superseded: usize,
    /// Outbox entries and drafts whose file is there but cannot be read (#1512). They are left exactly as they are; an entry may be a mail that was sent.
    pub unreadable: Vec<Unreadable>,
    /// Entries whose check failed (a write or a move); each entry fails on its own and the check goes on with the others.
    pub failed: Vec<String>,
}

/// A file of an entry or draft that is there and cannot be read (damaged, no permission, a failing disk, a folder in its place).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    /// `outbox` or `drafts`.
    pub kind: &'static str,
    pub account: String,
    pub id: String,
    pub path: PathBuf,
}

/// A folder of `drafts/` or `outbox/` that is there and cannot be read (a file in its place, no permission, a failing disk): how many entries are in it is unknown (#1516).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadableFolder {
    /// `outbox` or `drafts`.
    pub kind: &'static str,
    /// The account whose folder it is; `None` for the folder `drafts` or `outbox` itself, which hides the entries of every account.
    pub account: Option<String>,
    pub path: PathBuf,
}

/// What one look at the disk found for drafts or outbox entries: those that can be read, those that are there and cannot, and the folders that cannot be
/// read. One pass reads each file once (#1516).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing<T> {
    pub found: Vec<T>,
    pub unreadable: Vec<Unreadable>,
    pub folders: Vec<UnreadableFolder>,
}

/// What a look at a file of an entry, draft or record found. "Not there" and "there, but cannot be read" are never the same thing (#1512):
/// the second is never written over, moved or taken for the first.
enum Found<T> {
    Absent,
    Read(T),
    Unreadable(PathBuf, String),
}

/// Whose file it is: the account and id an entry, draft or record names inside. A file that names another mail than the path it is
/// in (a copied or wrongly synced file) is not that mail's file (#1512).
trait Owned {
    fn owner(&self) -> Option<(&str, &str)>;
}

impl Owned for Item {
    fn owner(&self) -> Option<(&str, &str)> {
        Some((&self.account, &self.id))
    }
}

impl Owned for DraftFile {
    fn owner(&self) -> Option<(&str, &str)> {
        Some((&self.draft.account, &self.draft.id))
    }
}

impl Owned for Vec<ReplaceRecord> {
    fn owner(&self) -> Option<(&str, &str)> {
        None
    }
}

/// The length that the name of an attachment file says (`<n>-<length>-<name>`).
fn file_len(file: &str) -> Option<u64> {
    file.split('-').nth(1).and_then(|l| l.parse::<u64>().ok())
}

/// Is there nothing at the place (not found, and not a link that points nowhere)? Any other answer is "something is there".
fn not_there(p: &Path) -> bool {
    matches!(std::fs::symlink_metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// The words for an entry that cannot be read.
fn cannot_read(path: &Path, why: &str) -> String {
    format!("Shale cannot read this mail's entry in the outbox ({why}), so it may have been sent already. Look in Sent first. To send it all the same, copy the text into a new mail. The entry is left as it is: {}.", path.display())
}

/// Transitions are done one at a time (the check and the write of the state).
static LOCK: Mutex<()> = Mutex::new(());

/// What [`Outbox::retire_draft`] did with the old copy of a draft.
#[derive(Debug, PartialEq, Eq)]
pub enum Retired {
    /// The old copy is in the trash (or was not there).
    Done,
    /// The old copy stays: the draft under the new account lacks these attachments (their names).
    Kept(Vec<String>),
}

pub struct Outbox {
    root: PathBuf,
    /// The mails that must be marked as waiting for the person (MAIL-255): the single truth for "must be marked". A queued mail of an
    /// account that is not in the settings goes in at once (`hold_back`) and leaves when its mark is written, when it is not `Queued` any
    /// more or not there, or when the person queues, retries, undoes, edits or discards it. While a mail is in, `begin_send` refuses it,
    /// so it is not sent in this run even when the mark could not be written or the account is back. In memory only; the mark on disk is
    /// what survives a restart.
    held: Mutex<HashSet<(String, String)>>,
    /// Tests: the n-th durable step fails (a crash at that point). `usize::MAX`: never.
    crash_at: AtomicUsize,
    steps: AtomicUsize,
    /// Tests: only the step `crash_at` fails, not the ones after it (a file that cannot be moved while the others can).
    #[cfg(test)]
    only_that_step: std::sync::atomic::AtomicBool,
    /// Tests: how many times a draft was asked to be saved (#1458).
    #[cfg(test)]
    draft_saves: AtomicUsize,
    /// Tests: the next `write_item` fails after the file is in place (MAIL-257); the bytes, when not empty, are put in the file's place first (a damaged entry).
    #[cfg(test)]
    fail_after_item_write: Mutex<Option<Vec<u8>>>,
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Outbox {
    pub fn new(root: &Path) -> Outbox {
        Outbox {
            root: root.to_path_buf(),
            held: Mutex::new(HashSet::new()),
            crash_at: AtomicUsize::new(usize::MAX),
            steps: AtomicUsize::new(0),
            #[cfg(test)]
            only_that_step: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            draft_saves: AtomicUsize::new(0),
            #[cfg(test)]
            fail_after_item_write: Mutex::new(None),
        }
    }

    /// Tests: the next write of an entry fails after the file is in place; `replace_with`, when not empty, is in the file's place then (it cannot be read).
    #[cfg(test)]
    pub fn fail_after_next_item_write(&self, replace_with: &[u8]) {
        *self.fail_after_item_write.lock().unwrap_or_else(|e| e.into_inner()) = Some(replace_with.to_vec());
    }

    /// Tests: crash (fail) at the n-th durable step from now on, counting from 0.
    #[cfg(test)]
    pub fn crash_at_step(&self, n: usize) {
        self.steps.store(0, Ordering::SeqCst);
        self.crash_at.store(n, Ordering::SeqCst);
    }

    /// Tests: only the n-th durable step from now on fails, the ones after it work (until `no_crash`).
    #[cfg(test)]
    pub fn fail_only_step(&self, n: usize) {
        self.crash_at_step(n);
        self.only_that_step.store(true, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub fn no_crash(&self) {
        self.crash_at.store(usize::MAX, Ordering::SeqCst);
        self.only_that_step.store(false, Ordering::SeqCst);
    }

    /// Tests: how many saves of a draft were asked for, failed or not.
    #[cfg(test)]
    pub fn draft_saves(&self) -> usize {
        self.draft_saves.load(Ordering::SeqCst)
    }

    /// Every write or move calls this first; in a test it can be made to fail ("the power went out here").
    fn step(&self) -> Result<()> {
        let n = self.steps.fetch_add(1, Ordering::SeqCst);
        let at = self.crash_at.load(Ordering::SeqCst);
        #[cfg(test)]
        if self.only_that_step.load(Ordering::SeqCst) {
            return if n == at { Err("simulated crash".into()) } else { Ok(()) };
        }
        if n >= at {
            return Err("simulated crash".into());
        }
        Ok(())
    }

    fn dir(&self, kind: &str, account: &str) -> Result<PathBuf> {
        if !crate::mail::store::valid_account_id(account) {
            return Err(format!("not a valid account id: {account:?}"));
        }
        Ok(self.root.join(kind).join(account))
    }

    fn path(&self, kind: &str, account: &str, id: &str, ext: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            return Err(format!("not a valid mail id: {id:?}"));
        }
        Ok(self.dir(kind, account)?.join(format!("{id}{ext}")))
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.step()?;
        if let Some(d) = path.parent() {
            fsutil::ensure_private_dir(d).map_err(err)?;
        }
        fsutil::write_atomic_private(path, bytes).map_err(err)
    }

    /// Put a file or folder out of the way, to `.trash/<date>/<kind>/<account>/…` (nothing is deleted).
    fn put_away(&self, kind: &str, account: &str, name: &str, date: &str) -> Result<()> {
        let src = self.dir(kind, account)?.join(name);
        match std::fs::symlink_metadata(&src) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            // not "nothing there": the caller must not go on as if the file had been moved (#1512)
            Err(e) => return Err(err(e)),
        }
        self.step()?;
        let dest_dir = self.root.join(".trash").join(date).join(kind).join(account);
        fsutil::ensure_private_dir(&dest_dir).map_err(err)?;
        let mut dest = dest_dir.join(name);
        for n in 2..1000 {
            match fsutil::rename_noreplace(&src, &dest) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => dest = dest_dir.join(format!("{n}-{name}")),
                Err(e) => return Err(err(e)),
            }
        }
        Err("too many files with that name in the local trash".into())
    }

    /// An attachment file that is about to be replaced by other bytes goes to the trash, not into nothing (MAIL-200).
    /// Before it moves, the intent (the file and the trash path it goes to) is written to the replace record (MAIL-215);
    /// the caller removes the record after the new file is written.
    fn put_away_att(&self, kind: &str, account: &str, id: &str, file: &str, name: &str) -> Result<()> {
        let src = self.path(kind, account, id, ".att")?.join(file);
        let rel_dir = Path::new(".trash").join(crate::today::today_string()).join(kind).join(account).join(format!("{id}.att"));
        fsutil::ensure_private_dir(&self.root.join(&rel_dir)).map_err(err)?;
        let mut rel = rel_dir.join(file);
        for n in 2..1000 {
            if std::fs::symlink_metadata(self.root.join(&rel)).is_err() {
                break;
            }
            rel = rel_dir.join(format!("{n}-{file}"));
        }
        // a record file that cannot be read is not written over: it goes to the trash as it is, then the new record is written (#1512)
        let mut recs = match self.find::<Vec<ReplaceRecord>>(kind, account, id, ".attrepl")? {
            Found::Read(r) => r,
            Found::Absent => vec![],
            Found::Unreadable(..) => {
                self.put_away(kind, account, &format!("{id}.attrepl"), &crate::today::today_string())?;
                vec![]
            }
        };
        recs.retain(|r| r.file != file);
        recs.push(ReplaceRecord { file: file.to_string(), name: name.to_string(), trash: crate::vault::rel_to_string(&rel) });
        self.write_records(kind, account, id, &recs)?;
        self.step()?;
        fsutil::rename_noreplace(&src, &self.root.join(&rel)).map_err(err)
    }

    // ------------------------------------------------------------ the replace record (MAIL-215)

    fn read_records(&self, kind: &str, account: &str, id: &str) -> Vec<ReplaceRecord> {
        self.path(kind, account, id, ".attrepl").ok().and_then(|p| fsutil::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn write_records(&self, kind: &str, account: &str, id: &str, recs: &[ReplaceRecord]) -> Result<()> {
        let p = self.path(kind, account, id, ".attrepl")?;
        if recs.is_empty() {
            // the record is not a document of the person: it goes when it has done its job (the trash copy stays)
            return match std::fs::remove_file(&p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(err(e)),
                _ => Ok(()),
            };
        }
        self.write(&p, &serde_json::to_vec_pretty(recs).map_err(err)?)
    }

    fn clear_record(&self, kind: &str, account: &str, id: &str, file: &str) -> Result<()> {
        let mut recs = self.read_records(kind, account, id);
        let before = recs.len();
        recs.retain(|r| r.file != file);
        if recs.len() != before {
            self.write_records(kind, account, id, &recs)?;
        }
        Ok(())
    }

    /// Is the attachment file there, whole? The length is in its name (`<n>-<length>-<name>`); a write is atomic, so
    /// a file that is there is whole, and the length is a second check.
    fn att_whole(&self, kind: &str, account: &str, id: &str, file: &str) -> bool {
        let want = file_len(file);
        self.path(kind, account, id, ".att").ok().and_then(|d| std::fs::metadata(d.join(file)).ok()).is_some_and(|m| m.is_file() && want.is_none_or(|w| w == m.len()))
    }

    /// What is left of a replacement that was cut off (MAIL-216): the records of attachments of this draft or mail
    /// whose file is missing or incomplete. A record whose new file is whole, or whose attachment is not in the
    /// draft any more, is cleared silently. The trash copy is never touched.
    pub fn att_alerts(&self, kind: &str, account: &str, id: &str, atts: &[Att]) -> Vec<AttAlert> {
        let _g = lock();
        let mut out = vec![];
        for r in self.read_records(kind, account, id) {
            if !atts.iter().any(|a| a.file == r.file) || self.att_whole(kind, account, id, &r.file) {
                let _ = self.clear_record(kind, account, id, &r.file);
                continue;
            }
            let trash = self.root.join(&r.trash);
            out.push(AttAlert { file: r.file, name: r.name, trash_present: trash.is_file(), trash });
        }
        out
    }

    /// Put the old version back into the draft (MAIL-217): its bytes are copied from the trash (the trash copy stays) and the
    /// record is cleared. Returns the bytes.
    pub fn restore_att(&self, kind: &str, account: &str, id: &str, file: &str) -> Result<Vec<u8>> {
        let _g = lock();
        let rec = self.read_records(kind, account, id).into_iter().find(|r| r.file == file).ok_or("there is nothing to restore")?;
        let bytes = fsutil::read(self.root.join(&rec.trash)).map_err(|e| format!("the old version is not in the trash any more: {e}"))?;
        if !self.att_whole(kind, account, id, file) {
            self.write(&self.path(kind, account, id, ".att")?.join(file), &bytes)?;
        }
        self.clear_record(kind, account, id, file)?;
        Ok(bytes)
    }

    /// The attachments of a saved entry that are not there, as sentences (MAIL-218).
    fn missing_atts(&self, kind: &str, account: &str, id: &str, atts: &[Att]) -> Vec<String> {
        let recs = self.read_records(kind, account, id);
        atts.iter()
            .filter(|a| a.file.is_empty() || !self.att_whole(kind, account, id, &a.file))
            .map(|a| match recs.iter().find(|r| r.file == a.file) {
                Some(r) => AttAlert { file: r.file.clone(), name: a.name.clone(), trash_present: self.root.join(&r.trash).is_file(), trash: self.root.join(&r.trash) }.message(),
                None => format!("The attachment “{}” is missing.", a.name),
            })
            .collect()
    }

    fn put_away_all(&self, kind: &str, account: &str, id: &str, date: &str) -> Result<()> {
        // the JSON goes first: without it the rest is not a draft or a mail any more, and a crash
        // in between leaves only files that nothing lists
        for ext in [".json", ".eml", ".att", ".attrepl"] {
            self.put_away(kind, account, &format!("{id}{ext}"), date)?;
        }
        Ok(())
    }

    // ------------------------------------------------------------ attachments

    /// Write the attachments' bytes beside a draft or mail. Files that are there are kept.
    fn write_atts(&self, kind: &str, account: &str, id: &str, atts: &mut [Att]) -> Result<()> {
        let dir = self.path(kind, account, id, ".att")?;
        for (i, a) in atts.iter_mut().enumerate() {
            let file = format!("{i}-{}-{}", a.data.len(), crate::mail::compose::safe_file_name(&a.name));
            let p = dir.join(&file);
            // a saved attachment whose bytes were not read back is kept as it is, whether its file is gone, cannot be read or is left over from a cut-off
            // save: an empty file written in its place would become an empty attachment (MAIL-216, #1512). Only a file that says it is 0 bytes long and is
            // there is written again (the same file).
            if a.data.is_empty() && !a.file.is_empty() && (not_there(&dir.join(&a.file)) || file_len(&a.file) != Some(0)) {
                continue;
            }
            // the length is in the name, so only the bytes can tell a replaced file of the same size apart
            let same = std::fs::metadata(&p).map(|m| m.len() == a.data.len() as u64).unwrap_or(false) && fsutil::read(&p).is_ok_and(|b| b == *a.data);
            if !same {
                if std::fs::symlink_metadata(&p).is_ok() {
                    self.put_away_att(kind, account, id, &file, &a.name)?;
                }
                self.write(&p, &a.data)?;
            }
            // whole on disk (or there all along): the replace record, if any, has done its job
            self.clear_record(kind, account, id, &file)?;
            a.file = file;
        }
        Ok(())
    }

    /// Read the attachments back. A missing file is told, the rest is returned.
    fn read_atts(&self, kind: &str, account: &str, id: &str, atts: &mut [Att], problems: &mut Vec<String>) -> Result<()> {
        let dir = self.path(kind, account, id, ".att")?;
        for a in atts.iter_mut() {
            if a.file.is_empty() || a.file.contains(['/', '\\']) || a.file.starts_with('.') {
                problems.push(format!("the attachment “{}” is not in the saved draft", a.name));
                continue;
            }
            match fsutil::read(dir.join(&a.file)) {
                Ok(b) => a.data = std::sync::Arc::new(b),
                Err(e) => problems.push(format!("the attachment “{}” could not be read: {e}", a.name)),
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ drafts

    /// Save a draft: attachments, the message file, then the JSON (the commit point). A crash at any
    /// point leaves the previous whole draft, or this one.
    pub fn save_draft(&self, draft: &Draft, now: i64) -> Result<()> {
        #[cfg(test)]
        self.draft_saves.fetch_add(1, Ordering::SeqCst);
        let _g = lock();
        // an entry that cannot be read does not stop the save (#1512): writing the draft does not touch the entry, and the typed text must be on disk;
        // sending it is refused by `queue`
        if matches!(self.find_item(&draft.account, &draft.id)?, Found::Read(i) if i.state != State::Undone) {
            return Err("this mail is in the outbox already".into());
        }
        self.save_draft_locked(draft, now)
    }

    /// Open a draft with its attachments. Attachments that cannot be read are listed in the second part.
    pub fn load_draft(&self, account: &str, id: &str) -> Result<(Draft, Vec<String>)> {
        let f = match self.find_draft(account, id)? {
            Found::Read(f) => f,
            Found::Absent => return Err("this draft is not there".into()),
            Found::Unreadable(p, why) => return Err(format!("the draft file cannot be read ({why}): {}", p.display())),
        };
        let mut d = f.draft;
        let mut problems = vec![];
        self.read_atts("drafts", account, id, &mut d.attachments, &mut problems)?;
        Ok((d, problems))
    }

    /// The drafts of one account, or of all (newest first). A damaged JSON is skipped; its files stay on disk.
    #[cfg(test)]
    pub fn list_drafts(&self, account: Option<&str>) -> Vec<DraftInfo> {
        self.drafts_listing(account).found
    }

    /// The same look, with the drafts that are there and cannot be read and the folders that cannot be read (#1516). Nothing is written.
    pub fn drafts_listing(&self, account: Option<&str>) -> Listing<DraftInfo> {
        let (pairs, folders) = self.survey("drafts", account);
        let mut found = vec![];
        let mut unreadable = vec![];
        for (acct, id) in pairs {
            match self.find_draft(&acct, &id) {
                Ok(Found::Read(f)) => found.push(DraftInfo { id, account: acct, subject: f.draft.subject.clone(), to: f.draft.to.clone(), from: f.draft.from_addr.clone(), saved: f.saved, attachments: f.draft.attachments.len() }),
                Ok(Found::Unreadable(path, _)) => unreadable.push(Unreadable { kind: "drafts", account: acct, id, path }),
                Ok(Found::Absent) | Err(_) => {}
            }
        }
        found.sort_by(|a, b| b.saved.cmp(&a.saved).then(b.id.cmp(&a.id)));
        Listing { found, unreadable, folders }
    }

    /// The (account, id) pairs that have a `.json` in `drafts/` or `outbox/`, and the folders that are there and cannot be read (#1516).
    fn survey(&self, kind: &'static str, only: Option<&str>) -> (Vec<(String, String)>, Vec<UnreadableFolder>) {
        let mut pairs = vec![];
        let mut folders = vec![];
        let accounts = match only {
            Some(a) => vec![a.to_string()],
            None => match self.try_accounts(kind) {
                Ok(v) => v,
                Err(_) => {
                    folders.push(UnreadableFolder { kind, account: None, path: self.root.join(kind) });
                    vec![]
                }
            },
        };
        for acct in accounts {
            match self.try_ids(kind, &acct) {
                Ok(ids) => pairs.extend(ids.into_iter().map(|id| (acct.clone(), id))),
                Err(_) => {
                    if let Ok(path) = self.dir(kind, &acct) {
                        folders.push(UnreadableFolder { kind, account: Some(acct), path });
                    }
                }
            }
        }
        (pairs, folders)
    }

    /// Put a draft away (Discard): its files go to `.trash/<date>/drafts/…`.
    pub fn discard_draft(&self, account: &str, id: &str, date: &str) -> Result<()> {
        let _g = lock();
        self.put_away_all("drafts", account, id, date)
    }

    /// The folder of the drafts of an account (to name it in a message).
    pub fn drafts_folder(&self, account: &str) -> PathBuf {
        self.root.join("drafts").join(account)
    }

    /// The names of the attachments that the saved draft under `account` names and whose file is not in its folder, whole (checked on disk now, MAIL-256).
    /// An error when the saved draft is not there or cannot be read.
    fn draft_gaps(&self, account: &str, id: &str) -> Result<Vec<String>> {
        match self.find_draft(account, id)? {
            Found::Read(f) => Ok(f.draft.attachments.iter().filter(|a| a.file.is_empty() || !self.att_whole("drafts", account, id, &a.file)).map(|a| a.name.clone()).collect()),
            Found::Absent => Err(format!("the draft is not in the folder of the account {account}")),
            Found::Unreadable(p, why) => Err(format!("the draft file cannot be read ({why}): {}", p.display())),
        }
    }

    /// The sender of a saved draft was changed (MAIL-256): the copy under the old account `old` is put away only when the draft under the new account `new` is whole,
    /// that is when every attachment it names is in its folder, readable and with its length. Otherwise nothing is touched and the names of the attachments that
    /// are not there are returned. The check and the move happen under one lock.
    pub fn retire_draft(&self, old: &str, new: &str, id: &str, date: &str) -> Result<Retired> {
        let _g = lock();
        let gaps = self.draft_gaps(new, id)?;
        if !gaps.is_empty() {
            return Ok(Retired::Kept(gaps));
        }
        self.put_away_all("drafts", old, id, date)?;
        Ok(Retired::Done)
    }

    /// The names in a folder: nothing when it is not there, an error with the folder's path when it is there and cannot be read (#1512).
    fn names_in(dir: &Path) -> Result<Vec<String>> {
        match std::fs::read_dir(dir) {
            Ok(rd) => Ok(rd.flatten().filter_map(|e| e.file_name().to_str().map(String::from)).collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(format!("the folder {} cannot be read: {e}", dir.display())),
        }
    }

    fn try_accounts(&self, kind: &str) -> Result<Vec<String>> {
        let mut v: Vec<String> = Self::names_in(&self.root.join(kind))?.into_iter().filter(|n| crate::mail::store::valid_account_id(n)).collect();
        v.sort();
        Ok(v)
    }

    /// The ids that have a `.json` in the folder: an error with the folder's path when it is there and cannot be read.
    fn try_ids(&self, kind: &str, account: &str) -> Result<Vec<String>> {
        let mut v: Vec<String> = Self::names_in(&self.dir(kind, account)?)?.into_iter().filter_map(|n| n.strip_suffix(".json").map(String::from)).filter(|id| valid_id(id)).collect();
        v.sort();
        Ok(v)
    }

    // ------------------------------------------------------------ the outbox

    /// Look for a JSON file of an entry, draft or record. `Absent` only when the file really is not there (not found, and not a link that points
    /// nowhere either); every other failure to read it, and a file that does not parse, is `Unreadable`. Only an invalid id or account is an `Err`.
    /// A file that parses but names another account or id than its path is `Unreadable` too ("it names another mail"): nothing is done to the mail it names.
    fn find<T: serde::de::DeserializeOwned + Owned>(&self, kind: &str, account: &str, id: &str, ext: &str) -> Result<Found<T>> {
        let p = self.path(kind, account, id, ext)?;
        match fsutil::read(&p) {
            Ok(raw) => Ok(match serde_json::from_slice::<T>(&raw) {
                Ok(v) if v.owner().is_some_and(|o| o != (account, id)) => Found::Unreadable(p, "it names another mail".to_string()),
                Ok(v) => Found::Read(v),
                Err(e) => Found::Unreadable(p, format!("damaged: {e}")),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && not_there(&p) => Ok(Found::Absent),
            Err(e) => {
                let why = e.to_string();
                let why = why.strip_prefix(&format!("{}: ", p.display())).unwrap_or(&why).to_string();
                Ok(Found::Unreadable(p, why))
            }
        }
    }

    fn find_item(&self, account: &str, id: &str) -> Result<Found<Item>> {
        self.find("outbox", account, id, ".json")
    }

    fn find_draft(&self, account: &str, id: &str) -> Result<Found<DraftFile>> {
        self.find("drafts", account, id, ".json")
    }

    fn read_item(&self, account: &str, id: &str) -> Result<Item> {
        match self.find_item(account, id)? {
            Found::Read(i) => Ok(i),
            Found::Absent => Err("this mail is not in the outbox".into()),
            Found::Unreadable(p, why) => Err(cannot_read(&p, &why)),
        }
    }

    fn write_item(&self, item: &Item) -> Result<()> {
        let json = serde_json::to_vec_pretty(item).map_err(err)?;
        let path = self.path("outbox", &item.account, &item.id, ".json")?;
        self.write(&path, &json)?;
        // tests: the file is in place and the write still fails (a failed sync of the folder after the rename)
        #[cfg(test)]
        if let Some(over) = self.fail_after_item_write.lock().unwrap_or_else(|e| e.into_inner()).take() {
            if !over.is_empty() {
                std::fs::write(&path, over).map_err(err)?;
            }
            return Err("simulated: the folder could not be synced".into());
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn get(&self, account: &str, id: &str) -> Option<Item> {
        let _g = lock();
        match self.find_item(account, id) {
            Ok(Found::Read(i)) => Some(i),
            _ => None,
        }
    }

    /// The outbox entries of an account or of all, oldest first.
    pub fn list(&self, account: Option<&str>) -> Vec<Item> {
        self.listing(account).found
    }

    /// The same look, with the entries that are there and cannot be read and the folders that cannot be read (#1516). Nothing is written.
    pub fn listing(&self, account: Option<&str>) -> Listing<Item> {
        let _g = lock();
        let (pairs, folders) = self.survey("outbox", account);
        let mut found = vec![];
        let mut unreadable = vec![];
        for (acct, id) in pairs {
            match self.find_item(&acct, &id) {
                Ok(Found::Read(i)) => found.push(i),
                Ok(Found::Unreadable(path, _)) => unreadable.push(Unreadable { kind: "outbox", account: acct, id, path }),
                Ok(Found::Absent) | Err(_) => {}
            }
        }
        found.sort_by(|a, b| a.created.cmp(&b.created).then(a.id.cmp(&b.id)));
        Listing { found, unreadable, folders }
    }

    /// The bytes of an entry's message.
    pub fn read_eml(&self, account: &str, id: &str) -> Result<Vec<u8>> {
        fsutil::read(self.path("outbox", account, id, ".eml")?).map_err(err)
    }

    /// Send pressed: the message goes into the outbox (MAIL-132). The draft's files are put away only
    /// after the outbox entry is whole; a crash in between leaves both, and [`Outbox::recover`] puts the draft away.
    /// What is said is true (MAIL-257): an `Err` means that nothing is queued (or, when it says "not known", that the entry could not be looked at);
    /// once the entry is on disk as `Queued` the answer is `Ok`, and a draft that could not be put away is told in `draft_left`.
    pub fn queue(&self, draft: &Draft, built: &Built, now: i64, send_after: i64, date: &str) -> Result<Item> {
        let _g = lock();
        // bytes that were not read back are never queued: the built message holds an empty attachment for good, and a retry would send it as soon as a file
        // of that name and length is in the folder (#1512). Nothing is written; the window keeps its text and attachments.
        if let Some(a) = draft.attachments.iter().find(|a| a.data.is_empty() && !a.file.is_empty() && file_len(&a.file) != Some(0)) {
            return Err(format!("The attachment “{}” could not be read, so the mail was not put in the outbox. Remove it or add the file again, then send.", a.name));
        }
        match self.find_item(&draft.account, &draft.id)? {
            Found::Absent => {}
            // an entry that is there and cannot be read may be a mail that was sent: nothing is written, moved or sent over it (#1512)
            Found::Unreadable(p, why) => return Err(cannot_read(&p, &why)),
            // an undo that marked the entry and then failed (MAIL-134): the text being sent is saved as the draft first, so
            // there is a whole draft at every step; then the entry goes, and the queueing below puts the draft away again
            Found::Read(i) if i.state == State::Undone => {
                self.save_draft_locked(draft, now)?;
                self.put_away_all("outbox", &draft.account, &draft.id, date)?;
            }
            Found::Read(_) => return Err("this mail is in the outbox already".into()),
        }
        let mut d = draft.clone();
        self.write_atts("outbox", &d.account, &d.id, &mut d.attachments)?;
        self.write(&self.path("outbox", &d.account, &d.id, ".eml")?, &built.bytes)?;
        let item = Item {
            version: 1,
            id: d.id.clone(),
            account: d.account.clone(),
            state: State::Queued,
            error: None,
            created: now,
            send_after,
            sent_at: None,
            message_id: built.message_id.clone(),
            from: built.from.clone(),
            recipients: built.recipients.clone(),
            subject: d.subject.clone(),
            copy_done: false,
            draft: d,
            draft_left: None,
        };
        if let Err(e) = self.write_item(&item) {
            // the file may be in place all the same (a failed sync after the rename): what is on disk decides, not the error
            match self.find_item(&item.account, &item.id) {
                Ok(Found::Read(i)) if i.state == State::Queued && i.message_id == item.message_id && i.created == item.created => {}
                Ok(Found::Unreadable(..)) => return Err(format!("It is not known whether the mail was put in the outbox ({e}). Look in the Outbox and in Sent before you send it again.")),
                _ => return Err(e),
            }
        }
        // the entry is `Queued`: the mail is queued, whatever happens to the draft. A mail of this id that was held and then taken back is queued by the person now
        let mut item = item;
        self.release(&item.account, &item.id);
        item.draft_left = self.put_away_draft_after_queue(&item.account, &item.id, date);
        Ok(item)
    }

    /// The draft of a mail that is queued now goes to the trash. Unlike [`Outbox::put_away_all`] it goes on with the other files after a failure, but only
    /// once the JSON is away: while the JSON stays, the draft is listed, and its attachments stay with it. Returns the first reason, or `None` when all is away.
    fn put_away_draft_after_queue(&self, account: &str, id: &str, date: &str) -> Option<String> {
        let mut first = None;
        for ext in [".json", ".eml", ".att", ".attrepl"] {
            if let Err(e) = self.put_away("drafts", account, &format!("{id}{ext}"), date) {
                first.get_or_insert(e);
                if ext == ".json" {
                    break;
                }
            }
        }
        first
    }

    /// The transition to `Sending`, written before anything goes to the network (MAIL-133). Only a
    /// `Queued` entry whose time has come; returns the entry and the exact bytes to send.
    pub fn begin_send(&self, account: &str, id: &str, now: i64) -> Result<(Item, Vec<u8>)> {
        let _g = lock();
        let mut item = self.read_item(account, id)?;
        if item.state != State::Queued {
            return Err(format!("this mail is {} and is not sent again by itself", item.state.label()));
        }
        // its account was away and the mark could not be written: it waits for the person in this run too (MAIL-255)
        if self.is_held(account, id) {
            return Err("this mail waits for you: its mail account was not in Shale's settings".into());
        }
        if now < item.send_after {
            return Err("the time to take it back has not passed yet".into());
        }
        // the mail is not sent without an attachment it was written with: it is put away as not sent, with the reason (MAIL-218)
        let missing = self.missing_atts("outbox", account, id, &item.draft.attachments);
        if !missing.is_empty() {
            let msg = format!("{} The mail was not sent.", missing.join(" "));
            item.state = State::Failed;
            item.error = Some(msg.clone());
            self.write_item(&item)?;
            return Err(msg);
        }
        let bytes = fsutil::read(self.path("outbox", account, id, ".eml")?).map_err(err)?;
        item.state = State::Sending;
        item.error = None;
        self.write_item(&item)?;
        Ok((item, bytes))
    }

    /// How a send ended. Only an entry that is `Sending` can end.
    pub fn finish(&self, account: &str, id: &str, outcome: Outcome, now: i64) -> Result<Item> {
        let _g = lock();
        let mut item = self.read_item(account, id)?;
        if item.state != State::Sending {
            return Err(format!("this mail is {}, not being sent", item.state.label()));
        }
        match outcome {
            Outcome::Sent => {
                item.state = State::Sent;
                item.sent_at = Some(now);
                item.error = None;
            }
            Outcome::Failed(e) => {
                item.state = State::Failed;
                item.error = Some(e);
            }
            Outcome::Unsure(e) => {
                item.state = State::Unsure;
                item.error = Some(e);
            }
        }
        self.write_item(&item)?;
        Ok(item)
    }

    /// The local Sent copy and the append are recorded (or not needed): remember it.
    pub fn mark_copy_done(&self, account: &str, id: &str) -> Result<()> {
        let _g = lock();
        let mut item = self.read_item(account, id)?;
        if item.state != State::Sent {
            return Err("only a sent mail has a Sent copy".into());
        }
        item.copy_done = true;
        self.write_item(&item)
    }

    /// Retry a mail that was not sent (MAIL-136): back to `Queued`, to be sent at once.
    pub fn retry(&self, account: &str, id: &str, now: i64) -> Result<Item> {
        self.requeue(account, id, State::Failed, now)
    }

    /// "Send again" for a mail that may have been sent: the person has looked in Sent and decided.
    pub fn send_again(&self, account: &str, id: &str, now: i64) -> Result<Item> {
        self.requeue(account, id, State::Unsure, now)
    }

    fn requeue(&self, account: &str, id: &str, from: State, now: i64) -> Result<Item> {
        let _g = lock();
        let mut item = self.read_item(account, id)?;
        if item.state != from {
            return Err(format!("this mail is {}", item.state.label()));
        }
        item.state = State::Queued;
        item.send_after = now;
        item.error = None;
        self.write_item(&item)?;
        // the person chose to send it: it is not held any more
        self.release(account, id);
        Ok(item)
    }

    fn release(&self, account: &str, id: &str) {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).remove(&(account.to_string(), id.to_string()));
    }

    /// A queued mail of an account that is not in the settings must be marked as waiting for the person (`hold_for_person`) and is not sent
    /// meanwhile (MAIL-255). Memory only, nothing is written.
    pub fn hold_back(&self, account: &str, id: &str) {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).insert((account.to_string(), id.to_string()));
    }

    /// The mails that still have to be marked.
    pub fn held_mails(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self.held.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect();
        v.sort();
        v
    }

    /// Is this mail held back in this run (the mark of `hold_for_person` could not be written)?
    pub fn is_held(&self, account: &str, id: &str) -> bool {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).contains(&(account.to_string(), id.to_string()))
    }

    /// Mark a held mail (MAIL-255): a `Queued` entry becomes `Failed` with `why`, so that only the person's Retry sends it (`Ok(true)`). Any other
    /// state is left exactly as it is, and an entry that is not there either; both leave the held set (`Ok(false)`). The mail is in the held set
    /// until the write worked, so it is not sent in this run when the write fails (`Err`, and it is still held).
    pub fn hold_for_person(&self, account: &str, id: &str, why: &str) -> Result<bool> {
        let _g = lock();
        let mut item = match self.find_item(account, id)? {
            Found::Read(i) => i,
            Found::Absent => {
                self.release(account, id);
                return Ok(false);
            }
            Found::Unreadable(p, why) => return Err(cannot_read(&p, &why)),
        };
        if item.state != State::Queued {
            self.release(account, id);
            return Ok(false);
        }
        self.hold_back(account, id);
        item.state = State::Failed;
        item.error = Some(why.to_string());
        self.write_item(&item)?;
        self.release(account, id);
        Ok(true)
    }

    /// Does the store hold any draft or outbox folder with something in it? (a look at the disk, nothing is created)
    pub fn holds_mail(&self) -> bool {
        ["drafts", "outbox"].iter().any(|kind| match self.try_accounts(kind) {
            Ok(accounts) => accounts.iter().any(|a| match self.try_ids(kind, a) {
                Ok(ids) => !ids.is_empty(),
                Err(_) => true,
            }),
            // a folder that cannot be read may hold mail: the check looks, and reports it
            Err(_) => true,
        })
    }

    /// Undo send (MAIL-134): only while `Queued`. The entry is marked `Undone` first (so a crash can never send
    /// it), then the draft is written back and the outbox files are put away.
    pub fn undo(&self, account: &str, id: &str, now: i64, date: &str) -> Result<Draft> {
        self.to_draft(account, id, &[State::Queued], now, date)
    }

    /// Edit a mail that was not sent, or may have been, as a draft again.
    pub fn edit(&self, account: &str, id: &str, now: i64, date: &str) -> Result<Draft> {
        self.to_draft(account, id, &[State::Failed, State::Unsure], now, date)
    }

    fn to_draft(&self, account: &str, id: &str, allowed: &[State], now: i64, date: &str) -> Result<Draft> {
        let _g = lock();
        let mut item = self.read_item(account, id)?;
        if !allowed.contains(&item.state) {
            return Err(match item.state {
                State::Sending => "it is being sent right now".to_string(),
                s => format!("this mail is {}", s.label()),
            });
        }
        item.state = State::Undone;
        self.write_item(&item)?;
        // the person took it back and the mark `Undone` is written: nothing marks it any more (before that, a failed write leaves it Queued and held)
        self.release(account, id);
        self.finish_undo(&item, now, date)
    }

    /// The second half of an undo: the draft is written, then the outbox files are put away.
    fn finish_undo(&self, item: &Item, now: i64, date: &str) -> Result<Draft> {
        let mut d = item.draft.clone();
        let mut problems = vec![];
        self.read_atts("outbox", &item.account, &item.id, &mut d.attachments, &mut problems)?;
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        // the draft is saved without the lock held a second time (we hold it)
        self.save_draft_locked(&d, now)?;
        self.put_away_all("outbox", &item.account, &item.id, date)?;
        Ok(d)
    }

    fn save_draft_locked(&self, draft: &Draft, now: i64) -> Result<()> {
        let mut d = draft.clone();
        self.write_atts("drafts", &d.account, &d.id, &mut d.attachments)?;
        // the message file is for other programs: built leniently, and left out if it cannot be built (the JSON is the draft)
        if let Ok(b) = crate::mail::compose::build(&d, &BuildOptions { now, lenient: true, ..BuildOptions::default() }) {
            self.write(&self.path("drafts", &d.account, &d.id, ".eml")?, &b.bytes)?;
        }
        let json = serde_json::to_vec_pretty(&DraftFile { version: 1, saved: now, draft: d }).map_err(err)?;
        // a draft file that is there and cannot be read is never written over: it goes to the trash as it is, then the new one is written (#1512).
        // No step when the draft is absent or readable.
        if let Found::Unreadable(..) = self.find_draft(&draft.account, &draft.id)? {
            self.put_away("drafts", &draft.account, &format!("{}.json", draft.id), &crate::today::today_string())?;
        }
        self.write(&self.path("drafts", &draft.account, &draft.id, ".json")?, &json)
    }

    /// Put a finished entry away (Discard, or dismissing a sent one). Not while waiting or sending.
    pub fn discard(&self, account: &str, id: &str, date: &str) -> Result<()> {
        let _g = lock();
        let item = self.read_item(account, id)?;
        if matches!(item.state, State::Queued | State::Sending) {
            return Err("take it back first (Undo), it is waiting to be sent".into());
        }
        // a draft of the same id is what a queue that could not put it away left (MAIL-257): it goes first, or the mail could be sent a second time from it
        // once its entry is gone. The draft of an `Undone` mail is the mail itself and stays. A draft that cannot be read is left as it is (`recover` reports it).
        if item.state != State::Undone && matches!(self.find_draft(account, id)?, Found::Read(_)) {
            self.put_away_all("drafts", account, id, date).map_err(|e| format!("the old draft of this mail could not be moved to the trash, so the entry stays in the outbox ({e})"))?;
        }
        self.put_away_all("outbox", account, id, date)?;
        self.release(account, id);
        Ok(())
    }

    /// The check at start-up (MAIL-130, MAIL-133). Run it once before anything is sent. Every entry is checked on its own: one that cannot be read
    /// is reported in `unreadable` and left exactly as it is, one whose check fails is reported in `failed`, and the others are still checked (#1512).
    pub fn recover(&self, now: i64, date: &str) -> Result<Recovery> {
        let _g = lock();
        let mut r = Recovery::default();
        for acct in self.recover_names(self.try_accounts("outbox"), &mut r) {
            for id in self.recover_names(self.try_ids("outbox", &acct), &mut r) {
                match self.find_item(&acct, &id) {
                    Ok(Found::Read(item)) => {
                        if let Err(e) = self.recover_item(&acct, &id, item, now, date, &mut r) {
                            r.failed.push(format!("{acct}/{id}: {e}"));
                        }
                    }
                    Ok(Found::Unreadable(path, _)) => r.unreadable.push(Unreadable { kind: "outbox", account: acct.clone(), id: id.clone(), path }),
                    Ok(Found::Absent) | Err(_) => {}
                }
            }
        }
        for acct in self.recover_names(self.try_accounts("drafts"), &mut r) {
            for id in self.recover_names(self.try_ids("drafts", &acct), &mut r) {
                match self.find_draft(&acct, &id) {
                    Ok(Found::Read(_)) => {}
                    // never moved or written over: it may be the only copy of a text (the entry of an `Undone` mail is kept for it too)
                    Ok(Found::Unreadable(path, _)) => {
                        r.unreadable.push(Unreadable { kind: "drafts", account: acct.clone(), id: id.clone(), path });
                        continue;
                    }
                    Ok(Found::Absent) | Err(_) => continue,
                }
                // a draft that has the id of a mail in the outbox: the mail was queued, the draft is stale
                match self.find_item(&acct, &id) {
                    Ok(Found::Read(i)) if i.state != State::Undone => match self.put_away_all("drafts", &acct, &id, date) {
                        Ok(()) => r.drafts_superseded += 1,
                        Err(e) => r.failed.push(format!("{acct}/{id}: {e}")),
                    },
                    // an entry that cannot be read leaves the draft where it is, as the only copy that can be read (reported above)
                    Ok(Found::Unreadable(..)) => {}
                    _ => {}
                }
            }
        }
        Ok(r)
    }

    /// The names of a folder for the start-up check: a folder that is there and cannot be read is reported and looks empty, so the others are still checked.
    fn recover_names(&self, names: Result<Vec<String>>, r: &mut Recovery) -> Vec<String> {
        names.unwrap_or_else(|e| {
            r.failed.push(e);
            vec![]
        })
    }

    /// `acct` and `id` are those of the file's path, never those the content names (`find` has refused a file that names another mail).
    fn recover_item(&self, acct: &str, id: &str, mut item: Item, now: i64, date: &str, r: &mut Recovery) -> Result<()> {
        match item.state {
            State::Sending => {
                item.state = State::Unsure;
                item.error = Some("Shale was closed while this mail was being sent".into());
                self.write_item(&item)?;
                r.unsure.push(id.to_string());
            }
            State::Undone => {
                // an undo that was cut off: the draft may be there already
                match self.find_draft(acct, id)? {
                    // the draft is there and cannot be read: the good copy in the outbox is not put away, both stay (the draft is reported with the unreadable drafts)
                    Found::Unreadable(..) => return Ok(()),
                    Found::Read(_) => {}
                    Found::Absent => {
                        let mut d = item.draft.clone();
                        let mut problems = vec![];
                        self.read_atts("outbox", acct, id, &mut d.attachments, &mut problems)?;
                        self.save_draft_locked(&d, now)?;
                    }
                }
                self.put_away_all("outbox", acct, id, date)?;
                r.undone_finished += 1;
            }
            _ => {}
        }
        Ok(())
    }
}

/// How a send ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Sent,
    Failed(String),
    Unsure(String),
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::mail::compose::{build, new_draft};
    use std::sync::Arc;

    pub const NOW: i64 = 1_794_657_600;
    pub const DATE: &str = "2026-11-14";

    pub fn temp(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("outbox-{tag}"))
    }

    pub fn draft(account: &str, subject: &str, body: &str) -> Draft {
        let mut d = new_draft(account, "Ada", "ada@example.com", "");
        d.to = "Bob <bob@x.de>".into();
        d.subject = subject.into();
        d.body = body.into();
        d
    }

    fn built(d: &Draft) -> Built {
        build(d, &BuildOptions { now: NOW, ..BuildOptions::default() }).unwrap()
    }

    fn files(root: &Path) -> Vec<String> {
        fn walk(p: &Path, base: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                let q = e.path();
                if q.is_dir() {
                    walk(&q, base, out);
                } else {
                    // always with "/", so the expectations read the same on every system
                    out.push(q.strip_prefix(base).unwrap().components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"));
                }
            }
        }
        let mut v = vec![];
        walk(root, root, &mut v);
        v.sort();
        v
    }

    // spec: MAIL-130
    #[test]
    fn a_draft_is_saved_as_eml_json_and_attachments_and_comes_back_whole() {
        let root = temp("draft");
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "Plans für Köln", "Hallo\n\nText äöü");
        d.attachments.push(Att { name: "Grundriß EG.pdf".into(), mime: "application/pdf".into(), data: Arc::new((0..=255u8).collect()), file: String::new(), choice: None });
        d.bcc = "hidden@x.de".into();
        ob.save_draft(&d, NOW).unwrap();
        let f = files(&root);
        assert!(f.iter().any(|p| p == &format!("drafts/acct1/{}.eml", d.id)), "{f:?}");
        assert!(f.iter().any(|p| p == &format!("drafts/acct1/{}.json", d.id)));
        assert!(f.iter().any(|p| p.starts_with(&format!("drafts/acct1/{}.att/0-256-", d.id))), "{f:?}");
        // the message file is a message other programs can read (and has the Bcc of a draft)
        let eml = crate::mail::parse(&std::fs::read(root.join(format!("drafts/acct1/{}.eml", d.id))).unwrap());
        assert_eq!(eml.subject, "Plans für Köln");
        assert_eq!(eml.attachments.len(), 1);
        let (back, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert!(problems.is_empty());
        assert_eq!((back.subject.as_str(), back.body.as_str(), back.bcc.as_str()), ("Plans für Köln", "Hallo\n\nText äöü", "hidden@x.de"));
        assert_eq!(back.attachments[0].data.as_slice(), (0..=255u8).collect::<Vec<_>>().as_slice());
        // saving again changes the text and keeps the attachment file
        let mut d2 = back.clone();
        d2.body = "changed".into();
        ob.save_draft(&d2, NOW + 5).unwrap();
        assert_eq!(ob.load_draft("acct1", &d.id).unwrap().0.body, "changed");
        let list = ob.list_drafts(None);
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].subject.as_str(), list[0].attachments, list[0].saved), ("Plans für Köln", 1, NOW + 5));
        // a half-typed address, a line break in a field, no recipient at all: still saved (nothing to lose)
        let mut d3 = draft("acct1", "x\ny", "UNTYPED-TEXT");
        d3.to = "half typed, ok@x.de".into();
        d3.attachments.push(Att { name: "a\r\nb".into(), mime: "x/y".into(), data: Arc::new(vec![1]), file: String::new(), choice: None });
        ob.save_draft(&d3, NOW).unwrap();
        assert_eq!(ob.load_draft("acct1", &d3.id).unwrap().0.to, "half typed, ok@x.de", "the draft keeps what was typed");
        let m = crate::mail::parse(&std::fs::read(root.join(format!("drafts/acct1/{}.eml", d3.id))).unwrap());
        assert_eq!(m.to, "ok@x.de");
    }

    // spec: MAIL-130
    #[test]
    fn a_crash_at_any_step_of_a_save_leaves_the_last_whole_draft() {
        let root = temp("draft-crash");
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "S", "version one");
        d.attachments.push(Att { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"one".to_vec()), file: String::new(), choice: None });
        ob.save_draft(&d, NOW).unwrap();
        for n in 0..6 {
            let mut d2 = d.clone();
            d2.body = format!("version two {n}");
            d2.attachments.push(Att { name: format!("b{n}.txt"), mime: "text/plain".into(), data: Arc::new(vec![n as u8; 3]), file: String::new(), choice: None });
            ob.crash_at_step(n);
            let r = ob.save_draft(&d2, NOW + 1);
            ob.no_crash();
            let (now_draft, problems) = ob.load_draft("acct1", &d.id).unwrap();
            assert!(problems.is_empty(), "step {n}: {problems:?}");
            if r.is_ok() {
                assert_eq!(now_draft.body, format!("version two {n}"));
            } else {
                // the JSON is the commit point: until it is written the draft is the old whole one
                assert!(now_draft.body == "version one" || now_draft.body == format!("version two {n}"), "step {n}: {}", now_draft.body);
                assert_eq!(now_draft.attachments.iter().map(|a| a.data.len()).sum::<usize>(), if now_draft.body == "version one" { 3 } else { 3 + 3 }, "step {n}");
            }
        }
    }

    // spec: MAIL-131
    #[test]
    fn discarding_a_draft_moves_its_files_to_the_trash_and_nothing_is_deleted() {
        let root = temp("discard");
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "S", "precious text");
        d.attachments.push(Att { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"x".to_vec()), file: String::new(), choice: None });
        ob.save_draft(&d, NOW).unwrap();
        let before = files(&root).len();
        ob.discard_draft("acct1", &d.id, DATE).unwrap();
        assert!(ob.list_drafts(None).is_empty());
        let f = files(&root);
        assert_eq!(f.len(), before, "every file is still on disk: {f:?}");
        assert!(f.iter().all(|p| p.starts_with(&format!(".trash/{DATE}/drafts/acct1/"))), "{f:?}");
        // discarding again (nothing there) is fine, and a second draft with the same id does not overwrite the first
        ob.discard_draft("acct1", &d.id, DATE).unwrap();
        ob.save_draft(&d, NOW).unwrap();
        ob.discard_draft("acct1", &d.id, DATE).unwrap();
        assert_eq!(files(&root).len(), before * 2);
    }

    // spec: MAIL-254, MAIL-132
    #[test]
    fn queueing_writes_the_exact_bytes_and_the_state_machine_allows_only_its_transitions() {
        let root = temp("states");
        let ob = Outbox::new(&root);
        let d = draft("acct1", "Hello", "body");
        ob.save_draft(&d, NOW).unwrap();
        let b = built(&d);
        let item = ob.queue(&d, &b, NOW, NOW + 10, DATE).unwrap();
        assert_eq!(item.state, State::Queued);
        assert_eq!(ob.read_eml("acct1", &d.id).unwrap(), b.bytes);
        assert!(ob.list_drafts(None).is_empty(), "the draft is put away");
        assert!(files(&root).iter().any(|p| p.starts_with(".trash/")));
        assert!(ob.queue(&d, &b, NOW, NOW, DATE).is_err_and(|e| e.contains("already")), "no second entry for the same mail");
        // not before the time
        assert!(ob.begin_send("acct1", &d.id, NOW + 9).is_err_and(|e| e.contains("not passed")));
        assert_eq!(ob.get("acct1", &d.id).unwrap().state, State::Queued);
        let (it, bytes) = ob.begin_send("acct1", &d.id, NOW + 10).unwrap();
        assert_eq!((it.state, bytes), (State::Sending, b.bytes.clone()));
        // sending: no second begin, no undo, no retry, no discard, no edit
        assert!(ob.begin_send("acct1", &d.id, NOW + 99).is_err());
        assert!(ob.undo("acct1", &d.id, NOW, DATE).is_err_and(|e| e.contains("being sent")));
        assert!(ob.retry("acct1", &d.id, NOW).is_err());
        assert!(ob.send_again("acct1", &d.id, NOW).is_err());
        assert!(ob.discard("acct1", &d.id, DATE).is_err());
        assert!(ob.edit("acct1", &d.id, NOW, DATE).is_err());
        let it = ob.finish("acct1", &d.id, Outcome::Sent, NOW + 11).unwrap();
        assert_eq!((it.state, it.sent_at), (State::Sent, Some(NOW + 11)));
        // sent: nothing sends it again, not even by retry; finishing twice is refused
        assert!(ob.begin_send("acct1", &d.id, NOW + 99).is_err());
        assert!(ob.retry("acct1", &d.id, NOW).is_err());
        assert!(ob.send_again("acct1", &d.id, NOW).is_err());
        assert!(ob.finish("acct1", &d.id, Outcome::Sent, NOW).is_err());
        ob.mark_copy_done("acct1", &d.id).unwrap();
        assert!(ob.get("acct1", &d.id).unwrap().copy_done);
        // dismissing a sent mail puts it away
        ob.discard("acct1", &d.id, DATE).unwrap();
        assert!(ob.list(None).is_empty());
    }

    // spec: MAIL-136
    #[test]
    fn a_failed_mail_waits_for_the_person_and_retry_edit_and_discard_are_theirs() {
        let root = temp("failed");
        let ob = Outbox::new(&root);
        let d = draft("acct1", "F", "text");
        ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
        ob.begin_send("acct1", &d.id, NOW).unwrap();
        let it = ob.finish("acct1", &d.id, Outcome::Failed("550 no such user".into()), NOW).unwrap();
        assert_eq!((it.state, it.error.as_deref()), (State::Failed, Some("550 no such user")));
        // nothing else moves it: a start-up check leaves it alone, and it cannot be begun
        assert_eq!(ob.recover(NOW, DATE).unwrap(), Recovery::default());
        assert!(ob.begin_send("acct1", &d.id, NOW).is_err());
        assert!(ob.send_again("acct1", &d.id, NOW).is_err(), "send again is for the unsure ones");
        let it = ob.retry("acct1", &d.id, NOW + 5).unwrap();
        assert_eq!((it.state, it.send_after, it.error), (State::Queued, NOW + 5, None));
        ob.begin_send("acct1", &d.id, NOW + 5).unwrap();
        ob.finish("acct1", &d.id, Outcome::Failed("again".into()), NOW).unwrap();
        let back = ob.edit("acct1", &d.id, NOW, DATE).unwrap();
        assert_eq!(back.body, "text");
        assert_eq!(ob.load_draft("acct1", &d.id).unwrap().0.body, "text");
        assert!(ob.list(None).is_empty());
    }

    // spec: MAIL-253, #1491
    // Take out `choice` from what is saved of an attachment (`#[serde(skip)]` on `Att::choice`): the draft, the outbox entry and the undone mail lose it.
    #[test]
    fn mail_253_the_choice_for_a_note_survives_a_saved_draft_the_outbox_and_undo_send() {
        use crate::mail::compose::PrivateChoice;
        let root = temp("choice");
        let ob = Outbox::new(&root);
        let choice = Some(PrivateChoice::Stripped { comments: 2, versions: 1 });
        let mut d = draft("acct1", "C", "text");
        d.attachments.push(Att { name: "Plan.md".into(), mime: "text/markdown".into(), data: Arc::new(b"# Plan\n".to_vec()), file: String::new(), choice });
        ob.save_draft(&d, NOW).unwrap();
        assert_eq!(ob.load_draft("acct1", &d.id).unwrap().0.attachments[0].choice, choice);
        ob.queue(&d, &built(&d), NOW, NOW + 10, DATE).unwrap();
        assert_eq!(ob.list(None)[0].draft.attachments[0].choice, choice);
        let back = ob.undo("acct1", &d.id, NOW + 3, DATE).unwrap();
        assert_eq!(back.attachments[0].choice, choice);
        assert_eq!(ob.load_draft("acct1", &d.id).unwrap().0.attachments[0].choice, choice);
    }

    // spec: MAIL-134
    #[test]
    fn undo_gives_the_draft_back_with_attachments_and_only_while_queued() {
        let root = temp("undo");
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "U", "typed text");
        d.attachments.push(Att { name: "a.bin".into(), mime: "application/octet-stream".into(), data: Arc::new(vec![9, 8, 7]), file: String::new(), choice: None });
        ob.queue(&d, &built(&d), NOW, NOW + 10, DATE).unwrap();
        let back = ob.undo("acct1", &d.id, NOW + 3, DATE).unwrap();
        assert_eq!((back.body.as_str(), back.attachments[0].data.as_slice()), ("typed text", &[9u8, 8, 7][..]));
        assert!(ob.list(None).is_empty());
        let (loaded, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert!(problems.is_empty());
        assert_eq!(loaded.body, "typed text");
        // it can be queued again (the same id is free again)
        ob.queue(&loaded, &built(&loaded), NOW, NOW, DATE).unwrap();
        assert!(ob.begin_send("acct1", &d.id, NOW).is_ok());
    }

    // spec: MAIL-133
    #[test]
    fn a_mail_found_sending_at_start_up_is_unsure_and_never_sent_by_itself() {
        let root = temp("unsure");
        let ob = Outbox::new(&root);
        let d = draft("acct1", "X", "text");
        ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
        ob.begin_send("acct1", &d.id, NOW).unwrap();
        // the program dies here; a new run starts
        let ob = Outbox::new(&root);
        let r = ob.recover(NOW + 60, DATE).unwrap();
        assert_eq!(r.unsure, vec![d.id.clone()]);
        let it = ob.get("acct1", &d.id).unwrap();
        assert_eq!(it.state, State::Unsure);
        assert!(it.error.unwrap().contains("closed while"));
        assert!(ob.begin_send("acct1", &d.id, NOW + 99).is_err(), "not sent again by itself");
        assert_eq!(ob.recover(NOW + 99, DATE).unwrap(), Recovery::default(), "and the check changes nothing a second time");
        // only the person's explicit choice queues it again
        let it = ob.send_again("acct1", &d.id, NOW + 100).unwrap();
        assert_eq!(it.state, State::Queued);
        // the end of a send without an answer is the same state
        ob.begin_send("acct1", &d.id, NOW + 100).unwrap();
        let it = ob.finish("acct1", &d.id, Outcome::Unsure("no answer".into()), NOW + 101).unwrap();
        assert_eq!(it.state, State::Unsure);
    }

    /// Every typed text is in a draft, in the outbox or in the trash; none is gone.
    fn text_survives(root: &Path, text: &str) -> bool {
        fn walk(p: &Path, text: &str) -> bool {
            for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                let q = e.path();
                if q.is_dir() {
                    if walk(&q, text) {
                        return true;
                    }
                } else if q.extension().is_some_and(|x| x == "json") && std::fs::read_to_string(&q).is_ok_and(|s| s.contains(text)) {
                    return true;
                }
            }
            false
        }
        walk(root, text)
    }

    // spec: MAIL-130, MAIL-132, MAIL-133
    #[test]
    fn a_crash_at_every_step_of_queuing_undoing_and_sending_loses_no_text_and_sends_nothing() {
        for n in 0..12 {
            let root = temp(&format!("crash-q{n}"));
            let ob = Outbox::new(&root);
            let d = draft("acct1", "Subject", "UNIQUE-TEXT-queue");
            ob.save_draft(&d, NOW).unwrap();
            ob.crash_at_step(n);
            let queued = ob.queue(&d, &built(&d), NOW, NOW + 10, DATE);
            ob.no_crash();
            assert!(text_survives(&root, "UNIQUE-TEXT-queue"), "queue, crash at {n}");
            // the next start
            let ob = Outbox::new(&root);
            ob.recover(NOW + 1, DATE).unwrap();
            let (drafts, items) = (ob.list_drafts(None), ob.list(None));
            assert!(drafts.len() + items.len() >= 1, "queue, crash at {n}: the mail is somewhere");
            assert!(drafts.is_empty() || items.is_empty(), "queue, crash at {n}: not both a draft and a queued mail: {} drafts, {} items", drafts.len(), items.len());
            assert!(items.iter().all(|i| i.state == State::Queued), "queued, never sending");
            if queued.is_ok() {
                assert_eq!(items.len(), 1);
            }
        }
        for n in 0..14 {
            let root = temp(&format!("crash-u{n}"));
            let ob = Outbox::new(&root);
            let d = draft("acct1", "Subject", "UNIQUE-TEXT-undo");
            ob.queue(&d, &built(&d), NOW, NOW + 10, DATE).unwrap();
            ob.crash_at_step(n);
            let _ = ob.undo("acct1", &d.id, NOW + 2, DATE);
            ob.no_crash();
            assert!(text_survives(&root, "UNIQUE-TEXT-undo"), "undo, crash at {n}");
            let ob = Outbox::new(&root);
            ob.recover(NOW + 3, DATE).unwrap();
            // an undone mail is never queued for sending, whatever happened
            for i in ob.list(None) {
                assert!(i.state == State::Queued && n < 1, "undo, crash at {n}: only a crash before the mark leaves it queued ({:?})", i.state);
                assert!(ob.begin_send("acct1", &i.id, NOW + 99).is_ok() || n >= 1);
            }
            let drafts = ob.list_drafts(None);
            let items = ob.list(None);
            assert_eq!(drafts.len() + items.len(), 1, "undo, crash at {n}: the mail is in exactly one place");
        }
        for n in 0..4 {
            let root = temp(&format!("crash-s{n}"));
            let ob = Outbox::new(&root);
            let d = draft("acct1", "Subject", "UNIQUE-TEXT-send");
            ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
            ob.crash_at_step(n);
            let began = ob.begin_send("acct1", &d.id, NOW);
            ob.no_crash();
            let ob = Outbox::new(&root);
            ob.recover(NOW + 1, DATE).unwrap();
            let it = ob.get("acct1", &d.id).unwrap();
            // a crash before the state was written: still queued (nothing went out); after it: unsure, never queued again by itself
            assert!(if began.is_ok() { it.state == State::Unsure } else { it.state == State::Queued }, "send, crash at {n}: {:?}", it.state);
            assert!(text_survives(&root, "UNIQUE-TEXT-send"));
        }
    }

    /// A mail with an attachment, queued, whose undo then failed after the mark (the attachment file is gone from the outbox
    /// folder): the entry stays `Undone` and no draft was written.
    fn undone_by_a_failed_undo(root: &Path) -> (Outbox, Draft) {
        let ob = Outbox::new(root);
        let mut d = draft("acct1", "Subject", "UNIQUE-TEXT-again");
        d.attachments.push(Att { name: "a.bin".into(), mime: "application/octet-stream".into(), data: Arc::new(vec![9, 8, 7]), file: String::new(), choice: None });
        let item = ob.queue(&d, &built(&d), NOW, NOW + 10, DATE).unwrap();
        std::fs::remove_file(root.join("outbox").join("acct1").join(format!("{}.att", d.id)).join(&item.draft.attachments[0].file)).unwrap();
        assert!(ob.undo("acct1", &d.id, NOW + 1, DATE).is_err());
        assert_eq!(ob.get("acct1", &d.id).unwrap().state, State::Undone);
        assert!(ob.list_drafts(None).is_empty());
        (ob, d)
    }

    // spec: MAIL-134, #1507
    // Take out the `Some(i) if i.state == State::Undone` arm of `Outbox::queue`: the first queue is refused as "in the outbox already".
    // Take out the `put_away_all("outbox", …)` line of that arm: the entry is still Undone and the new Queued write is the only change; the att bytes assertion
    // and the single-entry assertion hold, but the trash assertion fails.
    #[test]
    fn a_mail_whose_undo_failed_after_the_mark_can_be_queued_and_is_sent_once() {
        let root = temp("undone-queue");
        let (ob, d) = undone_by_a_failed_undo(&root);
        let b = built(&d);
        let item = ob.queue(&d, &b, NOW + 5, NOW + 5, DATE).unwrap();
        assert_eq!(item.state, State::Queued);
        let all = ob.list(None);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].state, State::Queued);
        let att = root.join("outbox").join("acct1").join(format!("{}.att", d.id)).join(&all[0].draft.attachments[0].file);
        assert_eq!(std::fs::read(att).unwrap(), vec![9, 8, 7], "the attachment is whole");
        assert!(ob.list_drafts(None).is_empty(), "the draft is put away, as after any queue");
        assert!(files(&root).iter().any(|p| p.starts_with(".trash/") && p.contains("outbox") && p.ends_with(".json")), "the Undone entry is in the trash");
        let (it, bytes) = ob.begin_send("acct1", &d.id, NOW + 5).unwrap();
        assert_eq!((it.state, bytes), (State::Sending, b.bytes.clone()));
        assert!(ob.queue(&d, &b, NOW + 6, NOW + 6, DATE).is_err_and(|e| e.contains("already")), "a second queue is refused");
        assert!(ob.begin_send("acct1", &d.id, NOW + 7).is_err(), "sent once");
    }

    // spec: MAIL-134, #1507
    // Change the `Undone` arm of `Outbox::queue` to `Some(_)` (every state is put away and queued over): the first assertion in the loop (the refusal) fails, for Queued already.
    #[test]
    fn queue_still_refuses_an_entry_in_any_other_state_and_changes_none_of_its_files() {
        for state in [State::Queued, State::Sending, State::Sent, State::Failed, State::Unsure] {
            let root = temp(&format!("undone-other-{state:?}"));
            let ob = Outbox::new(&root);
            let d = draft("acct1", "Subject", "UNIQUE-TEXT-other");
            ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
            match state {
                State::Queued => {}
                State::Sending => {
                    ob.begin_send("acct1", &d.id, NOW).unwrap();
                }
                State::Sent => {
                    ob.begin_send("acct1", &d.id, NOW).unwrap();
                    ob.finish("acct1", &d.id, Outcome::Sent, NOW + 1).unwrap();
                }
                State::Failed => {
                    ob.begin_send("acct1", &d.id, NOW).unwrap();
                    ob.finish("acct1", &d.id, Outcome::Failed("no".into()), NOW + 1).unwrap();
                }
                _ => {
                    ob.begin_send("acct1", &d.id, NOW).unwrap();
                    ob.finish("acct1", &d.id, Outcome::Unsure("?".into()), NOW + 1).unwrap();
                }
            }
            let snapshot = |ob: &Outbox| (files(&root), ob.get("acct1", &d.id).unwrap(), ob.read_eml("acct1", &d.id).unwrap());
            let before = snapshot(&ob);
            let mut other = draft("acct1", "Other", "OTHER-TEXT");
            other.id = d.id.clone();
            assert!(ob.queue(&other, &built(&other), NOW + 9, NOW + 9, DATE).is_err_and(|e| e.contains("already")), "{state:?}");
            assert_eq!(snapshot(&ob), before, "{state:?}: nothing changed");
            assert_eq!(before.1.state, state);
        }
    }

    // spec: MAIL-134, #1507
    // Swap the two lines of the `Undone` arm of `Outbox::queue` (put the entry away before the draft is saved): a crash between them (n = 3) leaves
    // neither a draft nor a mail after `recover` (the text is only in the trash), and the count assertion fails.
    // Take out `self.save_draft_locked(draft, now)?;` there: the same for every n from 3 on in which the queue did not get as far as its own commit.
    // Durable steps of the queue (a failed one fails every later one too): 0 attachment, 1 .eml, 2 .json of the draft; 3 .json, 4 .eml, 5 .att folder of the entry
    // go to the trash; 6 attachment, 7 .eml, 8 .json of the queued mail; from 9 on the entry is queued and the answer is Ok (MAIL-257), and 9, 10, 11 are the draft's .json, .eml, .att going to the trash.
    #[test]
    fn a_crash_at_every_step_of_queueing_an_undone_mail_leaves_a_whole_draft_or_a_whole_mail_never_both() {
        for retry in [false, true] {
            for n in 0..14 {
                let root = temp(&format!("undone-crash-{retry}-{n}"));
                let (ob, d) = undone_by_a_failed_undo(&root);
                ob.crash_at_step(n);
                let queued = ob.queue(&d, &built(&d), NOW + 5, NOW + 5, DATE);
                ob.no_crash();
                assert_eq!(queued.is_ok(), n >= 9, "crash at {n}");
                assert!(text_survives(&root, "UNIQUE-TEXT-again"), "crash at {n}");
                // the next try, without a restart in between: whenever the entry is not there or is still the Undone one (a Queued one is refused as always)
                if retry && queued.is_err() && ob.get("acct1", &d.id).is_none_or(|i| i.state == State::Undone) {
                    ob.queue(&d, &built(&d), NOW + 6, NOW + 6, DATE).unwrap();
                }
                let ob = Outbox::new(&root);
                ob.recover(NOW + 7, DATE).unwrap();
                let (drafts, items) = (ob.list_drafts(None), ob.list(None));
                assert_eq!(drafts.len() + items.len(), 1, "retry {retry}, crash at {n}: exactly one of draft and mail: {} drafts, {} items", drafts.len(), items.len());
                assert!(items.iter().all(|i| i.state == State::Queued));
                // n = 0..8: no Queued entry yet, so a retry queues it; n = 9..11: the entry is Queued and `recover` puts the draft away
                if queued.is_ok() || retry {
                    assert_eq!(items.len(), 1, "retry {retry}, crash at {n}");
                }
                // the attachment is whole wherever step 1 (the draft, steps 0..2) was completed
                for i in &items {
                    let att = root.join("outbox").join("acct1").join(format!("{}.att", d.id)).join(&i.draft.attachments[0].file);
                    assert_eq!(std::fs::read(att).unwrap(), vec![9, 8, 7], "retry {retry}, crash at {n}: the queued mail");
                }
                // n < 3 without a retry: the draft was cut off inside step 1 and the attachment file of the outbox was already gone before this queue (the failed undo),
                // so `recover` can only build a draft without its bytes; that is the state before this change and is not asserted
                if n >= 3 {
                    for info in &drafts {
                        let (back, problems) = ob.load_draft("acct1", &info.id).unwrap();
                        assert!(problems.is_empty(), "retry {retry}, crash at {n}: {problems:?}");
                        assert_eq!(back.attachments[0].data.as_slice(), &[9u8, 8, 7][..], "retry {retry}, crash at {n}: the draft");
                    }
                }
            }
        }
    }

    /// Every file below the root with its bytes.
    fn snap(root: &Path) -> Vec<(String, Vec<u8>)> {
        files(root)
            .into_iter()
            .map(|f| {
                let bytes = std::fs::read(root.join(&f)).unwrap();
                (f, bytes)
            })
            .collect()
    }

    fn entry_json(root: &Path, id: &str) -> PathBuf {
        root.join("outbox").join("acct1").join(format!("{id}.json"))
    }

    // spec: MAIL-254, #1512
    // Take out the `Found::Unreadable(p, why) => return Err(cannot_read(&p, &why)),` arm of `Outbox::queue`: the queue goes on, writes a Queued entry over the
    // damaged (or fails on the folder after it wrote the attachments): the refusal assertion fails.
    // Make `save_draft` refuse like `queue` (`?` on `cannot_read` there): the `save_draft(..).unwrap()` below fails and the text has no place.
    // Make the last loop of `recover` put the draft away when its entry is `Unreadable`: `list_drafts` is empty after the check.
    #[test]
    fn an_outbox_entry_that_cannot_be_read_is_never_written_over_and_the_text_of_the_draft_stays_safe() {
        for how in ["damaged", "a folder in its place"] {
            let root = temp(&format!("unreadable-{}", how.len()));
            let ob = Outbox::new(&root);
            let mut d = draft("acct1", "Subject", "UNIQUE-TEXT-unreadable");
            d.attachments.push(Att { name: "a.bin".into(), mime: "application/octet-stream".into(), data: Arc::new(vec![9, 8, 7]), file: String::new(), choice: None });
            ob.save_draft(&d, NOW).unwrap();
            ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
            ob.begin_send("acct1", &d.id, NOW).unwrap();
            ob.finish("acct1", &d.id, Outcome::Sent, NOW + 1).unwrap();
            let json = entry_json(&root, &d.id);
            if how == "damaged" {
                std::fs::write(&json, b"{ not json").unwrap();
            } else {
                std::fs::remove_file(&json).unwrap();
                std::fs::create_dir(&json).unwrap();
            }
            let before = snap(&root);
            let outbox_part = |v: Vec<(String, Vec<u8>)>| v.into_iter().filter(|(f, _)| f.starts_with("outbox/")).collect::<Vec<_>>();
            let e = ob.queue(&d, &built(&d), NOW + 2, NOW + 2, DATE).unwrap_err();
            assert!(e.contains("cannot read") && e.contains("Look in Sent") && e.contains(&json.display().to_string()), "{how}: {e}");
            assert_eq!(snap(&root), before, "{how}: nothing was written, moved or put away");
            assert_eq!(json.is_dir(), how != "damaged");
            assert!(ob.retry("acct1", &d.id, NOW).is_err_and(|e| e.contains("cannot read")), "{how}");
            assert!(ob.begin_send("acct1", &d.id, NOW + 9).is_err(), "{how}");
            assert!(ob.get("acct1", &d.id).is_none() && ob.list(None).is_empty());
            // the typed text has a place: writing the draft does not touch the entry
            ob.save_draft(&d, NOW + 3).unwrap();
            assert_eq!(ob.list_drafts(None).len(), 1, "{how}");
            assert_eq!(outbox_part(snap(&root)), outbox_part(before.clone()), "{how}: the entry is as it was");
            // the next start keeps the draft and says what it found
            let r = ob.recover(NOW + 4, DATE).unwrap();
            assert_eq!((r.unreadable.len(), r.drafts_superseded, r.failed.len()), (1, 0, 0), "{how}: {r:?}");
            assert_eq!((r.unreadable[0].kind, r.unreadable[0].id.as_str(), &r.unreadable[0].path), ("outbox", d.id.as_str(), &json), "{how}");
            let (back, problems) = ob.load_draft("acct1", &d.id).unwrap();
            assert!(problems.is_empty() && back.body.contains("UNIQUE-TEXT-unreadable") && back.attachments[0].data.as_slice() == [9u8, 8, 7], "{how}");
            assert_eq!(outbox_part(snap(&root)), outbox_part(before.clone()), "{how}");
            // and it is still refused when the person sends it
            assert!(ob.queue(&back, &built(&back), NOW + 5, NOW + 5, DATE).is_err_and(|e| e.contains("cannot read")), "{how}");
            assert_eq!(outbox_part(snap(&root)), outbox_part(before), "{how}");
            assert_eq!(ob.list_drafts(None).len(), 1, "{how}: the draft is still there");
        }
    }

    // spec: MAIL-254, #1512
    // Make `find` take any `NotFound` of the read for `Absent` (drop the `symlink_metadata` check): the link counts as no entry and the queue writes over it.
    #[cfg(unix)]
    #[test]
    fn a_link_that_points_nowhere_in_place_of_an_entry_is_not_an_absent_entry() {
        let root = temp("dangling");
        let ob = Outbox::new(&root);
        let d = draft("acct1", "Subject", "UNIQUE-TEXT-link");
        ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
        let json = entry_json(&root, &d.id);
        std::fs::remove_file(&json).unwrap();
        std::os::unix::fs::symlink(root.join("nowhere"), &json).unwrap();
        assert!(ob.queue(&d, &built(&d), NOW + 1, NOW + 1, DATE).is_err_and(|e| e.contains("cannot read")));
        assert!(std::fs::symlink_metadata(&json).unwrap().file_type().is_symlink(), "the link is as it was");
    }

    // spec: MAIL-254, #1512
    // Make the `Found::Unreadable` arm of `recover` stop the loop (`return Ok(r)`) or replace it by `?`-style handling: the Sending entry stays Sending or the Undone one is not finished.
    #[test]
    fn the_start_up_check_reports_an_entry_that_cannot_be_read_and_still_checks_the_others() {
        let root = temp("recover-three");
        let (ob, c) = undone_by_a_failed_undo(&root);
        let a = draft("acct1", "A", "UNIQUE-TEXT-a");
        ob.queue(&a, &built(&a), NOW, NOW, DATE).unwrap();
        ob.begin_send("acct1", &a.id, NOW).unwrap();
        let b = draft("acct1", "B", "UNIQUE-TEXT-b");
        ob.queue(&b, &built(&b), NOW, NOW, DATE).unwrap();
        std::fs::write(entry_json(&root, &b.id), b"{ not json").unwrap();
        let of_b = |root: &Path| snap(root).into_iter().filter(|(f, _)| f.contains(&b.id)).collect::<Vec<_>>();
        let before = of_b(&root);
        let r = ob.recover(NOW + 1, DATE).unwrap();
        assert_eq!(r.unsure, vec![a.id.clone()]);
        assert_eq!(r.undone_finished, 1);
        assert_eq!(r.unreadable.iter().map(|u| (u.kind, u.id.clone())).collect::<Vec<_>>(), vec![("outbox", b.id.clone())]);
        assert!(r.failed.is_empty(), "{r:?}");
        assert_eq!(ob.get("acct1", &a.id).unwrap().state, State::Unsure);
        assert!(ob.get("acct1", &c.id).is_none(), "the Undone entry was finished");
        assert!(ob.list_drafts(None).iter().any(|i| i.id == c.id));
        assert_eq!(of_b(&root), before, "the unreadable entry and its files are as they were");
    }

    // spec: MAIL-254, #1512
    // Put back the `is_file()` check for the draft of an `Undone` entry in `recover_item` (instead of `find`): the good copy in the outbox goes to the trash.
    #[test]
    fn an_undone_entry_whose_draft_cannot_be_read_keeps_both_files_and_is_reported() {
        let root = temp("undone-bad-draft");
        let (ob, d) = undone_by_a_failed_undo(&root);
        let dj = root.join("drafts").join("acct1").join(format!("{}.json", d.id));
        std::fs::create_dir_all(dj.parent().unwrap()).unwrap();
        std::fs::write(&dj, b"{ not json").unwrap();
        let before = snap(&root);
        let r = ob.recover(NOW + 1, DATE).unwrap();
        assert_eq!(r.undone_finished, 0);
        assert_eq!(r.unreadable.iter().map(|u| (u.kind, u.id.clone(), u.path.clone())).collect::<Vec<_>>(), vec![("drafts", d.id.clone(), dj)]);
        assert_eq!(ob.get("acct1", &d.id).unwrap().state, State::Undone);
        assert_eq!(snap(&root), before, "nothing was moved or written");
    }

    fn att_file_of(ob: &Outbox, d: &Draft) -> String {
        ob.get("acct1", &d.id).unwrap().draft.attachments[0].file.clone()
    }

    // spec: MAIL-254, #1512
    // Take out the `Ok(v) if v.owner().is_some_and(…)` arm of `find`: the entry under `a`'s name that holds `c`'s mail is taken for `c`'s, and the check
    // puts the files of `a` away.
    #[test]
    fn an_entry_that_names_another_mail_is_not_that_mails_and_nothing_of_the_other_is_touched() {
        let root = temp("names-another");
        let (ob, c) = undone_by_a_failed_undo(&root);
        let a = draft("acct1", "A", "UNIQUE-TEXT-a");
        ob.queue(&a, &built(&a), NOW, NOW, DATE).unwrap();
        // the JSON of `c` (an Undone entry) was copied to the name of `a`
        std::fs::copy(entry_json(&root, &c.id), entry_json(&root, &a.id)).unwrap();
        let of_a = |root: &Path| snap(root).into_iter().filter(|(f, _)| f.contains(&a.id)).collect::<Vec<_>>();
        let before = of_a(&root);
        let r = ob.recover(NOW + 1, DATE).unwrap();
        assert_eq!(r.unreadable.iter().map(|u| (u.kind, u.id.clone())).collect::<Vec<_>>(), vec![("outbox", a.id.clone())], "{r:?}");
        assert_eq!(r.undone_finished, 1, "only the mail itself was finished, once");
        assert_eq!(of_a(&root), before, "no file of `a` was written, moved or put away");
        assert!(ob.list_drafts(None).iter().all(|i| i.id == c.id));
        let e = ob.queue(&a, &built(&a), NOW + 2, NOW + 2, DATE).unwrap_err();
        assert!(e.contains("cannot read") && e.contains("names another mail"), "{e}");
        assert_eq!(of_a(&root), before);
        assert!(ob.begin_send("acct1", &a.id, NOW + 9).is_err_and(|e| e.contains("names another mail")));
    }

    // spec: MAIL-254, MAIL-216, #1512
    // Take out `|| file_len(&a.file) != Some(0)` in `write_atts`: the left-over file counts as "there" and an EMPTY attachment is written; the first assertion fails.
    #[test]
    fn bytes_that_were_not_read_back_never_become_an_empty_attachment_whatever_the_file_is() {
        // 1. the rebuild of an Undone draft finds a whole left-over file in the drafts folder: it gets its bytes back
        let root = temp("att-leftover");
        let (ob, d) = undone_by_a_failed_undo(&root);
        let file = att_file_of(&ob, &d);
        let dir = root.join("drafts").join("acct1").join(format!("{}.att", d.id));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(&file), [9u8, 8, 7]).unwrap();
        ob.recover(NOW + 1, DATE).unwrap();
        let (back, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert!(problems.is_empty() && back.attachments[0].data.as_slice() == [9u8, 8, 7], "{problems:?}");
        // 2. no file at all: the draft says the attachment could not be read
        let root = temp("att-none");
        let (ob, d) = undone_by_a_failed_undo(&root);
        ob.recover(NOW + 1, DATE).unwrap();
        let (_, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert!(problems.iter().any(|p| p.contains("a.bin") && p.contains("could not be read")), "{problems:?}");
        // 3. a FOLDER in the place of the file: there, and not readable; it stays, and nothing empty is written
        let root = temp("att-folder");
        let (ob, d) = undone_by_a_failed_undo(&root);
        let file = att_file_of(&ob, &d);
        let in_the_way = root.join("drafts").join("acct1").join(format!("{}.att", d.id)).join(&file);
        std::fs::create_dir_all(&in_the_way).unwrap();
        ob.recover(NOW + 1, DATE).unwrap();
        assert!(in_the_way.is_dir());
        let (back, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert!(!problems.is_empty() && back.attachments[0].file == file, "{problems:?}");
        assert!(!in_the_way.with_file_name(format!("0-0-{}", "a.bin")).exists(), "no empty file was made");
    }

    // spec: MAIL-254, MAIL-216, #1512
    // Take out `!a.file.is_empty() &&` in the condition of `write_atts`: an attachment that really is 0 bytes long is never written and the draft loses it.
    #[test]
    fn an_attachment_that_really_is_empty_is_still_saved_and_comes_back() {
        let root = temp("att-zero");
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "Z", "text");
        d.attachments.push(Att { name: "zero.txt".into(), mime: "text/plain".into(), data: Arc::new(vec![]), file: String::new(), choice: None });
        ob.save_draft(&d, NOW).unwrap();
        let (back, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert!(problems.is_empty() && back.attachments[0].data.is_empty() && back.attachments[0].file.starts_with("0-0-"), "{problems:?}");
        // saved again as it came back (its file is there and says 0)
        ob.save_draft(&back, NOW + 1).unwrap();
        assert!(ob.load_draft("acct1", &d.id).unwrap().1.is_empty());
    }

    // spec: MAIL-254, MAIL-218, #1512
    // Take out the `if let Some(a) = …` refusal at the top of `Outbox::queue`: the draft is queued with an EMPTY attachment in its message, whether the file is there or not.
    #[test]
    fn a_draft_with_an_unread_attachment_is_never_queued() {
        let mut d = draft("acct1", "U", "text");
        d.attachments.push(Att { name: "a.bin".into(), mime: "application/octet-stream".into(), data: Arc::new(vec![9, 8, 7]), file: String::new(), choice: None });
        let unread = |d: &Draft| {
            let mut u = d.clone();
            u.attachments[0].data = Arc::new(vec![]);
            u.attachments[0].file = "0-3-a.bin".into();
            u
        };
        for there in [true, false] {
            let root = temp(&format!("unread-queue-{there}"));
            let ob = Outbox::new(&root);
            if there {
                let dir = root.join("outbox").join("acct1").join(format!("{}.att", d.id));
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("0-3-a.bin"), [9u8, 8, 7]).unwrap();
            }
            let before = snap(&root);
            let e = ob.queue(&unread(&d), &built(&unread(&d)), NOW, NOW, DATE).unwrap_err();
            assert!(e.contains("could not be read") && e.contains("a.bin") && e.contains("Remove it or add the file again"), "{there}: {e}");
            assert_eq!(snap(&root), before, "{there}: nothing was written");
            assert!(ob.list(None).is_empty());
        }
    }

    // spec: MAIL-254, #1512
    // Take out the `put_away(…)` in `save_draft_locked` (write straight over the file): the damaged bytes are gone at the end of the first part and in the crash part.
    #[test]
    fn saving_over_a_draft_that_cannot_be_read_puts_it_in_the_trash_first_and_a_crash_never_loses_it() {
        let damaged: &[u8] = b"{ not json";
        let has_damaged = |root: &Path| snap(root).iter().any(|(_, b)| b == damaged);
        let root = temp("draft-over");
        let ob = Outbox::new(&root);
        let d = draft("acct1", "S", "old text");
        ob.save_draft(&d, NOW).unwrap();
        let dj = root.join("drafts").join("acct1").join(format!("{}.json", d.id));
        std::fs::write(&dj, damaged).unwrap();
        let mut d2 = d.clone();
        d2.body = "UNIQUE-TEXT-new".into();
        ob.save_draft(&d2, NOW + 1).unwrap();
        assert_eq!(ob.load_draft("acct1", &d.id).unwrap().0.body, "UNIQUE-TEXT-new");
        assert!(snap(&root).iter().any(|(f, b)| f.starts_with(".trash/") && f.ends_with(&format!("drafts/acct1/{}.json", d.id)) && b == damaged), "the old bytes are in the trash as they were");
        // a crash at every step: the damaged file is in its place or in the trash, never gone
        for n in 0..6 {
            let root = temp(&format!("draft-over-crash-{n}"));
            let ob = Outbox::new(&root);
            ob.save_draft(&d, NOW).unwrap();
            std::fs::write(root.join("drafts").join("acct1").join(format!("{}.json", d.id)), damaged).unwrap();
            ob.crash_at_step(n);
            let saved = ob.save_draft(&d2, NOW + 1);
            ob.no_crash();
            assert!(has_damaged(&root), "crash at {n}");
            if saved.is_ok() {
                assert_eq!(ob.load_draft("acct1", &d.id).unwrap().0.body, "UNIQUE-TEXT-new", "crash at {n}");
            }
        }
    }

    // spec: MAIL-254, #1512
    // Make `names_in` answer `Ok(vec![])` for every error (not only NotFound): the check says nothing and the assertion on `failed` fails.
    // Unix only: Windows may answer NotFound (not NotADirectory) when a file stands where a folder should be, so the kind is not portable.
    #[cfg(unix)]
    #[test]
    fn a_folder_of_the_outbox_that_cannot_be_read_is_reported_by_the_start_up_check() {
        let root = temp("folder-unreadable");
        let ob = Outbox::new(&root);
        std::fs::create_dir_all(root.join("outbox")).unwrap();
        std::fs::write(root.join("outbox").join("acct1"), b"in the way").unwrap();
        let r = ob.recover(NOW, DATE).unwrap();
        assert_eq!(r.failed.len(), 1, "{r:?}");
        assert!(r.failed[0].contains("cannot be read") && r.failed[0].contains("acct1"), "{:?}", r.failed);
        assert!(r.unreadable.is_empty());
        // a folder that is not there is not a fault
        assert_eq!(Outbox::new(&temp("folder-absent")).recover(NOW, DATE).unwrap(), Recovery::default());
    }

    // spec: MAIL-254, #1516
    // Make `listing` skip the `Found::Unreadable` arm (`Ok(Found::Unreadable(..)) => {}`): `unreadable` is empty and the first assertion fails.
    // Make `drafts_listing` do the same: the assertion on the drafts fails.
    // Let `listing` write (for example `self.put_away_all(..)` for an unreadable entry): the folder is not as it was.
    #[test]
    fn mail_254_one_look_gives_the_readable_and_the_unreadable_entries_and_drafts_and_writes_nothing() {
        let root = temp("listing-both");
        let ob = Outbox::new(&root);
        let (a, b) = (draft("acct1", "A", "UNIQUE-TEXT-a"), draft("acct1", "B", "UNIQUE-TEXT-b"));
        ob.queue(&a, &built(&a), NOW, NOW, DATE).unwrap();
        ob.queue(&b, &built(&b), NOW + 1, NOW + 1, DATE).unwrap();
        let (c, d) = (draft("acct1", "C", "UNIQUE-TEXT-c"), draft("acct2", "D", "UNIQUE-TEXT-d"));
        ob.save_draft(&c, NOW).unwrap();
        ob.save_draft(&d, NOW).unwrap();
        let good = std::fs::read(entry_json(&root, &b.id)).unwrap();
        std::fs::write(entry_json(&root, &b.id), b"{ not json").unwrap();
        std::fs::write(root.join("drafts").join("acct1").join(format!("{}.json", c.id)), b"").unwrap();
        let before = snap(&root);
        let l = ob.listing(None);
        assert_eq!(l.found.iter().map(|i| i.id.clone()).collect::<Vec<_>>(), vec![a.id.clone()]);
        assert_eq!(l.unreadable, vec![Unreadable { kind: "outbox", account: "acct1".into(), id: b.id.clone(), path: entry_json(&root, &b.id) }]);
        assert!(l.folders.is_empty());
        let dl = ob.drafts_listing(None);
        assert_eq!(dl.found.iter().map(|i| i.id.clone()).collect::<Vec<_>>(), vec![d.id.clone()]);
        assert_eq!(dl.unreadable.iter().map(|u| (u.kind, u.account.as_str(), u.id.clone())).collect::<Vec<_>>(), vec![("drafts", "acct1", c.id.clone())]);
        // the account filter and the old lists give the same readable ones
        assert!(ob.listing(Some("acct2")).unreadable.is_empty() && ob.drafts_listing(Some("acct2")).unreadable.is_empty());
        assert_eq!(ob.list(None), l.found);
        assert_eq!(ob.list_drafts(None).len(), 1);
        assert_eq!(snap(&root), before, "looking changes nothing");
        // repaired: the entry is readable again, with nothing left over
        std::fs::write(entry_json(&root, &b.id), good).unwrap();
        let l = ob.listing(None);
        assert!(l.unreadable.is_empty() && l.found.len() == 2, "{l:?}");
    }

    // spec: MAIL-254, #1516
    // Make `survey` not push the folder of the account (leave the `Err(_)` arm of `try_ids` empty): `folders` is empty and the assertion fails.
    // Make it push the folder `outbox` itself with an account (`account: Some(..)`): the second assertion fails.
    // Unix only: Windows may answer NotFound (not NotADirectory) when a file stands where a folder should be, so the kind is not portable.
    #[cfg(unix)]
    #[test]
    fn mail_254_a_folder_that_cannot_be_read_is_listed_with_its_path_and_the_others_are_still_listed() {
        let root = temp("listing-folder");
        let ob = Outbox::new(&root);
        let a = draft("acct1", "A", "UNIQUE-TEXT-a");
        ob.queue(&a, &built(&a), NOW, NOW, DATE).unwrap();
        std::fs::create_dir_all(root.join("outbox")).unwrap();
        std::fs::write(root.join("outbox").join("acct2"), b"in the way").unwrap();
        let l = ob.listing(None);
        assert_eq!(l.found.len(), 1, "the readable folder is listed");
        assert_eq!(l.folders, vec![UnreadableFolder { kind: "outbox", account: Some("acct2".into()), path: root.join("outbox").join("acct2") }]);
        assert_eq!(ob.listing(Some("acct2")).folders.len(), 1);
        assert!(ob.drafts_listing(None).folders.is_empty(), "no drafts folder is not a fault");
        // the folder `outbox` itself in the way: it hides every account
        let root = temp("listing-top");
        std::fs::write(root.join("outbox"), b"in the way").unwrap();
        let l = Outbox::new(&root).listing(None);
        assert_eq!(l.folders, vec![UnreadableFolder { kind: "outbox", account: None, path: root.join("outbox") }]);
    }

    // spec: MAIL-130, MAIL-132
    #[test]
    fn a_draft_and_an_outbox_entry_with_the_same_id_leave_only_the_outbox_entry() {
        let root = temp("both");
        let ob = Outbox::new(&root);
        let d = draft("acct1", "B", "both");
        ob.save_draft(&d, NOW).unwrap();
        // queuing got as far as the outbox JSON and no further (the draft was not put away)
        ob.crash_at_step(2);
        // the entry is whole, so the mail is queued; only the draft stayed (MAIL-257)
        assert!(ob.queue(&d, &built(&d), NOW, NOW, DATE).is_ok_and(|i| i.draft_left.is_some()));
        assert_eq!((ob.list_drafts(None).len(), ob.list(None).len()), (1, 1), "the cut-off state really has both");
        ob.no_crash();
        let ob = Outbox::new(&root);
        let _ = ob.recover(NOW, DATE).unwrap();
        assert_eq!((ob.list_drafts(None).len(), ob.list(None).len()), (0, 1));
    }

    // spec: MAIL-130
    #[test]
    fn a_damaged_json_is_skipped_and_ids_and_accounts_cannot_escape_the_folder() {
        let root = temp("evil");
        let ob = Outbox::new(&root);
        let d = draft("acct1", "ok", "ok");
        ob.save_draft(&d, NOW).unwrap();
        std::fs::write(root.join("drafts/acct1/broken.json"), b"{ not json").unwrap();
        assert_eq!(ob.list_drafts(None).len(), 1);
        assert!(ob.load_draft("acct1", "broken").is_err());
        assert!(ob.load_draft("acct1", "../../etc/passwd").is_err());
        assert!(ob.load_draft("../x", "id").is_err());
        assert!(ob.discard_draft("a/b", "id", DATE).is_err());
        assert!(ob.get("acct1", "..").is_none());
        assert!(files(&root).iter().any(|p| p == "drafts/acct1/broken.json"), "the damaged file is left where it is");
    }

    // spec: MAIL-130
    #[test]
    fn a_missing_attachment_file_is_told_and_the_rest_of_the_draft_opens() {
        let root = temp("missing-att");
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "M", "text");
        d.attachments.push(Att { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"x".to_vec()), file: String::new(), choice: None });
        ob.save_draft(&d, NOW).unwrap();
        let dir = root.join(format!("drafts/acct1/{}.att", d.id));
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            std::fs::rename(e.path(), root.join("moved-away")).unwrap();
        }
        let (back, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert_eq!(back.body, "text");
        assert!(problems[0].contains("a.txt"), "{problems:?}");
    }

    // spec: MAIL-200
    #[test]
    fn an_attachment_replaced_by_other_bytes_of_the_same_size_is_saved_and_the_old_file_goes_to_the_trash() {
        let root = temp("same-size");
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "S", "text");
        d.attachments.push(Att { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"old-bytes".to_vec()), file: String::new(), choice: None });
        ob.save_draft(&d, NOW).unwrap();
        d.attachments[0].data = Arc::new(b"new-bytes".to_vec());
        ob.save_draft(&d, NOW + 1).unwrap();
        let (back, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.attachments[0].data.as_slice(), b"new-bytes");
        let trashed: Vec<String> = files(&root).into_iter().filter(|p| p.starts_with(".trash/") && p.contains(".att/")).collect();
        assert_eq!(trashed.len(), 1, "{trashed:?}");
        assert_eq!(std::fs::read(root.join(&trashed[0])).unwrap(), b"old-bytes");
        // saving the same bytes again moves nothing
        ob.save_draft(&d, NOW + 2).unwrap();
        assert_eq!(files(&root).iter().filter(|p| p.starts_with(".trash/") && p.contains(".att/")).count(), 1);
    }
    /// A draft with one attachment "report.pdf" saved, then the same name and size with other bytes, cut off at step `n`.
    pub(crate) fn cut_off_replacement(tag: &str, n: usize) -> (test_dir::TestDir, Outbox, Draft) {
        let root = temp(tag);
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "R", "text");
        d.attachments.push(Att { name: "report.pdf".into(), mime: "application/pdf".into(), data: Arc::new(b"old-bytes".to_vec()), file: String::new(), choice: None });
        ob.save_draft(&d, NOW).unwrap();
        d.attachments[0].data = Arc::new(b"new-bytes".to_vec());
        ob.crash_at_step(n);
        assert!(ob.save_draft(&d, NOW + 1).is_err());
        ob.no_crash();
        let ob = Outbox::new(&root);
        (root, ob, d)
    }

    fn trashed_atts(root: &Path) -> Vec<String> {
        files(root).into_iter().filter(|p| p.starts_with(".trash/") && p.contains(".att/")).collect()
    }

    // spec: MAIL-215
    #[test]
    fn the_intent_to_replace_an_attachment_is_on_disk_before_the_old_file_moves_and_gone_after_the_new_one_is_written() {
        // cut off after the record, before the move: the record names the file and the trash path, the old file is still there
        let (root, _, d) = cut_off_replacement("repl-record", 1);
        let rec = std::fs::read_to_string(root.join(format!("drafts/acct1/{}.attrepl", d.id))).unwrap();
        assert!(rec.contains("0-9-report.pdf") && rec.contains(".trash/") && rec.contains("report.pdf"), "{rec}");
        assert!(files(&root).iter().any(|p| p.ends_with(".att/0-9-report.pdf")));
        assert!(trashed_atts(&root).is_empty());
        // an uncut save leaves no record, and the old file is in the trash
        let root = temp("repl-done");
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "R", "text");
        d.attachments.push(Att { name: "report.pdf".into(), mime: "application/pdf".into(), data: Arc::new(b"old-bytes".to_vec()), file: String::new(), choice: None });
        ob.save_draft(&d, NOW).unwrap();
        d.attachments[0].data = Arc::new(b"new-bytes".to_vec());
        ob.save_draft(&d, NOW + 1).unwrap();
        assert!(!files(&root).iter().any(|p| p.ends_with(".attrepl")), "{:?}", files(&root));
        assert_eq!(trashed_atts(&root).len(), 1);
    }

    // spec: MAIL-216
    #[test]
    fn after_a_cut_off_replacement_the_draft_says_the_attachment_is_missing_and_where_the_old_one_is() {
        let (root, ob, d) = cut_off_replacement("repl-alert", 2);
        let (back, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert_eq!(problems.len(), 1, "the file is missing");
        let alerts = ob.att_alerts("drafts", "acct1", &d.id, &back.attachments);
        assert_eq!(alerts.len(), 1);
        let m = alerts[0].message();
        assert!(m.starts_with("The attachment “report.pdf” is missing: Shale stopped while replacing it. The previous version is in the trash at "), "{m}");
        assert!(m.contains(&alerts[0].trash.display().to_string()) && alerts[0].trash_present);
        // asking again keeps the record (nothing was decided)
        assert_eq!(ob.att_alerts("drafts", "acct1", &d.id, &back.attachments).len(), 1);
        // saving the draft as it is (the bytes were not read back) does not turn the missing file into an empty attachment
        ob.save_draft(&back, NOW + 2).unwrap();
        assert!(!files(&root).iter().any(|p| p.contains(".att/0-0-")), "{:?}", files(&root));
        assert_eq!(ob.att_alerts("drafts", "acct1", &d.id, &back.attachments).len(), 1);
        // cut off before the move: the old file is still the attachment, the record goes silently
        let (root, ob, d) = cut_off_replacement("repl-silent", 1);
        let (back, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert!(problems.is_empty());
        assert!(ob.att_alerts("drafts", "acct1", &d.id, &back.attachments).is_empty());
        assert!(!files(&root).iter().any(|p| p.ends_with(".attrepl")));
        // a record whose new file was written completely (cut off after the write): silent too
        let (root, ob, d) = cut_off_replacement("repl-whole", 2);
        let dir = root.join(format!("drafts/acct1/{}.att", d.id));
        std::fs::write(dir.join("0-9-report.pdf"), b"new-bytes").unwrap();
        let (back, _) = ob.load_draft("acct1", &d.id).unwrap();
        assert!(ob.att_alerts("drafts", "acct1", &d.id, &back.attachments).is_empty());
        assert!(!files(&root).iter().any(|p| p.ends_with(".attrepl")));
    }

    // spec: MAIL-217
    #[test]
    fn the_old_attachment_is_restored_from_the_trash_and_the_trash_copy_stays() {
        let (_root, ob, d) = cut_off_replacement("repl-restore", 2);
        let (back, _) = ob.load_draft("acct1", &d.id).unwrap();
        let alert = ob.att_alerts("drafts", "acct1", &d.id, &back.attachments).remove(0);
        assert_eq!(ob.restore_att("drafts", "acct1", &d.id, &alert.file).unwrap(), b"old-bytes");
        let (back, problems) = ob.load_draft("acct1", &d.id).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.attachments[0].data.as_slice(), b"old-bytes");
        assert!(ob.att_alerts("drafts", "acct1", &d.id, &back.attachments).is_empty());
        assert_eq!(std::fs::read(&alert.trash).unwrap(), b"old-bytes", "the trash copy is not deleted");
        assert!(ob.restore_att("drafts", "acct1", &d.id, &alert.file).is_err());
        // the old file gone from the trash too: said, not invented
        let (root, ob, d) = cut_off_replacement("repl-restore-gone", 2);
        let (back, _) = ob.load_draft("acct1", &d.id).unwrap();
        let alert = ob.att_alerts("drafts", "acct1", &d.id, &back.attachments).remove(0);
        std::fs::rename(&alert.trash, root.join("elsewhere")).unwrap();
        assert!(ob.restore_att("drafts", "acct1", &d.id, &alert.file).is_err());
        let again = ob.att_alerts("drafts", "acct1", &d.id, &back.attachments);
        assert!(!again[0].trash_present && again[0].message().contains("not in the trash any more"));
    }

    // spec: MAIL-218
    #[test]
    fn an_outbox_entry_with_a_missing_attachment_file_is_not_sent_and_says_why() {
        let root = temp("send-missing");
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "S", "text");
        d.attachments.push(Att { name: "report.pdf".into(), mime: "application/pdf".into(), data: Arc::new(b"bytes".to_vec()), file: String::new(), choice: None });
        let item = ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
        let att = root.join(format!("outbox/acct1/{}.att/0-5-report.pdf", d.id));
        std::fs::rename(&att, root.join("elsewhere")).unwrap();
        let e = ob.begin_send("acct1", &item.id, NOW + 1).unwrap_err();
        assert!(e.contains("“report.pdf” is missing") && e.contains("was not sent"), "{e}");
        let now = ob.get("acct1", &item.id).unwrap();
        assert_eq!(now.state, State::Failed);
        assert_eq!(now.error.as_deref(), Some(e.as_str()));
        assert!(ob.begin_send("acct1", &item.id, NOW + 2).is_err(), "and it stays unsent");
        // with the file there, a queued entry is sent as before
        let root2 = temp("send-present");
        let ob2 = Outbox::new(&root2);
        let item2 = ob2.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
        assert!(ob2.begin_send("acct1", &item2.id, NOW + 1).is_ok());
    }

    // spec: MAIL-219
    #[test]
    fn removing_the_missing_attachment_from_the_draft_ends_the_alert_and_never_deletes_the_trash_copy() {
        let (root, ob, d) = cut_off_replacement("repl-remove", 2);
        let (mut back, _) = ob.load_draft("acct1", &d.id).unwrap();
        let alert = ob.att_alerts("drafts", "acct1", &d.id, &back.attachments).remove(0);
        back.attachments.clear();
        ob.save_draft(&back, NOW + 3).unwrap();
        assert!(ob.att_alerts("drafts", "acct1", &d.id, &back.attachments).is_empty());
        assert!(!files(&root).iter().any(|p| p.ends_with(".attrepl")));
        assert_eq!(std::fs::read(&alert.trash).unwrap(), b"old-bytes");
        // discarding a draft with a record puts the record away with it
        let (root2, ob2, d2) = cut_off_replacement("repl-discard", 2);
        ob2.discard_draft("acct1", &d2.id, DATE).unwrap();
        assert!(!files(&root2).iter().any(|p| p.starts_with("drafts/")), "{:?}", files(&root2));
        assert!(files(&root2).iter().any(|p| p.starts_with(".trash/") && p.ends_with(".attrepl")));
        assert_eq!(trashed_atts(&root2).iter().filter(|p| !p.ends_with(".attrepl")).count(), 1, "{:?}", trashed_atts(&root2));
    }

    // spec: MAIL-254, #1512
    // Take out the `self.put_away(kind, account, &format!("{id}.attrepl"), …)` line in the `Found::Unreadable(..)` arm of `put_away_att`: the new record is written over
    // the damaged one, so the trash has no copy of its bytes and the trash assertions fail.
    #[test]
    fn a_replace_record_that_cannot_be_read_goes_to_the_trash_as_it_is_before_the_new_record_is_written() {
        let damaged: &[u8] = b"{ this is not a record";
        // None: the save finishes; Some(1): cut off right after the record moved; Some(2): after the new record, before the old attachment moves
        for (n, crash) in [None, Some(1usize), Some(2)].into_iter().enumerate() {
            let root = temp(&format!("damaged-record-{n}"));
            let ob = Outbox::new(&root);
            let mut d = draft("acct1", "R", "text");
            d.attachments.push(Att { name: "report.pdf".into(), mime: "application/pdf".into(), data: Arc::new(b"old-bytes".to_vec()), file: String::new(), choice: None });
            ob.save_draft(&d, NOW).unwrap();
            let folder = root.join("drafts").join("acct1");
            let rec = folder.join(format!("{}.attrepl", d.id));
            let att = folder.join(format!("{}.att", d.id)).join("0-9-report.pdf");
            std::fs::write(&rec, damaged).unwrap();
            d.attachments[0].data = Arc::new(b"new-bytes".to_vec());
            if let Some(step) = crash {
                ob.crash_at_step(step);
            }
            let saved = ob.save_draft(&d, NOW + 1);
            ob.no_crash();
            assert_eq!(saved.is_err(), crash.is_some(), "{crash:?}: {saved:?}");
            // the old record is in the trash byte for byte, whatever happened after
            let in_trash: Vec<String> = files(&root).into_iter().filter(|p| p.starts_with(".trash/") && p.ends_with(&format!("{}.attrepl", d.id))).collect();
            assert_eq!(in_trash.len(), 1, "{crash:?}: {in_trash:?}");
            assert_eq!(std::fs::read(root.join(&in_trash[0])).unwrap(), damaged, "{crash:?}");
            match crash {
                Some(1) => {
                    assert!(!rec.exists(), "the damaged file is not left in place, and no new record is there yet");
                    assert_eq!(std::fs::read(&att).unwrap(), b"old-bytes", "the old attachment has not moved");
                }
                Some(_) => {
                    let text = std::fs::read_to_string(&rec).unwrap();
                    assert!(text.contains("0-9-report.pdf") && text.contains(".trash/"), "the new record says where the old file goes: {text}");
                    assert_eq!(std::fs::read(&att).unwrap(), b"old-bytes", "cut off before the move");
                }
                None => {
                    assert!(!rec.exists(), "the new record has done its job and is gone");
                    assert_eq!(std::fs::read(&att).unwrap(), b"new-bytes");
                    assert_eq!(trashed_atts(&root).iter().filter(|p| !p.ends_with(".attrepl")).count(), 1, "the replaced attachment is in the trash too: {:?}", trashed_atts(&root));
                    let old = files(&root).into_iter().find(|p| p.starts_with(".trash/") && p.ends_with("0-9-report.pdf")).unwrap();
                    assert_eq!(std::fs::read(root.join(old)).unwrap(), b"old-bytes");
                }
            }
        }
    }

    // spec: MAIL-254, #1512
    // Take out the `Err(e) => return Err(err(e))` arm of `put_away` (so that every error but NotFound is "nothing there" again): the discard reports success for a draft
    // that was never looked at, and the first assertion fails.
    // Unix only: a file in place of a parent folder is "not a directory" there, an error that is not "not found"; Windows reports that as "not found".
    #[cfg(unix)]
    #[test]
    fn discarding_where_it_cannot_be_told_whether_the_file_is_there_is_an_error_not_a_success() {
        let root = temp("put-away-cannot-tell");
        let ob = Outbox::new(&root);
        std::fs::create_dir_all(root.join("drafts")).unwrap();
        // `drafts/acct1` is a file, so nothing below it can be looked at
        std::fs::write(root.join("drafts").join("acct1"), b"in the way").unwrap();
        let before = snap(&root);
        assert!(ob.discard_draft("acct1", "someid", DATE).is_err(), "not told as discarded");
        assert_eq!(snap(&root), before, "nothing moved or written");
        // a draft that really is not there is still nothing to discard
        assert!(ob.discard_draft("acct2", "someid", DATE).is_ok());
    }

    // spec: MAIL-254, #1512
    // Replace the `if let Err(e) = self.recover_item(…)` in `recover` by `?`: the first entry's failure ends the whole check, `recover` returns an `Err`, and the unwrap fails.
    #[test]
    fn the_start_up_check_goes_on_when_the_write_for_one_entry_fails() {
        let root = temp("recover-one-fails");
        let ob = Outbox::new(&root);
        // three accounts, checked in this order: an undone entry that cannot be finished, one that can, a mail that was being sent
        let queue = |account: &str| {
            let d = draft(account, "S", &format!("text of {account}"));
            ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
            d
        };
        let (d1, d2, d3) = (queue("acct1"), queue("acct2"), queue("acct3"));
        for (account, d) in [("acct1", &d1), ("acct2", &d2)] {
            let p = root.join("outbox").join(account).join(format!("{}.json", d.id));
            let text = std::fs::read_to_string(&p).unwrap();
            assert!(text.contains("\"state\": \"Queued\""), "{text}");
            std::fs::write(&p, text.replace("\"state\": \"Queued\"", "\"state\": \"Undone\"")).unwrap();
        }
        ob.begin_send("acct3", &d3.id, NOW).unwrap();
        // the trash folder of the first account's outbox is a file: its entry cannot be put away, the draft is written first
        let in_the_way = root.join(".trash").join(DATE).join("outbox");
        std::fs::create_dir_all(&in_the_way).unwrap();
        std::fs::write(in_the_way.join("acct1"), b"in the way").unwrap();
        let before = |account: &str, d: &Draft| -> Vec<Vec<u8>> { ["json", "eml"].iter().map(|e| std::fs::read(root.join("outbox").join(account).join(format!("{}.{e}", d.id))).unwrap()).collect() };
        let first_before = before("acct1", &d1);
        let r = ob.recover(NOW + 60, DATE).unwrap();
        // exactly one failure, named by account and id, and nothing else went wrong
        assert_eq!(r.failed.len(), 1, "{:?}", r.failed);
        assert!(r.failed[0].starts_with(&format!("acct1/{}: ", d1.id)), "{:?}", r.failed);
        assert!(r.unreadable.is_empty() && r.drafts_superseded == 0, "{r:?}");
        // the first entry is as it was: still Undone, its two outbox files unchanged (its draft was written back first, so the text is on disk twice, never lost)
        assert_eq!(ob.get("acct1", &d1.id).unwrap().state, State::Undone);
        assert_eq!(before("acct1", &d1), first_before);
        assert_eq!(ob.list_drafts(Some("acct1")).len(), 1);
        // the others were checked: the second is finished, the third is unsure
        assert_eq!(r.undone_finished, 1);
        assert!(ob.get("acct2", &d2.id).is_none() && ob.list_drafts(Some("acct2")).len() == 1);
        assert_eq!(r.unsure, vec![d3.id.clone()]);
        assert_eq!(ob.get("acct3", &d3.id).unwrap().state, State::Unsure);
    }

    const WHY: &str = "The mail account was not in Shale's settings, so this mail was not sent. Check it and choose Retry to send it.";

    // spec: MAIL-255, #1510
    // Take out the `if item.state != State::Queued { return Ok(false); }` of `hold_for_person`: the mails in the other states are written as Failed too, and the byte
    // comparison of five of the six fails.
    #[test]
    fn mail_255_the_mark_changes_a_queued_mail_only_and_leaves_every_other_state_byte_for_byte() {
        let root = temp("hold-states");
        let ob = Outbox::new(&root);
        let mut ids = vec![];
        for subject in ["queued", "sending", "sent", "failed", "unsure", "undone"] {
            let d = draft("acct1", subject, subject);
            ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
            match subject {
                "sending" => drop(ob.begin_send("acct1", &d.id, NOW).unwrap()),
                "sent" | "failed" | "unsure" => {
                    ob.begin_send("acct1", &d.id, NOW).unwrap();
                    let out = match subject {
                        "sent" => Outcome::Sent,
                        "failed" => Outcome::Failed("550 no".into()),
                        _ => Outcome::Unsure("no answer".into()),
                    };
                    ob.finish("acct1", &d.id, out, NOW).unwrap();
                }
                "undone" => {
                    let p = entry_json(&root, &d.id);
                    let text = std::fs::read_to_string(&p).unwrap();
                    std::fs::write(&p, text.replace("\"state\": \"Queued\"", "\"state\": \"Undone\"")).unwrap();
                }
                _ => {}
            }
            ids.push((subject, d.id));
        }
        for (subject, id) in &ids {
            let before = snap(&root);
            let marked = ob.hold_for_person("acct1", id, WHY).unwrap();
            assert_eq!(marked, *subject == "queued", "{subject}");
            if *subject == "queued" {
                let it = ob.get("acct1", id).unwrap();
                assert_eq!((it.state, it.error.as_deref()), (State::Failed, Some(WHY)));
                // only its JSON changed
                let after = snap(&root);
                let changed: Vec<&String> = after.iter().zip(&before).filter(|(a, b)| a != b).map(|(a, _)| &a.0).collect();
                assert_eq!(changed.len(), 1, "{changed:?}");
                assert!(changed[0].ends_with(&format!("{id}.json")), "{changed:?}");
            } else {
                assert_eq!(snap(&root), before, "{subject} is left alone");
            }
        }
        // marked once, a second mark finds a Failed mail and does nothing
        let before = snap(&root);
        assert!(!ob.hold_for_person("acct1", &ids[0].1, WHY).unwrap());
        assert_eq!(snap(&root), before);
    }

    // spec: MAIL-255, #1510
    // Take out the `insert` line of `hold_for_person` (the mail is held in memory before the write): after the failed write `begin_send` sends the mail.
    // Take out the `is_held` check of `begin_send`: the same. Take out the `remove` in `requeue`: Retry would not send it in this run.
    #[test]
    fn mail_255_a_mail_whose_mark_cannot_be_written_is_not_sent_in_this_run_and_retry_by_the_person_frees_it() {
        let root = temp("hold-crash");
        let ob = Outbox::new(&root);
        let d = draft("acct1", "S", "text");
        ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
        let before = snap(&root);
        ob.crash_at_step(0);
        assert!(ob.hold_for_person("acct1", &d.id, WHY).is_err());
        ob.no_crash();
        assert_eq!(snap(&root), before, "nothing was written");
        assert_eq!(ob.get("acct1", &d.id).unwrap().state, State::Queued);
        assert!(ob.is_held("acct1", &d.id));
        assert!(ob.begin_send("acct1", &d.id, NOW + 1).is_err(), "not sent in this run, though the entry still says Queued");
        assert_eq!(ob.get("acct1", &d.id).unwrap().state, State::Queued, "and begin_send changed nothing");
        // the mark can be tried again, and written
        assert!(ob.hold_for_person("acct1", &d.id, WHY).unwrap());
        assert!(!ob.is_held("acct1", &d.id), "written: the entry says it");
        assert!(ob.begin_send("acct1", &d.id, NOW + 2).is_err());
        // a new run (a new Outbox) does not send it either: it is Failed on disk; only Retry queues it
        let ob = Outbox::new(&root);
        assert!(ob.begin_send("acct1", &d.id, NOW + 3).is_err());
        ob.retry("acct1", &d.id, NOW + 4).unwrap();
        ob.begin_send("acct1", &d.id, NOW + 4).unwrap();
        // held and then retried by the person (the mark could not be written, the entry is still Queued: Retry is for Failed, Undo for Queued)
        let d2 = draft("acct1", "T", "text");
        ob.queue(&d2, &built(&d2), NOW, NOW, DATE).unwrap();
        ob.crash_at_step(0);
        assert!(ob.hold_for_person("acct1", &d2.id, WHY).is_err());
        ob.no_crash();
        ob.undo("acct1", &d2.id, NOW, DATE).unwrap();
        ob.queue(&d2, &built(&d2), NOW, NOW, DATE).unwrap();
        assert!(!ob.is_held("acct1", &d2.id), "the person queued it again");
        ob.begin_send("acct1", &d2.id, NOW).unwrap();
    }

    // spec: MAIL-255, #1510
    // Take out the `self.release(…)` in `to_draft`, in the `Found::Absent` arm or in the `!= Queued` branch of `hold_for_person`: the mail stays in the held set.
    // Move the `release` in `to_draft` back before `write_item`: the failed undo releases the mail, and the last three assertions fail.
    #[test]
    fn mail_255_a_held_mail_leaves_the_held_set_when_it_is_marked_gone_not_queued_any_more_taken_back_or_discarded() {
        let root = temp("held-leaves");
        let ob = Outbox::new(&root);
        let q = |subject: &str| {
            let d = draft("acct1", subject, subject);
            ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
            ob.hold_back("acct1", &d.id);
            d.id
        };
        let (marked, taken, failed, gone) = (q("marked"), q("taken"), q("failed"), q("gone"));
        assert_eq!(ob.held_mails().len(), 4);
        assert!(ob.hold_for_person("acct1", &marked, WHY).unwrap());
        ob.undo("acct1", &taken, NOW, DATE).unwrap();
        ob.begin_send("acct1", &failed, NOW).unwrap_err();
        // a mail that is not Queued any more
        let item = ob.get("acct1", &failed).unwrap();
        std::fs::write(entry_json(&root, &failed), std::fs::read_to_string(entry_json(&root, &failed)).unwrap().replace("\"state\": \"Queued\"", "\"state\": \"Failed\"")).unwrap();
        assert_eq!(item.state, State::Queued);
        assert!(!ob.hold_for_person("acct1", &failed, WHY).unwrap());
        // an entry that is not there
        ob.discard("acct1", &failed, DATE).unwrap();
        std::fs::remove_file(entry_json(&root, &gone)).unwrap();
        assert!(!ob.hold_for_person("acct1", &gone, WHY).unwrap());
        assert!(ob.held_mails().is_empty(), "{:?}", ob.held_mails());
        // an undo whose write fails leaves the entry Queued on disk, so it stays held and is not sent
        let kept = q("kept");
        ob.crash_at_step(0);
        assert!(ob.undo("acct1", &kept, NOW, DATE).is_err());
        ob.no_crash();
        assert_eq!(ob.get("acct1", &kept).unwrap().state, State::Queued);
        assert!(ob.is_held("acct1", &kept));
        assert!(ob.begin_send("acct1", &kept, NOW + 1).is_err(), "still refused");
    }

    // spec: MAIL-255, #1510, #1526
    // Move the `self.release(account, id);` of `Outbox::discard` above `self.put_away_all(…)?;`: the mail leaves the held set although its files could not be put away,
    // and the `is_held` assertion after the failed discard fails.
    #[test]
    fn mail_255_a_discard_releases_a_held_mail_only_after_its_files_were_put_away() {
        let root = temp("held-discard");
        let ob = Outbox::new(&root);
        let d = draft("acct1", "held", "held");
        ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
        ob.hold_back("acct1", &d.id);
        // not Queued any more (the mark of the person's choice), so that it can be discarded at all
        std::fs::write(entry_json(&root, &d.id), std::fs::read_to_string(entry_json(&root, &d.id)).unwrap().replace("\"state\": \"Queued\"", "\"state\": \"Failed\"")).unwrap();
        let before = snap(&root);
        ob.crash_at_step(0);
        assert!(ob.discard("acct1", &d.id, DATE).is_err());
        ob.no_crash();
        assert!(ob.is_held("acct1", &d.id), "the files were not put away: it is still held");
        assert_eq!(snap(&root), before, "nothing moved");
        ob.discard("acct1", &d.id, DATE).unwrap();
        assert!(!ob.is_held("acct1", &d.id), "put away: released");
    }

    // spec: MAIL-256, #1526
    // In `draft_gaps` let the `Found::Absent` and `Found::Unreadable` arms return `Ok(vec![])`: `retire_draft` puts the old copy away although the new draft is gone or
    // cannot be read, and the first assertion (an `Err` and every file as before) fails.
    #[test]
    fn mail_256_when_the_draft_under_the_new_account_is_gone_or_cannot_be_read_the_old_copy_stays_byte_for_byte() {
        for how in ["gone", "damaged"] {
            let root = temp(&format!("retire-{how}"));
            let ob = Outbox::new(&root);
            let mut d = draft("acct1", "S", "old text");
            d.attachments.push(Att { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"hello".to_vec()), file: String::new(), choice: None });
            ob.save_draft(&d, NOW).unwrap();
            if how == "damaged" {
                let mut n = d.clone();
                n.account = "acct2".into();
                ob.save_draft(&n, NOW).unwrap();
                std::fs::write(root.join("drafts").join("acct2").join(format!("{}.json", d.id)), b"{ not json").unwrap();
            }
            let before = snap(&root);
            assert!(ob.retire_draft("acct1", "acct2", &d.id, DATE).is_err(), "{how}");
            assert_eq!(snap(&root), before, "{how}: nothing moved, nothing written");
        }
    }
}
