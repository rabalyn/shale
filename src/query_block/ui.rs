//! The block in a view (QUERY-033, QUERY-035): the reading view and the editor ask for the result of a
//! block, draw it with the renderer, and say what the pointer did on its entries: the pointer resting on
//! an entry reports a hover and a single click reports a click, both for the peek of the note
//! (EDIT-168, [`crate::link_preview`]); a double click comes back as the note to open.

use super::store::{self, Shown};
use super::view::{self, Options};
use super::Block;
use crate::link_preview::{report_click, report_hover, Hover, Target};
use eframe::egui::{self, Rect, Ui};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a view needs of a block to draw it and to find its entries again.
pub struct Look {
    pub shown: Arc<Shown>,
    pub base: f32,
    /// the notes whose lines are folded away (QUERY-049)
    pub folded: Arc<HashSet<PathBuf>>,
}

/// What the view of a block gives back.
#[derive(Default)]
pub struct Outcome {
    /// a double click: the note to open, and whether in a new tab
    pub open: Option<(PathBuf, bool)>,
    /// the rows of the entries as drawn, for the editor (a press on one does not move its cursor)
    pub rows: Vec<Rect>,
    /// how many entries the block lists now (the keys of QUERY-036)
    pub entries: usize,
}

fn folded_id(host: &Path, block: &Block) -> egui::Id {
    egui::Id::unique("query-block-folded").with((host, block.lines.start))
}

impl Look {
    /// What a view draws of the block of the note `host`: what it shows now and which notes' lines
    /// are folded away (QUERY-049; kept while the window runs, not in the note).
    pub fn of(ctx: &egui::Context, host: &Path, block: &Block, base: f32) -> Look {
        let folded = ctx.data(|d| d.get_temp::<Arc<HashSet<PathBuf>>>(folded_id(host, block))).unwrap_or_default();
        Look { shown: shown(ctx, host, block), base, folded }
    }
}

/// What the block shows now: its lines read, or the error of its lines.
pub fn shown(ctx: &egui::Context, host: &Path, block: &Block) -> Arc<Shown> {
    match &block.spec {
        Ok(spec) => store::ask(ctx, host, spec),
        Err(why) => Arc::new(Shown::Error(why.clone())),
    }
}

/// The height the block needs (the editor reserves it in its text).
pub fn height(look: &Look, hint: bool) -> f32 {
    view::height(&look.shown, look.base, hint, &look.folded)
}

/// Draw the block of the note `host`, the entry `selected` marked, and report what the pointer did.
pub fn draw(ui: &mut Ui, host: &Path, block: &Block, look: &Look, selected: Option<usize>, hint: Option<&str>) -> Outcome {
    let id = ui.scope_id().with(("query-block", host, block.lines.start));
    let drawn = view::show(ui, id, &look.shown, &Options { base: look.base, selected, hint: hint.map(str::to_string), folded: look.folded.clone() });
    let mut out = Outcome::default();
    let Shown::Found { listed, .. } = &*look.shown else { return out };
    out.entries = listed.entries.len();
    let target = |i: usize, anchor: Rect| Hover { target: Target::Link { target: super::target_of(&listed.entries[i].rel), heading: None, from: host.to_path_buf() }, anchor };
    if let Some((i, row)) = drawn.hover {
        report_hover(ui.ctx(), target(i, row));
    }
    if let Some((i, row)) = drawn.clicked {
        report_click(ui.ctx(), target(i, row));
    }
    out.open = drawn.opened.map(|(i, new_tab)| (listed.entries[i].rel.clone(), new_tab));
    out.rows = drawn.rows;
    if let Some(rel) = drawn.fold {
        let mut folded = (*look.folded).clone();
        if !folded.remove(&rel) {
            folded.insert(rel);
        }
        ui.ctx().data_mut(|d| d.insert_temp(folded_id(host, block), Arc::new(folded)));
        ui.ctx().request_repaint();
    }
    out
}
