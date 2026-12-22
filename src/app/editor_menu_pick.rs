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
