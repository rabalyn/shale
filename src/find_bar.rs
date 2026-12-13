//! The find bar of an open note (EDIT-135, EDIT-136, EDIT-137): its state, its search over the
//! text of the note (through [`crate::find`]) and the one line it draws. How the editor reacts to
//! it (the selection, the scrolling, the painted matches) is `editor/find_ui.rs`.

use std::ops::Range;

use eframe::egui::{self, text::CCursor, Galley, Key, Modifiers, Pos2, Rect, RichText, Ui};

use crate::find::{self, FindError, Found, Query};
use crate::theme;

/// The options of the bar, shared by every tab and pane and kept until the app closes: in the
/// context's memory, never in the vault or the config (EDIT-137).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
}

fn options_id() -> egui::Id {
    egui::Id::unique("find-bar-options")
}

impl Options {
    pub fn get(ctx: &egui::Context) -> Options {
        ctx.data(|d| d.get_temp(options_id())).unwrap_or_default()
    }

    pub fn set(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(options_id(), self));
    }
}

/// The keys the tooltips of the bar name (the current bindings of the keymap, KEY-054).
#[derive(Clone, Debug, Default)]
pub struct Keys {
    pub find: String,
    pub replace: String,
    pub next: String,
    pub prev: String,
}

/// What the editor lets the bar do in this frame.
#[derive(Clone, Copy, Debug)]
pub struct Mode {
    /// false under a modal dialog: the fields' Enter and Esc then do nothing (EDIT-140)
    pub keys_on: bool,
    /// the note can be replaced in: not while a table cell is edited in the grid (EDIT-139)
    pub can_replace: bool,
    /// the text box has a selection of more than one line, which “In selection” can take (EDIT-137)
    pub can_range: bool,
}

/// What a click on Replace or Replace all, or an Enter in the Replace field, asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replace {
    One,
    All,
}

/// What the bar was asked to do with the matches in the next frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    /// The next match after the current one (or after the cursor).
    Next,
    Prev,
    /// The first match at or after the cursor, shown and scrolled to, with the selection of the text box left alone.
    FromCursor,
    /// Like `FromCursor`, for a change of the text: no scrolling and no unfolding.
    Quiet,
}

/// The matches of one text and one query.
struct Computed {
    key: (usize, u64, Query),
    found: Result<Found, FindError>,
}

/// The state of the find bar of one tab.
#[derive(Default)]
pub struct FindBar {
    pub open: bool,
    /// the text of the field
    pub text: String,
    /// give the field the keyboard (and select its text) in the next frame
    pub focus_field: bool,
    /// the second row, with the Replace field and its buttons, is shown (EDIT-139)
    pub replace_open: bool,
    /// the text of the Replace field
    pub replace_text: String,
    /// give the Replace field the keyboard (and select its text) in the next frame
    pub focus_replace: bool,
    /// the byte range “In selection” keeps the search inside, `None` while the option is off (EDIT-137)
    pub within: Option<Range<usize>>,
    /// the text `within` is of, to follow the edits of it
    within_text: String,
    /// how often the note was reloaded from disk when the range was taken (a change from outside switches it off)
    pub reloads: u32,
    /// what the bar says in place of the count until the next key: “Replaced 5 matches”
    pub message: Option<String>,
    /// the bar is over the reading view: its matches are those of the text the reader draws (EDIT-138)
    pub reading: bool,
    /// the matches the reading view drew last frame, and the error of the pattern in them
    pub reader_total: Option<usize>,
    reader_error: Option<FindError>,
    computed: Option<Computed>,
    /// the index in the matches of the current one
    pub current: Option<usize>,
    pub go: Option<Go>,
    /// the current match is shown (unfolded, scrolled to) in the next frame of the editor
    pub reveal: bool,
    /// the current match is selected in the text box in the next frame of the editor
    pub select: bool,
    /// the cursor of the text box (byte) when the current match was chosen, or the start of the match when it was selected: a
    /// cursor still there means that nobody has moved it since, so Next and Previous go on from the current match
    anchor: Option<usize>,
}

impl FindBar {
    /// Search `text` for the field's text with the options; true when the matches are new.
    pub fn refresh(&mut self, text: &str, options: Options) -> bool {
        let query = self.query(options);
        let key = (text.len(), crate::fold_ui::hash_of(text), query);
        if self.computed.as_ref().is_some_and(|c| c.key == key) {
            return false;
        }
        let found = find::find_all(text, &key.2);
        self.computed = Some(Computed { key, found });
        self.current = None;
        true
    }

    /// What the field asks for with these options, inside the range of “In selection” when it is on.
    pub fn query(&self, options: Options) -> Query {
        Query { needle: self.text.clone(), match_case: options.match_case, whole_word: options.whole_word, regex: options.regex, within: self.within.clone() }
    }

    /// Switch “In selection” on with `range` (bytes of `text`) or off.
    pub fn set_within(&mut self, range: Option<Range<usize>>, text: &str) {
        self.within_text = if range.is_some() { text.to_string() } else { String::new() };
        self.within = range;
    }

    /// Keep the range of “In selection” on the same words when the text changed (EDIT-137): an edit before it shifts it, one
    /// inside it grows or shrinks it, one across an edge cuts it; a range that is gone switches the option off.
    pub fn follow_edits(&mut self, text: &str) {
        let Some(range) = self.within.clone() else { return };
        if self.within_text == text {
            return;
        }
        let old = std::mem::take(&mut self.within_text);
        let mut head = old.bytes().zip(text.bytes()).take_while(|(a, b)| a == b).count();
        while !(old.is_char_boundary(head) && text.is_char_boundary(head)) {
            head -= 1;
        }
        let max_tail = old.len().min(text.len()) - head;
        let mut tail = old.bytes().rev().zip(text.bytes().rev()).take(max_tail).take_while(|(a, b)| a == b).count();
        while !(old.is_char_boundary(old.len() - tail) && text.is_char_boundary(text.len() - tail)) {
            tail -= 1;
        }
        // the edit replaced old[head..old_end] by text[head..new_end]
        let (old_end, new_end) = (old.len() - tail, text.len() - tail);
        let shift = |x: usize| x + new_end - old_end;
        let (start, end) = if old_end <= range.start {
            (shift(range.start), shift(range.end))
        } else if head >= range.end {
            (range.start, range.end)
        } else if head >= range.start && old_end <= range.end {
            (range.start, shift(range.end))
        } else if head < range.start && old_end < range.end {
            (new_end, shift(range.end))
        } else if head >= range.start {
            (range.start, head)
        } else {
            (0, 0)
        };
        if start < end && end <= text.len() {
            self.within = Some(start..end);
            self.within_text = text.to_string();
        } else {
            self.within = None;
        }
    }

    /// The bar goes over the reading view or back over the editor: the current match is found again, from the top of the view
    /// (reading) or from the cursor (editing); the text and the options stay (EDIT-138).
    pub fn set_reading(&mut self, on: bool) {
        if self.reading != on {
            self.reading = on;
            self.current = None;
            self.go = None;
            self.reveal = false;
            self.select = false;
            self.reader_total = None;
            self.reader_error = None;
            if !on {
                self.go = Some(Go::Quiet);
            }
        }
    }

    /// What the reading view drew for the bar in one frame: how many matches there are, the first one in the visible
    /// part of the view, the error of the pattern, and whether the current match was scrolled to. True when the bar
    /// needs another frame.
    pub fn reader_result(&mut self, total: usize, first: Option<(usize, bool)>, error: Option<FindError>, scrolled: bool) -> bool {
        let before = (self.reader_total, self.current, self.reveal);
        self.reader_total = Some(total);
        self.reader_error = error;
        if scrolled {
            self.reveal = false;
        }
        if self.current.is_some_and(|i| i >= total) {
            self.current = None;
        }
        if self.current.is_none() && total > 0 && !self.text.is_empty() {
            match first {
                // the first match from the top of the view; far below it, it is scrolled to
                Some((i, visible)) => {
                    self.current = Some(i);
                    self.reveal = !visible;
                }
                None => {
                    self.current = Some(0);
                    self.reveal = true;
                }
            }
        }
        (self.reader_total, self.current, self.reveal) != before
    }

    /// Next, Previous in the reading view: from the matches of the last frame, with wrapping; the match is scrolled to.
    pub fn reader_step(&mut self, forward: bool) {
        let total = self.reader_total.unwrap_or(0);
        if total == 0 {
            return;
        }
        self.current = Some(match (self.current, forward) {
            (Some(i), true) => (i + 1) % total,
            (Some(i), false) => (i + total - 1) % total,
            (None, true) => 0,
            (None, false) => total - 1,
        });
        self.reveal = true;
    }

    /// Make match `i` the current one, to be shown and, with `select`, selected in the text box (after a replacement).
    pub fn set_current(&mut self, i: Option<usize>, select: bool) {
        self.current = i;
        self.reveal = i.is_some();
        self.select = i.is_some() && select;
        self.anchor = i.and_then(|i| self.matches().get(i).map(|m| m.start));
    }

    /// The matches (byte ranges), none for an empty field or an invalid pattern.
    pub fn matches(&self) -> &[Range<usize>] {
        match self.computed.as_ref().map(|c| &c.found) {
            Some(Ok(f)) => &f.matches,
            _ => &[],
        }
    }

    /// The length of the text the matches are of.
    pub fn text_len(&self) -> Option<usize> {
        self.computed.as_ref().map(|c| c.key.0)
    }

    /// Move to the match `go` asks for, from the selection `sel` of the text box (bytes). The
    /// text box's cursor is at the start of the current match after a move (the selection of an
    /// editor that does not have the keyboard is its cursor), so a cursor there means "still on it".
    pub fn resolve(&mut self, sel: Range<usize>) {
        let Some(go) = self.go.take() else { return };
        let matches = self.matches();
        let n = matches.len();
        if n == 0 {
            self.current = None;
            return;
        }
        let on_current = self.current.filter(|&i| i < n && self.anchor == Some(sel.start));
        let i = match (go, on_current) {
            (Go::Next, Some(i)) => (i + 1) % n,
            (Go::Prev, Some(i)) => (i + n - 1) % n,
            // a cursor on a match, or a match selected, is on it: the next one is after it
            (Go::Next, None) => find::next_match(matches, sel.end.max(sel.start + 1), true).unwrap_or(0),
            (Go::Prev, None) => find::next_match(matches, sel.start, false).unwrap_or(0),
            (Go::FromCursor | Go::Quiet, _) => find::next_match(matches, sel.start, true).unwrap_or(0),
        };
        self.current = Some(i);
        self.reveal = go != Go::Quiet;
        self.select = matches!(go, Go::Next | Go::Prev);
        self.anchor = Some(if self.select { self.matches()[i].start } else { sel.start });
    }

    /// The range of the current match.
    pub fn current_range(&self) -> Option<Range<usize>> {
        self.current.and_then(|i| self.matches().get(i).cloned())
    }

    /// What the bar says about the matches: “3 of 12”, “No matches”, the error of a pattern, “10000+” after the cap (EDIT-136).
    pub fn status_text(&self) -> String {
        if let Some(m) = &self.message {
            return m.clone();
        }
        if self.text.is_empty() {
            return String::new();
        }
        if self.reading {
            return match (&self.reader_error, self.reader_total) {
                (Some(e), _) => format!("Invalid pattern: {e}"),
                (None, None) => String::new(),
                (None, Some(0)) => "No matches".to_string(),
                (None, Some(n)) => match self.current {
                    Some(i) => format!("{} of {n}", i + 1),
                    None => n.to_string(),
                },
            };
        }
        match self.computed.as_ref().map(|c| &c.found) {
            None => String::new(),
            Some(Err(e)) => format!("Invalid pattern: {e}"),
            Some(Ok(f)) if f.matches.is_empty() => "No matches".to_string(),
            Some(Ok(f)) => {
                let total = if f.cut { format!("{}+", find::MAX_MATCHES) } else { f.matches.len().to_string() };
                match self.current {
                    Some(i) => format!("{} of {total}", i + 1),
                    None => total,
                }
            }
        }
    }

    /// Is the field's text an invalid pattern, or are there no matches for it (the field's red edge)?
    pub fn is_bad(&self) -> bool {
        if self.reading {
            return !self.text.is_empty() && self.reader_total == Some(0);
        }
        !self.text.is_empty() && self.matches().is_empty()
    }

    pub fn is_error(&self) -> bool {
        if self.reading {
            return self.reader_error.is_some();
        }
        matches!(self.computed.as_ref().map(|c| &c.found), Some(Err(_)))
    }
}

/// What a frame of the bar did.
#[derive(Default)]
pub struct Outcome {
    pub close: bool,
    /// the text of the field was edited
    pub edited: bool,
    pub go: Option<Go>,
    /// the options changed
    pub options: bool,
    /// Replace or Replace all was asked for (EDIT-139)
    pub replace: Option<Replace>,
    /// the button “In selection” was clicked
    pub range_toggle: bool,
}

pub fn field_id(editor: egui::Id) -> egui::Id {
    editor.with("find-field")
}

pub fn replace_id(editor: egui::Id) -> egui::Id {
    editor.with("replace-field")
}

/// The width of the find and the replace field (EDIT-135).
const FIELD_WIDTH: f32 = 220.0;

/// Show a one-line field in a place of its own of `FIELD_WIDTH` and the height of a button, which it fills (EDIT-135). Left to size itself (`desired_width`), an empty
/// field with a hint came out as narrow as its hint in the wrapped row, and the buttons that follow drew over it (#1273): the width is the place's, not the field's,
/// so it cannot depend on whether the field has text.
fn fixed_field(ui: &mut Ui, field: egui::TextEdit<'_>) -> egui::text_edit::TextEditOutput {
    let size = egui::vec2(FIELD_WIDTH, ui.spacing().interact_size.y);
    let layout = egui::Layout::centered_and_justified(egui::Direction::LeftToRight);
    let (_, rect) = ui.allocate_space(size);
    // a child of its own, not `scope_builder`: that one allocates the child's rectangle in the wrapped row again, after the place above, and a rectangle that does not
    // overlap the cursor sends the cursor back to the start of the field, so that the buttons drew over it
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    field.show(&mut child)
}

/// The keys a field of the bar keeps for itself: Esc (the bar closes and gives the keyboard back itself) and the arrows. Naming only Esc would drop the arrows
/// of the `TextEdit`'s own filter, and egui would then use Left and Right to move the keyboard to the next widget instead of the cursor (EDIT-307).
fn field_filter() -> egui::EventFilter {
    egui::EventFilter { escape: true, horizontal_arrows: true, vertical_arrows: true, ..Default::default() }
}

/// Draw the bar (one line, wrapping on a narrow pane, and the replace row under it when it is open).
pub fn show(ui: &mut Ui, bar: &mut FindBar, editor: egui::Id, options: &mut Options, keys: &Keys, mode: Mode) -> Outcome {
    let mut out = Outcome::default();
    let p = theme::palette();
    let id = field_id(editor);
    let rid = replace_id(editor);
    let (find_focus, replace_focus) = ui.ctx().memory(|m| (m.has_focus(id), m.has_focus(rid)));
    if find_focus && mode.keys_on {
        // Shift+Enter first: a plain Enter pattern matches it too
        let (shift_enter, enter, esc) = ui.input_mut(|i| (i.consume_key(Modifiers::SHIFT, Key::Enter), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        if enter {
            out.go = Some(Go::Next);
        } else if shift_enter {
            out.go = Some(Go::Prev);
        }
        out.close |= esc;
    }
    if replace_focus && mode.keys_on {
        // Ctrl+Enter replaces all, Enter replaces the current match (EDIT-139); a shift Enter is taken so that it does nothing
        let (all, shift_enter, enter, esc) =
            ui.input_mut(|i| (i.consume_key(Modifiers::COMMAND, Key::Enter), i.consume_key(Modifiers::SHIFT, Key::Enter), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        if mode.can_replace {
            if all {
                out.replace = Some(Replace::All);
            } else if enter && !shift_enter {
                out.replace = Some(Replace::One);
            }
        }
        out.close |= esc;
    }
    egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let status = bar.status_text();
            let bad = bar.is_bad();
            // Esc stays with the field, so that the bar can close and give the keyboard back itself
            let mut field = egui::TextEdit::singleline(&mut bar.text).id(id).hint_text("Find").event_filter(field_filter());
            if bad {
                field = field.text_color(p.link_missing);
            }
            let res = fixed_field(ui, field);
            if bad {
                ui.painter().rect_stroke(res.response.rect.expand(1.0), 3.0, egui::Stroke::new(1.0, p.link_missing), egui::StrokeKind::Outside);
            }
            if bar.focus_field {
                bar.focus_field = false;
                ui.memory_mut(|m| m.request_focus(id));
                crate::field_select::select_all(ui.ctx(), id, bar.text.chars().count());
            }
            res.response.widget_info(|| egui::WidgetInfo::text_edit(true, "Find", "", &bar.text));
            res.response.response.clone().on_hover_text(format!("Find in the note ({})", keys.find));
            out.edited |= res.response.changed();
            let colour = if bar.is_error() || bad { p.link_missing } else { p.muted };
            ui.label(RichText::new(status.clone()).size(12.0).color(colour));
            let opts = [("Aa", "Match case", &mut options.match_case), ("ab", "Whole word", &mut options.whole_word), (".*", "Regular expression", &mut options.regex)];
            for (label, name, on) in opts {
                let tip = format!("{name}: {}", if *on { "on" } else { "off" });
                if ui.selectable_label(*on, RichText::new(label).monospace()).on_hover_text(tip).clicked() {
                    *on = !*on;
                    out.options = true;
                }
            }
            // “In selection”: greyed out while the text box has no selection of more than one line (EDIT-137)
            let on = bar.within.is_some();
            let tip = match (on, mode.can_range) {
                (true, _) => "In selection: on (the search stays inside the part of the note that was selected)".to_string(),
                (false, true) => "In selection: off (search only inside the selected lines)".to_string(),
                (false, false) => "In selection: select more than one line of the note first".to_string(),
            };
            let button = ui.add_enabled(on || mode.can_range, egui::Button::selectable(on, RichText::new("[ ]").monospace()));
            if button.on_hover_text(tip).on_disabled_hover_text("In selection: select more than one line of the note first").clicked() {
                out.range_toggle = true;
            }
            if ui.button("↑").on_hover_text(format!("Previous match ({}, {})", keys.prev, "Shift+Enter")).clicked() {
                out.go = Some(Go::Prev);
            }
            if ui.button("↓").on_hover_text(format!("Next match ({}, Enter)", keys.next)).clicked() {
                out.go = Some(Go::Next);
            }
            if ui.button("✕").on_hover_text("Close (Esc)").clicked() {
                out.close = true;
            }
        });
        if bar.replace_open {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let field = egui::TextEdit::singleline(&mut bar.replace_text).id(rid).hint_text("Replace").event_filter(field_filter());
                let res = fixed_field(ui, field);
                if bar.focus_replace {
                    bar.focus_replace = false;
                    ui.memory_mut(|m| m.request_focus(rid));
                    crate::field_select::select_all(ui.ctx(), rid, bar.replace_text.chars().count());
                }
                res.response.widget_info(|| egui::WidgetInfo::text_edit(true, "Replace", "", &bar.replace_text));
                res.response.response.clone().on_hover_text(format!("Replace with ({}): Enter replaces, Ctrl+Enter replaces all", keys.replace));
                let why = "Not while a table cell is edited";
                let one = ui.add_enabled(mode.can_replace, egui::Button::new("Replace")).on_hover_text("Replace the current match and go to the next (Enter in the field)").on_disabled_hover_text(why);
                if one.clicked() {
                    out.replace = Some(Replace::One);
                }
                let all = ui.add_enabled(mode.can_replace, egui::Button::new("Replace all")).on_hover_text("Replace every match, in one undo step (Ctrl+Enter in the field)").on_disabled_hover_text(why);
                if all.clicked() {
                    out.replace = Some(Replace::All);
                }
            });
        }
    });
    out
}

/// The rectangles of chars `a` to `b` of the galley: one per row the match covers.
pub(crate) fn match_rects(galley: &Galley, pos: Pos2, a: usize, b: usize) -> Vec<Rect> {
    let (r1, r2) = (galley.pos_from_cursor(CCursor::new(a)).translate(pos.to_vec2()), galley.pos_from_cursor(CCursor::new(b)).translate(pos.to_vec2()));
    if (r1.min.y - r2.min.y).abs() < 0.5 {
        return vec![Rect::from_min_max(r1.min, Pos2::new(r2.min.x, r1.max.y))];
    }
    let (left, right) = (pos.x + galley.rect.min.x, pos.x + galley.rect.max.x);
    let mut rects = vec![Rect::from_min_max(r1.min, Pos2::new(right, r1.max.y))];
    if r2.min.y > r1.max.y {
        rects.push(Rect::from_min_max(Pos2::new(left, r1.max.y), Pos2::new(right, r2.min.y)));
    }
    rects.push(Rect::from_min_max(Pos2::new(left, r2.min.y), Pos2::new(r2.min.x, r2.max.y)));
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar_for(text: &str, needle: &str) -> FindBar {
        let mut bar = FindBar { open: true, text: needle.to_string(), ..FindBar::default() };
        bar.refresh(text, Options::default());
        bar
    }

    // spec: EDIT-136
    #[test]
    fn edit_136_the_status_says_three_of_twelve_no_matches_and_the_pattern_error() {
        let mut bar = bar_for(&"ab ".repeat(12), "ab");
        assert_eq!(bar.status_text(), "12");
        bar.current = Some(2);
        assert_eq!(bar.status_text(), "3 of 12");
        assert!(!bar.is_bad());
        let none = bar_for("abc", "zz");
        assert_eq!((none.status_text().as_str(), none.is_bad()), ("No matches", true));
        let mut bad = FindBar { open: true, text: "(".into(), ..FindBar::default() };
        bad.refresh("abc", Options { regex: true, ..Options::default() });
        assert!(bad.status_text().starts_with("Invalid pattern: "), "{}", bad.status_text());
        assert!(bad.is_error() && bad.matches().is_empty());
        let empty = bar_for("abc", "");
        assert_eq!(empty.status_text(), "");
        let cut = bar_for(&"a".repeat(find::MAX_MATCHES + 1), "a");
        assert_eq!(cut.status_text(), "10000+");
    }

    // spec: EDIT-135
    #[test]
    fn edit_135_next_and_previous_walk_the_matches_and_wrap() {
        let mut bar = bar_for("a . a . a", "a");
        bar.go = Some(Go::FromCursor);
        bar.resolve(1..1);
        assert_eq!(bar.current, Some(1), "the first match at or after the cursor");
        assert!(bar.reveal && !bar.select);
        // the cursor has not moved: on from the current match
        bar.go = Some(Go::Next);
        bar.resolve(1..1);
        assert_eq!(bar.current, Some(2));
        assert!(bar.select);
        bar.go = Some(Go::Next);
        bar.resolve(8..8);
        assert_eq!(bar.current, Some(0), "wraps after the last");
        bar.go = Some(Go::Prev);
        bar.resolve(0..0);
        assert_eq!(bar.current, Some(2), "wraps before the first");
        assert!(bar.select);
        // a cursor that is not on the current match: from the cursor
        bar.go = Some(Go::Next);
        bar.resolve(5..5);
        assert_eq!(bar.current, Some(2));
        bar.go = Some(Go::Prev);
        bar.resolve(5..5);
        assert_eq!(bar.current, Some(1));
    }

    #[test]
    fn a_search_runs_again_only_for_another_text_or_query() {
        let mut bar = bar_for("one two", "o");
        assert!(!bar.refresh("one two", Options::default()));
        assert!(bar.refresh("one two!", Options::default()));
        assert!(bar.refresh("one two!", Options { match_case: true, ..Options::default() }));
        assert!(bar.matches().is_empty() || bar.text_len() == Some(8));
    }
}
