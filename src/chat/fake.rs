//! A made-up Matrix source: deterministic rooms and messages that cover every kind of timeline
//! item, answering on a background thread like the real source will (CHAT-105). Tests, the demo
//! account and the screenshots use it; nothing touches the network.

use super::trust::{BackupStatus, DeviceRow, Emoji, Recover, TrustCmd, TrustUpdate, Verify};
use super::*;
use crate::time as t;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender as Tx};
use std::time::{Duration, Instant};

/// How many events a page of the history has.
pub const PAGE: usize = 20;

/// A sender's party of the made-up rooms.
pub const ADA: &str = "@ada:demo.test";
const BEN: &str = "@ben:demo.test";
const CARLA: &str = "@carla:demo.test";
const BOT: &str = "@ci-bot:demo.test";

/// The `MediaKey` of a picture that cannot be fetched (a missing file on the server).
pub const MISSING: &str = "mxc://demo.test/missing";
/// The `MediaKey` of a file too large to be fetched without asking.
pub const LARGE: &str = "mxc://demo.test/backup";
/// The room that has every kind of item, and its thread.
pub const DEV: &str = "!dev:demo.test";
pub const THREAD_ROOT: &str = "$dev-thread:demo.test";

pub fn entry() -> ChatAccountEntry {
    ChatAccountEntry { id: format!("matrix:{ADA}"), user_id: ADA.into(), homeserver: "https://demo.test".into(), display_name: "Ada Demo".into(), demo: true, ..Default::default() }
}

/// Everything the fake source knows.
#[derive(Clone)]
pub struct FakeData {
    pub account: AccountInfo,
    pub rooms: Vec<RoomSummary>,
    /// the events of each room, oldest first, with the replies of threads among them
    pub events: HashMap<String, Vec<EventItem>>,
    /// what arrives in the Development room while it is open, as in a live room: a room change
    /// that comes in between, and a new message (which then gets a reaction)
    pub live: Vec<EventItem>,
    /// a request of the phone waits for this device (CHAT-303)
    pub incoming: bool,
}

fn who(user: &str) -> Sender {
    let name = match user {
        ADA => "Ada Demo",
        BEN => "Ben Weber",
        CARLA => "Carla Ruiz",
        _ => "CI bot",
    };
    Sender { user_id: user.into(), name: name.into(), avatar: None }
}

fn message(kind: MsgKind, body: &str) -> Message {
    Message { kind, body: body.into(), formatted: None, edited: false, attachment: None }
}

struct Room<'a> {
    id: &'a str,
    next: u32,
    events: Vec<EventItem>,
}

impl Room<'_> {
    /// Add an event `ago` seconds before `base`; the closure fills in the details.
    fn add(&mut self, base: i64, ago: i64, user: &str, content: Content, more: impl FnOnce(&mut EventItem)) -> String {
        self.next += 1;
        let mut e = EventItem {
            event_id: format!("${}{}:demo.test", self.id.trim_start_matches('!').split(':').next().unwrap_or(""), self.next),
            room_id: self.id.into(),
            sender: who(user),
            ts: base - ago,
            own: user == ADA,
            content,
            reactions: vec![],
            in_reply_to: None,
            thread_root: None,
            thread: None,
            shield: Shield::Sound,
            send: None,
            change: None,
        };
        more(&mut e);
        let id = e.event_id.clone();
        self.events.push(e);
        id
    }
    fn text(&mut self, base: i64, ago: i64, user: &str, body: &str) -> String {
        self.add(base, ago, user, Content::Message(message(MsgKind::Text, body)), |_| {})
    }
}

const H: i64 = 3600;
const D: i64 = 86_400;

fn room_summary(id: &str, name: &str, kind: RoomKind, encrypted: bool, ago: i64, base: i64, preview: &str) -> RoomSummary {
    RoomSummary {
        id: id.into(),
        name: name.into(),
        kind,
        topic: String::new(),
        children: vec![],
        unread: 0,
        mentions: 0,
        notify: Default::default(),
        favourite: false,
        encryption: if encrypted { Encryption::Encrypted } else { Encryption::Plain },
        members: if kind == RoomKind::Direct { 2 } else { 7 },
        last_activity: base - ago,
        last_message: preview.into(),
        avatar: None,
    }
}

fn reaction(key: &str, senders: &[&str], own: bool) -> Reaction {
    Reaction { key: key.into(), senders: senders.iter().map(|s| s.to_string()).collect(), own }
}

impl FakeData {
    /// The made-up account, `base` being "now" (unix seconds): two spaces, direct messages, and a
    /// room with all the kinds of items, older history to page through, and a thread.
    pub fn demo(base: i64) -> FakeData {
        let mut events = HashMap::new();

        // Development: every kind of item
        let mut r = Room { id: DEV, next: 0, events: vec![] };
        for i in 0..44 {
            let user = [BEN, CARLA, ADA][i % 3];
            r.text(base, 3 * D + 40 * 60 - i as i64 * 60, user, &format!("Older message {}", i + 1));
        }
        r.add(base, 2 * D, CARLA, Content::State("Carla Ruiz joined the room".into()), |_| {});
        let plan = r.add(
            base,
            D + 5 * H,
            BEN,
            Content::Message(Message {
                formatted: Some("<b>Release plan</b>: see <a href=\"https://demo.test/plan\">the plan</a>, then run <code>cargo test</code>.".into()),
                ..message(MsgKind::Text, "Release plan: see the plan, then run cargo test.")
            }),
            |_| {},
        );
        r.add(base, D + 4 * H + 50 * 60, ADA, Content::Message(message(MsgKind::Text, "Sounds good, let's ship it on Friday.")), |e| {
            e.reactions = vec![reaction("👍", &["Ben Weber", "Carla Ruiz"], false), reaction("🎉", &["Ben Weber", "Ada Demo"], true)];
        });
        r.add(base, D + 4 * H + 30 * 60, CARLA, Content::Message(message(MsgKind::Text, "Agreed, the plan covers the migration too.")), |e| {
            e.in_reply_to = Some(ReplyTo { event_id: plan.clone(), sender: "Ben Weber".into(), preview: Some("Release plan: see the plan, then run cargo test.".into()) });
        });
        r.add(base, D + 4 * H, BEN, Content::Message(Message { edited: true, ..message(MsgKind::Text, "Standup is at 10:30 now (moved from 10:00).") }), |_| {});
        r.add(base, D + 3 * H + 40 * 60, CARLA, Content::Redacted, |_| {});
        r.add(base, D + 3 * H, CARLA, Content::Message(message(MsgKind::Image, "build-graph.png")), |e| {
            if let Content::Message(m) = &mut e.content {
                m.attachment = Some(Attachment {
                    name: "build-graph.png".into(),
                    mime: "image/png".into(),
                    // at least what the made-up server really sends (a picture of about 170 kB): the archive refuses a longer file (SEC-059)
                    size: 200_000,
                    source: MediaKey("mxc://demo.test/graph".into()),
                    thumbnail: Some(MediaKey("mxc://demo.test/graph-thumb".into())),
                    width: 640,
                    height: 400,
                });
            }
        });
        r.add(base, D + 2 * H + 50 * 60, BEN, Content::Message(message(MsgKind::File, "report.pdf")), |e| {
            if let Content::Message(m) = &mut e.content {
                m.attachment = Some(Attachment { name: "report.pdf".into(), mime: "application/pdf".into(), size: 2_400_000, source: MediaKey("mxc://demo.test/report".into()), thumbnail: None, width: 0, height: 0 });
            }
        });
        r.add(base, D + 2 * H + 40 * 60, BEN, Content::Message(message(MsgKind::File, "backup.tar.zst")), |e| {
            if let Content::Message(m) = &mut e.content {
                m.attachment = Some(Attachment { name: "backup.tar.zst".into(), mime: "application/zstd".into(), size: 850_000_000, source: MediaKey(LARGE.into()), thumbnail: None, width: 0, height: 0 });
            }
        });
        r.add(base, D + 2 * H + 30 * 60, CARLA, Content::Message(message(MsgKind::Image, "old-photo.jpg")), |e| {
            if let Content::Message(m) = &mut e.content {
                m.attachment =
                    Some(Attachment { name: "old-photo.jpg".into(), mime: "image/jpeg".into(), size: 90_000, source: MediaKey("mxc://demo.test/old-photo".into()), thumbnail: Some(MediaKey(MISSING.into())), width: 320, height: 200 });
            }
        });
        r.add(base, 5 * H, BEN, Content::Message(message(MsgKind::Emote, "waves at everyone")), |_| {});
        r.add(base, 4 * H + 30 * 60, BOT, Content::Message(message(MsgKind::Notice, "Build #812 passed (14 tests added)")), |_| {});
        // the thread: the root is in the room, the replies only in the thread
        r.add(base, 4 * H, BEN, Content::Message(message(MsgKind::Text, "Who can review the build setup?")), |e| {
            e.event_id = THREAD_ROOT.into();
            e.thread = Some(ThreadSummary { reply_count: 3, latest_sender: "Ben Weber".into(), latest_preview: "Thanks, merging after lunch.".into() });
        });
        let thread = |r: &mut Room, ago: i64, user: &str, body: &str| {
            r.add(base, ago, user, Content::Message(message(MsgKind::Text, body)), |e| e.thread_root = Some(THREAD_ROOT.into()));
        };
        thread(&mut r, 3 * H + 50 * 60, CARLA, "I can take it this afternoon.");
        thread(&mut r, 3 * H + 40 * 60, ADA, "Please also look at the cache keys.");
        thread(&mut r, 3 * H + 30 * 60, BEN, "Thanks, merging after lunch.");
        r.add(base, 2 * H, BEN, Content::Undecryptable(UtdReason::MissingKeys), |_| {});
        r.add(base, H + 30 * 60, ADA, Content::Message(message(MsgKind::Text, "Back from lunch.")), |_| {});
        r.add(base, 40 * 60, BEN, Content::Message(message(MsgKind::Text, "Merged. The release candidate is on its way.")), |e| e.reactions = vec![reaction("🚀", &["Carla Ruiz"], false)]);
        events.insert(DEV.to_string(), r.events);

        // Design: the other reasons a message cannot be read
        let mut r = Room { id: "!design:demo.test", next: 0, events: vec![] };
        r.text(base, 2 * D, CARLA, "Mockups are in the shared folder.");
        r.add(base, D + 2 * H, CARLA, Content::Undecryptable(UtdReason::Historical), |_| {});
        r.add(base, D, BEN, Content::Undecryptable(UtdReason::UnverifiedSender), |_| {});
        r.add(base, 6 * H, BEN, Content::Undecryptable(UtdReason::Unknown), |_| {});
        for (ago, reason) in [(5 * H, UtdReason::NoBackup), (4 * H + 40 * 60, UtdReason::SentBeforeJoin), (4 * H + 20 * 60, UtdReason::WithheldUnverified), (4 * H, UtdReason::Withheld)] {
            r.add(base, ago, CARLA, Content::Undecryptable(reason), |_| {});
        }
        // messages that cannot be vouched for (CHAT-539)
        for (ago, user, body, shield) in [
            (8 * H, BEN, "Can you send me the invoice again?", Shield::Unverified),
            (7 * H, CARLA, "I changed my number, please call the new one.", Shield::Suspect),
            (6 * H + 30 * 60, BEN, "Reminder: the review moved to 3 pm.", Shield::InTheClear),
        ] {
            r.add(base, ago, user, Content::Message(message(MsgKind::Text, body)), |e| e.shield = shield);
        }
        r.text(base, 3 * H, ADA, "I will redo the icons.");
        events.insert("!design:demo.test".into(), r.events);

        // the rest: short rooms
        for (id, lines) in [
            ("!garden:demo.test", ["Tomatoes are ripe.", "Bring a basket."]),
            ("!random:demo.test", ["Anyone seen the new album?", "Not yet."]),
            ("!ben:demo.test", ["Lunch at 12?", "Sure."]),
            ("!carla:demo.test", ["Thanks for the review.", "Any time."]),
        ] {
            let mut r = Room { id, next: 0, events: vec![] };
            r.text(base, 2 * H, if id == "!ben:demo.test" { BEN } else { CARLA }, lines[0]);
            r.text(base, H, ADA, lines[1]);
            events.insert(id.to_string(), r.events);
        }

        let mut shale = room_summary("!shale:demo.test", "Shale team", RoomKind::Space, false, 2 * D, base, "");
        shale.children = vec![DEV.into(), "!design:demo.test".into()];
        let mut home = room_summary("!home:demo.test", "Home", RoomKind::Space, false, 3 * D, base, "");
        home.children = vec!["!garden:demo.test".into()];
        let mut dev = room_summary(DEV, "Development", RoomKind::Room, true, 40 * 60, base, "Merged. The release candidate is on its way.");
        (dev.unread, dev.mentions, dev.topic) = (3, 1, "Builds, reviews and releases".into());
        // Design is read and a favourite, so it is what the Favourites group of the list shows (CHAT-545)
        let mut design = room_summary("!design:demo.test", "Design", RoomKind::Room, true, 3 * H, base, "I will redo the icons.");
        design.favourite = true;
        // one room of each setting (CHAT-173): a mentions-only room with four unread messages of which one mentions Ada, a muted
        // room with a mention that shows nothing, and a direct message with two unread messages
        let mut garden = room_summary("!garden:demo.test", "Garden", RoomKind::Room, false, H, base, "Bring a basket.");
        (garden.unread, garden.mentions, garden.notify) = (4, 1, NotifyMode::Mentions);
        let mut random = room_summary("!random:demo.test", "Random", RoomKind::Room, false, 5 * H, base, "Not yet.");
        (random.unread, random.mentions, random.notify) = (6, 1, NotifyMode::Mute);
        let mut carla = room_summary("!carla:demo.test", "Carla Ruiz", RoomKind::Direct, true, D, base, "Any time.");
        // a favourite with unread messages: it is in the Unread group, not in Favourites (CHAT-541)
        (carla.unread, carla.favourite) = (2, true);
        let rooms = vec![shale, home, dev, design, garden, random, room_summary("!ben:demo.test", "Ben Weber", RoomKind::Direct, true, 30 * 60, base, "Sure."), carla];
        let mut live = Room { id: DEV, next: 100, events: vec![] };
        live.add(base, 30 * 60, BEN, Content::State("Ben Weber changed the topic".into()), |_| {});
        live.add(base, 20, CARLA, Content::Message(message(MsgKind::Text, "Anyone free for a quick review?")), |_| {});
        FakeData { account: AccountInfo { display_name: "Ada Demo".into(), avatar: None, sync: SyncState::Syncing, trust: TrustState::Verified, backup: BackupStatus::On }, rooms, events, live: live.events, incoming: false }
    }

    /// Another device of the account asks to verify this one as soon as the account is up (`--view chat-incoming`, CHAT-303).
    pub fn with_incoming_request(mut self) -> FakeData {
        self.incoming = true;
        self
    }

    /// The same account on a device that is not verified yet: it needs the recovery key or another device (CHAT-300).
    pub fn unverified(mut self) -> FakeData {
        self.account.trust = TrustState::Unverified;
        self.account.backup = BackupStatus::Unknown;
        self
    }

    /// The items of a timeline for these events, with a divider before each new day.
    pub(crate) fn items(events: &[EventItem]) -> Vec<TimelineItem> {
        let mut out = vec![];
        let mut day = None;
        for e in events {
            let d = t::utc_to_local(e.ts).0;
            if day != Some(d) {
                out.push(TimelineItem::DayDivider(e.ts));
                day = Some(d);
            }
            out.push(TimelineItem::Event(Box::new(e.clone())));
        }
        out
    }

    /// What arrives right after the Development room's first items: its unread count goes up, a
    /// room change comes in before the new message, and the message is shown with a reaction.
    fn live_updates(&self, id: &TimelineId, len: usize) -> Vec<ChatUpdate> {
        let [change, new] = &self.live[..] else { return vec![] };
        let mut room = self.rooms.iter().find(|r| r.id == id.room).cloned().expect("the room is in the list");
        if let Content::Message(m) = &new.content {
            (room.unread, room.last_message, room.last_activity) = (room.unread + 1, m.body.clone(), new.ts);
        }
        let reacted = EventItem { reactions: vec![reaction("👀", &["Ben Weber"], false)], ..new.clone() };
        vec![
            ChatUpdate::Rooms(vec![RoomDiff::Upsert(room)]),
            ChatUpdate::Timeline {
                id: id.clone(),
                diffs: vec![
                    TimelineDiff::Append(vec![TimelineItem::Event(Box::new(new.clone()))]),
                    TimelineDiff::Insert { index: len, item: TimelineItem::Event(Box::new(change.clone())) },
                    TimelineDiff::Set { index: len + 1, item: TimelineItem::Event(Box::new(reacted)) },
                ],
            },
            // the sync tells of an edit of the new message too: the archive asks the source for it (CHAT-438)
            ChatUpdate::ArchiveTouched { room: id.room.clone(), events: vec![new.event_id.clone()] },
        ]
    }

    /// The events of the room's own timeline: the replies of threads are not in it.
    fn main(&self, room: &str) -> Vec<EventItem> {
        self.events.get(room).map(|v| v.iter().filter(|e| e.thread_root.is_none()).cloned().collect()).unwrap_or_default()
    }
}

/// A picture made of a gradient, as PNG bytes: the same bytes for the same key.
pub fn picture(key: &str) -> Vec<u8> {
    let hue = (crate::digest::fnv(key) % 100) as f32 / 10.0;
    let (w, h) = if key.ends_with("thumb") { (240, 150) } else { (640, 400) };
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let wave = ((fx * 9.0 + hue).sin() * 0.5 + 0.5) * 0.35;
        let c = |k: f32| ((0.25 + 0.55 * (fy * (1.0 - k) + fx * k) + wave * k) * 255.0).clamp(0.0, 255.0) as u8;
        image::Rgba([c(0.2 + hue.fract() * 0.3), c(0.5), c(0.9 - hue.fract() * 0.3), 255])
    });
    let mut out = std::io::Cursor::new(vec![]);
    img.write_to(&mut out, image::ImageFormat::Png).expect("a gradient encodes");
    out.into_inner()
}

/// The largest file the made-up server takes (CHAT-524): 50 MB, a usual limit.
pub const FAKE_UPLOAD_LIMIT: u64 = 50 * 1024 * 1024;

/// What the made-up server will do with a message of the box (CHAT-531), by a word in its text.
#[derive(Clone, Copy, PartialEq)]
enum Flavor {
    Normal,
    /// the word `fail`: refused the first time
    Fails,
    /// the word `offline`: waits for the connection
    Offline,
    /// the word `unverified`: a device of Ben's that is not trusted stops it, until the person decides
    Untrusted,
}

/// A local echo that waits for the made-up server's answer.
struct Echo {
    id: TimelineId,
    event: EventItem,
    /// its place in the timeline
    index: usize,
    flavor: Flavor,
    retried: bool,
    /// a file that uploads: how much has gone, in percent (CHAT-531); the made-up server takes it in steps
    progress: Option<u8>,
    /// when the made-up server answers (None: it has answered and waits for Retry or Cancel)
    due: Option<Instant>,
    done: bool,
}

/// An own message that the made-up server has: it can be edited and deleted (CHAT-533, CHAT-534).
struct Own {
    id: TimelineId,
    event: EventItem,
    /// its place in the timeline
    index: usize,
}

/// Where an own message of the made-up room is now: its timeline, its place and its content (as edited or deleted so far).
fn locate(data: &FakeData, starts: &HashMap<TimelineId, usize>, mine: &[Own], changed: &HashMap<String, EventItem>, room: &str, item: &str) -> Option<(TimelineId, usize, EventItem)> {
    if let Some(o) = mine.iter().find(|o| o.id.room == room && o.event.event_id == item) {
        return Some((o.id.clone(), o.index, o.event.clone()));
    }
    let id = TimelineId::room(room);
    let start = *starts.get(&id)?;
    let main = data.main(room);
    let items = FakeData::items(main.get(start..)?);
    let at = items.iter().position(|i| matches!(i, TimelineItem::Event(e) if e.event_id == item))?;
    let TimelineItem::Event(e) = &items[at] else { return None };
    Some((id, at, changed.get(item).cloned().unwrap_or_else(|| (**e).clone())))
}

/// The event of a room that a reply answers, as the made-up server has it: one of the made-up events, or an own message that was sent.
fn find_event(data: &FakeData, mine: &[Own], room: &str, item: &str) -> Option<EventItem> {
    mine.iter().find(|o| o.id.room == room && o.event.event_id == item).map(|o| o.event.clone()).or_else(|| data.events.get(room)?.iter().find(|e| e.event_id == item).cloned())
}

/// Where a message is in one open timeline of a room (CHAT-537): its place and its content as it is now (changed, deleted, reacted to).
fn locate_in(data: &FakeData, starts: &HashMap<TimelineId, usize>, mine: &[Own], changed: &HashMap<String, EventItem>, id: &TimelineId, item: &str) -> Option<(usize, EventItem)> {
    if let Some(o) = mine.iter().find(|o| o.id == *id && o.event.event_id == item) {
        return Some((o.index, o.event.clone()));
    }
    let items: Vec<TimelineItem> = match &id.thread {
        Some(root) => data.events.get(&id.room)?.iter().filter(|e| e.event_id == *root || e.thread_root.as_deref() == Some(root.as_str())).cloned().map(|e| TimelineItem::Event(Box::new(e))).collect(),
        None => FakeData::items(data.main(&id.room).get(*starts.get(id)?..)?),
    };
    let at = items.iter().position(|i| matches!(i, TimelineItem::Event(e) if e.event_id == item))?;
    let TimelineItem::Event(e) = &items[at] else { return None };
    Some((at, changed.get(item).cloned().unwrap_or_else(|| (**e).clone())))
}

/// What the made-up server's send queue says of an edit or a deletion it gave up on (#863): a text (an edit) or a reason (a deletion)
/// with the word `wedge`. The message was changed for the person already, as the SDK does with a queued change; Retry says it went through,
/// Discard takes the change back.
const WEDGED: &str = "The made-up server refused it and the send queue gave up.";

/// An own message as the made-up server and every open timeline of its room have it now (#863): kept for the next lookup, and told
/// to the timelines that show it.
fn restate(data: &FakeData, starts: &HashMap<TimelineId, usize>, mine: &mut [Own], changed: &mut HashMap<String, EventItem>, open: &[TimelineId], room: &str, event: EventItem) -> Vec<ChatUpdate> {
    let item = event.event_id.clone();
    match mine.iter_mut().find(|o| o.event.event_id == item) {
        Some(o) => o.event = event.clone(),
        None => drop(changed.insert(item.clone(), event.clone())),
    }
    open.iter()
        .filter(|id| id.room == room)
        .filter_map(|id| locate_in(data, starts, mine, changed, id, &item).map(|(index, _)| ChatUpdate::Timeline { id: id.clone(), diffs: vec![TimelineDiff::Set { index, item: TimelineItem::Event(Box::new(event.clone())) }] }))
        .collect()
}

/// Toggle the own reaction `key` of the list of a message: the person's name is added, or taken back (and a chip nobody has is gone).
fn toggle(reactions: &mut Vec<Reaction>, key: &str) {
    let me = who(ADA).name;
    match reactions.iter().position(|r| r.key == key) {
        Some(at) if reactions[at].own => {
            reactions[at].senders.retain(|s| *s != me);
            reactions[at].own = false;
            if reactions[at].senders.is_empty() {
                reactions.remove(at);
            }
        }
        Some(at) => {
            reactions[at].senders.push(me);
            reactions[at].own = true;
        }
        None => reactions.push(Reaction { key: key.into(), senders: vec![me], own: true }),
    }
}

/// A reply of a thread that the made-up server has now: the root, as the room's timeline shows it, with one more reply and the
/// latest one (CHAT-536). `None` when the room's timeline is not open or the message is no thread reply.
fn bump_thread(data: &FakeData, starts: &HashMap<TimelineId, usize>, mine: &mut [Own], changed: &mut HashMap<String, EventItem>, reply: &EventItem) -> Option<ChatUpdate> {
    let root = reply.thread_root.clone()?;
    let (id, index, mut event) = locate(data, starts, mine, changed, &reply.room_id, &root)?;
    let latest_preview = match &reply.content {
        Content::Message(m) => m.body.clone(),
        _ => String::new(),
    };
    event.thread = Some(ThreadSummary { reply_count: event.thread.as_ref().map_or(0, |t| t.reply_count) + 1, latest_sender: reply.sender.name.clone(), latest_preview });
    match mine.iter_mut().find(|o| o.event.event_id == root) {
        Some(o) => o.event = event.clone(),
        None => drop(changed.insert(root, event.clone())),
    }
    Some(ChatUpdate::Timeline { id, diffs: vec![TimelineDiff::Set { index, item: TimelineItem::Event(Box::new(event)) }] })
}

/// The fake source: a thread that answers the commands it is sent after `delay`.
pub struct FakeSource {
    commands: Tx<ChatCommand>,
    updates: Receiver<ChatUpdate>,
}

impl FakeSource {
    pub fn new(data: FakeData, wake: Waker, delay: Duration) -> FakeSource {
        let (commands, rx) = channel::<ChatCommand>();
        let (tx, updates) = channel();
        std::thread::spawn(move || {
            let send = |u: ChatUpdate| {
                let _ = tx.send(u);
                wake();
            };
            // the device is not verified while the connection is made, then it needs the recovery key, then it is ready
            std::thread::sleep(delay);
            send(ChatUpdate::Account(AccountInfo { sync: SyncState::Connecting, trust: TrustState::Unverified, ..data.account.clone() }));
            std::thread::sleep(delay);
            send(ChatUpdate::Account(AccountInfo { trust: TrustState::NeedsRecoveryKey, ..data.account.clone() }));
            std::thread::sleep(delay);
            send(ChatUpdate::Account(data.account.clone()));
            send(ChatUpdate::Rooms(vec![RoomDiff::Reset(data.rooms.clone())]));
            let mut account = data.account.clone();
            // the rooms as the server has them now: only a notification mode changes (CHAT-530)
            let mut rooms = data.rooms.clone();
            if data.incoming {
                send(ChatUpdate::Trust(TrustUpdate::Verify(Verify::Incoming { device: "Phone (ADAPHONE)".into() })));
            }
            // where each open timeline's loaded part starts, in its list of events
            let mut starts: HashMap<TimelineId, usize> = HashMap::new();
            // the day of the last event of each open room timeline, and how many messages were sent (CHAT-531)
            let mut last_day: HashMap<TimelineId, i64> = HashMap::new();
            let mut sent = 0u32;
            // the made-up ids of the local echoes (the SDK's own ids of its items, which are no event ids)
            let mut txns = 0u32;
            // how many items each open timeline has now, the local echoes that wait for the made-up server, and when each
            // is answered (CHAT-510); the person has made the identity of Ben trusted again (CHAT-516)
            let mut counts: HashMap<TimelineId, usize> = HashMap::new();
            let mut echoes: Vec<Echo> = vec![];
            let mut resolved_identity = false;
            // the own messages the made-up server has that were sent from the box, and the made-up events that were edited or
            // deleted (CHAT-533, CHAT-534)
            let mut mine: Vec<Own> = vec![];
            let mut changed: HashMap<String, EventItem> = HashMap::new();
            // the own messages with an edit or a deletion that the send queue gave up on, as they were before (#863)
            let mut wedged: HashMap<String, EventItem> = HashMap::new();
            // ends when the window drops the source
            loop {
                let next = echoes.iter().filter_map(|e| e.due).min();
                let cmd = match next {
                    Some(due) => match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                        Ok(c) => Some(c),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    },
                    None => match rx.recv() {
                        Ok(c) => Some(c),
                        Err(_) => break,
                    },
                };
                // the echoes that the made-up server answers now
                let now = Instant::now();
                for e in echoes.iter_mut().filter(|e| e.due.is_some_and(|d| d <= now)) {
                    e.due = None;
                    // a file goes up in steps of a quarter before the server answers (CHAT-528, CHAT-531)
                    if let Some(p) = e.progress.filter(|p| *p < 100) {
                        let p = (p + 25).min(100);
                        e.progress = Some(p);
                        e.due = Some(now + delay.saturating_mul(2));
                        let item = TimelineItem::Event(Box::new(EventItem { send: Some(SendState::Uploading { percent: p }), ..e.event.clone() }));
                        send(ChatUpdate::Timeline { id: e.id.clone(), diffs: vec![TimelineDiff::Set { index: e.index, item }] });
                        continue;
                    }
                    let state = match (e.flavor, e.retried) {
                        (Flavor::Fails, false) => {
                            let file = matches!(&e.event.content, Content::Message(Message { attachment: Some(_), .. }));
                            let why = if file { "The made-up server refused this file because its name has the word fail." } else { "The made-up server refused this message because its text has the word fail." };
                            Some(SendState::Failed { why: why.into(), identities: Vec::new() })
                        }
                        (Flavor::Untrusted, _) if !resolved_identity => {
                            Some(SendState::Failed { why: format!("{BEN} has a device that is not signed by them, and you verified them. Withdraw your verification of them, then try again."), identities: vec![BEN.into()] })
                        }
                        (Flavor::Offline, false) => Some(SendState::Waiting),
                        _ => None,
                    };
                    match state {
                        Some(state) => {
                            let item = TimelineItem::Event(Box::new(EventItem { send: Some(state), ..e.event.clone() }));
                            send(ChatUpdate::Timeline { id: e.id.clone(), diffs: vec![TimelineDiff::Set { index: e.index, item }] });
                        }
                        None => {
                            sent += 1;
                            let event = EventItem { event_id: format!("$sent-{sent}:demo.test"), send: None, ..e.event.clone() };
                            mine.push(Own { id: e.id.clone(), event: event.clone(), index: e.index });
                            send(ChatUpdate::Timeline { id: e.id.clone(), diffs: vec![TimelineDiff::Set { index: e.index, item: TimelineItem::Event(Box::new(event.clone())) }] });
                            // a reply in a thread is the count and the latest reply under the root in the room (CHAT-536)
                            if let Some(update) = bump_thread(&data, &starts, &mut mine, &mut changed, &event) {
                                send(update);
                            }
                            e.done = true;
                        }
                    }
                }
                echoes.retain(|e| !e.done);
                let Some(cmd) = cmd else { continue };
                std::thread::sleep(delay);
                // a message of a box, in the timeline of the room or of a thread, as a reply or not: it is a local echo at the end of
                // the open timeline at once, with a day divider when its day is new (a room's), and the made-up server answers
                // after a moment: the message is sent, or it fails in words (`fail`), waits for the connection (`offline`) or is
                // stopped by a device that is not trusted (`unverified`, CHAT-516)
                let mut post = |id: TimelineId, reply: Option<String>, message: Outgoing| {
                    let Outgoing { body, html } = message;
                    let room = id.room.clone();
                    let quoted = reply.as_deref().and_then(|to| find_event(&data, &mine, &room, to));
                    if !data.rooms.iter().any(|r| r.id == room) {
                        send(ChatUpdate::Error(format!("There is no room {room}")));
                    } else if reply.is_some() && quoted.is_none() {
                        send(ChatUpdate::NotSentIn { timeline: id, reply, message: Outgoing { body, html }, why: "The made-up server does not have the message that this answers.".into() });
                    } else if counts.contains_key(&id) {
                        txns += 1;
                        let ts = t::now();
                        let lower = body.to_lowercase();
                        let flavor = if lower.contains("fail") {
                            Flavor::Fails
                        } else if lower.contains("offline") {
                            Flavor::Offline
                        } else if lower.contains("unverified") {
                            Flavor::Untrusted
                        } else {
                            Flavor::Normal
                        };
                        let in_reply_to = quoted.map(|q| ReplyTo {
                            event_id: q.event_id.clone(),
                            sender: q.sender.name.clone(),
                            preview: match &q.content {
                                Content::Message(m) => Some(m.body.clone()),
                                _ => None,
                            },
                        });
                        let event = EventItem {
                            event_id: format!("txn-{txns}"),
                            room_id: room.clone(),
                            sender: who(ADA),
                            ts,
                            own: true,
                            content: Content::Message(Message { kind: MsgKind::Text, body, formatted: html, edited: false, attachment: None }),
                            reactions: vec![],
                            in_reply_to,
                            thread_root: id.thread.clone(),
                            thread: None,
                            send: Some(SendState::Sending),
                            change: None,
                            shield: Shield::Sound,
                        };
                        let mut items = vec![];
                        if id.thread.is_none() {
                            let today = t::utc_to_local(ts).0;
                            if last_day.insert(id.clone(), today) != Some(today) {
                                items.push(TimelineItem::DayDivider(ts));
                            }
                        }
                        let count = counts.entry(id.clone()).or_default();
                        let index = *count + items.len();
                        items.push(TimelineItem::Event(Box::new(event.clone())));
                        *count += items.len();
                        send(ChatUpdate::Timeline { id: id.clone(), diffs: vec![TimelineDiff::Append(items)] });
                        send(ChatUpdate::Queued { room });
                        echoes.push(Echo { id, event, index, flavor, retried: false, progress: None, due: Some(Instant::now() + delay.saturating_mul(4)), done: false });
                    } else if reply.is_none() && id.thread.is_none() {
                        // a room whose timeline is not open: the message goes back to the box
                        send(ChatUpdate::NotSent { room, message: Outgoing { body, html }, why: "This room is not open.".into() });
                    } else {
                        send(ChatUpdate::NotSentIn { timeline: id, reply, message: Outgoing { body, html }, why: "This timeline is not open.".into() });
                    }
                };
                match cmd {
                    ChatCommand::OpenRoom { room } => {
                        if !data.rooms.iter().any(|r| r.id == room) {
                            send(ChatUpdate::Error(format!("There is no room {room}")));
                            continue;
                        }
                        let main = data.main(&room);
                        let start = main.len().saturating_sub(PAGE);
                        let id = TimelineId::room(&room);
                        let first = FakeData::items(&main[start..]);
                        let len = first.len();
                        send(ChatUpdate::Timeline { id: id.clone(), diffs: vec![TimelineDiff::Reset(first)] });
                        send(ChatUpdate::Pagination { id: id.clone(), state: if start == 0 { Pagination::Done } else { Pagination::Idle } });
                        starts.insert(id.clone(), start);
                        counts.insert(id.clone(), len);
                        last_day.insert(id.clone(), main.last().map_or(i64::MIN, |e| t::utc_to_local(e.ts).0));
                        if room == DEV {
                            for u in data.live_updates(&id, len) {
                                send(u);
                            }
                            // (the live updates add a message and a room change)
                            counts.insert(id.clone(), len + 2);
                            last_day.insert(id.clone(), t::today());
                        }
                    }
                    ChatCommand::OpenThread { room, root } => {
                        let all = data.events.get(&room).cloned().unwrap_or_default();
                        let items: Vec<TimelineItem> = all.into_iter().filter(|e| e.event_id == root || e.thread_root.as_deref() == Some(root.as_str())).map(|e| TimelineItem::Event(Box::new(e))).collect();
                        let id = TimelineId::thread(&room, &root);
                        counts.insert(id.clone(), items.len());
                        send(ChatUpdate::Timeline { id: id.clone(), diffs: vec![TimelineDiff::Reset(items)] });
                        send(ChatUpdate::Pagination { id, state: Pagination::Done });
                    }
                    ChatCommand::CloseTimeline(id) => {
                        starts.remove(&id);
                        last_day.remove(&id);
                        counts.remove(&id);
                        echoes.retain(|e| e.id != id);
                    }
                    ChatCommand::Paginate(id) => {
                        let main = data.main(&id.room);
                        let Some(start) = starts.get(&id).copied().filter(|_| id.thread.is_none()) else {
                            send(ChatUpdate::Pagination { id, state: Pagination::Done });
                            continue;
                        };
                        let from = start.saturating_sub(PAGE);
                        let mut diffs = vec![];
                        // the divider at the top of the loaded part goes when the page ends on the same day
                        if start < main.len() && from < start && t::utc_to_local(main[start - 1].ts).0 == t::utc_to_local(main[start].ts).0 {
                            diffs.push(TimelineDiff::Remove { index: 0 });
                        }
                        let page = FakeData::items(&main[from..start]);
                        // (older items put in front move the echoes down)
                        let shift = page.len() - usize::from(diffs.len() == 1);
                        *counts.entry(id.clone()).or_default() += shift;
                        echoes.iter_mut().filter(|e| e.id == id).for_each(|e| e.index += shift);
                        mine.iter_mut().filter(|o| o.id == id).for_each(|o| o.index += shift);
                        diffs.push(TimelineDiff::Prepend(page));
                        starts.insert(id.clone(), from);
                        send(ChatUpdate::Timeline { id: id.clone(), diffs });
                        send(ChatUpdate::Pagination { id, state: if from == 0 { Pagination::Done } else { Pagination::Idle } });
                    }
                    ChatCommand::SetNotifyMode { room, mode } => match rooms.iter_mut().find(|r| r.id == room) {
                        Some(r) => {
                            r.notify = mode;
                            send(ChatUpdate::Rooms(vec![RoomDiff::Upsert(r.clone())]));
                        }
                        None => send(ChatUpdate::NotifyModeFailed { room: room.clone(), why: format!("There is no room {room}") }),
                    },
                    ChatCommand::SetFavourite { room, on } => match rooms.iter_mut().find(|r| r.id == room && r.kind != RoomKind::Space) {
                        Some(r) => {
                            r.favourite = on;
                            send(ChatUpdate::Rooms(vec![RoomDiff::Upsert(r.clone())]));
                        }
                        None => send(ChatUpdate::FavouriteFailed { room: room.clone(), why: format!("There is no room {room}") }),
                    },
                    ChatCommand::Trust(cmd) => {
                        for u in trust_answer(cmd, &mut account) {
                            send(u);
                        }
                    }
                    ChatCommand::FetchMedia(key) => {
                        let result = match key.0.as_str() {
                            MISSING => Err("The file is not on the server any more (404)".to_string()),
                            k if k.contains("report") => Ok(b"%PDF-1.4 a made-up report".to_vec()),
                            k if k.contains("backup") => Ok(b"a made-up archive".to_vec()),
                            k => Ok(picture(k)),
                        };
                        send(ChatUpdate::Media { key, result });
                    }
                    ChatCommand::ArchiveFile(key, _) => {
                        let result = match key.0.as_str() {
                            // the file that cannot be had (CHAT-422)
                            k if k.contains("old-photo") || k == MISSING => Err("The file is not on the server any more (404)".to_string()),
                            k if k.contains("report") => Ok(b"%PDF-1.4 a made-up report".to_vec()),
                            k if k.contains("backup") => Ok(b"a made-up archive".to_vec()),
                            k => Ok(picture(k)),
                        };
                        send(ChatUpdate::ArchiveFile { key, result });
                    }
                    // a message of the box (CHAT-531, CHAT-510), of a thread's box (CHAT-536) or a reply (CHAT-535): see `post`
                    ChatCommand::Send { room, message } => post(TimelineId::room(&room), None, message),
                    ChatCommand::SendThread { room, root, message } => post(TimelineId::thread(&room, &root), None, message),
                    ChatCommand::Reply { timeline, to, message } => post(timeline, Some(to), message),
                    // the toggling of an own reaction (CHAT-537): added when it is not there, taken back when it is; the made-up
                    // server tells the open timelines that show the message
                    ChatCommand::React { timeline, item, key } => {
                        let found = if counts.contains_key(&timeline) { locate_in(&data, &starts, &mine, &changed, &timeline, &item) } else { None };
                        match found {
                            Some((_, mut event)) if matches!(event.content, Content::Message(_)) && event.send.is_none() => {
                                toggle(&mut event.reactions, &key);
                                match mine.iter_mut().find(|o| o.event.event_id == item) {
                                    Some(o) => o.event = event.clone(),
                                    None => drop(changed.insert(item.clone(), event.clone())),
                                }
                                let shown: Vec<TimelineId> = counts.keys().filter(|i| i.room == timeline.room).cloned().collect();
                                for id in shown {
                                    if let Some((index, _)) = locate_in(&data, &starts, &mine, &changed, &id, &item) {
                                        send(ChatUpdate::Timeline { id, diffs: vec![TimelineDiff::Set { index, item: TimelineItem::Event(Box::new(event.clone())) }] });
                                    }
                                }
                            }
                            _ => send(ChatUpdate::Error("The made-up server could not react: this message is not in a timeline that is open.".into())),
                        }
                    }
                    // a file of the box (CHAT-528, CHAT-531): a local echo at the end of the open room with its progress, which goes up
                    // in steps; a name with the word `fail` is refused in words, one that is bigger than the made-up server takes
                    // is refused before it goes up (CHAT-524)
                    ChatCommand::SendFile { room, file } => {
                        let id = TimelineId::room(&room);
                        let size = file.bytes.len() as u64;
                        if size > FAKE_UPLOAD_LIMIT {
                            send(ChatUpdate::FileNotSent {
                                room,
                                name: file.name,
                                why: format!("The file is {}, and the server takes {} at most.", crate::chat::composer::attach::size_words(size), crate::chat::composer::attach::size_words(FAKE_UPLOAD_LIMIT)),
                            });
                        } else if !data.rooms.iter().any(|r| r.id == room) || !starts.contains_key(&id) {
                            send(ChatUpdate::FileNotSent { room, name: file.name, why: "This room is not open.".into() });
                        } else {
                            txns += 1;
                            let ts = t::now();
                            let flavor = if file.name.to_lowercase().contains("fail") { Flavor::Fails } else { Flavor::Normal };
                            let kind = if file.mime.starts_with("image/") { MsgKind::Image } else { MsgKind::File };
                            let attachment = Attachment { name: file.name.clone(), mime: file.mime.clone(), size, source: MediaKey(format!("mxc://send-queue.localhost/{txns}")), thumbnail: None, width: 0, height: 0 };
                            let event = EventItem {
                                event_id: format!("txn-{txns}"),
                                room_id: room.clone(),
                                sender: who(ADA),
                                ts,
                                own: true,
                                content: Content::Message(Message { kind, body: file.name.clone(), formatted: None, edited: false, attachment: Some(attachment) }),
                                reactions: vec![],
                                in_reply_to: None,
                                thread_root: None,
                                thread: None,
                                shield: Shield::Sound,
                                send: Some(SendState::Uploading { percent: 0 }),
                                change: None,
                            };
                            let today = t::utc_to_local(ts).0;
                            let mut items = vec![];
                            if last_day.insert(id.clone(), today) != Some(today) {
                                items.push(TimelineItem::DayDivider(ts));
                            }
                            let count = counts.entry(id.clone()).or_default();
                            let index = *count + items.len();
                            items.push(TimelineItem::Event(Box::new(event.clone())));
                            *count += items.len();
                            send(ChatUpdate::Timeline { id: id.clone(), diffs: vec![TimelineDiff::Append(items)] });
                            send(ChatUpdate::FileQueued { room, name: file.name });
                            echoes.push(Echo { id, event, index, flavor, retried: false, progress: Some(0), due: Some(Instant::now() + delay.saturating_mul(2)), done: false });
                        }
                    }
                    ChatCommand::UploadLimit => send(ChatUpdate::UploadLimit(Some(FAKE_UPLOAD_LIMIT))),
                    // a failed message is tried again: it says "Sending…" and then is sent, unless a device is still not trusted
                    ChatCommand::Retry { room, item } => {
                        let id = TimelineId::room(&room);
                        if let Some(e) = echoes.iter_mut().find(|e| e.id == id && e.event.event_id == item && e.due.is_none()) {
                            e.retried = true;
                            e.due = Some(Instant::now() + delay.saturating_mul(4));
                            let sending = TimelineItem::Event(Box::new(EventItem { send: Some(SendState::Sending), ..e.event.clone() }));
                            send(ChatUpdate::Timeline { id, diffs: vec![TimelineDiff::Set { index: e.index, item: sending }] });
                        }
                    }
                    // a message that has not been sent is taken back
                    ChatCommand::Cancel { room, item } => {
                        let id = TimelineId::room(&room);
                        if let Some(at) = echoes.iter().position(|e| e.id == id && e.event.event_id == item) {
                            let gone = echoes.remove(at);
                            echoes.iter_mut().filter(|e| e.id == id && e.index > gone.index).for_each(|e| e.index -= 1);
                            mine.iter_mut().filter(|o| o.id == id && o.index > gone.index).for_each(|o| o.index -= 1);
                            if let Some(c) = counts.get_mut(&id) {
                                *c = c.saturating_sub(1);
                            }
                            send(ChatUpdate::Timeline { id, diffs: vec![TimelineDiff::Remove { index: gone.index }] });
                        }
                    }
                    // an edit of an own message (CHAT-533): the text is replaced and marked as edited; a text with the word `fail`
                    // is refused, and goes back to the box
                    // (`timeline` is the box's: a thread's panel edits its own replies, and a refusal goes back to its box, #871)
                    ChatCommand::Edit { timeline, item, message: Outgoing { body, html } } => match locate_in(&data, &starts, &mine, &changed, &timeline, &item) {
                        Some((_, mut event)) if event.own && matches!(&event.content, Content::Message(m) if m.kind == MsgKind::Text) && !body.to_lowercase().contains("fail") => {
                            let before = event.clone();
                            // the word `wedge`: the call takes the edit, and the send queue gives up on it later (#863)
                            if body.to_lowercase().contains("wedge") {
                                event.change = Some(Change { kind: ChangeKind::Edit, state: SendState::Failed { why: WEDGED.into(), identities: Vec::new() } });
                                wedged.insert(item.clone(), before);
                            }
                            if let Content::Message(m) = &mut event.content {
                                (m.body, m.formatted, m.edited) = (body, html, true);
                            }
                            match mine.iter_mut().find(|o| o.event.event_id == item) {
                                Some(o) => o.event = event.clone(),
                                None => drop(changed.insert(item.clone(), event.clone())),
                            }
                            // every open timeline of the room that shows the message
                            let shown: Vec<TimelineId> = counts.keys().filter(|i| i.room == timeline.room).cloned().collect();
                            for id in shown {
                                if let Some((index, _)) = locate_in(&data, &starts, &mine, &changed, &id, &item) {
                                    send(ChatUpdate::Timeline { id, diffs: vec![TimelineDiff::Set { index, item: TimelineItem::Event(Box::new(event.clone())) }] });
                                }
                            }
                            send(ChatUpdate::Queued { room: timeline.room });
                        }
                        Some((_, event)) if event.own && matches!(&event.content, Content::Message(_)) => {
                            send(ChatUpdate::EditNotSent { timeline, item, message: Outgoing { body, html }, why: "The made-up server refused this edit because its text has the word fail.".into() });
                        }
                        _ => send(ChatUpdate::EditNotSent { timeline, item, message: Outgoing { body, html }, why: "This message cannot be edited.".into() }),
                    },
                    // the deletion of an own message (CHAT-534): the message becomes "deleted"; a reason with the word `refuse` is
                    // refused, and the message stays
                    ChatCommand::Delete { room, item, reason } => match locate(&data, &starts, &mine, &changed, &room, &item) {
                        Some((id, index, mut event)) if event.own && matches!(event.content, Content::Message(_)) && !reason.as_deref().is_some_and(|r| r.to_lowercase().contains("refuse")) => {
                            // a reason with the word `wedge`: the call takes the deletion, and the send queue gives up on it later (#863)
                            if reason.as_deref().is_some_and(|r| r.to_lowercase().contains("wedge")) {
                                wedged.insert(item.clone(), event.clone());
                                event.change = Some(Change { kind: ChangeKind::Delete, state: SendState::Failed { why: WEDGED.into(), identities: Vec::new() } });
                            }
                            (event.content, event.reactions) = (Content::Redacted, vec![]);
                            send(ChatUpdate::Timeline { id, diffs: vec![TimelineDiff::Set { index, item: TimelineItem::Event(Box::new(event.clone())) }] });
                            match mine.iter_mut().find(|o| o.event.event_id == item) {
                                Some(o) => o.event = event,
                                None => drop(changed.insert(item, event)),
                            }
                        }
                        Some(_) => send(ChatUpdate::DeleteFailed { room, item, why: "The made-up server refused the deletion: you may not delete this message.".into() }),
                        None => send(ChatUpdate::DeleteFailed { room, item, why: "This message is not in a timeline that is open.".into() }),
                    },
                    // the edit or the deletion that the send queue gave up on is tried again: this time it goes through (#863)
                    ChatCommand::RetryChange { timeline, item, .. } => {
                        if wedged.remove(&item).is_some() {
                            if let Some((_, mut event)) = locate_in(&data, &starts, &mine, &changed, &timeline, &item) {
                                event.change = None;
                                let open: Vec<TimelineId> = counts.keys().cloned().collect();
                                for u in restate(&data, &starts, &mut mine, &mut changed, &open, &timeline.room, event) {
                                    send(u);
                                }
                            }
                        }
                    }
                    // the edit or the deletion that the send queue gave up on is dropped: the message is as it was before (#863)
                    ChatCommand::DiscardChange { timeline, item, .. } => {
                        if let Some(before) = wedged.remove(&item) {
                            for u in restate(&data, &starts, &mut mine, &mut changed, &counts.keys().cloned().collect::<Vec<_>>(), &timeline.room, before) {
                                send(u);
                            }
                        }
                    }
                    // the made-up server has no one to tell that the person types or has read, and it holds nothing back (CHAT-583)
                    ChatCommand::Typing { .. } | ChatCommand::MarkRead { .. } | ChatCommand::Held { .. } => {}
                    ChatCommand::ResolveIdentity { .. } => resolved_identity = true,
                    // the made-up source has no add-on and no store: it never knows (the path of a message in doubt follows at once)
                    ChatCommand::StoredIds { ask, .. } => send(ChatUpdate::StoredIds { ask, answer: super::StoredAnswer::Never }),
                    // the made-up server has no edits and no keys that come later: nothing to report
                    ChatCommand::ArchiveRefresh { room, .. } | ChatCommand::ArchiveCatchUp { room, .. } => send(ChatUpdate::ArchiveEvents { room, events: vec![], failed: vec![] }),
                }
            }
        });
        FakeSource { commands, updates }
    }
}

/// The recovery key of the made-up account (the demo accepts this one, with or without the spaces).
pub const DEMO_RECOVERY_KEY: &str = "EsDm 0Ke9 Y123 4567 89ab cdef";

fn demo_devices(verified: bool) -> Vec<DeviceRow> {
    vec![
        DeviceRow { id: "ADADEMO1".into(), name: "Shale on this computer".into(), verified, this: true },
        DeviceRow { id: "ADAPHONE".into(), name: "Phone".into(), verified: true, this: false },
        DeviceRow { id: "ADAOLD".into(), name: "Old tablet".into(), verified: false, this: false },
    ]
}

/// The seven pictures the made-up phone shows.
fn demo_emoji() -> Vec<Emoji> {
    [("🐶", "Dog"), ("🔑", "Key"), ("🌹", "Rose"), ("🎸", "Guitar"), ("🍄", "Mushroom"), ("📌", "Pin"), ("🔒", "Lock")].iter().map(|(s, n)| Emoji { symbol: (*s).into(), name: (*n).into() }).collect()
}

/// What the made-up source answers to a command of trust, and what it makes of the account (CHAT-300).
fn trust_answer(cmd: TrustCmd, account: &mut AccountInfo) -> Vec<ChatUpdate> {
    let phone = "Phone (ADAPHONE)".to_string();
    let verify = |v: Verify| ChatUpdate::Trust(TrustUpdate::Verify(v));
    match cmd {
        TrustCmd::ListDevices => vec![ChatUpdate::Trust(TrustUpdate::Devices(demo_devices(account.trust == TrustState::Verified)))],
        TrustCmd::Request { .. } => vec![verify(Verify::Waiting { device: phone.clone() }), verify(Verify::Emoji { device: phone, emoji: demo_emoji() })],
        TrustCmd::Accept => vec![verify(Verify::Emoji { device: phone, emoji: demo_emoji() })],
        TrustCmd::Confirm => {
            account.trust = TrustState::Verified;
            account.backup = BackupStatus::On;
            vec![verify(Verify::Confirmed), verify(Verify::Done), ChatUpdate::Account(account.clone()), ChatUpdate::Trust(TrustUpdate::Devices(demo_devices(true)))]
        }
        TrustCmd::Mismatch => vec![verify(Verify::Cancelled { reason: "the pictures did not match, so nothing was verified. If you did not start this yourself, someone may be trying to get at your keys.".into() })],
        TrustCmd::Cancel => vec![verify(Verify::Cancelled { reason: "it was cancelled".into() })],
        TrustCmd::Recover(secret) => {
            let squeeze = |s: &str| s.split_whitespace().collect::<String>();
            if squeeze(secret.expose()) == squeeze(DEMO_RECOVERY_KEY) {
                account.trust = TrustState::Verified;
                account.backup = BackupStatus::Busy;
                let getting_ready = ChatUpdate::Account(account.clone());
                account.backup = BackupStatus::Restoring;
                let restoring = ChatUpdate::Account(account.clone());
                account.backup = BackupStatus::On;
                vec![
                    ChatUpdate::Trust(TrustUpdate::Recover(Recover::Working)),
                    getting_ready,
                    ChatUpdate::Trust(TrustUpdate::Recover(Recover::Restoring { done: 1, total: 2 })),
                    restoring,
                    ChatUpdate::Trust(TrustUpdate::Recover(Recover::Done)),
                    ChatUpdate::Account(account.clone()),
                    // the keys of the backup came down: the archive reads what it could not before (CHAT-439)
                    ChatUpdate::KeysArrived { rooms: vec![DEV.into()] },
                ]
            } else {
                vec![ChatUpdate::Trust(TrustUpdate::Recover(Recover::Failed("This is not the recovery key or passphrase of this account. Nothing was changed.".into())))]
            }
        }
    }
}

impl ChatSource for FakeSource {
    fn command(&mut self, cmd: ChatCommand) {
        let _ = self.commands.send(cmd);
    }
    fn poll(&mut self) -> Vec<ChatUpdate> {
        self.updates.try_iter().collect()
    }
}

/// A made-up client for the settings' sign-in (CHAT-151): it answers the commands of Settings → Add-ons → Matrix the way the real
/// one does, without a server or a thread, so that the settings can be shown and tried without an account
/// (`--view chat-settings`) and every kind of answer is built by code that always compiles. At `Restore` it brings back
/// three accounts: one that is fine, one whose saved sign-in cannot be restored and one whose session the server ended.
/// A sign-in with the older single sign-on succeeds at once (as if the person had approved in the browser); a sign-in
/// with the account service waits for the browser until it is cancelled. Its sources are the made-up one of the demo account.
pub struct DemoBackend {
    wake: Waker,
    state: std::sync::Mutex<DemoClient>,
}

#[derive(Default)]
struct DemoClient {
    events: std::collections::VecDeque<backend::AccountEvent>,
    accounts: Vec<backend::AccountRow>,
    waiting: bool,
}

fn demo_row(user: &str) -> backend::AccountRow {
    let name = user.trim_start_matches('@').split(':').next().unwrap_or_default().to_string();
    backend::AccountRow { id: format!("matrix:{user}"), user_id: user.to_string(), device_id: format!("{}DEMO", name.to_uppercase()), homeserver: "https://demo.test".into(), oauth: true }
}

/// Take an account off the list: signed out (the device ended on the server) or only forgotten here.
fn end(s: &mut DemoClient, account: &str, signed_out: bool) {
    use backend::AccountEvent;
    match s.accounts.iter().position(|a| a.id == account) {
        Some(i) => {
            let row = s.accounts.remove(i);
            s.events.push_back(if signed_out { AccountEvent::SignedOut(row) } else { AccountEvent::Forgotten(row) });
        }
        None => s.events.push_back(AccountEvent::Failed { command: if signed_out { backend::AccountCommand::SignOut } else { backend::AccountCommand::ForgetLocally }, message: "There is no such account on this computer.".into() }),
    }
}

impl DemoBackend {
    pub fn new(wake: Waker) -> DemoBackend {
        DemoBackend { wake, state: Default::default() }
    }
}

impl backend::RealBackend for DemoBackend {
    fn account(&self, cmd: backend::AccountCmd) {
        use backend::{AccountCmd, AccountEvent, SignInStep};
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let failed = |command: backend::AccountCommand, message: &str| AccountEvent::Failed { command, message: message.into() };
        match cmd {
            AccountCmd::Restore => {
                let (ada, ben, cara) = (demo_row("@ada:demo.test"), demo_row("@ben:demo.test"), demo_row("@cara:demo.test"));
                s.events.extend([
                    AccountEvent::SignedIn { account: ada.clone(), restored: true },
                    AccountEvent::RestoreFailed { account: ben.clone(), message: "The saved session could not be restored: its keyring entry is gone.".into() },
                    AccountEvent::SignedIn { account: cara.clone(), restored: true },
                    AccountEvent::SessionEnded { account: cara.id.clone(), message: "The server ended this sign-in (it was signed out from another place, or the server forgot it). Sign in again.".into() },
                    AccountEvent::Accounts(vec![ada.clone(), ben.clone(), cara.clone()]),
                ]);
                s.accounts = vec![ada, ben, cara];
            }
            AccountCmd::SignIn { target, legacy } => {
                let target = target.trim().to_string();
                if target.is_empty() {
                    s.events.push_back(failed(backend::AccountCommand::SignIn, "Type a user ID or a server."));
                } else if s.waiting {
                    s.events.push_back(failed(backend::AccountCommand::SignIn, "A sign-in is already waiting for the browser. Finish or cancel it first."));
                } else {
                    s.events.push_back(AccountEvent::Progress(SignInStep::Discovering));
                    let url = "https://auth.demo.test/authorize?client_id=demo&response_type=code".to_string();
                    if legacy {
                        let user = if target.starts_with('@') { target.clone() } else { format!("@you:{target}") };
                        let row = backend::AccountRow { oauth: false, ..demo_row(&user) };
                        s.events.extend([AccountEvent::Progress(SignInStep::WaitingForBrowser { url }), AccountEvent::Progress(SignInStep::Finishing), AccountEvent::SignedIn { account: row.clone(), restored: false }]);
                        s.accounts.push(row);
                    } else {
                        s.events.extend([AccountEvent::Progress(SignInStep::ClientRegistered), AccountEvent::Progress(SignInStep::WaitingForBrowser { url })]);
                        s.waiting = true;
                    }
                }
            }
            AccountCmd::CancelSignIn => {
                if std::mem::take(&mut s.waiting) {
                    s.events.push_back(failed(backend::AccountCommand::SignIn, "The sign-in was cancelled."));
                }
            }
            AccountCmd::SignOut { account } => end(&mut s, &account, true),
            AccountCmd::ForgetLocally { account } => end(&mut s, &account, false),
            // the made-up client has no store: nothing was cached, nothing is given back
            AccountCmd::ClearMediaCache { account } => s.events.push_back(AccountEvent::MediaCacheCleared { account, result: Ok(0) }),
            // the made-up client has no strategy and no receipts
            AccountCmd::Policy(_) => {}
        }
        drop(s);
        (self.wake)();
    }

    fn poll_accounts(&self) -> Vec<backend::AccountEvent> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).events.drain(..).collect()
    }

    fn connect(&self, _entry: &ChatAccountEntry) -> Box<dyn ChatSource> {
        Box::new(FakeSource::new(FakeData::demo(t::now()), self.wake.clone(), Duration::ZERO))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    const BASE: i64 = 1_800_000_000;

    fn source(delay: Duration) -> FakeSource {
        FakeSource::new(FakeData::demo(BASE), Arc::new(|| {}), delay)
    }

    fn collect(s: &mut FakeSource, until: impl Fn(&[ChatUpdate]) -> bool) -> Vec<ChatUpdate> {
        let end = Instant::now() + Duration::from_secs(10);
        let mut got = vec![];
        while !until(&got) && Instant::now() < end {
            got.extend(s.poll());
            std::thread::sleep(Duration::from_millis(5));
        }
        got
    }

    /// Apply what arrived to a timeline.
    fn apply(tl: &mut timeline::TimelineState, got: Vec<ChatUpdate>) {
        for u in got {
            if let ChatUpdate::Timeline { diffs, .. } = u {
                tl.apply(diffs);
            }
        }
    }

    /// An open made-up room with its first page loaded.
    fn open_dev() -> (FakeSource, timeline::TimelineState) {
        let mut s = source(Duration::ZERO);
        s.command(ChatCommand::OpenRoom { room: DEV.into() });
        let mut tl = timeline::TimelineState::default();
        // (the room's live updates come after its first page, the last of them is the sync's note about an edit)
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Pagination { .. })) && g.iter().any(|u| matches!(u, ChatUpdate::ArchiveTouched { .. }))));
        (s, tl)
    }

    fn send(s: &mut FakeSource, text: &str) {
        s.command(ChatCommand::Send { room: DEV.into(), message: Outgoing { body: text.into(), html: None } });
    }

    /// The own messages of the timeline that are not on the server yet.
    fn echoes_of(tl: &timeline::TimelineState) -> Vec<(String, Option<SendState>)> {
        tl.events().filter(|e| e.send.is_some()).map(|e| (e.event_id.clone(), e.send.clone())).collect()
    }

    // spec: CHAT-531, CHAT-501
    #[test]
    fn chat_531_the_made_up_source_echoes_a_message_and_refuses_one_with_the_word_fail() {
        let (mut s, mut tl) = open_dev();
        let before = tl.events().count();
        // a message echoes at the end of the open room, as the person's own, with its HTML
        let html = "<p>hello <strong>x</strong></p>";
        s.command(ChatCommand::Send { room: DEV.into(), message: Outgoing { body: "hello **x**".into(), html: Some(html.into()) } });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { diffs, .. } if diffs.iter().any(|d| matches!(d, TimelineDiff::Set { .. }))))));
        assert_eq!(tl.events().count(), before + 1);
        let last = tl.events().last().unwrap();
        assert!(last.own && last.sender.user_id == ADA && last.event_id == "$sent-1:demo.test" && last.room_id == DEV && last.send.is_none(), "{last:?}");
        assert!(matches!(&last.content, Content::Message(m) if m.body == "hello **x**" && m.formatted.as_deref() == Some(html) && m.kind == MsgKind::Text));
        assert!(!matches!(tl.items[tl.items.len() - 2], TimelineItem::DayDivider(_)), "the day of the live messages has its divider already");
        // a text with the word fail fails in words, and stays as a failed echo
        send(&mut s, "this will FAIL");
        apply(&mut tl, collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { .. })).count() >= 2));
        let failed = echoes_of(&tl);
        assert!(matches!(&failed[..], [(_, Some(SendState::Failed { why, identities }))] if why.contains("the word fail") && identities.is_empty()), "{failed:?}");
        // a room that is not there is an error, a room that is not open gets no echo
        s.command(ChatCommand::Send { room: "!nope:demo.test".into(), message: Outgoing { body: "x".into(), html: None } });
        let got = collect(&mut s, |g| !g.is_empty());
        assert!(matches!(&got[..], [ChatUpdate::Error(e)] if e.contains("There is no room")), "{got:?}");
        s.command(ChatCommand::CloseTimeline(TimelineId::room(DEV)));
        send(&mut s, "unseen");
        s.command(ChatCommand::Typing { room: DEV.into(), on: true });
        let got = collect(&mut s, |g| !g.is_empty());
        assert!(matches!(&got[..], [ChatUpdate::NotSent { message, .. }] if message.body == "unseen"), "the message goes back, nothing is echoed: {got:?}");
    }

    // spec: CHAT-531, CHAT-528
    #[test]
    fn chat_531_the_made_up_source_echoes_fails_and_uploads() {
        let (mut s, mut tl) = open_dev();
        let file = |name: &str, bytes: usize| FileOut { name: name.into(), mime: "text/plain".into(), bytes: Arc::new(vec![b'x'; bytes]) };
        // the made-up server's limit is the one the dialog shows
        s.command(ChatCommand::UploadLimit);
        assert!(collect(&mut s, |g| !g.is_empty()).iter().any(|u| matches!(u, ChatUpdate::UploadLimit(Some(l)) if *l == FAKE_UPLOAD_LIMIT)));
        // a file echoes at the end of the room with its progress in steps, and is then the server's
        s.command(ChatCommand::SendFile { room: DEV.into(), file: file("notes.txt", 10) });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { diffs, .. } if diffs.iter().any(|d| matches!(d, TimelineDiff::Set { item: TimelineItem::Event(e), .. } if e.send.is_none())))));
        assert!(got.iter().any(|u| matches!(u, ChatUpdate::FileQueued { name, .. } if name == "notes.txt")), "{got:?}");
        let states: Vec<Option<SendState>> = got
            .iter()
            .filter_map(|u| if let ChatUpdate::Timeline { diffs, .. } = u { Some(diffs) } else { None })
            .flatten()
            .filter_map(|d| match d {
                TimelineDiff::Append(items) => items.iter().find_map(|i| if let TimelineItem::Event(e) = i { Some(e.send.clone()) } else { None }),
                TimelineDiff::Set { item: TimelineItem::Event(e), .. } => Some(e.send.clone()),
                _ => None,
            })
            .collect();
        let percents: Vec<u8> = states.iter().filter_map(|s| if let Some(SendState::Uploading { percent }) = s { Some(*percent) } else { None }).collect();
        assert_eq!(percents, [0, 25, 50, 75, 100], "{states:?}");
        assert_eq!(states.last(), Some(&None), "and the server has it");
        apply(&mut tl, got);
        let sent = tl.events().last().unwrap();
        assert!(
            sent.own && sent.send.is_none() && matches!(&sent.content, Content::Message(m) if m.kind == MsgKind::File && m.attachment.as_ref().is_some_and(|a| a.name == "notes.txt" && a.size == 10 && a.mime == "text/plain")),
            "{sent:?}"
        );
        // a name with the word fail is refused in words, after it went up
        s.command(ChatCommand::SendFile { room: DEV.into(), file: file("this will fail.txt", 5) });
        apply(
            &mut tl,
            collect(&mut s, |g| {
                g.iter().any(|u| matches!(u, ChatUpdate::Timeline { diffs, .. } if diffs.iter().any(|d| matches!(d, TimelineDiff::Set { item: TimelineItem::Event(e), .. } if matches!(e.send, Some(SendState::Failed { .. }))))))
            }),
        );
        let failed = echoes_of(&tl);
        assert!(matches!(&failed[..], [(_, Some(SendState::Failed { why, .. }))] if why.contains("its name has the word fail")), "{failed:?}");
        // a file that is larger than the server takes is refused before it is echoed, naming both sizes
        s.command(ChatCommand::SendFile { room: DEV.into(), file: file("big.bin", FAKE_UPLOAD_LIMIT as usize * 2) });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::FileNotSent { .. })));
        assert!(got.iter().any(|u| matches!(u, ChatUpdate::FileNotSent { why, .. } if why == "The file is 100.0 MB, and the server takes 50.0 MB at most.")), "{got:?}");
        assert!(!got.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. })), "nothing is echoed");
        // a room that is not open takes none
        s.command(ChatCommand::CloseTimeline(TimelineId::room(DEV)));
        s.command(ChatCommand::SendFile { room: DEV.into(), file: file("late.txt", 1) });
        let got = collect(&mut s, |g| !g.is_empty());
        assert!(matches!(&got[..], [ChatUpdate::FileNotSent { why, .. }] if why == "This room is not open."), "{got:?}");
    }

    // spec: CHAT-533, CHAT-534
    #[test]
    fn chat_533_the_made_up_source_edits_deletes_and_refuses_own_messages_only() {
        let (mut s, mut tl) = open_dev();
        let own = |tl: &timeline::TimelineState, body: &str| tl.events().find(|e| e.own && matches!(&e.content, Content::Message(m) if m.body == body)).cloned().expect("the own message");
        let lunch = own(&tl, "Back from lunch.");
        // an edit of a message of the made-up data: the text is replaced and marked, one Queued says it is taken
        s.command(ChatCommand::Edit { timeline: TimelineId::room(DEV), item: lunch.event_id.clone(), message: Outgoing { body: "Back **now**.".into(), html: Some("<p>Back <strong>now</strong>.</p>".into()) } });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Queued { .. })));
        assert!(got.iter().any(|u| matches!(u, ChatUpdate::Queued { room } if room == DEV)), "{got:?}");
        apply(&mut tl, got);
        let edited = tl.events().find(|e| e.event_id == lunch.event_id).unwrap();
        assert!(matches!(&edited.content, Content::Message(m) if m.body == "Back **now**." && m.edited && m.formatted.as_deref() == Some("<p>Back <strong>now</strong>.</p>")), "{edited:?}");
        // a text with the word `fail` is refused and goes back; so is somebody else's message
        s.command(ChatCommand::Edit { timeline: TimelineId::room(DEV), item: lunch.event_id.clone(), message: Outgoing { body: "fail please".into(), html: None } });
        let ben = tl.events().find(|e| !e.own && matches!(e.content, Content::Message(_))).unwrap().event_id.clone();
        s.command(ChatCommand::Edit { timeline: TimelineId::room(DEV), item: ben.clone(), message: Outgoing { body: "mine now".into(), html: None } });
        let got = collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::EditNotSent { .. })).count() == 2);
        let whys: Vec<&String> = got.iter().filter_map(|u| if let ChatUpdate::EditNotSent { why, .. } = u { Some(why) } else { None }).collect();
        assert!(whys[0].contains("the word fail") && whys[1] == "This message cannot be edited.", "{whys:?}");
        // a message sent from the box can be edited and deleted too, once the made-up server has it
        send(&mut s, "sent from the box");
        apply(&mut tl, collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { .. })).count() >= 2));
        let sent = own(&tl, "sent from the box");
        assert!(sent.event_id.starts_with("$sent-"));
        s.command(ChatCommand::Edit { timeline: TimelineId::room(DEV), item: sent.event_id.clone(), message: Outgoing { body: "sent, then edited".into(), html: None } });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        assert!(matches!(&own(&tl, "sent, then edited").content, Content::Message(m) if m.edited));
        // a deletion turns the message into "deleted"; a reason with `refuse` is refused and the message stays; somebody else's is refused
        s.command(ChatCommand::Delete { room: DEV.into(), item: sent.event_id.clone(), reason: Some("please refuse".into()) });
        s.command(ChatCommand::Delete { room: DEV.into(), item: ben, reason: None });
        let got = collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::DeleteFailed { .. })).count() == 2);
        assert!(got.iter().all(|u| matches!(u, ChatUpdate::DeleteFailed { why, .. } if why.contains("refused the deletion"))), "{got:?}");
        s.command(ChatCommand::Delete { room: DEV.into(), item: lunch.event_id.clone(), reason: Some("typo".into()) });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        assert!(tl.events().any(|e| e.event_id == lunch.event_id && e.content == Content::Redacted), "the message is deleted");
        assert!(tl.events().any(|e| e.event_id == sent.event_id && matches!(e.content, Content::Message(_))), "the refused deletion left the message");
    }

    // spec: CHAT-533, CHAT-534
    #[test]
    fn chat_533_the_made_up_source_gives_up_on_a_queued_edit_and_a_queued_deletion_and_retry_and_discard_answer() {
        let (mut s, mut tl) = open_dev();
        let room = TimelineId::room(DEV);
        let own = |tl: &timeline::TimelineState, id: &str| tl.events().find(|e| e.event_id == id).cloned().expect("the message");
        let lunch = tl.events().find(|e| e.own && matches!(&e.content, Content::Message(m) if m.body == "Back from lunch.")).cloned().expect("the own message");
        let body = |e: &EventItem| if let Content::Message(m) = &e.content { m.body.clone() } else { String::new() };
        // an edit with the word `wedge` is taken by the call, shows its new text, and the queue gives up on it: the item says so
        s.command(ChatCommand::Edit { timeline: room.clone(), item: lunch.event_id.clone(), message: Outgoing { body: "Back wedge.".into(), html: None } });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        let stuck = own(&tl, &lunch.event_id);
        assert_eq!(body(&stuck), "Back wedge.");
        assert!(matches!(&stuck.change, Some(Change { kind: ChangeKind::Edit, state: SendState::Failed { why, .. } }) if why.contains("gave up")), "{stuck:?}");
        // Discard: the earlier text is back and nothing is pending
        s.command(ChatCommand::DiscardChange { timeline: room.clone(), item: lunch.event_id.clone(), kind: ChangeKind::Edit });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        let back = own(&tl, &lunch.event_id);
        assert_eq!((body(&back).as_str(), back.change.is_none()), ("Back from lunch.", true), "{back:?}");
        // the same edit again, then Retry: it goes through, the new text stays and nothing is pending
        s.command(ChatCommand::Edit { timeline: room.clone(), item: lunch.event_id.clone(), message: Outgoing { body: "Back wedge.".into(), html: None } });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        s.command(ChatCommand::RetryChange { timeline: room.clone(), item: lunch.event_id.clone(), kind: ChangeKind::Edit });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        let sent = own(&tl, &lunch.event_id);
        assert!(body(&sent) == "Back wedge." && sent.change.is_none() && matches!(&sent.content, Content::Message(m) if m.edited), "{sent:?}");
        // a deletion with the word `wedge` in its reason: the message shows as deleted, the queue gave up on it; Discard keeps the message
        s.command(ChatCommand::Delete { room: DEV.into(), item: lunch.event_id.clone(), reason: Some("wedge".into()) });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        let stuck = own(&tl, &lunch.event_id);
        assert!(stuck.content == Content::Redacted && matches!(&stuck.change, Some(Change { kind: ChangeKind::Delete, state: SendState::Failed { .. } })), "{stuck:?}");
        s.command(ChatCommand::DiscardChange { timeline: room.clone(), item: lunch.event_id.clone(), kind: ChangeKind::Delete });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        let kept = own(&tl, &lunch.event_id);
        assert!(body(&kept) == "Back wedge." && kept.change.is_none(), "{kept:?}");
        // and once more, with Retry: the message is deleted for good, with nothing pending
        s.command(ChatCommand::Delete { room: DEV.into(), item: lunch.event_id.clone(), reason: Some("wedge".into()) });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        s.command(ChatCommand::RetryChange { timeline: room, item: lunch.event_id.clone(), kind: ChangeKind::Delete });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        let gone = own(&tl, &lunch.event_id);
        assert!(gone.content == Content::Redacted && gone.change.is_none(), "{gone:?}");
    }

    /// Apply what arrived for one timeline.
    fn apply_to(tl: &mut timeline::TimelineState, id: &TimelineId, got: &[ChatUpdate]) {
        for u in got {
            if let ChatUpdate::Timeline { id: of, diffs } = u {
                if of == id {
                    tl.apply(diffs.clone());
                }
            }
        }
    }

    // spec: CHAT-535, CHAT-536, CHAT-537
    #[test]
    fn chat_535_the_made_up_source_answers_a_reply_a_thread_reply_and_a_reaction() {
        let (mut s, mut tl) = open_dev();
        let room = TimelineId::room(DEV);
        let ben = tl.events().find(|e| !e.own && e.thread.is_none() && matches!(&e.content, Content::Message(m) if m.body.starts_with("Release plan"))).cloned().expect("a message of Ben");
        // a reply is an echo at the end with the quote of what it answers, and then the made-up server has it
        s.command(ChatCommand::Reply { timeline: room.clone(), to: ben.event_id.clone(), message: Outgoing { body: "yes".into(), html: None } });
        let got = collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { .. })).count() >= 2);
        apply_to(&mut tl, &room, &got);
        let reply = tl.events().last().unwrap();
        assert!(reply.own && reply.send.is_none() && reply.thread_root.is_none(), "{reply:?}");
        assert_eq!(reply.in_reply_to, Some(ReplyTo { event_id: ben.event_id.clone(), sender: "Ben Weber".into(), preview: Some("Release plan: see the plan, then run cargo test.".into()) }));
        // a reply to a message the made-up server does not have goes back, with its strip's event
        s.command(ChatCommand::Reply { timeline: room.clone(), to: "$nope:demo.test".into(), message: Outgoing { body: "lost".into(), html: None } });
        let got = collect(&mut s, |g| !g.is_empty());
        assert!(matches!(&got[..], [ChatUpdate::NotSentIn { reply: Some(r), message, .. }] if r == "$nope:demo.test" && message.body == "lost"), "{got:?}");
        // a message of a thread's box is an echo in the thread's timeline, and the root in the room says one more reply
        let counted = tl.events().find(|e| e.event_id == THREAD_ROOT).and_then(|e| e.thread.clone()).expect("the thread's summary").reply_count;
        let thread = TimelineId::thread(DEV, THREAD_ROOT);
        s.command(ChatCommand::OpenThread { room: DEV.into(), root: THREAD_ROOT.into() });
        let mut panel = timeline::TimelineState::default();
        apply_to(&mut panel, &thread, &collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Pagination { .. }))));
        let before = panel.events().count();
        s.command(ChatCommand::SendThread { room: DEV.into(), root: THREAD_ROOT.into(), message: Outgoing { body: "in the thread".into(), html: None } });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { id, .. } if *id == room)) && g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { id, .. } if *id == thread)).count() >= 2);
        apply_to(&mut panel, &thread, &got);
        apply_to(&mut tl, &room, &got);
        assert_eq!(panel.events().count(), before + 1);
        let last = panel.events().last().unwrap();
        assert!(last.own && last.thread_root.as_deref() == Some(THREAD_ROOT) && last.send.is_none() && matches!(&last.content, Content::Message(m) if m.body == "in the thread"), "{last:?}");
        let root = tl.events().find(|e| e.event_id == THREAD_ROOT).unwrap();
        assert_eq!(root.thread.as_ref().map(|t| (t.reply_count, t.latest_sender.as_str(), t.latest_preview.as_str())), Some((counted + 1, "Ada Demo", "in the thread")));
        assert_eq!(tl.events().filter(|e| e.thread_root.is_some()).count(), 0, "a thread reply is not an item of the room's own timeline");
        // a reaction is added, shown in the timeline, and taken back by the same click; a message that is not there is an error
        let key = "🎉".to_string();
        s.command(ChatCommand::React { timeline: room.clone(), item: ben.event_id.clone(), key: key.clone() });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. })));
        apply_to(&mut tl, &room, &got);
        let mine = |tl: &timeline::TimelineState| tl.events().find(|e| e.event_id == ben.event_id).unwrap().reactions.iter().find(|r| r.key == "🎉").cloned();
        assert!(mine(&tl).is_some_and(|r| r.own && r.senders.contains(&"Ada Demo".to_string())), "{:?}", mine(&tl));
        s.command(ChatCommand::React { timeline: room.clone(), item: ben.event_id.clone(), key });
        apply_to(&mut tl, &room, &collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        assert!(mine(&tl).is_none(), "toggled off");
        s.command(ChatCommand::React { timeline: room, item: "$nope:demo.test".into(), key: "👍".into() });
        let got = collect(&mut s, |g| !g.is_empty());
        assert!(matches!(&got[..], [ChatUpdate::Error(e)] if e.contains("not in a timeline that is open")), "{got:?}");
    }

    // spec: CHAT-533, CHAT-536
    #[test]
    fn chat_536_the_made_up_source_edits_an_own_thread_reply_in_the_thread_and_refuses_into_the_threads_box() {
        let (mut s, _tl) = open_dev();
        let thread = TimelineId::thread(DEV, THREAD_ROOT);
        s.command(ChatCommand::OpenThread { room: DEV.into(), root: THREAD_ROOT.into() });
        let mut panel = timeline::TimelineState::default();
        apply_to(&mut panel, &thread, &collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Pagination { .. }))));
        s.command(ChatCommand::SendThread { room: DEV.into(), root: THREAD_ROOT.into(), message: Outgoing { body: "thread reply".into(), html: None } });
        apply_to(&mut panel, &thread, &collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { id, .. } if *id == thread)).count() >= 2));
        let reply = panel.events().last().unwrap().event_id.clone();
        assert!(reply.starts_with("$sent-"), "{reply}");
        // the edit names the thread's timeline: the panel shows the new text, marked as edited
        s.command(ChatCommand::Edit { timeline: thread.clone(), item: reply.clone(), message: Outgoing { body: "thread reply, edited".into(), html: None } });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Queued { .. })));
        apply_to(&mut panel, &thread, &got);
        assert!(panel.events().any(|e| e.event_id == reply && matches!(&e.content, Content::Message(m) if m.body == "thread reply, edited" && m.edited)));
        // a refused edit comes back with the thread's timeline, so that it returns to the thread's box
        s.command(ChatCommand::Edit { timeline: thread.clone(), item: reply, message: Outgoing { body: "fail please".into(), html: None } });
        let got = collect(&mut s, |g| !g.is_empty());
        assert!(matches!(&got[..], [ChatUpdate::EditNotSent { timeline, .. }] if *timeline == thread), "{got:?}");
    }

    // spec: CHAT-510, CHAT-516, CHAT-531
    #[test]
    fn chat_510_the_made_up_source_echoes_fails_and_retries() {
        let (mut s, mut tl) = open_dev();
        // fails: Retry sends it, and the echo becomes the event with its id
        send(&mut s, "fail once");
        apply(&mut tl, collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { .. })).count() >= 2));
        let found = echoes_of(&tl);
        let [(txn, Some(SendState::Failed { .. }))] = &found[..] else { panic!("{found:?}") };
        s.command(ChatCommand::Retry { room: DEV.into(), item: txn.clone() });
        apply(&mut tl, collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { .. })).count() >= 2));
        assert!(echoes_of(&tl).is_empty(), "sent after the retry: {:?}", echoes_of(&tl));
        assert!(tl.events().any(|e| e.event_id.starts_with("$sent-") && matches!(&e.content, Content::Message(m) if m.body == "fail once")));
        // a message that waits for the connection says so, and Cancel takes it out of the timeline
        let count = tl.items.len();
        send(&mut s, "offline please");
        apply(&mut tl, collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { .. })).count() >= 2));
        let found = echoes_of(&tl);
        let [(txn, Some(SendState::Waiting))] = &found[..] else { panic!("{found:?}") };
        s.command(ChatCommand::Cancel { room: DEV.into(), item: txn.clone() });
        apply(&mut tl, collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. }))));
        assert!(echoes_of(&tl).is_empty() && tl.items.len() == count, "cancelled: it is gone ({count} items before)");
        // a device of Ben's that is not trusted stops the send until the person decides (CHAT-516); nothing is sent by itself
        send(&mut s, "to the unverified one");
        apply(&mut tl, collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { .. })).count() >= 2));
        let found = echoes_of(&tl);
        let [(txn, Some(SendState::Failed { identities, .. }))] = &found[..] else { panic!("{found:?}") };
        assert_eq!(identities, &[BEN.to_string()]);
        let txn = txn.clone();
        s.command(ChatCommand::Retry { room: DEV.into(), item: txn.clone() });
        apply(&mut tl, collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { .. })).count() >= 2));
        assert!(matches!(&echoes_of(&tl)[..], [(_, Some(SendState::Failed { .. }))]), "still stopped without a decision");
        s.command(ChatCommand::ResolveIdentity { user: BEN.into(), action: IdentityAction::Withdraw });
        s.command(ChatCommand::Retry { room: DEV.into(), item: txn });
        apply(&mut tl, collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Timeline { .. })).count() >= 2));
        assert!(echoes_of(&tl).is_empty(), "sent once the person decided: {:?}", echoes_of(&tl));
    }

    // spec: CHAT-105
    #[test]
    fn the_demo_data_has_every_kind_of_item_and_is_the_same_every_time() {
        let (a, b) = (FakeData::demo(BASE), FakeData::demo(BASE));
        let mut rooms: Vec<&String> = a.events.keys().collect();
        rooms.sort();
        assert_eq!(rooms.len(), 6);
        for room in rooms {
            assert_eq!(format!("{:?}", a.events[room]), format!("{:?}", b.events[room]), "deterministic: {room}");
        }
        let dev = &a.events[DEV];
        let has = |f: &dyn Fn(&EventItem) -> bool| dev.iter().any(f);
        let msg = |e: &EventItem, k: MsgKind| matches!(&e.content, Content::Message(m) if m.kind == k);
        for k in [MsgKind::Text, MsgKind::Emote, MsgKind::Notice, MsgKind::Image, MsgKind::File] {
            assert!(has(&|e| msg(e, k)), "{k:?}");
        }
        assert!(has(&|e| matches!(&e.content, Content::Message(m) if m.formatted.is_some())), "formatted");
        assert!(has(&|e| matches!(&e.content, Content::Message(m) if m.edited)), "edited");
        assert!(has(&|e| e.content == Content::Redacted), "redacted");
        assert!(has(&|e| matches!(e.content, Content::Undecryptable(_))), "undecryptable");
        assert!(has(&|e| matches!(e.content, Content::State(_))), "state");
        assert!(has(&|e| !e.reactions.is_empty()), "reactions");
        assert!(has(&|e| e.in_reply_to.is_some()), "reply");
        assert!(has(&|e| e.thread.is_some()) && has(&|e| e.thread_root.is_some()), "thread");
        assert!(has(&|e| matches!(&e.content, Content::Message(m) if m.attachment.as_ref().is_some_and(|a| a.size > 100_000_000))), "a large file");
        let reasons: Vec<UtdReason> = a.events["!design:demo.test"].iter().filter_map(|e| if let Content::Undecryptable(r) = e.content { Some(r) } else { None }).collect();
        assert_eq!(reasons.len(), 7, "every reason a message cannot be read has an example (CHAT-310)");
        assert!(a.rooms.iter().any(|r| r.kind == RoomKind::Space) && a.rooms.iter().any(|r| r.kind == RoomKind::Direct));
        assert!(dev.iter().all(|e| e.room_id == DEV && e.event_id.starts_with('$')), "ids on every item");
        assert!(dev.len() > 3 * PAGE, "more history than a page");
    }

    // spec: CHAT-105
    #[test]
    fn the_source_answers_on_its_own_thread_in_pages_and_the_thread_has_its_replies() {
        let mut s = source(Duration::ZERO);
        let first = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
        assert!(matches!(first[0], ChatUpdate::Account(AccountInfo { sync: SyncState::Connecting, .. })));
        let trust: Vec<TrustState> = first.iter().filter_map(|u| if let ChatUpdate::Account(i) = u { Some(i.trust) } else { None }).collect();
        assert_eq!(trust, [TrustState::Unverified, TrustState::NeedsRecoveryKey, TrustState::Verified], "the device gets ready step by step");
        let ChatUpdate::Rooms(d) = first.last().unwrap() else { panic!() };
        assert!(matches!(&d[0], RoomDiff::Reset(r) if r.len() == 8));
        s.command(ChatCommand::OpenRoom { room: DEV.into() });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Pagination { .. })));
        let mut tl = timeline::TimelineState::default();
        for u in got {
            if let ChatUpdate::Timeline { diffs, .. } = u {
                tl.apply(diffs);
            }
        }
        assert_eq!(tl.events().count(), PAGE + 2, "the first page and what arrived live");
        let evs: Vec<&EventItem> = tl.events().collect();
        let (last, before) = (evs[evs.len() - 1], evs[evs.len() - 2]);
        assert!(matches!(&last.content, Content::Message(m) if m.body == "Anyone free for a quick review?") && last.reactions.len() == 1, "the new message got its reaction");
        assert!(matches!(&before.content, Content::State(s) if s.contains("changed the topic")), "the room change is before it");
        assert!(tl.events().all(|e| e.thread_root.is_none()), "no replies of threads in the room");
        assert!(matches!(tl.items[0], TimelineItem::DayDivider(_)));
        // pages until the start: the history ends, nothing twice, one divider per day
        let id = TimelineId::room(DEV);
        loop {
            s.command(ChatCommand::Paginate(id.clone()));
            let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Pagination { .. })));
            let mut done = false;
            for u in got {
                match u {
                    ChatUpdate::Timeline { diffs, .. } => tl.apply(diffs),
                    ChatUpdate::Pagination { state, .. } => done = state == Pagination::Done,
                    _ => {}
                }
            }
            if done {
                break;
            }
        }
        let ids: Vec<&str> = tl.events().map(|e| e.event_id.as_str()).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len(), "no event twice");
        assert!(tl.events().zip(tl.events().skip(1)).all(|(a, b)| a.ts <= b.ts), "in order");
        let dividers: Vec<i64> = tl.items.iter().filter_map(|i| if let TimelineItem::DayDivider(d) = i { Some(t::utc_to_local(*d).0) } else { None }).collect();
        let mut days = dividers.clone();
        days.dedup();
        assert_eq!(days, dividers, "a divider per day, never two for one day");
        // the thread
        s.command(ChatCommand::OpenThread { room: DEV.into(), root: THREAD_ROOT.into() });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Pagination { .. })));
        let ChatUpdate::Timeline { id, diffs } = &got[0] else { panic!() };
        assert_eq!(id, &TimelineId::thread(DEV, THREAD_ROOT));
        let mut th = timeline::TimelineState::default();
        th.apply(diffs.clone());
        assert_eq!(th.events().count(), 4, "the root and its three replies");
        assert_eq!(th.events().next().unwrap().event_id, THREAD_ROOT);
    }

    // spec: CHAT-105
    #[test]
    fn media_arrives_as_bytes_and_a_missing_file_as_an_error() {
        let mut s = source(Duration::ZERO);
        for k in ["mxc://demo.test/graph-thumb", MISSING, "mxc://demo.test/report"] {
            s.command(ChatCommand::FetchMedia(MediaKey(k.into())));
        }
        let got = collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Media { .. })).count() == 3);
        let media: Vec<(&str, &Result<Vec<u8>, String>)> = got.iter().filter_map(|u| if let ChatUpdate::Media { key, result } = u { Some((key.0.as_str(), result)) } else { None }).collect();
        assert!(media[0].1.as_ref().is_ok_and(|b| b.starts_with(b"\x89PNG")));
        assert_eq!(picture("k"), picture("k"));
        assert!(media[1].1.as_ref().is_err_and(|e| e.contains("404")));
        assert!(media[2].1.as_ref().is_ok_and(|b| b.starts_with(b"%PDF")));
    }

    // spec: CHAT-100, CHAT-442
    #[test]
    fn chat_100_the_source_is_asked_only_to_read_and_answers_each_request_without_sending_anything() {
        let mut s = source(Duration::ZERO);
        let id = TimelineId::room(DEV);
        let reads = [
            ChatCommand::OpenRoom { room: DEV.into() },
            ChatCommand::OpenThread { room: DEV.into(), root: THREAD_ROOT.into() },
            ChatCommand::Paginate(id.clone()),
            ChatCommand::FetchMedia(MediaKey("mxc://demo.test/report".into())),
            ChatCommand::ArchiveRefresh { room: DEV.into(), events: vec![] },
            ChatCommand::CloseTimeline(id),
        ];
        // (an exhaustive match: a command that sends something has to be added here and noticed)
        for c in &reads {
            match c {
                ChatCommand::OpenRoom { .. }
                | ChatCommand::OpenThread { .. }
                | ChatCommand::CloseTimeline(_)
                | ChatCommand::Paginate(_)
                | ChatCommand::FetchMedia(_)
                | ChatCommand::ArchiveFile(..)
                | ChatCommand::ArchiveRefresh { .. }
                | ChatCommand::ArchiveCatchUp { .. } => {}
                // the one command that is more than a read: verification and the recovery key (CHAT-300), tested on its own
                ChatCommand::Trust(_) | ChatCommand::SetNotifyMode { .. } | ChatCommand::SetFavourite { .. } => unreachable!("not in the list of reads"),
                // the made-up source takes what the box and the menu of a message ask (CHAT-501, CHAT-531), tested on its own
                ChatCommand::Send { .. }
                | ChatCommand::SendThread { .. }
                | ChatCommand::Reply { .. }
                | ChatCommand::React { .. }
                | ChatCommand::Cancel { .. }
                | ChatCommand::Retry { .. }
                | ChatCommand::RetryChange { .. }
                | ChatCommand::DiscardChange { .. }
                | ChatCommand::SendFile { .. }
                | ChatCommand::UploadLimit
                | ChatCommand::Edit { .. }
                | ChatCommand::Delete { .. }
                | ChatCommand::Typing { .. }
                | ChatCommand::MarkRead { .. }
                | ChatCommand::StoredIds { .. }
                | ChatCommand::Held { .. }
                | ChatCommand::ResolveIdentity { .. } => unreachable!("not in the list of reads"),
            }
            s.command(c.clone());
        }
        let got = collect(&mut s, |g| g.iter().filter(|u| matches!(u, ChatUpdate::Media { .. })).count() == 1);
        assert!(
            got.iter().all(|u| matches!(
                u,
                ChatUpdate::Account(_) | ChatUpdate::Rooms(_) | ChatUpdate::Timeline { .. } | ChatUpdate::Pagination { .. } | ChatUpdate::Media { .. } | ChatUpdate::ArchiveEvents { .. } | ChatUpdate::ArchiveTouched { .. }
            )),
            "{got:?}"
        );
    }

    // spec: CHAT-530
    #[test]
    fn chat_530_the_made_up_source_follows_a_notification_mode_through_the_list_of_rooms_and_fails_for_an_unknown_room() {
        use super::super::notify::NotifyMode;
        let mut s = source(Duration::ZERO);
        let mode_of = |got: &[ChatUpdate]| got.iter().rev().find_map(|u| if let ChatUpdate::Rooms(d) = u { d.iter().find_map(|d| if let RoomDiff::Upsert(r) = d { Some((r.id.clone(), r.notify)) } else { None }) } else { None });
        s.command(ChatCommand::SetNotifyMode { room: DEV.into(), mode: NotifyMode::Mute });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Rooms(d) if matches!(d.first(), Some(RoomDiff::Upsert(_))))));
        assert_eq!(mode_of(&got), Some((DEV.to_string(), NotifyMode::Mute)));
        s.command(ChatCommand::SetNotifyMode { room: "!nope:demo.test".into(), mode: NotifyMode::All });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::NotifyModeFailed { .. })));
        assert!(got.iter().any(|u| matches!(u, ChatUpdate::NotifyModeFailed { room, why } if room == "!nope:demo.test" && why.contains("There is no room"))), "{got:?}");
    }

    // spec: CHAT-542, CHAT-543, CHAT-545
    #[test]
    fn chat_543_the_made_up_source_follows_a_favourite_through_the_list_of_rooms_and_fails_for_an_unknown_room_or_a_space() {
        let mut s = source(Duration::ZERO);
        let first = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
        let listed = first.iter().find_map(|u| if let ChatUpdate::Rooms(d) = u { d.iter().find_map(|d| if let RoomDiff::Reset(r) = d { Some(r.clone()) } else { None }) } else { None }).expect("the list");
        let fav = |id: &str| listed.iter().find(|r| r.id == id).map(|r| r.favourite);
        // CHAT-545: Design and the direct message with unread messages are the favourites
        assert_eq!((fav("!design:demo.test"), fav("!carla:demo.test"), fav(DEV), fav("!ben:demo.test")), (Some(true), Some(true), Some(false), Some(false)));
        let favourite_of = |got: &[ChatUpdate]| got.iter().rev().find_map(|u| if let ChatUpdate::Rooms(d) = u { d.iter().find_map(|d| if let RoomDiff::Upsert(r) = d { Some((r.id.clone(), r.favourite)) } else { None }) } else { None });
        s.command(ChatCommand::SetFavourite { room: DEV.into(), on: true });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Rooms(d) if matches!(d.first(), Some(RoomDiff::Upsert(_))))));
        assert_eq!(favourite_of(&got), Some((DEV.to_string(), true)));
        s.command(ChatCommand::SetFavourite { room: DEV.into(), on: false });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Rooms(d) if matches!(d.first(), Some(RoomDiff::Upsert(_))))));
        assert_eq!(favourite_of(&got), Some((DEV.to_string(), false)));
        for unknown in ["!nope:demo.test", "!shale:demo.test"] {
            s.command(ChatCommand::SetFavourite { room: unknown.into(), on: true });
            let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::FavouriteFailed { .. })));
            assert!(got.iter().any(|u| matches!(u, ChatUpdate::FavouriteFailed { room, why } if room == unknown && why.contains("There is no room"))), "{got:?}");
        }
    }

    // spec: CHAT-300, CHAT-301, CHAT-302, CHAT-305, CHAT-306, CHAT-323
    #[test]
    fn the_made_up_source_verifies_with_seven_pictures_and_unlocks_only_with_its_recovery_key() {
        use super::super::trust::{Recover, TrustCmd, TrustUpdate, Verify};
        let mut s = FakeSource::new(FakeData::demo(BASE).unverified(), Arc::new(|| {}), Duration::ZERO);
        let first = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
        assert!(matches!(first.iter().rev().find_map(|u| if let ChatUpdate::Account(i) = u { Some(i) } else { None }), Some(AccountInfo { trust: TrustState::Unverified, backup: BackupStatus::Unknown, .. })), "the device starts unverified");
        let ask = |s: &mut FakeSource, cmd: TrustCmd, n: usize| -> Vec<ChatUpdate> {
            s.command(ChatCommand::Trust(cmd));
            collect(s, |g| g.len() >= n)
        };
        let devices = ask(&mut s, TrustCmd::ListDevices, 1);
        assert!(matches!(&devices[0], ChatUpdate::Trust(TrustUpdate::Devices(d)) if d.len() == 3 && d[0].this && !d[0].verified && d[1].verified));
        // a mismatch ends it with the warning
        let got = ask(&mut s, TrustCmd::Request { device: None }, 2);
        assert!(matches!(&got[0], ChatUpdate::Trust(TrustUpdate::Verify(Verify::Waiting { .. }))));
        assert!(matches!(&got[1], ChatUpdate::Trust(TrustUpdate::Verify(Verify::Emoji { emoji, .. })) if emoji.len() == 7));
        let got = ask(&mut s, TrustCmd::Mismatch, 1);
        assert!(matches!(&got[0], ChatUpdate::Trust(TrustUpdate::Verify(Verify::Cancelled { reason })) if reason.contains("did not match")));
        // accepting a request of the phone, then cancelling
        let got = ask(&mut s, TrustCmd::Accept, 1);
        assert!(matches!(&got[0], ChatUpdate::Trust(TrustUpdate::Verify(Verify::Emoji { .. }))));
        let got = ask(&mut s, TrustCmd::Cancel, 1);
        assert!(matches!(&got[0], ChatUpdate::Trust(TrustUpdate::Verify(Verify::Cancelled { reason })) if reason == "it was cancelled"));
        // a wrong key changes nothing; the right one (typed with other spacing) verifies and restores
        let got = ask(&mut s, TrustCmd::Recover(super::super::trust::Secret::new("not the key")), 1);
        assert!(matches!(&got[0], ChatUpdate::Trust(TrustUpdate::Recover(Recover::Failed(why))) if why.contains("Nothing was changed")));
        let key = DEMO_RECOVERY_KEY.replace(' ', "  ");
        let got = ask(&mut s, TrustCmd::Recover(super::super::trust::Secret::new(&key)), 6);
        assert!(matches!(&got[0], ChatUpdate::Trust(TrustUpdate::Recover(Recover::Working))));
        assert!(matches!(&got[1], ChatUpdate::Account(AccountInfo { trust: TrustState::Verified, backup: BackupStatus::Busy, .. })));
        assert!(matches!(&got[2], ChatUpdate::Trust(TrustUpdate::Recover(Recover::Restoring { done: 1, total: 2 }))));
        assert!(matches!(&got[3], ChatUpdate::Account(AccountInfo { trust: TrustState::Verified, backup: BackupStatus::Restoring, .. })));
        assert!(matches!(&got[4], ChatUpdate::Trust(TrustUpdate::Recover(Recover::Done))));
        assert!(matches!(&got[5], ChatUpdate::Account(AccountInfo { trust: TrustState::Verified, backup: BackupStatus::On, .. })));
        // on a fresh unverified device the comparison verifies it
        let mut s = FakeSource::new(FakeData::demo(BASE).unverified(), Arc::new(|| {}), Duration::ZERO);
        collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
        let got = ask(&mut s, TrustCmd::Confirm, 4);
        assert!(matches!(&got[0], ChatUpdate::Trust(TrustUpdate::Verify(Verify::Confirmed))) && matches!(&got[1], ChatUpdate::Trust(TrustUpdate::Verify(Verify::Done))));
        assert!(matches!(&got[2], ChatUpdate::Account(AccountInfo { trust: TrustState::Verified, .. })) && matches!(&got[3], ChatUpdate::Trust(TrustUpdate::Devices(d)) if d.iter().all(|d| !d.this || d.verified)));
    }

    // spec: CHAT-303, CHAT-323
    #[test]
    fn the_made_up_phone_can_ask_to_verify_this_device_as_soon_as_the_account_is_up() {
        use super::super::trust::{TrustUpdate, Verify};
        let mut s = FakeSource::new(FakeData::demo(BASE).with_incoming_request(), Arc::new(|| {}), Duration::ZERO);
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Trust(_))));
        assert!(got.iter().any(|u| matches!(u, ChatUpdate::Trust(TrustUpdate::Verify(Verify::Incoming { device })) if device == "Phone (ADAPHONE)")), "{got:?}");
        let mut quiet = FakeSource::new(FakeData::demo(BASE), Arc::new(|| {}), Duration::ZERO);
        let got = collect(&mut quiet, |g| g.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
        assert!(!got.iter().any(|u| matches!(u, ChatUpdate::Trust(_))), "no request unless asked for");
    }

    // spec: CHAT-105
    #[test]
    fn a_room_that_is_not_there_is_an_error_and_the_live_room_gets_its_unread_count() {
        let mut s = source(Duration::ZERO);
        s.command(ChatCommand::OpenRoom { room: "!nope:demo.test".into() });
        s.command(ChatCommand::OpenRoom { room: DEV.into() });
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Rooms(d) if matches!(&d[0], RoomDiff::Upsert(_)))));
        assert!(got.iter().any(|u| matches!(u, ChatUpdate::Error(e) if e.contains("!nope:demo.test"))));
        let up = got
            .iter()
            .find_map(|u| {
                if let ChatUpdate::Rooms(d) = u {
                    if let RoomDiff::Upsert(r) = &d[0] {
                        Some(r.clone())
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!((up.id.as_str(), up.unread, up.last_message.as_str()), (DEV, 4, "Anyone free for a quick review?"));
    }

    // spec: CHAT-101
    #[test]
    fn the_calls_return_at_once_while_the_answer_takes_its_time() {
        let mut s = source(Duration::from_millis(300));
        let start = Instant::now();
        s.command(ChatCommand::OpenRoom { room: DEV.into() });
        // the call and the poll returned with nothing there yet: they did not wait for the answer (no time bound, DEV-130)
        assert!(s.poll().is_empty());
        let got = collect(&mut s, |g| g.iter().any(|u| matches!(u, ChatUpdate::Timeline { .. })));
        assert!(start.elapsed() >= Duration::from_millis(300), "the answer came after the delay");
        assert!(got.iter().any(|u| matches!(u, ChatUpdate::Rooms(_))));
    }

    // spec: CHAT-151
    #[test]
    fn the_demo_client_answers_the_settings_like_the_real_one() {
        use crate::chat::backend::{AccountCmd, AccountEvent, RealBackend, SignInStep};
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let w = woken.clone();
        let client = DemoBackend::new(Arc::new(move || {
            w.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        assert!(client.poll_accounts().is_empty());
        client.account(AccountCmd::Restore);
        let restored = client.poll_accounts();
        assert!(matches!(&restored[0], AccountEvent::SignedIn { restored: true, .. }) && matches!(&restored[1], AccountEvent::RestoreFailed { .. }) && matches!(&restored[3], AccountEvent::SessionEnded { .. }));
        let AccountEvent::Accounts(all) = restored.last().unwrap() else { panic!("the list ends it") };
        assert_eq!(all.iter().map(|a| a.user_id.as_str()).collect::<Vec<_>>(), ["@ada:demo.test", "@ben:demo.test", "@cara:demo.test"]);
        // nothing typed; then the account service waits for the browser until it is cancelled, once
        client.account(AccountCmd::SignIn { target: "  ".into(), legacy: false });
        assert!(matches!(&client.poll_accounts()[..], [AccountEvent::Failed { command, .. }] if *command == backend::AccountCommand::SignIn));
        client.account(AccountCmd::SignIn { target: "@dan:demo.test".into(), legacy: false });
        client.account(AccountCmd::SignIn { target: "@dan:demo.test".into(), legacy: false });
        let steps = client.poll_accounts();
        assert!(
            matches!(&steps[..], [AccountEvent::Progress(SignInStep::Discovering), AccountEvent::Progress(SignInStep::ClientRegistered), AccountEvent::Progress(SignInStep::WaitingForBrowser { .. }), AccountEvent::Failed { message, .. }] if message.contains("already waiting")),
            "{steps:?}"
        );
        client.account(AccountCmd::CancelSignIn);
        client.account(AccountCmd::CancelSignIn);
        assert!(matches!(&client.poll_accounts()[..], [AccountEvent::Failed { message, .. }] if message.contains("cancelled")), "once");
        // the older single sign-on signs in at once, to the server that was typed
        client.account(AccountCmd::SignIn { target: "demo.test".into(), legacy: true });
        let steps = client.poll_accounts();
        let Some(AccountEvent::SignedIn { account, restored: false }) = steps.last() else { panic!("{steps:?}") };
        assert_eq!((account.user_id.as_str(), account.oauth), ("@you:demo.test", false));
        // signing out and forgetting take an account off the list; an unknown one is an error
        let ben = demo_row("@ben:demo.test");
        client.account(AccountCmd::SignOut { account: ben.id.clone() });
        client.account(AccountCmd::ForgetLocally { account: "matrix:@ada:demo.test".into() });
        client.account(AccountCmd::SignOut { account: ben.id.clone() });
        let ended = client.poll_accounts();
        assert!(matches!(&ended[..], [AccountEvent::SignedOut(b), AccountEvent::Forgotten(_), AccountEvent::Failed { command, .. }] if b.id == ben.id && *command == backend::AccountCommand::SignOut), "{ended:?}");
        assert!(woken.load(std::sync::atomic::Ordering::SeqCst) >= 9, "every answer wakes the window");
        // its source is the made-up account's
        let mut src = client.connect(&entry());
        let end = std::time::Instant::now() + Duration::from_secs(10);
        let mut rooms = false;
        while !rooms && std::time::Instant::now() < end {
            rooms = src.poll().iter().any(|u| matches!(u, ChatUpdate::Rooms(_)));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(rooms);
    }
}
