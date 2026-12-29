//! The list of a link source opened at a place in a text, without its prefix (EXT-444): what the palette and a menu call. It is the list of the typed prefix
//! (the same rows, keys and drawing) with a search field of its own. The text is untouched until the pick, which is one change and one step of undo.

use super::at_names::{in_box, wiki_link, Names, NOTES, PEOPLE};
use super::LinkAssist;
use crate::editor::{BoxOut, EditorAction};
use crate::markdown;
use eframe::egui::{self, text::CCursor, text::CCursorRange, Pos2, Rect, Ui};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The bytes on each side of the place that must be as they were for a pick to be written (the whole note is not kept or compared).
const AROUND: usize = 64;

/// The list asked for, or open.
pub(super) struct At {
    owner: String,
    /// none until the first frame has read where the caret is
    place: Option<Place>,
    query: String,
    /// the list is to stand on Download once its rows are there (EXT-445)
    download: bool,
    /// the rows of the list of notes or of people
    names: Names,
    /// the person goes to the end of an attendee list, not to the caret (EDIT-468)
    attendee: Option<Attendee>,
}

/// The attendee list a picked person is added to.
struct Attendee {
    /// a byte of its head line when it was asked for
    head: usize,
    /// what is written before the link, set by the first frame
    lead: String,
}

/// The place a pick is written at, with what stood there when the list was opened.
#[derive(Clone)]
struct Place {
    /// the note the text box showed
    note: PathBuf,
    /// the selection in bytes, empty for a caret
    range: Range<usize>,
    /// the char the list stands under
    ch: usize,
    around: Range<usize>,
    was: String,
    /// the bytes of the front matter above, which `range` and `around` move with; none for a selection inside it
    head: Option<usize>,
}

/// The bytes of the front matter `text` begins with.
fn front_len(text: &str) -> usize {
    text.split_inclusive('\n').take(markdown::front_matter_lines(text)).map(str::len).sum()
}

impl Place {
    fn new(note: &Path, text: &str, range: Range<usize>) -> Place {
        let head = Some(front_len(text)).filter(|&head| range.start >= head);
        let mut from = range.start.saturating_sub(AROUND).max(head.unwrap_or(0));
        while !text.is_char_boundary(from) {
            from -= 1;
        }
        let mut to = (range.end + AROUND).min(text.len());
        while !text.is_char_boundary(to) {
            to += 1;
        }
        Place { note: note.to_path_buf(), ch: markdown::byte_to_char(text, range.start), range, around: from..to, was: text[from..to].to_string(), head }
    }

    /// The place in `text`, moved by what the front matter above it grew or shrank: an autosave that stamps `created:` and `modified:` while the list is open
    /// leaves the body as it was. None when the text around the place is another one.
    fn moved_to(&self, text: &str) -> Option<Place> {
        let old = self.head?;
        let new = front_len(text);
        let moved = |range: &Range<usize>| range.start - old + new..range.end - old + new;
        let around = moved(&self.around);
        (text.get(around.clone()) == Some(self.was.as_str())).then(|| {
            let range = moved(&self.range);
            Place { ch: markdown::byte_to_char(text, range.start), range, around, was: self.was.clone(), note: self.note.clone(), head: Some(new) }
        })
    }

    fn unchanged(&self, text: &str) -> bool {
        text.get(self.around.clone()) == Some(self.was.as_str())
    }
}

/// What was picked.
enum Chosen {
    Link(crate::link_prefix::Picked),
    Document(crate::dms::completion::Row),
    /// a note or a person by the text of its link; `new`: it has to be made
    Name {
        name: String,
        person: bool,
        new: bool,
    },
}

impl LinkAssist {
    /// Asks for the list of the link source `owner` at the caret or selection of the text box, opened in its next frame (EXT-444).
    pub fn ask_at(&mut self, owner: &str) {
        self.ac_active = false;
        self.media.active = false;
        self.ext.close();
        self.dms.open = false;
        self.dms.flip = false;
        self.at = Some(At { owner: owner.to_string(), place: None, query: String::new(), download: false, names: Names::default(), attendee: None });
    }

    /// [`LinkAssist::ask_at`] with Download chosen: what "insert from" a source calls (EXT-445).
    pub fn ask_download_at(&mut self, owner: &str) {
        self.ask_at(owner);
        if let Some(at) = self.at.as_mut() {
            at.download = true;
        }
    }

    /// Asks for the list of people for the attendee list whose head line holds byte `head`: the pick is added at the end of that
    /// box (EDIT-468), and nothing is written without one.
    pub fn ask_attendee(&mut self, head: usize) {
        self.ask_at(PEOPLE);
        if let Some(at) = self.at.as_mut() {
            at.attendee = Some(Attendee { head, lead: String::new() });
        }
    }

    /// A list at a place is asked for or open: its search field has the keyboard, which the text box does not take back.
    pub fn place_open(&self) -> bool {
        self.at.is_some()
    }

    /// [`LinkAssist::after`] for a text box that can have a list at a place: that list while there is one, else the typed lists.
    pub fn after_or_at(&mut self, ui: &mut Ui, (note, text): (&Path, &mut String), vault: &crate::vault::Vault, output: &egui::text_edit::TextEditOutput, typing: bool, handled: bool) -> (bool, Option<EditorAction>) {
        // (only the text of a note has a place a downloaded file can be embedded at, EXT-441)
        self.downloads = crate::vault::kind_of(note) == crate::vault::FileKind::Note;
        let Some(at) = self.at.take() else {
            let (changed, action) = self.after(ui, text, vault, output, typing, handled);
            let out = BoxOut::of(output, self.sel(), ui.clip_rect());
            let (ticked, made) = self.tick_step(ui, (note, text), vault, &out, typing);
            return (changed || ticked, action.or(made));
        };
        let out = BoxOut::of(output, self.sel(), ui.clip_rect());
        self.tick.close();
        self.at_list(ui, (note, text), vault, &out, at)
    }

    /// One frame of the list at a place: draw it, write the link of a pick, or close it (Esc, a click outside).
    fn at_list(&mut self, ui: &mut Ui, (note, text): (&Path, &mut String), vault: &crate::vault::Vault, out: &BoxOut, mut at: At) -> (bool, Option<EditorAction>) {
        let fresh = at.place.is_none();
        // (Esc was taken by the keys of the list, which closed it)
        // (another note in the same box is not the place the list was opened at)
        if !fresh && (!self.ext.open && !self.dms.open || at.place.as_ref().is_some_and(|p| p.note != note)) {
            self.close_at(ui, true);
            return (false, None);
        }
        let place = match at.place.clone() {
            Some(place) => {
                let place = place.moved_to(text).unwrap_or(place);
                at.place = Some(place.clone());
                place
            }
            None => {
                let place = match at.attendee.as_mut() {
                    Some(a) => {
                        let line = text.as_bytes().iter().take(a.head).filter(|b| **b == b'\n').count();
                        let Some((end, lead)) = crate::callout::attendees::person_place(text, line) else {
                            self.close_at(ui, true);
                            return (false, Some(EditorAction::Say(crate::i18n::tr("attendees-box-gone"))));
                        };
                        a.lead = lead;
                        Place::new(note, text, end..end)
                    }
                    None => self.selected_place(ui, note, text),
                };
                at.query = text[place.range.clone()].split_whitespace().collect::<Vec<_>>().join(" ");
                at.place = Some(place.clone());
                place
            }
        };
        let (id, pos, before) = (self.id.with("at"), out.below(place.ch), at.query.clone());
        self.ext.line = Some(out.line(place.ch));
        let (picked, rect) = if at.owner == crate::dms::completion::OWNER {
            self.at_documents(ui, id, pos, &mut at.query)
        } else if at.owner == NOTES || at.owner == PEOPLE {
            self.at_name_rows(ui, id, pos, (vault, text), &mut at)
        } else {
            let Some(drawn) = self.at_rows(ui, id, pos, &mut at) else {
                self.close_at(ui, true);
                return (false, None);
            };
            drawn
        };
        if at.query != before {
            ui.ctx().request_repaint();
        }
        if let Some(picked) = picked {
            if let (Chosen::Name { name, .. }, Some(a)) = (&picked, at.attendee.as_ref()) {
                if let Some(group) = at.names.group(name) {
                    let written = self.write_group(ui, (note, text), vault, (&place, &a.lead), &group);
                    self.close_at(ui, true);
                    return written;
                }
            }
            let written = self.write_at(ui, text, (&place, at.attendee.as_ref().map(|a| a.lead.as_str())), picked);
            self.close_at(ui, true);
            return written;
        }
        if !fresh && ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))) {
            self.close_at(ui, false);
            return (false, None);
        }
        self.at = Some(at);
        (false, None)
    }

    fn selected_place(&self, ui: &Ui, note: &Path, text: &str) -> Place {
        let sel = self.sel();
        let range = match sel.get(ui.ctx()) {
            Some(r) => {
                let (a, b) = (sel.byte_of(text, r.primary.index.0), sel.byte_of(text, r.secondary.index.0));
                a.min(b)..a.max(b)
            }
            None => text.len()..text.len(),
        };
        Place::new(note, text, range)
    }

    /// The rows of a source of the registry for the search field; none when the source is gone.
    fn at_rows(&mut self, ui: &Ui, id: egui::Id, pos: Pos2, at: &mut At) -> Option<(Option<Chosen>, Rect)> {
        let found = crate::link_prefix::found(&at.owner, &at.query)?;
        self.ext.downloads = self.downloads;
        // (no prefix was typed here, so there are no notes below the hits)
        self.ext.update(&found, Vec::new);
        self.ext.open = true;
        if std::mem::take(&mut at.download) {
            self.ext.set_download(true);
        }
        let by_key = self.ext_pick.take().and_then(|link| self.ext.rows().position(|r| r.link == link));
        let mut picked = by_key.and_then(|i| self.ext.pick(i, false));
        let drawn = self.ext.popup(ui, id, pos, Some(&mut at.query));
        if picked.is_none() {
            picked = drawn.clicked.and_then(|c| self.ext.pick(c.row, c.download));
        }
        Some((picked.map(Chosen::Link), drawn.rect))
    }

    /// The notes or the people for the search field.
    fn at_name_rows(&mut self, ui: &Ui, id: egui::Id, pos: Pos2, (vault, text): (&crate::vault::Vault, &str), at: &mut At) -> (Option<Chosen>, Rect) {
        let person = at.owner == PEOPLE;
        // the box of "Add person": the line the link goes to is one of it
        let boxed = at.place.as_ref().filter(|_| at.attendee.is_some()).map(|p| (p.note.as_path(), text[..p.range.start].matches('\n').count()));
        let present = || boxed.map(|(note, line)| in_box(vault, note, text, line, None)).unwrap_or_default();
        let groups = || at.attendee.is_some();
        if let Some(listing) = self.fill_names(vault, person, &at.query, &mut at.names, (&present, &groups)) {
            self.ext.listing = listing;
            self.ext.sel = 0;
        }
        self.ext.open = true;
        let keyed = self.ext_pick.take();
        let drawn = self.ext.popup(ui, id, pos, Some(&mut at.query));
        let link = keyed.or_else(|| drawn.clicked.and_then(|c| self.ext.rows().nth(c.row).map(|r| r.link.clone())));
        (link.map(|name| Chosen::Name { new: !at.names.exists(&name), name, person }), drawn.rect)
    }

    /// The documents of the Paperless server for the search field.
    fn at_documents(&mut self, ui: &Ui, id: egui::Id, pos: Pos2, query: &mut String) -> (Option<Chosen>, Rect) {
        self.dms.poll(Some(query), Instant::now(), ui.ctx());
        self.dms.open = true;
        let keyed = self.dms_pick.take();
        let (clicked, rect) = self.dms.popup(ui, id, pos, Some(query));
        (keyed.or(clicked).and_then(|i| self.dms.rows.get(i).cloned()).map(Chosen::Document), rect)
    }

    /// Writes the link of a pick in place of the selection, as one step of undo; nothing when the text at the place is not what it
    /// was. `lead`: the pick is a person of an attendee list, written behind it, when the box is still there.
    fn write_at(&mut self, ui: &Ui, text: &mut String, (place, lead): (&Place, Option<&str>), picked: Chosen) -> (bool, Option<EditorAction>) {
        if !place.unchanged(text) || lead.is_some_and(|lead| !crate::callout::attendees::takes_person(text, place.range.start, lead)) {
            return (false, Some(EditorAction::Say(crate::i18n::tr("link-at-changed"))));
        }
        let selected = Some(&text[place.range.clone()]).filter(|s| !s.trim().is_empty()).map(str::to_string);
        let (link, action) = match picked {
            Chosen::Link(picked) => {
                let link = selected.map_or_else(|| picked.link.clone(), |s| crate::link_prefix::with_label(&picked.link, &s));
                let download = picked.download.map(|d| EditorAction::LinkDownload(Box::new(d)));
                (link, download)
            }
            Chosen::Name { name, person, new } => {
                let make = match (new, person) {
                    (false, _) => None,
                    (true, true) => Some(EditorAction::CreatePerson(name.clone())),
                    (true, false) => Some(EditorAction::CreateLinkedNote { name: name.clone(), cursor: 0 }),
                };
                let line = text[..place.range.start].matches('\n').count();
                let table = crate::table::find_tables(text).iter().any(|b| b.lines.contains(&line));
                (wiki_link(&name, selected.as_deref(), table), make)
            }
            Chosen::Document(row) => {
                // without a selection the same text as a pick in a typed list; with one, the link the app looks for when the file of a download has arrived (DMS-040)
                let (link, title) = match selected {
                    Some(s) => {
                        let title = crate::link_prefix::label_text(&s).replace('|', "¦");
                        (crate::dms::pick::link(self.dms.base(), row.id, &title), title)
                    }
                    None => (crate::dms::completion::pick_text(&row, self.dms.base()), row.title.clone()),
                };
                let pick = EditorAction::PaperlessPick { id: row.id, title, link: String::new(), flip: std::mem::take(&mut self.dms.flip) };
                (link, Some(pick))
            }
        };
        let before = text.clone();
        let link = match lead {
            Some(lead) => format!("{lead}{link}"),
            None => markdown::fit_to_row(text, place.range.start, &link).into_owned(),
        };
        text.replace_range(place.range.clone(), &link);
        let end = markdown::byte_to_char(text, place.range.start + link.len());
        // what has to be made is made after the link is written, as with a pick in the typed list
        let action = action.map(|a| match a {
            EditorAction::CreateLinkedNote { name, .. } => EditorAction::CreateLinkedNote { name, cursor: end },
            // the link as it is written (a table row has `\|`) is what the file of a download replaces
            EditorAction::LinkDownload(d) => EditorAction::LinkDownload(Box::new(crate::link_file::Request { placeholder: link.clone(), ..*d })),
            EditorAction::PaperlessPick { id, title, flip, .. } => EditorAction::PaperlessPick { id, title, link: link.clone(), flip },
            other => other,
        });
        let cursor = CCursorRange::one(CCursor::new(markdown::byte_to_char(text, place.range.start + link.len())));
        self.sel().record_edit(ui.ctx(), &before, text, cursor);
        (true, action)
    }

    /// A group picked in the list of "Add person": its people at the end of the box (EDIT-481), as one step of undo.
    fn write_group(&mut self, ui: &Ui, (note, text): (&Path, &mut String), vault: &crate::vault::Vault, (place, lead): (&Place, &str), group: &Path) -> (bool, Option<EditorAction>) {
        use crate::callout::attendees;
        let head = attendees::box_at(text, place.range.start).filter(|_| place.unchanged(text) && attendees::takes_person(text, place.range.start, lead));
        let Some(head) = head else {
            return (false, Some(EditorAction::Say(crate::i18n::tr("link-at-changed"))));
        };
        let (block, said) = self.group_pick(vault, (note, text), group, (head, None));
        let said = said.map(EditorAction::Say);
        let Some((range, new)) = block.and_then(|block| attendees::group_place(text, head, &block)) else { return (false, said) };
        let before = text.clone();
        let end = range.start + new.len();
        text.replace_range(range, &new);
        let cursor = CCursorRange::one(CCursor::new(markdown::byte_to_char(text, end)));
        self.sel().record_edit(ui.ctx(), &before, text, cursor);
        (true, said)
    }

    /// Ends the list at a place; `focus`: the text box gets the keyboard back (not after a click elsewhere).
    fn close_at(&mut self, ui: &Ui, focus: bool) {
        self.at = None;
        self.ext.close();
        self.dms.open = false;
        self.dms.flip = false;
        self.dms.poll(None, Instant::now(), ui.ctx());
        if focus {
            ui.ctx().memory_mut(|m| m.request_focus(self.id));
        }
        ui.ctx().request_repaint();
    }
}
