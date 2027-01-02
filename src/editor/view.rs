//! The layer between the note and the text box (EDIT-240 to EDIT-243, ADR-0035 step 3).
//!
//! The note's `String` is the master; the text box (`egui::TextEdit`) shows a slice of it, which starts at the [`Base`] of
//! the frame (the whole note for now: the base is zero). Everything that outlives a frame (the cursor, the selection, the
//! marks, the jumps, the rectangles a click is tested against) is in **note** coordinates. Only this file reads or writes the
//! text box's state (`TextEditState`) and the text of its galley, and converts between the two. A [`View`] is the frame's
//! galley seen from the note: positions of the note go in, rectangles of the screen come out, and the other way round.

use super::{moving_first, NoteEditor};
use crate::galley_index::GalleyIndex;
use crate::markdown;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
    Galley, Pos2, Rect,
};
use std::ops::Range;
use std::sync::Arc;

/// Where the text of the box starts in the note: the byte, the char and the line of the note that are the first of the box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Base {
    pub byte: usize,
    pub char: usize,
    pub line: usize,
    /// where the box's text ends in the note, in bytes (`usize::MAX`: at the end of the note, whatever its length is)
    pub end: usize,
}

impl Base {
    /// The box shows the note from its start: every conversion is the identity.
    pub(crate) const WHOLE: Base = Base { byte: 0, char: 0, line: 0, end: usize::MAX };

    /// The base of a box that starts with line `line` of `text` (tests: the note with its first lines left out).
    #[cfg(test)]
    pub(crate) fn at_line(text: &str, line: usize) -> Base {
        let byte = markdown::line_start_byte(text, line).min(text.len());
        Base { byte, char: markdown::byte_to_char(text, byte), line, end: usize::MAX }
    }

    /// The box shows the note from its start to its end.
    pub(crate) fn is_whole(self) -> bool {
        self == Base::WHOLE
    }

    pub(crate) fn to_note_byte(self, slice: usize) -> usize {
        slice + self.byte
    }

    pub(crate) fn to_note_char(self, slice: usize) -> usize {
        slice + self.char
    }

    pub(crate) fn to_note_line(self, slice: usize) -> usize {
        slice + self.line
    }

    /// The byte of the box for a byte of the note; none for one before the box.
    pub(crate) fn to_slice_byte(self, note: usize) -> Option<usize> {
        note.checked_sub(self.byte)
    }

    pub(crate) fn to_slice_char(self, note: usize) -> Option<usize> {
        note.checked_sub(self.char)
    }

    pub(crate) fn to_slice_line(self, note: usize) -> Option<usize> {
        note.checked_sub(self.line)
    }

    pub(crate) fn to_note_bytes(self, slice: Range<usize>) -> Range<usize> {
        self.to_note_byte(slice.start)..self.to_note_byte(slice.end)
    }

    /// The lines of the box for lines of the note: a line before the box is its first.
    pub(crate) fn to_slice_line_range(self, note: &Range<usize>) -> Range<usize> {
        note.start.saturating_sub(self.line)..note.end.saturating_sub(self.line)
    }

    pub(crate) fn cursor_to_note(self, c: CCursor) -> CCursor {
        CCursor { index: egui::text::CharIndex(self.to_note_char(c.index.0)), prefer_next_row: c.prefer_next_row }
    }

    /// A cursor of the note in the box: one before the box is at its start.
    fn cursor_to_slice(self, c: CCursor) -> CCursor {
        CCursor { index: egui::text::CharIndex(c.index.0.saturating_sub(self.char)), prefer_next_row: c.prefer_next_row }
    }

    /// A selection of the box in chars of the note (the moving end, `h_pos` as it is).
    pub(crate) fn range_to_note(self, r: CCursorRange) -> CCursorRange {
        CCursorRange { primary: self.cursor_to_note(r.primary), secondary: self.cursor_to_note(r.secondary), h_pos: r.h_pos }
    }

    /// A selection of the note in chars of the box: an end before the box is at its start.
    pub(crate) fn range_to_slice(self, r: CCursorRange) -> CCursorRange {
        CCursorRange { primary: self.cursor_to_slice(r.primary), secondary: self.cursor_to_slice(r.secondary), h_pos: r.h_pos }
    }
}

/// The text box of a note editor: its id and the base of its frame. The one way to read and write its selection, in chars of the
/// note, for whoever has no [`View`] yet (the start of a frame) or only the box (the helpers of the text box).
#[derive(Clone, Copy)]
pub(crate) struct Sel {
    pub id: egui::Id,
    pub base: Base,
}

/// The selection of the note in chars of the note, as the editor keeps it between two frames (the master of EDIT-246): the text
/// box's own state holds it in chars of its slice and only for the frame, and cannot say a place that is outside the slice. `seen` is
/// what the box's state held when the master was last set or read: a state that differs was changed by the box (a key, a click) or by
/// code that writes it directly, and then it is the new master.
#[derive(Clone, Copy)]
struct Master {
    range: Option<CCursorRange>,
    seen: Option<(usize, usize)>,
}

/// How the primary button went down on the text box in a frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Press {
    None,
    /// a click: the cursor is where it was pressed
    Click,
    /// a click with Shift: the moving end is where it was pressed, the other end stays
    Extend,
}

impl Press {
    /// How the primary button went down on the text box whose response is `resp` in this frame.
    pub(crate) fn of(ui: &egui::Ui, resp: &egui::Response) -> Press {
        match ui.input(|i| (i.pointer.primary_pressed(), i.modifiers.shift)) {
            (true, shift) if resp.contains_pointer() => {
                if shift {
                    Press::Extend
                } else {
                    Press::Click
                }
            }
            _ => Press::None,
        }
    }
}

/// The two ends of a selection, to tell whether the text box moved it.
fn ends(r: Option<CCursorRange>) -> Option<(usize, usize)> {
    r.map(|r| (r.primary.index.0, r.secondary.index.0))
}

impl Sel {
    /// The byte of the char `ch` of the note in `text`, counted from the start of the slice the box shows, not from the start of the note
    /// (a cursor before the slice is counted from the start of the note): the helpers of the box ask this for the cursor in every frame
    /// (EDIT-292).
    pub(crate) fn byte_of(self, text: &str, ch: usize) -> usize {
        let b = self.base;
        if ch < b.char || b.byte > text.len() || !text.is_char_boundary(b.byte) {
            return markdown::char_to_byte(text, ch);
        }
        b.byte + markdown::char_to_byte(&text[b.byte..], ch - b.char)
    }

    fn state_range(self, ctx: &egui::Context) -> Option<CCursorRange> {
        TextEditState::load(ctx, self.id).and_then(|st| st.cursor.char_range())
    }

    fn keep(self, ctx: &egui::Context, range: Option<CCursorRange>, seen: Option<(usize, usize)>) {
        ctx.data_mut(|d| d.insert_temp(self.id, Master { range, seen }));
    }

    /// The master, after taking in what the text box's state says if that is not what it was last seen to say; none before one was placed.
    /// An end that the box did not move keeps its place in the note: the box holds an end outside its slice at the slice's edge, and that
    /// copy must never become the master (EDIT-246, EDIT-262).
    fn master(self, ctx: &egui::Context) -> Option<Master> {
        self.master_after(ctx, Press::None)
    }

    fn master_after(self, ctx: &egui::Context, press: Press) -> Option<Master> {
        let m = ctx.data(|d| d.get_temp::<Master>(self.id))?;
        let now = self.state_range(ctx);
        if ends(now) == m.seen && press == Press::None {
            return Some(m);
        }
        let changed = Master { range: self.merged(m, now, press), seen: ends(now) };
        ctx.data_mut(|d| d.insert_temp(self.id, changed));
        Some(changed)
    }

    /// The master with what the box changed taken in, end by end: an end the box left where it was given is the master's own.
    fn merged(self, m: Master, now: Option<CCursorRange>, press: Press) -> Option<CCursorRange> {
        let now = now?;
        let (Some(old), Some(seen)) = (m.range, m.seen) else { return Some(self.base.range_to_note(now)) };
        let end = |kept: CCursor, given: usize, moved: CCursor| if moved.index.0 == given { kept } else { self.base.cursor_to_note(moved) };
        // a press puts the cursor where it was pressed, even when that is the place the end was given at (the slice's edge): both ends are the
        // box's, except for the anchor of a press with Shift, which stays
        let primary = if press == Press::None { end(old.primary, seen.0, now.primary) } else { self.base.cursor_to_note(now.primary) };
        let secondary = if press == Press::Click { self.base.cursor_to_note(now.secondary) } else { end(old.secondary, seen.1, now.secondary) };
        Some(CCursorRange { primary, secondary, h_pos: now.h_pos })
    }
    /// The selection in chars of the note (the moving end first, a cursor has both equal), none before one was placed.
    pub(crate) fn get(self, ctx: &egui::Context) -> Option<CCursorRange> {
        match self.master(ctx) {
            Some(m) => m.range,
            None => self.state_range(ctx).map(|r| self.base.range_to_note(r)),
        }
    }

    /// Put the selection, in chars of the note; none takes it away. The text box gets it in the chars of its slice when the frame's
    /// slice is known ([`Sel::give`]); until then it has it for the slice of the last frame.
    pub(crate) fn set_opt(self, ctx: &egui::Context, range: Option<CCursorRange>) {
        let mine = range.map(|r| self.base.range_to_slice(r));
        let mut state = TextEditState::load(ctx, self.id).unwrap_or_default();
        state.cursor.set_char_range(mine);
        state.store(ctx, self.id);
        self.keep(ctx, range, ends(mine));
    }

    pub(crate) fn set(self, ctx: &egui::Context, range: CCursorRange) {
        self.set_opt(ctx, Some(range));
    }

    /// The selection of the note goes into the text box, in the chars of the slice that starts at this base (a place past the slice is
    /// its end, one before it its start). Returns what was written, to see whether the box moved it.
    pub(crate) fn give(self, ctx: &egui::Context, chars: usize) -> Option<(usize, usize)> {
        let m = self.master(ctx)?;
        let mut state = TextEditState::load(ctx, self.id).unwrap_or_default();
        // (a place past the slice is put at its end here: the box would do that too, and the master would take it for a move)
        let clamp = |c: CCursor| CCursor { index: egui::text::CharIndex(c.index.0.min(chars)), prefer_next_row: c.prefer_next_row };
        let mine = m.range.map(|r| self.base.range_to_slice(r)).map(|r| CCursorRange { primary: clamp(r.primary), secondary: clamp(r.secondary), h_pos: r.h_pos });
        state.cursor.set_char_range(mine);
        state.store(ctx, self.id);
        self.keep(ctx, m.range, ends(mine));
        ends(mine)
    }

    /// The text box ran: when it moved the selection (a key, a click, a drag) the new one is the master. `press` says whether the primary
    /// button went down on the box in this frame.
    pub(crate) fn take(self, ctx: &egui::Context, press: Press) {
        self.master_after(ctx, press);
    }

    /// Whether the box has a state at all (a selection or undo points).
    pub(crate) fn has_state(self, ctx: &egui::Context) -> bool {
        TextEditState::load(ctx, self.id).is_some()
    }

    /// Forget the undo points of the box itself, which hold a copy of the whole text each (EDIT-196).
    pub(crate) fn drop_undo_points(self, ctx: &egui::Context) {
        let mut state = TextEditState::load(ctx, self.id).unwrap_or_default();
        state.set_undoer(Default::default());
        state.store(ctx, self.id);
    }

    /// Make a change that the program made to the text a step of its own in the undo points of the box: the text `before` it and
    /// the text `after` it, the selection `cursor` set (EDIT-025). The box's undo points are snapshots of the whole text of the
    /// box, so a box that shows a part of the note keeps none: the note's history takes the steps (EDIT-196).
    pub(crate) fn record_edit(self, ctx: &egui::Context, before: &str, after: &str, cursor: CCursorRange) {
        let mut state = TextEditState::load(ctx, self.id).unwrap_or_default();
        if self.base.is_whole() {
            let was = state.cursor.char_range().unwrap_or(CCursorRange::one(CCursor::new(before.chars().count())));
            let mut undoer = state.undoer();
            undoer.add_undo(&(was, before.to_string()));
            undoer.add_undo(&(cursor, after.to_string()));
            state.set_undoer(undoer);
        }
        let mine = self.base.range_to_slice(cursor);
        state.cursor.set_char_range(Some(mine));
        state.store(ctx, self.id);
        self.keep(ctx, Some(cursor), ends(Some(mine)));
    }

    /// Make the text before a change an undo point of the box, with the selection it had, without moving the selection.
    pub(crate) fn record_before(self, ctx: &egui::Context, before: &str) {
        if !self.base.is_whole() {
            return;
        }
        let mut state = TextEditState::load(ctx, self.id).unwrap_or_default();
        let was = state.cursor.char_range().unwrap_or(CCursorRange::one(CCursor::new(0)));
        let mut undoer = state.undoer();
        undoer.add_undo(&(was, before.to_string()));
        state.set_undoer(undoer);
        state.store(ctx, self.id);
    }

    /// The front matter changed while the body stayed: the selection and the undo points move with the text (`shift` maps a char
    /// of the note to its new place; `before` and `now` are the front matter before and after; `text` is the note now).
    pub(crate) fn follow_front_matter(self, ctx: &egui::Context, shift: &dyn Fn(usize) -> usize, (before, now): (&str, &str), text: &str) {
        let mut state = TextEditState::load(ctx, self.id).unwrap_or_default();
        if let Some(r) = self.get(ctx) {
            let moved = moving_first(shift(r.primary.index.0), shift(r.secondary.index.0));
            let mine = self.base.range_to_slice(moved);
            state.cursor.set_char_range(Some(mine));
            self.keep(ctx, Some(moved), ends(Some(mine)));
        }
        if self.base.is_whole() {
            // every undo point that starts with the old front matter has the new one
            let carry = |(cursor, t): &(CCursorRange, String)| -> (CCursorRange, String) {
                match t.strip_prefix(before) {
                    Some(rest) => (moving_first(shift(cursor.primary.index.0), shift(cursor.secondary.index.0)), format!("{now}{rest}")),
                    None => (*cursor, t.clone()),
                }
            };
            // the points, newest first, by taking them out one by one; the text before the change is the current one
            let mut undoer = state.undoer();
            let mut at = (state.cursor.char_range().unwrap_or(CCursorRange::one(CCursor::new(0))), format!("{before}{}", &text[now.len()..]));
            let mut points = vec![at.clone()];
            while let Some(prev) = undoer.undo(&at).cloned() {
                points.push(prev.clone());
                at = prev;
            }
            let mut rebuilt = egui::util::undoer::Undoer::default();
            for point in points.iter().skip(1).rev().map(carry).filter(|(_, t)| t != text) {
                rebuilt.add_undo(&point);
            }
            state.set_undoer(rebuilt);
        }
        state.store(ctx, self.id);
    }
}

/// What the text box gave back, for the helpers that work on its text (the `[[` list, the tag list...): its response, its selection
/// in chars of the note, and where a char of the note is on the screen.
pub(crate) struct BoxOut<'a> {
    pub response: &'a egui::Response,
    pub cursor_range: Option<CCursorRange>,
    pub sel: Sel,
    galley: &'a Galley,
    pos: Pos2,
    /// the part of the screen the note is seen through: the scroll area's view (EDIT-293)
    clip: Rect,
}

impl<'a> BoxOut<'a> {
    pub(crate) fn of(output: &'a egui::text_edit::TextEditOutput, sel: Sel, clip: Rect) -> BoxOut<'a> {
        // (the helpers of the text box (`[[`, `#`, `@`...) work at the cursor: one that is not in the slice has no place in it, and a popup
        // would stand at the slice's end, over the text the pointer is on)
        let last = sel.base.char + output.galley.end().index.0;
        // (nor does one that is outside the view: its list would take the keys and the clicks of text the user sees, EDIT-293)
        let in_box = |r: &CCursorRange| sel.base.is_whole() || (r.primary.index.0 >= sel.base.char && r.primary.index.0 <= last);
        let mut out = BoxOut { response: &output.response.response, cursor_range: None, sel, galley: &output.galley, pos: output.galley_pos, clip };
        out.cursor_range = output.cursor_range.and_then(|_| sel.get(&output.response.response.ctx)).filter(in_box).filter(|r| out.on_screen(r.primary.index.0));
        out
    }

    /// Is the line of the char `note_char` of the note at least partly inside the view? (EDIT-293: the one rule for every list at the cursor.)
    pub(crate) fn on_screen(&self, note_char: usize) -> bool {
        let c = note_char.saturating_sub(self.sel.base.char);
        let r = self.galley.pos_from_cursor(CCursor::new(c)).translate(self.pos.to_vec2());
        r.max.y > self.clip.min.y && r.min.y < self.clip.max.y
    }

    /// The byte of the char `ch` of the note in `text` ([`Sel::byte_of`]).
    pub(crate) fn byte_of(&self, text: &str, ch: usize) -> usize {
        self.sel.byte_of(text, ch)
    }

    /// The line of the char `note_char` as it is drawn, over the width of the text box.
    pub(crate) fn line(&self, note_char: usize) -> Rect {
        let c = note_char.saturating_sub(self.sel.base.char);
        let cursor = self.galley.pos_from_cursor(CCursor::new(c)).translate(self.pos.to_vec2());
        Rect::from_x_y_ranges(self.response.rect.x_range(), cursor.y_range())
    }

    /// Where a popup under the cursor at the char `note_char` of the note goes.
    pub(crate) fn below(&self, note_char: usize) -> Pos2 {
        let c = note_char.saturating_sub(self.sel.base.char);
        self.pos + self.galley.pos_from_cursor(CCursor::new(c)).left_bottom().to_vec2() + egui::Vec2::new(0.0, 4.0)
    }
}

/// The galley of the text box of one frame, seen from the note.
#[derive(Clone)]
pub(crate) struct View {
    base: Base,
    galley: Arc<Galley>,
    pos: Pos2,
    index: Arc<GalleyIndex>,
}

impl View {
    pub(crate) fn new(base: Base, (galley, pos): (Arc<Galley>, Pos2), index: Arc<GalleyIndex>) -> View {
        View { base, galley, pos, index }
    }

    pub(crate) fn base(&self) -> Base {
        self.base
    }

    /// The laid-out text of the box, where it is on the screen, and its lines and rows: in positions of the box (a painter that
    /// is given a position of the note converts it first).
    pub(crate) fn galley(&self) -> &Arc<Galley> {
        &self.galley
    }

    pub(crate) fn pos(&self) -> Pos2 {
        self.pos
    }

    pub(crate) fn index(&self) -> &GalleyIndex {
        &self.index
    }

    /// The text of the box: the note from the base on.
    pub(crate) fn text(&self) -> &str {
        &self.galley.job.text
    }

    pub(crate) fn to_note_byte(&self, slice: usize) -> usize {
        self.base.to_note_byte(slice)
    }

    pub(crate) fn to_note_char(&self, slice: usize) -> usize {
        self.base.to_note_char(slice)
    }

    pub(crate) fn to_note_line(&self, slice: usize) -> usize {
        self.base.to_note_line(slice)
    }

    pub(crate) fn to_note_bytes(&self, slice: Range<usize>) -> Range<usize> {
        self.base.to_note_bytes(slice)
    }

    /// The byte of the box for a byte of the note; none when it is not in the box.
    pub(crate) fn to_slice_byte(&self, note: usize) -> Option<usize> {
        self.base.to_slice_byte(note).filter(|b| *b <= self.text().len())
    }

    pub(crate) fn to_slice_char(&self, note: usize) -> Option<usize> {
        self.base.to_slice_char(note).filter(|c| *c <= self.index.len_chars())
    }

    pub(crate) fn to_slice_line(&self, note: usize) -> Option<usize> {
        self.base.to_slice_line(note).filter(|l| *l < self.index.lines.len())
    }

    pub(crate) fn to_slice_bytes(&self, note: Range<usize>) -> Option<Range<usize>> {
        Some(self.to_slice_byte(note.start)?..self.to_slice_byte(note.end)?)
    }

    /// A selection of the box in chars of the note.
    #[cfg(test)]
    pub(crate) fn range_to_note(&self, r: CCursorRange) -> CCursorRange {
        self.base.range_to_note(r)
    }

    /// The rectangle on the screen of the cursor at the char `note_char` of the note; none when it is not in the box.
    pub(crate) fn char_rect(&self, note_char: usize) -> Option<Rect> {
        let c = self.to_slice_char(note_char)?;
        Some(self.galley.pos_from_cursor(CCursor::new(c)).translate(self.pos.to_vec2()))
    }

    /// The rectangle that egui's text box scrolls to for its cursor at the char `note_char` of the note (`text_cursor_state::cursor_rect`:
    /// the row, at least `row_height` tall, a little taller each side), on the screen.
    pub(crate) fn cursor_scroll_rect(&self, note_char: usize, row_height: f32) -> Option<Rect> {
        let c = self.to_slice_char(note_char)?;
        Some(egui::text_selection::text_cursor_state::cursor_rect(&self.galley, &CCursor::new(c), row_height).translate(self.pos.to_vec2()))
    }

    /// The rectangle on the screen of the cursor at the byte `note_byte` of the note.
    pub(crate) fn byte_rect(&self, note_byte: usize) -> Option<Rect> {
        let b = self.to_slice_byte(note_byte).filter(|b| self.text().is_char_boundary(*b))?;
        self.char_rect(self.to_note_char(markdown::byte_to_char(self.text(), b)))
    }

    /// The char of the note the cursor is at when the pointer is at `p` of the screen (the end of the text below it).
    pub(crate) fn char_at(&self, p: Pos2) -> usize {
        self.to_note_char(self.galley.cursor_from_pos(p - self.pos).index.0)
    }

    /// The char of the note whose glyph is under `p`, if the pointer is really over text.
    pub(crate) fn char_under(&self, p: Pos2) -> Option<usize> {
        super::char_under(&self.galley, self.pos, p).map(|c| self.to_note_char(c))
    }

    /// The chars of the note in the rows that touch the vertical band `clip` of the screen.
    pub(crate) fn visible_chars(&self, clip: Rect) -> Range<usize> {
        let r = self.index.chars_between(clip.min.y - self.pos.y, clip.max.y - self.pos.y);
        let end = r.end.min(self.index.len_chars());
        self.to_note_char(r.start.min(end))..self.to_note_char(end)
    }

    /// The bytes of the note in the rows that touch `clip`.
    pub(crate) fn visible_bytes(&self, clip: Rect) -> Range<usize> {
        let r = self.visible_chars(clip);
        let (a, b) = (r.start - self.base.char, r.end - self.base.char);
        self.to_note_byte(markdown::char_to_byte(self.text(), a))..self.to_note_byte(markdown::char_to_byte(self.text(), b))
    }

    /// The lines of the note that have a row touching `clip`.
    pub(crate) fn visible_lines(&self, clip: Rect) -> Range<usize> {
        let r = self.visible_chars(clip);
        if r.is_empty() {
            return 0..0;
        }
        let (a, b) = (r.start - self.base.char, r.end - self.base.char);
        self.to_note_line(self.index.line_of_char(a))..self.to_note_line(self.index.line_of_char(b - 1) + 1)
    }

    /// The line of the note at the top of a view that starts at the top of `clip` (LINK-028).
    pub(crate) fn top_line(&self, clip: Rect) -> Option<usize> {
        self.index.line_at(clip.min.y - self.pos.y + 1.0).map(|l| self.to_note_line(l))
    }
}

impl NoteEditor {
    /// The text box of this editor: its id and the base of the frame.
    pub(crate) fn sel(&self) -> Sel {
        Sel { id: self.id, base: self.base }
    }

    /// The selection of the text box in chars of the note (see [`Sel::get`]).
    pub(crate) fn selection(&self, ctx: &egui::Context) -> Option<CCursorRange> {
        self.sel().get(ctx)
    }

    /// Put the selection of the text box, in chars of the note.
    pub(crate) fn set_selection(&self, ctx: &egui::Context, range: CCursorRange) {
        self.sel().set(ctx, range);
    }

    /// The selection of the text box as bytes of the note, the lower end first; none before one was placed.
    pub(crate) fn selection_in(&self, ctx: &egui::Context, text: &str) -> Option<Range<usize>> {
        self.selection(ctx).map(|r| {
            let (a, b) = (self.byte_of_char(text, r.primary.index.0), self.byte_of_char(text, r.secondary.index.0));
            a.min(b)..a.max(b)
        })
    }

    /// The frame's text box starts with the base `new`: the selection of the note goes into it in the chars of its text, and its own
    /// undo points (snapshots of the old text) are dropped when the slice is another: it starts elsewhere, or `tail`, the bytes of the note behind it,
    /// is another (EDIT-508).
    /// The selection of the note itself is not touched: a cursor outside the slice stays where it is in the note (EDIT-246).
    pub(super) fn place_box(&mut self, ctx: &egui::Context, new: Base, chars: usize, tail: usize) {
        let moved = new.byte != self.base.byte || new.char != self.base.char || tail != self.box_tail;
        self.base = new;
        self.box_tail = tail;
        if moved && self.sel().has_state(ctx) {
            self.sel().drop_undo_points(ctx);
        }
        self.sel().give(ctx, chars);
    }

    /// The base `new` for a box of the layer's own tests, which keeps the old rule: an end of the selection before the box is at its
    /// start (the window does not clamp, see [`NoteEditor::place_box`]).
    #[cfg(test)]
    pub(super) fn rebase(&mut self, ctx: &egui::Context, new: Base) {
        let now = self.selection(ctx);
        self.place_box(ctx, new, usize::MAX, self.box_tail);
        if let Some(r) = now {
            let clamp = |c: CCursor| CCursor { index: egui::text::CharIndex(c.index.0.max(new.char)), prefer_next_row: c.prefer_next_row };
            self.set_selection(ctx, CCursorRange { primary: clamp(r.primary), secondary: clamp(r.secondary), h_pos: r.h_pos });
        }
    }
}
