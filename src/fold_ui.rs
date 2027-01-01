//! The fold state of the open notes and what the editor draws for it (EDIT-070…EDIT-089): the
//! ▸ / ▾ marker left of a header line, the badge after a folded header, the summary of a folded
//! front matter, the folds a note starts with and the commands. The blocks and the commands
//! themselves are in `fold.rs`.

use crate::callout::model::Callout;
use crate::config::PropertiesView;
use crate::fold::{find_blocks, Block, FoldCmd, FoldKind, Key, NoteFolds, View};
use crate::reader::ReaderAction;
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, text::CCursor, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The folds of one frame: the blocks of the text, which of them are folded, and what is hidden.
#[derive(Clone)]
pub struct Frame {
    /// what the blocks were found in, and the generation of the custom callout types then
    parsed: Parsed,
    /// the blocks of the last text [`Frame::at`] was asked for (made once for the layouter and the painters, and
    /// found again by the next frame's [`FoldUi::begin`], EDIT-194)
    memo: Arc<std::sync::Mutex<Option<Parsed>>>,
    /// shared with the cache of [`FoldUi`] (EDIT-100): an unchanged frame does not copy them
    pub blocks: Arc<Vec<Block>>,
    folds: Arc<NoteFolds>,
    pub folded: Vec<usize>,
    /// the callouts of the text (EDIT-158): the folded ones hide their body in `view` (EDIT-160)
    pub callouts: Arc<Vec<Callout>>,
    pub view: View,
    /// a mail or ticket note (EDIT-082, ZAM-022): its quotes are "quoted lines"
    pub mail: bool,
    /// how the front matter shows in the editor (CFG-050): a folded one shows its summary line or its card
    /// instead of `---`, `Raw` leaves it open (EDIT-081)
    pub props: PropertiesView,
}

/// A fast hash of a text, to tell whether it is the one the folds were found in (EDIT-100): four lanes of eight bytes at a time (one
/// chain of multiplications waits for each one, four run side by side), the length in it; a megabyte takes about 0.05 ms (EDIT-285).
pub(crate) fn hash_of(text: &str) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let step = |h: u64, w: u64| (h.rotate_left(5) ^ w).wrapping_mul(K);
    let bytes = text.as_bytes();
    let mut lanes = [bytes.len() as u64, 1, 2, 3];
    let (blocks, rest) = bytes.as_chunks::<32>();
    for b in blocks {
        for (i, lane) in lanes.iter_mut().enumerate() {
            *lane = step(*lane, u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().expect("eight bytes")));
        }
    }
    let mut h = lanes.into_iter().fold(0, step);
    for &b in rest {
        h = step(h, u64::from(b));
    }
    h
}

/// What the folds are made from: a text, and the blocks, callouts and kind of note found in it.
#[derive(Clone)]
struct Parsed {
    text: Arc<String>,
    /// the revision of the text the editor gave ([`Windowed::rev`]), 0 when none: the text is not compared with another while the revision is the same
    rev: u64,
    /// the generation of the custom callout types (EDIT-162) the callouts were found with
    custom: u64,
    blocks: Arc<Vec<Block>>,
    callouts: Arc<Vec<Callout>>,
    mail: bool,
    /// the part of a note these blocks are those of (EDIT-249): none for the whole text
    part: Option<Arc<Part>>,
}

/// A frame of a part of the note, from line `line` on (EDIT-249): the lines of its blocks are those of the part, the numbers of
/// the blocks that have the same title ([`Block::nth`]) those of the note, so that a fold is the note's fold and not the part's.
struct Part {
    line: usize,
    /// per kind and title: how many blocks of the note come before the part
    before: HashMap<(FoldKind, String), usize>,
}

#[cfg(test)]
thread_local! {
    /// how many frames of the folds came from the changed lines of a key (the tests that count the work, EDIT-292)
    static AFTER_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many frames of the folds came from the changed lines of a key, not from the text (tests).
#[cfg(test)]
pub(crate) fn after_made() -> usize {
    AFTER_MADE.with(std::cell::Cell::get)
}

impl Parsed {
    fn of(text: &str, custom: u64) -> Parsed {
        let blocks = find_blocks(text);
        let mail = Frame::mail_of(text, &blocks);
        Parsed { text: Arc::new(text.to_string()), rev: 0, custom, blocks: Arc::new(blocks), callouts: Arc::new(crate::callout::editor::find(text)), mail, part: None }
    }

    /// The same for the text the text box made of this one by `edit` (`rev` is the revision of it), when that was a key typed into a line of plain
    /// prose, and the old text is not needed for the answer (EDIT-292); the text itself is not copied, the revision stands for it.
    fn after(&self, edit: &crate::markdown::line_edit::Edited, text: &str, custom: u64) -> Option<Parsed> {
        if custom != self.custom || self.part.is_some() || self.rev == 0 || self.rev != edit.from || edit.span.new_end > text.len() {
            return None;
        }
        let plain = edit.span.plain_for_blocks_by(&edit.old, text, |l| self.blocks.iter().any(|b| b.header == l) || self.callouts.iter().any(|c| c.lines.start == l));
        #[cfg(test)]
        if plain {
            AFTER_MADE.with(|n| n.set(n.get() + 1));
        }
        plain.then(|| Parsed { text: Arc::new(String::new()), rev: edit.to, ..self.clone() })
    }

    /// The blocks of a part of the note, numbered as the note's.
    fn of_part(text: &str, custom: u64, part: &Arc<Part>, mail: bool) -> Parsed {
        let mut blocks = find_blocks(text);
        for b in &mut blocks {
            b.nth += part.before.get(&(b.kind, b.title.clone())).copied().unwrap_or(0);
        }
        Parsed { text: Arc::new(text.to_string()), rev: 0, custom, blocks: Arc::new(blocks), callouts: Arc::new(crate::callout::editor::find(text)), mail, part: Some(part.clone()) }
    }

    /// The same for `text`: this one when it is the text, the same blocks when a key was typed into a line of
    /// plain prose (EDIT-194, `Span::plain_for_blocks`), else found again.
    fn to(&self, text: &str, custom: u64) -> Parsed {
        if custom != self.custom {
            return self.again(text, custom);
        }
        if *self.text == text {
            return self.clone();
        }
        let plain = crate::markdown::line_edit::Span::between(&self.text, text).is_some_and(|s| s.plain_for_blocks(&self.text, text, |l| self.blocks.iter().any(|b| b.header == l) || self.callouts.iter().any(|c| c.lines.start == l)));
        if plain {
            Parsed { text: Arc::new(text.to_string()), rev: 0, ..self.clone() }
        } else {
            self.again(text, custom)
        }
    }

    /// The blocks found again in `text`, of the whole note or of the part this is of.
    fn again(&self, text: &str, custom: u64) -> Parsed {
        match &self.part {
            Some(part) => Parsed::of_part(text, custom, part, self.mail),
            None => Parsed::of(text, custom),
        }
    }
}

/// The generation of the custom callout types: the callouts found follow them (EDIT-162).
fn custom_generation() -> u64 {
    crate::callout::custom::generation()
}

impl Frame {
    fn new(parsed: Parsed, folds: Arc<NoteFolds>, props: PropertiesView) -> Frame {
        let folded = folds.folded(&parsed.blocks);
        let mut view = View::of(&parsed.blocks, &folded);
        view.add_callouts(&parsed.callouts);
        Frame { blocks: parsed.blocks.clone(), callouts: parsed.callouts.clone(), mail: parsed.mail, parsed, memo: Arc::default(), folds, folded, view, props }
    }

    /// The folds of the lines `lines` of the note, as a frame of their text `part` (EDIT-249): the blocks that start in the lines, with
    /// the lines of the part and the numbers of the note, folded as the note's frame has them. The callouts are found in the part
    /// (they hold no blank line, so none is cut).
    pub fn of_part(&self, part: &str, lines: Range<usize>) -> Frame {
        let mut before: HashMap<(FoldKind, String), usize> = HashMap::new();
        for b in self.blocks.iter().take_while(|b| b.header < lines.start) {
            *before.entry((b.kind, b.title.clone())).or_default() += 1;
        }
        let part_info = Arc::new(Part { line: lines.start, before });
        let parsed = Parsed::of_part(part, self.parsed.custom, &part_info, self.mail);
        // the blocks of the note that start in the part are the blocks found in it, but a block that runs past its end has its
        // true end here: the frames ask for the folded ones first, which a window holds whole (the part's end is a cut)
        let mut frame = Frame::new(parsed, self.folds.clone(), self.props);
        frame.folded = self.folded.iter().filter(|&&i| lines.contains(&self.blocks[i].header)).filter_map(|&i| frame.blocks.iter().position(|b| b.kind == self.blocks[i].kind && b.header + part_info.line == self.blocks[i].header)).collect();
        frame.view = View::of(&frame.blocks, &frame.folded);
        frame.view.add_callouts(&frame.callouts);
        frame
    }

    /// Is `text` a mail note whose quotes say "quoted lines" (EDIT-082)?
    fn mail_of(text: &str, blocks: &[Block]) -> bool {
        blocks.iter().any(|b| b.kind == FoldKind::Quote) && (crate::fold::is_mail(text) || crate::fold::is_ticket(text))
    }

    /// The folded front matter's block, when its first line is shown as a summary line or a card (EDIT-081).
    fn front_summary(&self) -> Option<&Block> {
        let b = self.blocks.iter().find(|b| b.kind == FoldKind::Front)?;
        (self.props != PropertiesView::Raw && self.folded.iter().any(|&i| self.blocks[i].header == b.header && self.blocks[i].kind == FoldKind::Front)).then_some(b)
    }

    /// Whether the folded front matter is drawn as a card (EDIT-081, and NAV-085 when a value of the note `waits`): the editor then measures the card
    /// ([`crate::properties_ui::card_height`]) and gives that to [`Frame::veiled`].
    pub fn shows_card(&self, waits: bool) -> bool {
        (self.props == PropertiesView::Card || waits) && self.front_summary().is_some()
    }

    /// The bytes of the first line of `text` while a summary or a card is painted over it, with the
    /// height of its row: its own text is hidden but keeps its row, which is `card` high (plus a gap)
    /// when there is a card, else a negative height for a row of text (EDIT-081).
    pub fn veiled(&self, text: &str, card: Option<f32>) -> Option<(Range<usize>, f32)> {
        self.front_summary().map(|_| (0..text.find('\n').map_or(text.len(), |p| p + 1), card.map_or(-1.0, |h| h + CARD_GAP)))
    }

    /// The same folds on `text`: this frame when the text is the one it was made for, else the folds
    /// found again in it (the text box changed it in the middle of the frame).
    pub fn at(&self, text: &str) -> Cow<'_, Frame> {
        self.at_rev(text, (0, None))
    }

    /// [`Frame::at`] with the revision of the text (0: none): this frame without comparing the texts when it is the revision it was made for.
    pub fn at_rev(&self, text: &str, (rev, edit): (u64, Option<&crate::markdown::line_edit::Edited>)) -> Cow<'_, Frame> {
        let custom = custom_generation();
        if rev != 0 && custom == self.parsed.custom && self.parsed.rev == rev {
            return Cow::Borrowed(self);
        }
        if let Some(parsed) = edit.filter(|e| rev != 0 && e.to == rev).and_then(|e| self.parsed.after(e, text, custom)) {
            return Cow::Owned(Frame::new(parsed, self.folds.clone(), self.props));
        }
        if custom == self.parsed.custom && *self.parsed.text == text {
            return Cow::Borrowed(self);
        }
        Cow::Owned(self.at_owned(text, custom))
    }

    /// The folds on a text that is not the one of this frame: the one the last call made when it asked for the same text.
    fn at_owned(&self, text: &str, custom: u64) -> Frame {
        let mut memo = self.memo.lock().unwrap_or_else(|e| e.into_inner());
        let parsed = match memo.as_ref().filter(|m| m.custom == custom && *m.text == text) {
            Some(m) => m.clone(),
            None => {
                let p = self.parsed.to(text, custom);
                *memo = Some(p.clone());
                p
            }
        };
        Frame::new(parsed, self.folds.clone(), self.props)
    }

    /// What the frame made of the text it was last asked for, when that is `text` (EDIT-194).
    fn memo_for(&self, text: &str, custom: u64) -> Option<Parsed> {
        self.memo.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|m| m.custom == custom && *m.text == text).cloned()
    }
}

/// Where the editor drew its text: for [`FoldUi::paint`].
#[derive(Clone, Copy)]
pub struct Painted<'a> {
    pub id: egui::Id,
    /// the laid-out text with its lines and rows (EDIT-105) and where it is on the screen: the text box seen from the note
    pub view: &'a crate::editor::View,
    pub rel: &'a Path,
    /// the rectangle of the text box
    pub area: Rect,
    /// the size of the text
    pub base: f32,
    /// the vault, for the people of a card
    pub vault: &'a Vault,
    /// the card of a folded front matter as the editor measured it (EDIT-081); none when there is no card
    pub card: Option<CardBox>,
}

/// The size of the card of a folded front matter (EDIT-081, EDIT-084): the width it was measured at, the
/// height it is drawn at, the height it would have in full and the height of the clip (the line limit).
#[derive(Clone, Copy, Debug)]
pub struct CardBox {
    pub width: f32,
    pub shown: f32,
    pub full: f32,
    pub limit: f32,
}

/// The ui the card of a folded front matter is drawn in, over `rect` of the editor.
fn card_ui(ui: &mut egui::Ui, rect: Rect, clip: Rect) -> egui::Ui {
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("fold-card").max_rect(rect));
    child.set_clip_rect(clip.intersect(rect));
    child
}

/// The room between a card and the text under it.
pub const CARD_GAP: f32 = 4.0;

/// What the last frame drew for one header line (for the tests).
#[derive(Clone, Debug)]
pub struct Widget {
    pub line: usize,
    pub marker: Option<Rect>,
    pub badge: Option<Rect>,
    /// the copy button of a code box (EDIT-090)
    pub copy: Option<Rect>,
}

/// The fold state of the notes an editor has shown, and what it is asked to do with it.
#[derive(Default)]
pub struct FoldUi {
    notes: HashMap<PathBuf, NoteFolds>,
    /// the last frame of each note: while the text and the folds are the same, `begin` hands it out
    /// again and parses nothing (EDIT-100)
    last: HashMap<PathBuf, Frame>,
    /// a command (a key, vim's `za`…) to do at the start of the next frame
    pub request: Option<FoldCmd>,
    pub widgets: Vec<Widget>,
    /// the key "copy the code block at the cursor" (KEY-035) asks for it at the next frame
    pub copy_code: bool,
    /// the notes whose folds were set when they were first shown (EDIT-081, EDIT-082)
    seen: HashSet<PathBuf>,
    /// the folds a note started with, to tell what the user changed (EDIT-079)
    initial: HashMap<PathBuf, NoteFolds>,
    /// the notes whose folds came from the vault state (EDIT-079): they are written back as they are
    restored: HashSet<PathBuf>,
    /// the notes whose card is shown in full, not clipped at the line limit (EDIT-084); a session state
    full: HashSet<PathBuf>,
    /// per note: was the cursor in the front matter in the last frame that had the keyboard
    in_front: HashMap<PathBuf, bool>,
    /// a click on the summary line asks the editor for the cursor in this line
    pub goto: Option<usize>,
}

/// How many notes keep their last frame (EDIT-100).
const MAX_CACHED: usize = 16;

/// Where the markers sit left of the text, and their size.
pub const MARKER: f32 = 12.0;

/// What the reading view gets of a note's folds (EDIT-095): the state it shares with the editor, and the
/// setting that folds a note's front matter when the note is first shown (EDIT-081).
pub struct ReaderFolds<'a> {
    pub ui: &'a mut FoldUi,
    pub props: PropertiesView,
}

/// The ▸ / ▾ marker in `rect`: drawn, with its hand cursor and its hint; true when it was clicked.
pub fn marker_button(ui: &mut Ui, id: egui::Id, rect: Rect, folded: bool) -> bool {
    marker_with_tip(ui, id, rect, folded, if folded { "Unfold" } else { "Fold" })
}

/// [`marker_button`] with a hint of its own.
fn marker_with_tip(ui: &mut Ui, id: egui::Id, rect: Rect, folded: bool, tip: &str) -> bool {
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    // it takes drags too: a button that only senses clicks leaves the drag to the text box under it, which then
    // moves its cursor to the pointer for as long as the button is held (EDIT-112)
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let resp = crate::clickable::ringed(ui, resp);
    let colour = if resp.hovered() { theme::palette().text } else { theme::palette().muted };
    let c = rect.center();
    let tri = if folded { vec![c + Vec2::new(-2.5, -4.0), c + Vec2::new(-2.5, 4.0), c + Vec2::new(3.5, 0.0)] } else { vec![c + Vec2::new(-4.0, -2.5), c + Vec2::new(4.0, -2.5), c + Vec2::new(0.0, 3.5)] };
    painter.add(Shape::convex_polygon(tri, colour, Stroke::NONE));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(tip).clicked()
}

impl FoldUi {
    /// The folds of `text` of the note `rel` for this frame; forgets the folds whose block is gone.
    /// The first time a note is shown it gets the folds it starts with (EDIT-081, EDIT-082); `props`
    /// is the setting that folds the front matter (Folded and Card; Raw leaves it open).
    pub fn begin(&mut self, rel: &Path, text: &str, props: PropertiesView) -> Frame {
        self.begin_at(rel, text, props, (0, None))
    }

    /// [`FoldUi::begin`] with the revision of the text (`rev`, 0 when there is none, [`Windowed::rev`]): the frame of the last call is the
    /// frame of this text without comparing the two texts when the revision is the same (EDIT-292).
    pub fn begin_at(&mut self, rel: &Path, text: &str, props: PropertiesView, (rev, edit): (u64, Option<&crate::markdown::line_edit::Edited>)) -> Frame {
        // the callouts found follow the vault's custom types (EDIT-162)
        let custom = custom_generation();
        // the blocks of the last frame while the text is the same (EDIT-100); else the ones the last frame made for the
        // text, or made from its blocks (EDIT-194)
        let last = self.last.get(rel).filter(|f| f.props == props);
        let same = last.filter(|f| f.parsed.custom == custom && ((rev != 0 && f.parsed.rev == rev) || *f.parsed.text == text));
        let mut parsed = match (same, last) {
            (Some(f), _) => f.parsed.clone(),
            (None, Some(f)) => edit.filter(|e| rev != 0 && e.to == rev).and_then(|e| f.parsed.after(e, text, custom)).or_else(|| f.memo_for(text, custom)).unwrap_or_else(|| f.parsed.to(text, custom)),
            (None, None) => Parsed::of(text, custom),
        };
        parsed.rev = rev;
        let blocks = parsed.blocks.clone();
        if !self.seen.contains(rel) {
            self.seen.insert(rel.to_path_buf());
            let start = NoteFolds::defaults(&blocks, crate::fold::is_mail(text), crate::fold::is_ticket(text), props != PropertiesView::Raw);
            if !start.is_empty() {
                self.initial.insert(rel.to_path_buf(), start.clone());
                self.notes.insert(rel.to_path_buf(), start);
            }
        }
        // the folds are the ones of that frame as well: nothing to follow
        if let Some(f) = same {
            let unchanged = match self.notes.get(rel) {
                Some(n) => *f.folds == *n,
                None => f.folds.is_empty(),
            };
            if unchanged {
                return f.clone();
            }
        }
        let folds = match self.notes.get_mut(rel) {
            Some(f) => {
                f.sync(&blocks);
                f.clone()
            }
            None => NoteFolds::default(),
        };
        if folds.is_empty() {
            self.notes.remove(rel);
        }
        let frame = Frame::new(parsed, Arc::new(folds), props);
        if self.last.len() >= MAX_CACHED {
            self.last.clear();
        }
        self.last.insert(rel.to_path_buf(), frame.clone());
        frame
    }

    /// Give the note `rel` the folds the vault state remembers (EDIT-079), instead of the ones it would
    /// start with. Does nothing for a note that was shown or restored already.
    pub fn restore(&mut self, rel: &Path, saved: &[Key]) {
        if !self.seen.insert(rel.to_path_buf()) {
            return;
        }
        self.restored.insert(rel.to_path_buf());
        if !saved.is_empty() {
            self.notes.insert(rel.to_path_buf(), NoteFolds::from_saved(saved));
        }
    }

    /// What the vault state should hold for each note this editor has shown (EDIT-079): its folds, or
    /// `None` when they are the ones it starts with and nothing needs to be remembered.
    pub fn snapshot(&self) -> Vec<(PathBuf, Option<Vec<Key>>)> {
        let empty = NoteFolds::default();
        self.seen
            .iter()
            .map(|rel| {
                let now = self.notes.get(rel).unwrap_or(&empty);
                let start = self.initial.get(rel).unwrap_or(&empty);
                let keep = self.restored.contains(rel) || now != start;
                (rel.clone(), keep.then(|| now.to_saved()))
            })
            .collect()
    }

    /// A note or folder was moved: what is kept for `from` follows to the new path `remap` gives.
    pub fn moved(&mut self, remap: impl Fn(&Path) -> Option<PathBuf>) {
        fn rekey<V>(m: &mut HashMap<PathBuf, V>, remap: &impl Fn(&Path) -> Option<PathBuf>) {
            // asked first: what is kept for a note that does not move stays where it is (#1397); all moved entries are taken
            // out before any is put back, and one already at a target (stale) is replaced
            let moves: Vec<(PathBuf, PathBuf)> = m.keys().filter_map(|k| remap(k).map(|nk| (k.clone(), nk))).collect();
            let taken: Vec<(PathBuf, V)> = moves.into_iter().filter_map(|(k, nk)| m.remove(&k).map(|v| (nk, v))).collect();
            m.extend(taken);
        }
        fn rekey_set(m: &mut HashSet<PathBuf>, remap: &impl Fn(&Path) -> Option<PathBuf>) {
            for k in m.iter().cloned().collect::<Vec<_>>() {
                if let Some(nk) = remap(&k) {
                    m.remove(&k);
                    m.insert(nk);
                }
            }
        }
        rekey(&mut self.notes, &remap);
        rekey(&mut self.initial, &remap);
        rekey(&mut self.in_front, &remap);
        rekey_set(&mut self.seen, &remap);
        rekey_set(&mut self.restored, &remap);
        rekey_set(&mut self.full, &remap);
        // (the cached frames are made again from the text)
        self.last.clear();
    }

    /// Do a command with the cursor in `line`; the answer is the line the cursor has to go to when
    /// the command hid the one it was in.
    pub fn apply(&mut self, rel: &Path, frame: &Frame, cmd: FoldCmd, line: usize) -> Option<usize> {
        let (note, shift) = self.of_note(rel, frame);
        let folds = self.notes.entry(rel.to_path_buf()).or_default();
        let moved = folds.apply(&note.blocks, cmd, line + shift).map(|l| l.saturating_sub(shift));
        if folds.is_empty() {
            self.notes.remove(rel);
        }
        moved
    }

    /// Unfold what hides `line` (a footnote jump or the outline goes there, EDIT-097); true when something
    /// was unfolded.
    pub fn reveal_line(&mut self, rel: &Path, frame: &Frame, line: usize) -> bool {
        if !frame.view.is_hidden(line) {
            return false;
        }
        let Some(folds) = self.notes.get_mut(rel) else { return false };
        let changed = folds.reveal(&frame.blocks, line);
        if folds.is_empty() {
            self.notes.remove(rel);
        }
        changed
    }

    /// The cursor (byte `primary`, in the selection `sel`) is in text that a fold hides: unfold what
    /// hides it. A selection that takes in the whole hidden text (Ctrl+A) leaves it folded.
    pub fn reveal(&mut self, rel: &Path, frame: &Frame, (text, line, rev): (&str, usize, (u64, Option<&crate::markdown::line_edit::Edited>)), sel: Range<usize>) -> bool {
        let frame = frame.at_rev(text, rev);
        let Some(i) = frame.view.hidden.iter().position(|h| h.contains(&line)) else { return false };
        let bytes = &frame.view.byte_ranges(text)[i];
        if !sel.is_empty() && sel.start <= bytes.start && sel.end + 1 >= bytes.end {
            return false;
        }
        let Some(folds) = self.notes.get_mut(rel) else { return false };
        let changed = folds.reveal(&frame.blocks, line);
        if folds.is_empty() {
            self.notes.remove(rel);
        }
        changed
    }

    /// The cursor and the front matter (EDIT-084): the cursor entering a folded front matter (from outside,
    /// or a key pressed with the cursor in it) opens it to its raw lines, and the cursor leaving it folds
    /// it again, whoever opened it: the raw lines are for editing, the card or the summary is what a note
    /// shows. `line` is the cursor's line while the editor has the keyboard.
    pub fn follow_cursor(&mut self, rel: &Path, frame: &Frame, line: Option<usize>, typed: bool) {
        let Some(fi) = frame.blocks.iter().position(|b| b.kind == FoldKind::Front).filter(|_| frame.props != PropertiesView::Raw) else { return };
        let Some(line) = line else {
            self.in_front.remove(rel);
            return;
        };
        let inside = line < frame.blocks[fi].end;
        let was = self.in_front.insert(rel.to_path_buf(), inside);
        let folded = frame.folded.contains(&fi);
        if inside && folded && (was == Some(false) || typed) {
            self.set(rel, frame, fi, false);
        } else if !inside && !folded {
            self.set(rel, frame, fi, true);
        }
    }

    /// The height a card of `full` height is drawn at: the whole of it when the user switched to the full
    /// card (EDIT-084), else at most `limit`.
    pub fn card_height(&self, rel: &Path, full: f32, limit: f32) -> f32 {
        if self.full.contains(rel) {
            full
        } else {
            full.min(limit)
        }
    }

    /// Switch the card of `rel` between clipped and full (EDIT-084).
    fn toggle_card(&mut self, rel: &Path) {
        if !self.full.remove(rel) {
            self.full.insert(rel.to_path_buf());
        }
    }

    fn set(&mut self, rel: &Path, frame: &Frame, i: usize, fold: bool) {
        let (note, shift) = self.of_note(rel, frame);
        let i = if shift == 0 && frame.parsed.part.is_none() { Some(i) } else { note.blocks.iter().position(|b| b.kind == frame.blocks[i].kind && b.header == frame.blocks[i].header + shift) };
        let Some(i) = i else { return };
        let folds = self.notes.entry(rel.to_path_buf()).or_default();
        folds.sync(&note.blocks);
        folds.set(&note.blocks, i, fold);
        if folds.is_empty() {
            self.notes.remove(rel);
        }
    }

    /// The frame of the note that a frame of a part of it (EDIT-249) stands for, and how many lines the part starts after the note's
    /// first; a frame of the whole note is its own.
    fn of_note(&self, rel: &Path, frame: &Frame) -> (Frame, usize) {
        match (&frame.parsed.part, self.last.get(rel)) {
            (Some(part), Some(note)) => (note.clone(), part.line),
            _ => (frame.clone(), 0),
        }
    }

    /// Draw the markers and the badges over the laid-out text and do what a click on one asks.
    pub fn paint(&mut self, ui: &mut Ui, frame: &Frame, at: &Painted) -> Option<ReaderAction> {
        let Painted { id, view, rel, area, base, vault, card } = *at;
        let (galley, index, pos, text) = (view.galley(), view.index(), view.pos(), view.text());
        let mut action = None;
        self.widgets.clear();
        let frame = frame.at(text);
        let painter = ui.painter().with_clip_rect(ui.clip_rect());
        let clip = ui.clip_rect();
        let hover = ui.input(|i| i.pointer.hover_pos());
        let lines = &index.lines;
        // what is far off the screen is skipped without asking the galley where it is (EDIT-105)
        let (top, bottom) = (clip.min.y - pos.y, clip.max.y - pos.y);
        let row_of = |line: usize, offset: usize| {
            let r = galley.pos_from_cursor(CCursor::new(lines[line].0 + offset));
            Rect::from_min_max(pos + r.min.to_vec2(), pos + r.max.to_vec2())
        };
        let mut clicked: Option<(usize, FoldCmd)> = None;
        let folded_lines: HashSet<usize> = frame.folded.iter().map(|&i| frame.blocks[i].header).collect();
        let mut last = None;
        for b in frame.blocks.iter() {
            // a front matter shown as a card or a summary has no fold marker: its raw lines are reached by
            // editing it, and the card has a marker of its own (EDIT-084)
            let own = b.kind == FoldKind::Front && frame.props != PropertiesView::Raw;
            if own || last == Some(b.header) || frame.view.is_hidden(b.header) || b.header >= lines.len() {
                continue;
            }
            last = Some(b.header);
            if index.off_screen(lines[b.header].0, top, bottom) {
                continue;
            }
            let row = row_of(b.header, 0);
            if row.max.y < clip.min.y || row.min.y > clip.max.y {
                continue;
            }
            let folded = folded_lines.contains(&b.header);
            let hot = hover.is_some_and(|p| p.y >= row.min.y && p.y <= row.max.y && p.x >= pos.x - MARKER - 6.0 && p.x <= area.right());
            let mut w = Widget { line: b.header, marker: None, badge: None, copy: None };
            if folded || hot {
                let rect = Rect::from_center_size(Pos2::new(pos.x - MARKER / 2.0 - 2.0, row.center().y), Vec2::splat(MARKER));
                if marker_button(ui, id.with(("fold-marker", b.header)), rect, folded) {
                    clicked = Some((b.header, FoldCmd::Toggle));
                }
                w.marker = Some(rect);
            }
            self.widgets.push(w);
        }
        let summary_header = frame.front_summary().map(|b| b.header);
        for &(header, n) in &frame.view.badges {
            if header >= lines.len() || summary_header == Some(header) {
                continue;
            }
            if index.off_screen(lines[header].0 + lines[header].1, top, bottom) {
                continue;
            }
            let end = row_of(header, lines[header].1);
            if end.max.y < clip.min.y || end.min.y > clip.max.y {
                continue;
            }
            let kind = frame.folded.iter().map(|&i| &frame.blocks[i]).filter(|b| b.header == header).max_by_key(|b| b.end).map_or(FoldKind::Heading, |b| b.kind);
            let label = crate::fold::badge_label(kind, frame.mail, n);
            let g = painter.layout_no_wrap(label, egui::FontId::proportional((base * 0.8).max(9.0)), theme::palette().muted);
            let rect = Rect::from_center_size(Pos2::new(end.min.x + 10.0 + (g.size().x + 10.0) / 2.0, end.center().y), g.size() + Vec2::new(10.0, 2.0));
            // takes drags too, so the text box under it does not get the press (EDIT-112)
            let resp = ui.interact(rect, id.with(("fold-badge", header)), Sense::click_and_drag());
            let resp = crate::clickable::ringed(ui, resp);
            painter.rect_filled(rect, 4.0, if resp.hovered() { theme::palette().bg_active } else { theme::palette().bg_secondary });
            painter.galley(rect.center() - g.size() / 2.0, g, theme::palette().muted);
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.on_hover_text("Unfold").clicked() {
                clicked = Some((header, FoldCmd::Unfold));
            }
            // the widgets are in the order of their lines, like the badges
            match self.widgets.binary_search_by_key(&header, |w| w.line) {
                Ok(i) => self.widgets[i].badge = Some(rect),
                Err(i) => self.widgets.insert(i, Widget { line: header, marker: None, badge: Some(rect), copy: None }),
            }
        }
        // the folded front matter: its card or its summary line in place of `---`, a click opens it (EDIT-081)
        if let Some(b) = frame.front_summary().filter(|b| b.header < lines.len()) {
            let row = row_of(b.header, 0);
            if row.max.y >= clip.min.y && row.min.y <= clip.max.y {
                let open = match card {
                    Some(cb) => {
                        let rect = Rect::from_min_size(Pos2::new(pos.x, row.min.y), Vec2::new(cb.width, cb.shown));
                        // the marker switches between the clipped card and the full one; it shows in both states (EDIT-084)
                        if cb.full > cb.limit {
                            let m = Rect::from_center_size(Pos2::new(pos.x - MARKER / 2.0 - 2.0, row.min.y + MARKER), Vec2::splat(MARKER));
                            let whole = self.full.contains(rel);
                            if marker_with_tip(ui, id.with("card-marker"), m, !whole, if whole { "Show less of the properties" } else { "Show all the properties" }) {
                                self.toggle_card(rel);
                                ui.ctx().request_repaint();
                            }
                            self.widgets.push(Widget { line: b.header, marker: Some(m), badge: None, copy: None });
                        }
                        // under the card, so that its own links and dates take the click first; it takes drags too (EDIT-112)
                        let resp = ui.interact(rect, id.with("fold-card"), Sense::click_and_drag());
                        let resp = crate::clickable::ringed(ui, resp);
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let mut child = card_ui(ui, rect, clip);
                        crate::properties_ui::card(&mut child, text, vault, rel, (cb.shown < cb.full).then_some(cb.shown), &mut action);
                        resp.clicked() || resp.contains_pointer() && crate::text_select::plain_clicked(ui.ctx())
                    }
                    None => {
                        let label = match crate::properties::summary(text) {
                            Some(s) => format!("Properties \u{b7} {s}"),
                            None => "Properties".to_string(),
                        };
                        let hit = Rect::from_min_max(Pos2::new(pos.x, row.min.y), Pos2::new(area.right(), row.max.y));
                        // takes drags too, so the text box under it does not get the press (EDIT-112)
                        let resp = ui.interact(hit, id.with("fold-summary"), Sense::click_and_drag());
                        let resp = crate::clickable::ringed(ui, resp);
                        let colour = if resp.hovered() { theme::palette().text } else { theme::palette().muted };
                        let g = painter.layout_no_wrap(label, egui::FontId::proportional((base * 0.9).max(9.0)), colour);
                        painter.with_clip_rect(hit.intersect(clip)).galley(Pos2::new(pos.x, row.center().y - g.size().y / 2.0), g, colour);
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        resp.on_hover_text("Open the properties").clicked()
                    }
                };
                if open {
                    if let Some(i) = frame.blocks.iter().position(|x| x.kind == FoldKind::Front) {
                        self.set(rel, &frame, i, false);
                    }
                    self.goto = Some(view.to_note_line(b.header + 1));
                    ui.ctx().request_repaint();
                }
            }
        }
        if let Some((line, cmd)) = clicked {
            self.apply(rel, &frame, cmd, line);
            ui.ctx().request_repaint();
        }
        action
    }
}

/// For each line of `text`: the char index where it starts and how many chars it has (without a `\r`). The chars are counted
/// as the bytes that do not continue a char, a line at a time (which the compiler does with vector instructions, PERF-074).
pub(crate) fn line_chars(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::with_capacity(text.len() / 40 + 1);
    let mut start = 0;
    for line in text.split('\n') {
        let total = line.bytes().filter(|b| *b as i8 >= -64).count();
        let returns = line.bytes().filter(|b| *b == b'\r').count();
        out.push((start, total - returns));
        start += total + 1;
    }
    out
}
