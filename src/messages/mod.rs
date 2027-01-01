//! The short messages of the window (NOTIF-173 to NOTIF-180): what is showing in the corner, and what was said since Shale
//! started, which the bell lists. A message is text, and, where the code that makes it knows one, the things it names
//! ([`Target`]); nothing is ever read out of the text. All of it lives in memory only and is never written (NOTIF-175).
//! Every message goes through [`Toasts::add`]; a guard test refuses another way (NOTIF-180).

mod widget;

pub(crate) use widget::body;

use std::collections::VecDeque;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How many messages the bell keeps (NOTIF-175).
pub(crate) const MAX_KEPT: usize = 200;
/// How many can wait to be shown at once; the older ones are only in the bell.
const MAX_SHOWN: usize = 50;
/// How long a message and a notification card stay, unless the setting says something else (NOTIF-177).
pub(crate) const DEFAULT_SECS: u32 = 8;
/// The values of the setting; 0 stands for "until I close them".
pub(crate) const SECS: RangeInclusive<u32> = 2..=60;

/// How long something stays by the setting `notifications.message_seconds`; None: until it is closed.
pub(crate) fn stay(secs: u32) -> Option<Duration> {
    (secs != 0).then(|| Duration::from_secs(secs.clamp(*SECS.start(), *SECS.end()).into()))
}

/// What a message points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A note, file or folder of the vault, by its vault-relative path.
    Note(PathBuf),
    /// A file that was exported, by its path on this computer.
    Exported(PathBuf),
    /// A web address that Shale itself built; it is checked like a link of a note when it opens.
    Web(String),
    /// An entry of the settings window, by its id in the registry.
    Setting(&'static str),
    /// Something in the vault's trash that can be put back.
    Restore { trash_rel: PathBuf, orig: PathBuf },
    /// A to-do to tick back (TASK-011): the note, the place of its mark and the text of its line.
    Tick { rel: PathBuf, at: usize, line: String },
}

impl Target {
    /// It means something only in the vault it was made in.
    pub(crate) fn in_vault(&self) -> bool {
        matches!(self, Target::Note(_) | Target::Restore { .. } | Target::Tick { .. })
    }
}

/// One thing a message names. Without a label the whole message is the link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    pub label: Option<String>,
    pub target: Target,
}

/// A message on its way: its text and what it names.
#[derive(Clone, Debug, Default)]
pub(crate) struct Message {
    pub text: String,
    pub links: Vec<Link>,
}

impl Message {
    pub(crate) fn new(text: impl Into<String>) -> Message {
        Message { text: text.into(), links: Vec::new() }
    }

    /// The whole message opens `target` (NOTIF-178).
    pub(crate) fn open(mut self, target: Target) -> Message {
        self.links.push(Link { label: None, target });
        self
    }

    /// A link called `label` below the text, one of several targets.
    pub(crate) fn link(mut self, label: impl Into<String>, target: Target) -> Message {
        self.links.push(Link { label: Some(label.into()), target });
        self
    }
}

/// A message that is showing, beside its text.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub id: u64,
    pub links: Vec<Link>,
    /// The vault that was open when it was made.
    pub vault: Option<PathBuf>,
    /// When it goes; None: only when it is closed.
    until: Option<Instant>,
    /// What was left of its time when the pointer came onto it.
    held: Option<Duration>,
}

/// One message of the corner with its repeats.
pub(crate) struct Group<'a> {
    pub text: &'a str,
    /// The newest of them.
    pub entry: &'a Entry,
    /// The id of the oldest, which stays while the message is repeated.
    pub first: u64,
    pub count: u32,
}

/// A message of the bell's list.
#[derive(Clone, Debug)]
pub(crate) struct Kept {
    pub id: u64,
    pub text: String,
    pub links: Vec<Link>,
    pub vault: Option<PathBuf>,
    /// Unix seconds of the last time it was said.
    pub time: u64,
    /// How many times in a row.
    pub count: u32,
}

/// The messages that are showing (oldest first, what it derefs to) and those kept for the bell.
#[derive(Debug, Default)]
pub(crate) struct Toasts {
    shown: Vec<(String, Entry)>,
    kept: VecDeque<Kept>,
    next: u64,
    /// The top of the highest message painted in the last frame; the notification cards stand above it.
    pub top: Option<f32>,
}

impl std::ops::Deref for Toasts {
    type Target = Vec<(String, Entry)>;
    fn deref(&self) -> &Self::Target {
        &self.shown
    }
}

impl Toasts {
    /// Shows `message` from `start` for `stay` and lists it, counted with the one before when it is the same (NOTIF-174).
    pub(crate) fn add(&mut self, message: Message, vault: Option<PathBuf>, start: Instant, stay: Option<Duration>, unix: u64) {
        self.next += 1;
        let id = self.next;
        let Message { text, links } = message;
        match self.kept.back_mut().filter(|k| k.text == text && k.links == links && k.vault == vault) {
            Some(last) => {
                last.count = last.count.saturating_add(1);
                last.time = unix;
            }
            None => {
                self.kept.push_back(Kept { id, text: text.clone(), links: links.clone(), vault: vault.clone(), time: unix, count: 1 });
                if self.kept.len() > MAX_KEPT {
                    self.kept.pop_front();
                }
            }
        }
        // the same one still showing is painted once with a count (NOTIF-174): all of it goes together, at the new time
        let until = stay.map(|s| start + s);
        for (t, e) in &mut self.shown {
            if *t == text && e.links == links && e.vault == vault && (e.held.is_some() || e.until.is_none_or(|u| start < u)) {
                (e.until, e.held) = (until, None);
            }
        }
        self.shown.push((text, Entry { id, links, vault, until, held: None }));
        if self.shown.len() > MAX_SHOWN {
            self.shown.remove(0);
        }
    }

    /// The newest message is in the list only: it does not show in the corner (NOTIF-186).
    pub(crate) fn list_only(&mut self) {
        let newest = self.next;
        self.shown.retain(|(_, e)| e.id != newest);
    }

    /// What the corner paints, newest first: each different message once.
    pub(crate) fn groups(&self) -> Vec<Group<'_>> {
        let mut groups: Vec<Group<'_>> = Vec::new();
        for (text, entry) in self.shown.iter().rev() {
            match groups.iter_mut().find(|g| g.text == text && g.entry.links == entry.links && g.entry.vault == entry.vault) {
                Some(g) => (g.count, g.first) = (g.count + 1, entry.id),
                None => groups.push(Group { text, entry, first: entry.id, count: 1 }),
            }
        }
        groups
    }

    /// The ids of the message `id` and of every showing message that is the same.
    fn same_as(&self, id: u64) -> Vec<u64> {
        let Some((text, one)) = self.shown.iter().find(|(_, e)| e.id == id) else { return Vec::new() };
        self.shown.iter().filter(|(t, e)| t == text && e.links == one.links && e.vault == one.vault).map(|(_, e)| e.id).collect()
    }

    /// The bell's list, newest first.
    pub(crate) fn kept(&self) -> impl Iterator<Item = &Kept> {
        self.kept.iter().rev()
    }

    /// Takes away what is showing and whose time is over. The list keeps it.
    pub(crate) fn expire(&mut self, now: Instant) {
        self.shown.retain(|(_, e)| e.held.is_some() || e.until.is_none_or(|until| now < until));
    }

    /// Closes the message `id`, with its repeats.
    pub(crate) fn close(&mut self, id: u64) {
        let same = self.same_as(id);
        self.shown.retain(|(_, e)| !same.contains(&e.id));
    }

    /// Nothing is showing any more.
    #[cfg(test)]
    pub(crate) fn clear(&mut self) {
        self.shown.clear();
    }

    /// The pointer is on the message `id` or not: its time stands while it is (NOTIF-177).
    pub(crate) fn hold(&mut self, id: u64, on: bool, now: Instant) {
        let same = self.same_as(id);
        for (_, e) in self.shown.iter_mut().filter(|(_, e)| same.contains(&e.id)) {
            Self::hold_one(e, on, now);
        }
    }

    fn hold_one(e: &mut Entry, on: bool, now: Instant) {
        if on {
            if e.held.is_none() {
                e.held = e.until.map(|until| until.saturating_duration_since(now));
            }
        } else if let Some(left) = e.held.take() {
            e.until = Some(now + left);
        }
    }

    /// How long until the next message goes; None when none does by itself (PERF-092).
    pub(crate) fn next_end(&self, now: Instant) -> Option<Duration> {
        self.shown.iter().filter(|(_, e)| e.held.is_none()).filter_map(|(_, e)| e.until).min().map(|until| until.saturating_duration_since(now))
    }

    /// Something in the vault `root` was renamed or moved: the messages that name it follow (NOTIF-179).
    pub(crate) fn moved(&mut self, root: &Path, remap: impl Fn(&Path) -> Option<PathBuf>) {
        let shown = self.shown.iter_mut().map(|(_, e)| (&e.vault, &mut e.links));
        let kept = self.kept.iter_mut().map(|k| (&k.vault, &mut k.links));
        for (vault, links) in shown.chain(kept) {
            if vault.as_deref() != Some(root) {
                continue;
            }
            for link in links {
                if let Target::Note(rel) = &mut link.target {
                    if let Some(to) = remap(rel) {
                        *rel = to;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod tests;
