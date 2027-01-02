//! Ctrl+J and Ctrl+K in the lists of the chat box (#1632, KEY-089), in the whole window: the `:shortcode:` and the `[[` list move by
//! them while they have rows, and Ctrl+K is the Link button's otherwise.

use super::*;
use crate::app::tests::test_app;
use crate::chat::ChatRef;
use crate::tag_assist::ListAssist;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers, PointerButton};

struct W {
    app: ShaleApp,
    hl: Headless,
    chat: ChatRef,
    _d: test_dir::TestDir,
}

impl W {
    /// A window on a room of the made-up chat account whose box has the keyboard, with `typed` in it.
    fn new(tag: &str, typed: &str) -> W {
        let (mut app, d) = test_app(tag);
        app.show_chat_demo("chat");
        let chat = app.tabbar.tabs[app.tabbar.active].view.chat_ref().expect("a room is shown").clone();
        let mut w = W { app, hl: Headless::new(), chat, _d: d };
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            w.hl.frames(&mut w.app, 1);
            // (the box of a room that has not arrived yet is drawn off, without a Send button)
            if w.hl.text.iter().any(|(t, _)| t.ends_with("Send")) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let at = w.hl.text.iter().find(|(t, _)| t.starts_with("Write a message")).expect("the box is drawn").1;
        w.hl.click(&mut w.app, at + egui::vec2(8.0, 6.0), PointerButton::Primary);
        w.hl.frames(&mut w.app, 3);
        for c in typed.chars() {
            w.hl.frame(&mut w.app, vec![Event::Text(c.to_string())]);
        }
        w.hl.frames(&mut w.app, 4);
        assert_eq!(w.text(), typed);
        w
    }

    fn text(&self) -> String {
        self.app.chat.composer.text(&self.chat).to_string()
    }

    /// The row chosen in the list, or none while no list takes keys.
    fn row(&mut self, list: fn(&mut W) -> &mut ListAssist) -> Option<usize> {
        let l = list(self);
        l.takes_keys().then_some(l.sel)
    }

    fn ctrl(&mut self, key: Key) {
        let modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.hl.frame(&mut self.app, vec![event(true)]);
        self.hl.frame(&mut self.app, vec![event(false)]);
        self.hl.frames(&mut self.app, 3);
    }
}

fn emoji(w: &mut W) -> &mut ListAssist {
    &mut w.app.chat.composer.draft(&w.chat).completion
}

fn links(w: &mut W) -> &mut ListAssist {
    &mut w.app.chat.composer.draft(&w.chat).link_list
}

fn moves(tag: &str, typed: &str, list: fn(&mut W) -> &mut ListAssist) {
    let mut w = W::new(tag, typed);
    assert_eq!(w.row(list), Some(0), "a list with rows");
    w.ctrl(Key::J);
    assert_eq!((w.row(list), w.text().as_str()), (Some(1), typed), "Ctrl+J is one row down");
    w.ctrl(Key::K);
    assert_eq!((w.row(list), w.text().as_str()), (Some(0), typed), "Ctrl+K is one row up");
}

fn links_then(tag: &str, typed: &str, list: fn(&mut W) -> &mut ListAssist) {
    let mut w = W::new(tag, typed);
    assert_eq!(w.row(list), None, "no list takes keys");
    w.ctrl(Key::K);
    assert!(w.text().contains("]("), "Ctrl+K is the Link button's: {:?}", w.text());
}

// spec: KEY-089
#[test]
fn key_089_ctrl_j_and_ctrl_k_move_in_the_emoji_list_of_the_chat_box() {
    moves("chat-keys-emoji", ":smi", emoji);
}

// spec: KEY-089
#[test]
fn key_089_ctrl_j_and_ctrl_k_move_in_the_link_list_of_the_chat_box() {
    moves("chat-keys-link", "[[st", links);
}

// spec: KEY-089
#[test]
fn key_089_ctrl_k_keeps_its_link_with_an_emoji_list_without_rows() {
    links_then("chat-keys-emoji-none", ":qqzzqq", emoji);
}

// spec: KEY-089
#[test]
fn key_089_ctrl_k_keeps_its_link_with_a_link_list_without_rows() {
    links_then("chat-keys-link-none", "[[qqzzqq", links);
}

// spec: KEY-089
#[test]
fn key_089_ctrl_k_keeps_its_link_in_the_chat_box_without_a_list() {
    links_then("chat-keys-plain", "hello", emoji);
}

// spec: UX-003, CHAT-461
#[test]
fn ux_002_the_menu_of_a_room_is_opened_and_used_by_keyboard() {
    let (mut app, _d) = test_app("chat-menu-key");
    app.show_chat_demo("chat");
    let mut hl = Headless::new();
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        hl.frames(&mut app, 1);
        if hl.text.iter().any(|(t, _)| t.ends_with("Send")) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let entry = "Search this room's history";
    assert!(!app.chat.archive.search_open);
    assert!(hl.menu_by_tab(&mut app, entry), "a room reached with Tab has its menu");
    hl.choose_entry(&mut app, entry);
    assert!(app.chat.archive.search_open, "the search of the room is open");
}

// spec: UX-003, CHAT-535
#[test]
fn ux_002_a_message_is_answered_from_its_menu_by_keyboard() {
    let (mut app, _d) = test_app("chat-message-menu");
    app.show_chat_demo("chat");
    let chat = app.tabbar.tabs[app.tabbar.active].view.chat_ref().expect("a room is shown").clone();
    let mut hl = Headless::new();
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        hl.frames(&mut app, 1);
        if hl.text.iter().any(|(t, _)| t.ends_with("Send")) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.chat.composer.replying(&chat).is_none());
    assert!(hl.menu_by_tab(&mut app, "Reply"), "a message reached with Tab has its menu");
    hl.choose_entry(&mut app, "Reply");
    assert!(app.chat.composer.replying(&chat).is_some(), "the box answers the message");
}
