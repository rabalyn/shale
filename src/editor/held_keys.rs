//! Keys in the order they came, and the keys of a far cursor or a far selection (EDIT-260 to EDIT-267, #399).
//!
//! The text box shows a slice of the note, so a key that reaches the end of the slice would be lost (egui drops it), land elsewhere
//! (the end of the slice is not the end of the note) or act on a selection the box only holds a clamped copy of. This module sits
//! between the app's own key handling and everything the editor does with a key: it takes the frame's events that act on the cursor
//! (`Event::Text`, `Paste`, `Cut`, `Copy`, `Ime`, a pressed key), puts them in the order they came together with those of earlier
//! frames, and gives the box as many as it can handle right, in this frame:
//!
//! - **the keys that go to an end of the note** (Ctrl+Home, Ctrl+End, Ctrl+Up, Ctrl+Down, Ctrl+A) are done by the editor to the
//!   selection of the note, in their place: the events before them are given to the box first (in the frame before), the events
//!   after them in the frame after (EDIT-260);
//! - **a bound for a frame** (EDIT-261): the keys of one frame may move the cursor by at most [`CAP_LINES`] lines (a word movement is
//!   counted by what the text between is made of), and the slice holds that many lines on both sides of the cursor (`Held::need`,
//!   read by `window_pins`), so the box never meets the end of the slice while the note goes on;
//! - **a cursor far from the view** (EDIT-263): a key that acts on it is held, the view scrolls to the cursor, and the key is given to
//!   the box in the frame in which the cursor is in the slice, so that no frame shows a window of blank space;
//! - **a selection that is not in the slice** (EDIT-264, the virtual selection of the owner's decision): the keys that read or
//!   replace it (copy, cut, typing, paste, Enter, Backspace, Delete, Tab, an input method's text, Left and Right that collapse
//!   it) are done by the editor to the text of the note.
//!
//! The held events go into the input again at the start of the next frame, at the place of the editor (after the app's own
//! shortcuts, so that none of them is seen twice there), and a frame is asked for. They are dropped when the note changes or the
//! text box has not the keyboard (they were meant for it, and typing them into another widget would be wrong).

use super::NoteEditor;
use crate::markdown;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    Event, ImeEvent, Key, Modifiers, Ui,
};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// How many lines the keys of one frame may move the cursor by.
pub(super) const CAP_LINES: usize = 120;
/// How many frames the keys wait for the view to reach a cursor, before the slice goes to the cursor wherever the view is.
const MAX_WAIT: u8 = 20;
/// The most lines the slice holds around the cursor for the keys of one frame (a word movement over blank lines may need more).
const MAX_NEED: usize = 5000;

/// The events that were held back, and what the window needs to know about the keys it let through.
#[derive(Default)]
pub(super) struct Held {
    queue: Vec<Event>,
    rel: PathBuf,
    /// the frames the keys have waited for the view to reach a far cursor
    waited: u8,
    /// the slice goes to the cursor wherever the view is (the view did not get there)
    pub force: bool,
    /// the lines the keys of this frame may move the cursor by: the slice holds that many on both sides of it
    pub need: usize,
    /// the jump the editor made after a key scrolls as little as it takes (what the text box does after a key)
    pub min_scroll: bool,
}

/// What kind of text a replacing event brings.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Put {
    Text,
    Enter,
    Tab { shift: bool },
    Ime,
}

/// What an event does to the cursor and the selection of the text box.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// Ctrl+Home, Ctrl+End, Ctrl+Up, Ctrl+Down, Ctrl+A
    Edge {
        to_end: bool,
        all: bool,
        shift: bool,
    },
    Copy,
    Cut,
    /// replaces the selection with what it brings, at the cursor
    Replace(Put),
    /// deletes the selection, or what is before or after the cursor (a char, a word, a paragraph)
    Remove {
        words: bool,
    },
    /// Left or Right: with a selection and no modifier, it ends the selection at its low or high end
    Arrow {
        right: bool,
        words: bool,
        plain: bool,
    },
    /// any other move of the cursor, by this many lines at most
    Move {
        lines: usize,
    },
    /// an event that does not act on the cursor
    Other,
}

/// Whether the editor orders the event (the others stay where they are in the frame's input).
fn ordered(e: &Event) -> bool {
    matches!(e, Event::Copy | Event::Cut | Event::Text(_) | Event::Paste(_) | Event::PasteImage(_) | Event::Ime(_) | Event::Key { pressed: true, .. })
}

/// What an event does, on a Mac (`mac`, the system of the context: egui's text box decides by it too) or elsewhere.
fn kind(e: &Event, mac: bool) -> Kind {
    let text = |t: &str| !t.is_empty() && t != "\n" && t != "\r";
    match e {
        Event::Copy => Kind::Copy,
        Event::Cut => Kind::Cut,
        Event::Text(t) if text(t) => Kind::Replace(Put::Text),
        Event::Paste(_) | Event::PasteImage(_) => Kind::Replace(Put::Text),
        Event::Ime(ImeEvent::Preedit { text: t, .. } | ImeEvent::Commit(t)) if text(t) => Kind::Replace(Put::Ime),
        Event::Key { key, pressed: true, modifiers: m, .. } => key_kind(*key, *m, mac),
        _ => Kind::Other,
    }
}

fn key_kind(key: Key, m: Modifiers, mac: bool) -> Kind {
    let words = m.alt || m.ctrl;
    // (on a Mac, Ctrl without Shift is the Emacs keys of the text box: on the arrows, Home and End it only ends the selection, EDIT-260)
    let emacs = mac && m.ctrl && !m.shift;
    match key {
        Key::A if m.command && !m.alt => Kind::Edge { to_end: true, all: true, shift: m.shift },
        Key::Home | Key::End if m.ctrl && !m.alt && !emacs => Kind::Edge { to_end: key == Key::End, all: false, shift: m.shift },
        Key::ArrowUp | Key::ArrowDown if m.command && !m.alt && !emacs => Kind::Edge { to_end: key == Key::ArrowDown, all: false, shift: m.shift },
        Key::Backspace | Key::Delete => Kind::Remove { words },
        Key::H | Key::K | Key::U | Key::W if m.ctrl => Kind::Remove { words: key == Key::W },
        Key::Enter if m.is_none() => Kind::Replace(Put::Enter),
        Key::Tab if !m.command && !m.alt => Kind::Replace(Put::Tab { shift: m.shift }),
        Key::ArrowLeft | Key::ArrowRight => Kind::Arrow { right: key == Key::ArrowRight, words, plain: m.is_none() },
        Key::ArrowUp | Key::ArrowDown => Kind::Move { lines: 1 },
        Key::Home | Key::End => Kind::Move { lines: 0 },
        Key::P | Key::N | Key::B | Key::F | Key::E | Key::A if emacs => Kind::Move { lines: 1 },
        _ => Kind::Other,
    }
}

impl Kind {
    /// The event changes the text or moves the cursor of the box: it needs the cursor in the slice.
    fn acts(self) -> bool {
        matches!(self, Kind::Replace(_) | Kind::Remove { .. } | Kind::Arrow { .. } | Kind::Move { .. })
    }
}

/// The selection as the keys of one frame see it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Sel {
    /// no selection, only a cursor
    Cursor,
    /// a selection; `far` when an end of it is not in the reach of the view (the box has only a clamped copy of it)
    Range { far: bool },
}

impl Sel {
    fn far(self) -> bool {
        self == Sel::Range { far: true }
    }
}

/// The lines a run of `words` word movements may cross in `text` from `at`, both ways (an upper bound: a word movement skips the
/// blanks and one word), counted up to `limit`.
fn word_lines(text: &str, at: usize, words: usize, limit: usize) -> usize {
    fn run(chars: impl Iterator<Item = char>, words: usize, limit: usize) -> usize {
        let (mut lines, mut left, mut in_word) = (0, words, false);
        for c in chars {
            if c.is_whitespace() {
                if in_word {
                    left -= 1;
                    if left == 0 {
                        break;
                    }
                    in_word = false;
                }
                lines += usize::from(c == '\n');
                if lines >= limit {
                    break;
                }
            } else {
                in_word = true;
            }
        }
        lines
    }
    let (after, before) = (run(text[at..].chars(), words, limit), run(text[..at].chars().rev(), words, limit));
    after.max(before) + 1
}

/// What the keys of a frame have done so far.
struct Run {
    /// the events the box gets, in order
    now: Vec<Event>,
    /// an event that acts on the cursor is among them (the selection is the box's from here on)
    moved: bool,
    /// the lines the cursor may have moved by, without the word movements
    lines: usize,
    words: usize,
    changed: bool,
    /// the cursor is far from the view and a key waits for it
    far_cursor: Option<usize>,
}

impl NoteEditor {
    /// How many events are held for the next frame (tests).
    #[cfg(test)]
    pub(crate) fn held_events(&self) -> usize {
        self.held.queue.len()
    }

    /// The heights the keys of this frame may act on: the view with the guard of the window (the part around the view that the window
    /// always holds).
    fn reach(&self, ui: &Ui, top: f32) -> Range<f32> {
        let clip = ui.clip_rect();
        let screen = clip.height().clamp(200.0, 4000.0);
        let guard = screen * 0.5;
        (clip.min.y - top - guard)..(clip.max.y - top + guard)
    }

    /// Whether the char `c` of the note is in a block that the window of this frame holds.
    fn near(&self, c: usize, reach: &Range<f32>) -> bool {
        let blocks = self.win.blocks();
        let h = blocks.at_char(c.min(blocks.total_chars()));
        h.y + h.height >= reach.start && h.y <= reach.end
    }

    /// The selection as the keys see it, and the char its moving end is at.
    fn sel_now(&self, ctx: &egui::Context, reach: &Range<f32>) -> (Sel, Option<usize>) {
        match self.selection(ctx) {
            None => (Sel::Cursor, None),
            Some(r) if r.primary == r.secondary => (Sel::Cursor, Some(r.primary.index.0)),
            Some(r) => (Sel::Range { far: !(self.near(r.primary.index.0, reach) && self.near(r.secondary.index.0, reach)) }, Some(r.primary.index.0)),
        }
    }

    /// Whether the vim engine takes the event before the text box would (vim-lite outside insert mode: keys and text are its own).
    fn vim_takes(&self, e: &Event) -> bool {
        if !self.vim_enabled || self.vim.mode == crate::vim::Mode::Insert {
            return false;
        }
        match e {
            Event::Text(_) | Event::Ime(_) => true,
            Event::Paste(_) => self.vim.paste_pending,
            // Home and End are vim's, with Ctrl too
            Event::Key { key: Key::Home | Key::End, modifiers: m, .. } => !(m.alt || m.shift && (m.ctrl || m.command)),
            Event::Key { key, modifiers: m, .. } => !(m.ctrl || m.command || m.alt || m.mac_cmd) && matches!(key, Key::Escape | Key::Enter | Key::Backspace | Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown),
            _ => false,
        }
    }

    /// The first step of a frame: the events that act on the cursor are ordered with those that were held, the ones that the box can
    /// handle right in this frame stay in the input, the rest is held for the next one. True when the text changed (a key done to a
    /// selection that is not in the slice).
    pub(super) fn order_events(&mut self, ui: &mut Ui, text: &mut String, rel: &Path, top: f32) -> bool {
        if self.held.rel != rel {
            self.held = Held { rel: rel.to_path_buf(), ..Default::default() };
            // the places of the jump list are of the old note (EDIT-303)
            self.vim.clear_jumps();
        }
        self.held.need = 0;
        #[cfg(test)]
        if self.whole_window || self.skip_lines > 0 {
            return false;
        }
        if !ui.ctx().memory(|m| m.has_focus(self.id)) {
            self.held = Held { rel: rel.to_path_buf(), ..Default::default() };
            return false;
        }
        // a cell of a table that is edited in the grid takes the keys: they are its own text box's, not the note's
        if !self.win.ready() || self.grid.cell.is_some() {
            return false;
        }
        let mut all = std::mem::take(&mut self.held.queue);
        ui.input_mut(|i| {
            let mut taken = Vec::new();
            i.events.retain(|e| {
                let order = ordered(e);
                if order {
                    taken.push(e.clone());
                }
                !order
            });
            all.extend(taken);
        });
        if all.is_empty() {
            self.held_edge.0 = None;
            self.held.waited = 0;
            self.held.force = false;
            return false;
        }
        let reach = self.reach(ui, top);
        let mut run = Run { now: Vec::new(), moved: false, lines: 0, words: 0, changed: false, far_cursor: None };
        let mut next = 0;
        while next < all.len() && self.take_one(ui, text, rel, (&all[next], &reach), &mut run) {
            next += 1;
        }
        let words = if run.words > 0 { self.words_cost(ui.ctx(), text, run.words) } else { 0 };
        self.held.need = (run.lines + words).min(MAX_NEED);
        self.held.queue = all.split_off(next);
        match run.far_cursor {
            Some(c) => {
                self.held.waited = self.held.waited.saturating_add(1);
                self.held.force = self.held.waited > MAX_WAIT;
                self.scroll_to_char(ui, c, top);
            }
            None => {
                // the key is given to the box now: the cursor is made exact at the edge the jump came to (EDIT-299)
                self.held_edge = (None, if self.held.waited > 0 { self.held_edge.0 } else { None });
                self.held.waited = 0;
                self.held.force = false;
            }
        }
        if !self.held.queue.is_empty() {
            ui.ctx().request_repaint();
        }
        ui.input_mut(|i| i.events.extend(run.now));
        run.changed
    }

    /// The window of this frame does not hold the cursor and events that act on it are about to reach the box (typed by something that runs
    /// after the order of the frame, such as vim's insert after a change): they would land at the edge of the slice. They go back to the
    /// held events, in front, and the view scrolls to the cursor.
    pub(super) fn hold_late_events(&mut self, ui: &Ui, cursor: usize, top: f32) {
        // (only keys that are the note's: a cell of a table or another widget that has the keyboard keeps its own)
        if !ui.ctx().memory(|m| m.has_focus(self.id)) || self.grid.cell.is_some() {
            return;
        }
        let mut late = Vec::new();
        let mac = ui.ctx().os() == egui::os::OperatingSystem::Mac;
        ui.input_mut(|i| {
            i.events.retain(|e| {
                let acts = ordered(e) && kind(e, mac).acts();
                if acts {
                    late.push(e.clone());
                }
                !acts
            })
        });
        if late.is_empty() {
            return;
        }
        late.append(&mut self.held.queue);
        self.held.queue = late;
        self.scroll_to_char(ui, cursor, top);
    }

    /// The lines that `words` word movements from the cursor may cross.
    fn words_cost(&self, ctx: &egui::Context, text: &str, words: usize) -> usize {
        let at = self.selection(ctx).map_or(text.len(), |r| markdown::char_to_byte(text, r.primary.index.0));
        word_lines(text, at, words, CAP_LINES * 2)
    }

    /// One event of the order: done by the editor, or given to the box (`run.now`). False when it has to wait for the next frame.
    fn take_one(&mut self, ui: &mut Ui, text: &mut String, rel: &Path, (event, reach): (&Event, &Range<f32>), run: &mut Run) -> bool {
        let ctx = ui.ctx().clone();
        let (sel, cursor) = self.sel_now(&ctx, reach);
        let k = if self.vim_takes(event) { Kind::Other } else { kind(event, ctx.os() == egui::os::OperatingSystem::Mac) };
        if let Kind::Edge { to_end, all, shift } = k {
            // (it changes what the keys before it would act on: they come first)
            if !run.now.is_empty() {
                return false;
            }
            self.edge(ui, text, (to_end, all, shift));
            return true;
        }
        if sel.far() {
            if let Some(done) = self.far_selection_key(ui, text, rel, k, run) {
                return done;
            }
        }
        let cursor = self.selection(&ctx).map(|r| r.primary.index.0).or(cursor);
        // a key that acts on a cursor far from the view waits until the view is there
        if k.acts() && !run.moved && !self.held.force {
            if let Some(c) = cursor.filter(|c| !self.near(*c, reach)) {
                run.far_cursor = Some(c);
                return false;
            }
        }
        if !self.within_frame_bound(&ctx, text, k, run) {
            return false;
        }
        run.moved |= k.acts();
        run.now.push(event.clone());
        true
    }

    /// The bound of a frame (EDIT-261): the keys of a frame move the cursor by at most [`CAP_LINES`] lines, the first one whatever it is.
    /// True when `k` fits; the lines it may move by are counted then.
    fn within_frame_bound(&self, ctx: &egui::Context, text: &str, k: Kind, run: &mut Run) -> bool {
        let (lines, words) = match k {
            Kind::Remove { words: true } | Kind::Arrow { words: true, .. } => (run.lines, run.words + 1),
            Kind::Remove { .. } | Kind::Arrow { .. } => (run.lines + 1, run.words),
            Kind::Move { lines } => (run.lines + lines, run.words),
            _ => return true,
        };
        let cost = lines + if words > 0 { self.words_cost(ctx, text, words) } else { 0 };
        if cost > CAP_LINES && run.moved {
            return false;
        }
        (run.lines, run.words) = (lines, words);
        true
    }

    /// A key that reads or replaces a selection that is not in the slice (EDIT-264): the editor does it to the text of the note.
    /// `Some(done)` when the event is dealt with (`false`: it waits for the next frame, the keys before it are in the box), `None` when
    /// it goes on to the box (it does not read the selection, or the selection is gone and it acts at the cursor).
    fn far_selection_key(&mut self, ui: &Ui, text: &mut String, rel: &Path, k: Kind, run: &mut Run) -> Option<bool> {
        let reads = matches!(k, Kind::Copy | Kind::Cut | Kind::Remove { .. } | Kind::Replace(_) | Kind::Arrow { plain: true, .. });
        if !reads {
            return None;
        }
        if run.moved {
            // the keys before it moved the selection in the box: it is the box's until they are done
            return Some(false);
        }
        let ctx = ui.ctx();
        let (a, b) = self.selected_bytes(ctx, text);
        match k {
            Kind::Copy => ctx.copy_text(text[a..b].to_string()),
            Kind::Cut => {
                ctx.copy_text(text[a..b].to_string());
                self.replace_selection(ui, text, rel, "");
                run.changed = true;
            }
            Kind::Remove { .. } => {
                self.replace_selection(ui, text, rel, "");
                run.changed = true;
            }
            Kind::Arrow { right, .. } => {
                let r = self.selection(ctx).expect("a selection that is far has ends");
                let c = if right { r.primary.index.0.max(r.secondary.index.0) } else { r.primary.index.0.min(r.secondary.index.0) };
                self.set_selection(ctx, CCursorRange::one(CCursor::new(c)));
                self.last_selection = Some((c, c));
            }
            Kind::Replace(Put::Enter) => {
                self.replace_selection(ui, text, rel, "\n");
                run.changed = true;
            }
            Kind::Replace(put) => {
                // (the indent of the lines by a Tab on list items or headings is done to the note by `smart_edit_keys`, with the selection)
                let indents = matches!(put, Put::Tab { shift } if crate::lists::indent(text, a..b, shift).is_some());
                // (a composition that is under way has its preedit text as the selection)
                if !indents && !(put == Put::Ime && self.composing) {
                    self.replace_selection(ui, text, rel, "");
                    run.changed = true;
                }
                return None;
            }
            _ => return None,
        }
        Some(true)
    }

    /// The selection as bytes of the note, the low end first.
    fn selected_bytes(&self, ctx: &egui::Context, text: &str) -> (usize, usize) {
        let r = self.selection_in(ctx, text).unwrap_or(text.len()..text.len());
        (r.start, r.end)
    }

    /// The selection of the note is replaced by `with` in the text of the note: one step of the typing, the cursor after it, the view
    /// on its way there. (What the box does to a selection it holds, for a selection it only holds a clamped copy of.)
    fn replace_selection(&mut self, ui: &Ui, text: &mut String, rel: &Path, with: &str) {
        let ctx = ui.ctx();
        let (a, b) = self.selected_bytes(ctx, text);
        let from = markdown::byte_to_char(text, a);
        text.replace_range(a..b, with);
        let c = from + with.chars().count();
        self.set_selection(ctx, CCursorRange::one(CCursor::new(c)));
        self.last_selection = Some((c, c));
        self.vim_scroll = Some(c);
        self.held.min_scroll = true;
        // typing that goes on from here is one step of the history with this
        if !self.vim_enabled {
            let now = ui.input(|i| i.time);
            let first = self.typing.as_ref().filter(|t| t.rel == rel).map_or(now, |t| t.first);
            self.typing = Some(super::Typing { rel: rel.to_path_buf(), first, last: now });
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(super::TYPING_REST));
        }
    }

    /// Ctrl+Home, Ctrl+End, Ctrl+Up, Ctrl+Down and Ctrl+A, done to the selection of the note (the box would take them to the ends of its
    /// slice), and the view follows the cursor there as it does in a text box that holds the whole note (its moving end is the end it
    /// scrolls to: the end of the note for select all).
    fn edge(&mut self, ui: &Ui, text: &str, (to_end, all, shift): (bool, bool, bool)) {
        let ctx = ui.ctx();
        let total = text.chars().count();
        let now = self.selection(ctx).unwrap_or(CCursorRange::one(CCursor::new(total)));
        let to = if to_end { total } else { 0 };
        let range = if all {
            CCursorRange::two(CCursor::new(0), CCursor::new(total))
        } else if shift {
            CCursorRange { primary: CCursor::new(to), secondary: now.secondary, h_pos: None }
        } else {
            CCursorRange::one(CCursor::new(to))
        };
        self.set_selection(ctx, range);
        self.pending_cursor = None;
        self.vim_scroll = Some(range.primary.index.0);
        self.held.min_scroll = true;
        self.last_selection = Some((range.primary.index.0, range.secondary.index.0));
    }

    /// The view scrolls to the char `c` of the note, to where the table says it is (no animation: the keys wait for it).
    fn scroll_to_char(&mut self, ui: &Ui, c: usize, top: f32) {
        let blocks = self.win.blocks();
        let h = blocks.at_char(c.min(blocks.total_chars()));
        let inside = if h.chars == 0 { 0.0 } else { (c - h.char.min(c)) as f32 / h.chars as f32 };
        let rect = egui::Rect::from_min_size(egui::pos2(ui.clip_rect().min.x, top + h.y + h.height * inside), egui::vec2(1.0, 16.0));
        // (as little as it takes, as the text box does for the key that follows; the heights are estimates, so the cursor is put at the edge
        // the view came to, as the text box does, when the key is given to the box, EDIT-299)
        let clip = ui.clip_rect();
        if self.held_edge.0.is_none() && (rect.min.y < clip.min.y || rect.max.y > clip.max.y) {
            self.held_edge.0 = Some(if rect.min.y < clip.min.y { egui::Align::TOP } else { egui::Align::BOTTOM });
        }
        ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
        ui.ctx().request_repaint();
    }
}
