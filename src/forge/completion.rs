//! `[[g ` in the editor (FRG-204, FRG-205, FRG-207, #1336): the rows of the completion for what is typed after the prefix, made from the snapshot of the index only, and the plain Markdown
//! link a pick writes. Nothing here asks the network, the add-on or the disk: an item that is not in the index costs no request until the person opens it (FRG-207).
//!
//! * **The order** is the match first (in tiers, so that two matches that are about equally good are ranked by what follows), then the repositories the person follows, then
//!   what the window showed lately, then the open ones before the closed, then the newest (FRG-204).
//! * **The link** is `[repo#1062](address)` or `[repo#1062 Title](address)` by the setting; the address is the forge's own, on the account's server (the snapshot keeps none
//!   for an item that has another one), and the label and the address are made by [`crate::link_prefix::markdown_link`] so that a title from a forge can neither end the link nor
//!   begin another construct. A note keeps working when the add-on is removed: it holds a plain `https` address and nothing else (FRG-205).

use super::index::{self, Entry, Snapshot, Viewed};
use super::search;
use crate::i18n::tr;
use crate::link_pages::Rest;
use crate::link_prefix::{Listing, Row, Source, MAX_ROWS};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The rows that come with each further step towards the end of the list (FRG-238).
pub const PAGE: usize = 4 * MAX_ROWS;
/// The width of a tier of the match score: scores that differ by less count as equal and the next rule decides.
const TIER: i32 = 100;

/// What a link's label is made of (the setting `link_label`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LabelStyle {
    /// `repo#1062`
    #[default]
    Short,
    /// `repo#1062 Title`
    WithTitle,
}

impl LabelStyle {
    /// The style a setting names: `title` is the one with the title, anything else the short one.
    pub fn parse(setting: &str) -> LabelStyle {
        if setting.trim().eq_ignore_ascii_case("title") {
            LabelStyle::WithTitle
        } else {
            LabelStyle::Short
        }
    }

    fn code(self) -> u8 {
        match self {
            LabelStyle::Short => 0,
            LabelStyle::WithTitle => 1,
        }
    }

    fn of_code(code: u8) -> LabelStyle {
        if code == 1 {
            LabelStyle::WithTitle
        } else {
            LabelStyle::Short
        }
    }
}

static STYLE: AtomicU8 = AtomicU8::new(0);

/// The style of the labels the window uses now.
pub fn style() -> LabelStyle {
    LabelStyle::of_code(STYLE.load(Ordering::Relaxed))
}

/// Sets the style of the labels: the window does it from the setting.
pub fn set_style(style: LabelStyle) {
    STYLE.store(style.code(), Ordering::Relaxed);
}

/// The link a pick of `e` writes, none for an entry without an address (FRG-212).
pub fn link_of(e: &Entry, style: LabelStyle) -> Option<String> {
    let address = e.address.as_deref()?;
    let label = match style {
        LabelStyle::Short => e.tag(),
        LabelStyle::WithTitle if e.title.is_empty() || e.thing == index::Thing::Repo => e.tag(),
        // (the title is from a forge: it must not begin a tag, a comment, a task date or any other construct of a note, FRG-205)
        LabelStyle::WithTitle => format!("{} {}", e.tag(), crate::link_prefix::inert_words(&e.title)),
    };
    Some(crate::link_prefix::markdown_link(&label, address))
}

/// The row of an entry: its tag and title, the state and the repository after them, and the link.
fn row_of(e: &Entry, style: LabelStyle) -> Option<Row> {
    let link = link_of(e, style)?;
    let label = if e.title.is_empty() || e.thing == index::Thing::Repo { e.tag() } else { format!("{} {}", e.tag(), e.title) };
    let detail = match e.thing {
        index::Thing::Issue | index::Thing::Pull => format!("{} · {}", super::list::state_text(e.state), e.repo),
        index::Thing::Commit | index::Thing::Repo => e.repo.clone(),
    };
    Some(Row { label, detail, link, download: None })
}

/// The first rows for `typed` (at most [`MAX_ROWS`]): only entries with an address are offered. With nothing typed it is the followed repositories, what was viewed lately,
/// the open ones and the newest.
#[cfg(test)]
pub fn rows(snap: &Snapshot, typed: &str, style: LabelStyle, viewed: &[Viewed]) -> Vec<Row> {
    first_rows(snap, typed, style, viewed, MAX_ROWS).0
}

/// The first `most` rows of the whole ranked list, and whether there are more. All matches are ranked, so a longer list begins with the rows of a shorter one.
fn first_rows(snap: &Snapshot, typed: &str, style: LabelStyle, viewed: &[Viewed], most: usize) -> (Vec<Row>, bool) {
    let typed = typed.trim();
    let mut ranked: Vec<(usize, i32)> = if typed.is_empty() {
        snap.entries().iter().enumerate().filter(|(_, e)| e.address.is_some()).map(|(at, _)| (at, 0)).collect()
    } else {
        search::local(snap, typed, usize::MAX).into_iter().filter(|f| snap.entries()[f.at].address.is_some()).map(|f| (f.at, f.score)).collect()
    };
    let key = |c: &(usize, i32)| {
        let e = &snap.entries()[c.0];
        let seen = viewed.iter().position(|v| e.is_viewed(v)).unwrap_or(usize::MAX);
        (std::cmp::Reverse(c.1.div_euclid(TIER)), std::cmp::Reverse(e.own), seen, std::cmp::Reverse(e.is_open()), std::cmp::Reverse(e.updated), c.0)
    };
    ranked.sort_by_key(key);
    let mut all = ranked.into_iter().filter_map(|(at, _)| row_of(&snap.entries()[at], style));
    let rows = all.by_ref().take(most).collect();
    (rows, all.next().is_some())
}

/// The listing for `typed`: the rows, and the line that says what to do when there are none.
#[cfg(test)]
pub fn listing(snap: Option<&Snapshot>, typed: &str, style: LabelStyle, viewed: &[Viewed]) -> Listing {
    listing_of(snap, typed, style, viewed, MAX_ROWS).0
}

/// [`listing`] with the first `most` rows, and whether there are more.
fn listing_of(snap: Option<&Snapshot>, typed: &str, style: LabelStyle, viewed: &[Viewed], most: usize) -> (Listing, bool) {
    let header = tr("forge-link-header");
    match snap {
        Some(s) if !s.is_empty() => {
            let (rows, more) = first_rows(s, typed, style, viewed, most);
            let hint = rows.is_empty().then(|| tr("forge-link-nomatch"));
            (Listing { header, rows, hint }, more)
        }
        _ => (Listing { header, rows: Vec::new(), hint: Some(tr("forge-link-empty")) }, false),
    }
}

/// How far the person has gone down the list that is open.
#[derive(Default)]
struct Reached {
    typed: String,
    /// rows beyond the first [`MAX_ROWS`]
    further: usize,
    more: bool,
    listed: usize,
}

/// The source of the `[[g ` list: the snapshot of the window, the labels' style of the setting and what was viewed lately. It lists a page more each time the
/// person moves near the end (FRG-238).
#[derive(Default)]
pub struct Links {
    reached: Mutex<Reached>,
    /// further pages asked for so far: moves the revision
    asked: AtomicU64,
}

impl Links {
    fn reached(&self) -> MutexGuard<'_, Reached> {
        self.reached.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Source for Links {
    fn list(&self, typed: &str) -> Listing {
        let snap = index::current();
        let mut reached = self.reached();
        if reached.typed != typed {
            (reached.typed, reached.further) = (typed.to_string(), 0);
        }
        let (listing, more) = listing_of(snap.as_deref(), typed, style(), &index::recently_viewed(), MAX_ROWS + reached.further);
        (reached.more, reached.listed) = (more, listing.rows.len());
        listing
    }

    fn revision(&self) -> u64 {
        let number = index::current().map_or(0, |s| s.number).wrapping_mul(31).wrapping_add(index::views()).wrapping_mul(31).wrapping_add(u64::from(style().code()));
        number.wrapping_mul(31).wrapping_add(self.asked.load(Ordering::Relaxed))
    }

    fn rest(&self) -> Rest {
        let reached = self.reached();
        if reached.more {
            Rest::More
        } else if reached.listed > MAX_ROWS {
            Rest::All
        } else {
            Rest::Unknown
        }
    }

    fn more(&self) {
        let mut reached = self.reached();
        if reached.more {
            // (only one page for the rows that are listed now: the next one is asked for when these are here)
            (reached.further, reached.more) = (reached.further + PAGE, false);
            self.asked.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn closed(&self) {
        *self.reached() = Reached::default();
    }
}
