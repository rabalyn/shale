//! The chat tab and the sidebar pane drawn headless: the items of every kind, media, threads,
//! pagination, the states of the account, and that nothing waits for the source.

use super::fake::{self, DEV, THREAD_ROOT};
use super::sidebar_pane::ChatPane;
use super::state::testing::{entry, Script};
use super::state::ChatState;
use super::timeline::text_event;
use super::view::{self, Ask, TabCtx};
use super::*;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::time::{Duration, Instant};

fn collect_fills(shape: &egui::Shape, out: &mut Vec<(Rect, egui::Color32)>) {
    match shape {
        egui::Shape::Rect(r) => out.push((r.rect, r.fill)),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect_fills(s, out)),
        _ => {}
    }
}

fn collect_text(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect_text(s, out)),
        _ => {}
    }
}

/// The chat tab in a tall window, one frame at a time.
struct H {
    ctx: egui::Context,
    t: f64,
    st: ChatState,
    entries: Vec<ChatAccountEntry>,
    chat: Option<ChatRef>,
    text: Vec<String>,
    /// the texts of the last frame and where they are
    painted: Vec<(String, Rect)>,
    /// the filled rectangles the last frame painted
    fills: Vec<(Rect, egui::Color32)>,
    dir: test_dir::TestDir,
    /// the width of the window
    width: f32,
    /// the last text a frame put on the clipboard
    copied: Option<String>,
    /// the account-wide setting for attachments (CHAT-420) the tab is given
    account_attachments: bool,
    /// the notes that the dialog of a file asked to open (CHAT-526)
    opened: Vec<String>,
    /// the vault the box's `[[` list reads (CHAT-540), none open by default
    vault: Option<crate::vault::Vault>,
    /// the acts that the person confirmed in the question before an account ends (CHAT-575)
    ended: Vec<super::state::waiting::Removal>,
    /// the rooms that the person asked to see from the question about held messages (CHAT-583)
    shown: Vec<ChatRef>,
    /// the vault's settings that the notes of the check are taken with (the address books, CHAT-526)
    settings: crate::vault_state::VaultSettings,
    /// how often the window took the notes for a check of a file (CHAT-526)
    snapshots: usize,
    /// a smaller limit of the list of known contacts than the real one (CHAT-526: the list that is cut)
    contact_limit: Option<usize>,
}

impl H {
    fn with(tag: &str, entries: Vec<ChatAccountEntry>, chat: Option<ChatRef>, delay: Duration) -> H {
        let dir = test_dir::TestDir::new(tag);
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        ctx.options_mut(|o| o.max_passes = std::num::NonZeroUsize::new(3).unwrap());
        let mut st = ChatState::new();
        st.set_ctx(&ctx);
        st.demo_delay = delay;
        st.sync_accounts(&entries);
        // (the tests of the box that do not look at the hold send at once: those of CHAT-509 turn it on)
        st.composer.settings.undo_seconds = 0;
        H {
            ctx,
            t: 0.0,
            st,
            entries,
            chat,
            text: vec![],
            painted: vec![],
            fills: vec![],
            dir,
            copied: None,
            width: 1100.0,
            account_attachments: true,
            opened: vec![],
            vault: None,
            ended: vec![],
            shown: vec![],
            settings: Default::default(),
            snapshots: 0,
            contact_limit: None,
        }
    }

    fn demo(tag: &str, room: Option<&str>) -> H {
        let e = fake::entry();
        let chat = room.map(|r| ChatRef { account: e.id.clone(), room: r.into() });
        H::with(tag, vec![e], chat, Duration::ZERO)
    }

    /// A tab on a state with a scripted source (`!a` is its one room, once the list is pushed).
    fn scripted(tag: &str) -> (H, Script) {
        let dir = test_dir::TestDir::new(tag);
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        ctx.options_mut(|o| o.max_passes = std::num::NonZeroUsize::new(3).unwrap());
        let (st, script) = super::state::testing::state_with("ada");
        st.set_ctx(&ctx);
        let e = st.accounts[0].entry.clone();
        let chat = Some(ChatRef { account: e.id.clone(), room: "!a".into() });
        let mut st = st;
        st.composer.settings.undo_seconds = 0;
        (
            H {
                ctx,
                t: 0.0,
                st,
                entries: vec![e],
                chat,
                text: vec![],
                painted: vec![],
                fills: vec![],
                dir,
                copied: None,
                width: 1100.0,
                account_attachments: true,
                opened: vec![],
                vault: None,
                ended: vec![],
                shown: vec![],
                settings: Default::default(),
                snapshots: 0,
                contact_limit: None,
            },
            script,
        )
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<Ask> {
        self.t += 0.05;
        // (what the window does at the start of a frame: its clock, and the messages whose hold is over)
        self.st.clock = self.t;
        self.st.poll();
        self.st.tick_hold();
        // (and the notes of the vault for the check of a file, as the window offers them: only when a check is about to start)
        let (vault, settings, snapshots, limit) = (self.vault.as_ref(), &self.settings, &mut self.snapshots, self.contact_limit);
        self.st.files.offer_contacts(|| {
            *snapshots += 1;
            vault.map(|v| {
                let all = crate::personal_data::KnownSource::of_vault(v, settings);
                match limit {
                    Some(max) => all.with_limit(max),
                    None => all,
                }
            })
        });
        self.st.tick_files();
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(self.width, 4000.0))), time: Some(self.t), events, ..Default::default() };
        let tab = TabCtx { chat: self.chat.clone(), vault: self.vault.as_ref(), account_attachments: self.account_attachments, links: Default::default() };
        let mut asks = vec![];
        let mut out = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| asks = view::show(ui, &mut self.st, &self.entries, &tab));
            super::trust_ui::dialogs(ui.ctx(), &mut self.st);
            super::composer::ui::identity_dialog(ui.ctx(), &mut self.st);
            super::composer::edit::delete_dialog(ui.ctx(), &mut self.st);
            super::composer::ui::quit_dialog(ui.ctx(), &mut self.st);
            self.ended.extend(super::waiting_ui::dialogs(ui.ctx(), &mut self.st));
            self.shown.extend(super::held_ui::dialogs(ui.ctx(), &mut self.st));
            self.opened.extend(super::composer::confirm_ui::dialog(ui.ctx(), &mut self.st));
        });
        out.textures_delta.clear();
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = Some(t.clone());
            }
        }
        self.painted = crate::reader::tests::shapes_text(&out.shapes);
        self.text.clear();
        self.fills.clear();
        for s in &out.shapes {
            collect_text(&s.shape, &mut self.text);
            collect_fills(&s.shape, &mut self.fills);
        }
        asks
    }

    fn has(&self, s: &str) -> bool {
        self.text.iter().any(|t| t == s)
    }

    /// Frames until the box stands still (the panel under the timeline finds its height in a few frames, and a click must
    /// not miss a button while it moves).
    fn settle_box(&mut self) {
        let mut last = None;
        for _ in 0..30 {
            self.frame(vec![]);
            let now = (self.rect("composer-send"), self.rect("composer"));
            if now.0.is_some() && last == Some(now) {
                return;
            }
            last = Some(now);
        }
        panic!("the box never stood still");
    }

    fn rect_starting(&self, prefix: &str) -> Option<Rect> {
        self.st.rects.iter().rev().find(|r| r.0.starts_with(prefix)).map(|r| r.1)
    }

    fn has_part(&self, s: &str) -> bool {
        self.text.iter().any(|t| t.contains(s))
    }

    fn rect(&self, key: &str) -> Option<Rect> {
        self.st.rects.iter().rev().find(|r| r.0 == key).map(|r| r.1)
    }

    /// Frames until `until` is true.
    fn settle(&mut self, what: &str, until: impl Fn(&H) -> bool) {
        let end = Instant::now() + test_dir::HANG_GUARD;
        loop {
            self.frame(vec![]);
            if until(self) {
                return;
            }
            assert!(Instant::now() < end, "never: {what}; painted: {:?}", self.text);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn click(&mut self, key: &str) -> Vec<Ask> {
        let p = self.rect(key).unwrap_or_else(|| panic!("no {key}: {:?}", self.st.rects.iter().map(|r| &r.0).collect::<Vec<_>>())).center();
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut asks = self.frame(vec![Event::PointerMoved(p)]);
        asks.extend(self.frame(vec![b(true)]));
        asks.extend(self.frame(vec![b(false)]));
        asks.extend(self.frame(vec![]));
        asks
    }

    /// A click with this button and these keys held at the middle of a control.
    fn click_with(&mut self, key: &str, button: PointerButton, mods: Modifiers) -> Vec<Ask> {
        let p = self.rect(key).unwrap_or_else(|| panic!("no {key}: {:?}", self.st.rects.iter().map(|r| &r.0).collect::<Vec<_>>())).center();
        self.click_at(p, button, mods)
    }

    /// A click with this button and these keys held at a place.
    fn click_at(&mut self, p: Pos2, button: PointerButton, mods: Modifiers) -> Vec<Ask> {
        let b = |pressed| Event::PointerButton { pos: p, button, pressed, modifiers: mods };
        let mut asks = self.frame(vec![Event::ModifiersChanged(mods), Event::PointerMoved(p)]);
        asks.extend(self.frame(vec![b(true)]));
        asks.extend(self.frame(vec![b(false)]));
        asks.extend(self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]));
        asks
    }

    /// Frames until the pictures are in (they move what is below them).
    fn settle_pictures(&mut self) {
        self.settle("the whole history and the pictures", |h| h.has("This is the start of the conversation.") && h.rect("picture:mxc://demo.test/graph").is_some() && h.rect("picture-failed:mxc://demo.test/old-photo").is_some());
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// `click_with` again until `done` (a click can miss while pictures still move the layout).
    fn click_until(&mut self, key: &str, button: PointerButton, mods: Modifiers, done: impl Fn(&H) -> bool) -> Vec<Ask> {
        let mut asks = vec![];
        for _ in 0..8 {
            asks.extend(self.click_with(key, button, mods));
            if done(self) {
                return asks;
            }
            self.frame(vec![]);
        }
        panic!("the click on {key} did nothing; painted: {:?}", self.text);
    }

    fn event_id(&self, id: &TimelineId, f: impl Fn(&EventItem) -> bool) -> String {
        self.st.timeline(&self.entries[0].id, id).unwrap().events().find(|e| f(e)).expect("no such event").event_id.clone()
    }
}

fn attachment_named(name: &'static str) -> impl Fn(&EventItem) -> bool {
    move |e| matches!(&e.content, Content::Message(m) if m.attachment.as_ref().is_some_and(|a| a.name == name))
}

// spec: TXT-013
#[test]
fn txt_013_the_text_cursor_selects_in_a_chat_message_and_without_it_nothing_is_copied() {
    let mut h = H::demo("chat-cursor", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    let press = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    h.frame(vec![press(egui::Key::End, Modifiers::SHIFT), Event::Copy]);
    h.frame(vec![]);
    assert_eq!(h.copied, None);
    crate::text_select::text_cursor(&h.ctx, None, vec![]);
    h.frame(vec![]);
    h.frame(vec![]);
    h.frame(vec![press(egui::Key::End, Modifiers::SHIFT)]);
    h.frame(vec![Event::Copy]);
    h.frame(vec![]);
    assert!(h.copied.as_deref().is_some_and(|t| !t.is_empty()), "{:?}", h.copied);
}

// spec: CHAT-106, CHAT-012
#[test]
fn chat_106_a_room_shows_every_kind_of_item() {
    let mut h = H::demo("chat-items", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    h.settle("the first page of history", |h| h.has_part("Older message"));
    assert!(h.has("Development") && h.has("Encrypted") && h.has("Builds, reviews and releases"), "the header with the room's name and topic: {:?}", h.text);
    // a formatted message as text with links, a reply with its quote, an edit, a deletion
    assert!(h.has("Release plan: see the plan, then run cargo test."), "{:?}", h.text);
    assert!(h.has_part("↩ Ben Weber: Release plan: see the plan, then run cargo test."), "the quoted message");
    assert!(h.has("Agreed, the plan covers the migration too."));
    assert!(h.has("Standup is at 10:30 now (moved from 10:00).") && h.has("(edited)"));
    assert!(h.has("Message deleted"));
    // reactions: the key and the count, the senders on hover
    assert!(h.has("👍 2") && h.has("🎉 2") && h.has("🚀 1"), "{:?}", h.text);
    // an emote, a notice, a state line, an undecryptable message with its reason
    assert!(h.has("* Ben Weber waves at everyone"));
    assert!(h.has("Build #812 passed (14 tests added)"));
    assert!(h.has("Carla Ruiz joined the room"));
    assert!(h.has(UtdReason::MissingKeys.text()));
    // what arrives while the room is open: a new message, a room change before it, its reaction
    assert!(h.has("Anyone free for a quick review?") && h.has("Ben Weber changed the topic") && h.has("👀 1"), "{:?}", h.text);
    // a thread's root says how many replies it has; the replies are not in the room
    assert!(h.has("3 replies · Ben Weber: Thanks, merging after lunch."));
    assert!(!h.has("I can take it this afternoon."));
    // attachments: a picture, a file, a large file (not fetched by itself)
    assert!(h.has("📄 report.pdf") && h.has("2 MB"), "{:?}", h.text);
    assert!(h.has("Large file, 850 MB"));
    assert!(h.st.media.peek(&h.entries[0].id, &MediaKey(fake::LARGE.into())).is_none(), "a large file is not downloaded until asked");
    // days are divided, and every item keeps its ids
    assert!(h.has("Today") || h.has("Yesterday"), "{:?}", h.text);
    let ids = h.st.timeline(&h.entries[0].id, &TimelineId::room(DEV)).unwrap();
    assert!(ids.events().all(|e| e.room_id == DEV && e.event_id.starts_with('$')));
    assert!(h.rect(&format!("item:{THREAD_ROOT}")).is_some());
}

// spec: CHAT-107
#[test]
fn chat_107_pictures_come_in_lazily_a_missing_one_says_why_and_a_file_is_saved_locally_after_a_download() {
    let mut h = H::demo("chat-media", Some(DEV));
    let account = h.entries[0].id.clone();
    h.settle("the picture", |h| h.rect("picture:mxc://demo.test/graph").is_some());
    h.settle("the missing one", |h| h.rect("picture-failed:mxc://demo.test/old-photo").is_some());
    assert!(h.has_part("Could not load old-photo.jpg: The file is not on the server any more (404)"), "{:?}", h.text);
    assert!(h.rect("picture-loading:mxc://demo.test/graph").is_none());
    // the file waits for a click, then it is fetched, then it can be saved
    let id = h.event_id(&TimelineId::room(DEV), attachment_named("report.pdf"));
    assert!(h.rect(&format!("save:{id}")).is_none());
    // (pictures arriving move the layout: a click that missed is made again)
    let report =
        h.st.timeline(&account, &TimelineId::room(DEV))
            .unwrap()
            .events()
            .find_map(|e| {
                matches!(&e.content, Content::Message(m) if m.attachment.as_ref().is_some_and(|a| a.name == "report.pdf")).then(|| if let Content::Message(m) = &e.content { m.attachment.clone().unwrap().source } else { unreachable!() })
            })
            .unwrap();
    for _ in 0..10 {
        if h.st.media.peek(&account, &report).is_some() {
            break;
        }
        h.click(&format!("download:{id}"));
    }
    h.settle("the file", |h| h.rect(&format!("save:{id}")).is_some());
    assert!(h.rect(&format!("download:{id}")).is_none());
    h.click(&format!("save:{id}"));
    assert_eq!(h.st.saves.len(), 1, "the picker was asked");
    let key = h.st.saves.keys().next().unwrap().clone();
    let dest = h.dir.join("report.pdf");
    h.st.complete_save(&key, &dest, None);
    assert_eq!(std::fs::read(&dest).unwrap(), b"%PDF-1.4 a made-up report");
    assert!(h.st.messages.iter().any(|m| m.starts_with("Saved ")));
    // decrypted media is in memory only: the one file on disk is the one saved by choice
    assert_eq!(h.st.media.peek(&account, &MediaKey("mxc://demo.test/graph-thumb".into())), Some(super::media::MediaState::Ready));
    assert_eq!(std::fs::read_dir(&*h.dir).unwrap().count(), 1);
}

// spec: CHAT-108
#[test]
fn chat_108_a_thread_opens_beside_the_room_and_closes_again() {
    let mut h = H::demo("chat-thread", Some(DEV));
    h.settle("the thread root", |h| h.rect(&format!("thread:{THREAD_ROOT}")).is_some());
    // under load the room's items can still move when the first click lands: click again until the thread is open
    let end = Instant::now() + test_dir::HANG_GUARD;
    while h.st.open_threads.is_empty() {
        assert!(Instant::now() < end, "never: the thread opened");
        if h.rect(&format!("thread:{THREAD_ROOT}")).is_some() {
            h.click(&format!("thread:{THREAD_ROOT}"));
        }
        h.frame(vec![]);
    }
    h.settle("the replies", |h| h.has("Please also look at the cache keys."));
    assert!(h.has("I can take it this afternoon.") && h.has("Thanks, merging after lunch.") && h.has("Thread"));
    assert_eq!(h.st.rects.iter().filter(|r| r.0 == format!("thread:{THREAD_ROOT}")).count(), 1, "in the thread the root has no summary to open");
    h.click("thread-close");
    assert!(h.st.open_threads.is_empty());
    assert!(!h.has("Please also look at the cache keys."));
}

// spec: CHAT-109, CHAT-173
#[test]
fn chat_109_without_a_room_the_tab_lists_the_rooms_and_a_click_opens_one() {
    let mut h = H::demo("chat-start", None);
    h.settle("the rooms", |h| h.has_part("Direct messages"));
    // (CHAT-541: Development, Garden and Carla have unread messages and are in Unread, Design is a favourite; their spaces are empty)
    for t in ["Unread  (6 @2)", "Favourites", "Shale team", "Home", "Rooms", "# Development", "# Design", "# Garden", "# Random", "@ Ben Weber", "@ Carla Ruiz"] {
        assert!(h.has(t), "{t}: {:?}", h.text);
    }
    assert!(h.has_part("Ada Demo · Up to date"));
    assert!(h.has("Direct messages") && h.has("Unread  (6 @2)"), "the unread count of a group by the settings of its rooms: {:?}", h.text);
    let asks = h.click(&format!("room:{DEV}"));
    assert_eq!(asks, [Ask::Open { chat: ChatRef { account: h.entries[0].id.clone(), room: DEV.into() }, new_tab: false }]);
    // a room that is not in the list any more
    h.chat = Some(ChatRef { account: h.entries[0].id.clone(), room: "!gone:demo.test".into() });
    h.frame(vec![]);
    assert!(h.has("This room is not in the list any more. Choose another."));
}

// spec: CHAT-171, CHAT-173, CHAT-544
#[test]
fn chat_171_a_muted_room_has_no_count_but_a_mute_icon_and_a_mentions_only_room_counts_its_mentions() {
    let mut h = H::demo("chat-notify", None);
    h.settle("the rooms", |h| h.has_part("Direct messages"));
    // Development: all messages, 3 unread, 1 of them a mention; Garden: mentions only, 4 unread, 1 mention; Random: muted
    assert!(h.has("3 @1"), "{:?}", h.text);
    assert!(h.has("@1"), "the mentions-only room shows only its mention: {:?}", h.text);
    assert!(!h.has("4") && !h.has("6") && !h.has("6 @1"), "what the settings keep out is not counted: {:?}", h.text);
    assert!(h.rect("mute:!random:demo.test").is_some(), "the muted room has the icon");
    assert!(h.rect("mute:!garden:demo.test").is_none() && h.rect(&format!("mute:{DEV}")).is_none());
    assert!(h.has_part("6 @2 unread"), "the account: Development 3, Garden 1, Carla 2 (Random is muted, Design is read): {:?}", h.text);
    assert!(h.has("Unread  (6 @2)"), "the group adds up the rooms it shows, so the account's count is unchanged: {:?}", h.text);
}

// spec: CHAT-109
#[test]
fn chat_109_without_an_account_the_tab_offers_to_add_one_and_a_real_account_says_why_it_is_not_connected() {
    let mut h = H::with("chat-none", vec![], None, Duration::ZERO);
    h.frame(vec![]);
    assert!(h.has("No Matrix account yet."));
    assert_eq!(h.click("add-account"), [Ask::Accounts]);
    let mut h = H::with("chat-real", vec![entry("ben")], None, Duration::ZERO);
    h.frame(vec![]);
    let why = crate::chat::state::testing::no_client();
    assert!(h.has(&format!("BEN · Sync problem: {why}")), "{:?}", h.text);
    assert!(h.has("No connection."));
    // a tab of a room of such an account says so instead of waiting for messages
    h.chat = Some(ChatRef { account: entry("ben").id, room: "!a".into() });
    h.frame(vec![]);
    assert!(h.has(&format!("No connection: {why}")) && !h.has("Loading messages…"), "{:?}", h.text);
}

// spec: CHAT-110
#[test]
fn chat_110_the_state_of_the_connection_and_of_the_device_is_shown() {
    let (mut h, s) = H::scripted("chat-trust");
    let room = |id: &str| RoomDiff::Reset(vec![super::rooms::room(id, "Room A", RoomKind::Room, 5)]);
    s.push(ChatUpdate::Rooms(vec![room("!a")]));
    let info = |sync, trust| ChatUpdate::Account(AccountInfo { display_name: "Ada".into(), avatar: None, sync, trust, ..Default::default() });
    s.push(info(SyncState::Connecting, TrustState::Unverified));
    h.frame(vec![]);
    assert!(h.has("Ada · Connecting…") && h.has(TrustState::Unverified.label()), "{:?}", h.text);
    s.push(info(SyncState::Syncing, TrustState::NeedsRecoveryKey));
    h.frame(vec![]);
    assert!(h.has("Ada · Up to date") && h.has(TrustState::NeedsRecoveryKey.label()));
    s.push(info(SyncState::Error("boom".into()), TrustState::Verified));
    h.frame(vec![]);
    assert!(h.has("Ada · Sync problem: boom") && !h.has_part("verified"));
    s.push(info(SyncState::Offline, TrustState::Verified));
    h.frame(vec![]);
    assert!(h.has("Ada · Offline"));
}

// spec: CHAT-102
#[test]
fn chat_102_older_items_are_asked_for_when_the_top_is_reached_one_page_at_a_time_until_the_start() {
    let (mut h, s) = H::scripted("chat-pages");
    let tl = TimelineId::room("!a");
    let pages = |s: &Script| s.commands().iter().filter(|c| matches!(c, ChatCommand::Paginate(_))).count();
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![super::rooms::room("!a", "Room A", RoomKind::Room, 5)])]));
    h.frame(vec![]);
    assert_eq!(s.commands(), [ChatCommand::OpenRoom { room: "!a".into() }]);
    assert!(h.has("Loading messages…"), "the first items are on their way");
    s.push(ChatUpdate::Timeline { id: tl.clone(), diffs: vec![TimelineDiff::Reset(vec![text_event("$5", 50, "five"), text_event("$6", 60, "six")])] });
    s.push(ChatUpdate::Pagination { id: tl.clone(), state: Pagination::Idle });
    h.frame(vec![]);
    assert_eq!(pages(&s), 1, "the top is on screen: the first page is asked for");
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(pages(&s), 1, "not again while it is on its way");
    assert!(h.has("Loading earlier messages…"));
    s.push(ChatUpdate::Timeline { id: tl.clone(), diffs: vec![TimelineDiff::Prepend(vec![text_event("$3", 30, "three"), text_event("$4", 40, "four")])] });
    s.push(ChatUpdate::Pagination { id: tl.clone(), state: Pagination::Idle });
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(pages(&s), 2);
    s.push(ChatUpdate::Timeline { id: tl.clone(), diffs: vec![TimelineDiff::Prepend(vec![text_event("$1", 10, "one")])] });
    s.push(ChatUpdate::Pagination { id: tl, state: Pagination::Done });
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert_eq!(pages(&s), 2, "the start is reached");
    assert!(h.has("This is the start of the conversation.") && h.has("one") && h.has("six"));
    // an item that arrives later is shown too (a live update)
    s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Append(vec![text_event("$7", 70, "seven")])] });
    h.frame(vec![]);
    assert!(h.has("seven"));
}

// spec: CHAT-101
#[test]
fn chat_101_the_window_keeps_drawing_while_the_source_is_slow() {
    let e = fake::entry();
    let mut h = H::with("chat-slow", vec![e.clone()], Some(ChatRef { account: e.id, room: DEV.into() }), Duration::from_millis(800));
    h.frame(vec![]);
    // The answer needs the four waits of the made-up source (3.2 s in all): a frame that waited for the source would
    // show it when it returns. So frames that return without it are frames that did not wait. Counted, not timed (DEV-130).
    let start = Instant::now();
    let mut drawn_without_the_answer = 0;
    let end = Instant::now() + test_dir::HANG_GUARD;
    while !h.has("Merged. The release candidate is on its way.") && Instant::now() < end {
        h.frame(vec![]);
        if !h.has("Merged. The release candidate is on its way.") {
            drawn_without_the_answer += 1;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(h.has("Merged. The release candidate is on its way."), "the answer came in the end");
    assert!(start.elapsed() >= Duration::from_millis(800), "it took its time");
    assert!(drawn_without_the_answer >= 1, "frames were drawn while the source was slow, none waited for it");
}

/// The sidebar pane drawn alone.
fn pane_frame(ctx: &egui::Context, t: &mut f64, pane: &mut ChatPane, st: &mut ChatState, entries: &[ChatAccountEntry], events: Vec<Event>) -> (Option<super::sidebar_pane::Pick>, Vec<String>) {
    pane_frame_with(ctx, t, pane, st, entries, true, events)
}

/// The sidebar pane drawn alone, with the account-wide setting for attachments (CHAT-420) it is given.
fn pane_frame_with(ctx: &egui::Context, t: &mut f64, pane: &mut ChatPane, st: &mut ChatState, entries: &[ChatAccountEntry], account_attachments: bool, events: Vec<Event>) -> (Option<super::sidebar_pane::Pick>, Vec<String>) {
    *t += 0.05;
    let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 900.0))), time: Some(*t), events, ..Default::default() };
    let mut pick = None;
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| pick = pane.show(ui, st, entries, account_attachments));
    });
    out.textures_delta.clear();
    let mut text = vec![];
    for s in &out.shapes {
        collect_text(&s.shape, &mut text);
    }
    (pick, text)
}

// spec: CHAT-109
#[test]
fn chat_109_the_sidebar_pane_lists_accounts_spaces_and_rooms_and_a_click_picks_a_room() {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut st = ChatState::new();
    st.set_ctx(&ctx);
    let mut pane = ChatPane::default();
    let mut t = 0.0;
    let (pick, text) = pane_frame(&ctx, &mut t, &mut pane, &mut st, &[], vec![]);
    assert!(pick.is_none() && text.iter().any(|s| s.starts_with("No chat account yet")));
    let (demo, ben) = (fake::entry(), entry("ben"));
    st.sync_accounts(&[demo.clone(), ben.clone()]);
    let end = Instant::now() + test_dir::HANG_GUARD;
    while !st.account(&demo.id).unwrap().rooms.loaded && Instant::now() < end {
        st.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    let entries = [demo.clone(), ben.clone()];
    let (_, text) = pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![]);
    for want in ["Ada Demo", "BEN", "Unread  (6 @2)", "Favourites", "Shale team", "Direct messages", "# Development", "@ Ben Weber"] {
        assert!(text.iter().any(|s| s == want), "{want}: {text:?}");
    }
    // a click on a room picks it
    let at = pane.rects.iter().find(|r| r.0 == format!("room:{DEV}")).map(|r| r.1.center()).expect("the room is listed");
    let b = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![Event::PointerMoved(at)]);
    pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![b(true)]);
    let (pick, _) = pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![b(false)]);
    let pick = pick.expect("a click picks the room");
    assert_eq!((pick.chat, pick.new_tab), (ChatRef { account: demo.id.clone(), room: DEV.into() }, false));
    // the second account
    let at = pane.rects.iter().find(|r| r.0 == format!("chatpane:account:{}", ben.id)).map(|r| r.1.center()).expect("the account chip");
    let b = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![Event::PointerMoved(at)]);
    pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![b(true)]);
    pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![b(false)]);
    let (_, text) = pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![]);
    assert_eq!(pane.account.as_deref(), Some(ben.id.as_str()));
    assert!(text.iter().any(|s| s == "No connection."), "{text:?}");
}

fn said(body: &'static str) -> impl Fn(&EventItem) -> bool {
    move |e| matches!(&e.content, Content::Message(m) if m.body.starts_with(body))
}

// spec: CHAT-403, CHAT-414
#[test]
fn chat_403_shift_clicks_select_a_range_the_bar_counts_it_and_saves_it_and_clear_ends_it() {
    use super::archive::state::{Request, What};
    let mut h = H::demo("chat-select", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    h.settle_pictures();
    let tl = TimelineId::room(DEV);
    let (a, b) = (h.event_id(&tl, said("Back from lunch")), h.event_id(&tl, said("Merged")));
    let chat = h.chat.clone().unwrap();
    assert!(h.rect("selection-save").is_none(), "no selection: no bar");
    // the first shift-click starts it, the second ends it
    h.click_until(&format!("item:{a}"), PointerButton::Primary, Modifiers::SHIFT, |h| h.st.archive.selection.contains_key(&chat));
    assert_eq!(h.st.archive.selection.get(&chat).map(|s| (s.from.clone(), s.to.clone())), Some((a.clone(), None)));
    assert!(h.has_part("Selection started") && h.rect("selection-save").is_none());
    h.click_until(&format!("item:{b}"), PointerButton::Primary, Modifiers::SHIFT, |h| h.st.archive.selection.get(&chat).is_some_and(|s| s.to.is_some()));
    h.settle("the bar", |h| h.rect("selection-save").is_some());
    assert!(h.has("2 messages selected"), "{:?}", h.text);
    // a click without Shift selects nothing new
    h.click_with(&format!("item:{a}"), PointerButton::Primary, Modifiers::NONE);
    assert_eq!(h.st.archive.selection.get(&chat).and_then(|s| s.to.clone()), Some(b.clone()));
    // Save to vault asks for the save of the range
    let asks = h.click("selection-save");
    assert!(asks.iter().any(|k| matches!(k, Ask::Archive(Request { what: What::Range { from, to }, in_thread: None, .. }) if *from == a && *to == b)), "{asks:?}");
    // Clear ends it
    h.click("selection-clear");
    assert!(h.st.archive.selection.is_empty());
    h.settle("no bar", |h| h.rect("selection-save").is_none());
}

// spec: CHAT-403, CHAT-414
#[test]
fn chat_414_the_menu_of_a_message_saves_it_selects_from_it_and_to_it_and_a_thread_root_saves_its_thread() {
    use super::archive::state::{Request, What};
    let mut h = H::demo("chat-menu", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    h.settle_pictures();
    let tl = TimelineId::room(DEV);
    let (a, b) = (h.event_id(&tl, said("Back from lunch")), h.event_id(&tl, said("Merged")));
    let chat = h.chat.clone().unwrap();
    // Save to vault
    h.click_until(&format!("item:{a}"), PointerButton::Secondary, Modifiers::NONE, |h| h.rect(&format!("menu-save:{a}")).is_some());
    assert!(h.rect(&format!("menu-to:{a}")).is_none(), "no start yet");
    let asks = h.click(&format!("menu-save:{a}"));
    assert!(asks.iter().any(|k| matches!(k, Ask::Archive(Request { what: What::Range { from, to }, .. }) if *from == a && *to == a)), "{asks:?}");
    // Select from here, then Select up to here on another message
    h.click_until(&format!("item:{a}"), PointerButton::Secondary, Modifiers::NONE, |h| h.rect(&format!("menu-from:{a}")).is_some());
    h.click(&format!("menu-from:{a}"));
    assert_eq!(h.st.archive.selection.get(&chat).map(|s| s.from.clone()), Some(a.clone()));
    h.click_until(&format!("item:{b}"), PointerButton::Secondary, Modifiers::NONE, |h| h.rect(&format!("menu-to:{b}")).is_some());
    h.click(&format!("menu-to:{b}"));
    assert_eq!(h.st.archive.selection.get(&chat).and_then(|s| s.to.clone()), Some(b));
    // a file and a thread
    let file = h.event_id(&tl, attachment_named("report.pdf"));
    h.click_until(&format!("item:{file}"), PointerButton::Secondary, Modifiers::NONE, |h| h.rect(&format!("menu-attachment:{file}")).is_some());
    let asks = h.click(&format!("menu-attachment:{file}"));
    assert!(asks.iter().any(|k| matches!(k, Ask::Archive(Request { what: What::Attachment { event }, .. }) if *event == file)), "{asks:?}");
    h.click_until(&format!("item:{THREAD_ROOT}"), PointerButton::Secondary, Modifiers::NONE, |h| h.rect(&format!("menu-thread:{THREAD_ROOT}")).is_some());
    let asks = h.click(&format!("menu-thread:{THREAD_ROOT}"));
    assert!(asks.iter().any(|k| matches!(k, Ask::Archive(Request { what: What::Thread { root }, .. }) if root == THREAD_ROOT)), "{asks:?}");
}

// spec: CHAT-409, CHAT-414
#[test]
fn chat_409_the_room_menu_asks_to_archive_the_room_and_shows_a_tick_while_it_is_on() {
    let mut h = H::demo("chat-room-menu", Some(DEV));
    h.settle("the header", |h| h.has("Development"));
    let chat = h.chat.clone().unwrap();
    h.click("room-menu");
    assert!(h.has("Archive this room automatically"), "{:?}", h.text);
    let asks = h.click("menu-auto");
    assert!(asks.contains(&Ask::Auto { chat: chat.clone(), on: true }), "{asks:?}");
    // switched on: the menu says so and asks to switch it off
    h.entries[0].archive_consent = Some("2026-11-20 10:00".into());
    h.entries[0].auto_archive.push(super::archive::AutoRoom { room: DEV.into(), since: 0, attachments: None });
    h.click("room-menu");
    assert!(h.has("✓ Archive this room automatically"), "{:?}", h.text);
    let asks = h.click("menu-auto");
    assert!(asks.contains(&Ask::Auto { chat, on: false }), "{asks:?}");
}

// spec: CHAT-530, CHAT-170
#[test]
fn chat_530_the_menu_ticks_the_mode_shows_saving_until_the_subscription_reports_it_and_a_failure_changes_nothing() {
    use super::notify::NotifyMode;
    let (mut h, script) = H::scripted("chat-notify-menu");
    let room = |mode| RoomSummary { notify: mode, ..super::rooms::room("!a", "Dev", RoomKind::Room, 1) };
    let sent = || script.commands().into_iter().filter(|c| matches!(c, ChatCommand::SetNotifyMode { .. })).collect::<Vec<_>>();
    script.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![room(NotifyMode::All)])]));
    h.settle("the header", |h| h.has("Dev") && h.rect("room-menu").is_some());
    h.click("room-menu");
    assert!(h.has("Notifications") && h.has("✓ All messages") && h.has("Mentions and keywords only") && h.has("Mute"), "{:?}", h.text);
    // the mode it has is ticked and asks for nothing
    h.click("notify-all:menu");
    assert!(sent().is_empty(), "{:?}", sent());
    h.click("room-menu");
    h.click("notify-mute:menu");
    assert_eq!(sent(), [ChatCommand::SetNotifyMode { room: "!a".into(), mode: NotifyMode::Mute }]);
    // not changed by the click: the badge, the tick and the speaker wait for the server's truth
    h.frame(vec![]);
    assert!(h.rect("notify-saving").is_some() && h.has("Saving…"), "{:?}", h.text);
    assert!(h.rect("mute:!a").is_none());
    h.click("room-menu");
    assert!(h.has("✓ All messages"), "the menu still ticks the old mode and waits: {:?}", h.text);
    assert!(h.rect("notify-saving:menu").is_some(), "{:?}", h.text);
    h.frame(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    // the subscription reports it
    script.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(room(NotifyMode::Mute))]));
    h.settle("the speaker", |h| h.rect("mute:!a").is_some());
    assert!(h.rect("notify-saving").is_none() && !h.has("Saving…"));
    h.click("room-menu");
    assert!(h.has("✓ Mute") && h.has("All messages"), "{:?}", h.text);
    // a failure changes nothing and says why
    h.click("notify-all:menu");
    h.frame(vec![]);
    assert!(h.rect("notify-saving").is_some());
    script.push(ChatUpdate::NotifyModeFailed { room: "!a".into(), why: "The server said no.".into() });
    h.frame(vec![]);
    assert!(h.rect("notify-saving").is_none() && h.rect("mute:!a").is_some(), "the room is as it was");
    assert!(h.st.messages.iter().any(|m| m.contains("was not changed. The server said no.")), "{:?}", h.st.messages);
    // the room list's right-click menu (CHAT-461) has the same three: it asks the window, which sends the command
    let p = h.rect("room:!a").unwrap();
    h.click_at(p.center(), PointerButton::Secondary, Modifiers::NONE);
    let asks = h.click("notify-mentions:!a");
    let chat = ChatRef { account: h.entries[0].id.clone(), room: "!a".into() };
    assert!(asks.contains(&Ask::Notify { chat: chat.clone(), mode: NotifyMode::Mentions }), "{asks:?}");
    h.st.set_notify_mode(&chat.account, "!a", NotifyMode::Mentions);
    h.frame(vec![]);
    assert!(h.rect("notify-saving:!a").is_none() && h.rect("saving:!a").is_some(), "the entry of the room list says Saving… too");
}

// spec: CHAT-543, CHAT-544
#[test]
fn chat_543_the_menus_add_and_remove_a_favourite_wait_for_the_servers_tag_and_a_space_has_no_entry() {
    let (mut h, script) = H::scripted("chat-favourite-menu");
    let room = |favourite| RoomSummary { favourite, ..super::rooms::room("!a", "Dev", RoomKind::Room, 1) };
    let mut space = super::rooms::room("!s", "Space", RoomKind::Space, 1);
    space.children = vec!["!a".into()];
    let esc = || Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    script.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![room(false), space])]));
    h.settle("the header", |h| h.has("Dev") && h.rect("room-menu").is_some());
    let chat = ChatRef { account: h.entries[0].id.clone(), room: "!a".into() };
    // the ⋯ menu of the room: the entry asks the window, which sends the command
    h.click("room-menu");
    assert!(h.has("Add to favourites") && !h.has("Remove from favourites"), "{:?}", h.text);
    let asks = h.click("fav:menu");
    assert_eq!(asks, [Ask::Favourite(chat.clone(), true)]);
    assert!(h.st.accounts[0].favourite_saving.is_empty(), "the click changes nothing by itself");
    h.st.set_favourite(&chat.account, "!a", true);
    assert_eq!(script.commands().into_iter().filter(|c| matches!(c, ChatCommand::SetFavourite { .. })).collect::<Vec<_>>(), [ChatCommand::SetFavourite { room: "!a".into(), on: true }]);
    // "Saving…" in the list and in the menu, which still says what the server last said; the room has not moved
    h.frame(vec![]);
    assert!(h.rect("saving:!a").is_some() && !h.has("Favourites"), "{:?}", h.text);
    h.click("room-menu");
    assert!(h.rect("fav-saving:menu").is_some() && h.has("Add to favourites"), "{:?}", h.text);
    h.frame(vec![esc()]);
    // the subscription reports the tag: the room moves up
    script.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(room(true))]));
    h.settle("the group", |h| h.has("Favourites"));
    assert!(h.rect("saving:!a").is_none() && !h.has("Saving…"));
    h.click("room-menu");
    assert!(h.has("Remove from favourites") && h.rect("fav-saving:menu").is_none(), "{:?}", h.text);
    let asks = h.click("fav:menu");
    assert_eq!(asks, [Ask::Favourite(chat.clone(), false)]);
    // a failure changes nothing and says why
    h.st.set_favourite(&chat.account, "!a", false);
    h.frame(vec![]);
    assert!(h.rect("saving:!a").is_some());
    script.push(ChatUpdate::FavouriteFailed { room: "!a".into(), why: "The server said no.".into() });
    h.frame(vec![]);
    assert!(h.rect("saving:!a").is_none() && h.has("Favourites"), "the room is as it was: {:?}", h.text);
    assert!(h.st.messages.iter().any(|m| m.contains("was not changed in your favourites. The server said no.")), "{:?}", h.st.messages);
    // the list's right-click menu (CHAT-461) has the entry too
    let p = h.rect("room:!a").unwrap();
    h.click_at(p.center(), PointerButton::Secondary, Modifiers::NONE);
    assert!(h.has("Remove from favourites"), "{:?}", h.text);
    let asks = h.click("fav:!a");
    assert!(asks.contains(&Ask::Favourite(chat.clone(), false)), "{asks:?}");
    h.frame(vec![esc()]);
    // a space is no room to mark
    h.chat = Some(ChatRef { account: chat.account.clone(), room: "!s".into() });
    h.settle("the space's header", |h| h.rect("room-menu").is_some());
    h.click("room-menu");
    assert!(h.rect("menu-auto").is_some() && h.rect("fav:menu").is_none(), "no entry for a space: {:?}", h.text);
}

// spec: CHAT-544, CHAT-545
#[test]
fn chat_544_the_made_up_list_starts_with_unread_then_favourites_and_shows_each_room_once() {
    let mut h = H::demo("chat-groups", None);
    h.settle("the rooms", |h| h.has_part("Direct messages"));
    let order = ["Unread  (6 @2)", "# Development", "# Garden", "@ Carla Ruiz", "Favourites", "# Design", "Home", "Shale team", "Direct messages", "@ Ben Weber", "Rooms", "# Random"];
    let at = |t: &str| h.text.iter().position(|s| s == t).unwrap_or_else(|| panic!("{t}: {:?}", h.text));
    let places: Vec<usize> = order.iter().map(|t| at(t)).collect();
    assert!(places.windows(2).all(|w| w[0] < w[1]), "the groups and their rooms in this order: {places:?} {:?}", h.text);
    for t in &order[1..] {
        assert_eq!(h.text.iter().filter(|s| s == t).count(), 1, "{t} is shown once: {:?}", h.text);
    }
    // a muted room stays in its group, with its speaker
    assert!(h.rect("mute:!random:demo.test").is_some());
}

/// The settings of an account that archives the Development room by itself, with the room's own say on attachments.
fn archiving_dev(e: &mut ChatAccountEntry, attachments: Option<bool>) {
    e.archive_consent = Some("2026-11-20 10:00".into());
    e.auto_archive.push(super::archive::AutoRoom { room: DEV.into(), since: 0, attachments });
}

// spec: CHAT-461, CHAT-109, CHAT-414
#[test]
fn chat_461_the_right_click_menu_of_a_room_in_the_tab_list_has_each_entry_and_asks_for_it() {
    let mut h = H::demo("chat-list-menu", None);
    h.settle("the rooms", |h| h.has_part("Direct messages"));
    let chat = ChatRef { account: h.entries[0].id.clone(), room: DEV.into() };
    let open = |h: &mut H| {
        h.click_until(&format!("room:{DEV}"), PointerButton::Secondary, Modifiers::NONE, |h| h.rect(&format!("ctx-auto:{DEV}")).is_some());
    };
    // a room that is not archived: the toggle, the choices of attachments (dimmed), the search, the settings; no folder
    open(&mut h);
    for t in ["Archive this room automatically", "Search this room's history", "Archive settings…"] {
        assert!(h.has(t), "{t}: {:?}", h.text);
    }
    assert!(h.has("Save attachments") && h.has_part("As the account (on)"), "{:?}", h.text);
    assert!(!h.has_part("Open the room's archive folder"), "no folder: {:?}", h.text);
    assert_eq!(h.st.archive.want_dir, Some(chat.clone()), "the window is asked to look for the folder");
    let asks = h.click(&format!("ctx-att-on:{DEV}"));
    assert!(asks.iter().all(|k| !matches!(k, Ask::Attachments { .. })), "dimmed while the room is not archived: {asks:?}");
    open(&mut h);
    let asks = h.click(&format!("ctx-auto:{DEV}"));
    assert!(asks.contains(&Ask::Auto { chat: chat.clone(), on: true }), "{asks:?}");
    // archived, with its own say, the account's setting off and a folder
    archiving_dev(&mut h.entries[0], Some(false));
    h.account_attachments = false;
    let dir = std::path::Path::new("Chat").join("ada-demo.test").join("Development");
    h.st.archive.room_dirs.insert(chat.clone(), (Some(dir.clone()), Instant::now()));
    open(&mut h);
    for t in ["✓ Archive this room automatically", "Open the room's archive folder"] {
        assert!(h.has(t), "{t}: {:?}", h.text);
    }
    assert!(h.has_part("✓ Off") && h.has_part("As the account (off)") && !h.has_part("✓ On") && !h.has_part("✓ As the account"), "{:?}", h.text);
    let asks = h.click(&format!("ctx-att-on:{DEV}"));
    assert!(asks.contains(&Ask::Attachments { chat: chat.clone(), value: Some(true) }), "{asks:?}");
    open(&mut h);
    let asks = h.click(&format!("ctx-att-off:{DEV}"));
    assert!(asks.contains(&Ask::Attachments { chat: chat.clone(), value: Some(false) }), "{asks:?}");
    open(&mut h);
    let asks = h.click(&format!("ctx-att-account:{DEV}"));
    assert!(asks.contains(&Ask::Attachments { chat: chat.clone(), value: None }), "{asks:?}");
    open(&mut h);
    let asks = h.click(&format!("ctx-search:{DEV}"));
    assert!(asks.contains(&Ask::Search(chat.clone())), "{asks:?}");
    open(&mut h);
    let asks = h.click(&format!("ctx-folder:{DEV}"));
    assert!(asks.contains(&Ask::OpenFolder(dir)), "{asks:?}");
    open(&mut h);
    let asks = h.click(&format!("ctx-settings:{DEV}"));
    assert!(asks.contains(&Ask::Accounts), "Settings → Add-ons → Matrix: {asks:?}");
    open(&mut h);
    let asks = h.click(&format!("ctx-auto:{DEV}"));
    assert!(asks.contains(&Ask::Auto { chat, on: false }), "{asks:?}");
}

/// The sidebar pane with an account, drawn a frame at a time.
struct PaneH {
    ctx: egui::Context,
    t: f64,
    pane: ChatPane,
    st: ChatState,
}

impl PaneH {
    fn demo(entry: &ChatAccountEntry) -> PaneH {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut st = ChatState::new();
        st.set_ctx(&ctx);
        st.sync_accounts(std::slice::from_ref(entry));
        let end = Instant::now() + test_dir::HANG_GUARD;
        while !st.account(&entry.id).unwrap().rooms.loaded && Instant::now() < end {
            st.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        PaneH { ctx, t: 0.0, pane: ChatPane::default(), st }
    }

    fn rect(&self, key: &str) -> Option<Pos2> {
        self.pane.rects.iter().find(|r| r.0 == key).map(|r| r.1.center())
    }

    /// A click with this button at a point; the asks of the room menu it made.
    fn click(&mut self, entry: &ChatAccountEntry, account: bool, at: Pos2, button: PointerButton) -> Vec<Ask> {
        let b = |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
        let mut asks = vec![];
        for events in [vec![Event::PointerMoved(at)], vec![b(true)], vec![b(false)], vec![]] {
            pane_frame_with(&self.ctx, &mut self.t, &mut self.pane, &mut self.st, std::slice::from_ref(entry), account, events);
            asks.append(&mut self.pane.asks);
        }
        asks
    }

    /// Open the menu of the Development room and click this entry of it.
    fn menu(&mut self, entry: &ChatAccountEntry, account: bool, key: &str) -> Vec<Ask> {
        pane_frame_with(&self.ctx, &mut self.t, &mut self.pane, &mut self.st, std::slice::from_ref(entry), account, vec![]);
        let room = self.rect(&format!("room:{DEV}")).expect("the room is listed");
        self.click(entry, account, room, PointerButton::Secondary);
        let at = self.rect(&format!("{key}:{DEV}")).unwrap_or_else(|| panic!("no {key}: {:?}", self.pane.rects.iter().map(|r| &r.0).collect::<Vec<_>>()));
        self.click(entry, account, at, PointerButton::Primary)
    }
}

// spec: CHAT-461, CHAT-109, CHAT-543
#[test]
fn chat_461_the_right_click_menu_of_a_room_in_the_sidebar_pane_has_each_entry_and_asks_for_it() {
    let mut demo = fake::entry();
    let mut p = PaneH::demo(&demo);
    let chat = ChatRef { account: demo.id.clone(), room: DEV.into() };
    // a room that is not archived: the toggle asks for the archive, the attachments are dimmed, no folder
    assert_eq!(p.menu(&demo, true, "ctx-auto"), [Ask::Auto { chat: chat.clone(), on: true }]);
    assert!(p.menu(&demo, true, "ctx-att-on").is_empty(), "dimmed while the room is not archived");
    assert!(p.pane.rects.iter().all(|r| !r.0.starts_with("ctx-folder")), "no folder");
    assert_eq!(p.st.archive.want_dir, Some(chat.clone()), "the window is asked to look for the folder");
    // the folder is known and the room is archived with its own say; the account's setting is off
    archiving_dev(&mut demo, Some(true));
    let dir = std::path::Path::new("Chat").join("Development");
    p.st.archive.room_dirs.insert(chat.clone(), (Some(dir.clone()), Instant::now()));
    assert_eq!(p.menu(&demo, false, "ctx-att-off"), [Ask::Attachments { chat: chat.clone(), value: Some(false) }]);
    assert_eq!(p.menu(&demo, false, "ctx-att-on"), [Ask::Attachments { chat: chat.clone(), value: Some(true) }]);
    assert_eq!(p.menu(&demo, false, "ctx-att-account"), [Ask::Attachments { chat: chat.clone(), value: None }]);
    assert_eq!(p.menu(&demo, false, "ctx-search"), [Ask::Search(chat.clone())]);
    assert_eq!(p.menu(&demo, false, "ctx-folder"), [Ask::OpenFolder(dir)]);
    assert_eq!(p.menu(&demo, false, "ctx-settings"), [Ask::Accounts]);
    // (CHAT-530) the room's notification mode: the three modes are there too; the demo room has all messages
    assert_eq!(p.menu(&demo, false, "notify-mute"), [Ask::Notify { chat: chat.clone(), mode: crate::chat::notify::NotifyMode::Mute }]);
    assert!(p.menu(&demo, false, "notify-all").is_empty(), "the mode it has asks for nothing");
    // (CHAT-543) the favourite mark: Development is none, so the entry adds it
    assert_eq!(p.menu(&demo, false, "fav"), [Ask::Favourite(chat.clone(), true)]);
    assert_eq!(p.menu(&demo, false, "ctx-auto"), [Ask::Auto { chat, on: false }]);
}

// spec: CHAT-413, CHAT-414
#[test]
fn chat_413_the_search_lists_loaded_messages_and_a_hit_opens_its_room() {
    let mut h = H::demo("chat-search", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    h.click("room-menu");
    h.click("menu-search");
    assert!(h.st.archive.search_open);
    h.st.archive.search = "release candidate".into();
    h.settle("a hit", |h| h.rect_starting("hit:").is_some());
    assert!(h.has_part("in the messages loaded in this window"));
    let key = h.st.rects.iter().rev().find(|r| r.0.starts_with("hit:")).unwrap().0.clone();
    let asks = h.click(&key);
    assert!(asks.iter().any(|k| matches!(k, Ask::Open { chat, new_tab: false } if chat.room == DEV)), "{asks:?}");
    h.click("search-close");
    assert!(!h.st.archive.search_open);
}

// spec: CHAT-435
#[test]
fn chat_435_the_search_of_a_room_lists_loaded_and_archived_messages_and_a_click_opens_each() {
    use super::archive::search::NoteHit;
    let mut h = H::demo("chat-room-search", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    // the key opens the search and puts the keyboard in its box
    assert!(!h.st.archive.search_open);
    h.frame(vec![Event::Key { key: egui::Key::F, physical_key: Some(egui::Key::F), pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
    h.frame(vec![]);
    assert!(h.st.archive.search_open && h.rect("search-box").is_some());
    assert_eq!(h.st.archive.search_for, h.chat, "the panel says which room it searches");
    h.frame(vec![Event::Text("candidate".into())]);
    h.frame(vec![]);
    assert_eq!(h.st.archive.search, "candidate", "the box has the keyboard");
    // the notes the window found for this text (the window does it, `app/chat_archive.rs`) are listed with the loaded messages
    let chat = h.chat.clone().unwrap();
    let note = NoteHit {
        path: std::path::PathBuf::from("Chat").join("Dev 2026-11-20.md"),
        line: 12,
        anchor: "m-0123456789abcdef".into(),
        stamp: "2026-11-20 09:30".into(),
        sec: 0,
        sender: "Carla Ruiz".into(),
        snippet: "The release candidate of last week".into(),
    };
    h.st.archive.note_hits = vec![note.clone()];
    h.st.archive.note_query = Some((chat.clone(), "candidate".into()));
    h.settle("the note's hit", |h| h.rect_starting("note-hit:").is_some());
    assert!(h.has_part("1 in the saved notes of this room"), "{:?}", h.text);
    let key = h.st.rects.iter().rev().find(|r| r.0.starts_with("note-hit:")).unwrap().0.clone();
    let asks = h.click(&key);
    assert_eq!(asks, [Ask::GotoNote { path: note.path.clone(), line: 12 }]);
    // the hit of a loaded message opens the room at the message as before
    let loaded = h.st.rects.iter().rev().find(|r| r.0.starts_with("hit:")).unwrap().0.clone();
    assert!(h.click(&loaded).iter().any(|k| matches!(k, Ask::Open { chat, new_tab: false } if chat.room == DEV)));
    // what the window found for another room is not shown here
    h.st.archive.note_query = Some((ChatRef { account: chat.account.clone(), room: "!other:demo.test".into() }, "candidate".into()));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.rect_starting("note-hit:").is_none());
}

// spec: CHAT-582, EXT-464
#[test]
fn chat_582_the_search_of_a_room_reaches_every_hit_sixty_at_a_time() {
    use super::archive::search::{NoteHit, LIMIT};
    let mut h = H::demo("chat-search-pages", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    let chat = h.chat.clone().unwrap();
    let total = 2 * LIMIT + 10;
    h.st.archive.note_hits = (0..total)
        .map(|i| NoteHit {
            path: std::path::PathBuf::from("Chat").join("Dev.md"),
            line: i,
            anchor: format!("m-{i:016x}"),
            stamp: format!("2001-01-01 {:02}:{:02}", 23 - i / 60, 59 - i % 60),
            sec: 0,
            sender: "Carla Ruiz".into(),
            snippet: format!("zebrafish {i}"),
        })
        .collect();
    (h.st.archive.search_open, h.st.archive.search) = (true, "zebrafish".into());
    h.st.archive.note_query = Some((chat.clone(), "zebrafish".into()));
    let shown = |h: &H| h.st.rects.iter().filter(|r| r.0.starts_with("note-hit:")).map(|r| r.0.clone()).collect::<Vec<_>>();
    h.settle("the first page", |h| h.rect("search-more").is_some());
    let first = shown(&h);
    assert_eq!(first.len(), LIMIT);
    assert!(h.has_part(&format!("{total} found")), "{:?}", h.text);
    // the wheel over the hits, down to their end, brings the pages that are left
    for _ in 0..200 {
        let at = h.rect_starting("note-hit:").map(|_| h.rect("search-box").unwrap().center() + Vec2::new(0.0, 90.0)).unwrap();
        h.frame(vec![Event::PointerMoved(at), wheel(-40.0)]);
        if shown(&h).len() == total {
            break;
        }
    }
    h.frame(vec![]);
    let all = shown(&h);
    assert_eq!(all.len(), total);
    assert_eq!(all[..LIMIT], first[..], "the rows shown stay");
    // another text starts at the first page again
    h.st.archive.search = "zebra".into();
    h.st.archive.note_query = Some((chat.clone(), "zebra".into()));
    h.frame(vec![]);
    assert_eq!(shown(&h).len(), LIMIT);
}

// spec: CHAT-400, CHAT-414
#[test]
fn chat_400_the_consent_prompt_asks_for_the_sentence_and_allow_waits_until_it_is_typed() {
    use super::archive::state::{Prompt, Then};
    let mut h = H::demo("chat-prompt", Some(DEV));
    h.settle("the header", |h| h.has("Development"));
    let chat = h.chat.clone().unwrap();
    h.st.archive.prompt = Some(Prompt { account: chat.account.clone(), typed: String::new(), then: Some(Then::Auto(chat.clone())) });
    h.settle("the prompt", |h| h.has("SAVED CHATS ARE STORED AS PLAIN TEXT IN YOUR VAULT") && h.rect("prompt-allow").is_some());
    assert!(h.has(super::archive::consent::phrase()), "{:?}", h.text);
    let asks = h.click("prompt-allow");
    assert!(asks.is_empty() && h.st.archive.prompt.is_some(), "the button waits for the sentence: {asks:?}");
    h.st.archive.prompt.as_mut().unwrap().typed = super::archive::consent::phrase().into();
    h.frame(vec![]);
    let asks = h.click("prompt-allow");
    assert!(asks.iter().any(|k| matches!(k, Ask::Consent { account, typed, then: Some(Then::Auto(c)) } if *account == chat.account && typed == super::archive::consent::phrase() && *c == chat)), "{asks:?}");
    assert!(h.st.archive.prompt.is_none());
    // Cancel drops it
    h.st.archive.prompt = Some(Prompt { account: chat.account.clone(), typed: String::new(), then: None });
    h.settle("the prompt", |h| h.rect("prompt-cancel").is_some());
    assert!(h.click("prompt-cancel").is_empty());
    assert!(h.st.archive.prompt.is_none());
}

// spec: CHAT-403
#[test]
fn chat_403_the_line_after_a_save_links_the_note_and_can_be_dismissed() {
    let mut h = H::demo("chat-saved-line", Some(DEV));
    h.settle("the header", |h| h.has("Development"));
    let note = std::path::Path::new("Chat").join("x").join("2027-01.md");
    h.st.archive.saved = Some((note.clone(), "Saved 1 message as Chat/x/2027-01".into()));
    h.settle("the line", |h| h.rect("saved-open").is_some());
    assert!(h.has("Saved 1 message as Chat/x/2027-01") && h.has("Open 2027-01"), "{:?}", h.text);
    let asks = h.click("saved-open");
    assert!(asks.contains(&Ask::OpenNote(note)), "{asks:?}");
    h.click("saved-dismiss");
    assert!(h.st.archive.saved.is_none());
}

// spec: CHAT-414
#[test]
fn chat_414_a_right_click_on_the_text_of_a_message_opens_its_menu_and_copy_text_copies_it() {
    let mut h = H::demo("chat-menu-text", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    h.settle_pictures();
    let a = h.event_id(&TimelineId::room(DEV), said("Back from lunch"));
    // the text is on the last line of the message: its labels are not selectable, so they pass the click on
    for _ in 0..8 {
        let r = h.rect(&format!("item:{a}")).unwrap();
        h.click_at(Pos2::new(r.left() + 60.0, r.bottom() - 24.0), PointerButton::Secondary, Modifiers::NONE);
        if h.rect(&format!("menu-copy:{a}")).is_some() {
            break;
        }
        h.frame(vec![]);
    }
    assert!(h.rect(&format!("menu-copy:{a}")).is_some(), "the menu opened: {:?}", h.text);
    h.click(&format!("menu-copy:{a}"));
    assert_eq!(h.copied.as_deref(), Some("Back from lunch."));
}

fn many_rooms(s: &Script, n: usize) {
    let mut rooms: Vec<RoomSummary> = (0..n).map(|i| super::rooms::room(&format!("!r{i:03}"), &format!("Room {i:03}"), RoomKind::Room, 1000 - i as i64)).collect();
    rooms.push(super::rooms::room("!cafe", "Café Plaudern", RoomKind::Room, 1));
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(rooms)]));
}

fn key(k: egui::Key) -> Event {
    Event::Key { key: k, physical_key: Some(k), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

fn wheel(dy: f32) -> Event {
    Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: Vec2::new(0.0, dy), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }
}

// spec: CHAT-160
#[test]
fn chat_160_the_room_list_of_a_big_account_scrolls() {
    let (mut h, s) = H::scripted("chat-scroll");
    h.chat = None;
    many_rooms(&s, 300);
    h.frame(vec![]);
    h.frame(vec![]);
    let (first, last) = ("room:!r000", "room:!cafe");
    let (top0, last0) = (h.rect(first).unwrap().top(), h.rect(last).unwrap().top());
    assert!(last0 > 4000.0, "the end of 300 rooms is below the window: {last0}");
    // the wheel over the list moves it
    h.frame(vec![Event::PointerMoved(Pos2::new(100.0, 300.0))]);
    for _ in 0..30 {
        h.frame(vec![wheel(-40.0)]);
    }
    let (top1, last1) = (h.rect(first).unwrap().top(), h.rect(last).unwrap().top());
    assert!(top1 < top0 - 500.0 && last1 < last0 - 500.0, "scrolled: {top0} -> {top1}, {last0} -> {last1}");
}

// spec: CHAT-160
#[test]
fn chat_160_the_filter_narrows_the_rooms_by_name_ignoring_case_and_accents_escape_clears_it_and_slash_focuses_it() {
    let (mut h, s) = H::scripted("chat-filter");
    h.chat = None;
    many_rooms(&s, 40);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.rect("room:!r007").is_some() && h.rect("room:!cafe").is_some());
    // nothing has the keyboard: "/" goes to the filter and is not typed into it
    h.frame(vec![key(egui::Key::Slash), Event::Text("/".into())]);
    h.frame(vec![Event::Text("CAFE".into())]);
    h.frame(vec![]);
    assert_eq!(h.st.view.filter, "CAFE");
    assert!(h.rect("room:!cafe").is_some() && h.rect("room:!r007").is_none(), "{:?}", h.text);
    assert!(h.has("# Café Plaudern"));
    // a name that matches several, a name that matches none
    h.st.view.filter = "room 03".into();
    h.frame(vec![]);
    assert!(h.rect("room:!r030").is_some() && h.rect("room:!r039").is_some() && h.rect("room:!r007").is_none() && h.rect("room:!cafe").is_none());
    h.st.view.filter = "zzz".into();
    h.frame(vec![]);
    assert!(h.has("No room matches."), "{:?}", h.text);
    // Escape in the field clears it
    h.click("rooms-filter");
    h.frame(vec![key(egui::Key::Escape)]);
    h.frame(vec![]);
    assert_eq!(h.st.view.filter, "");
    assert!(h.rect("room:!r007").is_some());
    // a click on a found room opens it, like without the filter
    h.st.view.filter = "cafe".into();
    h.frame(vec![]);
    let asks = h.click("room:!cafe");
    assert_eq!(asks, [Ask::Open { chat: ChatRef { account: h.entries[0].id.clone(), room: "!cafe".into() }, new_tab: false }]);
}

// spec: CHAT-160
#[test]
fn chat_160_the_sidebar_pane_has_the_same_filter_and_scrolls() {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let (mut st, s) = super::state::testing::state_with("ada");
    st.set_ctx(&ctx);
    let entries = [st.accounts[0].entry.clone()];
    let mut rooms: Vec<RoomSummary> = (0..200).map(|i| super::rooms::room(&format!("!r{i:03}"), &format!("Room {i:03}"), RoomKind::Room, 1000 - i as i64)).collect();
    rooms.push(super::rooms::room("!ben", "Bénédicte", RoomKind::Direct, 1));
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(rooms)]));
    st.poll();
    let (mut pane, mut t) = (ChatPane::default(), 0.0);
    pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![]);
    let rect = |pane: &ChatPane, k: &str| pane.rects.iter().find(|r| r.0 == k).map(|r| r.1);
    let (before, end) = (rect(&pane, "room:!r000").unwrap().top(), rect(&pane, "room:!r199").unwrap().top());
    assert!(end > 900.0, "the end is below the pane: {end}");
    pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![Event::PointerMoved(Pos2::new(100.0, 400.0))]);
    for _ in 0..20 {
        pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![wheel(-40.0)]);
    }
    assert!(rect(&pane, "room:!r000").unwrap().top() < before - 500.0, "the pane scrolled");
    // the filter
    pane.filter = "BENEDICTE".into();
    pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![]);
    let (_, text) = pane_frame(&ctx, &mut t, &mut pane, &mut st, &entries, vec![]);
    assert!(text.iter().any(|s| s == "@ Bénédicte") && rect(&pane, "room:!r000").is_none(), "{text:?}");
    assert!(rect(&pane, "chatpane:filter").is_some());
}

// spec: CHAT-162
#[test]
fn chat_162_the_view_shows_the_room_list_and_the_chosen_room_and_a_click_switches_the_room() {
    let mut h = H::demo("chat-layout", Some(DEV));
    h.settle("the room and the list", |h| h.has("Merged. The release candidate is on its way.") && h.has_part("Direct messages"));
    assert!(h.has("# Development") && h.has("# Design") && h.has("Development"), "the list and the room side by side: {:?}", h.text);
    let (list, timeline) = (h.rect(&format!("room:{DEV}")).unwrap(), h.rect_starting("item:").unwrap());
    assert!(list.right() < timeline.left(), "the list is left of the timeline: {list:?} {timeline:?}");
    // a click on another room asks to show it in this view; Shift asks for a tab of its own
    let other = h.st.accounts[0].rooms.tree("").iter().flat_map(|g| g.rooms.clone()).find(|r| r != DEV).unwrap();
    let account = h.entries[0].id.clone();
    let asks = h.click(&format!("room:{other}"));
    assert_eq!(asks, [Ask::Open { chat: ChatRef { account: account.clone(), room: other.clone() }, new_tab: false }]);
    let asks = h.click_with(&format!("room:{other}"), PointerButton::Primary, Modifiers::SHIFT);
    assert_eq!(asks, [Ask::Open { chat: ChatRef { account, room: other.clone() }, new_tab: true }]);
    // the window switches the tab's room: the view then shows that room
    h.chat = Some(ChatRef { account: h.entries[0].id.clone(), room: other.clone() });
    h.settle("the other room", |h| !h.has("Merged. The release candidate is on its way.") && h.rect(&format!("room:{DEV}")).is_some());
    // no room chosen
    h.chat = None;
    h.frame(vec![]);
    assert!(h.has("Choose a room.") && h.rect(&format!("room:{DEV}")).is_some());
}

// spec: CHAT-161
#[test]
fn chat_161_save_to_vault_on_a_selected_message_saves_the_selection_and_on_another_only_that_message() {
    use super::archive::state::{Request, What};
    let mut h = H::demo("chat-save-selection", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    h.settle_pictures();
    let tl = TimelineId::room(DEV);
    let (a, b, outside) = (h.event_id(&tl, said("Back from lunch")), h.event_id(&tl, said("Merged")), h.event_id(&tl, said("Standup is at")));
    let chat = h.chat.clone().unwrap();
    h.click_until(&format!("item:{a}"), PointerButton::Primary, Modifiers::SHIFT, |h| h.st.archive.selection.contains_key(&chat));
    h.click_until(&format!("item:{b}"), PointerButton::Primary, Modifiers::SHIFT, |h| h.st.archive.selection.get(&chat).is_some_and(|s| s.to.is_some()));
    h.settle("the bar", |h| h.has("2 messages selected"));
    // inside the selection: the entry names it and saves the range
    h.click_until(&format!("item:{b}"), PointerButton::Secondary, Modifiers::NONE, |h| h.rect(&format!("menu-save:{b}")).is_some());
    assert!(h.has("Save 2 selected messages to vault"), "{:?}", h.text);
    let asks = h.click(&format!("menu-save:{b}"));
    assert!(asks.iter().any(|k| matches!(k, Ask::Archive(Request { what: What::Range { from, to }, in_thread: None, .. }) if *from == a && *to == b)), "{asks:?}");
    // outside it: that message alone, and the entry says so
    h.click_until(&format!("item:{outside}"), PointerButton::Secondary, Modifiers::NONE, |h| h.rect(&format!("menu-save:{outside}")).is_some());
    assert!(h.has("Save only this message to vault"), "{:?}", h.text);
    let asks = h.click(&format!("menu-save:{outside}"));
    assert!(asks.iter().any(|k| matches!(k, Ask::Archive(Request { what: What::Range { from, to }, .. }) if *from == outside && *to == outside)), "{asks:?}");
}

// spec: CHAT-162
#[test]
fn chat_162_with_a_thread_open_in_a_narrow_window_the_timeline_keeps_its_own_column() {
    let mut h = H::demo("chat-narrow", Some(DEV));
    h.width = 720.0;
    h.settle("the thread root", |h| h.rect(&format!("thread:{THREAD_ROOT}")).is_some());
    h.settle_pictures();
    h.click_until(&format!("thread:{THREAD_ROOT}"), PointerButton::Primary, Modifiers::NONE, |h| !h.st.open_threads.is_empty());
    h.settle("the replies", |h| h.has("Please also look at the cache keys."));
    let panel_left = h.rect("thread-close").unwrap().left();
    let list_right = h.rect("rooms-filter").unwrap().right();
    assert!(list_right < panel_left, "the list is left of the thread");
    let ids: Vec<String> = h.st.timeline(&h.entries[0].id, &TimelineId::room(DEV)).unwrap().events().map(|e| e.event_id.clone()).collect();
    let rects: Vec<(String, Rect)> = h.st.rects.iter().filter_map(|(k, r)| k.strip_prefix("item:").filter(|id| *id != THREAD_ROOT && ids.iter().any(|i| i == id)).map(|id| (id.to_string(), *r))).collect();
    assert!(rects.len() > 5, "the room's items are drawn: {}", rects.len());
    for (id, r) in rects {
        assert!(r.right() <= panel_left + 1.0 && r.left() >= list_right, "{id} is inside the timeline column ({list_right}..{panel_left}): {r:?}");
    }
    // the column keeps a usable width: the room's header and the thread share what the list leaves
    let timeline = panel_left - list_right;
    assert!(timeline >= 180.0, "{timeline}");
}

fn jump_chat(h: &H) -> ChatRef {
    h.chat.clone().unwrap()
}

fn paginations(s: &Script) -> usize {
    s.commands().iter().filter(|c| matches!(c, ChatCommand::Paginate(_))).count()
}

/// A scripted room `!a` with two messages and no older ones.
fn scripted_room(tag: &str) -> (H, Script) {
    let (mut h, s) = H::scripted(tag);
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![super::rooms::room("!a", "Room A", RoomKind::Room, 5)])]));
    h.st.open_room(&h.entries[0].id, "!a");
    s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Reset(vec![text_event("$5", 50, "five"), text_event("$6", 60, "six")])] });
    s.push(ChatUpdate::Pagination { id: TimelineId::room("!a"), state: Pagination::Done });
    h.frame(vec![]);
    (h, s)
}

// spec: CHAT-419
#[test]
fn chat_419_a_message_of_the_loaded_timeline_is_scrolled_to_and_highlighted_and_the_highlight_fades() {
    let (mut h, s) = scripted_room("chat-jump-loaded");
    let (chat, key) = (jump_chat(&h), (h.entries[0].id.clone(), TimelineId::room("!a")));
    h.st.jump_to(&chat, "$5", None);
    h.frame(vec![]);
    assert!(h.st.view.scroll_to.is_empty() && h.st.jumps.is_empty(), "the scroll was done in the frame that had the message");
    let hl = h.st.view.highlight.clone().expect("highlighted");
    assert_eq!((hl.key, hl.event.as_str()), (key, "$5"));
    assert!(hl.since.is_some(), "the fade started when it was drawn");
    assert_eq!(paginations(&s), 0, "nothing older was asked for");
    assert!(h.st.messages.is_empty());
    // it fades and goes
    h.t += 10.0;
    h.frame(vec![]);
    assert!(h.st.view.highlight.is_none());
    assert!(super::jump::highlight_strength(0.0) == 1.0 && super::jump::highlight_strength(2.0) < 1.0 && super::jump::highlight_strength(3.5) == 0.0);
}

// spec: CHAT-419
#[test]
fn chat_419_a_message_that_is_not_loaded_asks_for_older_pages_and_is_scrolled_to_when_it_arrives() {
    let (mut h, s) = H::scripted("chat-jump-pages");
    let tl = TimelineId::room("!a");
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![super::rooms::room("!a", "Room A", RoomKind::Room, 5)])]));
    h.st.open_room(&h.entries[0].id, "!a");
    s.push(ChatUpdate::Timeline { id: tl.clone(), diffs: vec![TimelineDiff::Reset(vec![text_event("$5", 50, "five"), text_event("$6", 60, "six")])] });
    s.push(ChatUpdate::Pagination { id: tl.clone(), state: Pagination::Loading });
    let chat = jump_chat(&h);
    h.st.jump_to(&chat, "$1", None);
    h.frame(vec![]);
    assert_eq!(paginations(&s), 0, "a page is on its way");
    s.push(ChatUpdate::Timeline { id: tl.clone(), diffs: vec![TimelineDiff::Prepend(vec![text_event("$3", 30, "three"), text_event("$4", 40, "four")])] });
    s.push(ChatUpdate::Pagination { id: tl.clone(), state: Pagination::Idle });
    h.frame(vec![]);
    assert_eq!(paginations(&s), 1, "not in it: the next page is asked for");
    assert!(h.st.view.highlight.is_none());
    s.push(ChatUpdate::Timeline { id: tl.clone(), diffs: vec![TimelineDiff::Prepend(vec![text_event("$1", 10, "one"), text_event("$2", 20, "two")])] });
    s.push(ChatUpdate::Pagination { id: tl, state: Pagination::Idle });
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.st.view.highlight.as_ref().map(|x| x.event.as_str()), Some("$1"));
    assert!(h.st.jumps.is_empty() && h.st.view.scroll_to.is_empty() && h.st.messages.is_empty());
}

// spec: CHAT-419
#[test]
fn chat_419_a_message_that_is_not_found_says_so_at_the_start_of_the_history_and_after_the_page_limit() {
    // the start of the history
    let (mut h, s) = scripted_room("chat-jump-start");
    let chat = jump_chat(&h);
    h.st.jump_to(&chat, "$nothing", None);
    h.frame(vec![]);
    assert_eq!(paginations(&s), 0);
    assert_eq!(h.st.messages.len(), 1, "{:?}", h.st.messages);
    assert!(h.st.messages[0].contains("not loaded") && h.st.jumps.is_empty() && h.st.view.highlight.is_none());
    // a history that never ends: a bounded number of pages
    let (mut h, s) = H::scripted("chat-jump-limit");
    let tl = TimelineId::room("!a");
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![super::rooms::room("!a", "Room A", RoomKind::Room, 5)])]));
    h.st.open_room(&h.entries[0].id, "!a");
    s.push(ChatUpdate::Timeline { id: tl.clone(), diffs: vec![TimelineDiff::Reset(vec![text_event("$5", 50, "five")])] });
    s.push(ChatUpdate::Pagination { id: tl.clone(), state: Pagination::Idle });
    let chat = jump_chat(&h);
    h.st.jump_to(&chat, "$nothing", None);
    for n in 0..super::jump::MAX_PAGES + 3 {
        h.frame(vec![]);
        if !h.st.messages.is_empty() {
            break;
        }
        s.push(ChatUpdate::Timeline { id: tl.clone(), diffs: vec![TimelineDiff::Prepend(vec![text_event(&format!("$p{n}"), 1, "older")])] });
        s.push(ChatUpdate::Pagination { id: tl.clone(), state: Pagination::Idle });
    }
    // (the view itself asks for one more page at the top of a timeline that has none on its way)
    let asked = paginations(&s);
    assert!((super::jump::MAX_PAGES as usize..=super::jump::MAX_PAGES as usize + 1).contains(&asked), "{asked}");
    assert!(h.st.messages.iter().any(|m| m.contains("not loaded")) && h.st.jumps.is_empty());
}

// spec: CHAT-419
#[test]
fn chat_419_a_reply_of_a_thread_opens_the_thread_and_scrolls_there_and_the_room_search_routes_through_it() {
    let mut h = H::demo("chat-jump-thread", Some(DEV));
    h.settle("the room", |h| h.has("Merged. The release candidate is on its way."));
    assert!(h.st.open_threads.is_empty());
    let chat = jump_chat(&h);
    let reply = fake::FakeData::demo(1_800_000_000).events[DEV].iter().find(|e| e.thread_root.is_some()).unwrap().event_id.clone();
    h.st.jump_to(&chat, &reply, Some(THREAD_ROOT));
    assert_eq!(h.st.open_threads.get(&(chat.account.clone(), DEV.into())).map(String::as_str), Some(THREAD_ROOT));
    h.settle("the highlight in the thread", |h| h.st.view.highlight.as_ref().is_some_and(|x| x.event == reply));
    assert_eq!(h.st.view.highlight.as_ref().unwrap().key.1, TimelineId::thread(DEV, THREAD_ROOT));
    assert!(h.st.view.scroll_to.is_empty());
    // a hit of the room's own search: the same request, and the room is asked for
    let mut h = H::demo("chat-jump-search", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    h.click("room-menu");
    h.click("menu-search");
    h.st.archive.search = "release candidate".into();
    h.settle("a hit", |h| h.rect_starting("hit:").is_some());
    let key = h.st.rects.iter().rev().find(|r| r.0.starts_with("hit:")).unwrap().0.clone();
    let event = key.trim_start_matches("hit:").to_string();
    let asks = h.click(&key);
    assert!(asks.iter().any(|k| matches!(k, Ask::Open { chat, new_tab: false } if chat.room == DEV)), "{asks:?}");
    h.settle("the message is highlighted", |h| h.st.view.highlight.as_ref().is_some_and(|x| x.event == event));
}

/// The seven pictures of a comparison, for the tests of the dialogs.
fn seven_pictures() -> Vec<super::trust::Emoji> {
    ["Dog", "Key", "Rose", "Guitar", "Mushroom", "Pin", "Lock"].iter().map(|n| super::trust::Emoji { symbol: "*".into(), name: (*n).into() }).collect()
}

/// A tab on a scripted account whose device is `trust`, with one room `!a` and one message that cannot be read.
fn trusting(tag: &str, trust: TrustState, reason: UtdReason) -> (H, Script) {
    let (mut h, s) = H::scripted(tag);
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![super::rooms::room("!a", "Room A", RoomKind::Room, 5)])]));
    s.push(ChatUpdate::Account(AccountInfo { display_name: "Ada".into(), sync: SyncState::Syncing, trust, ..Default::default() }));
    h.frame(vec![]);
    let event = TimelineItem::Event(Box::new(EventItem {
        content: Content::Undecryptable(reason),
        ..match super::timeline::text_event("$u", 60, "x") {
            TimelineItem::Event(e) => *e,
            TimelineItem::DayDivider(_) => unreachable!(),
        }
    }));
    s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Reset(vec![event])] });
    s.push(ChatUpdate::Pagination { id: TimelineId::room("!a"), state: Pagination::Done });
    h.frame(vec![]);
    (h, s)
}

fn trust_commands(s: &Script) -> Vec<super::trust::TrustCmd> {
    s.commands().into_iter().filter_map(|c| if let ChatCommand::Trust(t) = c { Some(t) } else { None }).collect()
}

// spec: CHAT-301, CHAT-302
#[test]
fn chat_301_a_device_that_is_not_verified_shows_a_banner_with_two_ways_and_the_comparison_of_seven_pictures() {
    use super::trust::{Dialog, TrustCmd, TrustUpdate, Verify};
    let (mut h, s) = trusting("chat-trust-banner", TrustState::Unverified, UtdReason::MissingKeys);
    assert!(h.has_part("This device is not verified. Until it is") && h.rect("banner-verify").is_some() && h.rect("banner-recovery").is_some(), "{:?}", h.text);
    h.click("banner-verify");
    assert_eq!(h.st.accounts[0].trust.dialog, Dialog::Choose);
    assert_eq!(trust_commands(&s), [TrustCmd::ListDevices], "the devices are asked for when the dialog opens");
    assert!(h.has("Verify this device") && h.has("Use another device") && h.has("Enter recovery key or passphrase"), "{:?}", h.text);
    // cancelling closes it without asking anything
    h.click("verify-cancel");
    assert_eq!(h.st.accounts[0].trust.dialog, Dialog::None);
    h.click("banner-verify");
    h.click("verify-other");
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(trust_commands(&s).last(), Some(&TrustCmd::Request { device: None }));
    assert!(matches!(h.st.accounts[0].trust.verify, Verify::Waiting { .. }) && h.has("Verify with another device"), "{:?}", h.text);
    // the pictures: seven, with their names; "They match" confirms
    s.push(ChatUpdate::Trust(TrustUpdate::Verify(Verify::Emoji { device: "Phone (ADAPHONE)".into(), emoji: seven_pictures() })));
    h.frame(vec![]);
    h.frame(vec![]);
    for name in ["Dog", "Key", "Rose", "Guitar", "Mushroom", "Pin", "Lock"] {
        assert!(h.has(name), "{name}: {:?}", h.text);
    }
    assert!(h.has_part("Compare these pictures with the ones on Phone (ADAPHONE)"));
    h.click("verify-match");
    assert_eq!(trust_commands(&s).last(), Some(&TrustCmd::Confirm));
    s.push(ChatUpdate::Trust(TrustUpdate::Verify(Verify::Confirmed)));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_part("Waiting for the other device to confirm") && h.rect("verify-stop").is_some());
    s.push(ChatUpdate::Trust(TrustUpdate::Verify(Verify::Done)));
    s.push(ChatUpdate::Account(AccountInfo { display_name: "Ada".into(), sync: SyncState::Syncing, trust: TrustState::Verified, ..Default::default() }));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_part("This device is verified: it can read") && h.rect("verify-close").is_some());
    assert!(h.rect("banner-verify").is_none() || h.has_part("Done."), "the banner is gone once the device is verified");
    h.click("verify-close");
    assert_eq!(h.st.accounts[0].trust.verify, Verify::Idle);
    assert!(h.rect("banner-verify").is_none() && !h.has_part("This device is not verified"), "{:?}", h.text);
}

// spec: CHAT-302
#[test]
fn chat_302_a_mismatch_and_a_cancel_are_sent_and_the_end_is_told_with_its_reason() {
    use super::trust::{TrustCmd, TrustUpdate, Verify};
    let (mut h, s) = trusting("chat-trust-mismatch", TrustState::Unverified, UtdReason::MissingKeys);
    s.push(ChatUpdate::Trust(TrustUpdate::Verify(Verify::Emoji { device: "Phone".into(), emoji: seven_pictures() })));
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("verify-mismatch");
    assert_eq!(trust_commands(&s).last(), Some(&TrustCmd::Mismatch));
    s.push(ChatUpdate::Trust(TrustUpdate::Verify(Verify::Cancelled { reason: "the pictures did not match".into() })));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("The verification stopped: the pictures did not match"), "{:?}", h.text);
    h.click("verify-close");
    assert_eq!(h.st.accounts[0].trust.verify, Verify::Idle);
    // a request that is waiting for the other device can be cancelled
    s.push(ChatUpdate::Trust(TrustUpdate::Verify(Verify::Waiting { device: "your other device".into() })));
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("verify-stop");
    assert_eq!(trust_commands(&s).last(), Some(&TrustCmd::Cancel));
}

// spec: CHAT-303
#[test]
fn chat_303_a_request_of_another_device_pops_a_dialog_up_that_accepts_or_declines() {
    use super::trust::{TrustCmd, TrustUpdate, Verify};
    // a device that is verified already gets the dialog too: the person may have asked on the other device
    let (mut h, s) = trusting("chat-trust-incoming", TrustState::Verified, UtdReason::Unknown);
    assert!(h.rect("verify-accept").is_none());
    s.push(ChatUpdate::Trust(TrustUpdate::Verify(Verify::Incoming { device: "Phone (ADAPHONE)".into() })));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("Verify with another device") && h.has_part("Phone (ADAPHONE) wants to verify this device. Accept only if you started this yourself."), "{:?} {:?} {:?}", h.text, h.st.accounts[0].trust, h.st.rects);
    h.click("verify-accept");
    assert_eq!(trust_commands(&s).last(), Some(&TrustCmd::Accept));
    s.push(ChatUpdate::Trust(TrustUpdate::Verify(Verify::Incoming { device: "Phone (ADAPHONE)".into() })));
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("verify-decline");
    assert_eq!(trust_commands(&s).last(), Some(&TrustCmd::Cancel));
}

// spec: CHAT-305, CHAT-306, CHAT-307, CHAT-005
#[test]
fn chat_305_the_recovery_key_is_typed_in_a_masked_field_sent_once_forgotten_and_a_wrong_one_is_told_in_words() {
    use super::trust::{Dialog, Recover, TrustCmd, TrustUpdate};
    let (mut h, s) = trusting("chat-trust-recovery", TrustState::Unverified, UtdReason::Historical);
    h.click("banner-recovery");
    assert_eq!(h.st.accounts[0].trust.dialog, Dialog::Recovery);
    assert!(h.has("Enter recovery key or passphrase") && h.has_part("Shale does not keep it"));
    // nothing typed: Recover cannot be clicked
    let go = h.rect("recovery-go").unwrap().center();
    h.click_at(go, PointerButton::Primary, Modifiers::NONE);
    assert!(trust_commands(&s).iter().all(|c| !matches!(c, TrustCmd::Recover(_))));
    // type: the field shows no text
    let field = h.rect("recovery-field").unwrap().center();
    h.click_at(field, PointerButton::Primary, Modifiers::NONE);
    h.frame(vec![Event::Text(" EsDm 0Ke9 Y123 ".into())]);
    h.frame(vec![]);
    assert_eq!(h.st.accounts[0].trust.typed.expose(), " EsDm 0Ke9 Y123 ");
    assert!(!h.has_part("EsDm") && !h.has_part("0Ke9"), "the key is masked: {:?}", h.text);
    h.click("recovery-go");
    let sent: Vec<TrustCmd> = trust_commands(&s).into_iter().filter(|c| matches!(c, TrustCmd::Recover(_))).collect();
    assert_eq!(sent.len(), 1);
    assert!(matches!(&sent[0], TrustCmd::Recover(k) if k.expose() == "EsDm 0Ke9 Y123"), "trimmed");
    assert!(h.st.accounts[0].trust.typed.is_empty(), "the field is empty once the key is sent");
    assert!(!format!("{:?}", s.commands()).contains("EsDm"), "the logged commands do not show the key");
    assert!(h.st.accounts[0].trust.recover.busy() && h.has("Checking the key…"), "{:?}", h.text);
    // a wrong key: told in words, the dialog stays for another try
    s.push(ChatUpdate::Trust(TrustUpdate::Recover(Recover::Failed("This is not the recovery key or passphrase of this account. Nothing was changed.".into()))));
    h.frame(vec![]);
    assert!(h.has_part("This is not the recovery key or passphrase of this account. Nothing was changed.") && h.rect("recovery-go").is_some());
    // the rooms are restored with their progress, then it is done and the dialog closes
    s.push(ChatUpdate::Trust(TrustUpdate::Recover(Recover::Restoring { done: 1, total: 3 })));
    h.frame(vec![]);
    assert!(h.has("Restoring the keys of older messages… (1 of 3 rooms)"), "{:?}", h.text);
    s.push(ChatUpdate::Trust(TrustUpdate::Recover(Recover::Done)));
    h.frame(vec![]);
    assert_eq!(h.st.accounts[0].trust.dialog, Dialog::None);
    assert!(h.rect("recovery-go").is_none());
    // Cancel closes and forgets what was typed
    h.click("banner-recovery");
    h.click_at(h.rect("recovery-field").unwrap().center(), PointerButton::Primary, Modifiers::NONE);
    h.frame(vec![Event::Text("half a key".into())]);
    h.click("recovery-cancel");
    assert!(h.st.accounts[0].trust.typed.is_empty() && h.st.accounts[0].trust.dialog == Dialog::None);
}

// spec: CHAT-310, CHAT-311
#[test]
fn chat_311_a_message_that_cannot_be_read_says_why_and_offers_what_helps() {
    use super::trust::Dialog;
    let cases = [
        (TrustState::Unverified, UtdReason::Historical, Some(Dialog::Recovery)),
        (TrustState::NeedsRecoveryKey, UtdReason::Historical, Some(Dialog::Recovery)),
        (TrustState::Unverified, UtdReason::WithheldUnverified, Some(Dialog::Choose)),
        (TrustState::Unverified, UtdReason::MissingKeys, Some(Dialog::Choose)),
        (TrustState::Verified, UtdReason::MissingKeys, None),
        (TrustState::Unverified, UtdReason::NoBackup, None),
        (TrustState::Unverified, UtdReason::SentBeforeJoin, None),
        (TrustState::Unverified, UtdReason::UnverifiedSender, None),
        (TrustState::Unverified, UtdReason::Withheld, None),
        (TrustState::Unverified, UtdReason::Unknown, None),
    ];
    for (i, (trust, reason, opens)) in cases.into_iter().enumerate() {
        let (mut h, _s) = trusting(&format!("chat-utd-{i}"), trust, reason);
        assert!(h.has(reason.text()), "{reason:?}: {:?}", h.text);
        match opens {
            None => assert!(h.rect_starting("utd-help:").is_none(), "{trust:?} {reason:?}: no button"),
            Some(dialog) => {
                let key = h.st.rects.iter().find(|r| r.0.starts_with("utd-help:")).map(|r| r.0.clone()).unwrap_or_else(|| panic!("{trust:?} {reason:?}: a button; {:?}", h.text));
                h.click(&key);
                assert_eq!(h.st.accounts[0].trust.dialog, dialog, "{trust:?} {reason:?}");
            }
        }
    }
}

// spec: CHAT-310
#[test]
fn chat_310_every_reason_has_its_own_words_and_the_help_follows_the_device() {
    use super::UtdHelp;
    let all = [UtdReason::MissingKeys, UtdReason::Historical, UtdReason::NoBackup, UtdReason::SentBeforeJoin, UtdReason::UnverifiedSender, UtdReason::WithheldUnverified, UtdReason::Withheld, UtdReason::Unknown];
    let mut texts: Vec<&str> = all.iter().map(|r| r.text()).collect();
    texts.sort();
    texts.dedup();
    assert_eq!(texts.len(), all.len(), "each reason says something of its own");
    assert!(texts.iter().all(|t| t.starts_with("Unable to decrypt")));
    assert_eq!(UtdReason::Historical.help(TrustState::Unverified), Some(UtdHelp::RecoveryKey));
    assert_eq!(UtdReason::MissingKeys.help(TrustState::Unverified), Some(UtdHelp::Verify));
    assert_eq!(UtdReason::MissingKeys.help(TrustState::NeedsRecoveryKey), None);
    assert_eq!(UtdReason::NoBackup.help(TrustState::Unverified), None);
}

// spec: CHAT-011, CHAT-300, CHAT-301, CHAT-308
#[test]
fn chat_300_settings_say_what_the_state_means_the_backup_and_the_devices_and_offer_the_ways() {
    use super::trust::{BackupStatus, DeviceRow, Dialog, TrustCmd, TrustUpdate};
    /// The trust section of the settings, one frame at a time.
    struct Settings {
        ctx: egui::Context,
        t: f64,
        st: ChatState,
        entry: ChatAccountEntry,
        rects: Vec<(String, Rect)>,
        text: Vec<String>,
    }
    impl Settings {
        fn frame(&mut self, events: Vec<Event>) {
            self.t += 0.05;
            self.st.poll();
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 900.0))), time: Some(self.t), events, ..Default::default() };
            let (st, entry, rects) = (&mut self.st, &self.entry, &mut self.rects);
            rects.clear();
            let mut out = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| super::trust_ui::settings(ui, st, entry, rects));
            });
            out.textures_delta.clear();
            self.text.clear();
            for sh in &out.shapes {
                collect_text(&sh.shape, &mut self.text);
            }
        }
        fn has(&self, part: &str) -> bool {
            self.text.iter().any(|t| t.contains(part))
        }
        fn click(&mut self, key: &str) {
            let p = self.rects.iter().find(|r| r.0 == key).unwrap_or_else(|| panic!("no {key}: {:?}", self.rects.iter().map(|r| &r.0).collect::<Vec<_>>())).1.center();
            let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(p)]);
            self.frame(vec![b(true)]);
            self.frame(vec![b(false)]);
        }
    }
    let (st, s) = super::state::testing::state_with("ada");
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    st.set_ctx(&ctx);
    let entry = st.accounts[0].entry.clone();
    let mut w = Settings { ctx, t: 0.0, st, entry, rects: vec![], text: vec![] };
    let info = |trust, backup| ChatUpdate::Account(AccountInfo { display_name: "Ada".into(), sync: SyncState::Syncing, trust, backup, ..Default::default() });
    s.push(info(TrustState::Unverified, BackupStatus::Unknown));
    w.frame(vec![]);
    assert!(w.has("This device is not verified") && w.has("Key backup: not used by this device yet"), "{:?}", w.text);
    w.click("verify:matrix:@ada:x");
    assert_eq!(w.st.accounts[0].trust.dialog, Dialog::Choose);
    w.st.accounts[0].trust.dialog = Dialog::None;
    w.click("recovery:matrix:@ada:x");
    assert_eq!(w.st.accounts[0].trust.dialog, Dialog::Recovery);
    // the devices, with their trust, and a refresh
    assert!(w.has("Not loaded yet."));
    s.push(ChatUpdate::Trust(TrustUpdate::Devices(vec![DeviceRow { id: "D1".into(), name: "Laptop".into(), verified: false, this: true }, DeviceRow { id: "D2".into(), name: String::new(), verified: true, this: false }])));
    w.frame(vec![]);
    assert!(w.has("Laptop (D1) (this device)") && w.has("D2") && w.has("not verified") && w.has("verified"), "{:?}", w.text);
    w.click("devices-refresh:matrix:@ada:x");
    assert_eq!(trust_commands(&s).last(), Some(&TrustCmd::ListDevices));
    // restoring: its progress; verified with the backup on: nothing is left to ask for
    s.push(info(TrustState::Verified, BackupStatus::Restoring));
    w.frame(vec![]);
    assert!(w.has("This device is verified") && w.has("Key backup: restoring the keys of older messages"), "{:?}", w.text);
    assert!(w.rects.iter().all(|r| !r.0.starts_with("verify:")), "a verified device needs no verification");
    s.push(info(TrustState::Verified, BackupStatus::On));
    w.frame(vec![]);
    assert!(w.has("Key backup: on") && w.rects.iter().all(|r| !r.0.starts_with("recovery:")), "{:?}", w.text);
    // a device that is verified but lacks the keys is told so, and only the recovery key is offered
    s.push(info(TrustState::NeedsRecoveryKey, BackupStatus::Unknown));
    w.frame(vec![]);
    assert!(w.has("Enter the recovery key to read them") && w.rects.iter().all(|r| !r.0.starts_with("verify:")) && w.rects.iter().any(|r| r.0.starts_with("recovery:")));
}

/// A tap of a key: pressed in one frame and released in the next (a key that is still down counts as repeating).
fn tap(h: &mut H, key: egui::Key, modifiers: Modifiers) {
    for pressed in [true, false] {
        h.frame(vec![Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }]);
    }
}

/// What a real Ctrl+Enter is on Linux and Windows: ctrl and command (on macOS cmd and command).
fn ctrl() -> Modifiers {
    Modifiers { ctrl: true, command: true, ..Modifiers::NONE }
}

/// The bodies of the messages that the made-up source echoed into the made-up room.
fn echoed(h: &H) -> Vec<String> {
    let id = &h.entries[0].id;
    h.st.timeline(id, &TimelineId::room(DEV)).unwrap().events().filter(|e| e.event_id.starts_with("$sent-")).filter_map(|e| if let Content::Message(m) = &e.content { Some(m.body.clone()) } else { None }).collect()
}

/// The room of the made-up account with its box focused.
fn demo_box(tag: &str) -> H {
    let mut h = H::demo(tag, Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way.") && h.rect("composer").is_some());
    // (the panel under the timeline finds its height in a few frames: a click must not miss the field while it moves)
    let last = std::cell::Cell::new(None);
    h.settle("the box stands still", |h| {
        let now = h.rect("composer");
        let still = now.is_some() && last.get() == now;
        last.set(now);
        still
    });
    h.click("composer");
    let id = egui::Id::unique(("chat-composer-field", &h.chat.as_ref().unwrap().account, &h.chat.as_ref().unwrap().room, &None::<String>));
    assert!(h.ctx.memory(|m| m.has_focus(id)), "a click on the field gives it the focus: {:?} {:?}", h.rect("composer"), h.ctx.memory(|m| m.focused()));
    h
}

// spec: CHAT-502
#[test]
fn chat_502_a_room_has_a_box_under_its_timeline_and_a_blank_message_is_not_sent() {
    let mut h = demo_box("chat-502");
    let chat = h.chat.clone().unwrap();
    // under the timeline: every item that is drawn ends above it
    let field = h.rect("composer").unwrap();
    let items: Vec<Rect> = h.st.rects.iter().filter(|r| r.0.starts_with("item:")).map(|r| r.1).collect();
    assert!(!items.is_empty() && items.iter().all(|r| r.max.y <= field.min.y + 1.0), "the timeline is above the box: {items:?} {field:?}");
    assert!(h.rect("composer-send").is_some() && h.rect("composer-preview-toggle").is_some() && h.rect("composer-off").is_none());
    // nothing typed: Send does nothing, and neither does the key
    h.click("composer-send");
    h.click("composer");
    tap(&mut h, egui::Key::Enter, ctrl());
    h.frame(vec![]);
    assert!(echoed(&h).is_empty());
    // only white space: the key is taken and nothing is sent, the text stays
    h.frame(vec![Event::Text("   ".into())]);
    tap(&mut h, egui::Key::Enter, ctrl());
    h.frame(vec![]);
    assert!(echoed(&h).is_empty() && h.st.composer.text(&chat) == "   ", "{:?}", h.st.composer.text(&chat));
    h.click("composer-send");
    assert!(echoed(&h).is_empty(), "a blank message is never sent");
    // a message: Send sends it, the made-up source echoes it into the timeline, the box is empty again
    h.st.composer.draft(&chat).text.clear();
    h.click("composer");
    h.frame(vec![Event::Text("hello **there**".into())]);
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("composer-send");
    h.settle("the echo", |h| !echoed(h).is_empty());
    assert_eq!(echoed(&h), ["hello **there**"]);
    assert_eq!(h.st.composer.text(&chat), "");
    h.settle("the echo is drawn", |h| h.has("hello there"));
    // the draft is kept per room while the app runs: another room has its own
    let other = ChatRef { account: chat.account.clone(), room: "!design:demo.test".into() };
    h.click("composer");
    h.frame(vec![Event::Text("half a thought".into())]);
    assert_eq!((h.st.composer.text(&chat), h.st.composer.text(&other)), ("half a thought", ""));
    h.chat = Some(other.clone());
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&other), "");
    h.chat = Some(chat.clone());
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "half a thought", "the draft is still there");
}

// spec: CHAT-502, CHAT-514
#[test]
fn chat_502_the_box_of_a_real_account_is_off_until_the_encryption_state_is_known_and_then_sends_what_the_source_is_given() {
    let (mut h, script) = H::scripted("chat-502-real");
    let room = |encryption| RoomSummary { encryption, ..super::rooms::room("!a", "A", RoomKind::Room, 0) };
    script.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(room(Encryption::Unknown))]));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_part("whether the room is encrypted"), "the reason is in words: {:?}", h.text);
    assert!(h.rect("composer-off").is_some() && h.rect("composer").is_none() && h.rect("composer-send").is_none());
    // nothing is sent while it is off, even if something tried: the text is not taken out of the box
    let chat = h.chat.clone().unwrap();
    h.st.composer.draft(&chat).text = "secret".into();
    assert!(!h.st.send_message(&chat) && h.st.hold.is_empty(), "the box is off");
    assert_eq!(h.st.composer.text(&chat), "secret", "and the text stays where it is");
    // known: the box is on, and a message is given to the source
    script.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(room(Encryption::Encrypted))]));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.rect("composer").is_some() && h.rect("composer-off").is_none());
}

// spec: CHAT-507, CHAT-506
#[test]
fn chat_507_preview_toggles_and_follows_the_text() {
    let mut h = demo_box("chat-507");
    // on by default, and empty while nothing is typed
    assert!(h.rect("composer-preview").is_none());
    h.frame(vec![Event::Text("**bold** [x](javascript:alert(1)) ![[Private/Secret]]".into())]);
    h.frame(vec![]);
    // what other clients will show: the link as text, the embed as its name
    assert!(h.has("bold x Secret") && h.rect("composer-preview").is_some(), "{:?}", h.text);
    // it follows each keystroke
    h.frame(vec![Event::Text(" and more".into())]);
    h.frame(vec![]);
    assert!(h.has("bold x Secret and more"), "{:?}", h.text);
    // the toggle below the field switches it off and on again
    h.click("composer-preview-toggle");
    assert!(h.rect("composer-preview").is_none() && !h.has_part("bold x Secret"), "{:?}", h.text);
    h.click("composer-preview-toggle");
    assert!(h.has("bold x Secret and more"));
    // a table is drawn as a grid by the same drawing as a received one (CHAT-506)
    let chat = h.chat.clone().unwrap();
    h.st.composer.draft(&chat).text = "| a | b |\n|---|---|\n| 1 | 2 |".into();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("a") && h.has("b") && h.has("1") && h.has("2"), "{:?}", h.text);
    // a long text is not converted on every key
    h.st.composer.draft(&chat).text = "x".repeat(super::composer::preview::LONG + 1);
    h.frame(vec![]);
    assert!(h.has("Preview off for long text"), "{:?}", h.text);
    // the setting decides where a box starts: off
    let mut h = H::demo("chat-507-off", Some(DEV));
    h.st.composer.settings.preview = false;
    h.settle("the box", |h| h.rect("composer").is_some());
    let chat = h.chat.clone().unwrap();
    h.st.composer.draft(&chat).text = "some **text**".into();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.rect("composer-preview").is_none() && !h.has("some text"), "{:?}", h.text);
    h.click("composer-preview-toggle");
    assert!(h.has("some text"), "switched on in this box: {:?}", h.text);
}

// spec: CHAT-508
#[test]
fn chat_508_the_hint_names_the_sending_key() {
    use super::composer::SendKey;
    let mut h = demo_box("chat-508");
    let mac = cfg!(target_os = "macos");
    assert!(h.has(&SendKey::CtrlEnter.hint(mac)), "{:?}", h.text);
    // Enter adds a line, Ctrl+Enter sends
    h.frame(vec![Event::Text("first".into())]);
    tap(&mut h, egui::Key::Enter, Modifiers::NONE);
    h.frame(vec![Event::Text("second".into())]);
    h.frame(vec![]);
    let chat = h.chat.clone().unwrap();
    assert_eq!(h.st.composer.text(&chat), "first\nsecond");
    assert!(echoed(&h).is_empty());
    tap(&mut h, egui::Key::Enter, ctrl());
    h.settle("the echo", |h| !echoed(h).is_empty());
    assert_eq!(echoed(&h), ["first\nsecond"]);
    assert_eq!(h.st.composer.text(&chat), "", "the key that sent did not add a line");
    // the other setting: Enter sends, Shift+Enter adds a line
    h.st.composer.settings.send_key = SendKey::Enter;
    h.frame(vec![]);
    assert!(h.has(&SendKey::Enter.hint(mac)) && !h.has(&SendKey::CtrlEnter.hint(mac)), "{:?}", h.text);
    h.frame(vec![Event::Text("one".into())]);
    tap(&mut h, egui::Key::Enter, Modifiers::SHIFT);
    h.frame(vec![Event::Text("two".into())]);
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "one\ntwo");
    tap(&mut h, egui::Key::Enter, Modifiers::NONE);
    h.settle("the second echo", |h| echoed(h).len() == 2);
    assert_eq!(echoed(&h)[1], "one\ntwo");
    // while an input method composes, Enter does not send
    h.frame(vec![Event::Text("kana".into())]);
    h.frame(vec![Event::Ime(egui::ImeEvent::Preedit { text: "k".into(), active_range_chars: None }), key(egui::Key::Enter)]);
    h.frame(vec![]);
    assert_eq!(echoed(&h).len(), 2, "the candidate list's Enter is not a send");
}

/// The `Send` commands that a scripted source was given, in order: the texts.
fn sent_texts(s: &Script) -> Vec<String> {
    s.commands().into_iter().filter_map(|c| if let ChatCommand::Send { message, .. } = c { Some(message.body) } else { None }).collect()
}

/// A scripted room with its encryption state set, an account that is syncing and a box with this text typed.
fn written(tag: &str, encryption: Encryption, text: &str) -> (H, Script) {
    let (mut h, s) = scripted_room(tag);
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { encryption, ..super::rooms::room("!a", "Room A", RoomKind::Room, 5) })]));
    s.push(ChatUpdate::Account(AccountInfo { sync: SyncState::Syncing, trust: TrustState::Verified, ..Default::default() }));
    h.frame(vec![]);
    let chat = h.chat.clone().unwrap();
    h.st.composer.draft(&chat).text = text.into();
    h.settle_box();
    (h, s)
}

// spec: CHAT-509
#[test]
fn chat_509_a_message_is_held_with_undo_and_send_now_and_goes_to_the_source_after_its_time_in_order() {
    let (mut h, s) = written("chat-509-hold", Encryption::Encrypted, "first");
    h.st.composer.settings.undo_seconds = 5;
    let chat = h.chat.clone().unwrap();
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    // held: nothing went to the source, the line says so, the box is empty
    assert!(sent_texts(&s).is_empty() && h.st.hold.len() == 1 && h.st.composer.text(&chat).is_empty());
    assert!(h.has("Sending in 5 s…") && h.rect("hold-undo:0").is_some() && h.rect("hold-now:0").is_some(), "{:?}", h.text);
    // time passes, not enough
    h.t += 3.0;
    h.frame(vec![]);
    assert!(sent_texts(&s).is_empty() && h.has("Sending in 2 s…"), "{:?}", h.text);
    // Undo: the text is back in the box, and nothing ever leaves
    h.click("hold-undo:0");
    assert_eq!(h.st.composer.text(&chat), "first");
    assert!(h.st.hold.is_empty() && !h.has_part("Sending in"));
    h.t += 60.0;
    h.frame(vec![]);
    assert!(sent_texts(&s).is_empty(), "an undone message never leaves");
    // two messages leave in the order they were typed, at their time
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    h.st.composer.draft(&chat).text = "second".into();
    h.frame(vec![]);
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    assert_eq!(h.st.hold.len(), 2);
    h.t += 10.0;
    h.frame(vec![]);
    assert_eq!(sent_texts(&s), ["first", "second"]);
    assert!(h.st.hold.is_empty());
    // Send now ends the hold early
    h.st.composer.draft(&chat).text = "third".into();
    h.frame(vec![]);
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    h.click("hold-now:0");
    assert_eq!(sent_texts(&s), ["first", "second", "third"]);
    // a held message of another room shows with that room's name while this one is open
    let other = ChatRef { account: chat.account.clone(), room: "!b".into() };
    h.st.hold.push(super::composer::hold::Held { chat: other, message: Outgoing { body: "elsewhere".into(), html: None }, text: "elsewhere".into(), edit: None, reply: None, thread: None, encrypted: true, due: h.t + 30.0 });
    h.frame(vec![]);
    assert!(h.has_part("(to !b)"), "{:?}", h.text);
}

// spec: CHAT-509, CHAT-514
#[test]
fn chat_509_a_held_message_that_cannot_be_handed_over_goes_back_to_the_box_with_the_reason() {
    let (mut h, s) = written("chat-509-back", Encryption::Encrypted, "keep me");
    h.st.composer.settings.undo_seconds = 5;
    let chat = h.chat.clone().unwrap();
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    // the room is not encrypted any more when the time is up: it is not sent, and the reason is in words
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { encryption: Encryption::Plain, ..super::rooms::room("!a", "Room A", RoomKind::Room, 5) })]));
    h.t += 10.0;
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(sent_texts(&s).is_empty(), "not sent: {:?}", s.commands());
    assert_eq!(h.st.composer.text(&chat), "keep me");
    assert!(h.st.messages.iter().any(|m| m.starts_with("The room is no longer encrypted.") && m.ends_with("back in the box.")), "{:?}", h.st.messages);
    // the account's client is gone: back too
    h.st.messages.clear();
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { encryption: Encryption::Encrypted, ..super::rooms::room("!a", "Room A", RoomKind::Room, 5) })]));
    h.settle_box();
    h.st.composer.settings.undo_seconds = 5;
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    h.st.accounts[0].problem = Some("gone".into());
    h.t += 10.0;
    h.st.clock = h.t;
    h.st.tick_hold();
    assert!(sent_texts(&s).is_empty() && h.st.composer.text(&chat) == "keep me", "{:?}", h.st.composer.text(&chat));
    assert!(h.st.messages.iter().any(|m| m.starts_with("This account is not connected.")), "{:?}", h.st.messages);
    // the send queue refuses it (the update of the real source): back in the box as well
    h.st.accounts[0].problem = None;
    h.st.composer.draft(&chat).text.clear();
    s.push(ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: "refused".into(), html: None }, why: "The room is gone.".into() });
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "refused");
}

// spec: CHAT-509
#[test]
fn chat_509_closing_the_window_with_held_messages_asks_and_discard_sends_nothing() {
    let (mut h, s) = written("chat-509-quit", Encryption::Encrypted, "x");
    h.st.composer.settings.undo_seconds = 5;
    // nothing held: the window may close
    assert!(h.st.close_requested());
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    assert!(!h.st.close_requested(), "a held message: the question first");
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("1 message is waiting to be sent.") && h.rect("quit-send").is_some() && h.rect("quit-discard").is_some() && h.rect("quit-cancel").is_some(), "{:?}", h.text);
    // Cancel stays
    h.click("quit-cancel");
    assert_eq!(h.st.hold.len(), 1);
    assert!(!h.st.close_requested());
    h.frame(vec![]);
    h.frame(vec![]);
    // Discard drops it and the window may close
    h.click("quit-discard");
    assert!(h.st.hold.is_empty() && h.st.close_requested());
    h.t += 60.0;
    h.frame(vec![]);
    assert!(sent_texts(&s).is_empty(), "a discarded message never leaves");
    // Send now hands it over at once
    h.st.quit = Default::default();
    let chat = h.chat.clone().unwrap();
    h.st.composer.draft(&chat).text = "y".into();
    h.frame(vec![]);
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    assert!(!h.st.close_requested());
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("quit-send");
    assert_eq!(sent_texts(&s), ["y"]);
    assert!(h.st.close_requested());
    // it closes when the client says the message is in its stored send queue, not before
    h.frame(vec![]);
    assert!(!h.st.may_close(), "the message is not confirmed yet");
    s.push(ChatUpdate::Queued { room: "!a".into() });
    h.frame(vec![]);
    assert!(h.st.may_close(), "the send queue has it");
    // the fallback: no answer within the time
    h.st.accounts[0].in_flight = 1;
    assert!(!h.st.may_close());
    h.t += super::composer::hold::LEAVE_AFTER + 1.0;
    h.st.clock = h.t;
    assert!(h.st.may_close(), "after the fallback time the window closes anyway");
}

// spec: CHAT-509, CHAT-575
#[test]
fn chat_509_an_account_that_drops_out_of_the_settings_does_not_lose_its_held_messages_and_says_so() {
    let (mut h, s) = written("chat-509-signout", Encryption::Encrypted, "kept for the account");
    h.st.composer.settings.undo_seconds = 5;
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    assert_eq!(h.st.hold.len(), 1);
    h.st.sync_accounts(&[]);
    assert!(h.st.hold.is_empty(), "it left the hold");
    // (it used to be discarded with "N held messages were discarded": the list also shrinks when the settings file is edited, damaged or rolled back)
    assert!(h.st.messages.iter().any(|m| m.contains("1 message for") && m.contains("was not sent: this account is not in the settings any more")), "{:?}", h.st.messages);
    assert!(!h.st.messages.iter().any(|m| m.contains("discarded")), "{:?}", h.st.messages);
    assert_eq!(h.st.waiting_entries().len(), 1, "it waits, and is shown");
    h.t += 60.0;
    h.st.clock = h.t;
    h.st.tick_hold();
    assert!(sent_texts(&s).is_empty(), "nothing is sent by itself");
}

/// An own message that has not reached the server.
fn local_echo(id: &str, state: SendState) -> TimelineItem {
    let TimelineItem::Event(e) = text_event(id, 70, "mine") else { unreachable!() };
    TimelineItem::Event(Box::new(EventItem { own: true, send: Some(state), ..*e }))
}

// spec: CHAT-510, CHAT-516, CHAT-511
#[test]
fn chat_510_a_message_in_flight_says_sending_a_failed_one_offers_retry_and_discard() {
    let (mut h, s) = written("chat-510", Encryption::Encrypted, "");
    let id = TimelineId::room("!a");
    let push = |diff| s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![diff] });
    // in flight: "Sending…", and Cancel takes it back
    push(TimelineDiff::Append(vec![local_echo("txn-1", SendState::Sending)]));
    h.frame(vec![]);
    assert!(h.has("Sending…") && h.rect("cancel:txn-1").is_some() && h.rect("retry:txn-1").is_none(), "{:?}", h.text);
    h.click("cancel:txn-1");
    assert!(s.commands().contains(&ChatCommand::Cancel { room: "!a".into(), item: "txn-1".into() }), "{:?}", s.commands());
    // waiting for the connection: Cancel too
    let at = h.st.timeline(&h.entries[0].id, &id).unwrap().items.len() - 1;
    push(TimelineDiff::Set { index: at, item: local_echo("txn-1", SendState::Waiting) });
    h.frame(vec![]);
    assert!(h.has("Waiting for the connection…") && h.rect("cancel:txn-1").is_some(), "{:?}", h.text);
    // failed: the reason, Retry and Discard; a trust problem names the person and offers the two ways on
    push(TimelineDiff::Set { index: at, item: local_echo("txn-1", SendState::Failed { why: "The room is gone.".into(), identities: Vec::new() }) });
    h.frame(vec![]);
    assert!(h.has("Not sent: The room is gone.") && h.rect("retry:txn-1").is_some() && h.rect("discard:txn-1").is_some() && h.rect("withdraw:txn-1").is_none(), "{:?}", h.text);
    h.click("retry:txn-1");
    assert!(s.commands().contains(&ChatCommand::Retry { room: "!a".into(), item: "txn-1".into() }));
    h.click("discard:txn-1");
    assert_eq!(s.commands().iter().filter(|c| matches!(c, ChatCommand::Cancel { .. })).count(), 2, "Discard is the same abort");
    push(TimelineDiff::Set { index: at, item: local_echo("txn-1", SendState::Failed { why: "@bob:x has changed their identity.".into(), identities: vec!["@bob:x".into()] }) });
    h.frame(vec![]);
    // nothing is done before the person confirms, and the question names the person
    h.click("withdraw:txn-1");
    assert!(!s.commands().iter().any(|c| matches!(c, ChatCommand::ResolveIdentity { .. })));
    h.frame(vec![]);
    assert!(h.has_part("You verified @bob:x") && h.rect("identity-confirm").is_some(), "{:?}", h.text);
    h.click("identity-cancel");
    assert!(!s.commands().iter().any(|c| matches!(c, ChatCommand::ResolveIdentity { .. })), "cancelled: nothing is done");
    h.click("pin:txn-1");
    h.frame(vec![]);
    assert!(h.has_part("@bob:x has changed their identity"), "{:?}", h.text);
    h.click("identity-confirm");
    assert!(s.commands().contains(&ChatCommand::ResolveIdentity { user: "@bob:x".into(), action: IdentityAction::Pin }), "{:?}", s.commands());
    // two people named (#919): each has a pair of buttons that says whose, and the click asks about that person
    push(TimelineDiff::Set { index: at, item: local_echo("txn-1", SendState::Failed { why: "@bob:x, @eve:x have a device.".into(), identities: vec!["@bob:x".into(), "@eve:x".into()] }) });
    h.frame(vec![]);
    assert!(h.rect("withdraw @bob:x:txn-1").is_some() && h.rect("withdraw @eve:x:txn-1").is_some() && h.rect("withdraw:txn-1").is_none(), "{:?}", h.text);
    h.click("withdraw @eve:x:txn-1");
    h.frame(vec![]);
    assert!(h.has_part("You verified @eve:x"), "{:?}", h.text);
    h.click("identity-cancel");
    // the server has it: the remote echo replaces the local one, with no state and an event id
    let TimelineItem::Event(real) = text_event("$real:x", 70, "mine") else { unreachable!() };
    push(TimelineDiff::Set { index: at, item: TimelineItem::Event(Box::new(EventItem { own: true, ..*real })) });
    h.frame(vec![]);
    assert!(!h.has_part("Not sent") && h.rect("retry:txn-1").is_none() && h.rect("item:$real:x").is_some());
}

// spec: CHAT-514
#[test]
fn chat_514_an_unencrypted_room_has_a_warning_in_the_box_and_an_encrypted_one_has_none() {
    let (h, _s) = written("chat-514-plain", Encryption::Plain, "x");
    assert!(h.has("This room is not encrypted. The server and its administrators can read what you send."), "{:?}", h.text);
    assert!(h.rect("composer-unencrypted").is_some() && h.rect("composer-encrypted").is_none());
    assert!(h.has("🔓 Send"), "the Send button carries the open lock: {:?}", h.text);
    let (h, _s) = written("chat-514-enc", Encryption::Encrypted, "x");
    assert!(!h.has_part("not encrypted") && h.rect("composer-unencrypted").is_none());
    assert!(h.rect("composer-encrypted").is_some() && h.has_part("Encrypted") && h.has("Send"), "{:?}", h.text);
}

// spec: CHAT-515
#[test]
fn chat_515_an_unverified_device_sends_with_the_banner_and_the_hint() {
    let (mut h, s) = written("chat-515", Encryption::Encrypted, "hello");
    // the device is not verified: the banner of CHAT-301 stays, the box says what others see, and it still sends
    s.push(ChatUpdate::Account(AccountInfo { sync: SyncState::Syncing, trust: TrustState::Unverified, ..Default::default() }));
    h.frame(vec![]);
    assert!(h.has("This device is not verified: other people see a warning on your messages."), "{:?}", h.text);
    assert!(h.has_part("not verified"), "the banner of CHAT-301 stays");
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    assert_eq!(sent_texts(&s), ["hello"], "an unverified device may send (undo window of the harness: 0)");
    // sending starts no verification, creates no keys and no backup
    assert!(s.commands().iter().all(|c| !matches!(c, ChatCommand::Trust(_))), "{:?}", s.commands());
    // the hint is gone on a verified device, and the switch of CHAT-516 adds its own line
    s.push(ChatUpdate::Account(AccountInfo { sync: SyncState::Syncing, trust: TrustState::Verified, ..Default::default() }));
    h.frame(vec![]);
    assert!(!h.has_part("other people see a warning"));
    h.st.composer.settings.exclude_insecure = true;
    h.frame(vec![]);
    assert!(h.has("Devices that are not cross-signed cannot read your messages."), "{:?}", h.text);
}

// spec: CHAT-517
#[test]
fn chat_517_a_room_is_marked_read_only_when_open_focused_and_at_its_end() {
    let reads = |s: &Script| s.commands().into_iter().filter_map(|c| if let ChatCommand::MarkRead { room, public } = c { Some((room, public)) } else { None }).collect::<Vec<_>>();
    // off (the default): never
    let (mut h, s) = scripted_room("chat-517-off");
    for _ in 0..5 {
        h.t += 1.0;
        h.frame(vec![]);
    }
    assert!(reads(&s).is_empty(), "off sends none: {:?}", s.commands());
    // private: once the room has been shown at its end for 2 s, once per message
    let (mut h, s) = scripted_room("chat-517-private");
    h.st.composer.settings.receipts = ReceiptMode::Private;
    h.frame(vec![]);
    assert!(reads(&s).is_empty(), "not at once");
    h.t += 2.5;
    h.frame(vec![]);
    assert_eq!(reads(&s), [("!a".to_string(), false)]);
    h.t += 5.0;
    h.frame(vec![]);
    assert_eq!(reads(&s).len(), 1, "once for this message");
    // public is the other kind; a window without the focus sends none
    let (mut h, s) = scripted_room("chat-517-public");
    h.st.composer.settings.receipts = ReceiptMode::Public;
    h.st.window_focused = false;
    h.frame(vec![]);
    h.t += 5.0;
    h.frame(vec![]);
    assert!(reads(&s).is_empty(), "the window has no focus");
    h.st.window_focused = true;
    h.frame(vec![]);
    h.t += 2.5;
    h.frame(vec![]);
    assert_eq!(reads(&s), [("!a".to_string(), true)]);
    // no room in front: none
    let (mut h, s) = scripted_room("chat-517-none");
    h.st.composer.settings.receipts = ReceiptMode::Private;
    h.chat = None;
    for _ in 0..4 {
        h.t += 2.0;
        h.frame(vec![]);
    }
    assert!(reads(&s).is_empty());
}

// spec: CHAT-518
#[test]
fn chat_518_typing_in_the_box_sends_a_notice_only_when_the_setting_is_on() {
    let typing = |s: &Script| s.commands().into_iter().filter_map(|c| if let ChatCommand::Typing { on, .. } = c { Some(on) } else { None }).collect::<Vec<_>>();
    // off: no notice, not even an end
    let (mut h, s) = written("chat-518-off", Encryption::Encrypted, "");
    h.click("composer");
    h.frame(vec![Event::Text("hello".into())]);
    h.frame(vec![]);
    assert!(typing(&s).is_empty(), "{:?}", s.commands());
    // on: the first key starts one, the idle box ends it
    let (mut h, s) = written("chat-518-on", Encryption::Encrypted, "");
    h.st.composer.settings.typing = true;
    h.click("composer");
    h.frame(vec![Event::Text("hello".into())]);
    assert_eq!(typing(&s), [true]);
    h.t += 6.0;
    h.frame(vec![]);
    assert_eq!(typing(&s), [true, false]);
}

/// Select the whole text of the box (Ctrl+A).
fn select_all(h: &mut H) {
    tap(h, egui::Key::A, ctrl());
    h.frame(vec![]);
}

// spec: CHAT-519
#[test]
fn chat_519_the_picker_inserts_at_the_cursor() {
    let mut h = demo_box("chat-519");
    let chat = h.chat.clone().unwrap();
    h.frame(vec![Event::Text("hello world".into())]);
    tap(&mut h, egui::Key::Home, Modifiers::NONE);
    for _ in 0..5 {
        tap(&mut h, egui::Key::ArrowRight, Modifiers::NONE);
    }
    // the button opens the picker, which has the search field and the emoji of the groups
    h.click("composer-emoji");
    h.settle("the picker", |h| h.rect("emoji-search").is_some());
    assert!(h.rect("emoji-grinning").is_some(), "{:?} {:?}", h.st.rects.iter().map(|r| &r.0).collect::<Vec<_>>(), h.text);
    assert!(h.has("Smileys & emotion"), "{:?}", h.text);
    // a click puts the emoji at the cursor (the field no longer has the keyboard), and the popup stays open
    h.click("emoji-grinning");
    assert_eq!(h.st.composer.text(&chat), "hello😀 world");
    assert!(h.rect("emoji-search").is_some(), "the picker stays open");
    assert!(h.has("Recently used"), "the emoji used comes first: {:?}", h.text);
    // the next one goes behind the first
    h.click("emoji-joy");
    assert_eq!(h.st.composer.text(&chat), "hello😀😂 world");
    // search by shortcode, Enter takes the first match
    h.click("emoji-search");
    h.frame(vec![Event::Text("rocket".into())]);
    h.frame(vec![]);
    assert!(h.has("Found for “rocket”"), "{:?}", h.text);
    tap(&mut h, egui::Key::Enter, Modifiers::NONE);
    assert_eq!(h.st.composer.text(&chat), "hello😀😂🚀 world");
    assert_eq!(h.st.composer.picker.recent().iter().map(|e| e.as_str()).collect::<Vec<_>>(), ["🚀", "😂", "😀"]);
    assert!(echoed(&h).is_empty(), "nothing was sent");
    // a right click on an emoji with skin tones offers them
    h.click("emoji-search");
    tap(&mut h, egui::Key::A, ctrl());
    tap(&mut h, egui::Key::Backspace, Modifiers::NONE);
    h.frame(vec![]);
    let thumbs = emojis::get("👍").unwrap().shortcode().unwrap().to_string();
    h.frame(vec![Event::Text("thumbsup".into())]);
    h.frame(vec![]);
    h.settle("the found emoji", |h| h.rect(&format!("emoji-{thumbs}")).is_some());
    assert!(h.rect("emoji-search").is_some(), "the picker is still open before the right click");
    h.click_with(&format!("emoji-{thumbs}"), PointerButton::Secondary, Modifiers::NONE);
    assert!(h.rect("emoji-search").is_some(), "a right click does not close the picker: {:?}", h.text);
    h.settle("the tones", |h| h.rect("emoji-tone-3").is_some());
    h.click("emoji-tone-3");
    assert!(h.st.composer.text(&chat).contains("👍🏽"), "{:?}", h.st.composer.text(&chat));
    // Esc closes it
    tap(&mut h, egui::Key::Escape, Modifiers::NONE);
    h.settle("the picker closed", |h| h.rect("emoji-search").is_none());
    // a click outside closes it as well
    h.click("composer-emoji");
    h.settle("the picker opened again", |h| h.rect("emoji-search").is_some());
    h.click("composer-hint");
    h.settle("the picker closed by a click outside", |h| h.rect("emoji-search").is_none());
}

// spec: CHAT-520
#[test]
fn chat_520_typing_a_shortcode_in_the_box_puts_the_emoji_into_the_message() {
    let mut h = demo_box("chat-520");
    let chat = h.chat.clone().unwrap();
    h.frame(vec![Event::Text("done :tada".into())]);
    h.frame(vec![]);
    h.frame(vec![Event::Text(":".into())]);
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "done 🎉");
    // the list: Tab takes the first, and the cursor is behind it
    h.frame(vec![Event::Text(" :smil".into())]);
    h.frame(vec![]);
    h.frame(vec![]);
    tap(&mut h, egui::Key::Tab, Modifiers::NONE);
    assert_eq!(h.st.composer.text(&chat), "done 🎉 😄");
    h.frame(vec![Event::Text("!".into())]);
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "done 🎉 😄!");
    tap(&mut h, egui::Key::Enter, ctrl());
    h.settle("the echo", |h| !echoed(h).is_empty());
    assert_eq!(echoed(&h), ["done 🎉 😄!"], "the emoji is in the message, not the shortcode");
}

// spec: CHAT-522
#[test]
fn chat_522_the_buttons_and_the_keys_press_the_bar_on_the_text_of_the_box() {
    use super::composer::bar::Button;
    let mut h = demo_box("chat-522");
    let chat = h.chat.clone().unwrap();
    assert!(Button::ALL.iter().all(|b| h.rect(b.key()).is_some()), "every button is drawn: {:?}", h.st.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
    h.frame(vec![Event::Text("bold".into())]);
    select_all(&mut h);
    // a button wraps the selection, a second press unwraps it, and the box keeps the keyboard
    h.click("bar-bold");
    assert_eq!(h.st.composer.text(&chat), "**bold**");
    assert!(h.st.composer.focused, "the box has the keyboard again");
    h.click("bar-bold");
    assert_eq!(h.st.composer.text(&chat), "bold");
    // a key of the keymap presses a button (the window reads it, `Composer::press`)
    select_all(&mut h);
    h.st.composer.press(crate::keys::Action::CHAT_ITALIC);
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "*bold*");
    h.st.composer.press(crate::keys::Action::Save);
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "*bold*", "a key that is no button's does nothing");
    // the link: the address is selected, so typing replaces it
    h.st.composer.draft(&chat).text = "bold".into();
    h.frame(vec![]);
    select_all(&mut h);
    h.click("bar-link");
    assert_eq!(h.st.composer.text(&chat), "[bold](https://)");
    h.frame(vec![Event::Text("example.org".into())]);
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "[bold](example.org)");
    // without a selection the cursor goes between the markers, and typing is inside them
    h.st.composer.draft(&chat).text.clear();
    h.frame(vec![]);
    h.click("composer");
    h.click("bar-code");
    h.frame(vec![Event::Text("x".into())]);
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "`x`");
    // line buttons
    h.st.composer.draft(&chat).text = "one\ntwo".into();
    h.frame(vec![]);
    select_all(&mut h);
    h.click("bar-quote");
    assert_eq!(h.st.composer.text(&chat), "> one\n> two");
    // the tooltip names the key
    h.st.composer.shortcuts = vec![(Button::Bold, "Ctrl+B".into())];
    let p = h.rect("bar-bold").unwrap().center();
    h.frame(vec![Event::PointerMoved(p)]);
    h.settle("the tooltip", |h| h.has("Bold (Ctrl+B)"));
    h.frame(vec![Event::PointerGone]);
    h.frame(vec![]);
    // what is sent is the Markdown the bar wrote
    h.st.composer.draft(&chat).text = "**sent**".into();
    // (the panel under the timeline finds its new height in a few frames: a click must not miss the field)
    for _ in 0..5 {
        h.frame(vec![]);
    }
    h.click("composer");
    assert!(h.st.composer.focused, "the click gave the field the keyboard");
    tap(&mut h, egui::Key::Enter, ctrl());
    h.settle("the echo", |h| !echoed(h).is_empty());
    assert_eq!(echoed(&h), ["**sent**"]);
}

#[cfg(test)]
mod box_layout;
#[cfg(test)]
mod changes;
#[cfg(test)]
mod doubt;
#[cfg(test)]
mod files;
mod held;
#[cfg(test)]
mod links;
#[cfg(test)]
mod private;
#[cfg(test)]
mod waiting;
/// The timeline of `written`'s room with an own message, one of somebody else's and an own one that is a file.
fn with_own_messages(tag: &str, typed: &str) -> (H, Script) {
    let (mut h, s) = written(tag, Encryption::Encrypted, typed);
    let (TimelineItem::Event(mine), TimelineItem::Event(theirs)) = (text_event("$mine:x", 70, "my **old** words"), text_event("$theirs:x", 71, "their words")) else { unreachable!() };
    let mut file = EventItem { own: true, event_id: "$file:x".into(), ..(*mine).clone() };
    if let Content::Message(m) = &mut file.content {
        m.kind = MsgKind::File;
        m.attachment = Some(Attachment { name: "report.pdf".into(), mime: "application/pdf".into(), size: 10, source: MediaKey("mxc://demo.test/report".into()), thumbnail: None, width: 0, height: 0 });
    }
    let items = vec![TimelineItem::Event(Box::new(EventItem { own: true, ..*mine })), TimelineItem::Event(theirs), TimelineItem::Event(Box::new(file))];
    s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Append(items)] });
    h.settle_box();
    (h, s)
}

fn edits(s: &Script) -> Vec<(String, Outgoing)> {
    s.commands().into_iter().filter_map(|c| if let ChatCommand::Edit { item, message, .. } = c { Some((item, message)) } else { None }).collect()
}

/// Right-click a message until its menu has this entry.
fn open_menu(h: &mut H, id: &str, entry: &str) {
    h.click_until(&format!("item:{id}"), PointerButton::Secondary, Modifiers::NONE, |h| h.rect(&format!("{entry}:{id}")).is_some());
}

// spec: CHAT-533
#[test]
fn chat_533_only_own_editable_messages_offer_edit() {
    let (mut h, s) = with_own_messages("chat-533-menu", "");
    // an own text message: Edit and Delete
    open_menu(&mut h, "$mine:x", "menu-save");
    assert!(h.rect("menu-edit:$mine:x").is_some() && h.rect("menu-delete:$mine:x").is_some(), "{:?}", h.text);
    h.frame(vec![key(egui::Key::Escape)]);
    // somebody else's message: neither
    open_menu(&mut h, "$theirs:x", "menu-save");
    assert!(h.rect("menu-edit:$theirs:x").is_none() && h.rect("menu-delete:$theirs:x").is_none(), "{:?}", h.text);
    h.frame(vec![key(egui::Key::Escape)]);
    // an own file: it is deleted, not edited (CHAT-523)
    open_menu(&mut h, "$file:x", "menu-save");
    assert!(h.rect("menu-edit:$file:x").is_none() && h.rect("menu-delete:$file:x").is_some(), "{:?}", h.text);
    h.frame(vec![key(egui::Key::Escape)]);
    // a message not sent yet has no menu: it is cancelled
    s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Append(vec![local_echo("txn-9", SendState::Sending)])] });
    h.frame(vec![]);
    assert!(h.rect("cancel:txn-9").is_some());
}

// spec: CHAT-533, CHAT-509, CHAT-508
#[test]
fn chat_533_edit_puts_the_text_in_the_box_and_saves_it_through_the_hold_as_one_edit_command() {
    let (mut h, s) = with_own_messages("chat-533-box", "half a thought");
    let chat = h.chat.clone().unwrap();
    h.st.composer.settings.undo_seconds = 5;
    open_menu(&mut h, "$mine:x", "menu-edit");
    h.click("menu-edit:$mine:x");
    h.settle_box();
    // the box holds the message as typed, the strip and the line say what this is, and Send is Save
    assert_eq!(h.st.composer.text(&chat), "my **old** words");
    assert!(h.has_part("Editing your message") && h.has("Earlier versions stay visible to others") && h.has("Save") && !h.has("Send"), "{:?}", h.text);
    assert!(h.rect("edit-cancel").is_some());
    // an unchanged text sends nothing, and the parked text is back
    h.click("composer-send");
    h.settle_box();
    assert!(edits(&s).is_empty() && h.st.hold.is_empty() && h.st.composer.text(&chat) == "half a thought" && !h.has_part("Editing your message"), "{:?}", h.text);
    // Cancel ends the edit too
    open_menu(&mut h, "$mine:x", "menu-edit");
    h.click("menu-edit:$mine:x");
    h.settle_box();
    h.click("edit-cancel");
    h.settle_box();
    assert_eq!((h.st.composer.text(&chat), h.st.composer.editing(&chat).is_none()), ("half a thought", true));
    // a changed text is held like a new message ("Saving in 5 s…"), then goes as one Edit command with the HTML of the converter
    open_menu(&mut h, "$mine:x", "menu-edit");
    h.click("menu-edit:$mine:x");
    h.settle_box();
    h.st.composer.draft(&chat).text = "my **new** words".into();
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    assert!(edits(&s).is_empty() && h.has("Saving in 5 s…"), "held first: {:?}", h.text);
    assert_eq!(h.st.composer.text(&chat), "half a thought", "the parked text is back while the edit is held");
    h.t += 6.0;
    h.frame(vec![]);
    assert_eq!(edits(&s), [("$mine:x".to_string(), Outgoing { body: "my **new** words".into(), html: Some("<p>my <strong>new</strong> words</p>".into()) })]);
    assert!(sent_texts(&s).is_empty(), "an edit is no new message");
    // Undo of a held edit puts the box back in edit mode
    h.st.composer.draft(&chat).text.clear();
    open_menu(&mut h, "$mine:x", "menu-edit");
    h.click("menu-edit:$mine:x");
    h.st.composer.draft(&chat).text = "undone edit".into();
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    h.click("hold-undo:0");
    assert_eq!(h.st.composer.text(&chat), "undone edit");
    assert!(h.st.composer.editing(&chat).is_some_and(|e| e.event == "$mine:x"), "back in edit mode");
    // an edit that the source could not take comes back with its reason
    h.st.composer.cancel_edit(&chat);
    h.st.composer.draft(&chat).text.clear();
    s.push(ChatUpdate::EditNotSent { timeline: TimelineId::room("!a"), item: "$mine:x".into(), message: Outgoing { body: "lost edit".into(), html: None }, why: "The message could not be edited: gone.".into() });
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "lost edit");
    assert!(h.st.composer.editing(&chat).is_some() && h.st.messages.iter().any(|m| m.contains("could not be edited") && m.contains("Your edit is back in the box")), "{:?}", h.st.messages);
}

// spec: CHAT-533, CHAT-536
#[test]
fn chat_536_the_menu_in_the_thread_panel_offers_edit_which_opens_in_the_threads_box_and_a_refused_edit_returns_there() {
    let (mut h, s) = with_thread_open("chat-536-edit");
    let chat = h.chat.clone().unwrap();
    let thread_id = TimelineId::thread("!a", "$theirs:x");
    let thread = super::composer::BoxRef::thread(&chat, "$theirs:x");
    h.st.composer.settings.undo_seconds = 0;
    h.st.composer.draft(&chat).text = "typed in the room".into();
    // an own reply in the panel, and somebody else's
    let (TimelineItem::Event(mut mine), TimelineItem::Event(mut theirs)) = (text_event("$tmine:x", 80, "my *thread* reply"), text_event("$ttheirs:x", 81, "their reply")) else { unreachable!() };
    (mine.own, mine.thread_root) = (true, Some("$theirs:x".into()));
    theirs.thread_root = Some("$theirs:x".into());
    s.push(ChatUpdate::Timeline { id: thread_id.clone(), diffs: vec![TimelineDiff::Append(vec![TimelineItem::Event(mine), TimelineItem::Event(theirs)])] });
    h.frame(vec![]);
    // the menu offers Edit for the own reply only
    open_menu(&mut h, "$tmine:x", "menu-edit");
    assert!(h.rect("menu-edit:$tmine:x").is_some() && h.rect("menu-delete:$tmine:x").is_some(), "{:?}", h.text);
    h.click("menu-edit:$tmine:x");
    settle_thread_box(&mut h);
    // the edit is in the thread's box, and the room's draft is where it was
    assert_eq!((h.st.composer.text(&thread), h.st.composer.editing(&thread).map(|e| e.event.as_str()), h.st.composer.text(&chat), h.st.composer.editing(&chat).is_none()), ("my *thread* reply", Some("$tmine:x"), "typed in the room", true));
    assert!(h.rect("in-thread-edit-strip").is_some() && h.rect("edit-strip").is_none(), "{:?}", h.text);
    // saving gives one Edit command that names the thread's timeline
    h.st.composer.draft(&thread).text = "my *new* thread reply".into();
    settle_thread_box(&mut h);
    h.click("in-thread-composer-send");
    h.frame(vec![]);
    let sent: Vec<(TimelineId, String)> = s.commands().into_iter().filter_map(|c| if let ChatCommand::Edit { timeline, item, .. } = c { Some((timeline, item)) } else { None }).collect();
    assert_eq!(sent, [(thread_id.clone(), "$tmine:x".to_string())]);
    // an edit that the source refuses goes back to the thread's box, in edit mode, not to the room's
    s.push(ChatUpdate::EditNotSent { timeline: thread_id, item: "$tmine:x".into(), message: Outgoing { body: "lost thread edit".into(), html: None }, why: "The message could not be edited: gone.".into() });
    h.frame(vec![]);
    assert_eq!((h.st.composer.text(&thread), h.st.composer.editing(&thread).map(|e| e.event.as_str())), ("lost thread edit", Some("$tmine:x")));
    assert_eq!((h.st.composer.text(&chat), h.st.composer.editing(&chat).is_none()), ("typed in the room", true));
    // somebody else's reply has no Edit
    h.frame(vec![key(egui::Key::Escape)]);
    open_menu(&mut h, "$ttheirs:x", "menu-reply");
    assert!(h.rect("menu-edit:$ttheirs:x").is_none() && h.rect("menu-delete:$ttheirs:x").is_none(), "{:?}", h.text);
}

fn deletes(s: &Script) -> Vec<(String, Option<String>)> {
    s.commands().into_iter().filter_map(|c| if let ChatCommand::Delete { item, reason, .. } = c { Some((item, reason)) } else { None }).collect()
}

/// Open the menu of a message and choose Delete…, so the dialog is on the screen.
fn ask_delete(h: &mut H, id: &str) {
    open_menu(h, id, "menu-delete");
    h.click(&format!("menu-delete:{id}"));
    h.frame(vec![]);
    h.frame(vec![]);
}

// spec: CHAT-534
#[test]
fn chat_534_delete_asks_first_cancel_has_the_focus_and_the_item_says_deleting_until_the_sync_brings_the_redaction() {
    let (mut h, s) = with_own_messages("chat-534-dialog", "");
    // the dialog names the room and what is deleted where; nothing is sent yet
    ask_delete(&mut h, "$mine:x");
    assert!(h.has_part("Delete this message for everyone in Room A? Other clients will show it as deleted."), "{:?}", h.text);
    assert!(h.has_part("Copies that Shale cannot reach are listed below") && h.has_part("other chat clients") && h.rect("delete-reason").is_some());
    assert!(deletes(&s).is_empty());
    // Cancel has the focus: Enter closes the dialog and deletes nothing
    h.frame(vec![key(egui::Key::Enter)]);
    h.frame(vec![Event::Key { key: egui::Key::Enter, physical_key: Some(egui::Key::Enter), pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
    h.frame(vec![]);
    assert!(h.st.composer.delete.is_none() && deletes(&s).is_empty(), "{:?}", h.text);
    // with a reason, Delete sends the command and the item says "Deleting…"; no hold, and nothing in the archive's hands
    ask_delete(&mut h, "$mine:x");
    let reason = h.rect("delete-reason").unwrap().center();
    h.click_at(reason, PointerButton::Primary, Modifiers::NONE);
    h.frame(vec![Event::Text("posted by mistake".into())]);
    h.click("delete-confirm");
    assert_eq!(deletes(&s), [("$mine:x".to_string(), Some("posted by mistake".to_string()))]);
    h.frame(vec![]);
    assert!(h.has("Deleting…") && h.st.composer.delete.is_none(), "{:?}", h.text);
    assert!(!h.st.archive.follow.busy(), "the click purges nothing: the sync's redaction does (CHAT-438)");
    // a refusal says so in words and the message stays, without "Deleting…"
    s.push(ChatUpdate::DeleteFailed { room: "!a".into(), item: "$mine:x".into(), why: "The message could not be deleted: no right.".into() });
    h.frame(vec![]);
    assert!(!h.has("Deleting…") && h.st.messages.iter().any(|m| m.contains("could not be deleted")), "{:?}", h.st.messages);
    // the redaction that the sync brings turns the item into "Message deleted" and ends "Deleting…" for good
    ask_delete(&mut h, "$mine:x");
    h.click("delete-confirm");
    assert_eq!(deletes(&s).len(), 2);
    assert_eq!(deletes(&s)[1].1, None, "no reason typed: none sent");
    h.frame(vec![]);
    assert!(h.has("Deleting…"));
    let TimelineItem::Event(mut gone) = text_event("$mine:x", 70, "x") else { unreachable!() };
    gone.own = true;
    gone.content = Content::Redacted;
    let at = h.st.timeline(&h.entries[0].id, &TimelineId::room("!a")).unwrap().items.iter().position(|i| matches!(i, TimelineItem::Event(e) if e.event_id == "$mine:x")).unwrap();
    s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Set { index: at, item: TimelineItem::Event(gone) }] });
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("Message deleted") && !h.has("Deleting…") && h.st.composer.deleting.is_empty(), "{:?}", h.text);
    // a deletion that never comes back says so after two minutes, once, and the message is still there
    ask_delete(&mut h, "$file:x");
    h.click("delete-confirm");
    h.frame(vec![]);
    assert!(h.has("Deleting…"));
    h.t += 121.0;
    h.frame(vec![]);
    assert!(!h.has("Deleting…") && h.st.composer.deleting.is_empty());
    assert_eq!(h.st.messages.iter().filter(|m| m.contains("did not come back from the server")).count(), 1, "{:?}", h.st.messages);
}

fn replies(s: &Script) -> Vec<(TimelineId, String, Outgoing)> {
    s.commands().into_iter().filter_map(|c| if let ChatCommand::Reply { timeline, to, message } = c { Some((timeline, to, message)) } else { None }).collect()
}

fn thread_sends(s: &Script) -> Vec<(String, String, Outgoing)> {
    s.commands().into_iter().filter_map(|c| if let ChatCommand::SendThread { room, root, message } = c { Some((room, root, message)) } else { None }).collect()
}

fn reactions_sent(s: &Script) -> Vec<(TimelineId, String, String)> {
    s.commands().into_iter().filter_map(|c| if let ChatCommand::React { timeline, item, key } = c { Some((timeline, item, key)) } else { None }).collect()
}

// spec: CHAT-535, CHAT-509
#[test]
fn chat_535_a_message_has_reply_the_strip_names_it_and_the_reply_goes_as_a_reply_command_after_the_hold() {
    let (mut h, s) = with_own_messages("chat-535-reply", "half a thought");
    let chat = h.chat.clone().unwrap();
    h.st.composer.settings.undo_seconds = 5;
    // the menu of somebody else's message has Reply, Reply in thread and React…
    open_menu(&mut h, "$theirs:x", "menu-save");
    assert!(h.rect("menu-reply:$theirs:x").is_some() && h.rect("menu-reply-thread:$theirs:x").is_some() && h.rect("menu-react:$theirs:x").is_some(), "{:?}", h.text);
    h.click("menu-reply:$theirs:x");
    h.settle_box();
    // the strip names the sender and the first line, with a cross; the text of the box is not touched
    assert!(h.has_part("Replying to") && h.has_part("their words") && h.rect("reply-cancel").is_some(), "{:?}", h.text);
    assert_eq!(h.st.composer.text(&chat), "half a thought");
    // the cross drops it
    h.click("reply-cancel");
    h.settle_box();
    assert!(!h.has_part("Replying to") && h.st.composer.replying(&chat).is_none());
    // a reply is held like any message, and Undo gives the text and the strip back
    open_menu(&mut h, "$theirs:x", "menu-reply");
    h.click("menu-reply:$theirs:x");
    h.settle_box();
    h.click("composer-send");
    h.settle_box();
    assert!(replies(&s).is_empty() && sent_texts(&s).is_empty() && h.has("Sending in 5 s…") && !h.has_part("Replying to"), "{:?}", h.text);
    h.click("hold-undo:0");
    h.settle_box();
    assert!(h.has_part("Replying to") && h.st.composer.text(&chat) == "half a thought", "{:?}", h.text);
    // after its time it goes as one Reply command, in the room's timeline, with the text converted
    h.click("composer-send");
    h.settle_box();
    h.t += 6.0;
    h.frame(vec![]);
    assert_eq!(replies(&s), [(TimelineId::room("!a"), "$theirs:x".to_string(), Outgoing { body: "half a thought".into(), html: None })]);
    assert!(sent_texts(&s).is_empty(), "a reply is no plain message");
    assert!(h.st.composer.replying(&chat).is_none(), "the strip went with the message");
    // a reply that the queue could not take is back in the box with its strip and the reason
    s.push(ChatUpdate::NotSentIn { timeline: TimelineId::room("!a"), reply: Some("$theirs:x".into()), message: Outgoing { body: "lost reply".into(), html: None }, why: "The reply could not be queued: gone.".into() });
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "lost reply");
    assert!(h.st.composer.replying(&chat).is_some_and(|r| r.event == "$theirs:x" && r.preview == "their words"), "{:?}", h.st.composer.replying(&chat));
    assert!(h.st.messages.iter().any(|m| m.contains("could not be queued") && m.contains("Your message is back in the box")));
}

// spec: CHAT-535
#[test]
fn chat_535_a_deleted_or_unreadable_message_offers_no_reply() {
    let (mut h, s) = with_own_messages("chat-535-none", "");
    let TimelineItem::Event(mut gone) = text_event("$gone:x", 80, "x") else { unreachable!() };
    gone.content = Content::Redacted;
    let TimelineItem::Event(mut utd) = text_event("$utd:x", 81, "x") else { unreachable!() };
    utd.content = Content::Undecryptable(UtdReason::Unknown);
    s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Append(vec![TimelineItem::Event(gone), TimelineItem::Event(utd)])] });
    h.settle_box();
    for id in ["$gone:x", "$utd:x"] {
        open_menu(&mut h, id, "menu-save");
        assert!(h.rect(&format!("menu-reply:{id}")).is_none() && h.rect(&format!("menu-react:{id}")).is_none(), "{id}: {:?}", h.text);
        h.frame(vec![key(egui::Key::Escape)]);
    }
    // a message that is not sent yet has no menu at all
    s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Append(vec![local_echo("txn-7", SendState::Sending)])] });
    h.frame(vec![]);
    assert!(h.rect("menu-reply:txn-7").is_none());
}

/// Frames until the box of the thread's panel stands still (a click must not miss a button while it moves).
fn settle_thread_box(h: &mut H) {
    let mut last = None;
    for _ in 0..30 {
        h.frame(vec![]);
        let now = (h.rect("in-thread-composer-send"), h.rect("in-thread-composer"));
        if now.0.is_some() && last == Some(now) {
            return;
        }
        last = Some(now);
    }
    panic!("the thread's box never stood still");
}

/// The thread of `$theirs:x` of `with_own_messages`' room opened in its panel, with its root loaded.
fn with_thread_open(tag: &str) -> (H, Script) {
    let (mut h, s) = with_own_messages(tag, "");
    let account = h.entries[0].id.clone();
    h.st.open_thread(&account, "!a", "$theirs:x");
    let TimelineItem::Event(root) = text_event("$theirs:x", 71, "their words") else { unreachable!() };
    s.push(ChatUpdate::Timeline { id: TimelineId::thread("!a", "$theirs:x"), diffs: vec![TimelineDiff::Reset(vec![TimelineItem::Event(root)])] });
    h.settle("the thread's box", |h| h.rect("in-thread-composer-send").is_some() || h.rect("in-thread-composer-off").is_some());
    h.frame(vec![]);
    (h, s)
}

// spec: CHAT-536, CHAT-509
#[test]
fn chat_536_the_thread_panel_has_a_box_and_reply_in_thread_opens_it_for_the_message() {
    let (mut h, s) = with_own_messages("chat-536-panel", "typed in the room");
    let chat = h.chat.clone().unwrap();
    let account = chat.account.clone();
    // Reply in thread opens the panel for a message that has no thread, and asks for its timeline
    open_menu(&mut h, "$theirs:x", "menu-reply-thread");
    h.click("menu-reply-thread:$theirs:x");
    assert_eq!(h.st.open_threads.get(&(account.clone(), "!a".to_string())).map(String::as_str), Some("$theirs:x"));
    assert!(s.commands().contains(&ChatCommand::OpenThread { room: "!a".into(), root: "$theirs:x".into() }));
    let TimelineItem::Event(root) = text_event("$theirs:x", 71, "their words") else { unreachable!() };
    s.push(ChatUpdate::Timeline { id: TimelineId::thread("!a", "$theirs:x"), diffs: vec![TimelineDiff::Reset(vec![TimelineItem::Event(root)])] });
    settle_thread_box(&mut h);
    // it has a box of its own, and a draft of its own; the room's draft is not touched
    assert!(h.rect("in-thread-composer").is_some() && h.rect("composer").is_some());
    let thread = super::composer::BoxRef::thread(&chat, "$theirs:x");
    h.st.composer.draft(&thread).text = "a thread reply".into();
    settle_thread_box(&mut h);
    assert_eq!((h.st.composer.text(&thread), h.st.composer.text(&chat)), ("a thread reply", "typed in the room"));
    // sending goes through the thread's timeline: one SendThread command, not a message of the room
    h.click("in-thread-composer-send");
    h.frame(vec![]);
    assert_eq!(thread_sends(&s), [("!a".to_string(), "$theirs:x".to_string(), Outgoing { body: "a thread reply".into(), html: None })]);
    assert!(sent_texts(&s).is_empty() && h.st.composer.text(&thread).is_empty() && h.st.composer.text(&chat) == "typed in the room");
    // Reply inside the panel answers on the thread's timeline
    h.st.composer.begin_reply(&thread, super::composer::reply::ReplyOf { event: "$theirs:x".into(), sender: "Ben".into(), preview: "their words".into() });
    h.st.composer.draft(&thread).text = "answer in the thread".into();
    settle_thread_box(&mut h);
    h.click("in-thread-composer-send");
    h.frame(vec![]);
    assert_eq!(replies(&s), [(TimelineId::thread("!a", "$theirs:x"), "$theirs:x".to_string(), Outgoing { body: "answer in the thread".into(), html: None })]);
    // a thread reply that the queue could not take goes back to the thread's box, not the room's
    s.push(ChatUpdate::NotSentIn { timeline: TimelineId::thread("!a", "$theirs:x"), reply: None, message: Outgoing { body: "lost".into(), html: None }, why: "The message could not be queued: gone.".into() });
    h.frame(vec![]);
    assert_eq!((h.st.composer.text(&thread), h.st.composer.text(&chat)), ("lost", "typed in the room"));
    // the root of the thread was deleted: its box is off, with the reason
    let TimelineItem::Event(mut gone) = text_event("$theirs:x", 71, "x") else { unreachable!() };
    gone.content = Content::Redacted;
    s.push(ChatUpdate::Timeline { id: TimelineId::thread("!a", "$theirs:x"), diffs: vec![TimelineDiff::Set { index: 0, item: TimelineItem::Event(gone) }] });
    h.settle("the thread's box is off", |h| h.rect("in-thread-composer-off").is_some());
    assert!(h.has_part("The first message of this thread was deleted"), "{:?}", h.text);
    assert!(h.rect("in-thread-composer-send").is_none() && h.rect("composer-send").is_some(), "the room's box stays on");
}

/// An event with these reactions, appended to the room of `with_own_messages`.
fn with_reactions(tag: &str, reactions: Vec<Reaction>) -> (H, Script) {
    let (mut h, s) = with_own_messages(tag, "");
    let TimelineItem::Event(mut e) = text_event("$react:x", 72, "react to this") else { unreachable!() };
    e.reactions = reactions;
    s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Append(vec![TimelineItem::Event(e)])] });
    h.settle_box();
    (h, s)
}

/// Move the pointer onto a message until its hover bar is there.
fn hover(h: &mut H, id: &str) {
    for _ in 0..12 {
        let p = h.rect(&format!("item:{id}")).expect("the item").left_top() + Vec2::new(60.0, 8.0);
        h.frame(vec![Event::PointerMoved(p)]);
        if h.rect(&format!("react-picker:{id}")).is_some() {
            return;
        }
    }
    panic!("no hover bar on {id}: {:?}", h.text);
}

// spec: CHAT-537
#[test]
fn chat_537_own_reaction_is_highlighted_and_clicking_toggles_it() {
    let own = Reaction { key: "👍".into(), senders: vec!["Ada Demo".into()], own: true };
    let heart = Reaction { key: "❤".into(), senders: vec!["Ben".into()], own: false };
    let (mut h, s) = with_reactions("chat-537-chips", vec![own, heart]);
    let room = TimelineId::room("!a");
    // the chip of the account's own reaction is painted with the highlight, another's is not
    let pal = crate::theme::palette();
    let filled = |h: &H, chip: &str, color: egui::Color32| {
        let r = h.rect(chip).unwrap();
        h.fills.iter().any(|(rect, fill)| *fill == color && rect.contains_rect(r.shrink(2.0)))
    };
    assert!(filled(&h, "reaction:$react:x:👍", pal.highlight_bg) && filled(&h, "reaction:$react:x:❤", pal.faint_bg) && !filled(&h, "reaction:$react:x:❤", pal.highlight_bg));
    // a click on a chip toggles with the chip's own key, in the timeline that shows it
    h.click("reaction:$react:x:👍");
    h.click("reaction:$react:x:❤");
    assert_eq!(reactions_sent(&s), [(room.clone(), "$react:x".to_string(), "👍".to_string()), (room.clone(), "$react:x".to_string(), "❤".to_string())]);
    // the hover bar: the quick row has six emoji, and a click is one toggle; the heart of the row is the chip's own "❤", so no second chip
    hover(&mut h, "$react:x");
    for key in super::composer::emoji::QUICK {
        assert!(h.rect(&format!("react-quick:$react:x:{key}")).is_some(), "{key}: {:?}", h.st.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
    }
    h.click(&format!("react-quick:$react:x:{}", super::composer::emoji::QUICK[1]));
    hover(&mut h, "$react:x");
    h.click("react-quick:$react:x:🎉");
    let sent = reactions_sent(&s);
    assert_eq!(sent[2].2, "❤", "the key of the chip that is there");
    assert_eq!(sent[3].2, "🎉");
    // the full picker is beside the quick row: an emoji of it is one toggle too, and the popup closes
    hover(&mut h, "$react:x");
    h.click("react-picker:$react:x");
    h.settle("the picker", |h| h.rect("emoji-search").is_some());
    h.click("emoji-search");
    h.frame(vec![Event::Text("tada".into())]);
    h.settle("the search", |h| h.rect("emoji-tada").is_some());
    h.click("emoji-tada");
    assert_eq!(reactions_sent(&s).len(), 5);
    assert_eq!(reactions_sent(&s)[4].2, "🎉");
    h.frame(vec![]);
    assert!(h.rect("emoji-search").is_none() || h.st.rects.iter().rev().find(|r| r.0 == "emoji-search").is_none(), "the popup closed after the choice");
    // React… in the menu of a message has the picker too
    open_menu(&mut h, "$react:x", "menu-react");
    h.click("menu-react:$react:x");
    // (the picker is the same one: its search field still says what was typed)
    h.settle("the picker under the bar", |h| h.rect("emoji-tada").is_some());
    h.click("emoji-tada");
    assert_eq!(reactions_sent(&s).len(), 6);
}

// spec: CHAT-537
#[test]
fn chat_537_a_failure_of_a_reaction_is_told_and_a_message_that_is_gone_has_no_hover_bar() {
    let (mut h, s) = with_reactions("chat-537-fail", vec![]);
    s.push(ChatUpdate::Error("The reaction could not be sent: gone.".into()));
    h.frame(vec![]);
    assert!(h.st.messages.iter().any(|m| m.contains("The reaction could not be sent")), "{:?}", h.st.messages);
    // a deleted message and a local echo take no reaction
    let TimelineItem::Event(mut gone) = text_event("$gone:x", 80, "x") else { unreachable!() };
    gone.content = Content::Redacted;
    s.push(ChatUpdate::Timeline { id: TimelineId::room("!a"), diffs: vec![TimelineDiff::Append(vec![TimelineItem::Event(gone), local_echo("txn-5", SendState::Sending)])] });
    h.settle_box();
    for id in ["$gone:x", "txn-5"] {
        for _ in 0..4 {
            let p = h.rect(&format!("item:{id}")).unwrap().left_top() + Vec2::new(60.0, 8.0);
            h.frame(vec![Event::PointerMoved(p)]);
        }
        assert!(h.rect(&format!("react-picker:{id}")).is_none(), "{id}");
    }
}

// spec: CHAT-536, CHAT-537
#[test]
fn chat_537_the_hover_bar_of_a_message_in_the_thread_panel_reacts_on_the_thread_timeline() {
    let (mut h, s) = with_thread_open("chat-537-thread");
    // (the room and the panel both show the root: the bar of the one under the pointer is the one that is drawn)
    let panel = h.rect("in-thread-composer").expect("the panel's box").center().x;
    let mut found = None;
    for _ in 0..12 {
        // the root as the panel draws it is the one of the two items that is the further right
        let item = h.st.rects.iter().filter(|r| r.0 == "item:$theirs:x").map(|r| r.1).max_by(|a, b| a.min.x.total_cmp(&b.min.x)).expect("the root in the panel");
        h.frame(vec![Event::PointerMoved(item.left_top() + Vec2::new(40.0, 8.0))]);
        found = h.st.rects.iter().rev().find(|r| r.0 == "react-quick:$theirs:x:👍" && r.1.center().x > panel - 250.0).map(|r| r.1.center());
        if found.is_some() {
            break;
        }
    }
    let bar = found.unwrap_or_else(|| {
        let items: Vec<_> = h.st.rects.iter().filter(|r| r.0.starts_with("item:")).collect();
        panic!("the panel's root has a bar: {items:?} pointer {:?}; popup {}", h.ctx.pointer_hover_pos(), egui::Popup::is_any_open(&h.ctx))
    });
    h.click_at(bar, PointerButton::Primary, Modifiers::NONE);
    let sent = reactions_sent(&s);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!((sent[0].0.clone(), sent[0].1.as_str(), sent[0].2.as_str()), (TimelineId::thread("!a", "$theirs:x"), "$theirs:x", "👍"));
}

// spec: TXT-009
#[test]
fn txt_009_a_drag_over_a_chat_message_copies_it_and_its_menu_has_copy_and_select_all() {
    const BODY: &str = "Agreed, the plan covers the migration too.";
    let mut h = H::demo("chat-select", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    h.settle_pictures();
    let r = h.painted.iter().find(|(t, _)| t == BODY).expect("the message is painted").1;
    let (from, to) = (r.left_center() + Vec2::new(0.5, 0.0), r.right_center() + Vec2::new(4.0, 0.0));
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(from)], vec![button(from, true)], vec![Event::PointerMoved(from.lerp(to, 0.5))], vec![Event::PointerMoved(to)], vec![button(to, false)], vec![], vec![Event::Copy], vec![]] {
        h.frame(events);
    }
    assert_eq!(h.copied.as_deref(), Some(BODY));
    h.click_at(r.center(), PointerButton::Secondary, Modifiers::NONE);
    assert!(h.has("Copy") && h.has("Select all"), "{:?}", h.text);
}

// spec: TXT-005, TXT-009
#[test]
fn txt_009_select_all_of_a_message_takes_the_quoted_reply_and_a_files_name() {
    let mut h = H::demo("chat-select-all", Some(DEV));
    h.settle("the last message", |h| h.has("Merged. The release candidate is on its way."));
    h.settle_pictures();
    for (shown, parts) in [("Agreed, the plan covers the migration too.", &["Ben Weber", "Release plan", "Agreed"][..]), ("📄 report.pdf", &["report.pdf", "2 MB"][..])] {
        let at = h.painted.iter().find(|(t, _)| t == shown).unwrap_or_else(|| panic!("{shown}: {:?}", h.text)).1.center();
        h.click_at(at, PointerButton::Secondary, Modifiers::NONE);
        let entry = h.painted.iter().find(|(t, _)| t == "Select all").expect("the menu").1.center();
        h.click_at(entry, PointerButton::Primary, Modifiers::NONE);
        h.copied = None;
        h.frame(vec![Event::Copy]);
        h.frame(vec![]);
        let copied = h.copied.clone().expect("copied");
        for part in parts {
            assert!(copied.contains(part), "{part}: {copied:?}");
        }
    }
}
