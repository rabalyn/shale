//! The chat sub-state of the window: one runtime per account (its source, what the source
//! delivered, the open timelines), the media cache and what the view needs between frames.
//! Nothing here waits: commands go out at once, `poll` collects what has come (CHAT-101).

use super::backend::{AccountCmd, RealBackend};
use super::fake::{FakeData, FakeSource};
use super::media::{MediaCache, MediaState};
use super::notify::{should_notify, NotifyContext, NotifyMode};
use super::rooms::RoomList;
use super::signin_ui::{Change, SignInState};
use super::timeline::TimelineState;
use super::*;
use eframe::egui::{self, Rect};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

/// What a window that may not start the Matrix client (a test, a screenshot) says about a real account (CHAT-157).
const NOT_STARTED: &str = "The Matrix client is not started in this window";

pub mod files;
mod undelivered;
pub mod waiting;

/// The note under the accounts of Settings when the Matrix add-on cannot be used, with the button that opens the add-on's page (EXT-186, EXT-187).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonNote {
    pub note: String,
    pub button: String,
    /// The id of the add-on whose page the button opens.
    pub addon: String,
}

/// A new message that should notify: what the notification center posts (CHAT-176). No text of the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrival {
    /// the account's id
    pub account: String,
    pub account_name: String,
    pub room: String,
    pub room_name: String,
    pub event: String,
    /// the root of the thread the message is in
    pub thread: Option<String>,
    pub sender: String,
}

/// The events a source adds at the end or in the middle of a timeline: the new messages (not the first `Reset`, not
/// older ones put in front).
fn arrivals(diffs: &[TimelineDiff]) -> impl Iterator<Item = &EventItem> {
    let items = diffs.iter().flat_map(|d| match d {
        TimelineDiff::Append(items) => items.iter().collect::<Vec<_>>(),
        TimelineDiff::Insert { item, .. } => vec![item],
        _ => vec![],
    });
    items.filter_map(|i| match i {
        TimelineItem::Event(e) => Some(&**e),
        TimelineItem::DayDivider(_) => None,
    })
}

/// What a refusal that came late from an earlier connection says when its text is not given back (#1532): the window holds no such message as given to it, so the text is
/// in its box already or waits in the list of messages that wait (CHAT-575).
const LATE_REFUSAL: &str = "An earlier message was not sent. Its text is in its box or in the list of messages that wait.";

/// One signed-in account at run time.
pub struct AccountRt {
    pub entry: ChatAccountEntry,
    /// None: no connection could be made, `problem` says why
    source: Option<Box<dyn ChatSource>>,
    pub problem: Option<String>,
    pub info: AccountInfo,
    /// the devices, the verification and the recovery key of the account (CHAT-300)
    pub trust: super::trust::TrustRt,
    pub rooms: RoomList,
    pub timelines: HashMap<TimelineId, TimelineState>,
    /// the rooms whose notification mode was asked to change (CHAT-530), with the mode asked for: "Saving…" until the
    /// list of rooms reports it
    pub notify_saving: HashMap<String, NotifyMode>,
    /// the rooms whose favourite mark was asked to change (CHAT-543), with what was asked for: "Saving…" until the list of rooms
    /// reports the tag
    pub favourite_saving: HashMap<String, bool>,
    /// the account's client is being built again because `chat_exclude_insecure_devices` changed (CHAT-516), since this time of
    /// the window's clock: a task of the busy registry until the client says it is done (CHAT-529)
    pub rebuilding: Option<f64>,
    /// the messages and files given to this account's source that it has not yet said are in its stored send queue (CHAT-509): what a close waits for. It goes with the account
    /// (`sync_accounts`) and starts at 0 with a new source (`attach`), because the confirmation of a source that is gone never comes (#1518). Only a notice of this very
    /// connection lowers it: one of an earlier connection arrives as `ChatUpdate::Earlier` and never does (#1532)
    pub(crate) in_flight: usize,
}

impl AccountRt {
    /// The account's new state: a client that syncs again ends the window's "Applying the setting…".
    fn take_info(&mut self, info: AccountInfo) {
        if info.sync == SyncState::Syncing {
            self.rebuilding = None;
        }
        self.info = info;
    }
}

impl AccountRt {
    fn send(&mut self, cmd: ChatCommand) {
        if let Some(s) = self.source.as_mut() {
            s.command(cmd);
        }
    }

    /// Whether a source answers this account (a file is handed over only to one that does).
    fn has_source(&self) -> bool {
        self.source.is_some()
    }

    /// The state of the connection as the window shows it.
    pub fn sync(&self) -> SyncState {
        match &self.problem {
            Some(p) => SyncState::Error(p.clone()),
            None => self.info.sync.clone(),
        }
    }
}

/// What the person answers when closing the window with held messages (CHAT-509).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitAnswer {
    SendNow,
    Discard,
    Cancel,
}

pub struct ChatState {
    pub accounts: Vec<AccountRt>,
    pub media: MediaCache,
    /// the thread shown beside a room, by (account, room)
    pub open_threads: HashMap<(String, String), String>,
    /// messages for the person (toasts): errors of the source, a file saved
    pub messages: Vec<String>,
    /// controls drawn in the last frame, by name (for the UI tests)
    pub rects: Vec<(String, Rect)>,
    /// what the chat tab remembers between frames (scroll, heights)
    pub view: super::view::ViewMem,
    /// files being saved: the key of the picker's ask, and the bytes to write
    pub(crate) saves: HashMap<String, Arc<Vec<u8>>>,
    /// the settings' sign-in: what is typed, how far it is, the accounts the client has
    pub signin: SignInState,
    /// archiving into the vault: the selection, the consent prompt, what waits (CHAT-403)
    pub archive: super::archive::state::ArchiveState,
    /// messages to bring into view once their timeline has them (CHAT-419)
    pub(crate) jumps: Vec<super::jump::Jump>,
    /// the input boxes: one draft per room, in memory only (CHAT-502)
    pub composer: super::composer::Composer,
    /// the files of the boxes: the dialogs, the checks and the uploads (CHAT-524 to CHAT-529)
    pub files: files::Files,
    /// the messages that wait for their time, Undo and Send now (CHAT-509)
    pub hold: super::composer::hold::Hold,
    /// the window's clock in seconds (egui's `time`, set every frame): the hold, the typing notices and the receipts run on it
    pub clock: f64,
    /// typing notices (CHAT-518), and whether a box was drawn in the last frame (else the notice ends)
    pub(crate) typing: super::composer::typing::Typing,
    pub(crate) typing_drawn: bool,
    /// read receipts (CHAT-517)
    pub(crate) receipts: super::receipts::Receipts,
    /// the messages that could not leave when the session ended, kept in a plain owner-only file (CHAT-565)
    pub(crate) undelivered: super::undelivered::Undelivered,
    /// messages that wait for their account, and the question of an act that would delete something (CHAT-575)
    pub waiting: waiting::Waiting,
    /// the moment (of `scheduler::now`) by which the window has to be gone after "Send now" was answered: the one time budget of the leaving (CHAT-509)
    pub(crate) leave_by: Option<std::time::Instant>,
    /// the question that closing the window asks while messages are held (CHAT-509)
    pub(crate) quit: super::composer::hold::Quit,
    /// whether a room of the chat was drawn in the last frame (else no receipt is due, CHAT-517)
    pub(crate) receipt_drawn: bool,
    /// the question about a person whose identity changed that waits for the person's answer (CHAT-516): the account, the
    /// person and what was asked
    pub(crate) identity_ask: Option<(String, String, IdentityAction)>,
    /// the sending settings that the client was last told (CHAT-516, CHAT-517)
    policy_sent: SendPolicy,
    /// the client was told the sending settings once (a change after that rebuilds its clients, CHAT-516)
    policy_told: bool,
    /// the busy tasks of the notification mode being saved and of a client being rebuilt (CHAT-529), by what they are for
    settings_tasks: HashMap<String, crate::busy::Task>,
    ctx: Arc<Mutex<Option<egui::Context>>>,
    wake: Waker,
    /// the Matrix client (CHAT-150), started on first use when `real` allows it
    backend: Option<Arc<dyn RealBackend>>,
    backend_problem: Option<String>,
    /// The note and the button for the Matrix add-on that is not installed or is switched off (EXT-186): set every frame by the window, shown in the settings of the accounts.
    pub addon_note: Option<AddonNote>,
    /// this window may start the client: false in tests and screenshots, whose accounts are made up
    real: bool,
    /// `Restore` was sent: the accounts of earlier runs are on their way
    restored: bool,
    /// the made-up account starts with a device that is not verified (`--view chat-verify`, CHAT-300)
    pub demo_unverified: bool,
    /// the phone of the made-up account asks to verify this device (`--view chat-incoming`, CHAT-303)
    pub demo_incoming: bool,
    /// how long the fake source takes for each answer (the demo shows real-source timing in tests)
    pub demo_delay: Duration,
    /// the window has the focus (the app sets it every frame; a state without a window counts as focused)
    pub window_focused: bool,
    /// the new messages that should notify (CHAT-172): `take_arrivals` hands them to the notification center (CHAT-176)
    arrivals: Vec<Arrival>,
}

/// The strip of the message `id` that an answer was for: from the timeline when it is loaded there, else without its text.
fn answered_message(timeline: Option<&TimelineState>, id: String) -> super::composer::reply::ReplyOf {
    let found = timeline.into_iter().flat_map(|t| t.items.iter()).find_map(|i| match i {
        TimelineItem::Event(e) if e.event_id == id => super::composer::reply::reply_to(e),
        _ => None,
    });
    found.unwrap_or(super::composer::reply::ReplyOf { event: id, sender: "a message".into(), preview: String::new() })
}

impl ChatState {
    /// The window's context is not known yet: `set_ctx` gives it, and the sources' waker repaints it.
    pub fn new() -> ChatState {
        let cell: Arc<Mutex<Option<egui::Context>>> = Arc::default();
        let wake: Waker = {
            let cell = cell.clone();
            Arc::new(move || {
                if let Some(c) = cell.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    c.request_repaint();
                }
            })
        };
        ChatState {
            accounts: vec![],
            media: MediaCache::new(super::media::MAX_BYTES, wake.clone()),
            open_threads: HashMap::new(),
            messages: vec![],
            rects: vec![],
            view: Default::default(),
            saves: HashMap::new(),
            signin: SignInState::default(),
            archive: Default::default(),
            jumps: vec![],
            composer: Default::default(),
            files: Default::default(),
            hold: Default::default(),
            clock: 0.0,
            typing: Default::default(),
            typing_drawn: false,
            receipts: Default::default(),
            undelivered: super::undelivered::Undelivered::none(),
            waiting: Default::default(),
            leave_by: None,
            quit: Default::default(),
            receipt_drawn: false,
            identity_ask: None,
            policy_sent: SendPolicy::default(),
            policy_told: false,
            settings_tasks: HashMap::new(),
            ctx: cell,
            wake,
            backend: None,
            backend_problem: None,
            addon_note: None,
            real: false,
            restored: false,
            demo_unverified: false,
            demo_incoming: false,
            demo_delay: Duration::ZERO,
            window_focused: true,
            arrivals: vec![],
        }
    }

    /// Let this window start the Matrix client (the real application does; tests and screenshots do not, so they
    /// never touch the accounts of the person who runs them).
    pub fn with_real(mut self, real: bool) -> ChatState {
        self.real = real;
        // only the Shale that holds the lock of the single instance reads, writes or removes the file (a second one would restore the same messages)
        if super::undelivered::keeps(real, crate::instance::is_owner()) {
            self.undelivered = super::undelivered::Undelivered::system();
        }
        self
    }

    /// Give this window the made-up client (`--view chat-settings`, CHAT-151): the settings can be shown and tried without a server.
    pub fn with_demo_client(mut self) -> ChatState {
        self.backend = Some(Arc::new(super::fake::DemoBackend::new(self.wake.clone())));
        self.real = true;
        self
    }

    /// The client of this window, started the first time it is asked for. The reason when there is none.
    fn backend(&mut self) -> Result<Arc<dyn RealBackend>, String> {
        if let Some(b) = &self.backend {
            return Ok(b.clone());
        }
        if let Some(p) = &self.backend_problem {
            return Err(p.clone());
        }
        let started = if self.real { crate::extension::chat::start(self.wake.clone()) } else { Err(NOT_STARTED.to_string()) };
        match started {
            Ok(b) => {
                self.backend = Some(b.clone());
                Ok(b)
            }
            Err(e) => {
                self.backend_problem = Some(e.clone());
                Err(e)
            }
        }
    }

    /// Is there a client the settings can sign in with? (Starts it when the window may.)
    pub fn has_backend(&mut self) -> bool {
        self.backend().is_ok()
    }

    /// Why there is no client, once that is known.
    pub fn backend_problem(&self) -> Option<&str> {
        self.backend_problem.as_deref()
    }

    /// Send the client a command of the settings (nothing happens without a client).
    pub fn account_cmd(&mut self, cmd: AccountCmd) {
        if let Ok(b) = self.backend() {
            b.account(cmd);
        }
    }

    /// Every frame: start the client and ask it for the accounts of earlier runs (once), and collect what it
    /// said about the accounts. The settings file has to change as the result says.
    pub fn pump_accounts(&mut self) -> Vec<Change> {
        if !self.real {
            return vec![];
        }
        let Ok(b) = self.backend() else { return vec![] };
        if !self.restored {
            self.restored = true;
            b.account(AccountCmd::Restore);
        }
        b.poll_accounts().into_iter().flat_map(|e| self.signin.handle(e)).collect()
    }

    pub fn set_ctx(&self, ctx: &egui::Context) {
        *self.ctx.lock().unwrap_or_else(|e| e.into_inner()) = Some(ctx.clone());
    }

    pub fn account(&self, id: &str) -> Option<&AccountRt> {
        self.accounts.iter().find(|a| a.entry.id == id)
    }

    /// The trust of an account, for the dialogs.
    pub fn account_trust_mut(&mut self, id: &str) -> Option<&mut super::trust::TrustRt> {
        self.account_mut(id).map(|a| &mut a.trust)
    }

    fn account_mut(&mut self, id: &str) -> Option<&mut AccountRt> {
        self.accounts.iter_mut().find(|a| a.entry.id == id)
    }

    /// Make the runtimes match the settings: a new entry gets its source, a removed one is dropped
    /// with its source (the fake source's thread ends), and the order is the settings' (CHAT-104).
    /// An account that is not in the list any more loses nothing it holds (CHAT-575): the list also shrinks when the settings file is edited, damaged, rolled back
    /// or synced. Only the person's own removal deletes (`account_removed`).
    pub fn sync_accounts(&mut self, entries: &[ChatAccountEntry]) {
        let gone: Vec<String> = self.accounts.iter().filter(|a| !entries.iter().any(|e| e.id == a.entry.id)).map(|a| a.entry.id.clone()).collect();
        for id in &gone {
            self.media.forget_account(id);
            self.receipts.forget_account(id);
            self.drop_out(id);
            self.files.forget_account(id);
        }
        // (the question about an account that is not listed any more is over: nothing is deleted)
        if self.waiting.removal.as_ref().is_some_and(|r| !entries.iter().any(|e| e.id == r.account)) {
            self.waiting.removal = None;
        }
        self.accounts.retain(|a| entries.iter().any(|e| e.id == a.entry.id));
        for e in entries {
            match self.accounts.iter_mut().find(|a| a.entry.id == e.id) {
                Some(a) => a.entry = e.clone(),
                None => {
                    let source: Result<Box<dyn ChatSource>, String> = if e.demo { Ok(Box::new(FakeSource::new(self.demo_data(), self.wake.clone(), self.demo_delay))) } else { self.backend().map(|b| b.connect(e)) };
                    self.attach(e.clone(), source);
                }
            }
        }
        self.accounts.sort_by_key(|a| entries.iter().position(|e| e.id == a.entry.id));
        // (the same Matrix user signed in again under a new id: the text typed in the old boxes moves along)
        self.follow_users();
        self.flush_undelivered();
    }

    /// Send what is typed in the box of a room (CHAT-502, CHAT-501): the window asks for it when the person presses the
    /// key or Send. The message is **held** for the undo window (CHAT-509) and handed to the source when its time is up
    /// (`tick_hold`); with a hold of 0 seconds it goes now. True when a message was taken out of the box.
    pub fn send_message(&mut self, b: impl Into<super::composer::BoxRef>) -> bool {
        let b = b.into();
        let chat = &b.chat;
        // the box's own gate (CHAT-502, CHAT-514, CHAT-536): a box that is off sends nothing
        let Some((encryption, off)) = super::composer::box_gate(self, &b) else { return false };
        if let super::composer::Availability::Off(why) = off {
            self.messages.push(why);
            return false;
        }
        let Some(taken) = self.composer.take(&b) else { return false };
        // (the files of the links were confirmed one by one before this, `send_box`: they have their own uploads)
        let Some(message) = taken.message else { return true };
        let seconds = self.composer.settings.undo_seconds.min(super::composer::hold::MAX_SECONDS);
        let held =
            super::composer::hold::Held { chat: chat.clone(), message, text: taken.text, edit: taken.edit, reply: taken.reply, thread: b.thread.clone(), encrypted: encryption == Encryption::Encrypted, due: self.clock + f64::from(seconds) };
        self.hold.push(held);
        if seconds == 0 {
            self.tick_hold();
        }
        true
    }

    /// Hand over the held messages whose time is up, in the order they were typed (CHAT-509). A message that cannot be
    /// handed over is **not lost**: it goes back to the box with the reason.
    pub fn tick_hold(&mut self) {
        for held in self.hold.due(self.clock) {
            match self.hand_over(&held) {
                Ok(()) => {
                    let who = self.who(&held.chat);
                    self.undelivered.handed(&held, who);
                }
                Err(why) => {
                    let who = self.who(&held.chat);
                    self.undelivered.not_handed(&held, who);
                    self.put_back_held(&held);
                    self.messages.push(format!("{why} Your message is back in the box."));
                }
            }
        }
        // (the same tick of the frame: the deletions that were asked for, CHAT-534)
        self.tick_deleting();
    }

    /// Give a message to the account's source (CHAT-510). Refused, with the reason in words, when the account's client is
    /// gone, or the room is not encrypted any more although it was when the message was typed (CHAT-514).
    fn hand_over(&mut self, held: &super::composer::hold::Held) -> Result<(), String> {
        let a = self.account_mut(&held.chat.account).ok_or("This account is gone.")?;
        if a.source.is_none() || a.problem.is_some() {
            return Err("This account is not connected.".into());
        }
        match a.rooms.get(&held.chat.room).map(|r| r.encryption) {
            None => return Err("This room is gone.".into()),
            Some(Encryption::Plain) if held.encrypted => return Err("The room is no longer encrypted.".into()),
            Some(Encryption::Unknown) => return Err("This device cannot tell whether the room is encrypted.".into()),
            Some(_) => {}
        }
        let (room, message) = (held.chat.room.clone(), held.message.clone());
        let timeline = held.boxref().timeline();
        a.in_flight += 1;
        a.send(match (&held.edit, &held.reply, &held.thread) {
            (Some(of), ..) => ChatCommand::Edit { timeline, item: of.event.clone(), message },
            (None, Some(of), _) => ChatCommand::Reply { timeline, to: of.event.clone(), message },
            (None, None, Some(root)) => ChatCommand::SendThread { room, root: root.clone(), message },
            (None, None, None) => ChatCommand::Send { room, message },
        });
        Ok(())
    }

    /// The window was asked to close (CHAT-509): with held messages it asks first, "N messages are waiting to be sent:
    /// Send now, Discard, Cancel". True when the window may close now.
    pub fn close_requested(&mut self) -> bool {
        use super::composer::hold::Quit;
        match self.quit {
            Quit::Leaving(_) => true,
            _ if self.hold.is_empty() && self.files.unqueued() == 0 => true,
            _ => {
                self.quit = Quit::Asking;
                false
            }
        }
    }

    /// The answer to the question of quitting: Send now hands the messages over and the window closes a moment later,
    /// Discard drops them and closes, Cancel stays.
    pub fn answer_quit(&mut self, answer: QuitAnswer) {
        use super::composer::hold::{Quit, LEAVE_AFTER};
        match answer {
            QuitAnswer::SendNow => {
                // the file first: a forced end can come at any moment after the messages are handed over (CHAT-565)
                self.keep_undelivered();
                self.leave_by.get_or_insert_with(|| crate::scheduler::now() + Duration::from_secs_f64(LEAVE_AFTER));
                self.hold.send_all_now();
                self.tick_hold();
                self.quit = Quit::Leaving(self.clock + LEAVE_AFTER);
            }
            QuitAnswer::Discard => {
                self.hold.discard_all();
                self.files.uploads.retain(|u| u.is_given());
                self.quit = Quit::Leaving(self.clock);
            }
            QuitAnswer::Cancel => self.quit = Quit::No,
        }
    }

    /// How many messages and files the sources of the listed accounts have been given and have not yet confirmed (CHAT-509). An account that is gone takes its part away
    /// (its confirmation never comes, #1518); one that is listed keeps it, whatever its state.
    pub(crate) fn in_flight(&self) -> usize {
        self.accounts.iter().map(|a| a.in_flight).sum()
    }

    /// Every held message and every file has been given to the client and the client has put it in its stored send queue: what the end of a session waits for (DATA-038).
    pub fn all_handed_over(&self) -> bool {
        self.hold.is_empty() && self.in_flight() == 0 && self.files.unqueued() == 0
    }

    /// The window that is leaving (after Send now or Discard) may close now: every message that was handed over is in the
    /// stored send queue, or the fallback time is up (CHAT-509).
    pub fn may_close(&self) -> bool {
        matches!(self.quit, super::composer::hold::Quit::Leaving(at) if (self.in_flight() == 0 && self.files.unqueued() == 0) || self.clock >= at)
    }

    /// Undo of a held message (CHAT-509): its text is back in the box where it was; nothing has left the device.
    pub fn undo_held(&mut self, index: usize) {
        if let Some(held) = self.hold.undo(index) {
            self.put_back_held(&held);
        }
    }

    /// A held message goes back to its box: a new message as text, an edit in edit mode (CHAT-533).
    fn put_back_held(&mut self, held: &super::composer::hold::Held) {
        let b = held.boxref();
        match (&held.edit, &held.reply) {
            (Some(of), _) => self.composer.put_back_edit(&b, of.clone(), &held.text),
            (None, Some(of)) => self.composer.put_back_reply(&b, of.clone(), &held.text),
            (None, None) => self.composer.put_back(&b, &held.text),
        }
    }

    /// Begin to answer a message in a box (CHAT-535): the menu's Reply.
    pub fn begin_reply(&mut self, b: &super::composer::BoxRef, of: super::composer::reply::ReplyOf) {
        self.composer.begin_reply(b, of);
    }

    /// Open the thread of a message with the keyboard in its box (CHAT-536): the menu's Reply in thread. A message that has no
    /// thread is the root of one; its first reply makes it so.
    pub fn reply_in_thread(&mut self, chat: &ChatRef, root: &str) {
        self.open_thread(&chat.account, &chat.room, root);
        self.composer.focus_box(super::composer::BoxRef::thread(chat, root));
    }

    /// Toggle the account's own reaction on a message (CHAT-537): a click on a chip, the quick row or the picker. There is no
    /// hold and no question; the timeline shows the change as the SDK's local echo, a failure comes as a message.
    pub fn react(&mut self, timeline: &TimelineId, account: &str, item: &str, key: &str) {
        if let Some(a) = self.account_mut(account) {
            a.send(ChatCommand::React { timeline: timeline.clone(), item: item.into(), key: key.into() });
        }
    }

    /// Begin to edit an own message in a room's box (CHAT-533): the menu's Edit.
    pub fn begin_edit(&mut self, b: &super::composer::BoxRef, of: super::composer::edit::EditOf) {
        self.composer.begin_edit(b, of);
    }

    /// Ask for the deletion of an own message (CHAT-534): the dialog opens, and nothing is sent before it is confirmed.
    pub fn ask_delete(&mut self, chat: &ChatRef, event: &str) {
        self.composer.delete = Some(super::composer::edit::DeleteAsk { chat: chat.clone(), event: event.into(), reason: String::new(), fresh: true });
    }

    /// Delete an own message for everyone, after the dialog (CHAT-534). The item shows "Deleting…" until the sync brings the
    /// redaction. **Nothing is purged here**: the archive follows the redaction that comes back (CHAT-438), so a deletion
    /// that the server refuses purges nothing.
    pub fn delete_message(&mut self, chat: &ChatRef, event: &str, reason: Option<String>) {
        let now = self.clock;
        let Some(a) = self.account_mut(&chat.account) else { return };
        a.send(ChatCommand::Delete { room: chat.room.clone(), item: event.into(), reason });
        self.composer.deleting.insert(event.into(), now);
    }

    /// The deletions that the sync did not bring in time stop saying "Deleting…" and say so once (CHAT-534).
    pub fn tick_deleting(&mut self) {
        if self.composer.deleting.is_empty() {
            return;
        }
        // (a message that the timeline shows as deleted is done)
        let accounts = &self.accounts;
        let done = |e: &str| accounts.iter().flat_map(|a| a.timelines.values()).flat_map(|t| t.items.iter()).any(|i| matches!(i, TimelineItem::Event(x) if x.event_id == e && x.content == Content::Redacted));
        self.composer.deleting.retain(|e, _| !done(e));
        let now = self.clock;
        let gone: Vec<String> = self.composer.deleting.iter().filter(|(_, at)| now - **at > super::composer::edit::DELETING_FOR).map(|(e, _)| e.clone()).collect();
        for e in gone {
            self.composer.deleting.remove(&e);
            self.messages.push("A deletion did not come back from the server in two minutes: the message is still there. Try again, or check your connection.".into());
        }
    }

    /// The sending settings for the client (CHAT-516, CHAT-517): sent when they change, before the accounts start.
    pub fn set_policy(&mut self, policy: SendPolicy) {
        if !self.real || policy == self.policy_sent {
            return;
        }
        if let Ok(b) = self.backend() {
            b.account(AccountCmd::Policy(policy));
            self.policy_applied(policy);
        }
    }

    /// The client was given these sending settings (CHAT-516, CHAT-529). When `chat_exclude_insecure_devices` changed after
    /// the first time, every account's client is built again; that is a task of the busy registry (`chat-send-rebuild`)
    /// until the client syncs again (EXT-180) or two minutes have passed.
    pub fn policy_applied(&mut self, policy: SendPolicy) {
        let now = self.clock;
        if self.policy_told && policy.exclude_insecure != self.policy_sent.exclude_insecure {
            for a in self.accounts.iter_mut().filter(|a| a.has_source()) {
                a.rebuilding = Some(now);
            }
        }
        self.policy_told = true;
        self.policy_sent = policy;
    }

    /// Take back a message that has not reached the server (CHAT-510): the SDK's queue drops it.
    pub fn cancel_message(&mut self, account: &str, room: &str, item: &str) {
        if let Some(a) = self.account_mut(account) {
            a.send(ChatCommand::Cancel { room: room.into(), item: item.into() });
        }
    }

    /// Try a failed message again (CHAT-510).
    pub fn retry_message(&mut self, account: &str, room: &str, item: &str) {
        if let Some(a) = self.account_mut(account) {
            a.send(ChatCommand::Retry { room: room.into(), item: item.into() });
        }
    }

    /// Try the edit or the deletion of an own message again, which the send queue gave up on (#863, CHAT-533, CHAT-534).
    pub fn retry_change(&mut self, account: &str, timeline: &TimelineId, item: &str, kind: ChangeKind) {
        if let Some(a) = self.account_mut(account) {
            a.send(ChatCommand::RetryChange { timeline: timeline.clone(), item: item.into(), kind });
        }
    }

    /// Drop the edit or the deletion that the send queue gave up on (#863): the message shows what it said before. **The text the
    /// person typed is not lost without a word:** a discarded edit puts its text back in the box of that timeline, in edit mode
    /// (the way a refused edit does, CHAT-533), and says so; Cancel on the strip ends the edit.
    pub fn discard_change(&mut self, account: &str, timeline: &TimelineId, item: &str, kind: ChangeKind) {
        let typed = match kind {
            ChangeKind::Edit => self.accounts.iter().find(|a| a.entry.id == account).and_then(|a| a.timelines.get(timeline)).and_then(|t| {
                t.items.iter().find_map(|i| match i {
                    TimelineItem::Event(e) if e.event_id == item => match &e.content {
                        Content::Message(m) => Some(m.body.clone()),
                        _ => None,
                    },
                    _ => None,
                })
            }),
            ChangeKind::Delete => None,
        };
        let Some(a) = self.account_mut(account) else { return };
        a.send(ChatCommand::DiscardChange { timeline: timeline.clone(), item: item.into(), kind });
        self.composer.deleting.remove(item);
        if let Some(text) = typed {
            let b = super::composer::BoxRef { chat: ChatRef { account: account.into(), room: timeline.room.clone() }, thread: timeline.thread.clone() };
            self.composer.put_back_edit(&b, super::composer::edit::EditOf { event: item.into(), original: String::new() }, &text);
            self.messages.push("The edit was discarded: the message shows its earlier text again. Your new text is back in the box.".into());
        }
    }

    /// What the person decided about someone whose device or identity stopped a send (CHAT-516), after the dialog that named them.
    pub fn resolve_identity(&mut self, account: &str, user: &str, action: IdentityAction) {
        if let Some(a) = self.account_mut(account) {
            a.send(ChatCommand::ResolveIdentity { user: user.into(), action });
        }
    }

    /// The typing notices of this frame (CHAT-518): `focused` is the box that has the focus with its text, and whether a key changed it.
    pub fn typing_tick(&mut self, focused: Option<(&ChatRef, &str, bool)>) {
        let on = self.composer.settings.typing;
        let online = focused.is_some_and(|(c, ..)| self.account(&c.account).is_some_and(|a| a.problem.is_none() && matches!(a.info.sync, SyncState::Syncing | SyncState::Connecting)));
        let input = super::composer::typing::Input { on, focused: focused.map(|(c, ..)| c), text: focused.map_or("", |(_, t, _)| t), typed: focused.is_some_and(|(.., k)| k), online };
        for notice in self.typing.tick(&input, self.clock) {
            if let Some(a) = self.account_mut(&notice.chat.account) {
                a.send(ChatCommand::Typing { room: notice.chat.room, on: notice.typing });
            }
        }
    }

    /// The read receipt of this frame (CHAT-517): the room in front of the focused window, whether it is scrolled to its
    /// end, and what the setting says.
    pub fn receipt_tick(&mut self, room: Option<&ChatRef>, at_end: bool) {
        let mode = self.composer.settings.receipts;
        let last = room.and_then(|c| self.account(&c.account)?.timelines.get(&TimelineId::room(&c.room))).and_then(|t| {
            t.items.iter().rev().find_map(|i| match i {
                TimelineItem::Event(e) if e.send.is_none() => Some(e.event_id.clone()),
                _ => None,
            })
        });
        let shown = super::receipts::Shown { room: room.filter(|_| self.window_focused), at_end, last_event: last.as_deref() };
        if let Some((chat, public)) = self.receipts.tick(mode, &shown, self.clock) {
            if let Some(a) = self.account_mut(&chat.account) {
                a.send(ChatCommand::MarkRead { room: chat.room, public });
            }
        }
    }

    /// What the made-up account holds: a verified device, or one that is not (the views of the verification).
    fn demo_data(&self) -> FakeData {
        let data = FakeData::demo(crate::time::now());
        let data = if self.demo_incoming { data.with_incoming_request() } else { data };
        if self.demo_unverified {
            data.unverified()
        } else {
            data
        }
    }

    /// Start an account with this source (or the reason it has none).
    pub fn attach(&mut self, entry: ChatAccountEntry, source: Result<Box<dyn ChatSource>, String>) {
        // (a message that the old source did not confirm will not be confirmed by this one, CHAT-565)
        self.undelivered.source_replaced(&entry.id);
        self.accounts.retain(|a| a.entry.id != entry.id);
        let (source, problem) = match source {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(e)),
        };
        let info = AccountInfo { display_name: entry.display_name.clone(), ..Default::default() };
        self.accounts.push(AccountRt {
            entry,
            source,
            problem,
            info,
            trust: Default::default(),
            rooms: RoomList::default(),
            timelines: HashMap::new(),
            notify_saving: HashMap::new(),
            favourite_saving: HashMap::new(),
            rebuilding: None,
            in_flight: 0,
        });
    }

    /// Collect what the sources delivered and apply it. True when anything came.
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        let focused = self.window_focused;
        // what became of the messages, edits and files given to a source, by the place of its account: handled after the loop (`outcome`)
        let mut outcomes: Vec<(usize, ChatUpdate)> = Vec::new();
        for (n, a) in self.accounts.iter_mut().enumerate() {
            let Some(src) = a.source.as_mut() else { continue };
            for u in src.poll() {
                any = true;
                match u {
                    // the account's client that is built again (the key recipient strategy changed, CHAT-516) syncs again: the add-on opens the open timelines again
                    // itself, and its next state of the account that syncs ends the window's "Applying the setting…" (EXT-180)
                    ChatUpdate::Account(i) => a.take_info(i),
                    ChatUpdate::Trust(t) => a.trust.apply(t),
                    ChatUpdate::Rooms(d) => {
                        a.rooms.apply(d);
                        // the subscription reports the mode: the change is done (a room that is gone is not waited for)
                        let rooms = &a.rooms;
                        a.notify_saving.retain(|room, mode| rooms.get(room).is_some_and(|r| r.notify != *mode));
                        // the same for the favourite tag (CHAT-543)
                        a.favourite_saving.retain(|room, on| rooms.get(room).is_some_and(|r| r.favourite != *on));
                    }
                    ChatUpdate::FavouriteFailed { room, why } => {
                        a.favourite_saving.remove(&room);
                        let name = a.rooms.get(&room).map_or(room, |r| r.name.clone());
                        self.messages.push(format!("{}: {name} was not changed in your favourites. {why}", a.entry.user_id));
                    }
                    ChatUpdate::NotifyModeFailed { room, why } => {
                        a.notify_saving.remove(&room);
                        let name = a.rooms.get(&room).map_or(room, |r| r.name.clone());
                        self.messages.push(format!("{}: The notification setting of {name} was not changed. {why}", a.entry.user_id));
                    }
                    // an update for a timeline the window closed is dropped
                    ChatUpdate::Timeline { id, diffs } => {
                        if let Some(t) = a.timelines.get_mut(&id) {
                            // a new message of an open room goes to the notification center when `should_notify` says so (CHAT-176)
                            if t.loaded && id.thread.is_none() {
                                let ctx = NotifyContext { user_id: &a.entry.user_id, display_name: &a.info.display_name, keywords: &[], room_open: true, window_focused: focused };
                                if let Some(room) = a.rooms.get(&id.room) {
                                    for e in arrivals(&diffs).filter(|e| should_notify(room, e, &ctx)) {
                                        let (account, account_name) = (a.entry.id.clone(), a.entry.display_name.clone());
                                        self.arrivals.push(Arrival { account, account_name, room: id.room.clone(), room_name: room.name.clone(), event: e.event_id.clone(), thread: e.thread_root.clone(), sender: e.sender.name.clone() });
                                    }
                                }
                            }
                            t.apply(diffs);
                            // news for a room that is archived automatically (CHAT-409)
                            if a.entry.auto_archive.iter().any(|r| r.room == id.room) {
                                self.archive.dirty.insert(ChatRef { account: a.entry.id.clone(), room: id.room.clone() });
                            }
                        }
                    }
                    ChatUpdate::Pagination { id, state } => {
                        if let Some(t) = a.timelines.get_mut(&id) {
                            t.pagination = state;
                        }
                    }
                    ChatUpdate::Media { key, result } => self.media.store(&a.entry.id, &key, result),
                    ChatUpdate::ArchiveFile { key, result } => self.archive.files.arrived(&a.entry.id, &key, result),
                    ChatUpdate::ArchiveTouched { room, events } => self.archive.follow.touched(&a.entry.id, &room, events),
                    ChatUpdate::KeysArrived { rooms } => self.archive.follow.keys_arrived(&a.entry.id, rooms, std::time::Instant::now()),
                    ChatUpdate::ArchiveEvents { events, .. } => self.archive.follow.answered(&a.entry.id, events),
                    ChatUpdate::Error(e) => self.messages.push(format!("{}: {e}", a.entry.user_id)),
                    // what became of a message, an edit or a file given to the source (CHAT-509, CHAT-510, CHAT-528, CHAT-533), and of an earlier connection's (#1532): after the loop
                    u @ (ChatUpdate::Queued { .. }
                    | ChatUpdate::NotSent { .. }
                    | ChatUpdate::NotSentIn { .. }
                    | ChatUpdate::FileQueued { .. }
                    | ChatUpdate::FileNotSent { .. }
                    | ChatUpdate::EditNotSent { .. }
                    | ChatUpdate::Earlier(_)
                    | ChatUpdate::ConnectionOver { .. }) => outcomes.push((n, u)),
                    ChatUpdate::UploadLimit(limit) => {
                        self.files.limits.insert(a.entry.id.clone(), limit);
                    }
                    // a deletion that was refused: the message stays, in words (CHAT-534)
                    ChatUpdate::DeleteFailed { item, why, .. } => {
                        self.composer.deleting.remove(&item);
                        self.messages.push(format!("{}: {why}", a.entry.user_id));
                    }
                }
            }
        }
        for (n, u) in outcomes {
            self.outcome(n, u);
        }
        self.after_updates();
        any
    }

    /// What follows the updates of the clients: the jumps that can be done now, and the messages that could not leave: what a client confirmed or refused goes
    /// to their file, and the file of the last run goes back to its boxes (CHAT-565).
    fn after_updates(&mut self) {
        self.resolve_jumps();
        self.flush_undelivered();
        self.restore_undelivered();
    }

    /// What became of a message, an edit or a file given to the source of the account at place `n` (CHAT-509, CHAT-510, CHAT-528, CHAT-533): the notice of **this** connection
    /// confirms it (the count of the close and the file of the kept messages, CHAT-565) or returns its text to its box with the reason. A notice of an **earlier** connection
    /// ([`ChatUpdate::Earlier`], #1532) confirms nothing and never touches the count or an entry of this one: a late refusal returns its text only when the window still holds
    /// that message as given to an earlier connection (`Undelivered::refused_earlier`); with none the text is already in its box or waits (CHAT-575), and only the reason is shown.
    /// Nothing else is ever wrapped in `Earlier`; if it were, it is ignored. `ChatUpdate::ConnectionOver` freezes the entries as a swap does and keeps the count of what the source still holds.
    fn outcome(&mut self, n: usize, u: ChatUpdate) {
        if let ChatUpdate::ConnectionOver { held_messages, held_files } = u {
            // the connection is over (#1532): what was handed over to it is in doubt, as when the source is replaced; what the source still holds is waited for
            let a = &mut self.accounts[n];
            a.in_flight = a.in_flight.min(held_messages + held_files);
            self.undelivered.connection_over(&a.entry.id, held_messages);
            return;
        }
        let (earlier, u) = match u {
            ChatUpdate::Earlier(inner) => (true, *inner),
            u => (false, u),
        };
        let a = &mut self.accounts[n];
        let (account, user) = (a.entry.id.clone(), a.entry.user_id.clone());
        if !earlier && matches!(u, ChatUpdate::Queued { .. } | ChatUpdate::FileQueued { .. } | ChatUpdate::FileNotSent { .. } | ChatUpdate::EditNotSent { .. } | ChatUpdate::NotSentIn { .. } | ChatUpdate::NotSent { .. }) {
            a.in_flight = a.in_flight.saturating_sub(1);
        }
        // whether the text of a refusal goes back to its box: always for this connection's, for an earlier one only with a frozen entry (#1532)
        let back = |undelivered: &mut super::undelivered::Undelivered, room: &str, body: &str| {
            if earlier {
                undelivered.refused_earlier(&account, room, body)
            } else {
                undelivered.refused(&account, room, body);
                true
            }
        };
        match u {
            ChatUpdate::Queued { room } if !earlier => self.undelivered.queued(&account, &room),
            ChatUpdate::FileNotSent { room, name, why } => {
                // (an earlier connection's refusal of a file says so and nothing else: it could hit the upload of this one that has the same name)
                if !earlier {
                    self.files.not_sent(&account, &room, &name);
                }
                self.messages.push(format!("{user}: {name} was not sent: {why}"));
            }
            // an edit the SDK did not take: back in the box, in edit mode (CHAT-533)
            ChatUpdate::EditNotSent { timeline, item, message, why } => {
                if back(&mut self.undelivered, &timeline.room, &message.body) {
                    // (back in the box it came from: the room's, or the thread's panel, #871)
                    let b = super::composer::BoxRef { chat: ChatRef { account, room: timeline.room }, thread: timeline.thread };
                    self.composer.put_back_edit(&b, super::composer::edit::EditOf { event: item, original: String::new() }, &message.body);
                    self.messages.push(format!("{user}: {why} Your edit is back in the box."));
                } else {
                    self.messages.push(format!("{user}: {why} {LATE_REFUSAL}"));
                }
            }
            // a reply or a message of a thread's box that the send queue could not take: back in its box, with its strip
            ChatUpdate::NotSentIn { timeline, reply, message, why } => {
                if back(&mut self.undelivered, &timeline.room, &message.body) {
                    let b = super::composer::BoxRef { chat: ChatRef { account, room: timeline.room.clone() }, thread: timeline.thread.clone() };
                    let known = reply.map(|id| answered_message(self.accounts[n].timelines.get(&timeline), id));
                    match known {
                        Some(of) => self.composer.put_back_reply(&b, of, &message.body),
                        None => self.composer.put_back(&b, &message.body),
                    }
                    self.messages.push(format!("{user}: {why} Your message is back in the box."));
                } else {
                    self.messages.push(format!("{user}: {why} {LATE_REFUSAL}"));
                }
            }
            // a message the send queue could not take: back in its box, with the reason (CHAT-509, CHAT-510)
            ChatUpdate::NotSent { room, message, why } => {
                if back(&mut self.undelivered, &room, &message.body) {
                    self.composer.put_back(&ChatRef { account, room }, &message.body);
                    self.messages.push(format!("{user}: {why} Your message is back in the box."));
                } else {
                    self.messages.push(format!("{user}: {why} {LATE_REFUSAL}"));
                }
            }
            // a confirmation (a file's, a message's) only counted above; an earlier connection's confirms nothing; anything else is not an outcome
            _ => {}
        }
    }

    /// The messages that should notify (CHAT-172) since the last call.
    pub fn take_arrivals(&mut self) -> Vec<Arrival> {
        std::mem::take(&mut self.arrivals)
    }

    /// Start the timeline of a room (once); its items arrive with `poll`.
    pub fn open_room(&mut self, account: &str, room: &str) {
        let id = TimelineId::room(room);
        if let Some(a) = self.account_mut(account).filter(|a| !a.timelines.contains_key(&id)) {
            a.timelines.insert(id, TimelineState::default());
            a.send(ChatCommand::OpenRoom { room: room.into() });
        }
    }

    /// Change a room's notification mode (CHAT-530): the room says "Saving…" until the list of rooms reports the mode. The
    /// mode it already has, and a room that is being saved, ask for nothing.
    pub fn set_notify_mode(&mut self, account: &str, room: &str, mode: NotifyMode) {
        let Some(a) = self.account_mut(account) else { return };
        if a.notify_saving.contains_key(room) || a.rooms.get(room).is_none_or(|r| r.notify == mode) {
            return;
        }
        a.notify_saving.insert(room.into(), mode);
        a.send(ChatCommand::SetNotifyMode { room: room.into(), mode });
    }

    /// Mark a room as a favourite or take the mark off (CHAT-543): the room says "Saving…" until the list of rooms reports the
    /// tag. What the room is already, a room that is being saved, a space and a room that is not there ask for nothing.
    pub fn set_favourite(&mut self, account: &str, room: &str, on: bool) {
        let Some(a) = self.account_mut(account) else { return };
        if a.favourite_saving.contains_key(room) || a.rooms.get(room).is_none_or(|r| r.favourite == on || r.kind == RoomKind::Space) {
            return;
        }
        a.favourite_saving.insert(room.into(), on);
        a.send(ChatCommand::SetFavourite { room: room.into(), on });
    }

    /// Open a dialog of an account's trust (CHAT-301, CHAT-305): the list of the account's devices is asked for too.
    pub fn open_trust_dialog(&mut self, account: &str, dialog: super::trust::Dialog) {
        let Some(a) = self.account_mut(account) else { return };
        a.trust.dialog = dialog;
        a.send(ChatCommand::Trust(super::trust::TrustCmd::ListDevices));
    }

    /// Ask the account's source for something of its trust. A recovery key goes out as it is typed and the field is
    /// emptied (CHAT-305).
    pub fn trust_cmd(&mut self, account: &str, cmd: super::trust::TrustCmd) {
        let Some(a) = self.account_mut(account) else { return };
        use super::trust::{Recover, TrustCmd, Verify};
        match &cmd {
            TrustCmd::Recover(_) => a.trust.recover = Recover::Working,
            TrustCmd::Request { .. } => {
                a.trust.verify = Verify::Waiting { device: "your other device".into() };
                a.trust.dialog = super::trust::Dialog::None;
            }
            _ => {}
        }
        a.send(ChatCommand::Trust(cmd));
    }

    #[cfg(test)]
    pub fn timeline(&self, account: &str, id: &TimelineId) -> Option<&TimelineState> {
        self.account(account)?.timelines.get(id)
    }

    /// Show a thread beside the room.
    pub fn open_thread(&mut self, account: &str, room: &str, root: &str) {
        let id = TimelineId::thread(room, root);
        let Some(a) = self.account_mut(account) else { return };
        let fresh = !a.timelines.contains_key(&id);
        a.timelines.entry(id).or_default();
        if fresh {
            a.send(ChatCommand::OpenThread { room: room.into(), root: root.into() });
        }
        self.open_threads.insert((account.into(), room.into()), root.into());
    }

    pub fn close_thread(&mut self, account: &str, room: &str) {
        let Some(root) = self.open_threads.remove(&(account.to_string(), room.to_string())) else { return };
        let id = TimelineId::thread(room, &root);
        if let Some(a) = self.account_mut(account) {
            a.timelines.remove(&id);
            a.send(ChatCommand::CloseTimeline(id));
        }
    }

    /// Ask for older items of a timeline: only when it has its first items and no page is on its
    /// way or the start reached. True when it asked.
    pub fn paginate(&mut self, account: &str, id: &TimelineId) -> bool {
        let Some(a) = self.account_mut(account) else { return false };
        match a.timelines.get_mut(id) {
            Some(t) if t.loaded && t.pagination == Pagination::Idle => {
                t.pagination = Pagination::Loading;
                a.send(ChatCommand::Paginate(id.clone()));
                true
            }
            _ => false,
        }
    }

    /// Where a media file is, asking the source the first time it is not here (a thumbnail that
    /// comes into view).
    pub fn media_state(&mut self, account: &str, key: &MediaKey) -> MediaState {
        let (state, ask) = self.media.lookup(account, key);
        if ask {
            self.ask_media(account, key);
        }
        state
    }

    /// Ask the source for the files of the automatic archive that are next in the queue: no more than the
    /// bound allows are on their way (CHAT-421). An account that is not connected fails its files in words.
    pub fn pump_archive_files(&mut self) {
        for (chat, key, max) in self.archive.files.next_fetches() {
            match self.account_mut(&chat.account).filter(|a| a.source.is_some()) {
                Some(a) => a.send(ChatCommand::ArchiveFile(key, max)),
                None => self.archive.files.not_sent(&chat, &key, "The account is not connected."),
            }
        }
    }

    /// What the archive asks of the sources to follow the server (CHAT-438): the accounts that are connected and have the
    /// consent are looked at, and what [`follow::Follow::plan`](super::archive::follow::Follow::plan) asks is sent.
    pub fn pump_archive_follow(&mut self, io: &dyn super::archive::NoteIo) {
        let accounts: Vec<super::archive::follow::Acct> = self.accounts.iter().map(|a| super::archive::follow::Acct { entry: &a.entry, ready: a.source.is_some() && a.info.sync == SyncState::Syncing }).collect();
        let asks = self.archive.follow.plan(io, &accounts, std::time::Instant::now());
        for (account, command) in asks {
            if let Some(a) = self.account_mut(&account) {
                a.send(command);
            }
        }
    }

    /// Send the source the request for a file the cache has just marked as on its way.
    pub fn ask_media(&mut self, account: &str, key: &MediaKey) {
        if let Some(a) = self.account_mut(account) {
            a.send(ChatCommand::FetchMedia(key.clone()));
        }
    }

    /// Ask for a file after a click on Download (a failed one is asked again).
    pub fn fetch_media(&mut self, account: &str, key: &MediaKey) {
        self.media.retry(account, key);
        self.media_state(account, key);
    }

    /// Ask where to save a file that is in the cache (the one file picker, PICK-001).
    pub fn start_save(&mut self, ctx: &egui::Context, account: &str, att: &Attachment, bytes: Arc<Vec<u8>>) {
        let key = format!("chat-save:{account}:{}", att.source.0);
        crate::file_picker::ask(ctx, &key, crate::file_picker::Request::save("Save file", &att.name));
        self.saves.insert(key, bytes);
    }

    /// Copy the files whose picker has answered. Called every frame.
    pub fn take_saves(&mut self, ctx: &egui::Context, vault_root: Option<&std::path::Path>) {
        let keys: Vec<String> = self.saves.keys().cloned().collect();
        for k in keys {
            if let Some(dest) = crate::file_picker::take(ctx, &k).and_then(|p| p.paths.into_iter().next()) {
                self.complete_save(&k, &dest, vault_root);
            }
        }
    }

    /// Write the file where the person chose: the one place decrypted content reaches a disk, by their own choice. Nothing goes to the server.
    /// The file the person picked may be one that exists: it is replaced in one step (DATA-004, CHAT-402), so a write that fails halfway
    /// (a full disk, a closed folder) leaves the old file as it was, and no temporary file stays. The write is the one of an export of a note
    /// (`vault::write_export`, SEC-047): inside the open vault (`vault_root`) no link on the way is followed, one is an error and nothing is
    /// written behind it; outside it the place is the person's own and a link they keep at the file itself (a dotfile manager, a synced folder)
    /// is followed and stays a link. A file that exists keeps its permissions, a new one gets the usual default (not owner-only: the person
    /// chose where it goes and may share it).
    pub fn complete_save(&mut self, key: &str, dest: &std::path::Path, vault_root: Option<&std::path::Path>) {
        let Some(bytes) = self.saves.remove(key) else { return };
        self.messages.push(match crate::vault::write_export(vault_root.unwrap_or(std::path::Path::new("")), dest, bytes.as_slice()) {
            Ok(_) => format!("Saved {}", dest.display()),
            Err(e) => format!("Could not save {}: {e}", dest.display()),
        });
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// A source the test drives: it logs the commands and hands out the updates put into it.
    #[derive(Clone, Default)]
    pub struct Script {
        pub commands: Arc<Mutex<Vec<ChatCommand>>>,
        pub updates: Arc<Mutex<Vec<ChatUpdate>>>,
    }

    impl Script {
        pub fn push(&self, u: ChatUpdate) {
            self.updates.lock().unwrap().push(u);
        }
        pub fn commands(&self) -> Vec<ChatCommand> {
            self.commands.lock().unwrap().clone()
        }
    }

    impl ChatSource for Script {
        fn command(&mut self, cmd: ChatCommand) {
            self.commands.lock().unwrap().push(cmd);
        }
        fn poll(&mut self) -> Vec<ChatUpdate> {
            std::mem::take(&mut *self.updates.lock().unwrap())
        }
    }

    /// A client the test drives: it logs the commands of the settings and hands out the events put into it; the
    /// source of each account is a [`Script`].
    #[derive(Clone, Default)]
    pub struct FakeBackend {
        pub commands: Arc<Mutex<Vec<AccountCmd>>>,
        pub events: Arc<Mutex<Vec<super::super::backend::AccountEvent>>>,
        pub script: Script,
        pub connected: Arc<Mutex<Vec<String>>>,
    }

    impl FakeBackend {
        pub fn push(&self, e: super::super::backend::AccountEvent) {
            self.events.lock().unwrap().push(e);
        }
        pub fn commands(&self) -> Vec<AccountCmd> {
            self.commands.lock().unwrap().clone()
        }
    }

    impl RealBackend for FakeBackend {
        fn account(&self, cmd: AccountCmd) {
            self.commands.lock().unwrap().push(cmd);
        }
        fn poll_accounts(&self) -> Vec<super::super::backend::AccountEvent> {
            std::mem::take(&mut *self.events.lock().unwrap())
        }
        fn connect(&self, entry: &ChatAccountEntry) -> Box<dyn ChatSource> {
            self.connected.lock().unwrap().push(entry.id.clone());
            Box::new(self.script.clone())
        }
    }

    impl ChatState {
        /// The waker the sources of this state call after they queued an update.
        pub fn waker(&self) -> Waker {
            self.wake.clone()
        }

        /// A window whose client is this one (and may be started: `real`).
        pub fn with_backend(mut self, backend: FakeBackend) -> ChatState {
            self.backend = Some(Arc::new(backend));
            self.real = true;
            self
        }
    }

    /// What a window without a running client says about a real account (CHAT-157).
    pub fn no_client() -> &'static str {
        super::NOT_STARTED
    }

    pub fn entry(n: &str) -> ChatAccountEntry {
        ChatAccountEntry { id: format!("matrix:@{n}:x"), user_id: format!("@{n}:x"), homeserver: "https://x".into(), display_name: n.to_uppercase(), ..Default::default() }
    }

    /// A state with one account whose source is a script.
    pub fn state_with(n: &str) -> (ChatState, Script) {
        let mut st = ChatState::new();
        let s = Script::default();
        st.attach(entry(n), Ok(Box::new(s.clone())));
        (st, s)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::chat::fake;
    use crate::chat::notify::NotifyMode;
    use crate::chat::rooms::room;
    use crate::chat::timeline::text_event;

    // spec: CHAT-101
    #[test]
    fn updates_are_applied_when_polled_and_unknown_timelines_are_ignored() {
        let (mut st, s) = state_with("ada");
        let id = st.accounts[0].entry.id.clone();
        assert!(!st.poll(), "nothing came");
        s.push(ChatUpdate::Account(AccountInfo { display_name: "Ada".into(), sync: SyncState::Syncing, trust: TrustState::Verified, avatar: None, backup: Default::default() }));
        s.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![room("!a", "A", RoomKind::Room, 5)])]));
        s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Reset(vec![text_event("$1", 1, "x")])] });
        assert!(st.poll());
        let a = st.account(&id).unwrap();
        assert_eq!((a.info.trust, a.sync()), (TrustState::Verified, SyncState::Syncing));
        assert!(a.rooms.get("!a").is_some());
        assert!(a.timelines.is_empty(), "nobody opened the room: its items are dropped");
        st.open_room(&id, "!a");
        s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Reset(vec![text_event("$1", 1, "x")])] });
        s.push(ChatUpdate::Error("rate limited".into()));
        st.poll();
        assert_eq!(st.timeline(&id, &TimelineId::room("!a")).unwrap().items.len(), 1);
        assert_eq!(st.messages, ["@ada:x: rate limited"]);
    }

    // spec: CHAT-172
    #[test]
    fn a_new_message_that_should_notify_is_handed_over_once_and_a_muted_room_or_a_watched_one_does_not() {
        let (mut st, s) = state_with("ada");
        let id = st.accounts[0].entry.id.clone();
        let room_id = "!r:x";
        let set = |s: &Script, mode: crate::chat::notify::NotifyMode| s.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { notify: mode, ..room(room_id, "R", RoomKind::Room, 5) })]));
        let new = |s: &Script, body: &str| s.push(ChatUpdate::Timeline { id: TimelineId::room(room_id), diffs: vec![TimelineDiff::Append(vec![text_event("$n", 9, body)])] });
        set(&s, NotifyMode::All);
        st.open_room(&id, room_id);
        st.window_focused = false;
        s.push(ChatUpdate::Timeline { id: TimelineId::room(room_id), diffs: vec![TimelineDiff::Reset(vec![text_event("$1", 1, "old")])] });
        st.poll();
        assert!(st.take_arrivals().is_empty(), "the first items of a timeline are not news");
        new(&s, "lunch?");
        st.poll();
        let got = st.take_arrivals();
        assert_eq!(got, [Arrival { account: id.clone(), account_name: "ADA".into(), room: room_id.into(), room_name: "R".into(), event: "$n".into(), thread: None, sender: "Ben".into() }], "a new message: room and sender, no text");
        assert!(st.take_arrivals().is_empty(), "once");
        st.window_focused = true;
        new(&s, "again");
        st.poll();
        assert!(st.take_arrivals().is_empty(), "the room is open in the window that has the focus");
        st.window_focused = false;
        set(&s, NotifyMode::Mute);
        new(&s, "ADA, are you there?");
        st.poll();
        assert!(st.take_arrivals().is_empty(), "a muted room never asks, mention or not");
        set(&s, NotifyMode::Mentions);
        new(&s, "just talking");
        st.poll();
        assert!(st.take_arrivals().is_empty(), "mentions only: not a mention");
        new(&s, "ADA, are you there?");
        st.poll();
        assert_eq!(st.take_arrivals().len(), 1, "mentions only: the account's name");
    }

    // spec: CHAT-102
    #[test]
    fn a_room_is_opened_once_and_pages_are_asked_for_one_at_a_time_until_the_start() {
        let (mut st, s) = state_with("ada");
        let id = st.accounts[0].entry.id.clone();
        let tl = TimelineId::room("!a");
        st.open_room(&id, "!a");
        st.open_room(&id, "!a");
        assert_eq!(s.commands(), [ChatCommand::OpenRoom { room: "!a".into() }], "once");
        assert!(!st.paginate(&id, &tl), "nothing to page before the first items came");
        s.push(ChatUpdate::Timeline { id: tl.clone(), diffs: vec![TimelineDiff::Reset(vec![text_event("$2", 2, "x")])] });
        st.poll();
        assert!(st.paginate(&id, &tl));
        assert!(!st.paginate(&id, &tl), "a page is on its way");
        s.push(ChatUpdate::Timeline { id: tl.clone(), diffs: vec![TimelineDiff::Prepend(vec![text_event("$1", 1, "y")])] });
        s.push(ChatUpdate::Pagination { id: tl.clone(), state: Pagination::Done });
        st.poll();
        assert!(!st.paginate(&id, &tl), "the start is reached");
        assert!(!st.paginate("matrix:@nobody:x", &tl));
        assert_eq!(s.commands().iter().filter(|c| matches!(c, ChatCommand::Paginate(_))).count(), 1);
        assert_eq!(st.timeline(&id, &tl).unwrap().items.len(), 2);
    }

    // spec: CHAT-108
    #[test]
    fn a_thread_is_opened_beside_its_room_and_closing_it_drops_its_timeline() {
        let (mut st, s) = state_with("ada");
        let id = st.accounts[0].entry.id.clone();
        st.open_thread(&id, "!a", "$root");
        st.open_thread(&id, "!a", "$root");
        assert_eq!(st.open_threads.get(&(id.clone(), "!a".into())).map(String::as_str), Some("$root"));
        assert!(st.timeline(&id, &TimelineId::thread("!a", "$root")).is_some());
        st.close_thread(&id, "!a");
        st.close_thread(&id, "!a");
        assert!(st.open_threads.is_empty() && st.timeline(&id, &TimelineId::thread("!a", "$root")).is_none());
        assert_eq!(s.commands(), [ChatCommand::OpenThread { room: "!a".into(), root: "$root".into() }, ChatCommand::CloseTimeline(TimelineId::thread("!a", "$root"))]);
    }

    // spec: CHAT-107, CHAT-402
    #[test]
    fn media_is_asked_for_once_arrives_through_the_cache_and_a_file_is_saved_locally() {
        let dir = test_dir::TestDir::new("chat-state-media");
        let (mut st, s) = state_with("ada");
        let id = st.accounts[0].entry.id.clone();
        let key = MediaKey("mxc://x/a".into());
        assert_eq!(st.media_state(&id, &key), MediaState::Loading);
        assert_eq!(st.media_state(&id, &key), MediaState::Loading);
        assert_eq!(s.commands(), [ChatCommand::FetchMedia(key.clone())]);
        s.push(ChatUpdate::Media { key: key.clone(), result: Ok(b"%PDF-bytes".to_vec()) });
        st.poll();
        let mut state = MediaState::Loading;
        for _ in 0..500 {
            state = st.media_state(&id, &key);
            if state != MediaState::Loading {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(state, MediaState::Ready);
        let bytes = st.media.bytes(&id, &key).expect("the bytes are in memory");
        // a failed one is asked again after a click
        let bad = MediaKey("mxc://x/bad".into());
        st.media_state(&id, &bad);
        s.push(ChatUpdate::Media { key: bad.clone(), result: Err("gone".into()) });
        st.poll();
        st.fetch_media(&id, &bad);
        assert_eq!(s.commands().iter().filter(|c| **c == ChatCommand::FetchMedia(bad.clone())).count(), 2);
        // saving: the picker's answer writes the bytes there, nothing else
        let att = Attachment { name: "a.pdf".into(), mime: "application/pdf".into(), size: 10, source: key, thumbnail: None, width: 0, height: 0 };
        let ctx = egui::Context::default();
        st.start_save(&ctx, &id, &att, bytes);
        let k = st.saves.keys().next().unwrap().clone();
        let dest = dir.join("saved.pdf");
        st.complete_save(&k, &dest, None);
        assert_eq!(std::fs::read(&dest).unwrap(), b"%PDF-bytes");
        assert!(st.messages[0].starts_with("Saved "), "{:?}", st.messages);
        st.complete_save(&k, &dest, None);
        assert_eq!(st.messages.len(), 1, "an answer counts once");
        // a place that cannot be written says so
        st.start_save(&ctx, &id, &att, Arc::new(vec![1]));
        // (a folder that is not there is made, as for an export; a place below a file cannot be)
        std::fs::write(dir.join("a-file"), b"x").unwrap();
        st.complete_save(&k, &dir.join("a-file").join("x.pdf"), None);
        assert!(st.messages[1].starts_with("Could not save "), "{:?}", st.messages);
        st.take_saves(&ctx, None);
    }

    /// The names in a folder, sorted.
    fn names_in(dir: &std::path::Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    // spec: CHAT-402, DATA-004
    #[cfg(unix)]
    #[test]
    fn chat_402_a_link_at_the_place_the_person_chose_is_followed_and_stays_a_link() {
        let dir = test_dir::TestDir::new("chat-state-save-link");
        let (mut st, _s) = state_with("ada");
        let real = dir.join("real.txt");
        std::fs::write(&real, b"old").unwrap();
        let link = dir.join("chosen.txt");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        st.saves.insert("k".into(), Arc::new(b"new".to_vec()));
        st.complete_save("k", &link, None);
        assert!(st.messages[0].starts_with("Saved "), "{:?}", st.messages);
        assert_eq!(std::fs::read(&real).unwrap(), b"new", "the file behind the link is written");
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "and the link stays");
    }

    // spec: CHAT-402, SEC-047
    #[cfg(unix)]
    #[test]
    fn chat_402_a_link_inside_the_open_vault_is_refused_and_nothing_is_written_behind_it() {
        let dir = test_dir::TestDir::new("chat-state-save-vault-link");
        let (mut st, _s) = state_with("ada");
        let outside = dir.join("outside.txt");
        std::fs::write(&outside, b"old").unwrap();
        let vault = dir.join("vault");
        std::fs::create_dir(&vault).unwrap();
        let link = vault.join("chosen.txt");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        st.saves.insert("k".into(), Arc::new(b"new".to_vec()));
        st.complete_save("k", &link, Some(&vault));
        assert!(st.messages[0].starts_with("Could not save "), "{:?}", st.messages);
        assert_eq!(std::fs::read(&outside).unwrap(), b"old");
    }

    // spec: CHAT-402, DATA-004
    #[test]
    fn chat_402_a_save_replaces_a_file_in_one_step_and_a_failed_one_keeps_the_old_file_and_leaves_no_temporary_file() {
        let dir = test_dir::TestDir::new("chat-state-save-atomic");
        let (mut st, _s) = state_with("ada");
        let id = st.accounts[0].entry.id.clone();
        let att = Attachment { name: "a.pdf".into(), mime: "application/pdf".into(), size: 10, source: MediaKey("mxc://x/a".into()), thumbnail: None, width: 0, height: 0 };
        let ctx = egui::Context::default();
        let save = |st: &mut ChatState, dest: &std::path::Path, bytes: &[u8]| {
            st.start_save(&ctx, &id, &att, Arc::new(bytes.to_vec()));
            let k = st.saves.keys().next().unwrap().clone();
            st.complete_save(&k, dest, None);
            st.messages.last().cloned().unwrap_or_default()
        };
        // a file that is there is replaced, whole, and nothing else is left in the folder
        let dest = dir.join("saved.pdf");
        std::fs::write(&dest, b"the old file").unwrap();
        assert!(save(&mut st, &dest, b"the new bytes").starts_with("Saved "));
        assert_eq!(std::fs::read(&dest).unwrap(), b"the new bytes");
        assert_eq!(names_in(&dir), vec!["saved.pdf"], "no temporary file");
        // the place is a folder: the save fails, says so, and the folder is as it was
        let folder = dir.join("a folder");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("inside"), b"keep").unwrap();
        assert!(save(&mut st, &folder, b"x").starts_with("Could not save "));
        assert_eq!(std::fs::read(folder.join("inside")).unwrap(), b"keep");
        assert_eq!(names_in(&dir), vec!["a folder", "saved.pdf"], "no temporary file");
        // the folder is closed (not for root, which ignores it, and not on Windows, where a folder's mode does not stop a file)
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let closed = dir.join("closed");
            std::fs::create_dir(&closed).unwrap();
            std::fs::write(closed.join("keep.pdf"), b"the old file").unwrap();
            std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o555)).unwrap();
            let really_closed = std::fs::File::create(closed.join("probe")).is_err();
            let said = save(&mut st, &closed.join("keep.pdf"), b"the new bytes");
            std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o755)).unwrap();
            if really_closed {
                assert!(said.starts_with("Could not save "), "{said}");
                assert_eq!(std::fs::read(closed.join("keep.pdf")).unwrap(), b"the old file", "the old file is kept");
                assert_eq!(names_in(&closed), vec!["keep.pdf"], "no temporary file");
            }
        }
    }

    // spec: CHAT-104, CHAT-157
    #[test]
    fn accounts_follow_the_settings_a_demo_one_gets_the_fake_source_and_a_real_one_says_why_not() {
        let mut st = ChatState::new();
        let demo = fake::entry();
        let real = entry("ben");
        st.sync_accounts(&[real.clone(), demo.clone()]);
        assert_eq!(st.accounts.iter().map(|a| a.entry.id.as_str()).collect::<Vec<_>>(), [real.id.as_str(), demo.id.as_str()], "the settings' order");
        assert_eq!(st.account(&real.id).unwrap().sync(), SyncState::Error(no_client().into()));
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while !st.account(&demo.id).unwrap().rooms.loaded && std::time::Instant::now() < end {
            st.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(st.account(&demo.id).unwrap().rooms.get(fake::DEV).is_some());
        // the same entries again change nothing; a removed one is gone
        st.sync_accounts(std::slice::from_ref(&demo));
        assert_eq!(st.accounts.len(), 1);
        assert!(st.account(&demo.id).unwrap().rooms.loaded);
        st.sync_accounts(&[]);
        assert!(st.accounts.is_empty());
    }

    // spec: CHAT-530
    #[test]
    fn chat_530_a_room_is_saving_until_the_list_reports_the_mode_and_a_failure_changes_nothing() {
        let (mut st, script) = state_with("ada");
        let account = st.accounts[0].entry.id.clone();
        let mut dev = room("!a", "Dev", RoomKind::Room, 1);
        dev.notify = NotifyMode::All;
        script.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![dev.clone()])]));
        st.poll();
        // the mode the room has already: nothing is asked
        st.set_notify_mode(&account, "!a", NotifyMode::All);
        st.set_notify_mode(&account, "!gone", NotifyMode::Mute);
        assert!(script.commands().is_empty() && st.accounts[0].notify_saving.is_empty());
        st.set_notify_mode(&account, "!a", NotifyMode::Mute);
        st.set_notify_mode(&account, "!a", NotifyMode::Mentions);
        assert_eq!(script.commands(), [ChatCommand::SetNotifyMode { room: "!a".into(), mode: NotifyMode::Mute }], "one change at a time");
        // a list that still has the old mode (another change of the settings) does not end it
        script.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { unread: 2, ..dev.clone() })]));
        st.poll();
        assert_eq!(st.accounts[0].notify_saving.get("!a"), Some(&NotifyMode::Mute));
        script.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { notify: NotifyMode::Mute, ..dev.clone() })]));
        st.poll();
        assert!(st.accounts[0].notify_saving.is_empty(), "the subscription reported the mode");
        assert_eq!(st.accounts[0].rooms.get("!a").map(|r| r.notify), Some(NotifyMode::Mute));
        // a failure: the mode stays, the waiting ends, the person is told why
        st.set_notify_mode(&account, "!a", NotifyMode::All);
        assert!(st.accounts[0].notify_saving.contains_key("!a"));
        script.push(ChatUpdate::NotifyModeFailed { room: "!a".into(), why: "The server said no.".into() });
        st.poll();
        assert!(st.accounts[0].notify_saving.is_empty());
        assert_eq!(st.accounts[0].rooms.get("!a").map(|r| r.notify), Some(NotifyMode::Mute));
        assert_eq!(st.messages, ["@ada:x: The notification setting of Dev was not changed. The server said no."]);
        // a room that vanishes while it saves is not waited for
        st.set_notify_mode(&account, "!a", NotifyMode::All);
        script.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![])]));
        st.poll();
        assert!(st.accounts[0].notify_saving.is_empty());
    }

    // spec: CHAT-543
    #[test]
    fn chat_543_a_room_is_saving_until_the_list_reports_the_tag_and_a_failure_changes_nothing() {
        let (mut st, script) = state_with("ada");
        let account = st.accounts[0].entry.id.clone();
        let dev = room("!a", "Dev", RoomKind::Room, 1);
        script.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![dev.clone(), room("!s", "Space", RoomKind::Space, 1)])]));
        st.poll();
        // what the room is already, a room that is not there and a space: nothing is asked
        st.set_favourite(&account, "!a", false);
        st.set_favourite(&account, "!gone", true);
        st.set_favourite(&account, "!s", true);
        assert!(script.commands().is_empty() && st.accounts[0].favourite_saving.is_empty());
        st.set_favourite(&account, "!a", true);
        st.set_favourite(&account, "!a", false);
        assert_eq!(script.commands(), [ChatCommand::SetFavourite { room: "!a".into(), on: true }], "one change at a time");
        // a list that still has the old tag (another change of the room) does not end it
        script.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { unread: 2, ..dev.clone() })]));
        st.poll();
        assert_eq!(st.accounts[0].favourite_saving.get("!a"), Some(&true));
        assert_eq!(st.accounts[0].rooms.get("!a").map(|r| r.favourite), Some(false), "the room moves from the server's truth, not from the click");
        script.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { favourite: true, ..dev.clone() })]));
        st.poll();
        assert!(st.accounts[0].favourite_saving.is_empty(), "the subscription reported the tag");
        assert_eq!(st.accounts[0].rooms.get("!a").map(|r| r.favourite), Some(true));
        // a failure: the tag stays, the waiting ends, the person is told why
        st.set_favourite(&account, "!a", false);
        assert!(st.accounts[0].favourite_saving.contains_key("!a"));
        script.push(ChatUpdate::FavouriteFailed { room: "!a".into(), why: "The server said no.".into() });
        st.poll();
        assert!(st.accounts[0].favourite_saving.is_empty());
        assert_eq!(st.accounts[0].rooms.get("!a").map(|r| r.favourite), Some(true));
        assert_eq!(st.messages, ["@ada:x: Dev was not changed in your favourites. The server said no."]);
        // a room that vanishes while it saves is not waited for
        st.set_favourite(&account, "!a", false);
        script.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![])]));
        st.poll();
        assert!(st.accounts[0].favourite_saving.is_empty());
    }
}
