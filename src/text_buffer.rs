//! The text of a note as egui's text box edits it (PERF-075, #1104).
//!
//! egui finds the byte of a char by walking the chars from the start of the text, for every insert and every
//! delete, and a key typed into a note of 2 000 lines walks it five times (the empty selection it deletes first,
//! the char it inserts, the cursor it moves). [`NoteText`] is the `String` of the note with the same edits, whose
//! bytes are found by `markdown::char_to_byte`, which counts 64 bytes at a time (PERF-053). The result is the
//! same as the `String`'s; only the walk is shorter.
//!
//! The text box may be given a slice of the note, from a byte `base` to a byte `end` or to the end of the note (EDIT-240, the
//! layer of `editor/view.rs`; EDIT-245, the window): its positions are those of the slice, its edits are made in the note at the
//! place they have there, and the slice's end moves with them, so nothing is copied or written back.

use crate::markdown::{byte_to_char, char_to_byte};
use eframe::egui::text::{ByteIndex, CharIndex};
use eframe::egui::TextBuffer;
use std::ops::Range;

/// What the box did to a text, in order: the byte, the bytes removed and the bytes inserted.
pub type EditLog = std::cell::RefCell<Vec<(usize, usize, usize)>>;

/// The text of a note, from the byte `base` on (the whole note for `base` 0), edited by egui's text box.
pub struct NoteText<'a> {
    note: &'a mut String,
    base: usize,
    /// where the slice ends; `None` when it is the end of the note (which then moves by itself)
    end: Option<usize>,
    /// the edits the box made to the note, in the order they were made, for the table of blocks: the byte, the bytes removed and inserted
    edits: Vec<(usize, usize, usize)>,
    /// where every edit the box makes is also put, for a layout that is kept until the text changes and colours moved by the edits (EDIT-315)
    log: Option<&'a EditLog>,
}

impl<'a> NoteText<'a> {
    /// The whole note.
    #[cfg(test)]
    pub fn whole(note: &'a mut String) -> Self {
        NoteText { note, base: 0, end: None, edits: Vec::new(), log: None }
    }

    /// The note from the byte `base` on (a char boundary).
    #[cfg(test)]
    pub fn from(note: &'a mut String, base: usize) -> Self {
        NoteText { note, base, end: None, edits: Vec::new(), log: None }
    }

    /// The note from the byte `base` to the byte `end` (both char boundaries); `usize::MAX` is the end of the note.
    pub fn between(note: &'a mut String, base: usize, end: usize) -> Self {
        let end = (end < note.len()).then_some(end);
        NoteText { note, base, end, edits: Vec::new(), log: None }
    }

    /// The same text, with every edit of the box also put in `log` (byte, bytes removed, bytes inserted).
    pub fn logging(mut self, log: &'a EditLog) -> Self {
        self.log = Some(log);
        self
    }

    /// Where the text of the box ends in the note now (the end of the note for `usize::MAX`).
    pub fn end(&self) -> usize {
        self.end.unwrap_or(self.note.len())
    }

    /// What the box did to the note: (byte, bytes removed, bytes inserted), in order.
    pub fn edits(&self) -> &[(usize, usize, usize)] {
        &self.edits
    }

    /// The text of the box.
    fn slice(&self) -> &str {
        &self.note[self.base..self.end()]
    }

    fn moved(&mut self, at: usize, removed: usize, inserted: usize) {
        if let Some(e) = self.end.as_mut() {
            *e = *e + inserted - removed;
        }
        self.edits.push((at, removed, inserted));
        if let Some(log) = self.log {
            log.borrow_mut().push((at, removed, inserted));
        }
    }

    /// The bytes of the chars `chars` of the text of the box, in the text of the box.
    fn bytes(&self, chars: &Range<CharIndex>) -> Range<usize> {
        assert!(chars.start <= chars.end, "start must be <= end, but got {chars:?}");
        let slice = self.slice();
        let from = char_to_byte(slice, chars.start.0);
        from..from + char_to_byte(&slice[from..], chars.end.0 - chars.start.0)
    }
}

impl TextBuffer for NoteText<'_> {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        self.slice()
    }

    fn insert_text(&mut self, text: &str, char_index: CharIndex) -> usize {
        let at = self.base + char_to_byte(self.slice(), char_index.0);
        self.note.insert_str(at, text);
        self.moved(at, 0, text.len());
        text.chars().count()
    }

    fn delete_char_range(&mut self, char_range: Range<CharIndex>) {
        let bytes = self.bytes(&char_range);
        self.note.drain(self.base + bytes.start..self.base + bytes.end);
        self.moved(self.base + bytes.start, bytes.len(), 0);
    }

    fn char_range(&self, char_range: Range<CharIndex>) -> &str {
        &self.slice()[self.bytes(&char_range)]
    }

    fn byte_index_from_char_index(&self, char_index: CharIndex) -> ByteIndex {
        ByteIndex(char_to_byte(self.slice(), char_index.0))
    }

    fn char_index_from_byte_index(&self, byte_index: ByteIndex) -> CharIndex {
        // a byte that is not the start of a char, or past the end, is the number of chars (as egui's `String` says)
        let slice = self.slice();
        let at = if slice.is_char_boundary(byte_index.0) { byte_index.0 } else { slice.len() };
        CharIndex(byte_to_char(slice, at))
    }

    fn clear(&mut self) {
        self.replace_with("");
    }

    fn replace_with(&mut self, text: &str) {
        // the same text is no edit (#1402): egui's undo puts back the text it was given when there is nothing to undo, and an edit that
        // changes nothing would mark the file as edited and make the autosave and a conflict out of nothing
        if self.slice() == text {
            return;
        }
        let (base, end) = (self.base, self.end());
        self.note.replace_range(base..end, text);
        self.moved(base, end - base, text.len());
    }

    fn take(&mut self) -> String {
        let taken = self.slice().to_string();
        self.replace_with("");
        taken
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<NoteText<'static>>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIECES: [&str; 9] = ["a", "ä", "€", "😀", "\n", "\r\n", " ", "xyz", "é"];

    fn text(seed: &mut u64, pieces: usize) -> String {
        (0..pieces)
            .map(|_| {
                *seed ^= *seed << 13;
                *seed ^= *seed >> 7;
                *seed ^= *seed << 17;
                PIECES[(*seed % PIECES.len() as u64) as usize]
            })
            .collect()
    }

    // spec: PERF-075
    #[test]
    fn perf_075_the_edits_of_the_note_text_are_those_of_a_string() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        for round in 0..300 {
            let base = text(&mut seed, round % 90);
            let chars = base.chars().count();
            let (mut mine, mut theirs) = (base.clone(), base.clone());
            for step in 0..6usize {
                let a = (seed as usize ^ (step * 7919 + round)) % (chars + 3);
                let b = a + (seed as usize >> 9) % 9;
                let range = CharIndex(a)..CharIndex(b);
                let ins = text(&mut seed, step);
                let mut note = NoteText::whole(&mut mine);
                assert_eq!(note.byte_index_from_char_index(CharIndex(a)), TextBuffer::byte_index_from_char_index(&theirs, CharIndex(a)));
                for byte in [0, a, a * 2, theirs.len(), theirs.len() + 5] {
                    assert_eq!(note.char_index_from_byte_index(ByteIndex(byte)), TextBuffer::char_index_from_byte_index(&theirs, ByteIndex(byte)), "{base:?} byte {byte}");
                }
                if b <= chars {
                    assert_eq!(note.char_range(range.clone()), TextBuffer::char_range(&theirs, range.clone()));
                    note.delete_char_range(range.clone());
                    TextBuffer::delete_char_range(&mut theirs, range);
                }
                assert_eq!(note.insert_text(&ins, CharIndex(a)), TextBuffer::insert_text(&mut theirs, &ins, CharIndex(a)));
                assert_eq!(*note.note, theirs, "{base:?} step {step}");
            }
            let mut note = NoteText::whole(&mut mine);
            note.replace_with("neu ä");
            assert_eq!(note.as_str(), "neu ä");
            assert_eq!(note.take(), "neu ä");
            assert_eq!(note.as_str(), "");
        }
    }

    // spec: PERF-075, EDIT-315
    #[test]
    fn edit_315_replacing_the_text_with_the_same_text_is_no_edit_and_logs_none() {
        let log = EditLog::default();
        let mut note = String::from("one\ntwo\n");
        let mut text = NoteText::between(&mut note, 0, usize::MAX).logging(&log);
        text.replace_with("one\ntwo\n");
        assert!(text.edits().is_empty() && log.borrow().is_empty(), "no edit for the same text");
        text.replace_with("one\n");
        assert_eq!((text.edits().len(), log.borrow().len()), (1, 1), "a different text is one edit");
        assert_eq!(text.as_str(), "one\n");
    }

    // spec: PERF-075
    // spec: EDIT-240
    #[test]
    fn perf_075_a_box_from_a_base_edits_the_note_after_it_as_a_string_is_edited() {
        let mut seed = 0x1357_9bdf_2468_ace0u64;
        for round in 0..300 {
            let head = text(&mut seed, 1 + round % 7);
            let rest = text(&mut seed, round % 90);
            let chars = rest.chars().count();
            let mut note = format!("{head}{rest}");
            let mut theirs = rest.clone();
            for step in 0..6usize {
                let a = (seed as usize ^ (step * 7919 + round)) % (chars + 3);
                let b = a + (seed as usize >> 9) % 9;
                let range = CharIndex(a)..CharIndex(b);
                let ins = text(&mut seed, step);
                let mut mine = NoteText::from(&mut note, head.len());
                assert_eq!(mine.as_str(), theirs, "the text of the box is the note from the base on");
                assert_eq!(mine.byte_index_from_char_index(CharIndex(a)), TextBuffer::byte_index_from_char_index(&theirs, CharIndex(a)));
                for byte in [0, a, a * 2, theirs.len(), theirs.len() + 5] {
                    assert_eq!(mine.char_index_from_byte_index(ByteIndex(byte)), TextBuffer::char_index_from_byte_index(&theirs, ByteIndex(byte)), "{rest:?} byte {byte}");
                }
                if b <= theirs.chars().count() {
                    assert_eq!(mine.char_range(range.clone()), TextBuffer::char_range(&theirs, range.clone()));
                    mine.delete_char_range(range.clone());
                    TextBuffer::delete_char_range(&mut theirs, range);
                }
                let a = a.min(theirs.chars().count());
                assert_eq!(mine.insert_text(&ins, CharIndex(a)), TextBuffer::insert_text(&mut theirs, &ins, CharIndex(a)));
                assert_eq!(&note[head.len()..], theirs, "{rest:?} step {step}");
                assert!(note.starts_with(&head), "the part left out is not touched");
            }
            let mut mine = NoteText::from(&mut note, head.len());
            mine.replace_with("neu ä");
            assert_eq!(mine.as_str(), "neu ä");
            assert_eq!(mine.take(), "neu ä");
            assert_eq!(mine.as_str(), "");
            assert_eq!(note, head, "taking the text of the box leaves the part left out");
            let mut mine = NoteText::from(&mut note, head.len());
            mine.replace_with("x");
            mine.clear();
            assert_eq!(note, head);
        }
    }

    // spec: PERF-075
    #[test]
    fn perf_075_the_text_box_edits_the_note_text_like_a_string() {
        use eframe::egui::{self, Event, Key, Modifiers};
        let id = egui::Id::unique("note-text");
        let note = "äö\nzwei Zeilen 😀 und mehr".repeat(30);
        let mut results = Vec::new();
        for string in [true, false] {
            let ctx = egui::Context::default();
            let mut text = note.clone();
            let mut edit = |events: Vec<Event>| {
                let raw = egui::RawInput { events, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(600.0, 400.0))), ..Default::default() };
                let mut done = ctx.run_ui(raw, |ui| {
                    if string {
                        ui.add(egui::TextEdit::multiline(&mut text).id(id));
                    } else {
                        ui.add(egui::TextEdit::multiline(&mut NoteText::whole(&mut text)).id(id));
                    }
                });
                done.textures_delta.clear();
            };
            edit(vec![]);
            ctx.memory_mut(|m| m.request_focus(id));
            edit(vec![]);
            let key = |key| Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE };
            let ctrl = |key| Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
            for events in [
                vec![key(Key::ArrowDown), key(Key::ArrowRight)],
                vec![Event::Text("ü".into())],
                vec![key(Key::ArrowLeft), key(Key::ArrowLeft), Event::Text("x€".into())],
                vec![key(Key::Backspace), key(Key::Delete)],
                vec![key(Key::Enter)],
                vec![ctrl(Key::A), Event::Text("neu".into())],
            ] {
                edit(events);
            }
            results.push(text);
        }
        assert_eq!(results[0], results[1], "the same keys make the same text");
        assert_eq!(results[0], "neu", "the keys changed the text");
    }
}
