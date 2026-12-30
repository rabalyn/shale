//! The Insert list by keyboard in the whole app (EDIT-492, KEY-090).

use super::data_tests::app_in;
use super::*;
use eframe::egui::{Event, Key, Modifiers};

struct Fx {
    app: ShaleApp,
    ctx: egui::Context,
    _dir: test_dir::TestDir,
    /// no autosave in the middle of a test: it writes the properties, which moves the text and the selection
    _clock: crate::ui_test_support::HeldClock,
}

impl Fx {
    fn new(tag: &str, note: &str, cursor: usize) -> Fx {
        Fx::with(tag, note, cursor, &[])
    }

    fn with(tag: &str, note: &str, cursor: usize, more: &[(&str, &[u8])]) -> Fx {
        let files = [&[("N.md", note.as_bytes())], more].concat();
        let (mut app, dir) = app_in(tag, &files);
        app.open(Path::new("N.md"), false);
        let ctx = egui::Context::default();
        app.ctx = Some(ctx.clone());
        let mut fx = Fx { app, ctx, _dir: dir, _clock: crate::ui_test_support::HeldClock::new() };
        fx.settle();
        let id = fx.editor_id();
        let mut state = egui::text_edit::TextEditState::load(&fx.ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(cursor))));
        state.store(&fx.ctx, id);
        fx.ctx.memory_mut(|m| m.request_focus(id));
        fx.settle();
        fx
    }

    fn editor_id(&self) -> egui::Id {
        self.app.tabbar.tabs[self.app.tabbar.active].editor.id
    }

    fn frame(&mut self, events: Vec<Event>) {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 900.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| app.run_frame(ui));
        out.textures_delta.clear();
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::ModifiersChanged(modifiers), Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }

    fn key(&mut self, key: Key) {
        self.press(key, Modifiers::NONE);
    }

    fn open_list(&mut self) {
        self.press(Key::I, Modifiers::ALT | Modifiers::SHIFT);
        self.settle();
        assert!(self.is_open(), "the key opens the list");
    }

    fn is_open(&self) -> bool {
        self.app.tabbar.tabs[self.app.tabbar.active].editor.insert_keys_open()
    }

    fn type_in(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.to_string())]);
    }

    /// The note without the properties an autosave writes.
    fn text(&self) -> String {
        crate::note_props::unstamped(&self.app.notes[Path::new("N.md")].text).to_string()
    }

    fn selection(&self) -> Option<(usize, usize)> {
        let state = egui::text_edit::TextEditState::load(&self.ctx, self.editor_id())?;
        state.cursor.char_range().map(|r| (r.secondary.index.0, r.primary.index.0))
    }

    /// What stands in the note, with `|` where the cursor is, and what else opened.
    fn outcome(&self) -> String {
        let raw = self.app.notes[Path::new("N.md")].text.to_string();
        let plain = self.text();
        let skipped = raw.chars().count() - plain.chars().count();
        let at = self.selection().map(|(a, b)| (a.saturating_sub(skipped), b.saturating_sub(skipped)));
        let mut marked: Vec<char> = plain.chars().collect();
        if let Some((a, b)) = at {
            marked.insert(b.min(marked.len()), '|');
            if a != b {
                marked.insert(a.min(marked.len()), '^');
            }
        }
        let flow = self.app.palette.flow.as_ref().map(|f| f.source.to_string());
        format!("{:?} flow={flow:?} modal={} list={}", marked.iter().collect::<String>(), self.app.modal.is_some(), self.is_open())
    }
}

const NOTE: &str = "one\n\ntwo\n";

/// The rows of the list in the order shown, with a source of an add-on as the last one.
const EMBED: usize = 0;
const GROUP: usize = 3;
const CALLOUTS: usize = 5;
const FORMULA: usize = 7;
const TEMPLATES: usize = 10;
const SOURCE: usize = 11;
const ROWS: usize = 12;

/// A vault with a contact group and a template beside the note.
fn full(tag: &str) -> Fx {
    let group = format!("{}/Team.md", crate::import::people::DEFAULT_DIR);
    let template = format!("{}/Drop-in/Sign.md", crate::vault::TEMPLATE_FOLDERS[0]);
    let files: [(&str, &[u8]); 2] = [(&group, b"---\ntype: group\nmembers:\n  - \"[[Ada]]\"\n---\n"), (&template, b"Signed.\n")];
    Fx::with(tag, NOTE, 4, &files)
}

/// Open the list, go `down` rows from the first and press Enter.
fn pick(tag: &str, down: usize) -> Fx {
    let mut fx = full(tag);
    fx.open_list();
    fx.enter_row(down);
    fx
}

impl Fx {
    /// Go `down` rows from the marked first one and press Enter.
    fn enter_row(&mut self, down: usize) {
        for _ in 0..down {
            self.key(Key::ArrowDown);
        }
        self.key(Key::Enter);
        self.settle();
    }

    fn editor(&self) -> &crate::editor::NoteEditor {
        &self.app.tabbar.tabs[self.app.tabbar.active].editor
    }
}

// spec: EDIT-492, KEY-090
#[test]
fn edit_492_every_entry_of_the_insert_list_is_inserted_by_keyboard() {
    let owner = "edit-492-source";
    crate::format_bar_ui_tests::offer_echo(owner, "tqlk");
    // what stands in the note afterwards, `|` the cursor, `^` the other end of a selection
    let written = [
        (EMBED, "one\n[!|\ntwo\n"),
        (1, "one\n> [!carousel]\n> ![[|]]\ntwo\n"),
        (2, "one\n> [!attendees]\n> - [ ] |\ntwo\n"),
        (4, "one\n| ^Column 1| | Column 2 |\n| --- | --- |\n|  |  |\n|  |  |\ntwo\n"),
        (6, "one\n```\n|\n```\ntwo\n"),
        (8, "one\n---\n|two\n"),
        (9, "one\n<div style=\"page-break-after: always;\"></div>\n|two\n"),
        // past the last row the mark goes round
        (ROWS, "one\n[!|\ntwo\n"),
    ];
    for (row, want) in written {
        let fx = pick(&format!("edit-492-{row}"), row);
        let shown = fx.outcome();
        assert!(shown.starts_with(&format!("{want:?}")) && !fx.is_open(), "row {row}: {shown}");
    }
    // the callouts, a list inside the list
    for (i, kind) in ["note", "abstract", "info", "todo", "tip", "success", "question", "warning", "failure", "danger", "bug", "example", "quote"].iter().enumerate() {
        let mut fx = pick(&format!("edit-492-callout-{i}"), CALLOUTS);
        assert!(fx.is_open(), "the list of callouts is open");
        fx.enter_row(i);
        let want = format!("one\n\n> [!{kind}] |\n\ntwo\n");
        assert!(fx.outcome().starts_with(&format!("{want:?}")), "{kind}: {}", fx.outcome());
    }
    // the contact group: the palette asks which group and how
    let mut fx = pick("edit-492-group", GROUP);
    assert!(fx.app.palette.flow.is_some() && !fx.is_open(), "{}", fx.outcome());
    fx.key(Key::Enter);
    fx.settle();
    fx.key(Key::Enter);
    fx.settle();
    assert!(fx.text().contains("[[Team]]"), "{}", fx.outcome());
    // the formula: its dialog has the keyboard and Ctrl+Enter inserts
    let mut fx = pick("edit-492-formula", FORMULA);
    assert!(fx.app.modal.is_some() && !fx.is_open(), "{}", fx.outcome());
    fx.type_in("x");
    fx.settle();
    fx.press(Key::Enter, Modifiers::COMMAND);
    fx.settle();
    assert!(fx.app.modal.is_none() && fx.text().contains("$x$"), "{}", fx.outcome());
    // a template of the vault
    let mut fx = pick("edit-492-template", TEMPLATES);
    assert!(fx.is_open(), "the list of templates is open");
    // typing finds it among the shipped ones
    fx.type_in("Sign");
    fx.settle();
    fx.key(Key::Enter);
    fx.settle();
    // the template's own step (its questions and what it writes) is answered with Enter
    if fx.app.modal.is_some() {
        fx.key(Key::Enter);
        fx.settle();
    }
    assert!(fx.text().contains("Signed."), "{}", fx.outcome());
    // what a source of an add-on inserts: its list opens on Download and Esc closes it
    let fx = pick("edit-492-add-on", SOURCE);
    let assist = &fx.editor().assist;
    assert!(assist.place_open() && assist.ext.open && assist.ext.downloading(), "{}", fx.outcome());
    assert_eq!(fx.text(), NOTE, "nothing is written before the pick");
    crate::link_prefix::unregister(owner);
}

// spec: EDIT-492
#[test]
fn edit_492_typing_finds_an_entry_inside_a_list() {
    let mut fx = Fx::new("edit-492-filter", NOTE, 4);
    fx.open_list();
    fx.type_in("warn");
    fx.settle();
    fx.key(Key::Enter);
    fx.settle();
    assert!(fx.text().contains("[!warning]"), "{}", fx.outcome());
}

// spec: EDIT-492, EDIT-021
#[test]
fn edit_492_esc_leaves_text_selection_and_undo_history() {
    let mut fx = Fx::new("edit-492-esc", NOTE, 4);
    let id = fx.editor_id();
    let mut state = egui::text_edit::TextEditState::load(&fx.ctx, id).unwrap();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(3))));
    state.store(&fx.ctx, id);
    fx.settle();
    let before = (fx.app.notes[Path::new("N.md")].text.to_string(), fx.selection());
    fx.open_list();
    for k in [Key::ArrowDown, Key::End, Key::Home, Key::ArrowUp, Key::ArrowRight, Key::ArrowLeft] {
        fx.key(k);
    }
    fx.type_in("zzz");
    // the first Esc forgets what was typed, the second closes
    fx.key(Key::Escape);
    assert!(fx.is_open());
    fx.key(Key::Escape);
    fx.settle();
    assert!(!fx.is_open());
    assert_eq!((fx.app.notes[Path::new("N.md")].text.to_string(), fx.selection()), before);
    // an undo step would take the text away from what it was
    fx.press(Key::Z, Modifiers::COMMAND);
    fx.settle();
    assert_eq!(fx.text(), crate::note_props::unstamped(&before.0).to_string());
}

// spec: KEY-090, EDIT-329
#[test]
fn key_090_the_list_opens_while_the_toolbar_is_hidden_and_in_vim_normal_mode() {
    let mut fx = Fx::new("key-090-hidden", NOTE, 4);
    fx.app.cfg.format_toolbar = false;
    fx.app.cfg.vim_mode = true;
    fx.settle();
    fx.key(Key::Escape);
    fx.open_list();
    fx.type_in("bullet");
    fx.type_in("rule");
    fx.key(Key::Escape);
    fx.type_in("horizontal");
    fx.key(Key::Enter);
    fx.settle();
    assert!(fx.text().contains("---"), "{}", fx.outcome());
}

// spec: EDIT-492
#[test]
fn edit_492_an_arrow_takes_over_the_open_insert_and_link_menus_of_the_toolbar() {
    for (name, want) in [("insert", "[!"), ("link", "[[")] {
        let mut fx = Fx::new(&format!("edit-492-over-{name}"), NOTE, 4);
        // what a click on the button does
        egui::Popup::open_id(&fx.ctx, egui::Id::unique(("format-bar", fx.editor_id(), name)));
        fx.settle();
        assert!(!fx.is_open());
        fx.key(Key::ArrowDown);
        fx.settle();
        assert!(fx.is_open() && !egui::Popup::is_any_open(&fx.ctx), "{name}");
        fx.key(Key::Enter);
        fx.settle();
        // the link to a note opens its list of notes, which has the keyboard
        let opened = name == "link" && fx.editor().assist.place_open();
        assert!(opened || fx.text().contains(want), "{name}: {}", fx.outcome());
    }
}

fn select_word(fx: &mut Fx) {
    let id = fx.editor_id();
    let mut state = egui::text_edit::TextEditState::load(&fx.ctx, id).unwrap();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(3))));
    state.store(&fx.ctx, id);
    fx.settle();
}

fn commit(text: &str) -> Event {
    Event::Ime(egui::ImeEvent::Commit(text.to_string()))
}

// spec: EDIT-492
#[test]
fn edit_492_nothing_the_text_box_would_act_on_reaches_the_note() {
    let mut fx = Fx::new("edit-492-sealed", NOTE, 4);
    // something an undo could take back
    fx.type_in("kept ");
    fx.settle();
    select_word(&mut fx);
    let before = (fx.text(), fx.selection());
    fx.open_list();
    let events = [Event::Cut, Event::Paste("zz".into()), commit("é"), Event::Ime(egui::ImeEvent::Preedit { text: "´".into(), active_range_chars: None })];
    for event in events {
        fx.frame(vec![event]);
        fx.settle();
        assert_eq!((fx.text(), fx.selection()), before, "{}", fx.outcome());
    }
    let command = Modifiers::COMMAND;
    for (key, modifiers) in [(Key::X, command), (Key::Z, command), (Key::Backspace, command), (Key::Enter, command), (Key::ArrowRight, Modifiers::SHIFT), (Key::Delete, Modifiers::NONE)] {
        fx.press(key, modifiers);
        fx.settle();
        assert_eq!((fx.text(), fx.selection()), before, "{key:?}: {}", fx.outcome());
    }
    assert!(fx.is_open(), "{}", fx.outcome());
    // the letters of an input method and pasted text are written into the filter
    fx.key(Key::Escape);
    fx.frame(vec![commit("war")]);
    fx.frame(vec![Event::Paste("ning".into())]);
    fx.settle();
    fx.key(Key::Enter);
    fx.settle();
    assert!(fx.text().contains("[!warning]"), "{}", fx.outcome());
}

// spec: EDIT-492
#[test]
fn edit_492_the_list_closes_when_the_note_changes_or_is_left() {
    let mut fx = Fx::with("edit-492-leave", NOTE, 4, &[("M.md", b"other\n")]);
    // a change from outside, as a reload writes it
    fx.open_list();
    fx.app.notes.get_mut(Path::new("N.md")).unwrap().text = "new from outside\n".into();
    fx.settle();
    assert!(!fx.is_open());
    // another note in the same tab
    fx.open_list();
    fx.app.open(Path::new("M.md"), false);
    fx.settle();
    fx.key(Key::Enter);
    fx.settle();
    assert!(!fx.is_open(), "{}", fx.outcome());
    assert!(!fx.app.notes[Path::new("M.md")].text.contains("[!"), "nothing is inserted into the other note");
    // another tab, by its key
    fx.app.open(Path::new("N.md"), true);
    fx.settle();
    let id = fx.editor_id();
    fx.ctx.memory_mut(|m| m.request_focus(id));
    fx.settle();
    fx.open_list();
    let tab = fx.app.tabbar.active;
    fx.press(Key::PageDown, Modifiers::COMMAND);
    fx.settle();
    assert_ne!(fx.app.tabbar.active, tab, "the key switches the tab");
    assert!(!fx.is_open());
    fx.press(Key::PageUp, Modifiers::COMMAND);
    fx.settle();
    assert_eq!(fx.app.tabbar.active, tab);
    assert!(!fx.is_open(), "it does not come back with its tab");
}

// spec: KEY-090, PAL-005
#[test]
fn key_090_the_palette_opens_the_list_and_its_enter_chooses_nothing_in_it() {
    let mut fx = Fx::new("key-090-palette", NOTE, 4);
    fx.press(Key::P, Modifiers::COMMAND | Modifiers::SHIFT);
    fx.settle();
    fx.type_in("Open the Insert menu");
    fx.settle();
    fx.key(Key::Enter);
    fx.settle();
    assert!(fx.is_open() && fx.app.modal.is_none(), "{}", fx.outcome());
    assert_eq!(fx.text(), NOTE, "no entry is chosen yet");
    fx.key(Key::Enter);
    fx.settle();
    assert!(fx.text().contains("[!"), "{}", fx.outcome());
}
