//! The block table of a note: the pieces a windowed editor lays out (EDIT-231 to EDIT-236, ADR-0035 step 3,
//! #399). No UI. The whole text stays in memory as it is; this table says where its blocks are, how big
//! each is and how high, so that the editor can give `TextEdit` a slice of a few blocks and find any
//! place of the note again without reading the note.
//!
//! **Blocks.** A block is a run of whole lines. Where one ends is the cut rule of EDIT-109 ([`crate::block_cuts`],
//! the rule the format of the editor reads too): after a blank line, at least `min` bytes after the cut before,
//! never inside front matter, a code fence, a formula, a comment or an alignment wrapper. A table (EDIT-024) is
//! a run of lines without a blank one, so a cut after a blank line is never inside one (tested). A fold or a
//! block longer than the window is the caller's: [`NoteBlocks::cover_lines`] gives the smallest run of blocks
//! that holds given lines, and [`NoteBlocks::window`] takes such runs as ones that must be in the slice. A block is
//! never split, however long.
//!
//! **What is kept.** For each block: its length in bytes, in chars and in line breaks (so the lines that start
//! in it), the [`State`] the cut rule starts it with (whether the comments are off for the note, the one thing
//! a cut needs of the text before it besides its own position: at a cut nothing is carried over), a stable
//! [`BlockId`] (kept for a block an edit does not touch, and for the block an edit changes in place) and a
//! height, measured or estimated. All of it is **relative**: no block knows where it is, so an edit changes the
//! blocks it touches and nothing else.
//!
//! **The structure.** The blocks are kept in order in chunks of at most 512, each with the sums of its blocks
//! (blocks, bytes, chars, line breaks, height, blocks not measured). A lookup adds up chunk sums to the chunk
//! that holds the place and then block lengths in it, so it costs the number of chunks (a note of 100 000 lines is
//! about 2 000 blocks and so 4 to 8 chunks; one of a million blocks is about 2 000) plus at most 512; an edit
//! replaces a few blocks of one chunk and adds up that chunk again. Why not a balanced tree: the lookups
//! the owner asked for are by four different sums, the edit is "replace a run of blocks", and a chunked list does
//! both in a page of code without a rotation; the chunk count is the only part that grows with the note, and it
//! is small by the size of a block (at least 2 000 bytes). A Fenwick tree or a `Vec` of absolute offsets would
//! have to be rebuilt or shifted for each key.
//!
//! **An edit** ([`NoteBlocks::edit`], [`NoteBlocks::edit_span`]) reads again the block that holds the line before the
//! changed lines (the cut before the first changed line may be gone) and the blocks the changed lines touch, with
//! the cut rule, and then reads on until its cut is one of the old cuts (the old cut moved by the change of
//! length) *and* the state is the old state: from there on the text and the state are the old ones, so the old
//! blocks are too. A key in prose reads the block it is in and the first line of the next (the line that
//! is the cut). An edit that reaches further (an opened code fence, a `$$`, a front matter that now has a
//! fence) is read block by block until the state is the old one again, as far as the end of the note when
//! it never is. **Openers.** An opener that finds no closer is text, so what a block holds of closers decides blocks far from it: each block keeps
//! counts of the lines that could close a `$$`, a `%%`, a `-->` or a wrapper (summed by chunk) and which of its openers found none. An opener
//! in the lines read asks the old blocks below the changed lines through [`Below`] (where no fence is open at their start) instead of reading
//! them; and an edit whose changed lines, or the old blocks they touch, hold something that could close or unclose such an opener above (a
//! closer, a wrapper line, a fence mark) starts at the nearest block above with an opener that found no closer (for a `$$` or a wrapper) or at the
//! first one (for a `%%` or a `<!--`: such an opener is text and the scan goes on behind it, so there can be many, and a closer typed below them all
//! pairs with the first, #1461). Plain prose does neither. No state is carried from one block to the next but the fence of the formula scan and
//! the Excalidraw front matter: a comment is never open at a cut, and an opener whose closer is below it holds the lines to it in one block.
//! [`NoteBlocks::edit`] finds the changed lines by comparing both texts (a memcmp); a caller that knows the
//! byte range it changed passes it with [`span_of_edit`] to [`NoteBlocks::edit_span`] and skips the comparison.
//!
//! **Heights.** A block is *measured* when the editor laid it out ([`NoteBlocks::set_height`], also in the
//! background pass of the owner's decision: [`NoteBlocks::next_unmeasured`] names the unmeasured block nearest to
//! the view, [`NoteBlocks::all_measured`] says when the scroll bar is exact) and *estimated* until then, from its
//! lines and chars and the [`Metrics`] of the fonts. A width or font change calls
//! [`NoteBlocks::invalidate_heights`]: every block is unmeasured again but keeps its old height, scaled by the
//! ratio, as the estimate, so the scroll bar does not jump. An edited block keeps its old height changed by the
//! estimate of the lines it gained or lost.
//!
//! **The window and a cursor far from the view.** [`NoteBlocks::window`] is the run of blocks for the view's y
//! range plus a margin, joined by the runs that *must* be in it (the cursor's block, the blocks of a fold, the
//! anchor of a selection, as `pins`). `TextEdit` takes one contiguous slice, so a pin far from the view cannot be
//! included without taking every block in between, which is the whole note for a cursor at the top and a view at
//! the bottom. The rule proposed here (it replaces "the cursor block is pinned" of ADR-0035 where that would
//! stretch the slice): **the slice follows the view.** A pin joins the slice only when the blocks between it and
//! the slice are at most `max_gap` high (a few screens); a pin that is farther is reported in
//! [`Window::outside`] and is not in the slice. The editor then keeps the cursor and the selection in *note*
//! coordinates (a char of the note, the master), shows no caret while it is outside, and a typed key, a cursor
//! move or a paste first **jumps**: it scrolls the view to the cursor's block (`at_char(..).y`) and takes the window for
//! that view, before the key is applied to the slice. A scroll back to the cursor needs no jump, the pin joins
//! the slice when the gap gets small. Selecting all is virtual in the same way: the anchor and the end are pins
//! that are never joined, and copy, cut and typing work on the note's chars. [`Window`] converts bytes, chars and
//! lines between the note and the slice.

use crate::block_cuts::{Below, CutScan, LineFacts, Lookahead, State, TailCounts, ARROW, DIV, DOLLAR, PCT};
use crate::markdown::line_edit::Span;
use crate::markdown::{self, FenceMark};
use std::collections::HashMap;
use std::ops::Range;

/// The most blocks of a chunk; a chunk that grows past it is split in two.
const CHUNK_MAX: usize = 512;
/// The blocks in a chunk made by a table that is built, or by an edit that changes more than one chunk.
const CHUNK_FILL: usize = 256;

/// The name of a block that an edit does not change (EDIT-231): the caller keeps a measured layout and a height under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockId(u64);

#[cfg(test)]
impl BlockId {
    /// A name no block has.
    pub fn none() -> BlockId {
        BlockId(u64::MAX)
    }
}

/// What the estimate of a height needs of the fonts and the width (EDIT-233): the height of a row and how many chars a row holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub row_height: f32,
    pub chars_per_row: f32,
}

impl Default for Metrics {
    fn default() -> Self {
        Metrics { row_height: 20.0, chars_per_row: 80.0 }
    }
}

/// What the lines of a block hold that the openers and closers of the blocks around it ask for (EDIT-232): how many lines close a `$$`
/// formula, hold a `%%` or a `-->` outside fenced code, are a wrapper line outside fenced code, or are a code fence mark; what the first
/// wrapper line is (0 none, 1 opening, 2 closing); and which openers of the block found no closer ([`DOLLAR`] and the others).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    counts: [u32; 5],
    first_div: u8,
    dangling: u8,
}

impl Flags {
    fn add(&mut self, f: &LineFacts) {
        for (n, yes) in self.counts.iter_mut().zip([f.dollar, f.pct, f.arrow, f.div != 0, f.fence]) {
            *n += u32::from(yes);
        }
        if self.first_div == 0 {
            self.first_div = f.div;
        }
    }

    /// The kinds ([`DOLLAR`], ...) whose closers this block holds; a code fence mark is every kind that depends on fences.
    fn marks(&self) -> u8 {
        let c = |i: usize, bit: u8| if self.counts[i] > 0 { bit } else { 0 };
        c(0, DOLLAR) | c(1, PCT) | c(2, ARROW) | c(3, DIV) | c(4, PCT | ARROW | DIV)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Block {
    id: BlockId,
    bytes: usize,
    chars: usize,
    newlines: usize,
    state: State,
    flags: Flags,
    height: f32,
    measured: bool,
    /// moves whenever the block's text may have changed ([`NoteBlocks::edits`]): what a derived value of the block is kept by (EDIT-280)
    rev: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sums {
    blocks: usize,
    bytes: usize,
    chars: usize,
    newlines: usize,
    height: f64,
    unmeasured: usize,
    counts: [usize; 5],
    dangling: [usize; 4],
}

impl Sums {
    fn add(&mut self, b: &Block) {
        for i in 0..5 {
            self.counts[i] += b.flags.counts[i] as usize;
        }
        for (i, n) in self.dangling.iter_mut().enumerate() {
            *n += usize::from(b.flags.dangling >> i & 1);
        }
        self.blocks += 1;
        self.bytes += b.bytes;
        self.chars += b.chars;
        self.newlines += b.newlines;
        self.height += f64::from(b.height);
        self.unmeasured += usize::from(!b.measured);
    }

    fn add_sums(&mut self, o: &Sums) {
        for i in 0..5 {
            self.counts[i] += o.counts[i];
        }
        for i in 0..4 {
            self.dangling[i] += o.dangling[i];
        }
        self.blocks += o.blocks;
        self.bytes += o.bytes;
        self.chars += o.chars;
        self.newlines += o.newlines;
        self.height += o.height;
        self.unmeasured += o.unmeasured;
    }

    fn of(blocks: &[Block]) -> Sums {
        let mut s = Sums::default();
        blocks.iter().for_each(|b| s.add(b));
        s
    }
}

struct Chunk {
    serial: u32,
    blocks: Vec<Block>,
    sums: Sums,
}

/// The sum a lookup goes by.
#[derive(Clone, Copy)]
enum Count {
    Byte,
    Char,
    Line,
}

impl Count {
    fn of_sums(self, s: &Sums) -> usize {
        match self {
            Count::Byte => s.bytes,
            Count::Char => s.chars,
            Count::Line => s.newlines,
        }
    }

    fn of_block(self, b: &Block) -> usize {
        match self {
            Count::Byte => b.bytes,
            Count::Char => b.chars,
            Count::Line => b.newlines,
        }
    }
}

/// A block and where it starts, as a lookup answers (EDIT-231). `byte`, `char`, `line` and `y` are where the block starts; the lines that
/// start in a block are `line..line + newlines` (the last block has one line more, the one after the last line break).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub index: usize,
    pub id: BlockId,
    /// [`Block::rev`]: the same for a block whose text was not read again
    pub rev: u64,
    /// the note is an Excalidraw drawing whose front matter lies before this block: its `%%` lines are its own, it has no comment ([`crate::block_cuts::State::comments_off`])
    pub comments_off: bool,
    pub byte: usize,
    pub char: usize,
    pub line: usize,
    pub y: f32,
    pub bytes: usize,
    pub chars: usize,
    pub newlines: usize,
    pub height: f32,
    pub measured: bool,
}

/// What the cut rule read of the text, a block that is not in the table yet.
struct Raw {
    bytes: usize,
    chars: usize,
    newlines: usize,
    state: State,
    flags: Flags,
}

/// How many chars `s` has: the bytes that do not continue one.
fn chars_of(s: &str) -> usize {
    s.bytes().filter(|b| b & 0xC0 != 0x80).count()
}

/// Read `text` from the byte `from`, the start of a block with `state`, into blocks by the cut rule; `ahead` says whether an opener is
/// closed. At each cut `stop(cut, state)` says whether to stop there (the blocks before it are returned). Also the number of lines read.
fn read(text: &str, min: usize, from: usize, state: State, ahead: &mut Lookahead, mut stop: impl FnMut(usize, State) -> bool) -> (Vec<Raw>, usize) {
    let mut scan = CutScan::resume(min, text.len(), from, state);
    let mut out = Vec::new();
    let new_raw = |state| Raw { bytes: 0, chars: 0, newlines: 0, state, flags: Flags::default() };
    let mut cur = new_raw(state);
    let (mut offset, mut lines) = (from, 0);
    for line in text[from..].split('\n') {
        lines += 1;
        let before = scan.state();
        if scan.step(offset, line, false, ahead) {
            cur.flags.dangling = scan.ended_dangling();
            out.push(std::mem::replace(&mut cur, new_raw(before)));
            if stop(offset, before) {
                return (out, lines);
            }
        }
        cur.flags.add(&scan.facts());
        // the last piece of the text has no line break after it
        let br = usize::from(offset + line.len() < text.len());
        cur.bytes += line.len() + br;
        cur.chars += chars_of(line) + br;
        cur.newlines += br;
        offset += line.len() + 1;
    }
    cur.flags.dangling = scan.dangling();
    out.push(cur);
    (out, lines)
}

/// What the old blocks below the changed lines say to [`Lookahead`]: the facts of the block that starts where the reading is.
struct OldBelow<'a> {
    table: &'a NoteBlocks,
    /// the change of length of the text, and where the first old byte after the changed lines is
    delta: isize,
    min_old: usize,
    /// the first old block that starts at or after the last place asked: chunk, block, byte
    at: Option<(usize, usize, usize)>,
    last: usize,
}

impl Below for OldBelow<'_> {
    fn counts_at(&mut self, offset: usize) -> Option<TailCounts> {
        let old = usize::try_from(offset as isize - self.delta).ok().filter(|o| *o >= self.min_old)?;
        let chunks = &self.table.chunks;
        let (mut ci, mut bi, mut start) = match self.at.filter(|_| old >= self.last) {
            Some(at) => at,
            None => {
                let (ci, bi) = self.table.find(Count::Byte, old);
                (ci, bi, self.table.hit_at(ci, bi).byte)
            }
        };
        while start < old && ci < chunks.len() {
            start += chunks[ci].blocks[bi].bytes;
            bi += 1;
            if bi == chunks[ci].blocks.len() {
                (ci, bi) = (ci + 1, 0);
            }
        }
        (self.at, self.last) = (Some((ci, bi, start)), old);
        (start == old && ci < chunks.len()).then(|| self.table.tail_counts(ci, bi))
    }
}

/// Where the old blocks are while an edit reads: the chunk, the block in it, the byte where it starts.
struct Walk<'a> {
    chunks: &'a [Chunk],
    chunk: usize,
    block: usize,
    start: usize,
}

impl<'a> Walk<'a> {
    fn current(&self) -> Option<&'a Block> {
        self.chunks.get(self.chunk).map(|c| &c.blocks[self.block])
    }

    fn advance(&mut self) {
        if let Some(b) = self.current() {
            self.start += b.bytes;
            self.block += 1;
            if self.block == self.chunks[self.chunk].blocks.len() {
                (self.chunk, self.block) = (self.chunk + 1, 0);
            }
        }
    }
}

/// The lines changed by replacing `old_len` bytes at `at` of the old text with `new_len` bytes, given the new text: for a caller that
/// knows the byte range it changed, which saves the comparison of [`Span::between`] (a memcmp of the whole note). It looks at the
/// line of the change only. `at..at + new_len` must be a range of `new` that is on char boundaries.
pub fn span_of_edit(new: &str, at: usize, old_len: usize, new_len: usize) -> Span {
    let start = new[..at].rfind('\n').map_or(0, |i| i + 1);
    let to = at + new_len;
    let new_end = new[to..].find('\n').map_or(new.len(), |i| to + i);
    Span { start, old_end: new_end + old_len - new_len, new_end }
}

/// The work an edit did, for the tests of EDIT-232: lines read by the cut rule, blocks looked at, chunk sums added up by lookups.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub lines: usize,
    pub blocks: usize,
    pub chunks: usize,
}

/// The bytes an edit read again (EDIT-283): from the start of the first block it read to where the old and the new text agree again. What
/// lies before and after is the old text, and every derived value of it is kept; a derived value of the bytes themselves is made from the
/// blocks in them alone, because a block never cuts what a parser reads over several lines ([`crate::block_cuts`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditRegion {
    /// the bytes of the old text and of the new text (they start at the same byte)
    pub old: Range<usize>,
    pub new: Range<usize>,
    /// the line of the note the region starts at
    pub line: usize,
    /// the note is an Excalidraw drawing whose front matter lies before the region: it has no comment ([`crate::block_cuts::State::comments_off`])
    pub comments_off: bool,
}

/// The block table of a note (see the module).
pub struct NoteBlocks {
    chunks: Vec<Chunk>,
    min: usize,
    metrics: Metrics,
    next_id: u64,
    /// the last `rev` given to a block
    next_rev: u64,
    /// what the last edit read again, and how many edits there were since [`NoteBlocks::take_region`]
    region: Option<EditRegion>,
    edits_since: u32,
    next_serial: u32,
    /// the serial of the chunk that holds a block, to find a block by its name
    home: HashMap<BlockId, u32>,
    #[cfg(test)]
    pub work: std::cell::Cell<Work>,
}

impl NoteBlocks {
    /// The table of `text` with blocks of at least `min` bytes (the editor's format uses 2 000), read from its start.
    pub fn new(text: &str, min: usize, metrics: Metrics) -> Self {
        let mut table = NoteBlocks {
            chunks: Vec::new(),
            min,
            metrics,
            next_id: 0,
            next_rev: 0,
            region: None,
            edits_since: 0,
            next_serial: 0,
            home: HashMap::new(),
            #[cfg(test)]
            work: Default::default(),
        };
        let (raws, lines) = read(text, min, 0, State::default(), &mut Lookahead::new(text), |_, _| false);
        let blocks: Vec<Block> = raws.iter().map(|r| table.block_of(r, table.estimate(r.chars, r.newlines))).collect();
        table.chunks = table.chunked(blocks, CHUNK_FILL);
        #[cfg(test)]
        table.count(|w| w.lines += lines);
        let _ = lines;
        table
    }

    #[cfg(test)]
    fn count(&self, f: impl FnOnce(&mut Work)) {
        let mut w = self.work.get();
        f(&mut w);
        self.work.set(w);
    }

    fn fresh_id(&mut self) -> BlockId {
        self.next_id += 1;
        BlockId(self.next_id)
    }

    fn fresh_rev(&mut self) -> u64 {
        self.next_rev += 1;
        self.next_rev
    }

    fn block_of(&mut self, r: &Raw, height: f32) -> Block {
        let (id, rev) = (self.fresh_id(), self.fresh_rev());
        Block { id, bytes: r.bytes, chars: r.chars, newlines: r.newlines, state: r.state, flags: r.flags, height, measured: false, rev }
    }

    /// The bytes the one edit since the last call read again, and none when there were several (or none): the caller whose own copy of the
    /// text is the old one (the vault's index) makes its values of those bytes again and keeps the rest (EDIT-283).
    pub fn take_region(&mut self) -> Option<EditRegion> {
        let one = self.edits_since == 1;
        self.edits_since = 0;
        self.region.take().filter(|_| one)
    }

    /// How many blocks were read since the table was made: it moves at every edit that read a block again, and a derived value of the
    /// whole note is made again only when it has moved (EDIT-280).
    pub fn edits(&self) -> u64 {
        self.next_rev
    }

    /// The estimate of a block's height: its lines or the rows its chars fill, whichever is more, times the height of a row.
    fn estimate(&self, chars: usize, newlines: usize) -> f32 {
        let wrapped = (chars as f32 / self.metrics.chars_per_row.max(1.0)).ceil();
        wrapped.max(newlines.max(1) as f32) * self.metrics.row_height
    }

    /// `blocks` in chunks of at most `fill`, each named.
    fn chunked(&mut self, blocks: Vec<Block>, fill: usize) -> Vec<Chunk> {
        let mut chunks = Vec::with_capacity(blocks.len() / fill + 1);
        for part in blocks.chunks(fill) {
            self.next_serial += 1;
            let serial = self.next_serial;
            self.home.extend(part.iter().map(|b| (b.id, serial)));
            chunks.push(Chunk { serial, blocks: part.to_vec(), sums: Sums::of(part) });
        }
        chunks
    }

    // ---- the totals

    fn totals(&self) -> Sums {
        let mut s = Sums::default();
        self.chunks.iter().for_each(|c| s.add_sums(&c.sums));
        s
    }

    /// How many blocks the note has (at least one: an empty note is one empty block).
    pub fn block_count(&self) -> usize {
        self.totals().blocks
    }

    pub fn total_bytes(&self) -> usize {
        self.totals().bytes
    }

    pub fn total_chars(&self) -> usize {
        self.totals().chars
    }

    /// How many lines the note has: one more than its line breaks.
    pub fn total_lines(&self) -> usize {
        self.totals().newlines + 1
    }

    /// The height of all the blocks, measured or estimated.
    pub fn total_height(&self) -> f32 {
        self.totals().height as f32
    }

    // ---- lookups

    /// The chunk and the block in it that hold `at` of the sum `by`: the last block for a place past the end.
    fn find(&self, by: Count, at: usize) -> (usize, usize) {
        let last_chunk = self.chunks.len() - 1;
        let mut seen = 0;
        for (ci, chunk) in self.chunks.iter().enumerate() {
            #[cfg(test)]
            self.count(|w| w.chunks += 1);
            let here = by.of_sums(&chunk.sums);
            if at < seen + here || ci == last_chunk {
                for (bi, b) in chunk.blocks.iter().enumerate() {
                    let size = by.of_block(b);
                    if at < seen + size || (ci == last_chunk && bi + 1 == chunk.blocks.len()) {
                        return (ci, bi);
                    }
                    seen += size;
                }
            }
            seen += here;
        }
        (last_chunk, self.chunks[last_chunk].blocks.len() - 1)
    }

    /// The chunk and the block in it that hold the height `y` (the last for a `y` past the end, the first for one before it).
    fn find_y(&self, y: f32) -> (usize, usize) {
        let y = if y.is_nan() { 0.0 } else { f64::from(y) };
        let last_chunk = self.chunks.len() - 1;
        let mut seen = 0.0;
        for (ci, chunk) in self.chunks.iter().enumerate() {
            #[cfg(test)]
            self.count(|w| w.chunks += 1);
            if y < seen + chunk.sums.height || ci == last_chunk {
                for (bi, b) in chunk.blocks.iter().enumerate() {
                    let h = f64::from(b.height);
                    if y < seen + h || (ci == last_chunk && bi + 1 == chunk.blocks.len()) {
                        return (ci, bi);
                    }
                    seen += h;
                }
            }
            seen += chunk.sums.height;
        }
        (last_chunk, self.chunks[last_chunk].blocks.len() - 1)
    }

    fn hit_at(&self, chunk: usize, block: usize) -> Hit {
        let mut before = Sums::default();
        self.chunks[..chunk].iter().for_each(|c| before.add_sums(&c.sums));
        self.chunks[chunk].blocks[..block].iter().for_each(|b| before.add(b));
        Self::hit_of(&before, &self.chunks[chunk].blocks[block])
    }

    /// The hit of the block `b`, which starts where the blocks before it (`before`) end.
    fn hit_of(before: &Sums, b: &Block) -> Hit {
        Hit {
            index: before.blocks,
            id: b.id,
            rev: b.rev,
            comments_off: b.state.comments_off,
            byte: before.bytes,
            char: before.chars,
            line: before.newlines,
            y: before.height as f32,
            bytes: b.bytes,
            chars: b.chars,
            newlines: b.newlines,
            height: b.height,
            measured: b.measured,
        }
    }

    /// Every block in order, in one walk over the table (a lookup for each block would add up the chunks each time): what a value of the whole
    /// note that is kept per block is put together from (EDIT-280).
    pub fn each_block(&self, mut f: impl FnMut(&Hit)) {
        let mut before = Sums::default();
        for b in self.chunks.iter().flat_map(|c| &c.blocks) {
            f(&Self::hit_of(&before, b));
            before.add(b);
        }
    }

    /// The blocks that overlap the bytes `range`, in order (the last block for a range that reaches the end).
    pub fn blocks_in(&self, range: Range<usize>) -> Vec<Hit> {
        let mut out = Vec::new();
        let mut k = self.at_byte(range.start).index;
        while let Some(h) = self.block(k) {
            if h.byte >= range.end && !out.is_empty() {
                break;
            }
            out.push(h);
            k += 1;
        }
        out
    }

    /// The block that holds the byte `byte` (the last block for one past the end).
    pub fn at_byte(&self, byte: usize) -> Hit {
        let (c, b) = self.find(Count::Byte, byte);
        self.hit_at(c, b)
    }

    /// The block that holds the char `char` of the note.
    pub fn at_char(&self, char: usize) -> Hit {
        let (c, b) = self.find(Count::Char, char);
        self.hit_at(c, b)
    }

    /// The block in which the line `line` (from 0) starts.
    pub fn at_line(&self, line: usize) -> Hit {
        let (c, b) = self.find(Count::Line, line);
        self.hit_at(c, b)
    }

    /// The block that holds the height `y` from the top of the note.
    pub fn at_y(&self, y: f32) -> Hit {
        let (c, b) = self.find_y(y);
        self.hit_at(c, b)
    }

    /// The block number `index`.
    pub fn block(&self, index: usize) -> Option<Hit> {
        let mut seen = 0;
        for (ci, chunk) in self.chunks.iter().enumerate() {
            if index < seen + chunk.blocks.len() {
                return Some(self.hit_at(ci, index - seen));
            }
            seen += chunk.blocks.len();
        }
        None
    }

    /// The block with this name, if an edit has not removed it.
    pub fn by_id(&self, id: BlockId) -> Option<Hit> {
        let serial = *self.home.get(&id)?;
        let ci = self.chunks.iter().position(|c| c.serial == serial)?;
        let bi = self.chunks[ci].blocks.iter().position(|b| b.id == id)?;
        Some(self.hit_at(ci, bi))
    }

    /// The top of block `index`, the height of the note for the block after the last.
    fn y_of(&self, index: usize) -> f32 {
        self.block(index).map_or_else(|| self.total_height(), |h| h.y)
    }

    /// The smallest run of blocks that holds all of the line ranges (a fold's hidden lines, a callout, a table): the caller makes it one unit by
    /// passing it to [`NoteBlocks::window`] as a pin. `None` when every range is empty.
    pub fn cover_lines(&self, lines: &[Range<usize>]) -> Option<Range<usize>> {
        let runs = lines.iter().filter(|r| r.start < r.end).map(|r| self.at_line(r.start).index..self.at_line(r.end - 1).index + 1);
        runs.reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
    }

    /// What the blocks from `(chunk, block)` to the end hold of closers.
    fn tail_counts(&self, chunk: usize, block: usize) -> TailCounts {
        let mut before = Sums::default();
        self.chunks[..chunk].iter().for_each(|c| before.add_sums(&c.sums));
        self.chunks[chunk].blocks[..block].iter().for_each(|b| before.add(b));
        let all = self.totals();
        let div_first = self.chunks[chunk..].iter().enumerate().find_map(|(k, c)| {
            if k > 0 && c.sums.counts[3] == 0 {
                return None;
            }
            c.blocks[if k == 0 { block } else { 0 }..].iter().map(|b| b.flags.first_div).find(|d| *d != 0)
        });
        TailCounts { dollar: all.counts[0] > before.counts[0], pct: all.counts[1] > before.counts[1], arrow: all.counts[2] > before.counts[2], div_first: div_first.unwrap_or(0) }
    }

    /// The last block before `(chunk, block)` that holds an opener of the kind `bit` ([`DOLLAR`], ...) that found no closer.
    fn last_dangling_before(&self, chunk: usize, block: usize, bit: u8) -> Option<(usize, usize)> {
        let i = bit.trailing_zeros() as usize;
        for ci in (0..=chunk).rev() {
            let c = &self.chunks[ci];
            let upto = if ci == chunk { block } else { c.blocks.len() };
            if c.sums.dangling[i] == 0 {
                continue;
            }
            if let Some(bi) = c.blocks[..upto].iter().rposition(|b| b.flags.dangling & bit != 0) {
                return Some((ci, bi));
            }
        }
        None
    }

    /// The first block before `(chunk, block)` that holds an opener of the kind `bit` ([`PCT`] or [`ARROW`]) that found no closer. A comment opener with no closer
    /// is text (#1461), so there may be several of them in a note (every `<!--` below the last `-->`); a closer typed below them all pairs with the
    /// first, which then holds everything down to it (the openers between are inside that comment), so the read starts there, not at the nearest. (For
    /// `$$` and a wrapper the nearest is the one that changes: a `$$` line below another closes it.)
    fn first_dangling_before(&self, chunk: usize, block: usize, bit: u8) -> Option<(usize, usize)> {
        let i = bit.trailing_zeros() as usize;
        for (ci, c) in self.chunks.iter().enumerate().take(chunk + 1) {
            let upto = if ci == chunk { block } else { c.blocks.len() };
            if c.sums.dangling[i] == 0 {
                continue;
            }
            if let Some(bi) = c.blocks[..upto].iter().position(|b| b.flags.dangling & bit != 0) {
                return Some((ci, bi));
            }
        }
        None
    }

    /// The kinds of closer the changed lines may add or take away, from the new text of them and the old blocks they touch: a code
    /// fence mark can turn text into code and the reverse, which changes what is a closer after it.
    fn marks_of_edit(&self, new: &str, span: &Span, base: (usize, usize)) -> u8 {
        let mut marks = 0;
        for line in new[span.start..span.new_end].split('\n') {
            let plain = line.strip_suffix('\r').unwrap_or(line);
            let t = plain.trim();
            let fence = FenceMark::open(plain).is_some() || (t.len() >= 3 && (t.bytes().all(|b| b == b'`') || t.bytes().all(|b| b == b'~')));
            let bit = |yes: bool, b: u8| if yes { b } else { 0 };
            marks |= bit(markdown::closes_display(plain).is_some(), DOLLAR) | bit(plain.contains("%%"), PCT) | bit(plain.contains("-->"), ARROW);
            marks |= bit(plain.contains('<') && (markdown::align_close_line(plain) || markdown::align_open_line(plain).is_some()), DIV);
            marks |= bit(fence, PCT | ARROW | DIV);
        }
        let mut walk = Walk { chunks: &self.chunks, chunk: base.0, block: base.1, start: self.hit_at(base.0, base.1).byte };
        while let Some(b) = walk.current().filter(|_| walk.start <= span.old_end) {
            marks |= b.flags.marks();
            walk.advance();
        }
        marks
    }

    // ---- an edit

    /// Update the table for the new text `new` of a note whose text was `old`: finds the changed lines with [`Span::between`] (a comparison
    /// of both texts) and reads those blocks again. Returns whether the texts differ.
    pub fn edit(&mut self, old: &str, new: &str) -> bool {
        let Some(span) = Span::between(old, new) else { return false };
        self.edit_span(new, &span);
        true
    }

    /// Update the table for `new`, the old text with the whole lines of `span` replaced (see [`span_of_edit`]).
    pub fn edit_span(&mut self, new: &str, span: &Span) {
        debug_assert_eq!(self.total_bytes() as isize + span.delta(), new.len() as isize, "the span is not the change from the text of the table");
        let delta = span.delta();
        // the block that holds the line before the changed lines: the cut before the first changed line may be gone
        let base = self.find(Count::Byte, span.start.saturating_sub(1));
        // an opener above that found no closer may find one now (or lose it), when the changed lines have, or had, a closer: read from it
        let marks = self.marks_of_edit(new, span, base);
        let (c0, b0) = [DOLLAR, PCT, ARROW, DIV]
            .into_iter()
            .filter(|bit| marks & bit != 0)
            .filter_map(|bit| if bit & (PCT | ARROW) != 0 { self.first_dangling_before(base.0, base.1, bit) } else { self.last_dangling_before(base.0, base.1, bit) })
            .fold(base, |a, b| a.min(b));
        let first = self.hit_at(c0, b0);
        let old_first = self.chunks[c0].blocks[b0];
        let mut walk = Walk { chunks: &self.chunks, chunk: c0, block: b0, start: first.byte };
        let mut visited = 0;
        // the blocks the changed lines touch (the first one always), then the old cuts that follow them
        let mut touched = Vec::new();
        while let Some(b) = walk.current().filter(|_| visited == 0 || walk.start <= span.old_end) {
            touched.push((walk.start, *b));
            walk.advance();
            visited += 1;
        }
        let mut resynced = false;
        let mut below = OldBelow { table: &*self, delta, min_old: span.old_end + 1, at: None, last: 0 };
        let mut ahead = Lookahead::with_below(new, &mut below);
        let (raws, lines) = read(new, self.min, first.byte, old_first.state, &mut ahead, |cut, state| {
            while let Some(b) = walk.current() {
                let at = (walk.start as isize + delta) as usize;
                if at < cut {
                    walk.advance();
                    visited += 1;
                } else {
                    resynced = at == cut && b.state == state;
                    return resynced;
                }
            }
            false
        });
        // when the cuts never agreed again, the blocks to the end are replaced
        let to = if resynced { (walk.chunk, walk.block) } else { (self.chunks.len(), 0) };
        let blocks = self.rebuild(&touched, first.byte, span.start, &raws);
        let read: usize = raws.iter().map(|r| r.bytes).sum();
        self.edits_since += 1;
        self.region = Some(EditRegion { old: first.byte..(first.byte + read).saturating_add_signed(-delta), new: first.byte..first.byte + read, line: first.line, comments_off: old_first.state.comments_off });
        #[cfg(test)]
        self.count(|w| {
            w.lines += lines;
            w.blocks += visited + blocks.len();
        });
        let _ = (lines, resynced);
        self.splice((c0, b0), to, blocks);
    }

    /// The blocks that replace the `touched` ones (with the bytes where they start) of an edit, read from `from`: a new block that starts
    /// where an old one did in the text before the changed lines (`before`) is that block changed in place, it keeps its name and its
    /// height changed by the estimate of the rows it gained or lost; the others are new.
    fn rebuild(&mut self, touched: &[(usize, Block)], from: usize, before: usize, raws: &[Raw]) -> Vec<Block> {
        let mut blocks = Vec::with_capacity(raws.len());
        let mut start = from;
        for r in raws {
            let estimate = self.estimate(r.chars, r.newlines);
            let same = touched.iter().find(|(at, _)| *at == start && start <= before).map(|(_, b)| *b);
            blocks.push(match same {
                Some(old) => {
                    let was = self.estimate(old.chars, old.newlines);
                    let height = (old.height + estimate - was).max(self.metrics.row_height);
                    Block { id: old.id, bytes: r.bytes, chars: r.chars, newlines: r.newlines, state: r.state, flags: r.flags, height, measured: false, rev: self.fresh_rev() }
                }
                None => self.block_of(r, estimate),
            });
            start += r.bytes;
        }
        blocks
    }

    /// Replace the blocks from `from` to `to` (the first one kept, `(chunks, 0)` for the end) with `new`.
    fn splice(&mut self, from: (usize, usize), to: (usize, usize), new: Vec<Block>) {
        let (ca, ba) = from;
        // an end at the start of a chunk is the end of the chunk before
        let (cb, bb) = if to.1 == 0 && to.0 > ca { (to.0 - 1, self.chunks[to.0 - 1].blocks.len()) } else { to };
        for ci in ca..=cb {
            let chunk = &self.chunks[ci];
            let (lo, hi) = (if ci == ca { ba } else { 0 }, if ci == cb { bb } else { chunk.blocks.len() });
            for b in &chunk.blocks[lo..hi] {
                self.home.remove(&b.id);
            }
        }
        if ca == cb {
            let serial = self.chunks[ca].serial;
            self.home.extend(new.iter().map(|b| (b.id, serial)));
            self.chunks[ca].blocks.splice(ba..bb, new).for_each(drop);
            self.settle(ca);
            return;
        }
        let drained: Vec<Chunk> = self.chunks.drain(ca..=cb).collect();
        let tail = drained.last().map_or(0, |c| c.blocks.len());
        let mut all: Vec<Block> = drained.iter().flat_map(|c| c.blocks.iter().copied()).collect();
        let lo = ba;
        let hi = all.len() - tail + bb;
        all.splice(lo..hi, new).for_each(drop);
        let fill = if all.len() <= CHUNK_MAX { all.len() } else { CHUNK_FILL };
        let pieces = self.chunked(all, fill);
        self.chunks.splice(ca..ca, pieces).for_each(drop);
    }

    /// Add up chunk `ci` again; drop it when it is empty, split it in two when it is too long.
    fn settle(&mut self, ci: usize) {
        let chunk = &mut self.chunks[ci];
        if chunk.blocks.is_empty() {
            self.chunks.remove(ci);
        } else if chunk.blocks.len() > CHUNK_MAX {
            let rest = chunk.blocks.split_off(chunk.blocks.len() / 2);
            chunk.sums = Sums::of(&chunk.blocks);
            self.next_serial += 1;
            let serial = self.next_serial;
            self.home.extend(rest.iter().map(|b| (b.id, serial)));
            let sums = Sums::of(&rest);
            self.chunks.insert(ci + 1, Chunk { serial, blocks: rest, sums });
        } else {
            chunk.sums = Sums::of(&chunk.blocks);
        }
    }

    // ---- heights

    /// The metrics the estimates of new and edited blocks are made with (the fonts or the wrap width changed); blocks that are in the
    /// table keep their heights (see [`NoteBlocks::invalidate_heights`]).
    pub fn set_metrics(&mut self, metrics: Metrics) {
        self.metrics = metrics;
    }

    /// The editor laid the block `id` out and it is `height` high. Returns whether the block is still in the table (an edit may have
    /// removed it) and the height is a number.
    pub fn set_height(&mut self, id: BlockId, height: f32) -> bool {
        let Some(serial) = self.home.get(&id).copied() else { return false };
        let Some(ci) = self.chunks.iter().position(|c| c.serial == serial) else { return false };
        let Some(b) = self.chunks[ci].blocks.iter_mut().find(|b| b.id == id) else { return false };
        if !height.is_finite() {
            return false;
        }
        (b.height, b.measured) = (height.max(0.0), true);
        self.chunks[ci].sums = Sums::of(&self.chunks[ci].blocks);
        true
    }

    /// The width or the fonts changed: every block is unmeasured again and keeps its height times `ratio` (new width over old, or
    /// whatever the caller knows) as the estimate.
    pub fn invalidate_heights(&mut self, ratio: f32) {
        let ratio = if ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 };
        for chunk in &mut self.chunks {
            for b in &mut chunk.blocks {
                (b.height, b.measured) = (b.height * ratio, false);
            }
            chunk.sums = Sums::of(&chunk.blocks);
        }
    }

    /// How many blocks are not measured.
    pub fn unmeasured(&self) -> usize {
        self.totals().unmeasured
    }

    /// Whether every block has been measured: the scroll bar is exact.
    pub fn all_measured(&self) -> bool {
        self.totals().unmeasured == 0
    }

    /// The block that is not measured and nearest to the height `near` (the view): the background pass measures it next. `None` when every
    /// block is measured.
    pub fn next_unmeasured(&self, near: f32) -> Option<Hit> {
        if self.all_measured() {
            return None;
        }
        let (c, b) = self.find_y(near);
        let ahead = self.unmeasured_from(c, b, true).map(|(c, b)| self.hit_at(c, b));
        let behind = if b > 0 { Some((c, b - 1)) } else { c.checked_sub(1).map(|p| (p, self.chunks[p].blocks.len() - 1)) };
        let behind = behind.and_then(|(c, b)| self.unmeasured_from(c, b, false)).map(|(c, b)| self.hit_at(c, b));
        let near = f64::from(if near.is_nan() { 0.0 } else { near });
        let distance = |h: &Hit, above: bool| if above { (near - f64::from(h.y + h.height)).max(0.0) } else { (f64::from(h.y) - near).max(0.0) };
        match (ahead, behind) {
            (Some(a), Some(b)) => Some(if distance(&b, true) < distance(&a, false) { b } else { a }),
            (a, b) => a.or(b),
        }
    }

    /// The first block that is not measured from `(chunk, block)` on, forward or backward (that block included), skipping chunks without one.
    fn unmeasured_from(&self, chunk: usize, block: usize, forward: bool) -> Option<(usize, usize)> {
        let mut ci = chunk;
        let mut bi = block;
        loop {
            let c = &self.chunks[ci];
            if c.sums.unmeasured > 0 {
                let found = if forward { (bi..c.blocks.len()).find(|&i| !c.blocks[i].measured) } else { (0..=bi).rev().find(|&i| !c.blocks[i].measured) };
                if let Some(i) = found {
                    return Some((ci, i));
                }
            }
            if forward {
                ci += 1;
                bi = 0;
                if ci == self.chunks.len() {
                    return None;
                }
            } else {
                ci = ci.checked_sub(1)?;
                bi = self.chunks[ci].blocks.len() - 1;
            }
        }
    }

    // ---- the window

    /// The run of blocks for the view `view` (heights from the top of the note) and `margin` above and below it, with the runs of `pins`
    /// (block ranges that must be in the slice: the cursor's block, a fold) that are at most `max_gap` high away from it; the
    /// others are in [`Window::outside`] (see the module for the rule).
    pub fn window(&self, view: Range<f32>, margin: f32, pins: &[Range<usize>], max_gap: f32) -> Window {
        let n = self.block_count();
        let (top, bottom) = (view.start.min(view.end) - margin.max(0.0), view.start.max(view.end) + margin.max(0.0));
        let (mut first, mut end) = (self.at_y(top).index, self.at_y(bottom).index + 1);
        let mut pending: Vec<Range<usize>> = pins.iter().filter(|p| p.start < p.end && p.start < n).map(|p| p.start..p.end.min(n)).collect();
        // a pin that joins can bring another one within reach
        loop {
            let before = pending.len();
            pending.retain(|run| !self.attach(run, &mut first, &mut end, max_gap));
            if pending.len() == before {
                break;
            }
        }
        pending.sort_by_key(|r| (r.start, r.end));
        self.window_of(first, end, pending)
    }

    /// The slice of the blocks `first..end` (a run the caller kept from an earlier frame), with `outside` as its far pins.
    pub fn window_of(&self, first: usize, end: usize, outside: Vec<Range<usize>>) -> Window {
        let (first, end) = (first.min(self.block_count().saturating_sub(1)), end.clamp(first.min(self.block_count()) + 1, self.block_count().max(1)));
        let (a, z) = (self.block(first).unwrap_or_else(|| self.at_y(0.0)), self.block(end));
        let (byte_end, char_end, line_end) = z.map_or((self.total_bytes(), self.total_chars(), self.total_lines()), |h| (h.byte, h.char, h.line));
        let bottom = z.map_or_else(|| self.total_height(), |h| h.y);
        Window { first, end, byte: a.byte, byte_end, char: a.char, char_end, line: a.line, line_end, top: a.y, bottom, below: self.total_height() - bottom, outside, to_end: z.is_none() }
    }

    /// Whether `run` joins the slice `first..end` (and widens it): it overlaps it, or the blocks between are at most `max_gap` high.
    fn attach(&self, run: &Range<usize>, first: &mut usize, end: &mut usize, max_gap: f32) -> bool {
        let gap = if run.start < *end && run.end > *first {
            0.0
        } else if run.end <= *first {
            self.y_of(*first) - self.y_of(run.end)
        } else {
            self.y_of(run.start) - self.y_of(*end)
        };
        if gap > max_gap {
            return false;
        }
        (*first, *end) = ((*first).min(run.start), (*end).max(run.end));
        true
    }

    // ---- for the tests

    /// What each block holds, to compare tables.
    #[cfg(test)]
    pub fn shape(&self) -> Vec<(usize, usize, usize, State, Flags)> {
        self.chunks.iter().flat_map(|c| c.blocks.iter().map(|b| (b.bytes, b.chars, b.newlines, b.state, b.flags))).collect()
    }

    pub fn ids(&self) -> Vec<BlockId> {
        self.chunks.iter().flat_map(|c| c.blocks.iter().map(|b| b.id)).collect()
    }

    #[cfg(test)]
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    #[cfg(test)]
    pub fn reset_work(&self) {
        self.work.set(Work::default());
    }
}

/// A slice of the note: the blocks `first..end`, as [`NoteBlocks::window`] makes it. The slice is the text `byte..byte_end` of the note;
/// the conversions turn a place of the note into one of the slice and back (EDIT-235).
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub first: usize,
    pub end: usize,
    /// where the slice starts in the note and where it ends (exclusive), in bytes, chars and lines
    pub byte: usize,
    pub byte_end: usize,
    pub char: usize,
    pub char_end: usize,
    pub line: usize,
    pub line_end: usize,
    /// the height of the blocks above the slice, and of the blocks below it: the space the editor leaves for them
    pub top: f32,
    pub below: f32,
    /// the height at which the slice ends
    pub bottom: f32,
    /// the pins that are too far from the view to be in the slice, in order
    pub outside: Vec<Range<usize>>,
    to_end: bool,
}

impl Window {
    /// Whether the slice ends the note (and so holds its last char's end).
    pub fn reaches_end(&self) -> bool {
        self.to_end
    }

    /// Whether the slice starts the note.
    pub fn reaches_start(&self) -> bool {
        self.first == 0
    }

    #[cfg(test)]
    /// The bytes of the note that the slice holds, to cut its text from the note's.
    pub fn bytes(&self) -> Range<usize> {
        self.byte..self.byte_end
    }

    /// Whether the slice holds the place `at` of a range `from..to` of the note: its end counts only when the slice ends the note.
    fn holds(&self, at: usize, from: usize, to: usize) -> bool {
        at >= from && (at < to || (at == to && self.to_end))
    }

    #[cfg(test)]
    pub fn contains_byte(&self, byte: usize) -> bool {
        self.holds(byte, self.byte, self.byte_end)
    }

    #[cfg(test)]
    /// The place in the slice of the byte `byte` of the note; `None` when the slice does not hold it.
    pub fn to_slice_byte(&self, byte: usize) -> Option<usize> {
        self.contains_byte(byte).then(|| byte - self.byte)
    }

    #[cfg(test)]
    /// The byte of the note of the byte `slice` of the slice (one past the slice's end is its end).
    pub fn to_note_byte(&self, slice: usize) -> usize {
        self.byte + slice.min(self.byte_end - self.byte)
    }

    pub fn to_slice_char(&self, char: usize) -> Option<usize> {
        self.holds(char, self.char, self.char_end).then(|| char - self.char)
    }

    #[cfg(test)]
    pub fn to_note_char(&self, slice: usize) -> usize {
        self.char + slice.min(self.char_end - self.char)
    }

    #[cfg(test)]
    pub fn to_slice_line(&self, line: usize) -> Option<usize> {
        (line >= self.line && line < self.line_end).then(|| line - self.line)
    }

    #[cfg(test)]
    pub fn to_note_line(&self, slice: usize) -> usize {
        self.line + slice.min(self.line_end.saturating_sub(self.line + 1))
    }
}
