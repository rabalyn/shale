//! The running chat of one account (CHAT-150, #761): the sync, the room list with its spaces, the timelines the window
//! opened, the media it asked for, all on the one Matrix thread. What it finds goes to the window as
//! [`Event::Chat`] with `ChatUpdate`s of the `chat` model (the conversion is `chat_map`, the reading of the SDK
//! `chat_sdk`).
//!
//! **Read-only** (CHAT-100, CHAT-501): nothing here calls an SDK function that sends a message, a reaction, a read
//! receipt or a typing notice; every such call is in `chat_send.rs`, reached by the commands the window issues when the
//! person acts (`ChatRt::command` is the seam). The timelines are built with the read-receipt tracking that the
//! setting says (off by default), so the SDK sends none by itself. What the sync itself writes is what end-to-end
//! encryption needs (its device keys, one-time keys).

use super::capped_media;
use super::chat_map::{self, Ctx, DiffMapper};
use super::chat_resend::{self, Gate, Signal};
use super::chat_sdk;
use super::hub::{Hub, Out};
use super::Event;
use crate::model::{AccountInfo, ChatCommand, ChatUpdate, MediaKey, Outgoing, Pagination, RoomDiff, RoomSummary, SendPolicy, SyncState, Tag, TimelineId, TrustState};
use futures_util::StreamExt;
use matrix_sdk::encryption::recovery::RecoveryState;
use matrix_sdk::encryption::VerificationState;
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
use matrix_sdk::notification_settings::NotificationSettings;
use matrix_sdk::ruma::events::key::verification::request::ToDeviceKeyVerificationRequestEvent;
use matrix_sdk::ruma::{EventId, OwnedRoomId, RoomId};
use matrix_sdk::Client;
use matrix_sdk_ui::eyeball_im::VectorDiff;
use matrix_sdk_ui::room_list_service::filters::new_filter_all;
use matrix_sdk_ui::room_list_service::State as ListState;
use matrix_sdk_ui::spaces::SpaceService;
use matrix_sdk_ui::sync_service::{State as SyncServiceState, SyncService};
use matrix_sdk_ui::timeline::{TimelineBuilder, TimelineFocus};
use matrix_sdk_ui::Timeline;
use shale_source_protocol::scrub;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// A task that ends when its owner lets go of it.
pub(super) struct Task(pub(super) JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// An account's chat: still starting (commands wait here), or running.
pub(super) enum Slot {
    /// the commands that wait for the start, each with what it came with: the number of the connection that gave it (#1532) and the message's ID (#1545)
    Starting(Vec<(ChatCommand, Tag)>),
    Running(Arc<ChatRt>),
}

/// An open timeline: the SDK's, and the task that turns its changes into updates.
struct Open {
    timeline: Arc<Timeline>,
    _task: Task,
}

pub(super) struct ChatRt {
    account: String,
    out: Out,
    pub(super) client: Client,
    sync: Arc<SyncService>,
    spaces: SpaceService,
    info: Mutex<AccountInfo>,
    timelines: Mutex<HashMap<TimelineId, Open>>,
    /// the rooms that are open: their sync subscription gives them full timelines
    subscribed: Mutex<HashSet<OwnedRoomId>>,
    tasks: Mutex<Vec<Task>>,
    /// the verification that is going on (CHAT-302), and the handler that hears the requests of other devices (CHAT-303)
    pub(super) flow: Mutex<super::chat_trust::Flow>,
    handler: Mutex<Option<EventHandlerHandle>>,
    /// the handlers that tell of edits and deletions (CHAT-438)
    follow: Mutex<Vec<EventHandlerHandle>>,
    /// the sending settings (CHAT-516, CHAT-517), shared with the hub
    policy: Arc<Mutex<SendPolicy>>,
    /// told when message keys were saved: the previews of the room list may be readable now (CHAT-320, CHAT-325)
    pub(super) keys: Arc<Notify>,
    /// the IDs of the messages given to the send queue, in the account's own store (EXT-414, #1545)
    pub(super) ids: super::chat_ids::IdBook,
    /// the gate of the send queues (CHAT-584, `chat_resend`); only for a host that can ask about old messages (EXT-500)
    resend: Option<UnboundedSender<Signal>>,
}

/// The outcome of a command with what it came with (the number of the connection, #1532, and the message's ID, #1545), when it came with any.
pub(super) fn numbered(tag: Tag, update: ChatUpdate) -> ChatUpdate {
    if tag == Tag::default() {
        update
    } else {
        ChatUpdate::Outcome { tag, update: Box::new(update) }
    }
}

pub(super) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Hub {
    fn tell(&self, account: &str, update: ChatUpdate) {
        self.out.send(Event::Chat { account: account.to_string(), update: Box::new(update) });
    }

    /// The account's chat comes up: its client (restored when it is not running), its sync, its room list.
    pub(super) async fn chat_start(&self, account: &str) {
        {
            let mut chats = lock(&self.chats);
            if let Some(slot) = chats.get(account) {
                // the window may have missed a question
                if let Slot::Running(rt) = slot {
                    rt.signal(Signal::Retell);
                }
                return;
            }
            chats.insert(account.to_string(), Slot::Starting(vec![]));
        }
        let failed = |why: String| {
            lock(&self.chats).remove(account);
            self.tell(account, ChatUpdate::Account(AccountInfo { display_name: String::new(), avatar: None, sync: SyncState::Error(why), trust: TrustState::default(), backup: Default::default() }));
        };
        let record = match self.record(account) {
            Ok(r) => r,
            Err(why) => return failed(why),
        };
        let client = match self.client_of(&record).await {
            Ok(c) => c,
            Err(why) => return failed(why),
        };
        let asks = self.asks.load(std::sync::atomic::Ordering::SeqCst);
        let rt = match ChatRt::start(account, client, self.out.clone(), self.policy.clone(), asks).await {
            Ok(rt) => rt,
            Err(why) => return failed(why),
        };
        let waiting = match lock(&self.chats).insert(account.to_string(), Slot::Running(rt.clone())) {
            Some(Slot::Starting(commands)) => commands,
            _ => vec![],
        };
        for (command, tag) in waiting {
            rt.command(command, tag);
        }
    }

    /// The account's chat ends: its timelines and its sync stop. The account stays signed in.
    pub(super) async fn chat_stop(&self, account: &str) {
        let slot = lock(&self.chats).remove(account);
        if let Some(Slot::Running(rt)) = slot {
            rt.stop().await;
        }
    }

    pub(super) async fn chat_command(&self, account: &str, command: ChatCommand, tag: Tag) {
        // a question about stored IDs is nobody's typing: with no running chat it is answered at once with an error, which the host reads as "not now" (EXT-414)
        if let ChatCommand::Stored { request, .. } = &command {
            if !matches!(lock(&self.chats).get(account), Some(Slot::Running(_))) {
                self.tell(account, ChatUpdate::Stored { request: *request, answer: Err("This account's chat is not running.".to_string()) });
                return;
            }
        }
        let rt = {
            let mut chats = lock(&self.chats);
            match chats.get_mut(account) {
                Some(Slot::Starting(waiting)) => {
                    waiting.push((command, tag));
                    return;
                }
                Some(Slot::Running(rt)) => rt.clone(),
                None => {
                    drop(chats);
                    self.tell(account, ChatUpdate::Error("This account's chat is not running.".into()));
                    return;
                }
            }
        };
        rt.command(command, tag);
    }

    /// Forget an account here: its chat first, then the files.
    pub(super) async fn forget_with_chat(&self, record: &super::accounts::Record) -> Result<(), String> {
        self.chat_stop(&record.id).await;
        self.forget(record).await
    }
}

/// A stream of the reasons to read the room list again.
pub(super) type Wakeups<'a> = std::pin::Pin<Box<dyn futures_util::Stream<Item = ()> + Send + 'a>>;

/// The reasons together: one `()` for each, and nothing (no timer) while none comes (CHAT-325).
pub(super) fn list_wakeups<'a>(reasons: Vec<Wakeups<'a>>) -> impl futures_util::Stream<Item = ()> + 'a {
    futures_util::stream::select_all(reasons)
}

/// One `()` each time `notify` is told (a telling that comes before the wait is kept for it).
pub(super) fn notified(notify: Arc<Notify>) -> impl futures_util::Stream<Item = ()> {
    futures_util::stream::unfold(notify, |n| async move {
        n.notified().await;
        Some(((), n))
    })
}

/// Gives the gate what the SDK's send queues tell, as long as the chat runs.
async fn hear_queues(mut updates: tokio::sync::broadcast::Receiver<matrix_sdk::send_queue::SendQueueUpdate>, gate: UnboundedSender<Signal>) {
    loop {
        let signal = match updates.recv().await {
            Ok(update) => chat_resend::signal_of(&update),
            Err(RecvError::Lagged(_)) => Some(Signal::All),
            Err(RecvError::Closed) => return,
        };
        if signal.is_some_and(|s| gate.send(s).is_err()) {
            return;
        }
    }
}

/// How the sync services' states read to the person.
/// A failed room list says why when it can: `reason` is the SDK's own error text (`diag::last_sync_error`, scrubbed), else the last error of the
/// sync service, else the state the list failed in (the state itself carries no error, #1360, EXT-285).
pub(super) fn sync_state(service: &SyncServiceState, list: &ListState, reason: Option<&str>) -> SyncState {
    match service {
        SyncServiceState::Idle | SyncServiceState::Terminated => SyncState::Offline,
        SyncServiceState::Offline => SyncState::Error("the server cannot be reached; trying again".into()),
        SyncServiceState::Error(e) => SyncState::Error(scrub::reason(&e.to_string())),
        SyncServiceState::Running => match list {
            ListState::Running => SyncState::Syncing,
            ListState::Error { from } => SyncState::Error(match reason {
                Some(why) => format!("the room list could not be synced: {why}"),
                None => format!("the room list could not be synced (it failed in the state {from:?})"),
            }),
            ListState::Terminated { .. } => SyncState::Offline,
            _ => SyncState::Connecting,
        },
    }
}

/// What the device can do with encrypted history (CHAT-300). `trusted`: the device list calls this device verified, which also asks whether the
/// person verified the account's identity here. The SDK's state alone says only that the identity which the server shows signed the device.
fn trust_of(verification: &VerificationState, trusted: bool, recovery: RecoveryState) -> TrustState {
    match (verification, trusted, recovery) {
        (VerificationState::Verified, true, RecoveryState::Incomplete) => TrustState::NeedsRecoveryKey,
        (VerificationState::Verified, true, _) => TrustState::Verified,
        _ => TrustState::Unverified,
    }
}

impl ChatRt {
    async fn start(account: &str, client: Client, out: Out, policy: Arc<Mutex<SendPolicy>>, asks: bool) -> Result<Arc<ChatRt>, String> {
        // before anything makes a room's queue: the gate alone switches them on (CHAT-584)
        let gate = if asks {
            super::chat_send::hold_queues(&client).await;
            let updates = super::chat_send::queue_updates(&client);
            let (signals, heard) = tokio::sync::mpsc::unbounded_channel();
            Some((signals, heard, updates))
        } else {
            None
        };
        // every media file of the account, avatars and thumbnails too, is read within the cap (SEC-059)
        capped_media::install(&client).await;
        let sync = SyncService::builder(client.clone()).with_offline_mode().build().await.map_err(|e| format!("The sync could not be set up: {e}"))?;
        let spaces = SpaceService::new(client.clone()).await;
        let display_name = client.user_id().map(|u| u.localpart().to_string()).unwrap_or_default();
        let info = AccountInfo { display_name, avatar: None, sync: SyncState::Connecting, trust: TrustState::Unverified, backup: Default::default() };
        let rt = Arc::new(ChatRt {
            account: account.to_string(),
            out,
            client,
            sync: Arc::new(sync),
            spaces,
            info: Mutex::new(info),
            timelines: Mutex::new(HashMap::new()),
            subscribed: Mutex::new(HashSet::new()),
            tasks: Mutex::new(vec![]),
            flow: Mutex::new(Default::default()),
            handler: Mutex::new(None),
            follow: Mutex::new(vec![]),
            policy,
            keys: Arc::new(Notify::new()),
            ids: super::chat_ids::IdBook::new(),
            resend: gate.as_ref().map(|(signals, _, _)| signals.clone()),
        });
        rt.publish_info(|_| {});
        // another device of the account asks to verify this one (CHAT-303); the handler does not keep the chat alive
        let weak = Arc::downgrade(&rt);
        let handle = rt.client.add_event_handler(move |event: ToDeviceKeyVerificationRequestEvent| {
            let weak = weak.clone();
            async move {
                if let Some(rt) = weak.upgrade() {
                    rt.incoming(event.sender, event.content.transaction_id.to_string()).await;
                }
            }
        });
        *lock(&rt.handler) = Some(handle);
        *lock(&rt.follow) = rt.follow_sync();
        let mut tasks = vec![Task(tokio::spawn(rt.clone().watch_sync())), Task(tokio::spawn(rt.clone().watch_trust())), Task(tokio::spawn(rt.clone().watch_rooms())), Task(tokio::spawn(rt.clone().watch_keys()))];
        if let Some((signals, heard, updates)) = gate {
            let gate = Gate::new(super::chat_send::SdkQueues(rt.client.clone()), Arc::new(chat_resend::system_now));
            let (out, account) = (rt.out.clone(), rt.account.clone());
            let tell = move |update| out.send(Event::Chat { account: account.clone(), update: Box::new(update) });
            tasks.push(Task(tokio::spawn(chat_resend::drive(gate, heard, signals.clone(), tell))));
            tasks.push(Task(tokio::spawn(hear_queues(updates, signals))));
        }
        *lock(&rt.tasks) = tasks;
        rt.sync.start().await;
        Ok(rt)
    }

    pub(super) fn tell(&self, update: ChatUpdate) {
        self.out.send(Event::Chat { account: self.account.clone(), update: Box::new(update) });
    }

    /// Tells the gate of the send queues, when there is one.
    fn signal(&self, signal: Signal) {
        if let Some(gate) = &self.resend {
            // the gate is gone only when the chat stops
            let _ = gate.send(signal);
        }
    }

    /// Tells what became of a command: with what it came with (the number of the connection that gave it, #1532, and the message's ID, #1545), else as it is.
    pub(super) fn outcome(&self, tag: Tag, update: ChatUpdate) {
        self.tell(numbered(tag, update));
    }

    /// Change what is known of the account and tell the window the new whole.
    fn publish_info(&self, change: impl FnOnce(&mut AccountInfo)) {
        let snapshot = {
            let mut info = lock(&self.info);
            change(&mut info);
            info.clone()
        };
        self.tell(ChatUpdate::Account(snapshot));
    }

    async fn stop(&self) {
        if let Some(handle) = lock(&self.handler).take() {
            self.client.remove_event_handler(handle);
        }
        for handle in std::mem::take(&mut *lock(&self.follow)) {
            self.client.remove_event_handler(handle);
        }
        *lock(&self.flow) = Default::default();
        lock(&self.tasks).clear();
        lock(&self.timelines).clear();
        self.sync.stop().await;
    }

    /// The state of the connection, as long as the chat runs.
    async fn watch_sync(self: Arc<Self>) {
        let rls = self.sync.room_list_service();
        let (service, list) = (self.sync.state(), rls.state());
        let both = futures_util::stream::select(service.clone().map(|_| ()), list.clone().map(|_| ()));
        futures_util::pin_mut!(both);
        // the last error the service had: it is `Running` again (and the list still in error) when the supervisor has tried again
        let mut last_service_error: Option<String> = None;
        let mut syncing = false;
        loop {
            let service_state = service.get();
            if let SyncServiceState::Error(e) = &service_state {
                last_service_error = Some(scrub::reason(&e.to_string()));
            }
            let reason = super::diag::last_sync_error().or_else(|| last_service_error.clone());
            let state = sync_state(&service_state, &list.get(), reason.as_deref());
            // the sync runs again: what waits goes out (CHAT-584)
            if state == SyncState::Syncing && !syncing {
                self.signal(Signal::Connected);
            }
            syncing = state == SyncState::Syncing;
            self.publish_info(|i| i.sync = state);
            if both.next().await.is_none() {
                break;
            }
        }
    }

    /// Whether this device is verified, whether it still lacks the message keys, and what the key backup is doing.
    async fn watch_trust(self: Arc<Self>) {
        let encryption = self.client.encryption();
        let verification = encryption.verification_state();
        let recovery = encryption.recovery();
        let backups = encryption.backups();
        // the account's own identity is trusted, or no longer, without a change of the state above
        let own = self.client.user_id().map(ToOwned::to_owned);
        let identity = futures_util::stream::iter(encryption.user_identities_stream().await.ok()).flatten().filter_map(|u| {
            let ours = own.as_ref().is_some_and(|own| u.new.contains_key(own) || u.changed.contains_key(own));
            std::future::ready(ours.then_some(()))
        });
        let states = futures_util::stream::select(verification.clone().map(|_| ()), recovery.state_stream().map(|_| ()));
        let all = futures_util::stream::select(futures_util::stream::select(states, identity), backups.state_stream().map(|_| ()));
        futures_util::pin_mut!(all);
        loop {
            let trusted = matches!(encryption.get_own_device().await, Ok(Some(d)) if d.is_verified_with_cross_signing());
            let (trust, backup) = (trust_of(&verification.get(), trusted, recovery.state()), super::chat_trust::backup_of(backups.state()));
            self.publish_info(|i| {
                i.trust = trust;
                i.backup = backup;
            });
            if all.next().await.is_none() {
                break;
            }
        }
    }

    /// The room list: every joined room, with the children of the spaces, told whole when it changed.
    async fn watch_rooms(self: Arc<Self>) {
        let rls = self.sync.room_list_service();
        let list = match rls.all_rooms().await {
            Ok(l) => l,
            Err(e) => return self.tell(ChatUpdate::Error(format!("The room list could not be set up: {e}"))),
        };
        // the whole list is wanted, not a page of it
        let (changes, controller) = list.entries_with_dynamic_adapters(5000);
        controller.set_filter(Box::new(new_filter_all(vec![])));
        // the account's push rules (CHAT-170): read once, kept current by the sync, and a change of them is a change of the
        // list (a room muted in Element, a keyword added)
        let settings = self.client.notification_settings().await;
        let pushed = futures_util::stream::unfold(settings.subscribe_to_changes(), |mut rx| async move {
            // a receiver that fell behind missed some changes: one change says as much as several
            match rx.recv().await {
                Ok(()) | Err(RecvError::Lagged(_)) => Some(((), rx)),
                Err(RecvError::Closed) => None,
            }
        });
        // everything that can change the list wakes it, and nothing else does (CHAT-325): the room list itself (its rooms, their
        // unread counts, names and latest events), the spaces, the push rules, and the keys that make a preview readable
        let (_, spaces) = self.spaces.subscribe_to_space_filters().await;
        let changes = list_wakeups(vec![Box::pin(changes.map(|_| ())), Box::pin(pushed), Box::pin(spaces.map(|_| ())), Box::pin(notified(self.keys.clone()))]);
        futures_util::pin_mut!(changes);
        let mut last: Vec<RoomSummary> = vec![];
        let mut first = true;
        loop {
            let rooms = self.rooms(&settings).await;
            if first || rooms != last {
                first = false;
                last = rooms.clone();
                self.tell(ChatUpdate::Rooms(vec![RoomDiff::Reset(rooms)]));
            }
            if changes.next().await.is_none() {
                break;
            }
        }
    }

    async fn rooms(&self, settings: &NotificationSettings) -> Vec<RoomSummary> {
        let mut children: HashMap<String, Vec<String>> = HashMap::new();
        for filter in self.spaces.space_filters().await {
            let kids = children.entry(filter.space_room.room_id.to_string()).or_default();
            for d in &filter.descendants {
                if !kids.contains(&d.to_string()) {
                    kids.push(d.to_string());
                }
            }
        }
        let mut rooms = vec![];
        let latest = self.client.latest_events().await;
        for room in self.client.joined_rooms() {
            // the SDK works out a room's latest event only for the rooms it is told to listen to (the preview, CHAT-320)
            if let Some(latest) = latest {
                let _ = latest.listen_to_room(room.room_id()).await;
            }
            let raw = chat_sdk::room(&room, settings).await;
            let kids = children.get(&raw.id).cloned().unwrap_or_default();
            rooms.push(chat_map::room_summary(raw, &kids));
        }
        rooms.sort_by(|a, b| a.id.cmp(&b.id));
        rooms
    }

    /// What the window asks (read-only, CHAT-100). Each request is a task of its own: a slow one holds up no other.
    /// `tag` is what the command came with (#1532, #1545): the tasks that tell an outcome (`send`, `send_in`, `edit`, `send_file`) put it on that
    /// outcome ([`ChatRt::outcome`]), and write the ID down after the SDK stored the request; it is never kept in the state of the account.
    pub(super) fn command(self: &Arc<Self>, command: ChatCommand, tag: Tag) {
        let rt = self.clone();
        match command {
            // which of the IDs does the account's store know (EXT-414): the local store only, no server
            ChatCommand::Stored { request, ask, forget } => rt.answer_stored(request, ask, forget),
            ChatCommand::OpenRoom { room } => {
                tokio::spawn(async move { rt.open(TimelineId::room(&room)).await });
            }
            ChatCommand::OpenThread { room, root } => {
                tokio::spawn(async move { rt.open(TimelineId::thread(&room, &root)).await });
            }
            ChatCommand::CloseTimeline(id) => {
                lock(&self.timelines).remove(&id);
            }
            ChatCommand::Paginate(id) => {
                tokio::spawn(async move { rt.paginate(id).await });
            }
            ChatCommand::FetchMedia(key) => {
                tokio::spawn(async move { rt.fetch(key).await });
            }
            ChatCommand::ArchiveFile(key, max) => {
                tokio::spawn(async move { rt.fetch_for_archive(key, max).await });
            }
            ChatCommand::ArchiveRefresh { room, events } => {
                tokio::spawn(async move { rt.archive_refresh(room, events).await });
            }
            ChatCommand::ArchiveCatchUp { room, anchors, limit } => {
                tokio::spawn(async move { rt.archive_catch_up(room, anchors, limit).await });
            }
            ChatCommand::Trust(cmd) => rt.trust_command(cmd),
            // the writes of the box and the menu of a message (CHAT-501): each is a call of `chat_send.rs`
            ChatCommand::Send { room, message } => {
                tokio::spawn(async move { rt.send(room, message, tag).await });
            }
            ChatCommand::SendThread { room, root, message } => {
                tokio::spawn(async move { rt.send_in(TimelineId::thread(&room, &root), None, message, tag).await });
            }
            ChatCommand::Reply { timeline, to, message } => {
                tokio::spawn(async move { rt.send_in(timeline, Some(to), message, tag).await });
            }
            ChatCommand::React { timeline, item, key } => {
                tokio::spawn(async move { rt.react(timeline, item, key).await });
            }
            ChatCommand::SendFile { room, file } => {
                tokio::spawn(async move { rt.send_file(room, file, tag).await });
            }
            // a read: the server's limit for an upload (CHAT-524)
            ChatCommand::UploadLimit => {
                tokio::spawn(async move {
                    let limit = rt.client.load_or_fetch_max_upload_size().await.ok().map(u64::from);
                    rt.tell(ChatUpdate::UploadLimit(limit));
                });
            }
            ChatCommand::Cancel { room, item } => {
                tokio::spawn(async move { rt.cancel(room, item).await });
            }
            ChatCommand::Retry { room, item } => {
                tokio::spawn(async move { rt.retry(room, item).await });
            }
            ChatCommand::RetryChange { timeline, item, kind } => {
                tokio::spawn(async move { rt.change(timeline, item, kind, false).await });
            }
            ChatCommand::DiscardChange { timeline, item, kind } => {
                tokio::spawn(async move { rt.change(timeline, item, kind, true).await });
            }
            ChatCommand::Edit { timeline, item, message } => {
                tokio::spawn(async move { rt.edit(timeline, item, message, tag).await });
            }
            ChatCommand::Delete { room, item, reason } => {
                tokio::spawn(async move { rt.delete(room, item, reason).await });
            }
            ChatCommand::Typing { room, on } => {
                tokio::spawn(async move { rt.typing(room, on).await });
            }
            ChatCommand::MarkRead { room, public } => {
                tokio::spawn(async move { rt.mark_read(room, public).await });
            }
            ChatCommand::ResolveIdentity { user, action } => {
                tokio::spawn(async move {
                    if let Err(why) = super::chat_send::resolve_identity(&rt.client, &user, action).await {
                        rt.tell(ChatUpdate::Error(why));
                    }
                });
            }
            // the one write of the room menu (CHAT-530): the answer is the changed list of rooms, or the failure
            ChatCommand::SetNotifyMode { room, mode } => {
                tokio::spawn(async move {
                    if let Err(why) = super::chat_send::set_notify_mode(&rt.client, &room, mode).await {
                        rt.tell(ChatUpdate::NotifyModeFailed { room, why });
                    }
                });
            }
            // the answer about messages that waited too long (CHAT-583)
            ChatCommand::Held { room, send, set } => rt.signal(Signal::Answer { room, send, set }),
            // the favourite mark (CHAT-543): the answer is the changed list of rooms (the tag is account data, so the sync
            // changes the room's info, which wakes the list), or the failure
            ChatCommand::SetFavourite { room, on } => {
                tokio::spawn(async move {
                    if let Err(why) = super::chat_send::set_favourite(&rt.client, &room, on).await {
                        rt.tell(ChatUpdate::FavouriteFailed { room, why });
                    }
                });
            }
        }
    }

    /// Open the timeline of a room or of a thread: the items so far arrive as a `Reset`, then every change.
    async fn open(self: Arc<Self>, id: TimelineId) {
        if lock(&self.timelines).contains_key(&id) {
            return;
        }
        match self.build(&id).await {
            Ok(open) => {
                lock(&self.timelines).insert(id, open);
            }
            Err(why) => {
                // an empty timeline that says why, so the window does not wait for it
                self.tell(ChatUpdate::Timeline { id, diffs: vec![crate::model::TimelineDiff::Reset(vec![])] });
                self.tell(ChatUpdate::Error(why));
            }
        }
    }

    async fn build(self: &Arc<Self>, id: &TimelineId) -> Result<Open, String> {
        let room_id = RoomId::parse(&id.room).map_err(|_| "This is not the address of a room.".to_string())?;
        let room = self.client.get_room(&room_id).ok_or_else(|| "This room is not known to the account (any more).".to_string())?;
        let focus = match &id.thread {
            Some(root) => TimelineFocus::Thread { thread_id: EventId::parse(root).map_err(|_| "This is not the address of a message.".to_string())?.to_owned() },
            None => TimelineFocus::Live { hide_threaded_events: true },
        };
        // an open room gets its full sync (a longer timeline of recent events)
        let wanted: Vec<OwnedRoomId> = {
            let mut subscribed = lock(&self.subscribed);
            subscribed.insert(room_id.clone());
            subscribed.iter().cloned().collect()
        };
        let refs: Vec<&RoomId> = wanted.iter().map(|r| r.as_ref()).collect();
        self.sync.room_list_service().set_room_subscriptions(&refs).await;
        let receipts = lock(&self.policy).receipts;
        let timeline = TimelineBuilder::new(&room).with_focus(focus).track_read_marker_and_receipts(super::chat_send::receipt_tracking(receipts)).build().await.map_err(|e| format!("The timeline could not be opened: {e}"))?;
        let (items, changes) = timeline.subscribe().await;
        let (rt, id, room_id) = (self.clone(), id.clone(), room_id.to_string());
        let own = self.client.user_id().map(ToString::to_string).unwrap_or_default();
        let task = tokio::spawn(async move {
            let ctx = Ctx { room_id: &room_id, own_user: &own };
            let convert = |item: Arc<matrix_sdk_ui::timeline::TimelineItem>| chat_map::item(chat_sdk::item(&item), &ctx);
            let mut mapper = DiffMapper::default();
            let first = mapper.apply(VectorDiff::Reset { values: items.into_iter().map(convert).collect() });
            rt.tell(ChatUpdate::Timeline { id: id.clone(), diffs: first });
            futures_util::pin_mut!(changes);
            while let Some(batch) = changes.next().await {
                let diffs: Vec<_> = batch.into_iter().flat_map(|d| mapper.apply(d.map(convert))).collect();
                if !diffs.is_empty() {
                    rt.tell(ChatUpdate::Timeline { id: id.clone(), diffs });
                }
            }
        });
        Ok(Open { timeline: Arc::new(timeline), _task: Task(task) })
    }

    /// The open timeline of a room, built when the window has not asked for it yet (a message of the box comes from the
    /// open room, so it is there).
    async fn room_timeline(self: &Arc<Self>, room: &str) -> Result<Arc<Timeline>, String> {
        self.timeline_of(&TimelineId::room(room)).await
    }

    /// The timeline of a room or of one of its threads, built when the window has not asked for it yet.
    async fn timeline_of(self: &Arc<Self>, id: &TimelineId) -> Result<Arc<Timeline>, String> {
        self.clone().open(id.clone()).await;
        lock(&self.timelines).get(id).map(|o| o.timeline.clone()).ok_or_else(|| "The timeline of this room is not open.".to_string())
    }

    /// A reply (CHAT-535) or a message of a thread's box (CHAT-536), after its hold (CHAT-509), is given to the send queue
    /// through the timeline of the box: the room's or the thread's. When that is not possible the text goes back to the box
    /// it came from, with its strip; it is never dropped.
    async fn send_in(self: Arc<Self>, timeline: TimelineId, reply: Option<String>, message: Outgoing, tag: Tag) {
        let sent = self
            .ids
            .stored_then(self.client.state_store(), tag.send_id.as_deref(), async {
                let room_id = RoomId::parse(&timeline.room).map_err(|_| "This is not the address of a room.".to_string())?;
                let r = self.client.get_room(&room_id).ok_or_else(|| "This room is not known to the account (any more).".to_string())?;
                if super::chat_send::encryption_state(&r).await? == crate::model::Encryption::Unknown {
                    return Err("Whether this room is encrypted cannot be told yet.".to_string());
                }
                let tl = self.timeline_of(&timeline).await?;
                match &reply {
                    Some(to) => super::chat_send::reply(&tl, to, &message).await,
                    None => super::chat_send::send(&tl, &message).await,
                }
            })
            .await;
        match sent {
            Ok(()) => self.outcome(tag, ChatUpdate::Queued { room: timeline.room }),
            Err(why) => self.outcome(tag, ChatUpdate::NotSentIn { timeline, reply, message, why }),
        }
    }

    /// Toggle an own reaction (CHAT-537). A failure is told in words; the SDK has not changed the chip then.
    async fn react(self: Arc<Self>, timeline: TimelineId, item: String, key: String) {
        let tl = lock(&self.timelines).get(&timeline).map(|o| o.timeline.clone());
        let result = match tl {
            Some(tl) => super::chat_send::react(&tl, &item, &key).await.map(|_| ()),
            None => Err("The timeline of this message is not open.".to_string()),
        };
        if let Err(why) = result {
            self.tell(ChatUpdate::Error(why));
        }
    }

    /// A message of the box, after its hold (CHAT-509), is given to the room's send queue (CHAT-510). When that is not
    /// possible the message goes back to the box with the reason; it is never dropped.
    async fn send(self: Arc<Self>, room: String, message: Outgoing, tag: Tag) {
        let sent = self
            .ids
            .stored_then(self.client.state_store(), tag.send_id.as_deref(), async {
                let room_id = RoomId::parse(&room).map_err(|_| "This is not the address of a room.".to_string())?;
                let r = self.client.get_room(&room_id).ok_or_else(|| "This room is not known to the account (any more).".to_string())?;
                // the state of the moment (CHAT-514): a room whose encryption cannot be told is not written to
                if super::chat_send::encryption_state(&r).await? == crate::model::Encryption::Unknown {
                    return Err("Whether this room is encrypted cannot be told yet.".to_string());
                }
                let timeline = self.room_timeline(&room).await?;
                super::chat_send::send(&timeline, &message).await
            })
            .await;
        // `Timeline::send` returns once the SDK has saved the event in the account's store (its send queue is stored, the
        // call waits for `save_send_queue_request`): from then on a quit cannot lose it, and the window may close (CHAT-509)
        match sent {
            Ok(()) => self.outcome(tag, ChatUpdate::Queued { room }),
            Err(why) => self.outcome(tag, ChatUpdate::NotSent { room, message, why }),
        }
    }

    /// The answer of `chat/stored` (EXT-414): the IDs of `ask` that the account's store knows, then `forget` is dropped; the local store only.
    fn answer_stored(self: &Arc<Self>, request: u64, ask: Vec<String>, forget: Vec<String>) {
        let rt = self.clone();
        tokio::spawn(async move {
            let answer = rt.ids.answer(rt.client.state_store(), &ask, &forget).await;
            rt.tell(ChatUpdate::Stored { request, answer });
        });
    }

    /// The open timeline of a room that has this event, which must be the account's own message (CHAT-533, CHAT-534; moderation is
    /// out of scope, CHAT-523): the room's own timeline, else one of its threads.
    async fn timeline_holding(self: &Arc<Self>, room: &str, item: &str) -> Result<Arc<Timeline>, String> {
        let mut open: Vec<(TimelineId, Arc<Timeline>)> = lock(&self.timelines).iter().filter(|(id, _)| id.room == room).map(|(id, o)| (id.clone(), o.timeline.clone())).collect();
        open.sort_by_key(|(id, _)| id.thread.is_some());
        for (_, timeline) in open {
            match chat_sdk::find_own(&timeline, item).await {
                Some(true) => return Ok(timeline),
                Some(false) => return Err("Only your own messages can be edited or deleted here.".to_string()),
                None => {}
            }
        }
        Err("This message is not in a timeline that is open.".to_string())
    }

    /// An edit of an own message, after its hold (CHAT-533): the SDK sends the `m.replace`. When that is not possible the
    /// text goes back to the box, in edit mode, with the reason; it is never dropped.
    async fn edit(self: Arc<Self>, timeline_id: TimelineId, item: String, message: Outgoing, tag: Tag) {
        let room = timeline_id.room.clone();
        let edited = self
            .ids
            .stored_then(self.client.state_store(), tag.send_id.as_deref(), async {
                let room_id = RoomId::parse(&room).map_err(|_| "This is not the address of a room.".to_string())?;
                let r = self.client.get_room(&room_id).ok_or_else(|| "This room is not known to the account (any more).".to_string())?;
                if super::chat_send::encryption_state(&r).await? == crate::model::Encryption::Unknown {
                    return Err("Whether this room is encrypted cannot be told yet.".to_string());
                }
                let timeline = self.timeline_holding(&room, &item).await?;
                super::chat_send::edit(&timeline, &item, &message).await
            })
            .await;
        match edited {
            Ok(()) => self.outcome(tag, ChatUpdate::Queued { room }),
            Err(why) => self.outcome(tag, ChatUpdate::EditNotSent { timeline: timeline_id, item, message, why }),
        }
    }

    /// The deletion of an own message (CHAT-534): queued by the SDK. Nothing is told when it was taken: the redaction comes back
    /// by the sync, and that is what the archive follows (CHAT-438). A refusal is told in words.
    async fn delete(self: Arc<Self>, room: String, item: String, reason: Option<String>) {
        let deleted = async {
            let timeline = self.timeline_holding(&room, &item).await?;
            super::chat_send::redact(&timeline, &item, reason.as_deref()).await
        }
        .await;
        if let Err(why) = deleted {
            self.tell(ChatUpdate::DeleteFailed { room, item, why });
        }
    }

    /// A file of the box, after the person confirmed it (CHAT-525) and its text went (CHAT-528), is given to the room's send queue.
    /// A file larger than the server takes is refused before it is handed over, naming both sizes (CHAT-524); when that
    /// is not possible the answer says why in words and holds nothing of the file (CHAT-529).
    async fn send_file(self: Arc<Self>, room: String, file: crate::model::FileOut, tag: Tag) {
        use crate::text::size_words;
        let name = file.name.clone();
        let sent = self
            .ids
            .stored_then(self.client.state_store(), tag.send_id.as_deref(), async {
                let room_id = RoomId::parse(&room).map_err(|_| "This is not the address of a room.".to_string())?;
                let r = self.client.get_room(&room_id).ok_or_else(|| "This room is not known to the account (any more).".to_string())?;
                if super::chat_send::encryption_state(&r).await? == crate::model::Encryption::Unknown {
                    return Err("Whether this room is encrypted cannot be told yet.".to_string());
                }
                if let Ok(limit) = self.client.load_or_fetch_max_upload_size().await {
                    let limit = u64::from(limit);
                    if file.bytes.len() as u64 > limit {
                        return Err(format!("The file is {}, and the server takes {} at most.", size_words(file.bytes.len() as u64), size_words(limit)));
                    }
                }
                let timeline = self.room_timeline(&room).await?;
                super::chat_send::send_file(&timeline, &file).await
            })
            .await;
        match sent {
            Ok(()) => self.outcome(tag, ChatUpdate::FileQueued { room, name }),
            Err(why) => self.outcome(tag, ChatUpdate::FileNotSent { room, name, why }),
        }
    }

    async fn cancel(self: Arc<Self>, room: String, item: String) {
        let timeline = lock(&self.timelines).get(&TimelineId::room(&room)).map(|o| o.timeline.clone());
        let result = match timeline {
            Some(timeline) => super::chat_send::cancel(&timeline, &item).await.map(|_| ()),
            None => Err("The timeline of this room is not open.".to_string()),
        };
        if let Err(why) = result {
            self.tell(ChatUpdate::Error(why));
        }
    }

    async fn retry(self: Arc<Self>, room: String, item: String) {
        let timeline = lock(&self.timelines).get(&TimelineId::room(&room)).map(|o| o.timeline.clone());
        let result = match timeline {
            Some(timeline) => super::chat_send::retry(&timeline, &item).await,
            None => Err("The timeline of this room is not open.".to_string()),
        };
        if let Err(why) = result {
            self.tell(ChatUpdate::Error(why));
        }
    }

    /// The edit or the deletion of an own message that the send queue gave up on is tried again or dropped (#863), in the timeline that
    /// shows the message. The item itself tells how it went (the SDK's `edit_send_state` and `redaction_send_state`); a call that cannot be made
    /// is told in words.
    async fn change(self: Arc<Self>, id: TimelineId, item: String, kind: crate::model::ChangeKind, discard: bool) {
        let timeline = lock(&self.timelines).get(&id).map(|o| o.timeline.clone());
        let result = match timeline {
            Some(timeline) if discard => super::chat_send::discard_change(&timeline, &item, kind).await,
            Some(timeline) => super::chat_send::retry_change(&timeline, &item, kind).await,
            None => Err("The timeline of this room is not open.".to_string()),
        };
        match result {
            Ok(true) => {}
            Ok(false) => self.tell(ChatUpdate::Error("This change has gone through in the meantime, or is gone.".to_string())),
            Err(why) => self.tell(ChatUpdate::Error(why)),
        }
    }

    /// A typing notice (CHAT-518); a failure is not told (a notice that did not go out is of no use to anyone).
    async fn typing(self: Arc<Self>, room: String, on: bool) {
        let Some(r) = RoomId::parse(&room).ok().and_then(|id| self.client.get_room(&id)) else { return };
        let _ = super::chat_send::typing(&r, on).await;
    }

    /// A read receipt for the open room (CHAT-517); a failure is not told.
    async fn mark_read(self: Arc<Self>, room: String, public: bool) {
        let timeline = lock(&self.timelines).get(&TimelineId::room(&room)).map(|o| o.timeline.clone());
        if let Some(timeline) = timeline {
            let _ = super::chat_send::mark_read(&timeline, public).await;
        }
    }

    /// A page of older items: they arrive as a `Prepend`, then the state of the pagination.
    async fn paginate(self: Arc<Self>, id: TimelineId) {
        let timeline = lock(&self.timelines).get(&id).map(|o| o.timeline.clone());
        let Some(timeline) = timeline else { return self.tell(ChatUpdate::Pagination { id, state: Pagination::Idle }) };
        let state = match timeline.paginate_backwards(30).await {
            Ok(true) => Pagination::Done,
            Ok(false) => Pagination::Idle,
            Err(e) => {
                self.tell(ChatUpdate::Error(format!("Older messages could not be loaded: {e}")));
                Pagination::Idle
            }
        };
        self.tell(ChatUpdate::Pagination { id, state });
    }

    /// A picture or a file, decrypted by the SDK (the SDK's own cache of it is in the account's encrypted store).
    async fn fetch(self: Arc<Self>, key: MediaKey) {
        let result = async {
            let source = chat_sdk::source_of(&key)?;
            // the cap holds while the bytes stream in: the body is read in chunks and dropped at the cap (SEC-059)
            capped_media::get(&self.client, &MediaRequestParameters { source, format: MediaFormat::File }, crate::MAX_CHAT_MEDIA_BYTES as u64, true).await
        }
        .await;
        self.tell(ChatUpdate::Media { key, result });
    }

    /// A file for the automatic archive (CHAT-420): decrypted by the SDK like any, but **not** put into its
    /// cache of media (`use_cache` is false), so a large file leaves no second copy in the encrypted store.
    /// The whole file is in memory until the window writes it to the vault, but no more bytes are read than
    /// `max`, the size the message claims (it passed the limit of the settings, SEC-059): a longer body stops there.
    async fn fetch_for_archive(self: Arc<Self>, key: MediaKey, max: u64) {
        let result = async {
            let source = chat_sdk::source_of(&key)?;
            capped_media::get(&self.client, &MediaRequestParameters { source, format: MediaFormat::File }, max, false).await
        }
        .await;
        self.tell(ChatUpdate::ArchiveFile { key, result });
    }
}

#[cfg(test)]
#[path = "chat_rt_gate_tests.rs"]
mod gate_tests;

#[cfg(test)]
mod trust_tests {
    use super::*;

    // spec: CHAT-300
    #[test]
    fn chat_300_a_device_counts_as_verified_only_when_the_identity_that_signed_it_is_trusted_here() {
        use {RecoveryState as R, TrustState as T, VerificationState as V};
        let cases = [
            (V::Verified, true, R::Enabled, T::Verified),
            (V::Verified, true, R::Incomplete, T::NeedsRecoveryKey),
            // signed by an identity that nobody verified on this device: the device list says "not verified" too
            (V::Verified, false, R::Enabled, T::Unverified),
            (V::Verified, false, R::Incomplete, T::Unverified),
            (V::Unverified, true, R::Enabled, T::Unverified),
            (V::Unknown, true, R::Enabled, T::Unverified),
        ];
        for (state, trusted, recovery, wanted) in cases {
            let case = format!("{state:?} {trusted} {recovery:?}");
            assert_eq!(trust_of(&state, trusted, recovery), wanted, "{case}");
        }
    }
}
