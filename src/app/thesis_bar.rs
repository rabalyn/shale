//! The window's side of the thesis bar (EDIT-130 to EDIT-132, EDIT-150): when the bar is drawn for
//! the open note, what a click or an Alt key on its buttons does (open a picker, ask for a label,
//! open the formula builder, change the text), and what the dialogs answer.

use super::{Modal, SettingsTab, ShaleApp, View};
use crate::formula_builder::{FormulaBuilder, Insert, Place};
use crate::thesis_bar::dialogs::{self, Ask, Dialog, KeyRow, LabelRow};
use crate::thesis_bar::edit::{self, Op};
use crate::thesis_bar::{Menu, Request};
use std::path::Path;

impl ShaleApp {
    /// Whether the thesis bar is drawn for the note `rel` in the tab `tab` (EDIT-130).
    pub(crate) fn thesis_bar_shown(&self, rel: &Path, tab: usize) -> bool {
        let Some(doc) = self.notes.get(rel).filter(|d| d.unreadable.is_none()) else { return false };
        let (format, setting, flag) = (self.cfg.format_toolbar, self.cfg.thesis_toolbar, self.tabbar.tabs.get(tab).is_some_and(|t| t.thesis_bar));
        if crate::thesis_bar::shown(format, setting, flag, &doc.text, None) {
            return true;
        }
        // the top folder note of a book decides for its notes
        let top = self.thesis_book(rel).and_then(|b| self.notes.get(&b.top).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(&b.top)).map(|n| n.text.clone())));
        crate::thesis_bar::shown(format, setting, flag, &doc.text, top.as_deref())
    }

    /// The text of a note, from its open buffer or the vault's index; empty when it has none.
    pub(crate) fn note_text_of(&self, rel: &Path) -> String {
        self.notes.get(rel).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel)).map(|n| n.text.clone())).unwrap_or_default()
    }

    /// Show or hide the thesis bar of the open tab (the action `note.thesis_bar`, the ⋯ menu); not saved (EDIT-130).
    pub(crate) fn toggle_thesis_bar(&mut self) {
        let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active) else { return };
        t.thesis_bar = !t.thesis_bar;
    }

    /// What a click or an Alt key on a button of the thesis bar asks for, in the open note `rel`: a change of the text is
    /// done at the next frame of the editor, a question opens its dialog.
    pub(crate) fn thesis_request(&mut self, rel: &Path, req: Request) {
        let active = self.tabbar.active;
        let Some(text) = self.notes.get(rel).map(|d| d.text.clone()) else { return };
        let Some(ctx) = self.ctx.clone() else { return };
        let at = self.tabbar.tabs[active].editor.button_selection(&ctx, &text);
        // the captions of a chapter of a book are the top note's: that note is changed, as one undo step when it is open (EDIT-132)
        if let Request::Op(op @ Op::Captions { .. }) = &req {
            if let Some(top) = self.thesis_book(rel).map(|b| b.top.clone()).filter(|t| t != rel) {
                let seen = self.note_text_of(&top);
                self.edit_note_text(&top, &seen, |t| edit::apply(op, t, 0..0).map(|o| o.0));
                return;
            }
        }
        match req {
            Request::Op(op) => self.tabbar.tabs[active].editor.thesis_op(op, at),
            Request::Cite => {
                let thesis = self.thesis_view(rel, false);
                if !thesis.bib.in_effect() {
                    let why = thesis.bib.messages.first().cloned().unwrap_or_else(|| "No bibliography is in effect: name a .bib file in the property bibliography: of this note, or in Settings.".to_string());
                    self.toast(why);
                    self.open_settings(SettingsTab::Vault);
                    return;
                }
                let rows = thesis.bib.entries().map(|e| KeyRow { key: e.key.clone(), text: crate::bibliography::format::summary(e) }).collect();
                self.open_modal(Modal::Thesis(Box::new(Dialog { rel: rel.to_path_buf(), at, ask: Ask::Cite { rows, query: String::new(), sel: 0 } })));
            }
            Request::Reference => {
                let thesis = self.thesis_view(rel, false);
                let rows = thesis
                    .labels
                    .entries
                    .iter()
                    .map(|e| {
                        let number = e.number.as_deref().unwrap_or("");
                        let head = if number.is_empty() { dialogs::word(e.kind).to_string() } else { format!("{} {number}", dialogs::word(e.kind)) };
                        LabelRow { kind: e.kind, id: e.id.clone(), text: if e.caption.is_empty() { head } else { format!("{head} · {}", e.caption) } }
                    })
                    .collect();
                self.open_modal(Modal::Thesis(Box::new(Dialog { rel: rel.to_path_buf(), at, ask: Ask::Reference { rows, query: String::new(), sel: 0, number_only: false } })));
            }
            Request::Label => {
                let Some(site) = edit::site(&text, at.clone()).filter(|s| !s.labelled) else { return };
                let thesis = self.thesis_view(rel, false);
                let used: Vec<String> = thesis.labels.entries.iter().filter(|e| e.kind == site.kind).map(|e| e.id.clone()).collect();
                let id = edit::unique_id(&site.suggestion, &|i| used.iter().any(|u| u == i));
                self.open_modal(Modal::Thesis(Box::new(Dialog { rel: rel.to_path_buf(), at, ask: Ask::Label { kind: site.kind, id, used } })));
            }
            Request::Formula => {
                let place = self.tabbar.tabs[active].editor.formula_place(&ctx, &text);
                self.open_formula_builder(rel, place);
            }
        }
    }

    /// The Alt key of a button of the thesis bar (KEY-015): what a click on it does; a button that is not there or is greyed out does nothing.
    pub(crate) fn thesis_key(&mut self, a: crate::keys::Action) {
        use crate::keys::Action as K;
        let active = self.tabbar.active;
        let Some(tab) = self.tabbar.tabs.get(active) else { return };
        let View::Note(rel) = tab.view.clone() else { return };
        if a == K::NoteThesisBar {
            self.toggle_thesis_bar();
            return;
        }
        if tab.reading {
            return;
        }
        // a menu's list opens at the cursor while the bar is not shown
        let menu = match a {
            K::NoteMarkers => Some(Menu::Insert),
            K::NotePart => Some(Menu::Part),
            K::NoteCaptions => Some(Menu::Captions),
            _ => None,
        };
        if let Some(menu) = menu {
            let in_book = self.thesis_book(&rel).is_some();
            let ctx = self.ctx.clone();
            if let (Some(ctx), Some(doc)) = (ctx, self.notes.get(&rel).filter(|d| d.unreadable.is_none())) {
                self.tabbar.tabs[active].editor.key_thesis_menu(&ctx, menu, &doc.text, in_book);
            }
            return;
        }
        if self.thesis_bar_shown(&rel, active) {
            self.thesis_press(&rel, a);
        }
    }

    /// Citation, Reference, Label or Formula… chosen by name in the command palette: asked for, so the bar need not be shown (KEY-090).
    pub(crate) fn thesis_chosen(&mut self, a: crate::keys::Action) {
        let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) else { return };
        tab.editor.close_insert_keys();
        let View::Note(rel) = tab.view.clone() else { return };
        if !tab.reading {
            self.thesis_press(&rel, a);
        }
    }

    /// What the buttons Citation, Reference, Label and Formula… do in the open note; all but Formula are off in a table cell.
    fn thesis_press(&mut self, rel: &Path, a: crate::keys::Action) {
        use crate::keys::Action as K;
        let cell = self.tabbar.tabs[self.tabbar.active].editor.in_cell();
        match a {
            K::NoteFormula => self.thesis_request(rel, Request::Formula),
            K::NoteCite if !cell => self.thesis_request(rel, Request::Cite),
            K::NoteReference if !cell => self.thesis_request(rel, Request::Reference),
            K::NoteLabel if !cell => self.thesis_request(rel, Request::Label),
            _ => {}
        }
    }

    /// What a question of the thesis bar answered: the change to the text of its note.
    pub(crate) fn thesis_answer(&mut self, d: &Dialog, op: Op) {
        if let Some(t) = self.tabbar.tabs.iter_mut().find(|t| matches!(&t.view, View::Note(r) if *r == d.rel)) {
            t.editor.thesis_op(op, d.at.clone());
        }
    }

    /// Open the formula builder for the note `rel` on `place` (EDIT-147, EDIT-149): the formula at the cursor, or the
    /// formula SVG whose embed is there.
    pub(crate) fn open_formula_builder(&mut self, rel: &Path, place: Place) {
        let place = match self.vault.as_ref() {
            Some(v) => place.with_embed(|target| {
                let file = v.resolve(target, Some(rel))?;
                let (svg, bytes) = crate::math::svg::open(&v.abs(&file))?;
                Some((file, svg, bytes))
            }),
            None => place,
        };
        let builder = self.with_uses(FormulaBuilder::new(rel.to_path_buf(), place));
        self.open_modal(Modal::Formula(Box::new(builder)));
    }

    /// Open the formula builder on the formula SVG file `file` (a path in the vault) without a note (EDIT-149): from a hit
    /// of the search (#720) or a right click (#718). Its insert rewrites the file in place. Says so in a toast when the
    /// file is not a formula SVG.
    pub fn open_formula_on_svg(&mut self, file: &Path) {
        let Some((svg, bytes)) = self.vault.as_ref().and_then(|v| crate::math::svg::open(&v.abs(file))) else {
            self.toast_note(format!("{} is not a formula SVG made by Shale.", crate::vault::rel_to_string(file)), file.to_path_buf());
            return;
        };
        let builder = self.with_uses(FormulaBuilder::new(file.to_path_buf(), Place::on_file(file.to_path_buf(), svg, bytes)));
        self.open_modal(Modal::Formula(Box::new(builder)));
    }

    /// `builder` with the uses of the formula SVG it is on (EDIT-152): read from the link index when it opens.
    fn with_uses(&self, mut builder: FormulaBuilder) -> FormulaBuilder {
        builder.used = builder.place.svg_file().and_then(|file| self.vault.as_ref().map(|v| crate::formula_builder::Used::new(v.embeds_of(file))));
        builder
    }

    /// The Insert of the formula builder (EDIT-149): the SVG file is written first, then the note's text changes in one
    /// undo step. An error says why nothing was changed; the dialog stays open.
    pub(crate) fn formula_answer(&mut self, rel: &Path, place: &Place, req: &Insert) -> Result<(), String> {
        let Some(ctx) = self.ctx.clone() else { return Err("no window".to_string()) };
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return Err("No vault is open.".to_string()) };
        // a formula SVG is a file in the vault: the window tries the lock once (SYNC-149); busy, the dialog stays open with the typed formula and says why
        let tree = if req.how == crate::formula_builder::How::Svg { Some(self.try_hold_sync_tree().ok_or_else(|| crate::i18n::tr("formula-tree-busy"))?) } else { None };
        let written = crate::formula_builder::insert(tree.as_ref(), &root, rel, place, req, crate::media::local_date())?;
        drop(tree);
        if let Some(e) = written.edit {
            if let Some(t) = self.tabbar.tabs.iter_mut().find(|t| matches!(&t.view, View::Note(r) if r == rel)) {
                t.editor.insert_formula(&ctx, e);
            }
        }
        // the search over everything finds the new TeX at once, not at the next periodic scan (NAV-075)
        if let (Some(_), Some(v)) = (written.file, self.vault.as_mut()) {
            v.rescan();
        }
        Ok(())
    }
}
