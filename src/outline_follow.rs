//! The section in view, for the Outline panel (LINK-028): which line of the note is at the top of
//! the visible text, kept per tab, and the entry of the outline that a click chose until the
//! person scrolls the note. The editor and the reading view say the line from what they laid out
//! anyway (a binary search over the rows of the galley, a comparison per block drawn); the
//! outline finds its entry by a binary search over the headings.

use std::path::{Path, PathBuf};

/// How long after a click on an entry the note may still be scrolling to it (seconds); what the
/// note's scroll is then is where the click left it, and any move from there is the person's.
pub const SETTLE: f64 = 0.6;

/// How long the outline keeps still after the person scrolled it (seconds).
pub const HAND: f64 = 1.0;

/// What the outline of a tab knows about the note's view.
#[derive(Default)]
pub struct Follow {
    /// the note the rest is about
    note: Option<PathBuf>,
    /// the line at the top of the visible text in the last frame of the note; none when it is
    /// not known (the properties of the reading view, an empty note)
    pub top: Option<usize>,
    /// the entry a click chose (LINK-028)
    pick: Option<Pick>,
    /// the heading line the outline highlighted in its last frame
    pub shown: Option<usize>,
}

/// A heading as the outline drew it: what a click on it finds again in the text as it is now (PERF-063). The line is only where the
/// heading was, to find the nearest of several of the same title; it is never used on a text it is not the line of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub line: usize,
    pub level: usize,
    pub title: String,
}

/// The index of the heading of `heads` that `want` is: the same level and title, and of several, the one nearest to where it was (the
/// upper one when two are as near). None when it was renamed or deleted.
pub fn nearest<T>(heads: &[T], key: impl Fn(&T) -> (usize, usize, &str), want: &Entry) -> Option<usize> {
    let same = |h: &&T| {
        let (_, level, title) = key(h);
        level == want.level && title == want.title
    };
    let at = |(_, h): &(usize, &T)| (key(h).0.abs_diff(want.line), key(h).0);
    heads.iter().enumerate().filter(|(_, h)| same(h)).min_by_key(at).map(|(i, _)| i)
}

/// An entry that was clicked: the heading, when, and the scroll of the note once it came to rest.
struct Pick {
    entry: Entry,
    since: f64,
    rest: Option<f32>,
}

impl Follow {
    /// An entry of the outline was clicked at `now`: it is the highlighted one until the note is scrolled.
    pub fn clicked(&mut self, entry: Entry, now: f64) {
        self.pick = Some(Pick { entry, since: now, rest: None });
    }

    /// The frame of the note `rel` showed `top` at the scroll offset `offset`. Whether the line
    /// at the top changed (the outline, drawn before the note, then needs another frame).
    pub fn seen(&mut self, rel: &Path, top: Option<usize>, offset: f32, now: f64) -> bool {
        if self.note.as_deref() != Some(rel) {
            *self = Follow { note: Some(rel.to_path_buf()), ..Default::default() };
        }
        if let Some(p) = &mut self.pick {
            if now - p.since >= SETTLE {
                match p.rest {
                    None => p.rest = Some(offset),
                    Some(at) if (offset - at).abs() > 0.5 => self.pick = None,
                    Some(_) => {}
                }
            }
        }
        std::mem::replace(&mut self.top, top) != top
    }

    /// The line of the heading the outline highlights: the clicked one (found again by its title, as the headings may be those of a
    /// text that has settled since), else the last at or above `top`, the line at the top of the view as a line of the text `heads` are
    /// of (PERF-064: `Settle::settled_line`).
    pub fn current<T>(&self, heads: &[T], key: impl Fn(&T) -> (usize, usize, &str), top: Option<usize>) -> Option<usize> {
        let clicked = self.pick.as_ref().and_then(|p| nearest(heads, &key, &p.entry));
        clicked.or_else(|| top.and_then(|t| section_of(heads, |h| key(h).0, t))).map(|i| key(&heads[i]).0)
    }

    /// While a click waits for the note to come to rest: the seconds until the frame that sees it at rest.
    pub fn settling(&self, now: f64) -> Option<f64> {
        self.pick.as_ref().filter(|p| p.rest.is_none()).map(|p| (p.since + SETTLE - now).max(0.0) + 0.05)
    }
}

/// The index of the last heading on or above `top`, none while the text above the first heading is at the top.
pub fn section_of<T>(heads: &[T], line: impl Fn(&T) -> usize, top: usize) -> Option<usize> {
    heads.partition_point(|h| line(h) <= top).checked_sub(1)
}

/// What the outline reads of the text of a note and of nothing else (PERF-051): its headings with their own numbers, the
/// bytes of each heading's line, the links in each title and the footnote labels the note defines.
pub struct Parsed {
    /// (line, level, title, number) as `markdown::heading_numbers` has them
    pub heads: Vec<(usize, usize, String, Option<String>)>,
    /// the bytes of the line of each heading
    pub spans: Vec<Option<std::ops::Range<usize>>>,
    /// the links of each title
    pub links: Vec<Vec<crate::markdown::LinkSpan>>,
    /// the labels a reference in a heading is a footnote mark for (EDIT-050)
    pub defined: std::collections::HashSet<String>,
}

/// What the titles of the outline are drawn from, kept for what they depend on (PERF-051): the reading of the note, the palette, the
/// state of the vault the panels work from (a link that exists or not, `Settle::index_epoch`, PERF-062) and the note. A title with an embed (a formula SVG, read from its file) has none.
#[derive(Clone)]
pub struct Jobs {
    parsed: std::sync::Arc<Parsed>,
    theme: u64,
    vault: (u64, u64),
    rel: PathBuf,
    jobs: std::sync::Arc<Vec<Option<eframe::egui::text::LayoutJob>>>,
}

impl Jobs {
    /// The jobs of the titles of `parsed`: the kept ones when `kept` was made for the same reading, palette, vault state and note.
    pub fn of(kept: Option<Jobs>, parsed: &std::sync::Arc<Parsed>, vault: &crate::vault::Vault, index_epoch: u64, rel: &Path) -> Jobs {
        let (theme, state) = (crate::theme::generation(), (vault.uid, index_epoch));
        if let Some(k) = kept.filter(|k| std::sync::Arc::ptr_eq(&k.parsed, parsed) && k.theme == theme && k.vault == state && k.rel == rel) {
            return k;
        }
        let jobs = parsed
            .heads
            .iter()
            .zip(&parsed.links)
            .map(|(h, links)| {
                let links: Vec<_> = links.iter().map(|l| (l.clone(), vault.exists(&l.target, Some(rel)))).collect();
                (!links.iter().any(|(l, _)| l.embed)).then(|| crate::editor::outline_job(&h.2, &links, 14.0))
            })
            .collect();
        Jobs { parsed: parsed.clone(), theme, vault: state, rel: rel.to_path_buf(), jobs: std::sync::Arc::new(jobs) }
    }

    /// The job of the title number `at`, none when it has an embed.
    pub fn job(&self, at: usize) -> Option<eframe::egui::text::LayoutJob> {
        self.jobs.get(at).cloned().flatten()
    }
}

thread_local! {
    /// the outline asks for this in every frame it is drawn: the note is read again only when its text is another
    static PARSED: std::cell::RefCell<crate::text_memo::TextMemo<std::sync::Arc<Parsed>>> = std::cell::RefCell::default();
}

/// How many notes the outline read, not found in the memo (tests, PERF-051).
#[cfg(test)]
pub(crate) fn parses_made() -> usize {
    PARSED.with(|m| m.borrow().made)
}

/// [`Parsed`] of `text`: kept while the text is the same (`text_memo::TextMemo`), so a frame that changes nothing reads no note
/// and a key reads it once.
pub fn parsed(text: &str) -> std::sync::Arc<Parsed> {
    PARSED.with(|m| m.borrow_mut().get(text, |t| std::sync::Arc::new(parse(t))))
}

/// The line of the heading of `text` that `want` is (PERF-063): where a click on an entry of an outline that may be 0.5 s old goes.
pub fn refind(text: &str, want: &Entry) -> Option<usize> {
    let p = parsed(text);
    nearest(&p.heads, |h| (h.0, h.1, h.2.as_str()), want).map(|i| p.heads[i].0)
}

/// The bytes of the line of the heading of `text` that `want` is, for what is written into the note (PERF-063): never the bytes of
/// the text the outline was made from.
pub fn refind_bytes(text: &str, want: &Entry) -> Option<std::ops::Range<usize>> {
    let p = parsed(text);
    nearest(&p.heads, |h| (h.0, h.1, h.2.as_str()), want).and_then(|i| p.spans[i].clone())
}

fn parse(text: &str) -> Parsed {
    let heads = crate::markdown::heading_numbers(text);
    let lines = crate::markdown::lines_with_offsets(text);
    let spans = heads.iter().map(|h| lines.get(h.0).map(|(start, l)| *start..*start + l.len())).collect();
    let links = heads.iter().map(|h| crate::markdown::find_links(&h.2)).collect();
    Parsed { heads, spans, links, defined: crate::markdown::find_footnotes(text).defined() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (line, level, title) of a heading of these tests
    fn key<'a>(h: &'a (usize, usize, &str)) -> (usize, usize, &'a str) {
        (h.0, h.1, h.2)
    }

    // spec: LINK-028
    #[test]
    fn link_028_the_section_is_that_of_the_last_heading_on_or_above_the_top_line() {
        let heads = [2usize, 10, 20];
        assert_eq!(section_of(&heads, |h| *h, 0), None, "text above the first heading");
        assert_eq!(section_of(&heads, |h| *h, 2), Some(0), "a heading at the top");
        assert_eq!(section_of(&heads, |h| *h, 19), Some(1));
        assert_eq!(section_of(&heads, |h| *h, 9_999), Some(2));
        assert_eq!(section_of(&[] as &[usize], |h| *h, 5), None);
    }

    // spec: PERF-051
    #[test]
    fn perf_051_the_headings_of_a_text_are_read_once_and_each_text_has_its_own() {
        let a = format!("---\ntitle: x\n---\n# One [[Note|n]]\ntext[^1]\n## Two\n\n[^1]: the note\n{}", "padding line\n".repeat(30));
        let b = format!("# Other\n{}", "more\n".repeat(60));
        let made = parses_made();
        for _ in 0..4 {
            let p = parsed(&a);
            assert_eq!(p.heads.iter().map(|h| (h.0, h.1, h.2.as_str(), h.3.as_deref())).collect::<Vec<_>>(), vec![(3, 1, "One [[Note|n]]", Some("1")), (5, 2, "Two", Some("1.1"))]);
            assert_eq!(p.spans.iter().map(|s| &a[s.clone().unwrap()]).collect::<Vec<_>>(), vec!["# One [[Note|n]]", "## Two"], "the bytes of the lines");
            assert_eq!(p.links[0].iter().map(|l| l.target.as_str()).collect::<Vec<_>>(), vec!["Note"], "the links of a title");
            assert!(p.links[1].is_empty());
            assert_eq!(p.defined, ["1".to_string()].into(), "the footnote the note defines");
        }
        assert_eq!(parses_made(), made + 1, "four frames of the same text read it once");
        assert_eq!(parsed(&b).heads.len(), 1, "another note has its own headings");
        assert_eq!(parsed(&a).heads.len(), 2, "and the first is not forgotten");
        assert_eq!(parses_made(), made + 2);
        let edited = a.replacen("## Two", "## Three", 1);
        assert_eq!(parsed(&edited).heads[1].2, "Three", "an edit is read");
        assert_eq!(parsed(&a).heads[1].2, "Two", "and the old text still has its own");
    }

    // spec: PERF-051
    #[test]
    fn perf_051_the_titles_are_made_once_and_again_when_the_reading_the_note_or_the_vault_changes() {
        let dir = test_dir::TestDir::new("outline-jobs");
        let text = format!("# One [[Later]]\n## Two\n![[plot.svg]]\n# Three ![[formula.svg]]\n{}", "padding line\n".repeat(30));
        std::fs::write(dir.join("A.md"), &text).unwrap();
        let mut v = crate::vault::Vault::open(&dir).unwrap();
        let (a_rel, b_rel) = (Path::new("A.md"), Path::new("B.md"));
        let p = parsed(&text);
        let first = Jobs::of(None, &p, &v, v.index_epoch(), a_rel);
        assert!(first.job(0).is_some() && first.job(1).is_some(), "a title is a job");
        assert!(first.job(2).is_none(), "a title with an embed is made in every frame, as it reads a file");
        let again = Jobs::of(Some(first.clone()), &p, &v, v.index_epoch(), a_rel);
        assert!(std::sync::Arc::ptr_eq(&first.jobs, &again.jobs), "the same reading, vault and note: kept");
        assert!(!std::sync::Arc::ptr_eq(&first.jobs, &Jobs::of(Some(first.clone()), &p, &v, v.index_epoch(), b_rel).jobs), "another note");
        let other = parsed(&format!("{text}more\n"));
        assert!(!std::sync::Arc::ptr_eq(&first.jobs, &Jobs::of(Some(first.clone()), &other, &v, v.index_epoch(), a_rel).jobs), "another reading");
        std::fs::write(dir.join("Later.md"), "# Later\n").unwrap();
        v.rescan();
        let changed = Jobs::of(Some(first.clone()), &p, &v, v.index_epoch(), a_rel);
        assert!(!std::sync::Arc::ptr_eq(&first.jobs, &changed.jobs), "a link that exists now is drawn as one");
        assert!(first.job(0) != changed.job(0), "a missing link and an existing one are drawn differently");
    }

    // spec: LINK-028
    #[test]
    fn link_028_a_click_holds_the_highlight_until_the_note_moves_from_where_it_came_to_rest() {
        let heads = [(0usize, 1usize, "A"), (5, 1, "B"), (9, 1, "C")];
        let entry = |line, title: &str| Entry { line, level: 1, title: title.to_string() };
        let note = Path::new("a.md");
        let mut f = Follow::default();
        f.seen(note, Some(6), 100.0, 0.0);
        assert_eq!(f.current(&heads, key, f.top), Some(5));
        f.clicked(entry(2, "Gone"), 1.0);
        assert_eq!(f.current(&heads, key, f.top), Some(5), "a heading that is not there holds nothing");
        f.clicked(entry(9, "C"), 1.0);
        assert_eq!(f.current(&heads, key, f.top), Some(9), "the clicked heading, though the view shows the section before");
        // still scrolling to it, then at rest, then moved by the person
        f.seen(note, Some(6), 140.0, 1.2);
        f.seen(note, Some(6), 150.0, 1.7);
        f.seen(note, Some(6), 150.0, 2.5);
        assert_eq!(f.current(&heads, key, f.top), Some(9));
        f.seen(note, Some(6), 120.0, 2.6);
        assert_eq!(f.current(&heads, key, f.top), Some(5), "the person scrolled: the view decides again");
        // another note forgets it all
        f.clicked(entry(9, "C"), 3.0);
        f.seen(Path::new("b.md"), None, 0.0, 3.1);
        assert_eq!(f.current(&heads, key, f.top), None);
    }

    // spec: PERF-063
    #[test]
    fn perf_063_a_heading_is_found_again_by_its_title_near_where_it_was() {
        let text = "# Intro\ntext\n## Part\nx\n## Part\ny\n# End\n";
        let want = |line, level, title: &str| Entry { line, level, title: title.to_string() };
        assert_eq!(refind(text, &want(0, 1, "Intro")), Some(0));
        assert_eq!(refind(text, &want(2, 2, "Part")), Some(2), "of two of the same title the nearer");
        assert_eq!(refind(text, &want(4, 2, "Part")), Some(4));
        assert_eq!(refind(text, &want(3, 2, "Part")), Some(2), "as near: the upper one");
        // the level is part of it, and a title that is not there is not found: renamed, or deleted
        assert_eq!(refind(text, &want(2, 3, "Part")), None, "another level");
        assert_eq!(refind(text, &want(6, 1, "Ende")), None, "renamed");
        assert_eq!(refind("# Intro\ntext\n", &want(6, 1, "End")), None, "deleted");
        // the bytes are those of the text asked, never of another
        let typed = format!("new line\n{text}");
        let bytes = refind_bytes(&typed, &want(5, 2, "Part")).unwrap();
        assert_eq!(&typed[bytes], "## Part", "the line of the typed text");
        assert_eq!(refind_bytes(&typed, &want(5, 2, "Gone")), None);
        // the highlight of a click is found by title in the headings it is asked of
        let heads = [(0usize, 1usize, "Intro"), (3, 2, "Part"), (5, 2, "Part")];
        assert_eq!(nearest(&heads, key, &want(4, 2, "Part")), Some(1), "the nearest of the same title, the upper one when as near");
        assert_eq!(nearest(&heads, key, &want(5, 2, "Part")), Some(2));
    }
}
