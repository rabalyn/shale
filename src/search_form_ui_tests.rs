//! The filter form (QUERY-021…QUERY-027) in the two windows that have it, the picker (`Space f g`)
//! and the sidebar search, driven in the whole window with real clicks and key presses.

use crate::app::{LeftPanel, Modal, Options, ShaleApp};
use crate::picker::{Picker, Source};
use crate::ui_test_support::Headless;
use eframe::egui::{accesskit::Role, Event, Key, Modifiers, PointerButton, Pos2, Rect};

const CTRL_SHIFT: Modifiers = Modifiers { alt: false, ctrl: true, shift: true, mac_cmd: false, command: true };

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

impl W {
    /// A vault: A is doing and has the tag, B is done, C has neither.
    fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("form-{tag}"));
        std::fs::write(dir.join("A.md"), "---\nstatus: doing\n---\nbanana #todo\n").unwrap();
        std::fs::write(dir.join("B.md"), "---\nstatus: done\n---\nbanana split\n").unwrap();
        std::fs::write(dir.join("C.md"), "cherry\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        // these tests drive the Linux/Windows defaults; macOS has other keys for six actions (KEY-019)
        app.keymap = crate::keys::Keymap::from_overrides_for(&app.cfg.keybindings, false);
        let mut w = W { app, hl: Headless::new(), _dir: dir };
        w.hl.settle(&mut w.app);
        w
    }

    /// The same vault with the left sidebar at its narrowest width, at a zoom.
    fn narrow(tag: &str, zoom: f32) -> W {
        let mut w = W::new(tag);
        w.hl.ctx().set_zoom_factor(zoom);
        w.hl.set_size(eframe::egui::Vec2::new(1500.0 / zoom, 2400.0));
        w.app.cfg.widths.left_sidebar_width = Some(170);
        w.hl.ctx().memory_mut(|m| m.data.clear());
        w.hl.frames(&mut w.app, 3);
        w
    }

    fn open_picker(&mut self) {
        self.app.modal = Some(Modal::Picker(Picker::new(Source::Everything)));
        self.hl.frames(&mut self.app, 3);
    }

    fn picker(&self) -> &Picker {
        match &self.app.modal {
            Some(Modal::Picker(p)) => p,
            _ => panic!("the picker is not open"),
        }
    }

    fn open_sidebar(&mut self) {
        self.app.side.left = LeftPanel::Search;
        self.app.search.focus = true;
        self.hl.frames(&mut self.app, 3);
    }

    /// The accessible widgets on screen: role, text, place.
    fn nodes(&mut self) -> Vec<(Role, String, Rect)> {
        self.hl.ctx().enable_accesskit();
        let mut out = self.hl.frame(&mut self.app, vec![]);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        tree.nodes
            .iter()
            .filter_map(|(_, n)| {
                let b = n.bounds()?;
                Some((n.role(), n.label().or_else(|| n.value()).unwrap_or_default().to_string(), Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32))))
            })
            .collect()
    }

    fn all(&mut self, label: &str) -> Vec<Rect> {
        let mut v: Vec<Rect> = self.nodes().into_iter().filter(|n| n.1 == label).map(|n| n.2).collect();
        v.sort_by(|a, b| a.min.y.total_cmp(&b.min.y).then(a.min.x.total_cmp(&b.min.x)));
        v
    }

    fn has(&mut self, label: &str) -> bool {
        !self.all(label).is_empty()
    }

    fn says(&mut self, text: &str) -> bool {
        self.nodes().iter().any(|n| n.1.contains(text))
    }

    fn click(&mut self, label: &str) {
        let r = *self.all(label).first().unwrap_or_else(|| panic!("no {label:?} on screen"));
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
    }

    fn pick(&mut self, menu: &str, item: &str) {
        self.click(menu);
        self.click(item);
    }

    /// Adds a filter through "+ Add filter". The search of the filter before runs on another thread; when it starts or ends
    /// the form moves and an open menu closes, so the menu is opened again until the row is there.
    fn add_filter(&mut self, item: &str) {
        let rows = self.app.search.form.rows().1.len();
        crate::ui_test_support::poll_until(item, || {
            if !self.has(item) {
                self.click("+ Add filter");
            }
            if let Some(r) = self.all(item).first() {
                self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
            }
            self.app.search.form.rows().1.len() > rows
        });
    }

    /// The text boxes, top to bottom.
    fn edits(&mut self) -> Vec<Rect> {
        let mut v: Vec<Rect> = self.nodes().into_iter().filter(|n| n.0 == Role::TextInput).map(|n| n.2).collect();
        v.sort_by(|a, b| a.min.y.total_cmp(&b.min.y).then(a.min.x.total_cmp(&b.min.x)));
        v
    }

    /// Click into the text box on the row of `label` and type.
    fn type_in_row(&mut self, label: &str, text: &str) {
        let row = self.all(label)[0];
        // (the field nearest to the label, next to it or under it when a narrow window wraps the row)
        let field = self.edits().into_iter().filter(|e| e.min.y > row.min.y - 6.0).min_by(|a, b| a.center().distance(row.center()).total_cmp(&b.center().distance(row.center()))).unwrap_or_else(|| panic!("no field on the row {label:?}"));
        self.hl.click(&mut self.app, field.center(), PointerButton::Primary);
        self.hl.frame(&mut self.app, vec![Event::Text(text.to_string())]);
        self.hl.frames(&mut self.app, 2);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.hl.frames(&mut self.app, 2);
    }

    /// Wait until `done` holds, frame by frame (the debounced query of NAV-024 is only handed to
    /// the worker by a frame after the debounce, so waiting for the worker is not enough, #659).
    fn settle_until(&mut self, what: &str, done: impl Fn(&mut W) -> bool) {
        self.hl.settle(&mut self.app);
        crate::ui_test_support::poll_until(what, || {
            self.hl.frame(&mut self.app, vec![]);
            done(self)
        });
        self.hl.settle(&mut self.app);
    }

    fn picker_titles(&self) -> Vec<String> {
        let mut t: Vec<String> = self.picker().listed().iter().map(|h| h.title.clone()).collect();
        t.sort();
        t.dedup();
        t
    }
}

// spec: QUERY-027
#[test]
fn query_027_the_picker_is_one_text_box_and_the_form_is_behind_a_gear_button() {
    let mut w = W::new("picker-gear");
    let others = w.edits().len();
    w.open_picker();
    assert_eq!(w.edits().len(), others + 1, "one text box in the window");
    assert!(w.has("⚙") && !w.has("All of") && !w.has("Advanced"), "the form is behind the gear");
    w.click("⚙");
    assert!(w.picker().form_open);
    assert!(w.has("All of") && w.has("Any of") && w.has("+ Add filter") && w.has("Advanced"));
    assert_eq!(w.edits().len(), others + 1, "still one text box: the form has rows, not boxes, until a filter is added");
    w.click("⚙");
    assert!(!w.picker().form_open && !w.has("All of"), "the gear closes it again");
    // the file-name picker has no query language, so no gear
    w.app.modal = Some(Modal::Picker(Picker::new(Source::FileNames)));
    w.hl.frames(&mut w.app, 3);
    assert!(!w.has("⚙"));
}

// spec: QUERY-027, QUERY-021
#[test]
fn query_027_the_rows_of_the_form_write_the_query_of_the_picker_and_search_at_once() {
    let mut w = W::new("picker-rows");
    w.open_picker();
    w.click("⚙");
    w.pick("+ Add filter", "tag is");
    w.type_in_row("tag is", "todo");
    assert_eq!(w.picker().query, "#todo");
    w.hl.settle(&mut w.app);
    assert_eq!(w.picker_titles(), ["A"], "the search ran for the text the form wrote, without waiting for the typing");
    // not: every note but A
    w.click("not");
    assert_eq!(w.picker().query, "NOT #todo");
    w.hl.settle(&mut w.app);
    assert_eq!(w.picker_titles(), ["B", "C"]);
    // a second row, All of: notes without the tag that are done
    w.pick("+ Add filter", "property is");
    w.type_in_row("property is", "status");
    let value = w.all("property is")[0];
    let field = w.edits().into_iter().filter(|e| (e.center().y - value.center().y).abs() < 12.0).nth(1).expect("the value field");
    w.hl.click(&mut w.app, field.center(), PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![Event::Text("done".into())]);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.picker().query, "NOT #todo AND status:done");
    w.hl.settle(&mut w.app);
    assert_eq!(w.picker_titles(), ["B"]);
    // Any of: one of them
    w.click("Any of");
    assert_eq!(w.picker().query, "NOT #todo OR status:done");
    w.hl.settle(&mut w.app);
    assert_eq!(w.picker_titles(), ["B", "C"]);
}

// spec: QUERY-027, QUERY-025
#[test]
fn query_027_what_is_typed_in_the_box_fills_the_form() {
    let mut w = W::new("picker-typed");
    w.open_picker();
    w.click("⚙");
    w.app.modal = match w.app.modal.take() {
        Some(Modal::Picker(mut p)) => {
            p.query = "#todo OR status:done".into();
            Some(Modal::Picker(p))
        }
        m => m,
    };
    w.hl.frames(&mut w.app, 3);
    let (mode, rows) = w.picker().form.rows();
    assert_eq!((mode, rows.len()), (crate::search_form::Mode::Any, 2));
    assert!(w.has("tag is") && w.has("property is"));
    // a query that is more than one level is shown as it is: too complex, nothing written
    w.app.modal = match w.app.modal.take() {
        Some(Modal::Picker(mut p)) => {
            p.query = "(#todo OR status:done) AND banana".into();
            Some(Modal::Picker(p))
        }
        m => m,
    };
    w.hl.frames(&mut w.app, 3);
    assert!(w.says("This query is too complex for the form"));
    assert!(!w.has("All of") && !w.has("+ Add filter"));
    assert_eq!(w.picker().query, "(#todo OR status:done) AND banana", "the form left the query alone");
    assert!(!w.app.cfg.search.advanced, "the setting is not changed by it");
}

// spec: QUERY-024, QUERY-026
#[test]
fn query_026_the_last_advanced_choice_is_remembered_and_the_count_is_live() {
    let mut w = W::new("picker-advanced");
    assert!(!w.app.cfg.search.advanced, "the form to start with");
    w.open_picker();
    w.click("⚙");
    w.click("Advanced");
    assert!(w.app.cfg.search.advanced, "the choice is a setting");
    assert!(w.says("Edit the query in the box above."));
    assert!(!w.has("+ Add filter"));
    // the live count is the count of the search that ran
    w.app.modal = match w.app.modal.take() {
        Some(Modal::Picker(mut p)) => {
            p.query = "banana".into();
            Some(Modal::Picker(p))
        }
        m => m,
    };
    w.settle_until("the count of the picker's search", |w| w.says("2 matches"));
    assert!(w.says("2 matches"), "banana is in A and B");
    // another picker, later: the form comes up in Advanced
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none());
    w.open_picker();
    w.click("⚙");
    assert!(w.says("Edit the query in the box above.") && !w.has("All of"));
    w.click("Advanced");
    assert!(!w.app.cfg.search.advanced);
    assert!(w.has("All of"));
}

// spec: QUERY-027
#[test]
fn query_027_the_keyboard_opens_the_form_walks_it_and_esc_still_closes_the_picker() {
    let mut w = W::new("picker-keys");
    w.open_picker();
    w.press(Key::G, CTRL_SHIFT);
    assert!(w.picker().form_open, "the key of the form opens it");
    assert!(w.hl.ctx().memory(|m| m.focused()).is_some(), "the form has the keyboard");
    // typing now goes to the form, not to the box
    let before = w.hl.ctx().memory(|m| m.focused());
    w.press(Key::Tab, Modifiers::NONE);
    assert_ne!(w.hl.ctx().memory(|m| m.focused()), before, "Tab moves inside the form, it does not step through the sources");
    assert_eq!(w.picker().filter, crate::search_sources::Filter::default(), "no source was soloed");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.modal.is_some(), "Enter on a button of the form does not pick a hit");
    // the key again closes it, and the box has the keyboard back
    w.press(Key::G, CTRL_SHIFT);
    assert!(!w.picker().form_open);
    w.hl.frames(&mut w.app, 2);
    w.hl.frame(&mut w.app, vec![Event::Text("ban".into())]);
    assert_eq!(w.picker().query, "ban", "typing goes to the box");
    // Esc closes the picker, also with the form open and a widget of it focused
    w.press(Key::G, CTRL_SHIFT);
    assert!(w.picker().form_open);
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none());
}

// spec: QUERY-027
#[test]
fn query_027_the_sidebar_search_has_the_same_form_next_to_its_box() {
    let mut w = W::new("sidebar");
    w.open_sidebar();
    assert!(w.has("⚙") && !w.has("All of"));
    w.click("⚙");
    assert!(w.app.search.form_open && w.has("All of") && w.has("Advanced"));
    w.pick("+ Add filter", "tag is");
    w.type_in_row("tag is", "todo");
    assert_eq!(w.app.search.query, "#todo");
    w.settle_until("the list of the sidebar's search for #todo", |w| w.app.search.listed_for() == Some("#todo") && !w.app.search.listed().is_empty());
    let notes: Vec<String> = w.app.search.listed().iter().map(|h| h.title.clone()).collect();
    assert!(
        !notes.is_empty() && w.app.search.listed().iter().all(|h| matches!(&h.action, crate::app::Action::GotoMatch { rel, .. } | crate::app::Action::Open { rel, .. } if rel.to_string_lossy() == "A.md")),
        "only A has the tag: {notes:?}"
    );
    // the same Advanced setting as the picker's
    w.click("Advanced");
    assert!(w.app.cfg.search.advanced);
    assert!(w.says("Edit the query in the box above."));
    w.settle_until("the count of the sidebar's search", |w| w.says("1 match") || w.says("matches"));
    assert!(w.says("1 match") || w.says("matches"), "the count of the sidebar's search");
    w.click("Advanced");
    assert!(!w.app.cfg.search.advanced && w.has("+ Add filter"));
    // the key opens and closes it from the box
    w.click("⚙");
    assert!(!w.app.search.form_open);
    w.app.search.focus = true;
    w.hl.frames(&mut w.app, 2);
    w.press(Key::G, CTRL_SHIFT);
    assert!(w.app.search.form_open);
    w.press(Key::G, CTRL_SHIFT);
    assert!(!w.app.search.form_open);
}

// spec: QUERY-025, QUERY-027
#[test]
fn query_025_a_prefix_of_the_sidebar_query_stays_when_the_form_writes() {
    let mut w = W::new("sidebar-prefix");
    w.open_sidebar();
    w.app.search.query = "f: #todo".into();
    w.click("⚙");
    w.hl.frames(&mut w.app, 2);
    w.pick("+ Add filter", "is blocked");
    assert_eq!(w.app.search.query, "f: #todo AND blocked");
}

// spec: QUERY-029, QUERY-028, QUERY-027
#[test]
fn query_029_the_picker_form_lists_the_tags_and_esc_closes_the_list_before_the_picker() {
    let mut w = W::new("picker-complete");
    w.open_picker();
    w.press(Key::G, CTRL_SHIFT);
    w.pick("+ Add filter", "tag is");
    assert!(w.has("tag is"), "the choice of the menu added the row, the picker stays open");
    let field = w.edits()[2];
    w.hl.click(&mut w.app, field.center(), PointerButton::Primary);
    w.hl.settle(&mut w.app);
    assert!(crate::search_form::list_open(w.hl.ctx()), "the field lists the tags of the vault");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_some(), "Esc closed the list only");
    assert!(!crate::search_form::list_open(w.hl.ctx()));
    // typing opens it again; a click on the entry writes the query of the picker
    // (the picker lists the hits of "#to" after a debounce and moves the list of the form when they
    // arrive, so the click waits for them: the debounce is no job of the worker, DEV-041)
    w.hl.frame(&mut w.app, vec![Event::Text("to".into())]);
    crate::ui_test_support::settle_within(test_dir::HANG_GUARD, || {
        w.hl.frame(&mut w.app, vec![]);
        let mut busy = w.app.busy_jobs();
        if !w.picker().listed_for().is_some_and(|t| t.contains("#to")) {
            busy.push("the debounced list of the picker");
        }
        busy
    });
    assert!(crate::search_form::list_open(w.hl.ctx()));
    w.click("todo");
    assert_eq!(w.picker().query, "#todo");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none(), "with no list open Esc closes the picker");
}

// spec: QUERY-029, QUERY-027
#[test]
fn query_029_the_sidebar_form_lists_the_property_names_and_their_values() {
    let mut w = W::new("sidebar-complete");
    w.open_sidebar();
    w.click("⚙");
    w.pick("+ Add filter", "property is");
    let name = w.edits()[1];
    w.hl.click(&mut w.app, name.center(), PointerButton::Primary);
    w.hl.settle(&mut w.app);
    assert!(w.has("status"), "the names of the properties of the vault");
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.press(Key::Enter, Modifiers::NONE);
    // the sidebar's own fields, top to bottom: the search box, the name, the value (on its own line)
    let value = w.edits().into_iter().filter(|e| e.max.x < 300.0).nth(2).expect("the value field");
    w.hl.click(&mut w.app, value.center(), PointerButton::Primary);
    w.hl.settle(&mut w.app);
    assert!(w.has("doing") && w.has("done"), "the values of status");
    w.click("done");
    assert_eq!(w.app.search.query, "status:done");
}

// spec: QUERY-030, DEV-041
#[test]
fn query_030_settle_waits_for_the_vocabulary_and_the_list_says_loading_until_then() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static RELEASE: AtomicBool = AtomicBool::new(false);
    fn held(c: &mut crate::search_all::worker::Conns, req: &crate::search_all::Request, cancel: &AtomicBool) -> Option<crate::search_all::Found> {
        while !RELEASE.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        crate::search_all::worker::run_search(c, req, cancel)
    }
    let mut w = W::new("vocabulary-settle");
    w.app.search_worker.set_runner(held);
    w.open_sidebar();
    w.click("\u{2699}");
    w.pick("+ Add filter", "tag is");
    let field = w.edits()[1];
    w.hl.click(&mut w.app, field.center(), PointerButton::Primary);
    assert!(w.says("Loading\u{2026}"), "the list waits for the worker");
    assert!(w.app.busy_jobs().contains(&"the search"), "a settling test waits for the vocabulary");
    let later = std::time::Instant::now() + std::time::Duration::from_secs(60);
    assert!(w.app.busy.list_at(later).is_empty(), "and it is no task of the busy indicator");
    RELEASE.store(true, Ordering::SeqCst);
    w.hl.settle(&mut w.app);
    assert!(!w.says("Loading\u{2026}") && w.has("todo"), "the tags are listed when it has settled");
}

/// Every widget of the filter form lies inside the sidebar, at the narrowest width a sidebar can have; the sidebar stays that wide.
fn assert_rows_fit(zoom: f32) {
    let mut w = W::narrow(&format!("narrow-{}", (zoom * 100.0) as u32), zoom);
    w.open_sidebar();
    w.click("⚙");
    for what in crate::search_form::What::blanks() {
        w.add_filter(what.label());
    }
    w.hl.settle(&mut w.app);
    // the gear is laid out from the right edge of the sidebar's content; 44 is the ribbon, 8 the margin at each side
    let gear = w.all("⚙")[0];
    let panel = Rect::from_x_y_ranges(52.0..=gear.max.x, 0.0..=2400.0);
    assert!((gear.max.x + 8.0 - 44.0 - 170.0).abs() < 4.0, "the sidebar did not grow: its content ends at {}", gear.max.x);
    let top = w.all("All of")[0].min.y;
    let nodes: Vec<_> = w.nodes().into_iter().filter(|n| n.2.min.y >= top - 1.0 && n.2.min.y < 2300.0 && n.2.min.x >= 44.0 && n.2.min.x < panel.max.x && n.2.width() > 0.0).collect();
    let outside: Vec<_> = nodes.iter().filter(|n| n.2.max.x > panel.max.x + 0.5 || n.2.min.x < panel.min.x - 0.5).map(|n| (n.1.clone(), n.2)).collect();
    assert!(outside.is_empty(), "outside the sidebar {panel:?}: {outside:?}");
    // the name and the value of a property, the day of "due", the tag, the folder, the link and the text: all have room for some text
    let narrow: Vec<_> = w.edits().into_iter().filter(|e| e.min.y > top && e.width() < 80.0).collect();
    assert!(narrow.is_empty(), "too narrow to read: {narrow:?}");
    let added = w.all("property is")[0];
    let value = w.edits().into_iter().filter(|e| e.max.x <= panel.max.x + 0.5 && e.min.y > added.min.y - 6.0).nth(1).expect("the value field");
    assert!(value.width() >= 100.0, "the value field holds a sensible number of characters: {}", value.width());
}

// spec: QUERY-021
#[test]
fn query_021_many_rows_scroll_and_the_hits_stay_in_the_window() {
    let mut w = W::new("many-rows");
    w.hl.set_size(eframe::egui::Vec2::new(1280.0, 720.0));
    w.app.search.query = (0..30).map(|i| format!("#x{i}")).chain(["#todo".to_string()]).collect::<Vec<_>>().join(" OR ");
    w.open_sidebar();
    w.click("⚙");
    w.hl.settle(&mut w.app);
    assert_eq!(w.app.search.form.rows().1.len(), 31);
    let add = w.all("+ Add filter")[0];
    assert!(add.max.y < 720.0 * 0.8, "the rows scroll, what is below them stays in the window: {add:?}");
    // (the sidebar asks for its hits after the debounce, which `settle` does not wait for)
    crate::ui_test_support::poll_until("the hit below the form, in the window", || w.nodes().iter().any(|n| n.1 == "A" && n.2.min.y > add.max.y && n.2.max.y <= 720.0));
    w.pick("+ Add filter", "in folder");
    w.hl.settle(&mut w.app);
    let (top, add, row) = (w.all("All of")[0], w.all("+ Add filter")[0], w.all("in folder")[0]);
    assert!(row.min.y >= top.max.y && row.max.y <= add.min.y, "the added row is scrolled into view: {row:?} between {top:?} and {add:?}");
}

// spec: QUERY-021
#[test]
fn query_021_every_row_of_the_form_fits_the_narrowest_sidebar() {
    assert_rows_fit(1.0);
}

// spec: QUERY-021
#[test]
fn query_021_every_row_of_the_form_fits_the_narrowest_sidebar_at_140_percent() {
    assert_rows_fit(1.4);
}
