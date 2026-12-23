//! One run of an importer's helper (EXT-146): the helper is started in its sandbox with read access to the checked input folder and write
//! access to the run's output folder, speaks the protocol with feature `importers`, answers `importer/run` with the first page of
//! proposals and `importer/entries` with the others. Everything it sends is untrusted: the pages are validated, every proposal is checked
//! against the limits of IMP-089, and every file it names is looked at (a plain file below the output folder, its size and SHA-256 as it
//! said) before anything is written. Progress and Cancel are the busy list's (EXT-015): a cancelled run writes nothing.

use super::catalog::Importer;
use crate::extension::launch::{Launcher, Link};
use serde_json::{json, Value};
use shale_source_protocol::framing::{read_message, write_message, FrameError, Id, Message, RpcError, METHOD_NOT_FOUND};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, negotiate, Hello, ImporterEntries, ImporterPage, ImporterRun, ImporterSummary, Property, Proposal, ProtocolVersion, TaskCancel, TaskProgress};
use std::io::Read;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// The most notes and the most files that are taken, the largest note and file (IMP-089, EXT-146).
pub const MAX_NOTES: usize = 20_000;
pub const MAX_FILES: usize = 20_000;
pub const MAX_NOTE_BYTES: u64 = 8 << 20;
pub const MAX_FILE_BYTES: u64 = 100 << 20;
/// The most bytes of all proposals together (IMP-089: 1 GB unpacked), and the most entries (100 000).
pub const MAX_TOTAL_BYTES: u64 = 1 << 30;
pub const MAX_ENTRIES: u64 = 100_000;

/// How long a helper may take for one answer before it is taken for hung: a hang guard, not a speed limit.
const HANG: Duration = Duration::from_secs(60 * 60);
/// How long a helper that was told to cancel may take to answer before it is ended.
const CANCEL_GRACE: Duration = Duration::from_secs(10);
/// How often the wait looks at the cancel flag.
const TICK: Duration = Duration::from_millis(50);

/// Why a run did not give proposals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// The person cancelled: nothing was written.
    Cancelled,
    Failed(String),
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::Cancelled => write!(f, "cancelled: nothing was imported"),
            Stop::Failed(why) => write!(f, "{why}"),
        }
    }
}

fn failed(why: impl Into<String>) -> Stop {
    Stop::Failed(why.into())
}

/// What a run asks of its caller: whether the person cancelled, and a place for the step the helper reports.
pub trait Control {
    fn cancelled(&self) -> bool;
    fn progress(&mut self, step: &str);
}

/// What the person told the run: the importer, the checked input folder, the run's output folder, the name of the new folder and of the source.
pub struct Job<'a> {
    pub importer: &'a Importer,
    pub input: &'a Path,
    pub output: &'a Path,
    pub folder_name: &'a str,
    pub source_name: &'a str,
    /// links of an archive that were left out inside what the importer reads (EXT-145)
    pub left_out: &'a [String],
}

/// A note as the host holds it after the checks: its text is read, whether it came in the message or as a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// below the import folder, with `.md`
    pub path: String,
    pub text: String,
    pub properties: Vec<Property>,
}

/// A file as the host holds it after the checks: a plain file of the output folder, of the size and hash the helper said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub media_id: String,
    pub path: PathBuf,
    pub size: u64,
    /// the SHA-256 of the file (checked), which the index of the media of the vault is asked for
    pub sha256: String,
}

/// Everything a run proposed, checked, and what to tell the person.
#[derive(Debug, Default)]
pub struct Collected {
    pub notes: Vec<Note>,
    pub files: Vec<File>,
    pub summary: ImporterSummary,
}

/// One connection to a started helper: the lines it sends are read on a thread of its own, so a hung helper never blocks the caller.
struct Wire {
    writer: Option<Box<dyn Write + Send>>,
    heard: Receiver<Result<Option<Message>, FrameError>>,
    child: Option<Child>,
    next_id: i64,
    /// the key of the task a `tasks/cancel` names
    task: String,
}

impl Wire {
    fn open(link: Link) -> Wire {
        let (tx, heard) = channel();
        let mut reader = BufReader::new(link.reader);
        // the thread ends when the helper closes its output, or when nobody listens any more
        let _ = std::thread::Builder::new().name("importer-reader".into()).spawn(move || loop {
            let line = read_message(&mut reader);
            let end = matches!(line, Ok(None) | Err(FrameError::Io(_)));
            if tx.send(line).is_err() || end {
                break;
            }
        });
        Wire { writer: Some(link.writer), heard, child: link.process, next_id: 1, task: String::new() }
    }

    fn send(&mut self, message: &Message) -> Result<(), Stop> {
        let writer = self.writer.as_mut().ok_or_else(|| failed("the importer is not running"))?;
        write_message(writer, message).map_err(|e| failed(format!("the importer cannot be written to ({e})")))
    }

    /// A request and its answer. While it waits, the helper's `progress` goes to `control`, and a cancel is sent on (and the answer that
    /// follows it is a [`Stop::Cancelled`], whatever it holds).
    fn call(&mut self, method: &str, params: Value, control: &mut dyn Control) -> Result<Value, Stop> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&Message::request(id, method, params))?;
        let deadline = Instant::now() + HANG;
        let mut cancel_until: Option<Instant> = None;
        loop {
            match self.heard.recv_timeout(TICK) {
                Ok(Ok(Some(Message::Response(r)))) if r.id == Id::Number(id) => {
                    return match (cancel_until, r.outcome) {
                        (Some(_), _) => Err(Stop::Cancelled),
                        (None, Ok(v)) => Ok(v),
                        (None, Err(e)) => Err(failed(e.message)),
                    };
                }
                Ok(Ok(Some(Message::Notification(n)))) if n.method == methods::PROGRESS => {
                    if let Some(step) = serde_json::from_value::<TaskProgress>(n.params).ok().and_then(|p| p.step) {
                        control.progress(&crate::remote_text::plain_name(&step));
                    }
                }
                // the helper asks for a service: an importer has none
                Ok(Ok(Some(Message::Request(r)))) => self.send(&Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, "an importer has no host services")))?,
                Ok(Ok(Some(_))) | Ok(Err(_)) => {}
                Ok(Ok(None)) | Err(RecvTimeoutError::Disconnected) => return Err(if cancel_until.is_some() { Stop::Cancelled } else { failed("the importer ended before it answered") }),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            if control.cancelled() && cancel_until.is_none() {
                cancel_until = Some(now + CANCEL_GRACE);
                // (a helper that cannot hear it is ended when the grace is over)
                self.next_id += 1;
                let _ = self.send(&Message::request(self.next_id - 1, methods::TASKS_CANCEL, TaskCancel { key: self.task.clone() }));
            }
            if cancel_until.is_some_and(|until| now > until) {
                return Err(Stop::Cancelled);
            }
            if now > deadline {
                return Err(failed("the importer did not answer"));
            }
        }
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        // closing its input is the end of the stream for the helper; one that does not end is killed
        self.writer = None;
        if let Some(mut child) = self.child.take() {
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until && child.try_wait().ok().flatten().is_none() {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The task key a run reports under and `tasks/cancel` names.
pub fn task_key(importer: &Importer) -> String {
    format!("{}-run", importer.key())
}

/// Run the importer: start the helper, make the handshake, ask for the proposals and check every page. `launcher` starts the helper in its
/// sandbox (the caller made it with read access to `job.input`).
pub fn run(job: &Job, launcher: &mut dyn Launcher, control: &mut dyn Control) -> Result<Collected, Stop> {
    let link = launcher.launch().map_err(|e| failed(format!("{} could not be started: {e}", crate::addon_settings::name_of(&job.importer.addon))))?;
    let mut wire = Wire::open(link);
    wire.task = task_key(job.importer);
    handshake(&mut wire, &job.importer.addon, control)?;
    let params = ImporterRun {
        importer: job.importer.decl.id.clone(),
        input: job.input.to_string_lossy().into_owned(),
        output: job.output.to_string_lossy().into_owned(),
        folder_name: job.folder_name.to_string(),
        source_name: job.source_name.to_string(),
        left_out: job.left_out.to_vec(),
        task: wire.task.clone(),
    };
    let mut answer = wire.call(methods::IMPORTER_RUN, json!(params), control)?;
    let mut limits = Limits::of(job.importer);
    let mut collected = Collected::default();
    loop {
        let page: ImporterPage = serde_json::from_value(answer).map_err(|e| failed(format!("a page of the importer is not what the protocol says ({e})")))?;
        page.validate().map_err(|e| failed(format!("a page of the importer is refused: {e}")))?;
        if let Some(summary) = page.summary {
            collected.summary = summary;
        }
        for entry in page.entries {
            limits.take(&entry, job.output, &mut collected)?;
        }
        let Some(cursor) = page.next else { break };
        if control.cancelled() {
            return Err(Stop::Cancelled);
        }
        answer = wire.call(methods::IMPORTER_ENTRIES, json!(ImporterEntries { cursor }), control)?;
    }
    Ok(collected)
}

/// The `ssp/hello` the host sends an importer's helper (a test that plays the host sends this one, #1467).
pub(crate) fn hello() -> Hello {
    Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &[feature::IMPORTERS])
}

/// `ssp/hello` both ways: the helper must be the add-on it should be and list the feature `importers`.
fn handshake(wire: &mut Wire, addon: &str, control: &mut dyn Control) -> Result<(), Stop> {
    let ours = hello();
    let answer = wire.call(methods::HELLO, json!(ours), control)?;
    let theirs: Hello = serde_json::from_value(answer).map_err(|e| failed(format!("the importer's hello is not what the protocol says ({e})")))?;
    crate::extension::check::check_hello(&theirs, addon).map_err(|e| failed(format!("the importer is refused: {e}")))?;
    let agreed = negotiate(&ours, &theirs).map_err(|e| failed(e.to_string()))?;
    if !agreed.has(feature::IMPORTERS) {
        return Err(failed("this add-on and this Shale do not speak the same importers: update them together"));
    }
    Ok(())
}

/// What has been taken so far, against the limits (EXT-146).
struct Limits {
    entries: u64,
    bytes: u64,
    max_entries: u64,
    max_bytes: u64,
}

impl Limits {
    /// The importer's own limits, capped at the host's (EXT-144).
    fn of(importer: &Importer) -> Limits {
        Limits { entries: 0, bytes: 0, max_entries: importer.decl.limits.entries.unwrap_or(MAX_ENTRIES).min(MAX_ENTRIES), max_bytes: importer.decl.limits.bytes.unwrap_or(MAX_TOTAL_BYTES).min(MAX_TOTAL_BYTES) }
    }

    /// Check one proposal against the limits and the disk, and add it.
    fn take(&mut self, entry: &Proposal, output: &Path, into: &mut Collected) -> Result<(), Stop> {
        self.entries += 1;
        if self.entries > self.max_entries {
            return Err(failed(format!("the importer proposed more than {} entries: refused", self.max_entries)));
        }
        match entry {
            Proposal::Note { path, text, properties, text_blob, .. } => {
                if into.notes.len() >= MAX_NOTES {
                    return Err(failed(format!("the importer proposed more than {MAX_NOTES} notes: refused")));
                }
                let mut text = match text_blob {
                    Some(blob) => {
                        let file = checked_file(output, &blob.path, blob.size, &blob.sha256, MAX_NOTE_BYTES)?;
                        String::from_utf8(proposed_bytes(&file, blob.size, &blob.sha256)?).map_err(|_| failed("a note of the importer is not text"))?
                    }
                    None => text.clone(),
                };
                // a new note starts with its front matter, not with a byte order mark that its properties would be put above (#1479)
                crate::vault::strip_mark(&mut text);
                if text.len() as u64 > MAX_NOTE_BYTES {
                    return Err(failed(format!("the note {path} is longer than {} MB: refused", MAX_NOTE_BYTES >> 20)));
                }
                self.add_bytes(text.len() as u64)?;
                into.notes.push(Note { path: path.clone(), text, properties: properties.clone() });
            }
            Proposal::File { media_id, blob } => {
                if into.files.len() >= MAX_FILES {
                    return Err(failed(format!("the importer proposed more than {MAX_FILES} files: refused")));
                }
                let file = checked_file(output, &blob.path, blob.size, &blob.sha256, MAX_FILE_BYTES)?;
                self.add_bytes(blob.size)?;
                into.files.push(File { media_id: media_id.clone(), path: file, size: blob.size, sha256: blob.sha256.clone() });
            }
        }
        Ok(())
    }

    fn add_bytes(&mut self, n: u64) -> Result<(), Stop> {
        self.bytes += n;
        if self.bytes > self.max_bytes {
            return Err(failed(format!("the importer proposed more than {} MB in all: refused", self.max_bytes >> 20)));
        }
        Ok(())
    }
}

/// The file `rel` of the output folder `output` that a helper named: below the folder, with no link on the way, a plain file of `size`
/// bytes (at most `max`) whose SHA-256 is `sha256`. The helper writes the output folder, so none of it is taken on trust.
/// The bytes of the file `path` of the output folder, which are what was proposed: a link is not followed, and the size and SHA-256
/// are those of the very bytes that are returned, so that a file the helper changed after [`checked_file`] looked at it is not used
/// (EXT-482).
pub(super) fn proposed_bytes(path: &Path, size: u64, sha256: &str) -> Result<Vec<u8>, Stop> {
    let mut bytes = Vec::new();
    crate::extension::services::spool::open_plain_file(path).and_then(|file| file.take(size.saturating_add(1)).read_to_end(&mut bytes)).map_err(|e| failed(format!("a note of the importer cannot be read ({e})")))?;
    if bytes.len() as u64 != size || crate::digest::sha256_hex(&bytes) != sha256 {
        return Err(failed("a note of the importer is not what the importer said it was (size or SHA-256 differ): refused"));
    }
    Ok(bytes)
}

fn checked_file(output: &Path, rel: &str, size: u64, sha256: &str, max: u64) -> Result<PathBuf, Stop> {
    if size > max {
        return Err(failed(format!("{rel} is larger than {} MB: refused", max >> 20)));
    }
    let mut at = output.to_path_buf();
    let mut parts = rel.split('/').peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        let meta = std::fs::symlink_metadata(&at).map_err(|e| failed(format!("{rel} cannot be read ({e})")))?;
        let right = if parts.peek().is_some() { meta.is_dir() } else { meta.is_file() };
        if !right {
            return Err(failed(format!("{rel} is not a plain file of the output folder: refused")));
        }
    }
    let (got_hash, got_size) = crate::media::dedup::hash_file(&at).map_err(|e| failed(format!("{rel} cannot be read ({e})")))?;
    if got_size != size || got_hash != sha256 {
        return Err(failed(format!("{rel} is not what the importer said it was (size or SHA-256 differ): refused")));
    }
    Ok(at)
}
