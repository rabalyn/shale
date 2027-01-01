//! The formula builder (ADR-0042 §1 and §2, EDIT-147 to EDIT-150): the dialog that writes or changes
//! a formula of a note.
//!
//! - this file: where the formula is ([`Target`]: the note at the cursor, or the table cell being
//!   edited, EDIT-030; [`Place`]: what the dialog was opened on, [`At`]), the dialog's state
//!   ([`FormulaBuilder`]) and the changes to the note's text that an insert makes ([`Edit`]);
//! - `dialog`: the window, with the TeX field, the live preview and the buttons;
//! - `palettes` and `structures`: the symbol tabs, the structure buttons and the placeholders;
//! - `uses`: "Used in", the embeds of a formula SVG that the peek goes through (EDIT-152);
//! - `open`: opening on a formula, an embed or a file, and what Insert writes (the SVG file).

mod dialog;
mod open;
pub mod palettes;
pub mod structures;
#[cfg(test)]
mod tests;
pub mod uses;

pub use open::insert;
pub use uses::Used;

use crate::markdown::find_math;
use crate::math::svg::FormulaSvg;
use palettes::Tab;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
    /// the text the places are bytes of: the note, or the cell's markdown (empty for a file alone)
    pub text: String,
    /// the cursor or selection the dialog was opened at (bytes of `text`)
    pub sel: Range<usize>,
    pub at: At,
    /// for a cell: the whole note when the dialog opened, by which the table is found again (EDIT-506); else empty
    pub note: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum At {
    /// the cursor was in a `$…$`, `$$…$$` or `math` fence: its TeX is replaced
    Formula {
        /// the TeX inside the delimiters
        tex: Range<usize>,
        /// the whole formula with its delimiters
        range: Range<usize>,
        display: bool,
    },
    /// the cursor was on the embed `![[…svg]]` of a formula SVG (EDIT-145)
    /// `bytes`: the file as it was read when the dialog opened, which `svg` was parsed from: Insert as SVG replaces the file only if it still holds them (#1433)
    Embed { range: Range<usize>, file: PathBuf, svg: Arc<FormulaSvg>, bytes: Arc<Vec<u8>> },
    /// no formula, but text was selected: it is the starting TeX and what an insert replaces
    Selection(Range<usize>),
    /// nothing: the formula is written at this byte
    Cursor(usize),
    /// a formula SVG alone, opened from a file and not from a note (the search, a right click): it can only be rewritten
    File { file: PathBuf, svg: Arc<FormulaSvg>, bytes: Arc<Vec<u8>> },
}

impl Place {
    /// The place for the cursor or selection `sel` (bytes of `text`): the formula it is in, else the selection.
    pub fn at(target: Target, text: &str, sel: Range<usize>) -> Place {
        let (a, b) = (sel.start.min(text.len()), sel.end.min(text.len()));
        let found = find_math(text).into_iter().find(|m| m.range.start <= a && b <= m.range.end);
        let at = match found {
            Some(m) => At::Formula { tex: m.tex, range: m.range, display: m.display },
            None if a < b && text.is_char_boundary(a) && text.is_char_boundary(b) => At::Selection(a..b),
            None => At::Cursor(b),
        };
        Place { target, text: text.to_string(), sel: a..b, at, note: String::new() }
    }

    /// This place of a cell, with the note it is in (see [`Place::note`]).
    pub fn in_note(mut self, note: &str) -> Place {
        self.note = note.to_string();
        self
    }

    /// The place for a formula SVG that is opened without a note (EDIT-149): only its file can be rewritten.
    pub fn on_file(file: PathBuf, svg: Arc<FormulaSvg>, bytes: Arc<Vec<u8>>) -> Place {
        Place { target: Target::Note, text: String::new(), sel: 0..0, at: At::File { file, svg, bytes }, note: String::new() }
    }

    /// When the cursor is on the embed of a formula SVG (and not in a formula) this place is on that embed. `resolve`
    /// gives the file of an embed's target (a path in the vault), the formula it holds and the bytes that formula was parsed from, if it is a formula SVG.
    pub fn with_embed(mut self, resolve: impl Fn(&str) -> Option<(PathBuf, Arc<FormulaSvg>, Arc<Vec<u8>>)>) -> Place {
        if !matches!(self.at, At::Cursor(_) | At::Selection(_)) {
            return self;
        }
        let hit = crate::markdown::find_links(&self.text).into_iter().filter(|l| l.embed && crate::math::svg::is_svg_target(&l.target)).find(|l| l.range.start <= self.sel.start && self.sel.end <= l.range.end);
        if let Some((l, (file, svg, bytes))) = hit.and_then(|l| resolve(&l.target).map(|r| (l, r))) {
            self.at = At::Embed { range: l.range, file, svg, bytes };
        }
        self
    }

    /// The same place in `now`, the note as it is now (EDIT-506): none when it is not sure that it is there
    /// ([`crate::media::paste_in::place_sure`]), so the bytes an insert replaces are those the dialog was opened on. A file alone has no text.
    pub fn follow(&self, now: &str) -> Option<Place> {
        let Some(from) = self.whole() else { return Some(self.clone()) };
        let to = crate::media::paste_in::place_sure(&self.text, now, from.clone())?;
        let shift = |i: usize| (i + to.start).saturating_sub(from.start);
        let moved = |r: &Range<usize>| shift(r.start)..shift(r.end);
        let mut at = self.at.clone();
        match &mut at {
            At::Formula { tex, range, .. } => (*tex, *range) = (moved(tex), moved(range)),
            At::Embed { range, .. } => *range = moved(range),
            At::Selection(r) => *r = moved(r),
            At::Cursor(c) => *c = shift(*c),
            At::File { .. } => {}
        }
        Some(Place { target: self.target.clone(), text: now.to_string(), sel: moved(&self.sel), at, note: self.note.clone() })
    }

    /// The TeX the field starts with: the formula's, the embed's, the selection's, or nothing.
    pub fn tex(&self) -> String {
        match &self.at {
            At::Formula { tex, .. } => self.text.get(tex.clone()).unwrap_or_default().trim().to_string(),
            At::Embed { svg, .. } | At::File { svg, .. } => svg.tex.clone(),
            At::Selection(r) => self.text.get(r.clone()).unwrap_or_default().trim().to_string(),
            At::Cursor(_) => String::new(),
        }
    }

    /// Whether the toggle starts as display math: the formula was `$$…$$`, or the SVG was made so; else inline.
    pub fn display(&self) -> bool {
        match &self.at {
            At::Formula { display, .. } => *display,
            At::Embed { svg, .. } | At::File { svg, .. } => svg.display,
            At::Selection(_) | At::Cursor(_) => false,
        }
    }

    /// The formula SVG file (a path in the vault) that the dialog was opened on, if it was.
    pub fn svg_file(&self) -> Option<&Path> {
        self.svg().map(|(file, _)| file)
    }

    /// The formula SVG that the dialog was opened on: its file and what it holds.
    pub fn svg(&self) -> Option<(&Path, &FormulaSvg)> {
        match &self.at {
            At::Embed { file, svg, .. } | At::File { file, svg, .. } => Some((file, svg)),
            _ => None,
        }
    }

    /// The bytes of the formula SVG file as they were when the dialog opened (#1433).
    pub fn svg_bytes(&self) -> Option<&[u8]> {
        match &self.at {
            At::Embed { bytes, .. } | At::File { bytes, .. } => Some(bytes),
            _ => None,
        }
    }

    /// The bytes that a fresh formula or embed replaces: the formula with its delimiters, the embed, the selection, or the
    /// cursor's place. `None` for a file alone, which has no text.
    fn whole(&self) -> Option<Range<usize>> {
        match &self.at {
            At::Formula { range, .. } | At::Embed { range, .. } => Some(range.clone()),
            At::Selection(r) => Some(r.clone()),
            At::Cursor(c) => Some(*c..*c),
            At::File { .. } => None,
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

fn make(place: &Place, range: Range<usize>, with: String) -> Edit {
    let mut result = String::with_capacity(place.text.len() + with.len());
    result.push_str(&place.text[..range.start]);
    result.push_str(&with);
    result.push_str(&place.text[range.end..]);
    Edit { target: place.target.clone(), range, with, result }
}

/// `body` for the bytes `range` of `text`, on lines of its own when `own_lines`: a blank line is put before it when text
/// comes before it on its line, and after it when text follows (the blanks next to it are replaced by those lines). The
/// bytes to replace and what replaces them.
fn on_lines(text: &str, range: &Range<usize>, body: &str, own_lines: bool) -> (Range<usize>, String) {
    if !own_lines {
        return (range.clone(), body.to_string());
    }
    let line_start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[range.end..].find('\n').map_or(text.len(), |i| range.end + i);
    let blank = |c: char| c == ' ' || c == '\t';
    let (before, after) = (&text[line_start..range.start], &text[range.end..line_end]);
    let mut r = range.clone();
    let lead = if before.trim().is_empty() {
        ""
    } else {
        r.start -= before.len() - before.trim_end_matches(blank).len();
        "\n\n"
    };
    let trail = if after.trim().is_empty() {
        ""
    } else {
        r.end += after.len() - after.trim_start_matches(blank).len();
        "\n\n"
    };
    (r, format!("{lead}{body}{trail}"))
}

/// The change that writes `tex` as LaTeX at `place` (EDIT-149). A formula the dialog opened on keeps its delimiters, the
/// spaces inside them and its kind when `display` is as it was: only its TeX is replaced. Else the formula, embed or
/// selection it was opened on is replaced by `$tex$` (a line break inside becomes a space) or, for display math, `$$` lines
/// of their own around the TeX; a new one is written at the cursor. In a table cell display math is `$$tex$$` on one
/// line. `None` for a file alone.
pub fn edit(place: &Place, tex: &str, display: bool) -> Option<Edit> {
    let tex = tex.trim();
    if let At::Formula { tex: r, display: was, .. } = &place.at {
        if *was == display {
            let old = &place.text[r.clone()];
            let lead = &old[..old.len() - old.trim_start().len()];
            let trail = &old[old.trim_end().len()..];
            return Some(make(place, r.clone(), format!("{lead}{tex}{trail}")));
        }
    }
    let range = place.whole()?;
    let cell = matches!(place.target, Target::Cell { .. });
    let one = tex.split_whitespace().collect::<Vec<_>>().join(" ");
    let (body, own) = match (display, cell) {
        (false, _) => (format!("${one}$"), false),
        (true, true) => (format!("$${one}$$"), false),
        (true, false) => (format!("$$\n{}\n$$", crate::math::one_line(tex)), true),
    };
    let (range, with) = on_lines(&place.text, &range, &body, own);
    Some(make(place, range, with))
}

/// The change that writes the embed `![[file]]` of a formula SVG at `place` (EDIT-149): in the line for inline math, on a
/// line of its own for display math (in a table cell always in the line). `None` for a file alone.
pub fn embed_edit(place: &Place, file: &Path, display: bool) -> Option<Edit> {
    let range = place.whole()?;
    let own = display && !matches!(place.target, Target::Cell { .. });
    let (range, with) = on_lines(&place.text, &range, &format!("![[{}]]", crate::vault::rel_to_string(file)), own);
    Some(make(place, range, with))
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

/// How an insert writes the formula (EDIT-149).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// `$…$` or `$$…$$` in the text of the note
    Latex,
    /// a formula SVG file and its embed, or the file rewritten in place
    Svg,
}

/// What the dialog asks for when Insert is clicked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insert {
    pub how: How,
    pub tex: String,
    pub display: bool,
}

/// What the dialog says after a frame.
pub enum Outcome {
    Keep,
    Close,
    Insert(Insert),
    /// the line "N uses in M notes" was clicked: the peek opens on the first use (EDIT-152)
    ShowUses,
}

/// The dialog "Formula builder" (EDIT-147).
#[derive(Clone, Debug)]
pub struct FormulaBuilder {
    /// the note it writes to (the formula SVG's file when it was opened without a note)
    pub rel: PathBuf,
    pub place: Place,
    /// the TeX in the field
    pub tex: String,
    /// display math (`$$…$$`), else inline
    pub display: bool,
    /// the open tab of the palettes
    pub tab: Tab,
    /// why the last insert failed (the dialog stays open and nothing was changed)
    pub error: Option<String>,
    /// the selection (chars) the TeX field had when it last had the keyboard: egui drops a field's selection when it loses
    /// the focus, which a click on a tile does before the tile acts
    sel: Option<Range<usize>>,
    /// the field takes the keyboard in the next frame
    focus: bool,
    /// where the formula SVG the dialog is on is embedded (EDIT-152); none for a formula that is not a file
    pub used: Option<Used>,
    /// the line of "Used in" was clicked in this frame
    show_uses: bool,
}

impl FormulaBuilder {
    pub fn new(rel: PathBuf, place: Place) -> FormulaBuilder {
        let (tex, display) = (place.tex(), place.display());
        FormulaBuilder { rel, place, tex, display, tab: Tab::Relations, error: None, sel: None, focus: true, used: None, show_uses: false }
    }

    /// Whether the formula in the field is one Shale can render (EDIT-049, EDIT-148): then it can be written as an SVG.
    pub fn renderable(&self) -> bool {
        let tex = self.tex.trim();
        !tex.is_empty() && problem(tex).is_none() && crate::math::typeset(tex, crate::math::svg::SIZE, self.display).is_ok()
    }

    /// Whether Insert as LaTeX is allowed: there is a formula and it has no `$` that ends it (what Shale cannot render is
    /// allowed, with a warning); not for a formula SVG that was opened without a note.
    pub fn latex_allowed(&self) -> bool {
        !self.tex.trim().is_empty() && problem(&self.tex).is_none() && !matches!(self.place.at, At::File { .. })
    }

    /// The insert that Ctrl+Enter and the primary button do: SVG when the dialog was opened on one and it can be
    /// rendered, else LaTeX; the other one when this one is not allowed. `None` when neither is.
    pub fn default_insert(&self) -> Option<How> {
        let on_svg = self.place.svg_file().is_some();
        let order = if on_svg { [How::Svg, How::Latex] } else { [How::Latex, How::Svg] };
        order.into_iter().find(|h| self.allowed(*h))
    }

    pub fn allowed(&self, how: How) -> bool {
        match how {
            How::Latex => self.latex_allowed(),
            How::Svg => self.renderable(),
        }
    }

    pub fn request(&self, how: How) -> Insert {
        Insert { how, tex: self.tex.trim().to_string(), display: self.display }
    }
}
