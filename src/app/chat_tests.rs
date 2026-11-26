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
    app.restore_pane_tabs(&SavedPane { tabs: vec![back.clone()], ..Default::default() });
    assert_eq!(app.tabbar.tabs.len(), before + 1);
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view, View::Chat(Some(chat)));
    // the account is gone: the tab is not brought back
    app.cfg.chat_accounts.clear();
    app.restore_pane_tabs(&SavedPane { tabs: vec![back], ..Default::default() });
    assert_eq!(app.tabbar.tabs.len(), before + 1);
}

// spec: CHAT-109
#[test]
fn chat_109_the_title_is_the_room_and_a_room_of_the_sidebar_opens_in_a_chat_tab() {
    let (mut app, _d) = test_app("chat-open");
    let ctx = Context::default();
    app.cfg.chat_accounts = vec![fake::entry()];
    app.chat_tick(&ctx);
    let id = fake::entry().id;
    let (dev, design) = (demo_chat(&id, fake::DEV), demo_chat(&id, "!design:demo.test"));
    assert_eq!(app.chat_title(None), "Chat");
    assert_eq!(app.chat_title(Some(&dev)), "Chat", "the rooms have not arrived");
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
}

// spec: CHAT-104
#[test]
fn chat_104_the_first_demo_account_brings_the_chat_icon_and_the_settings_list_it() {
    use crate::sidebar::Item;
    let (mut app, _d) = test_app("chat-icon");
    assert!(!app.side.layout.on_left(Item::Chat), "no icon before an account");
    assert!(app.side.layout.hidden.contains(&Item::Chat));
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
    assert!(app.side.layout.on_left(Item::Chat) && !app.side.layout.hidden.contains(&Item::Chat));
    assert!(app.cfg.sidebars.ribbon.iter().any(|i| i == "chat"), "stored with the layout");
}
