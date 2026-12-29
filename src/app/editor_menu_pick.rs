//! The editor's right-click menu in the app (EDIT-321): it is drawn here, and what it chooses goes to the editor of the
//! open note, or to the picker, builder or template the app has for it.

use super::{ShaleApp, View};
use crate::editor::menu::popup::{self, Env, Pick, What};
use crate::thesis_bar::Request;
use eframe::egui;
use std::sync::Arc;

impl ShaleApp {
    /// The menus of a right click on a note: those of a formula and of a link first, as they may host the entries of the
    /// editor's own.
    pub(crate) fn context_menus_tick(&mut self, ctx: &egui::Context) {
        self.formula_menu_tick(ctx);
        self.dms_links_tick(ctx);
        self.editor_menu_tick(ctx);
    }

    /// The keys bound now of the actions that an entry of the menus can have.
    pub(crate) fn entry_keys(&self) -> Vec<(crate::keys::Action, String)> {
        crate::note_entries::actions().filter_map(|a| self.keymap.hint(a).map(|h| (a, h))).collect()
    }

    /// What the toolbar leaves to the app: the dialogs, the templates and the saved choice of its buttons.
    pub(crate) fn toolbar_act(&mut self, ctx: &egui::Context, rel: &std::path::Path, act: crate::format_bar::Act) {
        use crate::format_bar::Act;
        use crate::note_entries::What;
        match act {
            Act::Buttons(chosen) => {
                self.cfg.toolbar_buttons = chosen;
                self.save_config();
            }
            Act::Template(id) => {
                self.insert_template(rel, &id);
            }
            Act::Do(What::Formula) => self.thesis_request(rel, Request::Formula),
            Act::Do(What::Group) => self.start_insert_group(ctx),
            Act::Do(_) => {}
        }
        ctx.request_repaint();
    }

    /// Draw the menu if it is open (once a frame, after the menus of a formula and a link) and do what it was asked.
    fn editor_menu_tick(&mut self, ctx: &egui::Context) {
        let Some(open) = popup::target(ctx) else { return };
        let active = self.tabbar.active;
        let tab = self.tabbar.tabs.get(active).filter(|t| !t.reading && t.view == View::Note(open.rel.clone()));
        let now = tab.zip(self.notes.get(&open.rel)).map(|(t, d)| (open.rel.as_path(), t.editor.id, d.text.as_str()));
        let list = self.template_list(ctx);
        let text = now.map(|n| n.2.to_string()).unwrap_or_default();
        let types = crate::note_types::known::offered_types().map(|(value, c)| (value, (c.label)(), crate::note_types::known::current(&text) == value)).collect();
        let env = Env {
            types: Arc::new(types),
            type_off: self.type_change_off(&open.rel, &text),
            group_line: popup::target(ctx).is_some_and(|at| self.group_on_line(&open.rel, &text, at.sel.start).is_some()),
            templates: Arc::new(move |ui: &mut egui::Ui| match crate::templates::insert_menu(ui, &list) {
                Some(crate::templates::Pick::Insert(id)) => Some(id),
                _ => None,
            }),
            thesis: self.thesis_bar_shown(&open.rel, active),
            keys: Arc::new(self.entry_keys()),
            highlight: self.cfg.highlight_colours.clone(),
            font: self.cfg.font_colours.clone(),
        };
        if let Some(pick) = popup::show(ctx, env, now) {
            self.editor_menu_pick(ctx, pick);
        }
    }

    /// Do `pick`, in the open note whose text it was opened on.
    pub(crate) fn editor_menu_pick(&mut self, ctx: &egui::Context, mut pick: Pick) {
        let rel = pick.at.rel.clone();
        let Some(text) = self.notes.get(&rel).map(|d| d.text.clone()).filter(|t| popup::carry(&mut pick.at, t)) else { return };
        let sel = pick.at.sel.clone();
        let active = self.tabbar.active;
        let Some(tab) = self.tabbar.tabs.get_mut(active).filter(|t| t.editor.id == pick.at.editor && !t.reading) else { return };
        let request = match &pick.what {
            What::Formula => Request::Formula,
            What::Cite => Request::Cite,
            What::Reference => Request::Reference,
            What::Label => Request::Label,
            What::Template(id) => {
                tab.editor.menu_place(ctx, &text, sel);
                return self.insert_template(&rel, id);
            }
            What::LinkList(owner) => {
                tab.editor.menu_place(ctx, &text, sel);
                return tab.editor.open_link_list(owner);
            }
            What::Group => {
                tab.editor.menu_place(ctx, &text, sel);
                return self.start_insert_group(ctx);
            }
            What::GroupPeople => return self.put_group_people(&rel, &text, sel.start),
            What::TurnIntoNote => {
                tab.editor.menu_place(ctx, &text, sel.clone());
                return self.split_from(ctx, &rel, &text, sel);
            }
            What::ChangeType(value) => return self.type_from_menu(ctx, &rel, value),
            What::LinkDownload(owner) => {
                tab.editor.menu_place(ctx, &text, sel);
                return tab.editor.open_link_download(owner);
            }
            _ => return tab.editor.menu_pick(pick),
        };
        tab.editor.menu_place(ctx, &text, sel);
        self.thesis_request(&rel, request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::data_tests::{app_in, type_text};
    use crate::editor::menu::popup::Target;
    use std::path::Path;

    fn frame(app: &mut ShaleApp, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
        fn walk(s: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match s {
                egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 900.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| app.run_frame(ui));
        out.textures_delta.clear();
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        texts
    }

    /// Open the menu with the bytes of `part` selected and click the entry `path` (a row of a list: the list first).
    fn pick_of_the_app(tag: &str, note: &str, part: &str, path: &[&str]) -> ShaleApp {
        let (mut app, d) = app_in(tag, &[("N.md", note.as_bytes())]);
        app.open(Path::new("N.md"), false);
        let ctx = egui::Context::default();
        app.ctx = Some(ctx.clone());
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        let editor = app.tabbar.tabs[app.tabbar.active].editor.id;
        let text = app.notes[Path::new("N.md")].text.to_string();
        let at = text.find(part).unwrap();
        popup::open(&ctx, egui::pos2(500.0, 100.0), Target { editor, rel: "N.md".into(), text: Arc::new(text.clone()), sel: at..at + part.len(), grid: false });
        for key in path {
            let entry = crate::i18n::tr(key);
            let shown = (0..4).map(|_| frame(&mut app, &ctx, vec![])).last().unwrap();
            let p = shown.iter().find(|(t, _)| *t == entry).unwrap_or_else(|| panic!("“{entry}” is not shown: {shown:?}")).1.center();
            frame(&mut app, &ctx, vec![egui::Event::PointerMoved(p)]);
            for pressed in [true, false] {
                frame(&mut app, &ctx, vec![egui::Event::PointerMoved(p), egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }]);
            }
        }
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        drop(d);
        app
    }

    // spec: EDIT-450
    #[test]
    fn edit_450_the_entry_of_the_menu_asks_for_the_name() {
        let app = pick_of_the_app("edit-450-menu", "one two\n", "two", &["menu-turn-into-note"]);
        assert_eq!(app.palette.flow.as_ref().map(|f| f.source.as_str()), Some("note-split"));
    }

    // spec: EDIT-460, EDIT-461
    #[test]
    fn edit_461_the_list_of_the_menu_changes_the_type() {
        let app = pick_of_the_app("edit-461-menu", "one two\n", "two", &["menu-change-type", "change-type-meeting"]);
        assert_eq!(crate::note_types::known::current(&app.notes[Path::new("N.md")].text), "meeting");
    }

    // spec: EDIT-327, DATA-001
    #[test]
    fn edit_327_an_autosave_with_a_preview_shown_writes_only_the_note() {
        let (mut app, d) = app_in("edit-327-autosave", &[("N.md", b"- one\n")]);
        app.open(Path::new("N.md"), false);
        let ctx = egui::Context::default();
        app.ctx = Some(ctx.clone());
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        type_text(&mut app, "N.md", "- one two\n");
        // the first frame saves it and stamps its properties
        for _ in 0..2 {
            frame(&mut app, &ctx, vec![]);
        }
        let editor = app.tabbar.tabs[app.tabbar.active].editor.id;
        let text = app.notes[Path::new("N.md")].text.to_string();
        // typed just now: the autosave is not due yet
        let doc = app.notes.get_mut(Path::new("N.md")).unwrap();
        (doc.dirty, doc.last_edit) = (true, std::time::Instant::now());
        let at = text.find("two").unwrap();
        popup::open(&ctx, egui::pos2(500.0, 200.0), Target { editor, rel: "N.md".into(), text: Arc::new(text.clone()), sel: at..at, grid: false });
        let entry = crate::i18n::tr("menu-another-item");
        let at = (0..4).map(|_| frame(&mut app, &ctx, vec![])).last().unwrap().into_iter().find(|(t, _)| *t == entry).expect("the menu is shown").1.center();
        let mut shown = Vec::new();
        for _ in 0..4 {
            shown = frame(&mut app, &ctx, vec![egui::Event::PointerMoved(at)]);
        }
        assert!(shown.iter().any(|(t, _)| *t == crate::i18n::tr("menu-preview")), "the preview is shown: {shown:?}");
        // now it is due, while the preview is shown
        app.notes.get_mut(Path::new("N.md")).unwrap().last_edit = std::time::Instant::now() - std::time::Duration::from_secs(5);
        app.autosave();
        let written = crate::fsutil::read_to_string(d.join("N.md")).unwrap();
        assert_eq!(crate::note_props::unstamped(&written), "- one two\n", "the preview is not written");
        let doc = &app.notes[Path::new("N.md")];
        assert_eq!((crate::note_props::unstamped(&doc.text).as_ref(), doc.dirty), ("- one two\n", false));
    }

    /// Open the menu of a note starting as `start`, let the autosave stamp its properties under it and choose "another item".
    fn choose_after_a_stamp(tag: &str, start: &str) {
        let (mut app, d) = app_in(tag, &[("N.md", start.as_bytes())]);
        app.open(Path::new("N.md"), false);
        let ctx = egui::Context::default();
        app.ctx = Some(ctx.clone());
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        let editor = app.tabbar.tabs[app.tabbar.active].editor.id;
        let text = app.notes[Path::new("N.md")].text.to_string();
        let at = text.find("two").unwrap();
        // the last key was just now: the autosave comes while the menu is open
        let typed = text.replace("two", "two2");
        type_text(&mut app, "N.md", &typed);
        app.notes.get_mut(Path::new("N.md")).unwrap().last_edit = std::time::Instant::now();
        popup::open(&ctx, egui::pos2(500.0, 200.0), Target { editor, rel: "N.md".into(), text: Arc::new(typed.clone()), sel: at..at, grid: false });
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        app.notes.get_mut(Path::new("N.md")).unwrap().last_edit = std::time::Instant::now() - std::time::Duration::from_secs(5);
        app.autosave();
        let stamped = app.notes[Path::new("N.md")].text.to_string();
        assert_ne!(stamped, typed, "the save stamped the properties");
        let entry = crate::i18n::tr("menu-another-item");
        let shown = (0..3).map(|_| frame(&mut app, &ctx, vec![])).last().unwrap();
        let p = shown.into_iter().find(|(t, _)| *t == entry).expect("the menu is still open").1.center();
        for pressed in [true, false] {
            frame(&mut app, &ctx, vec![egui::Event::PointerMoved(p), egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }]);
        }
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        let new = app.notes[Path::new("N.md")].text.to_string();
        assert!(crate::note_props::unstamped(&new).starts_with("- one two2\n- "), "another item behind the clicked one: {new:?}");
        frame(&mut app, &ctx, vec![egui::Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND }]);
        frame(&mut app, &ctx, vec![]);
        let undone = app.notes[Path::new("N.md")].text.to_string();
        assert_eq!(crate::note_props::unstamped(&undone), crate::note_props::unstamped(&stamped), "one undo step");
        drop(d);
    }

    // spec: EDIT-327, DATA-001
    #[test]
    fn edit_327_a_stamp_of_the_properties_keeps_the_menu_open_and_the_pick_lands() {
        choose_after_a_stamp("edit-327-stamp", "---\ncreated: 2020-01-01T00:00:00+00:00\nmodified: 2020-01-01T00:00:00+00:00\n---\n- one two\n");
        // the first stamp of a note without properties
        choose_after_a_stamp("edit-327-first-stamp", "- one two\n");
    }

    // spec: EDIT-327
    #[test]
    fn edit_327_a_place_is_carried_over_a_change_of_the_properties_only() {
        let at = |text: &str, sel: std::ops::Range<usize>| Target { editor: egui::Id::unique("e"), rel: "N.md".into(), text: Arc::new(text.to_string()), sel, grid: false };
        let old = "---\na: 1\n---\nbody\n";
        let mut t = at(old, 15..17);
        assert!(popup::carry(&mut t, "---\na: 1234\n---\nbody\n"));
        assert_eq!((t.sel.clone(), &t.text[t.sel.clone()]), (18..20, "dy"));
        let mut t = at("body\n", 0..0);
        assert!(popup::carry(&mut t, "---\na: 1\n---\nbody\n"));
        assert_eq!(t.sel, 13..13);
        for (sel, now) in [(15..17, "---\na: 2\n---\nbodyx\n"), (15..17, "x\n---\na: 1\n---\nbody\n"), (4..5, "---\na: 2\n---\nbody\n"), (4..17, "---\na: 2\n---\nbody\n")] {
            let mut t = at(old, sel.clone());
            assert!(!popup::carry(&mut t, now), "{sel:?} {now:?}");
            assert_eq!((t.sel, t.text.as_str()), (sel, old), "left as it was");
        }
    }
}
