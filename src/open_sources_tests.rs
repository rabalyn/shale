use crate::app::tests::test_app;
use crate::app::Action;
use crate::chat::ChatRef;
use crate::open_sources::*;
use crate::registry::{Key, Payload};
use crate::social::FeedRef;

// spec: EXT-319, EXT-066
#[test]
fn ext_066_the_open_actions_are_registered_from_inside_the_binary_under_core_keys() {
    let keys: Vec<String> = sources().iter().map(|(k, _)| k.to_string()).collect();
    assert_eq!(keys, ["shale/calendar_day", "shale/calendar_event", "shale/feed_post", "shale/feed", "shale/post", "shale/chat_room", "shale/chat_message", "shale/mail_message", "shale/mail_folder", "shale/forge_item"]);
    for (op, name) in [
        (OpenOp::CALENDAR_DAY, "calendar_day"),
        (OpenOp::CALENDAR_EVENT, "calendar_event"),
        (OpenOp::FEED_POST, "feed_post"),
        (OpenOp::FEED, "feed"),
        (OpenOp::POST, "post"),
        (OpenOp::CHAT_ROOM, "chat_room"),
        (OpenOp::CHAT_MESSAGE, "chat_message"),
        (OpenOp::MAIL_MESSAGE, "mail_message"),
        (OpenOp::MAIL_FOLDER, "mail_folder"),
        (OpenOp::FORGE_ITEM, "forge_item"),
    ] {
        assert_eq!(op.key(), &Key::core(name).unwrap());
        assert_eq!(OpenOp::of_key(op.key()), Some(op));
    }
}

// spec: EXT-066
#[test]
fn ext_066_an_open_action_carries_a_typed_payload_that_only_its_own_entry_reads() {
    let day = Action::open_calendar_day(20_500);
    assert_eq!(day.as_open_calendar_day(), Some(20_500));
    assert!(day.is_open_source(OpenOp::CALENDAR_DAY) && !day.is_open_source(OpenOp::FEED) && day.as_open_feed().is_none());
    let feed = FeedRef::new("acct", "home");
    assert_eq!(Action::open_feed(feed.clone()).as_open_feed(), Some(&feed));
    let chat = ChatRef { account: "acct".into(), room: "!r:x".into() };
    assert!(Action::open_chat(chat.clone(), true).as_open_chat().is_some_and(|c| c.new_tab && c.chat == chat));
    let message = Action::open_chat_message(chat.clone(), "$e".into(), Some("$t".into()));
    assert!(message.as_open_chat_message().is_some_and(|m| m.event == "$e" && m.thread.as_deref() == Some("$t")));
    assert!(Action::open_mail_folder("a".into(), "INBOX".into()).as_open_mail_folder().is_some_and(|f| f.account == "a" && f.folder == "INBOX"));
    // a payload of another type than the entry's own is nothing, and an action that is no open action is none
    let wrong = Action::open_source(OpenOp::CALENDAR_DAY, Payload::opaque("not a day"));
    assert_eq!(wrong.as_open_calendar_day(), None);
    assert!(!Action::ShowFocusTimer.is_open_source(OpenOp::FEED) && Action::ShowFocusTimer.as_open_mail().is_none());
}

// spec: EXT-066
#[test]
fn ext_066_an_open_action_registers_without_a_core_enum_and_a_clash_is_refused() {
    let mut reg = builtin::registry();
    let builtins = reg.len();
    let desc = |addon: &str, name: &str| OpenDesc { key: Key::new(addon, name).unwrap(), run: |_, _| {} };
    register(&mut reg, desc("zammad-extra", "ticket")).unwrap();
    assert_eq!(reg.len(), builtins + 1);
    assert!(register(&mut reg, desc("zammad-extra", "ticket")).is_err(), "a key twice");
    assert!(register(&mut reg, desc("shale", "feed")).is_err(), "the key of a built-in open action");
}

// spec: EXT-066
#[test]
fn ext_066_running_an_open_action_does_what_the_variant_did() {
    let (mut app, _d) = test_app("ext066-open");
    let run = |app: &mut crate::app::ShaleApp, a: Action| match a {
        Action::OpenSource(req) => app.run_open_source(req),
        _ => unreachable!("an open action"),
    };
    run(&mut app, Action::open_calendar_day(20_500));
    assert!(app.cal.main.selected == 20_500 || app.cal.side.selected == 20_500, "the day is selected in the calendar that shows it");
    let tabs = app.tabbar.tabs.len();
    run(&mut app, Action::open_source(OpenOp::CALENDAR_DAY, Payload::opaque("not a day")));
    run(&mut app, Action::open_source(OpenOp::MAIL_MESSAGE, Payload::none()));
    assert_eq!(app.tabbar.tabs.len(), tabs, "a payload of the wrong type does nothing");
}

// spec: EXT-319, FRG-215, FRG-202, FRG-206
#[test]
fn frg_202_the_open_action_of_a_forge_item_shows_its_list_with_the_item_selected_and_a_click_on_a_chip_does_the_same() {
    use crate::forge::index::{self, Snapshot, Thing};
    use crate::forge::index_tests::{account, global, raw};
    use crate::forge::{ForgeRef, ItemKind, Kind};
    let _g = global();
    let (mut app, _d) = test_app("frg202-open");
    let run = |app: &mut crate::app::ShaleApp, a: Action| match a {
        Action::OpenSource(req) => app.run_open_source(req),
        _ => unreachable!("an open action"),
    };
    let pull = ForgeRef::new("home", "ada/shale", ItemKind::Pull);
    let action = Action::open_forge_item(pull.clone(), "7".into());
    assert!(action.as_open_forge_item().is_some_and(|f| f.r == pull && f.id == "7") && action.is_open_source(OpenOp::FORGE_ITEM));
    run(&mut app, action);
    assert_eq!(app.forge.ui_of(&pull).sel.as_deref(), Some("7"));
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view.forge_list(), Some(&pull), "the window of the forges shows it, not a generic view");
    // a repository alone: its list, with nothing selected
    let docs = ForgeRef::new("home", "ada/docs", ItemKind::Issue);
    run(&mut app, Action::open_forge_item(docs.clone(), String::new()));
    assert_eq!((app.forge.ui_of(&docs).sel.clone(), app.tabbar.tabs[app.tabbar.active].view.forge_list()), (None, Some(&docs)));
    // a payload of another type does nothing
    let tabs = app.tabbar.tabs.len();
    run(&mut app, Action::open_source(OpenOp::FORGE_ITEM, Payload::opaque(7_u8)));
    assert_eq!(app.tabbar.tabs.len(), tabs);
    // a click on an address the index knows opens the item the same way
    let url = "https://git.example.test/ada/shale/issues/12";
    let snap = Snapshot::build(&[raw("home", "ada/shale", Thing::Issue, "12", "Twelve", url)], &[account("home", "https://git.example.test", Kind::Forgejo, &["ada/shale"])], index::next_number());
    index::install(Some(std::sync::Arc::new(snap)));
    app.open_chip(url);
    let issue = ForgeRef::new("home", "ada/shale", ItemKind::Issue);
    assert_eq!(app.forge.ui_of(&issue).sel.as_deref(), Some("12"));
    assert_eq!(app.tabbar.tabs[app.tabbar.active].view.forge_list(), Some(&issue));
    index::install(None);
}
