//! The window of the note editor (EDIT-245 to EDIT-249, ADR-0035 step 3 parts B and C, #399).
//!
//! The text box shows a slice of the note: the blocks of the view plus a margin (whole blocks, [`crate::note_blocks`]), for every
//! note; a short note is a slice that holds all of it. The note's `String` stays whole in memory. The space of the blocks above and
//! below the slice is left empty, as high as the table says (measured, else estimated). The editor keeps the block table of its note
//! ([`Windowed`]) and follows the text with it: the box's own edits are known to the byte, any other change is found by comparing the
//! text with the copy the table was made from.
//!
//! The cursor and the selection are kept in chars of the note ([`super::view::Sel`]); the box gets them in the chars of the slice.
//! A selection reaches beyond the view: the slice grows to cover it (for now, the next lane makes it virtual). A cursor far from the
//! view stays where it is: it joins the slice only when it is near; a key that moves or edits it first takes the slice to it.

use super::view::{Base, View};
use super::NoteEditor;
use crate::fonts::EditorFonts;
use crate::markdown;
use crate::note_blocks::{BlockId, EditRegion, Metrics, NoteBlocks, Window};
use eframe::egui::{self, text::CCursor, Ui};
use std::ops::Range;
use std::path::Path;

/// The shortest block of the table: the one the format of the editor cuts by (EDIT-109).
pub(super) const MIN_BLOCK: usize = 2000;

/// The block table of a note, the copy of the text it was made from, and the window of the last frame.
#[derive(Default)]
pub(super) struct Windowed {
    table: Option<Table>,
    /// the note the table is of
    rel: std::path::PathBuf,
    /// the first and the last block of the last window, by name
    last: Option<(BlockId, BlockId)>,
    /// the block at the top of the view and where its top was in the note, as the last frame drew it (EDIT-251)
    anchor: Option<(BlockId, f32)>,
    /// the height of the top of the view in the note
    view_top: f32,
    /// the height in the note of the middle of the view: the background pass measures the blocks nearest to it first
    pub near: f32,
    /// the folds of the slice last made, with what they were made from (EDIT-249): the note's blocks, which of them are folded, the slice's
    /// lines and the hash of its text
    folds: Option<SliceFolds>,
    /// what is worked out of the text per block of the table (EDIT-280)
    pub derived: super::block_memo::Derived,
    /// the metrics of the fonts the last frame had: a table made before the first window of a note is made with them
    hint: Metrics,
    /// the revision of the text the table follows: another one whenever the table read a change (EDIT-292)
    rev: u64,
    /// the last change the text box made, for what is kept per text (the folds): as long as it is the change that led to `rev`
    edit: Option<markdown::line_edit::Edited>,
    /// the bytes the last change of the table read again, with the revisions it went from and to (EDIT-283)
    region: Option<(u64, u64, EditRegion)>,
    /// when the last input came, or the width of the text box last changed (the time of the frame's input): the background pass
    /// waits until it is [`QUIET`] ago (EDIT-280)
    last_busy: f64,
    /// the width of the text box the background pass last saw
    pass_width: f32,
    /// `link_chip::generation` when the heights of the blocks were last looked at: a chip that appears or goes changes where a line wraps (FRG-217)
    chips_gen: u64,
    /// what the chips of the note said then (`chip_ui::answers`)
    chips_said: u64,
    /// the blocks the background pass measured, in order (the tests that count the work, EDIT-292)
    #[cfg(test)]
    pub passed: Vec<BlockId>,
    /// what the text box reported as its edits, when it reported any (tests)
    #[cfg(test)]
    pub made: Vec<Vec<(usize, usize, usize)>>,
}

/// The folds of a slice and what they were made from.
struct SliceFolds {
    blocks: usize,
    folded: Vec<usize>,
    lines: Range<usize>,
    hash: u64,
    frame: crate::fold_ui::Frame,
}

struct Table {
    blocks: NoteBlocks,
    /// the text the table describes
    shadow: String,
    metrics: Metrics,
}

/// Where the text box starts and ends in the note this frame, what it leaves for the rest, and its lines and length in chars.
pub(super) struct Placed {
    pub base: Base,
    pub space: Space,
    pub lines: Range<usize>,
    /// the chars of the box's text (`usize::MAX` when it is the rest of the note)
    pub chars: usize,
}

/// What the window of a frame is chosen from.
pub(super) struct Want<'a> {
    /// the heights of the view, from the top of the note
    pub view: Range<f32>,
    /// how much of the note is laid out above and below the view
    pub margin: f32,
    /// runs of blocks that join the slice when they are within `gap` of it
    pub pins: &'a [Range<usize>],
    pub gap: f32,
    /// keep the last window whenever it holds the pins (a composition of an input method is under way: its text is in the slice)
    pub hold: bool,
}

/// The space the window leaves for the blocks it does not hold.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Space {
    pub above: f32,
    pub below: f32,
}

impl Windowed {
    /// Whether the body of `text` is another one than the table follows, or `text` that of another note than `rel` was: asked before a frame, it
    /// says that something else than this editor changed the text (EDIT-508). The properties alone do not count: a save stamps them.
    pub(super) fn is_another(&self, rel: &std::path::Path, text: &str) -> bool {
        let body = |t: &str| t.split_inclusive('\n').take(markdown::front_matter_lines(t)).map(str::len).sum::<usize>();
        self.rel != rel || self.table.as_ref().is_some_and(|t| t.shadow != text && t.shadow[body(&t.shadow)..] != text[body(text)..])
    }

    /// The note the table follows and its copy of the text: between two frames, the note as the editor drew it last (EDIT-512).
    pub(super) fn drawn(&self) -> Option<(&Path, &str)> {
        self.table.as_ref().map(|t| (self.rel.as_path(), t.shadow.as_str()))
    }

    /// The table follows `text`, which the editor or something else changed (a table that is made now has the metrics of the last frame).
    pub(super) fn follow_text(&mut self, rel: &std::path::Path, text: &str) {
        if self.rel != rel {
            *self = Windowed { rel: rel.to_path_buf(), hint: self.hint, ..Default::default() };
        }
        let metrics = self.hint;
        let Some(t) = self.table.as_mut() else {
            self.table = Some(Table { blocks: NoteBlocks::new(text, MIN_BLOCK, metrics), shadow: text.to_string(), metrics });
            self.rev = crate::doc_text::fresh();
            return;
        };
        if t.shadow != text {
            t.blocks.edit(&t.shadow, text);
            t.shadow.clear();
            t.shadow.push_str(text);
            let from = std::mem::replace(&mut self.rev, crate::doc_text::fresh());
            self.region = t.blocks.take_region().map(|r| (from, self.rev, r));
        }
    }

    /// The bytes of the note read again between the text of revision `from` and the text the table follows now: none unless one change
    /// led from the one to the other (a region of any other pair of texts is not handed out, EDIT-283).
    pub(super) fn take_region(&mut self, from: u64) -> Option<EditRegion> {
        let to = self.rev;
        self.region.take().filter(|r| r.0 == from && r.1 == to).map(|r| r.2)
    }

    /// [`Windowed::take_region`] at the end of a call that changed the text. `late`: something wrote it after the text box, past the
    /// table, which follows it first (the region of the box's edit alone would be that of another text).
    pub(super) fn region_of_call(&mut self, rel: &std::path::Path, text: &str, from: u64, late: bool) -> Option<EditRegion> {
        if late {
            self.follow_text(rel, text);
        }
        self.take_region(from)
    }

    /// The revision of the text the table follows, for what is kept per text (the folds, EDIT-292). It is that of the text only while nothing
    /// wrote the text since the table followed it: a frame passes it on only while its `changed` is false.
    pub(super) fn rev(&self) -> u64 {
        self.rev
    }

    /// The revision and the last change of the text box that led to it (EDIT-292).
    pub(super) fn rev_edit(&self) -> (u64, Option<&markdown::line_edit::Edited>) {
        (self.rev, self.edit.as_ref().filter(|e| e.to == self.rev))
    }

    /// When what the chips answer may be another (`link_chip::generation` moved), the chips of the note `text` are asked; only when they say another thing than before, the
    /// heights that were measured are estimates again and the background pass measures the blocks anew (FRG-217). A snapshot of an add-on that changes nothing in this note costs
    /// one look at its addresses, and a frame that sees the same generation costs nothing.
    pub(super) fn follow_chips(&mut self, text: &str) {
        let generation = crate::link_chip::generation();
        if self.table.is_none() || std::mem::replace(&mut self.chips_gen, generation) == generation {
            return;
        }
        let said = super::chip_ui::answers(self, text);
        if std::mem::replace(&mut self.chips_said, said) == said {
            return;
        }
        if let Some(t) = self.table.as_mut() {
            t.blocks.invalidate_heights(1.0);
        }
    }

    /// The table follows the metrics of the fonts and the width (the text was followed at the start of the frame, `follow_text`).
    pub(super) fn follow(&mut self, metrics: Metrics) {
        self.hint = metrics;
        let Some(t) = self.table.as_mut() else { return };
        if t.metrics != metrics {
            let ratio = (t.metrics.chars_per_row / metrics.chars_per_row.max(1.0)) * (metrics.row_height / t.metrics.row_height.max(1.0));
            t.blocks.set_metrics(metrics);
            t.blocks.invalidate_heights(ratio);
            t.metrics = metrics;
        }
    }

    /// The edits the text box made to the note, known to the byte: `text` is the note now.
    pub(super) fn edited(&mut self, text: &str, edits: &[(usize, usize, usize)]) {
        #[cfg(test)]
        if !edits.is_empty() {
            self.made.push(edits.to_vec());
        }
        let Some(t) = self.table.as_mut() else { return };
        // (a typed char reaches the buffer as a delete of nothing and an insert: only what changed bytes is an edit, EDIT-292)
        // (and keys typed one after the other in a frame, each at the end of the one before, are one insert)
        let mut real: Vec<(usize, usize, usize)> = Vec::new();
        for &(at, removed, inserted) in edits.iter().filter(|e| e.1 + e.2 > 0) {
            match real.last_mut() {
                Some((a, 0, i)) if removed == 0 && at == *a + *i => *i += inserted,
                _ => real.push((at, removed, inserted)),
            }
        }
        match real.as_slice() {
            [] => {}
            &[(at, removed, inserted)] if t.shadow.len() + inserted == text.len() + removed && t.shadow.is_char_boundary(at + removed) => {
                let span = crate::note_blocks::span_of_edit(text, at, removed, inserted);
                let old = t.shadow[span.start..span.old_end].to_string();
                t.shadow.replace_range(at..at + removed, &text[at..at + inserted]);
                t.blocks.edit_span(text, &span);
                let from = std::mem::replace(&mut self.rev, crate::doc_text::fresh());
                self.edit = Some(markdown::line_edit::Edited { from, to: self.rev, span, old });
                self.region = t.blocks.take_region().map(|r| (from, self.rev, r));
            }
            _ => {
                t.blocks.edit(&t.shadow, text);
                t.shadow.clear();
                t.shadow.push_str(text);
                let from = std::mem::replace(&mut self.rev, crate::doc_text::fresh());
                self.region = t.blocks.take_region().map(|r| (from, self.rev, r));
            }
        }
    }

    /// The table follows the text of the note (it does from the first frame's window on).
    pub(super) fn ready(&self) -> bool {
        self.table.is_some()
    }

    /// What the note holds of footnotes it defines, carousels, heading and quote levels, tables, query blocks and diagrams, put together from
    /// its blocks (EDIT-280, EDIT-285, EDIT-290).
    pub(super) fn summary(&mut self, text: &str) -> std::sync::Arc<super::block_memo::Summary> {
        let t = self.table.as_ref().expect("the table follows the text of every frame");
        self.derived.summary(&t.blocks, text)
    }

    /// The links of the blocks that overlap `range`, in the note's bytes, and whether each exists (EDIT-280, EDIT-282).
    pub(super) fn links(&mut self, text: &str, range: Range<usize>, vault: &crate::vault::Vault, rel: &Path) -> Vec<(markdown::LinkSpan, bool)> {
        let t = self.table.as_ref().expect("the table follows the text of every frame");
        let stamp = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (vault.index_epoch(), rel).hash(&mut h);
            h.finish()
        };
        self.derived.links(&t.blocks, text, range, stamp, &|target| vault.exists(target, Some(rel)))
    }

    /// The web links of the blocks that overlap `range`, in the note's bytes (EDIT-280).
    pub(super) fn web_links(&mut self, text: &str, range: Range<usize>) -> Vec<crate::lists::WebLink> {
        let t = self.table.as_ref().expect("the table follows the text of every frame");
        self.derived.web_links(&t.blocks, text, range)
    }

    /// The text the table follows: after a frame, the note as it was drawn.
    pub(super) fn text(&self) -> &str {
        self.table.as_ref().map_or("", |t| t.shadow.as_str())
    }

    pub(super) fn blocks(&self) -> &NoteBlocks {
        &self.table.as_ref().expect("the table follows the text of every frame").blocks
    }

    pub(super) fn blocks_mut(&mut self) -> &mut NoteBlocks {
        &mut self.table.as_mut().expect("the table follows the text of every frame").blocks
    }

    /// The window of this frame: the one of the last frame while the view is well inside it and the pins that join are in it, else the
    /// blocks of the view with the margin.
    pub(super) fn choose(&mut self, want: &Want) -> Window {
        let blocks = &self.table.as_ref().expect("the table follows the text of every frame").blocks;
        let fresh = blocks.window(want.view.clone(), want.margin, want.pins, want.gap);
        let kept = self.last.and_then(|(a, z)| Some((blocks.by_id(a)?.index, blocks.by_id(z)?.index))).filter(|(a, z)| a <= z).map(|(a, z)| blocks.window_of(a, z + 1, fresh.outside.clone()));
        if let Some(prev) = kept {
            let guard = want.margin / 3.0;
            let sees = (prev.reaches_start() || prev.top <= want.view.start - guard) && (prev.reaches_end() || prev.bottom >= want.view.end + guard);
            let joined = want.pins.iter().filter(|p| !fresh.outside.contains(p)).all(|p| p.start >= prev.first && p.end <= prev.end || p.start >= p.end);
            if (sees || want.hold) && joined {
                return prev;
            }
        }
        let ids = (blocks.block(fresh.first).map(|h| h.id), blocks.block(fresh.end - 1).map(|h| h.id));
        self.last = ids.0.zip(ids.1);
        fresh
    }
}

/// How the estimate of a block's height reads the fonts: the height of a row and how many chars fit in one.
pub(super) fn metrics_of(ui: &Ui, fonts: &EditorFonts, live_preview: bool, wrap_width: f32) -> Metrics {
    let size = if live_preview { fonts.rendered.size } else { fonts.raw.size };
    let font = egui::FontId::proportional(size);
    let row_height = ui.fonts_mut(|f| f.row_height(&font)).max(1.0);
    Metrics { row_height, chars_per_row: (wrap_width / (size * 0.5)).max(8.0) }
}

/// How many chars the text of the box has for the window `win` (the rest of the note when the window ends it).
fn slice_chars(text: &str, win: &Window) -> usize {
    if win.reaches_end() {
        usize::MAX
    } else {
        win.char_end - win.char - text[win.byte_end - break_before(text, win.byte_end)..win.byte_end].chars().count()
    }
}

/// How many bytes of the end of `text[..end]` are its last line break: the slice leaves it out, so that its last row is the
/// row of the last line and nothing is added (a break ends a row, an empty row after it is a line of its own).
fn break_before(text: &str, end: usize) -> usize {
    let head = &text.as_bytes()[..end.min(text.len())];
    if head.ends_with(b"\r\n") {
        2
    } else {
        usize::from(head.ends_with(b"\n"))
    }
}

impl NoteEditor {
    /// The folds of the slice `part` of the note, made from the note's `fold` (EDIT-249), and kept while neither the note's folds nor the
    /// slice's text change.
    pub(super) fn slice_folds(&mut self, fold: &crate::fold_ui::Frame, part: &str, lines: Range<usize>) -> crate::fold_ui::Frame {
        let (blocks, hash) = (std::sync::Arc::as_ptr(&fold.blocks) as usize, crate::fold_ui::hash_of(part));
        if let Some(k) = &self.win.folds {
            if k.blocks == blocks && k.hash == hash && k.lines == lines && k.folded == fold.folded {
                return k.frame.clone();
            }
        }
        let frame = fold.of_part(part, lines.clone());
        self.win.folds = Some(SliceFolds { blocks, folded: fold.folded.clone(), lines, hash, frame: frame.clone() });
        frame
    }

    /// Whether the text box held the line `line` of the note in the last frame (the tests that scroll to a line).
    #[cfg(test)]
    pub(crate) fn holds_line(&self, line: usize) -> bool {
        self.view.as_ref().is_some_and(|v| v.to_slice_line(line).is_some())
    }

    /// Where the start of the line `line` of the note is on the screen as of the last frame: from the galley when the text box holds the
    /// line, else from the block table (the tests that scroll to a line).
    #[cfg(test)]
    pub(crate) fn screen_y_of_line(&self, line: usize) -> Option<f32> {
        let view = self.view.as_ref()?;
        if let Some(l) = view.to_slice_line(line) {
            let at = view.to_note_char(markdown::byte_to_char(view.text(), markdown::line_start_byte(view.text(), l)));
            return view.char_rect(at).map(|r| r.min.y);
        }
        let blocks = self.win.blocks();
        let (h, first) = (blocks.at_line(line), blocks.at_byte(view.base().byte));
        let inside = (line - h.line.min(line)) as f32 / h.newlines.max(1) as f32;
        Some(view.pos().y + h.y + h.height * inside - first.y)
    }

    /// What the numbers of the headings of the slice need of the note (EDIT-249): whether the note numbers its headings (its front matter
    /// says), and the headings that are open where the slice starts.
    pub(super) fn number_part(&mut self, text: &str, base: Base) -> crate::editor_cache::NumberPart {
        if base.byte == 0 {
            return Default::default();
        }
        let first = self.win.blocks().at_byte(base.byte).index;
        let t = self.win.table.as_ref().expect("the table follows the text of every frame");
        let state = self.win.derived.heading_state(&t.blocks, text, first);
        crate::editor_cache::NumberPart { numbered: Some(markdown::headings_numbered(text, self.numbered_headings)), state, line: base.line }
    }

    /// The window of this frame and the space around it (EDIT-245): the base the text box starts at, and what it leaves for the rest.
    /// `top` is where the editor starts on the screen, `wrap_width` the width the text wraps at (for the estimates of heights).
    pub(super) fn place_window(&mut self, ui: &Ui, (_, text): (&std::path::Path, &str), fonts: &EditorFonts, fold: &crate::fold_ui::Frame, top: f32, wrap_width: f32) -> Placed {
        let metrics = metrics_of(ui, fonts, self.live_preview, wrap_width);
        self.win.follow(metrics);
        // what the chips of the note say may have changed: the heights measured with the old words are measured again (FRG-217)
        self.win.follow_chips(text);
        #[cfg(test)]
        if self.whole_window {
            return Placed { base: Base::WHOLE, space: Space::default(), lines: 0..usize::MAX, chars: usize::MAX };
        }
        self.composing = ui.input(|i| {
            i.events.iter().fold(self.composing, |on, e| match e {
                egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => !text.is_empty(),
                egui::Event::Ime(_) => false,
                _ => on,
            })
        });
        // a test that leaves the first lines of the note out of the text box (EDIT-243)
        #[cfg(test)]
        if self.skip_lines > 0 {
            let base = Base::at_line(text, self.skip_lines);
            return Placed { base, space: Space::default(), lines: self.skip_lines..usize::MAX, chars: usize::MAX };
        }
        let clip = ui.clip_rect();
        let screen = clip.height().clamp(200.0, 4000.0);
        let (pins, gap) = self.window_pins(ui);
        let (view, margin, hold) = ((clip.min.y - top)..(clip.max.y - top), screen * 1.5, self.composing);
        self.win.near = (view.start + view.end) / 2.0;
        self.win.view_top = view.start;
        let near = gap.unwrap_or(screen * 3.0);
        let mut win = self.win.choose(&Want { view: view.clone(), margin, pins: &pins, gap: near, hold });
        // a fold that is folded is laid out whole: the slice holds every folded block it touches, from its header to its last hidden line
        let mut all = pins.clone();
        for _ in 0..4 {
            let more = self.fold_pins(fold, &win);
            if more.is_empty() {
                break;
            }
            all.extend(more);
            win = self.win.choose(&Want { view: view.clone(), margin, pins: &all, gap: near.max(screen * 3.0), hold });
        }
        if let Some(c) = self.selection(ui.ctx()).map(|r| r.primary.index.0).filter(|c| win.to_slice_char(*c).is_none()) {
            self.hold_late_events(ui, c, top);
        }
        self.scroll_towards_jump(ui, &win, top);
        let end = if win.reaches_end() { usize::MAX } else { win.byte_end - break_before(text, win.byte_end) };
        // the text in view does not move when the height of a block above it changes (EDIT-251): the space above takes the change now,
        // and the scroll area follows it by the next frame
        let shift = self.anchor_shift();
        if shift.abs() > 0.5 {
            ui.scroll_with_delta_animation(egui::vec2(0.0, -shift), egui::style::ScrollAnimation::none());
            ui.ctx().request_repaint();
        }
        Placed { base: Base { byte: win.byte, char: win.char, line: win.line, end }, space: Space { above: (win.top - shift).max(0.0), below: win.below }, lines: win.line..win.line_end, chars: slice_chars(text, &win) }
    }

    /// How far the block at the top of the view has moved in the note since the last frame drew it, because the heights above it changed.
    fn anchor_shift(&self) -> f32 {
        let Some((id, was)) = self.win.anchor else { return 0.0 };
        self.win.blocks().by_id(id).map_or(0.0, |h| h.y - was)
    }

    /// The runs of blocks of the folded blocks that the slice `win` cuts through (they join it whole).
    fn fold_pins(&self, fold: &crate::fold_ui::Frame, win: &Window) -> Vec<Range<usize>> {
        let lines = win.line..win.line_end;
        let blocks = self.win.blocks();
        fold.folded
            .iter()
            .map(|&i| &fold.blocks[i])
            .filter(|b| b.header < lines.end && b.end > lines.start && !(b.header >= lines.start && b.end <= lines.end))
            .filter_map(|b| blocks.cover_lines(std::slice::from_ref(&(b.header..b.end))))
            .collect()
    }

    /// A jump (a link to a heading, a search hit, vim's `G`) to a place outside the slice: the view scrolls to where the table says the
    /// place is (the block's top and the share of it that comes before the place, by chars); the window follows the view in the next
    /// frame, and the jump is made exact there (the consumers keep it until the place is in the slice).
    fn scroll_towards_jump(&self, ui: &Ui, win: &Window, top: f32) {
        let landing = self.landing.target();
        let Some(c) = self.pending_cursor.or(self.vim_scroll).or(landing.map(|(c, _)| c)) else { return };
        if win.to_slice_char(c).is_some() {
            return;
        }
        let blocks = self.win.blocks();
        let h = blocks.at_char(c.min(blocks.total_chars()));
        let inside = if h.chars == 0 { 0.0 } else { (c - h.char.min(c)) as f32 / h.chars as f32 };
        let at = ui.clip_rect().min.x;
        let rect = egui::Rect::from_min_size(egui::pos2(at, top + h.y + h.height * inside), egui::vec2(1.0, 16.0));
        // (a key's jump scrolls as little as it takes, as a text box that holds the whole note does after a key, EDIT-260)
        let (align, grow) = if self.scroll_to_top || landing.is_some_and(|(_, a)| a == egui::Align::TOP) {
            (Some(egui::Align::TOP), 60.0)
        } else if self.held.min_scroll {
            (None, 0.0)
        } else {
            (Some(egui::Align::Center), 60.0)
        };
        ui.scroll_to_rect_animation(rect.expand2(egui::vec2(0.0, grow)), align, egui::style::ScrollAnimation::none());
        ui.ctx().request_repaint();
    }

    /// The runs of blocks the keys and the selection need in the slice, and how far away they may be and still join it: the moving end
    /// of the selection with the lines the keys of this frame may move it by on both sides (EDIT-261), and the other end when it is near
    /// the view. An end far from the view does not join the slice: the selection is virtual there (EDIT-264), and a key that acts on a
    /// far cursor waits for the view (EDIT-263).
    fn window_pins(&self, ui: &Ui) -> (Vec<Range<usize>>, Option<f32>) {
        let Some(r) = self.selection(ui.ctx()) else { return (Vec::new(), None) };
        let blocks = self.win.blocks();
        let total = blocks.total_chars();
        let need = self.held.need;
        let at = blocks.at_char(r.primary.index.0.min(total));
        let (lo, hi) = (blocks.at_line(at.line.saturating_sub(need + 1)).index, blocks.at_line((at.line + at.newlines + need + 1).min(blocks.total_lines())).index);
        // a block more each side: a key at the edge of the cursor's block never meets the end of the slice
        let mut pins = Vec::with_capacity(2);
        pins.push(lo.saturating_sub(1)..hi + 2);
        if r.primary != r.secondary {
            let other = blocks.at_char(r.secondary.index.0.min(total)).index;
            pins.push(other.saturating_sub(1)..other + 2);
        }
        (pins, self.held.force.then_some(f32::INFINITY))
    }

    /// The heights of the blocks of the window, as the text box laid them out (EDIT-247): the table keeps them, so that the space
    /// above and below is exact for the blocks that were seen.
    pub(super) fn measure_window(&mut self, view: &View) {
        #[cfg(test)]
        if self.skip_lines > 0 {
            return;
        }
        let base = view.base();
        let galley = view.galley().clone();
        let view_top = self.win.view_top;
        let blocks = self.win.blocks_mut();
        // the blocks of the slice: from the one that holds its first byte to the one that holds its last
        let first = blocks.at_byte(base.byte);
        if first.byte != base.byte {
            return;
        }
        let (mut rows, mut k) = (Vec::new(), first.index);
        while let Some(h) = blocks.block(k) {
            if h.byte >= base.end && !rows.is_empty() {
                break;
            }
            rows.push((h.id, h.height, h.measured, h.char - base.char));
            k += 1;
        }
        let tops: Vec<f32> = rows.iter().map(|r| galley.pos_from_cursor(CCursor::new(r.3)).min.y).collect();
        let bottom = galley.rect.max.y;
        for (n, (id, old, measured, _)) in rows.into_iter().enumerate() {
            let height = (tops.get(n + 1).copied().unwrap_or(bottom) - tops[n]).max(0.0);
            if !measured || (old - height).abs() > 0.01 {
                blocks.set_height(id, height);
            }
        }
        // the block at the top of the view and where it is now: the next frame keeps it there (EDIT-251)
        let at = blocks.at_y(view_top.max(0.0));
        let anchor = (at.id, at.y);
        self.win.anchor = Some(anchor);
    }
}

/// Run `add` (the text box) with the space of the blocks above it before and the space of the blocks below it after; the spaces are
/// exactly as high as the table says, so no item spacing is added to them.
pub(super) fn spaced<R>(ui: &mut Ui, space: Space, add: impl FnOnce(&mut Ui) -> R) -> R {
    let gap = |ui: &mut Ui, h: f32| {
        if h > 0.0 {
            let spacing = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, 0.0);
            ui.add_space(h);
            ui.spacing_mut().item_spacing.y = spacing;
        }
    };
    gap(ui, space.above);
    let r = add(ui);
    gap(ui, space.below);
    r
}

/// What the background pass keeps for itself (EDIT-250): the caches of its own layouts, swapped in for the frame's while it works, so
/// that a block laid out only to learn its height does not take the layout of the window away.
#[derive(Default)]
pub(super) struct Probe {
    layout: crate::editor_cache::LayoutCache,
    parse: crate::editor_cache::Parse,
    cite: super::cite::Cache,
}

impl Windowed {
    /// The block `block` was laid out and is `height` high (the background pass).
    pub(super) fn measured(&mut self, block: usize, height: f32) {
        #[cfg(test)]
        if let Some(h) = self.blocks().block(block) {
            self.passed.push(h.id);
        }
        let blocks = self.blocks_mut();
        if let Some(h) = blocks.block(block) {
            blocks.set_height(h.id, height);
        }
    }
}

/// How long nothing may have happened (no input, no change of width) before the background pass starts, in seconds (EDIT-280).
const QUIET: f64 = 0.3;

/// The links of a window: those of its blocks in the note's bytes, the window's text, and those inside it in its bytes.
pub(super) type WindowLinks = (Vec<(markdown::LinkSpan, bool)>, String, Vec<(markdown::LinkSpan, bool)>);

/// A key changes at most this many blocks: the pass for so few does not ask for a frame of its own (EDIT-280).
const FEW: usize = 4;

/// How long the background pass works in one frame.
#[cfg(not(test))]
const PASS: std::time::Duration = std::time::Duration::from_millis(2);

/// Tests: how many blocks the background pass measures in one frame, so that the amount of work does not depend on the load of the
/// machine (#1168), in place of the wall-clock `PASS`.
#[cfg(test)]
const TEST_PASS_BLOCKS: usize = 16;

/// Whether the pass of this frame is over: `PASS` of wall-clock time has gone by.
#[cfg(not(test))]
fn pass_over(started: std::time::Instant, _done: usize) -> bool {
    started.elapsed() >= PASS
}

/// Whether the pass of this frame is over, in tests: `TEST_PASS_BLOCKS` blocks are done.
#[cfg(test)]
fn pass_over(_started: std::time::Instant, done: usize) -> bool {
    done >= TEST_PASS_BLOCKS
}

impl NoteEditor {
    /// The window of the background pass: the one block `block`, as the text box would be given it.
    pub(super) fn probe_window(&self, text: &str, block: usize) -> Placed {
        let win = self.win.blocks().window_of(block, block + 1, Vec::new());
        let end = if win.reaches_end() { usize::MAX } else { win.byte_end - break_before(text, win.byte_end) };
        Placed { base: Base { byte: win.byte, char: win.char, line: win.line, end }, space: Space::default(), lines: win.line..win.line_end, chars: slice_chars(text, &win) }
    }

    /// Lay out the blocks that were never measured, the nearest to the view first, until the scroll bar is exact (EDIT-250): at most about
    /// 2 ms in a frame, and none in a frame with a key, a paste or a click in it (typing comes first). A frame is asked for as long as
    /// blocks are left, and none after.
    pub(super) fn measure_in_background(&mut self, ui: &mut Ui, text: &mut String, vault: &crate::vault::Vault, rel: &Path, fonts: &EditorFonts) {
        if self.win.table.is_none() || self.wrap_seen < 1.0 {
            return;
        }
        // input of any kind (a wheel step too), a button held down and a width that is still changing are busy; the pass starts when
        // nothing of it was seen for `QUIET` (EDIT-280), so it never runs in the follow-up frames of a key or while scrolling
        let busy = ui.input(|i| i.events.iter().any(|e| !matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerGone | egui::Event::WindowFocused(_))) || i.pointer.any_down());
        let now = ui.input(|i| i.time);
        if busy || (self.win.pass_width - self.wrap_seen).abs() > 0.5 {
            self.win.last_busy = now;
            self.win.pass_width = self.wrap_seen;
        }
        if self.win.blocks().all_measured() {
            return;
        }
        let waited = now - self.win.last_busy;
        if waited < QUIET {
            // a few blocks that a key changed are measured by a frame that comes anyway (the panels' look, the save); a note that has many to
            // measure (it was just opened, or its width changed) asks for the frame that starts the pass
            if self.win.blocks().unmeasured() > FEW {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(QUIET - waited));
            }
            return;
        }
        #[cfg(test)]
        if self.skip_lines > 0 || self.whole_window || self.no_background {
            return;
        }
        let started = std::time::Instant::now();
        let base_size = if self.live_preview { fonts.rendered.size } else { fonts.raw.size };
        self.swap_probe();
        let mut done = 0;
        // (the text does not change in the pass: the folds are found once)
        let fold = self.fold.begin_at(rel, text, self.properties_view, (self.win.rev(), None));
        while let Some(hit) = self.win.blocks().next_unmeasured(self.win.near) {
            let fold = fold.clone();
            if fold.view.hidden_at(hit.line).is_some_and(|h| h.end >= hit.line + hit.newlines.max(1)) {
                // a block that a fold hides is not as high as a row
                self.win.measured(hit.index, 0.0);
            } else {
                let hidden = fold.view.hidden_at(hit.line).filter(|h| h.start < hit.line).map_or(0, |h| h.end.min(hit.line + hit.newlines.max(1)) - hit.line);
                let pre = super::Pre { probe: Some(hit.index), changed: false, action: None, focused: false, media_handled: false, fold, had_cmd: false, note_top: 0.0, base_size, from: 0 };
                self.show_text(ui, text, vault, super::Note { rel, undo: &mut Default::default() }, (fonts, false), pre);
                // a fold that starts in an earlier block and hides the first lines of this one is not in the block's own slice (a fold that starts in the
                // block is): the lines it hides
                // take no height (the share of the block's lines, as the estimate has it; the window makes it exact when the block is shown)
                if hidden > 0 {
                    if let Some(h) = self.win.blocks().block(hit.index) {
                        self.win.blocks_mut().set_height(h.id, h.height * (1.0 - hidden as f32 / hit.newlines.max(1) as f32));
                    }
                }
            }
            done += 1;
            if pass_over(started, done) {
                break;
            }
        }
        self.swap_probe();
        if done > 0 && !self.win.blocks().all_measured() {
            ui.ctx().request_repaint();
        }
    }

    /// The links of the blocks of the slice from `base`, in the bytes of the note; the text of the slice; and the links the layouter reads,
    /// which are those of the slice in the slice's bytes (EDIT-282).
    pub(super) fn window_links(&mut self, text: &str, base: Base, vault: &crate::vault::Vault, rel: &Path) -> WindowLinks {
        let end = base.end.min(text.len());
        let all = self.win.links(text, base.byte..end, vault, rel);
        let shift = |r: &Range<usize>| r.start - base.byte..r.end - base.byte;
        let slice = all.iter().filter(|(l, _)| l.range.start >= base.byte && l.range.end <= end).map(|(l, ok)| (markdown::LinkSpan { range: shift(&l.range), target_range: shift(&l.target_range), ..l.clone() }, *ok)).collect();
        (all, text[base.byte..end].to_string(), slice)
    }

    /// Which levels of headings `text` has, from the block table (EDIT-284); none when the table is not of this text.
    pub fn heading_levels(&mut self, text: &str) -> Option<[bool; 7]> {
        let t = self.win.table.as_ref().filter(|t| t.blocks.total_bytes() == text.len())?;
        Some(self.win.derived.summary(&t.blocks, text).levels)
    }

    /// The lines of the front matter of `text`, found once for each edit (EDIT-334, PERF-071).
    pub(super) fn front_lines(&mut self, text: &str) -> usize {
        if self.win.ready() {
            self.win.summary(text).front
        } else {
            markdown::front_matter_lines(text)
        }
    }

    /// How many lines `text` has, from the block table (the line breaks of the blocks, and one more).
    pub(super) fn line_count(&self, text: &str) -> usize {
        match self.win.table.as_ref().filter(|t| t.blocks.total_bytes() == text.len()) {
            Some(t) => t.blocks.total_lines() + 1,
            None => markdown::line_index::line_count(text),
        }
    }

    /// The line (from 0) of the byte `byte` of `text`: from the block table, which knows where each block starts, so that only the block
    /// is read (the lines of the whole note are not found again for every new text, EDIT-284).
    pub(super) fn line_at(&self, text: &str, byte: usize) -> usize {
        let byte = byte.min(text.len());
        match self.win.table.as_ref().filter(|t| t.blocks.total_bytes() == text.len()) {
            Some(t) => {
                let h = t.blocks.at_byte(byte);
                h.line + text.get(h.byte..byte).map_or(0, |s| s.matches('\n').count())
            }
            None => markdown::line_index::line_of(text, byte),
        }
    }

    /// The bytes of the lines `lines` of `text` (as `table::byte_range` has them), from the block table: only the blocks the lines start in
    /// are read, not the lines of the whole note (EDIT-290).
    pub(crate) fn bytes_of_lines(&self, text: &str, lines: &Range<usize>) -> Range<usize> {
        let Some(t) = self.win.table.as_ref().filter(|t| t.blocks.total_bytes() == text.len()) else { return crate::table::byte_range(text, lines) };
        let start_of = |line: usize| {
            let h = t.blocks.at_line(line);
            let part = text.get(h.byte..h.byte + h.bytes).unwrap_or("");
            let skip = line - h.line.min(line);
            if skip > h.newlines {
                return text.len();
            }
            h.byte + part.split_inclusive('\n').take(skip).map(str::len).sum::<usize>()
        };
        start_of(lines.start)..start_of(lines.end)
    }

    /// The byte of the char `ch` of `text`: from the block table, which knows where each block starts, so that only the block is counted
    /// (the chars of the whole note are not counted for every cursor a frame asks about, EDIT-290).
    pub(crate) fn byte_of_char(&self, text: &str, ch: usize) -> usize {
        match self.win.table.as_ref().filter(|t| t.blocks.total_bytes() == text.len()) {
            Some(t) if ch < t.blocks.total_chars() => {
                let h = t.blocks.at_char(ch);
                h.byte + markdown::char_to_byte(text.get(h.byte..h.byte + h.bytes).unwrap_or(""), ch - h.char)
            }
            Some(_) => text.len(),
            None => markdown::char_to_byte(text, ch),
        }
    }

    /// What the toolbar looks at: the blocks the selection is in, with the selection in their bytes, when they are few; else the note (the
    /// buttons that are pressed are those of the lines at the selection, and a block holds whole fences, formulas and wrappers, EDIT-284).
    pub(super) fn bar_part<'a>(&self, ctx: &egui::Context, text: &'a str) -> (&'a str, Range<usize>) {
        let whole = || (text, self.selection_bytes(ctx, text));
        let Some(t) = self.win.table.as_ref().filter(|t| t.blocks.total_bytes() == text.len()) else { return whole() };
        // no selection: the cursor is at the end of the note, as `selection_bytes` has it
        let (p, s) = self.selection_chars(ctx).unwrap_or((t.blocks.total_chars(), t.blocks.total_chars()));
        let (a, b) = (p.min(s), p.max(s));
        let (first, last) = (t.blocks.at_char(a), t.blocks.at_char(b));
        if last.index.saturating_sub(first.index) > 8 || last.byte + last.bytes > text.len() {
            return whole();
        }
        let part = &text[first.byte..last.byte + last.bytes];
        let (x, y) = (markdown::char_to_byte(part, a - first.char), markdown::char_to_byte(part, b - first.char));
        (part, x..y)
    }

    /// The bytes read again between the text the last `show` got and the text it left, for the vault's index (EDIT-283): none when
    /// it changed nothing or there were several edits.
    pub fn take_edit_region(&mut self) -> Option<EditRegion> {
        self.edit_region.take()
    }

    /// Whether the background pass has no block left to measure (a note that is not shown yet has none to do).
    #[cfg(feature = "bench")]
    pub fn measuring_done(&self) -> bool {
        self.win.table.as_ref().is_none_or(|t| t.blocks.all_measured())
    }

    /// The caches of the frame and those of the background pass change places.
    fn swap_probe(&mut self) {
        let probe = self.probe.get_or_insert_with(Default::default);
        std::mem::swap(&mut self.layout, &mut probe.layout);
        std::mem::swap(&mut self.parse, &mut probe.parse);
        std::mem::swap(&mut self.cite_cache, &mut probe.cite);
    }
}
