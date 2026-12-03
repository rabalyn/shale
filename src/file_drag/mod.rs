//! Files of the file list dragged onto an open note, onto a mail being written, or chosen from the file
//! list's menu or key (#998): a link in the note or in the mail's body, or an attachment. Chat is not a
//! target (#847).
//!
//! * [`links`] builds the text of a link in the forms of the link completion (EDIT-202), for several items
//!   (EDIT-203) and says what a folder does (EDIT-204).
//! * [`decide`] says what a drop on a target does, and the label at the pointer (EDIT-206).
//! * `ui` finds the target under the pointer, paints the feedback, carries the drop out and handles Esc
//!   (EDIT-207), and the menu and key entries (EDIT-208, MAIL-249).
//!
//! The drag is the file list's own ([`crate::panels::TreeDrag`], VAULT-015); over a target of this module the
//! file list does not also move the file.

pub mod decide;
pub mod links;
mod ui;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;

use eframe::egui::{self, Galley, Pos2, Rect};
use std::sync::Arc;

/// Where the window of the mail being written and the text of its body were drawn in a frame (MAIL-246).
#[derive(Clone)]
pub struct ComposeAreas {
    /// the frame of the window that drew them (an old one means the mail is not on screen)
    pub frame: u64,
    pub window: Rect,
    pub body: Rect,
    /// the layout of the body's text and where it starts: the place of a drop in it (MAIL-247)
    pub text: (Arc<Galley>, Pos2),
}

/// Cancel the drag of a file of the file list, if there is one: Esc (EDIT-207). True when one was cancelled.
pub fn cancel_drag(ctx: &egui::Context) -> bool {
    let dragging = egui::DragAndDrop::has_payload_of_type::<crate::panels::TreeDrag>(ctx);
    if dragging {
        egui::DragAndDrop::clear_payload(ctx);
    }
    dragging
}
