//! What the window keeps of the archive between frames (CHAT-403, CHAT-414): the selection of a
//! range, the consent prompt, a save that waits for the files it needs, the rooms that have news for
//! the automatic archive, and the line that says where the last save went. Nothing here touches the
//! vault: a [`Request`] is turned into what a save needs by [`prepare`], and the window does the
//! writing (`app/chat_archive.rs`).

use super::save::{attachment_of, Scope};
use crate::chat::item_ui::LARGE_FILE;
use crate::chat::media::MediaState;
use crate::chat::state::ChatState;
use crate::chat::{Attachment, ChatRef, EventItem, MediaKey, Pagination, TimelineId, TimelineItem};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a save waits for the files it needs before it goes on without those that did not come.
pub const FILE_WAIT: Duration = Duration::from_secs(30);

/// A selection of messages: where it starts and, once chosen, where it ends (event ids; either may
/// be the earlier one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Select {
    pub from: String,
    pub to: Option<String>,
}

/// What a request saves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// the messages from one to the other (the same: one message)
    Range { from: String, to: String },
    /// a thread: its root and its replies
    Thread { root: String },
    /// the file of one message, with the message
    Attachment { event: String },
}

/// A request to save: what, in which room, and in which timeline it is shown (the room's own, or a
/// thread's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub chat: ChatRef,
    pub in_thread: Option<String>,
    pub what: What,
}

/// A request that waits for a timeline, for files, or for the lock on the vault's files (CHAT-580).
pub struct Pending {
    /// its own for as long as the program runs: what the question of a close knows it by (DATA-037), and the order of the clicks
    pub id: u64,
    pub req: Request,
    pub since: Instant,
    /// the vault of the click (its canonical root): the save goes into that one and into no other (CHAT-581)
    pub root: PathBuf,
    /// what the request needs, once [`prepare`] said Ready: from then on it waits only for the lock and is written when it is free
    pub ready: Option<Prepared>,
    /// why it could be written neither into the vault nor into the recovery folder while the window was asked to close: the question of the close lists it with these words
    /// and only "Try again" tries it again (CHAT-581)
    pub stuck: Option<String>,
}

impl Pending {
    /// A request just clicked, in the vault with this root.
    pub fn new(req: Request, since: Instant, root: PathBuf) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), req, since, root, ready: None, stuck: None }
    }

    /// What the line above the timeline says: how many messages, and what the save waits for.
    pub fn line(&self) -> String {
        match (&self.ready, &self.req.what) {
            (Some(p), _) => {
                let n = p.events.len();
                format!("Saving {n} {} waits for the sync to finish", if n == 1 { "message" } else { "messages" })
            }
            (None, What::Thread { .. }) => "Saving the thread waits for its messages".to_string(),
            (None, _) => "Saving the messages waits for their files".to_string(),
        }
    }
}

/// The state of the vault and of the open buffers that a look at the notes is for: the vault's uid and generation, and the sum of the revisions of the buffers (OWN-029).
pub type LookKey = (u64, u64, u64);

/// A look at the notes that runs on a thread of its own (OWN-029): the state it is for, and its answer.
pub struct Look {
    pub key: LookKey,
    pub rx: std::sync::mpsc::Receiver<Result<Vec<super::questions::Question>, String>>,
}

/// What goes on when the consent is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Then {
    /// the save that asked
    Save(Request),
    /// the room that was to be archived automatically
    Auto(ChatRef),
}

/// The consent prompt: which account, what is typed, and what goes on when it is given.
pub struct Prompt {
    pub account: String,
    pub typed: String,
    pub then: Option<Then>,
}

/// How far down the hits of a room's search the person went (CHAT-582).
#[derive(Default)]
pub struct Reach {
    /// the room and the text the rows are of
    of: (Option<ChatRef>, String),
    /// hits listed beyond the first page
    pub further: usize,
    pub gesture: crate::link_pages::Gesture,
}

impl Reach {
    /// Another room or text starts at its first page.
    pub fn follow(&mut self, chat: &ChatRef, text: &str) {
        if self.of.0.as_ref() != Some(chat) || self.of.1 != text {
            *self = Reach { of: (Some(chat.clone()), text.to_string()), ..Reach::default() };
        }
    }
}

/// The archive's part of the chat state.
#[derive(Default)]
pub struct ArchiveState {
    /// The vault and the time the list of the open deletions was last tried again (CHAT-578): at the start of a vault and then hourly.
    /// The failures of a room's sync that were told in this window already (a note that is stuck would say the same with every new message, CHAT-578).
    pub stuck_told: HashSet<String>,
    pub open_retry: Option<(std::path::PathBuf, std::time::Instant)>,
    pub selection: HashMap<ChatRef, Select>,
    pub prompt: Option<Prompt>,
    pub pending: Vec<Pending>,
    /// rooms whose timeline changed since the automatic archive looked
    pub dirty: HashSet<ChatRef>,
    /// the question about the text below deleted messages (OWN-016): what the window shows now and whether it is open, how many questions the notes hold, the state of the vault
    /// and of the open buffers when the notes were scanned and when that state last changed (the notes are scanned again only when it changed and stayed so for a moment), the
    /// questions the person put off with Later (by identity: note and block id), whether a request from the settings waits, whether the person was told that it waits for
    /// them to stop typing, and the answers that wait for the sync to be done
    pub questions: Vec<super::questions::Question>,
    pub questions_open: bool,
    pub questions_total: usize,
    pub questions_key: Option<LookKey>,
    pub questions_seen: Option<(LookKey, Instant)>,
    pub questions_later: HashSet<(PathBuf, String)>,
    pub questions_show: bool,
    pub questions_told: bool,
    pub questions_damaged_told: bool,
    pub answers: Vec<super::questions::Answer>,
    /// the questions of the last scan that wait for the person to stop typing, the time before a failed answer is tried again, and the answers that the person was told failed
    pub questions_ready: Vec<super::questions::Question>,
    pub answers_retry: Option<Instant>,
    /// the state of the notes when the answers were tried last: a failed answer is tried again once for each change, or after a while
    pub answers_key: Option<LookKey>,
    /// the look at the notes that runs now (one at a time), and its result that waits for the lock on the vault's files; it is taken in only while its key is the state of now (OWN-029)
    pub look: Option<Look>,
    pub look_done: Option<(LookKey, Vec<super::questions::Question>)>,
    pub answers_told: HashSet<(PathBuf, String)>,
    /// the notes of a newer Shale that the person was told about: they are left as they are and said once (OWN-003)
    pub left_alone: HashSet<PathBuf>,
    /// the last note that was written: its path and what was said
    pub saved: Option<(PathBuf, String)>,
    /// what is typed in the consent fields of the settings, by account
    pub typed: HashMap<String, String>,
    /// what is typed to turn on the purge of the synced history (CHAT-448)
    pub purge_typed: String,
    /// when the automatic archive last looked (it looks once a second at most)
    pub last_auto: Option<Instant>,
    /// the search box of the room tab: its text, and whether it is open
    pub search: String,
    pub search_open: bool,
    /// the room whose search is drawn in this frame (CHAT-435)
    pub search_for: Option<ChatRef>,
    /// the search box takes the keyboard in the next frame (the key of the search)
    pub search_focus: bool,
    /// the messages of the room's archive notes the last search found, and what it was asked (room and text)
    pub note_hits: Vec<super::search::NoteHit>,
    pub note_query: Option<(ChatRef, String)>,
    pub search_reach: Reach,
    /// the links `[[Note#^m-…]]` of the messages that are archived, by event id, for the menu (CHAT-437)
    pub links: HashMap<String, String>,
    /// the message whose menu is open: the window works out whether it is archived and what its link is
    pub want_link: Option<(ChatRef, String)>,
    /// a save was asked for with "Save to vault and copy link": the message whose link is copied when it is written
    pub link_after_save: Option<String>,
    /// text for the clipboard, put there by the next frame
    pub copy: Option<String>,
    /// the files of the automatic archive that wait, are fetched or failed (CHAT-420…CHAT-422)
    pub files: super::files::Files,
    /// the settings of the files (on, megabytes, and whether each room saves them, CHAT-461) the archive looked at last:
    /// a change looks at every room again
    pub files_cfg: Option<(bool, u32, Vec<bool>)>,
    /// the room whose list menu is open and whose archive folder the window is to look for (CHAT-461)
    pub want_dir: Option<ChatRef>,
    /// the archive folder of a room (None: it has none) and when it was looked for: the menu asks again after a few seconds
    pub room_dirs: HashMap<ChatRef, (Option<PathBuf>, Instant)>,
    /// what the archive asks of the sources to follow the server, and what they answered (CHAT-438)
    pub follow: super::follow::Follow,
    /// why the last waiting save ended without being written: whoever waits for the saves (a leave, a close) takes it and stops (CHAT-581)
    pub failed: Option<String>,
    /// the saves that ended unwritten while the window was asked to close, in words: the question of the close lists them until it is answered (CHAT-581). `noting`: the run
    /// of now is one of a close, so what ends is noted here
    pub ended: Vec<String>,
    pub noting: bool,
}

impl ArchiveState {
    /// The archive folder of a room, for its list menu (CHAT-461): what the window found a moment ago (None: no folder,
    /// or not found yet); a look is asked for when there is none, or it is a few seconds old.
    pub fn room_dir(&mut self, chat: &ChatRef) -> Option<PathBuf> {
        let known = self.room_dirs.get(chat);
        if known.is_none_or(|(_, at)| at.elapsed() > Duration::from_secs(3)) {
            self.want_dir = Some(chat.clone());
        }
        known.and_then(|(dir, _)| dir.clone())
    }
}

impl ArchiveState {
    /// Cancel the waiting request at `index` (the button of its line): it is taken away, and so is the wish to copy the link of its message.
    pub fn cancel(&mut self, index: usize) {
        if index >= self.pending.len() {
            return;
        }
        let p = self.pending.remove(index);
        if let What::Range { from, to } = &p.req.what {
            if from == to && self.link_after_save.as_ref() == Some(from) {
                self.link_after_save = None;
            }
        }
    }

    /// Forget what the archive knows of the vault that is left (VAULT-037, CHAT-581): the questions about deleted messages and their answers, the look that runs, the line of the
    /// last save, the links, the archive folders of the rooms, what the menus wanted, the search in the notes and the notes of a newer Shale that were told about. What is
    /// not kept loses nothing: a question that was not answered is read from the notes again when the vault is opened (the note holds it, not the state), an answer that
    /// waited (Keep or Delete) was not done, so the text stays where it is and the question is asked again, and the person is told so by the window that drops it. The
    /// waiting saves are not forgotten here: the window writes or rescues them first (`ShaleApp::archive_drop_vault`), and they are taken out so that none goes into the next vault.
    pub fn drop_vault(&mut self) {
        self.pending.clear();
        self.questions = vec![];
        self.questions_open = false;
        self.questions_total = 0;
        self.questions_key = None;
        self.questions_seen = None;
        self.questions_later.clear();
        self.questions_show = false;
        self.questions_told = false;
        self.questions_damaged_told = false;
        self.questions_ready = vec![];
        self.answers = vec![];
        self.answers_retry = None;
        self.answers_key = None;
        self.answers_told.clear();
        self.look = None;
        self.look_done = None;
        self.left_alone.clear();
        self.saved = None;
        self.links.clear();
        self.want_link = None;
        self.link_after_save = None;
        self.want_dir = None;
        self.room_dirs.clear();
        self.note_hits = vec![];
        self.note_query = None;
        self.failed = None;
        self.ended = vec![];
        // a question for the consent that carries a save goes with the vault: the save was asked for in this one
        if self.prompt.as_ref().is_some_and(|p| matches!(p.then, Some(Then::Save(_)))) {
            self.prompt = None;
        }
    }

    /// Take in what the look sent, when it has. A look that panicked is logged and counts as done for its state, so that it is not made again and again, and the
    /// request from the settings does not stay for ever (OWN-029).
    pub fn poll_look(&mut self) {
        let Some(l) = &self.look else { return };
        let outcome = match l.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the look at the notes stopped".to_string()),
        };
        let key = l.key;
        self.look = None;
        match outcome {
            Ok(questions) => self.look_done = Some((key, questions)),
            Err(why) => {
                tracing::warn!("the look at the notes for text below deleted messages failed: {why}");
                self.questions_key = Some(key);
                self.questions_show = false;
            }
        }
    }
}

/// Put the newest loaded version of each event in place of the one that was prepared, so that an edit or a deletion that came while the save waited counts (CHAT-580).
/// An event that is not loaded any more stays as it was; the ids of those are returned, the server is asked about them.
pub fn refresh_events(events: &mut [EventItem], loaded: &[EventItem]) -> Vec<String> {
    let mut unloaded = vec![];
    for e in events.iter_mut() {
        match loaded.iter().find(|l| l.event_id == e.event_id) {
            Some(newest) => *e = newest.clone(),
            None => unloaded.push(e.event_id.clone()),
        }
    }
    unloaded
}

/// What a request needs to be written.
#[derive(Debug)]
pub struct Prepared {
    pub events: Vec<EventItem>,
    pub scope: Scope,
    pub thread_root: Option<String>,
    /// the files that are here, by their source
    pub files: HashMap<MediaKey, Arc<Vec<u8>>>,
    /// files that could not be had, in words
    pub problems: Vec<String>,
}

/// What [`prepare`] found.
#[derive(Debug)]
pub enum Step {
    Ready(Prepared),
    /// a timeline or a file is on its way
    Wait,
    Fail(String),
}

/// The events of a timeline in order. A **local echo** (a message of this account that the server does not have yet,
/// CHAT-510) is never one of them: the archive writes only what the sync brought (CHAT-511), and the message is archived
/// when it comes back with its event id.
fn events_of(items: &[TimelineItem]) -> Vec<&EventItem> {
    items
        .iter()
        .filter_map(|i| match i {
            TimelineItem::Event(e) if e.send.is_none() => Some(&**e),
            TimelineItem::Event(_) | TimelineItem::DayDivider(_) => None,
        })
        .collect()
}

/// The events of the loaded timelines of a room, main and threads, in time order, each once.
pub fn loaded_events(st: &ChatState, chat: &ChatRef) -> Vec<EventItem> {
    let Some(a) = st.account(&chat.account) else { return vec![] };
    let mut out: Vec<EventItem> = vec![];
    let mut ids: Vec<&TimelineId> = a.timelines.keys().filter(|id| id.room == chat.room).collect();
    ids.sort_by(|x, y| x.thread.cmp(&y.thread));
    for id in ids {
        for e in events_of(&a.timelines[id].items) {
            if !out.iter().any(|o| o.event_id == e.event_id) {
                out.push(e.clone());
            }
        }
    }
    out.sort_by_key(|e| e.ts);
    out
}

/// The events of a selection: from one id to the other, whichever is first.
pub fn range_of<'a>(events: &[&'a EventItem], from: &str, to: &str) -> Option<Vec<&'a EventItem>> {
    let a = events.iter().position(|e| e.event_id == from)?;
    let b = events.iter().position(|e| e.event_id == to)?;
    Some(events[a.min(b)..=a.max(b)].to_vec())
}

/// The ids of the messages a selection holds (none when it is not complete or not loaded any more).
pub fn selected_ids(st: &ChatState, chat: &ChatRef) -> HashSet<String> {
    let (Some(s), Some(a)) = (st.archive.selection.get(chat), st.account(&chat.account)) else { return HashSet::new() };
    let (Some(to), Some(tl)) = (&s.to, a.timelines.get(&TimelineId::room(&chat.room))) else { return HashSet::new() };
    range_of(&events_of(&tl.items), &s.from, to).map(|r| r.iter().map(|e| e.event_id.clone()).collect()).unwrap_or_default()
}

/// Turn a request into what a save needs: the events, and the files of their attachments. The
/// timeline of a thread is opened when it is not, and a file is asked for once; `Wait` says they are
/// on their way. `give_up`: do not wait any longer: the files that are not here are told, and a thread that is not loaded fails.
pub fn prepare(st: &mut ChatState, req: &Request, give_up: bool) -> Step {
    let chat = &req.chat;
    let (events, scope, thread_root, every_file): (Vec<EventItem>, Scope, Option<String>, bool) = match &req.what {
        What::Thread { root } => {
            st.open_thread(&chat.account, &chat.room, root);
            let id = TimelineId::thread(&chat.room, root);
            let Some(tl) = st.account(&chat.account).and_then(|a| a.timelines.get(&id)) else { return Step::Fail("This account is not here any more.".into()) };
            if !tl.loaded || tl.pagination == Pagination::Loading {
                // a thread that does not come is not waited for for ever (CHAT-403)
                return if give_up { Step::Fail("The thread did not load in time, so nothing was saved.".into()) } else { Step::Wait };
            }
            (events_of(&tl.items).into_iter().cloned().collect(), Scope::Thread, Some(root.clone()), false)
        }
        What::Range { .. } | What::Attachment { .. } => {
            let id = TimelineId { room: chat.room.clone(), thread: req.in_thread.clone() };
            let Some(tl) = st.account(&chat.account).and_then(|a| a.timelines.get(&id)).filter(|t| t.loaded) else { return Step::Fail("These messages are not loaded any more.".into()) };
            let all = events_of(&tl.items);
            let found: Option<Vec<EventItem>> = match &req.what {
                What::Range { from, to } => range_of(&all, from, to).map(|r| r.into_iter().cloned().collect()),
                What::Attachment { event } => all.iter().find(|e| e.event_id == *event).map(|e| vec![(*e).clone()]),
                What::Thread { .. } => None,
            };
            match found {
                Some(f) => (f, Scope::Messages, None, matches!(req.what, What::Attachment { .. })),
                None => return Step::Fail("These messages are not loaded any more.".into()),
            }
        }
    };
    // the files: all of them for an attachment the person asked for, the ones below the size that
    // asks first for a range or a thread
    let wanted: Vec<&Attachment> = events.iter().filter_map(attachment_of).filter(|a| every_file || a.size < LARGE_FILE).collect();
    let (mut files, mut problems, mut waiting) = (HashMap::new(), vec![], false);
    for a in wanted {
        match st.media_state(&chat.account, &a.source) {
            MediaState::Ready => {
                if let Some(b) = st.media.bytes(&chat.account, &a.source) {
                    files.insert(a.source.clone(), b);
                }
            }
            MediaState::Loading if !give_up => waiting = true,
            MediaState::Loading => problems.push(format!("{} did not arrive in time, so it is not saved.", a.name)),
            MediaState::Failed(why) => problems.push(format!("{} could not be fetched: {why}", a.name)),
        }
    }
    if waiting {
        return Step::Wait;
    }
    Step::Ready(Prepared { events, scope, thread_root, files, problems })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::fake::{FakeData, DEV, THREAD_ROOT};
    use crate::chat::state::testing::{state_with, Script};
    use crate::chat::{ChatCommand, ChatUpdate, TimelineDiff};

    const NOW: i64 = 1_800_000_000;

    fn loaded() -> (ChatState, Script, ChatRef) {
        let (mut st, s) = state_with("ada");
        let chat = ChatRef { account: st.accounts[0].entry.id.clone(), room: DEV.into() };
        st.open_room(&chat.account, DEV);
        s.push(ChatUpdate::Timeline { id: TimelineId::room(DEV), diffs: vec![TimelineDiff::Reset(FakeData::items(&FakeData::demo(NOW).events[DEV]))] });
        st.poll();
        (st, s, chat)
    }

    fn id_of(start: &str) -> String {
        crate::chat::archive::render::tests::demo_event(start).event_id
    }

    fn req(chat: &ChatRef, what: What) -> Request {
        Request { chat: chat.clone(), in_thread: None, what }
    }

    // spec: CHAT-403
    #[test]
    fn a_range_is_the_events_between_two_messages_whichever_comes_first() {
        let (st, _s, chat) = loaded();
        let (a, b) = (id_of("Release plan"), id_of("Standup"));
        let tl = &st.account(&chat.account).unwrap().timelines[&TimelineId::room(DEV)];
        let evs = events_of(&tl.items);
        let fwd = range_of(&evs, &a, &b).unwrap();
        let back = range_of(&evs, &b, &a).unwrap();
        assert_eq!(fwd.iter().map(|e| &e.event_id).collect::<Vec<_>>(), back.iter().map(|e| &e.event_id).collect::<Vec<_>>());
        assert_eq!(fwd.len(), 4);
        assert_eq!(range_of(&evs, &a, &a).unwrap().len(), 1);
        assert!(range_of(&evs, &a, "$gone").is_none());
        // how many a selection holds
        let mut st = st;
        assert!(selected_ids(&st, &chat).is_empty());
        st.archive.selection.insert(chat.clone(), Select { from: a.clone(), to: None });
        assert!(selected_ids(&st, &chat).is_empty(), "not complete");
        st.archive.selection.insert(chat.clone(), Select { from: a.clone(), to: Some(b.clone()) });
        assert_eq!(selected_ids(&st, &chat).len(), 4);
        assert!(selected_ids(&st, &chat).contains(&a) && selected_ids(&st, &chat).contains(&b));
        st.archive.selection.insert(chat.clone(), Select { from: "$x".into(), to: Some("$y".into()) });
        assert!(selected_ids(&st, &chat).is_empty(), "gone");
    }

    // spec: CHAT-407
    #[test]
    fn a_range_waits_for_the_files_it_has_asked_for_and_leaves_the_large_one_alone() {
        let (mut st, s, chat) = loaded();
        let r = req(&chat, What::Range { from: id_of("build-graph"), to: id_of("backup.tar") });
        assert!(matches!(prepare(&mut st, &r, false), Step::Wait));
        let asked: Vec<MediaKey> = s.commands().into_iter().filter_map(|c| if let ChatCommand::FetchMedia(k) = c { Some(k) } else { None }).collect();
        assert!(asked.contains(&MediaKey("mxc://demo.test/graph".into())) && asked.contains(&MediaKey("mxc://demo.test/report".into())), "{asked:?}");
        assert!(!asked.iter().any(|k| k.0 == crate::chat::fake::LARGE), "850 MB is not fetched for a range: {asked:?}");
        let n = s.commands().len();
        assert!(matches!(prepare(&mut st, &r, false), Step::Wait));
        assert_eq!(s.commands().len(), n, "asked once");
        // one arrives, one fails
        s.push(ChatUpdate::Media { key: MediaKey("mxc://demo.test/report".into()), result: Ok(b"%PDF".to_vec()) });
        s.push(ChatUpdate::Media { key: MediaKey("mxc://demo.test/graph".into()), result: Err("gone".into()) });
        st.poll();
        let end = Instant::now() + Duration::from_secs(10);
        let step = loop {
            let step = prepare(&mut st, &r, false);
            if !matches!(step, Step::Wait) || Instant::now() > end {
                break step;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let Step::Ready(p) = step else { panic!("{step:?}") };
        assert_eq!(p.files.len(), 1);
        assert!(p.problems.len() == 1 && p.problems[0].contains("build-graph.png could not be fetched: gone"), "{:?}", p.problems);
        assert_eq!(p.events.len(), 3);
        // giving up: the file that is still on its way is told
        let r = req(&chat, What::Attachment { event: id_of("old-photo") });
        assert!(matches!(prepare(&mut st, &r, false), Step::Wait));
        let Step::Ready(p) = prepare(&mut st, &r, true) else { panic!() };
        assert!(p.files.is_empty() && p.problems[0].contains("did not arrive in time"), "{:?}", p.problems);
    }

    // spec: CHAT-407
    #[test]
    fn the_attachment_a_person_asks_for_is_fetched_however_large_it_is() {
        let (mut st, s, chat) = loaded();
        let r = req(&chat, What::Attachment { event: id_of("backup.tar") });
        assert!(matches!(prepare(&mut st, &r, false), Step::Wait));
        assert!(s.commands().contains(&ChatCommand::FetchMedia(MediaKey(crate::chat::fake::LARGE.into()))));
    }

    // spec: CHAT-403, CHAT-415
    #[test]
    fn a_thread_opens_its_timeline_and_waits_for_it() {
        let (mut st, s, chat) = loaded();
        let r = req(&chat, What::Thread { root: THREAD_ROOT.into() });
        assert!(matches!(prepare(&mut st, &r, false), Step::Wait));
        assert!(s.commands().contains(&ChatCommand::OpenThread { room: DEV.into(), root: THREAD_ROOT.into() }));
        let items: Vec<TimelineItem> = FakeData::items(&FakeData::demo(NOW).events[DEV].iter().filter(|e| e.event_id == THREAD_ROOT || e.thread_root.as_deref() == Some(THREAD_ROOT)).cloned().collect::<Vec<_>>());
        s.push(ChatUpdate::Timeline { id: TimelineId::thread(DEV, THREAD_ROOT), diffs: vec![TimelineDiff::Reset(items)] });
        st.poll();
        let Step::Ready(p) = prepare(&mut st, &r, false) else { panic!() };
        assert_eq!((p.events.len(), p.scope, p.thread_root.as_deref()), (4, Scope::Thread, Some(THREAD_ROOT)));
        // the loaded events of the room are the main timeline and the thread, each once
        let all = loaded_events(&st, &chat);
        assert_eq!(all.iter().filter(|e| e.event_id == THREAD_ROOT).count(), 1);
        assert!(all.iter().any(|e| e.thread_root.as_deref() == Some(THREAD_ROOT)));
        assert!(all.windows(2).all(|w| w[0].ts <= w[1].ts));
        assert!(loaded_events(&st, &ChatRef { account: "nobody".into(), room: DEV.into() }).is_empty());
    }

    // spec: CHAT-403
    #[test]
    fn messages_that_are_not_loaded_any_more_are_told() {
        let (mut st, _s, chat) = loaded();
        for r in [req(&chat, What::Range { from: "$x".into(), to: "$y".into() }), req(&chat, What::Attachment { event: "$x".into() }), Request { in_thread: Some("$no-thread".into()), ..req(&chat, What::Attachment { event: "$x".into() }) }]
        {
            assert!(matches!(prepare(&mut st, &r, false), Step::Fail(m) if m.contains("not loaded")));
        }
        let gone = ChatRef { account: "nobody".into(), room: DEV.into() };
        assert!(matches!(prepare(&mut st, &req(&gone, What::Thread { root: "$r".into() }), false), Step::Fail(_)));
    }

    // spec: CHAT-580
    #[test]
    fn chat_580_a_request_is_written_with_the_newest_version_of_each_event_and_the_unloaded_are_named() {
        use crate::chat::Content;
        let (st, _s, chat) = loaded();
        let all = loaded_events(&st, &chat);
        let at: Vec<usize> = all.iter().enumerate().filter(|(_, e)| matches!(e.content, Content::Message(_))).map(|(i, _)| i).take(3).collect();
        let mut prepared: Vec<EventItem> = at.iter().map(|i| all[*i].clone()).collect();
        // meanwhile the second message was edited and the third is not loaded any more
        let mut newest = all.clone();
        if let Content::Message(m) = &mut newest[at[1]].content {
            m.body = "edited meanwhile".into();
        }
        newest.remove(at[2]);
        let unloaded = refresh_events(&mut prepared, &newest);
        // the break: take out `*e = newest.clone()` in `refresh_events` and the edit that came while the save waited is lost
        assert!(matches!(&prepared[1].content, Content::Message(m) if m.body == "edited meanwhile"));
        // the break: take out `unloaded.push(..)` in `refresh_events` and the server is not asked about the message that is gone
        assert_eq!(unloaded, vec![all[at[2]].event_id.clone()]);
        assert_eq!(prepared[2].event_id, all[at[2]].event_id, "kept as it was");
        assert_eq!(prepared[0].event_id, all[at[0]].event_id);
    }

    // spec: CHAT-403, CHAT-580
    #[test]
    fn chat_403_a_thread_that_does_not_come_in_time_fails_with_words() {
        let (mut st, _s, chat) = loaded();
        let r = req(&chat, What::Thread { root: THREAD_ROOT.into() });
        assert!(matches!(prepare(&mut st, &r, false), Step::Wait));
        // the break: return `Step::Wait` also when `give_up` in the thread branch of `prepare` and a thread that never comes waits for ever
        assert!(matches!(prepare(&mut st, &r, true), Step::Fail(m) if m.contains("did not load in time")));
    }

    // spec: CHAT-580
    #[test]
    fn chat_580_cancel_takes_the_request_and_its_wish_for_the_link_away_and_the_line_says_what_it_waits_for() {
        let (_st, _s, chat) = loaded();
        let one = |id: &str| req(&chat, What::Range { from: id.into(), to: id.into() });
        let mut arch = ArchiveState::default();
        arch.pending.push(Pending::new(one("$a"), Instant::now(), PathBuf::from("v")));
        arch.pending.push(Pending::new(one("$b"), Instant::now(), PathBuf::from("v")));
        arch.link_after_save = Some("$a".into());
        assert!(arch.pending[0].line().contains("waits for their files"), "{}", arch.pending[0].line());
        arch.cancel(1);
        assert!(arch.pending.len() == 1 && arch.link_after_save.is_some(), "the wish of another request stays");
        arch.cancel(0);
        // the break: take out the `link_after_save = None` of `cancel` and the link of a save that never happened is copied by a later one
        assert!(arch.pending.is_empty() && arch.link_after_save.is_none());
        arch.cancel(7);
        let mut p = Pending::new(req(&chat, What::Thread { root: "$r".into() }), Instant::now(), PathBuf::from("v"));
        assert!(p.line().contains("thread"));
        p.ready = Some(Prepared { events: vec![crate::chat::archive::render::tests::demo_event("Release plan")], scope: Scope::Messages, thread_root: None, files: HashMap::new(), problems: vec![] });
        assert_eq!(p.line(), "Saving 1 message waits for the sync to finish");
    }

    // spec: CHAT-581
    #[test]
    fn chat_581_dropping_the_vault_forgets_what_the_archive_knew_of_it_and_the_selection_of_rooms_stays() {
        let (_st, _s, chat) = loaded();
        let mut a = ArchiveState::default();
        a.pending.push(Pending::new(req(&chat, What::Range { from: "$a".into(), to: "$a".into() }), Instant::now(), PathBuf::from("v")));
        a.questions_open = true;
        a.questions_total = 3;
        a.questions_key = Some((1, 2, 3));
        a.questions_show = true;
        a.answers_key = Some((1, 2, 3));
        a.saved = Some((PathBuf::from("n.md"), "Saved".into()));
        a.links.insert("$a".into(), "Note#^m-a".into());
        a.link_after_save = Some("$a".into());
        a.left_alone.insert(PathBuf::from("x.md"));
        a.note_query = Some((chat.clone(), "q".into()));
        a.failed = Some("no".into());
        a.ended = vec!["no".into()];
        a.selection.insert(chat.clone(), Select { from: "$a".into(), to: None });
        a.prompt = Some(Prompt { account: chat.account.clone(), typed: String::new(), then: Some(Then::Save(req(&chat, What::Range { from: "$a".into(), to: "$a".into() }))) });
        a.drop_vault();
        // the break: take out `self.questions_key = None` in `drop_vault` and the new vault is not looked at, its notes count as looked at
        assert!(a.pending.is_empty() && !a.questions_open && a.questions_total == 0 && a.questions_key.is_none() && !a.questions_show && a.answers_key.is_none());
        assert!(a.saved.is_none() && a.links.is_empty() && a.link_after_save.is_none() && a.left_alone.is_empty() && a.note_query.is_none());
        assert!(a.failed.is_none() && a.ended.is_empty() && a.prompt.is_none());
        assert!(a.selection.contains_key(&chat), "a selection belongs to a room, not to the vault");
    }

    // spec: CHAT-511
    #[test]
    fn chat_511_a_local_echo_is_not_archived_and_the_message_is_when_the_sync_brings_it() {
        use crate::chat::SendState;
        let (mut st, s, chat) = loaded();
        let id = TimelineId::room(DEV);
        let count = loaded_events(&st, &chat).len();
        let TimelineItem::Event(base) = crate::chat::timeline::text_event("txn-1", NOW, "my own words") else { unreachable!() };
        let echo = |state: Option<SendState>, event_id: &str| TimelineItem::Event(Box::new(EventItem { own: true, send: state, event_id: event_id.into(), ..(*base).clone() }));
        let at = st.timeline(&chat.account, &id).map_or(0, |t| t.items.len());
        let pushed = |st: &mut ChatState, diff: TimelineDiff| {
            s.push(ChatUpdate::Timeline { id: id.clone(), diffs: vec![diff] });
            st.poll();
        };
        // in flight, waiting and failed: in no note, and the search does not find it either
        for state in [SendState::Sending, SendState::Waiting, SendState::Failed { why: "no".into(), identities: Vec::new() }] {
            pushed(&mut st, TimelineDiff::Append(vec![echo(Some(state), "txn-1")]));
            assert_eq!(loaded_events(&st, &chat).len(), count, "a local echo is not an event of the archive");
            pushed(&mut st, TimelineDiff::Remove { index: at });
        }
        // the sync brings it with its event id: now it is
        pushed(&mut st, TimelineDiff::Append(vec![echo(None, "$sent:demo.test")]));
        let all = loaded_events(&st, &chat);
        assert_eq!(all.len(), count + 1);
        assert!(all.iter().any(|e| e.event_id == "$sent:demo.test" && e.own));
    }

    // spec: CHAT-513, CHAT-538
    #[test]
    fn chat_513_archiving_issues_no_send_command() {
        let (mut st, s, chat) = loaded();
        for what in [What::Range { from: id_of("build-graph"), to: id_of("backup.tar") }, What::Attachment { event: id_of("backup.tar") }, What::Thread { root: THREAD_ROOT.into() }] {
            let _ = prepare(&mut st, &req(&chat, what), true);
        }
        st.archive.follow.touched("demo", DEV, vec![id_of("build-graph")]);
        let writes = s.commands().into_iter().filter(|c| {
            matches!(
                c,
                ChatCommand::Send { .. }
                    | ChatCommand::SendThread { .. }
                    | ChatCommand::Reply { .. }
                    | ChatCommand::React { .. }
                    | ChatCommand::Edit { .. }
                    | ChatCommand::Delete { .. }
                    | ChatCommand::Cancel { .. }
                    | ChatCommand::Retry { .. }
                    | ChatCommand::RetryChange { .. }
                    | ChatCommand::DiscardChange { .. }
                    | ChatCommand::Typing { .. }
                    | ChatCommand::MarkRead { .. }
                    | ChatCommand::ResolveIdentity { .. }
                    | ChatCommand::SetNotifyMode { .. }
                    | ChatCommand::SetFavourite { .. }
                    | ChatCommand::Held { .. }
            )
        });
        assert_eq!(writes.count(), 0, "archiving, saving and following only read: {:?}", s.commands());
    }
}
