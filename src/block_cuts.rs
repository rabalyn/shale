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
//! **Reading forward, asking ahead.** [`CutScan`] reads a text line by line and decides at each line, from what it
//! has read and the line itself, whether a cut is made before it. A cut is made only where nothing is carried
//! over, so what follows a cut does not depend on what lies before it but for the [`State`]: that is what lets the
//! block table read a changed text again from the start of a block and stop where its cuts and state are the old
//! ones again. An opener (`$$`, `%%`, `<!--`, `<div align>`) carries things over only when it **is closed**: one
//! that is never closed is text, as it is to the parsers (`find_math`, `comments::find`, `align_blocks`), and the
//! cuts are exactly those of a scan of the whole text that finds the formulas, comments and wrappers first. So at
//! each opener the scan asks [`Lookahead`] whether a closer follows, with the parsers' own rules (what counts as
//! a closer is written once, in [`LineFacts`]); that is a read of the text ahead, which the block table
//! shortcuts with the facts it keeps for each old block ([`Below`]).

use crate::markdown::{self, comments, FenceMark};

/// The kinds of closer a [`Lookahead`] is asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// a line that closes a `$$` formula (any line, fenced or not)
    Dollar,
    /// a `%%` outside fenced code
    Pct,
    /// a `-->` outside fenced code
    Arrow,
}

/// The bit of a [`Kind`] (and of the wrapper) in a block's list of openers that found no closer.
pub const DOLLAR: u8 = 1;
pub const PCT: u8 = 2;
pub const ARROW: u8 = 4;
pub const DIV: u8 = 8;

/// What one line is for the openers and closers of the scan, found by one function so the scan, the look ahead and the facts a
/// block keeps cannot disagree: whether it closes a `$$` formula, holds a `%%` or a `-->` outside fenced code, and what it is to a
/// wrapper outside fenced code (0 nothing, 1 an opening line, 2 a closing line).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineFacts {
    pub dollar: bool,
    pub pct: bool,
    pub arrow: bool,
    pub div: u8,
    /// the line is a code fence mark (it opens or closes one)
    #[cfg(test)]
    pub fence: bool,
}

impl LineFacts {
    fn of(plain: &str, fenced: bool) -> Self {
        let div = if !fenced && plain.contains('<') {
            if markdown::align_close_line(plain) {
                2
            } else {
                u8::from(markdown::align_open_line(plain).is_some())
            }
        } else {
            0
        };
        LineFacts {
            dollar: markdown::closes_display(plain).is_some(),
            pct: !fenced && plain.contains("%%"),
            arrow: !fenced && plain.contains("-->"),
            div,
            #[cfg(test)]
            fence: false,
        }
    }

    fn has(&self, kind: Kind) -> bool {
        match kind {
            Kind::Dollar => self.dollar,
            Kind::Pct => self.pct,
            Kind::Arrow => self.arrow,
        }
    }
}

/// The fence open after `plain`, given the one open before it.
fn advance(open: Option<FenceMark>, plain: &str, opens: Option<FenceMark>) -> Option<FenceMark> {
    match open {
        Some(mark) if mark.closes(plain) => None,
        Some(mark) => Some(mark),
        None => opens,
    }
}

/// What the old blocks below a place say of the closers there (EDIT-232): the block table implements it.
#[cfg(test)]
pub trait Below {
    /// When `offset` is where an unchanged old block starts: whether a closer of each kind is on a line from there to the end, and
    /// what the first wrapper line from there is. The caller has checked that no fence is open at `offset`.
    fn counts_at(&mut self, offset: usize) -> Option<TailCounts>;
}

/// See [`Below`].
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TailCounts {
    pub dollar: bool,
    pub pct: bool,
    pub arrow: bool,
    /// the first wrapper line (outside fenced code): 0 none, 1 opening, 2 closing
    pub div_first: u8,
}

/// What was learned of a kind: a place after which a closer is known to follow (`found`), and one from which none is (`none_from`).
#[derive(Clone, Copy, Default)]
struct Cache {
    found: Option<usize>,
    none_from: Option<usize>,
}

/// Answers whether the text holds a closer from a place on, by reading it (and, for the block table, by the facts of old blocks).
pub struct Lookahead<'a> {
    text: &'a str,
    #[cfg(test)]
    below: Option<&'a mut dyn Below>,
    caches: [Cache; 3],
}

impl<'a> Lookahead<'a> {
    pub fn new(text: &'a str) -> Self {
        Lookahead {
            text,
            #[cfg(test)]
            below: None,
            caches: [Cache::default(); 3],
        }
    }

    /// Reading `text` with old blocks below the changed lines that say what they hold.
    #[cfg(test)]
    pub fn with_below(text: &'a str, below: &'a mut dyn Below) -> Self {
        Lookahead { below: Some(below), ..Lookahead::new(text) }
    }

    /// The start of the line `skip` lines after the one that starts at `from`; `None` when the text has no such line.
    fn nth_line(&self, from: usize, skip: usize) -> Option<usize> {
        let mut at = from;
        for _ in 0..skip {
            at += self.text.get(at..)?.find('\n')? + 1;
        }
        (at <= self.text.len()).then_some(at)
    }

    /// What the old blocks below say at `offset`, when no fence is open there (a `$$` closer does not care for fences).
    #[cfg(test)]
    fn tail(&mut self, offset: usize, fence: Option<FenceMark>, kind: Option<Kind>) -> Option<TailCounts> {
        if fence.is_some() && kind != Some(Kind::Dollar) {
            return None;
        }
        self.below.as_mut().and_then(|b| b.counts_at(offset))
    }

    /// Whether a line that starts from the `skip`-th line after the one at `from` on closes something of `kind`; `in_code` is the fence
    /// open at `from`.
    pub fn exists(&mut self, kind: Kind, from: usize, skip: usize, in_code: Option<FenceMark>) -> bool {
        let Some(first) = self.nth_line(from, skip) else { return false };
        let cache = self.caches[kind as usize];
        if cache.found.is_some_and(|f| f >= first) {
            return true;
        }
        if cache.none_from.is_some_and(|n| first >= n) {
            return false;
        }
        let (mut fence, mut at) = (in_code, first);
        let text = self.text;
        for line in text[first..].split('\n') {
            #[cfg(test)]
            if let Some(t) = self.tail(at, fence, Some(kind)) {
                let yes = match kind {
                    Kind::Dollar => t.dollar,
                    Kind::Pct => t.pct,
                    Kind::Arrow => t.arrow,
                };
                let cache = &mut self.caches[kind as usize];
                if yes {
                    cache.found = Some(at);
                } else {
                    cache.none_from = Some(first);
                }
                return yes;
            }
            let plain = line.strip_suffix('\r').unwrap_or(line);
            let opens = FenceMark::open(plain);
            if LineFacts::of(plain, fence.is_some() || opens.is_some()).has(kind) {
                self.caches[kind as usize].found = Some(at);
                return true;
            }
            fence = advance(fence, plain, opens);
            at += line.len() + 1;
        }
        self.caches[kind as usize].none_from = Some(first);
        false
    }

    /// Whether the first wrapper line (opening or closing, outside fenced code) from the line at `from` on is a closing one.
    pub fn div_closes(&mut self, from: usize, in_code: Option<FenceMark>) -> bool {
        if from > self.text.len() {
            return false;
        }
        let mut fence = in_code;
        #[cfg(test)]
        let mut at = from;
        let text = self.text;
        for line in text[from..].split('\n') {
            #[cfg(test)]
            if let Some(t) = self.tail(at, fence, None) {
                return t.div_first == 2;
            }
            let plain = line.strip_suffix('\r').unwrap_or(line);
            let opens = FenceMark::open(plain);
            match LineFacts::of(plain, fence.is_some() || opens.is_some()).div {
                0 => {}
                d => return d == 2,
            }
            fence = advance(fence, plain, opens);
            #[cfg(test)]
            {
                at += line.len() + 1;
            }
        }
        false
    }
}

/// What a cut needs of the text before it besides where the last cut was: what a block starts with. `comments_off`: no comment is
/// read below (the front matter of an Excalidraw drawing, `excalidraw-plugin`, or a comment that is never closed: the scan of the
/// comments does not go on past it). `fm_fence`: the fence the formula scan has open, which differs from the cut's own after a
/// fence mark inside a formula (that scan does not see the lines of a formula).
// (compiled for the tests only until the block table has a user in the editor, EDIT-237; the dead-code lint would flag it)
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub comments_off: bool,
    pub fm_fence: Option<FenceMark>,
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
    /// the lines read since a `$$` line that opens a formula that is closed (the first line after it cannot close it)
    formula: Option<u8>,
    /// the fence the scan of the formulas has open
    fm_fence: Option<FenceMark>,
    /// what closes the comment that is open
    comment: Option<&'static str>,
    /// a wrapper that is closed is open
    wrapper: bool,
    comments_off: bool,
    /// the openers since the last cut that had no closer, and those of the block that a cut ended
    #[cfg(test)]
    dangling: u8,
    #[cfg(test)]
    ended_dangling: u8,
    #[cfg(test)]
    facts: LineFacts,
}

impl CutScan {
    /// The scan of a text of `end` bytes, at its start; blocks are at least `min` bytes.
    pub fn new(min: usize, end: usize) -> Self {
        CutScan {
            min,
            end,
            last: 0,
            after_blank: false,
            in_front: false,
            in_code: None,
            dead: false,
            formula: None,
            fm_fence: None,
            comment: None,
            wrapper: false,
            comments_off: false,
            #[cfg(test)]
            dangling: 0,
            #[cfg(test)]
            ended_dangling: 0,
            #[cfg(test)]
            facts: LineFacts::default(),
        }
    }

    /// The scan of a text of `end` bytes, at the start of the block that begins at byte `at` (a cut, where nothing is carried over)
    /// with `state`: no cut is made before the first line.
    #[cfg(test)]
    pub fn resume(min: usize, end: usize, at: usize, state: State) -> Self {
        CutScan { last: at, comments_off: state.comments_off, fm_fence: state.fm_fence, ..CutScan::new(min, end) }
    }

    /// What a block that starts at the line fed next starts with.
    #[cfg(test)]
    pub fn state(&self) -> State {
        State { comments_off: self.comments_off, fm_fence: self.fm_fence }
    }

    /// What the line read last is to the closers (the block table keeps the sums of them for each block).
    #[cfg(test)]
    pub fn facts(&self) -> LineFacts {
        self.facts
    }

    /// The openers that found no closer in the block the last cut ended ([`DOLLAR`] and the others).
    #[cfg(test)]
    pub fn ended_dangling(&self) -> u8 {
        self.ended_dangling
    }

    /// The openers that found no closer since the last cut.
    #[cfg(test)]
    pub fn dangling(&self) -> u8 {
        self.dangling
    }

    /// Read the line that starts at byte `offset` (without its `\n`); whether a cut is made before it. `linked`: the line starts inside
    /// a link, which the caller found (a cut may not fall into one). `ahead` answers whether an opener is closed.
    pub fn step(&mut self, offset: usize, line: &str, linked: bool, ahead: &mut Lookahead) -> bool {
        let plain = line.strip_suffix('\r').unwrap_or(line);
        let trimmed = plain.trim();
        let free = !self.dead && !self.in_front && self.in_code.is_none() && self.formula.is_none() && self.comment.is_none() && !self.wrapper;
        let cut = free && offset > 0 && self.after_blank && offset < self.end && offset - self.last >= self.min && trimmed != "---" && !linked;
        if cut {
            self.last = offset;
            #[cfg(test)]
            {
                self.ended_dangling = std::mem::take(&mut self.dangling);
            }
        }
        let opens = FenceMark::open(plain);
        let fence = self.in_code.map_or(opens.is_some(), |mark| mark.closes(plain));
        // a fenced line (the fences themselves included) holds no comment or wrapper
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
        #[cfg(test)]
        {
            self.facts = if front_line { LineFacts::default() } else { LineFacts { fence, ..LineFacts::of(plain, fenced) } };
        }
        if front_line {
            self.comments_off |= plain.trim_start().starts_with("excalidraw-plugin");
        } else {
            self.constructs(offset + line.len() + 1, plain, trimmed, fenced, ahead);
        }
        self.after_blank = trimmed.is_empty();
        cut
    }

    /// An opener found no closer.
    fn dangle(&mut self, bit: u8) {
        #[cfg(test)]
        {
            self.dangling |= bit;
        }
        let _ = bit;
    }

    /// The formula, the comment and the wrapper that this line opens or closes; `next` is where the next line starts.
    fn constructs(&mut self, next: usize, plain: &str, trimmed: &str, fenced: bool, ahead: &mut Lookahead) {
        self.formula(next, plain, trimmed, ahead);
        if fenced {
            return;
        }
        if !self.comments_off && (self.comment.is_some() || plain.contains("%%") || plain.contains("<!--")) {
            self.comment(next, plain, ahead);
        }
        if plain.contains('<') {
            if self.wrapper {
                self.wrapper = !markdown::align_close_line(plain);
            } else if markdown::align_open_line(plain).is_some() {
                // an opening line is a wrapper when the first wrapper line below it is a closing one, else it is text
                self.wrapper = ahead.div_closes(next, self.in_code);
                self.dangle(if self.wrapper { 0 } else { DIV });
            }
        }
    }

    /// `find_math`: a `$$` line opens a formula that a `$$` line from the second line after it closes; lines inside it do not count for
    /// the fences that scan keeps.
    fn formula(&mut self, next: usize, plain: &str, trimmed: &str, ahead: &mut Lookahead) {
        if let Some(n) = self.formula {
            self.formula = if n >= 1 && markdown::closes_display(plain).is_some() { None } else { Some(n.saturating_add(1)) };
            return;
        }
        let opens = FenceMark::open(plain);
        match self.fm_fence {
            Some(mark) => {
                if mark.closes(plain) {
                    self.fm_fence = None;
                }
            }
            None if opens.is_some() => self.fm_fence = opens,
            None if trimmed == "$$" => {
                if ahead.exists(Kind::Dollar, next, 1, self.in_code) {
                    self.formula = Some(0);
                } else {
                    self.dangle(DOLLAR);
                }
            }
            None => {}
        }
    }

    /// `comments::find`: a comment is open from its opener to the first closer; an opener with none is text, and the scan of the comments
    /// does not go on past it.
    fn comment(&mut self, next: usize, plain: &str, ahead: &mut Lookahead) {
        let was = self.comment;
        let mut closed = false;
        let end = comments::scan_line(plain, was, |mark| closed |= matches!(mark, comments::Mark::Close(_)));
        let Some(closer) = end else {
            self.comment = None;
            return;
        };
        if was.is_some() && !closed {
            return;
        }
        let kind = if closer == "%%" { Kind::Pct } else { Kind::Arrow };
        if ahead.exists(kind, next, 0, self.in_code) {
            self.comment = Some(closer);
        } else {
            self.comment = None;
            self.comments_off = true;
            self.dangle(if kind == Kind::Pct { PCT } else { ARROW });
        }
    }
}
