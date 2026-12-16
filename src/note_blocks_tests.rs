//! Tests of the block table of the windowed editor (EDIT-230 to EDIT-236, ADR-0035 step 3): after every edit it is the table made new from the
//! text, every lookup is a naive count, an edit does the same work in a note of a thousand lines as in one of a hundred thousand, and the
//! window and its conversions hold at the edges.

use crate::block_cuts::State;
use crate::block_cuts_tests::{random_edit, random_note, rule_cuts, soup, Rng};
use crate::markdown;
use crate::markdown::line_edit::Span;
use crate::note_blocks::{span_of_edit, BlockId, Metrics, NoteBlocks};

/// A list of one run: a pin or a line range (an array of one range written out is a lint).
fn one(run: std::ops::Range<usize>) -> [std::ops::Range<usize>; 1] {
    [run]
}

fn table(text: &str, min: usize) -> NoteBlocks {
    NoteBlocks::new(text, min, Metrics::default())
}

/// A note of `paragraphs` paragraphs of `lines` lines each, with a blank line between them.
fn prose(paragraphs: usize, lines: usize) -> String {
    (0..paragraphs).map(|p| (0..lines).map(|l| format!("paragraph {p:06} line {l} of some words and a few more words")).collect::<Vec<_>>().join("\n")).collect::<Vec<_>>().join("\n\n")
}

/// The lines, chars and bytes of each block of `text` by counting.
fn naive(text: &str, min: usize) -> Vec<(usize, usize, usize)> {
    let cuts = rule_cuts(text, min);
    (0..cuts.len())
        .map(|k| {
            let part = &text[cuts[k]..cuts.get(k + 1).copied().unwrap_or(text.len())];
            (part.len(), part.chars().count(), part.matches('\n').count())
        })
        .collect()
}

fn shape(t: &NoteBlocks) -> Vec<(usize, usize, usize)> {
    t.shape().into_iter().map(|(b, c, n, _, _)| (b, c, n)).collect()
}

/// Give every block a height that is a multiple of a quarter, measured or not.
fn heighten(t: &mut NoteBlocks, r: &mut Rng) {
    for id in t.ids() {
        if r.chance(60) {
            t.set_height(id, r.below(400) as f32 / 4.0);
        }
    }
}

// spec: EDIT-231
#[test]
fn edit_231_every_lookup_is_a_naive_count() {
    let mut r = Rng::new(2310);
    for round in 0..120 {
        let n = r.below(40);
        let text = random_note(&mut r, n, round % 3 == 0);
        let min = *r.pick(&[0, 1, 40, 300]);
        let mut t = table(&text, min);
        heighten(&mut t, &mut r);
        let cuts = rule_cuts(&text, min);
        let nv = naive(&text, min);
        assert_eq!(shape(&t), nv, "{text:?}");
        let chars: Vec<usize> = cuts.iter().map(|c| text[..*c].chars().count()).collect();
        let lines: Vec<usize> = cuts.iter().map(|c| text[..*c].matches('\n').count()).collect();
        let heights: Vec<f32> = (0..cuts.len()).map(|i| t.block(i).unwrap().height).collect();
        let tops: Vec<f64> = heights.iter().scan(0.0, |y, h| Some(std::mem::replace(y, *y + f64::from(*h)))).collect();
        assert_eq!((t.block_count(), t.total_bytes(), t.total_chars(), t.total_lines()), (cuts.len(), text.len(), text.chars().count(), text.matches('\n').count() + 1));
        assert_eq!(f64::from(t.total_height()), heights.iter().map(|h| f64::from(*h)).sum::<f64>());
        let last = cuts.len() - 1;
        let index = |keys: &[usize], at: usize| (keys.partition_point(|k| *k <= at).max(1) - 1).min(last);
        for at in (0..text.len() + 3).step_by(1 + text.len() / 60) {
            let h = t.at_byte(at);
            assert_eq!(h.index, index(&cuts, at), "byte {at}");
            assert_eq!((h.byte, h.char, h.line), (cuts[h.index], chars[h.index], lines[h.index]));
            assert_eq!(h.y as f64, tops[h.index]);
            assert_eq!((h.bytes, h.chars, h.newlines, h.height), (nv[h.index].0, nv[h.index].1, nv[h.index].2, heights[h.index]));
            assert_eq!(t.at_char(at).index, index(&chars, at), "char {at}");
            assert_eq!(t.at_line(at / 7).index, index(&lines, at / 7), "line {}", at / 7);
        }
        for i in 0..cuts.len() {
            let h = t.block(i).unwrap();
            assert_eq!((h.index, h.byte, h.char, h.line, f64::from(h.y)), (i, cuts[i], chars[i], lines[i], tops[i]));
            assert_eq!(t.by_id(h.id), Some(h));
            // the block holds its first byte and the y of its top (a block of no height is passed over to the next one that has some)
            assert_eq!(t.at_byte(h.byte).index, i);
            if heights[i] > 0.0 {
                assert_eq!(t.at_y(h.y).index, i);
            }
        }
        for y in [-5.0, 0.0, 0.1, f32::NAN, 1e9] {
            let h = t.at_y(y);
            let y = if y.is_nan() { 0.0 } else { f64::from(y) };
            let want = tops.iter().zip(&heights).position(|(top, h)| y < top + f64::from(*h)).unwrap_or(last);
            assert_eq!(h.index, want, "y {y}");
        }
        assert_eq!(t.block(cuts.len()), None);
    }
}

// spec: EDIT-231
#[test]
fn edit_231_an_empty_note_is_one_empty_block_and_ids_are_found_again() {
    let t = table("", 0);
    assert_eq!((t.block_count(), t.total_bytes(), t.total_chars(), t.total_lines()), (1, 0, 0, 1));
    let h = t.at_byte(10);
    assert_eq!((h.index, h.byte, h.bytes, h.newlines, h.measured), (0, 0, 0, 0, false));
    assert_eq!(t.at_line(3).index, 0);
    assert_eq!(t.at_char(3).id, t.by_id(h.id).unwrap().id);
    assert!(t.by_id(BlockId::none()).is_none());
}

// spec: EDIT-232
#[test]
fn edit_232_after_every_edit_the_table_is_the_one_made_new_from_the_text() {
    let mut edits = 0;
    let mut shorter = 0;
    for seed in 0..6 {
        for min in [0, 1, 40, 300] {
            let mut r = Rng::new(2320 + seed);
            for _ in 0..4 {
                let n = r.below(30);
                let mut text = random_note(&mut r, n, true);
                let (mut by_compare, mut by_range) = (table(&text, min), table(&text, min));
                for _ in 0..60 {
                    let (new, at, old_len, new_len) = random_edit(&mut r, &text);
                    let before = by_compare.block_count();
                    by_compare.edit(&text, &new);
                    if new != text {
                        by_range.edit_span(&new, &span_of_edit(&new, at, old_len, new_len));
                    }
                    let fresh = table(&new, min);
                    assert_eq!(by_compare.shape(), fresh.shape(), "min {min}, {text:?} -> {new:?}");
                    assert_eq!(by_range.shape(), fresh.shape(), "min {min}, by range {at}+{old_len}+{new_len}, {text:?} -> {new:?}");
                    assert_eq!((by_range.total_bytes(), by_range.total_chars(), by_range.total_lines()), (new.len(), new.chars().count(), new.matches('\n').count() + 1));
                    // the names are one each and every block is found by its name
                    let ids = by_range.ids();
                    for (i, id) in ids.iter().enumerate() {
                        assert_eq!(by_range.by_id(*id).map(|h| h.index), Some(i));
                    }
                    edits += 1;
                    shorter += usize::from(by_compare.block_count() < before);
                    text = new;
                }
            }
        }
    }
    assert!(edits > 1_400 && shorter > 100, "{edits} edits, {shorter} joined blocks");
}

/// `text` with `old_len` bytes at `at` replaced by `put`, moved to char boundaries: the new text and the arguments of [`span_of_edit`].
fn replace(text: &str, at: usize, old_len: usize, put: &str) -> (String, usize, usize, usize) {
    let at = (at.min(text.len())..=text.len()).find(|i| text.is_char_boundary(*i)).unwrap();
    let to = ((at + old_len).min(text.len())..=text.len()).find(|i| text.is_char_boundary(*i)).unwrap();
    (format!("{}{}{}", &text[..at], put, &text[to..]), at, to - at, put.len())
}

// spec: EDIT-232
#[test]
fn edit_232_a_table_of_many_chunks_keeps_up_with_big_edits() {
    let mut r = Rng::new(2321);
    let mut text = random_note(&mut r, 6_000, false);
    let mut t = table(&text, 0);
    assert!(t.chunk_count() > 8, "{} chunks", t.chunk_count());
    for round in 0..80 {
        let at = r.below(text.len());
        // a few bytes, thousands of bytes, a piece, a fence that swallows what follows and the one that closes it
        let (new, at, old_len, new_len) = match round % 8 {
            3 => replace(&text, at, 0, "\n\n```\nopen\n\n"),
            4 => replace(&text, at, 0, "\n\n```\n\n"),
            5 => replace(&text, at, 20_000, ""),
            6 => replace(&text, at, 40, &random_note(&mut r, 300, false)),
            _ => random_edit(&mut r, &text),
        };
        if new == text {
            continue;
        }
        t.edit_span(&new, &span_of_edit(&new, at, old_len, new_len));
        assert_eq!(t.shape(), table(&new, 0).shape(), "round {round}");
        text = new;
    }
    let fresh = table(&text, 0);
    assert_eq!(t.block_count(), fresh.block_count());
    for i in (0..t.block_count()).step_by(37) {
        let (a, b) = (t.block(i).unwrap(), fresh.block(i).unwrap());
        assert_eq!((a.byte, a.char, a.line), (b.byte, b.char, b.line));
        assert_eq!(t.by_id(a.id).map(|h| h.index), Some(i));
    }
    assert!(!t.edit(&text, &text));
}

// spec: EDIT-232
#[test]
fn edit_232_a_key_in_prose_keeps_every_name_and_reads_one_block() {
    let text = prose(300, 12);
    let mut t = table(&text, 2_000);
    let ids = t.ids();
    let blocks = t.block_count();
    assert!(blocks > 50);
    let mid = t.block(blocks / 2).unwrap();
    let at = mid.byte + 100;
    let new = format!("{}x{}", &text[..at], &text[at..]);
    t.reset_work();
    t.edit_span(&new, &span_of_edit(&new, at, 0, 1));
    assert_eq!(t.ids(), ids, "no block is new");
    assert_eq!(t.shape(), table(&new, 2_000).shape());
    let work = t.work.get();
    // the lines of the block it is in and the first of the next, the previous block is not read
    assert_eq!(work.lines, mid.newlines + 1);
    assert!(work.blocks <= 4, "{work:?}");
    assert_eq!(t.at_byte(at).bytes, mid.bytes + 1);
}

// spec: EDIT-232
#[test]
fn edit_232_a_key_does_the_same_work_in_a_note_of_a_hundred_thousand_lines_as_in_one_of_a_thousand() {
    let mut seen = Vec::new();
    for paragraphs in [100, 2_000, 10_000, 20_000] {
        let text = prose(paragraphs, 5);
        let mut t = table(&text, 2_000);
        // a key at the middle of a block, and one at the first line of a block
        for pick in [t.block_count() / 2, t.block_count() / 3] {
            let at = t.block(pick).unwrap().byte + 9;
            let new = format!("{}y{}", &text[..at], &text[at..]);
            t.reset_work();
            t.edit_span(&new, &span_of_edit(&new, at, 0, 1));
            let w = t.work.get();
            let lines = text.matches('\n').count() + 1;
            seen.push((lines, w.lines, w.blocks, w.chunks, t.chunk_count()));
            assert_eq!(t.shape(), table(&new, 2_000).shape());
            // put it back for the next one
            let back = new.replacen('y', "", 1);
            t.edit(&new, &back);
            assert_eq!(t.shape(), table(&text, 2_000).shape());
        }
    }
    let (small, big) = (seen[0], seen[seen.len() - 1]);
    assert!(big.0 >= 100_000 && small.0 < 1_100, "{seen:?}");
    for s in &seen {
        // the same lines and blocks read and visited, whatever the length of the note; the chunks added up by the lookups are the chunks there are
        assert_eq!((s.1, s.2), (small.1, small.2), "{seen:?}");
        assert!(s.3 <= 8 * s.4 + 8, "{seen:?}");
    }
    assert!(big.4 <= 40, "{seen:?}");
}

// spec: EDIT-232
#[test]
fn edit_232_an_opened_fence_is_read_to_where_the_state_agrees_again_and_not_further() {
    let text = prose(400, 12);
    let old = table(&text, 2_000);
    let (a, z) = (100, 103);
    let (from, to) = (old.block(a).unwrap().byte, old.block(z).unwrap().byte);
    let lines_of = |x: usize, y: usize| old.block(y).unwrap().line - old.block(x).unwrap().line;
    let blocks = old.block_count();
    // a fence round three blocks: they are one block, and the old cut after them is where the reading stops
    let wrapped = format!("{}```\n{}```\n\n{}", &text[..from], &text[from..to], &text[to..]);
    let mut t = table(&text, 2_000);
    t.reset_work();
    t.edit_span(&wrapped, &Span::between(&text, &wrapped).unwrap());
    assert_eq!(t.shape(), table(&wrapped, 2_000).shape());
    assert_eq!(t.block_count(), blocks - 2, "the three blocks inside the fence are one");
    // the block before (the line before the changed ones is in it), the three, the fence's three lines and the first line of the block after
    assert_eq!(t.work.get().lines, lines_of(a - 1, z) + 3 + 1, "{:?}", t.work.get());
    // only the opening fence typed: nothing closes it, the rest of the note is read, and the closing one typed later cuts it again
    let mut t = table(&text, 2_000);
    let opened = format!("{}```\n{}", &text[..from], &text[from..]);
    t.reset_work();
    t.edit_span(&opened, &span_of_edit(&opened, from, 0, 4));
    assert_eq!(t.shape(), table(&opened, 2_000).shape());
    assert_eq!(t.block_count(), a + 1, "the rest of the note is one block");
    let total = opened.matches('\n').count() + 1;
    assert_eq!(t.work.get().lines, total - old.block(a - 1).unwrap().line, "from the block before to the end of the note, and no line is read twice");
    t.reset_work();
    t.edit_span(&wrapped, &span_of_edit(&wrapped, to + 4, 0, 5));
    assert_eq!(t.shape(), table(&wrapped, 2_000).shape());
    assert_eq!(t.block_count(), blocks - 2);
    assert_eq!(t.work.get().lines, total + 2 - old.block(a).unwrap().line, "from the block the fence swallowed to the end: its resync is at the end");
}

// spec: EDIT-232
#[test]
fn edit_232_a_front_matter_that_turns_the_comments_off_changes_the_cuts_below_it() {
    let body = "%%\nfirst\n\nsecond\n%%\n\nplain\n\nmore\n";
    let text = format!("---\ntitle: x\n---\n\n{body}");
    let mut t = table(&text, 0);
    let drawing = format!("---\ntitle: x\nexcalidraw-plugin: parsed\n---\n\n{body}");
    t.edit(&text, &drawing);
    assert_eq!(t.shape(), table(&drawing, 0).shape());
    let states = t.shape();
    assert_eq!(states[0].3, State::default());
    assert!(states[1..].iter().all(|b| b.3.comments_off));
    assert!(t.block_count() > table(&text, 0).block_count(), "the comment is cut now");
    t.edit(&drawing, &text);
    assert_eq!(t.shape(), table(&text, 0).shape());
}

// spec: EDIT-316
#[test]
fn edit_316_the_comments_of_a_text_are_those_of_its_blocks_read_alone_and_a_closer_typed_far_below_is_read_again() {
    // (1) the comments of every block read alone (with the comments off for the blocks of an Excalidraw drawing) are those of the whole text
    let mut r = Rng::new(3162);
    let (mut with_comments, mut blocked) = (0, 0);
    for round in 0..600 {
        let n = 10 + r.below(50);
        let mut text = soup(&mut r, n, true);
        if r.chance(20) {
            text = text.replace('\n', "\r\n");
        }
        let min = *r.pick(&[0, 1, 40]);
        let t = table(&text, min);
        let whole = markdown::comments::find(&text);
        let (mut from, mut joined) = (0, Vec::new());
        for (bytes, _, _, state, _) in t.shape() {
            let _off = markdown::comments::Off::set(state.comments_off);
            joined.extend(markdown::comments::find(&text[from..from + bytes]).into_iter().map(|c| c.start + from..c.end + from));
            from += bytes;
        }
        assert_eq!(joined, whole, "round {round}, min {min}, {text:?}");
        with_comments += usize::from(!whole.is_empty());
        blocked += usize::from(t.block_count() > 1);
    }
    assert!(with_comments > 300 && blocked > 100, "{with_comments} texts with comments, {blocked} cut into blocks");
    // (2) three openers in three blocks, none closed: a closer typed in the last block pairs with the FIRST opener (the others are inside that
    // comment), so the blocks from the first one are read again and no cut is left in between; deleting it brings the cuts back
    let text = "a\n\n<!-- one\n\nb\n\n<!-- two\n\nc\n\nd\n\ne\n";
    let mut t = table(text, 0);
    assert_eq!(t.block_count(), 7);
    let typed = text.replacen("d\n", "d -->\n", 1);
    for by_range in [false, true] {
        let mut t = table(text, 0);
        if by_range {
            t.edit_span(&typed, &span_of_edit(&typed, text.find("d\n").unwrap() + 1, 0, 4));
        } else {
            t.edit(text, &typed);
        }
        assert_eq!(t.shape(), table(&typed, 0).shape(), "by_range {by_range}");
        assert_eq!(t.block_count(), 3, "a, the comment from the first opener to the closer, and what follows it: by_range {by_range}");
    }
    t.edit(text, &typed);
    t.edit(&typed, text);
    assert_eq!(t.shape(), table(text, 0).shape(), "the closer taken away again");
    assert_eq!(t.block_count(), 7);
    // the same with `%%`: only the last `%%` of a note can have no partner, and a second one typed above it pairs with it
    let pct = "a\n\nb\n\n%%\nc\n\nd\n";
    let mut t = table(pct, 0);
    let above = "a\n\n%%\nb\n\n%%\nc\n\nd\n";
    t.edit(pct, above);
    assert_eq!(t.shape(), table(above, 0).shape());
    assert_eq!((table(pct, 0).block_count(), t.block_count()), (4, 3), "the comment holds the blank line between the marks");
}

// spec: EDIT-316
#[test]
fn edit_316_after_every_edit_of_a_text_of_comment_marks_the_table_is_the_one_made_new_from_the_text() {
    let (mut edits, mut never_closed, mut shorter) = (0, 0, 0);
    for seed in 0..5 {
        for min in [0, 40] {
            let mut r = Rng::new(3163 + seed);
            for _ in 0..4 {
                let n = 10 + r.below(40);
                let front = if r.chance(25) { "---\ntitle: x\n---\n\n" } else { "" };
                let mut text = format!("{front}{}", soup(&mut r, n, true));
                let mut t = table(&text, min);
                for _ in 0..80 {
                    // now and then the front matter turns the comments of the whole note off, or on again
                    let new = if r.chance(6) && text.starts_with("---\n") {
                        if text.contains("excalidraw-plugin") {
                            text.replacen("excalidraw-plugin: parsed", "title: y", 1)
                        } else {
                            text.replacen("title: x", "excalidraw-plugin: parsed", 1)
                        }
                    } else {
                        random_edit(&mut r, &text).0
                    };
                    let before = t.block_count();
                    t.edit(&text, &new);
                    let fresh = table(&new, min);
                    assert_eq!(t.shape(), fresh.shape(), "min {min}, {text:?} -> {new:?}");
                    edits += 1;
                    never_closed += usize::from(markdown::comments::unclosed(&new).is_some());
                    shorter += usize::from(t.block_count() < before);
                    text = new;
                }
            }
        }
    }
    assert!(edits > 1_500 && never_closed > 300 && shorter > 50, "{edits} edits, {never_closed} texts with an opener never closed, {shorter} joined blocks");
}

// spec: EDIT-236
#[test]
fn edit_236_no_cut_is_inside_a_table() {
    let mut r = Rng::new(2360);
    for _ in 0..200 {
        let n = r.below(40);
        let text = random_note(&mut r, n, false);
        let t = table(&text, 0);
        let cuts: Vec<usize> = (0..t.block_count()).map(|i| t.block(i).unwrap().byte).collect();
        for b in crate::table::find_tables(&text) {
            let bytes = crate::table::byte_range(&text, &b.lines);
            assert!(!cuts.iter().any(|c| bytes.start < *c && *c < bytes.end), "a cut inside a table of {text:?}");
        }
    }
}

// spec: EDIT-233
#[test]
fn edit_233_a_block_is_estimated_until_it_is_measured_and_a_new_width_keeps_the_old_heights_as_estimates() {
    let text = prose(40, 3);
    let mut t = table(&text, 0);
    assert!(!t.all_measured());
    let first = t.block(0).unwrap();
    // a block of four lines (three and a blank one) of 55 chars: four rows of 20
    assert_eq!((first.height, first.measured), (80.0, false));
    let total = t.total_height();
    assert!(t.set_height(first.id, 101.0));
    assert_eq!((t.block(0).unwrap().height, t.block(0).unwrap().measured), (101.0, true));
    assert_eq!(t.total_height(), total + 21.0);
    assert!(!t.set_height(first.id, f32::NAN) && !t.set_height(BlockId::none(), 1.0));
    // the nearest unmeasured block to the view comes first, above or below
    for id in t.ids() {
        t.set_height(id, 50.0);
    }
    assert!(t.all_measured() && t.next_unmeasured(0.0).is_none());
    t.invalidate_heights(2.0);
    assert!(!t.all_measured());
    assert_eq!((t.block(3).unwrap().height, t.block(3).unwrap().measured), (100.0, false), "the old height scaled by the ratio");
    assert_eq!(t.total_height(), 40.0 * 100.0);
    for i in [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19] {
        t.set_height(t.block(i).unwrap().id, 50.0);
    }
    // the unmeasured blocks are 4 and 20 and on; near block 4 and near block 19
    assert_eq!(t.next_unmeasured(4.0 * 50.0 + 400.0).unwrap().index, 4, "a block behind the view is nearer than one far ahead of it");
    assert_eq!(t.next_unmeasured(19.0 * 50.0 + 25.0).unwrap().index, 20);
    assert_eq!(t.next_unmeasured(0.0).unwrap().index, 4);
    for i in 4..40 {
        t.set_height(t.block(i).unwrap().id, 50.0);
    }
    assert!(t.all_measured());
    // a block an edit changes keeps its name and its height changed by the rows it gained
    let id = t.block(2).unwrap().id;
    let at = t.block(2).unwrap().byte + 3;
    let new = format!("{}\nan added line{}", &text[..at], &text[at..]);
    t.edit(&text, &new);
    let h = t.by_id(id).unwrap();
    assert_eq!((h.height, h.measured), (70.0, false));
    // other metrics are for the blocks that are made from now on
    t.set_metrics(Metrics { row_height: 10.0, chars_per_row: 10.0 });
    let longer = format!("{}\n\nbrand new paragraph of text{}", &new[..at], &new[at..]);
    t.edit(&new, &longer);
    assert!(t.block_count() > 40);
    let split = t.block(3).unwrap();
    assert_eq!(split.height, (split.chars as f32 / 10.0).ceil().max(split.newlines as f32) * 10.0);
}

/// 50 blocks of 30 high, all measured: block k covers the y from 30 k.
fn measured_note() -> (String, NoteBlocks) {
    let text = prose(50, 3);
    let mut t = table(&text, 0);
    for i in 0..t.block_count() {
        t.set_height(t.block(i).unwrap().id, 30.0);
    }
    (text, t)
}

// spec: EDIT-234
#[test]
fn edit_234_the_window_is_the_blocks_of_the_view_and_its_margin() {
    let (text, t) = measured_note();
    assert_eq!(t.block_count(), 50);
    let w = t.window(300.0..400.0, 30.0, &[], 100.0);
    // y 270 is the top of block 9, y 430 is in block 14
    assert_eq!((w.first, w.end), (9, 15));
    assert_eq!((w.top, w.bottom, w.below), (270.0, 450.0, 1500.0 - 450.0));
    assert_eq!(&text[w.bytes()], &text[t.block(9).unwrap().byte..t.block(15).unwrap().byte]);
    assert_eq!((w.char, w.line), (t.block(9).unwrap().char, t.block(9).unwrap().line));
    assert_eq!((w.char_end, w.line_end), (t.block(15).unwrap().char, t.block(15).unwrap().line));
    assert!(w.outside.is_empty());
    // the first block, the last block, a view before the note and one past its end
    let w = t.window(0.0..10.0, 0.0, &[], 0.0);
    assert_eq!((w.first, w.end, w.byte, w.top), (0, 1, 0, 0.0));
    let w = t.window(-100.0..-50.0, 0.0, &[], 0.0);
    assert_eq!((w.first, w.end), (0, 1));
    let w = t.window(1_490.0..1_500.0, 0.0, &[], 0.0);
    assert_eq!((w.first, w.end, w.below, w.byte_end, w.line_end), (49, 50, 0.0, text.len(), text.matches('\n').count() + 1));
    let w = t.window(9_000.0..9_100.0, 30.0, &[], 0.0);
    assert_eq!((w.first, w.end), (49, 50));
    // a view that is wrongly turned round and one that is not a number
    assert_eq!(t.window(400.0..300.0, 30.0, &[], 0.0).first, 9);
    assert_eq!(t.window(f32::NAN..f32::NAN, 0.0, &[], 0.0).first, 0);
    // a note that is one block, and an empty one
    let single = table(&format!("```\n{}```\n", "x\n\n".repeat(500)), 0);
    assert_eq!(single.block_count(), 1);
    let w = single.window(50.0..60.0, 10.0, &one(3..9), 0.0);
    assert_eq!((w.first, w.end, w.byte, w.outside.len()), (0, 1, 0, 0));
    let empty = table("", 0);
    let w = empty.window(0.0..100.0, 10.0, &one(0..1), 10.0);
    assert_eq!((w.first, w.end, w.bytes(), w.to_slice_byte(0), w.to_slice_byte(1), w.to_slice_char(0), w.to_slice_line(0)), (0, 1, 0..0, Some(0), None, Some(0), Some(0)));
}

// spec: EDIT-234
#[test]
fn edit_234_a_pin_joins_the_slice_when_it_is_near_and_a_cursor_far_from_the_view_stays_outside() {
    let (_, t) = measured_note();
    // the view is blocks 9 to 14: its bottom is at y 450, its top at 270
    let view = (300.0, 400.0);
    let window = |pins: &[std::ops::Range<usize>], gap: f32| t.window(view.0..view.1, 30.0, pins, gap);
    // block 17 is 60 below the slice, block 3 is 150 above it
    assert_eq!(window(&one(17..18), 100.0).end, 18);
    assert_eq!(window(&one(3..4), 100.0).first, 9);
    assert_eq!(window(&one(3..4), 150.0).first, 3);
    // a cursor at the top of a long note with the view at the bottom does not make the slice the whole note
    let far = t.window(1_400.0..1_450.0, 30.0, &one(0..1), 300.0);
    assert_eq!((far.first, far.end, far.outside.clone()), (45, 50, one(0..1).to_vec()));
    assert!(!far.contains_byte(0) && far.to_slice_byte(0).is_none());
    // pins that are within reach of each other join one after the other, and a pin inside the slice changes nothing
    let chain = window(&[19..20, 17..18], 60.0);
    assert_eq!((chain.first, chain.end, chain.outside.len()), (9, 20, 0));
    assert_eq!(window(&one(10..12), 0.0).outside.len(), 0);
    // a run is in the slice whole: a fold that reaches into the slice brings all its blocks
    let fold = window(&one(13..30), 0.0);
    assert_eq!((fold.first, fold.end), (9, 30));
    // empty and stale pins are ignored, and the outside ones are in order
    let w = window(&[5..5, 80..90, 40..41, 30..31], 10.0);
    assert_eq!(w.outside, vec![30..31, 40..41]);
    assert_eq!((w.first, w.end), (9, 15));
}

// spec: EDIT-234
#[test]
fn edit_234_the_smallest_run_of_blocks_that_covers_given_lines() {
    let (text, t) = measured_note();
    // a block of this note holds 4 lines: the three of a paragraph and the blank one
    assert_eq!(text.lines().count(), 50 * 4 - 1);
    assert_eq!(t.cover_lines(&one(5..6)), Some(1..2));
    assert_eq!(t.cover_lines(&[5..6, 9..10]), Some(1..3));
    assert_eq!(t.cover_lines(&one(3..9)), Some(0..3));
    assert_eq!(t.cover_lines(&[7..7, 100..200, 4..8]), Some(1..50));
    assert_eq!(t.cover_lines(&[0..0, 9..9]), None);
    assert_eq!(t.cover_lines(&[]), None);
}

// spec: EDIT-235
#[test]
fn edit_235_a_place_of_the_note_and_the_same_place_of_the_slice_are_converted_both_ways() {
    let mut r = Rng::new(2350);
    for _ in 0..80 {
        let n = r.below(40);
        let text = random_note(&mut r, n, true);
        let mut t = table(&text, *r.pick(&[0, 40, 300]));
        heighten(&mut t, &mut r);
        let top = r.below(t.total_height() as usize + 50) as f32;
        let w = t.window(top..top + r.below(300) as f32, r.below(60) as f32, &[], 0.0);
        let slice = &text[w.bytes()];
        assert_eq!((w.byte, w.char, w.line), (t.block(w.first).unwrap().byte, t.block(w.first).unwrap().char, t.block(w.first).unwrap().line));
        assert_eq!(w.char_end - w.char, slice.chars().count());
        let ends_note = w.byte_end == text.len();
        assert_eq!(w.line_end - w.line, slice.matches('\n').count() + usize::from(ends_note));
        for byte in (0..=text.len()).filter(|b| text.is_char_boundary(*b)).step_by(1 + text.len() / 80) {
            let inside = byte >= w.byte && (byte < w.byte_end || (byte == w.byte_end && ends_note));
            assert_eq!(w.to_slice_byte(byte), inside.then(|| byte - w.byte), "byte {byte}");
            assert_eq!(w.contains_byte(byte), inside);
            let char = text[..byte].chars().count();
            let inside = char >= w.char && (char < w.char_end || (char == w.char_end && ends_note));
            assert_eq!(w.to_slice_char(char), inside.then(|| char - w.char));
            if let Some(s) = w.to_slice_byte(byte) {
                assert_eq!(w.to_note_byte(s), byte);
                assert_eq!(slice[..s].chars().count(), w.to_slice_char(char).unwrap());
                assert_eq!(w.to_note_char(w.to_slice_char(char).unwrap()), char);
            }
            let line = text[..byte].matches('\n').count();
            let inside = line >= w.line && line < w.line_end;
            assert_eq!(w.to_slice_line(line), inside.then(|| line - w.line));
            if let Some(s) = w.to_slice_line(line) {
                assert_eq!(w.to_note_line(s), line);
            }
        }
        // past the slice's end the conversion stops at its end
        assert_eq!(w.to_note_byte(usize::MAX / 2), w.byte_end);
        assert_eq!(w.to_note_char(usize::MAX / 2), w.char_end);
        assert_eq!(w.to_note_line(usize::MAX / 2), w.line_end.saturating_sub(1).max(w.line));
    }
}

/// How long edits take for notes of 1 000, 20 000 and 100 000 lines (EDIT-232): run by hand with
/// `cargo nextest run --release edit_232_timing --run-ignored all --no-capture`.
#[test]
#[ignore = "a timing, run by hand"]
fn edit_232_timing_of_a_key_at_1000_20000_and_100000_lines() {
    for paragraphs in [170, 3_400, 17_000] {
        let mut text = prose(paragraphs, 5);
        let lines = text.matches('\n').count() + 1;
        let mut t = table(&text, 2_000);
        let (blocks, chunks) = (t.block_count(), t.chunk_count());
        let (mut times, mut compare) = (Vec::new(), Vec::new());
        for k in 0..2_000 {
            let at = t.block((k * 7919) % t.block_count()).unwrap().byte + 5 + k % 17;
            let (new, at, old_len, new_len) = replace(&text, at, 0, "x");
            let start = std::time::Instant::now();
            t.edit_span(&new, &span_of_edit(&new, at, old_len, new_len));
            times.push(start.elapsed());
            let start = std::time::Instant::now();
            let _ = Span::between(&text, &new);
            compare.push(start.elapsed());
            text = new;
        }
        times.sort();
        compare.sort();
        let start = std::time::Instant::now();
        let _ = table(&text, 2_000);
        println!("{lines} lines, {blocks} blocks, {chunks} chunks: edit median {:?}, p99 {:?}; Span::between alone {:?}; the table made new {:?}", times[1_000], times[1_980], compare[1_000], start.elapsed());
    }
}

/// Type `keys` one by one into `text` from the byte `at`, the way a person does, and check after every key that the table is the one made new
/// from the text. The lines read and the largest block (bytes) after each key.
fn type_keys(t: &mut NoteBlocks, text: &mut String, at: usize, keys: &str) -> Vec<(usize, usize, u128)> {
    let mut out = Vec::new();
    for (i, key) in keys.char_indices() {
        let mut one = [0; 4];
        let key = key.encode_utf8(&mut one);
        let new = format!("{}{}{}", &text[..at + i], key, &text[at + i..]);
        t.reset_work();
        let start = std::time::Instant::now();
        t.edit_span(&new, &span_of_edit(&new, at + i, 0, key.len()));
        let micros = start.elapsed().as_micros();
        let work = t.work.get();
        assert_eq!(t.shape(), table(&new, 2_000).shape(), "after the key {i} of {keys:?}");
        out.push((work.lines, t.shape().iter().map(|b| b.0).max().unwrap(), micros));
        *text = new;
    }
    out
}

// spec: EDIT-232
#[test]
fn edit_232_typing_an_opener_a_body_and_its_closer_in_a_note_of_a_hundred_thousand_lines_reads_a_constant_number_of_lines_between() {
    let base = prose(17_000, 5);
    let lines = base.matches('\n').count() + 1;
    assert!(lines > 100_000);
    let original = table(&base, 2_000);
    let biggest = original.shape().iter().map(|b| b.0).max().unwrap();
    // near the top: the start of a line of the second block
    let at = original.block(1).unwrap().byte;
    for (opener, closer) in [("$$\n", "$$\n"), ("%%\n", "%%\n"), ("<!--\n", "-->\n")] {
        let mut text = base.clone();
        let mut t = table(&text, 2_000);
        let body = "x^2 + y^2 = z^2 and\n";
        let opening = type_keys(&mut t, &mut text, at, opener);
        let inside = type_keys(&mut t, &mut text, at + opener.len(), body);
        let closing = type_keys(&mut t, &mut text, at + opener.len() + body.len(), closer);
        // no block grows to the rest of the note, whatever is open: the formula or comment is a few lines and the rest is cut as before
        for (key, (_, largest, _)) in opening.iter().chain(&inside).chain(&closing).enumerate() {
            assert!(*largest <= biggest + 2_000, "{opener:?}: the key {key} made a block of {largest} bytes");
        }
        // the keys of the body: the same few lines each time, the lines of the block they are in and one more
        let reads: Vec<usize> = inside.iter().map(|k| k.0).collect();
        let most = *reads.iter().max().unwrap();
        assert!(most <= 2 * original.block(1).unwrap().newlines + 4, "{opener:?}: {reads:?}");
        assert!(most - reads.iter().min().unwrap() <= 1, "{opener:?}: {reads:?}");
        println!(
            "{opener:?}: lines read by the keys of the opener {:?}, of the body (20 keys) {reads:?}, of the closer {:?}; the note has {lines} lines; the most a key of the opener and closer took {} us, of the body {} us",
            opening.iter().map(|k| k.0).collect::<Vec<_>>(),
            closing.iter().map(|k| k.0).collect::<Vec<_>>(),
            opening.iter().chain(&closing).map(|k| k.2).max().unwrap(),
            inside.iter().map(|k| k.2).max().unwrap()
        );
        assert!(t.chunk_count() >= 1);
    }
}
