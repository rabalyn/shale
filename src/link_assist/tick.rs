//! The list of people on a presence line of an attendee list (EDIT-475): what is typed behind `- [ ] ` finds people as "Add person"
//! does, and a pick writes their link in its place. It also opens on an empty line that was just made (EDIT-474), with no row chosen,
//! so that Enter stays the text's until something is typed or an arrow key is pressed.

use super::at_names::{in_box, wiki_link, Names};
use super::LinkAssist;
use crate::callout::attendees;
use crate::editor::{BoxOut, EditorAction};
use crate::link_prefix::Open;
use crate::markdown;
use crate::vault::Vault;
use eframe::egui::{self, Key, Modifiers, Ui};
use egui::text::{CCursor, CCursorRange};
use std::path::Path;

/// No row is marked.
const NONE: usize = usize::MAX;

#[derive(Default)]
pub(super) struct Tick {
    /// the drawn list, apart from that of a link source
    pub(super) list: Open,
    names: Names,
    /// the start of the line the list is for
    line: Option<usize>,
    /// Esc was pressed on the line starting here
    dismissed: Option<usize>,
    /// no row is chosen: Enter and Tab are the text's
    waiting: bool,
    /// how many line breaks the text had before the keys of this frame
    breaks: Option<usize>,
    /// this frame: the link of the row picked by the keyboard
    pub(super) pick: Option<String>,
}

fn breaks(text: &str) -> usize {
    text.bytes().filter(|b| *b == b'\n').count()
}

impl Tick {
    pub(super) fn close(&mut self) {
        self.list.close();
        self.line = None;
        self.pick = None;
    }
}

impl LinkAssist {
    /// Before the text box: ↑↓ (Ctrl+J/K) choose, Enter or Tab pick once a row is chosen, Esc closes the list for this line.
    pub(super) fn take_tick_keys(&mut self, ui: &mut Ui, text: &str) {
        self.tick.breaks = Some(breaks(text));
        self.tick.pick = None;
        let n = self.tick.list.rows().count();
        if !self.tick.list.open {
            return;
        }
        if crate::overlay::take_esc(ui.ctx(), self.id.with("tick")) {
            self.tick.dismissed = self.tick.line;
            self.tick.close();
            return;
        }
        // (only the line that says everyone is in the box: the other keys are the text's)
        if n == 0 {
            return;
        }
        let (down, up) = ui.input_mut(|i| (super::down_key(i), super::up_key(i)));
        for down in [down.then_some(true), up.then_some(false)].into_iter().flatten() {
            if std::mem::take(&mut self.tick.waiting) {
                self.tick.list.sel = if down { 0 } else { n - 1 };
            } else {
                self.tick.list.step(down);
            }
        }
        if !self.tick.waiting && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Tab)) {
            self.tick.pick = self.tick.list.rows().nth(self.tick.list.sel.min(n - 1)).map(|r| r.link.clone());
        }
    }

    /// The `[!` list wrote a callout word: an attendee list with no line gets its first one.
    pub(super) fn start_box(&mut self, ui: &Ui, text: &mut String) {
        let sel = self.sel();
        let Some(cursor) = sel.get(ui.ctx()).map(|r| sel.byte_of(text, r.primary.index.0)) else { return };
        let Some((new, at)) = attendees::starter(text, cursor) else { return };
        *text = new;
        self.set_cursor_byte(ui, text, at);
    }

    /// After the text box: open, fill and draw the list of the line the cursor is on, and write its pick.
    pub(super) fn tick_step(&mut self, ui: &mut Ui, (note, text): (&Path, &mut String), vault: &Vault, out: &BoxOut, typing: bool) -> (bool, Option<EditorAction>) {
        let grew = self.tick.breaks.take().is_some_and(|n| breaks(text) > n);
        let typed_now = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Ime(egui::ImeEvent::Commit(_)))));
        let area = self.id.with("tick");
        let on_list = self.tick.list.open && ui.input(|i| i.pointer.interact_pos()).zip(ui.ctx().memory(|m| m.area_rect(area))).is_some_and(|(p, r)| r.contains(p));
        if on_list && !out.response.has_focus() {
            ui.ctx().memory_mut(|m| m.request_focus(self.id));
            ui.ctx().request_repaint();
        }
        let sel = self.sel();
        let cursor = out.cursor_range.filter(|r| r.is_empty()).or_else(|| on_list.then(|| sel.get(ui.ctx()).filter(|r| r.is_empty())).flatten());
        let free = (out.response.has_focus() || on_list) && typing && !self.ac_active && !self.media.active;
        let Some(cursor) = cursor.filter(|_| free).map(|r| out.byte_of(text, r.primary.index.0)) else {
            self.tick.close();
            return (false, None);
        };
        let line = text[..cursor].rfind('\n').map_or(0, |p| p + 1);
        self.tick.dismissed = self.tick.dismissed.filter(|d| *d == line);
        // the note is only searched for a box when the list is or may become open
        let may = self.tick.dismissed.is_none() && (self.tick.line == Some(line) || grew || typed_now);
        let opens = |t: &attendees::Typed| self.tick.line == Some(t.line) || if t.text.is_empty() { grew } else { typed_now };
        let Some(typed) = may.then(|| attendees::typed_at(text, cursor)).flatten().filter(opens) else {
            self.tick.close();
            return (false, None);
        };
        if self.tick.line != Some(typed.line) {
            self.tick.close();
            self.tick.line = Some(typed.line);
            self.tick.names = Names::default();
        }
        let mut names = std::mem::take(&mut self.tick.names);
        let line = text[..typed.line].matches('\n').count();
        // a line of a block inside the list takes no group
        let takes = || attendees::box_at(text, typed.start).is_some_and(|head| attendees::group_instead(text, head, line, "> [!group] g\n> - p").is_some());
        if let Some(listing) = self.fill_names(vault, true, &typed.text, &mut names, (&|| in_box(vault, note, text, line, Some(line)), &takes)) {
            // nothing typed, or only the row that would make a contact: a name can stay as text
            self.tick.waiting = typed.text.is_empty() || listing.rows.first().is_some_and(|r| !names.exists(&r.link));
            self.tick.list.listing = listing;
            self.tick.list.sel = if self.tick.waiting { NONE } else { 0 };
        }
        self.tick.names = names;
        let any = self.tick.list.rows().next().is_some() || self.tick.list.listing.hint.is_some();
        self.tick.list.open = any;
        let mut picked = self.tick.pick.take();
        if picked.is_none() && self.tick.list.open {
            let pos = out.below(markdown::byte_to_char(text, cursor));
            let drawn = self.tick.list.popup(ui, area, pos, None);
            self.tick.waiting &= self.tick.list.sel == NONE;
            picked = drawn.clicked.and_then(|c| self.tick.list.rows().nth(c.row).map(|r| r.link.clone()));
        }
        let Some(name) = picked else { return (false, None) };
        if let Some(group) = self.tick.names.group(&name) {
            let (block, said) = self.group_pick(vault, (note, text), &group, (line, Some(line)));
            let said = said.map(EditorAction::Say);
            let placed = block.and_then(|block| attendees::box_at(text, typed.start).and_then(|head| attendees::group_instead(text, head, line, &block)));
            self.tick.close();
            let Some((range, new)) = placed else { return (false, said) };
            let before = text.clone();
            let end = range.start + new.len();
            text.replace_range(range, &new);
            let end = CCursorRange::one(CCursor::new(markdown::byte_to_char(text, end)));
            sel.record_edit(ui.ctx(), &before, text, end);
            sel.set(ui.ctx(), end);
            ui.ctx().memory_mut(|m| m.request_focus(self.id));
            ui.ctx().request_repaint();
            self.tick_written = Some(before);
            return (true, said);
        }
        let new = !self.tick.names.exists(&name);
        let before = text.clone();
        let lead = if text[..typed.start].ends_with(' ') { "" } else { " " };
        let link = format!("{lead}{}", wiki_link(&name, None, false));
        text.replace_range(typed.start..cursor, &link);
        let end = CCursorRange::one(CCursor::new(markdown::byte_to_char(text, typed.start + link.len())));
        sel.record_edit(ui.ctx(), &before, text, end);
        sel.set(ui.ctx(), end);
        ui.ctx().memory_mut(|m| m.request_focus(self.id));
        ui.ctx().request_repaint();
        self.tick.close();
        self.tick_written = Some(before);
        (true, new.then_some(EditorAction::CreatePerson(name)))
    }
}
