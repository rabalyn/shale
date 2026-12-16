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

/// A request that waits for a timeline or for files.
pub struct Pending {
    pub req: Request,
    pub since: Instant,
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
    pub questions_key: Option<(u64, u64)>,
    pub questions_seen: Option<((u64, u64), Instant)>,
    pub questions_later: HashSet<(PathBuf, String)>,
    pub questions_show: bool,
    pub questions_told: bool,
    pub questions_damaged_told: bool,
    pub answers: Vec<super::questions::Answer>,
    /// the questions of the last scan that wait for the person to stop typing, the time before a failed answer is tried again, and the answers that the person was told failed
    pub questions_ready: Vec<super::questions::Question>,
    pub answers_retry: Option<Instant>,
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
/// on their way. `give_up`: do not wait for files any longer (those that are not here are told).
pub fn prepare(st: &mut ChatState, req: &Request, give_up: bool) -> Step {
    let chat = &req.chat;
    let (events, scope, thread_root, every_file): (Vec<EventItem>, Scope, Option<String>, bool) = match &req.what {
        What::Thread { root } => {
            st.open_thread(&chat.account, &chat.room, root);
            let id = TimelineId::thread(&chat.room, root);
            let Some(tl) = st.account(&chat.account).and_then(|a| a.timelines.get(&id)) else { return Step::Fail("This account is not here any more.".into()) };
            if !tl.loaded {
                return Step::Wait;
            }
            if tl.pagination == Pagination::Loading {
                return Step::Wait;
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
            )
        });
        assert_eq!(writes.count(), 0, "archiving, saving and following only read: {:?}", s.commands());
    }
}
