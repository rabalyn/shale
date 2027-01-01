//! A long list of rows of different heights that draws only the rows in view (PERF-001): the rows
//! above and below are one empty space each, as high as the rows measured so far (and an estimate
//! for the rows never drawn), so the scroll bar keeps its length. A row above the view that turns
//! out higher or lower than it was taken to be moves the scroll position by the difference, so
//! what is in view stays where it is (PERF-095). The row with the keyboard focus and the ones next
//! to it are always drawn, and a row the focus moves to is scrolled to.

use eframe::egui::{style::ScrollAnimation, Id, Ui, UiBuilder, Vec2};
use std::collections::HashMap;

/// How far above and below the visible part rows are drawn too, so a scroll step finds them ready.
const MARGIN: f32 = 150.0;

#[derive(Default)]
pub struct RowHeights {
    /// per row: its height with the space after it, 0 while it was never drawn
    heights: Vec<f32>,
    /// how many rows the last call drew
    drawn: usize,
    /// the row that has the keyboard focus, as of the last call
    focused: Option<usize>,
}

impl RowHeights {
    /// Draw the rows `0..n` that are in view with `row` (called as `row(ui, index)`). `estimate`
    /// is the height of a row that was never drawn. Call it inside a scroll area, on the ui the
    /// list goes in. All rows are drawn while a selection is made in the list (TXT-005).
    pub fn show(&mut self, ui: &mut Ui, n: usize, estimate: f32, row: impl FnMut(&mut Ui, usize)) {
        let id = ui.make_persistent_id("rows");
        self.show_as(ui, n, estimate, |i| id.with(i), row);
    }

    /// [`RowHeights::show`] for a list whose rows move when others come or go above them: `key` names a row wherever it
    /// stands, so that the keyboard stays on its control (UX-002). No two rows have the same key.
    pub fn show_keyed(&mut self, ui: &mut Ui, n: usize, estimate: f32, key: impl Fn(usize) -> Id, row: impl FnMut(&mut Ui, usize)) {
        let id = ui.make_persistent_id("rows");
        self.show_as(ui, n, estimate, |i| id.with(key(i)), row);
    }

    fn show_as(&mut self, ui: &mut Ui, n: usize, estimate: f32, scope: impl Fn(usize) -> Id, mut row: impl FnMut(&mut Ui, usize)) {
        self.heights.resize(n, 0.0);
        let gap = ui.spacing().item_spacing.y;
        let top = ui.cursor().min.y;
        let clip = ui.clip_rect();
        let (from, to) = if crate::text_select::keeps_all(ui) { (f32::NEG_INFINITY, f32::INFINITY) } else { (clip.min.y - MARGIN, clip.max.y + MARGIN) };
        let held = self.focused.filter(|f| *f < n);
        // the rows to draw, each with where it starts and how high it is taken to be
        let mut draw: Vec<(usize, f32, f32)> = Vec::new();
        let (mut y, mut last) = (0.0, (0.0, 0.0));
        for (i, &known) in self.heights.iter().enumerate() {
            let h = if known > 0.0 { known } else { estimate + gap };
            let in_view = top + y + h >= from && top + y <= to;
            if in_view || held.is_some_and(|f| i + 1 >= f && i <= f + 1) {
                draw.push((i, y, h));
            }
            last = (y, h);
            y += h;
        }
        let total = y;
        // everything is above the view (the list got shorter than the scroll position): the end
        if draw.is_empty() && n > 0 && top + total < from {
            draw.push((n - 1, last.0, last.1));
        }
        self.drawn = draw.len();
        let (mut end, mut moved, mut focused) = (0.0, 0.0, None);
        for (i, at, taken) in draw {
            // (`add_space` adds no spacing after itself, and each row's height has its gap in it)
            if at - end > 0.0 {
                ui.add_space(at - end);
            }
            let shown = ui.scope_builder(UiBuilder::new().scope_id(scope(i)), |ui| row(ui, i));
            let rect = shown.response.rect;
            let height = rect.height() + gap;
            if top + at + taken <= clip.min.y {
                moved += height - taken;
            }
            self.heights[i] = height;
            end = at + taken;
            // the focus may have moved to this row while it was drawn
            let focus = ui.memory(|m| m.focused()).and_then(|f| ui.ctx().read_response(f));
            if focus.is_some_and(|f| f.layer_id == ui.layer_id() && rect.expand(1.0).contains(f.rect.center())) {
                focused = Some(i);
                if self.focused != Some(i) && !clip.intersects(rect) {
                    ui.scroll_to_rect(rect, None);
                }
            }
        }
        self.focused = focused;
        if total - end > 0.0 {
            ui.add_space(total - end);
        }
        if f32::abs(moved) > 0.5 {
            ui.scroll_with_delta_animation(Vec2::new(0.0, -moved), ScrollAnimation::none());
            ui.ctx().request_discard("rows above the view changed height");
            ui.ctx().request_repaint();
        }
    }

    /// How many rows the last call drew (tests).
    #[cfg(test)]
    pub fn drawn(&self) -> usize {
        self.drawn
    }
}

/// The lists of the panels that show the same kind of list in several places (LAY-031): one set of heights for each place,
/// so that two widths do not correct each other.
#[derive(Default)]
pub struct RowLists(HashMap<Id, RowHeights>);

impl RowLists {
    /// [`RowHeights::show`] for the list `name` of this place.
    pub fn show(&mut self, ui: &mut Ui, name: &str, n: usize, estimate: f32, row: impl FnMut(&mut Ui, usize)) {
        let id = ui.make_persistent_id(("rows", name));
        self.0.entry(id).or_default().show_as(ui, n, estimate, |i| id.with(i), row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, Pos2, RawInput, Rect, Vec2};

    fn run(rows: &mut RowHeights, ctx: &egui::Context, n: usize, scroll: f32, seen: &mut Vec<usize>) {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::ScrollArea::vertical().vertical_scroll_offset(scroll).auto_shrink([false, false]).show(ui, |ui| {
                rows.show(ui, n, 20.0, |ui, i| {
                    seen.push(i);
                    // rows of two heights
                    ui.label(if i % 3 == 0 { "one\ntwo" } else { "one" });
                });
            });
        });
        out.textures_delta.clear();
    }

    // spec: PERF-001
    #[test]
    fn perf_001_a_long_list_draws_only_the_rows_in_view_and_finds_the_others_when_scrolled_to() {
        let ctx = egui::Context::default();
        let mut rows = RowHeights::default();
        let mut seen = vec![];
        run(&mut rows, &ctx, 5000, 0.0, &mut seen);
        assert!(seen.first() == Some(&0) && rows.drawn() < 60 && rows.drawn() > 5, "{} rows drawn", rows.drawn());
        // a second frame knows the heights of the rows drawn and draws the same rows
        let before = rows.drawn();
        seen.clear();
        run(&mut rows, &ctx, 5000, 0.0, &mut seen);
        assert!(rows.drawn() <= before + 2);
        // scrolled far down: other rows, still few
        seen.clear();
        run(&mut rows, &ctx, 5000, 60_000.0, &mut seen);
        run(&mut rows, &ctx, 5000, 60_000.0, &mut seen);
        assert!(seen.iter().any(|&i| i > 2000) && rows.drawn() < 60, "drew {:?}", seen.iter().copied().max());
        // a list that got short while scrolled far down still draws its last rows
        seen.clear();
        run(&mut rows, &ctx, 10, 60_000.0, &mut seen);
        run(&mut rows, &ctx, 10, 60_000.0, &mut seen);
        assert!(rows.drawn() > 0 && seen.contains(&9), "{seen:?}");
        // an empty list draws nothing and does not fail
        run(&mut rows, &ctx, 0, 0.0, &mut seen);
        assert_eq!(rows.drawn(), 0);
    }

    /// Rows of buttons in a view of 300 points; says which row has the focus and whether it is in view.
    fn focus_frame(rows: &mut RowHeights, ctx: &egui::Context, events: Vec<egui::Event>) -> Option<(usize, bool)> {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))), events, ..Default::default() };
        let mut focused = None;
        let mut out = ctx.run_ui(raw, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                rows.show(ui, 500, 20.0, |ui, i| {
                    let r = ui.button(format!("row {i}"));
                    if r.has_focus() {
                        focused = Some((i, ui.clip_rect().intersects(r.rect)));
                    }
                });
            });
        });
        out.textures_delta.clear();
        focused
    }

    fn tab(rows: &mut RowHeights, ctx: &egui::Context) -> Option<(usize, bool)> {
        let key = |pressed| egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        focus_frame(rows, ctx, vec![key(true)]);
        focus_frame(rows, ctx, vec![key(false)]);
        // (the scroll to the focused row is animated)
        for _ in 0..30 {
            focus_frame(rows, ctx, vec![]);
        }
        focus_frame(rows, ctx, vec![])
    }

    // spec: PERF-093
    #[test]
    fn perf_093_tab_walks_past_the_rows_in_view_and_the_focused_row_keeps_the_focus_when_scrolled_away() {
        let ctx = egui::Context::default();
        let mut rows = RowHeights::default();
        focus_frame(&mut rows, &ctx, vec![]);
        for n in 0..60 {
            let got = tab(&mut rows, &ctx);
            assert_eq!(got, Some((n, true)), "Tab number {n}");
        }
        // the wheel takes the view far from the focused row: it stays focused, and Tab goes on from it
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -3000.0), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel };
        focus_frame(&mut rows, &ctx, vec![egui::Event::PointerMoved(Pos2::new(100.0, 100.0))]);
        focus_frame(&mut rows, &ctx, vec![wheel]);
        for _ in 0..20 {
            focus_frame(&mut rows, &ctx, vec![]);
        }
        assert_eq!(focus_frame(&mut rows, &ctx, vec![]).map(|(i, _)| i), Some(59), "still focused out of view");
        assert_eq!(tab(&mut rows, &ctx), Some((60, true)), "Tab goes to the next row and the view comes to it");
    }

    /// One frame of a list of 400 rows of one to five lines: `jump` sets the scroll offset before
    /// it, `wheel` scrolls up as the wheel does. Returns where each row drawn is on the screen.
    fn placed(rows: &mut RowHeights, ctx: &egui::Context, mut jump: Option<f32>, mut wheel: Option<f32>) -> HashMap<usize, f32> {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))), ..Default::default() };
        let mut at = HashMap::new();
        let mut out = ctx.run_ui(raw, |ui| {
            let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
            // only in the first pass: a second one keeps what the list corrected
            if let Some(o) = jump.take() {
                area = area.vertical_scroll_offset(o);
            }
            at.clear();
            area.show(ui, |ui| {
                rows.show(ui, 400, 20.0, |ui, i| {
                    at.insert(i, ui.cursor().min.y);
                    ui.label(vec!["a line"; 1 + i % 5].join("\n"));
                });
                if let Some(by) = wheel.take() {
                    ui.scroll_with_delta_animation(Vec2::new(0.0, by), ScrollAnimation::none());
                }
            });
        });
        out.textures_delta.clear();
        at
    }

    /// Frames until what a scroll and the measuring after it changed is on the screen.
    fn settled(rows: &mut RowHeights, ctx: &egui::Context) -> HashMap<usize, f32> {
        for _ in 0..4 {
            placed(rows, ctx, None, None);
        }
        placed(rows, ctx, None, None)
    }

    // spec: PERF-095
    #[test]
    fn perf_095_the_scroll_position_stays_steady_while_rows_of_other_heights_are_measured() {
        let ctx = egui::Context::default();
        let mut rows = RowHeights::default();
        placed(&mut rows, &ctx, None, None);
        // far down at once: the rows above were never drawn, so their heights are estimates
        placed(&mut rows, &ctx, Some(5000.0), None);
        let mut before = settled(&mut rows, &ctx);
        let step = 60.0;
        for n in 0..30 {
            let (&row, &y) = before.iter().filter(|(_, y)| **y >= 0.0 && **y < 200.0).min_by_key(|(i, _)| **i).unwrap_or_else(|| panic!("step {n}: nothing in view"));
            placed(&mut rows, &ctx, None, Some(step));
            let after = settled(&mut rows, &ctx);
            let moved = after.get(&row).unwrap_or_else(|| panic!("step {n}: row {row} is not drawn")) - y;
            assert!((moved - step).abs() < 2.0, "step {n}: row {row} moved by {moved}, the scroll by {step}");
            before = after;
        }
    }
}
