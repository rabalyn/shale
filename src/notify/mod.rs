//! The notification center (NOTIF, ADR-0046, #798): one bus every part of the app posts to.
//!
//! A source builds an [`Incoming`] and calls [`ShaleApp::notify_post`] (which asks the source's
//! `showing` question and then [`Notifier::post`]). The bus drops what is switched off, what was
//! seen before (dedup) and what the person is looking at already; holds what a source's quiet time
//! (`min_minutes`) says to hold and bundles it per place when the time is over; and hands what
//! stays to the single `deliver` step: the recent list (a device-local file) and the banner. A
//! backend of the system (D-Bus, macOS, Windows) hooks in at `deliver` later and gets the same
//! [`Notification`], which never holds message text (NOTIF-011).
//!
//! To add a source: register a `NotifySource` (its key `<addon-id>/<name>`, `label`, `plural`,
//! `bundle_target`, `policy` and `sound`, EXT-044; the built-in ones are in `sources::builtin`), with a
//! field of [`NotifyConfig`] for its policy, a row in the Settings tab, the registry and the descriptions
//! of the settings file, a `showing` arm in [`showing`], and a poster that calls `notify_post`. No
//! enum lists the sources.

pub(crate) mod calendar;
#[cfg(test)]
mod calendar_tests;
pub(crate) mod chat;
#[cfg(test)]
mod chat_tests;
pub(crate) mod feeds;
#[cfg(test)]
mod feeds_tests;
pub(crate) mod mail;
#[cfg(test)]
mod mail_tests;
#[cfg(test)]
mod policy_tests;
pub(crate) mod popup;
#[cfg(test)]
mod popup_tests;
mod sound;
#[cfg(test)]
mod sound_tests;
pub(crate) mod sources;
#[cfg(test)]
mod sources_tests;
mod store;
mod system;
#[cfg(target_os = "linux")]
mod system_linux;
#[cfg(target_os = "windows")]
mod system_native;
#[cfg(test)]
mod system_tests;
pub(crate) mod tasks;
#[cfg(test)]
mod tests;
mod ui;
pub(crate) use ui::when;

use crate::app::{ShaleApp, View};
use crate::registry::Key;
use eframe::egui;
use serde::{Deserialize, Serialize};
pub use sound::{parse_clock, DndConfig, NotifySounds, SourceSound};
pub use sources::Source;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;
pub use store::{default_path, Recent};
pub use system::{SystemMode, SystemNote};

/// One notification of urgency critical for the end of the program, when the window could not open (BUILD-080).
#[cfg(target_os = "linux")]
pub(crate) fn post_critical(summary: &str, body: &str) -> Result<(), String> {
    system_linux::post_critical(summary, body)
}

/// How long a key blocks the same item again, and how long an entry of the list is kept (NOTIF-003, NOTIF-022).
pub const KEEP_SECS: i64 = 30 * 86_400;
/// The most entries of the list (NOTIF-022).
pub const MAX_ENTRIES: usize = 200;
/// The longest title, sender or place name shown (NOTIF-012).
pub const MAX_TEXT: usize = 80;

/// The rules of one source (NOTIF-004, NOTIF-005).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct SourcePolicy {
    /// Off: nothing of the source is delivered.
    pub enabled: bool,
    /// The least time between two deliveries of the source, in minutes; 0 delivers every item at once.
    pub min_minutes: u32,
}

impl SourcePolicy {
    /// On, with `min_minutes` (the default of a source is made with this).
    pub const fn on(min_minutes: u32) -> SourcePolicy {
        SourcePolicy { enabled: true, min_minutes }
    }
}

impl Default for SourcePolicy {
    fn default() -> Self {
        SourcePolicy::on(0)
    }
}

/// The settings `notifications` of the settings file (NOTIF-061 to NOTIF-064): one field per source,
/// the sounds (NOTIF-121) and do not disturb (NOTIF-131).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct NotifyConfig {
    pub tasks: SourcePolicy,
    pub calendar: SourcePolicy,
    pub feeds: SourcePolicy,
    pub timer: SourcePolicy,
    pub mail: SourcePolicy,
    pub chat: SourcePolicy,
    pub sounds: NotifySounds,
    pub dnd: DndConfig,
    /// When the operating system is told too (NOTIF-151).
    pub system: SystemMode,
    /// How long a message and a notification card stay, in seconds; 0: until they are closed (NOTIF-177).
    pub message_seconds: u32,
    /// The size of the bell's window in points, as dragged on this computer (NOTIF-026).
    pub popup_width: u32,
    pub popup_height: u32,
    /// The policies of the sources that extensions registered, by their key `<addon-id>/<name>` (EXT-063). Each entry
    /// is kept as it was read, so the policy of an extension that is not installed, or a field of a newer version of
    /// Shale, is written back unchanged; [`NotifyConfig::extension_policy`] reads one.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extensions: std::collections::BTreeMap<String, serde_json::Value>,
}

impl NotifyConfig {
    /// The policy of the source of an extension: what its entry says, the default (on, no quiet time)
    /// for a source without an entry, and for a field that has a wrong value.
    pub fn extension_policy(&self, key: &crate::registry::Key) -> SourcePolicy {
        let Some(v) = self.extensions.get(key.as_str()) else { return SourcePolicy::default() };
        let mut policy = SourcePolicy::default();
        if let Some(on) = v.get("enabled").and_then(serde_json::Value::as_bool) {
            policy.enabled = on;
        }
        if let Some(min) = v.get("min_minutes").and_then(serde_json::Value::as_u64).and_then(|m| u32::try_from(m).ok()) {
            policy.min_minutes = min;
        }
        policy
    }
}

impl Default for NotifyConfig {
    fn default() -> Self {
        NotifyConfig {
            tasks: SourcePolicy::on(0),
            calendar: SourcePolicy::on(0),
            feeds: SourcePolicy::on(60),
            mail: SourcePolicy::on(15),
            chat: SourcePolicy::on(5),
            timer: SourcePolicy::on(0),
            sounds: NotifySounds::default(),
            dnd: DndConfig::default(),
            system: SystemMode::default(),
            message_seconds: crate::messages::DEFAULT_SECS,
            popup_width: popup::DEFAULT_WIDTH,
            popup_height: popup::DEFAULT_HEIGHT,
            extensions: Default::default(),
        }
    }
}

/// Where something arrived: the account (a mail account, a feed account) and the folder, feed,
/// calendar or note.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub account: Option<String>,
    pub name: String,
}

impl Place {
    /// "name (account)", or the name alone.
    pub fn label(&self) -> String {
        match &self.account {
            Some(a) => format!("{} ({a})", self.name),
            None => self.name.clone(),
        }
    }
}

/// What a click on a notification opens (NOTIF-041 to NOTIF-046).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    /// the task list
    Tasks,
    /// a line of a note: `rel` is the path in the vault with `/`
    NoteLine { rel: String, line: usize },
    /// the Calendar view
    Calendar,
    /// one occurrence of an event: the calendar's id, the event's uid and the occurrence's start
    CalendarEvent { source: String, uid: String, start: i64 },
    /// a feed of an account (its id and the feed's id)
    Feed { account: String, feed: String },
    /// one post of a feed, looked up again in the feed when it is opened (NOTIF-044)
    FeedPost { account: String, feed: String, post: String },
    /// the focus timer's widget (FOCUS-016)
    Timer,
    /// a mail: its account's id, its folder as the server spells it, and its local id in the index
    Mail { account: String, folder: String, message: i64 },
    /// the folder of a bundle of mails
    MailFolder { account: String, folder: String },
    /// a room of a chat account; with `event` the message (and its thread's root) the room opens scrolled to (CHAT-419)
    Chat { account: String, room: String, event: Option<String>, thread: Option<String> },
    /// an item of a source that is not built in (EXT-051): the key of the source, whose view a click
    /// opens (EXT-047), and what the source keeps with the item, stored and given back as it was.
    /// The built-in targets above keep their stored names; this is the one target a registered
    /// source adds, so the enum does not grow with every extension.
    Extension { source: Key, data: serde_json::Value },
}

/// What a source hands to the bus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming {
    pub source: Source,
    pub place: Place,
    /// The sender or author, if the source has one.
    pub who: Option<String>,
    /// A title at most (NOTIF-011): a subject, an event's summary, a task's text, never a body.
    pub title: Option<String>,
    /// How many items this stands for (a bundle the source made itself has more than one).
    pub count: usize,
    pub target: Target,
    /// The dedup keys of the items it stands for (NOTIF-003): ids, dates and hashes, never text.
    /// The item is dropped when every key was seen in the last 30 days.
    pub keys: Vec<String>,
}

/// What the bus delivered: one entry of the recent list and one banner (NOTIF-011, NOTIF-013).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub id: u64,
    pub source: Source,
    pub place: Place,
    pub who: Option<String>,
    pub title: Option<String>,
    pub count: usize,
    pub target: Target,
    /// UTC seconds.
    pub time: i64,
    pub read: bool,
}

impl Notification {
    /// The line the banner and the list show.
    pub fn headline(&self) -> String {
        match (&self.title, &self.who) {
            (Some(t), Some(w)) => format!("{w}: {t}"),
            (Some(t), None) => t.clone(),
            (None, Some(w)) => w.clone(),
            (None, None) => format!("{} in {}", self.source.label(), self.place.label()),
        }
    }
}

/// A banner that is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Banner {
    pub id: u64,
    /// UTC seconds at which it goes; `i64::MAX`: when it is closed.
    pub until: i64,
    /// What was left of its time when the pointer came onto it (NOTIF-177).
    pub held: Option<i64>,
}

/// What a source holds while its quiet time lasts.
#[derive(Default)]
struct Quiet {
    last: Option<i64>,
    held: Vec<Incoming>,
}

/// The bus: the policy, the held items, the recent list and the banners (NOTIF-001).
pub struct Notifier {
    /// The settings; the app copies them in every frame.
    pub policy: NotifyConfig,
    /// The window has the system's focus (the app sets it every frame, NOTIF-008).
    pub window_focused: bool,
    recent: Recent,
    path: Option<PathBuf>,
    writable: bool,
    dirty: bool,
    quiet: HashMap<Source, Quiet>,
    pub(crate) banners: Vec<Banner>,
    pub(crate) popup_open: bool,
    /// Where the bell was drawn, so that a click on it does not count as one outside the popup.
    pub(crate) bell: Option<egui::Rect>,
    pub(crate) popup: popup::Popup,
    /// The entry the cycle shortcut opened last (NOTIF-052).
    cycled: Option<u64>,
    /// What the Tasks source looked at last.
    pub(crate) tasks_seen: tasks::TasksSeen,
    /// What the Calendar source looked at last.
    pub(crate) calendar_seen: calendar::CalendarSeen,
    /// What the Feeds source has seen in the feeds it watches.
    pub(crate) feeds_seen: feeds::FeedsSeen,
    clock: Box<dyn Fn() -> i64 + Send>,
    /// What plays a sound (NOTIF-121); a test puts a recorder here.
    player: Box<dyn Fn(crate::media::chime::Tone, f32) + Send>,
    /// When the last sound played (NOTIF-124).
    last_sound: Option<i64>,
    /// What tells the system (NOTIF-151); a test puts a recorder here.
    system: Box<dyn FnMut(SystemNote) + Send>,
    /// The ids of system notifications that were clicked (NOTIF-153).
    clicked: std::sync::mpsc::Receiver<u64>,
    /// Tests: where a click comes from.
    #[cfg(all(test, any(target_os = "linux", target_os = "windows")))]
    click_tx: std::sync::mpsc::Sender<u64>,
    /// The context a click wakes, set by the first frame.
    wake: std::sync::Arc<std::sync::OnceLock<egui::Context>>,
}

impl Notifier {
    /// A bus whose list lives in `path` (None: nowhere, as in a test or a screenshot). The
    /// problem of an unreadable file comes back to be shown.
    pub fn new(path: Option<PathBuf>) -> (Notifier, Option<String>) {
        // a run without a list file (the pictures of the user guide) tells no system
        let tells_system = path.is_some();
        Notifier::with_outputs(path, Box::new(crate::media::chime::play), move |click_tx, wake| if tells_system { system::real(click_tx, wake, system::Failures::stderr()) } else { Box::new(|_| {}) })
    }

    /// Tests: like [`Notifier::new`], but nothing is heard and no system is told (a test never makes a sound
    /// or shows a notification on the machine it runs on).
    #[cfg(test)]
    pub fn new_silent(path: Option<PathBuf>) -> (Notifier, Option<String>) {
        Notifier::with_outputs(path, Box::new(|_, _| {}), |_, _| Box::new(|_| {}))
    }

    /// The bus with its chime player and its system notifier given; `system` gets the channel of clicks and the
    /// context to wake.
    fn with_outputs(
        path: Option<PathBuf>,
        player: Box<dyn Fn(crate::media::chime::Tone, f32) + Send>,
        system: impl FnOnce(std::sync::mpsc::Sender<u64>, std::sync::Arc<std::sync::OnceLock<egui::Context>>) -> Box<dyn FnMut(SystemNote) + Send>,
    ) -> (Notifier, Option<String>) {
        let (recent, writable, problem) = match &path {
            Some(p) => store::load(p),
            None => (Recent::default(), true, None),
        };
        let (click_tx, clicked) = std::sync::mpsc::channel();
        let wake = std::sync::Arc::new(std::sync::OnceLock::new());
        #[cfg(all(test, any(target_os = "linux", target_os = "windows")))]
        let test_tx = click_tx.clone();
        let n = Notifier {
            policy: NotifyConfig::default(),
            window_focused: true,
            recent,
            path,
            writable,
            dirty: false,
            quiet: HashMap::new(),
            banners: Vec::new(),
            popup_open: false,
            bell: None,
            popup: Default::default(),
            cycled: None,
            tasks_seen: Default::default(),
            calendar_seen: Default::default(),
            feeds_seen: Default::default(),
            clock: Box::new(crate::time::now),
            player,
            last_sound: None,
            system: system(click_tx, wake.clone()),
            clicked,
            #[cfg(all(test, any(target_os = "linux", target_os = "windows")))]
            click_tx: test_tx,
            wake,
        };
        (n, problem)
    }

    /// Lets a click on a system notification wake the interface (NOTIF-153).
    pub(crate) fn wake_with(&self, ctx: &egui::Context) {
        self.wake.get_or_init(|| ctx.clone());
    }

    /// The next system notification that was clicked (NOTIF-153).
    pub(crate) fn take_click(&self) -> Option<u64> {
        self.clicked.try_recv().ok()
    }

    /// Tests: the way a click on a system notification arrives.
    #[cfg(all(test, any(target_os = "linux", target_os = "windows")))]
    pub fn clicks(&self) -> system::Clicks {
        system::Clicks::new(self.click_tx.clone(), self.wake.clone())
    }

    /// Tests: the clock the bus reads, so that a quiet time needs no sleeping.
    #[cfg(test)]
    pub fn set_clock(&mut self, clock: impl Fn() -> i64 + Send + 'static) {
        self.clock = Box::new(clock);
    }

    pub(crate) fn now(&self) -> i64 {
        (self.clock)()
    }

    /// Has this key not been seen in the last 30 days? A source asks before it builds a bundle.
    pub fn is_new(&self, key: &str) -> bool {
        self.recent.seen.get(key).is_none_or(|t| self.now() - t >= KEEP_SECS)
    }

    /// Remember that `key` was told now; true when it was not in the last 30 days (NOTIF-184).
    pub(crate) fn remember(&mut self, key: String) -> bool {
        let new = self.is_new(&key);
        if new {
            let now = self.now();
            self.recent.seen.insert(key, now);
            self.dirty = true;
        }
        new
    }

    /// The one entry point (NOTIF-001). `in_view`: the item's place is showing in the active tab
    /// while the window has the focus (NOTIF-008): it is dropped.
    pub fn post(&mut self, inc: Incoming, in_view: bool) {
        self.post_with(inc, in_view, false);
    }

    /// [`Notifier::post`] where `immediate` asks the bus not to hold the item for the source's quiet time (the urgent
    /// notification of an add-on, EXT-014); do-not-disturb and the policy's switch still decide.
    pub fn post_with(&mut self, inc: Incoming, in_view: bool, immediate: bool) {
        let source = inc.source;
        let policy = source.policy(&self.policy);
        if !policy.enabled {
            return;
        }
        if !inc.keys.is_empty() && inc.keys.iter().all(|k| !self.is_new(k)) {
            return;
        }
        let now = self.now();
        for k in &inc.keys {
            self.recent.seen.insert(k.clone(), now);
        }
        self.dirty = true;
        if in_view {
            return;
        }
        let inc = clean(inc);
        let quiet = self.quiet.entry(source).or_default();
        let free = immediate || (quiet.held.is_empty() && (policy.min_minutes == 0 || quiet.last.is_none_or(|l| now - l >= i64::from(policy.min_minutes) * 60)));
        if free {
            quiet.last = Some(now);
            self.deliver(inc);
        } else {
            quiet.held.push(inc);
        }
    }

    /// Releases the items whose quiet time is over (bundled per place), drops the held items of a
    /// source that was switched off, forgets the old, and saves. Returns how long until the next
    /// release or banner end, so that the caller asks for a repaint (NOTIF-009).
    pub fn tick(&mut self) -> Option<Duration> {
        let now = self.now();
        let mut wait: Option<i64> = None;
        // (the sources in the order of the Settings tab, then those of add-ons that were switched off with items still held)
        let mut sources: Vec<Source> = Source::all().collect();
        let gone: Vec<Source> = self.quiet.keys().copied().filter(|s| !sources.contains(s)).collect();
        sources.extend(gone);
        for source in sources {
            let policy = source.policy(&self.policy);
            let Some(quiet) = self.quiet.get_mut(&source).filter(|q| !q.held.is_empty()) else { continue };
            if !policy.enabled {
                quiet.held.clear();
                continue;
            }
            let due = quiet.last.unwrap_or(now) + i64::from(policy.min_minutes) * 60;
            if now >= due {
                let held = std::mem::take(&mut quiet.held);
                quiet.last = Some(now);
                for n in bundle(source, held) {
                    self.deliver(n);
                }
            } else {
                wait = Some(wait.map_or(due - now, |w| w.min(due - now)));
            }
        }
        self.banners.retain(|b| b.held.is_some() || b.until > now);
        if let Some(b) = self.banners.iter().filter(|b| b.held.is_none() && b.until != i64::MAX).map(|b| b.until - now).min() {
            wait = Some(wait.map_or(b, |w| w.min(b)));
        }
        self.recent.prune(now);
        if self.dirty {
            self.dirty = false;
            if let Some(p) = &self.path {
                // a file that cannot be written loses history only (ADR-0005)
                let _ = crate::vault_state::save(p, &self.recent, self.writable);
            }
        }
        wait.map(|s| Duration::from_secs(s.max(0) as u64 + 1))
    }

    /// The pointer is on the card of `id` or not: its time stands while it is (NOTIF-177).
    pub(crate) fn hold_banner(&mut self, id: u64, on: bool) {
        let now = self.now();
        let Some(b) = self.banners.iter_mut().find(|b| b.id == id) else { return };
        if on {
            if b.held.is_none() && b.until != i64::MAX {
                b.held = Some(b.until - now);
            }
        } else if let Some(left) = b.held.take() {
            b.until = now.saturating_add(left);
        }
    }

    /// How long until the next card goes by itself.
    pub(crate) fn next_banner_end(&self) -> Option<Duration> {
        let now = self.now();
        let end = self.banners.iter().filter(|b| b.held.is_none() && b.until != i64::MAX).map(|b| b.until - now).min()?;
        Some(Duration::from_secs(end.max(0) as u64 + 1))
    }

    /// The single delivery step (NOTIF-014): the recent list always; the in-app banner, the
    /// source's sound and the system's notification unless do not disturb holds them (NOTIF-122,
    /// NOTIF-133, NOTIF-137); the system's one only as `notifications.system` and the window's
    /// focus say (NOTIF-151), with the text of NOTIF-152.
    fn deliver(&mut self, inc: Incoming) {
        let now = self.now();
        let id = self.recent.next_id;
        self.recent.next_id += 1;
        let n = Notification { id, source: inc.source, place: inc.place, who: inc.who, title: inc.title, count: inc.count.max(1), target: inc.target, time: now, read: false };
        let source = n.source;
        let note = system::note_of(&n);
        self.recent.entries.push(n);
        if !self.hushed(source) {
            // the open list of the bell shows it, so it gets no card, now or after the list is closed (NOTIF-186)
            if !self.popup_open {
                let stay = crate::messages::stay(self.policy.message_seconds).map(|s| i64::try_from(s.as_secs()).unwrap_or(i64::MAX));
                self.banners.push(Banner { id, until: stay.map_or(i64::MAX, |s| now.saturating_add(s)), held: None });
            }
            self.ring(source);
            if self.policy.system.applies(self.window_focused) {
                (self.system)(note);
            }
        }
        self.recent.prune(now);
        self.dirty = true;
    }

    /// The entries, newest first (NOTIF-026).
    pub fn entries(&self) -> impl Iterator<Item = &Notification> {
        self.recent.entries.iter().rev()
    }

    pub fn entry(&self, id: u64) -> Option<&Notification> {
        self.recent.entries.iter().find(|n| n.id == id)
    }

    /// How many entries are unread (NOTIF-025).
    pub fn unread(&self) -> usize {
        self.recent.entries.iter().filter(|n| !n.read).count()
    }

    pub fn mark_read(&mut self, id: u64) {
        if let Some(n) = self.recent.entries.iter_mut().find(|n| n.id == id && !n.read) {
            n.read = true;
            self.dirty = true;
        }
    }

    /// "Mark all read" (NOTIF-028).
    pub fn mark_all_read(&mut self) {
        for n in self.recent.entries.iter_mut().filter(|n| !n.read) {
            n.read = true;
            self.dirty = true;
        }
    }

    /// "Clear" (NOTIF-028): the entries go, the keys stay, so that a cleared item does not come back.
    pub fn clear(&mut self) {
        self.recent.entries.clear();
        self.banners.clear();
        self.cycled = None;
        self.dirty = true;
    }

    /// The newest unread entry (NOTIF-051).
    pub fn newest_unread(&self) -> Option<u64> {
        self.entries().find(|n| !n.read).map(|n| n.id)
    }

    /// The next unread entry after the one the cycle shortcut opened last, going to older ones and
    /// then back to the newest (NOTIF-052).
    pub fn next_unread(&mut self) -> Option<u64> {
        let unread: Vec<u64> = self.entries().filter(|n| !n.read).map(|n| n.id).collect();
        let next = match self.cycled.and_then(|c| unread.iter().position(|&u| u < c)) {
            Some(i) => unread[i],
            None => *unread.first()?,
        };
        self.cycled = Some(next);
        Some(next)
    }

    /// "Dismiss all" (NOTIF-053): the banners go and every entry is read.
    pub fn dismiss_all(&mut self) {
        self.banners.clear();
        self.mark_all_read();
    }
}

/// The text limits of NOTIF-012.
fn clean(mut inc: Incoming) -> Incoming {
    inc.title = inc.title.map(|t| cut(&t));
    inc.who = inc.who.map(|w| cut(&w));
    inc.place.name = cut(&inc.place.name);
    inc.place.account = inc.place.account.map(|a| cut(&a));
    inc
}

/// `text` cut to [`MAX_TEXT`] characters, with an ellipsis (NOTIF-012).
pub fn cut(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= MAX_TEXT {
        return text.to_string();
    }
    let mut s: String = text.chars().take(MAX_TEXT - 1).collect();
    s.push('…');
    s
}

/// The held items as notifications: those of one place become one, a single item stays itself (NOTIF-006).
fn bundle(source: Source, held: Vec<Incoming>) -> Vec<Incoming> {
    let mut places: Vec<(Place, Vec<Incoming>)> = Vec::new();
    for inc in held {
        match places.iter_mut().find(|(p, _)| *p == inc.place) {
            Some((_, v)) => v.push(inc),
            None => places.push((inc.place.clone(), vec![inc])),
        }
    }
    places
        .into_iter()
        .map(|(place, mut items)| {
            if items.len() == 1 {
                return items.remove(0);
            }
            let count: usize = items.iter().map(|i| i.count.max(1)).sum();
            let title = Some(format!("{count} {} in {}", source.plural(), place.label()));
            Incoming { source, target: source.bundle_target(&place, &items), place, who: None, title, count, keys: Vec::new() }
        })
        .collect()
}

/// Is the place of `inc` showing in the active tab (NOTIF-008)? Each source says what that means.
fn showing(app: &ShaleApp, inc: &Incoming) -> bool {
    let Some(tab) = app.tabbar.tabs.get(app.tabbar.active) else { return false };
    match (&inc.target, &tab.view) {
        (Target::Tasks, View::Tasks) => true,
        // the Calendar view in the active tab shows every reminder (NOTIF-086)
        (Target::Calendar | Target::CalendarEvent { .. }, v) if v.is_calendar() => true,
        (Target::NoteLine { rel, .. }, View::Note(open)) => crate::vault::rel_to_string(open) == *rel,
        // the Feeds tab of that feed in the active tab shows its new posts (NOTIF-044)
        (Target::Feed { account, feed } | Target::FeedPost { account, feed, .. }, v) => v.feed().is_some_and(|f| f.account == *account && f.feed == *feed),
        (Target::Mail { account, folder, .. } | Target::MailFolder { account, folder }, v) if v.is_mail() => app.mail.shows_folder(account, folder),
        // the room in the active chat tab shows its new messages (CHAT-176)
        (Target::Chat { account, room, .. }, v) => v.chat_ref().is_some_and(|c| c.account == *account && c.room == *room),
        // the timer is never "showing" in a tab: the break overlay and the status bar item are no
        // reason to keep the end of a phase from being told (FOCUS-016)
        _ => false,
    }
}

impl ShaleApp {
    /// Made-up notifications for the pictures of the user guide (a screenshot run only): the view
    /// `notifications` opens the list of the bell, the others keep one banner (of the calendar, of
    /// the mail, else the newest).
    pub(crate) fn notify_demo(&mut self, view: &str) {
        let item = |source: Source, account: Option<&str>, place: &str, title: &str, target: Target| Incoming {
            source,
            place: Place { account: account.map(String::from), name: place.into() },
            who: None,
            title: Some(title.into()),
            count: 1,
            target,
            keys: Vec::new(),
        };
        let task = |place: &str, title: &str, target: Target| item(Source::TASKS, None, place, title, target);
        let demo = [
            task("Garden plan", "Order the seeds", Target::NoteLine { rel: "Projects/Garden plan.md".into(), line: 4 }),
            task("Rust", "Write about ownership", Target::NoteLine { rel: "Rust.md".into(), line: 2 }),
            item(Source::CALENDAR, None, "Work", "Team meeting", Target::Calendar),
            Incoming { count: 5, ..item(Source::MAIL, Some("Work"), "INBOX", "5 new mails in INBOX (Work)", Target::MailFolder { account: "work".into(), folder: "INBOX".into() }) },
            Incoming { count: 3, ..task("Tasks", "3 tasks due today, 1 overdue", Target::Tasks) },
        ];
        for d in demo {
            self.notify.post(d, false);
        }
        if let Some(id) = self.notify.entries().last().map(|e| e.id) {
            self.notify.mark_read(id);
        }
        // the banner of a view of a single source is its newest entry, else the very newest
        let banner_source = match view {
            "notification-calendar" => Some(Source::CALENDAR),
            "notification-mail" => Some(Source::MAIL),
            _ => None,
        };
        if view == "notifications" || view == "notification-dnd" {
            if view == "notification-dnd" {
                // do not disturb is on: the bell has its mark and the box in the list is ticked (NOTIF-134)
                self.cfg.notifications.dnd.manual = true;
                self.notify.policy.dnd.manual = true;
            }
            self.notify.banners.clear();
            self.notify.popup_open = true;
        } else {
            let id = banner_source.and_then(|s| self.notify.entries().find(|e| e.source == s).map(|e| e.id)).or_else(|| self.notify.banners.last().map(|b| b.id));
            self.notify.banners.retain(|b| Some(b.id) == id);
        }
    }

    /// A click on a system notification brings the window forward and opens the item like a click on
    /// its banner (NOTIF-153).
    pub(crate) fn notify_clicks(&mut self, ctx: &egui::Context) {
        while let Some(id) = self.notify.take_click() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.notify_open(id);
        }
    }

    /// What every source calls to post (NOTIF-001): the focus rule (NOTIF-008), then the bus.
    pub(crate) fn notify_post(&mut self, inc: Incoming) {
        let in_view = self.notify.window_focused && showing(self, &inc);
        self.notify.post(inc, in_view);
    }

    /// What an add-on's notification calls to post (EXT-014, EXT-091): [`ShaleApp::notify_post`] with the urgent flag.
    pub(crate) fn notify_post_extension(&mut self, inc: Incoming, immediate: bool) {
        let in_view = self.notify.window_focused && showing(self, &inc);
        self.notify.post_with(inc, in_view, immediate);
    }

    /// Once per frame: the settings and the window's focus go to the bus, the sources look for
    /// something new, held items are released, and the banners are drawn.
    pub(crate) fn notify_tick(&mut self, ctx: &egui::Context) {
        self.notify.policy.clone_from(&self.cfg.notifications);
        self.notify.window_focused = ctx.input(|i| i.focused);
        self.notify.wake_with(ctx);
        self.notify_clicks(ctx);
        self.tasks_notify_tick();
        self.feeds_notify_tick();
        // (the longest sleep means that no reminder is near: the safety frame looks again, asking for it here would be a cause in every frame, #1364)
        if let Some(sleep) = self.calendar_notify_check(self.notify.now()).filter(|s| s.as_secs() < calendar::LOOK_AGAIN_SECS as u64) {
            ctx.request_repaint_after(sleep);
        }
        self.mail_notify_tick();
        self.chat_notify_tick();
        if let Some(wait) = self.notify.tick() {
            ctx.request_repaint_after(wait);
        }
        self.paint_banners(ctx);
        self.paint_notify_popup(ctx);
    }
}
