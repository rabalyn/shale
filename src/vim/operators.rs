//! The operators `d`, `c` and `y` (EDIT-301): on a motion (`dw`, `c$`, `y2j`), doubled for lines (`dd`, `cc`, `yy`), `D` `C` `Y`, and
//! on a text object (`ci"`, `daw`, EDIT-302). An operator is one step of the undo history (EDIT-021); what it takes goes to the
//! system clipboard (EDIT-014).

use super::motions::{char_range_text, clamp_normal, first_non_blank, line_end, line_start, replace_chars, Kind};
use super::{objects, Effects, Mode, Step, Vim};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Op {
    Delete,
    Change,
    Yank,
}

/// What an operator works on.
enum Span {
    /// the chars from, up to but not including
    Chars(usize, usize),
    /// whole lines: the start of the first and the end (before the line break) of the last
    Lines(usize, usize),
}

impl Vim {
    /// `d`, `c`, `y`: starts an operator; the same key again (`dd`) works on whole lines, `count` of them.
    pub(super) fn operator_key(&mut self, ch: char, text: &mut String, c: &[char], fx: &mut Effects) -> Step {
        let op = match ch {
            'd' => Op::Delete,
            'c' => Op::Change,
            _ => Op::Yank,
        };
        match self.pend.op {
            None => {
                self.pend.op = Some(op);
                Step::Pending
            }
            Some(cur) if cur == op => {
                let pos = self.cursor.min(c.len());
                let (s, mut e) = (line_start(c, pos), line_end(c, pos));
                for _ in 1..self.pend.total().unwrap_or(1) {
                    if e >= c.len() {
                        break;
                    }
                    e = line_end(c, e + 1);
                }
                self.apply(op, Span::Lines(s, e), text, fx)
            }
            Some(_) => Step::Restart,
        }
    }

    /// `D` is `d$`, `C` is `c$`, `Y` is `yy`.
    pub(super) fn line_operator_key(&mut self, ch: char, text: &mut String, c: &[char], fx: &mut Effects) -> Step {
        match ch {
            'D' | 'C' => {
                self.pend.op = Some(if ch == 'D' { Op::Delete } else { Op::Change });
                self.motion_key('$', text, c, fx)
            }
            _ => {
                self.pend.op = Some(Op::Yank);
                self.operator_key('y', text, c, fx)
            }
        }
    }

    /// The operator `op` on what a motion from `pos` to `to` covers.
    pub(super) fn apply_motion(&mut self, op: Op, pos: usize, (to, kind): (usize, Kind), text: &mut String, fx: &mut Effects) -> Step {
        let c: Vec<char> = text.chars().collect();
        let (lo, hi) = (pos.min(to), pos.max(to));
        let span = match kind {
            Kind::Linewise => Span::Lines(line_start(&c, lo), line_end(&c, hi)),
            Kind::Exclusive => Span::Chars(lo, hi),
            Kind::Inclusive => Span::Chars(lo, (hi + 1).min(c.len())),
        };
        self.apply(op, span, text, fx)
    }

    /// The second key after `i` or `a`: a text object (EDIT-302). With an operator it takes the object, in visual mode it selects it.
    /// No such object: nothing changes.
    pub(super) fn object_key(&mut self, inner: bool, ch: char, text: &mut String, c: &[char], fx: &mut Effects) -> Step {
        self.pend.obj = None;
        let pos = self.cursor.min(c.len());
        let Some((a, b)) = objects::object(c, pos, inner, ch) else { return Step::Cancel };
        if let Some(op) = self.pend.op {
            return self.apply(op, Span::Chars(a, b), text, fx);
        }
        if b <= a {
            return Step::Cancel;
        }
        self.anchor = a;
        self.cursor = b - 1;
        self.mode = Mode::Visual;
        Step::Done
    }

    fn apply(&mut self, op: Op, span: Span, text: &mut String, fx: &mut Effects) -> Step {
        let c: Vec<char> = text.chars().collect();
        match span {
            Span::Chars(a, b) => self.apply_chars(op, (a.min(c.len()), b.min(c.len())), text, &c, fx),
            Span::Lines(s, e) => self.apply_lines(op, (s, e), text, &c, fx),
        }
        Step::Done
    }

    fn apply_chars(&mut self, op: Op, (a, b): (usize, usize), text: &mut String, c: &[char], fx: &mut Effects) {
        if b > a {
            fx.copy = Some(char_range_text(text, a, b));
            if op != Op::Yank {
                replace_chars(text, a, b, "");
                fx.changed = true;
            }
        }
        let c2: Vec<char> = text.chars().collect();
        match op {
            Op::Yank => self.cursor = clamp_normal(c, a),
            Op::Delete => self.cursor = clamp_normal(&c2, a),
            Op::Change => {
                self.mode = Mode::Insert;
                self.cursor = a;
            }
        }
    }

    /// Whole lines go to the clipboard with a line break at the end (so `p` puts them below, EDIT-014). `dd` takes the line break
    /// with the line (the last line takes the one before it; the only line is emptied); `cc` leaves one empty line.
    fn apply_lines(&mut self, op: Op, (s, e): (usize, usize), text: &mut String, c: &[char], fx: &mut Effects) {
        fx.copy = Some(format!("{}\n", char_range_text(text, s, e)));
        match op {
            Op::Yank => {
                let pos = self.cursor.min(c.len());
                if s < line_start(c, pos) {
                    // `yk` goes up to the first line, in the same column
                    self.cursor = clamp_normal(c, s + (pos - line_start(c, pos)));
                }
            }
            Op::Delete => {
                let (da, db) = if e < c.len() { (s, e + 1) } else { (s.saturating_sub(1), e) };
                replace_chars(text, da, db, "");
                let c2: Vec<char> = text.chars().collect();
                self.cursor = clamp_normal(&c2, first_non_blank(&c2, da.min(c2.len())));
                fx.changed = true;
            }
            Op::Change => {
                replace_chars(text, s, e, "");
                self.mode = Mode::Insert;
                self.cursor = s;
                fx.changed = true;
            }
        }
    }
}
