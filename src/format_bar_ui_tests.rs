//! The formatting toolbar (EDIT-026, EDIT-027, EDIT-028) driven in the whole window with real clicks.

use crate::app::{Options, ShaleApp};
use crate::format::Cmd;
use crate::markdown::Align;
use crate::ui_test_support::Headless;
use eframe::egui::{self, text::CCursor, text::CCursorRange, Event, PointerButton};
use std::path::{Path, PathBuf};

const NOTE: &str = "Start here.md";

/// The label of the button or menu row for a command, with the keys a new window has on Linux.
fn tip(cmd: Cmd) -> String {
    let map = crate::keys::Keymap::from_overrides_for(&Default::default(), false);
    let keys: Vec<_> = crate::note_entries::actions().filter_map(|a| map.hint(a).map(|h| (a, h))).collect();
    crate::note_entries::of(cmd).tooltip(&keys)
}

/// The label of the heading button.
fn heading_tip() -> String {
    let map = crate::keys::Keymap::from_overrides_for(&Default::default(), false);
    let keys: Vec<_> = crate::note_entries::actions().filter_map(|a| map.hint(a).map(|h| (a, h))).collect();
    crate::note_entries::headings().tooltip(&keys)
}

/// The label of the main part of a colour button that would apply `colour`.
fn colour_tip(font: bool, colour: &str) -> String {
    let (name, key) = if font { ("Font colour", "Alt+F") } else { ("Highlight colour", "Alt+Y") };
    format!("{name}: {colour} ({key})")
}

struct Fx {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
    /// Holds the sync tree lock for the fixture's life, so the 0.8 s autosave does nothing: on a
    /// loaded machine it would otherwise save the note mid-test and stamp `created:`/`modified:`
    /// into the buffer, which moves the text and the char offsets the tests select by.
    _tree: Option<crate::git::TreeGuard>,
}

impl Fx {
    fn new(tag: &str, text: &str) -> Fx {
        Fx::with_files(tag, text, &[])
    }

    /// A note with this text in the user guide plus these files.
    fn with_files(tag: &str, text: &str, files: &[(&str, &str)]) -> Fx {
        // one directory per fixture: `cargo test` runs the tests as threads of one process
        let dir = test_dir::TestDir::new(&format!("fbar-{tag}"));
        crate::userguide::write_demo_vault(&dir).unwrap();
        for (name, body) in files {
            std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
            std::fs::write(dir.join(name), body).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        // these tests drive the Linux/Windows defaults of the Alt keys (KEY-015), which macOS does not have
        app.keymap = crate::keys::Keymap::from_overrides_for(&app.cfg.keybindings, false);
        app.open(Path::new(NOTE), false);
        let mut hl = Headless::new_held();
        hl.frames(&mut app, 4);
        app.notes.get_mut(Path::new(NOTE)).unwrap().text = (text.to_string()).into();
        hl.frames(&mut app, 3);
        let _tree = app.sync.tree.try_hold().expect("a new window has the tree lock free");
        Fx { app, hl, dir, _tree: Some(_tree) }
    }

    fn text(&self) -> String {
        self.app.notes.get(Path::new(NOTE)).unwrap().text.clone()
    }

    fn editor_id(&self) -> egui::Id {
        self.app.tabbar.tabs[self.app.tabbar.active].editor.id
    }

    /// Select the text between two markers in chars: as a mouse selection leaves it; the editor has the keyboard.
    fn select(&mut self, from: usize, to: usize) {
        let id = self.editor_id();
        self.app.tabbar.tabs[self.app.tabbar.active].editor.request_focus = true;
        self.hl.frames(&mut self.app, 3);
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
        st.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 2);
    }

    /// The selected text of the editor.
    fn selected(&self) -> String {
        let id = self.editor_id();
        let r = egui::text_edit::TextEditState::load(self.hl.ctx(), id).and_then(|st| st.cursor.char_range()).unwrap();
        let (a, b) = (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0));
        self.text().chars().skip(a).take(b - a).collect()
    }

    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    /// Open a menu of the toolbar and click a row in it.
    fn pick(&mut self, menu: &str, row: &str) {
        self.click(menu);
        self.click(row);
    }

    fn has_focus(&self) -> bool {
        self.hl.ctx().memory(|m| m.has_focus(self.editor_id()))
    }

    fn has(&mut self, label: &str) -> bool {
        self.hl.try_label(&mut self.app, label).is_some()
    }
}

// spec: EDIT-026
#[test]
fn the_toolbar_is_above_the_text_of_a_note_and_the_setting_and_the_reading_view_hide_it() {
    let mut fx = Fx::new("shown", "one two three\n");
    for label in [
        tip(Cmd::Bold),
        tip(Cmd::Italic),
        tip(Cmd::Strike),
        colour_tip(false, "#FFFF00"),
        "Highlight colours…".into(),
        colour_tip(true, "#E53E3E"),
        "Font colours…".into(),
        heading_tip(),
        tip(Cmd::Bullet),
        tip(Cmd::Numbered),
        tip(Cmd::Task),
        tip(Cmd::Quote),
        "Link to".into(),
        "Insert".into(),
        "More buttons".into(),
    ] {
        assert!(fx.has(&label), "{label} is on the toolbar");
    }
    let menus: [(&str, &[Cmd]); 3] = [("Link to", &[Cmd::WikiLink, Cmd::WebLink]), ("Insert", &[Cmd::Embed, Cmd::Carousel, Cmd::Table, Cmd::CodeBlock, Cmd::Rule, Cmd::PageBreak]), ("More buttons", &[Cmd::Highlight, Cmd::Code, Cmd::Clear])];
    for (menu, rows) in menus {
        fx.click(menu);
        for &cmd in rows {
            assert!(fx.has(&tip(cmd)) || matches!(cmd, Cmd::WikiLink), "{cmd:?} is in {menu}");
        }
        fx.click(menu);
    }
    let bold = fx.hl.find_label(&mut fx.app, &tip(Cmd::Bold));
    let (_, text_at) = fx.hl.text.iter().find(|(t, _)| t.starts_with("one two")).cloned().expect("the note text is painted");
    assert!(bold.center().y < text_at.y, "the toolbar is above the text");
    // the reading view has none
    fx.app.tabbar.tabs[fx.app.tabbar.active].reading = true;
    fx.hl.frames(&mut fx.app, 3);
    assert!(!fx.has(&tip(Cmd::Bold)), "not in the reading view");
    fx.app.tabbar.tabs[fx.app.tabbar.active].reading = false;
    fx.hl.frames(&mut fx.app, 3);
    assert!(fx.has(&tip(Cmd::Bold)));
    // the setting
    fx.app.cfg.format_toolbar = false;
    fx.hl.frames(&mut fx.app, 3);
    assert!(!fx.has(&tip(Cmd::Bold)), "Show formatting toolbar off");
    assert!(!fx.has("Highlight colours…"));
}

// spec: EDIT-027
#[test]
fn a_click_wraps_the_selection_is_one_undo_step_and_gives_the_keyboard_back() {
    let mut fx = Fx::new("bold", "one two three\n");
    fx.select(4, 7);
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.text(), "one **two** three\n");
    assert_eq!(fx.selected(), "two", "the word stays selected");
    assert!(fx.has_focus(), "the editor has the keyboard again");
    // typing goes into the note, replacing the selection
    fx.hl.frame(&mut fx.app, vec![Event::Text("2".into())]);
    fx.hl.frames(&mut fx.app, 2);
    assert_eq!(fx.text(), "one **2** three\n");
    // a second click on the same button takes the markers off
    fx.select(6, 7);
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.text(), "one 2 three\n");
    // each click was one step of the note's history (EDIT-021)
    let mut text = fx.text();
    let rel = PathBuf::from(NOTE);
    assert!(fx.app.undo.of(&rel).undo(&mut text).is_some());
    assert_eq!(text, "one **2** three\n", "the unwrap is one step");
    assert!(fx.app.undo.of(&rel).undo(&mut text).is_some() && fx.app.undo.of(&rel).undo(&mut text).is_some());
    assert_eq!(text, "one two three\n", "and the wrap is one step");
}

// spec: EDIT-027
#[test]
fn line_buttons_and_the_heading_menu_work_on_the_lines_of_the_selection() {
    let mut fx = Fx::new("lines", "alpha\nbeta\ngamma\n");
    fx.select(2, 8);
    fx.click(&tip(Cmd::Bullet));
    assert_eq!(fx.text(), "- alpha\n- beta\ngamma\n");
    fx.click(&tip(Cmd::Bullet));
    assert_eq!(fx.text(), "alpha\nbeta\ngamma\n", "a second click toggles off");
    fx.select(0, 0);
    fx.click(&heading_tip());
    fx.click("Heading 2");
    assert_eq!(fx.text(), "## alpha\nbeta\ngamma\n");
    fx.click(&heading_tip());
    fx.click("Normal text");
    assert_eq!(fx.text(), "alpha\nbeta\ngamma\n");
    fx.select(0, 17);
    fx.click(&tip(Cmd::Task));
    assert_eq!(fx.text(), "- [ ] alpha\n- [ ] beta\n- [ ] gamma\n");
}

// spec: EDIT-111
#[test]
fn the_alignment_buttons_wrap_the_paragraph_under_the_cursor_and_take_the_wrapper_off_again() {
    let mut fx = Fx::new("align", "alpha\nbeta\n\ngamma\n");
    fx.select(2, 2);
    fx.pick("More buttons", &tip(Cmd::Align(Align::Center)));
    assert_eq!(fx.text(), "<div align=\"center\">\n\nalpha\nbeta\n\n</div>\n\ngamma\n");
    fx.pick("More buttons", &tip(Cmd::Align(Align::Right)));
    assert_eq!(fx.text(), "<div align=\"right\">\n\nalpha\nbeta\n\n</div>\n\ngamma\n", "another alignment changes the wrapper");
    fx.pick("More buttons", &tip(Cmd::Align(Align::Left)));
    assert_eq!(fx.text(), "alpha\nbeta\n\ngamma\n", "left takes it off");
    // a selection over two paragraphs is one wrapper
    fx.select(0, 14);
    fx.pick("More buttons", &tip(Cmd::Align(Align::Center)));
    assert_eq!(fx.text(), "<div align=\"center\">\n\nalpha\nbeta\n\ngamma\n\n</div>\n");
    // each click is a step of the note's history (EDIT-021)
    let mut text = fx.text();
    assert!(fx.app.undo.of(Path::new(NOTE)).undo(&mut text).is_some());
    assert_eq!(text, "alpha\nbeta\n\ngamma\n");
}

// spec: EDIT-027, EDIT-016, EDIT-026
#[test]
fn the_buttons_work_with_the_markdown_preview_on() {
    let mut fx = Fx::new("preview", "one two\n\nlast line\n");
    fx.app.cfg.live_preview = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.select(0, 3);
    fx.click(&tip(Cmd::Italic));
    assert_eq!(fx.text(), "*one* two\n\nlast line\n");
    assert!(fx.has_focus());
    fx.pick("More buttons", &tip(Cmd::Highlight));
    assert_eq!(fx.text(), "*==one==* two\n\nlast line\n");
}

// spec: EDIT-066
#[test]
fn the_page_break_button_puts_the_marker_line_after_the_cursors_line() {
    let mut fx = Fx::new("pagebreak", "one two\n\nlast line\n");
    fx.select(3, 3);
    fx.pick("Insert", &tip(Cmd::PageBreak));
    assert_eq!(fx.text(), "one two\n\n<div style=\"page-break-after: always;\"></div>\n\nlast line\n");
    assert!(fx.has_focus());
}

// spec: EDIT-027, EDIT-010
#[test]
fn with_vim_lite_on_a_click_leaves_the_editor_in_a_mode_that_takes_keys() {
    let mut fx = Fx::new("vim", "one two three\n");
    fx.app.cfg.vim_mode = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.select(0, 0);
    // visual mode: the word "two"
    for keys in ["0", "w", "v", "l", "l"] {
        fx.hl.frame(&mut fx.app, vec![Event::Text(keys.into())]);
        fx.hl.frames(&mut fx.app, 2);
    }
    assert_eq!(fx.app.tabbar.tabs[fx.app.tabbar.active].editor.vim_status().as_deref(), Some("VISUAL"));
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.text(), "one **two** three\n");
    fx.hl.frames(&mut fx.app, 3);
    let ed = &fx.app.tabbar.tabs[fx.app.tabbar.active].editor;
    assert_eq!(ed.vim_status().as_deref(), Some("NORMAL"), "normal mode: keys are commands");
    // x in normal mode deletes a character instead of typing an x
    let before = fx.text().len();
    fx.hl.frame(&mut fx.app, vec![Event::Text("x".into())]);
    fx.hl.frames(&mut fx.app, 2);
    assert_eq!(fx.text().len(), before - 1);
    // i starts insert mode, and typing works after a click there too
    fx.hl.frame(&mut fx.app, vec![Event::Text("i".into())]);
    fx.hl.frames(&mut fx.app, 2);
    assert_eq!(fx.app.tabbar.tabs[fx.app.tabbar.active].editor.vim_status().as_deref(), Some("INSERT"));
    fx.click(&tip(Cmd::Italic));
    assert_eq!(fx.app.tabbar.tabs[fx.app.tabbar.active].editor.vim_status().as_deref(), Some("INSERT"), "insert mode stays");
    let n = fx.text().len();
    fx.hl.frame(&mut fx.app, vec![Event::Text("Z".into())]);
    fx.hl.frames(&mut fx.app, 2);
    assert_eq!(fx.text().len(), n + 1, "typing still goes into the note");
}

// spec: EDIT-027
#[test]
fn the_embed_button_opens_the_file_picker() {
    let mut fx = Fx::new("embed", "see \n");
    fx.select(4, 4);
    fx.pick("Insert", &tip(Cmd::Embed));
    assert_eq!(fx.text(), "see [!\n");
    assert!(fx.app.tabbar.tabs[fx.app.tabbar.active].editor.picker_visible(), "the `[!` file picker is open");
}

// spec: EDIT-028
#[test]
fn the_colour_palettes_write_canonical_tags_and_replace_the_colour_of_a_marked_text() {
    let mut fx = Fx::new("palette", "one two three\n");
    fx.select(4, 7);
    fx.click("Highlight colours…");
    fx.click("Highlight colour #39FF14");
    assert_eq!(fx.text(), "one <mark style=\"background: #39FF14;\">two</mark> three\n");
    assert_eq!(fx.selected(), "two");
    // another colour replaces it
    fx.click("Highlight colours…");
    fx.click("Highlight colour #FF00FF");
    assert_eq!(fx.text(), "one <mark style=\"background: #FF00FF;\">two</mark> three\n", "no nesting");
    // the font colour of the same text, from the presets of the settings
    fx.click("Font colours…");
    let first = crate::colour_tags::hex(fx.app.cfg.font_colours[0]);
    fx.click(&format!("Font colour {first}"));
    assert_eq!(fx.text(), format!("one <mark style=\"background: #FF00FF;\"><span style=\"color: {first};\">two</span></mark> three\n"), "the span goes inside the mark");
    // no highlight, and default colour
    fx.click("Highlight colours…");
    fx.click("No highlight");
    assert_eq!(fx.text(), format!("one <span style=\"color: {first};\">two</span> three\n"));
    fx.click("Font colours…");
    fx.click("Default colour");
    assert_eq!(fx.text(), "one two three\n");
    // a changed preset in the settings is what the palette offers
    fx.app.cfg.highlight_colours = vec![[1, 2, 3]];
    fx.click("Highlight colours…");
    fx.click("Highlight colour #010203");
    assert_eq!(fx.text(), "one <mark style=\"background: #010203;\">two</mark> three\n");
}

// spec: EDIT-028
#[test]
fn a_custom_colour_from_the_picker_is_written_in_the_canonical_form() {
    let mut fx = Fx::new("custom", "one two three\n");
    fx.select(4, 7);
    fx.click("Highlight colours…");
    fx.click("Custom colour…");
    assert!(fx.has("Apply"), "the colour picker is open");
    fx.click("Apply");
    assert_eq!(fx.text(), "one <mark style=\"background: #FFA500;\">two</mark> three\n", "the picker's start colour, as #RRGGBB");
    fx.click("Font colours…");
    fx.click("Custom colour…");
    fx.click("Apply");
    assert_eq!(fx.text(), "one <mark style=\"background: #FFA500;\"><span style=\"color: #DC143C;\">two</span></mark> three\n");
    // Esc-free: the palette closed after the pick, and a click on the button opens it again
    fx.click("Highlight colours…");
    assert!(fx.has("No highlight"));
}

// spec: EDIT-054
#[test]
fn the_main_part_of_a_colour_button_applies_the_current_colour_as_one_undo_step() {
    let mut fx = Fx::new("split-main", "one two three\n");
    fx.select(4, 7);
    fx.click(&colour_tip(false, "#FFFF00"));
    assert_eq!(fx.text(), "one <mark style=\"background: #FFFF00;\">two</mark> three\n", "the colour at the start of the run");
    assert!(!fx.has("No highlight"), "a click on the main part opens no palette");
    let rel = PathBuf::from(NOTE);
    let mut text = fx.text();
    assert!(fx.app.undo.of(&rel).undo(&mut text).is_some());
    assert_eq!(text, "one two three\n", "one undo step");
    // a colour picked from the palette is the current colour, in the tooltip and for the main part
    fx.click("Highlight colours…");
    fx.click("Highlight colour #39FF14");
    let at = fx.text().chars().count() - "three\n".len();
    fx.select(at, at + 5);
    assert!(fx.has(&colour_tip(false, "#39FF14")));
    fx.click(&colour_tip(false, "#39FF14"));
    assert_eq!(fx.text(), "one <mark style=\"background: #39FF14;\">two</mark> <mark style=\"background: #39FF14;\">three</mark>\n");
    // the font colour is the same
    let at = fx.text().find("two").unwrap();
    fx.select(at, at + 3);
    fx.click(&colour_tip(true, "#E53E3E"));
    assert!(fx.text().contains("<span style=\"color: #E53E3E;\">two</span>"), "{}", fx.text());
}

// spec: EDIT-054
#[test]
fn the_caret_part_of_a_colour_button_opens_the_palette_and_applies_nothing() {
    let mut fx = Fx::new("split-caret", "one two three\n");
    fx.select(4, 7);
    fx.click("Font colours…");
    assert!(fx.has("Default colour"), "the font palette is open");
    assert_eq!(fx.text(), "one two three\n");
}

// spec: EDIT-054
#[test]
fn no_highlight_and_default_colour_leave_the_current_colour_as_it_was() {
    let mut fx = Fx::new("split-none", "one two three\n");
    fx.select(4, 7);
    fx.click("Highlight colours…");
    fx.click("Highlight colour #39FF14");
    fx.click("Highlight colours…");
    fx.click("No highlight");
    assert_eq!(fx.text(), "one two three\n");
    assert!(fx.has(&colour_tip(false, "#39FF14")), "still the current colour");
    fx.click("Font colours…");
    fx.click("Default colour");
    assert!(fx.has(&colour_tip(true, "#E53E3E")));
}

// spec: EDIT-054, NAV-040
#[test]
fn the_current_colours_of_the_split_buttons_are_saved_with_the_vault_and_come_back() {
    let mut fx = Fx::new("split-saved", "one two three\n");
    fx.select(4, 7);
    fx.click("Highlight colours…");
    fx.click("Highlight colour #39FF14");
    fx.select(8, 13);
    fx.click("Font colours…");
    fx.click("Font colour #2F80ED");
    fx.app.save_vault_state().unwrap();
    let saved = crate::fsutil::read_to_string(crate::vault_state::VaultData::state_path(&fx.dir)).unwrap();
    assert!(saved.contains("\"highlight_colour\": \"#39FF14\"") && saved.contains("\"font_colour\": \"#2F80ED\""), "{saved}");
    // a new start of the app on the same vault: the buttons show them and the main part applies them
    let mut again = ShaleApp::build(Options { screenshot: None, vault: Some(fx.dir.to_path_buf()), view: None, keys: None }, false);
    again.open_vault(&fx.dir);
    // the Linux/Windows Alt keys, which the tooltips name (KEY-015)
    again.keymap = crate::keys::Keymap::from_overrides_for(&again.cfg.keybindings, false);
    again.open(Path::new(NOTE), false);
    let mut hl = Headless::new();
    hl.frames(&mut again, 4);
    again.notes.get_mut(Path::new(NOTE)).unwrap().text = "one two three\n".into();
    hl.frames(&mut again, 3);
    let id = again.tabbar.tabs[again.tabbar.active].editor.id;
    again.tabbar.tabs[again.tabbar.active].editor.request_focus = true;
    hl.frames(&mut again, 3);
    let mut st = egui::text_edit::TextEditState::load(hl.ctx(), id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(4), CCursor::new(7))));
    st.store(hl.ctx(), id);
    hl.frames(&mut again, 2);
    for label in [&colour_tip(false, "#39FF14"), &colour_tip(true, "#2F80ED")] {
        assert!(hl.try_label(&mut again, label).is_some(), "{label}");
    }
    let r = hl.find_label(&mut again, &colour_tip(false, "#39FF14"));
    hl.click(&mut again, r.center(), PointerButton::Primary);
    hl.frames(&mut again, 3);
    // an autosave that fell in the frames (a loaded machine) adds `created:` and `modified:`; they are not what is checked
    assert_eq!(crate::note_props::unstamped(&again.notes.get(Path::new(NOTE)).unwrap().text), "one <mark style=\"background: #39FF14;\">two</mark> three\n");
    // an unreadable value gives the default again
    again.vdata.state.highlight_colour = Some("pink".into());
    assert_eq!(again.vdata.state.toolbar_colours()[0], crate::vault_state::DEFAULT_HIGHLIGHT);
}

// spec: EDIT-054, EDIT-030
#[test]
fn in_a_cell_the_main_part_of_a_colour_button_colours_the_cell_text() {
    let mut fx = Fx::table("split-cell");
    fx.edit_cell("one two");
    fx.select_in_cell(4, 7);
    fx.click(&colour_tip(true, "#E53E3E"));
    assert_eq!(fx.text(), "before\n\n| A | B |\n|---|---|\n| one <span style=\"color: #E53E3E;\">two</span> | x |\n");
    assert_eq!(fx.editor().editing_cell(), Some((1, 0)), "the cell is still edited");
}

/// The Bold and the ⋯ button of the toolbar drawn alone in a window `width` wide (a few frames,
/// as the bar needs one to know its width): the first and the last button.
fn bar_ends(width: f32, scale: f32) -> (egui::Rect, egui::Rect) {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut bar = crate::format_bar::FormatBar::default();
    let palettes = crate::format_bar::Palettes {
        badges: &Default::default(),
        highlight: &[[255, 255, 0]],
        font: &[[255, 0, 0]],
        scale,
        text: egui::Id::NULL,
        keys: &[],
        chosen: None,
        templates: &|_| None,
        template_names: &Vec::new,
        icon: &|_, _, _, _| {},
    };
    let mut nodes = vec![];
    for _ in 0..3 {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 400.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
                bar.show(ui, "text", 0..0, false, &palettes);
            });
        });
        out.textures_delta.clear();
        nodes = out.platform_output.accesskit_update.take().expect("accessibility is on").nodes;
    }
    let find = |label: &str| {
        let b = nodes.iter().find(|(_, n)| n.label() == Some(label)).and_then(|(_, n)| n.bounds()).unwrap_or_else(|| panic!("no {label:?}"));
        egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))
    };
    (find("Bold: **text**"), find("More buttons"))
}

// spec: EDIT-026, EDIT-329
#[test]
fn edit_329_the_toolbar_is_one_row_at_every_width_and_centred_when_there_is_room() {
    let (bold, more) = bar_ends(1400.0, 1.0);
    let (left, right) = (bold.left(), 1400.0 - more.right());
    assert!(left > 100.0, "space left of a bar that fits: {left}");
    assert!((left - right).abs() <= 4.0, "as much space on both sides: {left} / {right}");
    for width in [1000.0, 700.0, 520.0, 420.0, 340.0, 300.0] {
        let (bold, more) = bar_ends(width, 1.0);
        assert!((bold.center().y - more.center().y).abs() < 1.0, "{width}: one row, {bold:?} {more:?}");
        assert!(more.right() <= width + 0.5, "{width}: ⋯ stays in sight: {more:?}");
    }
}

// spec: EDIT-026
#[test]
fn the_toolbar_button_size_setting_scales_the_buttons() {
    let (bold, clear) = bar_ends(1400.0, 1.0);
    let (big_bold, big_clear) = bar_ends(1400.0, 1.5);
    assert!((bold.height() - 26.0).abs() < 0.5, "base size: {bold:?}");
    assert!((big_bold.height() - 39.0).abs() < 0.5, "150 %: {big_bold:?}");
    assert!((big_clear.width() - clear.width() * 1.5).abs() < 0.5, "drawn buttons grow too");
    let (w, big_w) = (clear.right() - bold.left(), big_clear.right() - big_bold.left());
    assert!(big_w > w * 1.4, "the whole bar grows: {w} -> {big_w}");
    assert!(((1400.0 - big_clear.right()) - big_bold.left()).abs() <= 4.0, "and stays centred");
}

// spec: EDIT-026
#[test]
fn the_app_draws_the_toolbar_at_the_size_of_the_setting() {
    let mut fx = Fx::new("size", "one two");
    let base = fx.hl.find_label(&mut fx.app, &tip(Cmd::Bold));
    assert!((base.height() - 26.0 * 1.1).abs() < 0.5, "110 % by default: {base:?}");
    fx.app.cfg.toolbar_size = 200;
    fx.hl.frames(&mut fx.app, 3);
    assert!((fx.hl.find_label(&mut fx.app, &tip(Cmd::Bold)).height() - 52.0).abs() < 0.5);
    fx.app.cfg.toolbar_size = 5;
    fx.hl.frames(&mut fx.app, 3);
    assert!((fx.hl.find_label(&mut fx.app, &tip(Cmd::Bold)).height() - 26.0 * 0.8).abs() < 0.5, "a value out of range is clamped to 80 %");
}

const CELLS: &str = "before\n\n| A | B |\n|---|---|\n| one two | x |\n";
const ESC: Event = Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };

impl Fx {
    /// A note with a table drawn as a grid (the markdown preview is on).
    fn table(tag: &str) -> Fx {
        let mut fx = Fx::new(tag, CELLS);
        fx.app.cfg.live_preview = true;
        fx.hl.frames(&mut fx.app, 4);
        fx
    }

    /// Click into the cell with this text (it is edited in the grid).
    fn edit_cell(&mut self, text: &str) {
        let (_, at) = self.hl.text.iter().find(|(t, _)| t == text).cloned().unwrap_or_else(|| panic!("{text} is not painted"));
        self.hl.click(&mut self.app, at + egui::Vec2::new(4.0, 6.0), PointerButton::Primary);
        assert!(self.editor().editing_cell().is_some(), "the cell of {text} is edited");
    }

    fn editor(&self) -> &crate::editor::NoteEditor {
        &self.app.tabbar.tabs[self.app.tabbar.active].editor
    }

    /// Select chars in the box of the cell being edited (it has the keyboard).
    fn select_in_cell(&mut self, from: usize, to: usize) {
        let id = self.editor().cell_box_id();
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
        st.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 2);
    }

    fn selected_in_cell(&self) -> (usize, usize) {
        let r = egui::text_edit::TextEditState::load(self.hl.ctx(), self.editor().cell_box_id()).and_then(|st| st.cursor.char_range()).unwrap();
        (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0))
    }

    fn escape(&mut self) {
        self.hl.frame(&mut self.app, vec![ESC]);
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: EDIT-030, EDIT-027
#[test]
fn in_a_cell_the_inline_buttons_format_the_cell_selection_and_the_cursor_and_undo_takes_it_back_with_the_edit() {
    let mut fx = Fx::table("cell-inline");
    fx.edit_cell("one two");
    fx.select_in_cell(4, 7);
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.text(), "before\n\n| A | B |\n|---|---|\n| one **two** | x |\n", "the selection in the cell is wrapped, the note around it is not touched");
    assert_eq!(fx.editor().editing_cell(), Some((1, 0)), "the cell is still edited");
    assert_eq!(fx.selected_in_cell(), (6, 9), "the word stays selected, inside the markers");
    // a cursor with no selection: the pair goes in with the cursor between, and typing goes in there
    fx.select_in_cell(3, 3);
    fx.pick("More buttons", &tip(Cmd::Code));
    fx.hl.frame(&mut fx.app, vec![Event::Text("y".into())]);
    fx.hl.frames(&mut fx.app, 2);
    assert_eq!(fx.text(), "before\n\n| A | B |\n|---|---|\n| one`y` **two** | x |\n");
    // the same transforms toggle off again
    fx.select_in_cell(9, 12);
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.text(), "before\n\n| A | B |\n|---|---|\n| one`y` two | x |\n");
    // leaving the cell: everything is one step of the note's undo history (EDIT-021)
    fx.escape();
    assert_eq!(fx.editor().editing_cell(), None);
    let mut text = fx.text();
    assert!(fx.app.undo.of(&PathBuf::from(NOTE)).undo(&mut text).is_some());
    assert_eq!(text, CELLS, "one undo takes the formatting back together with the typing of the cell");
}

// spec: EDIT-030, EDIT-026
#[test]
fn while_a_cell_is_edited_the_line_buttons_are_greyed_out_and_do_nothing() {
    let mut fx = Fx::table("cell-lines");
    fx.edit_cell("one two");
    fx.select_in_cell(0, 3);
    let row = [tip(Cmd::Bullet), tip(Cmd::Numbered), tip(Cmd::Task), tip(Cmd::Quote), heading_tip()];
    let inserts = [Cmd::CodeBlock, Cmd::Rule, Cmd::Table, Cmd::Embed].map(tip);
    let centre = [tip(Cmd::Align(Align::Center))];
    for (menu, labels) in [(None, &row[..]), (Some("Insert"), &inserts[..]), (Some("More buttons"), &centre[..])] {
        for label in labels {
            match menu {
                Some(menu) => {
                    fx.pick(menu, label);
                    fx.click(menu);
                }
                None => fx.click(label),
            }
            assert_eq!(fx.text(), CELLS, "{label} does nothing in a cell");
            assert_eq!(fx.editor().editing_cell(), Some((1, 0)), "and the editing goes on");
        }
    }
    assert!(!fx.editor().picker_visible(), "the embed did not start the file picker");
    fx.click(&tip(Cmd::Italic));
    assert!(fx.text().contains("| *one* two |"), "the inline buttons are not greyed out: {}", fx.text());
}

// spec: EDIT-030, EDIT-027
#[test]
fn with_no_cell_edited_the_toolbar_acts_on_the_note_text_even_in_a_note_with_a_table() {
    let mut fx = Fx::table("cell-none");
    fx.select(0, 6);
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.text(), "**before**\n\n| A | B |\n|---|---|\n| one two | x |\n");
    fx.click(&tip(Cmd::Bullet));
    assert!(fx.text().starts_with("- **before**"), "the line buttons work: {}", fx.text());
    // after a cell was edited and left, the bar is back on the note
    fx.edit_cell("one two");
    fx.escape();
    fx.select(4, 10);
    fx.click(&tip(Cmd::Italic));
    assert!(fx.text().starts_with("- ***before***"), "{}", fx.text());
}

const BLOCK: &str = "before\n\n| A | B | C |\n|---|---|---|\n| a1 | b1 | c1 |\n| a2 | b2 | c2 |\n| a3 | b3 | c3 |\n";
const SHIFT: egui::Modifiers = egui::Modifiers::SHIFT;
const NONE: egui::Modifiers = egui::Modifiers::NONE;

impl Fx {
    /// A note with a 3 column, 4 row table drawn as a grid.
    fn block(tag: &str) -> Fx {
        let mut fx = Fx::new(tag, BLOCK);
        fx.app.cfg.live_preview = true;
        fx.hl.frames(&mut fx.app, 4);
        fx
    }

    fn press(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.hl.frames(&mut self.app, 3);
    }

    fn type_text(&mut self, s: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(s.into())]);
        self.hl.frames(&mut self.app, 3);
    }

    fn selected_cells(&self) -> Vec<(usize, usize)> {
        self.editor().selected_cells()
    }

    /// The cells of the first table: header row first.
    fn cells(&self) -> Vec<Vec<String>> {
        let t = &crate::table::find_tables(&self.text())[0].table;
        std::iter::once(t.header.clone()).chain(t.rows.iter().cloned()).collect()
    }

    /// One undo of the note's history.
    fn undo(&mut self) -> String {
        let mut text = self.text();
        assert!(self.app.undo.of(&PathBuf::from(NOTE)).undo(&mut text).is_some());
        text
    }

    /// Select the 2 by 2 block b1 c1 / b2 c2 with Shift+Right and Shift+Down from b1.
    fn block_b1_c2(&mut self) {
        self.edit_cell("b1");
        self.press(egui::Key::ArrowRight, SHIFT);
        self.press(egui::Key::ArrowDown, SHIFT);
        assert_eq!(self.selected_cells(), [(1, 1), (1, 2), (2, 1), (2, 2)]);
    }
}

// spec: EDIT-030
#[test]
fn shift_arrows_extend_a_block_of_cells_across_rows_and_columns_and_shrink_it_again() {
    let mut fx = Fx::block("block-extend");
    fx.edit_cell("b1");
    assert!(fx.selected_cells().is_empty(), "one cell edited: no block");
    fx.press(egui::Key::ArrowRight, SHIFT);
    assert_eq!(fx.selected_cells(), [(1, 1), (1, 2)], "Shift+Right: two cells");
    fx.press(egui::Key::ArrowUp, SHIFT);
    assert_eq!(fx.selected_cells(), [(0, 1), (0, 2), (1, 1), (1, 2)], "then Shift+Up: a 2 by 2 block spanning rows and columns");
    assert_eq!(fx.editor().editing_cell(), Some((1, 1)), "the anchor stays the edited cell");
    // it shrinks back and the cell is edited as before
    fx.press(egui::Key::ArrowLeft, SHIFT);
    assert_eq!(fx.selected_cells(), [(0, 1), (1, 1)], "Shift+Left: a column of two");
    fx.press(egui::Key::ArrowDown, SHIFT);
    assert!(fx.selected_cells().is_empty(), "back to one cell");
    assert_eq!(fx.editor().editing_cell(), Some((1, 1)));
    fx.type_text("z");
    assert_eq!(fx.cells()[1][1], "b1z", "the cell is edited again");
    // the block can grow down over several rows and does not leave the table
    for _ in 0..3 {
        fx.press(egui::Key::ArrowDown, SHIFT);
    }
    assert_eq!(fx.selected_cells(), [(1, 1), (2, 1), (3, 1)], "stops at the last row");
    assert_eq!(fx.cells()[3][1], "b3", "the keys changed nothing");
}

// spec: EDIT-030
#[test]
fn shift_arrows_select_text_in_the_cell_first_and_extend_to_cells_at_its_edge() {
    let mut fx = Fx::block("block-text");
    fx.edit_cell("b1");
    fx.select_in_cell(0, 0);
    fx.press(egui::Key::ArrowRight, SHIFT);
    assert_eq!((fx.selected_in_cell(), fx.selected_cells().len()), ((0, 1), 0), "inside the text Shift+Right selects text");
    fx.press(egui::Key::ArrowRight, SHIFT);
    assert_eq!((fx.selected_in_cell(), fx.selected_cells().len()), ((0, 2), 0), "up to the end of the text");
    fx.press(egui::Key::ArrowRight, SHIFT);
    assert_eq!(fx.selected_cells(), [(1, 1), (1, 2)], "at the end of the text the cells are selected");
    // at the edge of the table nothing more happens
    fx.press(egui::Key::ArrowRight, SHIFT);
    assert_eq!(fx.selected_cells(), [(1, 1), (1, 2)]);
    assert_eq!(fx.text(), BLOCK, "no key changed the note");
}

// spec: EDIT-030, EDIT-027
#[test]
fn a_toolbar_button_formats_every_cell_of_the_block_as_one_undo_step() {
    let mut fx = Fx::block("block-format");
    fx.block_b1_c2();
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.cells()[1], ["a1", "**b1**", "**c1**"]);
    assert_eq!(fx.cells()[2], ["a2", "**b2**", "**c2**"]);
    assert_eq!(fx.cells()[3], ["a3", "b3", "c3"], "cells outside the block are left alone");
    assert_eq!(fx.selected_cells().len(), 4, "the block stays selected");
    // all are bold: the button takes it off again
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.text(), BLOCK);
    fx.click(&tip(Cmd::Italic));
    assert_eq!(fx.cells()[2], ["a2", "*b2*", "*c2*"]);
    // line buttons stay greyed out
    let before = fx.text();
    for label in [tip(Cmd::Bullet), tip(Cmd::Quote), heading_tip()] {
        fx.click(&label);
        assert_eq!(fx.text(), before, "{label} does nothing");
        assert_eq!(fx.selected_cells().len(), 4);
    }
    fx.pick("Insert", &tip(Cmd::Rule));
    fx.click("Insert");
    assert_eq!(fx.text(), before, "a rule does nothing");
    assert_eq!(fx.selected_cells().len(), 4);
    // Esc ends the block, Esc again the editing; one undo takes all of it back
    fx.escape();
    assert!(fx.selected_cells().is_empty());
    fx.escape();
    assert_eq!(fx.editor().editing_cell(), None);
    assert_eq!(fx.undo(), BLOCK, "all the formatting is one undo step");
}

// spec: EDIT-030, EDIT-027
#[test]
fn formatting_a_block_where_some_cells_have_it_adds_it_to_the_others() {
    let mut fx = Fx::new("block-mixed", "| A | B |\n|---|---|\n| **x** | y |\n| z | w |\n");
    fx.app.cfg.live_preview = true;
    fx.hl.frames(&mut fx.app, 4);
    fx.edit_cell("x");
    fx.press(egui::Key::ArrowRight, SHIFT);
    fx.press(egui::Key::ArrowDown, SHIFT);
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.cells()[1], ["**x**", "**y**"], "the bold cell stays bold, the other gets it");
    assert_eq!(fx.cells()[2], ["**z**", "**w**"], "the second row too");
}

// spec: EDIT-030
#[test]
fn delete_and_backspace_clear_every_cell_of_the_block_as_one_undo_step() {
    let mut fx = Fx::block("block-delete");
    fx.block_b1_c2();
    fx.press(egui::Key::Delete, NONE);
    assert_eq!(fx.cells()[1], ["a1", "", ""]);
    assert_eq!(fx.cells()[2], ["a2", "", ""]);
    assert_eq!(fx.cells()[3], ["a3", "b3", "c3"]);
    assert_eq!(fx.selected_cells().len(), 4, "the block stays selected");
    // Backspace on another block, in the same editing: from b1 (edited again after a plain arrow) down to b3
    fx.press(egui::Key::ArrowLeft, NONE);
    assert_eq!(fx.editor().editing_cell(), Some((1, 0)));
    fx.press(egui::Key::ArrowDown, SHIFT);
    fx.press(egui::Key::ArrowDown, SHIFT);
    fx.press(egui::Key::Backspace, NONE);
    assert_eq!([fx.cells()[1][0].as_str(), fx.cells()[2][0].as_str(), fx.cells()[3][0].as_str()], ["", "", ""], "the column a is cleared");
    assert_eq!(fx.cells()[3], ["", "b3", "c3"]);
    fx.escape();
    fx.escape();
    assert_eq!(fx.editor().editing_cell(), None);
    assert_eq!(fx.undo(), BLOCK, "one undo brings back everything");
}

// spec: EDIT-030
#[test]
fn typing_ends_the_block_and_goes_only_into_its_top_left_cell() {
    let mut fx = Fx::block("block-type");
    fx.block_b1_c2();
    fx.type_text("X");
    assert!(fx.selected_cells().is_empty(), "the block is gone");
    assert_eq!(fx.editor().editing_cell(), Some((1, 1)), "the top left cell is edited");
    assert_eq!(fx.cells()[1], ["a1", "b1X", "c1"]);
    assert_eq!(fx.cells()[2], ["a2", "b2", "c2"], "no other cell got the text");
    fx.type_text("Y");
    assert_eq!(fx.cells()[1][1], "b1XY", "and the cell goes on being edited normally");
    // the anchor is not the top left when the block grows up and to the left
    fx.escape();
    fx.select(0, 0);
    fx.edit_cell("b2");
    fx.press(egui::Key::ArrowUp, SHIFT);
    fx.press(egui::Key::ArrowLeft, SHIFT);
    assert_eq!(fx.editor().editing_cell(), Some((2, 1)));
    fx.type_text("Q");
    assert_eq!(fx.editor().editing_cell(), Some((1, 0)), "the top left cell of the block");
    assert_eq!(fx.cells()[1], ["a1Q", "b1XY", "c1"]);
    assert_eq!(fx.cells()[2], ["a2", "b2", "c2"]);
}

// spec: EDIT-030
#[test]
fn a_plain_arrow_key_esc_and_a_click_end_the_block() {
    let mut fx = Fx::block("block-collapse");
    fx.block_b1_c2();
    fx.press(egui::Key::ArrowRight, NONE);
    assert!(fx.selected_cells().is_empty());
    assert_eq!(fx.editor().editing_cell(), Some((1, 2)), "Right: one cell on from the edited cell, as with one cell");
    fx.press(egui::Key::ArrowLeft, NONE);
    fx.press(egui::Key::ArrowDown, SHIFT);
    assert_eq!(fx.selected_cells().len(), 2);
    fx.press(egui::Key::ArrowDown, NONE);
    assert!(fx.selected_cells().is_empty());
    assert_eq!(fx.editor().editing_cell(), Some((2, 1)), "Down: the cell below the edited one");
    // Esc: the block ends, the cell stays edited; Esc again ends the editing
    fx.press(egui::Key::ArrowUp, SHIFT);
    assert_eq!(fx.selected_cells().len(), 2);
    fx.escape();
    assert!(fx.selected_cells().is_empty());
    assert_eq!(fx.editor().editing_cell(), Some((2, 1)), "Esc keeps the anchor cell edited");
    fx.escape();
    assert_eq!(fx.editor().editing_cell(), None);
    // a click on a cell edits that cell
    fx.block_b1_c2();
    let (_, at) = fx.hl.text.iter().find(|(t, _)| t == "a2").cloned().unwrap();
    fx.hl.click(&mut fx.app, at + egui::Vec2::new(4.0, 6.0), PointerButton::Primary);
    assert_eq!((fx.selected_cells().len(), fx.editor().editing_cell()), (0, Some((2, 0))));
    // a click elsewhere ends the editing
    fx.block_b1_c2();
    let (_, before) = fx.hl.text.iter().find(|(t, _)| t.starts_with("before")).cloned().unwrap();
    fx.hl.click(&mut fx.app, before + egui::Vec2::new(4.0, 6.0), PointerButton::Primary);
    fx.hl.frames(&mut fx.app, 3);
    assert_eq!((fx.selected_cells().len(), fx.editor().editing_cell()), (0, None));
    assert_eq!(fx.text(), BLOCK);
}

// The Alt keys of the buttons of a note (KEY-014 … KEY-016, EDIT-042)

use eframe::egui::{Key, Modifiers, Pos2};

impl Fx {
    /// Press Alt and this key (with the character a system types for it) and let the window settle.
    fn alt_key(&mut self, key: Key, typed: &str) {
        self.chord(Modifiers::ALT, key, typed);
    }

    /// Alt and Shift and this key (typing its capital).
    fn alt_shift_key(&mut self, key: Key, typed: &str) {
        self.chord(Modifiers::ALT | Modifiers::SHIFT, key, typed);
    }

    fn chord(&mut self, modifiers: Modifiers, key: Key, typed: &str) {
        let events = vec![Event::ModifiersChanged(modifiers), Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }, Event::Text(typed.to_string())];
        self.hl.frame(&mut self.app, events);
        self.hl.frame(&mut self.app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
        self.hl.frames(&mut self.app, 3);
    }

    /// The badges one frame draws with these modifiers held: the text and the place of each. A badge is told by its size
    /// and its strong colour: the status bar has text of the same size (`theme::mark_font`), in another colour.
    fn badges(&mut self, mods: Modifiers) -> Vec<(String, Pos2)> {
        fn walk(s: &egui::Shape, out: &mut Vec<(String, Pos2)>) {
            match s {
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                egui::Shape::Text(t) if t.galley.job.sections.first().is_some_and(|sec| sec.format.font_id.size == crate::key_badges::FONT_SIZE && sec.format.color == crate::theme::palette().text_strong) => {
                    out.push((t.galley.text().to_string(), t.pos))
                }
                _ => {}
            }
        }
        self.hl.frame(&mut self.app, vec![Event::ModifiersChanged(mods)]);
        let out = self.hl.frame(&mut self.app, vec![]);
        let mut got = vec![];
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut got));
        self.hl.frame(&mut self.app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
        got
    }

    fn reading(&self) -> bool {
        self.app.tabbar.tabs[self.app.tabbar.active].reading
    }
}

const CTRL_ALT: Modifiers = Modifiers { alt: true, ctrl: true, shift: false, mac_cmd: false, command: true };

// spec: KEY-015, KEY-014
#[test]
fn alt_b_bolds_the_selection_with_the_keyboard_in_the_text_and_types_nothing() {
    let mut fx = Fx::new("alt-b", "one two three\n");
    fx.select(4, 7);
    fx.alt_key(Key::B, "b");
    assert_eq!(fx.text(), "one **two** three\n", "what a click on Bold does, and no b typed");
    assert_eq!(fx.selected(), "two");
    assert!(fx.has_focus());
    // a line button
    fx.alt_key(Key::U, "u");
    assert_eq!(fx.text(), "- one **two** three\n");
    // a rebound key works, and the old one is free (the character it types goes into the text)
    fx.app.keymap.set(crate::keys::Action::NoteBold, crate::keys::Binding::parse("Alt+Z").unwrap()).unwrap();
    fx.select(8, 11);
    fx.alt_key(Key::Z, "z");
    assert_eq!(fx.text(), "- one **two** three\n".replacen("**two**", "two", 1), "Alt+Z takes the markers off again");
}

// spec: EDIT-119
#[test]
fn the_style_key_and_the_button_leave_the_span_again_and_take_an_empty_pair_off() {
    let mut fx = Fx::new("toggle", "\n");
    // typing, Alt+B, bold text, Alt+B, normal text
    fx.select(0, 0);
    fx.hl.frame(&mut fx.app, vec![Event::Text("a ".into())]);
    fx.alt_key(Key::B, "b");
    fx.hl.frame(&mut fx.app, vec![Event::Text("bold".into())]);
    fx.hl.frames(&mut fx.app, 2);
    fx.alt_key(Key::B, "b");
    fx.hl.frame(&mut fx.app, vec![Event::Text(" c".into())]);
    fx.hl.frames(&mut fx.app, 2);
    assert_eq!(fx.text(), "a **bold** c\n");
    // nested: Alt+I inside bold, Alt+I leaves italic, Alt+B leaves bold
    fx.alt_key(Key::B, "b");
    fx.hl.frame(&mut fx.app, vec![Event::Text("x".into())]);
    fx.alt_key(Key::I, "i");
    fx.hl.frame(&mut fx.app, vec![Event::Text("y".into())]);
    fx.alt_key(Key::I, "i");
    fx.alt_key(Key::B, "b");
    fx.hl.frame(&mut fx.app, vec![Event::Text("z".into())]);
    fx.hl.frames(&mut fx.app, 2);
    assert_eq!(fx.text(), "a **bold** c**x*y***z\n");
}

// spec: EDIT-119
#[test]
fn the_toolbar_button_behaves_like_the_key_and_an_empty_pair_goes_with_the_second_press() {
    let mut fx = Fx::new("toggle-button", "ab\n");
    fx.select(2, 2);
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.text(), "ab****\n");
    fx.click(&tip(Cmd::Bold));
    assert_eq!(fx.text(), "ab\n", "the empty pair is taken off");
    fx.click(&tip(Cmd::Bold));
    fx.hl.frame(&mut fx.app, vec![Event::Text("x".into())]);
    fx.hl.frames(&mut fx.app, 2);
    fx.click(&tip(Cmd::Bold));
    fx.hl.frame(&mut fx.app, vec![Event::Text("y".into())]);
    fx.hl.frames(&mut fx.app, 2);
    assert_eq!(fx.text(), "ab**x**y\n", "the second click leaves the bold text");
}

// spec: KEY-015, KEY-016
#[test]
fn on_macos_the_alt_keys_do_nothing_and_show_no_badge_until_one_is_bound() {
    use crate::keys::{Action, Binding, Keymap};
    let mut fx = Fx::new("alt-mac", "one two three\n");
    fx.app.keymap = Keymap::from_overrides_for(&fx.app.cfg.keybindings, true);
    fx.select(4, 7);
    assert!(fx.badges(Modifiers::ALT).is_empty(), "no key, no badge");
    fx.alt_key(Key::B, "b");
    assert_eq!(fx.text(), "one b three\n", "Alt+B is no bold key: the b it types replaces the selection");
    fx.alt_key(Key::V, "v");
    assert!(!fx.reading(), "Alt+V does not switch the view");
    // bound by hand, the key works and its badge shows
    fx.app.keymap.set(Action::NoteBold, Binding::parse("Alt+B").unwrap()).unwrap();
    let text = fx.text();
    let start = text.find("one").unwrap_or(0);
    fx.select(start, start + 3);
    fx.alt_key(Key::B, "b");
    assert!(fx.text().contains("**"), "Alt+B bolds now: {:?}", fx.text());
    let badges = fx.badges(Modifiers::ALT);
    assert!(badges.iter().any(|(t, _)| t == "B"), "the badge of Bold shows: {badges:?}");
    assert!(!badges.iter().any(|(t, _)| t == "I"), "no other toolbar letter: {badges:?}");
}

// spec: KEY-015
#[test]
fn alt_v_and_alt_p_change_the_view_and_the_toolbar_keys_do_nothing_in_the_reading_view() {
    let mut fx = Fx::new("alt-v", "one two three\n");
    fx.select(4, 7);
    fx.alt_key(Key::V, "v");
    assert!(fx.reading(), "Alt+V: the reading view");
    assert_eq!(fx.text(), "one two three\n");
    // the toolbar and the preview button are not there: their keys do nothing
    let preview = fx.app.cfg.live_preview;
    for (key, typed) in [(Key::B, "b"), (Key::P, "p"), (Key::E, "e"), (Key::Y, "y")] {
        fx.alt_key(key, typed);
    }
    assert_eq!(fx.text(), "one two three\n");
    assert_eq!(fx.app.cfg.live_preview, preview, "Alt+P does nothing in the reading view");
    assert!(!egui::Popup::is_any_open(fx.hl.ctx()), "no menu opened");
    fx.alt_key(Key::V, "v");
    assert!(!fx.reading(), "Alt+V again: back to editing");
    assert!(fx.has_focus() && fx.selected() == "two", "EDIT-042: the keyboard is back, the selection is where it was");
    // Alt+P switches the preview
    fx.alt_key(Key::P, "p");
    assert_eq!(fx.app.cfg.live_preview, !preview);
    assert_eq!(fx.text(), "one two three\n", "no p typed");
}

// spec: KEY-015
#[test]
fn the_keys_of_the_menu_buttons_open_their_popups_and_new_tab_and_the_menu_key_work() {
    let mut fx = Fx::new("alt-menus", "one two three\n");
    fx.select(4, 7);
    fx.alt_key(Key::E, "e");
    assert!(fx.has("Heading 2"), "Alt+E opens the heading menu");
    fx.click("Heading 2");
    assert_eq!(fx.text(), "## one two three\n");
    fx.alt_shift_key(Key::Y, "Y");
    assert!(fx.has("No highlight"), "Alt+Shift+Y opens the highlight palette");
    fx.alt_shift_key(Key::F, "F");
    assert!(fx.has("Default colour") && !fx.has("No highlight"), "Alt+Shift+F opens the font palette instead");
    egui::Popup::close_all(fx.hl.ctx());
    fx.hl.frames(&mut fx.app, 2);
    fx.alt_key(Key::D, "d");
    assert!(fx.has("Export to PDF…"), "Alt+D opens the ⋯ menu");
    assert_eq!(fx.text(), "## one two three\n", "nothing was typed");
    egui::Popup::close_all(fx.hl.ctx());
    fx.hl.frames(&mut fx.app, 2);
    let tabs = fx.app.tabbar.tabs.len();
    fx.alt_key(Key::N, "n");
    assert_eq!(fx.app.tabbar.tabs.len(), tabs + 1, "Alt+N: a new tab");
}

// spec: DOCX-001
#[test]
fn the_menu_of_a_note_has_export_to_word_below_export_to_pdf_and_it_opens_the_dialog() {
    let mut fx = Fx::new("docx-menu", "one two three\n");
    fx.alt_key(Key::D, "d");
    let (pdf, word) = (fx.hl.find_label(&mut fx.app, "Export to PDF…"), fx.hl.find_label(&mut fx.app, "Export to Word…"));
    assert!(word.min.y > pdf.min.y, "below Export to PDF…");
    fx.click("Export to Word…");
    fx.app.process_actions();
    let Some(crate::app::Modal::ExportDocx(d)) = &fx.app.modal else { panic!("the Word dialog opens for the open note") };
    assert_eq!(d.rel, Path::new(NOTE));
    assert_eq!(fx.text(), "one two three\n", "nothing was typed");
}

// spec: KEY-015
#[test]
fn alt_1_does_what_a_click_on_the_first_ribbon_item_does_and_alt_comma_toggles_the_sidebar() {
    let mut fx = Fx::new("alt-ribbon", "one two three\n");
    assert_eq!(fx.app.side.layout.ribbon[0], crate::sidebar::Item::Files);
    fx.app.side.left = crate::app::LeftPanel::Tags;
    fx.app.cfg.show_left = false;
    fx.select(4, 7);
    fx.alt_key(Key::Num1, "1");
    assert!(fx.app.side.left == crate::app::LeftPanel::Files && fx.app.cfg.show_left, "the first item: Files");
    assert_eq!(fx.text(), "one two three\n", "no 1 typed");
    assert!(fx.has_focus() && fx.selected() == "two", "EDIT-042");
    fx.alt_key(Key::Comma, ",");
    assert!(!fx.app.cfg.show_left, "Alt+, hides the left sidebar");
    fx.alt_key(Key::Comma, ",");
    assert!(fx.app.cfg.show_left);
    let right = fx.app.cfg.show_right;
    fx.alt_key(Key::Period, ".");
    assert_eq!(fx.app.cfg.show_right, !right, "Alt+. toggles the right sidebar");
    assert!(fx.has_focus() && fx.selected() == "two");
    assert_eq!(fx.text(), "one two three\n");
    // the second item is Search, which takes the keyboard (it is not a change of the view only)
    fx.alt_key(Key::Num2, "2");
    assert!(fx.app.side.left == crate::app::LeftPanel::Search);
}

// spec: KEY-015, EDIT-030
#[test]
fn in_a_cell_the_keys_of_the_greyed_out_buttons_do_nothing_and_the_inline_ones_work() {
    let mut fx = Fx::table("alt-cell");
    fx.edit_cell("one two");
    fx.select_in_cell(0, 3);
    for (key, typed) in [(Key::K, "k"), (Key::O, "o"), (Key::T, "t"), (Key::Q, "q"), (Key::R, "r"), (Key::A, "a"), (Key::M, "m"), (Key::E, "e"), (Key::U, "u")] {
        fx.alt_key(key, typed);
        assert_eq!(fx.text(), CELLS, "Alt+{key:?} does nothing in a cell");
        assert_eq!(fx.editor().editing_cell(), Some((1, 0)));
    }
    assert!(!egui::Popup::is_any_open(fx.hl.ctx()), "the heading menu is greyed out too");
    assert!(!fx.editor().picker_visible());
    fx.alt_key(Key::I, "i");
    assert!(fx.text().contains("| *one* two |"), "{}", fx.text());
}

// spec: KEY-016
#[test]
fn holding_alt_shows_the_key_of_each_button_at_its_corner_and_a_rebound_key_moves_the_badge() {
    let mut fx = Fx::new("badges", "one two three\n");
    assert!(fx.badges(Modifiers::NONE).is_empty(), "no badge without Alt");
    assert!(fx.badges(CTRL_ALT).is_empty(), "none with Ctrl+Alt (AltGr)");
    let shown = fx.badges(Modifiers::ALT);
    let texts: Vec<&str> = shown.iter().map(|(t, _)| t.as_str()).collect();
    // (what is in a menu has no badge: its key is written in the menu)
    for want in ["B", "I", "S", "Y", "F", "E", "U", "O", "T", "Q", "V", "P", "D", "N", "1", "2", ",", "."] {
        assert!(texts.contains(&want), "no badge {want}: {texts:?}");
    }
    // the badge of Bold sits at the corner of its button
    let bold = fx.hl.find_label(&mut fx.app, &tip(Cmd::Bold));
    let at = shown.iter().find(|(t, _)| t == "B").unwrap().1;
    assert!(bold.expand(8.0).contains(at), "{at:?} is not at the Bold button {bold:?}");
    // the ribbon: one per item, the tenth shows 0
    let items = fx.app.side.layout.ribbon.len();
    assert!(items >= 5);
    assert_eq!(texts.iter().filter(|t| t.len() == 1 && t.chars().all(|c| c.is_ascii_digit())).count(), items.min(10));
    // a rebound key: the new text, at the same button
    fx.app.keymap.set(crate::keys::Action::NoteBold, crate::keys::Binding::parse("Alt+Z").unwrap()).unwrap();
    let shown = fx.badges(Modifiers::ALT);
    assert!(!shown.iter().any(|(t, _)| t == "B"));
    let moved = shown.iter().find(|(t, _)| t == "Z").unwrap().1;
    assert!(bold.expand(8.0).contains(moved), "the badge Z is at the Bold button too");
    // an action without an Alt key has no badge
    fx.app.keymap.clear(crate::keys::Action::NoteItalic);
    assert!(!fx.badges(Modifiers::ALT).iter().any(|(t, _)| t == "I"));
    // the reading view has no toolbar and no preview button; the view button is still there
    fx.alt_key(Key::V, "v");
    let texts: Vec<String> = fx.badges(Modifiers::ALT).into_iter().map(|(t, _)| t).collect();
    assert!(!texts.contains(&"Z".to_string()) && !texts.contains(&"P".to_string()), "{texts:?}");
    assert!(texts.contains(&"V".to_string()) && texts.contains(&"N".to_string()) && texts.contains(&"1".to_string()));
}

// spec: KEY-016, EDIT-030
#[test]
fn a_greyed_out_button_of_a_cell_has_no_badge() {
    let mut fx = Fx::table("badges-cell");
    fx.edit_cell("one two");
    let texts: Vec<String> = fx.badges(Modifiers::ALT).into_iter().map(|(t, _)| t).collect();
    assert!(texts.contains(&"B".to_string()) && texts.contains(&"Y".to_string()), "{texts:?}");
    for greyed in ["K", "O", "E", "T", "Q", "R", "A", "M", "U"] {
        assert!(!texts.contains(&greyed.to_string()), "{greyed} is greyed out: {texts:?}");
    }
}

// spec: EDIT-042
#[test]
fn after_a_view_button_or_a_toolbar_button_the_editor_has_the_keyboard_and_the_selection_is_unchanged() {
    let mut fx = Fx::new("focus-back", "one two three\n");
    // a click on the preview button, the edit / reading button, the sidebar toggle, a ribbon item
    for tip in ["Markdown preview", "Raw markdown", "Toggle left sidebar", "Toggle left sidebar", "Files"] {
        fx.select(4, 7);
        fx.click(tip);
        assert!(fx.has_focus(), "after a click on {tip} the editor has the keyboard");
        assert_eq!(fx.selected(), "two", "…and the selection is unchanged after {tip}");
    }
    // the reading view has no editor; the button back to editing gives it the keyboard
    fx.select(4, 7);
    fx.click("Reading view (Ctrl+E)");
    assert!(fx.reading());
    fx.click("Edit (Ctrl+E)");
    assert!(!fx.reading(), "editing again");
    assert!(fx.has_focus(), "the editor has the keyboard");
    assert_eq!(fx.selected(), "two");
    // the same through the keys
    fx.select(4, 7);
    for (key, typed) in [(Key::P, "p"), (Key::Comma, ","), (Key::Comma, ","), (Key::Num1, "1")] {
        fx.alt_key(key, typed);
        assert!(fx.has_focus(), "after Alt+{key:?} the editor has the keyboard");
        assert_eq!(fx.selected(), "two", "after Alt+{key:?}");
    }
    // the reading view and back
    fx.alt_key(Key::V, "v");
    fx.alt_key(Key::V, "v");
    assert!(fx.has_focus() && fx.selected() == "two", "after Alt+V twice");
    assert_eq!(fx.text(), "one two three\n");
    // a toolbar button, by click and by key
    fx.click(&tip(Cmd::Bold));
    assert!(fx.has_focus() && fx.selected() == "two");
    fx.alt_key(Key::I, "i");
    assert!(fx.has_focus() && fx.selected() == "two");
}

// spec: KEY-015, EDIT-054, EDIT-042, EDIT-030
#[test]
fn alt_y_and_alt_f_apply_the_current_colour_and_alt_shift_y_and_alt_shift_f_open_the_palettes() {
    let mut fx = Fx::new("alt-colour", "one two three\n");
    fx.select(4, 7);
    fx.alt_key(Key::Y, "y");
    assert_eq!(fx.text(), "one <mark style=\"background: #FFFF00;\">two</mark> three\n", "what a click on the main part does, and no y typed");
    assert!(!fx.has("No highlight"), "no palette opened");
    assert!(fx.has_focus(), "EDIT-042: the keyboard is back in the text");
    let rel = PathBuf::from(NOTE);
    let mut text = fx.text();
    assert!(fx.app.undo.of(&rel).undo(&mut text).is_some());
    assert_eq!(text, "one two three\n", "one undo step");
    // a colour picked from the palette is the current colour for the key too
    fx.select(4, 7);
    fx.alt_shift_key(Key::Y, "Y");
    assert!(fx.has("No highlight"), "Alt+Shift+Y opens the palette");
    assert_eq!(fx.text(), "one <mark style=\"background: #FFFF00;\">two</mark> three\n", "and applies nothing");
    fx.click("Highlight colour #39FF14");
    fx.select(0, 3);
    fx.alt_key(Key::Y, "y");
    assert!(fx.text().starts_with("<mark style=\"background: #39FF14;\">one</mark>"), "{}", fx.text());
    // the font colour
    fx.select(4, 7);
    fx.alt_key(Key::F, "f");
    assert!(fx.text().contains("<span style=\"color: #E53E3E;\">"), "{}", fx.text());
    assert!(!fx.has("Default colour"), "Alt+F opened no palette");
    fx.alt_shift_key(Key::F, "F");
    assert!(fx.has("Default colour") && !fx.has("No highlight"), "Alt+Shift+F opens the font palette");
    // the key of a button that is not there does nothing
    egui::Popup::close_all(fx.hl.ctx());
    fx.hl.frames(&mut fx.app, 2);
    fx.app.cfg.format_toolbar = false;
    fx.hl.frames(&mut fx.app, 2);
    let before = fx.text();
    fx.alt_key(Key::Y, "y");
    fx.alt_shift_key(Key::Y, "Y");
    assert_eq!(fx.text(), before);
    assert!(!egui::Popup::is_any_open(fx.hl.ctx()));
}

// spec: KEY-015, EDIT-054, EDIT-030
#[test]
fn in_a_cell_alt_f_colours_the_cell_text_and_the_palette_key_opens_the_palette() {
    let mut fx = Fx::table("alt-colour-cell");
    fx.edit_cell("one two");
    fx.select_in_cell(4, 7);
    fx.alt_key(Key::F, "f");
    assert_eq!(fx.text(), "before\n\n| A | B |\n|---|---|\n| one <span style=\"color: #E53E3E;\">two</span> | x |\n");
    assert_eq!(fx.editor().editing_cell(), Some((1, 0)), "the cell is still edited");
    fx.alt_shift_key(Key::Y, "Y");
    assert!(fx.has("No highlight"), "the palette opens in a cell too");
    fx.digit(Key::Num2, "2");
    let second = crate::colour_tags::hex(fx.app.cfg.highlight_colours[1]);
    assert!(fx.text().contains(&format!("<mark style=\"background: {second};\">")), "a digit picks in a cell too: {}", fx.text());
    assert!(fx.text().contains("two"), "{}", fx.text());
    assert_eq!(fx.editor().editing_cell(), Some((1, 0)));
}

impl Fx {
    /// A digit key pressed without a modifier, with the character it types.
    fn digit(&mut self, key: Key, typed: &str) {
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }, Event::Text(typed.to_string())]);
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: EDIT-113, EDIT-054, EDIT-042
#[test]
fn in_an_open_palette_the_digit_keys_pick_a_swatch_or_none_and_type_nothing() {
    let mut fx = Fx::new("digits", "one two three\n");
    let presets = fx.app.cfg.highlight_colours.clone();
    assert!(presets.len() >= 3);
    fx.select(4, 7);
    // opened by the key: 2 is the second swatch
    fx.alt_shift_key(Key::Y, "Y");
    let digits: Vec<String> = fx.hl.text.iter().map(|(t, _)| t.clone()).filter(|t| t.len() == 1 && t.chars().all(|c| c.is_ascii_digit())).collect();
    for n in 1..=presets.len() {
        assert!(digits.contains(&n.to_string()), "swatch {n} shows its digit: {digits:?}");
    }
    let second = crate::colour_tags::hex(presets[1]);
    fx.digit(Key::Num2, "2");
    assert_eq!(fx.text(), format!("one <mark style=\"background: {second};\">two</mark> three\n"), "the second preset, and no 2 typed");
    assert!(!fx.has("No highlight"), "the palette is closed");
    assert!(fx.has(&colour_tip(false, &second)), "the swatch is the current colour now");
    assert!(fx.has_focus(), "EDIT-042");
    let rel = PathBuf::from(NOTE);
    let mut text = fx.text();
    assert!(fx.app.undo.of(&rel).undo(&mut text).is_some());
    assert_eq!(text, "one two three\n", "one undo step");
    // 0 takes the colour off and leaves the current colour
    fx.select(4, 7);
    fx.alt_shift_key(Key::Y, "Y");
    fx.digit(Key::Num3, "3");
    fx.alt_shift_key(Key::Y, "Y");
    fx.digit(Key::Num0, "0");
    assert_eq!(fx.text(), "one two three\n", "no highlight");
    assert!(fx.has(&colour_tip(false, &crate::colour_tags::hex(presets[2]))), "0 leaves the current colour as it was");
    // opened by a click, the font palette: 1 is its first swatch
    fx.click("Font colours…");
    let first = crate::colour_tags::hex(fx.app.cfg.font_colours[0]);
    fx.digit(Key::Num1, "1");
    assert!(fx.text().contains(&format!("<span style=\"color: {first};\">two</span>")), "{}", fx.text());
    assert!(!fx.has("Default colour"));
    // a digit no swatch has is taken and does nothing, the palette stays
    let before = fx.text();
    fx.click("Font colours…");
    fx.digit(Key::Num8, "8");
    assert_eq!(fx.text(), before, "no 8 typed");
    assert!(fx.has("Default colour"), "still open");
    egui::Popup::close_all(fx.hl.ctx());
    fx.hl.frames(&mut fx.app, 2);
    // with no palette open a digit is typed as ever
    fx.select(0, 0);
    fx.digit(Key::Num5, "5");
    assert!(fx.text().starts_with('5'), "{}", fx.text());
}

// spec: EDIT-113, EDIT-027
#[test]
fn a_digit_picked_in_the_palette_is_no_count_of_vim_lite() {
    let mut fx = Fx::new("digits-vim", "one two three\n");
    fx.app.cfg.vim_mode = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.select(4, 4);
    fx.hl.frame(&mut fx.app, vec![Event::Text("0".into())]);
    fx.hl.frames(&mut fx.app, 2);
    fx.alt_shift_key(Key::Y, "Y");
    assert!(fx.has("No highlight"));
    fx.digit(Key::Num1, "1");
    assert!(!fx.has("No highlight"), "closed by the pick");
    let n = fx.text().len();
    fx.hl.frame(&mut fx.app, vec![Event::Text("x".into())]);
    fx.hl.frames(&mut fx.app, 2);
    assert_eq!(fx.text().len(), n - 1, "x deletes one character: the 1 was no count");
}

// spec: EDIT-113
#[test]
fn a_digit_in_the_custom_colour_fields_is_left_to_them() {
    let mut fx = Fx::new("digits-field", "one two three\n");
    fx.select(4, 7);
    fx.click("Highlight colours…");
    fx.click("Custom colour…");
    assert!(fx.has("Apply"));
    // a click on the red field of the picker starts editing it: it has the keyboard
    let (_, at) = fx.hl.text.iter().find(|(t, _)| t.starts_with("R ")).cloned().expect("the picker shows the red field");
    fx.hl.click(&mut fx.app, at + egui::vec2(6.0, 6.0), PointerButton::Primary);
    assert!(fx.hl.ctx().text_edit_focused(), "the field is being edited");
    fx.digit(Key::Num2, "2");
    assert_eq!(fx.text(), "one two three\n", "nothing was picked");
    assert!(fx.has("Apply"), "the palette is still open");
    assert!(fx.hl.ctx().text_edit_focused(), "the field kept the keyboard and got the digit");
}

// spec: KEY-016, EDIT-054
#[test]
fn the_colour_buttons_show_the_apply_key_at_the_main_part_and_the_shift_key_at_the_caret() {
    let mut fx = Fx::new("badges-colour", "one two three\n");
    for mods in [Modifiers::ALT, Modifiers::ALT | Modifiers::SHIFT] {
        let shown = fx.badges(mods);
        let at = |t: &str| shown.iter().find(|(s, _)| s == t).unwrap_or_else(|| panic!("no badge {t}: {shown:?}")).1;
        let main = fx.hl.find_label(&mut fx.app, &colour_tip(false, "#FFFF00"));
        let caret = fx.hl.find_label(&mut fx.app, "Highlight colours…");
        assert!(main.expand2(egui::vec2(4.0, 8.0)).contains(at("Y")) && at("Y").x < caret.left() + 2.0, "Y at the main part: {:?} {main:?}", at("Y"));
        assert!(caret.expand(8.0).contains(at("\u{21e7}Y")) && at("\u{21e7}Y").x > at("Y").x, "⇧Y at the caret: {:?} {caret:?}", at("\u{21e7}Y"));
        let font_main = fx.hl.find_label(&mut fx.app, &colour_tip(true, "#E53E3E"));
        assert!(font_main.expand2(egui::vec2(4.0, 8.0)).contains(at("F")));
        at("\u{21e7}F");
        // the other badges stay what they were: the letter only
        assert!(shown.iter().any(|(t, _)| t == "B") && !shown.iter().any(|(t, _)| t == "\u{21e7}B"));
    }
    // the sign of Shift is in a font the badge uses
    let ctx = fx.hl.ctx().clone();
    assert!(ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::monospace(crate::key_badges::FONT_SIZE), crate::keys::SHIFT_MARK)));
    // a rebound key follows, and one without Alt has none
    fx.app.keymap.set(crate::keys::Action::NoteHighlightPalette, crate::keys::Binding::parse("Alt+Shift+Z").unwrap()).unwrap();
    let texts: Vec<String> = fx.badges(Modifiers::ALT).into_iter().map(|(t, _)| t).collect();
    assert!(texts.contains(&"\u{21e7}Z".to_string()) && !texts.contains(&"\u{21e7}Y".to_string()), "{texts:?}");
    fx.app.keymap.clear(crate::keys::Action::NoteHighlightPalette);
    assert!(!fx.badges(Modifiers::ALT).iter().any(|(t, _)| t.starts_with('\u{21e7}') && t.ends_with('Z')));
}

// ---------------------------------------------------------------- the thesis bar (EDIT-130 to EDIT-132, EDIT-150)

const FORMULA: &str = "Formula builder: write or change a formula";
const CITE: &str = "Insert citation: pick a key of the bibliography ([@key])";
const REFERENCE: &str = "Insert reference: pick a figure, table, equation or section (@fig:x)";
const LABEL: &str = "Label: give the figure, table, equation or heading under the cursor an id ({#fig:id})";
const INSERT_MENU: &str = "Insert a marker or a block of the thesis";
const PART_MENU: &str = "Part of the thesis: abstract, declaration, preface, appendix, chapter";
const CAPTIONS_MENU: &str = "Where the captions stand: above, below or the default";
const BIB: &str = "@book{knuth1984, author = {Donald E. Knuth}, title = {Literate Programming}, year = {1984}}\n@article{lamport1994, author = {Leslie Lamport}, title = {LaTeX}, year = {1994}}\n";

impl Fx {
    fn set_text(&mut self, text: &str) {
        self.app.notes.get_mut(Path::new(NOTE)).unwrap().text = (text.to_string()).into();
        self.hl.frames(&mut self.app, 3);
    }

    /// Read the `.bib` files the open note asks for.
    fn read_bibliography(&mut self) {
        let ctx = self.hl.ctx().clone();
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            self.app.bib_tick(&ctx);
            if !self.app.bib.running() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.hl.frames(&mut self.app, 3);
    }

    /// The cursor in front of the first `marker` of the text.
    fn put_cursor_before(&mut self, marker: &str) {
        let at = self.text().find(marker).expect("marker in the text");
        let n = self.text()[..at].chars().count();
        self.select(n, n);
    }

    fn modal_is(&self, f: impl Fn(&crate::app::Modal) -> bool) -> bool {
        self.app.modal.as_ref().is_some_and(f)
    }

    /// The text one undo step back.
    fn one_undo(&mut self) -> String {
        let mut text = self.text();
        assert!(self.app.undo.of(&PathBuf::from(NOTE)).undo(&mut text).is_some());
        text
    }

    /// Put TeX into the field of the open formula builder.
    fn type_tex(&mut self, tex: &str) {
        match &mut self.app.modal {
            Some(crate::app::Modal::Formula(f)) => f.tex = tex.into(),
            _ => panic!("the formula builder is not open"),
        }
        self.hl.frames(&mut self.app, 2);
    }
}

// spec: EDIT-130, EDIT-150, CFG-078
#[test]
fn edit_130_the_thesis_bar_is_off_by_default_each_of_the_ways_shows_it_and_no_formatting_button_moved() {
    let mut fx = Fx::new("thesis-bar-shown", "one two three\n");
    assert!(!fx.has(FORMULA) && !fx.has(CITE), "off by default: not drawn");
    let moved = |fx: &mut Fx| [tip(Cmd::Bold), tip(Cmd::Quote), heading_tip(), "Insert".to_string()].map(|t| fx.hl.find_label(&mut fx.app, &t));
    let before = moved(&mut fx);
    // (a) the setting
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    assert!(fx.has(FORMULA) && fx.has(CITE) && fx.has(REFERENCE) && fx.has(LABEL), "the setting shows it");
    assert_eq!(moved(&mut fx), before, "the buttons of the formatting toolbar stayed where they were");
    let bold = fx.hl.find_label(&mut fx.app, &tip(Cmd::Bold));
    let cite = fx.hl.find_label(&mut fx.app, CITE);
    assert!(cite.top() > bold.bottom() - 1.0, "the bar is a second row under the toolbar: {cite:?} {bold:?}");
    // the Show formatting toolbar setting off hides it too
    fx.app.cfg.format_toolbar = false;
    fx.hl.frames(&mut fx.app, 3);
    assert!(!fx.has(FORMULA), "no formatting toolbar, no thesis bar");
    fx.app.cfg.format_toolbar = true;
    fx.app.cfg.thesis_toolbar = false;
    fx.hl.frames(&mut fx.app, 3);
    assert!(!fx.has(FORMULA));
    // (b) the properties of the note
    for property in ["bibliography", "thesis-part", "float-numbering", "latex-template"] {
        fx.set_text(&format!("---\n{property}: x\n---\none two\n"));
        assert!(fx.has(FORMULA), "{property}: shows the bar");
    }
    fx.set_text("---\ntitle: x\n---\none two\n");
    assert!(!fx.has(FORMULA), "another property does not");
    // not in the reading view
    fx.app.cfg.thesis_toolbar = true;
    fx.app.tabbar.tabs[fx.app.tabbar.active].reading = true;
    fx.hl.frames(&mut fx.app, 3);
    assert!(!fx.has(FORMULA), "not in the reading view");
    fx.app.tabbar.tabs[fx.app.tabbar.active].reading = false;
    fx.app.cfg.thesis_toolbar = false;
    // (c) this tab: the entry of the ⋯ menu, and the action
    fx.hl.frames(&mut fx.app, 3);
    assert!(!fx.has(FORMULA));
    fx.click("⋯");
    fx.click("Thesis tools");
    fx.hl.frame(&mut fx.app, vec![ESC]);
    fx.hl.frames(&mut fx.app, 3);
    assert!(fx.has(FORMULA), "the ⋯ menu switched it on for the tab");
    assert!(fx.app.tabbar.tabs[fx.app.tabbar.active].thesis_bar);
    fx.app.keymap.set(crate::keys::Action::NoteThesisBar, crate::keys::Binding::parse("Alt+Z").unwrap()).unwrap();
    fx.alt_key(Key::Z, "z");
    assert!(!fx.has(FORMULA), "the action note.thesis_bar toggles it again");
    fx.alt_key(Key::Z, "z");
    assert!(fx.has(FORMULA));
}

// spec: EDIT-130, EDIT-131, EDIT-150, KEY-015
#[test]
fn edit_130_the_thesis_actions_are_definable_and_all_but_the_toggle_have_a_default_key() {
    let linux = crate::keys::Keymap::for_os(false);
    for id in ["note.cite", "note.reference", "note.label", "note.thesis_insert", "note.thesis_part", "note.thesis_captions", "note.formula", "note.thesis_bar"] {
        let def = crate::keys::defs().find(|d| d.id == id).unwrap_or_else(|| panic!("{id} is a definable action"));
        assert_eq!(def.scope, crate::keys::Scope::NoteView, "{id}");
        assert_eq!(linux.bindings(def.action).is_empty(), id == "note.thesis_bar", "{id}");
        assert!(def.action.is_thesis_button());
    }
    assert!(!crate::keys::Action::NoteBold.is_thesis_button());
}

// spec: KEY-090, EDIT-492
#[test]
fn edit_492_an_arrow_takes_over_an_open_menu_of_the_thesis_bar() {
    let note = "---\nlatex-template: book\n---\ntwo\n";
    for menu in [INSERT_MENU, CAPTIONS_MENU] {
        let mut fx = Fx::new("edit-492-thesis-over", note);
        fx.click(menu);
        assert!(!fx.editor().insert_keys_open());
        fx.press(egui::Key::ArrowDown, NONE);
        assert!(fx.editor().insert_keys_open(), "{menu}");
    }
}

// spec: EDIT-131
#[test]
fn edit_131_insert_citation_picks_a_key_of_the_bibliography_and_writes_it_at_the_cursor_as_one_undo_step() {
    let note = "---\nbibliography: refs.bib\n---\nAs shown by  today.\n";
    let mut fx = Fx::with_files("thesis-cite", note, &[("refs.bib", BIB)]);
    fx.read_bibliography();
    fx.put_cursor_before(" today");
    fx.click(CITE);
    assert!(fx.modal_is(|m| matches!(m, crate::app::Modal::Thesis(_))), "the picker is open");
    assert!(fx.has("Insert citation"), "its title");
    fx.type_text("lamp");
    fx.press(egui::Key::Enter, NONE);
    assert!(fx.app.modal.is_none(), "Enter picks and closes");
    assert_eq!(fx.text(), "---\nbibliography: refs.bib\n---\nAs shown by [@lamport1994] today.\n");
    assert!(fx.has_focus(), "the keyboard is back in the text");
    assert_eq!(fx.one_undo(), note, "one undo step");
    // inside a group it adds a key; a selection that reads like a locator goes after the key
    fx.set_text("---\nbibliography: refs.bib\n---\nSee [@lamport1994] and p. 12.\n");
    fx.put_cursor_before("lamport1994]");
    fx.click(CITE);
    fx.type_text("knuth");
    fx.press(egui::Key::Enter, NONE);
    assert!(fx.text().contains("See [@lamport1994; @knuth1984] and"), "{}", fx.text());
    let from = fx.text().find("p. 12").unwrap();
    let n = fx.text()[..from].chars().count();
    fx.select(n, n + 5);
    fx.click(CITE);
    fx.press(egui::Key::Enter, NONE);
    assert!(fx.text().contains(", p. 12]."), "the locator is written after the key: {}", fx.text());
}

// spec: EDIT-131
#[test]
fn edit_131_insert_citation_without_a_bibliography_says_so_and_opens_settings() {
    let mut fx = Fx::new("thesis-cite-none", "Some text.\n");
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.click(CITE);
    assert!(fx.modal_is(|m| matches!(m, crate::app::Modal::Settings { .. })), "Settings opens");
    assert!(fx.app.toasts.iter().any(|(t, _)| t.contains("bibliography")), "{:?}", fx.app.toasts.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert_eq!(fx.text(), "Some text.\n");
}

// spec: EDIT-131
#[test]
fn edit_131_insert_reference_lists_the_labels_of_the_note_and_writes_the_reference_or_the_number_only() {
    let note = "---\nfloat-numbering: continuous\n---\n![[plot.png|Results of run 2]]{#fig:results}\n\nSee  here.\n";
    let mut fx = Fx::new("thesis-reference", note);
    fx.put_cursor_before(" here");
    fx.click(REFERENCE);
    assert!(fx.has("Insert reference"));
    assert!(fx.has("Figure 1 · Results of run 2  ·  fig:results"), "the label with its word, number and caption");
    fx.press(egui::Key::Enter, NONE);
    assert!(fx.text().contains("See @fig:results here."), "{}", fx.text());
    assert_eq!(fx.one_undo(), note);
    fx.put_cursor_before(" here");
    fx.click(REFERENCE);
    fx.click("Number only: [-@fig:x]");
    fx.press(egui::Key::Enter, NONE);
    assert!(fx.text().contains("[-@fig:results] here"), "the number only: {}", fx.text());
}

// spec: EDIT-131
#[test]
fn edit_131_label_asks_for_an_id_and_writes_it_where_the_thing_under_the_cursor_takes_it() {
    let note = "---\nfloat-numbering: continuous\n---\n![[plot.png|Results of run 2]]\n\nText.\n\n## Method\n";
    let mut fx = Fx::new("thesis-label", note);
    // nothing to label under the cursor: the button does nothing
    fx.put_cursor_before("Text.");
    fx.click(LABEL);
    assert!(fx.app.modal.is_none());
    fx.put_cursor_before("plot.png");
    fx.click(LABEL);
    let id = match &fx.app.modal {
        Some(crate::app::Modal::Thesis(d)) => match &d.ask {
            crate::thesis_bar::dialogs::Ask::Label { id, .. } => id.clone(),
            other => panic!("{other:?}"),
        },
        _ => panic!("the question is open"),
    };
    assert_eq!(id, "results-of-run-2", "suggested from the caption");
    fx.press(egui::Key::Enter, NONE);
    assert!(fx.text().contains("![[plot.png|Results of run 2]]{#fig:results-of-run-2}\n"), "{}", fx.text());
    assert_eq!(fx.one_undo(), note, "one undo step");
    // a heading takes {#sec:id}; a thing with a label cannot be given a second one
    fx.put_cursor_before("## Method");
    fx.click(LABEL);
    fx.press(egui::Key::Enter, NONE);
    assert!(fx.text().contains("## Method {#sec:method}"), "{}", fx.text());
    fx.put_cursor_before("## Method");
    fx.click(LABEL);
    assert!(fx.app.modal.is_none(), "labelled already: the button is off");
}

// spec: EDIT-132
#[test]
fn edit_132_the_insert_part_and_captions_menus_change_the_note() {
    let note = "# Title\n\nBody text.\n";
    let mut fx = Fx::new("thesis-menus", note);
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    // Insert: a marker once, a block with its example line
    fx.put_cursor_before("Body");
    fx.click(INSERT_MENU);
    fx.click("Bibliography");
    assert_eq!(fx.text(), "# Title\n\nBody text.\n\n<!-- shale: bibliography -->\n", "{}", fx.text());
    fx.put_cursor_before("Body");
    fx.click(INSERT_MENU);
    fx.click("Bibliography");
    assert_eq!(fx.text().matches("shale: bibliography").count(), 1, "a second use does nothing");
    fx.click(INSERT_MENU);
    fx.click("Abbreviations");
    assert!(fx.text().contains("```abbreviations\nkey: short | long\n```"), "{}", fx.text());
    assert_eq!(fx.selected(), "key: short | long", "the example line is selected");
    // Part: the class of the heading in a single note
    fx.put_cursor_before("# Title");
    fx.click(PART_MENU);
    fx.click("Abstract");
    assert!(fx.text().starts_with("# Title {.abstract}\n"), "{}", fx.text());
    // Captions: the front matter
    fx.click(CAPTIONS_MENU);
    fx.click("Table captions below");
    assert!(fx.text().starts_with("---\ntable-caption: below\n---\n# Title {.abstract}\n"), "{}", fx.text());
    fx.click(CAPTIONS_MENU);
    fx.click("Table captions default");
    assert!(!fx.text().contains("table-caption"), "default takes the key out: {}", fx.text());
}

// spec: EDIT-150
#[test]
fn edit_150_the_formula_button_opens_the_builder_with_the_formula_at_the_cursor_and_insert_replaces_it() {
    let note = "Energy $E = mc^2$ here\n";
    let mut fx = Fx::new("thesis-formula", note);
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.put_cursor_before("mc^2");
    fx.click(FORMULA);
    assert!(fx.modal_is(|m| matches!(m, crate::app::Modal::Formula(_))), "the builder is open");
    assert!(fx.has("Formula builder"), "its title");
    match &fx.app.modal {
        Some(crate::app::Modal::Formula(f)) => assert_eq!(f.tex, "E = mc^2", "the field starts with the TeX of the formula"),
        _ => unreachable!(),
    }
    fx.type_tex("a^2 + b^2");
    fx.click("Insert as LaTeX");
    assert!(fx.app.modal.is_none());
    assert_eq!(fx.text(), "Energy $a^2 + b^2$ here\n");
    assert_eq!(fx.one_undo(), note, "one undo step");
    // no formula at the cursor: a new one is written there, and an empty field inserts nothing
    fx.put_cursor_before("Energy");
    fx.click(FORMULA);
    fx.click("Insert as LaTeX");
    assert!(fx.app.modal.is_some(), "an empty field: Insert does nothing");
    fx.type_tex("x");
    fx.click("Insert as LaTeX");
    assert_eq!(fx.text(), "$x$Energy $a^2 + b^2$ here\n", "{}", fx.text());
    // Cancel changes nothing
    let before = fx.text();
    fx.click(FORMULA);
    fx.click("Cancel");
    assert!(fx.app.modal.is_none());
    assert_eq!(fx.text(), before);
}

// spec: EDIT-150
#[test]
fn edit_150_in_a_table_cell_the_formula_button_acts_on_the_cell_and_the_other_thesis_buttons_are_off() {
    let mut fx = Fx::table("thesis-formula-cell");
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.edit_cell("one two");
    fx.select_in_cell(7, 7);
    fx.click(CITE);
    assert!(fx.app.modal.is_none(), "citations are not for a cell");
    fx.click(FORMULA);
    assert!(fx.modal_is(|m| matches!(m, crate::app::Modal::Formula(f) if matches!(f.place.target, crate::formula_builder::Target::Cell { .. }))), "the builder is for the cell");
    fx.type_tex("x^2");
    fx.click("Insert as LaTeX");
    assert!(fx.app.modal.is_none());
    assert_eq!(fx.text(), "before\n\n| A | B |\n|---|---|\n| one two$x^2$ | x |\n", "the formula is in the cell, the note around it is not touched");
    let mut text = fx.text();
    assert!(fx.app.undo.of(&PathBuf::from(NOTE)).undo(&mut text).is_some());
    assert_eq!(text, CELLS, "one undo step takes it back");
}

// spec: EDIT-150, KEY-015
#[test]
fn edit_150_the_formula_key_opens_the_builder_while_the_bar_is_shown() {
    let mut fx = Fx::new("thesis-formula-key", "one two\n");
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.press(Key::E, Modifiers::ALT | Modifiers::SHIFT);
    assert!(fx.modal_is(|m| matches!(m, crate::app::Modal::Formula(_))), "the key does what the button does");
}

// ---------------------------------------------------------------- the formula builder (EDIT-147 to EDIT-149)

impl Fx {
    fn builder(&self) -> &crate::formula_builder::FormulaBuilder {
        match &self.app.modal {
            Some(crate::app::Modal::Formula(f)) => f,
            _ => panic!("the formula builder is not open"),
        }
    }

    fn field_id() -> egui::Id {
        egui::Id::unique("formula-builder-tex")
    }

    /// Select chars `a..b` of the builder's TeX field.
    fn select_tex(&mut self, a: usize, b: usize) {
        // a field that has not the keyboard drops its selection (egui), so it takes it first
        self.hl.ctx().memory_mut(|m| m.request_focus(Fx::field_id()));
        self.hl.frames(&mut self.app, 2);
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), Fx::field_id()).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
        st.store(self.hl.ctx(), Fx::field_id());
        self.hl.frames(&mut self.app, 2);
    }

    /// The selection of the builder's TeX field in chars.
    fn tex_selection(&self) -> (usize, usize) {
        let r = egui::text_edit::TextEditState::load(self.hl.ctx(), Fx::field_id()).and_then(|s| s.cursor.char_range()).expect("the field has a cursor");
        (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0))
    }

    fn field_has_focus(&self) -> bool {
        self.hl.ctx().memory(|m| m.has_focus(Fx::field_id()))
    }

    /// Whether a text with `needle` was painted in the last frames.
    fn painted(&mut self, needle: &str) -> bool {
        self.hl.frames(&mut self.app, 2);
        self.hl.text.iter().any(|(t, _)| t.contains(needle))
    }

    /// The vault-relative path of the embed of a formula SVG in the note's text.
    fn svg_embeds(&self) -> Vec<String> {
        crate::markdown::find_links(&self.text()).into_iter().filter(|l| l.embed && crate::math::svg::is_svg_target(&l.target)).map(|l| l.target).collect()
    }

    /// Open the builder with the cursor before `marker`.
    fn open_builder_before(&mut self, marker: &str) {
        self.put_cursor_before(marker);
        self.click(FORMULA);
        assert!(self.modal_is(|m| matches!(m, crate::app::Modal::Formula(_))), "the builder is open");
    }
}

// spec: EDIT-147
#[test]
fn edit_147_the_dialog_has_a_live_preview_errors_with_their_reason_palettes_and_structures() {
    let note = "Energy here\n";
    let mut fx = Fx::new("fb-dialog", note);
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.open_builder_before("here");
    for label in [
        "Fraction",
        "Root with index",
        "Subscript",
        "Sum",
        "Integral",
        "Limit",
        "Matrix",
        "Cases",
        "Hat",
        "Text",
        "Blackboard bold",
        "Relations",
        "Operators",
        "Arrows",
        "Greek",
        "Other",
        "Inline",
        "Display",
        "Insert as LaTeX",
        "Insert as SVG",
        "Cancel",
    ] {
        assert!(fx.has(label), "{label} is in the dialog");
    }
    // the preview follows the field, the error says why
    assert!(!fx.has("Preview") && fx.painted("The formula appears here."), "nothing to show yet");
    fx.type_tex("x^2");
    assert!(fx.has("Preview"), "a formula is shown");
    fx.type_tex("\\foo");
    assert!(!fx.has("Preview") && fx.painted("Shale cannot render this: the command \\foo is not supported"), "the reason, live");
    assert!(fx.painted("Written as LaTeX only"), "and the warning of Insert as LaTeX");
    fx.type_tex("x^2");
    assert!(fx.has("Preview") && !fx.painted("Shale cannot render this"), "gone when it is fixed");
    // the palettes: each tab has its own tiles, a click inserts at the cursor of the field
    fx.type_tex("a b");
    assert!(!fx.has("\\alpha") && fx.has("\\leq"), "the first tab shows the relations");
    fx.select_tex(1, 1);
    fx.click("Greek");
    assert!(fx.has("\\alpha") && !fx.has("\\leq"), "another tab, other tiles");
    fx.click("\\alpha");
    assert_eq!((fx.builder().tex.as_str(), fx.tex_selection()), ("a\\alpha b", (7, 7)), "at the cursor, with the space that keeps the name apart");
    fx.select_tex(0, 1);
    fx.click("Arrows");
    fx.click("\\to");
    assert_eq!(fx.builder().tex, "\\to \\alpha b", "over a selection");
    // a structure
    fx.type_tex("");
    fx.select_tex(0, 0);
    fx.click("Fraction");
    assert_eq!((fx.builder().tex.as_str(), fx.tex_selection()), ("\\frac{□}{□}", (6, 7)), "the first placeholder is selected");
    assert!(fx.has("Preview"), "its shape is shown with boxes");
    assert!(fx.painted("placeholder"), "and the reason");
    fx.click("Insert as SVG");
    assert!(fx.app.modal.is_some() && fx.svg_embeds().is_empty() && fx.text() == note, "a placeholder: no SVG is written");
    fx.click("Insert as LaTeX");
    assert!(fx.app.modal.is_none(), "LaTeX is always allowed");
    assert_eq!(fx.text(), "Energy $\\frac{□}{□}$here\n");
    // the toggle
    fx.put_cursor_before("here");
    fx.click(FORMULA);
    fx.type_tex("x");
    assert!(!fx.builder().display);
    fx.click("Display");
    assert!(fx.builder().display);
    fx.click("Inline");
    fx.click("Display");
    fx.click("Insert as LaTeX");
    assert_eq!(fx.text(), "Energy\n\n$$\nx\n$$\n\nhere\n", "the cursor at the edge of the formula was in it: it became display math");
    // Esc changes nothing
    let before = fx.text();
    fx.put_cursor_before("$$\nx");
    fx.click(FORMULA);
    fx.press(egui::Key::Escape, NONE);
    assert!(fx.app.modal.is_none());
    assert_eq!(fx.text(), before);
}

// spec: EDIT-148
#[test]
fn edit_148_tab_and_shift_tab_select_the_next_and_the_previous_placeholder_and_leave_the_field_when_none_is_left() {
    let mut fx = Fx::new("fb-tab", "Energy here\n");
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.open_builder_before("here");
    fx.click("Fraction");
    fx.click("Sum");
    // a structure over the selected placeholder of another takes its place: the sum is the numerator
    assert_eq!(fx.builder().tex, "\\frac{\\sum_{□}^{□} □}{□}");
    assert_eq!(fx.tex_selection(), (12, 13), "the first placeholder of the sum");
    assert!(fx.field_has_focus(), "the field has the keyboard");
    fx.press(egui::Key::Tab, NONE);
    assert_eq!(fx.tex_selection(), (16, 17), "Tab: the next one");
    assert!(fx.field_has_focus());
    fx.press(egui::Key::Tab, NONE);
    fx.press(egui::Key::Tab, NONE);
    assert_eq!(fx.tex_selection(), (22, 23), "the last one");
    assert!(fx.field_has_focus());
    fx.press(egui::Key::Tab, NONE);
    assert!(!fx.field_has_focus(), "none is left: Tab moves the focus as usual");
    assert_eq!(fx.builder().tex, "\\frac{\\sum_{□}^{□} □}{□}", "and writes no tab into the field");
    fx.hl.ctx().memory_mut(|m| m.request_focus(Fx::field_id()));
    fx.select_tex(16, 17);
    fx.chord(egui::Modifiers::SHIFT, egui::Key::Tab, "");
    assert_eq!(fx.tex_selection(), (12, 13), "Shift+Tab: the previous one");
    fx.chord(egui::Modifiers::SHIFT, egui::Key::Tab, "");
    assert!(!fx.field_has_focus(), "none before the first: the focus moves");
    assert!(fx.app.modal.is_some());
}

// spec: SYNC-149, EDIT-149
#[test]
fn sync_149_a_formula_svg_while_the_files_are_busy_writes_nothing_and_the_dialog_stays_with_the_formula() {
    let note = "Energy here\n";
    let mut fx = Fx::new("fb-svg-busy", note);
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.open_builder_before("here");
    fx.type_tex("x^2");
    // the fixture holds the files: a sync or a save has them
    assert!(fx._tree.is_some());
    let media_before = std::fs::read_dir(fx.dir.join("z_media")).map(|d| d.flatten().map(|e| e.file_name()).collect::<std::collections::BTreeSet<_>>()).ok();
    fx.click("Insert as SVG");
    assert!(fx.app.modal.is_some(), "the dialog stays open");
    assert_eq!(fx.builder().error.as_deref(), Some(crate::i18n::tr("formula-tree-busy").as_str()));
    assert_eq!(fx.builder().tex, "x^2", "the typed formula is kept");
    assert!(fx.svg_embeds().is_empty() && fx.text() == note, "nothing was written or changed");
    let media_after = std::fs::read_dir(fx.dir.join("z_media")).map(|d| d.flatten().map(|e| e.file_name()).collect::<std::collections::BTreeSet<_>>()).ok();
    assert_eq!(media_after, media_before, "nothing was made in the media folder");
    // the break: take the `try_hold_sync_tree` out of `formula_answer` and the file is written under a lock that somebody else holds
    fx._tree = None;
    fx.click("Insert as SVG");
    assert!(fx.app.modal.is_none() && fx.svg_embeds().len() == 1, "once the files are free it is written");
}

// spec: EDIT-149
#[test]
fn edit_149_insert_as_svg_writes_the_file_and_the_embed_and_a_later_insert_rewrites_the_file_in_place() {
    let note = "Energy here\n";
    let mut fx = Fx::new("fb-svg", note);
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.open_builder_before("here");
    fx.type_tex("\\frac{a}{b}");
    fx._tree = None; // the files are free: the fixture held them against the autosave (SYNC-149: an SVG is written under the lock)
    fx.click("Insert as SVG");
    assert!(fx.app.modal.is_none());
    let embeds = fx.svg_embeds();
    assert_eq!(embeds.len(), 1, "{}", fx.text());
    let file = embeds[0].clone();
    assert!(file.starts_with("z_media/") && file.ends_with("_Start here formula 1.svg"), "{file}");
    assert_eq!(fx.text(), format!("Energy ![[{file}]]here\n"), "inline: in the line");
    let made = crate::math::svg::read(&std::fs::read(fx.dir.join(&file)).unwrap()).unwrap();
    assert_eq!((made.tex.as_str(), made.display, made.source.as_str()), ("\\frac{a}{b}", false, "Start here.md"));
    assert_eq!(fx.one_undo(), note, "one undo step takes the embed back");
    // opened on the embed it starts with the file's TeX and its default is the SVG
    fx.hl.settle(&mut fx.app);
    fx.hl.frames(&mut fx.app, 3);
    fx.open_builder_before("![[");
    assert_eq!(fx.builder().tex, "\\frac{a}{b}", "the TeX of the file");
    assert_eq!(fx.builder().place.svg_file(), Some(Path::new(&file)));
    fx.type_tex("a+b");
    let before = fx.text();
    fx.click("Insert as SVG");
    assert!(fx.app.modal.is_none());
    assert_eq!(fx.text(), before, "the note is not changed: no second embed");
    let again = crate::math::svg::read(&std::fs::read(fx.dir.join(&file)).unwrap()).unwrap();
    assert_eq!((again.tex.as_str(), again.source.as_str()), ("a+b", "Start here.md"), "the same file has the new TeX");
    let svgs = std::fs::read_dir(fx.dir.join(Path::new(&file).parent().unwrap())).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".svg")).count();
    assert_eq!(svgs, 1, "no other file");
    // LaTeX over the SVG replaces the embed and leaves the file
    fx.open_builder_before("![[");
    fx.type_tex("c");
    fx.click("Insert as LaTeX");
    assert_eq!(fx.text(), "Energy $c$here\n");
    assert!(fx.dir.join(&file).exists(), "the file stays");
    // the file alone, from the search or a menu: only the SVG
    fx.app.open_formula_on_svg(Path::new(&file));
    assert!(matches!(fx.builder().place.at, crate::formula_builder::At::File { .. }));
    fx.type_tex("d");
    fx.click("Insert as LaTeX");
    assert!(fx.app.modal.is_some(), "no text to put it in");
    fx.click("Insert as SVG");
    assert!(fx.app.modal.is_none());
    assert_eq!(crate::math::svg::read(&std::fs::read(fx.dir.join(&file)).unwrap()).unwrap().tex, "d");
    assert_eq!(fx.text(), "Energy $c$here\n");
    // a file that is no formula SVG is not opened
    std::fs::write(fx.dir.join("plain.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
    fx.app.open_formula_on_svg(Path::new("plain.svg"));
    assert!(fx.app.modal.is_none());
}

// spec: EDIT-149
#[test]
fn edit_149_display_math_as_svg_goes_on_a_line_of_its_own_and_a_failed_write_changes_nothing() {
    let note = "Energy here\n";
    let mut fx = Fx::new("fb-svg-display", note);
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.open_builder_before("here");
    fx.type_tex("x^2");
    fx.click("Display");
    fx._tree = None; // the files are free: the fixture held them against the autosave (SYNC-149: an SVG is written under the lock)
    fx.click("Insert as SVG");
    let file = fx.svg_embeds().remove(0);
    assert_eq!(fx.text(), format!("Energy\n\n![[{file}]]\n\nhere\n"), "display: on a line of its own");
    assert!(crate::math::svg::read(&std::fs::read(fx.dir.join(&file)).unwrap()).unwrap().display);
    // a failed write: the folder of the media is a file
    let mut fx = Fx::new("fb-svg-fail", note);
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    let _ = std::fs::remove_dir_all(fx.dir.join("z_media"));
    std::fs::write(fx.dir.join("z_media"), "not a folder").unwrap();
    fx.open_builder_before("here");
    fx.type_tex("x^2");
    fx._tree = None; // the files are free: the fixture held them against the autosave (SYNC-149: an SVG is written under the lock)
    fx.click("Insert as SVG");
    assert!(fx.app.modal.is_some(), "the dialog stays open");
    assert!(fx.builder().error.as_deref().is_some_and(|e| e.contains("could not")), "{:?}", fx.builder().error);
    assert!(fx.painted("could not"), "and says why");
    assert_eq!(fx.text(), note, "the note is not changed");
    let mut undo = fx.text();
    assert!(fx.app.undo.of(&PathBuf::from(NOTE)).undo(&mut undo).is_none(), "no undo step was made");
}

// spec: EDIT-132
#[test]
fn edit_132_in_a_book_the_captions_menu_changes_the_top_folder_note_and_not_the_chapter() {
    let top = "---\norder: [One]\nbibliography: refs.bib\n---\nTop.\n";
    let chapter = "# One\n\nText.\n";
    let mut fx = Fx::with_files("thesis-captions-book", "x\n", &[("refs.bib", BIB), ("Thesis/Thesis.md", top), ("Thesis/One.md", chapter)]);
    fx.app.open(Path::new("Thesis/One.md"), false);
    fx.hl.frames(&mut fx.app, 4);
    // a change of a note that the window saves takes the tree lock, which the fixture holds against the autosave
    fx._tree = None;
    let menu = "Where the captions stand: above, below or the default, in Thesis";
    assert!(fx.has(menu), "the menu says which note it changes");
    let on_disk = |fx: &Fx, name: &str| std::fs::read_to_string(fx.dir.join(name)).unwrap();
    // the top note is not open: it is changed on disk
    fx.click(menu);
    assert!(fx.hl.text.iter().any(|(t, _)| t == "in Thesis, the top note of the book"), "the popup names the note");
    fx.click("Table captions below");
    assert!(on_disk(&fx, "Thesis/Thesis.md").contains("table-caption: below"), "{}", on_disk(&fx, "Thesis/Thesis.md"));
    assert_eq!(fx.app.notes.get(Path::new("Thesis/One.md")).unwrap().text, chapter, "the chapter is not changed");
    // the top note is open in another tab: its buffer is changed, as one undo step
    fx.app.open(Path::new("Thesis/Thesis.md"), true);
    fx.hl.frames(&mut fx.app, 3);
    fx.app.tabbar.active = 0;
    fx.hl.frames(&mut fx.app, 3);
    fx.click(menu);
    fx.click("Figure captions above");
    let now = fx.app.notes.get(Path::new("Thesis/Thesis.md")).unwrap().text.clone();
    assert!(now.contains("figure-caption: above") && now.contains("table-caption: below"), "{now}");
    assert_eq!(fx.app.notes.get(Path::new("Thesis/One.md")).unwrap().text, chapter);
    let mut text = now.clone();
    assert!(fx.app.undo.of(&PathBuf::from("Thesis/Thesis.md")).undo(&mut text).is_some());
    assert!(!text.contains("figure-caption") && text.contains("table-caption: below"), "one undo step: {text}");
}

// spec: EDIT-149, NAV-075
#[test]
fn nav_075_a_search_hit_on_a_formula_svg_opens_the_builder_and_a_new_svg_is_found_at_once() {
    let mut fx = Fx::new("fb-search", "Energy here\n");
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.open_builder_before("here");
    fx.type_tex("\\zeta^7 + x");
    fx._tree = None; // the files are free: the fixture held them against the autosave (SYNC-149: an SVG is written under the lock)
    fx.click("Insert as SVG");
    let file = fx.svg_embeds().remove(0);
    // no wait for the periodic scan: the vault index has the new TeX and a search finds it
    let v = fx.app.vault.as_ref().unwrap();
    let hits = crate::search_all::note_hits(v, &crate::search_all::Query::picker("zeta^7"));
    assert!(hits.iter().any(|h| matches!(&h.action, crate::app::Action::OpenFormula { rel } if rel == Path::new(&file))), "found right after the write");
    // a click on the file row is this action: it opens the builder on the file
    fx.app.actions.push(crate::app::Action::OpenFormula { rel: PathBuf::from(&file) });
    fx.hl.frames(&mut fx.app, 3);
    assert_eq!(fx.builder().tex, "\\zeta^7 + x");
    assert!(matches!(fx.builder().place.at, crate::formula_builder::At::File { .. }));
    fx.type_tex("\\eta^9");
    fx._tree = None; // the files are free: the fixture held them against the autosave (SYNC-149: an SVG is written under the lock)
    fx.click("Insert as SVG");
    let v = fx.app.vault.as_ref().unwrap();
    assert!(!crate::search_all::note_hits(v, &crate::search_all::Query::picker("eta^9")).is_empty(), "a rewrite is found at once too");
    assert!(crate::search_all::note_hits(v, &crate::search_all::Query::picker("zeta^7")).is_empty(), "and the old TeX is gone");
}

// ---------------------------------------------------------------- "Used in" (EDIT-152)

/// A window with the formula SVGs `Formulas/a.svg` (embedded three times in two notes) and `Formulas/b.svg` (once, in a
/// third note), and `Formulas/c.svg` (nowhere).
fn used_in_fx(tag: &str) -> Fx {
    let svg = |tex: &str| String::from_utf8(crate::math::svg::write(tex, false, "Start here.md").unwrap()).unwrap();
    let (a, b, c) = (svg("a+b"), svg("c"), svg("d"));
    Fx::with_files(
        tag,
        "Energy here\n",
        &[("Formulas/a.svg", &a), ("Formulas/b.svg", &b), ("Formulas/c.svg", &c), ("Use1.md", "one ![[Formulas/a.svg]] two\n\nthree ![[Formulas/a.svg]]\n"), ("Use2.md", "![[Formulas/a.svg]]\n"), ("Use3.md", "![[Formulas/b.svg]]\n")],
    )
}

impl Fx {
    fn peek(&self) -> &crate::board::peek::Peek {
        self.app.boards.peek.as_ref().expect("the peek is open")
    }

    /// The note and the number (from 0) of the use the peek shows.
    fn peek_use(&self) -> (String, usize) {
        (crate::vault::rel_to_string(&self.peek().rel), self.peek().uses.as_ref().expect("a peek of a use").at)
    }

    /// The text the peek's editor has marked, and how many embeds come before it in the note.
    fn marked(&self) -> (usize, String) {
        let text = self.app.notes.get(&self.peek().rel).unwrap().text.clone();
        let sel = self.peek().editor.selection_bytes(self.hl.ctx(), &text);
        (text[..sel.start].matches("![[").count(), text[sel].to_string())
    }
}

// spec: EDIT-152
#[test]
fn edit_152_the_builder_on_a_formula_svg_says_how_often_and_in_how_many_notes_it_is_used() {
    let mut fx = used_in_fx("used-in-count");
    fx.app.open_formula_on_svg(Path::new("Formulas/a.svg"));
    assert!(fx.painted("3 uses in 2 notes"), "several embeds in one note count each, the notes once");
    fx.app.open_formula_on_svg(Path::new("Formulas/b.svg"));
    assert!(fx.painted("1 use in 1 note"), "the singular");
    fx.app.open_formula_on_svg(Path::new("Formulas/c.svg"));
    assert!(fx.painted("Not used yet"), "none says so");
    assert_eq!(fx.builder().used.as_ref().map(|u| u.count()), Some(0));
    // a builder on a formula in a note has no such line
    fx.app.modal = None;
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    fx.open_builder_before("here");
    assert!(fx.builder().used.is_none() && !fx.painted("Not used yet"));
}

// spec: EDIT-152
#[test]
fn edit_152_a_click_opens_the_peek_on_the_first_use_marked_and_next_and_previous_go_through_all_and_wrap() {
    let mut fx = used_in_fx("used-in-peek");
    fx.app.open_formula_on_svg(Path::new("Formulas/a.svg"));
    fx.type_tex("changed in the builder");
    fx.click("3 uses in 2 notes");
    assert_eq!(fx.peek_use(), ("Use1.md".to_string(), 0), "the first use, in the note order");
    assert!(fx.painted("Use 1 of 3"), "the label");
    assert_eq!(fx.marked(), (0, "![[Formulas/a.svg]]".to_string()), "the first embed is marked in the peek's editor");
    // the peek is above the dialog and its backdrop: its buttons work
    let at = fx.hl.find_label(&mut fx.app, "Next").center();
    assert_eq!(fx.hl.ctx().layer_id_at(at).map(|l| l.id), Some(fx.peek().id()), "the peek is the layer under the pointer");
    fx.click("Next");
    assert_eq!(fx.peek_use(), ("Use1.md".to_string(), 1), "the second embed of the same note");
    assert_eq!(fx.marked(), (1, "![[Formulas/a.svg]]".to_string()), "the second one is marked");
    assert!(fx.painted("Use 2 of 3"));
    fx.click("Next");
    assert_eq!(fx.peek_use(), ("Use2.md".to_string(), 2), "the next note");
    fx.click("Next");
    assert_eq!(fx.peek_use(), ("Use1.md".to_string(), 0), "Next wraps to the first");
    fx.click("Previous");
    assert_eq!(fx.peek_use(), ("Use2.md".to_string(), 2), "Previous wraps to the last");
    assert!(fx.painted("Use 3 of 3"));
    // Esc closes the peek and not the dialog, which keeps what was typed
    fx.chord(egui::Modifiers::NONE, egui::Key::Escape, "");
    assert!(fx.app.boards.peek.is_none(), "the peek is closed");
    assert!(fx.modal_is(|m| matches!(m, crate::app::Modal::Formula(_))), "the builder stays");
    assert_eq!(fx.builder().tex, "changed in the builder");
    assert!(fx.has("3 uses in 2 notes"), "and shows the uses again");
    // closing the dialog closes the peek with it
    fx.click("3 uses in 2 notes");
    assert!(fx.app.boards.peek.is_some());
    fx.click("Cancel");
    assert!(fx.app.modal.is_none() && fx.app.boards.peek.is_none(), "closing the dialog closes the peek");
}

// spec: EDIT-152
#[test]
fn edit_152_a_single_use_has_greyed_out_buttons_and_an_edit_in_the_peek_counts_again_when_it_closes() {
    let mut fx = used_in_fx("used-in-edit");
    fx.app.open_formula_on_svg(Path::new("Formulas/b.svg"));
    fx.hl.frames(&mut fx.app, 3);
    fx.click("1 use in 1 note");
    assert_eq!(fx.peek_use(), ("Use3.md".to_string(), 0));
    assert!(fx.painted("Use 1 of 1"));
    fx.click("Next");
    assert_eq!(fx.peek_use(), ("Use3.md".to_string(), 0), "a single use has nowhere to go");
    // the note is changed in the peek: the embed is gone, and the builder counts again when the peek closes
    fx.app.notes.get_mut(Path::new("Use3.md")).unwrap().text = ("nothing\n".to_string()).into();
    fx.app.vault.as_mut().unwrap().set_note_text(Path::new("Use3.md"), "nothing\n");
    fx.chord(egui::Modifiers::NONE, egui::Key::Escape, "");
    assert!(fx.painted("Not used yet"), "counted again after the peek was closed");
}

// The callout button (EDIT-200)

const CALLOUT_BUTTON: &str = "Callout: > [!";
const CALLOUT_NAMES: [&str; 13] = ["Note", "Abstract", "Info", "Todo", "Tip", "Success", "Question", "Warning", "Failure", "Danger", "Bug", "Example", "Quote"];

// spec: EDIT-200
#[test]
fn the_callout_button_opens_a_menu_of_the_13_types_and_a_click_writes_the_head_one_undo_step() {
    let mut fx = Fx::new("callout-menu", "Intro\n\nafter\n");
    fx.select(5, 5);
    fx.pick("Insert", CALLOUT_BUTTON);
    for name in CALLOUT_NAMES {
        assert!(fx.has(&format!("Callout: {name}")), "the menu lists {name}");
    }
    fx.click("Callout: Warning");
    assert_eq!(fx.text(), "Intro\n\n> [!warning] \n\nafter\n");
    assert!(!egui::Popup::is_any_open(fx.hl.ctx()), "a pick closes the menu");
    assert!(fx.has_focus(), "the keyboard is back in the text");
    // one step of the note's history: the text before the click
    assert_eq!(fx.undo(), "Intro\n\nafter\n");
}

// spec: EDIT-200
#[test]
fn the_callout_menu_wraps_a_selection_as_the_body_and_a_paragraph_is_split_into_blocks() {
    let mut fx = Fx::new("callout-sel", "one\ntwo\nthree\n");
    // a selection of two lines
    fx.select(1, 6);
    fx.pick("Insert", CALLOUT_BUTTON);
    fx.click("Callout: Tip");
    assert_eq!(fx.text(), "> [!tip] \n> one\n> two\n\nthree\n");
    assert_eq!(fx.undo(), "one\ntwo\nthree\n", "one undo step");
    // no selection, in the middle of a paragraph: its own block, blank lines around it
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().text = ("one\ntwo\nthree\n".to_string()).into();
    fx.hl.frames(&mut fx.app, 3);
    fx.select(1, 1);
    fx.pick("Insert", CALLOUT_BUTTON);
    fx.click("Callout: Quote");
    assert_eq!(fx.text(), "one\n\n> [!quote] \n\ntwo\nthree\n");
}

// spec: EDIT-200, EDIT-030
#[test]
fn in_a_table_cell_the_callout_button_is_off_with_a_tooltip_that_says_why() {
    let mut fx = Fx::table("callout-cell");
    fx.edit_cell("one two");
    fx.click("Insert");
    assert!(!fx.has(CALLOUT_BUTTON), "the tooltip changes in a cell");
    let r = fx.hl.find_label(&mut fx.app, "Callout: Not inside a table cell");
    fx.hl.click(&mut fx.app, r.center(), PointerButton::Primary);
    fx.hl.frames(&mut fx.app, 3);
    assert!(!fx.has("Callout: Warning"), "a click opens no list");
    assert_eq!(fx.text(), CELLS);
    assert_eq!(fx.editor().editing_cell(), Some((1, 0)));
}

// spec: EDIT-200, KEY-015
#[test]
fn the_callout_action_has_no_key_until_one_is_given_and_then_opens_the_menu_but_not_in_a_cell() {
    use crate::keys::{Action, Binding, Keymap};
    assert!(Keymap::for_os(false).bindings(Action::NoteCallout).is_empty(), "no default key on Linux");
    assert!(Keymap::for_os(true).bindings(Action::NoteCallout).is_empty(), "nor on macOS");
    let bind = |fx: &mut Fx| {
        let mut km = Keymap::from_overrides_for(&fx.app.cfg.keybindings, false);
        km.set(Action::NoteCallout, Binding::parse("Alt+G").unwrap()).unwrap();
        fx.app.keymap = km;
    };
    let mut fx = Fx::new("callout-key", "one two three\n");
    bind(&mut fx);
    fx.select(4, 7);
    fx.alt_key(Key::G, "g");
    assert!(fx.has("Callout: Example"), "the key opens the menu");
    fx.click("Callout: Example");
    assert_eq!(fx.text(), "> [!example] \n> one two three\n");
    let mut cell = Fx::table("callout-key-cell");
    bind(&mut cell);
    cell.edit_cell("one two");
    cell.alt_key(Key::G, "g");
    assert!(!egui::Popup::is_any_open(cell.hl.ctx()), "in a cell the key does nothing");
    assert_eq!(cell.text(), CELLS);
}

// ---------------------------------------------------------------- one row, ⋯ and the choice of buttons (EDIT-329)

#[test]
fn edit_329_what_a_narrow_window_has_no_room_for_is_in_the_more_menu_and_works_there() {
    let mut fx = Fx::new("narrow", "one two three\n");
    fx.app.cfg.toolbar_size = 200;
    // the window of a narrow pane: the two sidebars take the rest
    fx.hl.set_size(egui::vec2(900.0, 800.0));
    fx.hl.frames(&mut fx.app, 4);
    assert!(!fx.has(&tip(Cmd::Quote)) && !fx.has(&tip(Cmd::Bullet)), "no room in the row");
    let row = fx.hl.find_label(&mut fx.app, "More buttons");
    assert!(row.right() <= 900.0, "⋯ is in sight: {row:?}");
    fx.select(0, 0);
    fx.click("More buttons");
    for label in [tip(Cmd::Quote), tip(Cmd::Bullet), tip(Cmd::Clear), "Choose buttons".to_string()] {
        assert!(fx.has(&label), "{label} is in ⋯");
    }
    fx.click(&tip(Cmd::Quote));
    assert_eq!(fx.text(), "> one two three\n");
}

#[test]
fn edit_329_choosing_buttons_changes_the_row_and_is_kept_in_the_settings() {
    let mut fx = Fx::new("choose", "one two three\n");
    assert!(fx.has(&tip(Cmd::Quote)) && !fx.has(&tip(Cmd::Code)), "the standard row");
    fx.click("More buttons");
    fx.click("Choose buttons");
    fx.click("Quote");
    fx.escape();
    assert!(!fx.has(&tip(Cmd::Quote)), "taken out of the row");
    fx.click("More buttons");
    fx.click("Choose buttons");
    fx.click("Inline code");
    fx.escape();
    assert!(fx.has(&tip(Cmd::Code)), "put into the row");
    let saved = fx.app.cfg.toolbar_buttons.clone().expect("a choice is saved");
    assert!(saved.contains(&"inline_code".to_string()) && saved.contains(&"bold".to_string()) && !saved.contains(&"quote".to_string()), "{saved:?}");
    fx.click("More buttons");
    fx.click("Choose buttons");
    fx.click("Inline code");
    fx.click("Quote");
    assert_eq!(fx.app.cfg.toolbar_buttons, None, "the standard row again is no choice");
}

#[test]
fn edit_329_settings_without_a_choice_give_the_standard_row_and_an_unknown_button_name_is_kept() {
    use crate::config::Config;
    use crate::format_bar::{choose, chosen_tools, Tool};
    let old: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(old.toolbar_buttons, None);
    assert!(!serde_json::to_string(&old).unwrap().contains("toolbar_buttons"), "nothing new in the file");
    let standard: Vec<&str> = chosen_tools(None).into_iter().map(Tool::name).collect();
    assert_eq!(standard, ["bold", "italic", "strikethrough", "highlight_colour", "font_colour", "heading", "bullet_list", "numbered_list", "task", "quote", "link", "insert"]);
    let newer: Config = serde_json::from_str(r#"{"toolbar_buttons": ["bold", "from_a_newer_version"]}"#).unwrap();
    assert_eq!(chosen_tools(newer.toolbar_buttons.as_deref()), [Tool::Bold]);
    let chosen = choose(newer.toolbar_buttons.as_deref(), Tool::Italic, true).unwrap();
    assert_eq!(chosen, ["bold", "from_a_newer_version", "italic"]);
    let back: Config = serde_json::from_str(&serde_json::to_string(&Config { toolbar_buttons: Some(chosen.clone()), ..old }).unwrap()).unwrap();
    assert_eq!(back.toolbar_buttons, Some(chosen), "kept in the file");
}

struct Silent;

impl crate::link_prefix::Source for Silent {
    fn list(&self, _: &str) -> crate::link_prefix::Listing {
        crate::link_prefix::Listing::default()
    }

    fn revision(&self) -> u64 {
        0
    }
}

/// Every text painted in one frame, with where it is.
fn painted(fx: &mut Fx) -> Vec<(String, egui::Rect)> {
    fn walk(s: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match s {
            egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    fx.hl.frame(&mut fx.app, vec![]).shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

// spec: EDIT-328
#[test]
fn edit_328_a_new_key_and_a_new_prefix_show_in_the_toolbar_and_the_right_click_menu_and_the_old_ones_nowhere() {
    use crate::keys::{Action, Binding};
    let owner = "edit-328-places";
    let register = |chosen| crate::link_prefix::register(owner, crate::link_prefix::Shown { name: "Echo", icon: "link" }, "tqpa", chosen, std::sync::Arc::new(Silent));
    let mut fx = Fx::new("places", "one two three\n");
    register(None);
    fx.hl.frames(&mut fx.app, 2);
    let old = tip(Cmd::Bold);
    assert!(fx.has(&old), "the toolbar has the key of a new window");
    fx.app.keymap.set(Action::NoteBold, Binding::parse("Alt+Z").unwrap()).unwrap();
    register(Some("tqpb"));
    fx.hl.frames(&mut fx.app, 2);
    let new = old.replace("(Alt+B)", "(Alt+Z)");
    assert!(new != old && fx.has(&new) && !fx.has(&old), "the tooltip of the button: {new}");
    fx.click("Link to");
    assert!(fx.has("Echo: [[tqpb") && !fx.has("Echo: [[tqpa"), "the menu of the toolbar");
    fx.hl.frames(&mut fx.app, 1);
    fx.hl.frame(&mut fx.app, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
    fx.hl.frames(&mut fx.app, 2);
    let (galley, pos) = fx.editor().last_layout().expect("the note was drawn");
    let at = pos + galley.pos_from_cursor(CCursor::new(1)).center().to_vec2();
    fx.hl.click(&mut fx.app, at, PointerButton::Secondary);
    fx.hl.frames(&mut fx.app, 3);
    for (menu, shown, gone) in [("Format", "Alt+Z", "Alt+B"), ("Link to", "[[tqpb ", "[[tqpa ")] {
        let texts = painted(&mut fx);
        let p = texts.iter().find(|(t, _)| t == menu).unwrap_or_else(|| panic!("no {menu}: {texts:?}")).1.center();
        for _ in 0..4 {
            fx.hl.frame(&mut fx.app, vec![Event::PointerMoved(p)]);
        }
        let texts: Vec<String> = painted(&mut fx).into_iter().map(|(t, _)| t).collect();
        assert!(texts.iter().any(|t| t == shown) && !texts.iter().any(|t| t == gone), "{menu}: {texts:?}");
    }
    crate::link_prefix::unregister(owner);
}

// spec: EDIT-328
#[test]
fn edit_328_the_name_and_what_is_typed_stand_on_one_line() {
    let mut fx = Fx::new("columns", "one two three\n");
    fx.click("Insert");
    let drawn = painted(&mut fx);
    let middle = |text: &str| drawn.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("no {text}")).1.center().y;
    let (name, typed) = (middle("Table"), middle("| --- |"));
    // the two fonts differ by a few points at most, a column that hangs is half a line below
    assert!((name - typed).abs() < 5.0, "name at {name}, what is typed at {typed}");
}

// spec: EDIT-331
#[test]
fn edit_331_the_insert_menu_of_the_toolbar_lists_the_entries_of_the_one_list() {
    let mut fx = Fx::new("insert-list", "one two three\n");
    fx.click("Insert");
    let drawn: Vec<String> = painted(&mut fx).into_iter().map(|(t, _)| t).collect();
    // (not what sources insert: a test beside this one may register one after the menu was drawn; the tests below prove those)
    for item in crate::note_entries::inserts().into_iter().filter(|i| !matches!(i.what, crate::note_entries::What::Insert(_))) {
        assert!(drawn.contains(&item.name), "{} in {drawn:?}", item.name);
    }
}

/// One row with a file, so that the list can stand on Download.
struct Files;

const FILE_URL: &str = "https://files.example.test/a.jpg";

impl crate::link_prefix::Source for Files {
    fn list(&self, _: &str) -> crate::link_prefix::Listing {
        let download = crate::link_file::Download { account: "a1".into(), url: FILE_URL.into(), title: "a.jpg".into() };
        let row = crate::link_prefix::Row { label: "a.jpg".into(), detail: String::new(), link: crate::link_prefix::markdown_link("a.jpg", FILE_URL), download: Some(download) };
        crate::link_prefix::Listing { header: "Files".into(), rows: vec![row], hint: None }
    }

    fn revision(&self) -> u64 {
        0
    }
}

/// A source `owner` that offers "Picture from Echo" as an insert.
pub(crate) fn offer_echo(owner: &str, prefix: &str) {
    let shown = crate::link_prefix::Shown { name: "Echo", icon: "link" };
    crate::link_prefix::register(owner, shown, prefix, None, std::sync::Arc::new(Files));
    crate::link_prefix::offer_insert(owner, Some(crate::link_prefix::Shown { name: "Picture from Echo", icon: "server" }));
}

impl Fx {
    /// What the entry of [`offer_echo`] says in the toolbar's menu: its name, what is typed and the key bound now.
    fn insert_tip(&self, prefix: &str) -> String {
        let key = self.app.keymap.hint(crate::keys::Action::LinkDownload).expect("a key");
        format!("Picture from Echo: [[{prefix} ({key})")
    }

    /// The window is tall enough for the menus, whatever other tests of the process have registered.
    fn tall(&mut self) {
        self.hl.set_size(egui::vec2(1500.0, 4000.0));
        self.hl.frames(&mut self.app, 4);
    }

    /// The list of a source is open and stands on Download.
    fn on_download(&self) -> bool {
        let assist = &self.editor().assist;
        assist.place_open() && assist.ext.open && assist.ext.downloading()
    }

    fn undo_steps(&mut self) -> (usize, usize) {
        self.app.undo.of(Path::new(NOTE)).steps()
    }

    /// Right-click at the char `ch` of the note, open Insert ▸ and give back what it paints.
    fn insert_submenu(&mut self, ch: usize) -> Vec<(String, egui::Rect)> {
        let (galley, pos) = self.editor().last_layout().expect("the note was drawn");
        let at = pos + galley.pos_from_cursor(CCursor::new(ch)).center().to_vec2() + egui::vec2(1.0, 0.0);
        self.hl.click(&mut self.app, at, PointerButton::Secondary);
        self.hl.frames(&mut self.app, 3);
        // (the toolbar's Insert is painted first, the entry of the menu above it)
        let texts = painted(self);
        let insert = texts.iter().rfind(|(t, _)| t == "Insert").unwrap_or_else(|| panic!("no Insert: {texts:?}")).1.center();
        for _ in 0..4 {
            self.hl.frame(&mut self.app, vec![Event::PointerMoved(insert)]);
        }
        painted(self)
    }
}

/// The name of the entry of [`offer_echo`] as it is painted.
const ECHO_ROW: &str = "Picture from Echo";

// spec: EDIT-331, EXT-445
#[test]
fn edit_331_the_toolbar_offers_what_a_source_inserts_with_its_prefix_and_key_and_a_pick_opens_the_list_on_download() {
    use crate::keys::{Action, Binding};
    let owner = "edit-331-toolbar";
    let mut fx = Fx::new("insert-source", "one two three\n");
    offer_echo(owner, "tqlc");
    fx.app.keymap.set(Action::LinkDownload, Binding::parse("Alt+Shift+Z").unwrap()).unwrap();
    fx.tall();
    fx.select(4, 4);
    let steps = fx.undo_steps();
    fx.click("Insert");
    let label = fx.insert_tip("tqlc");
    assert!(label.contains("Z)"), "the key bound now: {label}");
    assert!(fx.has(&label), "{label} is in Insert");
    let texts = painted(&mut fx);
    assert!(texts.iter().any(|(t, _)| t == ECHO_ROW) && texts.iter().any(|(t, _)| t == "[[tqlc "), "{texts:?}");
    fx.click(&label);
    assert!(fx.on_download(), "the list is open with Download chosen");
    assert_eq!(fx.text(), "one two three\n", "nothing is written before the pick");
    fx.escape();
    assert!(!fx.editor().assist.place_open() && !fx.editor().assist.ext.open, "Esc closes it");
    assert_eq!((fx.text().as_str(), fx.undo_steps()), ("one two three\n", steps), "text and undo are as they were");
    crate::link_prefix::unregister(owner);
    fx.hl.frames(&mut fx.app, 2);
    fx.click("Insert");
    assert!(fx.has(&tip(Cmd::Table)), "the menu is open");
    assert!(!fx.has(&label), "no entry for a source that is gone");
    assert!(!painted(&mut fx).iter().any(|(t, _)| t == "[[tqlc "));
}

// spec: EDIT-331, EXT-445
#[test]
fn edit_331_in_a_table_cell_what_a_source_inserts_is_off_in_the_toolbar() {
    let owner = "edit-331-cell";
    let mut fx = Fx::table("insert-source-cell");
    offer_echo(owner, "tqle");
    fx.tall();
    fx.edit_cell("one two");
    fx.click("Insert");
    let label = fx.insert_tip("tqle");
    fx.click(&label);
    assert!(!fx.editor().assist.place_open(), "a click opens no list");
    assert_eq!(fx.text(), CELLS);
    assert_eq!(fx.editor().editing_cell(), Some((1, 0)));
    crate::link_prefix::unregister(owner);
}

// spec: EDIT-331, EXT-445
#[test]
fn edit_331_the_right_click_menu_offers_what_a_source_inserts_and_the_pick_is_at_the_clicked_place_one_undo_step() {
    let owner = "edit-331-menu";
    let mut fx = Fx::new("insert-source-menu", "one two three\n");
    offer_echo(owner, "tqld");
    fx.tall();
    let key = fx.app.keymap.hint(crate::keys::Action::LinkDownload).expect("a key");
    let steps = fx.undo_steps();
    let pick = |fx: &mut Fx| {
        let texts = fx.insert_submenu(4);
        for shown in [ECHO_ROW, "[[tqld ", key.as_str()] {
            assert!(texts.iter().any(|(t, _)| t == shown), "{shown}: {texts:?}");
        }
        let row = texts.iter().find(|(t, _)| t == ECHO_ROW).expect("the entry").1.center();
        fx.hl.click(&mut fx.app, row, PointerButton::Primary);
        fx.hl.frames(&mut fx.app, 4);
        assert!(fx.on_download(), "the list is open with Download chosen");
        assert_eq!(fx.text(), "one two three\n", "nothing is written before the pick");
    };
    pick(&mut fx);
    fx.escape();
    assert!(!fx.editor().assist.place_open(), "Esc closes it");
    assert_eq!((fx.text().as_str(), fx.undo_steps()), ("one two three\n", steps), "text and undo are as they were");
    // a pick in the list writes at the clicked place (no add-on answers the download: the web link stays)
    pick(&mut fx);
    fx.press(egui::Key::Enter, egui::Modifiers::NONE);
    let link = crate::link_prefix::markdown_link("a.jpg", FILE_URL);
    assert_eq!(fx.text(), format!("one {link}two three\n"));
    // the first download in a vault asks (EXT-441); after a no the keyboard is the note's again
    fx.click(&crate::i18n::tr("link-consent-no"));
    fx.press(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(fx.text(), "one two three\n", "one undo step");
    crate::link_prefix::unregister(owner);
    fx.hl.frames(&mut fx.app, 2);
    let texts = fx.insert_submenu(4);
    assert!(texts.iter().any(|(t, _)| t == "| --- |"), "the submenu is open: {texts:?}");
    assert!(!texts.iter().any(|(t, _)| t == ECHO_ROW || t == "[[tqld "), "no entry for a source that is gone: {texts:?}");
}

// spec: EDIT-331, EXT-445
#[test]
fn edit_331_in_a_table_cell_of_the_grid_the_right_click_menu_has_what_a_source_inserts_off() {
    let owner = "edit-331-menu-cell";
    let mut fx = Fx::table("insert-source-menu-cell");
    offer_echo(owner, "tqlg");
    fx.tall();
    let cell = painted(&mut fx).into_iter().find(|(t, _)| t == "one two").expect("the cell is painted").1.center();
    fx.hl.click(&mut fx.app, cell, PointerButton::Secondary);
    fx.hl.frames(&mut fx.app, 3);
    let texts = painted(&mut fx);
    let insert = texts.iter().rfind(|(t, _)| t == "Insert").unwrap_or_else(|| panic!("no Insert: {texts:?}")).1.center();
    for _ in 0..4 {
        fx.hl.frame(&mut fx.app, vec![Event::PointerMoved(insert)]);
    }
    let texts = painted(&mut fx);
    let row = texts.iter().find(|(t, _)| t == ECHO_ROW).unwrap_or_else(|| panic!("no entry: {texts:?}")).1.center();
    fx.hl.click(&mut fx.app, row, PointerButton::Primary);
    fx.hl.frames(&mut fx.app, 4);
    assert!(!fx.editor().assist.place_open(), "a click opens no list");
    assert_eq!(fx.text(), CELLS);
    crate::link_prefix::unregister(owner);
}

mod parity;

// spec: EDIT-492
#[test]
fn edit_492_in_a_table_cell_the_list_passes_over_its_grey_entries_and_says_why() {
    let mut fx = Fx::table("edit-492-cell");
    fx.edit_cell("one two");
    let modifiers = egui::Modifiers::ALT | egui::Modifiers::SHIFT;
    let key = |key, pressed, modifiers| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
    fx.hl.frame(&mut fx.app, vec![Event::ModifiersChanged(modifiers), key(egui::Key::I, true, modifiers)]);
    fx.hl.frame(&mut fx.app, vec![Event::ModifiersChanged(egui::Modifiers::NONE)]);
    fx.hl.frames(&mut fx.app, 3);
    assert!(fx.editor().insert_keys_open(), "the list opens over a cell");
    let reason = crate::i18n::tr("menu-off-table-cell");
    let said = |fx: &Fx| fx.hl.text.iter().any(|(t, _)| *t == reason);
    assert!(said(&fx), "the reason stands on the list: {:?}", fx.hl.text);
    let before = fx.text();
    // only the grey Table entry is left: Enter and a click do nothing
    fx.hl.frame(&mut fx.app, vec![Event::Text("table".into())]);
    fx.hl.frames(&mut fx.app, 3);
    fx.hl.frame(&mut fx.app, vec![key(egui::Key::Enter, true, egui::Modifiers::NONE)]);
    fx.hl.frames(&mut fx.app, 3);
    assert!(fx.editor().insert_keys_open() && said(&fx));
    let name = crate::i18n::tr("menu-table");
    // the last painted: the row of the list, not the toolbar above it
    let at = fx.hl.text.iter().rev().find(|(t, _)| *t == name).expect("the Table row").1;
    fx.hl.click(&mut fx.app, at + egui::Vec2::new(4.0, 6.0), PointerButton::Primary);
    assert!(fx.editor().insert_keys_open(), "a click on a grey row does nothing");
    assert_eq!(fx.text(), before);
}

// spec: KEY-016, KEY-090
#[test]
fn key_016_the_insert_button_shows_one_badge_the_lists_key_before_the_callout_menus() {
    let mut fx = Fx::new("badge-insert", "one two three\n");
    let button = fx.hl.find_label(&mut fx.app, "Insert");
    let at_button = |fx: &mut Fx| fx.badges(Modifiers::ALT).into_iter().filter(|(_, p)| button.expand(8.0).contains(*p)).map(|(t, _)| t).collect::<Vec<_>>();
    assert_eq!(at_button(&mut fx), vec!["\u{21e7}I".to_string()]);
    fx.app.keymap.set(crate::keys::Action::NoteCallout, crate::keys::Binding::parse("Alt+Z").unwrap()).unwrap();
    assert_eq!(at_button(&mut fx), vec!["\u{21e7}I".to_string()], "both have a key: one badge, the list's");
    fx.app.keymap.clear(crate::keys::Action::NoteInsertMenu);
    assert_eq!(at_button(&mut fx), vec!["Z".to_string()], "the callout menu's key when the list has none");
}

/// The buttons with an Alt key that the note view shows with the thesis bar and a history to go through; each must draw its badge.
const DRAWN_HERE: [crate::keys::Action; 30] = {
    use crate::keys::Action as A;
    [
        A::Back,
        A::Forward,
        A::SidebarLeft,
        A::SidebarRight,
        A::NoteBold,
        A::NoteItalic,
        A::NoteStrike,
        A::NoteBullet,
        A::NoteNumbered,
        A::NoteTask,
        A::NoteQuote,
        A::NoteHighlightColour,
        A::NoteFontColour,
        A::NoteHighlightPalette,
        A::NoteFontPalette,
        A::NoteHeading,
        A::NoteLinkMenu,
        A::NoteInsertMenu,
        A::NoteReading,
        A::NotePreview,
        A::NoteMenu,
        A::NoteNewTab,
        A::NoteCite,
        A::NoteReference,
        A::NoteLabel,
        A::NoteMarkers,
        A::NotePart,
        A::NoteCaptions,
        A::NoteFormula,
        A::RibbonSlot1,
    ]
};

// spec: KEY-016
#[test]
fn key_016_every_action_with_an_alt_key_has_a_badge_or_a_stated_reason_for_none() {
    use crate::keys::Action as A;
    // buttons a person can add to the toolbar (drawn like the others, `Look::badge`)
    let added = [A::NoteHighlight, A::NoteCode, A::NoteClear];
    // no button: entries of a menu (the key is written there), link and card commands
    let no_button = [
        A::NoteCodeBlock,
        A::NoteRule,
        A::NotePageBreak,
        A::NoteTable,
        A::NoteWikiLink,
        A::NoteWebLink,
        A::NoteEmbed,
        A::NoteCarousel,
        A::LinkDownload,
        A::LinkSize,
        A::LinkLocation,
        A::NoteFollowLink,
        A::BoardCardNextLane,
        A::BoardCardPrevLane,
    ];
    let linux = crate::keys::Keymap::from_overrides_for(&Default::default(), false);
    let listed: Vec<A> = DRAWN_HERE.iter().chain(&added).chain(&no_button).chain(&crate::mail::keys::BUTTON_KEYS).chain(&crate::keys::RIBBON_SLOTS).copied().collect();
    let missing: Vec<A> = crate::keys::defs().map(|d| d.action).filter(|a| linux.alt_badge(*a).is_some() && !listed.contains(a)).collect();
    assert!(missing.is_empty(), "give the button of each of these its badge (`Badges::paint`) and list it here, or say why it has none: {missing:?}");
}

// spec: KEY-016
#[test]
fn key_016_every_button_of_the_note_view_with_an_alt_key_shows_it_on_a_badge() {
    let mut fx = Fx::with_files("badge-every", "# Title\n\nbody\n", &[("Other.md", "# Title\n\nbody\n")]);
    fx.app.cfg.thesis_toolbar = true;
    // a place behind and one ahead, for Back and Forward
    fx.app.open(Path::new("Other.md"), false);
    fx.hl.frames(&mut fx.app, 2);
    fx.app.open(Path::new(NOTE), false);
    fx.hl.frames(&mut fx.app, 2);
    fx.alt_key(Key::ArrowLeft, "");
    fx.hl.frames(&mut fx.app, 3);
    // the cursor in a heading without a label: the Label button is on
    fx.select(2, 2);
    let texts: Vec<String> = fx.badges(Modifiers::ALT).into_iter().map(|(t, _)| t).collect();
    for a in DRAWN_HERE {
        let want = fx.app.keymap.alt_badge(a).unwrap();
        assert!(texts.contains(&want), "{a:?}: no badge {want}: {texts:?}");
    }
}

/// Where the box of the task indicator is: the smallest filled rectangle that holds its text (the text of the one task, or how
/// many run: a slow machine may still list a job of the start beside the held ones).
fn indicator_box(fx: &Fx, one: &str) -> egui::Rect {
    let (_, at) = fx.hl.text.iter().find(|(t, _)| t == one || t.ends_with(" tasks running")).cloned().unwrap_or_else(|| panic!("the indicator is painted: {:?}", fx.hl.text));
    fx.hl.rects.iter().map(|(r, _)| *r).filter(|r| r.contains(at) && r.width() < 600.0).min_by(|a, b| a.area().total_cmp(&b.area())).expect("the box of the indicator")
}

/// A held background task, listed at once.
fn hold(fx: &mut Fx, key: &'static str, label: &str) -> crate::busy::Task {
    let task = fx.app.busy.begin(crate::busy::Key::new(key), label).expect("the key is free");
    fx.hl.frames(&mut fx.app, 3);
    task
}

// spec: JOB-042
// the break: in layout.rs `panes_ui`, anchor the indicator of the single pane at `area.right_top()` again, without `below_bars`
#[test]
fn job_042_the_more_menu_opens_under_a_running_task_and_the_indicator_meets_no_button_of_the_toolbar() {
    let one = "Learning the words of the tags…";
    let buttons = [
        tip(Cmd::Bold),
        tip(Cmd::Italic),
        tip(Cmd::Strike),
        colour_tip(false, "#FFFF00"),
        "Highlight colours…".into(),
        colour_tip(true, "#E53E3E"),
        "Font colours…".into(),
        heading_tip(),
        tip(Cmd::Bullet),
        tip(Cmd::Numbered),
        tip(Cmd::Task),
        tip(Cmd::Quote),
        "Link to".into(),
        "Insert".into(),
        "More buttons".into(),
    ];
    for width in [1000.0, 1500.0] {
        for count in [1, 2] {
            let mut fx = Fx::new(&format!("ind-menu-{width}-{count}"), "one two three\n");
            fx.hl.set_size(egui::vec2(width, 900.0));
            let _first = hold(&mut fx, "test-first", one);
            let _second = (count == 2).then(|| hold(&mut fx, "test-second", "Syncing with git…"));
            let found: Vec<egui::Rect> = buttons.iter().filter_map(|label| fx.hl.try_label(&mut fx.app, label)).collect();
            assert!(found.len() > 2, "buttons of the toolbar were found: {found:?}");
            let shown = indicator_box(&fx, one);
            for button in &found {
                assert!(!shown.intersects(*button), "the indicator {shown:?} covers {button:?} ({width}, {count} tasks)");
            }
            fx.click("More buttons");
            assert!(fx.has(&tip(Cmd::Highlight)), "the menu opened ({width}, {count} tasks)");
            fx.hl.frame(&mut fx.app, vec![Event::PointerMoved(egui::pos2(5.0, 5.0))]);
            fx.hl.frames(&mut fx.app, 3);
            assert!(!fx.hl.text.iter().any(|(t, _)| t.ends_with(" s")), "the list of tasks was not pinned open ({width}, {count} tasks): {:?}", fx.hl.text);
        }
    }
}

// spec: JOB-042
// the break: in layout.rs `note_bars`, set `end = ui.cursor().min.y` right after `ui.add_space(2.0)`, so the space counts as a bar
#[test]
fn job_042_without_bars_over_the_text_the_indicator_is_where_it_is_over_any_view() {
    let one = "Syncing with git…";
    let mut fx = Fx::new("ind-nobars", "one two three\n");
    let _task = hold(&mut fx, "test-first", one);
    let with_toolbar = indicator_box(&fx, one).min.y;
    fx.app.cfg.format_toolbar = false;
    fx.hl.frames(&mut fx.app, 3);
    let toolbar_off = indicator_box(&fx, one).min.y;
    fx.app.cfg.format_toolbar = true;
    fx.app.tabbar.tabs[fx.app.tabbar.active].reading = true;
    fx.hl.frames(&mut fx.app, 3);
    let reading = indicator_box(&fx, one).min.y;
    fx.app.show_view(crate::app::View::Unlinked, false);
    fx.hl.frames(&mut fx.app, 3);
    let no_note = indicator_box(&fx, one).min.y;
    assert!((toolbar_off - no_note).abs() < 0.5, "toolbar off: {toolbar_off}, no note: {no_note}");
    assert!((reading - no_note).abs() < 0.5, "reading view: {reading}, no note: {no_note}");
    assert!(with_toolbar > no_note + 20.0, "below the toolbar: {with_toolbar}, no note: {no_note}");
}

// spec: JOB-042
// the break: in layout.rs `panes_ui`, anchor the indicator of the single pane at `area.right_top()` again, without `below_bars`
#[test]
fn job_042_the_indicator_is_below_the_find_bar_and_moves_in_the_frame_that_shows_the_toolbar() {
    let one = "Syncing with git…";
    let mut fx = Fx::new("ind-find", "one two three\n");
    let _task = hold(&mut fx, "test-first", one);
    let ctx = fx.hl.ctx().clone();
    let text = fx.text();
    fx.app.tabbar.tabs[fx.app.tabbar.active].editor.open_find(&ctx, &text);
    fx.hl.frames(&mut fx.app, 3);
    let field = fx.hl.ctx().read_response(crate::find_bar::field_id(fx.editor_id())).expect("the find field is drawn").rect;
    let shown = indicator_box(&fx, one);
    assert!(shown.min.y > field.max.y, "below the find bar: indicator {shown:?}, field {field:?}");

    let mut fx = Fx::new("ind-frame", "one two three\n");
    fx.app.cfg.format_toolbar = false;
    let _task = hold(&mut fx, "test-first", one);
    let without = indicator_box(&fx, one).min.y;
    fx.app.cfg.format_toolbar = true;
    fx.hl.frame(&mut fx.app, vec![]);
    let first = indicator_box(&fx, one).min.y;
    fx.hl.frames(&mut fx.app, 3);
    let later = indicator_box(&fx, one).min.y;
    assert!(later > without + 20.0, "below the toolbar: {later}, without it: {without}");
    assert!((first - later).abs() < 0.5, "at its place in the first frame: {first}, later {later}");
}

// The place of an insert from a dialog when the note changed while the dialog was open (EDIT-506, #1969)

const FORMULA_GONE: &str = "formula-place-gone";
const THESIS_GONE: &str = "thesis-place-gone";

impl Fx {
    /// The properties grow while a dialog is open: the autosave, freed and due on the held clock, saves the note and stamps it.
    fn autosave_stamps(&mut self) {
        let before = self.text();
        self._tree = None;
        let doc = self.app.notes.get_mut(Path::new(NOTE)).unwrap();
        (doc.dirty, doc.last_edit) = (true, crate::scheduler::now());
        crate::scheduler::advance(std::time::Duration::from_secs(4000));
        self.hl.frames(&mut self.app, 3);
        assert_ne!(self.text(), before, "the save stamped the properties");
        assert!(self.text().starts_with("---\n"), "{}", self.text());
    }

    /// Click the entry of the open context menu with this message.
    fn menu_entry(&mut self, key: &str) {
        let label = crate::i18n::tr(key);
        let (_, at) = self.hl.text.iter().rev().find(|(t, _)| *t == label).cloned().unwrap_or_else(|| panic!("no {label:?} in the menu"));
        self.hl.click(&mut self.app, at + egui::Vec2::new(4.0, 6.0), PointerButton::Primary);
    }

    /// The reason the open dialog of the thesis bar gives for having changed nothing.
    fn thesis_error(&self) -> Option<String> {
        match &self.app.modal {
            Some(crate::app::Modal::Thesis(d)) => d.error.clone(),
            _ => panic!("the dialog of the thesis bar is not open"),
        }
    }

    /// The formula builder on the cursor in front of `marker`, with `tex` typed into it.
    fn formula_before(&mut self, marker: &str, tex: &str) {
        self.app.cfg.thesis_toolbar = true;
        self.hl.frames(&mut self.app, 3);
        self.open_builder_before(marker);
        self.type_tex(tex);
    }

    /// The Insert was refused: the dialog is open with the typed formula and says why, and the note is `note`.
    fn assert_refused(&mut self, tex: &str, why: &str, note: &str) {
        self.click("Insert as LaTeX");
        assert_eq!(self.builder().error.as_deref(), Some(crate::i18n::tr(why).as_str()));
        assert_eq!(self.builder().tex, tex, "the typed formula is kept");
        assert_eq!(self.text(), note, "nothing was written");
    }
}

// spec: EDIT-506
// Break: let `formula_answer` insert at the place of the dialog, without `follow`, and the formula lands in the properties.
#[test]
fn edit_506_a_formula_from_the_menu_goes_below_the_paragraph_after_a_save_stamped_the_properties() {
    let _day = crate::time::pin_now(1_798_761_600);
    let mut fx = Fx::new("place-menu", "");
    fx.select(0, 0);
    fx.type_text("A paragraph.");
    fx.press(egui::Key::Enter, NONE);
    fx.press(egui::Key::Enter, NONE);
    assert_eq!(fx.text(), "A paragraph.\n\n");
    let (_, text_at) = fx.hl.text.iter().find(|(t, _)| t.starts_with("A paragraph.")).cloned().expect("the note text is painted");
    fx.hl.click(&mut fx.app, text_at + egui::Vec2::new(4.0, 120.0), PointerButton::Secondary);
    fx.menu_entry("menu-insert");
    fx.menu_entry("menu-formula");
    fx.autosave_stamps();
    fx.type_tex("x^2");
    let before = fx.text();
    fx.click("Insert as LaTeX");
    assert!(fx.app.modal.is_none());
    assert_eq!(crate::note_props::unstamped(&fx.text()), "A paragraph.\n\n$x^2$");
    assert_eq!(fx.one_undo(), before, "one undo step, back to the exact text");
}

// spec: EDIT-506
// Break: in `paste_in::place_sure` compare the whole texts, not the bodies: byte 0 stays byte 0, in front of the new properties.
#[test]
fn edit_506_a_formula_at_the_start_of_a_note_without_properties_goes_below_the_new_ones() {
    let mut fx = Fx::new("place-start", "Energy here\n");
    fx.formula_before("Energy", "x");
    fx.autosave_stamps();
    let before = fx.text();
    fx.click("Insert as LaTeX");
    assert_eq!(crate::note_props::unstamped(&fx.text()), "$x$Energy here\n");
    assert_eq!(fx.one_undo(), before);
}

// spec: EDIT-506
// Break: let `follow` leave the `tex` range where it was: the edit changes bytes of the properties.
#[test]
fn edit_506_editing_a_formula_changes_its_tex_alone_after_the_properties_grew() {
    let mut fx = Fx::new("place-edit", "a $y$ b\n");
    fx.formula_before("y$", "z");
    fx.autosave_stamps();
    let before = fx.text();
    fx.click("Insert as LaTeX");
    assert_eq!(fx.text(), before.replace("$y$", "$z$"), "no other byte changed");
    assert_eq!(fx.one_undo(), before);
}

// spec: EDIT-506
// Break: let `follow` keep the old cursor: the formula lands in the line that came in above.
#[test]
fn edit_506_a_change_above_the_place_moves_the_insert_with_it() {
    let mut fx = Fx::new("place-above", "one\n\nsee here\n");
    fx.formula_before("here", "x");
    fx.set_text("added above\n\none\n\nsee here\n");
    fx.click("Insert as LaTeX");
    assert_eq!(fx.text(), "added above\n\none\n\nsee $x$here\n");
}

// spec: EDIT-506
// Break: let `place_sure` count the common start and end where they overlap: the dialog closes and writes.
#[test]
fn edit_506_the_same_text_twice_is_not_sure_and_writes_nothing() {
    let mut fx = Fx::new("place-twice", "see here\n");
    fx.formula_before("here", "x");
    fx.set_text("see here\nsee here\n");
    fx.assert_refused("x", FORMULA_GONE, "see here\nsee here\n");
}

// spec: EDIT-506
// Break: fall back to the end of the selection or the cursor when `follow` gives none: the note changes.
#[test]
fn edit_506_a_place_that_was_deleted_or_rewritten_writes_nothing() {
    let mut fx = Fx::new("place-deleted", "one\n\nsee here\n\ntwo\n");
    fx.formula_before("here", "x");
    fx.set_text("one\n\ntwo\n");
    fx.assert_refused("x", FORMULA_GONE, "one\n\ntwo\n");
    let mut fx = Fx::new("place-rewritten", "a $y$ b\n");
    fx.formula_before("y$", "z");
    fx.set_text("a $w$ b\n");
    fx.assert_refused("z", FORMULA_GONE, "a $w$ b\n");
}

// spec: EDIT-506
// Break: let `place_sure` give a place in the front matter: the formula is written into the properties.
#[test]
fn edit_506_nothing_is_inserted_into_the_properties() {
    let note = "---\na: b\n---\ntext\n";
    let mut fx = Fx::new("place-props", note);
    fx.formula_before("b\n", "x");
    fx.assert_refused("x", "place-in-properties", note);
}

// spec: EDIT-506
// Break: give `thesis_answer` the dialog's `at` as it is: the key lands in the properties.
#[test]
fn edit_506_a_citation_keeps_its_place_and_is_refused_when_it_is_not_sure() {
    let note = "---\nbibliography: refs.bib\n---\nAs shown by  today.\n";
    let mut fx = Fx::with_files("place-cite", note, &[("refs.bib", BIB)]);
    fx.read_bibliography();
    fx.put_cursor_before(" today");
    fx.click(CITE);
    fx.autosave_stamps();
    fx.type_text("lamp");
    let before = fx.text();
    fx.press(egui::Key::Enter, NONE);
    assert!(fx.app.modal.is_none());
    assert_eq!(crate::note_props::unstamped(&fx.text()), "---\nbibliography: refs.bib\n---\nAs shown by [@lamport1994] today.\n");
    assert_eq!(fx.one_undo(), before);
    fx.set_text(note);
    fx.put_cursor_before(" today");
    fx.click(CITE);
    let twice = format!("{note}As shown by  today.\n");
    fx.set_text(&twice);
    fx.press(egui::Key::Enter, NONE);
    assert_eq!(fx.thesis_error(), Some(crate::i18n::tr(THESIS_GONE)), "the dialog stays open and says why");
    assert_eq!(fx.text(), twice);
}

// spec: EDIT-506
// Break: let `panels` close the dialog on a refusal, or `thesis_answer` use the old place.
#[test]
fn edit_506_a_reference_keeps_its_place_and_is_refused_when_the_place_is_gone() {
    let note = "---\nfloat-numbering: continuous\n---\n![[plot.png|Results of run 2]]{#fig:results}\n\nSee  here.\n";
    let mut fx = Fx::new("place-reference", note);
    fx.put_cursor_before(" here");
    fx.click(REFERENCE);
    fx.autosave_stamps();
    let before = fx.text();
    fx.press(egui::Key::Enter, NONE);
    assert!(fx.text().contains("See @fig:results here."), "{}", fx.text());
    assert_eq!(fx.one_undo(), before);
    fx.set_text(note);
    fx.put_cursor_before(" here");
    fx.click(REFERENCE);
    let gone = note.replace("See  here.\n", "Gone.\n");
    fx.set_text(&gone);
    fx.press(egui::Key::Enter, NONE);
    assert_eq!(fx.thesis_error(), Some(crate::i18n::tr(THESIS_GONE)));
    assert_eq!(fx.text(), gone);
}

// spec: EDIT-506
// Break: give `thesis_answer` the dialog's `at` as it is: the label is not written to the embed.
#[test]
fn edit_506_a_label_keeps_its_place_and_is_refused_when_the_place_is_gone() {
    let note = "---\nfloat-numbering: continuous\n---\n![[plot.png|Results of run 2]]\n\nText.\n";
    let mut fx = Fx::new("place-label", note);
    fx.put_cursor_before("plot.png");
    fx.click(LABEL);
    fx.autosave_stamps();
    let before = fx.text();
    fx.press(egui::Key::Enter, NONE);
    assert_eq!(fx.text(), before.replace("run 2]]", "run 2]]{#fig:results-of-run-2}"));
    assert_eq!(fx.one_undo(), before);
    fx.set_text(note);
    fx.put_cursor_before("plot.png");
    fx.click(LABEL);
    let gone = note.replace("![[plot.png|Results of run 2]]\n\n", "");
    fx.set_text(&gone);
    fx.press(egui::Key::Enter, NONE);
    assert_eq!(fx.thesis_error(), Some(crate::i18n::tr(THESIS_GONE)));
    assert_eq!(fx.text(), gone);
}

// spec: EDIT-506
// Break: let `place_sure` count the common end where it overlaps the common start: the formula that is left is changed.
#[test]
fn edit_506_one_of_two_equal_formulas_deleted_writes_nothing() {
    let mut fx = Fx::new("place-one-of-two", "see $y$ b\nsee $y$ b\n");
    fx.app.cfg.thesis_toolbar = true;
    fx.hl.frames(&mut fx.app, 3);
    let second = fx.text().rfind("y$").unwrap();
    fx.select(second, second);
    fx.click(FORMULA);
    fx.type_tex("z");
    fx.set_text("see $y$ b\n");
    fx.assert_refused("z", FORMULA_GONE, "see $y$ b\n");
}

// spec: EDIT-506
// Break: let `place_after_dialog` leave out `vim.reset`: vim's cursor stays where it was.
#[test]
fn edit_506_the_vim_cursor_stands_at_an_insert_from_a_dialog() {
    let mut fx = Fx::new("place-vim", "Energy here\n");
    fx.app.cfg.vim_mode = true;
    fx.formula_before("here", "x");
    fx.click("Insert as LaTeX");
    assert_eq!(fx.text(), "Energy $x$here\n");
    let (active, ctx, text) = (fx.app.tabbar.active, fx.hl.ctx().clone(), fx.text());
    let editor = &mut fx.app.tabbar.tabs[active].editor;
    assert_eq!((editor.vim.mode, editor.vim.cursor), (crate::vim::Mode::Normal, 10), "behind the formula");
    // the editor alone, before a frame could move vim's cursor after the text box
    editor.place_after_dialog(&ctx, &text, 7..10);
    assert_eq!(editor.vim.cursor, 7, "at the start of what was put in");
}

impl Fx {
    /// The formula builder on the end of the cell "one two" of [`CELLS`], with `x^2` typed into it.
    fn formula_in_cell(tag: &str) -> Fx {
        let mut fx = Fx::table(tag);
        fx.app.cfg.thesis_toolbar = true;
        fx.hl.frames(&mut fx.app, 3);
        fx.edit_cell("one two");
        fx.select_in_cell(7, 7);
        fx.click(FORMULA);
        fx.type_tex("x^2");
        fx
    }
}

// spec: EDIT-506, EDIT-150
// Break: look for the table at its old bytes in the note as it is now, without `place_sure`: the stamped properties move it and the insert is refused.
#[test]
fn edit_506_a_formula_goes_into_the_same_cell_after_a_save_stamped_the_properties() {
    let _day = crate::time::pin_now(1_798_761_600);
    let mut fx = Fx::formula_in_cell("place-cell-stamp");
    fx.autosave_stamps();
    let expected = fx.text().replace("| one two |", "| one two$x^2$ |");
    fx.click("Insert as LaTeX");
    assert!(fx.app.modal.is_none(), "inserted");
    assert_eq!(fx.text(), expected);
}

// spec: EDIT-506
// Break: write the cell by the table's number without comparing anything: the formula lands in the new table.
#[test]
fn edit_506_a_table_put_in_above_refuses_the_formula_of_a_cell() {
    let mut fx = Fx::formula_in_cell("place-cell-table-above");
    let now = "before\n\n| C |\n|---|\n| y |\n\n| A | B |\n|---|---|\n| one two | x |\n";
    fx.set_text(now);
    fx.assert_refused("x^2", FORMULA_GONE, now);
}

// spec: EDIT-506
// Break: write the cell by its row and column without comparing anything: the row put in gets the formula.
#[test]
fn edit_506_a_row_put_in_above_refuses_the_formula_of_a_cell() {
    let mut fx = Fx::formula_in_cell("place-cell-row-above");
    let now = "before\n\n| A | B |\n|---|---|\n| new | y |\n| one two | x |\n";
    fx.set_text(now);
    fx.assert_refused("x^2", FORMULA_GONE, now);
}

const TWO_ROWS: &str = "before\n\n| A | B |\n|---|---|\n| one two | x |\n| 3 | 4 |\n\nafter\n";
const ONE_TABLE: &str = "| A | B |\n|---|---|\n| one two | x |\n";

impl Fx {
    /// The cell "one two" of a table with text behind it is edited and "!" typed into it.
    fn typed_into_cell(tag: &str) -> Fx {
        let mut fx = Fx::table(tag);
        fx.set_text("before\n\n| A | B |\n|---|---|\n| one two | x |\n\nafter\n");
        fx.edit_cell("one two");
        fx.type_text("!");
        assert!(fx.text().contains("| one two! |"), "{}", fx.text());
        fx
    }

    fn told(&self, what: &str) -> bool {
        self.app.toasts.iter().any(|(t, _)| t.contains(what))
    }

    /// The editing ended with the message, and keys typed now change nothing.
    fn assert_editing_ended(&mut self, note: &str) {
        assert!(self.editor().editing_cell().is_none(), "the editing ended");
        assert!(self.told(&crate::i18n::tr("table-changed-ended")), "{:?}", self.app.toasts);
        assert!(!self.has_focus(), "the text box does not get the keyboard");
        self.type_text("z");
        self.type_text("y");
        assert_eq!(self.text(), note);
    }
}

// spec: EDIT-512
// Break: do not call `grid_follow`: the next key writes the cell's text into the row that was put in.
#[test]
fn edit_512_a_row_put_in_above_by_another_program_ends_the_editing_of_the_cell() {
    let _day = crate::time::pin_now(1_798_761_600);
    let mut fx = Fx::table("grid-follow-row");
    fx.autosave_stamps();
    fx.edit_cell("one two");
    let now = fx.text().replace("| one two |", "| new | y |\n| one two |");
    std::fs::write(fx.dir.join(NOTE), &now).unwrap();
    fx.app.rescan();
    fx.hl.frames(&mut fx.app, 3);
    assert_eq!(fx.text(), now, "the note was read again");
    fx.assert_editing_ended(&now);
}

// spec: EDIT-512
// Break: drop the editing whenever the note changed, or keep the old number of the table: the typing stops, or goes into the new table.
#[test]
fn edit_512_a_table_put_in_above_moves_the_editing_along() {
    let mut fx = Fx::table("grid-follow-table-above");
    fx.edit_cell("one two");
    fx.type_text("!");
    let now = format!("| C |\n|---|\n| q |\n\n{}", fx.text());
    fx.set_text(&now);
    fx.type_text("?");
    assert_eq!(fx.text(), now.replace("| one two! |", "| one two!? |"));
    assert!(fx.editor().editing_cell().is_some() && fx.app.toasts.is_empty(), "{:?}", fx.app.toasts);
}

// spec: EDIT-512
// Break: go on with the cell's row and column when its table is not found unchanged: the row below gets the text.
// Break: leave the `let_keyboard_go` check out of `keyboard_guard`: the text box gets the keyboard.
#[test]
fn edit_512_a_deleted_row_ends_the_editing_and_nothing_is_written() {
    let mut fx = Fx::table("grid-follow-row-deleted");
    fx.set_text(TWO_ROWS);
    fx.edit_cell("one two");
    let now = TWO_ROWS.replace("| one two | x |\n", "");
    fx.set_text(&now);
    fx.assert_editing_ended(&now);
}

// spec: NAV-037, EDIT-512
// Break: keep `let_go` valid for good: the keyboard that vanishes later stays nowhere.
#[test]
fn nav_037_a_later_loss_of_the_keyboard_still_goes_to_the_note() {
    let mut fx = Fx::table("grid-follow-later-loss");
    fx.set_text(TWO_ROWS);
    fx.edit_cell("one two");
    fx.set_text(&TWO_ROWS.replace("| one two | x |\n", ""));
    assert!(!fx.has_focus(), "the dropped cell leaves the keyboard nowhere");
    // a widget that is never drawn takes the keyboard and loses it again
    fx.hl.ctx().memory_mut(|m| m.request_focus(egui::Id::unique("gone")));
    fx.hl.frames(&mut fx.app, 4);
    assert!(fx.has_focus(), "the guard gives the keyboard to the note");
}

// spec: EDIT-512
// Break: take the first table with the same bytes: the copy gets the text, which nobody can tell from the edited one.
#[test]
fn edit_512_a_second_copy_of_the_table_ends_the_editing() {
    let mut fx = Fx::table("grid-follow-twice");
    fx.edit_cell("one two");
    let now = format!("before\n\n{ONE_TABLE}\n{ONE_TABLE}");
    fx.set_text(&now);
    fx.assert_editing_ended(&now);
}

// spec: EDIT-512
// Break: end the editing whenever the note changed: a change elsewhere, or the save's properties, stops the typing.
#[test]
fn edit_512_changes_elsewhere_and_a_save_leave_the_editing_alone() {
    let _day = crate::time::pin_now(1_798_761_600);
    let mut fx = Fx::typed_into_cell("grid-follow-elsewhere");
    let now = fx.text().replace("before", "first\n\nbefore");
    fx.set_text(&now);
    fx.type_text("?");
    let now = fx.text().replace("after", "after all");
    fx.set_text(&now);
    fx.type_text("1");
    fx.autosave_stamps();
    fx.type_text("2");
    assert!(fx.text().contains("| one two!?12 | x |"), "{}", fx.text());
    assert!(fx.text().contains("first\n\nbefore") && fx.text().contains("after all"), "{}", fx.text());
    assert!(fx.editor().editing_cell().is_some() && fx.app.toasts.is_empty(), "{:?}", fx.app.toasts);
}

// spec: EDIT-512
// Break: drop the pending change without naming its text, or write it: the typed text is lost, or lands in the new row.
#[test]
fn edit_512_a_key_typed_as_the_change_comes_is_named_and_not_written() {
    let mut fx = Fx::typed_into_cell("grid-follow-same-frame");
    let now = fx.text().replace("| one two! |", "| new | y |\n| one two! |");
    fx.hl.frame(&mut fx.app, vec![Event::Text("?".into())]);
    assert!(!fx.text().contains('?'), "the text is not written yet");
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().text = (now.clone()).into();
    fx.hl.frames(&mut fx.app, 3);
    assert_eq!(fx.text(), now);
    assert!(fx.editor().editing_cell().is_none());
    assert!(fx.told("not written") && fx.told("one two!?"), "{:?}", fx.app.toasts);
}

// spec: EDIT-512, EDIT-021
// Break: leave `before` of the editing as it was: one undo takes the change of the other program back with the typing.
#[test]
fn edit_512_undo_takes_the_typing_back_and_keeps_the_change_from_outside() {
    let mut fx = Fx::typed_into_cell("grid-follow-undo");
    let outside = fx.text().replace("before", "first\n\nbefore");
    fx.set_text(&outside);
    fx.type_text("?");
    fx.hl.frame(&mut fx.app, vec![ESC]);
    fx.hl.frames(&mut fx.app, 3);
    assert!(fx.text().contains("| one two!? |"), "{}", fx.text());
    let mut text = fx.text();
    fx.app.undo.of(&PathBuf::from(NOTE)).undo(&mut text);
    assert_eq!(text, outside);
}

// spec: EDIT-512, EDIT-506
// Break: compare with the drawn note and not with the one the app wrote: the formula looks like a change from outside and ends the editing.
#[test]
fn edit_512_a_formula_the_app_writes_into_the_edited_cell_is_no_change_from_outside() {
    let mut fx = Fx::table("grid-follow-formula");
    fx.edit_cell("one two");
    let before = fx.text();
    let after = before.replace("| one two |", "| one two$x^2$ |");
    let cell = "one two$x^2$";
    let ctx = fx.hl.ctx().clone();
    let tab = &mut fx.app.tabbar.tabs[fx.app.tabbar.active];
    assert!(tab.editor.edits_cell(Path::new(NOTE), &before, (0, 1, 0)));
    tab.editor.insert_formula_in_cell(&ctx, (0, 1, 0), (cell, cell.len()), (&before, &after));
    fx.set_text(&after);
    fx.type_text("z");
    assert_eq!(fx.text(), after.replace("$x^2$ |", "$x^2$z |"));
    assert!(fx.app.toasts.is_empty(), "{:?}", fx.app.toasts);
}

// spec: EDIT-512, EDIT-025
// Break: apply the button's change to the table with its number: the row of a table that changed meanwhile is deleted.
#[test]
fn edit_512_a_table_button_does_nothing_when_the_table_changed_before_it_was_done() {
    let mut fx = Fx::table("grid-follow-button");
    fx.set_text(TWO_ROWS);
    let (_, at) = fx.hl.text.iter().find(|(t, _)| t == "3").cloned().expect("the row is painted");
    let at = at + egui::Vec2::new(4.0, 6.0);
    fx.hl.frame(&mut fx.app, vec![Event::PointerMoved(at)]);
    fx.hl.frames(&mut fx.app, 2);
    let buttons = fx.hl.ctx().data(|d| d.get_temp::<Vec<(String, egui::Rect)>>(fx.editor_id().with("table-buttons"))).unwrap_or_default();
    let button = buttons.iter().find(|(n, _)| n == "delete-row").expect("the button is shown").1.center();
    let press = |pressed| vec![Event::PointerMoved(button), Event::PointerButton { pos: button, button: PointerButton::Primary, pressed, modifiers: NONE }];
    fx.hl.frame(&mut fx.app, vec![Event::PointerMoved(button)]);
    fx.hl.frame(&mut fx.app, press(true));
    fx.hl.frame(&mut fx.app, press(false));
    assert_eq!(fx.text(), TWO_ROWS, "the change is done by the next frame");
    let now = TWO_ROWS.replace("| 3 | 4 |", "| new | y |\n| 3 | 4 |");
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().text = (now.clone()).into();
    fx.hl.frames(&mut fx.app, 3);
    assert_eq!(fx.text(), now);
    assert!(fx.told(&crate::i18n::tr("table-changed-nothing")), "{:?}", fx.app.toasts);
}

const OTHER: &str = "Other.md";
const OTHER_TEXT: &str = "other\n\n| C | D |\n|---|---|\n| one two | y |\n";

impl Fx {
    /// [`Fx::typed_into_cell`], with a second note that has a table too.
    fn typed_beside_another_note(tag: &str) -> Fx {
        let mut fx = Fx::with_files(tag, CELLS, &[(OTHER, OTHER_TEXT)]);
        fx.app.cfg.live_preview = true;
        fx.hl.frames(&mut fx.app, 4);
        fx.edit_cell("one two");
        fx.type_text("!");
        assert!(fx.text().contains("| one two! |"), "{}", fx.text());
        fx
    }

    /// Open the other note in the same tab, as what asks for the keyboard does, and see that it is left as it is.
    fn open_other(&mut self) {
        self.app.open_new_note(Path::new(OTHER), false);
        self.hl.frames(&mut self.app, 4);
        assert!(self.editor().editing_cell().is_none(), "no cell is edited");
        assert!(self.has_focus(), "the text box has the keyboard");
        assert_eq!(self.app.notes.get(Path::new(OTHER)).unwrap().text.as_str(), OTHER_TEXT);
    }
}

// spec: EDIT-512, EDIT-021
// Break: treat another note as a change from outside: a message that is not true, and the keyboard the note asked for is taken away.
#[test]
fn edit_512_another_note_in_the_tab_ends_the_editing_without_a_word_and_keeps_the_keyboard() {
    let mut fx = Fx::typed_beside_another_note("grid-follow-other");
    fx.open_other();
    assert!(fx.app.toasts.is_empty(), "{:?}", fx.app.toasts);
    let mut text = fx.text();
    fx.app.undo.of(&PathBuf::from(NOTE)).undo(&mut text);
    assert_eq!(text, CELLS);
}

// spec: EDIT-512
// Break: drop what was not written without a word, or write it: the key is lost unnoticed, or lands in the other note's table.
#[test]
fn edit_512_a_key_typed_as_another_note_opens_is_named_and_not_written() {
    let mut fx = Fx::typed_beside_another_note("grid-follow-other-key");
    fx.hl.frame(&mut fx.app, vec![Event::Text("?".into())]);
    fx.open_other();
    assert!(!fx.text().contains('?'), "{}", fx.text());
    let said = crate::i18n::tr_args("table-left-typed", &[("text", "one two!?")]);
    assert!(fx.told(&said), "{:?}", fx.app.toasts);
}

// spec: EDIT-512
// Break: do not tell the editor of the rename: the renamed note counts as another one and the editing ends.
#[test]
fn edit_512_a_rename_of_the_note_leaves_the_editing_alone() {
    let mut fx = Fx::table("grid-follow-rename");
    fx.edit_cell("one two");
    fx.type_text("!");
    fx._tree = None;
    fx.app.rename(Path::new(NOTE), "Renamed").unwrap();
    fx.hl.frames(&mut fx.app, 3);
    fx.type_text("?");
    let text = fx.app.notes.get(Path::new("Renamed.md")).unwrap().text.clone();
    assert!(text.contains("| one two!? | x |"), "{}", text.as_str());
    assert!(fx.editor().editing_cell().is_some() && !fx.told(&crate::i18n::tr("table-changed-ended")), "{:?}", fx.app.toasts);
}
