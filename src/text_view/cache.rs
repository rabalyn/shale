//! What the editable tab keeps between frames (EDIT-315, #1320, DEV-130): the layout job of the text and of the numbers, built again only when a
//! key of the cache changed, and the colours of the text, kept (moved by the edits) while the worker colours the new text. A frame without an
//! edit builds no job and asks no colours. The job is given to egui at every frame all the same, so that its cache of paragraphs stays warm: a
//! frame that did not ask would lose them, and the next key would shape the whole text again. Counted in the tests as builds, never as time.

use crate::syntax::{Kind, Spans};
use std::ops::Range;
use std::sync::Arc;

#[cfg(test)]
thread_local! {
    static LAYOUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many layouts the caches of this thread made (a miss), for the tests.
#[cfg(test)]
pub(crate) fn layouts() -> usize {
    LAYOUTS.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    static ASKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times the colours of a whole text were asked for on this thread (each is a pass over the text: hashed, scanned, maybe copied).
#[cfg(test)]
pub(crate) fn asks() -> usize {
    ASKS.with(std::cell::Cell::get)
}

/// A pass over the whole text for its colours is made.
pub fn note_ask() {
    #[cfg(test)]
    ASKS.with(|c| c.set(c.get() + 1));
}

/// What a layout depends on: the colours (their generation), the edits the text box made, the length of the text, the font size, the scale
/// of the screen and the theme. Equal keys are the same layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub colours: u64,
    pub edits: u64,
    pub len: usize,
    pub size: u32,
    pub scale: u32,
    /// [`crate::theme::generation`]: the colours of the palette are in the job (CFG-062)
    pub palette: u64,
}

/// One layout kept under its key.
pub struct Cache<T> {
    kept: Option<(Key, T)>,
}

impl<T> Default for Cache<T> {
    fn default() -> Self {
        Cache { kept: None }
    }
}

impl<T: Clone> Cache<T> {
    /// The layout under `key`: the one kept when the key is the same, else the one `make` lays out (and keeps).
    pub fn get(&mut self, key: Key, make: impl FnOnce() -> T) -> T {
        if let Some((kept, value)) = &self.kept {
            if *kept == key {
                return value.clone();
            }
        }
        #[cfg(test)]
        LAYOUTS.with(|c| c.set(c.get() + 1));
        let value = make();
        self.kept = Some((key, value.clone()));
        value
    }
}

/// The colours of a text: what the grammar found, the generation they are (a layout made with other colours is made again), and whether
/// they are of the text as it is now (`fresh`) or of the text before the last edits, moved by them, until the worker is done.
pub struct Colours {
    pub spans: Arc<Spans>,
    pub generation: u64,
    pub fresh: bool,
}

impl Colours {
    /// The colours of the text as it is, after `after`: the same generation (and so the layout already made) when nothing changed in them.
    pub fn new(spans: Arc<Spans>, after: Option<&Colours>) -> Colours {
        let generation = match after {
            Some(c) if *c.spans == *spans => c.generation,
            Some(c) => c.generation + 1,
            None => 1,
        };
        Colours { spans, generation, fresh: true }
    }

    /// These colours moved by `edits` (byte, bytes removed, bytes inserted, as the text box made them): not fresh. The generation stays, because the
    /// layout of the edit was made with these very colours (the layouter moves them as it lays out), so the next frame finds it.
    pub fn shifted(&self, edits: &[(usize, usize, usize)]) -> Colours {
        Colours { spans: Arc::new(shift_spans(&self.spans, edits)), generation: self.generation, fresh: false }
    }
}

/// `spans` after the edits: a part before an edit stays, a part after it moves by what the edit added or took away, and a part the edit
/// touches is dropped (it is plain until the grammar has looked at the new text). O(parts) for each edit.
pub fn shift_spans(spans: &[(Range<usize>, Kind)], edits: &[(usize, usize, usize)]) -> Spans {
    let mut out: Spans = spans.to_vec();
    for &(at, removed, inserted) in edits {
        let (end, delta) = (at + removed, inserted as isize - removed as isize);
        out = out.into_iter().filter(|(r, _)| r.end <= at || r.start >= end).map(|(r, kind)| if r.start >= end { (shifted(r.start, delta)..shifted(r.end, delta), kind) } else { (r, kind) }).collect();
    }
    out
}

fn shifted(at: usize, delta: isize) -> usize {
    at.checked_add_signed(delta).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(edits: u64) -> Key {
        Key { colours: 1, edits, len: 10, size: 14, scale: 1, palette: 0 }
    }

    // spec: EDIT-315, DEV-130
    #[test]
    fn edit_315_a_layout_is_made_again_only_when_its_key_changed() {
        let mut cache: Cache<u32> = Cache::default();
        let mut made = 0;
        for _ in 0..50 {
            assert_eq!(
                cache.get(key(0), || {
                    made += 1;
                    7
                }),
                7
            );
        }
        assert_eq!(made, 1, "fifty frames without an edit are one layout");
        assert_eq!(
            cache.get(key(1), || {
                made += 1;
                8
            }),
            8
        );
        assert_eq!(
            cache.get(key(1), || {
                made += 1;
                9
            }),
            8
        );
        assert_eq!(made, 2, "an edit is one layout more");
        let other = Key { palette: 1, ..key(1) };
        assert_eq!(
            cache.get(other, || {
                made += 1;
                9
            }),
            9,
            "another theme is another layout"
        );
        let (rescaled, resized) = (Key { scale: 2, ..other }, Key { size: 16, ..other });
        assert_eq!((cache.get(rescaled, || 1), cache.get(resized, || 2)), (1, 2));
    }

    // spec: EDIT-315
    #[test]
    fn edit_315_colours_move_with_an_edit_and_the_parts_it_touches_are_dropped_until_the_grammar_is_done() {
        let spans: Spans = vec![(0..4, Kind::Keyword), (6..10, Kind::String), (12..15, Kind::Comment)];
        // typing 2 bytes at 5 (between the first and the second part): the later parts move
        assert_eq!(shift_spans(&spans, &[(5, 0, 2)]), vec![(0..4, Kind::Keyword), (8..12, Kind::String), (14..17, Kind::Comment)]);
        // typing inside the second part drops it, the third moves
        assert_eq!(shift_spans(&spans, &[(7, 0, 1)]), vec![(0..4, Kind::Keyword), (13..16, Kind::Comment)]);
        // deleting 3 bytes from 4 to 7 touches the second part
        assert_eq!(shift_spans(&spans, &[(4, 3, 0)]), vec![(0..4, Kind::Keyword), (9..12, Kind::Comment)]);
        // two edits one after the other, the second in the new positions
        assert_eq!(shift_spans(&spans, &[(0, 0, 1), (20, 1, 0)]), vec![(1..5, Kind::Keyword), (7..11, Kind::String), (13..16, Kind::Comment)]);
        let c = Colours::new(Arc::new(spans), None);
        let moved = c.shifted(&[(5, 0, 2)]);
        assert!(c.fresh && !moved.fresh && moved.generation == c.generation, "moved colours are the layout's own colours and not fresh");
        let again = Colours::new(Arc::new((*moved.spans).clone()), Some(&moved));
        assert_eq!(again.generation, moved.generation, "colours that did not change keep the layout");
        let changed = Colours::new(Arc::new(vec![(0..1, Kind::Number)]), Some(&moved));
        assert!(changed.generation > moved.generation);
    }
}
