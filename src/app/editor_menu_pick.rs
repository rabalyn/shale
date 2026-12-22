//! The editor's right-click menu in the app (EDIT-321): it is drawn here, and what it chooses goes to the editor of the
//! open note, or to the picker, builder or template the app has for it.

use super::{ShaleApp, View};
use crate::editor::menu::popup::{self, Env, Pick, What};
use crate::keys::Action;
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

    /// Draw the menu if it is open (once a frame, after the menus of a formula and a link) and do what it was asked.
    fn editor_menu_tick(&mut self, ctx: &egui::Context) {
        let Some(open) = popup::target(ctx) else { return };
        let active = self.tabbar.active;
        let tab = self.tabbar.tabs.get(active).filter(|t| !t.reading && t.view == View::Note(open.rel.clone()));
        let now = tab.zip(self.notes.get(&open.rel)).map(|(t, d)| (open.rel.as_path(), t.editor.id, d.text.as_str()));
        let actions = crate::format_bar::BUTTON_KEYS.iter().map(|(a, _)| *a).chain([Action::NoteFormula, Action::NoteCite, Action::NoteReference, Action::NoteLabel, Action::NoteCopyCode]);
        let list = self.template_list(ctx);
        let env = Env {
            templates: Arc::new(move |ui: &mut egui::Ui| match crate::templates::insert_menu(ui, &list) {
                Some(crate::templates::Pick::Insert(id)) => Some(id),
                _ => None,
            }),
            thesis: self.thesis_bar_shown(&open.rel, active),
            keys: Arc::new(actions.filter_map(|a| self.keymap.hint(a).map(|h| (a, h))).collect()),
            highlight: self.cfg.highlight_colours.clone(),
            font: self.cfg.font_colours.clone(),
        };
        if let Some(pick) = popup::show(ctx, env, now) {
            self.editor_menu_pick(ctx, pick);
        }
    }

    /// Do `pick`, in the open note whose text it was opened on.
    pub(crate) fn editor_menu_pick(&mut self, ctx: &egui::Context, pick: Pick) {
        let (rel, sel) = (pick.at.rel.clone(), pick.at.sel.clone());
        let Some(text) = self.notes.get(&rel).map(|d| d.text.clone()).filter(|t| *t == *pick.at.text) else { return };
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
}
