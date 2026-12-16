//! The post that is being written is kept on this computer (SOC-085, #1459), so a crash, a kill or a normal end of Shale does not lose it.
//!
//! One folder in the data folder (`<data folder>/shale/post-draft/`, never in a vault, never synced, readable by the user only) holds `draft.json`,
//! and `media/` for pictures that were pasted (they exist only as a temporary file). The file is written atomically, 1.5 s after the last change and
//! at the latest 5 s after the first change that is not saved ([`Retry`], #1452), when a send begins (marked "may be out already", so a crash
//! between the start of a send and the answer never leads to a second post without a warning), and as a step of the end of the program.
//! It goes when the post is out, when the box is closed on purpose, or with Discard. At the next start nothing opens: a notice offers "Continue
//! writing" and "Discard" (`draft_keep_ui.rs`), and the file stays until one is chosen.
//!
//! A box that loses its account or its tab while Shale runs is parked as a kept post of this run (`draft_park.rs`, #1511, #1525); unlike a post of an earlier run
//! it may hold changes that are not written yet, so the keeper writes it at once, tries again when a write fails and writes it at the end of the program.
//!
//! What is read back is untrusted input: at most [`MAX_FILE`] bytes, a strict parse (unknown fields are ignored, a field of the wrong type is a
//! damaged file), a damaged file is kept aside under a `.broken-` name and told, a file of a newer Shale is used as far as it is understood and
//! never overwritten. No token or password is in it: the account is named by its id, server and handle.
//!
//! Only the Shale that holds the lock of the single instance keeps a post (`instance::is_owner`); a script or picture run keeps nothing.

use super::actions::{InstanceInfo, Visibility};
use super::compose::{video_alt_limit, Compose, Identity, Stage, ALT_CHARS};
use super::poll::ComposePoll;
use super::schedule::ScheduleInput;
use super::state::SocialState;
use super::{Network, Post, PostRef, SocialAccountEntry};
use crate::scheduler::Retry;
use crate::vault_state::Versioned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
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
    /// the post that is answered or quoted: a reference only, never its text (it can be someone's followers-only or direct post)
    pub reply: Option<SavedRef>,
    pub quote: Option<SavedRef>,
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

/// The post that is answered or quoted, as the file keeps it: what is needed to find it again and to send the answer, nothing of its content (no text, no
/// content warning, no author, no pictures). It is a type of its own, so a later field of `Post` can never get into the file.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SavedRef {
    /// Mastodon status id / Bluesky at-uri
    pub id: String,
    /// Bluesky content id
    pub cid: String,
    /// the web address (a quote that the server cannot make carries it in the text)
    pub url: String,
    /// the word of the API ("private" …): the answer is never more public than it
    pub visibility: String,
    /// Bluesky: the root of the conversation
    pub root_uri: String,
    pub root_cid: String,
}

impl SavedRef {
    fn of(p: &Post) -> SavedRef {
        let (root_uri, root_cid) = p.reply_root.as_ref().map(|r| (r.uri.clone(), r.cid.clone())).unwrap_or_default();
        SavedRef { id: p.id.clone(), cid: p.cid.clone(), url: p.url.clone(), visibility: p.visibility.clone().unwrap_or_default(), root_uri, root_cid }
    }

    /// A post that holds only the reference (the box shows it as not loaded; `Compose::unloaded`).
    pub(crate) fn stub(&self, network: Network) -> Post {
        Post {
            network,
            id: self.id.clone(),
            cid: self.cid.clone(),
            url: self.url.clone(),
            author: Default::default(),
            created_at: 0,
            text_markdown: String::new(),
            content_warning: None,
            media: vec![],
            quote: None,
            link_card: None,
            reply_to: None,
            reposted_by: None,
            reply_count: 0,
            boost_count: 0,
            like_count: 0,
            mine: Default::default(),
            reply_root: (!self.root_uri.is_empty()).then(|| PostRef { uri: self.root_uri.clone(), cid: self.root_cid.clone() }),
            visibility: (!self.visibility.is_empty()).then(|| self.visibility.clone()),
            poll: None,
            notice: None,
        }
    }
}

fn media_of(path: &Path, alt: &str, c: &Compose) -> SavedMedia {
    SavedMedia { path: path.to_string_lossy().into_owned(), alt: alt.to_string(), pasted: c.pasted.iter().any(|p| p == path), kept: None }
}

/// Is something written that is worth keeping: more than the mention a reply starts with.
pub fn worth(c: &Compose) -> bool {
    let bare_mention = c.reply.as_ref().is_some_and(|r| !r.author.handle.is_empty() && c.text.trim() == format!("@{}", r.author.handle)) && c.pictures.is_empty() && c.video.is_none() && c.cw.trim().is_empty() && c.poll.is_none();
    c.has_content() && !bare_mention
}

impl Saved {
    /// The box as the file keeps it. `accounts` names the account's network, server and handle; when the account is not in the settings (any more) the box's own
    /// identity from when it was opened or restored is used, so the file never loses it (#1511): a post that waits for its account can be continued when it is back.
    pub fn of(c: &Compose, accounts: &[SocialAccountEntry]) -> Saved {
        let who = accounts.iter().find(|e| e.account.id == c.account).map(|e| Identity::of(&e.account)).unwrap_or_else(|| c.identity.clone());
        Saved {
            version: <Saved as Versioned>::CURRENT,
            network: who.network,
            account: c.account.clone(),
            server: who.server,
            handle: who.handle,
            feed: c.feed.clone(),
            kind: (if c.reply.is_some() {
                "reply"
            } else if c.quote.is_some() {
                "quote"
            } else {
                "new"
            })
            .to_string(),
            reply: c.reply.as_deref().map(SavedRef::of),
            quote: c.quote.as_deref().map(SavedRef::of),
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

    /// The text for the clipboard and for the recovery folder: the content warning, the text, the options of a poll and the descriptions of pictures and video.
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        if self.cw_on && !self.cw.trim().is_empty() {
            out.push_str(&format!("Content warning: {}\n\n", self.cw.trim()));
        }
        out.push_str(&self.text);
        if let Some(p) = &self.poll {
            out.push_str(&format!("\n\nPoll: {}", p.options.join(" | ")));
        }
        for m in self.pictures.iter().chain(self.video.iter()).filter(|m| !m.alt.trim().is_empty()) {
            let name = Path::new(&m.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            out.push_str(&format!("\n\nDescription of {name}: {}", m.alt.trim()));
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
    let parent = s.reply.as_ref().and_then(|p| Visibility::from_key(&p.visibility));
    (parent.filter(|p| rank(*p) > rank(own)).unwrap_or(own), known.is_none())
}

/// Why a box was parked (#1511).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// its account is not in the settings any more, or is another network or server now
    Account,
    /// its Feeds tab was closed
    Tab,
}

/// A box that was taken out of its place while the run goes on, and waits as a kept post: the live box stays here, so Continue brings back exactly what was there
/// (pasted temporary files, the loaded answered post, "may be out already", the key of the draft), also in a run that keeps nothing on disk.
#[derive(Clone, Debug)]
pub struct Parked {
    pub why: Why,
    pub live: Box<Compose>,
}

/// A post that waits for its answer: one that an earlier run kept, or a box of this run that lost its place (`parked`, #1511).
#[derive(Clone, Debug)]
pub struct Kept {
    pub saved: Saved,
    /// why it cannot be put into a box although its account is the same (a file of a newer Shale that could not be set aside)
    pub blocked: Option<String>,
    /// set for a box of this run that was parked; none for a post that came from the file of an earlier run (that file is not touched while it waits)
    pub parked: Option<Parked>,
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
    /// A post that an earlier run kept.
    pub fn from_file(saved: Saved) -> Kept {
        Kept { saved, blocked: None, parked: None }
    }

    pub fn status(&self, accounts: &[SocialAccountEntry]) -> Status {
        if let Some(why) = &self.blocked {
            return Status::TextOnly(why.clone());
        }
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
        c.posts_as(&e.account);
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
        // the post that is answered comes back as a reference; it is loaded after the box is open (nothing is asked from the network at the start). A reference that is
        // missing or damaged stays an answer that cannot be sent: only the person turns it into a new post (`Compose::make_new_post`)
        let network = e.account.network;
        match s.kind.as_str() {
            "reply" => c.reply = Some(Box::new(s.reply.clone().unwrap_or_default().stub(network))),
            "quote" => c.quote = Some(Box::new(s.quote.clone().unwrap_or_default().stub(network))),
            _ => {}
        }
        c.unloaded = c.reply.is_some() || c.quote.is_some();
        self.restore_media(&mut c, info, e.account.network, dir, &mut notes);
        // the server's limits are not known yet (they are asked for as the box opens): everything typed comes back, and Send refuses what the server will not take
        if c.pictures.is_empty() && c.video.is_none() && e.account.network == Network::Mastodon {
            c.poll = s.poll.as_ref().map(poll_of);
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
    fn restore_media(&self, c: &mut Compose, info: &InstanceInfo, network: Network, dir: &Path, notes: &mut Vec<String>) {
        let s = &self.saved;
        // the limits of the server are checked at Send, not here (they are not known yet): a video that this server allows must not drop out
        let lenient = InstanceInfo { video_bytes: super::video::MAX_VIDEO_BYTES, max_pictures: MAX_PICTURES, ..info.clone() };
        for (i, m) in s.pictures.iter().take(MAX_PICTURES).map(|m| (false, m)).chain(s.video.iter().map(|m| (true, m))).map(|(v, m)| (if v { video_alt_limit(network) } else { ALT_CHARS }, m)) {
            let alt: String = m.alt.chars().take(i).collect();
            // what was typed is never lost with the file: the description of what is refused goes into the message, where it can be copied
            let said = |why: &str| if alt.trim().is_empty() { why.to_string() } else { format!("{why} Its description: “{}”.", alt.trim()) };
            let Some(path) = media_path(m, dir) else {
                notes.push(said(if m.pasted { "A pasted picture was not kept (it was too big or could not be copied)." } else { "A picture or video of the post has no usable path." }));
                continue;
            };
            if let Err(why) = c.attach_files(std::slice::from_ref(&path), &lenient) {
                notes.push(said(&why));
                continue;
            }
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
        let kind = match s.kind.as_str() {
            "reply" => "Reply",
            "quote" => "Quote",
            _ => "New post",
        };
        let network = if s.network == Network::Bluesky.key() { Network::Bluesky.label() } else { Network::Mastodon.label() };
        let text = crate::ui_text::short(s.text.trim(), 80);
        format!("{kind} as @{} on {network}: {}", s.handle, if text.is_empty() { "(no text)".to_string() } else { format!("“{text}”") })
    }
}

fn poll_of(p: &SavedPoll) -> ComposePoll {
    let mut options: Vec<String> = p.options.iter().take(MAX_OPTIONS).map(|o| o.chars().take(MAX_OPTION).collect()).collect();
    while options.len() < 2 {
        options.push(String::new());
    }
    ComposePoll { options, expires_in: p.expires_in, multiple: p.multiple, hide_totals: p.hide_totals }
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
    /// the file is one of a newer Shale: it is left alone until "Continue writing" sets it aside (`release_newer`)
    newer: bool,
    media: MediaCache,
    #[cfg(test)]
    pub(crate) writes: u32,
    #[cfg(test)]
    pub(crate) tries: u32,
}

/// What is known of the pasted pictures between two writes: a pasted file never changes, so it is read, hashed and copied once, not at every write.
#[derive(Default)]
struct MediaCache {
    /// the pasted file → its copy in `media/` and its size (none: it is too big to keep)
    copied: HashMap<PathBuf, Option<(String, u64)>>,
    /// copies that a restored box could not attach again: they stay while the box is open (the file may be there again later)
    protect: Vec<String>,
    #[cfg(test)]
    copies: u32,
}

impl Keeper {
    /// How many pasted pictures were copied so far (a test counts work, not time).
    #[cfg(test)]
    pub(crate) fn copies(&self) -> u32 {
        self.media.copies
    }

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
            newer: false,
            media: MediaCache::default(),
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
                    self.newer = true;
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
        // a damaged file that could not be set aside is still there: the next post must not overwrite what was said to be kept
        if saved.is_none() && problem.is_some() && path.exists() {
            self.writable = false;
        }
        self.on_disk = saved.clone();
        (saved, problem)
    }

    /// "Continue writing" with a file of a newer Shale: the file is set aside under its own name (never deleted or overwritten) and a fresh file keeps the post from
    /// now on. When it cannot be set aside the post is not continued (the error says why). None to say when the file is not one of a newer Shale.
    pub fn release_newer(&mut self) -> Result<Option<String>, String> {
        let Some(dir) = self.dir.as_ref().filter(|_| self.newer) else { return Ok(None) };
        let file = dir.join(FILE);
        let to = crate::vault_state::aside_name(&file, "newer");
        crate::fsutil::rename_noreplace(&file, &to).map_err(|e| format!("The kept post was written by a newer Shale and could not be set aside ({e}), so it is not put into a box. You can copy its text."))?;
        self.newer = false;
        self.writable = true;
        self.on_disk = None;
        Ok(Some(format!("The kept post was written by a newer Shale. That file was kept as {}; a new file keeps the post now.", to.display())))
    }

    /// The line for the compose box when the post being written is in no file and cannot be (#1529): the box holds something worth keeping, this run keeps posts (it
    /// has a folder), and the file may not be written (a file of a newer Shale, or one that could not be read or set aside). Words only: nothing is read, written,
    /// moved or removed here, and `writable` is not changed. None for a run that keeps nothing, an empty box and a keeper that may write.
    pub fn unsaved_line(&self, c: &Compose) -> Option<String> {
        let dir = self.dir.as_ref().filter(|_| !self.writable)?;
        worth(c).then(|| format!("This post is not saved while you write. Copy it before you close the box. The file in the way: {}", dir.join(FILE).display()))
    }

    /// Copies of pasted pictures that a restored box could not attach: they are not pruned while the box is open.
    pub fn protect(&mut self, names: Vec<String>) {
        self.media.protect = names;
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

    /// A box was parked (#1511): its look is written at once, with the same retry when the write fails. It does not change any more, so one look is all there is.
    pub fn park(&mut self, saved: Saved, now: Instant) -> Option<String> {
        if self.dir.is_none() || !self.writable {
            return None;
        }
        self.track(saved, now);
        if self.dirty {
            self.write_told(now)
        } else {
            None
        }
    }

    /// Every pass of the window while a parked post waits: the write that failed is tried again when it is due.
    pub fn retry(&mut self, now: Instant) -> Option<String> {
        if self.dir.is_none() || !self.dirty || !self.writable || now < self.retry.due(self.last_edit, REST, LIMIT) {
            return None;
        }
        self.write_told(now)
    }

    /// The answer when the file may not be written (a file of a newer Shale, or one that could not be read or set aside): the post is then in no file, so the end of
    /// the program says so and the window rescues the text. Nothing is written, moved or removed.
    fn unwritable(&self) -> String {
        "the kept file there cannot be read or is of a newer Shale, and is left as it is".to_string()
    }

    /// The end of the program with a parked post `live`: what is not written yet is written now, a failure is the answer (the window rescues the text). A file that
    /// may not be written is left alone, and the answer is an error too (the text is in no file). A run that keeps nothing (no folder) says Ok.
    pub fn flush_parked(&mut self, live: &Compose) -> Result<(), String> {
        if self.dir.is_none() || !worth(live) {
            return Ok(());
        }
        if !self.writable {
            return Err(self.unwritable());
        }
        if !self.dirty {
            return Ok(());
        }
        self.write()
    }

    /// The end of the program: what is not written yet is written now, and a failure is the answer (the window rescues the text). A box worth keeping that cannot be
    /// written because the file may not be (`writable` is false) is an error too, and the file is left as it is.
    pub fn flush(&mut self, c: Option<&Compose>, accounts: &[SocialAccountEntry], now: Instant) -> Result<(), String> {
        let Some(c) = c.filter(|c| self.dir.is_some() && worth(c)) else { return Ok(()) };
        if !self.writable {
            return Err(self.unwritable());
        }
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
        store(&dir, &snap, &mut self.media)?;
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
        self.media = MediaCache::default();
        let dir = self.dir.as_ref().filter(|_| self.writable)?;
        remove(dir)
    }

    /// The person chose Discard: the file goes, also one of a newer Shale.
    pub fn discard(&mut self) -> Option<String> {
        self.writable = true;
        self.newer = false;
        self.forget()
    }
}

/// Read a file of at most [`MAX_FILE`] bytes: none when it is not there, an `InvalidData` error when it is bigger.
fn read_bounded(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    crate::kept_file::read_bounded(path, MAX_FILE)
}

/// Keep a damaged file beside itself and say so.
fn aside(path: &Path, why: &str) -> String {
    match crate::fsutil::set_aside(path) {
        Ok(kept) => format!("The post that was kept could not be used ({why}). The file was kept as {}.", kept.display()),
        Err(e) => format!("The post that was kept could not be used ({why}) and the file could not be set aside ({e})."),
    }
}

/// Write the file atomically, readable by the user only, with the pasted pictures beside it.
fn store(dir: &Path, snap: &Saved, cache: &mut MediaCache) -> Result<(), String> {
    crate::fsutil::ensure_private_dir(dir).map_err(|e| e.to_string())?;
    let mut out = snap.clone();
    out.saved_at = crate::time::now();
    keep_media(dir, &mut out, cache);
    let bytes = crate::vault_state::to_bytes(&out);
    if bytes.len() as u64 > MAX_FILE {
        return Err("it is too long to keep".into());
    }
    crate::fsutil::write_atomic_private(&dir.join(FILE), &bytes).map_err(|e| e.to_string())?;
    prune_media(dir, &out, cache);
    Ok(())
}

/// Copy the pasted pictures that are not beside the file yet, each once. A picture that is too big, or that cannot be copied, is not kept (the restored box says so). The total
/// counts the pictures that lie in `media/` already.
fn keep_media(dir: &Path, out: &mut Saved, cache: &mut MediaCache) {
    let media = dir.join(MEDIA);
    let mut total = 0u64;
    for m in out.pictures.iter_mut().filter(|m| m.pasted) {
        let path = PathBuf::from(&m.path);
        if !cache.copied.contains_key(&path) {
            let known = if path.parent() == Some(media.as_path()) {
                path.file_name().zip(std::fs::metadata(&path).ok()).map(|(n, md)| (n.to_string_lossy().into_owned(), md.len()))
            } else {
                let copied = copy_pasted(&media, &path, total);
                #[cfg(test)]
                if copied.is_some() {
                    cache.copies += 1;
                }
                copied
            };
            match known {
                Some(k) => {
                    cache.copied.insert(path.clone(), Some(k));
                }
                // too big (or unreadable) pictures are not looked at again at every write; one that did not fit the total is tried again
                None if !std::fs::metadata(&path).is_ok_and(|md| md.len() <= MAX_MEDIA) => {
                    cache.copied.insert(path.clone(), None);
                }
                None => {}
            }
        }
        let kept = cache.copied.get(&path).cloned().flatten();
        total += kept.as_ref().map_or(0, |k| k.1);
        m.kept = kept.map(|k| k.0);
    }
}

fn copy_pasted(media: &Path, path: &Path, total: u64) -> Option<(String, u64)> {
    let size = std::fs::metadata(path).ok()?.len();
    if size >= MAX_MEDIA || total + size > MAX_MEDIA_TOTAL {
        return None;
    }
    let bytes = crate::fsutil::read_small(path, MAX_MEDIA as usize)?;
    let name = format!("{}.png", &crate::digest::sha256_hex(&bytes)[..32]);
    let target = media.join(&name);
    if !target.exists() {
        crate::fsutil::ensure_private_dir(media).ok()?;
        crate::fsutil::write_atomic_private(&target, &bytes).ok()?;
    }
    Some((name, bytes.len() as u64))
}

/// Remove the copies that the file just written does not name any more (and forget the pictures that are not in the box any more).
fn prune_media(dir: &Path, out: &Saved, cache: &mut MediaCache) {
    cache.copied.retain(|p, _| out.pictures.iter().any(|m| Path::new(&m.path) == p));
    let keep: Vec<&str> = out.pictures.iter().filter_map(|m| m.kept.as_deref()).chain(cache.protect.iter().map(String::as_str)).collect();
    let Ok(rd) = std::fs::read_dir(dir.join(MEDIA)) else { return };
    for e in rd.flatten() {
        if !keep.iter().any(|k| e.file_name() == std::ffi::OsStr::new(k)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn remove(dir: &Path) -> Option<String> {
    let failed = crate::kept_file::remove_file(&dir.join(FILE)).err();
    let _ = std::fs::remove_dir_all(dir.join(MEDIA));
    failed.map(|e| format!("The kept copy of the post could not be removed ({e}). It is offered again at the next start."))
}

impl SocialState {
    /// Start keeping the post in `dir` (a real start that holds the lock of the single instance): read what an earlier run kept. It waits for the person's answer.
    pub fn start_keeping(&mut self, dir: PathBuf) {
        self.keep = Keeper::at(dir);
        let (saved, problem) = self.keep.load();
        self.kept = saved.map(Kept::from_file);
        self.messages.extend(problem);
    }

    /// Does a post of an earlier run wait (its file is not touched)? A parked box is of this run: its file is written and rewritten when a write failed.
    fn file_waits_untouched(&self) -> bool {
        self.kept.as_ref().is_some_and(|k| k.parked.is_none())
    }

    /// Every pass of the window: write the box when it is due. A post of an earlier run that waits for its answer is not touched; a parked box is written at once
    /// when it is parked, and again here when that write failed.
    pub fn keep_tick(&mut self, accounts: &[SocialAccountEntry], now: Instant) {
        let told = match &self.kept {
            None => self.keep.tick(self.compose.as_ref(), accounts, now),
            Some(k) if k.parked.is_some() => self.keep.retry(now),
            Some(_) => None,
        };
        self.messages.extend(told);
    }

    pub fn keep_due(&self) -> Option<Instant> {
        self.keep.due().filter(|_| !self.file_waits_untouched())
    }

    /// The end of the program (it takes no lock and starts no program).
    pub fn keep_flush(&mut self, accounts: &[SocialAccountEntry]) -> Result<(), String> {
        match &self.kept {
            None => self.keep.flush(self.compose.as_ref(), accounts, crate::scheduler::now()),
            Some(k) => match &k.parked {
                Some(p) => self.keep.flush_parked(&p.live),
                None => Ok(()),
            },
        }
    }

    /// The text of the post that is not written yet or could not be written, for the recovery folder at the end: the box, or the parked box.
    pub fn unsent_text(&self) -> String {
        let parked = self.kept.as_ref().and_then(|k| k.parked.as_ref()).map(|p| &*p.live);
        parked.or(self.compose.as_ref()).map(rescue_text).unwrap_or_default()
    }

    /// The post is out or the box was closed on purpose.
    pub fn keep_forget(&mut self) {
        let told = self.keep.forget();
        self.messages.extend(told);
    }

    /// "Continue writing": the kept post becomes the box of the tab `tab`. Only for an account that is the same, and never while a box is open; nothing is sent. A file of
    /// a newer Shale is set aside first (the post is then kept in a fresh file); when that fails the post stays, with its text to copy. The post that is answered or quoted
    /// is loaded in the background once the box is open. A parked box (#1511) comes back as it was, from memory: its pasted files, its loaded answered post, "may be out
    /// already" and the key of its draft are the ones it had; it is a post of this run, so no file of a newer Shale is involved and no copy of a picture is pruned.
    pub fn continue_kept(&mut self, ctx: &eframe::egui::Context, e: &SocialAccountEntry, tab: u64) {
        if self.compose.is_some() || !self.kept.as_ref().is_some_and(|k| k.blocked.is_none() && same_account(&k.saved, e)) {
            return;
        }
        let parked = self.kept.as_ref().is_some_and(|k| k.parked.is_some());
        if !parked {
            match self.keep.release_newer() {
                Ok(told) => self.messages.extend(told),
                Err(why) => {
                    self.messages.push(why.clone());
                    if let Some(k) = self.kept.as_mut() {
                        k.blocked = Some(why);
                    }
                    return;
                }
            }
        }
        let Some(mut kept) = self.kept.take() else { return };
        self.ensure_info(ctx, e);
        let c = match kept.parked.take() {
            Some(p) => {
                let mut c = *p.live;
                c.tab = tab;
                c.stage = Stage::Edit;
                c.focus = true;
                // an answer that arrived while the box was parked was dropped: it is loaded again
                c.answer_loading = false;
                c
            }
            None => {
                let info = self.info_for(&e.account);
                let dir = self.keep.dir().map(Path::to_path_buf).unwrap_or_default();
                let c = kept.restore(e, &info, tab, &dir, crate::time::now());
                // a pasted copy whose picture could not be attached is not pruned while the box is open
                let refused = kept.saved.pictures.iter().filter(|m| m.pasted).filter_map(|m| m.kept.clone()).filter(|n| !c.pictures.iter().any(|p| p.path.file_name().is_some_and(|f| f == std::ffi::OsStr::new(n)))).collect();
                self.keep.protect(refused);
                c
            }
        };
        let role = if c.reply.is_some() { super::compose::Role::Reply } else { super::compose::Role::Quote };
        self.compose = Some(c);
        self.fetch_answer(ctx, e, role);
    }

    /// "Discard": the kept post goes, a parked box with its pasted temporary files.
    pub fn discard_kept(&mut self) {
        if let Some(mut live) = self.kept.take().and_then(|k| k.parked).map(|p| p.live) {
            live.forget_pasted();
        }
        let told = self.keep.discard();
        self.messages.extend(told);
    }
}
