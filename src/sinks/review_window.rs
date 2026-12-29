//! The state of the window before a push, as a type with no drawing in it (XWIKI-179 to XWIKI-184, #1414, #1179). It holds the ticks and the answers and says, from
//! them, **what is asked next** (the notes of a review), **what is listed**, **what the button says and does**; the window only draws it and the app only carries out what
//! [`Go`] says. Links come through a [`LinkSource`] (the core's finder, a stand-in in a test); the review comes from [`Reviewed`].
//!
//! Rules it keeps (each is a test): nothing is ticked by default; a tick brings the note's own links in and an untick takes back what only it brought, a link
//! cycle is followed once; an unticked, unmarked note is never asked about; a review for an older set of ticks is dropped; while a review is on its way the button
//! is off; an overwrite tick is taken back when the text shown with it changed; no overwrite is offered when there is no review; the confirmation of plain-text links
//! needs no review at all; a note the plan leaves out (too big, or refused by the gate: `left_out`) is in neither the notes that go nor the ticks, and the window
//! says so (XWIKI-192).

use super::links::{Linked, Standing};
use shale_source_protocol::{ReviewPage, ReviewState, SinkOutcome, SinkOverwrite, MAX_REVIEW_PAGES};
use std::collections::{BTreeMap, BTreeSet};

/// What a review came to (`extension::sink::review` makes it from the answer of the add-on).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reviewed {
    pub outcome: SinkOutcome,
    /// The add-on's words when the outcome is not `done`, or the host's when the review could not be made.
    pub summary: String,
    /// The pages that may be drawn, by the order the add-on gave.
    pub pages: Vec<ReviewPage>,
    /// One line per rule that dropped something (never a text of a page), for the log.
    pub dropped: Vec<String>,
}

impl Reviewed {
    pub fn failed(why: impl Into<String>) -> Reviewed {
        Reviewed { outcome: SinkOutcome::Failed, summary: why.into(), pages: Vec::new(), dropped: Vec::new() }
    }

    /// Whether the review was made: only then are pages offered, and only then an overwrite (XWIKI-186).
    pub fn done(&self) -> bool {
        self.outcome == SinkOutcome::Done
    }
}

/// The most linked notes a person can tick in one window (XWIKI-180).
pub const MAX_TICKED: usize = 200;

/// Where the links of a note come from: the core's finder, or a stand-in.
pub trait LinkSource {
    fn links(&self, key: &str) -> Vec<Linked>;
}

impl<F: Fn(&str) -> Vec<Linked>> LinkSource for F {
    fn links(&self, key: &str) -> Vec<Linked> {
        self(key)
    }
}

/// What the window is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Before a push of some notes: the links of those notes, and the pages their push refuses.
    BeforePush,
    /// From the report of a push: only the pages that were refused, to overwrite (XWIKI-179).
    OverwriteOnly,
}

/// What the last review said, and what it was about.
#[derive(Clone, Debug)]
struct Answer {
    keys: BTreeSet<String>,
    pages: BTreeMap<String, ReviewPage>,
    /// the hash of each note's copy in the plan the review was made from (XWIKI-184)
    hashes: BTreeMap<String, String>,
}

/// One linked note in a list of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub linked: Linked,
    pub ticked: bool,
    /// what the review says of its page, once it is there (`None`: still checking, or no review)
    pub state: Option<ReviewState>,
    /// the note is beyond the [`MAX_REVIEW_PAGES`] a review is asked about: **not checked**, never "checking…" (XWIKI-179)
    pub unchecked: bool,
}

/// What the window lists, from the ticks and the answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// published notes whose page is new or not up to date, or that were ticked to go along
    pub along: Vec<Row>,
    /// notes that can be marked (ticked or not)
    pub unmarked: Vec<Row>,
    /// notes that cannot be marked, with the reason
    pub cannot: Vec<Linked>,
    /// the links that would be plain text and were not confirmed before: the note and the target
    pub plain_asked: Vec<(String, Linked)>,
    /// the same, confirmed once before: listed folded, not asked again
    pub plain_folded: Vec<(String, Linked)>,
    /// the keys of the pages that go and that the push would refuse
    pub refused: Vec<String>,
    /// the notes the plan leaves out, with the reason: they are not sent and have no tick (XWIKI-192)
    pub left_out: Vec<(String, String)>,
}

/// What the button is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub label: String,
    pub enabled: bool,
}

/// What the button does (XWIKI-182, XWIKI-184).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Go {
    /// the notes the push writes, `only` of it
    pub only: Vec<String>,
    /// the keys that are sent in all: the notes that go and the pages to overwrite; the comparison before the marks and the push's own are made for exactly these (XWIKI-184)
    pub sent: Vec<String>,
    /// the ticked notes that are marked first
    pub mark: Vec<String>,
    /// the pages confirmed to be overwritten, as shown
    pub overwrite: Vec<SinkOverwrite>,
    /// the hash of each going note's copy the review was made from
    pub hashes: BTreeMap<String, String>,
    /// the links confirmed as plain text, to be remembered once the push has started (XWIKI-181)
    pub remember: Vec<(String, String)>,
    /// every link that is plain text now, asked or confirmed before: what the memory keeps (XWIKI-181)
    pub plain_now: Vec<(String, String)>,
}

/// The state of the window.
#[derive(Clone, Debug)]
pub struct Window {
    mode: Mode,
    roots: Vec<String>,
    ticked: BTreeSet<String>,
    /// the pages ticked to be overwritten, each **with the confirmation as it was shown when it was ticked** (version, date, both texts, files): that is what is sent, and a new review that shows the page otherwise takes the tick back
    overwrite: BTreeMap<String, SinkOverwrite>,
    /// the exact links (note, target) that were on the list when the person ticked the confirmation: it counts only while the list asked now is within it (XWIKI-181)
    confirmed_plain: Option<BTreeSet<(String, String)>>,
    remembered: BTreeSet<(String, String)>,
    offered: bool,
    answer: Option<Answer>,
    /// the set a review in flight is for
    in_flight: Option<BTreeSet<String>>,
    failed: Option<String>,
    /// the plan could not be built (a note Shale could not read, DATA-034): nothing can be published, which is not a review that failed (XWIKI-186); cleared by [`Window::changed`] and by a review that is made
    no_plan: Option<String>,
    /// overwrite ticks that were taken back, with why (XWIKI-179)
    pub taken_back: Vec<(String, String)>,
    /// notes or pages that changed while the window was open (XWIKI-184)
    pub changed_meanwhile: BTreeSet<String>,
    /// the notes the plan leaves out (key, reason), as the reviews told, of the roots, the ticked and the linked published notes: **sticky until [`Window::changed`]**, because the plan's
    /// list depends on the ticks and the window must not flip between two reviews (XWIKI-192)
    left_out: BTreeMap<String, String>,
}

fn plural(n: usize) -> String {
    format!("{n} page{}", if n == 1 { "" } else { "s" })
}

impl Window {
    /// A window for `roots`, the notes that go (`BeforePush`) or the refused pages (`OverwriteOnly`). `offered` is whether the sink gives a review at all
    /// (XWIKI-186); `remembered` the links confirmed once before (XWIKI-181). Nothing is ticked.
    pub fn new(mode: Mode, roots: Vec<String>, offered: bool, remembered: BTreeSet<(String, String)>) -> Window {
        Window {
            mode,
            roots,
            ticked: BTreeSet::new(),
            overwrite: BTreeMap::new(),
            confirmed_plain: None,
            remembered,
            offered,
            answer: None,
            in_flight: None,
            failed: None,
            no_plan: None,
            taken_back: Vec::new(),
            changed_meanwhile: BTreeSet::new(),
            left_out: BTreeMap::new(),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The notes that go: the roots and the ticked notes that are reached from them through ticked notes (an untick takes back what only it brought; a cycle is
    /// followed once). Empty in `OverwriteOnly`, where only the ticked overwrites go.
    pub fn going(&self, src: &dyn LinkSource) -> Vec<String> {
        self.walk(src).0
    }

    /// The roots the plan does not leave out: the notes that go, or the refused pages.
    fn live_roots(&self) -> Vec<String> {
        self.roots.iter().filter(|r| !self.left_out.contains_key(*r)).cloned().collect()
    }

    /// A link to a note the plan leaves out is plain text in the page, so it stands as a note that cannot be published, with the plan's reason (XWIKI-192, XWIKI-181).
    fn as_left_out(&self, mut l: Linked) -> Linked {
        if let Some(why) = self.left_out.get(&l.key) {
            l.standing = Standing::Cannot(why.clone());
        }
        l
    }

    fn walk(&self, src: &dyn LinkSource) -> (Vec<String>, Vec<(String, Linked)>) {
        if self.mode == Mode::OverwriteOnly {
            return (Vec::new(), Vec::new());
        }
        let mut going: Vec<String> = Vec::new();
        for r in self.live_roots() {
            if !going.contains(&r) {
                going.push(r);
            }
        }
        let mut edges: Vec<(String, Linked)> = Vec::new();
        let mut i = 0;
        while i < going.len() {
            let from = going[i].clone();
            for l in src.links(&from).into_iter().map(|l| self.as_left_out(l)) {
                if self.ticked.contains(&l.key) && !matches!(l.standing, Standing::Cannot(_)) && !going.contains(&l.key) {
                    going.push(l.key.clone());
                }
                edges.push((from.clone(), l));
            }
            i += 1;
        }
        (going, edges)
    }

    /// The notes a review is asked about: the notes that go and the published notes they link to (their page's state is what the window says), at most
    /// [`MAX_REVIEW_PAGES`]. In `OverwriteOnly` the refused pages. Empty when no review is offered.
    pub fn ask_keys(&self, src: &dyn LinkSource) -> Vec<String> {
        if !self.offered {
            return Vec::new();
        }
        let mut keys: Vec<String> = match self.mode {
            Mode::OverwriteOnly => self.live_roots(),
            Mode::BeforePush => {
                let (going, edges) = self.walk(src);
                let mut keys = going.clone();
                for (_, l) in &edges {
                    if l.standing == Standing::Published && !keys.contains(&l.key) {
                        keys.push(l.key.clone());
                    }
                }
                keys
            }
        };
        keys.truncate(MAX_REVIEW_PAGES);
        keys
    }

    /// The notes that would be asked about beyond [`MAX_REVIEW_PAGES`]: they are **not checked**, the window says so, and no overwrite is offered for them (XWIKI-179).
    pub fn unchecked(&self, src: &dyn LinkSource) -> BTreeSet<String> {
        if !self.offered {
            return BTreeSet::new();
        }
        let asked: BTreeSet<String> = self.ask_keys(src).into_iter().collect();
        let (going, edges) = self.walk(src);
        let all = match self.mode {
            Mode::OverwriteOnly => self.live_roots(),
            Mode::BeforePush => going.into_iter().chain(edges.iter().filter(|(_, l)| l.standing == Standing::Published).map(|(_, l)| l.key.clone())).collect(),
        };
        all.into_iter().filter(|k| !asked.contains(k)).collect()
    }

    /// The pages that carry an overwrite and are shown: in `BeforePush` only those of notes that go (a page whose note is not going is not in the list, so it is not
    /// written), in `OverwriteOnly` the refused pages of the window. The one place that says which ticks count (XWIKI-183).
    fn counted_overwrites(&self, src: &dyn LinkSource) -> Vec<String> {
        let going = match self.mode {
            Mode::BeforePush => Some(self.going(src)),
            Mode::OverwriteOnly => None,
        };
        self.overwrite.keys().filter(|k| going.as_ref().is_none_or(|g| g.contains(k)) && (self.mode == Mode::BeforePush || (!self.left_out.contains_key(*k) && self.roots.contains(k)))).cloned().collect()
    }

    /// The keys that are sent: the notes that go and the pages to overwrite (XWIKI-184).
    fn sent_keys(&self, src: &dyn LinkSource) -> Vec<String> {
        let mut keys = self.going(src);
        for k in self.counted_overwrites(src) {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        keys
    }

    /// An overwrite tick is taken back for a page that is not listed any more (its note does not go: it was unticked, or the note that brought it was), with the words
    /// (XWIKI-183). Ticking the note again does not bring the tick back.
    fn drop_unlisted_overwrites(&mut self, src: &dyn LinkSource) {
        let keep: BTreeSet<String> = self.counted_overwrites(src).into_iter().collect();
        let gone: Vec<String> = self.overwrite.keys().filter(|k| !keep.contains(*k)).cloned().collect();
        for k in gone {
            self.overwrite.remove(&k);
            self.taken_back.push((k, "its note does not go any more, so its page is not overwritten".to_string()));
        }
    }

    /// The review to start now, if one is needed: the keys to ask. At most one is on its way; it is not asked again for a set that is answered or on its way.
    pub fn want_review(&mut self, src: &dyn LinkSource) -> Option<Vec<String>> {
        let keys = self.ask_keys(src);
        if keys.is_empty() || self.in_flight.is_some() || self.failed.is_some() || self.no_plan.is_some() {
            return None;
        }
        let set: BTreeSet<String> = keys.iter().cloned().collect();
        if self.answer.as_ref().is_some_and(|a| a.keys == set) {
            return None;
        }
        self.in_flight = Some(set);
        Some(keys)
    }

    /// Whether the rows the review decides say "checking…" and the button is off (XWIKI-179).
    pub fn pending(&self, src: &dyn LinkSource) -> bool {
        let keys: BTreeSet<String> = self.ask_keys(src).into_iter().collect();
        !keys.is_empty() && self.failed.is_none() && self.no_plan.is_none() && self.answer.as_ref().is_none_or(|a| a.keys != keys)
    }

    /// The words when the review failed (no network, a refused login, a helper that does not answer): the plain push stays possible, no overwrite is offered.
    pub fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// The words when the plan could not be built: nothing can be published, no page is overwritten, and no note is said to be left out or gone (XWIKI-186).
    pub fn no_plan(&self) -> Option<&str> {
        self.no_plan.as_deref()
    }

    /// The plan could not be built, so no review was made and no push is possible (XWIKI-186): the button is off, `go` is none and no overwrite is offered.
    pub fn plan_failed(&mut self, why: String) {
        self.in_flight = None;
        self.no_plan = Some(why);
        self.answer = None;
        self.overwrite.clear();
    }

    /// A review could not even be started (the add-on cannot be launched, no data folder): the window says so and does not ask again (XWIKI-186).
    pub fn review_failed(&mut self, why: String) {
        self.in_flight = None;
        self.failed = Some(why);
        self.answer = None;
        self.overwrite.clear();
    }

    /// A review ended. One for another set than the one asked now is dropped (its keys differ from the current ones, or the person ticked since): `true` when it
    /// was taken. `hashes` are those of the plan it was made from, `left_out` the notes among `keys` that plan leaves out, with the reason (XWIKI-192). The set is compared with
    /// the one asked now **before** `left_out` is applied: the review answered what was asked; with the notes left out the next set is smaller, and one more review follows.
    pub fn review_arrived(&mut self, keys: &[String], reviewed: Reviewed, hashes: BTreeMap<String, String>, left_out: Vec<(String, String)>, src: &dyn LinkSource) -> bool {
        self.in_flight = None;
        let set: BTreeSet<String> = keys.iter().cloned().collect();
        let now: BTreeSet<String> = self.ask_keys(src).into_iter().collect();
        if set != now {
            return false;
        }
        // a plan was built for this review
        self.no_plan = None;
        self.leave_out(&set, left_out);
        if !reviewed.done() {
            self.failed = Some(if reviewed.summary.is_empty() { "the review could not be made".to_string() } else { reviewed.summary });
            self.answer = None;
            self.overwrite.clear();
            return true;
        }
        let pages: BTreeMap<String, ReviewPage> = reviewed.pages.into_iter().map(|p| (p.key.clone(), p)).collect();
        // an overwrite tick counts for the text that was shown with it (XWIKI-179)
        let ticks: Vec<(String, SinkOverwrite)> = self.overwrite.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (key, shown) in ticks {
            let why = match pages.get(&key).and_then(ReviewPage::overwrite) {
                None if pages.get(&key).is_some_and(|p| p.remote_text.too_large || p.new_text.too_large) => Some("its text is too large to show now, so it cannot be overwritten from this window"),
                None => Some("it can not be overwritten any more: the page is not refused as it was"),
                Some(o) if o.new_sha256 != shown.new_sha256 => Some("what Shale would write changed after you ticked it (you ticked a note it links to): look at it and tick it again"),
                Some(o) if o != shown => Some("the page on the server is not what it was when you ticked it: look at it and tick it again"),
                Some(_) => None,
            };
            if let Some(why) = why {
                self.overwrite.remove(&key);
                self.taken_back.push((key, why.to_string()));
            }
        }
        self.answer = Some(Answer { keys: set, pages, hashes });
        self.drop_unlisted_overwrites(src);
        true
    }

    /// The notes of `asked` that the plan leaves out stay out of the window until [`Window::changed`] (XWIKI-192): they lose their tick, an overwrite tick of their page is
    /// taken back with words, and they are in neither the notes that go nor the asked ones.
    fn leave_out(&mut self, asked: &BTreeSet<String>, left_out: Vec<(String, String)>) {
        for (key, why) in left_out.into_iter().filter(|(k, _)| asked.contains(k)) {
            self.ticked.remove(&key);
            if self.overwrite.remove(&key).is_some() {
                self.taken_back.push((key.clone(), format!("its note is not sent: {why}")));
            }
            self.left_out.insert(key, why);
        }
    }

    /// The page with the texts that were left out of the answer, asked for alone (EXT-328): it replaces the shown page only when it is the same page (same version, date and
    /// hashes of both texts), and then it can be ticked; `false` when it is not, and the caller shows the page anew.
    pub fn loaded(&mut self, page: ReviewPage) -> bool {
        let Some(shown) = self.answer.as_mut().and_then(|a| a.pages.get_mut(&page.key)) else { return false };
        let same = shown.remote == page.remote && shown.remote_text.sha256 == page.remote_text.sha256 && shown.new_text.sha256 == page.new_text.sha256 && shown.state == page.state;
        if same {
            *shown = page;
        }
        same
    }

    /// Ticks or unticks a linked note that the window lists: a published or an unmarked one, never one that cannot be marked, at most [`MAX_TICKED`].
    pub fn tick(&mut self, key: &str, on: bool, src: &dyn LinkSource) -> Result<(), String> {
        if !on {
            self.ticked.remove(key);
            self.drop_unlisted_overwrites(src);
            return Ok(());
        }
        if let Some(why) = self.left_out.get(key) {
            return Err(format!("this note is not sent: {why}"));
        }
        let (_, edges) = self.walk(src);
        match edges.iter().find(|(_, l)| l.key == key) {
            None => Err("this note is not linked from a note that goes".into()),
            Some((_, l)) if matches!(l.standing, Standing::Cannot(_)) => Err("this note cannot be published".into()),
            Some(_) if self.ticked.len() >= MAX_TICKED => Err(format!("at most {MAX_TICKED} linked notes can be ticked in one window")),
            Some(_) => {
                self.ticked.insert(key.to_string());
                Ok(())
            }
        }
    }

    #[cfg(test)]
    pub fn is_ticked(&self, key: &str) -> bool {
        self.ticked.contains(key)
    }

    /// Ticks or unticks the overwrite of a refused page: only with a review that shows the page as one that can be overwritten (XWIKI-183), and not while a
    /// new review is on its way.
    pub fn tick_overwrite(&mut self, key: &str, on: bool, src: &dyn LinkSource) -> Result<(), String> {
        if !on {
            self.overwrite.remove(key);
            return Ok(());
        }
        if self.no_plan.is_some() {
            return Err("nothing can be published, so nothing can be overwritten".into());
        }
        if self.failed.is_some() || !self.offered {
            return Err("there is no review, so nothing can be overwritten".into());
        }
        if self.pending(src) {
            return Err("the review is not there yet".into());
        }
        let shown = self.answer.as_ref().and_then(|a| a.pages.get(key)).and_then(ReviewPage::overwrite).ok_or("this page cannot be overwritten here")?;
        if self.mode == Mode::BeforePush && !self.going(src).iter().any(|g| g == key) {
            return Err("this page is not one of the pages that go".into());
        }
        self.overwrite.insert(key.to_string(), shown);
        self.taken_back.retain(|(k, _)| k != key);
        Ok(())
    }

    pub fn is_overwrite_ticked(&self, key: &str) -> bool {
        self.overwrite.contains_key(key)
    }

    /// The person ticked the line that confirms the plain-text links (XWIKI-181).
    /// The confirmation is for **the links on the list now**: it holds those pairs and counts only while the list asked is within them, so a link that a later tick
    /// brought onto the list is not published as plain text, nor remembered, without having been confirmed (XWIKI-181).
    pub fn confirm_plain(&mut self, on: bool, src: &dyn LinkSource) {
        self.confirmed_plain = on.then(|| self.listing(src).plain_asked.iter().map(|(from, l)| (from.clone(), l.key.clone())).collect());
    }

    /// Whether the confirmation covers every link asked now (true for a list that is empty).
    pub fn plain_confirmed(&self, src: &dyn LinkSource) -> bool {
        let asked: BTreeSet<(String, String)> = self.listing(src).plain_asked.iter().map(|(from, l)| (from.clone(), l.key.clone())).collect();
        asked.is_empty() || self.confirmed_plain.as_ref().is_some_and(|c| asked.is_subset(c))
    }

    /// Whether the line of the confirmation is ticked, for its box: it is, while it covers the list.
    pub fn plain_line_ticked(&self, src: &dyn LinkSource) -> bool {
        self.confirmed_plain.is_some() && self.plain_confirmed(src)
    }

    /// What the review says of the page of `key`, once it is there.
    pub fn page(&self, key: &str) -> Option<&ReviewPage> {
        self.answer.as_ref().and_then(|a| a.pages.get(key))
    }

    /// What is listed (XWIKI-179, XWIKI-180, XWIKI-181).
    pub fn listing(&self, src: &dyn LinkSource) -> Listing {
        let mut out = Listing::default();
        let unchecked = self.unchecked(src);
        let (going, edges) = self.walk(src);
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (from, l) in &edges {
            let ticked = self.ticked.contains(&l.key) && going.contains(&l.key);
            let state = self.page(&l.key).map(|p| p.state.clone());
            if l.standing != Standing::Published && !going.contains(&l.key) {
                let pair = (from.clone(), l.key.clone());
                if self.remembered.contains(&pair) {
                    out.plain_folded.push((from.clone(), l.clone()));
                } else {
                    out.plain_asked.push((from.clone(), l.clone()));
                }
            }
            if !seen.insert(l.key.clone()) {
                continue;
            }
            match &l.standing {
                // (a note the plan leaves out is in its own section, not here)
                Standing::Cannot(_) if self.left_out.contains_key(&l.key) => {}
                Standing::Cannot(_) => out.cannot.push(l.clone()),
                Standing::Unmarked => out.unmarked.push(Row { linked: l.clone(), ticked, state, unchecked: unchecked.contains(&l.key) }),
                Standing::Published => {
                    let behind = matches!(state, Some(ReviewState::New | ReviewState::Changed));
                    if ticked || behind {
                        out.along.push(Row { linked: l.clone(), ticked, state, unchecked: unchecked.contains(&l.key) });
                    }
                }
            }
        }
        let candidates: Vec<String> = match self.mode {
            Mode::OverwriteOnly => self.live_roots(),
            Mode::BeforePush => going,
        };
        out.refused = candidates.into_iter().filter(|k| self.page(k).is_some_and(|p| p.state == ReviewState::Refused)).collect();
        out.left_out = self.left_out.iter().map(|(k, why)| (k.clone(), why.clone())).collect();
        out
    }

    /// The button: its words, with the numbers, and whether it can be pressed (XWIKI-179).
    pub fn button(&self, src: &dyn LinkSource) -> Button {
        let overwrite = self.counted_overwrites(src).len();
        let publish = self.going(src).len();
        let label = match (self.mode, publish, overwrite) {
            (Mode::OverwriteOnly, _, n) => format!("Overwrite {}", plural(n)),
            (Mode::BeforePush, p, 0) => format!("Publish {}", plural(p)),
            (Mode::BeforePush, p, n) => format!("Publish {}, overwrite {n}", plural(p)),
        };
        let enabled = self.no_plan.is_none() && !self.pending(src) && self.plain_confirmed(src) && publish + overwrite > 0;
        Button { label, enabled }
    }

    /// What pressing the button does, or none when it is off.
    pub fn go(&self, src: &dyn LinkSource) -> Option<Go> {
        if !self.button(src).enabled {
            return None;
        }
        let listing = self.listing(src);
        let (going, _) = self.walk(src);
        let mark = self.to_mark(src);
        let sent = self.sent_keys(src);
        let overwrite: Vec<SinkOverwrite> = self.counted_overwrites(src).iter().filter_map(|k| self.overwrite.get(k).cloned()).collect();
        let hashes = self.answer.as_ref().map(|a| a.hashes.iter().filter(|(k, _)| sent.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
        let remember = listing.plain_asked.iter().map(|(from, l)| (from.clone(), l.key.clone())).collect();
        let plain_now = listing.plain_asked.iter().chain(listing.plain_folded.iter()).map(|(from, l)| (from.clone(), l.key.clone())).collect();
        Some(Go { only: going, sent, mark, overwrite, hashes, remember, plain_now })
    }

    /// The ticked notes that go and are not marked: they are marked first (XWIKI-182), and the review's plan has them with the mark in memory (EXT-331).
    pub fn to_mark(&self, src: &dyn LinkSource) -> Vec<String> {
        let (going, edges) = self.walk(src);
        let unmarked: BTreeSet<&str> = edges.iter().filter(|(_, l)| l.standing == Standing::Unmarked).map(|(_, l)| l.key.as_str()).collect();
        going.iter().filter(|k| self.ticked.contains(*k) && unmarked.contains(k.as_str())).cloned().collect()
    }

    /// The notes of the push whose copy is not the one the review was made from (XWIKI-184): `now` are the hashes of the plan built just before the write.
    /// Compared are the keys that are sent (`sent`, [`Go::sent`]) **and that the review was asked about** (a review is asked about at most [`MAX_REVIEW_PAGES`] notes; the
    /// ones beyond go as in a plain push, the window said they were not checked, and they have no hash to compare): one of those that is missing now, or has another hash,
    /// counts as moved; one the review had no copy of and the plan has none of is the same. **A note that is not sent itself but changed a page that is sent is not caught here: the add-on compares the text it would write with
    /// the hash that was confirmed (`new_sha256`, EXT-329) and writes nothing when it differs.**
    pub fn moved(&self, sent: &[String], now: &BTreeMap<String, String>) -> Vec<String> {
        let Some(a) = &self.answer else { return Vec::new() };
        sent.iter().filter(|k| a.keys.contains(*k) && a.hashes.get(*k) != now.get(*k)).cloned().collect()
    }

    /// Notes or pages changed while the window was open, or a confirmed overwrite the add-on did not write because the page moved (`stale`, EXT-329): their
    /// review is dropped (a new one is asked), their overwrite ticks are taken back, and the window says so (XWIKI-184).
    pub fn changed(&mut self, keys: &[String]) {
        self.answer = None;
        self.in_flight = None;
        self.no_plan = None;
        self.left_out.clear();
        for k in keys {
            self.changed_meanwhile.insert(k.clone());
            if self.overwrite.remove(k).is_some() {
                self.taken_back.push((k.clone(), "it changed while this window was open".to_string()));
            }
        }
    }
}
