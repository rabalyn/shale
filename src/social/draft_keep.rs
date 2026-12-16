//! The post that is being written is kept on this computer (SOC-085, #1459), so a crash, a kill or a normal end of Shale does not lose it.
//!
//! One folder in the data folder (`<data folder>/shale/post-draft/`, never in a vault, never synced, readable by the user only) holds `draft.json`,
//! and `media/` for pictures that were pasted (they exist only as a temporary file). The file is written atomically, 1.5 s after the last change and
//! at the latest 5 s after the first change that is not saved ([`Retry`], #1452), when a send begins (marked "may be out already", so a crash
//! between the start of a send and the answer never leads to a second post without a warning), and as a step of the end of the program.
//! It goes when the post is out, when the box is closed on purpose, or with Discard. At the next start nothing opens: a notice offers "Continue
//! writing" and "Discard" (`draft_keep_ui.rs`), and the file stays until one is chosen.
//!
//! What is read back is untrusted input: at most [`MAX_FILE`] bytes, a strict parse (unknown fields are ignored, a field of the wrong type is a
//! damaged file), a damaged file is kept aside under a `.broken-` name and told, a file of a newer Shale is used as far as it is understood and
//! never overwritten. No token or password is in it: the account is named by its id, server and handle.
//!
//! Only the Shale that holds the lock of the single instance keeps a post (`instance::is_owner`); a script or picture run keeps nothing.

use super::actions::{InstanceInfo, Visibility};
use super::compose::{Compose, Stage};
use super::poll::ComposePoll;
use super::schedule::ScheduleInput;
use super::state::SocialState;
use super::{Network, Post, SocialAccountEntry};
use crate::scheduler::Retry;
use crate::vault_state::Versioned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long after the last change the post is written.
pub const REST: Duration = Duration::from_millis(1500);
/// The longest a change waits to be written, however steadily the person types.
pub const LIMIT: Duration = Duration::from_secs(5);
/// The most bytes of the file that is read or written.
pub const MAX_FILE: u64 = 1 << 20;
/// The biggest pasted picture that is kept beside the file, and all of them together.
pub const MAX_MEDIA: u64 = 8 << 20;
pub const MAX_MEDIA_TOTAL: u64 = 24 << 20;
/// What a file of the folder is called.
const FILE: &str = "draft.json";
const MEDIA: &str = "media";
/// What a restored post takes from an untrusted file at most.
const MAX_PICTURES: usize = 8;
const MAX_OPTIONS: usize = 16;
const MAX_ALT: usize = 1500;
const MAX_OPTION: usize = 500;

/// Where the post is kept on this computer.
pub fn default_dir() -> Option<PathBuf> {
    crate::userdirs::data_dir().map(|d| d.join("shale").join("post-draft"))
}

/// Does this run keep a post: a real start (not a script or picture run) that holds the lock of the single instance.
pub fn should_keep(persist: bool, owner: bool) -> bool {
    persist && owner
}

/// A picture or video of the post: where it is and its description; a pasted picture is a temporary file that Shale made, kept beside the file.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SavedMedia {
    pub path: String,
    pub alt: String,
    pub pasted: bool,
    /// the name of the copy in `media/` (set when the file is written)
    pub kept: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SavedPoll {
    pub options: Vec<String>,
    pub expires_in: u32,
    pub multiple: bool,
    pub hide_totals: bool,
}

/// What the file holds: what the box holds, and which account it was for.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Saved {
    pub version: u64,
    /// "mastodon" / "bluesky"
    pub network: String,
    pub account: String,
    pub server: String,
    pub handle: String,
    pub feed: String,
    /// "new", "reply" or "quote" (the box has no edit)
    pub kind: String,
    pub reply: Option<Post>,
    pub quote: Option<Post>,
    pub text: String,
    pub cw_on: bool,
    pub cw: String,
    /// the word of the API; an unknown word is restored as the most private
    pub visibility: String,
    pub language: String,
    pub poll: Option<SavedPoll>,
    /// the date and the time as typed (local time)
    pub schedule: Option<(String, String)>,
    pub pictures: Vec<SavedMedia>,
    pub video: Option<SavedMedia>,
    /// a send began and its answer is not known: the post may be out already
    pub maybe_out: bool,
    /// the key of the draft that was sent last and what it was: the same draft sent again is not posted twice (SOC-057)
    pub attempt: Option<(String, String)>,
    /// unix seconds the file was written (not part of the comparison of two looks at the box)
    pub saved_at: i64,
}

impl Versioned for Saved {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "kept post";
    fn step(_json: &mut Map<String, Value>, from: u64) {
        match from {
            // 0 → 1: the first format
            0 => {}
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

/// A post of the box as the file keeps it: what the box needs to name it and to answer it, not its pictures or its poll.
fn slim(p: &Post) -> Post {
    Post { media: vec![], link_card: None, quote: None, reposted_by: None, mine: Default::default(), poll: None, notice: None, ..p.clone() }
}

fn media_of(path: &Path, alt: &str, c: &Compose) -> SavedMedia {
    SavedMedia { path: path.to_string_lossy().into_owned(), alt: alt.to_string(), pasted: c.pasted.iter().any(|p| p == path), kept: None }
}

/// Is something written that is worth keeping: more than the mention a reply starts with.
pub fn worth(c: &Compose) -> bool {
    let bare_mention = c.reply.as_ref().is_some_and(|r| c.text.trim() == format!("@{}", r.author.handle)) && c.pictures.is_empty() && c.video.is_none() && c.cw.trim().is_empty() && c.poll.is_none();
    c.has_content() && !bare_mention
}

impl Saved {
    /// The box as the file keeps it. `accounts` names the account's server and handle (none: the account is gone from the settings).
    pub fn of(c: &Compose, accounts: &[SocialAccountEntry]) -> Saved {
        let who = accounts.iter().find(|e| e.account.id == c.account).map(|e| &e.account);
        Saved {
            version: <Saved as Versioned>::CURRENT,
            network: who.map(|a| a.network.key().to_string()).unwrap_or_default(),
            account: c.account.clone(),
            server: who.map(|a| a.server.clone()).unwrap_or_default(),
            handle: who.map(|a| a.handle.clone()).unwrap_or_default(),
            feed: c.feed.clone(),
            kind: (if c.reply.is_some() {
                "reply"
            } else if c.quote.is_some() {
                "quote"
            } else {
                "new"
            })
            .to_string(),
            reply: c.reply.as_deref().map(slim),
            quote: c.quote.as_deref().map(slim),
            text: c.text.clone(),
            cw_on: c.cw_on,
            cw: c.cw.clone(),
            visibility: c.visibility.key().to_string(),
            language: c.language.clone(),
            poll: c.poll.as_ref().map(|p| SavedPoll { options: p.options.clone(), expires_in: p.expires_in, multiple: p.multiple, hide_totals: p.hide_totals }),
            schedule: c.schedule.as_ref().map(|s| (s.date.clone(), s.time.clone())),
            pictures: c.pictures.iter().map(|p| media_of(&p.path, &p.alt, c)).collect(),
            video: c.video.as_ref().map(|v| media_of(&v.path, &v.alt, c)),
            maybe_out: c.maybe_out || c.stage == Stage::Sending,
            attempt: c.attempt.clone(),
            saved_at: 0,
        }
    }

    /// The text for the clipboard and for the recovery folder: the content warning, the text and the options of a poll.
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        if self.cw_on && !self.cw.trim().is_empty() {
            out.push_str(&format!("Content warning: {}\n\n", self.cw.trim()));
        }
        out.push_str(&self.text);
        if let Some(p) = &self.poll {
            out.push_str(&format!("\n\nPoll: {}", p.options.join(" | ")));
        }
        out
    }
}

/// The text of the box for the recovery folder when the file could not be written at the end.
pub fn rescue_text(c: &Compose) -> String {
    Saved::of(c, &[]).plain_text()
}

/// Is the account of the file the one of the settings: the same id, network, server and handle. A changed account never gets the post by itself.
fn same_account(s: &Saved, e: &SocialAccountEntry) -> bool {
    s.account == e.account.id && s.network == e.account.network.key() && s.server == e.account.server && s.handle == e.account.handle
}

/// How private a visibility is (0 is the most public).
fn rank(v: Visibility) -> u8 {
    match v {
        Visibility::Public => 0,
        Visibility::Unlisted => 1,
        Visibility::Private => 2,
        Visibility::Direct => 3,
    }
}

/// Who may see the restored post: what the file says, never more public than it, and never more public than the post it answers. A word that is
/// not known, or none, is the most private. The second value says that the word was not known.
pub fn restored_visibility(s: &Saved) -> (Visibility, bool) {
    let known = Visibility::from_key(&s.visibility);
    let own = known.unwrap_or(Visibility::Direct);
    let parent = s.reply.as_ref().and_then(|p| p.visibility.as_deref()).and_then(Visibility::from_key);
    (parent.filter(|p| rank(*p) > rank(own)).unwrap_or(own), known.is_none())
}

/// A post that an earlier run kept and the person has not answered yet.
#[derive(Clone, Debug)]
pub struct Kept {
    pub saved: Saved,
}

/// What can be done with a kept post now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// its account is here and is the same: it can be put into a box
    Ready,
    /// it cannot be put into a box (the reason), but its text can be copied
    TextOnly(String),
}

impl Kept {
    pub fn status(&self, accounts: &[SocialAccountEntry]) -> Status {
        match accounts.iter().find(|e| e.account.id == self.saved.account) {
            None => Status::TextOnly("Its account is not in Shale any more, so it cannot be put into a box.".into()),
            Some(e) if !same_account(&self.saved, e) => Status::TextOnly("Its account has changed since (another server or name), so it is not put into a box by itself.".into()),
            Some(_) => Status::Ready,
        }
    }

    /// The box this becomes when the person continues: the fields of the file, in the tab `tab`. Whatever could not be brought back is said in
    /// the box's message. The box is never in the question or sending stage, and nothing is sent.
    pub fn restore(&self, e: &SocialAccountEntry, info: &InstanceInfo, tab: u64, dir: &Path, now: i64) -> Compose {
        let s = &self.saved;
        let mut c = Compose::new(tab, &e.account.id, &s.feed);
        let mut notes: Vec<String> = vec![];
        c.text = s.text.clone();
        c.cw_on = s.cw_on;
        c.cw = s.cw.clone();
        c.language = if super::language::is_code(&s.language) { s.language.clone() } else { String::new() };
        c.maybe_out = s.maybe_out;
        c.attempt = s.attempt.clone();
        let (visibility, unknown) = restored_visibility(s);
        c.visibility = if e.account.network == Network::Mastodon { visibility } else { Visibility::Public };
        if unknown && e.account.network == Network::Mastodon {
            notes.push("Who may see the post was not kept: it is set to the most private.".into());
        }
        match s.kind.as_str() {
            "reply" if s.reply.is_some() => c.reply = s.reply.clone().map(Box::new),
            "quote" if s.quote.is_some() => c.quote = s.quote.clone().map(Box::new),
            "reply" | "quote" => notes.push("The post it answered was not kept: this is a new post now.".into()),
            _ => {}
        }
        self.restore_media(&mut c, info, dir, &mut notes);
        if c.pictures.is_empty() && c.video.is_none() && e.account.network == Network::Mastodon {
            c.poll = s.poll.as_ref().map(|p| poll_of(p, info));
        }
        if e.account.network == Network::Mastodon {
            c.schedule = s.schedule.as_ref().map(|(date, time)| ScheduleInput { date: date.chars().take(32).collect(), time: time.chars().take(32).collect() });
            if c.schedule.as_ref().is_some_and(|s| s.parse(now).is_err()) {
                notes.push("The time you set to send this post is not usable now (it has passed or is too close). Choose a new time, or press “Send now instead”.".into());
            }
        }
        c.error = (!notes.is_empty()).then(|| notes.join(" "));
        c
    }

    /// The pictures and the video again, through the checks of adding a file (a missing or changed file is refused and named).
    fn restore_media(&self, c: &mut Compose, info: &InstanceInfo, dir: &Path, notes: &mut Vec<String>) {
        let s = &self.saved;
        for m in s.pictures.iter().take(MAX_PICTURES).chain(s.video.iter()) {
            let Some(path) = media_path(m, dir) else {
                notes.push(if m.pasted { "A pasted picture was not kept (it was too big or could not be copied).".into() } else { "A picture or video of the post has no usable path.".into() });
                continue;
            };
            if let Err(why) = c.attach_files(std::slice::from_ref(&path), info) {
                notes.push(why);
                continue;
            }
            let alt: String = m.alt.chars().take(MAX_ALT).collect();
            if let Some(p) = c.pictures.iter_mut().find(|p| p.path == path) {
                p.alt = alt;
            } else if let Some(v) = c.video.as_mut().filter(|v| v.path == path) {
                v.alt = alt;
            }
            if m.pasted {
                c.pasted.push(path);
            }
        }
    }

    /// One line that says what the kept post is: its kind, its account and its beginning.
    pub fn describe(&self) -> String {
        let s = &self.saved;
        let kind = match (s.kind.as_str(), &s.reply, &s.quote) {
            ("reply", Some(r), _) => format!("Reply to @{}", r.author.handle),
            ("quote", _, Some(q)) => format!("Quote of @{}", q.author.handle),
            _ => "New post".to_string(),
        };
        let network = if s.network == Network::Bluesky.key() { Network::Bluesky.label() } else { Network::Mastodon.label() };
        let text = crate::ui_text::short(s.text.trim(), 80);
        format!("{kind} as @{} on {network}: {}", s.handle, if text.is_empty() { "(no text)".to_string() } else { format!("“{text}”") })
    }
}

fn poll_of(p: &SavedPoll, info: &InstanceInfo) -> ComposePoll {
    let mut options: Vec<String> = p.options.iter().take(MAX_OPTIONS).map(|o| o.chars().take(MAX_OPTION).collect()).collect();
    while options.len() < 2 {
        options.push(String::new());
    }
    let mut poll = ComposePoll { options, expires_in: p.expires_in, multiple: p.multiple, hide_totals: p.hide_totals };
    poll.fit(&info.poll);
    poll
}

/// The file a picture or video comes back from: its copy in `media/` (a plain file name only) or its own absolute path.
fn media_path(m: &SavedMedia, dir: &Path) -> Option<PathBuf> {
    if m.pasted {
        let name = m.kept.as_deref()?;
        let plain = Path::new(name).file_name().is_some_and(|n| n == std::ffi::OsStr::new(name));
        return plain.then(|| dir.join(MEDIA).join(name));
    }
    Some(PathBuf::from(&m.path)).filter(|p| p.is_absolute())
}

/// Keeps the file: when it is due, what it holds, and what failed.
pub struct Keeper {
    dir: Option<PathBuf>,
    /// false for a file of a newer Shale (it is never overwritten) and one that could not be read
    writable: bool,
    /// the box as it was last looked at
    current: Option<Saved>,
    /// what the file holds, as far as this run knows
    on_disk: Option<Saved>,
    last_edit: Instant,
    dirty: bool,
    retry: Retry,
    /// the failure of the write was told; a write that works makes it new again
    told: bool,
    #[cfg(test)]
    pub(crate) writes: u32,
    #[cfg(test)]
    pub(crate) tries: u32,
}

impl Keeper {
    /// Keeps nothing (a script or picture run, a second instance, a test).
    pub fn off() -> Keeper {
        Keeper {
            dir: None,
            writable: true,
            current: None,
            on_disk: None,
            last_edit: crate::scheduler::now(),
            dirty: false,
            retry: Retry::default(),
            told: false,
            #[cfg(test)]
            writes: 0,
            #[cfg(test)]
            tries: 0,
        }
    }

    /// Keeps the post in the folder `dir`.
    pub fn at(dir: PathBuf) -> Keeper {
        Keeper { dir: Some(dir), ..Keeper::off() }
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Read what an earlier run kept: the post, and what the person is to be told about the file.
    pub fn load(&mut self) -> (Option<Saved>, Option<String>) {
        let Some(dir) = self.dir.clone() else { return (None, None) };
        let path = dir.join(FILE);
        let (saved, problem) = match read_bounded(&path) {
            Ok(None) => (None, None),
            Ok(Some(bytes)) => match crate::vault_state::parse::<Saved>(&bytes) {
                Ok((s, _)) if s.account.is_empty() => (None, Some(aside(&path, "it holds no post"))),
                Ok((s, false)) => (Some(s), None),
                Ok((s, true)) => {
                    self.writable = false;
                    (Some(s), Some("The kept post was written by a newer Shale. It is used as far as this version understands it, and not changed.".to_string()))
                }
                Err(why) => (None, Some(aside(&path, &format!("it could not be read: {why}")))),
            },
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => (None, Some(aside(&path, "it is too big"))),
            Err(e) => {
                self.writable = false;
                (None, Some(format!("The kept post could not be read ({e}); the file is left alone.")))
            }
        };
        self.on_disk = saved.clone();
        (saved, problem)
    }

    /// The box has been looked at: is it different from the last look and from the file.
    fn track(&mut self, snap: Saved, now: Instant) {
        if self.current.as_ref() != Some(&snap) {
            self.current = Some(snap);
            self.last_edit = now;
        }
        self.dirty = self.current != self.on_disk;
        self.retry.look(self.dirty, self.last_edit);
    }

    /// Every pass of the window: write the box when it is due. A message when the write failed, once until one works.
    pub fn tick(&mut self, c: Option<&Compose>, accounts: &[SocialAccountEntry], now: Instant) -> Option<String> {
        let c = c.filter(|_| self.dir.is_some())?;
        if !worth(c) {
            return if self.on_disk.is_some() || self.current.is_some() { self.forget() } else { None };
        }
        self.track(Saved::of(c, accounts), now);
        if !self.dirty || !self.writable || now < self.retry.due(self.last_edit, REST, LIMIT) {
            return None;
        }
        self.write_told(now)
    }

    /// When the next write is due (the window wakes then), if one waits.
    pub fn due(&self) -> Option<Instant> {
        (self.dir.is_some() && self.dirty && self.writable).then(|| self.retry.due(self.last_edit, REST, LIMIT))
    }

    /// Write the box now, whatever the time: a send begins. A message when it failed and was not told yet.
    pub fn save_now(&mut self, c: &Compose, accounts: &[SocialAccountEntry], now: Instant) -> Option<String> {
        if self.dir.is_none() || !self.writable || !worth(c) {
            return None;
        }
        self.track(Saved::of(c, accounts), now);
        if self.dirty {
            self.write_told(now)
        } else {
            None
        }
    }

    /// The end of the program: what is not written yet is written now, and a failure is the answer (the window rescues the text).
    pub fn flush(&mut self, c: Option<&Compose>, accounts: &[SocialAccountEntry], now: Instant) -> Result<(), String> {
        let Some(c) = c.filter(|c| self.dir.is_some() && self.writable && worth(c)) else { return Ok(()) };
        self.track(Saved::of(c, accounts), now);
        if self.dirty {
            self.write()
        } else {
            Ok(())
        }
    }

    fn write_told(&mut self, now: Instant) -> Option<String> {
        match self.write() {
            Ok(()) => None,
            Err(e) => {
                self.retry.failed(self.last_edit, now);
                (!std::mem::replace(&mut self.told, true)).then(|| format!("The post you are writing could not be kept on this computer ({e}). Shale tries again."))
            }
        }
    }

    fn write(&mut self) -> Result<(), String> {
        let (Some(dir), Some(snap)) = (self.dir.clone(), self.current.clone()) else { return Ok(()) };
        #[cfg(test)]
        {
            self.tries += 1;
        }
        store(&dir, &snap)?;
        #[cfg(test)]
        {
            self.writes += 1;
        }
        self.on_disk = Some(snap);
        self.dirty = false;
        self.told = false;
        self.retry.clear();
        Ok(())
    }

    /// The post is out or the box was closed on purpose: the file goes (a file of a newer Shale stays, it was never ours). A message when it could not be removed.
    pub fn forget(&mut self) -> Option<String> {
        self.current = None;
        self.on_disk = None;
        self.dirty = false;
        self.told = false;
        self.retry.clear();
        let dir = self.dir.as_ref().filter(|_| self.writable)?;
        remove(dir)
    }

    /// The person chose Discard: the file goes, also one of a newer Shale.
    pub fn discard(&mut self) -> Option<String> {
        self.writable = true;
        self.forget()
    }
}

/// Read a file of at most [`MAX_FILE`] bytes: none when it is not there, an `InvalidData` error when it is bigger.
fn read_bounded(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let file = match crate::fsutil::open_read(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut bytes = vec![];
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "too big"));
    }
    Ok(Some(bytes))
}

/// Keep a damaged file beside itself and say so.
fn aside(path: &Path, why: &str) -> String {
    match crate::fsutil::set_aside(path) {
        Ok(kept) => format!("The post that was kept could not be used ({why}). The file was kept as {}.", kept.display()),
        Err(e) => format!("The post that was kept could not be used ({why}) and the file could not be set aside ({e})."),
    }
}

/// Write the file atomically, readable by the user only, with the pasted pictures beside it.
fn store(dir: &Path, snap: &Saved) -> Result<(), String> {
    crate::fsutil::ensure_private_dir(dir).map_err(|e| e.to_string())?;
    let mut out = snap.clone();
    out.saved_at = crate::time::now();
    keep_media(dir, &mut out);
    let bytes = crate::vault_state::to_bytes(&out);
    if bytes.len() as u64 > MAX_FILE {
        return Err("it is too long to keep".into());
    }
    crate::fsutil::write_atomic_private(&dir.join(FILE), &bytes).map_err(|e| e.to_string())?;
    prune_media(dir, &out);
    Ok(())
}

/// Copy the pasted pictures that are not beside the file yet. A picture that is too big, or that cannot be copied, is not kept (the restored box says so).
fn keep_media(dir: &Path, out: &mut Saved) {
    let media = dir.join(MEDIA);
    let mut total = 0u64;
    for m in out.pictures.iter_mut().filter(|m| m.pasted) {
        let path = PathBuf::from(&m.path);
        m.kept = if path.parent() == Some(media.as_path()) { path.file_name().map(|n| n.to_string_lossy().into_owned()) } else { copy_pasted(&media, &path, &mut total) };
    }
}

fn copy_pasted(media: &Path, path: &Path, total: &mut u64) -> Option<String> {
    let bytes = crate::fsutil::read_small(path, MAX_MEDIA as usize)?;
    if *total + bytes.len() as u64 > MAX_MEDIA_TOTAL {
        return None;
    }
    let name = format!("{}.png", &crate::digest::sha256_hex(&bytes)[..32]);
    let target = media.join(&name);
    if !target.exists() {
        crate::fsutil::ensure_private_dir(media).ok()?;
        crate::fsutil::write_atomic_private(&target, &bytes).ok()?;
    }
    *total += bytes.len() as u64;
    Some(name)
}

/// Remove the copies that the file just written does not name any more.
fn prune_media(dir: &Path, out: &Saved) {
    let keep: Vec<&str> = out.pictures.iter().filter_map(|m| m.kept.as_deref()).collect();
    let Ok(rd) = std::fs::read_dir(dir.join(MEDIA)) else { return };
    for e in rd.flatten() {
        if !keep.iter().any(|k| e.file_name() == std::ffi::OsStr::new(k)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn remove(dir: &Path) -> Option<String> {
    let failed = match std::fs::remove_file(dir.join(FILE)) {
        Ok(()) => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(e.to_string()),
    };
    let _ = std::fs::remove_dir_all(dir.join(MEDIA));
    failed.map(|e| format!("The kept copy of the post could not be removed ({e}). It is offered again at the next start."))
}

impl SocialState {
    /// Start keeping the post in `dir` (a real start that holds the lock of the single instance): read what an earlier run kept. It waits for the person's answer.
    pub fn start_keeping(&mut self, dir: PathBuf) {
        self.keep = Keeper::at(dir);
        let (saved, problem) = self.keep.load();
        self.kept = saved.map(|saved| Kept { saved });
        self.messages.extend(problem);
    }

    /// Every pass of the window: write the box when it is due. A kept post that waits for its answer is not touched.
    pub fn keep_tick(&mut self, accounts: &[SocialAccountEntry], now: Instant) {
        if self.kept.is_none() {
            let told = self.keep.tick(self.compose.as_ref(), accounts, now);
            self.messages.extend(told);
        }
    }

    pub fn keep_due(&self) -> Option<Instant> {
        self.keep.due().filter(|_| self.kept.is_none())
    }

    /// The end of the program (it takes no lock and starts no program).
    pub fn keep_flush(&mut self, accounts: &[SocialAccountEntry]) -> Result<(), String> {
        if self.kept.is_some() {
            return Ok(());
        }
        self.keep.flush(self.compose.as_ref(), accounts, crate::scheduler::now())
    }

    /// The post is out or the box was closed on purpose.
    pub fn keep_forget(&mut self) {
        let told = self.keep.forget();
        self.messages.extend(told);
    }

    /// "Continue writing": the kept post becomes the box of the tab `tab`. Only for an account that is the same; nothing is sent.
    pub fn continue_kept(&mut self, ctx: &eframe::egui::Context, e: &SocialAccountEntry, tab: u64) {
        let Some(kept) = self.kept.take_if(|k| same_account(&k.saved, e)) else { return };
        self.ensure_info(ctx, e);
        let info = self.info_for(&e.account);
        let dir = self.keep.dir().map(Path::to_path_buf).unwrap_or_default();
        self.compose = Some(kept.restore(e, &info, tab, &dir, crate::time::now()));
    }

    /// "Discard": the kept post goes.
    pub fn discard_kept(&mut self) {
        self.kept = None;
        let told = self.keep.discard();
        self.messages.extend(told);
    }
}
