//! The chat view in the window: tabs saved and restored, titles, opening rooms, the frame's work.

use super::*;
use crate::app::tests::test_app;
use crate::chat::state::testing::{entry, Script};
use crate::chat::{fake, ChatRef, ChatUpdate, RoomDiff};
use crate::vault_state::{SavedPane, SavedTab};
use eframe::egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::time::{Duration, Instant};

fn demo_chat(id: &str, room: &str) -> ChatRef {
    ChatRef { account: id.into(), room: room.into() }
}

fn tick_until_rooms(app: &mut ShaleApp, ctx: &Context) {
    let end = Instant::now() + Duration::from_secs(10);
    while !app.chat.accounts.iter().all(|a| a.rooms.loaded) && Instant::now() < end {
        app.chat_tick(ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

// spec: CHAT-111
#[test]
fn chat_111_a_chat_tab_is_saved_with_its_room_and_comes_back_only_while_its_account_exists() {
    let (mut app, _d) = test_app("chat-tab");
    app.cfg.chat_accounts = vec![fake::entry()];
    let chat = demo_chat(&fake::entry().id, fake::DEV);
    app.show_view(View::Chat(Some(chat.clone())), true);
    let saved = app.saved_panes();
    let tab = saved[0].tabs.iter().find(|t| t.chat.is_some()).expect("the chat tab is saved");
    assert_eq!(tab.chat.as_ref(), Some(&chat));
    let json = serde_json::to_string(tab).unwrap();
    assert!(json.contains("\"chat\"") && !json.contains("feed"), "{json}");
    let back: SavedTab = serde_json::from_str(&json).unwrap();
    assert_eq!(back.chat, Some(chat.clone()));
    assert!(serde_json::from_str::<SavedTab>("{\"file\":\"a.md\"}").unwrap().chat.is_none(), "old files load");
    // restored into a window that has the account
    let before = app.tabbar.tabs.len();
    app.restore_pane_tabs(&SavedPane { tabs: vec![back.clone()], ..Default::default() }, 0);
    assert_eq!(app.tabbar.tabs.len(), before + 1);
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view, View::Chat(Some(chat)));
    // the account is gone: the tab is not brought back
    app.cfg.chat_accounts.clear();
    app.restore_pane_tabs(&SavedPane { tabs: vec![back], ..Default::default() }, 0);
    assert_eq!(app.tabbar.tabs.len(), before + 1);
}

// spec: CHAT-109, CHAT-162
#[test]
fn chat_109_the_title_is_the_room_and_a_room_of_the_sidebar_opens_in_a_chat_tab() {
    let (mut app, _d) = test_app("chat-open");
    let ctx = Context::default();
    app.cfg.chat_accounts = vec![fake::entry()];
    let id = fake::entry().id;
    let (dev, design) = (demo_chat(&id, fake::DEV), demo_chat(&id, "!design:demo.test"));
    assert_eq!(app.chat_title(None), "Chat");
    // before the first tick, so the made-up source (which answers on its own thread) cannot have
    // delivered the rooms yet
    assert_eq!(app.chat_title(Some(&dev)), "Chat", "the rooms have not arrived");
    app.chat_tick(&ctx);
    tick_until_rooms(&mut app, &ctx);
    assert_eq!(app.chat_title(Some(&dev)), "Development");
    assert_eq!(app.chat_title(Some(&demo_chat(&id, "!nothing"))), "Chat");
    // not in a chat tab: a new one; in a chat tab: that tab; a room that is open: its tab
    let tabs = app.tabbar.tabs.len();
    app.open_chat_room(dev.clone(), false);
    assert_eq!(app.tabbar.tabs.len(), tabs + 1);
    app.open_chat_room(design.clone(), false);
    assert_eq!(app.tabbar.tabs.len(), tabs + 1, "the chat tab shows the other room");
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view, View::Chat(Some(design.clone())));
    app.open_chat_room(dev, true);
    assert_eq!(app.tabbar.tabs.len(), tabs + 2, "a tab of its own");
    app.open_chat_room(design.clone(), true);
    assert_eq!(app.tabbar.tabs.len(), tabs + 2, "a room that is open is shown, not opened twice");
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view, View::Chat(Some(design)));
}

// spec: CHAT-101
#[test]
fn chat_101_the_frame_collects_updates_and_shows_the_errors_of_a_source_as_toasts() {
    let (mut app, _d) = test_app("chat-tick");
    let ctx = Context::default();
    let script = Script::default();
    app.cfg.chat_accounts = vec![entry("ada")];
    app.chat.attach(entry("ada"), Ok(Box::new(script.clone())));
    script.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![])]));
    script.push(ChatUpdate::Error("rate limited".into()));
    app.chat_tick(&ctx);
    assert!(app.chat.accounts[0].rooms.loaded);
    assert!(app.toasts.iter().any(|(m, _)| m == "@ada:x: rate limited"), "{:?}", app.toasts);
}

// spec: CHAT-105
#[test]
fn chat_105_the_demo_views_show_the_made_up_account() {
    let (mut app, _d) = test_app("chat-demo");
    app.show_chat_demo("chat-rooms");
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view, View::Chat(None));
    assert_eq!(app.cfg.chat_accounts, vec![fake::entry()]);
    app.show_chat_demo("chat");
    assert!(matches!(&app.tabbar.tabs[app.tabbar.active].view, View::Chat(Some(c)) if c.room == fake::DEV));
    assert!(app.chat.open_threads.is_empty());
    app.show_chat_demo("chat-thread");
    assert_eq!(app.chat.open_threads.values().next().map(String::as_str), Some(fake::THREAD_ROOT));
    // the views of the trust dialogs: a device that is not verified, or a request of the phone (CHAT-323)
    app.show_chat_demo("chat-verify");
    assert!(app.chat.demo_unverified && !app.chat.demo_incoming);
    assert!(matches!(&app.tabbar.tabs[app.tabbar.active].view, View::Chat(Some(c)) if c.room == "!design:demo.test"));
    app.show_chat_demo("chat-incoming");
    assert!(app.chat.demo_incoming && !app.chat.demo_unverified);
    // the view of the input box (CHAT-531): a draft that shows what the preview does with Shale's syntax
    app.show_chat_demo("chat-compose");
    let chat = ChatRef { account: fake::entry().id, room: fake::DEV.into() };
    assert!(app.chat.composer.text(&chat).contains("[!note]") && matches!(&app.tabbar.tabs[app.tabbar.active].view, View::Chat(Some(c)) if *c == chat));
    // the view of the question about a file (CHAT-525, CHAT-531): a chip in the box and the dialog of the file
    app.show_chat_demo("chat-confirm");
    assert!(app.chat.composer.candidates(&chat).len() == 1 && app.chat.files.front().is_some_and(|p| p.cand.name == "Release notes.md"));
    // the view of the emoji picker (CHAT-519, CHAT-531): the box of the same room, with a short draft
    app.show_chat_demo("chat-emoji");
    assert!(app.chat.composer.text(&chat).starts_with("Shipping") && matches!(&app.tabbar.tabs[app.tabbar.active].view, View::Chat(Some(c)) if *c == chat));
}

// spec: CHAT-104
#[test]
fn chat_104_the_first_demo_account_brings_the_chat_icon_and_the_settings_list_it() {
    use crate::sidebar::Item;
    let (mut app, _d) = test_app("chat-icon");
    assert!(!app.side.layout.on_left(Item::CHAT), "no icon before an account");
    assert!(app.side.layout.hidden.contains(&Item::CHAT));
    let ctx = Context::default();
    let size = Vec2::new(900.0, 600.0);
    let run = |events: Vec<Event>, app: &mut ShaleApp| {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), events, ..Default::default() };
        let mut changed = false;
        let mut out = ctx.run_ui(raw, |ui| changed = app.chat_tab(ui));
        out.textures_delta.clear();
        changed
    };
    assert!(!run(vec![], &mut app), "looking changes nothing");
    let add = app.chat.rects.iter().find(|r| r.0 == "add-demo").unwrap().1.center();
    let click = |pressed| Event::PointerButton { pos: add, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    run(vec![Event::PointerMoved(add)], &mut app);
    run(vec![click(true)], &mut app);
    assert!(run(vec![click(false)], &mut app), "the account was added");
    assert_eq!(app.cfg.chat_accounts, vec![fake::entry()]);
    assert!(app.side.layout.on_left(Item::CHAT) && !app.side.layout.hidden.contains(&Item::CHAT));
    assert!(app.cfg.sidebars.ribbon.iter().any(|i| i == "chat"), "stored with the layout");
}

// spec: CHAT-151, CHAT-010, CHAT-157
#[test]
fn chat_151_the_settings_sign_in_sends_what_is_typed_follows_the_clients_answers_and_signs_out() {
    use crate::chat::backend::{AccountCmd, AccountEvent, AccountRow, SignInStep};
    use crate::chat::state::testing::FakeBackend;
    use crate::sidebar::Item;
    let (mut app, _d) = test_app("chat-signin");
    let fake = FakeBackend::default();
    app.chat = crate::chat::state::ChatState::new().with_backend(fake.clone());
    let ctx = Context::default();
    let size = Vec2::new(900.0, 700.0);
    let run = |events: Vec<Event>, app: &mut ShaleApp| {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), events, ..Default::default() };
        let mut changed = false;
        let mut out = ctx.run_ui(raw, |ui| changed = app.chat_tab(ui));
        out.textures_delta.clear();
        changed
    };
    let center = |app: &ShaleApp, name: &str| app.chat.rects.iter().find(|r| r.0 == name).unwrap_or_else(|| panic!("no control {name}")).1.center();
    let click = |app: &mut ShaleApp, name: &str| {
        let pos = center(app, name);
        run(vec![Event::PointerMoved(pos)], app);
        run(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }], app);
        run(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }], app)
    };
    // the first frame asks the client for the accounts of earlier runs
    app.chat_tick(&ctx);
    assert_eq!(fake.commands(), [AccountCmd::Restore]);
    run(vec![], &mut app);
    assert!(app.chat.rects.iter().all(|r| r.0 != "add-demo"), "the demo account is under Advanced when there is a client");
    assert!(app.chat.rects.iter().any(|r| r.0 == "signin-target"));
    // nothing typed: nothing to send
    click(&mut app, "signin");
    assert_eq!(fake.commands().len(), 1);
    // type a user ID and sign in
    click(&mut app, "signin-target");
    run(vec![Event::Text("@ada:x.org".into())], &mut app);
    run(vec![], &mut app);
    click(&mut app, "signin");
    assert_eq!(fake.commands()[1], AccountCmd::SignIn { target: "@ada:x.org".into(), legacy: false });
    // the client reports a step, then the account
    fake.push(AccountEvent::Progress(SignInStep::WaitingForBrowser { url: "https://auth.x.org/authorize?x=1".into() }));
    app.chat_tick(&ctx);
    run(vec![], &mut app);
    assert!(app.chat.signin.running() && app.chat.rects.iter().any(|r| r.0 == "signin-cancel"), "Cancel is there while it waits");
    let row = AccountRow { id: "id-ada".into(), user_id: "@ada:x.org".into(), device_id: "D".into(), homeserver: "https://x.org".into(), oauth: true };
    fake.push(AccountEvent::SignedIn { account: row.clone(), restored: false });
    app.chat_tick(&ctx);
    assert_eq!(app.cfg.chat_accounts, vec![row.entry()], "the account is in the settings");
    assert!(app.side.layout.on_left(Item::CHAT), "the first account brings the Chat icon");
    assert_eq!(fake.connected.lock().unwrap().as_slice(), ["id-ada"], "its chat was started once");
    assert!(!app.chat.signin.running());
    // Sign out is asked from the list; the settings change when the client says it is done
    run(vec![], &mut app);
    click(&mut app, "signout:id-ada");
    assert_eq!(fake.commands().last(), Some(&AccountCmd::SignOut { account: "id-ada".into() }));
    assert_eq!(app.cfg.chat_accounts.len(), 1, "still there until the server has ended the device");
    fake.push(AccountEvent::SignedOut(row));
    app.chat_tick(&ctx);
    assert!(app.cfg.chat_accounts.is_empty());
    assert!(app.chat.accounts.is_empty(), "its chat is gone with it");
}

// spec: CHAT-419
#[test]
fn chat_419_opening_a_found_message_shows_its_room_as_a_click_does_and_asks_for_the_scroll() {
    let (mut app, _d) = test_app("chat-open-message");
    let ctx = Context::default();
    app.cfg.chat_accounts = vec![fake::entry()];
    app.chat_tick(&ctx);
    tick_until_rooms(&mut app, &ctx);
    let chat = demo_chat(&fake::entry().id, fake::DEV);
    let tabs = app.tabbar.tabs.len();
    app.actions.push(Action::OpenChatMessage { chat: chat.clone(), event: "$e1".into(), thread: None });
    app.process_actions();
    assert_eq!(app.tabbar.tabs.len(), tabs + 1);
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view, View::Chat(Some(chat.clone())));
    assert!(app.chat.jumps.iter().any(|j| j.event == "$e1" && j.id == crate::chat::TimelineId::room(fake::DEV)));
    // in a chat tab: that tab again, and a reply opens its thread
    app.actions.push(Action::OpenChatMessage { chat: chat.clone(), event: "$e2".into(), thread: Some(fake::THREAD_ROOT.into()) });
    app.process_actions();
    assert_eq!(app.tabbar.tabs.len(), tabs + 1);
    assert_eq!(app.chat.open_threads.get(&(chat.account, chat.room)).map(String::as_str), Some(fake::THREAD_ROOT));
}

/// An app with the demo account's rooms and a pinned Chat tab (the open one) showing the Development room.
fn pinned_chat_app(tag: &str) -> (ShaleApp, impl Sized, ChatRef, ChatRef) {
    let (mut app, d) = test_app(tag);
    let ctx = Context::default();
    app.cfg.chat_accounts = vec![fake::entry()];
    app.chat_tick(&ctx);
    tick_until_rooms(&mut app, &ctx);
    let id = fake::entry().id;
    let (dev, design) = (demo_chat(&id, fake::DEV), demo_chat(&id, "!design:demo.test"));
    app.open_chat(dev.clone(), true);
    let i = app.tabbar.active;
    app.tabbar.tabs[i].pinned = true;
    (app, d, dev, design)
}

// spec: CHAT-543
#[test]
fn chat_543_the_ask_for_a_favourite_goes_to_the_source_and_the_list_reports_the_tag() {
    let (mut app, _d) = test_app("chat-favourite-ask");
    let ctx = Context::default();
    app.cfg.chat_accounts = vec![fake::entry()];
    app.chat_tick(&ctx);
    tick_until_rooms(&mut app, &ctx);
    let dev = demo_chat(&fake::entry().id, fake::DEV);
    let is_favourite = |app: &ShaleApp| app.chat.accounts[0].rooms.get(fake::DEV).map(|r| r.favourite);
    assert_eq!(is_favourite(&app), Some(false));
    app.chat_ask(crate::chat::view::Ask::Favourite(dev, true));
    assert!(app.chat.accounts[0].favourite_saving.contains_key(fake::DEV), "Saving… until the list reports it");
    let end = Instant::now() + Duration::from_secs(10);
    while is_favourite(&app) != Some(true) && Instant::now() < end {
        app.chat_tick(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(is_favourite(&app), Some(true));
    assert!(app.chat.accounts[0].favourite_saving.is_empty());
}

// spec: CHAT-109, NAV-062
#[test]
fn chat_109_a_pinned_chat_tab_shows_every_room_itself_from_every_path() {
    let (mut app, _d, dev, design) = pinned_chat_app("chat-pinned");
    let pin = app.tabbar.active;
    let tabs = app.tabbar.tabs.len();
    let others = [demo_chat(&dev.account, "!a:demo.test"), demo_chat(&dev.account, "!b:demo.test"), demo_chat(&dev.account, "!c:demo.test"), design.clone()];
    let stays = |app: &ShaleApp, want: &ChatRef| {
        assert_eq!(app.tabbar.tabs.len(), tabs, "no new tab");
        assert_eq!(app.tabbar.active, pin);
        assert!(app.tabbar.tabs[pin].pinned, "the tab stays pinned");
        assert_eq!(app.tabbar.tabs[pin].view, View::Chat(Some(want.clone())));
    };
    // the tab's own room list (Ask::Open)
    app.open_chat(others[0].clone(), false);
    stays(&app, &others[0]);
    // the sidebar pane (CHAT-109) and a notification of a room (CHAT-178), both Action::OpenChat
    app.actions.push(Action::OpenChat { chat: others[1].clone(), new_tab: false });
    app.process_actions();
    stays(&app, &others[1]);
    // a search hit or a notification of a message, and with it a message link (CHAT-419, CHAT-178)
    app.actions.push(Action::OpenChatMessage { chat: others[2].clone(), event: "$e1".into(), thread: None });
    app.process_actions();
    stays(&app, &others[2]);
    assert!(app.chat.jumps.iter().any(|j| j.event == "$e1"));
    // the pane's own call
    app.open_chat_room(others[3].clone(), false);
    stays(&app, &others[3]);
    // the tab keeps its earlier rooms as history
    assert_eq!(app.tabbar.tabs[pin].back.len(), 4);
    // Shift or middle click still opens a tab of its own
    app.open_chat(dev.clone(), true);
    assert_eq!(app.tabbar.tabs.len(), tabs + 1);
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view, View::Chat(Some(dev)));
    assert!(!app.tabbar.tabs[app.tabbar.active].pinned);
    assert_eq!(app.tabbar.tabs[pin].view, View::Chat(Some(others[3].clone())));
}

// spec: NAV-062
#[test]
fn nav_062_a_note_opened_from_a_pinned_chat_tab_still_gets_a_new_tab() {
    let (mut app, _d, dev, _) = pinned_chat_app("chat-pinned-note");
    let pin = app.tabbar.active;
    let tabs = app.tabbar.tabs.len();
    let note = std::path::PathBuf::from("Notes and links.md");
    app.open(&note, false);
    app.tabbar.active = pin;
    assert_eq!(app.tabbar.tabs[pin].view, View::Chat(Some(dev.clone())));
    assert!(app.tabbar.tabs[pin].pinned);
    assert!(app.tabbar.tabs.len() > tabs, "the note has a tab of its own");
    assert!(app.tabbar.tabs.iter().any(|t| t.view == View::Note(note.clone())));
    // a view too
    let before = app.tabbar.tabs.len();
    app.show_view(View::Calendar, false);
    assert_eq!(app.tabbar.tabs.len(), before + 1);
    assert_eq!(app.tabbar.tabs[pin].view, View::Chat(Some(dev)));
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view, View::Calendar);
}

// spec: NAV-062, CHAT-109
#[test]
fn nav_062_back_and_forward_of_a_pinned_chat_tab_stay_in_it_between_rooms() {
    let (mut app, _d, dev, design) = pinned_chat_app("chat-pinned-history");
    let pin = app.tabbar.active;
    let tabs = app.tabbar.tabs.len();
    app.open_chat(design.clone(), false);
    app.go_back();
    assert_eq!(app.tabbar.tabs.len(), tabs, "no new tab");
    assert_eq!(app.tabbar.tabs[pin].view, View::Chat(Some(dev.clone())));
    assert!(app.tabbar.tabs[pin].pinned);
    app.go_forward();
    assert_eq!(app.tabbar.tabs.len(), tabs);
    assert_eq!(app.tabbar.tabs[pin].view, View::Chat(Some(design)));
    // a step that would leave the chat opens a tab of its own
    app.tabbar.tabs[pin].back.push(View::Calendar);
    app.go_back();
    assert_eq!(app.tabbar.tabs.len(), tabs + 1);
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view, View::Calendar);
}
