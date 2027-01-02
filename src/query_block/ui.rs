//! The block in a view (QUERY-033, QUERY-035): the reading view and the editor ask for the result of a
//! block, draw it with the renderer, and say what the pointer did on its entries: the pointer resting on
//! an entry reports a hover and a single click reports a click, both for the peek of the note
//! (EDIT-168, [`crate::link_preview`]); a double click comes back as the note to open.

use super::store::{self, Shown};
use super::view::{self, Options};
use super::Block;
use crate::link_preview::{report_click, report_hover, Hover, Target};
use eframe::egui::{self, Rect, Ui};
use std::collections::{HashMap, HashSet};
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

/// The folded notes of every block while the window runs (QUERY-049): the file the block is in, then
/// the block's first line. One value, so that a rename or a move can take it along (QUERY-055).
#[derive(Clone, Default)]
struct Folds(HashMap<PathBuf, HashMap<usize, Arc<HashSet<PathBuf>>>>);

impl Folds {
    /// What moved takes its new path: the folded notes, then the files the blocks are in. An entry
    /// already kept at the new path of a file is replaced.
    fn moved(&mut self, remap: impl Fn(&Path) -> Option<PathBuf>) {
        for folded in self.0.values_mut().flat_map(HashMap::values_mut) {
            if folded.iter().any(|p| remap(p).is_some()) {
                *folded = Arc::new(folded.iter().map(|p| remap(p).unwrap_or_else(|| p.clone())).collect());
            }
        }
        let at: Vec<(PathBuf, PathBuf)> = self.0.keys().filter_map(|host| Some((host.clone(), remap(host)?))).collect();
        let taken: Vec<_> = at.into_iter().filter_map(|(from, to)| Some((to, self.0.remove(&from)?))).collect();
        self.0.extend(taken);
    }
}

fn folds_id() -> egui::Id {
    egui::Id::unique("query-block-folded")
}

/// Change the folded notes of the blocks.
fn change_folds(ctx: &egui::Context, change: impl FnOnce(&mut Folds)) {
    ctx.data_mut(|d| change(Arc::make_mut(d.get_temp_mut_or_default::<Arc<Folds>>(folds_id()))));
}

/// The folds follow a rename or a move (QUERY-055); `remap` must not use `ctx`.
pub fn moved(ctx: &egui::Context, remap: impl Fn(&Path) -> Option<PathBuf>) {
    change_folds(ctx, |folds| folds.moved(remap));
}

impl Look {
    /// What a view draws of the block of the note `host`: what it shows now and which notes' lines
    /// are folded away (QUERY-049; kept while the window runs, not in the note).
    pub fn of(ctx: &egui::Context, host: &Path, block: &Block, base: f32) -> Look {
        let folds = ctx.data(|d| d.get_temp::<Arc<Folds>>(folds_id()));
        let folded = folds.and_then(|f| f.0.get(host)?.get(&block.lines.start).cloned()).unwrap_or_default();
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
        change_folds(ui.ctx(), |folds| {
            folds.0.entry(host.to_path_buf()).or_default().insert(block.lines.start, Arc::new(folded));
        });
        ui.ctx().request_repaint();
    }
    out
}
