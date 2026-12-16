//! Taking a deleted chat message out of the git history (CHAT-446…CHAT-449, #828, ADR-0047).
//!
//! A deleted (redacted) message of the chat archive is replaced in every version of its note that any commit
//! holds, and its saved files are dropped from every commit; descendants are rewritten, reflogs expired and the
//! repository collected (`git gc --prune=now`), so no object holds the text any more. What is rewritten is told by a
//! [`Redaction`] (the note, the event id, the files), not by the text: no secret is ever written down for it.
//!
//! - **Local history** (a vault without `.git`: the repository outside the vault, ADR-0028) and commits that never
//!   left the device: rewritten without asking, by [`run`].
//! - **Synced history** (commits a remote has): only with the person's consent for this run ([`Consent::Given`]):
//!   the history is rewritten, a marker ([`MARKER`]) is committed on top and the branch is pushed with
//!   `--force-with-lease` (the one exception to SYNC-012). Another device finds the marker in its next sync
//!   ([`adopt`]): its unsynced commits are rebased onto the rewritten branch, the text is scrubbed from them, the
//!   old objects are collected. A device never loses work of its own.
//!
//! The rewrite is done with git's plumbing (`rev-list`, `cat-file --batch`, `commit-tree`), commit by commit in
//! topological order: a commit that needs no change and has no changed parent stays as it is.

use super::history::Repo;
use super::{ensure_idle, Options, Out, TreeLock, REMOTE};
use crate::media::MediaFolder;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// The marker a synced purge commits (synced like any file of `.shale/`): the rewrites of the history, newest last.
pub const MARKER: &str = ".shale/rewrites.json";

/// What no purge can reach (CHAT-450): said in the question before a rewrite, in the settings and in the user guide.
pub const LIMITS: &str = "Not reached: annotated tags and stashes of the repository (they are not rewritten), the git server's own copies until it collects them, clones and forks of others, devices that are offline or run no Shale, Syncthing or Nextcloud file versions, backups of the computer and of the server, sites and exports already published, other chat clients, and the Matrix server itself.";

/// The sentence that turns the purge of the synced history on (CHAT-448), typed as the consent of mail is (CHAT-400).
pub const PHRASE: &str = "I agree to rewrite the synced history";

/// The marker keeps this many rewrites.
const KEEP: usize = 20;

/// The git setting (device-local, in the repository's own config) that lists the rewrites this device has taken in.
const APPLIED: &str = "shale.rewriteApplied";

/// What a deleted message leaves to remove: the note, the event, and the files its block linked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Redaction {
    /// The note of the archive (vault path with `/`).
    pub note: String,
    /// The Matrix event id (`$…`), whose block id `^m-…` is in the note.
    pub event_id: String,
    /// Copies of the note that are scrubbed the same way (in `.trash/`).
    #[serde(default)]
    pub also: Vec<String>,
    /// Files of `z_media/` (and copies in `.trash/`) that belonged to the message: removed from every commit.
    #[serde(default)]
    pub files: Vec<String>,
    /// The block id `m-…` of a message whose **blocks of the person's** (and its check value) are also taken out of the earlier versions of the note, set only when the person
    /// answered Delete to the question about their text below the deleted message (OWN-016). Then `event_id` may be empty (the message's own text is queued by its deletion).
    #[serde(default)]
    pub blocks_of: Option<String>,
    /// The check values of **every block that goes** (never their text): the ones the person answered Delete for, and the older drafts of them that the history holds
    /// (made by [`complete`] on the device of the answer, under the lock, before anything is rewritten, and written into the marker). **Only this list is used**, on every
    /// device: a block goes when its value is in it, whatever the note of that device holds; a block with a value that is not in it is never cut and never "bad".
    /// An older draft that only another device's unsynced commits hold is not in the list (the limit), and no text is lost by that.
    #[serde(default)]
    pub blocks: Vec<String>,
    /// When the person answered Delete (seconds since 1970; the answer's own time, not the time a crashed Delete was finished): an older draft is a block in a commit whose
    /// **author date** is at or before it. With several answers for one message it is the **earliest**: a remark written between two answers is then never taken for a draft
    /// of the later one (it deletes less). 0: not known, and then only the values of the answers go, no draft. The rewrite keeps author dates.
    #[serde(default)]
    pub answered: i64,
}

impl Redaction {
    /// The same deletion, whatever list of blocks each has made of it (the list grows when a purge completes it).
    pub fn same_as(&self, o: &Redaction) -> bool {
        (&self.note, &self.event_id, &self.also, &self.files, &self.blocks_of) == (&o.note, &o.event_id, &o.also, &o.files, &o.blocks_of)
    }
}

/// `reds` with the **complete** list of the blocks that go (see [`Redaction::blocks`]), for each deletion that takes blocks out: the values of the blocks the person deleted, and
/// those of every block below the message in any version of the history (the older drafts of the deleted text), without the values of the blocks that the note **and its copies**
/// on disk hold now (what the person wrote after the answer). Made under the lock of the run. `Err` when a note, a copy or a folder cannot be read or the history cannot be
/// scanned: nothing is rewritten and nothing is said to be clean, never an empty answer. **When no note of the vault (the trash included) is found that holds the message, it is not
/// known what the person holds: no older draft goes then, only the values of the answer itself** (CHAT-577).
pub fn complete(repo: &Repo, reds: &[Redaction]) -> Result<Vec<Redaction>, String> {
    complete_with(repo, reds).map(|(done, _)| done)
}

/// [`complete`], and the anchors of the messages for which no note was found: the versions of the history that keep a block outside the list for them are said (`scan_unknown`).
fn complete_with(repo: &Repo, reds: &[Redaction]) -> Result<(Vec<Redaction>, BTreeSet<String>), String> {
    let wants: Vec<&Redaction> = reds.iter().filter(|r| r.blocks_of.is_some()).collect();
    let mut drafts: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
    if !wants.is_empty() {
        let t = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
        let tips = tips(&commit_refs(repo)?);
        if !tips.is_empty() && !t.notes.is_empty() {
            let (commits, blobs) = gather(repo, &t, &tips)?;
            // the author date of every commit: a draft is older than the answer, a block of a later commit is a remark written after it (and maybe edited since)
            let mut args = os(&["log", "--format=%H %at"]);
            args.extend(tips.iter().map(OsString::from));
            let dates: HashMap<String, i64> = String::from_utf8_lossy(&repo.ok(&args)?.stdout).lines().filter_map(|l| l.split_once(' ').and_then(|(h, t)| Some((h.to_string(), t.trim().parse().ok()?)))).collect();
            let mut seen: BTreeMap<(&String, &String), i64> = BTreeMap::new();
            for c in &commits {
                // the oldest commit that holds a version of a note decides
                let at = dates.get(&c.sha).copied().unwrap_or(i64::MAX);
                for (p, b) in &c.notes {
                    let e = seen.entry((p, b)).or_insert(at);
                    *e = (*e).min(at);
                }
            }
            for ((path, blob), at) in seen {
                let Some(text) = blobs.get(blob).and_then(|b| String::from_utf8(b.clone()).ok()) else { continue };
                for (i, r) in reds.iter().enumerate() {
                    // without the time of the answer there is no draft: only the values of the answers go
                    if let (Some(anchor), true, true) = (&r.blocks_of, r.answered > 0 && at <= r.answered, r.note_paths().any(|p| p == path)) {
                        drafts.entry(i).or_default().extend(crate::note_rules::block_values(&text, anchor));
                    }
                }
            }
        }
    }
    let mut unknown = BTreeSet::new();
    let mut done = Vec::with_capacity(reds.len());
    for (i, r) in reds.iter().enumerate() {
        let mut r = r.clone();
        if let Some(anchor) = r.blocks_of.clone() {
            let mut all: BTreeSet<String> = match crate::note_rules::held_values(&repo.vault, &r.note, &r.also, &anchor)? {
                Some(held) => drafts.remove(&i).unwrap_or_default().into_iter().filter(|v| !held.contains(v)).collect(),
                None => {
                    unknown.insert(anchor);
                    BTreeSet::new()
                }
            };
            all.extend(r.blocks.iter().cloned());
            r.blocks = all.into_iter().collect();
        }
        done.push(r);
    }
    Ok((done, unknown))
}

impl Redaction {
    fn note_paths(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.note).chain(&self.also)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// the paths of a redaction are input (SEC-032)

/// A path of a redaction as a vault path of plain names only: relative, no `..`, no drive or root, no `\\`.
fn plain(p: &str) -> Option<PathBuf> {
    if p.is_empty() || p.contains(['\0', '\n', '\r', '\\']) {
        return None;
    }
    let path = Path::new(p);
    (!path.is_absolute() && path.components().all(|c| matches!(c, Component::Normal(_)))).then(|| path.to_path_buf())
}

/// The path of a note a redaction may change (SEC-032): a Markdown file of the vault, not in `.git/` or `.shale/`.
pub fn note_path(p: &str) -> Option<PathBuf> {
    let path = plain(p)?;
    let first = path.components().next()?.as_os_str().to_string_lossy().into_owned();
    (p.to_lowercase().ends_with(".md") && !matches!(first.as_str(), ".git" | ".shale")).then_some(path)
}

/// The path of a file a redaction may remove (SEC-032): a file below the media folder of the vault (or the old default
/// one, VAULT-053), the trash or the addons folder `addons` (vault-relative, empty for none; the files of a saved chat are
/// in `<addons>/<chat folder>/data/`, CHAT-444).
pub fn file_path(p: &str, media: &MediaFolder, addons: &str) -> Option<PathBuf> {
    let path = plain(p)?;
    let mut parts = path.components();
    let first = parts.next()?.as_os_str().to_string_lossy().into_owned();
    let below_addons = !addons.is_empty() && path.starts_with(addons);
    (parts.next().is_some() && (media.holds_below(&path) || first == crate::vault::TRASH_DIR || below_addons)).then_some(path)
}

/// The addons folder of the vault at `vault` as a vault-relative path (what [`file_path`] takes), from its settings; empty when
/// the setting is no usable folder name.
pub fn addons_of(vault: &Path) -> String {
    let settings = crate::publish_rules::rules::read_settings(vault).unwrap_or_default();
    crate::addons::path::check_addons_name(&settings.addons_folder).ok().map(|p| crate::vault::rel_to_string(p.as_path())).unwrap_or_default()
}

/// `rel` (already plain, see [`note_path`], [`file_path`]) below the vault, only when no part of it is a symbolic link
/// and the folder that holds it is inside the vault (SEC-032): what is changed is never reached through a link.
pub fn confined(vault: &Path, rel: &Path) -> Option<PathBuf> {
    let mut at = vault.to_path_buf();
    for c in rel.components() {
        at.push(c);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return None,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let abs = vault.join(rel);
    let root = std::fs::canonicalize(vault).ok()?;
    if let Ok(parent) = std::fs::canonicalize(abs.parent()?) {
        if !parent.starts_with(&root) {
            return None;
        }
    }
    Some(abs)
}

// ---------------------------------------------------------------------------------------------------------------
// the queue of what is still to be purged from the history (device-local)

/// The folder of the device-local queue of a vault: `<data folder>/shale/purge/<vault id>`. A vault without an ID
/// gets one (written to `.shale/history-id`): this is for the deletion that has something to queue.
pub fn store_dir(vault: &Path) -> Result<PathBuf, String> {
    let id = super::history::ensure_vault_id(vault)?;
    Ok(queue_dir(&id))
}

/// The queue of a vault that has an ID already; None without one (nothing was ever queued, and opening a vault must
/// not write into it).
pub fn existing_store(vault: &Path) -> Option<PathBuf> {
    super::history::vault_id(vault).map(|id| queue_dir(&id))
}

fn queue_dir(id: &str) -> PathBuf {
    super::history::default_root().with_file_name("purge").join(id)
}

#[derive(Default, Serialize, Deserialize)]
struct Queue {
    redactions: Vec<Redaction>,
    /// Seconds since 1970 of the last run (the batching of CHAT-447).
    #[serde(default)]
    last_run: i64,
}

fn read_queue(dir: &Path) -> Queue {
    crate::fsutil::read(dir.join("pending.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The queue as a writer needs it (#1407): a file that is not there is an empty queue; one that cannot be read is an **error** and nothing is written over it; one that is damaged
/// is set aside as `pending.json.damaged-N` with what it held (the purges it named may be the only record of text that is still in the history), and the queue starts new.
fn read_queue_to_write(dir: &Path) -> io::Result<Queue> {
    let file = dir.join("pending.json");
    let bytes = match crate::fsutil::read(&file) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Queue::default()),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice(&bytes) {
        Ok(q) => Ok(q),
        Err(_) => {
            let aside = (1..).map(|n| dir.join(format!("pending.json.damaged-{n}"))).find(|p| std::fs::symlink_metadata(p).is_err()).expect("a free name");
            crate::fsutil::rename_noreplace(&file, &aside)?;
            Ok(Queue::default())
        }
    }
}

fn write_queue(dir: &Path, q: &Queue) -> io::Result<()> {
    crate::fsutil::ensure_private_dir(dir)?;
    let bytes = serde_json::to_vec_pretty(q).map_err(io::Error::other)?;
    crate::fsutil::write_atomic(&dir.join("pending.json"), &bytes)
}

/// The one lock of the read-change-write of the queue: the window (a Delete, a deletion that arrives) and the job of the purge (`done`) are two threads of one process.
static QUEUE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Add what `r` says to a queued entry of the same deletion: the values of a second answer for the same message join the first (the union), and the earliest time of an answer
/// stays.
fn join(entry: &mut Redaction, r: &Redaction) {
    for v in &r.blocks {
        if !entry.blocks.contains(v) {
            entry.blocks.push(v.clone());
        }
    }
    entry.answered = match (entry.answered, r.answered) {
        (0, t) | (t, 0) => t,
        (a, b) => a.min(b),
    };
}

/// Remember a deletion until the history is purged of it.
pub fn queue(dir: &Path, r: Redaction) -> io::Result<()> {
    let _lock = QUEUE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut q = read_queue_to_write(dir)?;
    match q.redactions.iter_mut().find(|x| x.note == r.note && x.event_id == r.event_id && x.blocks_of == r.blocks_of) {
        Some(entry) => join(entry, &r),
        None => q.redactions.push(r),
    }
    write_queue(dir, &q)
}

/// Remember that the blocks of the message `anchor` below it in `note` are to be taken out of the history too (the person answered Delete, OWN-016): `blocks` are the values of
/// what was deleted, `answered` the time of the answer. An entry that is queued already for the message gets the values added (a second answer is not lost).
pub fn queue_blocks(dir: &Path, note: &str, anchor: &str, blocks: &[String], answered: i64) -> io::Result<()> {
    queue(dir, Redaction { note: note.to_string(), event_id: String::new(), also: vec![], files: vec![], blocks_of: Some(anchor.to_string()), blocks: blocks.to_vec(), answered })
}

/// The queue as a reader that must not mistake it for empty needs it (#1407): `Err` with the reason when `pending.json` cannot be read or is damaged (what it names may still be
/// due), an empty list only when there is no file.
pub fn pending_checked(dir: &Path) -> Result<Vec<Redaction>, String> {
    match crate::fsutil::read(dir.join("pending.json")) {
        Ok(b) => serde_json::from_slice::<Queue>(&b).map(|q| q.redactions).map_err(|_| "the queue of deleted messages is damaged".to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("the queue of deleted messages cannot be read: {e}")),
    }
}

/// The files that hold queues that were damaged and set aside (the person is told, once).
pub fn damaged(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("pending.json.damaged-"))).collect()
}

/// The deletions whose purge of the history is still to be done.
#[cfg(test)]
pub fn pending(dir: &Path) -> Vec<Redaction> {
    read_queue(dir).redactions
}

/// The deletions are done (or given up): forget them, and the time of this run.
pub fn done(dir: &Path, gone: &[Redaction], now: i64) -> io::Result<()> {
    let _lock = QUEUE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut q = read_queue_to_write(dir)?;
    // an entry that got values while the run went (a second answer) stays queued: it goes only when every value it holds now was in the list the run started with
    q.redactions.retain(|r| !gone.iter().any(|g| g.same_as(r) && r.blocks.iter().all(|v| g.blocks.contains(v))));
    q.last_run = now;
    write_queue(dir, &q)
}

/// Seconds since 1970 of the last run, 0 for none.
pub fn last_run(dir: &Path) -> i64 {
    read_queue(dir).last_run
}

// ---------------------------------------------------------------------------------------------------------------
// git plumbing

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// Run a command with extra environment and a text on its standard input.
fn exec(mut cmd: super::GitCommand, env: &[(&str, String)], input: Option<Vec<u8>>) -> Result<Out, String> {
    for (k, v) in env {
        cmd.env(k, v);
    }
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(|e| format!("git could not be started: {e}"))?;
    let writer = input.and_then(|data| {
        child.stdin.take().map(|mut stdin| {
            std::thread::spawn(move || {
                let _ = stdin.write_all(&data);
            })
        })
    });
    let o = child.wait_with_output().map_err(|e| format!("git failed: {e}"))?;
    if let Some(w) = writer {
        let _ = w.join();
    }
    Ok(Out { ok: o.status.success(), stdout: o.stdout, stderr: String::from_utf8_lossy(&o.stderr).trim().to_string() })
}

/// `exec` that requires success.
fn exec_ok(repo: &Repo, args: &[&str], env: &[(&str, String)], input: Option<Vec<u8>>) -> Result<Out, String> {
    let o = exec(repo.command(&os(args)), env, input)?;
    if o.ok {
        Ok(o)
    } else {
        Err(format!("git {}: {}", args.iter().take(2).copied().collect::<Vec<_>>().join(" "), o.stderr))
    }
}

fn text_of(o: &Out) -> String {
    o.text()
}

/// The commits that refs point at: `(ref, commit)` of the branches, the tags and the remote-tracking branches.
fn commit_refs(repo: &Repo) -> Result<Vec<(String, String)>, String> {
    let o = repo.ok(&os(&["for-each-ref", "--format=%(refname)%09%(objectname)%09%(objecttype)", "refs/heads", "refs/tags", "refs/remotes"]))?;
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    Ok(text
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let (name, sha, kind) = (f.next()?, f.next()?, f.next()?);
            (kind == "commit" && !name.ends_with("/HEAD")).then(|| (name.to_string(), sha.to_string()))
        })
        .collect())
}

/// What is looked for in every commit: the notes (with their deletions) and the files.
struct Targets<'a> {
    notes: BTreeMap<String, Vec<&'a Redaction>>,
    files: BTreeSet<String>,
}

fn targets<'a>(reds: &'a [Redaction], media: &MediaFolder, addons: &str) -> Targets<'a> {
    let mut t = Targets { notes: BTreeMap::new(), files: BTreeSet::new() };
    for r in reds {
        for p in r.note_paths().filter(|p| note_path(p).is_some()) {
            t.notes.entry(p.clone()).or_default().push(r);
        }
        t.files.extend(r.files.iter().filter(|p| file_path(p, media, addons).is_some()).cloned());
    }
    t
}

/// One commit and what it holds of the targets.
struct Seen {
    sha: String,
    parents: Vec<String>,
    /// (path, blob) of the target notes the commit has
    notes: Vec<(String, String)>,
    /// target files the commit has
    files: Vec<String>,
}

struct Scan {
    commits: Vec<Seen>,
    /// The earlier versions of the notes that hold a message whose blocks are to go and that cannot be cleaned of it for sure: `(note, how many versions)`.
    unclear: Vec<(String, usize)>,
    /// `path NUL blob` → the blob with the deletions made, for the blobs that change
    fixed: HashMap<String, Vec<u8>>,
}

fn fix_key(path: &str, blob: &str) -> String {
    format!("{path}\0{blob}")
}

impl Seen {
    fn bad(&self, scan_fixed: &HashMap<String, Vec<u8>>) -> bool {
        !self.files.is_empty() || self.notes.iter().any(|(p, b)| scan_fixed.contains_key(&fix_key(p, b)))
    }
}

/// Every commit reachable from `tips` with the target notes and files it holds, and the content of every note blob.
/// What [`gather`] found: the commits, and the content of every note blob.
type Gathered = (Vec<Seen>, HashMap<String, Vec<u8>>);

fn gather(repo: &Repo, t: &Targets, tips: &[String]) -> Result<Gathered, String> {
    let mut args = os(&["rev-list", "--topo-order", "--reverse", "--parents"]);
    args.extend(tips.iter().map(OsString::from));
    let listing = String::from_utf8_lossy(&repo.ok(&args)?.stdout).into_owned();
    let mut commits: Vec<Seen> = listing
        .lines()
        .filter_map(|l| {
            let mut f = l.split(' ');
            Some(Seen { sha: f.next()?.to_string(), parents: f.map(String::from).collect(), notes: vec![], files: vec![] })
        })
        .collect();
    let paths: Vec<(&String, bool)> = t.notes.keys().map(|p| (p, true)).chain(t.files.iter().map(|p| (p, false))).collect();
    let mut input = String::new();
    for c in &commits {
        for (p, _) in &paths {
            input.push_str(&format!("{}:{p}\n", c.sha));
        }
    }
    let out = exec_ok(repo, &["cat-file", "--batch-check"], &[], Some(input.into_bytes()))?;
    let lines = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines = lines.lines();
    for c in &mut commits {
        for (p, is_note) in &paths {
            let line = lines.next().ok_or("git cat-file gave fewer answers than asked")?;
            let mut f = line.split(' ');
            let (oid, kind) = (f.next().unwrap_or(""), f.next().unwrap_or(""));
            if kind != "blob" {
                continue;
            }
            if *is_note {
                c.notes.push(((*p).clone(), oid.to_string()));
            } else {
                c.files.push((*p).clone());
            }
        }
    }
    let wanted: BTreeSet<&String> = commits.iter().flat_map(|c| c.notes.iter().map(|(_, b)| b)).collect();
    let blobs = read_blobs(repo, &wanted.into_iter().cloned().collect::<Vec<_>>())?;
    Ok((commits, blobs))
}

/// Every commit reachable from `tips`, with what it holds of the targets and what the deletions make of it.
fn scan(repo: &Repo, t: &Targets, tips: &[String]) -> Result<Scan, String> {
    scan_unknown(repo, t, tips, &BTreeSet::new())
}

/// Whether a version holds a block below the message `anchor` that is not in the list: an older draft that stays.
fn keeps_a_draft(text: &str, anchor: &str, blocks: &[String]) -> bool {
    crate::note_rules::block_values(text, anchor).iter().any(|v| !blocks.contains(v))
}

/// [`scan`], and for the messages in `unknown` (no note holds them, so no older draft goes, CHAT-577) a version that keeps such a draft is counted as unclear: it may still hold the text.
fn scan_unknown(repo: &Repo, t: &Targets, tips: &[String], unknown: &BTreeSet<String>) -> Result<Scan, String> {
    let empty = Scan { commits: vec![], unclear: vec![], fixed: HashMap::new() };
    if tips.is_empty() || (t.notes.is_empty() && t.files.is_empty()) {
        return Ok(empty);
    }
    let (commits, blobs) = gather(repo, t, tips)?;
    let mut fixed = HashMap::new();
    let mut unclear: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for c in &commits {
        for (path, blob) in &c.notes {
            let key = fix_key(path, blob);
            if fixed.contains_key(&key) {
                continue;
            }
            let Some(Ok(text)) = blobs.get(blob).map(|b| String::from_utf8(b.clone())) else { continue };
            let unclear_for = |r: &&Redaction| {
                let anchor = r.blocks_of.as_deref().unwrap_or_default();
                crate::note_rules::blocks_unclear(&text, anchor, &r.blocks) || (unknown.contains(anchor) && keeps_a_draft(&text, anchor, &r.blocks))
            };
            if t.notes[path].iter().filter(|r| r.blocks_of.is_some()).any(unclear_for) {
                unclear.entry(path.clone()).or_default().insert(blob.clone());
            }
            let mut now = text.clone();
            for r in &t.notes[path] {
                if let Some(next) = redact_note(&now, r) {
                    now = next;
                }
            }
            if now != text {
                fixed.insert(key, now.into_bytes());
            }
        }
    }
    Ok(Scan { commits, unclear: unclear.into_iter().map(|(p, b)| (p, b.len())).collect(), fixed })
}

/// What the deletion `r` makes of an earlier version of a note: the text of the message (its own deletion), and when the person answered Delete, the blocks below the message
/// and its check value (`owned::redact_history`; a version that is not understood, with a foreign or damaged line, is left as it is).
fn redact_note(text: &str, r: &Redaction) -> Option<String> {
    let mut now = text.to_string();
    if !r.event_id.is_empty() {
        if let Some(next) = crate::note_rules::redact(&now, &r.event_id) {
            now = next;
        }
    }
    if let Some(anchor) = &r.blocks_of {
        if let Some(next) = crate::note_rules::redact_blocks(&now, anchor, &r.blocks) {
            now = next;
        }
    }
    (now != text).then_some(now)
}

/// The content of blobs, by their ids.
fn read_blobs(repo: &Repo, oids: &[String]) -> Result<HashMap<String, Vec<u8>>, String> {
    let mut out = HashMap::new();
    if oids.is_empty() {
        return Ok(out);
    }
    let o = exec_ok(repo, &["cat-file", "--batch"], &[], Some(format!("{}\n", oids.join("\n")).into_bytes()))?;
    let b = &o.stdout;
    let mut at = 0;
    while at < b.len() {
        let Some(nl) = b[at..].iter().position(|c| *c == b'\n') else { break };
        let head = String::from_utf8_lossy(&b[at..at + nl]).into_owned();
        let mut f = head.split(' ');
        let (oid, _kind, size) = (f.next().unwrap_or(""), f.next(), f.next().and_then(|s| s.trim().parse::<usize>().ok()));
        let Some(size) = size else {
            at += nl + 1; // "<oid> missing"
            continue;
        };
        let start = at + nl + 1;
        let Some(content) = b.get(start..start + size) else { break };
        out.insert(oid.to_string(), content.to_vec());
        at = start + size + 1;
    }
    Ok(out)
}

/// What a purge would touch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assessment {
    /// Commits that hold text or files of a deleted message.
    pub commits: usize,
    /// At least one of them is on a remote (a remote-tracking branch has it).
    pub pushed: bool,
    /// The branch that would be pushed.
    pub branch: String,
    /// Where it would be pushed (the address, without passwords).
    pub remote: Option<String>,
    /// The commit the remote has for the branch now: the push is only made while the remote still has this one.
    pub tip: Option<String>,
    /// The earlier versions of notes that hold a deleted message whose blocks are to go and cannot be cleaned of it for sure (a foreign, damaged or cut check line): `(note,
    /// how many versions)`. They are not rewritten, and they are no reason to rewrite (`commits` does not count them), so another device that checks the rewrite agrees.
    pub unclear: Vec<(String, usize)>,
}

fn tips(refs: &[(String, String)]) -> Vec<String> {
    let mut seen = HashSet::new();
    refs.iter().filter(|(_, s)| seen.insert(s.clone())).map(|(_, s)| s.clone()).collect()
}

/// Look through the history for what the deletions left.
pub fn assess(repo: &Repo, reds: &[Redaction]) -> Result<Assessment, String> {
    // the consent is asked for what the complete list finds, not for the answer's own values alone (a draft may be the only thing a remote holds)
    let (done, unknown) = complete_with(repo, reds)?;
    assess_completed(repo, &done, &unknown)
}

/// [`assess`] for deletions whose list is complete already (`run` made it under its lock); `unknown`: the messages for which no note was found ([`complete_with`]).
fn assess_completed(repo: &Repo, reds: &[Redaction], unknown: &BTreeSet<String>) -> Result<Assessment, String> {
    let t = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    let refs = commit_refs(repo)?;
    let s = scan_unknown(repo, &t, &tips(&refs), unknown)?;
    let bad: Vec<&Seen> = s.commits.iter().filter(|c| c.bad(&s.fixed)).collect();
    let branch = if repo.git_dir.is_none() { repo.run(&os(&["symbolic-ref", "--quiet", "--short", "HEAD"]))?.text() } else { String::new() };
    let mut pushed = false;
    let mut tip = None;
    if repo.git_dir.is_none() && !bad.is_empty() {
        let remote_tips: Vec<String> = refs.iter().filter(|(n, _)| n.starts_with("refs/remotes/")).map(|(_, s)| s.clone()).collect();
        if !remote_tips.is_empty() {
            let mut args = os(&["rev-list"]);
            args.extend(remote_tips.iter().map(OsString::from));
            let reachable: HashSet<String> = String::from_utf8_lossy(&repo.ok(&args)?.stdout).lines().map(String::from).collect();
            pushed = bad.iter().any(|c| reachable.contains(&c.sha));
        }
        tip = refs.iter().find(|(n, _)| *n == format!("refs/remotes/{REMOTE}/{branch}")).map(|(_, s)| s.clone());
    }
    Ok(Assessment { commits: bad.len(), pushed, branch, remote: super::remote_url(&repo.git, &repo.vault).map(|u| super::hide_passwords(&u)), tip, unclear: s.unclear.clone() })
}

/// The refs as they were before a rewrite, to put them back.
#[derive(Debug)]
pub struct Rewritten {
    pub old_refs: Vec<(String, String)>,
    /// Commits made new.
    pub commits: usize,
}

struct Meta {
    author: [String; 3],
    committer: [String; 3],
    message: Vec<u8>,
}

/// `Name <mail> 1700000000 +0100` → name, mail, date.
fn person(line: &str) -> [String; 3] {
    let (who, date) = line.rsplit_once('>').unwrap_or((line, ""));
    let (name, mail) = who.split_once(" <").unwrap_or((who, ""));
    [name.to_string(), mail.to_string(), date.trim().to_string()]
}

fn meta_of(repo: &Repo, sha: &str) -> Result<Meta, String> {
    let raw = exec_ok(repo, &["cat-file", "commit", sha], &[], None)?.stdout;
    let at = raw.windows(2).position(|w| w == b"\n\n").unwrap_or(raw.len().saturating_sub(1));
    let head = String::from_utf8_lossy(&raw[..at]).into_owned();
    let message = raw.get(at + 2..).unwrap_or(&[]).to_vec();
    let line = |key: &str| head.lines().find_map(|l| l.strip_prefix(key)).map(person).unwrap_or_default();
    Ok(Meta { author: line("author "), committer: line("committer "), message })
}

/// Rewrite every ref so that no commit holds the text or the files of the deletions. Nothing is changed when no
/// commit does. The refs are moved at the end; the old ones are returned for [`restore`].
pub fn rewrite(repo: &Repo, reds: &[Redaction]) -> Result<Rewritten, String> {
    let t = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    let refs = commit_refs(repo)?;
    let s = scan(repo, &t, &tips(&refs))?;
    if !s.commits.iter().any(|c| c.bad(&s.fixed)) {
        return Ok(Rewritten { old_refs: vec![], commits: 0 });
    }
    let mut new_blob: HashMap<String, String> = HashMap::new();
    for (key, content) in &s.fixed {
        new_blob.insert(key.clone(), text_of(&exec_ok(repo, &["hash-object", "-w", "--stdin"], &[], Some(content.clone()))?));
    }
    let gitdir = PathBuf::from(text_of(&repo.ok(&os(&["rev-parse", "--absolute-git-dir"]))?));
    let index = gitdir.join("shale-purge-index");
    let idx_env = [("GIT_INDEX_FILE", index.to_string_lossy().into_owned())];
    let mut map: HashMap<String, String> = HashMap::new();
    let mut made = 0;
    let result = (|| -> Result<(), String> {
        for c in &s.commits {
            let parents: Vec<String> = c.parents.iter().map(|p| map.get(p).cloned().unwrap_or_else(|| p.clone())).collect();
            let bad = c.bad(&s.fixed);
            if !bad && parents == c.parents {
                continue;
            }
            let tree = if bad {
                exec_ok(repo, &["read-tree", &c.sha], &idx_env, None)?;
                let mut info = String::new();
                for (path, blob) in &c.notes {
                    if let Some(new) = new_blob.get(&fix_key(path, blob)) {
                        info.push_str(&format!("100644 {new}\t{path}\n"));
                    }
                }
                if !info.is_empty() {
                    exec_ok(repo, &["update-index", "--index-info"], &idx_env, Some(info.into_bytes()))?;
                }
                if !c.files.is_empty() {
                    let list: String = c.files.iter().map(|f| format!("{f}\0")).collect();
                    exec_ok(repo, &["update-index", "--force-remove", "-z", "--stdin"], &idx_env, Some(list.into_bytes()))?;
                }
                text_of(&exec_ok(repo, &["write-tree"], &idx_env, None)?)
            } else {
                text_of(&exec_ok(repo, &["rev-parse", &format!("{}^{{tree}}", c.sha)], &[], None)?)
            };
            let m = meta_of(repo, &c.sha)?;
            let env = [
                ("GIT_AUTHOR_NAME", m.author[0].clone()),
                ("GIT_AUTHOR_EMAIL", m.author[1].clone()),
                ("GIT_AUTHOR_DATE", m.author[2].clone()),
                ("GIT_COMMITTER_NAME", m.committer[0].clone()),
                ("GIT_COMMITTER_EMAIL", m.committer[1].clone()),
                ("GIT_COMMITTER_DATE", m.committer[2].clone()),
            ];
            let mut args = vec!["commit-tree", tree.as_str()];
            for p in &parents {
                args.extend(["-p", p.as_str()]);
            }
            let new = text_of(&exec_ok(repo, &args, &env, Some(m.message))?);
            map.insert(c.sha.clone(), new);
            made += 1;
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(&index);
    result?;
    let mut old_refs = vec![];
    for (name, old) in &refs {
        if let Some(new) = map.get(old) {
            repo.ok(&os(&["update-ref", name, new, old]))?;
            old_refs.push((name.clone(), old.clone()));
        }
    }
    // the index follows the branch (the working tree stays as it is)
    let _ = repo.run(&os(&["reset", "--quiet"]));
    Ok(Rewritten { old_refs, commits: made })
}

/// Put the refs back as they were before [`rewrite`].
pub fn restore(repo: &Repo, done: &Rewritten) -> Result<(), String> {
    for (name, old) in &done.old_refs {
        repo.ok(&os(&["update-ref", name, old]))?;
    }
    let _ = repo.run(&os(&["reset", "--quiet"]));
    Ok(())
}

/// Forget the old commits: the reflogs of the branches, the remote-tracking branches, the tags and `HEAD` expired, leftovers of operations
/// removed, the repository collected. **Nothing else of the repository is touched** (#1383): the stashes live in the reflog
/// of `refs/stash`, so `reflog expire --all` and a collection with the default reflog expiry would drop them; the reflogs of
/// other refs stay as they are. A stash whose commits still hold the deleted text keeps those objects alive: see [`stashes_holding`].
pub fn collect(repo: &Repo, done: &Rewritten) -> Result<(), String> {
    // the refs that were rewritten, every branch, remote-tracking branch and tag (a fetch moved one of them past an old commit: its reflog
    // still names it) and `HEAD`; never `refs/stash`
    let all = repo.ok(&os(&["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes", "refs/tags"]))?;
    let mut names: Vec<String> = String::from_utf8_lossy(&all.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
    names.extend(done.old_refs.iter().map(|(n, _)| n.clone()).filter(|n| n != "refs/stash"));
    names.push("HEAD".into());
    names.sort();
    names.dedup();
    let mut expire = os(&["reflog", "expire", "--expire=now", "--expire-unreachable=now"]);
    expire.extend(names.iter().map(OsString::from));
    repo.ok(&expire)?;
    for r in ["ORIG_HEAD", "FETCH_HEAD", "MERGE_HEAD"] {
        let _ = repo.run(&os(&["update-ref", "-d", r]));
    }
    repo.ok(&os(&["-c", "gc.reflogExpire=never", "-c", "gc.reflogExpireUnreachable=never", "gc", "--prune=now", "--quiet"]))?;
    Ok(())
}

/// How many stashes of the repository still hold text or files of the deletions in their own commits or in the history they
/// hang on (a stash is not rewritten, CHAT-450). Zero without stashes.
pub fn stashes_holding(repo: &Repo, reds: &[Redaction]) -> Result<usize, String> {
    let list = repo.run(&os(&["reflog", "show", "--format=%H", "refs/stash"]))?;
    if !list.ok {
        return Ok(0);
    }
    let stashes: Vec<String> = list.text().lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
    if stashes.is_empty() {
        return Ok(0);
    }
    let t = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    let s = scan(repo, &t, &stashes)?;
    let bad: HashSet<&str> = s.commits.iter().filter(|c| c.bad(&s.fixed)).map(|c| c.sha.as_str()).collect();
    if bad.is_empty() {
        return Ok(0);
    }
    let mut n = 0;
    for stash in &stashes {
        let reach = repo.ok(&os(&["rev-list", stash.as_str()]))?;
        if String::from_utf8_lossy(&reach.stdout).lines().any(|c| bad.contains(c)) {
            n += 1;
        }
    }
    Ok(n)
}

// ---------------------------------------------------------------------------------------------------------------
// one run

/// Whether a run may rewrite what a remote has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Consent {
    /// Nothing is pushed.
    No,
    /// The person was shown the assessment and said yes: push with a lease on this remote commit.
    Given { tip: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No commit holds anything of the deletions.
    Clean,
    /// No commit holds anything that can be taken out, but earlier versions of notes could not be read for sure and may still hold the text of a deleted message: `(note,
    /// how many versions)`.
    Unclear(Vec<(String, usize)>),
    /// The commits were rewritten here (and on the remote when `pushed`).
    /// `stashes`: stashes of the repository that still hold the deleted text or files (git does not let a rewrite reach them, CHAT-450).
    /// `note`: why the note of the tip taken in could not be kept after the push (the purge is done and stays; the next sync does not believe the old note, SYNC-128).
    /// `unclear`: versions that were left as they are because they could not be read for sure (see [`Assessment::unclear`]).
    Purged { commits: usize, pushed: bool, stashes: usize, unclear: Vec<(String, usize)>, note: Option<String> },
    /// The rewrite was made, but a fresh look at **every** ref finds `left` commits that still hold what was to go: the deletions stay queued, and it is said.
    Incomplete { left: usize },
    /// A remote has commits with it, and there is no consent for this run: nothing was changed.
    NeedsConsent(Assessment),
}

/// Purge the history of the deletions: what no remote has is rewritten at once, what a remote has only with consent.
/// Holds the tree lock for as long as it runs (never during a sync). `Err` leaves the repository as it was.
pub fn run(repo: &Repo, opts: &Options, tree: &TreeLock, reds: &[Redaction], consent: &Consent) -> Result<Outcome, String> {
    if repo.git_dir.as_ref().is_some_and(|g| !g.join("HEAD").exists()) {
        return Ok(Outcome::Clean); // a local history that was never made holds nothing
    }
    let Some(_tree) = tree.hold_for(Duration::from_secs(60)) else { return Err("the vault's files are in use".into()) };
    // the complete list of the blocks that go is made under the lock, before anything is rewritten (it goes into the marker); a note that cannot be read stops the run
    let (completed, unknown) = complete_with(repo, reds)?;
    let reds = &completed[..];
    let branch = if repo.git_dir.is_none() { ensure_idle(&repo.git, &repo.vault)? } else { String::new() };
    if repo.git_dir.is_none() {
        recover(repo)?;
    }
    let a = assess_completed(repo, reds, &unknown)?;
    if a.commits == 0 {
        return Ok(if a.unclear.is_empty() { Outcome::Clean } else { Outcome::Unclear(a.unclear) });
    }
    if !a.pushed {
        let r = rewrite(repo, reds)?;
        collect(repo, &r)?;
        let stashes = stashes_holding(repo, reds)?;
        let left = assess_completed(repo, reds, &unknown)?.commits;
        return Ok(if left > 0 { Outcome::Incomplete { left } } else { Outcome::Purged { commits: r.commits, pushed: false, stashes, unclear: a.unclear, note: None } });
    }
    let Consent::Given { tip } = consent else { return Ok(Outcome::NeedsConsent(a)) };
    let unclear = a.unclear.clone();
    let (commits, stashes, note) = synced(repo, opts, reds, &branch, tip)?;
    let left = assess_completed(repo, reds, &unknown)?.commits;
    Ok(if left > 0 { Outcome::Incomplete { left } } else { Outcome::Purged { commits, pushed: true, stashes, unclear, note } })
}

fn synced(repo: &Repo, opts: &Options, reds: &[Redaction], branch: &str, tip: &str) -> Result<(usize, usize, Option<String>), String> {
    if !repo.run(&os(&["merge-base", "--is-ancestor", tip, "HEAD"]))?.ok {
        return Err("this device has not taken in what the remote has yet; sync first, then purge again".into());
    }
    // a note of the refs as they are, on disk before anything moves: a crash is rolled back by `recover` (CHAT-448)
    let file = recovery_file(repo)?;
    let mut note = Recovery { refs: commit_refs(repo)?, ..Default::default() };
    write_recovery(&file, &note)?;
    let rewritten = match rewrite(repo, reds) {
        Ok(r) => r,
        Err(e) => {
            return Err(match recover(repo) {
                Ok(_) => e,
                Err(u) => format!("{e} (and the refs could not be put back: {u}; the next sync tries again)"),
            });
        }
    };
    let marker = repo.vault.join(MARKER);
    let before = crate::fsutil::read(&marker).ok();
    let id = crate::random::random_hex(8);
    let attempt = (|| -> Result<(), String> {
        // where the refs stand now, written down: `recover` puts a ref back only while it is there (#1381); a failure goes the way of every
        // other failure of this closure, the refs are put back
        let now = commit_refs(repo)?;
        note.moved = rewritten.old_refs.iter().filter_map(|(n, _)| now.iter().find(|(m, _)| m == n).cloned()).collect();
        write_recovery(&file, &note)?;
        let mut m: Marker = before.as_deref().and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default();
        m.rewrites.push(Entry { id: id.clone(), time: now_secs(), redactions: reds.to_vec() });
        let skip = m.rewrites.len().saturating_sub(KEEP);
        m.rewrites.drain(..skip);
        if let Some(d) = marker.parent() {
            crate::vault::write_path(&repo.vault, d).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        crate::fsutil::write_atomic_in(&repo.vault, &marker, &serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let spec = format!(":(literal){MARKER}");
        repo.ok(&os(&["add", "--", &spec]))?;
        let mut c = repo.identity()?;
        let msg = opts.message("Removed deleted chat messages from the history", super::history::Reason::Sync);
        c.extend(os(&["-c", "commit.gpgsign=false", "commit", "--quiet", "--no-verify", "-m", &msg, "--only", "--", &spec]));
        repo.ok(&c)?;
        note.marker = Some(repo.ok(&os(&["rev-parse", "HEAD"]))?.text());
        write_recovery(&file, &note)?;
        #[cfg(test)]
        if tests_crash::take() {
            return Err(tests_crash::MESSAGE.into());
        }
        let lease = format!("--force-with-lease=refs/heads/{branch}:{tip}");
        let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
        let push = repo.run(&os(&["push", "--quiet", &lease, REMOTE, &spec]))?;
        if push.ok {
            Ok(())
        } else {
            Err(format!("git push: {}", push.stderr))
        }
    })();
    #[cfg(test)]
    if attempt.as_ref().is_err_and(|e| e == tests_crash::MESSAGE) {
        return Err(tests_crash::MESSAGE.into()); // the process "died": nothing is cleaned up
    }
    if let Err(e) = attempt {
        // every undo is checked (SYNC-123): what failed to go back is said, and the note for `recover` stays then
        let mut failed: Vec<String> = vec![];
        match restore(repo, &rewritten) {
            Ok(()) => {
                if let Err(u) = std::fs::remove_file(&file) {
                    failed.push(format!("the note of the rewrite could not be removed: {u}"));
                }
            }
            Err(u) => failed.push(format!("the branches could not be put back: {u}")),
        }
        let marker_back = match before {
            Some(b) => crate::fsutil::write_atomic_in(&repo.vault, &marker, &b),
            None => match std::fs::remove_file(&marker) {
                Err(u) if u.kind() != io::ErrorKind::NotFound => Err(u),
                _ => Ok(()),
            },
        };
        if let Err(u) = marker_back {
            failed.push(format!("the marker file could not be put back: {u}"));
        }
        if failed.is_empty() {
            return Err(format!("{e} (nothing was changed: the history is as it was; the remote is as it is)"));
        }
        return Err(format!("{e} (NOT undone completely: {}; the next sync tries to put the branches back)", failed.join("; ")));
    }
    let _ = repo.run(&os(&["config", "--add", APPLIED, &id]));
    let _ = std::fs::remove_file(&file);
    // the rewritten tip is on the remote and is this device's: the note of the tip taken in moves on to it (the tip before the rewrite is no ancestor of it)
    // (the tip the push moved, not HEAD). The purge is done and is not rolled back when the note cannot be kept: the person is told, and the next sync does not believe the old note
    let notice = match repo.ok(&os(&["rev-parse", &format!("refs/remotes/{REMOTE}/{branch}")])) {
        Ok(pushed) => super::taken_in::moved_on(&repo.git, &repo.vault, branch, &pushed.text(), true).err(),
        Err(e) => Some(e),
    };
    collect(repo, &rewritten)?;
    Ok((rewritten.commits, stashes_holding(repo, reds)?, notice))
}

/// The refs before a synced rewrite, kept in the git directory until the rewrite is done or undone.
#[derive(Default, Serialize, Deserialize)]
struct Recovery {
    refs: Vec<(String, String)>,
    /// (ref, commit) of the refs the rewrite moved, as it left them.
    #[serde(default)]
    moved: Vec<(String, String)>,
    /// The commit of the marker, once it is made.
    #[serde(default)]
    marker: Option<String>,
}

fn write_recovery(file: &Path, note: &Recovery) -> Result<(), String> {
    crate::fsutil::write_atomic(file, &serde_json::to_vec(note).map_err(|e| e.to_string())?).map_err(|e| format!("could not write {}: {e}", file.display()))
}

fn recovery_file(repo: &Repo) -> Result<PathBuf, String> {
    Ok(PathBuf::from(repo.ok(&os(&["rev-parse", "--absolute-git-dir"]))?.text()).join("shale-purge-recovery.json"))
}

/// A synced rewrite that was interrupted (the program ended after the refs moved and before the push was settled) is
/// rolled back: the refs go back to what they were, the marker file is put as the branch has it. Nothing is pushed;
/// the deletions are still queued, so the person is asked again before any push. If the push had gone through, the
/// next sync finds the marker on the remote and takes the rewrite in like any other device. True when it rolled back.
pub fn recover(repo: &Repo) -> Result<bool, String> {
    let file = recovery_file(repo)?;
    let Ok(bytes) = crate::fsutil::read(&file) else { return Ok(false) };
    let note: Recovery = serde_json::from_slice(&bytes).unwrap_or_default();
    // #1381: a ref goes back only while it stands where the purge left it (the rewritten branch, or the marker commit on top
    // of it); a snapshot or a commit made since stays on the branch. A note from the instant before the refs moved has
    // neither: nothing can have been made yet.
    let early = note.moved.is_empty() && note.marker.is_none();
    let mut skipped = false;
    for (name, old) in &note.refs {
        let cur = repo.run(&os(&["rev-parse", "--verify", "--quiet", name]))?;
        let cur = cur.ok.then(|| cur.text());
        if cur.as_deref() == Some(old.as_str()) {
            continue;
        }
        let left_by_us = early || cur.as_ref().is_some_and(|c| note.marker.as_ref() == Some(c) || note.moved.iter().any(|(n, v)| n == name && v == c));
        if left_by_us {
            repo.ok(&os(&["update-ref", name, old]))?;
        } else {
            skipped = true;
        }
    }
    let _ = repo.run(&os(&["reset", "--quiet"]));
    if !skipped {
        let at_head = repo.run(&os(&["cat-file", "-e", &format!("HEAD:{MARKER}")]))?.ok;
        if at_head {
            repo.ok(&os(&["checkout", "--quiet", "HEAD", "--", MARKER]))?;
        } else {
            let _ = std::fs::remove_file(repo.vault.join(MARKER));
        }
    }
    let _ = std::fs::remove_file(&file);
    Ok(true)
}

/// Tests: make a synced rewrite end as if the program had died after the commit of the marker.
#[cfg(test)]
pub(crate) mod tests_crash {
    use std::cell::Cell;
    pub const MESSAGE: &str = "the test's crash";
    thread_local!(static CRASH: Cell<bool> = const { Cell::new(false) });
    pub fn arm() {
        CRASH.with(|c| c.set(true));
    }
    pub fn take() -> bool {
        CRASH.with(|c| c.replace(false))
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

// ---------------------------------------------------------------------------------------------------------------
// the other devices

#[derive(Default, Serialize, Deserialize)]
struct Marker {
    rewrites: Vec<Entry>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    time: i64,
    redactions: Vec<Redaction>,
}

/// The text of the notes and the files of the deletions are taken out of the working tree. A path that is not a note
/// of the vault or a file below the media folder, `.trash/` or the addons folder (SEC-032), or that goes through a symbolic link, is skipped.
pub fn scrub_tree(vault: &Path, reds: &[Redaction]) -> io::Result<()> {
    let media = MediaFolder::load(vault);
    let addons = addons_of(vault);
    for r in reds {
        for p in r.note_paths() {
            let Some(rel) = note_path(p).filter(|rel| confined(vault, rel).is_some()) else { continue };
            scrub_note(vault, rel, r)?;
        }
        for f in &r.files {
            let Some(abs) = file_path(f, &media, &addons).and_then(|rel| confined(vault, &rel)) else { continue };
            if !std::fs::symlink_metadata(&abs).is_ok_and(|m| m.is_file()) {
                continue;
            }
            match std::fs::remove_file(&abs) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}

/// The note `rel` (and every conflict copy that a replace of it made) without the text of the deletion `r`. The blocks of the list go from the notes on disk too, the copies
/// included (they would come back into the history with the next commit); a block that is not in the list stays, wherever it is. The note is replaced only if it still
/// holds the bytes that were read (`vault::replace_file_bytes`, #1432): another program that saved it in between keeps its text, the note is read again and the new text
/// is redacted, at most `NOTE_TRIES` times in all; then it is an error (`adopt` stops before it commits or rebases anything, and the next sync takes the rewrite in
/// again: the marker is not applied yet). A third version that the replace kept as a conflict copy may hold the deleted text as well: it is scrubbed the same way. A note
/// that is gone is fine; one that is not UTF-8 is left as it is (its text cannot be read as a note); any other error is one.
fn scrub_note(vault: &Path, rel: PathBuf, r: &Redaction) -> io::Result<()> {
    let mut todo = vec![rel];
    while let Some(rel) = todo.pop() {
        if !scrub_once(vault, &rel, r, &mut todo)? {
            return Err(io::Error::other(format!("“{}” was changed by another program again and again while the deleted text was taken out; it may still be in it", rel.display())));
        }
    }
    Ok(())
}

/// The tries of [`scrub_note`] for one file: true when the file is settled, false when every try found it saved again. A conflict copy that a replace made goes to `todo`.
fn scrub_once(vault: &Path, rel: &Path, r: &Redaction, todo: &mut Vec<PathBuf>) -> io::Result<bool> {
    for _ in 0..crate::vault::NOTE_TRIES {
        let bytes = match crate::fsutil::read(vault.join(rel)) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
            Err(e) => return Err(e),
        };
        let Some(new) = String::from_utf8(bytes.clone()).ok().and_then(|text| redact_note(&text, r)) else { return Ok(true) };
        match crate::vault::replace_file_bytes(vault, rel, &bytes, new.as_bytes()) {
            Ok(crate::vault::BytesWrite::Written) => return Ok(true),
            Ok(crate::vault::BytesWrite::Changed { copy }) => todo.extend(copy),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
            Err(e) => return Err(e),
        }
    }
    Ok(false)
}

/// Did the remote's history really lose what the marker names (SEC-033)? Its branch must not be a plain continuation of
/// what this device saw before the fetch (a rewrite makes new commits), and no commit of it may still hold the notes'
/// text or the files of the redactions.
fn really_rewritten(repo: &Repo, reds: &[Redaction], before: Option<&str>, theirs: &str) -> Result<bool, String> {
    // SEC-033, unchanged: a plain continuation of what this device had is no rewrite, whatever its own commits hold. `before` is the tip this device last
    // finished taking in (the note of `git::taken_in`), so a try that failed after the fetch does not turn the new tip into a "continuation".
    if before.is_some_and(|b| repo.run(&os(&["merge-base", "--is-ancestor", b, theirs])).is_ok_and(|o| o.ok)) {
        return Ok(false);
    }
    let t = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    let s = scan(repo, &t, &[theirs.to_string()])?;
    Ok(!s.commits.iter().any(|c| c.bad(&s.fixed)))
}

/// A sync found the remote's `theirs`: if a device rewrote the history since this one last took it in (the marker
/// [`MARKER`] names a rewrite this device has not applied), take the rewrite in. The text is scrubbed from the files
/// first; if the histories diverged, the unsynced commits are rebased onto the rewritten branch (when that is not
/// possible, the history is only scrubbed and the sync's normal merge follows, #1378) and scrubbed; then the old objects are collected.
/// `before` is the remote's commit before the fetch; an ignored file of the device that the rewritten branch has too is
/// kept as a conflict copy first and listed in `adopted.kept` (SYNC-121); `adopted.stashes` counts the stashes that still hold
/// the deleted text (SYNC-125). True when a rewrite was taken in.
pub fn adopt(repo: &Repo, opts: &Options, tree: &TreeLock, before: Option<&str>, theirs: &str, adopted: &mut Adopted) -> Result<bool, String> {
    let marker = repo.run(&os(&["show", &format!("{theirs}:{MARKER}")]))?;
    if !marker.ok {
        return Ok(false);
    }
    let Ok(m) = serde_json::from_slice::<Marker>(&marker.stdout) else { return Ok(false) };
    let applied: Vec<String> = repo.run(&os(&["config", "--get-all", APPLIED]))?.text().lines().map(String::from).collect();
    let fresh: Vec<&Entry> = m.rewrites.iter().filter(|e| !applied.contains(&e.id)).collect();
    if fresh.is_empty() {
        return Ok(false);
    }
    let reds: Vec<Redaction> = fresh.iter().flat_map(|e| e.redactions.iter().cloned()).collect();
    // a marker is only believed when the remote's history really lost what it names (SEC-033)
    if !really_rewritten(repo, &reds, before, theirs)? {
        return Ok(false);
    }
    // SYNC-143: before a file is scrubbed, a commit made or a ref moved: two names that this disk takes as one stop the rewrite, nothing is changed
    super::same_name::refuse_adopt(&repo.git, &repo.vault, theirs)?;
    let _tree = tree.hold();
    let ident = repo.identity()?;
    scrub_tree(&repo.vault, &reds).map_err(|e| format!("could not take the deleted messages out of the files: {e}"))?;
    let head = repo.run(&os(&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]))?;
    let diverged = head.ok && !repo.run(&os(&["merge-base", "--is-ancestor", &head.text(), theirs]))?.ok;
    let mut rewritten = Rewritten { old_refs: vec![], commits: 0 };
    if diverged {
        // everything of this device is committed first (what is held back too), so a rebase has a clean tree
        let commit_all = |why: &str| -> Result<(), String> {
            super::settle_hidden_names(&repo.vault, &|rel| super::tracks_below(&repo.git, &repo.vault, rel))?;
            let mut add = os(&["add", "-A", "--", ".", ":(exclude).shale/undo", ":(exclude).shale/personal-data.json", ":(exclude).shale/personal-scan.json", ":(exclude).shale/media-hashes.json"]);
            add.extend(super::temp_excludes().into_iter().map(OsString::from));
            repo.ok(&add)?;
            if !repo.ok(&os(&["diff", "--cached", "--name-only", "-z"]))?.stdout.is_empty() {
                let mut c = ident.clone();
                c.extend(os(&["commit", "--quiet", "--no-verify", "-m", &opts.message(why, super::history::Reason::Sync)]));
                repo.ok(&c)?;
            }
            Ok(())
        };
        commit_all(&format!("Sync from {}: before taking in the rewritten history", opts.host))?;
        adopted.kept.extend(super::incoming::new_pairs(&super::incoming::keep_clashing(&repo.git, &repo.vault, &opts.stamp, theirs)?));
        let local_commits = match before {
            Some(b) if repo.run(&os(&["merge-base", "--is-ancestor", b, "HEAD"]))?.ok => repo.ok(&os(&["rev-list", "--count", &format!("{b}..HEAD")]))?.text().parse::<usize>().unwrap_or(0),
            _ => usize::MAX,
        };
        if local_commits == 0 {
            // SYNC-126: what another program wrote since the commit above is kept as a copy; the reset puts the commit's text over it
            adopted.kept.extend(super::incoming::keep_edited(&repo.git, &repo.vault, &opts.stamp)?);
            repo.ok(&os(&["reset", "--hard", "--quiet", theirs]))?;
        } else if let Some(b) = before.filter(|_| local_commits != usize::MAX) {
            let mut a = ident.clone();
            a.extend(os(&["rebase", "--quiet", "--onto", theirs, b]));
            // SYNC-124: a note of our own, so a rebase that is cut off is recognised and undone by the next sync (`recover_rebase`)
            let note = rebase_note(repo)?;
            write_json(&note, &RebaseNote { orig: repo.ok(&os(&["rev-parse", "HEAD"]))?.text(), onto: theirs.to_string() })?;
            if !repo.run(&a)?.ok {
                // the undo is checked: a rewrite never runs in the middle of a rebase
                let undo = repo.run(&os(&["rebase", "--abort"]))?;
                if !undo.ok {
                    return Err(format!("git could not undo a rebase of the sync ({}); the next sync tries again", undo.stderr));
                }
            }
            let _ = std::fs::remove_file(&note);
        }
        // #1378 (CHAT-449): with no common past (`before` is None) or commits that cannot be replayed, nothing is reset and
        // nothing is committed on top of the remote's branch (that recorded every file of the others as deleted): the
        // device's own history is only scrubbed of the text, here, so the merge that follows cannot bring it back, and
        // the normal merge of the sync (conflict copies, no lost side) takes the rest in.
        rewritten = rewrite(repo, &reds)?;
    }
    for e in &fresh {
        repo.ok(&os(&["config", "--add", APPLIED, &e.id]))?;
    }
    if diverged {
        collect(repo, &rewritten)?;
    }
    adopted.stashes = stashes_holding(repo, &reds)?;
    Ok(true)
}

/// The refs a rebase of `adopt` started from, in the git folder while it runs (SYNC-124).
#[derive(Serialize, Deserialize)]
struct RebaseNote {
    orig: String,
    onto: String,
}

fn rebase_note(repo: &Repo) -> Result<PathBuf, String> {
    Ok(repo.vault.join(repo.ok(&os(&["rev-parse", "--git-path", "shale-rebase.json"]))?.text()))
}

fn write_json(path: &Path, note: &RebaseNote) -> Result<(), String> {
    crate::fsutil::write_atomic(path, &serde_json::to_vec(note).map_err(|e| e.to_string())?).map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// A rebase of `adopt` that was cut off (the program ended in the middle of it) is undone: what the person may have written since is kept first
/// (`incoming::save_edits`: copies on disk, text with markers in the git folder, all checked), then the tree goes back to the commit the rebase
/// started from and the rebase is aborted (both checked). Without a rebase in progress the note is simply stale. The tree lock is taken here.
pub fn recover_rebase(repo: &Repo, stamp: &str, tree: &TreeLock) -> Result<super::incoming::Saved, String> {
    let path = rebase_note(repo)?;
    let Ok(bytes) = crate::fsutil::read(&path) else { return Ok(Default::default()) };
    let Ok(note) = serde_json::from_slice::<RebaseNote>(&bytes) else {
        let _ = std::fs::remove_file(&path);
        return Ok(Default::default());
    };
    // a rebase that is going on is ours only when its `onto` and `orig-head` are those of our note; else it is the person's, and is left alone
    let mut going = false;
    let mut ours = false;
    for d in ["rebase-merge", "rebase-apply"] {
        let dir = repo.vault.join(repo.ok(&os(&["rev-parse", "--git-path", d]))?.text());
        if !dir.exists() {
            continue;
        }
        going = true;
        let read = |f: &str| crate::fsutil::read_to_string(dir.join(f)).map(|t| t.trim().to_string()).unwrap_or_default();
        ours |= read("onto") == note.onto && read("orig-head") == note.orig;
    }
    if !going || !ours {
        let _ = std::fs::remove_file(&path);
        return Ok(Default::default());
    }
    let _tree = tree.hold();
    let saved = super::incoming::save_edits(&repo.git, &repo.vault, stamp, &[note.orig.as_str(), note.onto.as_str()], None)?;
    let reset = repo.run(&os(&["reset", "--hard", "--quiet", &note.orig]))?;
    if !reset.ok {
        return Err(format!("a rebase of the sync was cut off and git could not reset the files: {}; your texts are kept as copies", reset.stderr));
    }
    let undo = repo.run(&os(&["rebase", "--abort"]))?;
    if !undo.ok {
        return Err(format!("a rebase of the sync was cut off and git could not undo it: {}; run `git rebase --abort` in the vault folder", undo.stderr));
    }
    let _ = std::fs::remove_file(&path);
    Ok(saved)
}

/// What taking in a rewrite left to tell the sync.
#[derive(Debug, Default)]
pub struct Adopted {
    /// (file, copy) of the ignored files of this device that the rewritten branch would have replaced (SYNC-121).
    pub kept: Vec<(PathBuf, PathBuf)>,
    /// Stashes that still hold the deleted text (SYNC-125).
    pub stashes: usize,
}
