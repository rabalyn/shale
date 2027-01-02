//! The sizes of the sidebars, the panes and the picture at the cursor by keyboard (LAY-018, NAV-034, EDIT-052, UX-002): the same
//! steps a drag makes.

use super::{sidebar_width, ShaleApp, LEFT_RANGE, LEFT_WIDTH, MIN_PANE_W, RIGHT_RANGE, RIGHT_WIDTH};
use crate::app::panes::drag_weights;
use crate::app::View;
use crate::keys::Action;

/// How far one press moves a border, in points.
const STEP: f32 = 20.0;
/// How far one press changes the width of a picture.
const PICTURE_STEP: f32 = 50.0;

impl ShaleApp {
    pub(crate) fn resize_action(&mut self, action: Action) {
        match action {
            Action::SidebarLeftWider => self.resize_sidebar(true, STEP),
            Action::SidebarLeftNarrower => self.resize_sidebar(true, -STEP),
            Action::SidebarRightWider => self.resize_sidebar(false, STEP),
            Action::SidebarRightNarrower => self.resize_sidebar(false, -STEP),
            Action::PaneWider => self.resize_pane(STEP),
            Action::PaneNarrower => self.resize_pane(-STEP),
            Action::PictureWider => self.step_picture(PICTURE_STEP),
            Action::PictureNarrower => self.step_picture(-PICTURE_STEP),
            _ => {}
        }
    }

    /// The editor writes the new width into the link in its next frame, as after a drag (EDIT-052).
    fn step_picture(&mut self, by: f32) {
        // only where a drag could do it: an editor in edit mode of a note that may be written, no dialog
        let Some(frame) = self.ctx.as_ref().filter(|_| self.modal.is_none()).map(|c| c.cumulative_frame_nr()) else { return };
        let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) else { return };
        let View::Note(rel) = &tab.view else { return };
        if !tab.reading && self.notes.get(rel).is_some_and(|d| d.unreadable.is_none()) {
            tab.editor.width_step = Some((by, frame));
        }
    }

    /// A hidden sidebar has no width to change.
    fn resize_sidebar(&mut self, left: bool, by: f32) {
        let (shown, stored, default, range) = if left { (self.cfg.show_left, self.cfg.widths.left_sidebar_width, LEFT_WIDTH, LEFT_RANGE) } else { (self.cfg.show_right, self.cfg.widths.right_sidebar_width, RIGHT_WIDTH, RIGHT_RANGE) };
        if !shown {
            return;
        }
        let width = (sidebar_width(stored, default, range.clone()) + by).clamp(*range.start(), *range.end()).round();
        if left {
            self.cfg.widths.left_sidebar_width = Some(width as u32);
        } else {
            self.cfg.widths.right_sidebar_width = Some(width as u32);
        }
        self.side.set_widths[usize::from(!left)] = Some(width);
        self.save_config();
    }

    /// The focused pane takes from (gives to) the one on its right, the last pane from the one on its left.
    fn resize_pane(&mut self, by: f32) {
        let (n, focused) = (self.panes.len(), self.panes.focused);
        if n < 2 {
            return;
        }
        let total: f32 = self.panes.rects.iter().map(|r| r.width()).sum();
        let (border, delta) = if focused + 1 < n { (focused + 1, by) } else { (focused, -by) };
        self.panes.weights = drag_weights(&self.panes.weights, border, delta, total, MIN_PANE_W);
    }
}
