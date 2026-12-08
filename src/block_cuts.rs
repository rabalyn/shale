//! The one rule that cuts a note into blocks (EDIT-109, EDIT-230, ADR-0035).
//!
//! A cut is made at the start of a line after a blank line, at least `min` bytes after the cut before, and
//! nowhere that something is carried over: in the front matter (one with a code fence in it takes the whole
//! note: no cut at all), in a code fence, in a formula over several lines (`$$` … `$$`), in a comment over
//! several lines (`%%` or `<!--`, EDIT-156), in an alignment wrapper (`<div align=…>` … `</div>`, PDF-028),
//! before a line that is `---`, and (the caller says so) in a link. Two users read it: the format of the
//! editor ([`crate::editor::format`], blocks of at least 2 000 bytes) and the block table of the note
//! (`note_blocks`, the pieces the windowed editor lays out).
//!
//! **The rule only looks back.** [`CutScan`] reads a text line by line and decides at each line, from what it
//! has read before and the line itself, whether a cut is made before it. That is what lets the block table
//! read a changed text again from the start of a block and stop where its cuts are the old ones again (a
//! cut is made only where nothing is carried over, so what follows a cut does not depend on what lies before
//! it, but for the [`State`]). It costs one thing against a scan that looks ahead: a `$$`, a `%%`, a `<!--` or
//! a `<div align>` that is never closed is read as open, so the rest of the note is one block. Such an
//! opener is text to the reading view; here it only makes blocks longer, never wrong, and typing its closer
//! cuts the note again.

use crate::markdown::{self, comments, FenceMark};

/// What a cut needs of the text before it besides where the last cut was: what a block starts with. The
/// front matter of an Excalidraw drawing (`excalidraw-plugin`) turns the comments off for the whole note,
/// so a change of the front matter changes the cuts far below it.
// (compiled for the tests only until the block table has a user in the editor, EDIT-237; the dead-code lint would flag it)
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub comments_off: bool,
}

/// The state of the scan at the line it is fed next.
#[derive(Clone, Copy, Debug)]
pub struct CutScan {
    min: usize,
    end: usize,
    last: usize,
    after_blank: bool,
    in_front: bool,
    in_code: Option<FenceMark>,
    /// a code fence in the front matter: no cut at all
    dead: bool,
    /// the lines read since a `$$` line that opens a formula (the first line after it cannot close it)
    formula: Option<u8>,
    /// what closes the comment that is open
    comment: Option<&'static str>,
    /// an alignment wrapper is open
    wrapper: bool,
    comments_off: bool,
}

impl CutScan {
    /// The scan of a text of `end` bytes, at its start; blocks are at least `min` bytes.
    pub fn new(min: usize, end: usize) -> Self {
        CutScan { min, end, last: 0, after_blank: false, in_front: false, in_code: None, dead: false, formula: None, comment: None, wrapper: false, comments_off: false }
    }

    #[cfg(test)]
    /// The scan of a text of `end` bytes, at the start of the block that begins at byte `at` (a cut, where nothing is carried over)
    /// with `state`: no cut is made before the first line.
    pub fn resume(min: usize, end: usize, at: usize, state: State) -> Self {
        CutScan { last: at, comments_off: state.comments_off, ..CutScan::new(min, end) }
    }

    #[cfg(test)]
    /// What a block that starts at the line fed next starts with.
    pub fn state(&self) -> State {
        State { comments_off: self.comments_off }
    }

    /// Read the line that starts at byte `offset` (without its `\n`); whether a cut is made before it. `linked`: the line starts inside
    /// a link, which the caller found (a cut may not fall into one).
    pub fn step(&mut self, offset: usize, line: &str, linked: bool) -> bool {
        let plain = line.strip_suffix('\r').unwrap_or(line);
        let trimmed = plain.trim();
        let free = !self.dead && !self.in_front && self.in_code.is_none() && self.formula.is_none() && self.comment.is_none() && !self.wrapper;
        let cut = free && offset > 0 && self.after_blank && offset < self.end && offset - self.last >= self.min && trimmed != "---" && !linked;
        if cut {
            self.last = offset;
        }
        let opens = FenceMark::open(plain);
        let fence = self.in_code.map_or(opens.is_some(), |mark| mark.closes(plain));
        // a fenced line (the fences themselves included) holds no formula, comment or wrapper
        let fenced = self.in_code.is_some() || opens.is_some();
        let front_line = self.in_front || (offset == 0 && trimmed == "---");
        if offset == 0 && trimmed == "---" {
            self.in_front = true;
        } else if self.in_front {
            // the fences of the front matter are counted by one rule and skipped by another: no cuts at all
            self.dead |= fence;
            self.in_front = trimmed != "---";
        } else if fence {
            self.in_code = if self.in_code.is_some() { None } else { opens };
        }
        if front_line {
            self.comments_off |= plain.trim_start().starts_with("excalidraw-plugin");
        } else {
            self.constructs(plain, trimmed, fenced);
        }
        self.after_blank = trimmed.is_empty();
        cut
    }

    /// The formula, the comment and the wrapper that this line opens or closes.
    fn constructs(&mut self, plain: &str, trimmed: &str, fenced: bool) {
        self.formula = match self.formula {
            // a formula is closed by a `$$` line from the second line after its opening one on, fenced or not
            Some(n) if n >= 1 && markdown::closes_display(plain).is_some() => None,
            Some(n) => Some(n.saturating_add(1)),
            None => (!fenced && trimmed == "$$").then_some(0),
        };
        if fenced {
            return;
        }
        if !self.comments_off && (self.comment.is_some() || plain.contains("%%") || plain.contains("<!--")) {
            self.comment = comments::scan_line(plain, self.comment, |_| {});
        }
        if plain.contains('<') {
            // a second opening line while one is open changes nothing: the rule does not look ahead
            self.wrapper = if self.wrapper { !markdown::align_close_line(plain) } else { markdown::align_open_line(plain).is_some() };
        }
    }
}
