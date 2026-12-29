//! What the editor works out of the text, kept per block of the note's block table (EDIT-280, EDIT-281, ADR-0035 step 3, #399).
//!
//! One mechanism for "derived per block" ([`BlockMemo`]): a value is worked out from the text of one block, kept under the block's name and
//! its `rev` (which moves when an edit reads the block again, [`crate::note_blocks::NoteBlocks::edits`]), and put back in the note's
//! coordinates by adding the block's start. A block is a unit that never cuts a fence, a formula, a comment or the lines of a table
//! ([`crate::block_cuts`]), so what the parsers find in the whole note is what they find in its blocks one by one (the tests compare both with
//! random edits). A key therefore reads again the blocks the edit changed and nothing else; a value that is asked for a part of the note
//! (the links of the window) reads the blocks of that part only; a value of the whole note (the footnotes that are defined) is put together from
//! the blocks and made again only when the table moved.

use crate::lists::WebLink;
use crate::markdown::{self, HeadingState, LinkSpan};
use crate::note_blocks::{BlockId, Hit, NoteBlocks};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// The text of the block `h` (empty when the table is not of this text).
pub(super) fn block_text<'a>(text: &'a str, h: &Hit) -> &'a str {
    text.get(h.byte..h.byte + h.bytes).unwrap_or("")
}

/// A value per block: made from the block's text by the function given to [`BlockMemo::get`], kept while the block's `rev` and the `stamp`
/// (whatever else the value depends on, such as the vault's names) are the same.
pub(super) struct BlockMemo<T> {
    map: HashMap<BlockId, (u64, u64, Arc<T>)>,
    /// how many values were made, for the tests that count the work
    made: usize,
}

impl<T> Default for BlockMemo<T> {
    fn default() -> Self {
        BlockMemo { map: HashMap::new(), made: 0 }
    }
}

impl<T> BlockMemo<T> {
    pub fn get(&mut self, h: &Hit, stamp: u64, text: &str, make: impl FnOnce(&str) -> T) -> Arc<T> {
        if let Some((rev, st, v)) = self.map.get(&h.id) {
            if *rev == h.rev && *st == stamp ^ u64::from(h.comments_off) << 63 {
                return v.clone();
            }
        }
        self.made += 1;
        let v = {
            let _off = markdown::comments::Off::set(h.comments_off);
            Arc::new(make(block_text(text, h)))
        };
        self.map.insert(h.id, (h.rev, stamp ^ u64::from(h.comments_off) << 63, v.clone()));
        v
    }

    /// Forget the values of blocks the table has not any more (when they have grown to twice the table).
    fn prune(&mut self, live: &dyn Fn() -> HashSet<BlockId>, blocks: usize) {
        if self.map.len() > 2 * blocks + 64 {
            let live = live();
            self.map.retain(|id, _| live.contains(id));
        }
    }
}

/// What the editor reads of the text of one block whatever the frame asks for, found together (EDIT-281, EDIT-290): one value and one lookup
/// per block, so that the note's answers are put together in one walk of the table. Lines are those of the block.
#[derive(Default)]
struct Facts {
    defined: HashSet<String>,
    /// the levels of the headings, in order
    levels: Vec<usize>,
    carousels: Vec<crate::carousel::Carousel>,
    /// the deepest quote level of the lines
    quote: usize,
    tables: Vec<crate::table::Block>,
    queries: Vec<crate::query_block::Block>,
    diagrams: Vec<crate::mermaid::blocks::Block>,
}

impl Facts {
    /// What `text`, the block, holds. `first`: it is the first block of the note (the front matter is in it).
    fn of(text: &str, first: bool) -> Facts {
        Facts {
            defined: markdown::find_footnotes(text).defined(),
            levels: markdown::find_headings(text).into_iter().map(|(_, level, _)| level).collect(),
            carousels: crate::carousel::scan(text),
            quote: super::quote_ui::deepest(text),
            tables: if text.contains('|') { crate::table::find_tables_in(text, first) } else { Vec::new() },
            queries: crate::query_block::find(text),
            diagrams: crate::mermaid::blocks::find(text),
        }
    }
}

/// What the whole note holds of what [`Facts`] finds, put together from its blocks, in the lines of the note.
#[derive(Default)]
pub(super) struct Summary {
    /// the lines of the front matter (the numbers of the gutter start after them, EDIT-334)
    pub front: usize,
    pub defined: Arc<HashSet<String>>,
    pub carousels: Arc<Vec<crate::carousel::Carousel>>,
    /// which levels (1 to 6) the headings have
    pub levels: [bool; 7],
    pub quote: usize,
    pub tables: Arc<Vec<crate::table::Block>>,
    pub queries: Arc<Vec<crate::query_block::Block>>,
    pub diagrams: Arc<Vec<crate::mermaid::blocks::Block>>,
    /// the headings open where every [`CHECKPOINT`]th block starts, for [`Derived::heading_state`]
    checkpoints: Vec<HeadingState>,
}

/// Every how many blocks the summary keeps the headings that are open there.
const CHECKPOINT: usize = 16;

/// The values the editor keeps per block of its note.
#[derive(Default)]
pub(super) struct Derived {
    links: BlockMemo<Vec<(LinkSpan, bool)>>,
    web: BlockMemo<Vec<WebLink>>,
    facts: BlockMemo<Facts>,
    /// the note's, for the table at `edits` with that many blocks
    summary: Option<((u64, usize), Arc<Summary>)>,
}

fn moved(r: &Range<usize>, by: usize) -> Range<usize> {
    r.start + by..r.end + by
}

impl Derived {
    fn prune(&mut self, blocks: &NoteBlocks) {
        let (live, n) = (|| blocks.ids().into_iter().collect::<HashSet<_>>(), blocks.block_count());
        self.links.prune(&live, n);
        self.web.prune(&live, n);
        self.facts.prune(&live, n);
    }

    /// The links of the blocks that overlap the bytes `range` of `text`, in the coordinates of the note, and whether each names something that
    /// exists (`exists`; `stamp` says what that depends on, the vault's names). Each block's links are found and resolved once while the block
    /// is not read again and the stamp is the same.
    pub fn links(&mut self, blocks: &NoteBlocks, text: &str, range: Range<usize>, stamp: u64, exists: &dyn Fn(&str) -> bool) -> Vec<(LinkSpan, bool)> {
        self.prune(blocks);
        let mut out = Vec::new();
        for h in blocks.blocks_in(range) {
            let here = self.links.get(&h, stamp, text, |t| markdown::find_links(t).into_iter().map(|l| (exists(&l.target), l)).map(|(ok, l)| (l, ok)).collect());
            out.extend(here.iter().map(|(l, ok)| (LinkSpan { range: moved(&l.range, h.byte), target_range: moved(&l.target_range, h.byte), ..l.clone() }, *ok)));
        }
        out
    }

    /// The web links of the blocks that overlap `range`, in the coordinates of the note.
    pub fn web_links(&mut self, blocks: &NoteBlocks, text: &str, range: Range<usize>) -> Vec<WebLink> {
        self.prune(blocks);
        let mut out = Vec::new();
        for h in blocks.blocks_in(range) {
            let here = self.web.get(&h, 0, text, crate::link_preview::links_in);
            out.extend(here.iter().map(|w| WebLink { range: moved(&w.range, h.byte), label_range: moved(&w.label_range, h.byte), ..w.clone() }));
        }
        out
    }

    /// What the whole note holds of the footnotes it defines, its carousels, heading levels, quote levels, tables, query blocks and diagrams:
    /// put together from its blocks in one walk, and made again only when the table read a block again (and then the facts of the blocks it
    /// read again are found again, no other).
    pub fn summary(&mut self, blocks: &NoteBlocks, text: &str) -> Arc<Summary> {
        let key = (blocks.edits(), blocks.block_count());
        if let Some((k, s)) = &self.summary {
            if *k == key {
                return s.clone();
            }
        }
        self.prune(blocks);
        let (mut defined, mut cars, mut tables, mut queries, mut diagrams) = (HashSet::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut levels, mut quote) = ([false; 7], 0);
        let (mut open, mut checkpoints) = (HeadingState::default(), Vec::new());
        let memo = &mut self.facts;
        blocks.each_block(|h| {
            let f = memo.get(h, u64::from(h.index == 0), text, |t| Facts::of(t, h.index == 0));
            if h.index % CHECKPOINT == 0 {
                checkpoints.push(open.clone());
            }
            open.go_on(f.levels.iter().copied());
            defined.extend(f.defined.iter().cloned());
            f.levels.iter().for_each(|l| levels[*l] = true);
            quote = quote.max(f.quote);
            for c in &f.carousels {
                let mut c = c.clone();
                c.lines = moved(&c.lines, h.line);
                c.slides.iter_mut().for_each(|s| s.line += h.line);
                cars.push(c);
            }
            tables.extend(f.tables.iter().map(|t| crate::table::Block { lines: moved(&t.lines, h.line), ..t.clone() }));
            queries.extend(f.queries.iter().map(|q| crate::query_block::Block { lines: moved(&q.lines, h.line), ..q.clone() }));
            diagrams.extend(f.diagrams.iter().map(|d| crate::mermaid::blocks::Block { lines: moved(&d.lines, h.line), ..d.clone() }));
        });
        let s = Arc::new(Summary {
            front: markdown::front_matter_lines(text),
            defined: Arc::new(defined),
            carousels: Arc::new(cars),
            levels,
            quote,
            tables: Arc::new(tables),
            queries: Arc::new(queries),
            diagrams: Arc::new(diagrams),
            checkpoints,
        });
        self.summary = Some((key, s.clone()));
        s
    }

    /// The headings that are open where the block number `first` starts (the numbers of the headings of a slice go on from them): from the
    /// checkpoint before it, so that asking for each block in turn (the background pass) reads a few blocks each, not all before it.
    pub fn heading_state(&mut self, blocks: &NoteBlocks, text: &str, first: usize) -> HeadingState {
        let summary = self.summary(blocks, text);
        let mut state = summary.checkpoints.get(first / CHECKPOINT).cloned().unwrap_or_default();
        let memo = &mut self.facts;
        for h in (first / CHECKPOINT * CHECKPOINT..first).filter_map(|i| blocks.block(i)) {
            state.go_on(memo.get(&h, u64::from(h.index == 0), text, |t| Facts::of(t, h.index == 0)).levels.iter().copied());
        }
        state
    }

    /// How many values were made, by kind: links, web links, the facts of blocks (the tests that count the work, EDIT-281).
    #[cfg(test)]
    pub fn made(&self) -> [usize; 3] {
        [self.links.made, self.web.made, self.facts.made]
    }
}
