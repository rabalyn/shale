//! Vim-lite editing for notes (setting "Vim-style editing"): normal, insert, visual and
//! line-wise visual mode.
//!
//! Everything here works on the note text and a cursor given as a **character** index, with no
//! UI, so it can be tested directly. The editor (`editor.rs`) feeds the keys of a frame in
//! (typed characters, Esc, Enter, Backspace, arrows), applies the cursor or selection to the text
//! box and carries out the effects (clipboard, paste request).
//!
//! The cursor in normal mode sits *on* a character, as in vim: never on a line break, except on
//! an empty line.
//!
//! The parts: `motions` (lines, words, the motions, counts), `operators` (`d` `c` `y` on a motion or an object), `objects` (text
//! objects) and `jumps` (the jump list).

use crate::find;
use crate::markdown;
use crate::undo::History;

mod jumps;
mod motions;
mod objects;
mod operators;
#[cfg(test)]
mod tests;

use jumps::Jumps;
use motions::{char_range_text, clamp_normal, first_non_blank, line_end, line_n, line_start, replace_chars};
use operators::Op;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
    VisualLine,
}

/// Where the cursor lands when Esc leaves insert mode (EDIT-043). Written in the settings file as
/// `stay` or `step_back`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum EscCursor {
    /// On the character right after the typing (at the end of a line: on its last character).
    #[default]
    Stay,
    /// One character back, as in vim.
    StepBack,
}

impl EscCursor {
    pub const ALL: [EscCursor; 2] = [EscCursor::Stay, EscCursor::StepBack];

    pub fn label(self) -> &'static str {
        match self {
            EscCursor::Stay => "Cursor stays where you stopped",
            EscCursor::StepBack => "Step back one character (like Vim)",
        }
    }
}

/// One key as vim-lite sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimKey {
    Char(char),
    Esc,
    Enter,
    Backspace,
    /// Ctrl+R
    Redo,
    /// Ctrl+O: back in the jump list (EDIT-303)
    JumpBack,
    /// Ctrl+I: forward in the jump list (EDIT-303)
    JumpForward,
    Left,
    Right,
    Up,
    Down,
    /// Home and End: `0` and `$` as keys of their own, so that Home is never a digit of a count
    Home,
    End,
    /// Ctrl+Home and Ctrl+End: the first and the last character of the note
    NoteStart,
    NoteEnd,
}

impl VimKey {
    /// The key in Vim's notation (`j`, `<Esc>`, `<C-o>`), for the showcmd and `last_command` (EDIT-304).
    fn notation(self) -> String {
        match self {
            VimKey::Char('<') => "<lt>".into(),
            VimKey::Char(' ') => "<Space>".into(),
            VimKey::Char(c) => c.to_string(),
            VimKey::Esc => "<Esc>".into(),
            VimKey::Enter => "<CR>".into(),
            VimKey::Backspace => "<BS>".into(),
            VimKey::Redo => "<C-r>".into(),
            VimKey::JumpBack => "<C-o>".into(),
            VimKey::JumpForward => "<C-i>".into(),
            VimKey::Left => "<Left>".into(),
            VimKey::Right => "<Right>".into(),
            VimKey::Up => "<Up>".into(),
            VimKey::Down => "<Down>".into(),
            VimKey::Home => "<Home>".into(),
            VimKey::End => "<End>".into(),
            VimKey::NoteStart => "<C-Home>".into(),
            VimKey::NoteEnd => "<C-End>".into(),
        }
    }
}

/// What the editor has to do after the keys of a frame.
#[derive(Default, Debug, PartialEq)]
pub struct Effects {
    /// the text was changed
    pub changed: bool,
    /// put this on the system clipboard
    pub copy: Option<String>,
    /// ask the window for the system clipboard (it arrives as a paste event; then call `paste`)
    pub request_paste: bool,
    /// the cursor moved: scroll it into view
    pub moved: bool,
    /// the cursor jumped to a line or a match (`:` + number, `/`, Ctrl+O), not a step: a callout that folds the target opens (EDIT-160)
    pub jumped: bool,
    /// `gt`: follow the link under the cursor, as a click on it would
    pub follow_link: bool,
    /// `za` `zc` `zo` `zM` `zR`: do this to the folds (EDIT-078)
    pub fold: Option<crate::fold::FoldCmd>,
}

/// A command in the making: what has been typed of it (EDIT-300, EDIT-301).
#[derive(Clone, Debug, Default)]
struct Pending {
    /// the keys typed so far, in Vim notation (the status bar shows them like vim's showcmd)
    keys: String,
    /// the number typed before the command or its operator
    count: Option<usize>,
    /// `d`, `c` or `y`, waiting for its motion or object
    op: Option<Op>,
    /// the number typed after the operator (`d3w`)
    op_count: Option<usize>,
    /// a `g` waiting for the second key
    g: bool,
    /// a `z` waiting for its fold command (EDIT-078)
    z: bool,
    /// an `i` (true) or `a` (false) waiting for the object's key (EDIT-302)
    obj: Option<bool>,
}

impl Pending {
    /// The count of the command: the numbers before and after the operator multiply (`2d3w` is 6 words).
    fn total(&self) -> Option<usize> {
        match (self.count, self.op_count) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(1).saturating_mul(b.unwrap_or(1)).min(motions::MAX_COUNT)),
        }
    }
}

/// What one key did to the command in the making.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// the command waits for more keys
    Pending,
    /// the command is done
    Done,
    /// nothing was done and the command is dropped (also the key)
    Cancel,
    /// the command is dropped and the key starts a new one
    Restart,
}

/// The motions an operator takes (`g` as `gg` comes after its own key).
const MOTIONS: &str = "hjklwWbBeE0^$G\u{1}\u{2}\u{3}";

/// What Home, Ctrl+Home and Ctrl+End are for the motions: characters that nobody types (Home is not `0`, which counts).
const HOME: char = '\u{1}';
const NOTE_START: char = '\u{2}';
const NOTE_END: char = '\u{3}';

#[derive(Clone, Debug)]
pub struct Vim {
    pub mode: Mode,
    /// the vim cursor (char index); in visual mode the moving end of the selection
    pub cursor: usize,
    /// where visual mode started (char index)
    anchor: usize,
    /// column that j / k keep (char offset in the line)
    want_col: Option<usize>,
    /// the command being typed
    pend: Pending,
    /// a command being typed: `:` or `/`, and its text
    cmdline: Option<(char, String)>,
    last_search: Option<String>,
    /// the command a key has just finished, in Vim notation (EDIT-304)
    last: Option<String>,
    /// how many commands have been finished (the key overlay sees a new one, KEY-084)
    finished: u64,
    /// the jump list (EDIT-303)
    jumps: Jumps,
    /// a short message for the status bar ("Pattern not found: …")
    pub message: Option<String>,
    /// `p` asked for the clipboard; the next paste event is the text to put in
    pub paste_pending: bool,
    /// how often `p` puts the text (`3p`)
    paste_count: usize,
}

impl Default for Vim {
    fn default() -> Self {
        Vim { mode: Mode::Normal, cursor: 0, anchor: 0, want_col: None, pend: Pending::default(), cmdline: None, last_search: None, last: None, finished: 0, jumps: Jumps::default(), message: None, paste_pending: false, paste_count: 1 }
    }
}

impl Vim {
    /// What the status bar shows: the command being typed, a message, or the mode with the keys typed of a command (`NORMAL  2d3`).
    pub fn status(&self) -> String {
        if let Some((k, t)) = &self.cmdline {
            return format!("{k}{t}");
        }
        if let Some(m) = &self.message {
            return m.clone();
        }
        let mode = match self.mode {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Visual => "VISUAL",
            Mode::VisualLine => "V-LINE",
        };
        if self.pend.keys.is_empty() {
            mode.to_string()
        } else {
            format!("{mode}  {}", self.pend.keys)
        }
    }

    /// The command that the last key finished, in Vim notation (`d2w`, `ci"`, `3j`, `<C-o>`, `:42<CR>`); `None` after the next key
    /// and while a command is pending (EDIT-304).
    pub fn last_command(&self) -> Option<&str> {
        self.last.as_deref()
    }

    /// The keys of the command being typed, in Vim notation (`2d3`, or `:42` on the command line), for the key overlay (KEY-084).
    pub fn pending_keys(&self) -> String {
        match &self.cmdline {
            Some((k, t)) => format!("{k}{t}"),
            None => self.pend.keys.clone(),
        }
    }

    /// How many commands have been finished since this vim began: a number that rises with each, so that the same command twice
    /// in a row is seen twice (KEY-084).
    pub fn finished_commands(&self) -> u64 {
        self.finished
    }

    fn finish(&mut self, notation: String) {
        self.last = Some(notation);
        self.finished += 1;
    }

    /// Forget the jump list (another note was opened: its places are of the old text).
    pub fn clear_jumps(&mut self) {
        self.jumps.clear();
    }

    /// A `:` or `/` command is being typed: every key belongs to it.
    pub fn typing_command(&self) -> bool {
        self.cmdline.is_some()
    }

    pub fn visual(&self) -> bool {
        matches!(self.mode, Mode::Visual | Mode::VisualLine)
    }

    /// A key has started a command that the next one finishes (`g`, `d`, `z`, a count, a paste): the next key belongs to it
    /// (QUERY-036).
    pub fn pending(&self) -> bool {
        !self.pend.keys.is_empty() || self.paste_pending
    }

    /// The selection as a char range (start, end exclusive) in visual mode.
    pub fn selection(&self, text: &str) -> (usize, usize) {
        let c: Vec<char> = text.chars().collect();
        let (lo, hi) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
        match self.mode {
            Mode::VisualLine => (line_start(&c, lo), line_end(&c, hi)),
            _ => (lo, (hi + 1).min(c.len())),
        }
    }

    /// Where visual mode started.
    pub fn anchor(&self) -> usize {
        self.anchor
    }

    /// A command typed so far (`d`, a count) is forgotten: the text changed under it, so its next key would act at another place (EDIT-508).
    pub fn drop_pending(&mut self) {
        self.pend = Pending::default();
    }

    /// Put the normal-mode cursor where the text box has it (e.g. after a click), on a character.
    /// The person put the cursor somewhere (a click, a jump): `j` and `k` keep the column of that place.
    pub fn move_to(&mut self, text: &str, cursor: usize) {
        self.set_cursor(text, cursor);
        self.want_col = None;
    }

    pub fn set_cursor(&mut self, text: &str, cursor: usize) {
        let c: Vec<char> = text.chars().collect();
        self.cursor = clamp_normal(&c, cursor);
    }

    /// The text before `shift`'s first character changed length without a step of the person's (a save put `created:` and `modified:` into the front
    /// matter, VAULT-045): every place vim remembers moves with the text, in insert mode too (EDIT-021): the cursor, where visual mode started and the
    /// jump list. `shift` maps a char of the old text to its place in `text`.
    pub fn follow(&mut self, text: &str, shift: &dyn Fn(usize) -> usize) {
        self.set_cursor(text, shift(self.cursor));
        self.anchor = shift(self.anchor);
        self.jumps.shift(shift);
    }

    /// Back to normal mode with the cursor on a character (e.g. the note got the keyboard). The search and the jump list stay.
    pub fn reset(&mut self, text: &str, cursor: usize) {
        let c: Vec<char> = text.chars().collect();
        *self = Vim { last_search: self.last_search.take(), finished: self.finished, jumps: std::mem::take(&mut self.jumps), ..Vim::default() };
        self.cursor = clamp_normal(&c, cursor);
    }

    /// Leave insert mode. With `EscCursor::StepBack` the cursor steps back one character, as in
    /// vim; with `EscCursor::Stay` it stays on the character right after the typing (EDIT-043).
    pub fn leave_insert(&mut self, text: &str, cursor: usize, esc: EscCursor) {
        let c: Vec<char> = text.chars().collect();
        let back = if esc == EscCursor::StepBack && cursor > line_start(&c, cursor) { cursor - 1 } else { cursor };
        self.mode = Mode::Normal;
        self.want_col = None;
        self.cursor = clamp_normal(&c, back);
    }

    /// Handle one key. `self.cursor` is the cursor before and after. `hist` is the history of the
    /// note: every command starts with a checkpoint, so what happened since the last one (an
    /// insert session, a change from outside) is one step (EDIT-021).
    pub fn key(&mut self, k: VimKey, text: &mut String, hist: &mut History, fx: &mut Effects) {
        self.last = None;
        if self.cmdline.is_some() {
            self.command_key(k, text, fx);
            return;
        }
        hist.checkpoint(text);
        self.message = None;
        let c: Vec<char> = text.chars().collect();
        let before = self.cursor.min(c.len());
        let ch = match k {
            VimKey::Char(ch) => ch,
            VimKey::Left | VimKey::Backspace => 'h',
            VimKey::Right => 'l',
            VimKey::Up => 'k',
            VimKey::Down | VimKey::Enter => 'j',
            VimKey::Home => HOME,
            VimKey::End => '$',
            VimKey::NoteStart => NOTE_START,
            VimKey::NoteEnd => NOTE_END,
            VimKey::Esc => {
                self.pend = Pending::default();
                if self.visual() {
                    self.mode = Mode::Normal;
                    self.cursor = clamp_normal(&c, before);
                }
                return;
            }
            VimKey::Redo => {
                self.pend = Pending::default();
                if !self.visual() {
                    self.step(hist.redo(text), "Already at newest change", text, fx);
                    self.finish(k.notation());
                }
                return;
            }
            VimKey::JumpBack | VimKey::JumpForward => {
                self.jump_key(k == VimKey::JumpBack, &c, fx);
                return;
            }
        };
        self.pend.keys.push_str(&k.notation());
        let mut step = self.dispatch(ch, text, &c, hist, fx);
        if step == Step::Restart {
            self.pend = Pending { keys: k.notation(), ..Pending::default() };
            step = self.dispatch(ch, text, &c, hist, fx);
        }
        match step {
            Step::Pending => {}
            Step::Done => {
                let keys = std::mem::take(&mut self.pend.keys);
                self.finish(keys);
                self.pend = Pending::default();
            }
            Step::Cancel | Step::Restart => self.pend = Pending::default(),
        }
        // after `$` (and End) `j` and `k` stay at the line ends
        let at_the_end = ch == '$' && self.want_col == Some(usize::MAX);
        if step != Step::Pending && !matches!(ch, 'j' | 'k') && !at_the_end {
            self.want_col = None;
        }
        fx.moved |= self.cursor != before;
    }

    /// One key of a command in the making: a count, the second key of `g` / `z`, an operator and its motion or object, or a command.
    fn dispatch(&mut self, ch: char, text: &mut String, c: &[char], hist: &mut History, fx: &mut Effects) -> Step {
        let p = self.pend.clone();
        if let Some(inner) = p.obj {
            return self.object_key(inner, ch, text, c, fx);
        }
        if p.z {
            return self.z_key(ch, fx);
        }
        if p.g {
            return self.g_key(ch, text, c, fx);
        }
        if let Some(step) = self.count_digit(ch) {
            return step;
        }
        let visual = self.visual();
        if p.op.is_some() && !MOTIONS.contains(ch) && !matches!(ch, 'd' | 'c' | 'y' | 'i' | 'a' | 'g') {
            // what no operator takes: the operator is dropped and the key works as usual (EDIT-020)
            return Step::Restart;
        }
        match ch {
            'd' | 'c' | 'y' if !visual => self.operator_key(ch, text, c, fx),
            'D' | 'C' | 'Y' if !visual => self.line_operator_key(ch, text, c, fx),
            'i' | 'a' if p.op.is_some() || visual => {
                self.pend.obj = Some(ch == 'i');
                Step::Pending
            }
            'g' => {
                self.pend.g = true;
                Step::Pending
            }
            'z' if !visual => {
                self.pend.z = true;
                Step::Pending
            }
            ':' | '/' => {
                self.cmdline = Some((ch, String::new()));
                Step::Cancel
            }
            'u' if !visual => {
                for _ in 0..p.total().unwrap_or(1).min(100) {
                    let landed = hist.undo(text);
                    let more = landed.is_some();
                    self.step(landed, "Already at oldest change", text, fx);
                    if !more {
                        break;
                    }
                }
                Step::Done
            }
            'n' | 'N' => self.search_key(ch == 'n', text, c),
            _ if MOTIONS.contains(ch) => self.motion_key(ch, text, c, fx),
            _ if visual => self.visual_key(ch, text, c, fx),
            _ => self.normal_key(ch, text, c, fx),
        }
    }

    /// A digit of a count (EDIT-300): `1` to `9` always, `0` after another digit; `0` alone is the motion to the line start.
    fn count_digit(&mut self, ch: char) -> Option<Step> {
        let d = ch.to_digit(10)? as usize;
        let slot = if self.pend.op.is_some() { &mut self.pend.op_count } else { &mut self.pend.count };
        if d == 0 && slot.is_none() {
            return None;
        }
        *slot = Some(slot.unwrap_or(0).saturating_mul(10).saturating_add(d).min(motions::MAX_COUNT));
        Some(Step::Pending)
    }

    /// The second key of `z` (EDIT-078): a fold command, or nothing (the key is dropped, as in vim).
    fn z_key(&mut self, ch: char, fx: &mut Effects) -> Step {
        use crate::fold::FoldCmd;
        self.pend.z = false;
        fx.fold = match ch {
            'a' => Some(FoldCmd::Toggle),
            'c' => Some(FoldCmd::Fold),
            'o' => Some(FoldCmd::Unfold),
            'M' => Some(FoldCmd::FoldAll),
            'R' => Some(FoldCmd::UnfoldAll),
            _ => return Step::Cancel,
        };
        Step::Done
    }

    /// The second key of `g`: `gg`, or `gt` (follow the link); another key works as usual.
    fn g_key(&mut self, ch: char, text: &mut String, c: &[char], fx: &mut Effects) -> Step {
        self.pend.g = false;
        match ch {
            'g' => self.motion_key('g', text, c, fx),
            't' if !self.visual() && self.pend.op.is_none() => {
                fx.follow_link = true;
                Step::Done
            }
            _ => Step::Restart,
        }
    }

    /// A motion (EDIT-011, EDIT-300): the cursor goes there, or an operator takes the text it covers (EDIT-301).
    fn motion_key(&mut self, ch: char, text: &mut String, c: &[char], fx: &mut Effects) -> Step {
        let pos = self.cursor.min(c.len());
        let n = self.pend.total();
        let col = self.want_col.unwrap_or(pos - line_start(c, pos));
        if let Some(op) = self.pend.op {
            let change = if op == Op::Change { motions::change_word(c, pos, ch, n) } else { None };
            let Some((to, kind)) = change.or_else(|| motions::motion(c, pos, ch, n, col, true)) else { return Step::Cancel };
            return self.apply_motion(op, pos, (to, kind), text, fx);
        }
        let Some((to, _)) = motions::motion(c, pos, ch, n, col, false) else { return Step::Cancel };
        if matches!(ch, 'j' | 'k') {
            self.want_col = Some(col);
        } else if ch == '$' {
            self.want_col = Some(usize::MAX);
        }
        let to = if self.visual() { to.min(c.len().saturating_sub(1)) } else { clamp_normal(c, to) };
        if matches!(ch, 'G' | 'g' | NOTE_START | NOTE_END) && to != pos {
            self.jumps.record(c, pos);
        }
        self.cursor = to;
        Step::Done
    }

    /// `n` / `N` (EDIT-134): the next or previous match is a jump (EDIT-303).
    fn search_key(&mut self, forward: bool, text: &str, c: &[char]) -> Step {
        let pos = self.cursor.min(c.len());
        let to = self.search_step(text, pos, forward);
        self.cursor = if self.visual() { to.min(c.len().saturating_sub(1)) } else { clamp_normal(c, to) };
        if self.cursor != pos {
            self.jumps.record(c, pos);
        }
        Step::Done
    }

    /// Ctrl+O and Ctrl+I in normal mode (EDIT-303): back and forward in the jump list.
    fn jump_key(&mut self, back: bool, c: &[char], fx: &mut Effects) {
        self.pend = Pending::default();
        if self.mode != Mode::Normal {
            return;
        }
        self.finish(if back { VimKey::JumpBack } else { VimKey::JumpForward }.notation());
        let pos = self.cursor.min(c.len());
        let to = if back { self.jumps.back(c, pos) } else { self.jumps.forward() };
        if let Some(to) = to {
            self.cursor = clamp_normal(c, to);
            self.want_col = None;
            fx.moved = true;
            fx.jumped = true;
        }
    }

    /// The result of an undo or redo: the cursor goes where the text changed, or the status bar
    /// says there was nothing to do.
    fn step(&mut self, landed: Option<usize>, nothing: &str, text: &str, fx: &mut Effects) {
        let Some(at) = landed else {
            self.message = Some(nothing.to_string());
            return;
        };
        let c: Vec<char> = text.chars().collect();
        self.cursor = clamp_normal(&c, at);
        self.want_col = None;
        fx.changed = true;
        fx.moved = true;
    }

    /// Keys that change the text or the mode in normal mode.
    fn normal_key(&mut self, ch: char, text: &mut String, c: &[char], fx: &mut Effects) -> Step {
        let pos = self.cursor.min(c.len());
        match ch {
            'i' => self.mode = Mode::Insert,
            'a' => {
                self.mode = Mode::Insert;
                self.cursor = (pos + 1).min(line_end(c, pos));
            }
            'I' => {
                self.mode = Mode::Insert;
                self.cursor = first_non_blank(c, pos);
            }
            'A' => {
                self.mode = Mode::Insert;
                self.cursor = line_end(c, pos);
            }
            'o' => {
                let e = line_end(c, pos);
                self.mode = Mode::Insert;
                fx.changed = true;
                // on a line of a carousel, an attendee list or a quote `o` is Enter at its end (EDIT-207, EDIT-474, EDIT-500)
                let at = crate::markdown::char_to_byte(text, e);
                if let Some((new, at)) = crate::carousel::continue_slide(text, at).or_else(|| crate::callout::attendees::enter(text, at)).or_else(|| crate::callout::quote_enter::enter(text, at)) {
                    *text = new;
                    self.cursor = crate::markdown::byte_to_char(text, at);
                    return Step::Done;
                }
                replace_chars(text, e, e, "\n");
                self.cursor = e + 1;
            }
            'O' => {
                let s = line_start(c, pos);
                self.mode = Mode::Insert;
                fx.changed = true;
                // above a quote line the new line has its marks (EDIT-500)
                if let Some((new, at)) = crate::callout::quote_enter::above(text, crate::markdown::char_to_byte(text, s)) {
                    *text = new;
                    self.cursor = crate::markdown::byte_to_char(text, at);
                    return Step::Done;
                }
                replace_chars(text, s, s, "\n");
                self.cursor = s;
            }
            'x' => {
                // `3x`: the characters under the cursor, as far as the line goes
                let to = (pos + self.pend.total().unwrap_or(1)).min(line_end(c, pos));
                if to > pos {
                    replace_chars(text, pos, to, "");
                    let c2: Vec<char> = text.chars().collect();
                    self.cursor = clamp_normal(&c2, pos);
                    fx.changed = true;
                }
            }
            'v' | 'V' => {
                self.mode = if ch == 'v' { Mode::Visual } else { Mode::VisualLine };
                self.anchor = pos;
            }
            'p' => {
                self.paste_pending = true;
                self.paste_count = self.pend.total().unwrap_or(1).min(1000);
                fx.request_paste = true;
            }
            _ => return Step::Cancel,
        }
        Step::Done
    }

    /// d / y / c / v / V in visual mode.
    fn visual_key(&mut self, ch: char, text: &mut String, c: &[char], fx: &mut Effects) -> Step {
        match ch {
            'v' | 'V' => {
                let want = if ch == 'v' { Mode::Visual } else { Mode::VisualLine };
                self.mode = if self.mode == want { Mode::Normal } else { want };
                if self.mode == Mode::Normal {
                    self.cursor = clamp_normal(c, self.cursor);
                }
            }
            'd' | 'y' | 'x' | 'c' => self.visual_take(ch, text, c, fx),
            _ => return Step::Cancel,
        }
        Step::Done
    }

    /// `d`, `y`, `x` and `c` on the selection: it goes to the clipboard, and out of the text but for `y`; `c` goes on in insert mode.
    fn visual_take(&mut self, ch: char, text: &mut String, c: &[char], fx: &mut Effects) {
        let line = self.mode == Mode::VisualLine;
        let (a, b) = self.selection(text);
        let mut taken = char_range_text(text, a, b);
        if line {
            taken.push('\n');
        }
        fx.copy = Some(taken);
        if ch == 'c' {
            // the lines stay as one empty line
            replace_chars(text, a, b, "");
            fx.changed = true;
            self.mode = Mode::Insert;
            self.cursor = a;
            return;
        }
        // whole lines take their line break with them
        let (mut da, mut db) = (a, b);
        if line {
            if db < c.len() {
                db += 1;
            } else {
                da = da.saturating_sub(1);
            }
        }
        if ch == 'y' {
            self.cursor = if line { line_start(c, a) } else { a };
        } else {
            replace_chars(text, da, db, "");
            fx.changed = true;
            let c2: Vec<char> = text.chars().collect();
            self.cursor = clamp_normal(&c2, if line { line_start(&c2, da.min(c2.len())) } else { a });
            if line && da < a {
                // the last lines went: stand on the line before them
                self.cursor = clamp_normal(&c2, line_start(&c2, da));
            }
        }
        self.mode = Mode::Normal;
        let c3: Vec<char> = text.chars().collect();
        self.cursor = clamp_normal(&c3, self.cursor);
    }

    /// The cursor after `n` / `N` (EDIT-134): the next match of the engine after the cursor,
    /// wrapping around.
    fn search_step(&mut self, text: &str, pos: usize, forward: bool) -> usize {
        let Some(q) = self.last_search.clone().filter(|q| !q.is_empty()) else {
            self.message = Some("No previous search".into());
            return pos;
        };
        let all = find::find_all(text, &find::Query::literal(&q)).map(|f| f.matches).unwrap_or_default();
        let at = markdown::char_to_byte(text, pos);
        // forward starts after the cursor's own character, backward before the cursor
        let from = if forward { at + text[at..].chars().next().map_or(1, char::len_utf8) } else { at };
        let Some(i) = find::next_match(&all, from, forward) else {
            self.message = Some(format!("Pattern not found: {q}"));
            return pos;
        };
        let start = all[i].start;
        if (forward && start < from) || (!forward && start >= from) {
            self.message = Some(if forward { "search hit BOTTOM, continuing at TOP".into() } else { "search hit TOP, continuing at BOTTOM".into() });
        }
        markdown::byte_to_char(text, start)
    }

    /// Keys while `:` or `/` is being typed.
    fn command_key(&mut self, k: VimKey, text: &mut str, fx: &mut Effects) {
        let Some((kind, mut line)) = self.cmdline.take() else { return };
        match k {
            VimKey::Esc => {}
            VimKey::Backspace => {
                if line.pop().is_some() {
                    self.cmdline = Some((kind, line));
                }
            }
            VimKey::Char(ch) => {
                line.push(ch);
                self.cmdline = Some((kind, line));
            }
            VimKey::Enter => {
                let c: Vec<char> = text.chars().collect();
                let before = self.cursor;
                self.finish(format!("{kind}{line}<CR>"));
                if kind == ':' {
                    match line.trim().parse::<usize>() {
                        // (the number the gutter shows, EDIT-334)
                        Ok(n) => self.cursor = clamp_normal(&c, line_n(&c, markdown::line_numbers::file_line(markdown::front_matter_lines(text), n))),
                        Err(_) if line.trim().is_empty() => {}
                        Err(_) => self.message = Some(format!("Not a line number: {line}")),
                    }
                } else {
                    self.last_search = Some(line);
                    let to = self.search_step(text, self.cursor, true);
                    self.cursor = if self.visual() { to } else { clamp_normal(&c, to) };
                }
                fx.moved |= self.cursor != before;
                fx.jumped |= self.cursor != before;
                if self.cursor != before {
                    self.jumps.record(&c, before);
                }
            }
            _ => self.cmdline = Some((kind, line)),
        }
    }

    /// Where a `p` puts `clip` in `text` (in characters) and what it puts there: after the cursor, or below the line when `clip` is whole lines
    /// (`3p`: that many times). The count of the `p` is used up.
    pub fn paste_spot(&mut self, clip: &str, text: &str) -> (usize, String) {
        self.paste_pending = false;
        let clip = clip.repeat(std::mem::replace(&mut self.paste_count, 1).max(1));
        let c: Vec<char> = text.chars().collect();
        let pos = self.cursor.min(c.len());
        if clip.ends_with('\n') {
            let e = line_end(&c, pos);
            if e < c.len() {
                (e + 1, clip)
            } else {
                (e, format!("\n{}", clip.trim_end_matches('\n')))
            }
        } else {
            (if line_end(&c, pos) > line_start(&c, pos) { pos + 1 } else { pos }, clip)
        }
    }

    /// The clipboard text arrived after `p` (`3p`: that many times): put it after the cursor, or below the line when it
    /// is whole lines.
    pub fn paste(&mut self, clip: &str, text: &mut String, fx: &mut Effects) {
        self.paste_pending = false;
        if clip.is_empty() {
            return;
        }
        let linewise = clip.ends_with('\n');
        let (at, put) = self.paste_spot(clip, text);
        replace_chars(text, at, at, &put);
        self.cursor = if linewise { at + usize::from(put.starts_with('\n')) } else { at + put.chars().count() - 1 };
        let c2: Vec<char> = text.chars().collect();
        self.cursor = clamp_normal(&c2, self.cursor);
        fx.changed = true;
        fx.moved = true;
    }
}
