//! The scope Editor (KEY-051): Ctrl+H is find and replace while the editor has the keyboard and keeps its Global
//! meaning everywhere else, driven in the whole window with real key presses.

use crate::find_bar_ui_tests::Fx;
use eframe::egui::{Key, Modifiers};
use std::path::Path;

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

fn sidebar_has_keyboard(fx: &Fx) -> bool {
    fx.app.tree.sel.is_some() || fx.app.search.sel.is_some()
}

// spec: KEY-051
#[test]
fn key_051_ctrl_h_is_replace_in_the_editor_and_focus_sidebar_everywhere_else() {
    let mut fx = Fx::new("scope", "one two\n");
    fx.select(0, 0);
    // the text box has the keyboard: the replace row opens, the sidebar does not get it
    fx.press(Key::H, CTRL);
    assert!(fx.bar().open && fx.bar().replace_open);
    assert!(!sidebar_has_keyboard(&fx));
    // from the file list the Global action works: nothing opens there
    fx.press(Key::Escape, Modifiers::NONE);
    fx.app.focus_sidebar(fx.hl.ctx());
    fx.frames(3);
    assert!(sidebar_has_keyboard(&fx));
    fx.press(Key::H, CTRL);
    assert!(!fx.bar().open, "the file list has the keyboard: Ctrl+H is not replace");
    // the keyboard back in the editor: replace again
    fx.app.focus_editor();
    fx.frames(3);
    fx.press(Key::H, CTRL);
    assert!(fx.bar().replace_open && !sidebar_has_keyboard(&fx));
    // moved to another key, Ctrl+H is the Global action's in the editor too
    fx.press(Key::Escape, Modifiers::NONE);
    fx.app.keymap.set(crate::keys::Action::NoteReplace, crate::keys::Binding::parse("Ctrl+Alt+R").unwrap()).unwrap();
    fx.press(Key::H, CTRL);
    assert!(!fx.bar().open && sidebar_has_keyboard(&fx), "Ctrl+H is focus_sidebar again");
}

// spec: KEY-051
#[test]
fn key_051_a_shadowed_key_fires_one_action_and_deletes_no_character() {
    let mut fx = Fx::new("one-action", "one two\n");
    fx.select(3, 3);
    fx.press(Key::H, CTRL);
    assert_eq!(fx.text(), "one two\n", "Ctrl+H did not delete the character before the cursor");
    assert!(fx.bar().replace_open && !sidebar_has_keyboard(&fx), "and the Global action did not fire too");
    // with the keyboard in a field of the bar it is the same
    fx.press(Key::H, CTRL);
    assert!(fx.bar().replace_open && !sidebar_has_keyboard(&fx));
    assert_eq!(fx.text(), "one two\n");
    // vim-lite normal mode: the scope is active there too
    let mut fx = Fx::new("one-action-vim", "one two\n");
    fx.app.cfg.vim_mode = true;
    fx.frames(3);
    fx.select(0, 0);
    fx.press(Key::H, CTRL);
    assert!(fx.bar().replace_open && !sidebar_has_keyboard(&fx));
}

// spec: KEY-051
#[test]
fn key_051_in_the_reading_view_and_a_read_only_note_the_global_key_works() {
    let mut fx = Fx::new("global-again", "one two\n");
    fx.select(0, 0);
    fx.press(Key::E, CTRL);
    fx.press(Key::H, CTRL);
    assert!(sidebar_has_keyboard(&fx) && !fx.bar().open, "the reading view");
    // a note that could not be read
    let mut fx = Fx::new("global-readonly", "one two\n");
    fx.select(0, 0);
    fx.app.notes.get_mut(Path::new("Start here.md")).unwrap().unreadable = Some("test".into());
    fx.frames(3);
    fx.press(Key::H, CTRL);
    assert!(sidebar_has_keyboard(&fx) && !fx.bar().open, "a read-only note");
    // under a modal dialog the keys do nothing at all (KEY-038)
    let mut fx = Fx::new("global-modal", "one two\n");
    fx.select(0, 0);
    fx.app.modal = Some(crate::app::Modal::DataUsage);
    fx.frames(3);
    fx.press(Key::H, CTRL);
    assert!(!fx.bar().open && !sidebar_has_keyboard(&fx));
}

// spec: EDIT-023, UX-002
#[test]
fn edit_023_alt_enter_follows_the_link_under_the_cursor() {
    let mut fx = Fx::new("follow", "see [[Tabs]] now\n");
    let alt = Modifiers { alt: true, ..Modifiers::NONE };
    fx.select(0, 0);
    fx.press(Key::Enter, alt);
    assert_eq!(fx.app.tabbar.tabs[fx.app.tabbar.active].view.path(), Some(Path::new("Start here.md")), "off a link nothing happens");
    assert_eq!(fx.text(), "see [[Tabs]] now\n", "and no line is typed");
    fx.select(7, 7);
    fx.press(Key::Enter, alt);
    fx.frames(3);
    assert_ne!(fx.app.tabbar.tabs[fx.app.tabbar.active].view.path(), Some(Path::new("Start here.md")), "the link is followed");
}
