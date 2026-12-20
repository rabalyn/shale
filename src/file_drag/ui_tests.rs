//! Dragging a file from the file list onto an open note and onto a mail being written, and the menu and
//! key that do the same (EDIT-210 to EDIT-217, MAIL-246 to MAIL-249), in the whole window with real
//! pointer and key events (ADR-0060).

use super::ui::{MENU_ATTACH, MENU_LINK};
use crate::app::{Modal, Options, ShaleApp, View};
use crate::panels::TreeDrag;
use crate::ui_test_support::Headless;
use eframe::egui::text::CCursor;
use eframe::egui::{vec2, DragAndDrop, Event, Key, Modifiers, PointerButton, Pos2};
use std::path::Path;

/// The left edge of the main area (the ribbon and the left sidebar are left of it).
const MAIN_LEFT: f32 = 305.0;

const HOST: &str = "First line\nSecond line\nThird line\n";

const FILES: [(&str, &str); 7] = [("Host.md", HOST), ("Alpha.md", "Alpha body\n"), ("Beta.md", "Beta body\n"), ("pic.png", "not really a picture"), ("Doc.pdf", "%PDF-1.4\n"), ("data.csv", "a,b\n"), ("Folder/Inner.md", "Inner body\n")];

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("file-drag-ui-{tag}"));
        for (name, text) in FILES {
            std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
            std::fs::write(dir.join(name), text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        let mut w = W { app, hl: Headless::new_held(), dir };
        w.settle();
        w
    }

    /// A window with `Host` open in the editor.
    fn with_note(tag: &str) -> W {
        let mut w = W::new(tag);
        w.app.open(Path::new("Host.md"), false);
        w.settle();
        w
    }

    /// A window with a mail account, the mail view and a mail being written whose body is `HOST`.
    fn with_compose(tag: &str) -> W {
        let mut w = W::new(tag);
        w.app.cfg.mail_accounts = vec![crate::config::MailAccount { id: format!("fd-{tag}"), name: "Test".into(), host: "localhost".into(), port: 1, user: "ada".into(), ..Default::default() }];
        w.app.mail.watch.enabled = false;
        w.app.cfg.mail_sync_minutes = 0;
        w.app.mail.factory = std::sync::Arc::new(|_, _| Err("no mail server in this test".to_string()));
        w.app.mail.smtp_factory = std::sync::Arc::new(|_, _| Err("no mail server in this test".to_string()));
        w.app.show_view(View::mail(), false);
        crate::ui_test_support::poll_until("the mail store opens", || {
            w.hl.frame(&mut w.app, vec![]);
            w.app.mail.ready_store().is_some()
        });
        let mut draft = crate::mail::compose::new_draft(&w.app.cfg.mail_accounts[0].id, "Ada", "ada@example.com", "");
        draft.body = HOST.to_string();
        w.app.mail.compose = Some(crate::mail::compose_ui::Compose::new(draft));
        w.settle();
        w
    }

    /// A window with no tab open, so that no note is in the editor.
    fn without_note(tag: &str) -> W {
        let mut w = W::new(tag);
        while !w.app.tabbar.tabs.is_empty() {
            w.app.close_tab(0);
        }
        w.settle();
        assert!(!w.app.note_editor_open(), "no note is open in the editor");
        w
    }

    fn settle(&mut self) {
        self.hl.settle(&mut self.app);
        self.hl.frames(&mut self.app, 3);
        self.hl.settle(&mut self.app);
    }

    /// The row of the file list (left of the main area) that says `text`.
    fn row(&self, text: &str) -> Pos2 {
        let found = self.hl.text.iter().find(|(t, p)| t == text && p.x < MAIN_LEFT);
        let (_, p) = found.unwrap_or_else(|| panic!("no row {text:?}; rows: {:?}", self.hl.text.iter().filter(|(_, p)| p.x < MAIN_LEFT).map(|(t, _)| t.as_str()).collect::<Vec<_>>()));
        *p + vec2(6.0, 6.0)
    }

    /// Press on the row `from` and drag to `to`, staying there with the button down.
    fn drag(&mut self, from: &str, to: Pos2) {
        let p = self.row(from);
        self.hl.press_and_move(&mut self.app, p, &Headless::steps(p, to, 10));
    }

    fn drop_at(&mut self, at: Pos2) {
        self.hl.release(&mut self.app, at);
        self.settle();
    }

    fn drag_drop(&mut self, from: &str, to: Pos2) {
        self.drag(from, to);
        self.drop_at(to);
    }

    fn dragging(&self) -> bool {
        DragAndDrop::has_payload_of_type::<TreeDrag>(self.hl.ctx())
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == what)
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.hl.frames(&mut self.app, 3);
    }

    /// Move the keyboard selection of the file list to the file `name` with J and K.
    fn select_row(&mut self, name: &str) {
        let want = Some(Path::new(name));
        for key in [Key::J, Key::K] {
            for _ in 0..12 {
                if self.app.tree.sel.as_deref() == want {
                    return;
                }
                self.key(key, Modifiers::NONE);
            }
        }
        assert_eq!(self.app.tree.sel.as_deref(), want, "the selection reached {name}");
    }

    /// The text of the note `Host` as the editor holds it.
    fn host(&self) -> String {
        self.app.notes[Path::new("Host.md")].text.clone()
    }

    /// The place just before the char `n` of the text of the note in the editor.
    fn editor_char(&self, n: usize) -> Pos2 {
        let (galley, pos) = self.app.tabbar.tabs[self.app.tabbar.active].editor.last_layout().expect("the note was drawn");
        pos + galley.pos_from_cursor(CCursor::new(n)).left_center().to_vec2() + vec2(1.0, 0.0)
    }

    /// The place just before the char `n` of the body of the mail being written.
    fn body_char(&self, n: usize) -> Pos2 {
        let a = self.app.mail.compose.as_ref().and_then(|c| c.drop_areas.clone()).expect("the compose window was drawn");
        a.text.1 + a.text.0.pos_from_cursor(CCursor::new(n)).left_center().to_vec2() + vec2(1.0, 0.0)
    }

    /// A place of the compose window that is not the text of its body.
    fn window_outside_body(&self) -> Pos2 {
        let a = self.app.mail.compose.as_ref().and_then(|c| c.drop_areas.clone()).expect("the compose window was drawn");
        Pos2::new(a.window.center().x, a.window.min.y + 5.0)
    }

    fn body(&self) -> String {
        self.app.mail.compose.as_ref().unwrap().draft.body.clone()
    }

    fn attachments(&self) -> Vec<(String, String)> {
        self.app.mail.compose.as_ref().unwrap().draft.attachments.iter().map(|a| (a.name.clone(), a.mime.clone())).collect()
    }

    fn right_click_row(&mut self, name: &str) {
        let p = self.row(name);
        self.hl.click(&mut self.app, p, PointerButton::Secondary);
    }

    fn files_unchanged(&self) {
        for (name, text) in FILES {
            if name != "Host.md" {
                assert_eq!(std::fs::read_to_string(self.dir.join(name)).unwrap(), text, "{name} was not touched");
            }
        }
    }
}

// spec: EDIT-210, EDIT-211
#[test]
fn edit_210_a_note_dragged_from_the_file_list_is_linked_at_the_place_of_the_drop() {
    let mut w = W::with_note("note");
    let to = w.editor_char(HOST.find("Second").unwrap() + 3);
    w.drag("Alpha", to);
    assert!(w.dragging(), "the drag started in the file list");
    assert!(w.painted("Insert link"), "the label says what the drop does: {:?}", w.hl.text);
    assert_eq!(w.host(), HOST, "nothing is written before the drop");
    w.drop_at(to);
    assert_eq!(w.host(), HOST.replacen("Sec", "Sec[[Alpha]]", 1), "the link is where the pointer was let go");
    assert!(!w.dragging());
    assert!(w.app.modal.is_none() || !matches!(w.app.modal, Some(Modal::Import(_))), "the Import dialog is for files from outside");
    assert!(w.dir.join("Alpha.md").exists(), "nothing was moved");
    w.files_unchanged();
    // a drop below the text is at its end
    let area = w.app.tabbar.tabs[w.app.tabbar.active].editor.last_area.unwrap();
    let below = Pos2::new(area.center().x, area.max.y - 4.0);
    w.drag_drop("Beta", below);
    assert!(w.host().ends_with("Third line\n[[Beta]]") || w.host().ends_with("Third line\n[[Beta]]\n"), "{:?}", w.host());
}

// spec: EDIT-211
#[test]
fn edit_211_a_picture_and_a_pdf_are_embeds_and_another_file_a_link() {
    let mut w = W::with_note("forms");
    let to = w.editor_char(0);
    assert!(w.dir.join("pic.png").exists());
    for (row, link) in [("pic.png", "![[pic.png]]"), ("Doc.pdf", "![[Doc.pdf]]"), ("data.csv", "[[data.csv]]")] {
        let before = w.host();
        w.drag(row, to);
        assert!(if row == "data.csv" { w.painted("Insert link") } else { w.painted("Insert embed") }, "{row}: {:?}", w.hl.text);
        w.drop_at(to);
        assert_eq!(w.host(), format!("{link}{before}"), "{row}");
    }
}

// spec: EDIT-213
#[test]
fn edit_213_a_folder_dropped_on_a_note_inserts_nothing_and_says_so() {
    let mut w = W::with_note("folder");
    let to = w.editor_char(3);
    w.drag("Folder", to);
    assert!(w.painted("Can't drop a folder"), "{:?}", w.hl.text);
    w.drop_at(to);
    assert_eq!(w.host(), HOST, "nothing was inserted");
    assert!(w.app.toasts.iter().any(|(t, _)| t == super::links::FOLDER_HINT), "a message says why: {:?}", w.app.toasts);
    assert!(w.dir.join("Folder").join("Inner.md").exists(), "nothing was moved");
}

// spec: EDIT-214
#[test]
fn edit_214_undo_takes_the_inserted_link_out_in_one_step() {
    let mut w = W::with_note("undo");
    w.app.open(Path::new("Host.md"), false);
    let to = w.editor_char(5);
    w.drag_drop("Alpha", to);
    assert!(w.host().contains("[[Alpha]]"));
    let id = w.app.tabbar.tabs[w.app.tabbar.active].editor.id;
    assert!(w.hl.ctx().memory(|m| m.has_focus(id)), "the note has the keyboard after the drop");
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.host(), HOST, "one Ctrl+Z puts the text back");
}

// spec: EDIT-215
#[test]
fn edit_215_the_text_is_outlined_while_a_file_is_dragged_over_it() {
    let mut w = W::with_note("feedback");
    let area = w.app.tabbar.tabs[w.app.tabbar.active].editor.last_area.unwrap();
    let to = w.editor_char(2);
    assert!(!w.hl.rects.iter().any(|(r, _)| *r == area), "no outline before the drag");
    w.drag("Alpha", to);
    assert!(w.hl.rects.iter().any(|(r, _)| *r == area), "the text of the note is marked: {:?}", w.hl.rects);
    assert!(w.painted("Insert link"));
    // over the file list again the file list's own drag says what it does, and ours is gone
    let over_list = w.row("Beta");
    w.hl.press_and_move(&mut w.app, to, &[over_list]);
    assert!(!w.painted("Insert link") && !w.hl.rects.iter().any(|(r, _)| *r == area));
    w.drop_at(over_list);
}

// spec: EDIT-216
#[test]
fn edit_216_esc_cancels_the_drag_and_nothing_is_inserted() {
    let mut w = W::with_note("esc");
    let to = w.editor_char(4);
    w.drag("Alpha", to);
    assert!(w.dragging());
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.dragging(), "Esc ends the drag");
    assert!(!w.painted("Insert link"), "the label is gone");
    w.drop_at(to);
    assert_eq!(w.host(), HOST, "letting go afterwards inserts nothing");
    w.files_unchanged();
}

// spec: EDIT-217
#[test]
fn edit_217_the_menu_of_a_file_inserts_its_link_at_the_cursor_and_only_while_a_note_is_open() {
    let mut w = W::without_note("menu");
    w.right_click_row("Alpha");
    assert!(!w.painted(MENU_LINK), "no note is open in the editor: no entry; {:?}", w.hl.text);
    assert!(!w.painted(MENU_ATTACH), "no mail is being written: no entry");
    w.key(Key::Escape, Modifiers::NONE);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    w.right_click_row("Alpha");
    assert!(w.painted(MENU_LINK), "{:?}", w.hl.text);
    let entry = w.hl.text.iter().find(|(t, _)| t == MENU_LINK).map(|(_, p)| *p).unwrap();
    w.hl.click(&mut w.app, entry + vec2(6.0, 6.0), PointerButton::Primary);
    w.settle();
    let text = w.host();
    assert_eq!(text.matches("[[Alpha]]").count(), 1, "{text:?}");
    assert_eq!(text.replacen("[[Alpha]]", "", 1), HOST, "only the link was added");
    // a folder has no such entry
    w.right_click_row("Folder");
    assert!(!w.painted(MENU_LINK) && !w.painted(MENU_ATTACH), "{:?}", w.hl.text);
}

// spec: EDIT-217
#[test]
fn edit_217_the_key_of_the_file_list_inserts_a_link_to_the_selected_file() {
    let mut w = W::with_note("key");
    w.key(Key::E, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(w.app.tree.sel.is_some(), "the file list has the keyboard");
    w.select_row("Beta.md");
    w.key(Key::I, Modifiers::SHIFT);
    w.settle();
    let text = w.host();
    assert_eq!(text.replacen("[[Beta]]", "", 1), HOST, "{text:?}");
    assert!(text.contains("[[Beta]]"));
    assert!(w.app.tree.sel.is_none(), "the note has the keyboard again");
}

// spec: EDIT-217
#[test]
fn edit_217_the_key_with_no_note_open_says_so_and_changes_nothing() {
    let mut w = W::without_note("keynone");
    w.key(Key::E, Modifiers::COMMAND | Modifiers::SHIFT);
    w.select_row("Beta.md");
    w.key(Key::I, Modifiers::SHIFT);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Open a note in the editor")), "{:?}", w.app.toasts);
    assert_eq!(std::fs::read_to_string(w.dir.join("Host.md")).unwrap(), HOST);
}

// spec: MAIL-246, MAIL-127, #1482
#[test]
fn mail_246_a_note_dropped_on_the_mail_window_says_how_many_comments_go_along() {
    let mut w = W::with_compose("attach-private");
    std::fs::write(w.dir.join("Alpha.md"), "Alpha %%SECRET%% <!-- SECRET -->\n").unwrap();
    let to = w.window_outside_body();
    w.drag_drop("Alpha", to);
    assert_eq!(w.attachments(), [("Alpha.md".to_string(), "text/markdown".to_string())]);
    assert!(w.painted("Alpha.md: This note holds 2 comments. They are sent with the file."), "{:?}", w.hl.text);
    assert!(!w.hl.text.iter().any(|(t, _)| t.contains("SECRET")));
    assert_eq!(w.app.mail.compose.as_ref().unwrap().draft.attachments[0].data.as_slice(), "Alpha %%SECRET%% <!-- SECRET -->\n".as_bytes(), "the bytes are the file");
}

// spec: MAIL-246
#[test]
fn mail_246_a_file_dropped_on_the_mail_window_is_attached_and_a_note_as_attach_note() {
    let mut w = W::with_compose("attach");
    let to = w.window_outside_body();
    w.drag("Alpha", to);
    assert!(w.painted("Attach"), "{:?}", w.hl.text);
    w.drop_at(to);
    assert_eq!(w.attachments(), [("Alpha.md".to_string(), "text/markdown".to_string())], "a note goes in as Attach note");
    assert_eq!(w.body(), HOST, "the text is not changed");
    let a = w.app.mail.compose.as_ref().unwrap();
    assert_eq!(a.draft.attachments[0].data.as_slice(), "Alpha body\n".as_bytes());
    // a PDF dropped on the body's text is attached, not linked
    let in_body = w.body_char(3);
    w.drag_drop("Doc.pdf", in_body);
    assert_eq!(w.attachments().last().unwrap(), &("Doc.pdf".to_string(), "application/pdf".to_string()));
    assert_eq!(w.body(), HOST);
    assert!(w.dir.join("Alpha.md").exists() && w.dir.join("Doc.pdf").exists(), "nothing was moved");
}

// spec: MAIL-247
#[test]
fn mail_247_a_note_dropped_on_the_body_is_a_link_in_it_at_the_place_of_the_drop() {
    let mut w = W::with_compose("body");
    let to = w.body_char(HOST.find("Second").unwrap() + 3);
    w.drag("Alpha", to);
    assert!(w.painted("Insert link"), "{:?}", w.hl.text);
    w.drop_at(to);
    assert_eq!(w.body(), HOST.replacen("Sec", "Sec[[Alpha]]", 1));
    assert!(w.attachments().is_empty(), "nothing is attached");
    assert!(w.app.mail.compose.as_ref().unwrap().rev > 0, "the draft counts as changed");
}

// spec: MAIL-248
#[test]
fn mail_248_a_folder_dropped_on_the_mail_attaches_nothing_and_says_so() {
    let mut w = W::with_compose("folder");
    for to in [w.window_outside_body(), w.body_char(2)] {
        w.drag("Folder", to);
        assert!(w.painted("Can't drop a folder"), "{:?}", w.hl.text);
        w.drop_at(to);
        assert!(w.attachments().is_empty() && w.body() == HOST, "nothing changed");
    }
    assert!(w.app.toasts.iter().any(|(t, _)| t == super::decide::ATTACH_FOLDER_HINT), "{:?}", w.app.toasts);
}

// spec: EDIT-216
#[test]
fn edit_216_esc_over_the_mail_cancels_the_drag_and_the_window_stays_open() {
    let mut w = W::with_compose("esc");
    let to = w.window_outside_body();
    w.drag("Alpha", to);
    assert!(w.dragging());
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.dragging(), "Esc ends the drag");
    assert!(w.app.mail.compose.is_some(), "the window did not close");
    w.drop_at(to);
    assert!(w.attachments().is_empty(), "nothing was attached");
}

// spec: MAIL-249
#[test]
fn mail_249_the_menu_of_a_file_attaches_it_to_the_mail_being_written() {
    let mut w = W::with_compose("menu");
    w.right_click_row("Beta");
    assert!(w.painted(MENU_ATTACH), "{:?}", w.hl.text);
    assert!(!w.painted(MENU_LINK), "no note is open in the editor");
    let entry = w.hl.text.iter().find(|(t, _)| t == MENU_ATTACH).map(|(_, p)| *p).unwrap();
    w.hl.click(&mut w.app, entry + vec2(6.0, 6.0), PointerButton::Primary);
    w.settle();
    assert_eq!(w.attachments(), [("Beta.md".to_string(), "text/markdown".to_string())]);
    w.right_click_row("Folder");
    assert!(!w.painted(MENU_ATTACH), "a folder has no such entry");
}

// spec: EDIT-213, EDIT-217
#[test]
fn edit_213_a_folder_through_the_key_inserts_nothing_and_says_so() {
    let mut w = W::with_note("keyfolder");
    w.app.insert_link_from_list(Path::new("Folder"));
    w.settle();
    assert_eq!(w.host(), HOST, "nothing was inserted");
    assert!(w.app.toasts.iter().any(|(t, _)| t == super::links::FOLDER_HINT), "{:?}", w.app.toasts);
}

// spec: MAIL-248, MAIL-249
#[test]
fn mail_248_a_folder_through_the_attach_action_attaches_nothing_and_says_so() {
    let mut w = W::with_compose("attachfolder");
    w.app.attach_from_list(Path::new("Folder"));
    assert!(w.attachments().is_empty());
    assert!(w.app.toasts.iter().any(|(t, _)| t == super::decide::ATTACH_FOLDER_HINT), "{:?}", w.app.toasts);
}

// spec: EDIT-210
#[test]
fn edit_210_the_reading_view_is_no_target_and_a_drop_below_the_text_goes_to_its_end() {
    let mut w = W::with_note("below");
    let area = w.app.tabbar.tabs[w.app.tabbar.active].editor.last_area.unwrap();
    // below the last line of the text but inside the text box: the end of the text
    let below = Pos2::new(area.center().x, area.max.y - 2.0);
    w.drag_drop("Alpha", below);
    assert!(w.host().trim_end().ends_with("[[Alpha]]"), "{:?}", w.host());
    // in the reading view the text is no target
    let mut w = W::with_note("reading-view");
    let tab = w.app.tabbar.active;
    w.app.tabbar.tabs[tab].reading = true;
    w.settle();
    let to = Pos2::new(area.center().x, area.min.y + 40.0);
    w.drag_drop("Alpha", to);
    assert_eq!(w.host(), HOST, "nothing was inserted in the reading view");
}
