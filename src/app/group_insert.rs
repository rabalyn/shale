//! "Insert group…" of the command palette (PPL-041, #1314): pick a group of the address books, then the link or all its people, and
//! the text goes in at the cursor of the open note in place of the selection, as the insert of a template does. The people are the
//! group block of PPL-042. The same question is part of the people question of a template (`template_people.rs`).

use super::template_people::{group_notes, group_step, missing_text};
use super::{ShaleApp, View};
use crate::callout::attendees;
use crate::i18n::tr;
use crate::palette::{Flow, Step};
use crate::people::groups::insert::{self, How};
use crate::templates::InsertAt;
use std::path::Path;

impl ShaleApp {
    /// The flow of the command: the group, then the link or the people; nothing is written before the last answer.
    pub(super) fn palette_insert_group(&mut self, flow: &Flow) {
        let books = self.vdata.settings.book_folders();
        let groups = self.vault.as_ref().map(|v| group_notes(v, &books)).unwrap_or_default();
        if groups.is_empty() {
            self.toast(tr("group-insert-none"));
            return;
        }
        let Some(pick) = flow.choice(0) else {
            let options = groups.iter().map(|g| g.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).collect();
            self.palette.ask(Step::Choice { label: tr("group-insert-pick"), options, header: String::new(), footer: String::new() });
            return;
        };
        let Some(how) = flow.choice(1) else {
            let missing = self.vault.as_ref().zip(groups.get(pick)).map_or_else(Vec::new, |(v, g)| insert::not_found(v, &books, g));
            self.palette.ask(group_step(&missing));
            return;
        };
        let (Some(note), Some(group)) = (self.current_path(), groups.get(pick)) else { return };
        self.insert_group(&note, group, if how == 1 { How::People } else { How::Link });
    }

    /// The `!` menu asked for a contact group (EDIT-484).
    pub(crate) fn insert_group_asked(&mut self) {
        if let Some(ctx) = self.ctx.clone() {
            self.start_insert_group(&ctx);
        }
    }

    /// "Contact group…" of a menu or its key (EDIT-484): the questions of the command.
    pub(crate) fn start_insert_group(&mut self, ctx: &eframe::egui::Context) {
        self.register_palette_builtins();
        let flow = Flow::new(super::palette_commands::SOURCE, "group.insert", self.palette_context(ctx));
        self.run_palette_command(ctx, flow);
    }

    /// The list and the group of the line at byte `at` of `text` (the note `note`), when that line is a tick line of an attendee list
    /// with a link to a group and nothing else (EDIT-482): the line, the list's head line and the group note.
    pub(super) fn group_on_line(&self, note: &Path, text: &str, at: usize) -> Option<(usize, usize, std::path::PathBuf)> {
        let line = text.get(..at)?.matches('\n').count();
        let (head, target) = attendees::lone_link(text, line)?;
        let books = self.vdata.settings.book_folders();
        let vault = self.vault.as_ref()?;
        let group = vault.resolve(&target, Some(note)).filter(|rel| crate::people::groups::model::is_group_note(vault, &books, rel))?;
        Some((line, head, group))
    }

    /// "Put in its people" (EDIT-482): the group block in the place of the line with the group's link, as one step of undo.
    pub(super) fn put_group_people(&mut self, note: &Path, doc: &str, at: usize) {
        let Some((line, head, group)) = self.group_on_line(note, doc, at) else { return };
        let books = self.vdata.settings.book_folders();
        let Some(vault) = self.vault.as_ref() else { return };
        let present = attendees::linked(doc, line, Some(line)).iter().filter_map(|t| vault.resolve(t, Some(note))).collect();
        let Some(found) = insert::for_box(vault, &books, &group, Some(note), &present) else { return };
        let root = vault.root.clone();
        let placed = found.block.and_then(|block| attendees::group_instead(doc, head, line, &block));
        let mut said = Vec::new();
        if placed.is_none() && found.already.is_empty() && found.missing.is_empty() {
            let name = group.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            said.push(crate::i18n::tr_args("attendees-group-empty", &[("name", name.as_str())]));
        }
        if !found.missing.is_empty() {
            said.push(missing_text(&found.missing));
        }
        if !found.already.is_empty() {
            said.push(crate::i18n::tr_args("attendees-group-already", &[("names", found.already.join(", ").as_str())]));
        }
        if !said.is_empty() {
            self.toast(said.join(" "));
        }
        let Some((replace, body)) = placed else { return };
        let cursor = body.len();
        let at = InsertAt { root, note: note.to_path_buf(), replace, seen: std::sync::Arc::new(doc.to_string()) };
        self.put_template(at, body, cursor, None);
    }

    /// Put the link to `group`, or its people as a group block, into the open note `note` at the cursor, in place of the selection.
    pub(crate) fn insert_group(&mut self, note: &Path, group: &Path, how: How) {
        let books = self.vdata.settings.book_folders();
        let Some(text) = self.vault.as_ref().and_then(|v| insert::for_group(v, &books, group, Some(note), how)) else { return };
        let missing = match (how, self.vault.as_ref()) {
            (How::People, Some(v)) => insert::not_found(v, &books, group),
            _ => vec![],
        };
        if !missing.is_empty() {
            self.toast(missing_text(&missing));
        }
        let doc = self.notes.get(note).map(|d| d.text.clone());
        let tab = self.tabbar.tabs.iter().find(|t| t.view == View::Note(note.to_path_buf()) && !t.reading);
        let (Some(doc), Some(tab)) = (doc, tab) else {
            self.toast(tr("tpl-merge-closed"));
            return;
        };
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let replace = match &self.ctx {
            Some(c) => tab.editor.selection_bytes(c, &doc),
            None => doc.len()..doc.len(),
        };
        // all people picked with the cursor in an attendee list go into the list (PPL-042, EDIT-469)
        let listed = (how == How::People).then(|| attendees::box_at(&doc, replace.start).and_then(|head| attendees::group_place(&doc, head, &text))).flatten();
        if let Some((replace, body)) = listed {
            let cursor = body.len();
            let at = InsertAt { root, note: note.to_path_buf(), replace, seen: std::sync::Arc::new(doc.to_string()) };
            return self.put_template(at, body, cursor, None);
        }
        // a block starts a line and ends one, wherever the cursor is
        let body = match how {
            How::Link => text,
            How::People => {
                let lead = if replace.start == 0 || doc.as_bytes().get(replace.start - 1) == Some(&b'\n') { "" } else { "\n" };
                let tail = if replace.end >= doc.len() || doc.as_bytes().get(replace.end) == Some(&b'\n') { "" } else { "\n" };
                format!("{lead}{text}{tail}")
            }
        };
        let cursor = body.len();
        let at = InsertAt { root, note: note.to_path_buf(), replace, seen: std::sync::Arc::new(doc.to_string()) };
        self.put_template(at, body, cursor, None);
    }
}
