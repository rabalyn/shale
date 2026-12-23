//! The files of the box as the window runs them (CHAT-524 to CHAT-529, #847): the confirmation of each file, the check of
//! a note before it is sent, the read after the confirmation and the upload through the source's send queue.
//!
//! The pure parts are `composer::attach` (links, paths, the check, the read); the dialog is `composer::confirm_ui`. What
//! is here is the order of things:
//!
//! 1. the person sends the box: its `[[links]]` that are files become one [`Pending`] each (`ChatState::send_message`);
//! 2. the **first** pending one is checked on a worker thread ([`Pending::job`], busy task `chat-send-check`, with Cancel)
//!    and its dialog is shown; the others wait, so the dialogs come one after the other (CHAT-525);
//! 3. **Send file** (or **Send anyway (I checked)**) turns it into an [`Upload`]: a busy task `chat-send-file`, "Sending
//!    ‹name›…", with the progress and Cancel (CHAT-529), whose first step reads the file again and gives it up when it
//!    changed since the confirmation (the dialog then asks again, CHAT-524);
//! 4. the file goes to the source **after** the text of the same message has been handed over (CHAT-528), as
//!    [`ChatCommand::SendFile`], and the task lives as long as the timeline's local echo of the file says it is on its way;
//! 5. Cancel: before the file is queued the read stops; after, the echo is taken back like a message (`ChatCommand::Cancel`).

use super::{AccountRt, ChatState};
use crate::busy::{Busy, Cancel, Job, Key, Labeller, Task};
use crate::chat::composer::attach::{self, Candidate, CheckEnv, Prepared, ReadError};
use crate::chat::{ChatCommand, ChatRef, Content, FileOut, SendState, TimelineId, TimelineItem};
use crate::personal_data::KnownSource;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

/// The busy task of the check of a note before its dialog (CHAT-526, `busy-states.md`).
const CHECK: Key = Key::new("chat-send-check");
/// The busy task of a file that is on its way (CHAT-529).
const SEND: Key = Key::new("chat-send-file");
/// The busy task of a room's notification mode that is being saved (CHAT-529, CHAT-530).
const NOTIFY_MODE: Key = Key::new("chat-notify-mode");
/// The busy task of an account's client being built again after `chat_exclude_insecure_devices` changed (CHAT-529, CHAT-516).
const REBUILD: Key = Key::new("chat-send-rebuild");
/// How long a client that is built again is waited for before the task is dropped.
const REBUILD_WAIT: f64 = 120.0;
/// How long the check may take before it is given up as a failure (CHAT-526 c): a note is then not sendable.
pub const CHECK_TIMEOUT: f64 = 30.0;
/// How long the check waits for the server's upload limit before it takes the usual one.
const LIMIT_WAIT: f64 = 5.0;
/// How long the window waits for the local echo of a file that was queued to appear before it stops following it.
const ECHO_WAIT: f64 = 30.0;

/// What the app tells the files each frame: where the vault is and how it is checked.
#[derive(Clone, Default)]
pub struct Env {
    pub busy: Busy,
    /// the vault's root, `None` while none is open
    pub root: Option<PathBuf>,
    pub check: CheckEnv,
    /// the vault files with text that is only in memory (vault-relative): none of them is read until it is saved (DATA-041)
    pub unsaved: Vec<PathBuf>,
}

/// Where a file's dialog stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// being looked at (read, hashed, and a note checked for personal data): "Checking ‹name›…"
    Checking,
    Ready(Prepared),
    /// cannot be sent, in words (the check failed, timed out, or the file is not what a link says): fails closed (CHAT-526 c)
    Unsendable(String),
}

/// A file that waits for its confirmation: one dialog each (CHAT-525).
pub struct Pending {
    id: u64,
    /// the send it belongs to: the files of one press of Send are confirmed together or not at all
    session: u64,
    pub chat: ChatRef,
    pub cand: Candidate,
    pub stage: Stage,
    /// the note was opened from the dialog, and the dialog asked again (CHAT-526 a): "Send anyway (I checked)" is possible
    pub opened: bool,
    /// said above the buttons: the file changed after the confirmation and this asks again (CHAT-524)
    pub notice: Option<String>,
    since: f64,
    job: Option<Job<Result<Prepared, String>>>,
}

impl Pending {
    /// A file that waits for its confirmation in this state (the tests of the dialog's rules).
    #[cfg(test)]
    pub fn for_test(cand: Candidate, stage: Stage, opened: bool) -> Pending {
        Pending { id: 0, session: 0, chat: ChatRef { account: "a".into(), room: "!r".into() }, cand, stage, opened, notice: None, since: 0.0, job: None }
    }

    /// Why **Send file** is not possible yet, in words; `None` when it is (CHAT-525, CHAT-526). `limit` is the server's.
    pub fn blocked(&self, limit: Option<u64>) -> Option<String> {
        match &self.stage {
            Stage::Checking => Some("Checking…".into()),
            Stage::Unsendable(why) => Some(why.clone()),
            Stage::Ready(p) => match limit {
                Some(max) if p.size > attach::effective_cap(max) => Some(attach::too_big_words(p.size, max)),
                _ if p.needs_check() && !self.opened => Some("Open it and check it first, then this asks again.".into()),
                _ => None,
            },
        }
    }
}

/// The files of one press of Send, as far as they are confirmed.
pub struct Session {
    pub chat: ChatRef,
    /// the text of the box goes with them: it is taken when the last file was confirmed (CHAT-525)
    pub with_text: bool,
    pub confirmed: Vec<(Candidate, Prepared)>,
}

/// A confirmed file on its way (CHAT-528, CHAT-529).
pub struct Upload {
    pub chat: ChatRef,
    pub name: String,
    /// listed in the indicator while this lives
    _task: Task,
    cancel: Cancel,
    labeller: Labeller,
    stage: UploadStage,
    /// the `event_id` of the file's local echo in the timeline
    item: Option<String>,
    /// Cancel was passed on to the source
    cancelling: bool,
}

impl Upload {
    /// The file is in the source's hands: closing the window does not lose it.
    pub(super) fn is_given(&self) -> bool {
        matches!(self.stage, UploadStage::Given(_))
    }
}

enum UploadStage {
    /// reading the file again after the confirmation; the candidate and the confirmed file are kept for asking again
    Reading { job: Receiver<Result<Result<Vec<u8>, ReadError>, String>>, cand: Candidate, confirmed: Prepared },
    /// read, and waiting until the text of the same message has gone
    Waiting(FileOut),
    /// given to the source at this time of the window's clock
    Given(f64),
}

/// The files of the chat window.
#[derive(Default)]
pub struct Files {
    pub env: Env,
    /// the largest file each account's server takes, by account id: present once the source answered, `None` when it did not say
    pub limits: HashMap<String, Option<u64>>,
    /// the accounts whose limit was asked of the source
    asked: std::collections::HashSet<String>,
    pub asking: VecDeque<Pending>,
    sessions: HashMap<u64, Session>,
    pub uploads: Vec<Upload>,
    next: u64,
    /// the notes of the open vault for the check that is about to start (CHAT-526): offered by the window for the file in front, taken
    /// by the check's job (which builds the list of known contacts from it), and dropped when that file is no longer waiting for its check;
    /// with the root of the vault they are of, so those of a vault that was left are not used for the next one
    contacts: Option<(Option<PathBuf>, KnownSource)>,
    /// test: a read of the file of this name waits until its sender sends (or is dropped)
    #[cfg(test)]
    pub(in crate::chat) read_gates: HashMap<String, Receiver<()>>,
}

impl Files {
    /// The file whose dialog is shown (CHAT-525).
    pub fn front(&self) -> Option<&Pending> {
        self.asking.front()
    }

    /// The dialog of a file as the view `chat-confirm` shows it for the screenshots and the user guide (CHAT-531): the file is
    /// already looked at, with what is said of it.
    pub fn demo(&mut self, chat: &ChatRef, cand: Candidate, prepared: Prepared) {
        self.begin(chat, vec![cand], true, false, 0.0);
        if let Some(p) = self.asking.back_mut() {
            p.stage = Stage::Ready(prepared);
        }
    }

    /// Every frame, the window offers the notes of the open vault (`None`: no vault is open). `snapshot` is called only when a check is
    /// about to start (the file in front is being checked and its job has not begun) and none of this vault is held yet: once per check,
    /// and on every other frame nothing is taken. One that was taken for a file that no longer waits for its check is dropped (CHAT-526).
    pub fn offer_contacts(&mut self, snapshot: impl FnOnce() -> Option<KnownSource>) {
        let starting = self.asking.front().is_some_and(|p| p.stage == Stage::Checking && p.job.is_none());
        if !starting {
            self.contacts = None;
        } else if self.contacts.as_ref().is_none_or(|(root, _)| *root != self.env.root) {
            self.contacts = snapshot().map(|known| (self.env.root.clone(), known));
        }
    }

    /// The number of the file whose dialog is shown (the dialog gives Cancel the focus once per file).
    pub fn front_id(&self) -> u64 {
        self.front().map_or(0, |p| p.id)
    }

    /// The server's limit for the account of the file whose dialog is shown.
    pub fn limit_of_front(&self) -> Option<u64> {
        self.front().and_then(|p| self.limits.get(&p.chat.account).copied().flatten())
    }

    /// Files that were confirmed and have not been handed to the source yet (they would be lost when the window closes).
    /// test: the uploads that were read and wait for their turn to be given to the source
    #[cfg(test)]
    pub(in crate::chat) fn waiting(&self) -> usize {
        self.uploads.iter().filter(|u| matches!(u.stage, UploadStage::Waiting(_))).count()
    }

    pub fn unqueued(&self) -> usize {
        self.uploads.iter().filter(|u| !matches!(u.stage, UploadStage::Given(_))).count()
    }

    /// The source could not take a file (CHAT-528): its upload is over, the answer's words are the toast's.
    pub fn not_sent(&mut self, account: &str, room: &str, name: &str) {
        self.uploads.retain(|u| !(u.chat.account == account && u.chat.room == room && u.name == name && matches!(u.stage, UploadStage::Given(_)) && u.item.is_none()));
    }

    /// Nothing is being asked about, checked or uploaded: the window need not wake by itself.
    pub fn idle(&self) -> bool {
        self.asking.is_empty() && self.uploads.is_empty()
    }

    /// Whether a room's files are being asked about (its box does not send meanwhile, CHAT-525).
    pub fn asking_about(&self, chat: &ChatRef) -> bool {
        self.asking.iter().any(|p| &p.chat == chat)
    }

    /// Begin the questions of one send (CHAT-525): a dialog for each file, one after the other. Nothing leaves, and the box
    /// keeps its text and its chips, until every one was confirmed; Cancel on any of them ends the whole send (nothing was sent).
    /// `with_text`: the text of the box goes with the files (it is taken when the last was confirmed); a file that changed
    /// after its confirmation asks again on its own (`front`: before the others).
    pub fn begin(&mut self, chat: &ChatRef, files: Vec<Candidate>, with_text: bool, front: bool, now: f64) {
        self.next += 1;
        let session = self.next;
        self.sessions.insert(session, Session { chat: chat.clone(), with_text, confirmed: vec![] });
        for cand in files {
            self.next += 1;
            let pending = Pending { id: self.next, session, chat: chat.clone(), cand, stage: Stage::Checking, opened: false, notice: None, since: now, job: None };
            if front {
                self.asking.push_front(pending);
            } else {
                self.asking.push_back(pending);
            }
        }
    }

    /// Cancel on the dialog (CHAT-525): the whole send ends and nothing is sent; the box keeps its text and its chips.
    pub fn cancel_front(&mut self) {
        let Some(session) = self.asking.front().map(|p| p.session) else { return };
        for p in self.asking.iter().filter(|p| p.session == session) {
            if let Some(job) = &p.job {
                job.cancel();
            }
        }
        self.asking.retain(|p| p.session != session);
        self.sessions.remove(&session);
    }

    /// **Send file** (CHAT-525): the file whose dialog is shown is confirmed. False when it cannot be yet (see
    /// [`Pending::blocked`]). The session it belongs to is returned **when it was the last** of it: the send is complete.
    pub fn confirm_front(&mut self) -> Option<Session> {
        let limit = self.limit_of_front();
        let p = self.asking.front()?;
        let (Stage::Ready(prepared), None) = (&p.stage, p.blocked(limit)) else { return None };
        let (session, done) = (p.session, (p.cand.clone(), prepared.clone()));
        self.asking.pop_front();
        self.sessions.get_mut(&session)?.confirmed.push(done);
        if self.asking.iter().any(|p| p.session == session) {
            return None;
        }
        self.sessions.remove(&session)
    }

    /// Start the uploads of the files of a send that was confirmed whole (CHAT-525, CHAT-529): each is a busy task of its own,
    /// whose first step reads the file again.
    pub fn start_uploads(&mut self, chat: &ChatRef, confirmed: Vec<(Candidate, Prepared)>, wake: &crate::chat::Waker) -> Vec<String> {
        let mut failed = vec![];
        for (cand, prepared) in confirmed {
            let Some(root) = self.env.root.clone() else {
                failed.push(format!("{} was not sent: no vault is open.", cand.name));
                continue;
            };
            self.next += 1;
            let Some(mut task) = self.env.busy.begin(SEND.with(&self.next.to_string()), format!("Sending {}…", cand.name)) else { continue };
            let cancel = task.cancellable();
            let (flag, labeller, wake) = (cancel.flag(), task.labeller(), wake.clone());
            let cap = self.limits.get(&chat.account).copied().flatten().unwrap_or(attach::FALLBACK_CAP);
            let (read, confirmed) = (cand.clone(), prepared.clone());
            // typed since the confirmation and not saved yet: the file on disk is not what the person has, so it asks again
            let typed = self.env.unsaved.iter().any(|u| u.as_path() == std::path::Path::new(&cand.rel));
            let (tx, job) = std::sync::mpsc::channel();
            #[cfg(test)]
            let gate = self.read_gates.remove(&cand.name);
            crate::jobs::run(
                move || {
                    #[cfg(test)]
                    if let Some(gate) = gate {
                        let _ = gate.recv();
                    }
                    if typed {
                        return Err(ReadError::Changed);
                    }
                    attach::read_confirmed(&root, &read, &confirmed, cap, &flag)
                },
                move |r| {
                    let _ = tx.send(r);
                    wake();
                },
            );
            self.uploads.push(Upload { chat: chat.clone(), name: cand.name.clone(), _task: task, cancel, labeller, stage: UploadStage::Reading { job, cand, confirmed: prepared }, item: None, cancelling: false });
        }
        failed
    }

    /// **Open the note** (CHAT-526 a): the dialog waits, and when the note has been looked at again it asks again. The path is
    /// the vault's, for the window to open in a tab.
    pub fn open_front(&mut self, now: f64) -> Option<String> {
        let p = self.asking.front_mut()?;
        if let Some(job) = p.job.take() {
            job.cancel();
        }
        p.opened = true;
        p.stage = Stage::Checking;
        p.since = now;
        Some(p.cand.rel.clone())
    }

    /// The names of the files of an account that the account's client was not given yet (CHAT-575): the ones that wait for their question, the ones of a send that
    /// is not confirmed whole, and the uploads that are not given. Their bytes are not kept, so these are lost when the account is gone.
    pub fn unsent_names(&self, account: &str) -> Vec<String> {
        let asking = self.asking.iter().filter(|p| p.chat.account == account).map(|p| p.cand.name.clone());
        let sessions = self.sessions.values().filter(|s| s.chat.account == account).flat_map(|s| s.confirmed.iter().map(|(c, _)| c.name.clone()));
        let uploads = self.uploads.iter().filter(|u| u.chat.account == account && !u.is_given()).map(|u| u.name.clone());
        asking.chain(sessions).chain(uploads).collect()
    }

    /// Drop the files of an account that is gone.
    pub fn forget_account(&mut self, account: &str) {
        self.asking.retain(|p| p.chat.account != account);
        self.sessions.retain(|_, s| s.chat.account != account);
        self.uploads.retain(|u| u.chat.account != account);
        self.limits.remove(account);
        self.asked.remove(account);
    }

    /// Start the check of the file whose dialog is shown, and take its answer (CHAT-526). Only the first file is looked at.
    fn check_tick(&mut self, now: f64, wake: &crate::chat::Waker) {
        let env = self.env.clone();
        let (limits, contacts) = (&self.limits, &mut self.contacts);
        let Some(p) = self.asking.front_mut() else { return };
        if p.stage != Stage::Checking {
            return;
        }
        if p.job.is_none() {
            // typed text of the file is saved first (DATA-039): the autosave writes it in a moment
            if env.unsaved.iter().any(|u| u.as_path() == std::path::Path::new(&p.cand.rel)) {
                if now - p.since > CHECK_TIMEOUT {
                    p.stage = Stage::Unsendable(crate::i18n::tr_args("flush-failed", &[("name", &p.cand.rel)]));
                }
                return;
            }
            // the file is read with the cap of the server's limit, so the check waits for its answer (a moment, else the usual limit)
            let cap = match limits.get(&p.chat.account) {
                Some(limit) => limit.unwrap_or(attach::FALLBACK_CAP),
                None if now - p.since > LIMIT_WAIT => attach::FALLBACK_CAP,
                None => return,
            };
            let Some(root) = env.root.clone() else {
                p.stage = Stage::Unsendable("No vault is open, so the file cannot be read.".into());
                return;
            };
            // the notes to look for contacts in come from the window's next frame; a check never starts without them (CHAT-526)
            let Some((of, known)) = contacts.take() else {
                if now - p.since > CHECK_TIMEOUT {
                    p.stage = Stage::Unsendable("The check could not start, so the file is not sent.".into());
                }
                return;
            };
            let Some(mut task) = env.busy.begin(CHECK.with(&p.id.to_string()), format!("Checking {}…", p.cand.name)) else {
                *contacts = Some((of, known));
                return;
            };
            let flag = task.cancellable().flag();
            let (cand, check, wake) = (p.cand.clone(), env.check.clone(), wake.clone());
            p.job = Some(task.run(move || attach::prepare(&root, &cand, &check, known, cap, &flag), move || wake()));
            p.since = now;
        }
        let Some(job) = &p.job else { return };
        match job.try_recv() {
            Ok(Ok(Ok(prepared))) => {
                p.stage = Stage::Ready(prepared);
                p.job = None;
            }
            Ok(Ok(Err(why)) | Err(why)) => {
                p.stage = Stage::Unsendable(why);
                p.job = None;
            }
            Err(TryRecvError::Disconnected) => {
                p.stage = Stage::Unsendable("The check ended without an answer, so the file is not sent.".into());
                p.job = None;
            }
            Err(TryRecvError::Empty) if now - p.since > CHECK_TIMEOUT => {
                job.cancel();
                p.stage = Stage::Unsendable("The check did not finish in time, so the file is not sent.".into());
                p.job = None;
            }
            Err(TryRecvError::Empty) => {}
        }
    }
}

/// The local echo of a file in a room's timeline (CHAT-528): its id and its state. The one that was followed before (`mine`) is
/// found by its id; a file not followed yet is the newest own item of this name with a send state that no other upload follows.
fn echo_of(a: &AccountRt, room: &str, name: &str, mine: Option<&str>, claimed: &[String]) -> Option<(String, Option<SendState>)> {
    let items = &a.timelines.get(&TimelineId::room(room))?.items;
    items.iter().rev().find_map(|i| match i {
        TimelineItem::Event(e)
            if e.own
                && e.send.is_some()
                && match mine {
                    Some(id) => e.event_id == id,
                    None => !claimed.contains(&e.event_id),
                } =>
        {
            match &e.content {
                Content::Message(m) if mine.is_some() || m.attachment.as_ref().is_some_and(|x| x.name == name) => Some((e.event_id.clone(), e.send.clone())),
                _ => None,
            }
        }
        _ => None,
    })
}

impl ChatState {
    /// The busy tasks of the chat's settings calls (CHAT-529): a room's notification mode that is being saved
    /// (`chat-notify-mode`, "Saving the setting…") and an account's client that is being built again (`chat-send-rebuild`,
    /// "Applying the setting…"); neither can be stopped. They follow the state that says so: the task ends when the room list
    /// reports the mode, or the client says it is done (or two minutes have passed).
    fn tick_settings_tasks(&mut self) {
        let now = self.clock;
        for a in self.accounts.iter_mut().filter(|a| a.rebuilding.is_some_and(|since| now - since > REBUILD_WAIT)) {
            a.rebuilding = None;
        }
        let mut wanted: Vec<(String, Key, &str)> = vec![];
        for a in &self.accounts {
            for room in a.notify_saving.keys() {
                let subject = format!("{}\u{1f}{room}", a.entry.id);
                wanted.push((format!("notify\u{1f}{subject}"), NOTIFY_MODE.with(&subject), "Saving the setting…"));
            }
            if a.rebuilding.is_some() {
                wanted.push((format!("rebuild\u{1f}{}", a.entry.id), REBUILD.with(&a.entry.id), "Applying the setting…"));
            }
        }
        self.settings_tasks.retain(|k, _| wanted.iter().any(|w| &w.0 == k));
        for (k, key, label) in wanted {
            if !self.settings_tasks.contains_key(&k) {
                if let Some(task) = self.files.env.busy.begin(key, label) {
                    self.settings_tasks.insert(k, task);
                }
            }
        }
    }

    /// Gives a file to the source of its account, with the ID Shale makes for it when that source takes IDs (EXT-414). False when the account has no connection.
    fn give_file(&mut self, chat: &ChatRef, name: &str, file: FileOut) -> bool {
        let Some(a) = self.accounts.iter_mut().find(|a| a.entry.id == chat.account && a.problem.is_none() && a.has_source()) else { return false };
        let send_id = a.takes_ids().then(|| crate::random::random_hex(16));
        if let Some(id) = &send_id {
            self.unconfirmed.gave_file(id, chat, name);
        }
        a.send_with_id(ChatCommand::SendFile { room: chat.room.clone(), file }, send_id);
        a.in_flight += 1;
        true
    }

    /// Every frame: the check of the file whose dialog is shown, the reads after the confirmations, the files whose text has
    /// gone, and the progress of those on their way (CHAT-525, CHAT-528, CHAT-529).
    pub fn tick_files(&mut self) {
        let (now, wake) = (self.clock, self.wake.clone());
        self.tick_settings_tasks();
        // the server's limit, once per account, when a dialog first needs it (CHAT-524)
        if let Some(account) = self.files.front().map(|p| p.chat.account.clone()) {
            if self.files.asked.insert(account.clone()) {
                if let Some(a) = self.account_mut(&account) {
                    a.send(ChatCommand::UploadLimit);
                }
            }
        }
        self.files.check_tick(now, &wake);
        let held: Vec<ChatRef> = self.hold.iter().map(|h| h.chat.clone()).collect();
        let mut claimed: Vec<String> = self.files.uploads.iter().filter_map(|u| u.item.clone()).collect();
        let mut keep = vec![];
        let mut again = vec![];
        // the rooms with a file still being read: a later file of the room waits for it, so the files of a message go in the
        // order of their links whichever read ends first (CHAT-528)
        let mut reading: Vec<ChatRef> = vec![];
        for mut u in std::mem::take(&mut self.files.uploads) {
            if u.cancel.is_cancelled() && !matches!(u.stage, UploadStage::Given(_)) {
                self.messages.push(format!("Sending {} was cancelled. Nothing was sent.", u.name));
                continue;
            }
            // reading the file again after the confirmation
            if let UploadStage::Reading { job, .. } = &u.stage {
                let read = match job.try_recv() {
                    Ok(r) => r,
                    Err(TryRecvError::Empty) => {
                        reading.push(u.chat.clone());
                        keep.push(u);
                        continue;
                    }
                    Err(TryRecvError::Disconnected) => Ok(Err(ReadError::Failed("The file could not be read.".into()))),
                };
                let UploadStage::Reading { cand, confirmed, .. } = std::mem::replace(&mut u.stage, UploadStage::Given(now)) else { unreachable!("it was reading") };
                match read {
                    Ok(Ok(bytes)) => u.stage = UploadStage::Waiting(FileOut { name: cand.name.clone(), mime: cand.mime.clone(), bytes: std::sync::Arc::new(bytes) }),
                    // the file is not the one that was confirmed: nothing is sent, and the dialog asks again with what it is now
                    Ok(Err(ReadError::Changed)) => {
                        again.push((u.chat.clone(), cand, confirmed, None));
                        continue;
                    }
                    // the files of the vault are busy: nothing is sent, and the file waits in its dialog
                    Ok(Err(ReadError::Busy(why))) => {
                        again.push((u.chat.clone(), cand, confirmed, Some(why)));
                        continue;
                    }
                    Ok(Err(ReadError::Failed(why))) | Err(why) => {
                        self.messages.push(format!("{} was not sent: {why}", u.name));
                        continue;
                    }
                }
            }
            // read, and the text of the same message has gone: the file goes after it (CHAT-528)
            if let UploadStage::Waiting(file) = &u.stage {
                if held.contains(&u.chat) || reading.contains(&u.chat) {
                    keep.push(u);
                    continue;
                }
                let file = file.clone();
                let sent = self.give_file(&u.chat, &u.name, file);
                if !sent {
                    self.messages.push(format!("{} was not sent: this account is not connected.", u.name));
                    continue;
                }
                u.stage = UploadStage::Given(now);
                u.labeller.step("waiting for the server");
                keep.push(u);
                continue;
            }
            // on its way: follow the local echo
            let UploadStage::Given(since) = u.stage else { unreachable!("read and waiting are done above") };
            let echo = self.accounts.iter().find(|a| a.entry.id == u.chat.account).and_then(|a| echo_of(a, &u.chat.room, &u.name, u.item.as_deref(), &claimed));
            let followed = u.item.is_some();
            match (followed, echo) {
                // the echo is there: its progress is the task's
                (_, Some((id, Some(state)))) => {
                    if u.item.is_none() {
                        claimed.push(id.clone());
                    }
                    u.item = Some(id.clone());
                    match state {
                        SendState::Uploading { percent } => u.labeller.step(&format!("{percent} %")),
                        SendState::Failed { .. } => continue,
                        SendState::Sending | SendState::Waiting => {}
                    }
                    if u.cancel.is_cancelled() && !u.cancelling {
                        u.cancelling = true;
                        if let Some(a) = self.account_mut(&u.chat.account) {
                            a.send(ChatCommand::Cancel { room: u.chat.room.clone(), item: id });
                        }
                    }
                    keep.push(u);
                }
                // it was followed and is gone: the server has it, or it was taken back
                (true, _) => {
                    if u.cancelling {
                        self.messages.push(format!("Sending {} was cancelled. Nothing was sent.", u.name));
                    }
                }
                // no echo yet: it is on its way to the timeline
                (false, _) if now - since <= ECHO_WAIT => keep.push(u),
                (false, _) => {}
            }
        }
        self.files.uploads = keep;
        self.ask_again(again, now);
    }

    /// A file that is not the one that was confirmed, or that could not be read because the files of the vault are busy (the
    /// words of the fourth field), asks again, on its own and before the others.
    fn ask_again(&mut self, again: Vec<(ChatRef, Candidate, Prepared, Option<String>)>, now: f64) {
        for (chat, cand, confirmed, busy) in again.into_iter().rev() {
            let notice = busy.unwrap_or_else(|| format!("{} changed after you confirmed it ({} then), so nothing was sent. This asks again with the file as it is now.", cand.name, attach::size_words(confirmed.size)));
            self.files.begin(&chat, vec![cand], false, true, now);
            if let Some(p) = self.files.asking.front_mut() {
                p.notice = Some(notice);
            }
        }
    }

    /// Send what is typed in a room's box (CHAT-502, CHAT-524, CHAT-525). With no file in it, the text is held and sent
    /// (`send_message`). With a `[[link]]` that names a file, **nothing is taken from the box yet**: each file gets a dialog,
    /// one after the other; Cancel on any ends the send with the text and the chips as they were, and the last "Send file"
    /// takes the text (which goes through the hold) and starts the files, which go after it (CHAT-528). True when the send
    /// started or the text was taken.
    pub fn send_box(&mut self, chat: &ChatRef) -> bool {
        if self.files.asking_about(chat) {
            self.messages.push("A file of this room waits for your answer. Answer it first.".into());
            return false;
        }
        let files = self.composer.candidates(chat);
        if files.is_empty() {
            return self.send_message(chat);
        }
        if let Some((_, super::composer::Availability::Off(why))) = super::composer::box_gate(self, &chat.into()) {
            self.messages.push(why);
            return false;
        }
        let now = self.clock;
        self.files.begin(chat, files, true, false, now);
        true
    }

    /// The window's answer to **Send file** on the dialog (CHAT-525). When it was the last file of a send, the text goes (through
    /// the hold) and the files start.
    pub fn confirm_file(&mut self) {
        let Some(session) = self.files.confirm_front() else { return };
        let chat = session.chat.clone();
        // an account that is being signed out starts no upload, and its box keeps its text (CHAT-575)
        if let Some((_, super::composer::Availability::Off(why))) = super::composer::box_gate(self, &(&chat).into()) {
            self.messages.push(why);
            return;
        }
        if session.with_text {
            // the box must still hold what was confirmed: if the text or its links changed meanwhile, nothing is sent
            let same = self.composer.candidates(&chat).iter().map(|c| &c.rel).eq(session.confirmed.iter().map(|(c, _)| &c.rel));
            if !same {
                self.messages.push("The text of the box changed while you confirmed the files. Nothing was sent. Send it again.".into());
                return;
            }
            self.send_message(&chat);
        }
        let wake = self.wake.clone();
        let failed = self.files.start_uploads(&chat, session.confirmed, &wake);
        self.messages.extend(failed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn note(name: &str) -> Candidate {
        Candidate { rel: name.into(), name: name.into(), mime: "text/markdown".into(), size: 1, note: true, links_out: 0 }
    }

    // spec: CHAT-526
    #[test]
    fn chat_526_a_check_that_does_not_finish_in_time_makes_the_note_unsendable() {
        let busy = Busy::default();
        let mut files = Files { env: Env { busy: busy.clone(), root: Some(std::env::temp_dir()), check: CheckEnv::default(), unsaved: vec![] }, ..Default::default() };
        let chat = ChatRef { account: "a".into(), room: "!r".into() };
        files.begin(&chat, vec![note("N.md")], false, false, 0.0);
        // a check that is still running when the time is up
        let job = busy.begin(CHECK.with("test"), "Checking N.md…").unwrap().run(
            || -> Result<Prepared, String> {
                std::thread::sleep(Duration::from_millis(300));
                Err("late".into())
            },
            || {},
        );
        files.asking.front_mut().unwrap().job = Some(job);
        let wake: crate::chat::Waker = std::sync::Arc::new(|| {});
        files.check_tick(CHECK_TIMEOUT / 2.0, &wake);
        assert_eq!(files.front().unwrap().stage, Stage::Checking, "not yet");
        files.check_tick(CHECK_TIMEOUT + 1.0, &wake);
        let p = files.front().unwrap();
        assert!(matches!(&p.stage, Stage::Unsendable(why) if why.contains("did not finish in time")), "{:?}", p.stage);
        assert!(p.blocked(None).is_some_and(|why| why.contains("did not finish in time")), "and it cannot be confirmed");
        assert!(files.confirm_front().is_none() && files.uploads.is_empty());
    }

    // spec: CHAT-526
    #[test]
    fn chat_526_a_check_does_not_start_without_the_notes_of_the_vault_and_is_not_sendable_when_they_never_come() {
        let busy = Busy::default();
        let mut files = Files { env: Env { busy: busy.clone(), root: Some(std::env::temp_dir()), check: CheckEnv::default(), unsaved: vec![] }, ..Default::default() };
        let chat = ChatRef { account: "a".into(), room: "!r".into() };
        files.limits.insert("a".into(), None);
        files.begin(&chat, vec![note("N.md")], false, false, 0.0);
        let wake: crate::chat::Waker = std::sync::Arc::new(|| {});
        files.check_tick(1.0, &wake);
        assert!(busy.list().is_empty() && files.front().unwrap().job.is_none(), "no check runs as if there were no contacts");
        assert_eq!(files.front().unwrap().stage, Stage::Checking, "it waits for the next frame");
        files.check_tick(CHECK_TIMEOUT + 1.0, &wake);
        assert!(matches!(&files.front().unwrap().stage, Stage::Unsendable(why) if why.contains("could not start")), "{:?}", files.front().unwrap().stage);
        // the notes that were offered are dropped when no file waits for its check
        files.offer_contacts(|| Some(KnownSource::empty()));
        assert!(files.contacts.is_none());
    }

    // spec: CHAT-526
    #[test]
    fn chat_526_the_notes_of_a_vault_that_was_left_are_not_used_for_the_next_one() {
        let mut files = Files { env: Env { root: Some("first".into()), ..Default::default() }, ..Default::default() };
        // (the account's limit is not known yet, so the check waits and the notes are held meanwhile)
        files.begin(&ChatRef { account: "a".into(), room: "!r".into() }, vec![note("N.md")], false, false, 0.0);
        let mut taken = 0;
        let mut offer = |files: &mut Files| {
            files.offer_contacts(|| {
                taken += 1;
                Some(KnownSource::empty())
            });
            taken
        };
        assert_eq!((offer(&mut files), offer(&mut files)), (1, 1), "once while it waits");
        files.env.root = Some("second".into());
        assert_eq!((offer(&mut files), offer(&mut files)), (2, 2), "the other vault's notes are taken");
        files.env.root = None;
        files.offer_contacts(|| None);
        assert!(files.contacts.is_none(), "and none when no vault is open");
    }

    // spec: CHAT-525, CHAT-526
    #[test]
    fn chat_525_what_blocks_the_confirmation_is_said_in_words() {
        let ready = |needs: bool, size: u64| Stage::Ready(Prepared { size, hash: 0, findings: vec![], guarded: needs.then(|| "it is in the folder of your saved chats".to_string()), scanned: true, private: Default::default() });
        let mut pending = Pending::for_test(note("N.md"), Stage::Checking, false);
        let p = &mut pending;
        assert_eq!(p.blocked(None).as_deref(), Some("Checking…"));
        p.stage = ready(false, 10);
        assert_eq!(p.blocked(None), None);
        assert_eq!(p.blocked(Some(10)), None, "exactly the limit is fine");
        assert!(p.blocked(Some(9)).is_some_and(|w| w == "The file is 10 bytes and the server takes 9 bytes at most."));
        p.stage = ready(true, 10);
        assert!(p.blocked(None).is_some_and(|w| w.contains("Open it and check it first")));
        p.opened = true;
        assert_eq!(p.blocked(None), None, "after the note was opened and the dialog asked again");
    }
}
