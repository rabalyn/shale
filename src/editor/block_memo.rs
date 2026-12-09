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

/// The values the editor keeps per block of its note.
#[derive(Default)]
pub(super) struct Derived {
    links: BlockMemo<Vec<(LinkSpan, bool)>>,
    web: BlockMemo<Vec<WebLink>>,
    defined: BlockMemo<HashSet<String>>,
    heads: BlockMemo<Vec<usize>>,
    carousels: BlockMemo<Vec<crate::carousel::Carousel>>,
    /// the carousels of the note, for the table at `edits`
    carousels_all: Option<(u64, usize, Arc<Vec<crate::carousel::Carousel>>)>,
    /// the footnotes the note defines, for the table at `edits` blocks read
    defined_all: Option<(u64, usize, Arc<HashSet<String>>)>,
    /// the headings open where the block `index` starts, for the table at `edits`
    head_state: Option<(u64, usize, HeadingState)>,
    /// which levels of headings the note has, for the table at `edits`
    levels_all: Option<(u64, usize, [bool; 7])>,
}

fn moved(r: &Range<usize>, by: usize) -> Range<usize> {
    r.start + by..r.end + by
}

impl Derived {
    fn prune(&mut self, blocks: &NoteBlocks) {
        let (live, n) = (|| blocks.ids().into_iter().collect::<HashSet<_>>(), blocks.block_count());
        self.links.prune(&live, n);
        self.web.prune(&live, n);
        self.defined.prune(&live, n);
        self.heads.prune(&live, n);
        self.carousels.prune(&live, n);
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
            let here = self.web.get(&h, 0, text, crate::lists::find_web_links);
            out.extend(here.iter().map(|w| WebLink { range: moved(&w.range, h.byte), label_range: moved(&w.label_range, h.byte), ..w.clone() }));
        }
        out
    }

    /// The labels of the footnotes the note defines: put together from its blocks, and made again only when the table read a block again.
    pub fn defined(&mut self, blocks: &NoteBlocks, text: &str) -> Arc<HashSet<String>> {
        let key = (blocks.edits(), blocks.block_count());
        if let Some((e, n, set)) = &self.defined_all {
            if (*e, *n) == key {
                return set.clone();
            }
        }
        self.prune(blocks);
        let mut all = HashSet::new();
        let memo = &mut self.defined;
        blocks.each_block(|h| all.extend(memo.get(h, 0, text, |t| markdown::find_footnotes(t).defined()).iter().cloned()));
        let all = Arc::new(all);
        self.defined_all = Some((key.0, key.1, all.clone()));
        all
    }

    /// The headings that are open where the block number `first` starts (the numbers of the headings of a slice go on from them).
    pub fn heading_state(&mut self, blocks: &NoteBlocks, text: &str, first: usize) -> HeadingState {
        if let Some((e, i, state)) = &self.head_state {
            if (*e, *i) == (blocks.edits(), first) {
                return state.clone();
            }
        }
        self.prune(blocks);
        let mut levels = Vec::new();
        let memo = &mut self.heads;
        blocks.each_block(|h| {
            if h.index < first {
                levels.extend(memo.get(h, 0, text, |t| markdown::find_headings(t).into_iter().map(|(_, level, _)| level).collect()).iter().copied());
            }
        });
        let state = HeadingState::after(levels);
        self.head_state = Some((blocks.edits(), first, state.clone()));
        state
    }

    /// The carousels of the note, in the lines of the note: put together from the blocks (a carousel is a quote of consecutive lines, so a
    /// block holds it whole), and made again only when the table moved (EDIT-285).
    pub fn carousels(&mut self, blocks: &NoteBlocks, text: &str) -> Arc<Vec<crate::carousel::Carousel>> {
        let key = (blocks.edits(), blocks.block_count());
        if let Some((e, n, all)) = &self.carousels_all {
            if (*e, *n) == key {
                return all.clone();
            }
        }
        self.prune(blocks);
        let mut all = Vec::new();
        let memo = &mut self.carousels;
        blocks.each_block(|h| {
            for c in memo.get(h, 0, text, crate::carousel::scan).iter() {
                let mut c = c.clone();
                c.lines = c.lines.start + h.line..c.lines.end + h.line;
                c.slides.iter_mut().for_each(|s| s.line += h.line);
                all.push(c);
            }
        });
        let all = Arc::new(all);
        self.carousels_all = Some((key.0, key.1, all.clone()));
        all
    }

    /// Which levels (1 to 6) the headings of the note have: put together from the blocks, and made again only when the table moved.
    pub fn levels(&mut self, blocks: &NoteBlocks, text: &str) -> [bool; 7] {
        let key = (blocks.edits(), blocks.block_count());
        if let Some((e, n, found)) = &self.levels_all {
            if (*e, *n) == key {
                return *found;
            }
        }
        self.prune(blocks);
        let mut found = [false; 7];
        let memo = &mut self.heads;
        blocks.each_block(|h| memo.get(h, 0, text, |t| markdown::find_headings(t).into_iter().map(|(_, level, _)| level).collect()).iter().for_each(|l| found[*l] = true));
        self.levels_all = Some((key.0, key.1, found));
        found
    }

    /// How many values were made, by kind: links, web links, footnotes, headings (the tests that count the work, EDIT-281).
    #[cfg(test)]
    pub fn made(&self) -> [usize; 4] {
        [self.links.made, self.web.made, self.defined.made, self.heads.made]
    }
}
