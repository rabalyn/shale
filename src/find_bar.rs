//! The find bar of an open note (EDIT-135, EDIT-136, EDIT-137): its state, its search over the
//! text of the note (through [`crate::find`]) and the one line it draws. How the editor reacts to
//! it (the selection, the scrolling, the painted matches) is `editor/find_ui.rs`.

use std::ops::Range;

use eframe::egui::{self, Key, Modifiers, RichText, Ui};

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
    pub next: String,
    pub prev: String,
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
        let query = Query { needle: self.text.clone(), match_case: options.match_case, whole_word: options.whole_word, regex: options.regex, within: None };
        let key = (text.len(), crate::fold_ui::hash_of(text), query);
        if self.computed.as_ref().is_some_and(|c| c.key == key) {
            return false;
        }
        let found = find::find_all(text, &key.2);
        self.computed = Some(Computed { key, found });
        self.current = None;
        true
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
        if self.text.is_empty() {
            return String::new();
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
        !self.text.is_empty() && self.matches().is_empty()
    }

    pub fn is_error(&self) -> bool {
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
}

pub fn field_id(editor: egui::Id) -> egui::Id {
    editor.with("find-field")
}

/// Draw the bar (one line, wrapping on a narrow pane). `keys_on` is false under a modal dialog: the field's Enter and Esc then do nothing (EDIT-140).
pub fn show(ui: &mut Ui, bar: &mut FindBar, editor: egui::Id, options: &mut Options, keys: &Keys, keys_on: bool) -> Outcome {
    let mut out = Outcome::default();
    let p = theme::palette();
    let id = field_id(editor);
    let has_focus = ui.ctx().memory(|m| m.has_focus(id));
    if has_focus && keys_on {
        // Shift+Enter first: a plain Enter pattern matches it too
        let (shift_enter, enter, esc) = ui.input_mut(|i| (i.consume_key(Modifiers::SHIFT, Key::Enter), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        if enter {
            out.go = Some(Go::Next);
        } else if shift_enter {
            out.go = Some(Go::Prev);
        }
        out.close |= esc;
    }
    egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let status = bar.status_text();
            let bad = bar.is_bad();
            // Esc stays with the field, so that the bar can close and give the keyboard back itself
            let mut field = egui::TextEdit::singleline(&mut bar.text).id(id).hint_text("Find").desired_width(220.0).event_filter(egui::EventFilter { escape: true, ..Default::default() });
            if bad {
                field = field.text_color(p.link_missing);
            }
            let mut res = field.show(ui);
            if bad {
                ui.painter().rect_stroke(res.response.rect.expand(1.0), 3.0, egui::Stroke::new(1.0, p.link_missing), egui::StrokeKind::Outside);
            }
            if bar.focus_field {
                bar.focus_field = false;
                ui.memory_mut(|m| m.request_focus(id));
                let n = bar.text.chars().count();
                res.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                res.state.store(ui.ctx(), id);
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
    });
    out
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
