//! The text of a note as egui's text box edits it (PERF-075, #1104).
//!
//! egui finds the byte of a char by walking the chars from the start of the text, for every insert and every
//! delete, and a key typed into a note of 2 000 lines walks it five times (the empty selection it deletes first,
//! the char it inserts, the cursor it moves). [`NoteText`] is the `String` of the note with the same edits, whose
//! bytes are found by `markdown::char_to_byte`, which counts 64 bytes at a time (PERF-053). The result is the
//! same as the `String`'s; only the walk is shorter.

use crate::markdown::{byte_to_char, char_to_byte};
use eframe::egui::text::{ByteIndex, CharIndex};
use eframe::egui::TextBuffer;
use std::ops::Range;

/// The text of a note, edited by egui's text box.
pub struct NoteText<'a>(pub &'a mut String);

impl NoteText<'_> {
    /// The bytes of the chars `chars` of the text.
    fn bytes(&self, chars: &Range<CharIndex>) -> Range<usize> {
        assert!(chars.start <= chars.end, "start must be <= end, but got {chars:?}");
        let from = char_to_byte(self.0, chars.start.0);
        from..from + char_to_byte(&self.0[from..], chars.end.0 - chars.start.0)
    }
}

impl TextBuffer for NoteText<'_> {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        self.0
    }

    fn insert_text(&mut self, text: &str, char_index: CharIndex) -> usize {
        let at = char_to_byte(self.0, char_index.0);
        self.0.insert_str(at, text);
        text.chars().count()
    }

    fn delete_char_range(&mut self, char_range: Range<CharIndex>) {
        let bytes = self.bytes(&char_range);
        self.0.drain(bytes);
    }

    fn char_range(&self, char_range: Range<CharIndex>) -> &str {
        &self.0[self.bytes(&char_range)]
    }

    fn byte_index_from_char_index(&self, char_index: CharIndex) -> ByteIndex {
        ByteIndex(char_to_byte(self.0, char_index.0))
    }

    fn char_index_from_byte_index(&self, byte_index: ByteIndex) -> CharIndex {
        // a byte that is not the start of a char, or past the end, is the number of chars (as egui's `String` says)
        let at = if self.0.is_char_boundary(byte_index.0) { byte_index.0 } else { self.0.len() };
        CharIndex(byte_to_char(self.0, at))
    }

    fn clear(&mut self) {
        self.0.clear();
    }

    fn replace_with(&mut self, text: &str) {
        text.clone_into(self.0);
    }

    fn take(&mut self) -> String {
        std::mem::take(self.0)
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
                let mut note = NoteText(&mut mine);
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
                assert_eq!(*note.0, theirs, "{base:?} step {step}");
            }
            let mut note = NoteText(&mut mine);
            note.replace_with("neu ä");
            assert_eq!(note.as_str(), "neu ä");
            assert_eq!(note.take(), "neu ä");
            assert_eq!(note.as_str(), "");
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
                        ui.add(egui::TextEdit::multiline(&mut NoteText(&mut text)).id(id));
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
