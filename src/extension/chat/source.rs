//! [`ProtocolChatSource`]: the `ChatSource` of one account of a chat add-on (EXT-170, ADR-0072 fixed part 2). The window sends it [`ChatCommand`]s and
//! drains its [`ChatUpdate`]s every frame, and **neither ever waits** (CHAT-101): a command becomes a request whose answer is looked at (with no wait) at the
//! next `poll`; what the add-on sends on its own (the timeline batches, the rooms, the notices) waits in the add-on's [`ChatInbox`]; the files of media and
//! uploads are read and written on a thread of their own, from and into the spool of the add-on (EXT-167). Per-frame work reads no add-on file (EXT-155).
//!
//! **The helper may stop** (it crashed, it was stopped for a new grant, EXT-172, or for being idle): the account then shows the state of an account that has
//! no connection (`SyncState::Error`), the requests in flight are answered as failures of their own commands (a message goes back to its box), and when the
//! helper runs again the source opens the account again, sends the sending settings again and asks for its open timelines again, which come as a reset
//! (EXT-164). Nothing panics and nothing waits for a helper that is not there.

use super::inbox::{ChatInbox, Inbound};
use super::map::{chat_cmd, event_item, failure, host_pagination, host_timeline, is_message, is_outcome, notice_updates, policy_cmd, room_summary, send_file_cmd, session_ended, trust_cmd, wire_timeline};
use super::session::{self, HostSession, Unread};
use super::timeline::HostTimeline;
use crate::chat::trust::{Recover, TrustCmd, TrustUpdate};
use crate::chat::undelivered::Fate;
use crate::chat::{AccountInfo, ChatAccountEntry, ChatCommand, ChatSource, ChatUpdate, MediaKey, Pagination, RoomDiff, SendPolicy, StoredAnswer, SyncState, TimelineId, Waker};
use crate::extension::host::{Pending, Status};
use crate::extension::services::spool::Spool;
use serde::Serialize;
use serde_json::Value;
use shale_source_protocol::framing::ANSWER_MISSING;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{
    AccountClose, AccountOpen, BlobHandle, ChatArchiveCatchUp, ChatArchiveEvents, ChatArchiveRefresh, ChatClose, ChatCommandParams, ChatFetchMedia, ChatMediaBlob, ChatNotice, ChatOpen, ChatPaginate, ChatStored, ChatStoredAnswer,
    ChatSupport, ChatTimelineState, ChatTrustParams, ACCOUNT_CLOSE, ACCOUNT_OPEN, CHAT_ARCHIVE_CATCH_UP, CHAT_ARCHIVE_FILE, CHAT_ARCHIVE_REFRESH, CHAT_CLOSE, CHAT_COMMAND, CHAT_FETCH_MEDIA, CHAT_OPEN, CHAT_PAGINATE, CHAT_STORED,
    CHAT_TRUST, MAX_ARCHIVE_EVENTS, MAX_CATCH_UP_LIMIT, MAX_CHAT_BLOB_BYTES,
};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The most bytes of a picture or file the window opens (the cap of its media cache, SEC-045).
const MEDIA_MAX: u64 = crate::limits::MAX_CHAT_MEDIA_BYTES as u64;

/// What the source needs of its add-on: requests, how it is doing, and what it agreed to. The real one is the add-on's host; a test has its own.
pub trait ChatLink: Send + Sync {
    /// Sends a request; the add-on is started first when it is not running. The answer is in the [`Pending`].
    fn request(&self, method: &str, params: Value) -> Pending;
    /// Starts the add-on when it is not running.
    fn start(&self);
    fn status(&self) -> Status;
    /// Stops the add-on that runs, so that it starts again with a new grant of the connection broker (EXT-172); the next request starts it.
    fn restart(&self);
    /// How many times the add-on was started: a restart is a new number, however quick it was.
    fn generation(&self) -> u64;
    /// The chat features the add-on and the host agreed on; none while it does not run.
    fn support(&self) -> ChatSupport;
    /// An account the window made (a sign-in that has not ended, a source that is made): the host takes the add-on's messages about it (EXT-005).
    fn allow_account(&self, id: &str);
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

type SessionRead = Result<Option<HostSession>, Unread>;

/// The pause before the next try of a keyring that did not answer (the tests' pauses are a thousandth).
fn keyring_pause(tried: usize) -> Duration {
    const PAUSES: [u64; 5] = [2, 5, 15, 30, 60];
    let seconds = PAUSES[tried.min(PAUSES.len() - 1)];
    if cfg!(test) {
        Duration::from_millis(seconds)
    } else {
        Duration::from_secs(seconds)
    }
}

/// What a worker thread hands back.
enum Ready {
    Update(ChatUpdate),
    /// A file could not be prepared (#1532): the failure of its command, told through the same decision as any other failure, with the number the command began with.
    Failed {
        command: ChatCommand,
        why: String,
        connection: u64,
        send_id: Option<String>,
    },
    /// A file was put into the spool and its command sent: the answer is awaited like any other, and the blob is dropped when the add-on says what became of the file.
    Upload {
        room: String,
        name: String,
        blob: BlobHandle,
        command: ChatCommand,
        pending: Pending,
        connection: u64,
        send_id: Option<String>,
    },
}

/// What a request in flight is for.
enum What {
    OpenAccount,
    Open(TimelineId),
    Paginate(TimelineId),
    Quiet,
    /// the command, the number of the connection it was given to (a failure of an older connection is told as `Earlier`) and the ID it went with, when it had one (EXT-414)
    Command(ChatCommand, u64, Option<String>),
    /// a question about stored IDs (EXT-414): the IDs that were asked
    Stored {
        ask: Vec<String>,
    },
    Media(MediaKey),
    ArchiveFile(MediaKey, u64),
    Chunk {
        room: String,
        ids: Vec<String>,
    },
    CatchUp {
        room: String,
    },
    Trust {
        recover: bool,
    },
}

struct Flight {
    pending: Pending,
    what: What,
}

/// What every source of an add-on shares: the add-on's id, its link, its inbox and spool, the window's sending settings and its waker.
pub struct SourceEnv {
    pub addon: String,
    pub link: Arc<dyn ChatLink>,
    pub inbox: Arc<ChatInbox>,
    pub spool: Arc<Spool>,
    pub policy: Arc<Mutex<Option<SendPolicy>>>,
    pub wake: Waker,
    /// Told with the account and the words when the server ended the account's session.
    pub ended: Arc<dyn Fn(String, String) + Send + Sync>,
}

/// The source of one account.
pub struct ProtocolChatSource {
    addon: String,
    entry: ChatAccountEntry,
    device_id: Option<String>,
    link: Arc<dyn ChatLink>,
    inbox: Arc<ChatInbox>,
    spool: Arc<Spool>,
    wake: Waker,
    ended: Arc<dyn Fn(String, String) + Send + Sync>,
    timelines: HashMap<TimelineId, HostTimeline>,
    flights: Vec<Flight>,
    ready: Arc<Mutex<VecDeque<Ready>>>,
    /// the uploads the add-on may still read: room, name, blob and the number of the connection they were given to
    uploads: Vec<(String, String, BlobHandle, u64)>,
    out: Vec<ChatUpdate>,
    last_info: Option<AccountInfo>,
    /// The sending settings of the window, shared with the backend that changes them: sent whenever the account is opened.
    policy: Arc<Mutex<Option<SendPolicy>>>,
    /// The helper ran since the account was opened: when it stops now, that is told once.
    was_running: bool,
    /// `account/open` is answered: the add-on has the account.
    opened: bool,
    /// `account/open` is sent and not answered yet.
    opening: bool,
    /// The start of the add-on that the account was opened in.
    generation: u64,
    /// Commands of the window that wait for the account to be open at the add-on, in order.
    held: Vec<(ChatCommand, Option<String>)>,
    /// Files whose notice came before their upload was taken in (room and name).
    early: Vec<(String, String)>,
    /// The number of the connection that is open now (#1532): taken from the inbox each time `account/open` is sent, 0 before the first. It is on every command given, so
    /// that the outcome notice names it, and is never used again.
    connection: u64,
    /// The connection has not been told as over yet (`ChatUpdate::ConnectionOver`).
    connection_live: bool,
    /// A question about stored IDs is with the add-on: one at a time for the account (EXT-414).
    stored_busy: bool,
    /// The questions that wait for it, in order.
    stored_queue: VecDeque<(Vec<String>, Vec<String>)>,
    /// The next tries of a keyring that did not answer (CHAT-231): `Some` once it did.
    keyring: Option<Receiver<Option<SessionRead>>>,
}

/// The most commands that wait for an add-on that is not running yet.
const MAX_HELD: usize = 200;

impl ProtocolChatSource {
    /// The source of `entry`, an account of add-on `addon`. `device_id` is the device the server gave at sign-in (from the account's record). The add-on is
    /// started now, and the account is opened when it runs (the session is handed over only to an add-on that agreed on `session-secret`, EXT-171).
    pub fn new(env: SourceEnv, entry: ChatAccountEntry, device_id: Option<String>) -> ProtocolChatSource {
        let SourceEnv { addon, link, inbox, spool, policy, wake, ended } = env;
        link.start();
        ProtocolChatSource {
            addon,
            entry,
            device_id,
            link,
            inbox,
            spool,
            wake,
            ended,
            timelines: HashMap::new(),
            flights: Vec::new(),
            ready: Arc::default(),
            uploads: Vec::new(),
            out: Vec::new(),
            last_info: None,
            policy,
            was_running: false,
            opened: false,
            opening: false,
            generation: 0,
            held: Vec::new(),
            early: Vec::new(),
            connection: 0,
            connection_live: false,
            stored_busy: false,
            stored_queue: VecDeque::new(),
            keyring: None,
        }
    }

    fn account(&self) -> &str {
        &self.entry.id
    }

    /// Sends a request whose params are checked first; a request that does not pass is a failure of its own command.
    fn call<P: Serialize + Validate>(&mut self, method: &'static str, params: &P, what: What) {
        let checked = params.validate().map_err(|e| e.to_string()).and_then(|()| serde_json::to_value(params).map_err(|e| e.to_string()));
        match checked {
            Ok(value) => {
                let pending = self.link.request(method, value);
                self.flights.push(Flight { pending, what });
            }
            Err(why) => self.refused(&what, &why),
        }
    }

    /// What the window hears when a request could not be sent or was refused with an error: it is certain that the add-on did not do it.
    fn refused(&mut self, what: &What, why: &str) {
        self.failed(what, why, Fate::Refused);
    }

    /// What the window hears when a request failed: `fate` says whether it is certain that the add-on did not do it (`Refused`) or the add-on stopped before it answered
    /// (`Unanswered`, #1541, EXT-325: the code `ANSWER_MISSING` of the host, never one an add-on sends).
    fn failed(&mut self, what: &What, why: &str, fate: Fate) {
        match what {
            What::Command(cmd, number, send_id) => {
                let failed = failure(cmd, why);
                let outcome = is_outcome(&failed);
                // (the ID it went with is innermost, `Earlier` and `Unanswered` go outside it, EXT-414)
                let failed = identified(failed, send_id);
                // (only the outcome of a message, an edit or a file is wrapped: in doubt as `Unanswered`, and from a connection that is over as `Earlier`, so that the entry that was
                // frozen with it is the one that is found, #1532; any other failure is told bare)
                let told = if outcome && fate == Fate::Unanswered { ChatUpdate::Unanswered(Box::new(failed)) } else { failed };
                let own = *number == self.connection && self.connection_live;
                self.out.push(if own || !outcome { told } else { ChatUpdate::Earlier(Box::new(told)) });
                // the add-on does not read the file of a refused or lost upload any more: its blob goes (only the one of this connection, a new upload of the same name stays)
                if let ChatCommand::SendFile { room, file } = cmd {
                    self.drop_upload(room, &file.name, *number);
                }
            }
            What::Open(id) | What::Paginate(id) => self.out.push(ChatUpdate::Error(format!("The room {} could not be opened: {why}", id.room))),
            What::Media(key) => self.out.push(ChatUpdate::Media { key: key.clone(), result: Err(why.to_string()) }),
            What::ArchiveFile(key, _) => self.out.push(ChatUpdate::ArchiveFile { key: key.clone(), result: Err(why.to_string()) }),
            What::Chunk { room, ids } => self.out.push(ChatUpdate::ArchiveEvents { room: room.clone(), events: Vec::new(), failed: ids.clone() }),
            // the archive asked and got nothing: it is answered, so the follow does not wait for ever
            What::CatchUp { room } => self.out.push(ChatUpdate::ArchiveEvents { room: room.clone(), events: Vec::new(), failed: Vec::new() }),
            What::Trust { recover } => {
                if *recover {
                    self.out.push(ChatUpdate::Trust(TrustUpdate::Recover(Recover::Failed(why.to_string()))));
                } else {
                    self.out.push(ChatUpdate::Error(why.to_string()));
                }
            }
            What::OpenAccount => {
                self.opening = false;
                // a helper that is not running was told already (`watch`): no second line for it
                if self.link.status() == Status::Running {
                    self.out.push(ChatUpdate::Error(format!("The account could not be opened: {why}")));
                    self.show_sync(SyncState::Error(why.to_string()));
                }
            }
            // a question that failed or was not answered is "not now": the window asks again until its limit (EXT-414)
            What::Stored { ask } => {
                self.stored_busy = false;
                self.out.push(ChatUpdate::StoredIds { ask: ask.clone(), answer: StoredAnswer::NotNow });
            }
            What::Quiet => {}
        }
    }

    /// The account's state with `sync` as its connection.
    fn show_sync(&mut self, sync: SyncState) {
        let info = AccountInfo { sync, ..self.last_info.clone().unwrap_or_default() };
        self.out.push(ChatUpdate::Account(info));
    }

    /// Sends `account/open`: the account's record and, to an add-on that agreed on `session-secret` and when the account has signed in, its session.
    fn open_account(&mut self) {
        let support = self.link.support();
        let session = if support.session_secret {
            // a keyring that does not answer: the account is not opened yet, never opened as one that is signed out (CHAT-231)
            let Some(read) = self.read_session() else { return };
            match read {
                Ok(s) => s.map(|h| h.to_wire()),
                Err(why) => {
                    self.out.push(ChatUpdate::Error(why.to_string()));
                    None
                }
            }
        } else {
            None
        };
        let open = AccountOpen { account: self.account().to_string(), user_id: self.entry.user_id.clone(), homeserver: self.entry.homeserver.clone(), device_id: self.device_id.clone(), session };
        // (a new connection: the number of the last one is not used again; when its end was not told yet, it is told now)
        self.connection_over();
        self.connection = self.inbox.connect(self.account());
        self.connection_live = true;
        self.opening = true;
        self.call(ACCOUNT_OPEN, &open, What::OpenAccount);
    }

    /// The account is open at the add-on: what a window that was there before has sent comes again.
    fn opened_now(&mut self) {
        self.opened = true;
        self.opening = false;
        let policy = *lock(&self.policy);
        if let Some(policy) = policy {
            self.send_policy(policy);
        }
        let open: Vec<TimelineId> = self.timelines.keys().cloned().collect();
        for id in open {
            self.send_open(&id);
        }
        for (cmd, send_id) in std::mem::take(&mut self.held) {
            self.send_command(cmd, send_id);
        }
    }

    fn send_policy(&mut self, policy: SendPolicy) {
        // (the settings are no message: no outcome comes back, so they carry no number)
        let params = ChatCommandParams { account: self.account().to_string(), command: policy_cmd(policy), connection: None, send_id: None };
        self.call(CHAT_COMMAND, &params, What::Quiet);
    }

    fn send_open(&mut self, id: &TimelineId) {
        let params = ChatOpen { account: self.account().to_string(), timeline: wire_timeline(id) };
        self.call(CHAT_OPEN, &params, What::Open(id.clone()));
    }

    /// The connection that was open is over, once (#1532): the window is told how many of the commands it gave are still held here, which will be sent after the next open
    /// with its number and confirmed by it; everything else it handed over was given to the connection that is over, and is in doubt. The inbox is told too, so that a
    /// notice without a number is in doubt from now on. Nothing is told for a source that never opened.
    fn connection_over(&mut self) {
        if !std::mem::take(&mut self.connection_live) {
            return;
        }
        self.inbox.over(self.account());
        let held_messages = self.held.iter().filter(|c| is_message(&c.0)).count();
        let held_files = self.held.iter().filter(|c| matches!(c.0, ChatCommand::SendFile { .. })).count();
        self.out.push(ChatUpdate::ConnectionOver { held_messages, held_files });
    }

    /// The add-on stopped (or was started again): what it held of the account is gone, and the window is told once.
    fn went_down(&mut self) {
        self.connection_over();
        self.was_running = false;
        self.opened = false;
        self.opening = false;
        self.show_sync(SyncState::Error("The chat add-on is not running.".to_string()));
    }

    /// The session of the account as the keyring has it; none while the keyring does not answer. Then it is said once, and a thread tries again, with
    /// growing pauses, until it answers or the source is gone.
    fn read_session(&mut self) -> Option<SessionRead> {
        if let Some(waiting) = &self.keyring {
            let read = waiting.try_iter().flatten().next()?;
            self.keyring = None;
            return Some(read);
        }
        let read = session::read(&self.addon, self.account());
        if !matches!(read, Err(Unread::Silent)) {
            return Some(read);
        }
        let why = crate::i18n::tr("chat-keyring-silent");
        self.out.push(ChatUpdate::Error(why.clone()));
        self.show_sync(SyncState::Error(why));
        let (found, waiting) = channel();
        let (addon, account, wake) = (self.addon.clone(), self.account().to_string(), self.wake.clone());
        let started = std::thread::Builder::new().name("chat-keyring-read".into()).spawn(move || {
            for tried in 0.. {
                std::thread::sleep(keyring_pause(tried));
                let read = session::read(&addon, &account);
                let answered = !matches!(read, Err(Unread::Silent));
                // (nothing is sent for a silent keyring but the sign of life that says whether anyone still waits)
                if found.send(answered.then_some(read)).is_err() || answered {
                    break;
                }
            }
            wake();
        });
        match started {
            Ok(_) => self.keyring = Some(waiting),
            Err(e) => tracing::warn!("the system keyring is not asked again: {e}"),
        }
        None
    }

    /// Watches the add-on: opens the account when it runs, and tells when it stopped, also when it came back before a frame saw it stopped.
    fn watch(&mut self) {
        let generation = self.link.generation();
        let restarted = generation != self.generation;
        self.generation = generation;
        if restarted && (self.opened || self.opening) {
            self.went_down();
        }
        match self.link.status() {
            Status::Running => {
                self.was_running = true;
                if !self.opened && !self.opening {
                    self.open_account();
                }
            }
            Status::Starting => {}
            Status::Stopped | Status::Restarting { .. } | Status::CrashLoop | Status::Refused(_) => {
                if self.was_running || self.opened {
                    self.went_down();
                }
            }
        }
    }

    /// What the add-on sent on its own.
    fn take_inbox(&mut self) {
        let taken = self.inbox_take();
        if taken.1 {
            // something was dropped: every open timeline is asked for again, and arrives as a reset
            let open: Vec<TimelineId> = self.timelines.keys().cloned().collect();
            for id in open {
                self.send_open(&id);
            }
        }
        for item in taken.0 {
            match item {
                Inbound::Timeline(changes) => {
                    let Some(timeline) = shale_source_protocol::ChatTimeline::from_collection_id(&changes.collection) else { continue };
                    let id = host_timeline(&timeline);
                    // a batch of a timeline the window closed is dropped
                    if let Some(t) = self.timelines.get_mut(&id) {
                        let diffs = t.apply(&changes);
                        if !diffs.is_empty() {
                            self.out.push(ChatUpdate::Timeline { id, diffs });
                        }
                    }
                }
                Inbound::Rooms(rooms) => {
                    let list: Vec<_> = rooms.rooms.iter().map(room_summary).collect();
                    self.out.push(ChatUpdate::Rooms(if rooms.reset { vec![RoomDiff::Reset(list)] } else { list.into_iter().map(RoomDiff::Upsert).collect() }));
                }
                Inbound::Notice(n) => {
                    // the add-on tells that the server ended the session as the state of the account (a sync error and nothing else of it)
                    if let ChatNotice::Account { info } = &n.notice {
                        if let Some(message) = session_ended(info) {
                            (self.ended)(self.account().to_string(), message.to_string());
                        }
                    }
                    // EXT-285: a sync problem is in the host's log too, once for each change, with the account and the (scrubbed) reason
                    if let ChatNotice::Account { info: shale_source_protocol::ChatAccountInfo { sync: shale_source_protocol::ChatSync::Error { message }, .. } } = &n.notice {
                        if self.last_info.as_ref().map(|i| &i.sync) != Some(&SyncState::Error(message.clone())) {
                            tracing::warn!(account = %self.account(), "sync problem: {}", shale_source_protocol::scrub::reason(message));
                        }
                    }
                    let updates = notice_updates(&n.notice, &mut self.last_info);
                    if updates.iter().any(is_outcome) && self.inbox.is_late(self.account(), n.connection, self.connection) {
                        // (an outcome of a command of an earlier connection: not told to the window as its own; its file notice drops only the upload given to that connection, #1532)
                        if let Some(number) = n.connection {
                            for u in &updates {
                                self.upload_done(u, number);
                            }
                        }
                        self.out.extend(updates.into_iter().map(|u| ChatUpdate::Earlier(Box::new(identified(u, &n.send_id)))));
                    } else {
                        for u in &updates {
                            self.upload_done(u, self.connection);
                        }
                        self.out.extend(updates.into_iter().map(|u| identified(u, &n.send_id)));
                    }
                }
            }
        }
    }

    fn inbox_take(&self) -> (Vec<Inbound>, bool) {
        let t = self.inbox.take(self.account());
        (t.items, t.overflowed)
    }

    /// A file the add-on has taken or refused is dropped from the spool: the upload of that room and name that was given to connection `connection`.
    fn upload_done(&mut self, update: &ChatUpdate, connection: u64) {
        let (ChatUpdate::FileQueued { room, name } | ChatUpdate::FileNotSent { room, name, .. }) = update else { return };
        if !self.drop_upload(room, name, connection) && connection == self.connection {
            // the notice was quicker than the worker that hands over the upload: the upload is dropped when it comes
            self.early.push((room.clone(), name.clone()));
        }
    }

    /// The upload of `room` and `name` that was given to connection `connection` is dropped from the spool; whether there was one.
    fn drop_upload(&mut self, room: &str, name: &str, connection: u64) -> bool {
        let Some(at) = self.uploads.iter().position(|(r, n, _, c)| r == room && n == name && *c == connection) else { return false };
        let (_, _, blob, _) = self.uploads.remove(at);
        self.spool.remove(&blob);
        true
    }

    fn answer(&mut self, flight: Flight, result: Result<Value, shale_source_protocol::framing::RpcError>) {
        let value = match result {
            Ok(v) => v,
            Err(e) => return self.failed(&flight.what, &e.message, if e.code == ANSWER_MISSING { Fate::Unanswered } else { Fate::Refused }),
        };
        match flight.what {
            What::OpenAccount => self.opened_now(),
            What::Open(id) | What::Paginate(id) => match serde_json::from_value::<ChatTimelineState>(value) {
                Ok(state) => self.out.push(ChatUpdate::Pagination { id, state: host_pagination(&state.pagination) }),
                Err(_) => self.out.push(ChatUpdate::Pagination { id, state: Pagination::Idle }),
            },
            What::Quiet | What::Command(..) | What::Trust { .. } => {}
            What::Stored { ask } => {
                self.stored_busy = false;
                let known = serde_json::from_value::<ChatStoredAnswer>(value).ok().filter(|a| a.validate().is_ok());
                // (only what was asked is believed)
                let answer = known.map_or(StoredAnswer::NotNow, |a| StoredAnswer::Stored(a.stored.into_iter().filter(|i| ask.contains(i)).collect()));
                self.out.push(ChatUpdate::StoredIds { ask, answer });
            }
            What::Media(key) => self.read_blob(value, key, None),
            What::ArchiveFile(key, max) => self.read_blob(value, key, Some(max)),
            What::Chunk { room, ids } => self.archive_answer(value, room, Some(ids)),
            What::CatchUp { room } => self.archive_answer(value, room, None),
        }
    }

    fn archive_answer(&mut self, value: Value, room: String, asked: Option<Vec<String>>) {
        match serde_json::from_value::<ChatArchiveEvents>(value).map_err(|e| e.to_string()).and_then(|a| a.validate().map(|()| a).map_err(|e| e.to_string())) {
            Ok(a) => self.out.push(ChatUpdate::ArchiveEvents { room: a.room, events: a.events.iter().map(event_item).collect(), failed: a.failed }),
            Err(why) => self.refused(
                &match asked {
                    Some(ids) => What::Chunk { room, ids },
                    None => What::CatchUp { room },
                },
                &why,
            ),
        }
    }

    /// The decrypted file the add-on put into the spool is read on a thread of its own: it may be big, and the window never waits for a disk.
    fn read_blob(&mut self, value: Value, key: MediaKey, archive: Option<u64>) {
        let max = archive.unwrap_or(MEDIA_MAX);
        let archive = archive.is_some();
        let spool = Arc::clone(&self.spool);
        let blob = serde_json::from_value::<ChatMediaBlob>(value).map_err(|e| e.to_string()).and_then(|b| match b.validate_within(max) {
            Ok(()) => Ok(b.blob),
            // a file the add-on made that is over what was asked for is dropped, not kept in the spool
            Err(e) => {
                spool.remove(&b.blob);
                Err(e.to_string())
            }
        });
        let blob = match blob {
            Ok(b) => b,
            Err(why) => return self.refused(&if archive { What::ArchiveFile(key, max) } else { What::Media(key) }, &why),
        };
        let (spool, ready, wake) = (Arc::clone(&self.spool), Arc::clone(&self.ready), Arc::clone(&self.wake));
        let worker = std::thread::Builder::new().name("chat-media".into()).spawn({
            let key = key.clone();
            move || {
                // (a panic ends with an answer too: the file is not left loading for ever, CRASH-012)
                let result = crate::jobs::catch_job(crate::job_failure::Job::ChatFiles, || spool.take(&blob, max).map_err(|e| format!("The file could not be read: {e}")))
                    .unwrap_or_else(|_| Err("The file could not be read: Shale had an internal error.".to_string()));
                let update = if archive { ChatUpdate::ArchiveFile { key, result } } else { ChatUpdate::Media { key, result } };
                lock(&ready).push_back(Ready::Update(update));
                wake();
            }
        });
        if let Err(e) = worker {
            self.refused(&if archive { What::ArchiveFile(key, max) } else { What::Media(key) }, &format!("The file could not be read: {e}"));
        }
    }

    fn send_file(&mut self, command: ChatCommand, send_id: Option<String>) {
        let ChatCommand::SendFile { room, file } = &command else { return };
        let (room, name, mime, bytes) = (room.clone(), file.name.clone(), file.mime.clone(), Arc::clone(&file.bytes));
        let (spool, link, ready, wake, account, connection) = (Arc::clone(&self.spool), Arc::clone(&self.link), Arc::clone(&self.ready), Arc::clone(&self.wake), self.account().to_string(), self.connection);
        let worker = std::thread::Builder::new().name("chat-upload".into()).spawn({
            let (command, send_id) = (command.clone(), send_id);
            move || {
                let sent = crate::jobs::catch_job(crate::job_failure::Job::ChatFiles, || {
                    spool.put(&bytes).map_err(|e| format!("The file could not be prepared: {e}")).and_then(|blob| {
                        let params = ChatCommandParams { account, command: send_file_cmd(&room, &name, &mime, blob.clone()), connection: Some(connection), send_id: send_id.clone() };
                        match params.validate() {
                            Ok(()) => Ok((blob, serde_json::to_value(&params).map_err(|e| e.to_string())?)),
                            Err(e) => {
                                spool.remove(&blob);
                                Err(e.to_string())
                            }
                        }
                    })
                })
                .unwrap_or_else(|_| Err("The file could not be prepared: Shale had an internal error.".to_string()));
                let item = match sent {
                    Ok((blob, params)) => Ready::Upload { room, name, blob, pending: link.request(CHAT_COMMAND, params), command, connection, send_id },
                    Err(why) => Ready::Failed { command, why, connection, send_id },
                };
                lock(&ready).push_back(item);
                wake();
            }
        });
        if let Err(e) = worker {
            self.out.push(failure(&command, &format!("The file could not be prepared: {e}")));
        }
    }

    fn adopt_ready(&mut self) {
        let items: Vec<Ready> = lock(&self.ready).drain(..).collect();
        for item in items {
            match item {
                Ready::Update(u) => self.out.push(u),
                Ready::Failed { command, why, connection, send_id } => self.refused(&What::Command(command, connection, send_id), &why),
                Ready::Upload { room, name, blob, command, pending, connection, send_id } => {
                    match self.early.iter().position(|(r, n)| *r == room && *n == name) {
                        Some(at) => {
                            self.early.remove(at);
                            self.spool.remove(&blob);
                        }
                        None => self.uploads.push((room, name, blob, connection)),
                    }
                    self.flights.push(Flight { pending, what: What::Command(command, connection, send_id) });
                }
            }
        }
    }

    fn settle_flights(&mut self) {
        let flights = std::mem::take(&mut self.flights);
        for flight in flights {
            match flight.pending.wait(Duration::ZERO) {
                Some(result) => self.answer(flight, result),
                None => self.flights.push(flight),
            }
        }
    }

    /// A command of a window whose account is not open at the add-on (yet). A timeline is only noted: it is opened with the account. A typing notice or a
    /// read receipt of a moment ago is of no use later. A message waits, unless the add-on will not run, which is said at once.
    fn hold(&mut self, cmd: ChatCommand, send_id: Option<String>) {
        match &cmd {
            ChatCommand::OpenRoom { room } => {
                self.timelines.entry(TimelineId::room(room)).or_default();
            }
            ChatCommand::OpenThread { room, root } => {
                self.timelines.entry(TimelineId::thread(room, root)).or_default();
            }
            ChatCommand::CloseTimeline(id) => {
                let _ = self.timelines.remove(id);
            }
            ChatCommand::Typing { .. } | ChatCommand::MarkRead { .. } => {}
            _ => {
                let gone = match self.link.status() {
                    Status::CrashLoop => Some("The chat add-on keeps stopping.".to_string()),
                    Status::Refused(why) => Some(format!("The chat add-on cannot run: {why}")),
                    _ if self.held.len() >= MAX_HELD => Some("The chat add-on is not running, and too much waits for it.".to_string()),
                    _ => None,
                };
                match gone {
                    Some(why) => self.out.push(failure(&cmd, &why)),
                    None => self.held.push((cmd, send_id)),
                }
            }
        }
    }

    fn open(&mut self, id: TimelineId) {
        self.timelines.entry(id.clone()).or_default();
        self.send_open(&id);
    }
}

impl ProtocolChatSource {
    /// A question about stored IDs (EXT-414): one at a time for the account, each answered with one `ChatUpdate::StoredIds`. Not open: "not now". Open, and this add-on
    /// has no `chat-stored`: "never". Else the request goes to the add-on, and a failure or no answer is "not now" again.
    fn stored_ask(&mut self, ask: Vec<String>, forget: Vec<String>) {
        if !self.opened {
            return self.out.push(ChatUpdate::StoredIds { ask, answer: StoredAnswer::NotNow });
        }
        if !self.link.support().stored {
            return self.out.push(ChatUpdate::StoredIds { ask, answer: StoredAnswer::Never });
        }
        self.stored_busy = true;
        let params = ChatStored { account: self.account().to_string(), ask: ask.clone(), forget };
        self.call(CHAT_STORED, &params, What::Stored { ask });
    }

    /// The next waiting question goes when none is with the add-on.
    fn stored_pump(&mut self) {
        while !self.stored_busy {
            let Some((ask, forget)) = self.stored_queue.pop_front() else { return };
            self.stored_ask(ask, forget);
        }
    }

    /// Gives a command to the add-on, with the ID Shale made for it when this add-on has `chat-stored` (an add-on without it is never sent an ID, EXT-414).
    fn send_command(&mut self, cmd: ChatCommand, send_id: Option<String>) {
        // the add-on has no account to talk about before `account/open` is answered: the commands wait for it, in order
        if !self.opened {
            return self.hold(cmd, send_id);
        }
        let send_id = send_id.filter(|_| self.link.support().stored);
        let account = self.account().to_string();
        match &cmd {
            ChatCommand::OpenRoom { room } => self.open(TimelineId::room(room)),
            ChatCommand::OpenThread { room, root } => self.open(TimelineId::thread(room, root)),
            ChatCommand::CloseTimeline(id) => {
                self.timelines.remove(id);
                let params = ChatClose { account, timeline: wire_timeline(id) };
                self.call(CHAT_CLOSE, &params, What::Quiet);
            }
            ChatCommand::Paginate(id) => {
                let params = ChatPaginate { account, timeline: wire_timeline(id) };
                self.call(CHAT_PAGINATE, &params, What::Paginate(id.clone()));
            }
            ChatCommand::FetchMedia(key) => self.call(CHAT_FETCH_MEDIA, &ChatFetchMedia { account, key: key.0.clone(), max: MEDIA_MAX }, What::Media(key.clone())),
            ChatCommand::ArchiveFile(key, max) => {
                let max = (*max).clamp(1, MAX_CHAT_BLOB_BYTES);
                self.call(CHAT_ARCHIVE_FILE, &ChatFetchMedia { account, key: key.0.clone(), max }, What::ArchiveFile(key.clone(), max));
            }
            ChatCommand::ArchiveRefresh { room, events } => {
                if events.is_empty() {
                    self.out.push(ChatUpdate::ArchiveEvents { room: room.clone(), events: Vec::new(), failed: Vec::new() });
                }
                for ids in events.chunks(MAX_ARCHIVE_EVENTS) {
                    let params = ChatArchiveRefresh { account: account.clone(), room: room.clone(), events: ids.to_vec() };
                    self.call(CHAT_ARCHIVE_REFRESH, &params, What::Chunk { room: room.clone(), ids: ids.to_vec() });
                }
            }
            ChatCommand::ArchiveCatchUp { room, anchors, limit } => {
                let mut anchors: Vec<String> = anchors.iter().cloned().collect();
                anchors.sort();
                anchors.truncate(shale_source_protocol::validate::MAX_ENTRIES);
                let limit = u32::try_from(*limit).unwrap_or(u32::MAX).clamp(1, MAX_CATCH_UP_LIMIT);
                self.call(CHAT_ARCHIVE_CATCH_UP, &ChatArchiveCatchUp { account, room: room.clone(), anchors, limit }, What::CatchUp { room: room.clone() });
            }
            ChatCommand::Trust(t) => {
                let params = ChatTrustParams { account, command: trust_cmd(t) };
                self.call(CHAT_TRUST, &params, What::Trust { recover: matches!(t, TrustCmd::Recover(_)) });
            }
            ChatCommand::SendFile { .. } => self.send_file(cmd.clone(), send_id),
            // (answered at the top of `command`, never held)
            ChatCommand::StoredIds { .. } => {}
            other => {
                if let Some(command) = chat_cmd(other) {
                    let connection = Some(self.connection);
                    self.call(CHAT_COMMAND, &ChatCommandParams { account, command, connection, send_id: send_id.clone() }, What::Command(cmd.clone(), self.connection, send_id));
                }
            }
        }
    }
}

/// An outcome with the ID of the message it is about innermost (EXT-414); anything else, or no ID, as it is.
fn identified(update: ChatUpdate, send_id: &Option<String>) -> ChatUpdate {
    match send_id {
        Some(send_id) if is_outcome(&update) => ChatUpdate::Identified { send_id: send_id.clone(), update: Box::new(update) },
        _ => update,
    }
}

impl ChatSource for ProtocolChatSource {
    fn command(&mut self, cmd: ChatCommand) {
        match cmd {
            ChatCommand::StoredIds { ask, forget } => {
                self.stored_queue.push_back((ask, forget));
                self.stored_pump();
            }
            cmd => self.send_command(cmd, None),
        }
    }

    fn command_with_id(&mut self, cmd: ChatCommand, send_id: String) {
        self.send_command(cmd, Some(send_id));
    }

    fn takes_ids(&self) -> bool {
        true
    }

    fn poll(&mut self) -> Vec<ChatUpdate> {
        self.watch();
        self.adopt_ready();
        self.settle_flights();
        self.take_inbox();
        self.stored_pump();
        std::mem::take(&mut self.out)
    }
}

impl Drop for ProtocolChatSource {
    /// The window does not show the account any more: the add-on closes it (it stops its client and drops what it holds in memory).
    fn drop(&mut self) {
        if self.opened || self.opening {
            if let Ok(params) = serde_json::to_value(AccountClose { account: self.account().to_string() }) {
                let _ = self.link.request(ACCOUNT_CLOSE, params);
            }
        }
        for (_, _, blob, _) in self.uploads.drain(..) {
            self.spool.remove(&blob);
        }
    }
}

/// What the account's state, rooms and timelines hold, for the tests of the rig.
#[cfg(test)]
impl ProtocolChatSource {
    pub fn timeline_ids(&self) -> Vec<TimelineId> {
        self.timelines.keys().cloned().collect()
    }

    pub fn is_open(&self) -> bool {
        self.opened
    }

    pub fn uploads_waiting(&self) -> usize {
        self.uploads.len()
    }

    /// The number this source puts on its commands (#1532).
    pub fn connection(&self) -> u64 {
        self.connection
    }

    /// How many file notices wait for their upload to be taken in.
    pub fn early_waiting(&self) -> usize {
        self.early.len()
    }
}
