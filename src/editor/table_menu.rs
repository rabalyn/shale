//! The menu of a table cell that the menu key opens (EDIT-031, UX-002): the width of its column, the height of its row and
//! the entries of the formula it has. It opens in the box of a cell of a grid and with the cursor on a cell of the raw table.

use super::NoteEditor;
use crate::clickable::menu_key;
use crate::formula_menu::{self, Hit};
use crate::i18n::tr;
use crate::table::{Change, Meta, Sizes};
use crate::table_grid::{stepped, MenuAsk, SizeStep};
use eframe::egui::{self, Pos2};
use std::path::{Path, PathBuf};

pub(super) struct TableMenu {
    ask: MenuAsk,
    hit: Option<Hit>,
    rel: PathBuf,
    /// the note as it was: a place that is out of date is never used
    text: String,
    keys: menu_key::Keys,
}

/// The entries that change sizes, with their names.
fn size_entries() -> [(SizeStep, String); 5] {
    [(SizeStep::Wider, tr("menu-table-wider")), (SizeStep::Narrower, tr("menu-table-narrower")), (SizeStep::Taller, tr("menu-table-taller")), (SizeStep::Lower, tr("menu-table-lower")), (SizeStep::Equal, tr("menu-table-equal"))]
}

/// The formula of the cell text `cell` for its menu: the one at byte `at`, else the first.
fn cell_formula(cell: &str, at: usize) -> Option<Hit> {
    let at_byte = |at| formula_menu::hit_at_byte(cell, at, crate::math::svg::embedded);
    at_byte(at).or_else(|| crate::markdown::find_math(cell).first().and_then(|m| at_byte(m.range.start)))
}

impl NoteEditor {
    /// The menu key with the cursor at byte `at` of the raw text of a table: its menu at `pos`. False when `at` is in no table.
    pub(super) fn raw_table_menu(&mut self, ctx: &egui::Context, pos: Pos2, (text, at, rel): (&str, usize, &Path), exists: &dyn Fn(&crate::markdown::LinkSpan) -> bool) -> bool {
        let line = text[..at].matches('\n').count();
        let Some((table, b)) = crate::table::find_tables(text).into_iter().enumerate().find(|(_, b)| b.lines.contains(&line)) else { return false };
        if !menu_key::take(ctx) {
            return true;
        }
        // the header, the delimiter row (counted as the header), the data rows
        let row = line.saturating_sub(b.table_lines().start + 1);
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let whole = text[start..].split('\n').next().unwrap_or_default();
        let cells = crate::table::cell_ranges(whole);
        let col = cells.iter().rposition(|c| c.start <= at - start).unwrap_or(0).min(b.table.aligns.len().saturating_sub(1));
        let hit = cells.get(col).and_then(|c| {
            let in_cell = (at - start).clamp(c.start, c.end) - c.start;
            // the formula is looked for in the cell and found again in the note
            let found = cell_formula(&whole[c.clone()], in_cell)?;
            formula_menu::hit_at_byte(text, start + c.start + whole[c.clone()].find(&found.source)?, crate::math::svg::embedded)
        });
        let laid = crate::table::layout(ctx, &b.table, &b.meta.sizes, self.table_room.0, self.table_room.1, exists);
        let ask = MenuAsk { table, cell: (row, col), sizes: Sizes { cols: laid.widths, rows: laid.heights }, cells: b.meta.cells, pos, buf: None };
        self.open_table_menu(ctx, ask, hit, (text, rel));
        true
    }

    /// The menu key in the box of a cell, as the grid asks for it.
    pub(super) fn cell_table_menu(&mut self, ctx: &egui::Context, (text, rel): (&str, &Path)) {
        let Some(ask) = self.grid.ask.take() else { return };
        let hit = ask.buf.as_ref().and_then(|(buf, at)| cell_formula(buf, *at)).map(|h| h.in_cell((ask.table, ask.cell.0, ask.cell.1)));
        self.open_table_menu(ctx, ask, hit, (text, rel));
    }

    fn open_table_menu(&mut self, ctx: &egui::Context, ask: MenuAsk, hit: Option<Hit>, (text, rel): (&str, &Path)) {
        self.table_menu = Some(TableMenu { ask, hit, rel: rel.to_path_buf(), text: text.to_string(), keys: menu_key::Keys::new(ctx) });
        self.grid.menu_open = true;
        ctx.request_repaint();
    }

    /// Draw the menu when it is open. A choice, Escape, a press elsewhere and a changed note close it.
    pub(super) fn show_table_menu(&mut self, ctx: &egui::Context, (text, rel): (&str, &Path)) {
        let Some(mut menu) = self.table_menu.take() else { return };
        let (mut step, mut formula) = (None, None);
        let same = menu.rel == rel && menu.text == text;
        let area = egui::Area::new(self.id.with("table-cell-menu")).order(egui::Order::Foreground).fixed_pos(menu.ask.pos).constrain(true).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(150.0);
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    for (s, label) in size_entries() {
                        let entry = ui.button(label);
                        menu.keys.give(ui, &entry);
                        if entry.clicked() {
                            step = Some(s);
                        }
                    }
                    if let Some(hit) = &menu.hit {
                        ui.separator();
                        formula = formula_menu::entries(ui, hit).1;
                    }
                });
            });
        });
        let outside = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()).is_some_and(|p| !area.response.rect.contains(p));
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if same && step.is_none() && formula.is_none() && !escape && !outside {
            self.table_menu = Some(menu);
            return;
        }
        self.grid.menu_open = false;
        menu.keys.give_back(ctx);
        ctx.request_repaint();
        if !same {
            return;
        }
        if let Some(step) = step {
            let sizes = stepped(&menu.ask.sizes, menu.ask.cell, step);
            self.table_edit = Some((menu.ask.table, Change::Meta(Meta { cells: menu.ask.cells, sizes })));
        }
        if let (Some(choice), Some(hit)) = (formula, menu.hit) {
            formula_menu::choose(ctx, formula_menu::Pick { choice, hit, rel: menu.rel });
        }
    }
}
