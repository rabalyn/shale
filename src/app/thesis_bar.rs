//! The window's side of the thesis bar (EDIT-130 to EDIT-132, EDIT-150): when the bar is drawn for
//! the open note, what a click or an Alt key on its buttons does (open a picker, ask for a label,
//! open the formula builder, change the text), and what the dialogs answer.

use super::{Modal, SettingsTab, ShaleApp, View};
use crate::formula_builder::{FormulaBuilder, Insert, Place, Target};
use crate::media::paste_in;
use crate::thesis_bar::dialogs::{self, Ask, Dialog, KeyRow, LabelRow};
use crate::thesis_bar::edit::{self, Op};
use crate::thesis_bar::{Menu, Request};
use std::ops::Range;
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
                self.open_modal(Modal::Thesis(Box::new(Dialog::new(rel, &text, at, Ask::Cite { rows, query: String::new(), sel: 0 }))));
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
                self.open_modal(Modal::Thesis(Box::new(Dialog::new(rel, &text, at, Ask::Reference { rows, query: String::new(), sel: 0, number_only: false }))));
            }
            Request::Label => {
                let Some(site) = edit::site(&text, at.clone()).filter(|s| !s.labelled) else { return };
                let thesis = self.thesis_view(rel, false);
                let used: Vec<String> = thesis.labels.entries.iter().filter(|e| e.kind == site.kind).map(|e| e.id.clone()).collect();
                let id = edit::unique_id(&site.suggestion, &|i| used.iter().any(|u| u == i));
                self.open_modal(Modal::Thesis(Box::new(Dialog::new(rel, &text, at, Ask::Label { kind: site.kind, id, used }))));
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

    /// What a question of the thesis bar answered: the change to the text of its note, made in the same step in which its place is found
    /// (EDIT-506). An error says why nothing was changed; the dialog stays open.
    pub(crate) fn thesis_answer(&mut self, d: &Dialog, op: Op) -> Result<(), String> {
        let refused = || refusal(&d.text, d.at.start, crate::i18n::tr("thesis-place-gone"));
        let now = self.dialog_note_text(&d.rel).ok_or_else(refused)?;
        let (new, sel) = paste_in::place_sure(&d.text, &now, d.at.clone()).and_then(|at| edit::apply(&op, &now, at)).ok_or_else(refused)?;
        self.write_from_dialog(&d.rel, &now, new, sel);
        Ok(())
    }

    /// The text of the open note `rel`, if it can be changed.
    fn dialog_note_text(&self, rel: &Path) -> Option<String> {
        self.notes.get(rel).filter(|d| d.unreadable.is_none()).map(|d| d.text.to_string())
    }

    /// Put `new` in place of the text `old` of the open note `rel` as one undo step, with `sel` (bytes of `new`) selected in the editor that
    /// shows it; the autosave writes it.
    fn write_from_dialog(&mut self, rel: &Path, old: &str, new: String, sel: Range<usize>) {
        if !self.put_dialog_text(rel, old, &new, (true, true)) {
            return;
        }
        let active = self.tabbar.active;
        let tab = self.tabbar.tabs.get_mut(active).filter(|t| matches!(&t.view, View::Note(r) if r == rel));
        if let (Some(ctx), Some(tab)) = (&self.ctx, tab) {
            tab.editor.place_after_dialog(ctx, &new, sel);
            tab.editor.request_focus = true;
        }
    }

    /// The text `old` of the open note `rel` becomes `new`; `undo` says which of the two are made undo steps. False when the note is not open.
    fn put_dialog_text(&mut self, rel: &Path, old: &str, new: &str, undo: (bool, bool)) -> bool {
        let Some(doc) = self.notes.get_mut(rel) else { return false };
        if new != old {
            let history = self.undo.of(rel);
            if undo.0 {
                history.checkpoint(old);
            }
            if undo.1 {
                history.checkpoint(new);
            }
            doc.text = new.to_string().into();
            doc.dirty = true;
            doc.last_edit = crate::scheduler::now();
            if let Some(v) = self.vault.as_mut() {
                v.set_note_text(rel, new);
            }
            self.editors_follow(rel, old, new);
        }
        true
    }

    /// The formula builder's `e` of the cell `(row, col)` of the table at the bytes `found` of the note `now` (EDIT-150): written at once, in the
    /// step that found the table, and shown by the cell's box when the cell is still edited.
    fn write_cell(&mut self, rel: &Path, now: &str, found: (Range<usize>, crate::table::Block), (table, row, col): (usize, usize, usize), e: &crate::formula_builder::Edit) {
        let (r, b) = found;
        let change = crate::table::Change::Cell { row, col, text: e.result.clone() };
        let Some(block) = crate::table::change_block(&now[r.clone()], b.has_meta, &b.meta, &change) else { return };
        let mut new = now.to_string();
        new.replace_range(r, &block);
        // (the tab that edits this cell, not the first one with the note, EDIT-510)
        let tab = self.tabbar.tabs.iter_mut().find(|t| matches!(&t.view, View::Note(n) if n == rel) && t.editor.edits_cell(rel, now, (table, row, col)));
        let undo = match (&self.ctx, tab) {
            (Some(ctx), Some(t)) => t.editor.insert_formula_in_cell(ctx, (table, row, col), (&e.result, e.range.start + e.with.len()), (now, &new)),
            _ => (true, true),
        };
        self.put_dialog_text(rel, now, &new, undo);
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
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return Err("No vault is open.".to_string()) };
        // a formula SVG is a file in the vault: the window tries the lock once (SYNC-149); busy, the dialog stays open with the typed formula and says why
        let tree = if req.how == crate::formula_builder::How::Svg { Some(self.try_hold_sync_tree().ok_or_else(|| crate::i18n::tr("formula-tree-busy"))?) } else { None };
        // the note may have changed while the dialog was open: its place is found again before anything is written (EDIT-506). The note's
        // text is not changed between here and the write below (taking the lock, above, may follow a move and change it)
        let in_note = place.target == Target::Note && place.svg_file() != Some(rel);
        let gone = || crate::i18n::tr("formula-place-gone");
        let refused = || refusal(&place.text, place.sel.start, gone());
        let mut cell = None;
        let (now, place) = match place.target {
            Target::Cell { table, row, col } => {
                let now = self.dialog_note_text(rel).ok_or_else(gone)?;
                cell = Some((cell_kept(place, &now, (table, row, col)).ok_or_else(gone)?, (table, row, col)));
                (now, place.clone())
            }
            Target::Note if in_note => {
                let now = self.dialog_note_text(rel).ok_or_else(refused)?;
                let place = place.follow(&now).ok_or_else(refused)?;
                (now, place)
            }
            Target::Note => (String::new(), place.clone()),
        };
        let written = crate::formula_builder::insert(tree.as_ref(), &root, rel, &place, req, crate::media::local_date())?;
        drop(tree);
        if let Some(e) = written.edit {
            match cell {
                Some((found, at)) => self.write_cell(rel, &now, found, at, &e),
                None => {
                    let at = e.range.start + e.with.len();
                    self.write_from_dialog(rel, &now, e.result, at..at);
                }
            }
        }
        // the search over everything finds the new TeX at once, not at the next periodic scan (NAV-075)
        if let (Some(_), Some(v)) = (written.file, self.vault.as_mut()) {
            v.rescan();
        }
        Ok(())
    }
}

/// The table of the cell `(table, row, col)` of `place` in the note `now`, with its bytes there (EDIT-506): none unless it is surely the same
/// table ([`paste_in::place_sure`]), still the one with that number (the grid's editing goes by it), and the cell holds what the dialog was opened on.
fn cell_kept(place: &Place, now: &str, (table, row, col): (usize, usize, usize)) -> Option<(Range<usize>, crate::table::Block)> {
    use crate::table::{byte_range, find_tables};
    let was = find_tables(&place.note).into_iter().nth(table)?;
    let to = paste_in::place_sure(&place.note, now, byte_range(&place.note, &was.lines))?;
    let is = find_tables(now).into_iter().nth(table).filter(|b| byte_range(now, &b.lines) == to)?;
    let cells = if row == 0 { Some(&is.table.header) } else { is.table.rows.get(row - 1) };
    (cells?.get(col)? == &crate::table::stored_cell(&place.text)).then_some((to, is))
}

/// Why nothing was inserted at byte `start` of `before` (EDIT-506): the place is in the properties, else `changed`.
fn refusal(before: &str, start: usize, changed: String) -> String {
    if start < paste_in::front_len(before) {
        crate::i18n::tr("place-in-properties")
    } else {
        changed
    }
}
