//! Go to a heading of the open note (`global.go_to_heading`, KEY-074): the window with its headings and the jump.

use super::{Modal, ShaleApp, View};
use eframe::egui;
use std::path::Path;

impl ShaleApp {
    /// Open the list of the headings of the open note; nothing when no note is open (KEY-074).
    pub(crate) fn open_headings(&mut self) {
        let Some(View::Note(rel)) = self.tabbar.tabs.get(self.tabbar.active).map(|t| t.view.clone()) else { return };
        if self.notes.contains_key(&rel) {
            self.modal = Some(Modal::Headings { rel, query: String::new(), sel: 0 });
        }
    }

    /// Draw the window of the headings of the note `rel`; a pick jumps and closes it. False when it is done.
    pub(crate) fn headings_window(&mut self, ctx: &egui::Context, rel: &Path, query: &mut String, sel: &mut usize) -> bool {
        let out = match self.notes.get(rel) {
            Some(doc) => crate::heading_list::show(ctx, &doc.text, query, sel, &self.keymap),
            None => crate::heading_list::Outcome { keep: false, jump: None },
        };
        if let Some(line) = out.jump {
            self.jump_to_heading(rel, line);
        }
        out.keep
    }

    /// Jump to the heading on `line` of the open note `rel`: the cursor goes there in the editor, the reading view scrolls
    /// to it (LINK-015), and the keyboard is in the note.
    pub(crate) fn jump_to_heading(&mut self, rel: &Path, line: usize) {
        let reading = self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.reading && t.view == View::Note(rel.to_path_buf()));
        if reading {
            self.tabbar.tabs[self.tabbar.active].reader_line = Some(line);
        } else {
            self.goto_match(rel, line, 0);
            self.focus_editor();
        }
    }
}
