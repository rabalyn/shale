//! The chips of forge addresses in notes (FRG-206, FRG-207, #1336): an address of an issue, a pull request, a commit or a repository of a followed repository is drawn as a chip
//! with the state and the title from the index, `shale#1062 Add-on search, open`, and a hover card says title, state, labels, last change and CI. Only the look: the text of
//! the note is never changed, and an address the index does not know, of another instance, or with the add-on off is the plain link of today (the decorator answers none).
//!
//! The lookups read the snapshot ([`super::index`]) and nothing else: no request, no disk, no scan of the entries (a map by the normalised address, FRG-207). A click opens the item in
//! the window of the forges (`app::open_chip`), Ctrl+click (Cmd on a Mac) the browser. The reading view and the rendered lines of the editor (FRG-217, #1490) ask once per link they lay out
//! or plan in a frame; a new snapshot ([`super::index::install`]) says so to `link_chip` (`generation`), so that the editor asks the chips of its note again and measures its lines anew when one of them says another thing.

use super::index::{self, Entry, Thing};
use super::{Ci, ItemState};
use crate::i18n::{tr, tr_args};
use crate::link_chip::{Chip, Decorator, Tone};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// The longest title a chip shows, in characters; a longer one is cut with a mark.
pub const MAX_TITLE: usize = 60;
/// The most chips kept for the addresses a layout asked about; the reading view asks again in every frame, and a chip is made of words of the language file.
const MAX_KEPT: usize = 512;

/// The chips made for the snapshot with this number, by the address as the note writes it.
type Kept = (u64, HashMap<String, Option<Chip>>);

fn kept() -> &'static Mutex<Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(Default::default)
}

#[cfg(test)]
thread_local! {
    /// How many chips were made (found in the snapshot and worded) on this thread so far (tests count work, never time).
    pub static MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_TITLE {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(MAX_TITLE - 1).collect();
    cut.push('…');
    cut
}

/// The glyph of a state, with no words (what a line of the search shows: it is made on a thread that does not know the language of the window).
pub fn glyph(state: ItemState) -> &'static str {
    match state {
        ItemState::Open => "●",
        ItemState::Merged | ItemState::Closed => "✓",
        ItemState::Draft | ItemState::Unknown => "○",
    }
}

/// The glyph, the words and the colour of an issue's or a pull request's state.
fn state_parts(state: ItemState) -> (&'static str, String, Tone) {
    match state {
        ItemState::Open => (glyph(state), tr("forge-state-open"), Tone::Good),
        ItemState::Merged => (glyph(state), tr("forge-state-merged"), Tone::Done),
        ItemState::Closed => (glyph(state), tr("forge-state-closed"), Tone::Muted),
        ItemState::Draft => (glyph(state), tr("forge-state-draft"), Tone::Muted),
        ItemState::Unknown => (glyph(state), tr("forge-state-unknown"), Tone::Muted),
    }
}

/// The glyph, the words and the colour of a CI state; none for no result.
fn ci_parts(ci: Ci) -> Option<(&'static str, String, Tone)> {
    Some(match ci {
        Ci::Passed => ("✓", tr("forge-ci-passed"), Tone::Good),
        Ci::Failed => ("×", tr("forge-ci-failed"), Tone::Bad),
        Ci::Pending => ("○", tr("forge-ci-pending"), Tone::Warn),
        Ci::Running => ("●", tr("forge-ci-running"), Tone::Warn),
        Ci::Cancelled => ("○", tr("forge-ci-cancelled"), Tone::Muted),
        Ci::Skipped => ("○", tr("forge-ci-skipped"), Tone::Muted),
        Ci::Unknown => ("○", tr("forge-ci-unknown"), Tone::Muted),
        Ci::None => return None,
    })
}

/// The chip of an entry: `shale#1062 Add-on search, open` for an issue or a pull request, the subject and the CI state for a commit, the name for a repository.
pub fn chip_of(e: &Entry) -> Chip {
    let title = cut(&e.title);
    match e.thing {
        Thing::Issue | Thing::Pull => {
            let (icon, words, tone) = state_parts(e.state);
            Chip { icon, bare: format!("{} {title}, {words}", e.tag()), tone }
        }
        Thing::Commit => match ci_parts(e.ci) {
            Some((icon, words, tone)) => Chip { icon, bare: format!("{} {title}, {words}", e.tag()), tone },
            None => Chip { icon: "○", bare: format!("{} {title}", e.tag()), tone: Tone::Muted },
        },
        Thing::Repo => Chip { icon: "○", bare: e.long_tag(), tone: Tone::Muted },
    }
}

/// The lines of the hover card of an entry (FRG-206): the title, the state and the repository, the labels, the author and the last change, and CI. `now` is seconds since 1970.
pub fn card_of(e: &Entry, now: i64) -> Vec<String> {
    let mut lines = vec![if e.title.is_empty() { e.long_tag() } else { e.title.clone() }];
    let state = match e.thing {
        Thing::Issue | Thing::Pull => {
            let (icon, words, _) = state_parts(e.state);
            format!("{icon} {words} · {}", e.long_tag())
        }
        Thing::Commit | Thing::Repo => e.long_tag(),
    };
    lines.push(state);
    if !e.labels.is_empty() {
        lines.push(tr_args("forge-card-labels", &[("labels", e.labels.join(", ").as_str())]));
    }
    let ago = super::text::ago(now, e.updated);
    if !ago.is_empty() {
        let mut line = tr_args("forge-card-updated", &[("ago", ago.as_str())]);
        if !e.author.is_empty() {
            line.push_str(" · ");
            line.push_str(&tr_args("forge-card-author", &[("author", e.author.as_str())]));
        }
        lines.push(line);
    }
    if let Some((icon, words, _)) = ci_parts(e.ci) {
        lines.push(tr_args("forge-card-ci", &[("state", format!("{icon} {words}").as_str())]));
    }
    lines
}

/// The decorator of the forge add-on for [`crate::link_chip`]: it reads the snapshot of the window.
pub struct Chips;

impl Decorator for Chips {
    fn chip(&self, url: &str) -> Option<Chip> {
        let snap = index::current()?;
        let mut kept = kept().lock().unwrap_or_else(|e| e.into_inner());
        if kept.0 != snap.number {
            *kept = (snap.number, HashMap::new());
        }
        if let Some(known) = kept.1.get(url) {
            return known.clone();
        }
        #[cfg(test)]
        MADE.with(|c| c.set(c.get() + 1));
        let made = snap.find_address(url).map(chip_of);
        if kept.1.len() >= MAX_KEPT {
            kept.1.clear();
        }
        kept.1.insert(url.to_string(), made.clone());
        made
    }

    fn card(&self, url: &str) -> Vec<String> {
        let Some(snap) = index::current() else { return Vec::new() };
        snap.find_address(url).map(|e| card_of(e, crate::time::now())).unwrap_or_default()
    }
}
