//! The formula builder (ADR-0042 §1, EDIT-147, EDIT-150): the dialog that writes or changes a
//! formula of a note. This is its entry point: where the formula is ([`Target`]: the note at the
//! cursor, or the table cell being edited, EDIT-030), the dialog ([`FormulaBuilder`]) with the TeX of
//! the formula under the cursor in its field, and the change **Insert** makes ([`Edit`]). The
//! preview, the palettes of structures and the SVG (#716) grow from here: they add to the dialog
//! and leave [`Target`] and [`Edit`] as they are.

use crate::markdown::find_math;
use eframe::egui::{self, Context, Key, Modifiers};
use std::ops::Range;
use std::path::PathBuf;

/// Where the formula is written: the text it was opened on, with the places in that text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// the text of the note
    Note,
    /// a cell of the table `table` (by its number in the note) while it is edited in the grid
    Cell { table: usize, row: usize, col: usize },
}

/// What the dialog was opened on, and where in it the formula is.
#[derive(Clone, Debug)]
pub struct Place {
    pub target: Target,
    /// the text the places are bytes of: the note, or the cell's markdown
    pub text: String,
    /// the TeX of the formula the cursor was in (its delimiters stay as they are), or where `$…$` is put
    pub at: At,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    /// the cursor was in a formula: its TeX is replaced
    Formula { tex: Range<usize> },
    /// no formula: `$…$` is written at this byte
    Cursor(usize),
}

impl Place {
    /// The place for the cursor or selection `sel` (bytes of `text`): the formula it is in, else the selection's end.
    pub fn at(target: Target, text: &str, sel: Range<usize>) -> Place {
        let (a, b) = (sel.start.min(text.len()), sel.end.min(text.len()));
        let found = find_math(text).into_iter().find(|m| m.range.start <= a && b <= m.range.end);
        Place { target, text: text.to_string(), at: found.map_or(At::Cursor(b), |m| At::Formula { tex: m.tex }) }
    }

    /// The TeX the field starts with: the formula's, or nothing.
    pub fn tex(&self) -> String {
        match &self.at {
            At::Formula { tex } => self.text.get(tex.clone()).unwrap_or_default().trim().to_string(),
            At::Cursor(_) => String::new(),
        }
    }
}

/// The change Insert makes: bytes of the text of the target become something else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub target: Target,
    pub range: Range<usize>,
    pub with: String,
    /// the text with the change made: for a cell, the cell's new markdown
    pub result: String,
}

/// The change that writes `tex` at `place`: the formula the dialog opened on has its TeX replaced (its delimiters, the
/// spaces inside them and its kind stay), else `$tex$` goes at the cursor (a line break inside becomes a space).
pub fn edit(place: &Place, tex: &str) -> Edit {
    let tex = tex.trim();
    let (range, with) = match &place.at {
        At::Formula { tex: r } => {
            let old = &place.text[r.clone()];
            let lead = &old[..old.len() - old.trim_start().len()];
            let trail = &old[old.trim_end().len()..];
            (r.clone(), format!("{lead}{tex}{trail}"))
        }
        At::Cursor(at) => (*at..*at, format!("${}$", tex.split_whitespace().collect::<Vec<_>>().join(" "))),
    };
    let mut result = String::with_capacity(place.text.len() + with.len());
    result.push_str(&place.text[..range.start]);
    result.push_str(&with);
    result.push_str(&place.text[range.end..]);
    Edit { target: place.target.clone(), range, with, result }
}

/// What is wrong with the TeX in the field, or `None`: a `$` that is not escaped would end the formula.
pub fn problem(tex: &str) -> Option<&'static str> {
    let mut prev = ' ';
    for c in tex.chars() {
        if c == '$' && prev != '\\' {
            return Some("A $ ends a formula: write \\$ for a dollar sign.");
        }
        prev = c;
    }
    None
}

/// The dialog "Formula builder": a field with the TeX, Insert and Cancel.
#[derive(Clone, Debug)]
pub struct FormulaBuilder {
    /// the note it writes to
    pub rel: PathBuf,
    pub place: Place,
    /// the TeX in the field
    pub tex: String,
}

/// What the dialog says after a frame.
pub enum Outcome {
    Keep,
    Close,
    Insert(Edit),
}

impl FormulaBuilder {
    pub fn new(rel: PathBuf, place: Place) -> FormulaBuilder {
        let tex = place.tex();
        FormulaBuilder { rel, place, tex }
    }

    pub fn show(&mut self, ctx: &Context) -> Outcome {
        let mut out = Outcome::Keep;
        let resp = crate::dialog::Dialog::new("formula-builder", "Formula builder").width(520.0).show(ctx, |ui| {
            ui.label("TeX");
            let field = ui.add(egui::TextEdit::multiline(&mut self.tex).hint_text("E = mc^2").code_editor().desired_rows(3).desired_width(f32::INFINITY));
            field.request_focus();
            let problem = problem(&self.tex);
            match problem {
                Some(p) => crate::theme::problem(ui, p),
                None => crate::theme::hint(ui, "Written between $…$ in the note. Ctrl+Enter inserts."),
            };
            let ready = !self.tex.trim().is_empty() && problem.is_none();
            let key = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
            ui.horizontal(|ui| {
                if (ui.add_enabled(ready, egui::Button::new("Insert")).clicked() || key) && ready {
                    out = Outcome::Insert(edit(&self.place, &self.tex));
                }
                if ui.button("Cancel").clicked() {
                    out = Outcome::Close;
                }
            });
        });
        if resp.should_close() && matches!(out, Outcome::Keep) {
            out = Outcome::Close;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(text: &str, at: usize) -> Place {
        Place::at(Target::Note, text, at..at)
    }

    // spec: EDIT-150
    #[test]
    fn edit_150_the_field_starts_with_the_tex_of_the_formula_under_the_cursor() {
        let text = "Energy $E = mc^2$ and\n\n$$\n\\int_0^1 x\\,dx\n$$\n";
        assert_eq!(place(text, text.find("mc").unwrap()).tex(), "E = mc^2");
        assert_eq!(place(text, text.find("$E").unwrap()).tex(), "E = mc^2", "at its edge too");
        assert_eq!(place(text, text.find("int").unwrap()).tex(), "\\int_0^1 x\\,dx", "a display formula");
        assert_eq!(place(text, text.find("and").unwrap()).tex(), "", "outside of a formula the field is empty");
        assert_eq!(place("", 0).at, At::Cursor(0));
    }

    // spec: EDIT-150
    #[test]
    fn edit_150_insert_replaces_the_tex_of_the_formula_or_writes_a_new_inline_formula_at_the_cursor() {
        let text = "Energy $E = mc^2$ here";
        let e = edit(&place(text, 10), "a^2 + b^2");
        assert_eq!(e.result, "Energy $a^2 + b^2$ here");
        let text = "$$\nx\n$$\n";
        assert_eq!(edit(&place(text, 4), "y").result, "$$\ny\n$$\n", "a display stays a display, with its lines");
        let text = "Energy  here";
        let e = edit(&place(text, 7), "E = mc^2\n + 1");
        assert_eq!(e.result, "Energy $E = mc^2 + 1$ here", "a new one is inline, on one line");
        assert_eq!((e.range, e.with.as_str()), (7..7, "$E = mc^2 + 1$"));
        assert_eq!(edit(&Place::at(Target::Cell { table: 0, row: 1, col: 0 }, "x $a$", 3..3), "b").target, Target::Cell { table: 0, row: 1, col: 0 });
        assert_eq!(edit(&Place::at(Target::Cell { table: 0, row: 1, col: 0 }, "x $a$", 3..3), "b").result, "x $b$");
        assert!(problem("a$b").is_some() && problem("a\\$b").is_none() && problem("a^2").is_none());
    }
}
