//! What the editor works out from the whole text of a note and keeps while nothing it depends on
//! changes (EDIT-104…EDIT-106): the parse of the text (footnotes, tables) and the laid-out note
//! (its job, its galley and the marks painted over it). A frame of a note of 20 000 lines does
//! none of this again for a blinking cursor or a mouse that moves.

use crate::editor::{FormatCache, MathMark, NumberMark};
use crate::fonts::EditorFonts;
use crate::stitch::Stitcher;
use crate::table::Block;
use eframe::egui::Galley;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What is found in one version of the text, each part when it is first asked for.
struct Parsed {
    text: String,
    defined: Option<Arc<HashSet<String>>>,
    tables: Option<Arc<Vec<Block>>>,
    web_links: Option<Arc<Vec<crate::lists::WebLink>>>,
}

/// The parse of the last text it was asked about (EDIT-104). The text is compared with the copy it
/// keeps, which is quicker than any hash of it.
#[derive(Default)]
pub struct Parse {
    last: Option<Parsed>,
}

impl Parse {
    fn of(&mut self, text: &str) -> &mut Parsed {
        if self.last.as_ref().is_none_or(|p| p.text != text) {
            // a key typed into plain prose moves the web links after it and finds none again (EDIT-195)
            let web_links = self.last.take().and_then(|p| {
                let links = p.web_links?;
                let span = crate::markdown::line_edit::Span::between(&p.text, text).filter(|s| s.plain_for_web(&p.text, text))?;
                let moved = |r: &Range<usize>| span.shift_range(r).expect("a web link outside the changed lines");
                Some(Arc::new(links.iter().map(|w| crate::lists::WebLink { range: moved(&w.range), label_range: moved(&w.label_range), ..w.clone() }).collect()))
            });
            self.last = Some(Parsed { text: text.to_string(), defined: None, tables: None, web_links });
        }
        self.last.as_mut().expect("just set")
    }

    /// The labels of the footnotes `text` defines.
    pub fn defined(&mut self, text: &str) -> Arc<HashSet<String>> {
        Arc::clone(self.of(text).defined.get_or_insert_with(|| Arc::new(crate::markdown::find_footnotes(text).defined())))
    }

    /// The web links of `text`.
    pub fn web_links(&mut self, text: &str) -> Arc<Vec<crate::lists::WebLink>> {
        Arc::clone(self.of(text).web_links.get_or_insert_with(|| Arc::new(crate::lists::find_web_links(text))))
    }

    /// The tables of `text`.
    pub fn tables(&mut self, text: &str) -> Arc<Vec<Block>> {
        Arc::clone(self.of(text).tables.get_or_insert_with(|| Arc::new(crate::table::find_tables(text))))
    }
}

/// Everything the layout of the note depends on (EDIT-105). The cursor is not in it, only the raw
/// lines it makes (EDIT-017); nor is anything that only moves the pointer or blinks.
#[derive(PartialEq)]
pub struct LayoutKey {
    pub text: String,
    /// the vault's generation and the note: which links resolve
    pub links: u64,
    pub fonts: EditorFonts,
    /// the fonts of egui ([`crate::fonts::settled`])
    pub font_set: u64,
    pub pixels_per_point: u32,
    pub wrap_width: u32,
    pub numbered_default: bool,
    /// the numbers a book gives the headings (BOOK-025), hashed
    pub book_numbers: u64,
    /// the citations and references of the text and whether each is fine (EDIT-126)
    pub cites: u64,
    /// the footnotes the note being drawn has (the scope of [`crate::markdown::DefinedFootnotes`])
    pub scope: HashSet<String>,
    /// the raw lines of the preview, none when it is off
    pub raw: Option<Range<usize>>,
    /// the formula SVGs among the embeds, drawn as math by the preview (EDIT-146)
    pub embeds: Vec<crate::editor::EmbedFormula>,
    /// the rows the embeds, tables and folds change: byte range and height
    pub ranges: Vec<(Range<usize>, f32)>,
    /// [`crate::syntax::generation`] for a text with a fenced code block, else 0: a layout with plain code is made
    /// again when the worker has coloured some (EDIT-121). The count is the process's, so a text with no code
    /// does not hold it, or a block coloured for another note or window would lay this one out again (#714)
    pub syntax_gen: u64,
    /// [`crate::theme::generation`]: the colours of the palette are baked into the galley (CFG-062)
    pub palette_gen: u64,
    /// what the numbers of the headings need of the rest of the note, for a slice of it (EDIT-249)
    pub number_part: NumberPart,
}

/// A heading of the note as the editor numbers it (LINK-014): where its title starts and its line ends.
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub line: usize,
    pub level: usize,
    pub number: Option<String>,
    /// the byte where the title starts (after the hashes and the space)
    pub title_at: usize,
    /// the byte where the heading's line ends (its newline)
    pub line_end: usize,
}

/// How wide the number of a heading is in the fonts it was measured for (EDIT-195).
#[derive(Default)]
pub struct Widths {
    map: HashMap<(String, usize, bool), (f32, eframe::egui::FontId)>,
    look: Option<(EditorFonts, u64, u32)>,
}

impl Widths {
    /// The width and font of `number` at a heading `level`, measured by `measure` once for the fonts, the pass that set
    /// them (`font_set`) and the scale (`ppp`) it is asked for.
    pub fn of(&mut self, look: (&EditorFonts, u64, u32), number: &str, level: usize, raw: bool, measure: impl FnOnce() -> (f32, eframe::egui::FontId)) -> (f32, eframe::egui::FontId) {
        if self.look.as_ref().is_none_or(|(f, s, p)| (f, *s, *p) != look) {
            self.map.clear();
            self.look = Some((look.0.clone(), look.1, look.2));
        }
        self.map.entry((number.to_string(), level, raw)).or_insert_with(measure).clone()
    }
}

/// The headings of the last text the editor numbered, and how wide their numbers are (EDIT-195). A key typed into
/// plain prose (`Span::plain_for_headings`) moves the places of the headings after it and finds none again.
#[derive(Default)]
pub struct NumberMemo {
    text: String,
    /// the headings of the note before `text` that `headings` were numbered after
    done: crate::markdown::HeadingState,
    headings: Vec<Heading>,
    widths: Widths,
    /// what the numbers of a part of the note depend on that the part does not hold (EDIT-249)
    pub part: NumberPart,
}

/// What a part of a note (the slice the text box shows) needs of the rest of the note to number its headings: whether the note
/// numbers them (its front matter may say), the headings open where the part starts and the line it starts at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NumberPart {
    pub numbered: Option<bool>,
    pub state: crate::markdown::HeadingState,
    pub line: usize,
}

impl NumberMemo {
    /// The headings of `text` (a part of a note that comes after the headings `self.part` stands for), and the widths of their numbers.
    pub fn of(&mut self, text: &str) -> (&[Heading], &mut Widths) {
        let state = &self.part.state;
        if self.text != text || self.done != *state {
            // (the numbers of the headings after a change are the same only when the open headings before are)
            let carried = Some(()).filter(|_| self.done == *state).and_then(|_| crate::markdown::line_edit::Span::between(&self.text, text)).filter(|s| s.plain_for_headings(&self.text, text));
            match carried {
                Some(span) => {
                    let lines = span.lines_delta(&self.text, text);
                    for h in self.headings.iter_mut().filter(|h| h.title_at >= span.old_end) {
                        h.line = (h.line as isize + lines) as usize;
                        h.title_at = span.shift(h.title_at).expect("a heading after the changed lines");
                        h.line_end = span.shift(h.line_end).expect("a heading after the changed lines");
                    }
                }
                None => self.headings = Self::find(text, state),
            }
            self.done = state.clone();
            self.text.clear();
            self.text.push_str(text);
        }
        (&self.headings, &mut self.widths)
    }

    fn find(text: &str, state: &crate::markdown::HeadingState) -> Vec<Heading> {
        let offsets = crate::markdown::lines_with_offsets(text);
        let mut state = state.clone();
        crate::markdown::heading_numbers_from(text, &mut state)
            .into_iter()
            .map(|(line, level, _, number)| Heading { line, level, number, title_at: offsets[line].0 + level + 1, line_end: offsets.get(line + 1).map_or(text.len(), |(o, _)| o - 1) })
            .collect()
    }
}

/// A laid-out note and what is painted over it.
#[derive(Clone)]
pub struct Laid {
    pub galley: Arc<Galley>,
    pub formulas: Arc<Vec<MathMark>>,
    pub numbers: Arc<Vec<NumberMark>>,
}

/// The layout of the last frame, with the key it was made for.
#[derive(Default)]
pub struct LayoutCache {
    last: Option<(LayoutKey, Laid)>,
    /// the formatted blocks of the text (EDIT-109): a layout that is built again does not format all of the text again
    formats: FormatCache,
    /// the galleys of the blocks, stitched to the note's galley (EDIT-193)
    stitcher: Stitcher,
    /// the headings of the text and the widths of their numbers (EDIT-195)
    numbers: NumberMemo,
    /// how many times the job was built and laid out, for the tests
    #[cfg(test)]
    pub builds: u32,
}

impl LayoutCache {
    /// How many blocks were formatted and how many laid out so far (tests: EDIT-252).
    #[cfg(test)]
    pub fn work(&self) -> (usize, usize) {
        (self.formats.formatted, self.stitcher.laid_out)
    }

    /// The layout of the last frame (tests: its marks).
    #[cfg(test)]
    pub fn last_laid(&self) -> Option<Laid> {
        self.last.as_ref().map(|(_, laid)| laid.clone())
    }

    /// The layout for `key`: the one kept, or the one `build` makes (and keeps). `keep` is false in
    /// the pass that sets the fonts of egui, when nothing laid out is to be kept.
    pub fn get(&mut self, key: LayoutKey, keep: bool, build: impl FnOnce(&LayoutKey, &mut FormatCache, &mut Stitcher, &mut NumberMemo) -> Laid) -> Laid {
        if let Some((k, laid)) = &self.last {
            if keep && *k == key {
                return laid.clone();
            }
        }
        #[cfg(test)]
        {
            self.builds += 1;
        }
        let laid = build(&key, &mut self.formats, &mut self.stitcher, &mut self.numbers);
        self.last = keep.then(|| (key, laid.clone()));
        if !keep {
            self.stitcher.forget();
        }
        laid
    }
}

/// What the status bar says of the open note (EDIT-107): the counts of the text, which are not
/// worked out again for a text that did not change. The backlinks and open tasks of the vault are in
/// [`crate::vault_cache::VaultCache`].
#[derive(Default)]
pub struct StatusCache {
    /// the note, the text's length and fast hash, then its characters and words
    counts: Option<(PathBuf, usize, u64, usize, usize)>,
}

impl StatusCache {
    /// The characters and words of the note `rel` with `text`.
    pub fn counts(&mut self, rel: &Path, text: &str) -> (usize, usize) {
        let hash = crate::fold_ui::hash_of(text);
        match &self.counts {
            Some((r, len, h, chars, words)) if r == rel && *len == text.len() && *h == hash => (*chars, *words),
            _ => {
                let counts = (text.chars().count(), text.split_whitespace().count());
                self.counts = Some((rel.to_path_buf(), text.len(), hash, counts.0, counts.1));
                counts
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EDIT-104
    #[test]
    fn edit_104_an_unchanged_text_is_parsed_once_and_any_change_of_it_parses_again() {
        let mut parse = Parse::default();
        let text = "Note[^a]\n\n[^a]: defined\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nsee https://example.org/x\n";
        let (a, b) = (parse.tables(text), parse.tables(text));
        assert!(Arc::ptr_eq(&a, &b), "the same text finds its tables once");
        assert_eq!(a.len(), 1);
        assert!(parse.defined(text).contains("a"));
        assert_eq!(parse.web_links(text).len(), 1);
        assert!(Arc::ptr_eq(&a, &parse.tables(text)), "the other parts do not parse the text again");
        // the same length, one byte different
        let edited = text.replace("| 1 |", "| 7 |");
        assert_eq!(edited.len(), text.len());
        let c = parse.tables(&edited);
        assert!(!Arc::ptr_eq(&a, &c));
        assert_eq!(c[0].table.rows[0][0], "7");
        assert!(parse.web_links("no link").is_empty(), "a text without a link");
    }

    // spec: EDIT-195
    #[test]
    fn edit_195_headings_and_web_links_after_a_plain_key_are_those_of_a_new_parse() {
        use crate::markdown::line_edit_tests::{random_edit, random_text, Rng};
        let mut rng = Rng(0x7f4a_7c15_9e37_79b9);
        let (mut memo, mut parse) = (NumberMemo::default(), Parse::default());
        let (mut moved_headings, mut moved_links) = (0, 0);
        for _ in 0..3000 {
            let pieces = 3 + rng.next(30);
            let old = format!("{}# Head\n[w](https://a.org/x) https://b.org/y\n## Sub\n![i](https://c.org/p.png)\n", random_text(&mut rng, pieces));
            let new = random_edit(&mut rng, &old);
            memo.of(&old);
            parse.web_links(&old);
            let (kept, _) = memo.of(&new);
            let kept = kept.to_vec();
            let fresh = NumberMemo::default().of(&new).0.to_vec();
            assert_eq!(kept, fresh, "{old:?} -> {new:?}");
            let links = parse.web_links(&new);
            assert_eq!(*links, crate::lists::find_web_links(&new), "{old:?} -> {new:?}");
            if let Some(s) = crate::markdown::line_edit::Span::between(&old, &new) {
                moved_headings += usize::from(s.plain_for_headings(&old, &new));
                moved_links += usize::from(s.plain_for_web(&old, &new));
            }
        }
        assert!(moved_headings > 100 && moved_links > 100, "the generator makes plain keys: {moved_headings}, {moved_links}");
    }

    // spec: EDIT-195
    #[test]
    fn edit_195_the_width_of_a_number_is_measured_once_for_the_fonts_and_again_for_other_fonts() {
        let mut widths = Widths::default();
        let fonts = EditorFonts::uniform(15.0);
        let measured = std::cell::Cell::new(0);
        let ask = |widths: &mut Widths, fonts: &EditorFonts, set: u64, number: &str| {
            widths.of((fonts, set, 1), number, 1, false, || {
                measured.set(measured.get() + 1);
                (7.0, eframe::egui::FontId::monospace(12.0))
            })
        };
        ask(&mut widths, &fonts, 0, "1.2");
        ask(&mut widths, &fonts, 0, "1.2");
        ask(&mut widths, &fonts, 0, "1.3");
        assert_eq!(measured.get(), 2, "each number once");
        ask(&mut widths, &fonts, 1, "1.2");
        assert_eq!(measured.get(), 3, "the pass that set the fonts changed");
        ask(&mut widths, &EditorFonts::uniform(18.0), 1, "1.2");
        assert_eq!(measured.get(), 4, "other fonts");
    }

    // spec: EDIT-105, EDIT-106
    #[test]
    fn edit_105_the_layout_is_built_again_only_for_another_key_and_not_at_all_when_it_is_not_to_be_kept() {
        let key = |text: &str| LayoutKey {
            text: text.to_string(),
            links: 1,
            fonts: EditorFonts::uniform(15.0),
            font_set: 0,
            pixels_per_point: 1.0f32.to_bits(),
            wrap_width: 500.0f32.to_bits(),
            numbered_default: false,
            book_numbers: 0,
            cites: 0,
            scope: HashSet::new(),
            raw: Some(0..1),
            embeds: vec![],
            ranges: vec![(0..1, 0.0)],
            syntax_gen: 0,
            palette_gen: 0,
            number_part: Default::default(),
        };
        let ctx = eframe::egui::Context::default();
        crate::theme::apply(&ctx);
        let raw = eframe::egui::RawInput { screen_rect: Some(eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::Vec2::new(900.0, 700.0))), ..Default::default() };
        let mut galley = None;
        let mut done = ctx.run_ui(raw, |ui| galley = Some(ui.painter().layout_no_wrap("a".into(), eframe::egui::FontId::monospace(12.0), eframe::egui::Color32::WHITE)));
        done.textures_delta.clear();
        let laid = Laid { galley: galley.unwrap(), formulas: Arc::new(vec![]), numbers: Arc::new(vec![]) };
        let mut cache = LayoutCache::default();
        let make = |_: &LayoutKey, _: &mut FormatCache, _: &mut Stitcher, _: &mut NumberMemo| laid.clone();
        cache.get(key("a"), true, make);
        cache.get(key("a"), true, make);
        assert_eq!(cache.builds, 1, "the same key is kept");
        let mut other = key("a");
        other.raw = Some(1..2);
        cache.get(other, true, make);
        assert_eq!(cache.builds, 2, "other raw lines");
        let mut other = key("a");
        other.ranges = vec![(0..1, 30.0)];
        cache.get(other, true, make);
        assert_eq!(cache.builds, 3, "another row height");
        cache.get(key("b"), true, make);
        assert_eq!(cache.builds, 4, "another text");
        let mut other = key("b");
        other.font_set = 7;
        cache.get(other, true, make);
        assert_eq!(cache.builds, 5, "the pass that set the fonts is part of the key (EDIT-106)");
        cache.get(key("b"), false, make);
        cache.get(key("b"), true, make);
        assert_eq!(cache.builds, 7, "what is made while the fonts change is not kept");
    }

    // spec: EDIT-107
    #[test]
    fn edit_107_the_counts_of_the_status_bar_are_worked_out_again_only_for_another_text() {
        let mut status = StatusCache::default();
        let rel = Path::new("A.md");
        assert_eq!(status.counts(rel, "one two\nthree"), (13, 3));
        assert_eq!(status.counts(rel, "one two\nthree"), (13, 3));
        assert_eq!(status.counts(rel, "one two\nthrEe"), (13, 3), "one letter different, the same length");
        assert_eq!(status.counts(rel, "one two"), (7, 2));
        assert_eq!(status.counts(Path::new("B.md"), "one two"), (7, 2));
        assert_eq!(status.counts(rel, "ä ö"), (3, 2), "characters, not bytes");
    }
}
