//! What a tree view beside a reading pane is made of, shared by the ticket tree of the add-ons (EXT-122, EXT-123) and the forge view (FRG-295, FRG-296):
//! the shape of a tree, the visible rows of one ([`flat`]), what the person opened and closed ([`folds`]), the parts a row is painted with and the two columns.

pub mod flat;
pub mod folds;

use crate::theme;
use eframe::egui::{self, vec2, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::sync::Arc;

/// A child of a branch: another branch (its place in [`Shape::branches`]) or an item (its place in the list the tree was built from).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Child {
    Branch(usize),
    Item(usize),
}

/// What the folds need of a branch.
pub trait Foldable {
    fn key(&self) -> &str;
    fn default_open(&self) -> bool;
}

/// A tree that [`flat`] walks and [`folds`] folds: the ticket tree and the forge tree (FRG-295).
pub trait Shape {
    type Branch: Foldable;
    fn roots(&self) -> &[usize];
    fn branches(&self) -> &[Self::Branch];
    fn children(branch: &Self::Branch) -> &[Child];
}

/// The height of a row.
const ROW_H: f32 = 24.0;

/// The height of a row, which grows with the text (CFG-100).
pub fn row_h() -> f32 {
    crate::fonts::px(ROW_H)
}
/// The indent of one level.
pub(crate) const INDENT: f32 = 16.0;
/// The most characters of a title, a state or a label that are laid out (a hostile value can be very long).
pub(crate) const MAX_SHOWN: usize = 160;
/// The arrow of a branch, open or closed.
pub(crate) fn paint_arrow(ui: &Ui, at: Pos2, open: bool) {
    let pts = if open { vec![at + Vec2::new(-4.0, -2.0), at + Vec2::new(0.0, 2.5), at + Vec2::new(4.0, -2.0)] } else { vec![at + Vec2::new(-2.0, -4.0), at + Vec2::new(2.5, 0.0), at + Vec2::new(-2.0, 4.0)] };
    ui.painter().add(egui::Shape::line(pts, Stroke::new(1.4, theme::palette().muted)));
}

/// `text` laid out on one line in `width`, cut with "…" when it does not fit (at most [`MAX_SHOWN`] characters are laid out); none when
/// there is no room for any of it.
pub(crate) fn elided(painter: &egui::Painter, text: &str, font: FontId, color: egui::Color32, width: f32) -> Option<Arc<egui::Galley>> {
    if width < 8.0 || text.is_empty() {
        return None;
    }
    let shown: String = text.chars().take(MAX_SHOWN).collect();
    let mut job = egui::text::LayoutJob::simple_singleline(shown, font, color);
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    Some(painter.layout_job(job))
}

/// The least width of the tree.
pub const MIN_TREE_W: f32 = 240.0;
/// The least width of the pane.
pub const MIN_PANE_W: f32 = 320.0;
/// The width of the border between them, which is the handle that is dragged.
pub const HANDLE_W: f32 = 8.0;
/// A view narrower than this shows the tree or the pane, not both: the tree and the pane at their least width and the border between.
pub const NARROW_BELOW: f32 = MIN_TREE_W + HANDLE_W + MIN_PANE_W;

/// The width of the tree in a view `avail` wide: the width that was set (or about a third of the view), at least [`MIN_TREE_W`] and so
/// that the pane keeps [`MIN_PANE_W`]. Only meant for a view that is not narrow.
pub fn tree_width(avail: f32, wanted: Option<f32>) -> f32 {
    let most = (avail - MIN_PANE_W - HANDLE_W).max(MIN_TREE_W);
    wanted.unwrap_or((avail * 0.38).clamp(MIN_TREE_W, 420.0)).clamp(MIN_TREE_W, most)
}

/// Two columns with a border between them that can be dragged: `side` draws the left one (`true`) and then the right one (`false`). The
/// width of the left one is `saved_width` (kept in the settings once the drag ends) and `dragging` while it is dragged. For a view that is
/// not narrow. Returns where the border is.
pub fn split(ui: &mut Ui, dragging: &mut Option<f32>, saved_width: &mut Option<u32>, mut side: impl FnMut(&mut Ui, bool)) -> Rect {
    let (avail, height) = (ui.available_width(), ui.available_height());
    let wanted = dragging.or(saved_width.map(|w| w as f32));
    let tree_w = tree_width(avail, wanted);
    let mut moved: Option<(f32, bool)> = None;
    let mut handle = Rect::NOTHING;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(vec2(tree_w, height), egui::Layout::top_down(egui::Align::Min), |ui| side(ui, true));
        let (rect, resp) = ui.allocate_exact_size(vec2(HANDLE_W, height), Sense::drag());
        let resp = resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        handle = rect;
        let hot = resp.hovered() || resp.dragged();
        let (line, colour) = if hot { (2.0, theme::palette().accent) } else { (1.0, theme::palette().border) };
        ui.painter().rect_filled(Rect::from_center_size(rect.center(), vec2(line, rect.height())), CornerRadius::ZERO, colour);
        if resp.dragged() {
            moved = Some((tree_w + resp.drag_delta().x, false));
        } else if resp.drag_stopped() {
            moved = Some((tree_w, true));
        }
        let rest = ui.available_width();
        ui.allocate_ui_with_layout(vec2(rest, height), egui::Layout::top_down(egui::Align::Min), |ui| side(ui, false));
    });
    if let Some((w, done)) = moved {
        let w = tree_width(avail, Some(w));
        if done {
            *dragging = None;
            *saved_width = Some(w.round() as u32);
        } else {
            *dragging = Some(w);
        }
    }
    handle
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-123
    #[test]
    fn ext_123_the_tree_is_given_its_width_and_the_pane_keeps_its_least_width() {
        let wide = 1400.0;
        assert_eq!(tree_width(wide, Some(300.0)), 300.0);
        assert_eq!(tree_width(wide, Some(10.0)), MIN_TREE_W, "not narrower than the least width");
        assert_eq!(tree_width(wide, Some(5000.0)), wide - MIN_PANE_W - HANDLE_W, "the pane keeps its least width");
        let default = tree_width(wide, None);
        assert!((MIN_TREE_W..=420.0).contains(&default));
        // the least window that is not narrow has both at their least width, and nothing more
        assert_eq!(tree_width(NARROW_BELOW, None), MIN_TREE_W);
        assert_eq!(tree_width(NARROW_BELOW, Some(400.0)), MIN_TREE_W);
        // a degenerate width never gives a width below the least or a NaN
        for avail in [0.0, 1.0, 100.0, f32::MAX] {
            let w = tree_width(avail, Some(f32::MAX));
            assert!(w >= MIN_TREE_W && w.is_finite() || avail == f32::MAX, "{avail} -> {w}");
        }
    }
}
