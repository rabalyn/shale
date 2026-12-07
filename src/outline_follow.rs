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

/// An entry that was clicked: its heading line, when, and the scroll of the note once it came to rest.
struct Pick {
    line: usize,
    since: f64,
    rest: Option<f32>,
}

impl Follow {
    /// An entry of the outline was clicked at `now`: it is the highlighted one until the note is scrolled.
    pub fn clicked(&mut self, line: usize, now: f64) {
        self.pick = Some(Pick { line, since: now, rest: None });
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

    /// The line of the heading the outline highlights: the clicked one, else the last at or above the top of the view.
    pub fn current<T>(&self, heads: &[T], line: impl Fn(&T) -> usize) -> Option<usize> {
        let clicked = self.pick.as_ref().and_then(|p| heads.binary_search_by_key(&p.line, &line).ok());
        clicked.or_else(|| self.top.and_then(|t| section_of(heads, &line, t))).map(|i| line(&heads[i]))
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

#[cfg(test)]
mod tests {
    use super::*;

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

    // spec: LINK-028
    #[test]
    fn link_028_a_click_holds_the_highlight_until_the_note_moves_from_where_it_came_to_rest() {
        let heads = [0usize, 5, 9];
        let note = Path::new("a.md");
        let mut f = Follow::default();
        f.seen(note, Some(6), 100.0, 0.0);
        assert_eq!(f.current(&heads, |h| *h), Some(5));
        f.clicked(2, 1.0);
        assert_eq!(f.current(&heads, |h| *h), Some(5), "a line that is no heading holds nothing");
        f.clicked(9, 1.0);
        assert_eq!(f.current(&heads, |h| *h), Some(9), "the clicked heading, though the view shows the section before");
        // still scrolling to it, then at rest, then moved by the person
        f.seen(note, Some(6), 140.0, 1.2);
        f.seen(note, Some(6), 150.0, 1.7);
        f.seen(note, Some(6), 150.0, 2.5);
        assert_eq!(f.current(&heads, |h| *h), Some(9));
        f.seen(note, Some(6), 120.0, 2.6);
        assert_eq!(f.current(&heads, |h| *h), Some(5), "the person scrolled: the view decides again");
        // another note forgets it all
        f.clicked(9, 3.0);
        f.seen(Path::new("b.md"), None, 0.0, 3.1);
        assert_eq!(f.current(&heads, |h| *h), None);
    }
}
