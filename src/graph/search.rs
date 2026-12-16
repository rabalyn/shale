//! The search of a graph view (LINK-077 to LINK-084, #1343): the term that is part of the view's look, its kind, and the state that asks the search worker for the hits
//! and keeps what it answered. Only the hits are nodes (LINK-078); the build reads the match set as a `HashSet` of keys (`build::Hits`).
//!
//! Nothing here runs on the drawing thread but the bookkeeping of a frame: the text is checked once for a text (`Cache`, QUERY-013), the question goes to the shared
//! worker under a queue of the view's own (QUERY-014), and the answer is taken when it is in (QUERY-018).

use super::build::Hits;
use super::{back, GraphView};
use crate::i18n::{tr, tr_args};
use crate::note_types::Registry;
use crate::search_all::query::{Cache, Checked};
use crate::search_all::{structure, Lease, MatchLine, MatchLines, Request, SearchWorker, Snapshot, DEBOUNCE};
use crate::search_sources::{Kind, Prefixes, Selection, NO_PREFIX};
use crate::vault::Vault;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

/// The text of a term is cut at this many characters when it is read from a file (LINK-077, LINK-046).
pub const TEXT_MAX: usize = 500;
/// The depth of a term is at most this (LINK-079).
pub const DEPTH_MAX: usize = 10;
/// How many matching lines of a hit the tooltip shows (LINK-082).
const LINES: usize = 3;

/// The search term of a graph view, with its kind and its depth: part of the view's `Look` (LINK-077), so it is saved with the view and its versions.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct Term {
    /// the text as typed, with the prefix of the kind if it has one; blank: no term
    pub text: String,
    /// the id of the add-on whose notes the term looks for (LINK-084); empty: notes
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// how many links from a hit the notes shown are at most (LINK-079); 0: only the hits
    #[serde(skip_serializing_if = "is_zero")]
    pub depth: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Term {
    /// No text, the kind notes and depth 0: what a view without a search has, and what is not written to its file.
    pub fn is_default(&self) -> bool {
        *self == Term::default()
    }

    /// Whether there is text that could be a term.
    pub fn typed(&self) -> bool {
        !self.text.trim().is_empty()
    }

    /// The term of a file that is read (LINK-046): the text without control characters and at most [`TEXT_MAX`] characters, a kind that is a valid add-on id or
    /// none, a depth of at most [`DEPTH_MAX`].
    pub fn clean(self) -> Term {
        let text: String = self.text.chars().filter(|c| !c.is_control()).take(TEXT_MAX).collect();
        let kind = if crate::registry::Key::new(&self.kind, "x").is_ok() { self.kind } else { String::new() };
        Term { text, kind, depth: self.depth.min(DEPTH_MAX) }
    }

    /// The term "Show in graph" of the sidebar search makes (NAV-082): its text as typed (checked already: the sidebar checks its text once for a text, QUERY-013), and
    /// the kind of its prefix or else of the tab that is soloed. A source the graph has no notes of is refused with its name.
    pub(crate) fn from_checked(checked: &Checked, solo: Option<Kind>) -> Result<Term, Refused> {
        let kind = match checked.prefix {
            Some(sel) => kind_of_selection(sel)?,
            None => solo.map_or(Ok(String::new()), kind_of)?,
        };
        Ok(Term { text: checked.text.clone(), kind, depth: 0 }.clean())
    }
}

/// Why a source is not in the graph (LINK-084).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// Mail, Posts or Chat (the group's name): their hits make no nodes
    Source(&'static str),
    /// a prefix that names several add-ons
    Several,
}

impl Refused {
    /// The reason in words: “Mail is not in the graph”.
    pub(crate) fn message(&self) -> String {
        match self {
            Refused::Source(name) => tr_args("graph-search-refused", &[("source", *name)]),
            Refused::Several => tr("graph-search-several"),
        }
    }
}

/// The kind of one tab of the search: notes (empty), the id of an add-on, or a refusal for the sources that make no nodes (LINK-084).
fn kind_of(kind: Kind) -> Result<String, Refused> {
    if kind == Kind::NOTES {
        Ok(String::new())
    } else if kind.key().is_core() {
        Err(Refused::Source(kind.group()))
    } else {
        Ok(kind.key().addon().to_string())
    }
}

/// The kind a prefix names: one with notes in it is notes, one with mail, posts or chat in it is refused, one with add-ons only must name one add-on.
fn kind_of_selection(sel: Selection) -> Result<String, Refused> {
    let mut notes = false;
    let mut addons: Vec<String> = vec![];
    for kind in sel.kinds() {
        match kind_of(kind)? {
            id if id.is_empty() => notes = true,
            id if !addons.contains(&id) => addons.push(id),
            _ => {}
        }
    }
    match (notes, addons.len()) {
        (true, _) | (false, 0) => Ok(String::new()),
        (false, 1) => Ok(addons.remove(0)),
        _ => Err(Refused::Several),
    }
}

/// What a text of the field is: what is wrong with it and where (the bytes to underline), the kind it asks for, and whether it searches (LINK-077, LINK-084).
pub(super) struct Judged {
    pub span: Option<Range<usize>>,
    pub reason: Option<String>,
    pub kind: String,
    pub active: bool,
}

/// Judge a checked text: the error of the query (QUERY-008), or the prefix of a source that has no notes (underlined with its reason, as QUERY-006 tells what a source
/// lacks), else the kind (the prefix decides while the text has one, LINK-084; `stored` is the kind of the buttons) and whether there is anything to search for.
pub(super) fn judge(checked: &Checked, stored: &str) -> Judged {
    if let Some(e) = checked.error() {
        return Judged { span: Some(e.span.clone()), reason: Some(e.reason.clone()), kind: stored.to_string(), active: false };
    }
    let kind = match checked.prefix {
        Some(sel) => kind_of_selection(sel),
        None => Ok(stored.to_string()),
    };
    match kind {
        Ok(kind) => Judged { span: None, reason: None, kind, active: checked.expr().is_some() },
        Err(why) => Judged { span: Some(0..checked.text[..checked.body].trim_end().len()), reason: Some(why.message()), kind: stored.to_string(), active: false },
    }
}

/// A kind the field offers besides notes (LINK-084): an add-on that declared note types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Offered {
    pub addon: String,
    /// the name of the button: the add-on's search source, or its id when it has none
    pub label: String,
    /// the letter of its prefix, when it has a search source with one
    pub letter: Option<char>,
}

/// The add-ons that declared note types and are on, in the order of the registry (LINK-084). Mail, Posts, Chat and an add-on without note types have no notes.
pub(super) fn offered(registry: &Registry, prefixes: Prefixes) -> Vec<Offered> {
    let mut out: Vec<Offered> = vec![];
    for t in registry.list().iter().filter(|t| !t.dimmed) {
        let Some(id) = t.addon.as_deref() else { continue };
        if out.iter().any(|o| o.addon == id) {
            continue;
        }
        let source = Kind::all().find(|k| !k.key().is_core() && k.key().addon() == id);
        out.push(Offered { addon: id.to_string(), label: source.map_or_else(|| id.to_string(), |k| k.group().to_string()), letter: source.map(|k| prefixes.letter(k)).filter(|c| *c != NO_PREFIX) });
    }
    out
}

/// A question that is on the worker: its number, and the snapshot it asks about (the lines of the hits are read from its texts, LINK-082).
struct Asked {
    id: u64,
    snapshot: Arc<Snapshot>,
}

/// One matching line of a hit with the heading above it (LINK-082).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct HitLine {
    pub heading: Option<String>,
    pub line: MatchLine,
}

/// What the view keeps of its search besides the term (LINK-077, LINK-083): the text of the field, the check of it, the queue of the worker and the answer.
#[derive(Default)]
pub(super) struct Search {
    /// the text of the field, ahead of the view's term while the typing has not settled
    pub edit: String,
    /// when the text of the field last changed and is not in the view yet
    pub typed_at: Option<Instant>,
    /// the check of the text of the field, made again only when the text changes (QUERY-013)
    pub check: Cache,
    /// the check of the term of the view
    committed: Cache,
    /// the letters of the prefixes, as the settings have them
    pub prefixes: Prefixes,
    /// the queue of the worker that is this view's own (QUERY-014)
    lease: Option<Lease>,
    asked: Option<Asked>,
    /// the text and the state of the vault the last question was for
    made_for: Option<(String, (u64, u64))>,
    /// when the vault was first seen changed since the last question
    stale_since: Option<Instant>,
    /// the keys of the notes that match: the answer to the last question that was taken
    pub hits: HashSet<String>,
    lines: MatchLines,
    snapshot: Option<Arc<Snapshot>>,
    /// an answer was taken since the term started
    pub answered: bool,
    /// the search ended early on its budget (QUERY-010)
    pub partial: bool,
    /// the last search failed because of an error in Shale: the graph says so and does not say "No notes match" (CRASH-012, #1463)
    pub failed: bool,
    /// whether the term searches, as of the last time it was worked out
    pub active: bool,
    /// give the field the keyboard in the next frame
    pub focus: bool,
    /// the lines of the hit hovered last, with their headings
    hover: Option<(String, Vec<HitLine>)>,
    /// how many questions were asked of the worker (the tests count it)
    #[cfg(test)]
    pub asks: usize,
}

impl Search {
    /// Whether a question is on the worker.
    pub fn pending(&self) -> bool {
        self.asked.is_some()
    }

    /// Forget the question and the answer; the field, the checks and the queue stay.
    fn forget(&mut self) {
        self.asked = None;
        self.made_for = None;
        self.stale_since = None;
        self.hits.clear();
        self.lines.clear();
        self.snapshot = None;
        self.answered = false;
        self.partial = false;
        self.failed = false;
        self.hover = None;
    }

    fn is_idle(&self) -> bool {
        self.made_for.is_none() && self.asked.is_none() && !self.answered && self.hits.is_empty()
    }
}

/// What the term means now, for the build and the field.
pub(super) struct State {
    /// there is a valid query to search for
    pub active: bool,
    /// the add-on whose notes the term looks for; none: notes
    pub addon: Option<String>,
    /// the add-on of the kind is on and has note types: when it is not, the term finds nothing and asks nothing (LINK-084)
    pub available: bool,
}

/// The heading above line `line` (0-based) of a note: the nearest heading line before it, written without its `#`s; none when no heading comes before it. The front
/// matter has no heading (LINK-082).
pub(super) fn heading_of(text: &str, line: usize) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let from = structure::body_start(&lines);
    let to = line.min(lines.len());
    (from..to).rev().find(|i| structure::is_heading(lines[*i])).map(|i| lines[i].trim().trim_start_matches('#').trim().to_string())
}

impl GraphView {
    /// The letters of the prefixes of the search, as the settings have them: when they change, a text with a prefix may mean another kind, so it is asked and built again
    /// (LINK-084).
    pub(super) fn set_prefixes(&mut self, prefixes: Prefixes) {
        if self.search.prefixes != prefixes {
            self.search.prefixes = prefixes;
            self.search.made_for = None;
            self.built = None;
        }
    }

    /// The term of the view (LINK-077).
    #[cfg(test)]
    pub(crate) fn term(&self) -> &Term {
        &self.term
    }

    /// Search for this term, with this kind and depth (cleaned, LINK-077). A change is saved later (LINK-072). A new text builds nothing until its answer is in
    /// (LINK-083); a new kind or depth, or a term that starts or stops, builds at the next frame. Whether it changed.
    pub(crate) fn set_term(&mut self, term: Term) -> bool {
        let term = term.clean();
        if self.term == term {
            return false;
        }
        let before = self.search.active;
        let old = std::mem::replace(&mut self.term, term);
        if old.text != self.term.text {
            self.search.edit.clone_from(&self.term.text);
            self.search.typed_at = None;
        }
        let after = self.term_state().active;
        if old.kind != self.term.kind || old.depth != self.term.depth || before != after {
            self.built = None;
        }
        self.save.changed(crate::scheduler::now());
        true
    }

    /// [`GraphView::set_term`] for a change the person made: it is a step of the history (LINK-077, LINK-054). Whether it changed.
    pub(crate) fn change_term(&mut self, term: Term) -> bool {
        let before = self.term.clone();
        let changed = self.set_term(term);
        if changed {
            self.history.record(back::Change::Search { before, after: self.term.clone() });
        }
        changed
    }

    /// What the term of the view means: whether it searches (there is a valid query), the add-on whose notes it looks for, and whether that add-on is on (LINK-084).
    pub(super) fn term_state(&mut self) -> State {
        let judged = judge(self.search.committed.get(&self.term.text, self.search.prefixes), &self.term.kind);
        let addon = (!self.term.kind.is_empty()).then(|| self.term.kind.clone());
        let available = addon.as_ref().is_none_or(|id| offered(&self.types, self.search.prefixes).iter().any(|o| o.addon == *id));
        self.search.active = judged.active;
        State { active: judged.active, addon, available }
    }

    /// The match set for the build, while the term searches (LINK-078).
    pub(super) fn hits_for<'a>(&'a self, state: &'a State) -> Option<Hits<'a>> {
        state.active.then_some(Hits { keys: &self.search.hits, addon: state.addon.as_deref(), depth: self.term.depth })
    }

    /// Work out which of the nodes are hits (LINK-081), once for each build.
    pub(super) fn flag_hits(&mut self) {
        let state = self.term_state();
        self.hit_flags = match self.hits_for(&state) {
            Some(h) => self.nodes.iter().map(|n| h.is_hit(n, &self.types)).collect(),
            None => vec![],
        };
        self.search.hover = None;
    }

    /// Whether the node `i` is a hit of the term (LINK-081).
    pub(super) fn is_hit(&self, i: usize) -> bool {
        self.hit_flags.get(i) == Some(&true)
    }

    /// What a frame does for the search (LINK-083): take the typing into the view when it has settled, ask the worker for what the term matches when the term or the
    /// vault is new, and take the answer when it is in. Nothing happens, and no repaint is asked for, while nothing changes.
    pub(super) fn search_tick(&mut self, vault: &Vault, worker: &mut SearchWorker, ctx: &egui::Context) {
        if self.term.text.is_empty() && self.search.is_idle() && self.search.typed_at.is_none() {
            return;
        }
        let now = crate::scheduler::now();
        if let Some(at) = self.search.typed_at {
            let waited = now.saturating_duration_since(at);
            if waited >= DEBOUNCE {
                self.search.typed_at = None;
                self.commit_edit();
            } else {
                ctx.request_repaint_after(DEBOUNCE - waited);
            }
        }
        let state = self.term_state();
        if !state.active {
            self.search_clear(worker);
            return;
        }
        if !state.available {
            // the add-on of the kind is off: nothing is asked, and the graph has no hit (LINK-084)
            if !self.search.answered {
                self.search_clear(worker);
                self.search.answered = true;
                self.built = None;
            }
            return;
        }
        self.search_take(worker);
        self.search_ask(vault, worker, now, ctx);
    }

    /// Take the text of the field into the view when it is a valid query of a kind the graph has (LINK-077); else the view stays as it was.
    fn commit_edit(&mut self) {
        let judged = judge(self.search.check.get(&self.search.edit, self.search.prefixes), &self.term.kind);
        if judged.reason.is_none() {
            let term = Term { text: self.search.edit.clone(), kind: judged.kind, depth: self.term.depth };
            self.change_term(term);
        }
    }

    /// The term does not search: give up the question on the worker and forget the answer (the graph is the whole graph again).
    fn search_clear(&mut self, worker: &mut SearchWorker) {
        if self.search.is_idle() {
            return;
        }
        if let Some(lease) = &self.search.lease {
            worker.cancel(lease.slot);
        }
        let had_hits = self.search.answered || !self.search.hits.is_empty();
        self.search.forget();
        if had_hits {
            self.built = None;
        }
    }

    /// Take the answer of the worker when it is in: the match set, and the lines of the hits. The graph is built again only when the match set changed (LINK-083).
    fn search_take(&mut self, worker: &mut SearchWorker) {
        let (Some(asked), Some(lease)) = (&self.search.asked, &self.search.lease) else { return };
        let Some(found) = worker.take(lease.slot, asked.id) else { return };
        let snapshot = asked.snapshot.clone();
        let hits: HashSet<String> = found.lane.iter().map(|p| crate::vault::rel_to_string(p)).collect();
        let changed = !self.search.answered || hits != self.search.hits;
        self.search.asked = None;
        self.search.hits = hits;
        self.search.lines = found.lines;
        self.search.snapshot = Some(snapshot);
        self.search.partial = found.stopped_early;
        self.search.failed = found.failed;
        self.search.answered = true;
        self.search.hover = None;
        if changed {
            self.built = None;
        }
    }

    /// Ask the worker for the notes the term matches when the term is not the one last asked, at once, or the vault changed since, after the debounce (LINK-083).
    fn search_ask(&mut self, vault: &Vault, worker: &mut SearchWorker, now: Instant, ctx: &egui::Context) {
        let stamp = (vault.uid, vault.generation);
        let made = self.search.made_for.as_ref();
        if made.is_some_and(|(t, s)| *t == self.term.text && *s == stamp) {
            self.search.stale_since = None;
            return;
        }
        let new_text = made.is_none_or(|(t, _)| *t != self.term.text);
        let since = *self.search.stale_since.get_or_insert(now);
        let waited = now.saturating_duration_since(since);
        if !new_text && waited < DEBOUNCE {
            ctx.request_repaint_after(DEBOUNCE - waited);
            return;
        }
        let snapshot = vault.search_snapshot();
        let checked = self.search.committed.get(&self.term.text, self.search.prefixes).clone();
        let slot = self.search.lease.get_or_insert_with(|| worker.lease()).slot;
        let id = worker.submit(slot, Request::block(snapshot.clone(), checked, LINES));
        self.search.asked = Some(Asked { id, snapshot });
        self.search.made_for = Some((self.term.text.clone(), stamp));
        self.search.stale_since = None;
        #[cfg(test)]
        {
            self.search.asks += 1;
        }
    }

    /// The first matching lines of the hit `i` with the heading above each, for the tooltip (LINK-082): found in the text of the snapshot the answer was made from, only
    /// for the hit hovered, and kept until another is. None for a note the depth brought and for a hit with no line (a tag, a path, a property).
    pub(super) fn hit_lines(&mut self, i: usize) -> Option<&[HitLine]> {
        if !self.is_hit(i) {
            return None;
        }
        let node = self.nodes.get(i)?;
        if self.search.hover.as_ref().is_none_or(|(k, _)| *k != node.key) {
            let rel = node.rel.as_ref()?;
            let lines = self.search.lines.get(rel)?;
            let text = self.search.snapshot.as_ref().and_then(|s| s.notes.iter().find(|n| n.file.rel == *rel)).and_then(|n| n.note.as_ref()).map(|n| n.text.as_str());
            let made: Vec<HitLine> = lines.iter().take(LINES).map(|l| HitLine { heading: text.and_then(|t| heading_of(t, l.line)), line: l.clone() }).collect();
            self.search.hover = Some((node.key.clone(), made));
        }
        self.search.hover.as_ref().map(|(_, lines)| lines.as_slice())
    }

    /// The line and column of the first match of the hit `i`, where a click opens the note (LINK-082).
    pub(super) fn first_match(&self, i: usize) -> Option<(usize, usize)> {
        if !self.is_hit(i) {
            return None;
        }
        let rel = self.nodes.get(i)?.rel.as_ref()?;
        self.search.lines.get(rel)?.first().map(|l| (l.line, l.col))
    }
}
