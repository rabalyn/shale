//! The one search over everything Shale has indexed (NAV-022): the text of notes, the mail index
//! and the post index, as one list of hits grouped by where they come from. Two views show it
//! and differ only in layout, so they differ only in the [`Query`] they ask with: the picker
//! (`Space f g`, a window that closes after a pick) and the sidebar search (Ctrl+Shift+F, narrow,
//! stays open, more lines per note). Both ask [`all_hits`], keep the list in [`Results`] (the
//! debounce of NAV-024) and move through it with [`next_block`] / [`prev_block`] (NAV-008).
//!
//! Wildcards (NAV-023): in notes the whole query is one pattern matched inside a line
//! (`*` any run of characters, `?` one character, case ignored); in mail and posts each word is
//! one term of the FTS5 query and every plain word is a prefix, a "phrase" is exact
//! (`fts_query::fts_query_wild`).
//! Everything is bounded (NAV-024): at most [`Query::limit`] hits per group, and a note search
//! stops scanning when its group is full.
//!
//! The search runs on a worker thread of the window, not on the thread that draws (QUERY-014):
//! the views ask [`SearchWorker`] with a [`Request`] (a [`Snapshot`] of the notes and the places
//! of the mail and post indexes) and [`Results`] takes the list when it arrives.

use crate::app::Action;
use crate::chat::archive::search::Snapshot as ChatSnapshot;
use crate::markdown;
use crate::picker::Hit;
use crate::search_sources::{Counts, Kind, Prefixes, Searches, Selection};
use crate::social::post_index::PostIndex;
use crate::vault::Vault;
use rusqlite::Connection;
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub mod deps;
pub mod matcher;
pub mod obsidian;
pub mod query;
mod snapshot;
pub mod structure;
pub mod worker;

use matcher::{Budget, Run, Stop};
use query::{Checked, Expr, Needle, Term, TermKind};
pub use snapshot::{SnapCache, Snapshot};

/// How many snapshots of the vault this thread made (tests, PERF-033).
#[cfg(test)]
pub(crate) fn snapshots_made() -> usize {
    snapshot::MADE.with(std::cell::Cell::get)
}
pub use worker::{Lease, Request, SearchWorker, Slot};

/// How many hits one group of the picker lists at most.
pub const GROUP_LIMIT: usize = 20;
/// How many lines of one note the picker lists at most.
pub const PICKER_NOTE_LINES: usize = 3;
/// How many hits one group of the sidebar lists at most.
pub const SIDEBAR_GROUP_LIMIT: usize = 200;
/// How many lines of one note the sidebar lists at most.
pub const SIDEBAR_NOTE_LINES: usize = 20;
/// How many characters a search compares before it ends early with a partial result
/// (QUERY-010). A wildcard comparison counts every step it takes, so `*a*a*a*b` over a long
/// line is not cheap.
pub const CHAR_BUDGET: u64 = 400_000_000;
/// How long a search runs before it ends early (QUERY-010).
pub const TIME_BUDGET: Duration = Duration::from_secs(5);
/// A list is made at most this often while typing (NAV-024).
pub const DEBOUNCE: Duration = Duration::from_millis(150);

/// What to look for and how much of it to list: the text, the size of the answer (which is all
/// that tells the views apart) and the sources to list. Every source is searched and counted
/// (NAV-052); `shown` and a prefix in the text (NAV-050) only choose which are listed.
#[derive(Clone, Copy, Debug)]
pub struct Query<'a> {
    /// what was typed, with its prefix
    pub text: &'a str,
    /// at most this many lines of one note
    pub note_lines: usize,
    /// at most this many hits in one group
    pub limit: usize,
    /// the letters of the prefixes
    pub prefixes: Prefixes,
    /// the sources listed when the text has no prefix: the default selection, or a solo
    pub shown: Selection,
    /// the text as checked (QUERY-007), kept by the view for as long as the text stays the same
    /// (QUERY-013); none: the search checks it itself
    pub checked: Option<&'a Checked>,
}

impl<'a> Query<'a> {
    /// What the picker asks: three lines per note, 20 hits per group.
    pub fn picker(text: &'a str) -> Query<'a> {
        Query { text, note_lines: PICKER_NOTE_LINES, limit: GROUP_LIMIT, prefixes: Prefixes::default(), shown: Selection::all(), checked: None }
    }

    /// What the sidebar asks: 20 lines per note, up to 200 hits per group.
    pub fn sidebar(text: &'a str) -> Query<'a> {
        Query { text, note_lines: SIDEBAR_NOTE_LINES, limit: SIDEBAR_GROUP_LIMIT, prefixes: Prefixes::default(), shown: Selection::all(), checked: None }
    }

    /// The same with the letters of the prefixes and the sources to list.
    pub fn with_sources(self, prefixes: Prefixes, shown: Selection) -> Query<'a> {
        Query { prefixes, shown, ..self }
    }

    /// The same with the check of its text, made once for the text (QUERY-013).
    pub fn with_checked(self, checked: &'a Checked) -> Query<'a> {
        Query { checked: Some(checked), ..self }
    }

    /// The check of the text: the one the view made, else made now.
    pub(crate) fn check(&self) -> std::borrow::Cow<'a, Checked> {
        self.checked.map_or_else(|| std::borrow::Cow::Owned(Checked::search(self.text, self.prefixes)), std::borrow::Cow::Borrowed)
    }

    /// Is there nothing to search for (no text apart from the prefix)? The list is empty then.
    pub fn is_blank(&self) -> bool {
        self.prefixes.parse(self.text).text.trim().is_empty()
    }

    /// The sources this query lists: those of its prefix, else `shown` (NAV-050).
    pub fn listed(&self) -> Selection {
        self.prefixes.parse(self.text).prefix.unwrap_or(self.shown)
    }
}

pub const NOTES: &str = "Notes";
pub const MAIL: &str = "Mail";
pub const POSTS: &str = "Posts";
pub const CHAT: &str = "Chat";

/// A line is only looked at up to this many characters (a minified file is one huge line).
const MAX_LINE_CHARS: usize = 2000;

/// The stores the sources besides the notes read from; a closed one is none.
pub struct Stores<'a> {
    /// the mail index, when the mail store is open
    pub mail: Option<&'a Connection>,
    pub posts: Option<&'a PostIndex>,
    pub chat: Option<&'a ChatSnapshot>,
}

impl Stores<'_> {
    /// Is there anything of the source to search? (Notes always are; a source of an extension is
    /// asked.) The post index is always open: with no post in it there is nothing to say (QUERY-006).
    fn is_open(&self, kind: Kind) -> bool {
        match kind {
            Kind::MAIL => self.mail.is_some(),
            Kind::POSTS => self.posts.is_some_and(|p| p.count(None) > 0),
            Kind::CHAT => self.chat.is_some(),
            _ => true,
        }
    }
}

/// How mail is searched (the `run` of its [`SearchSource`](crate::search_sources::SearchSource)): none while the store is closed.
pub fn mail_run(stores: &Stores, query: &Query) -> Option<Vec<Hit>> {
    let db = stores.mail?;
    Some(tracing::info_span!("flow.vault_search.search_mail", peer = "mail_index").in_scope(|| mail_hits(db, query)))
}

/// How posts are searched.
pub fn posts_run(stores: &Stores, query: &Query) -> Option<Vec<Hit>> {
    let index = stores.posts?;
    Some(tracing::info_span!("flow.vault_search.search_posts", peer = "post_index").in_scope(|| post_hits(index, query)))
}

/// How chat is searched.
pub fn chat_run(stores: &Stores, query: &Query) -> Option<Vec<Hit>> {
    let chat = stores.chat?;
    Some(tracing::info_span!("flow.vault_search.search_chat", peer = "chat_state").in_scope(|| chat_hits(chat, query)))
}

/// What the sources of the picker read from.
pub struct Ctx<'a> {
    pub vault: &'a Vault,
    /// the mail index, when the mail store is open
    pub mail: Option<&'a Connection>,
    pub posts: &'a PostIndex,
    /// the chat state, whose loaded messages are the fourth source (CHAT-417)
    pub chat: Option<&'a crate::chat::state::ChatState>,
}

impl Ctx<'_> {
    /// The state of the data the sources read: it changes when a note is edited, added or
    /// removed (or the vault is another). The mail and post indexes do not count their changes,
    /// so a new mail or post (and a chat message that was loaded) shows when the text is typed again.
    pub fn stamp(&self) -> (u64, u64) {
        // (hits that an add-on's server search gave late move the second number too, so the list is made again for the same text, FRG-202)
        (self.vault.uid, self.vault.generation ^ crate::search_sources::late_hits().rotate_left(40))
    }

    /// Is a chat account set up? Then Chat has a button and its loaded messages are searched.
    pub fn chat_open(&self) -> bool {
        self.chat.is_some_and(|c| !c.accounts.is_empty())
    }

    /// The messages the window has loaded, copied for the search worker (CHAT-417); none while no
    /// chat account is set up.
    pub fn chat_snapshot(&self) -> Option<ChatSnapshot> {
        self.chat.filter(|c| !c.accounts.is_empty()).map(|c| crate::chat::archive::search::snapshot(c, None))
    }
}

/// Where the match of the pattern at the start of `text` ends (a count of characters), if it
/// matches. The end of the text is not anchored: the match is over when the pattern is. Every
/// step is paid from `fuel`; with none left the pattern does not match (QUERY-010).
fn matches_at(pat: &[char], text: &[char], fuel: &mut u64) -> Option<usize> {
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    // counted in a local (it stays in a register) and given back at the end
    let mut left = *fuel;
    let found = loop {
        if left == 0 {
            break None;
        }
        left -= 1;
        if p == pat.len() {
            break Some(t);
        }
        if pat[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if t < text.len() && (pat[p] == '?' || pat[p] == text[t]) {
            p += 1;
            t += 1;
        } else {
            match star {
                Some((sp, st)) if st < text.len() => {
                    star = Some((sp, st + 1));
                    p = sp + 1;
                    t = st + 1;
                }
                _ => break None,
            }
        }
    };
    *fuel = left;
    found
}

/// The bytes of `line` of the first match of the wildcard pattern, ignoring case (a match is
/// the text from where the pattern starts to where it is over, NAV-057). `pat` is lower case
/// already. A pattern without wildcards is the plain search of the sidebar (same offsets). The
/// characters compared are paid from `fuel`, which is empty (0) when the budget is used up.
fn find_wild(line: &str, pat: &str, fuel: &mut u64) -> Option<Range<usize>> {
    // (in a table row a bar is written `\|`: the name is found as it reads, NBX-016)
    find_as_written(line, pat, fuel).or_else(|| (pat.contains('|') && line.contains("\\|")).then(|| find_as_written(line, &pat.replace('|', "\\|"), fuel)).flatten())
}

/// [`find_wild`] in the bytes of the line as they are.
fn find_as_written(line: &str, pat: &str, fuel: &mut u64) -> Option<Range<usize>> {
    if !pat.contains(['*', '?']) {
        *fuel = fuel.saturating_sub(line.len().min(MAX_LINE_CHARS * 4) as u64);
        let start = markdown::find_ci(line, pat)?;
        return Some(start..start + crate::search_render::matched_len(&line[start..], pat));
    }
    let pat: Vec<char> = pat.chars().collect();
    // the buffers of one line are kept for the next (a search looks at every line of the vault)
    thread_local! {
        static BUFFERS: std::cell::RefCell<(Vec<usize>, Vec<char>)> = const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
    }
    BUFFERS.with_borrow_mut(|(offsets, text)| {
        offsets.clear();
        text.clear();
        for (i, c) in line.char_indices().take(MAX_LINE_CHARS) {
            offsets.push(i);
            text.push(c.to_lowercase().next().unwrap_or(c));
        }
        *fuel = fuel.saturating_sub(text.len() as u64);
        (0..text.len()).find_map(|i| matches_at(&pat, &text[i..], fuel).map(|n| offsets[i]..offsets.get(i + n).copied().unwrap_or(line.len())))
    })
}

/// [`scan_notes`] of the notes of a vault as they are now, without a way to stop it and without
/// a budget.
#[cfg(any(test, feature = "bench"))]
pub fn note_hits(vault: &Vault, query: &Query) -> Vec<Hit> {
    let notes = vault.search_snapshot();
    let checked = query.check();
    let Some(expr) = checked.expr() else { return vec![] };
    // (as the search panel reads: a diagram's lines count)
    let cancel = AtomicBool::new(false);
    let mut run = Run::new(&notes, &cancel, Budget::new(u64::MAX, Duration::from_secs(3600)));
    run.diagrams = true;
    scan_notes(&notes, query, expr, &mut run)
}

/// The notes that match the query, in the order of the vault's files, and for each the lines of
/// its text terms (at most `query.note_lines` per note): a line is one hit; a note whose name
/// matches but no line, or that matches by its fields only, is one hit for the note. A note
/// matches as a whole (QUERY-004); the lines are then those with a text term that is not under a
/// NOT. The scan ends at the next line once `run` says stop, the flag of a newer query
/// (QUERY-017) or the budget (QUERY-010); what it found so far is returned and `run.stopped` says why.
pub fn scan_notes(notes: &Snapshot, query: &Query, expr: &Expr, run: &mut Run) -> Vec<Hit> {
    let texts = expr.needles();
    // one text term alone: a note matches when a line or its name does, which is what its hits are
    // looked for with anyway, so the note is read once, not once to match and once for its hits
    let only_text = matches!(expr, Expr::Term(Term { kind: TermKind::Text(_), .. }));
    let mut out = Vec::new();
    for (idx, s) in notes.notes.iter().enumerate() {
        let scanned = match &s.formula {
            // the TeX of a formula SVG is not in a note's text: it is matched as a whole, also for one text term (NAV-075)
            Some(formula) => run.note_matches(expr, idx).and_then(|matched| if matched { formula_hits(s, formula, &texts, query, run, &mut out) } else { Ok(()) }),
            None if only_text => run.begin_note().and_then(|()| note_lines(s, &texts, query, run, &mut out, true)),
            None => run.note_matches(expr, idx).and_then(|matched| if matched { note_lines(s, &texts, query, run, &mut out, false) } else { Ok(()) }),
        };
        if let Err(stop) = scanned {
            run.stopped = Some(stop);
            break;
        }
        if out.len() >= query.limit {
            break;
        }
    }
    out
}

/// The hits of one note that matches: the lines of its text terms, else its name when a text
/// term matches it, else the note itself. With `unmatched` it is not known yet that the note
/// matches: when neither a line nor its name has the text, it has no hit.
fn note_lines(s: &snapshot::SnapNote, texts: &[Needle], query: &Query, run: &mut Run, out: &mut Vec<Hit>, unmatched: bool) -> Result<(), Stop> {
    let f = &s.file;
    let name = f.display_name();
    let before = out.len();
    if let (Some(n), false) = (s.text_note(run.diagrams), texts.is_empty()) {
        for (i, line) in crate::own::output::search_lines(&n.text).enumerate() {
            let mut found = None;
            for pat in texts {
                if found.is_none() {
                    found = run.find_needle(line, *pat)?;
                }
            }
            if let Some(found) = found {
                let shown: String = line.trim().chars().take(crate::search_render::MAX_SHOWN_CHARS).collect();
                // the found text in the shown one: it starts after the white space that is cut off
                let lead = line.len() - line.trim_start().len();
                let marks = shown_marks(&shown, found.start.saturating_sub(lead)..found.end.saturating_sub(lead));
                let (rel, col) = (f.rel.clone(), found.start);
                out.push(Hit::new(NOTES, shown, format!("{name}  ·  {}", markdown::line_numbers::label(markdown::front_matter_lines(&n.text), i)), Action::GotoMatch { rel, line: i, col }).marked(marks));
                if out.len() >= query.limit || out.len() - before >= query.note_lines {
                    break;
                }
            }
        }
    }
    if out.len() == before {
        let mut found = None;
        for pat in texts {
            if found.is_none() {
                found = run.find_needle(&name, *pat)?;
            }
        }
        let open = Action::Open { rel: f.rel.clone(), new_tab: false };
        match found {
            Some(found) => out.push(Hit::new(NOTES, name, "name".into(), open).marked(vec![found])),
            None if unmatched => {}
            None => out.push(Hit::new(NOTES, name, "note".into(), open)),
        }
    }
    Ok(())
}

/// PPL-069: a value that waits is found as text of the note it belongs to: every text term of the query is in it or in the note's name, and
/// at least one is in the value. The hit names the field and says that the value is not accepted.
pub fn waiting_hits(notes: &Snapshot, waiting: &[crate::people::waiting::Entry], query: &Query, cancel: &AtomicBool) -> Vec<Hit> {
    use crate::people::waiting::{title, What};
    let checked = &*query.check();
    let Some(expr) = checked.expr().filter(|_| query.listed().contains(Kind::NOTES) && !waiting.is_empty()) else { return Vec::new() };
    let needles = expr.needles();
    let mut run = Run::new(notes, cancel, Budget::standard());
    let mut out = Vec::new();
    for e in waiting {
        let (What::Stored { field, value, .. } | What::New { field, value, .. }) = &e.what else { continue };
        let name = title(&e.note);
        let (mut in_value, mut all) = (false, !needles.is_empty());
        for needle in &needles {
            let found = run.find_needle(value, *needle).ok().flatten().is_some();
            in_value |= found;
            all &= found || run.find_needle(&name, *needle).ok().flatten().is_some();
        }
        if in_value && all {
            let open = Action::Open { rel: e.note.clone(), new_tab: false };
            out.push(Hit::new(NOTES, format!("{field}: {value}"), format!("{name}  ·  not accepted yet"), open));
            if out.len() >= query.limit {
                break;
            }
        }
    }
    out
}

/// One line of a note that a query block lists under it (QUERY-049): its text as the search lists
/// it (trimmed and cut), the found text marked in it, and where it is in the note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchLine {
    /// 0-based line number
    pub line: usize,
    /// the byte of the line where the found text starts
    pub col: usize,
    pub text: String,
    /// the found text: byte ranges of `text`
    pub marks: Vec<Range<usize>>,
}

/// The matching lines of the notes a query block found, by note.
pub type MatchLines = std::collections::HashMap<std::path::PathBuf, Vec<MatchLine>>;

/// The lines of the text terms of `expr` in each of the notes `found` (the notes it matched as a
/// whole, [`Run::match_notes`]), at most `per_note` of each (QUERY-049). Only these notes are read
/// again, by the worker after the match, so a block over a large vault costs what it lists. The
/// budget of `run` is shared with the match: when it ends, the notes left have no lines and
/// `run.stopped` says why.
pub fn match_lines(snapshot: &Snapshot, expr: &Expr, found: &[std::path::PathBuf], per_note: usize, run: &mut Run) -> MatchLines {
    let index: std::collections::HashMap<&std::path::PathBuf, usize> = snapshot.notes.iter().enumerate().map(|(i, n)| (&n.file.rel, i)).collect();
    let texts = expr.needles();
    let query = Query { text: "", note_lines: per_note, limit: usize::MAX, prefixes: Prefixes::default(), shown: Selection::all(), checked: None };
    let mut out = MatchLines::new();
    if texts.is_empty() {
        return out;
    }
    for rel in found {
        let Some(&idx) = index.get(rel) else { continue };
        let mut hits = Vec::new();
        if let Err(stop) = run.begin_note().and_then(|()| note_lines(&snapshot.notes[idx], &texts, &query, run, &mut hits, false)) {
            run.stopped = Some(stop);
            break;
        }
        let lines: Vec<MatchLine> = hits
            .into_iter()
            .filter_map(|h| match h.action {
                Action::GotoMatch { line, col, .. } => Some(MatchLine { line, col, text: h.title, marks: h.marks }),
                _ => None,
            })
            .collect();
        if !lines.is_empty() {
            out.insert(rel.clone(), lines);
        }
    }
    out
}

/// The hits of a formula SVG that matches (NAV-075): the file, listed with its TeX (the found text
/// marked), and under it the notes that embed it, each at the line of the embed (at most
/// `query.note_lines`). A click on the file opens it as a formula, a click on a note opens the note
/// at the embed. An SVG that no note embeds is the file alone.
fn formula_hits(s: &snapshot::SnapNote, formula: &crate::math::svg::FormulaSvg, texts: &[Needle], query: &Query, run: &mut Run, out: &mut Vec<Hit>) -> Result<(), Stop> {
    let name = s.file.display_name();
    let mut found = None;
    for (i, line) in formula.tex.lines().enumerate() {
        for pat in texts {
            if found.is_none() {
                found = run.find_needle(line, *pat)?.map(|r| (i, r));
            }
        }
    }
    let (line, range) = found.map_or((0, None), |(i, r)| (i, Some(r)));
    let tex_line = formula.tex.lines().nth(line).unwrap_or("");
    let shown: String = tex_line.trim().chars().take(crate::search_render::MAX_SHOWN_CHARS).collect();
    let lead = tex_line.len() - tex_line.trim_start().len();
    let marks = range.map(|r| shown_marks(&shown, r.start.saturating_sub(lead)..r.end.saturating_sub(lead))).unwrap_or_default();
    let used = match s.embedded_by.len() {
        0 => "not in a note".to_string(),
        1 => "in 1 note".to_string(),
        n => format!("in {n} notes"),
    };
    out.push(Hit::new(NOTES, shown, format!("formula  ·  {name}  ·  {used}"), Action::OpenFormula { rel: s.file.rel.clone() }).marked(marks));
    for e in s.embedded_by.iter().take(query.note_lines) {
        let shown: String = e.text.chars().take(crate::search_render::MAX_SHOWN_CHARS).collect();
        let note = e.rel.file_name().map(|n| markdown::strip_md_ext(&n.to_string_lossy()).to_string()).unwrap_or_default();
        out.push(Hit::new(NOTES, shown, format!("{note}  ·  {}", markdown::line_numbers::label(e.front, e.line)), Action::GotoMatch { rel: e.rel.clone(), line: e.line, col: e.col }));
    }
    Ok(())
}

/// The found text `range` as the marks of the shown text: cut at its end, none when it is not in it.
fn shown_marks(shown: &str, range: Range<usize>) -> Vec<Range<usize>> {
    let end = range.end.min(shown.len());
    if range.start < end && shown.is_char_boundary(range.start) && shown.is_char_boundary(end) {
        std::iter::once(range.start..end).collect()
    } else {
        vec![]
    }
}

pub fn mail_hits(db: &Connection, query: &Query) -> Vec<Hit> {
    crate::mail::db::search(db, query.text, None, query.limit, 0)
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            let title = if m.subject.trim().is_empty() { "(no subject)".to_string() } else { m.subject.clone() };
            let marks = crate::search_render::word_marks(&title, query.text);
            Hit::new(MAIL, title, format!("{}  ·  {}", m.from, m.folder), Action::open_mail(m)).marked(marks)
        })
        .collect()
}

pub fn post_hits(index: &PostIndex, query: &Query) -> Vec<Hit> {
    let now = crate::time::now();
    index
        .search_wild(query.text, query.limit)
        .into_iter()
        .map(|h| {
            let age = crate::social::feed_ui::age_text(h.created_at, now);
            let marks = crate::search_render::word_marks(&h.snippet, query.text);
            Hit::new(POSTS, h.snippet.clone(), format!("{}  ·  @{}  ·  {age}", h.author_name, h.author_handle), Action::open_post(h)).marked(marks)
        })
        .collect()
}

/// The loaded chat messages that match the text, newest first (CHAT-417): the words of the text
/// must be in the message or its sender, `from:` and `in:` limit the sender and the room. A hit
/// opens the room scrolled to the message (CHAT-419).
pub fn chat_hits(chat: &ChatSnapshot, query: &Query) -> Vec<Hit> {
    let now = crate::time::now();
    chat.search(query.text, query.limit)
        .into_iter()
        .map(|h| {
            let age = crate::social::feed_ui::age_text(h.ts, now);
            let marks = crate::search_render::word_marks(&h.snippet, query.text);
            Hit::new(CHAT, h.snippet.clone(), format!("{}  ·  {}  ·  {age}", h.sender, h.room_name), Action::open_chat_message(h.chat, h.event_id, h.thread)).marked(marks)
        })
        .collect()
}

/// A source that does not take the query, and what in it keeps it out (QUERY-006).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub kind: Kind,
    /// the field or operator the source lacks, as it is typed (`status:`, `#`, `OR`)
    pub what: String,
}

impl Skipped {
    /// "Mail: not searched for `status:`"
    pub fn message(&self) -> String {
        format!("{}: not searched for `{}`", self.kind.group(), self.what)
    }
}

/// What a search found: the hits of every source, in the order of the sources, and how many each
/// source found. No counts: nothing was searched for.
#[derive(Default)]
pub struct Found {
    pub hits: Vec<Hit>,
    pub counts: Option<Counts>,
    /// the work budget was used up: the hits are partial (QUERY-010)
    pub stopped_early: bool,
    /// The notes a board lane matched, in the order of the vault (QUERY-019); a lane asks for these
    /// and gets no hits.
    pub lane: Vec<std::path::PathBuf>,
    /// The lines under each of those notes, when the request asked for them (a query block, QUERY-049).
    pub lines: MatchLines,
    /// the sources the query was not asked of, because it has a field they lack (QUERY-006)
    pub skipped: Vec<Skipped>,
    /// The tags and properties of the notes, for a vocabulary request (QUERY-030); no hits.
    pub vocab: Option<std::sync::Arc<crate::search_form::vocab::Vocab>>,
    /// The search failed because of an error in Shale (CRASH-012, #1463): there is no result. It is not "nothing found", and a view says so in plain words.
    pub failed: bool,
}

impl Found {
    /// What the worker answers when a search panicked: no result, marked as a failure.
    pub fn failure() -> Found {
        Found { failed: true, ..Found::default() }
    }
}

/// What a source with only text and a few fields takes of a query: its terms side by side, as
/// the text it searches for; or what it lacks. `fields` are the field words of the source.
fn foreign_text(checked: &Checked, expr: &Expr, fields: &[(&str, &str)]) -> Result<String, String> {
    let terms = expr.flat_terms().map_err(str::to_string)?;
    let mut parts = Vec::new();
    for term in terms {
        match &term.kind {
            TermKind::Text(_) => {}
            TermKind::Prop { key, .. } if fields.iter().any(|(f, _)| f.eq_ignore_ascii_case(key)) => {}
            TermKind::Prop { key, .. } => return Err(format!("{key}:")),
            TermKind::Tag(_) => return Err("#".into()),
            TermKind::Path(_) => return Err("path:".into()),
            TermKind::Due(_) => return Err("due:".into()),
            TermKind::Links(_) => return Err("links:".into()),
            TermKind::Blocked => return Err("blocked".into()),
            TermKind::Blocking => return Err("blocking".into()),
            TermKind::Orphan => return Err("orphan".into()),
            TermKind::NoBacklinks => return Err("no-backlinks".into()),
            TermKind::File(_) => return Err("file:".into()),
            TermKind::Regex { .. } => return Err("/regular expression/".into()),
            TermKind::Case(_) => return Err("match-case:".into()),
            TermKind::Has(_) | TermKind::Empty(_) => return Err("[property]".into()),
            TermKind::Compare { key, .. } => return Err(format!("{key}:")),
            TermKind::Within { part, .. } => return Err(format!("{}:", crate::search_all::query::part_word(*part))),
            TermKind::Task { .. } => return Err("task:".into()),
        }
        parts.push(checked.source(term));
    }
    Ok(parts.join(" "))
}

/// The one add-on source that `query` lists alone and the text [`search_within`] gives it, none when it lists anything else, is blank or is not valid. It gets the text the very
/// same way, so what a view says is asked is what the search of its list is for. No add-on is named: the source is any whose search is an add-on's (FRG-202).
pub fn chosen_addon(query: &Query) -> Option<(crate::registry::Key, String)> {
    if query.is_blank() {
        return None;
    }
    let checked = &*query.check();
    let expr = checked.expr()?;
    let listed = query.listed();
    let kind = Kind::all().find(|k| matches!(k.source().how, Searches::Addon(_)) && listed == Selection::only(*k))?;
    let text = foreign_text(checked, expr, &[]).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| (kind.source().key.clone(), text.to_string()))
}

/// A view of the search draws `query`: says what it asks of an add-on's server ([`crate::search_sources::search_drawn`]) and gives the query back, so that a caller that must
/// not grow has no line to add.
pub fn note_drawn(query: Query<'_>) -> Query<'_> {
    crate::search_sources::search_drawn(chosen_addon(&query));
    query
}

/// Search every source for the query, without its prefix: notes, then mail (while the mail
/// store is open), then posts. Which of them are listed is [`Query::listed`]'s to say. None when
/// `cancel` was set: the search was given up and its hits are not to be used (QUERY-017).
pub fn search_in(notes: &Snapshot, mail: Option<&Connection>, posts: Option<&PostIndex>, chat: Option<&ChatSnapshot>, query: &Query, cancel: &AtomicBool) -> Option<Found> {
    search_within(notes, mail, posts, chat, query, cancel, Budget::standard())
}

/// [`search_in`] with the work budget of the notes given (QUERY-010).
pub fn search_within(notes: &Snapshot, mail: Option<&Connection>, posts: Option<&PostIndex>, chat: Option<&ChatSnapshot>, query: &Query, cancel: &AtomicBool, budget: Budget) -> Option<Found> {
    let checked = &*query.check();
    // (a query that did not pass the check is not run: the view shows the error, QUERY-008)
    let Some(expr) = checked.expr() else { return Some(Found::default()) };
    let _flow = tracing::info_span!("flow.vault_search", peer = "search_view").entered();
    let mut run = Run::new(notes, cancel, budget);
    run.diagrams = true;
    let mut hits = tracing::info_span!("flow.vault_search.search_notes", peer = "vault").in_scope(|| scan_notes(notes, query, expr, &mut run));
    let mut counts = Counts::default();
    counts.set(Kind::NOTES, hits.len());
    let mut skipped = Vec::new();
    let mut own_stopped = false;
    let stores = Stores { mail, posts, chat };
    // (the other sources, in the order of the registry: each takes the query as text when it has no term that its fields lack)
    for kind in Kind::all() {
        let how = kind.source().how;
        // (the items of an add-on are found in the index the host keeps for it, a text with no field words, EXT-021)
        let fields = match how {
            Searches::Notes => continue,
            Searches::Text { fields, .. } => fields,
            Searches::Addon(_) => &[],
        };
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        // (an add-on whose notes are layout notes sends no `changes`: its source also reads the notes of its family folders with the whole
        // query language, as the search of notes does, EXT-282)
        let mut own = Vec::new();
        let mut scoped = false;
        if let Searches::Addon(addon) = how {
            if let Some(scope) = addon.notes().filter(|s| !s.is_empty()) {
                scoped = true;
                let only = notes.restricted(|n| n.note.as_ref().is_some_and(|i| scope.admits(&n.file.rel, &i.text)));
                let mut within = Run::new(&only, cancel, budget);
                own = scan_notes(&only, query, expr, &mut within);
                own_stopped |= within.stopped == Some(Stop::Budget);
                for h in &mut own {
                    h.group = kind.group();
                }
            }
        }
        match foreign_text(checked, expr, fields) {
            Ok(text) => {
                let found = match how {
                    Searches::Text { run, .. } => run(&stores, &Query { text: &text, ..*query }),
                    // (an add-on is told whether the person chose it alone: only then may it ask a server for the text, FRG-202)
                    Searches::Addon(addon) => Some(addon.run_chosen(&text, query.limit, query.listed() == Selection::only(kind))),
                    Searches::Notes => None,
                };
                if let Some(mut found) = found {
                    found.append(&mut own);
                    counts.set(kind, found.len());
                    hits.extend(found);
                }
            }
            // (a source whose store is closed is not asked, so it does not skip either)
            // (a query with terms that the index lacks is still run over the notes of the add-on)
            Err(_) if scoped => {
                counts.set(kind, own.len());
                hits.append(&mut own);
            }
            Err(what) if stores.is_open(kind) => skipped.push(Skipped { kind, what }),
            Err(_) => {}
        }
    }
    (!cancel.load(Ordering::Relaxed)).then_some(Found { hits, counts: Some(counts), stopped_early: own_stopped || run.stopped == Some(Stop::Budget), lane: Vec::new(), lines: MatchLines::new(), skipped, vocab: None, failed: false })
}

/// [`search_in`] of what a [`Ctx`] reads, here and now (tests).
#[cfg(test)]
pub fn search(ctx: &Ctx, query: &Query) -> Found {
    search_in(&Snapshot::of(ctx.vault), ctx.mail, Some(ctx.posts), ctx.chat_snapshot().as_ref(), query, &AtomicBool::new(false)).expect("nothing cancels it")
}

/// The hits of the sources the query lists: notes, then mail, then posts (tests).
#[cfg(test)]
pub fn all_hits(ctx: &Ctx, query: &Query) -> Vec<Hit> {
    let listed = query.listed();
    search(ctx, query).hits.into_iter().filter(|h| is_listed(h, listed)).collect()
}

/// Does `listed` have the source of the hit? A hit of a list without sources always counts.
fn is_listed(h: &Hit, listed: Selection) -> bool {
    Kind::of_group(h.group).is_none_or(|k| listed.contains(k))
}

/// The heading of each group of a list with its count: "Notes  3", "Mail  20+" when the group is
/// cut at `limit` (NAV-022). A list without groups has none.
pub fn group_headers(hits: &[Hit], limit: usize) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, usize)> = Vec::new();
    for h in hits.iter().filter(|h| !h.group.is_empty()) {
        match out.iter_mut().find(|(g, _)| *g == h.group) {
            Some((_, n)) => *n += 1,
            None => out.push((h.group, 1)),
        }
    }
    out.into_iter().map(|(g, n)| (g, format!("{g}  {n}{}", if n >= limit { "+" } else { "" }))).collect()
}

/// The block a hit belongs to: the lines of one note are a block (the note), and so is every
/// other group as a whole. Ctrl+J / Ctrl+K move from block to block (NAV-008).
fn block(h: &Hit) -> (&'static str, Option<&Path>) {
    match &h.action {
        Action::GotoMatch { rel, .. } | Action::Open { rel, .. } | Action::OpenFormula { rel } if h.group == NOTES => (h.group, Some(rel.as_path())),
        _ => (h.group, None),
    }
}

/// The first hit of the block after the one of `hits[sel]` (`sel` itself when there is none).
pub fn next_block(hits: &[Hit], sel: usize) -> usize {
    let Some(cur) = hits.get(sel).map(block) else { return sel };
    (sel..hits.len()).find(|&i| block(&hits[i]) != cur).unwrap_or(sel)
}

/// The first hit of the block before the one of `hits[sel]` (`sel` itself when there is none).
pub fn prev_block(hits: &[Hit], sel: usize) -> usize {
    let Some(cur) = hits.get(sel).map(block) else { return sel };
    let start = (0..=sel).rev().take_while(|&i| block(&hits[i]) == cur).last().unwrap_or(sel);
    let Some(last) = start.checked_sub(1) else { return sel };
    let prev = block(&hits[last]);
    (0..=last).rev().take_while(|&i| block(&hits[i]) == prev).last().unwrap_or(last)
}

/// What [`Results::refresh`] did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refreshed {
    /// the list is for the query and the data: nothing to do
    Unchanged,
    /// a new list was made (it came from the worker, or the text is empty)
    Made,
    /// the sources to list changed (a button, a key): the same hits, other ones listed
    Relisted,
    /// the list is for an older query or state: a new one is asked for, or not due yet, or on its
    /// way from the worker; ask for a repaint (the sources may have changed as well, and the old
    /// hits are listed as they say)
    Waits,
}

/// The clock of the debounce: the wall clock, which a test holds with [`HeldDebounce`] (DEV-058).
fn debounce_now() -> Instant {
    #[cfg(test)]
    if let Some(t) = HELD_NOW.with(std::cell::Cell::get) {
        return t;
    }
    Instant::now()
}

#[cfg(test)]
thread_local! {
    static HELD_NOW: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// Holds the clock of the debounce of the lists for this thread while it lives: a test that checks that a key right after
/// a list waits, or that a key after a pause is asked at once, must not depend on how long a loaded machine stalled
/// in between (DEV-058, #1069). The test moves the time itself with [`HeldDebounce::pause`].
#[cfg(test)]
pub(crate) struct HeldDebounce;

#[cfg(test)]
impl HeldDebounce {
    pub(crate) fn new() -> HeldDebounce {
        HELD_NOW.with(|c| c.set(Some(Instant::now())));
        HeldDebounce
    }

    /// A pause of the typing that is over the debounce.
    pub(crate) fn pause(&self) {
        HELD_NOW.with(|c| c.set(c.get().map(|t| t + DEBOUNCE + Duration::from_millis(20))));
    }
}

#[cfg(test)]
impl Drop for HeldDebounce {
    fn drop(&mut self) {
        HELD_NOW.with(|c| c.set(None));
    }
}

/// The list one view shows: made for a query and a state of the data, kept while neither
/// changes, and asked for again at most every [`DEBOUNCE`] while typing (NAV-024). The worker
/// makes it (QUERY-014): the old list stays until the new one arrives (QUERY-018). Both views of
/// the search hold one. It keeps the hits of the sources that are not listed, so that a button or
/// a key lists them without a new search (NAV-052).
#[derive(Default)]
pub struct Results {
    hits: Vec<Hit>,
    unlisted: Vec<Hit>,
    counts: Option<Counts>,
    /// the list is partial: the search ended early (QUERY-010)
    stopped_early: bool,
    skipped: Vec<Skipped>,
    /// the search that made the list failed: there is no result, and the list is empty (CRASH-012, #1463)
    failed: bool,
    listed: Option<Selection>,
    made_for: Option<(String, (u64, u64))>,
    made_at: Option<Instant>,
    /// the query on the worker whose list has not arrived
    pending: Option<Pending>,
}

/// A query that is on the worker, or was stopped with Cancel (JOB-038): then its number is
/// [`Pending::GIVEN_UP`], the last list stays and the same text is asked again only by Enter.
struct Pending {
    id: u64,
    text: String,
    stamp: (u64, u64),
}

impl Pending {
    const GIVEN_UP: u64 = u64::MAX;

    fn given_up(&self) -> bool {
        self.id == Pending::GIVEN_UP
    }
}

/// What a view asks of its [`Results`] in one frame.
pub struct Ask<'a> {
    /// the queue of the worker the query goes to: one per view
    pub slot: Slot,
    pub text: &'a str,
    /// the state of the data, [`Ctx::stamp`]
    pub stamp: (u64, u64),
    /// wait for the typing to settle before the query is asked
    pub debounced: bool,
    /// ask now, whatever the last query was (Enter)
    pub now: bool,
    /// only the hits of these sources are listed
    pub listed: Selection,
    /// there is nothing to search for: the list is empty at once, without the worker
    pub blank: bool,
    /// the text did not pass the check (QUERY-008): nothing is asked, the last valid list stays
    pub invalid: bool,
}

/// How a list is made when it is due.
pub enum Start {
    /// the query was given to the worker (its number): the list comes later
    Queued(u64),
    /// the list is made here and now (the names of files, which are found at once)
    Done(Found),
}

impl Results {
    /// Make the list when it is not the one for the text and the state of the data, not on its
    /// way and either the query is not debounced, or the last query was asked long enough ago, or
    /// `now` asks for it: `start` gives the query to the worker ([`Start::Queued`]) or makes the
    /// list ([`Start::Done`]). A list that came back from the worker is taken. Only the hits of
    /// the sources in `ask.listed` are listed.
    pub fn refresh(&mut self, worker: &mut SearchWorker, ask: &Ask, start: impl FnOnce(&mut SearchWorker) -> Start) -> Refreshed {
        let listed = ask.listed;
        let mut delivered = false;
        if let Some(found) = self.pending.as_ref().and_then(|p| worker.take(ask.slot, p.id)) {
            let p = self.pending.take().expect("a pending query was taken");
            self.keep(found, p.text, p.stamp, listed);
            delivered = true;
        } else if self.pending.as_ref().is_some_and(|p| worker.gave_up(ask.slot, p.id)) {
            // Cancel in the indicator (JOB-038): the last list stays, and the same text is not asked again
            if let Some(p) = self.pending.as_mut() {
                p.id = Pending::GIVEN_UP;
            }
        }
        if ask.invalid {
            // (what is on its way is for an older text that was valid: it may still arrive)
            return match (self.is_pending(), delivered) {
                (true, _) => Refreshed::Waits,
                (false, true) => Refreshed::Made,
                (false, false) => Refreshed::Unchanged,
            };
        }
        let current = self.made_for.as_ref().is_some_and(|(t, s)| t == ask.text && *s == ask.stamp);
        let stopped = self.pending.as_ref().is_some_and(Pending::given_up);
        let queued = self.pending.as_ref().is_some_and(|p| p.text == ask.text && p.stamp == ask.stamp) && !(stopped && ask.now);
        let cancelled = stopped && queued;
        if !current && ask.blank {
            // (what is on its way is not wanted any more)
            worker.cancel(ask.slot);
            self.pending = None;
            self.made_at = Some(debounce_now());
            self.keep(Found::default(), ask.text.to_string(), ask.stamp, listed);
            return Refreshed::Made;
        }
        if !current && !queued && (ask.now || !ask.debounced || self.made_at.is_none_or(|t| debounce_now().saturating_duration_since(t) >= DEBOUNCE)) {
            self.made_at = Some(debounce_now());
            match start(worker) {
                Start::Queued(id) => self.pending = Some(Pending { id, text: ask.text.to_string(), stamp: ask.stamp }),
                Start::Done(found) => {
                    self.keep(found, ask.text.to_string(), ask.stamp, listed);
                    delivered = true;
                }
            }
        }
        // (while a new list is on its way, the old one is listed as asked)
        let relisted = self.listed.is_some_and(|l| l != listed);
        if relisted {
            let mut all = std::mem::take(&mut self.hits);
            all.append(&mut self.unlisted);
            all.sort_by_key(|h| Kind::of_group(h.group).map_or(0, |k| k.index()));
            (self.hits, self.unlisted) = all.into_iter().partition(|h| is_listed(h, listed));
            self.listed = Some(listed);
        }
        let current = self.made_for.as_ref().is_some_and(|(t, s)| t == ask.text && *s == ask.stamp);
        match (current, relisted) {
            (false, _) if cancelled => Refreshed::Unchanged,
            (false, _) => Refreshed::Waits,
            (true, true) => Refreshed::Relisted,
            (true, false) if delivered => Refreshed::Made,
            (true, false) => Refreshed::Unchanged,
        }
    }

    /// Make `found` the list for `text` and `stamp`.
    fn keep(&mut self, found: Found, text: String, stamp: (u64, u64), listed: Selection) {
        self.counts = found.counts;
        self.stopped_early = found.stopped_early;
        self.skipped = found.skipped;
        self.failed = found.failed;
        (self.hits, self.unlisted) = found.hits.into_iter().partition(|h| is_listed(h, listed));
        self.listed = Some(listed);
        self.made_for = Some((text, stamp));
    }

    /// Is a query on the worker whose list has not arrived (the view shows a spinner)?
    pub fn is_pending(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| !p.given_up())
    }

    pub fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// How many hits each source found, for the text of the list; none while nothing is typed.
    pub fn counts(&self) -> Option<&Counts> {
        self.counts.as_ref()
    }

    /// Did the search end early, so that the list is partial (QUERY-010)?
    pub fn stopped_early(&self) -> bool {
        self.stopped_early
    }

    /// The sources of `listed` the query was not asked of, with what they lack (QUERY-006).
    pub fn skipped(&self, listed: Selection) -> impl Iterator<Item = &Skipped> {
        self.skipped.iter().filter(move |s| listed.contains(s.kind))
    }

    /// The text the list on show was made for (tests: a debounced query is no job of the worker, DEV-041).
    #[cfg(test)]
    pub fn made_for_text(&self) -> Option<&str> {
        self.made_for.as_ref().map(|(t, _)| t.as_str())
    }

    /// Did the search that made the list fail because of an error in Shale? Then the empty list is no result: a view says so and never "nothing found" (CRASH-012, #1463).
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Has a list been made at all (an empty one is "nothing found")?
    pub fn is_made(&self) -> bool {
        self.made_for.is_some()
    }

    /// Take one hit out of the list (the one that was picked).
    pub fn take(&mut self, i: usize) -> Hit {
        self.hits.swap_remove(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::db::{self, IndexFields, NewMessage, Op, STATE_FULL};
    use crate::social::tests::post;

    /// [`find_wild`] without a budget.
    fn wildcard_find(line: &str, pat: &str) -> Option<Range<usize>> {
        let mut fuel = u64::MAX;
        find_wild(line, pat, &mut fuel)
    }

    // spec: NBX-016
    #[test]
    fn nbx_016_a_name_with_a_bar_is_found_in_a_table_row_too() {
        let row = "| [A1\\|22/224](https://netbox.example.test/1/) |";
        assert_eq!(wildcard_find(row, "a1|22"), Some(3..9));
        assert_eq!(wildcard_find(row, "a1|2*4"), Some(3..13));
        assert_eq!(wildcard_find(row, "a1|23"), None);
        assert_eq!(wildcard_find("A1|22 plain", "a1|22"), Some(0..5));
    }

    // spec: NAV-023, NAV-057
    #[test]
    fn wildcards_match_inside_a_line_ignoring_case() {
        assert_eq!(wildcard_find("I like Banana bread", "ban*a"), Some(7..11), "a * matches as little as it can");
        assert_eq!(wildcard_find("I like Banana bread", "b?nana"), Some(7..13));
        assert_eq!(wildcard_find("banana", "ban?na"), Some(0..6));
        assert_eq!(wildcard_find("banana", "ban?n?"), Some(0..6));
        assert_eq!(wildcard_find("banana", "ban??a?"), None, "one character too many");
        assert_eq!(wildcard_find("a long line with end", "long*end"), Some(2..20));
        assert_eq!(wildcard_find("end before long", "long*end"), None, "the order of the parts counts");
        assert_eq!(wildcard_find("anything", "any*"), Some(0..3), "a trailing * is allowed and the end is not anchored: the match ends where the pattern does");
        assert_eq!(wildcard_find("Äpfel und Birnen", "äpf*und"), Some(0..10), "case of non-ASCII letters");
        assert_eq!(wildcard_find("x Äpfel", "ä?fel"), Some(2..8), "byte offsets of the line");
        assert_eq!(wildcard_find("plain text", "text"), Some(6..10), "no wildcard: the sidebar's search");
        assert_eq!(wildcard_find("Straße", "straße"), Some(0..7), "the match is as long as the text it matches");
        assert_eq!(wildcard_find("no star", "a*z"), None);
    }

    // spec: NAV-057
    #[test]
    fn a_note_hit_carries_the_found_text_as_marks_of_its_shown_line() {
        let (v, dir) = fixture();
        let hits = note_hits(&v, &Query::picker("ban*d"));
        let h = hits.iter().find(|h| h.title == "I like banana bread").unwrap();
        assert_eq!(h.marks, vec![7..19], "the wildcard match from where it starts to where it ends");
        assert!(matches!(h.action, Action::GotoMatch { col: 7, .. }), "the column is still where it starts");
        // the white space cut off the line moves the marks with it
        std::fs::write(dir.join("Indent.md"), "      banana here\n").unwrap();
        let v = Vault::open(&dir).unwrap();
        let h = note_hits(&v, &Query::picker("banana")).into_iter().find(|h| h.title == "banana here").unwrap();
        assert_eq!(h.marks, vec![0..6]);
        assert!(matches!(h.action, Action::GotoMatch { col: 6, .. }));
        // a name-only hit marks the name
        let h = note_hits(&v, &Query::picker("ana pl")).into_iter().find(|h| h.title == "banana plans").unwrap();
        assert_eq!(h.marks, vec![3..9]);
        // a match beyond the shown part is not marked
        let long = format!("{} banana", "x".repeat(130));
        std::fs::write(dir.join("Long.md"), long).unwrap();
        let v = Vault::open(&dir).unwrap();
        let h = note_hits(&v, &Query::picker("banana")).into_iter().find(|h| h.title.starts_with("xxx")).unwrap();
        assert!(h.marks.is_empty() && h.title.chars().count() == 120);
    }

    // each call gets its own folder: tests run in parallel and each deletes its folder at the end
    fn fixture() -> (Vault, test_dir::TestDir) {
        let dir = test_dir::TestDir::new("searchall");
        std::fs::write(dir.join("Fruit.md"), "# Fruit\nI like banana bread\nand a Banana split\nbanana 3\nbanana 4\n").unwrap();
        std::fs::write(dir.join("banana plans.md"), "# Plans\nnothing here\n").unwrap();
        std::fs::write(dir.join("Other.md"), "cherry\n").unwrap();
        (Vault::open(&dir).unwrap(), dir)
    }

    fn mail_db_with(mails: &[(String, i64)]) -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        let f = db::upsert_folder(&c, "a", "A", "INBOX", Some("/"), None, true).unwrap();
        c.execute("UPDATE folders SET uidvalidity = 1 WHERE id = ?1", [f.id]).unwrap();
        for (i, (subject, date)) in mails.iter().enumerate() {
            let fields = IndexFields { date: Some(*date), from: "ann@example.org".into(), to: "me@example.org".into(), subject: subject.clone(), ..Default::default() };
            let m = NewMessage { folder: f.id, uidvalidity: 1, uid: i as u32 + 1, path: format!("a/f/1/{i}.eml"), state: STATE_FULL, flags: String::new(), size: 10, parsed: true, fields };
            db::apply_batch(&mut c, &[Op::message(m)], None).unwrap();
        }
        c
    }

    // spec: NAV-022
    #[test]
    fn notes_give_lines_and_names() {
        let (v, _dir) = fixture();
        let hits = note_hits(&v, &Query::picker("banana"));
        let rows: Vec<(String, String)> = hits.iter().map(|h| (h.title.clone(), h.detail.clone())).collect();
        let by_name = ("banana plans".to_string(), "name".to_string());
        assert!(rows.contains(&by_name), "a note whose name matches and no line: one hit by its name: {rows:?}");
        let fruit: Vec<&(String, String)> = rows.iter().filter(|r| r.1.starts_with("Fruit")).collect();
        assert_eq!(fruit.len(), 3, "at most three lines of a note: {rows:?}");
        assert_eq!(fruit[0], &("I like banana bread".to_string(), "Fruit  ·  line 2".to_string()));
        let line = hits.iter().find(|h| h.title == "I like banana bread").unwrap();
        assert!(matches!(&line.action, Action::GotoMatch { rel, line: 1, col: 7 } if rel == std::path::Path::new("Fruit.md")));
        let name = hits.iter().find(|h| h.detail == "name").unwrap();
        assert!(matches!(&name.action, Action::Open { rel, .. } if rel == std::path::Path::new("banana plans.md")));
        assert_eq!(note_hits(&v, &Query::picker("ban*ead")).len(), 1, "a wildcard");
        assert!(note_hits(&v, &Query::picker("*")).is_empty() && note_hits(&v, &Query::picker(" ?? ")).is_empty() && note_hits(&v, &Query::picker("")).is_empty());
    }

    // spec: NAV-022, QUERY-004
    #[test]
    fn a_single_text_term_finds_what_the_same_term_in_a_tree_finds() {
        let (v, _dir) = fixture();
        let rows = |q: &str| note_hits(&v, &Query::picker(q)).into_iter().map(|h| (h.title, h.detail, h.marks)).collect::<Vec<_>>();
        for word in ["banana", "ban*ead", "cherry", "plans", "nothing", "zzz"] {
            // two terms make a tree: the notes are matched first, then their lines are read
            assert_eq!(rows(word), rows(&format!("{word} OR {word}")), "{word}");
        }
        assert!(rows("zzz").is_empty(), "a note without the text has no hit, not even for itself");
    }

    // spec: QUERY-010
    #[test]
    fn a_single_text_term_pays_for_its_notes_and_stops_at_the_budget() {
        let (v, _dir) = fixture();
        let notes = v.search_snapshot();
        let query = Query::picker("zzz");
        let checked = query.check();
        let expr = checked.expr().unwrap();
        let cancel = AtomicBool::new(false);
        let mut run = Run::new(&notes, &cancel, Budget::new(1, Duration::from_secs(60)));
        assert!(scan_notes(&notes, &query, expr, &mut run).is_empty());
        assert_eq!(run.stopped, Some(Stop::Budget), "the first note uses up the budget");
        let cancelled = AtomicBool::new(true);
        let mut run = Run::new(&notes, &cancelled, Budget::standard());
        scan_notes(&notes, &query, expr, &mut run);
        assert_eq!(run.stopped, Some(Stop::Cancelled));
    }

    // spec: QUERY-003
    #[test]
    fn the_day_is_asked_of_the_clock_only_by_a_query_with_a_due_term() {
        let (v, _dir) = fixture();
        let notes = v.search_snapshot();
        for (q, asked) in [("banana", false), ("banana #x status:y path:z", false), ("due:overdue", true), ("banana due:<+3d", true)] {
            let query = Query::picker(q);
            let checked = query.check();
            let cancel = AtomicBool::new(false);
            let mut run = Run::new(&notes, &cancel, Budget::standard());
            scan_notes(&notes, &query, checked.expr().unwrap(), &mut run);
            assert_eq!(run.today.is_some(), asked, "{q}");
        }
    }

    /// The fixture with two notes that have properties, for the queries of QUERY-002.
    fn properties_fixture() -> (Vault, test_dir::TestDir) {
        let (_, dir) = fixture();
        std::fs::write(dir.join("Task.md"), "---\nstatus: doing\n---\nbanana task\nmore banana\n").unwrap();
        std::fs::write(dir.join("Idle.md"), "---\nstatus: todo\n---\nbanana idle\n").unwrap();
        (Vault::open(&dir).unwrap(), dir)
    }

    // spec: EDIT-334
    #[test]
    fn edit_334_a_hit_names_the_line_the_gutter_shows_and_a_hit_in_the_front_matter_says_properties() {
        let (_, dir) = fixture();
        write_formula(&dir, "Formulas/a.svg", "\\alpha + x^2");
        std::fs::write(dir.join("Task.md"), "---\nstatus: zebrafish\n---\nzebrafish task\n![[Formulas/a.svg]]\n").unwrap();
        let v = Vault::open(&dir).unwrap();
        let row = |t: &str, d: &str| (t.to_string(), d.to_string());
        assert_eq!(rows(&v, "zebrafish"), [row("status: zebrafish", "Task  ·  properties"), row("zebrafish task", "Task  ·  line 1")]);
        assert_eq!(rows(&v, "\\alpha")[1], row("![[Formulas/a.svg]]", "Task  ·  line 2"), "an embed of a formula too");
    }

    // spec: QUERY-002, QUERY-004
    #[test]
    fn query_004_fields_select_notes_and_text_terms_find_the_lines_inside_them() {
        let (v, _dir) = properties_fixture();
        let rows = |q: &str| note_hits(&v, &Query::picker(q)).into_iter().map(|h| (h.title, h.detail)).collect::<Vec<_>>();
        let row = |t: &str, d: &str| (t.to_string(), d.to_string());
        assert_eq!(rows("status:doing banana"), [row("banana task", "Task  ·  line 1"), row("more banana", "Task  ·  line 2")], "the lines of the selected note only");
        assert_eq!(rows("status:doing"), [row("Task", "note")], "no text term: the note itself");
        assert_eq!(rows("banana status:todo"), [row("banana idle", "Idle  ·  line 1")], "the order of the terms does not matter");
        let by_field = note_hits(&v, &Query::picker("status:doing"));
        assert!(matches!(&by_field[0].action, Action::Open { rel, new_tab: false } if rel == std::path::Path::new("Task.md")));
        assert!(by_field[0].marks.is_empty());
        assert_eq!(rows("cherry OR status:doing").len(), 2, "a note that matches by a field has no lines to show");
        assert_eq!(rows("cherry -banana"), [row("cherry", "Other  ·  line 1")], "a text term under NOT shows no lines and rules notes out");
        let without = rows("banana AND NOT status:doing AND NOT status:todo");
        assert!(!without.is_empty() && without.iter().all(|r| !r.1.starts_with("Task") && !r.1.starts_with("Idle")), "{without:?}");
        assert!(rows("(banana").is_empty() && rows("banana AND").is_empty(), "a query that is refused finds nothing");
        // what the sidebar and the picker had before: one text, lines, names
        assert_eq!(rows("banana plans"), [row("banana plans", "name")], "a run of words is one phrase");
    }

    // spec: CHAT-436, QUERY-002, QUERY-006
    #[test]
    fn chat_436_in_and_room_id_limit_the_notes_to_the_archive_of_one_room() {
        let dir = test_dir::TestDir::new("chat-in-room-search");
        let note = |room: &str, id: &str, kind: &str| {
            format!("---\ntype: {kind}\nnetwork: matrix\naccount: \"@ada:x\"\nroom: \"{room}\"\nroom-id: \"{id}\"\n---\n\n# {room}\n\n**09:00** Ada · @ada:x ^m-0000000000000001\n\nbanana split in {room}\n")
        };
        for (name, text) in [
            ("Dev 2026-11-27.md", note("Development", "!dev:x", "chat-archive")),
            ("Dev saved.md", note("Development", "!dev:x", "chat-messages")),
            ("Garden 2026-11-27.md", note("Café Garden", "!garden:x", "chat-archive")),
            ("Plain.md", "banana split without a room\n".to_string()),
        ] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let v = Vault::open(&dir).unwrap();
        let notes = |q: &str| {
            let mut n: Vec<String> = note_hits(&v, &Query::picker(q))
                .into_iter()
                .filter_map(|h| match h.action {
                    Action::GotoMatch { rel, .. } | Action::Open { rel, .. } => Some(rel.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect();
            n.sort();
            n.dedup();
            n
        };
        assert_eq!(notes("in:dev banana"), ["Dev 2026-11-27.md", "Dev saved.md"], "the room's name has the text, in every note of the room");
        assert_eq!(notes("in:CAFE banana"), ["Garden 2026-11-27.md"], "case and accents aside");
        assert_eq!(notes("in:\"!dev:x\" banana"), ["Dev 2026-11-27.md", "Dev saved.md"], "or it is the room's id");
        assert_eq!(notes("room-id:\"!garden:x\" banana"), ["Garden 2026-11-27.md"], "the front matter field, as for any note");
        assert_eq!(notes("room:Development type:chat-archive banana"), ["Dev 2026-11-27.md"]);
        assert!(notes("in:nothing banana").is_empty());
        assert_eq!(notes("in:dev"), ["Dev 2026-11-27.md", "Dev saved.md"], "without text: the notes themselves");
        assert_eq!(notes("banana").len(), 4, "no field: every note");
        // mail has no `in:`, posts and chat have: the query is skipped for mail with its notice
        let posts = PostIndex::in_memory();
        let mail = mail_db_with(&[("banana".into(), 1_700_000_000)]);
        let ctx = Ctx { vault: &v, mail: Some(&mail), posts: &posts, chat: None };
        let found = search(&ctx, &Query::picker("in:dev banana"));
        assert!(found.skipped.iter().any(|s| s.message() == "Mail: not searched for `in:`"), "{:?}", found.skipped.iter().map(Skipped::message).collect::<Vec<_>>());
    }

    // spec: QUERY-031
    #[test]
    fn query_031_the_sidebar_and_the_picker_find_orphans_and_notes_without_backlinks() {
        let dir = test_dir::TestDir::new("orphan-hits");
        for (name, text) in [("Hub.md", "to [[Leaf]]\n"), ("Leaf.md", "leaf\n"), ("Alone.md", "alone\n")] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let v = Vault::open(&dir).unwrap();
        for picker in [true, false] {
            let titles = |q: &str| {
                let mut t: Vec<String> = note_hits(&v, &if picker { Query::picker(q) } else { Query::sidebar(q) }).into_iter().map(|h| h.title).collect();
                t.sort();
                t
            };
            assert_eq!(titles("orphan"), ["Alone"]);
            assert_eq!(titles("no-backlinks"), ["Alone", "Hub"]);
            assert_eq!(titles("NOT orphan AND NOT no-backlinks"), ["Leaf"]);
        }
    }

    // spec: QUERY-031, NAV-072
    #[test]
    fn query_031_the_words_leave_out_the_notes_below_the_template_folders() {
        let dir = test_dir::TestDir::new("orphan-templates");
        for (name, text) in [
            ("Own.md", "mine\n"),
            ("templates/notes/Weekly.md", "template\n"),
            ("templates/notes/Work/Deep.md", "nested\n"),
            ("templates/tex/Paper.md", "tex\n"),
            ("templates/notes-old/Kept.md", "named like the start of a template folder\n"),
        ] {
            let f = dir.join(name);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        let v = Vault::open(&dir).unwrap();
        for q in ["orphan", "no-backlinks"] {
            let mut t: Vec<String> = note_hits(&v, &Query::sidebar(q)).into_iter().map(|h| h.title).collect();
            t.sort();
            assert_eq!(t, ["Kept", "Own"], "{q}");
        }
        std::fs::rename(dir.join("templates/notes/Weekly.md"), dir.join("Weekly.md")).unwrap();
        let v = Vault::open(&dir).unwrap();
        let mut t: Vec<String> = note_hits(&v, &Query::sidebar("orphan")).into_iter().map(|h| h.title).collect();
        t.sort();
        assert_eq!(t, ["Kept", "Own", "Weekly"], "moved out of the templates folder it is listed again");
    }

    // spec: QUERY-031, NAV-076, IMP-076
    #[test]
    fn query_031_the_words_leave_out_the_notes_below_the_source_folders_and_the_imported_notes() {
        let dir = test_dir::TestDir::new("orphan-sources");
        for (name, text) in [
            ("Own.md", "mine\n"),
            ("Mail/Own in the import folder.md", "mine too\n"),
            ("Mail/Invoice.md", "---\ntype: email\nimported: 2026-12-01\n---\nmarked mail\n"),
            ("Mail/Meeting.md", "---\ntype: event\nimported: 2026-12-01\n---\nmarked\n"),
            ("Mail/Old mail.md", "---\ntype: email\n---\nan older mail without the mark\n"),
            ("Mail/Old event.md", "---\ntype: event\nstart: 2026-12-02 10:00\n---\nan older event without the mark\n"),
            ("Zammad-Tickets/T1.md", "ticket\n"),
            ("addons/Chat/a/room/2026-11-03.md", "chat\n"),
            ("Adressbuch/Ada.md", "ada\n"),
        ] {
            let f = dir.join(name);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        let mut v = Vault::open(&dir).unwrap();
        let titles = |v: &Vault, q: &str| {
            let mut t: Vec<String> = note_hits(v, &Query::sidebar(q)).into_iter().map(|h| h.title).collect();
            t.sort();
            t
        };
        assert_eq!(titles(&v, "orphan").len(), 7, "without the settings every note is an orphan but the marked mail and event");
        let mut vdata = crate::vault_state::VaultData::load(&dir).0;
        vdata.state.last_import_folder = "Mail".into();
        v.set_source_folders(&crate::source_folders::unlinked_folders(&vdata, &crate::config::Config::default()));
        let left = ["Ada", "Old event", "Old mail", "Own", "Own in the import folder"];
        assert_eq!(titles(&v, "orphan"), left, "the import folder is no source folder; only the marked mail and event leave; older unmarked ones stay");
        assert_eq!(titles(&v, "no-backlinks"), left);
        assert_eq!(titles(&v, "orphan AND NOT no-backlinks"), Vec::<String>::new());
    }

    // spec: QUERY-031, NAV-072, ADDON-019
    #[test]
    fn query_031_the_source_folders_are_everything_below_the_addons_folder_and_the_old_folders_not_moved_yet() {
        let dir = test_dir::TestDir::new("orphan-addons");
        for (name, text) in [
            ("Own.md", "mine\n"),
            ("Adressbuch/Ada.md", "ada\n"),
            ("addons/Chat/a/room/2026-11-03.md", "chat\n"),
            ("addons/Zammad-Tickets/2026/12/T1.md", "ticket\n"),
            ("addons/Clips/2026/12/Clip.md", "a clip\n"),
            ("addons/Mail/2026/12/Plain.md", "a note with no mark in a source folder\n"),
            ("Zammad-Tickets/b/2026-11-04.md", "an old ticket, not moved yet\n"),
        ] {
            let f = dir.join(name);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        let mut v = Vault::open(&dir).unwrap();
        let vdata = crate::vault_state::VaultData::load(&dir).0;
        let config = crate::config::Config::default();
        v.set_source_folders(&crate::source_folders::unlinked_folders(&vdata, &config));
        let mut t: Vec<String> = note_hits(&v, &Query::sidebar("orphan")).into_iter().map(|h| h.title).collect();
        t.sort();
        assert_eq!(t, ["Ada", "Own"], "below the addons folder and the old ticket folder leave; the people folder's note stays");
        // another addons folder from the setting is the one that counts
        let mut vdata = vdata;
        vdata.settings.addons_folder = "Sources".into();
        v.set_source_folders(&crate::source_folders::unlinked_folders(&vdata, &config));
        let mut t: Vec<String> = note_hits(&v, &Query::sidebar("orphan")).into_iter().map(|h| h.title).collect();
        t.sort();
        assert_eq!(t.len(), 6, "{t:?}: with `Sources` as the addons folder, `addons/` is the person's own folder; the old ticket folder still leaves");
    }

    // spec: QUERY-005
    #[test]
    fn query_005_a_prefix_still_chooses_the_sources_and_the_rest_is_the_language() {
        let (v, _dir) = properties_fixture();
        let db = mail_db_with(&[("Banana order".into(), 10)]);
        let posts = PostIndex::in_memory();
        let ctx = Ctx { vault: &v, mail: Some(&db), posts: &posts, chat: None };
        let q = Query::picker("f:status:doing banana");
        assert_eq!(q.listed(), Selection::only(Kind::NOTES));
        let hits = all_hits(&ctx, &q);
        assert_eq!(hits.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["banana task", "more banana"]);
        assert_eq!(all_hits(&ctx, &Query::picker("m: subject:banana")).iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["Banana order"], "a prefix, then a field of mail");
    }
    // spec: EXT-318, FRG-202
    #[test]
    fn frg_202_the_state_of_the_data_moves_when_hits_of_an_add_on_come_late() {
        let (v, _dir) = properties_fixture();
        let posts = PostIndex::in_memory();
        let ctx = Ctx { vault: &v, mail: None, posts: &posts, chat: None };
        let before = ctx.stamp();
        crate::search_sources::late_hits_arrived();
        assert_ne!(ctx.stamp(), before, "late hits: the list is made again for the same text");
        assert_eq!(ctx.stamp().0, before.0, "it is still the same vault");
    }

    // spec: QUERY-006, QUERY-031
    // spec: QUERY-006
    #[test]
    fn query_006_a_source_without_the_field_is_skipped_and_says_so() {
        let (v, _dir) = properties_fixture();
        let db = mail_db_with(&[("Banana order".into(), 10)]);
        let mut posts = PostIndex::in_memory();
        let mut p = post("p1", "ada", crate::time::now() - 3600, None);
        p.text_markdown = "banana republic".into();
        posts.add("acct", "home", &[p]);
        let ctx = Ctx { vault: &v, mail: Some(&db), posts: &posts, chat: None };
        let skipped = |q: &str| search(&ctx, &Query::picker(q)).skipped.iter().map(Skipped::message).collect::<Vec<_>>();
        assert_eq!(skipped("status:doing banana"), ["Mail: not searched for `status:`", "Posts: not searched for `status:`"]);
        let found = search(&ctx, &Query::picker("status:doing banana"));
        assert_eq!(found.counts.map(|c| (c.get(Kind::NOTES), c.get(Kind::MAIL), c.get(Kind::POSTS))), Some((2, 0, 0)), "skipped, not an empty result: nothing of them is counted or listed");
        assert!(found.hits.iter().all(|h| h.group == NOTES));
        assert_eq!(skipped("#todo"), ["Mail: not searched for `#`", "Posts: not searched for `#`"]);
        assert_eq!(skipped("path:Fruit/ x"), ["Mail: not searched for `path:`", "Posts: not searched for `path:`"]);
        assert_eq!(skipped("due:overdue"), ["Mail: not searched for `due:`", "Posts: not searched for `due:`"]);
        assert_eq!(skipped("blocked"), ["Mail: not searched for `blocked`", "Posts: not searched for `blocked`"]);
        assert_eq!(skipped("orphan"), ["Mail: not searched for `orphan`", "Posts: not searched for `orphan`"]);
        assert_eq!(skipped("no-backlinks"), ["Mail: not searched for `no-backlinks`", "Posts: not searched for `no-backlinks`"]);
        assert_eq!(skipped("banana OR cherry"), ["Mail: not searched for `OR`", "Posts: not searched for `OR`"], "the operators too");
        assert_eq!(skipped("banana -cherry"), ["Mail: not searched for `NOT`", "Posts: not searched for `NOT`"]);
        assert!(skipped("banana").is_empty() && skipped("banana AND republic").is_empty(), "text, side by side or ANDed, they all take");
        assert!(skipped("from:ada banana").is_empty(), "a field they have is passed on");
        assert_eq!(skipped("to:me banana"), ["Posts: not searched for `to:`"], "mail has to:, posts have not");
        let mails = |q: &str| search(&ctx, &Query::picker(q)).hits.iter().filter(|h| h.group == MAIL).count();
        assert_eq!((mails("from:ann banana"), mails("from:zed banana")), (1, 0), "from: limits the mail to its sender");
        // no mail store: it is not skipped, it is not there
        let ctx = Ctx { vault: &v, mail: None, posts: &posts, chat: None };
        assert_eq!(search(&ctx, &Query::picker("status:doing")).skipped.iter().map(Skipped::message).collect::<Vec<_>>(), ["Posts: not searched for `status:`"]);
        // no post to search: nothing is said of the posts (#1691)
        let empty = PostIndex::in_memory();
        let ctx = Ctx { vault: &v, mail: None, posts: &empty, chat: None };
        assert!(search(&ctx, &Query::picker("#todo")).skipped.is_empty());
        // the views name only the sources they list
        let mut r = Results::default();
        let mut w = SearchWorker::default();
        let found = Found { skipped: vec![Skipped { kind: Kind::MAIL, what: "status:".into() }, Skipped { kind: Kind::POSTS, what: "status:".into() }], ..Default::default() };
        r.refresh(&mut w, &ask("x", (1, 1), false, false, Selection::all()), here(|| found));
        assert_eq!(r.skipped(Selection::only(Kind::MAIL)).map(Skipped::message).collect::<Vec<_>>(), ["Mail: not searched for `status:`"]);
        assert_eq!(r.skipped(Selection::only(Kind::NOTES)).count(), 0);
    }

    // spec: QUERY-010
    #[test]
    fn query_010_a_search_that_uses_up_its_budget_is_partial_and_says_so() {
        let (_, dir) = fixture();
        std::fs::write(dir.join("Long.md"), format!("{}\n", "a".repeat(1900))).unwrap();
        let snap = Snapshot::of(&Vault::open(&dir).unwrap());
        let q = Query::picker("banana");
        let go = AtomicBool::new(false);
        let normal = search_within(&snap, None, None, None, &q, &go, Budget::standard()).unwrap();
        assert!(!normal.stopped_early && !normal.hits.is_empty());
        let tight = |text: &str| search_within(&snap, None, None, None, &Query::picker(text), &go, Budget::new(5_000, Duration::from_secs(60))).unwrap();
        let found = tight("*a*a*a*a*a*a*a*b");
        assert!(found.stopped_early, "the wildcards over a long line cost more than the budget");
        assert!(found.hits.is_empty());
        let partial = tight("banana");
        assert!(!partial.stopped_early, "a plain word over the same notes is cheap");
        // the partial list is what the view lists, with the mark
        let mut r = Results::default();
        let mut w = SearchWorker::default();
        r.refresh(&mut w, &ask("x", (1, 1), false, false, Selection::all()), here(|| found));
        assert!(r.stopped_early());
        r.refresh(&mut w, &ask("y", (1, 1), false, false, Selection::all()), here(|| partial));
        assert!(!r.stopped_early(), "a new list is complete again");
    }

    // spec: QUERY-008
    #[test]
    fn query_008_a_text_with_a_syntax_error_asks_nothing_and_the_last_valid_list_stays() {
        let mut r = Results::default();
        let mut w = SearchWorker::default();
        let hits = || Found { hits: vec![hit(NOTES, "a")], ..Default::default() };
        assert_eq!(r.refresh(&mut w, &ask("a", (1, 1), false, false, Selection::all()), here(hits)), Refreshed::Made);
        let invalid = Ask { invalid: true, ..ask("a AND", (1, 1), false, true, Selection::all()) };
        let never = |_: &mut SearchWorker| -> Start { panic!("nothing is asked for a query that is refused") };
        assert_eq!(r.refresh(&mut w, &invalid, never), Refreshed::Unchanged, "even when Enter asks for it");
        assert_eq!(r.hits().len(), 1, "the last valid list stays");
        assert!(!r.is_pending());
        // a query on its way, for a text that was valid, is not given up
        let (v, _dir) = fixture();
        let posts = PostIndex::in_memory();
        let ctx = Ctx { vault: &v, mail: None, posts: &posts, chat: None };
        let queue = |w: &mut SearchWorker| Start::Queued(w.submit(Slot::PICKER, Request::new(&ctx, &Query::picker("b"))));
        assert_eq!(r.refresh(&mut w, &ask("b", (1, 1), false, true, Selection::all()), queue), Refreshed::Waits);
        assert!(r.is_pending());
        assert_eq!(r.refresh(&mut w, &invalid, never), Refreshed::Waits, "it is still on its way");
    }

    // spec: JOB-038
    #[test]
    fn job_038_a_search_stopped_with_cancel_keeps_the_last_list_and_is_asked_again_only_by_enter() {
        fn hold(_: &mut worker::Conns, _: &Request, cancel: &std::sync::atomic::AtomicBool) -> Option<Found> {
            let end = Instant::now() + Duration::from_secs(10);
            while !cancel.load(std::sync::atomic::Ordering::Relaxed) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(1));
            }
            None
        }
        let busy = crate::busy::Busy::default();
        let mut w = SearchWorker::with_runner(hold).with_busy(&busy);
        let mut r = Results::default();
        let hits = || Found { hits: vec![hit(NOTES, "a")], ..Default::default() };
        r.refresh(&mut w, &ask("a", (1, 1), false, false, Selection::all()), here(hits));
        let (v, _dir) = fixture();
        let posts = PostIndex::in_memory();
        let ctx = Ctx { vault: &v, mail: None, posts: &posts, chat: None };
        let asked = std::cell::Cell::new(0);
        let queue = |w: &mut SearchWorker| {
            asked.set(asked.get() + 1);
            Start::Queued(w.submit(Slot::PICKER, Request::new(&ctx, &Query::picker("b"))))
        };
        assert_eq!(r.refresh(&mut w, &ask("b", (1, 1), false, false, Selection::all()), queue), Refreshed::Waits);
        assert!(r.is_pending());
        let task = busy.info(&worker::SEARCH.with("picker")).expect("the query is a task");
        assert!(busy.cancel(task.id));
        let end = Instant::now() + Duration::from_secs(10);
        while r.is_pending() {
            assert!(Instant::now() < end, "Cancel did not end the query");
            std::thread::sleep(Duration::from_millis(1));
            r.refresh(&mut w, &ask("b", (1, 1), false, false, Selection::all()), queue);
        }
        assert_eq!(asked.get(), 1, "the stopped query is not asked again");
        assert_eq!(r.hits().len(), 1, "the last valid list stays");
        assert!(!busy.is_running(&worker::SEARCH.with("picker")));
        assert_eq!(r.refresh(&mut w, &ask("b", (1, 1), false, false, Selection::all()), queue), Refreshed::Unchanged);
        assert_eq!(asked.get(), 1);
        // Enter asks again
        r.refresh(&mut w, &ask("b", (1, 1), false, true, Selection::all()), queue);
        assert_eq!(asked.get(), 2);
        assert!(r.is_pending());
        w.cancel(Slot::PICKER);
    }

    // spec: CRASH-012, QUERY-014
    #[test]
    fn crash_012_a_list_that_a_failed_search_made_says_so_and_the_next_search_works() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn first_panics(_: &mut worker::Conns, _: &Request, _: &std::sync::atomic::AtomicBool) -> Option<Found> {
            assert!(CALLS.fetch_add(1, Ordering::SeqCst) > 0, "the search crashed");
            Some(Found { hits: vec![hit(NOTES, "a")], ..Default::default() })
        }
        let (v, _dir) = fixture();
        let posts = PostIndex::in_memory();
        let ctx = Ctx { vault: &v, mail: None, posts: &posts, chat: None };
        let mut w = SearchWorker::with_runner(first_panics);
        let mut r = Results::default();
        let queue = |w: &mut SearchWorker| Start::Queued(w.submit(Slot::PICKER, Request::new(&ctx, &Query::picker("b"))));
        let wait = |r: &mut Results, w: &mut SearchWorker, text: &str| {
            r.refresh(w, &ask(text, (1, 1), false, true, Selection::all()), queue);
            let end = Instant::now() + Duration::from_secs(30);
            while r.is_pending() {
                assert!(Instant::now() < end, "the worker never answered");
                std::thread::sleep(Duration::from_millis(1));
                r.refresh(w, &ask(text, (1, 1), false, false, Selection::all()), queue);
            }
        };
        wait(&mut r, &mut w, "b");
        assert!(r.is_made() && r.hits().is_empty(), "there is a list and it is empty");
        assert!(r.failed(), "and the list says that the search failed: an empty list of a failed search is not \"nothing found\"");
        wait(&mut r, &mut w, "c");
        assert!(!r.failed() && r.hits().len() == 1, "the next search works, and the failure is gone");
    }

    // spec: QUERY-007
    #[test]
    fn query_007_the_check_of_the_view_goes_with_the_query_to_the_search() {
        let (v, _dir) = properties_fixture();
        let checked = Checked::search("status:doing", Prefixes::default());
        let q = Query::picker("something else entirely").with_checked(&checked);
        assert_eq!(note_hits(&v, &q).len(), 1, "the query that was checked is the one that runs");
    }

    // spec: NAV-022, NAV-024, NAV-023
    #[test]
    fn the_groups_come_in_order_with_what_each_index_finds() {
        let (v, _dir) = fixture();
        let db = mail_db_with(&[("Banana order".into(), 10), ("Bananas again".into(), 20), ("Unrelated".into(), 30)]);
        let mut posts = PostIndex::in_memory();
        let mut p = post("p1", "ada", crate::time::now() - 3600, None);
        p.text_markdown = "banana republic".into();
        posts.add("acct", "home", &[p]);
        let ctx = Ctx { vault: &v, mail: Some(&db), posts: &posts, chat: None };
        let hits = all_hits(&ctx, &Query::picker("banana"));
        let groups: Vec<&str> = hits.iter().map(|h| h.group).collect();
        let mut sorted = groups.clone();
        sorted.dedup();
        assert_eq!(sorted, [NOTES, MAIL, POSTS], "notes, then mail, then posts");
        let mail: Vec<&Hit> = hits.iter().filter(|h| h.group == MAIL).collect();
        assert_eq!(mail.len(), 2, "a word is a prefix: banana finds bananas");
        assert_eq!(mail[0].title, "Bananas again", "newest first");
        assert!(mail[0].action.as_open_mail().is_some_and(|m| m.subject == "Bananas again"));
        let posts_hit = hits.iter().find(|h| h.group == POSTS).unwrap();
        assert_eq!(posts_hit.title, "banana republic");
        assert!(posts_hit.detail.contains("@ada@m.test"), "{}", posts_hit.detail);
        assert!(posts_hit.action.as_open_post().is_some_and(|h| h.post.id == "p1"));
        // a prefix finds the plural in mail, newest first
        let subjects = |q: &str| all_hits(&ctx, &Query::picker(q)).into_iter().filter(|h| h.group == MAIL).map(|h| h.title).collect::<Vec<_>>();
        assert_eq!(subjects("banana*"), ["Bananas again", "Banana order"]);
        assert_eq!(subjects("\"banana\""), ["Banana order"], "a phrase stays exact");
        // no mail store open: no mail group, no error
        let ctx = Ctx { vault: &v, mail: None, posts: &posts, chat: None };
        assert!(all_hits(&ctx, &Query::picker("banana")).iter().all(|h| h.group != MAIL));
        assert!(all_hits(&ctx, &Query::picker("  ")).is_empty());
        // bounded: a group never lists more than its limit
        let many: Vec<(String, i64)> = (0..30).map(|i| (format!("banana {i}"), i)).collect();
        let db = mail_db_with(&many);
        let ctx = Ctx { vault: &v, mail: Some(&db), posts: &posts, chat: None };
        assert_eq!(all_hits(&ctx, &Query::picker("banana")).iter().filter(|h| h.group == MAIL).count(), GROUP_LIMIT);
    }

    /// A chat state with the demo room `Development` loaded (messages by Ben, Carla and Ada).
    fn loaded_chat() -> crate::chat::state::ChatState {
        use crate::chat::fake::{FakeData, DEV};
        use crate::chat::{ChatUpdate, RoomDiff, TimelineDiff, TimelineId};
        let (mut st, s) = crate::chat::state::testing::state_with("ada");
        let id = st.accounts[0].entry.id.clone();
        st.open_room(&id, DEV);
        let demo = FakeData::demo(1_800_000_000);
        s.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(demo.rooms.clone())]));
        s.push(ChatUpdate::Timeline { id: TimelineId::room(DEV), diffs: vec![TimelineDiff::Reset(FakeData::items(&demo.events[DEV]))] });
        st.poll();
        st
    }

    // spec: CHAT-417, CHAT-419, NAV-050, NAV-052, QUERY-006
    #[test]
    fn chat_417_loaded_chat_messages_are_the_fourth_source_with_prefix_count_from_and_in() {
        let (v, _dir) = fixture();
        let posts = PostIndex::in_memory();
        let st = loaded_chat();
        let ctx = Ctx { vault: &v, mail: None, posts: &posts, chat: Some(&st) };
        assert!(ctx.chat_open());
        // the prefix lists chat only; a hit says who, where and when, and opens the room
        let hits = all_hits(&ctx, &Query::picker("c:release"));
        assert!(hits.len() >= 2 && hits.iter().all(|h| h.group == CHAT), "{:?}", hits.iter().map(|h| (h.group, &h.title)).collect::<Vec<_>>());
        let first = hits.iter().find(|h| h.title.starts_with("Release plan")).unwrap();
        assert!(first.detail.starts_with("Ben Weber  ·  Development  ·  "), "{}", first.detail);
        assert_eq!(first.marks.first().map(|r| &first.title[r.clone()]), Some("Release"), "the found word is marked");
        assert!(first.action.as_open_chat_message().is_some_and(|m| m.chat.room == crate::chat::fake::DEV && !m.event.is_empty() && m.thread.is_none()));
        // the fields: from: the sender, in: the room, a phrase in quotes
        let titles = |q: &str| all_hits(&ctx, &Query::picker(q)).into_iter().filter(|h| h.group == CHAT).map(|h| h.detail).collect::<Vec<_>>();
        assert!(titles("c:from:carla").iter().all(|d| d.starts_with("Carla Ruiz")) && !titles("c:from:carla").is_empty());
        assert_eq!(titles("c:from:@ben:demo.test merged").len(), 1, "the Matrix id counts");
        assert!(titles("c:in:nothing release").is_empty() && !titles("c:in:develop release").is_empty());
        assert_eq!(titles("c:\"release candidate\"").len(), 1);
        assert!(titles("c:joined").is_empty() && titles("c:deleted").is_empty(), "a state line and a deleted message are not searched");
        // listed with the others when the selection has it, counted when it has not, and each source on its own
        let all = search(&ctx, &Query::picker("release"));
        assert!(all.hits.iter().any(|h| h.group == CHAT) && all.counts.unwrap().get(Kind::CHAT) >= 2);
        let notes_only = Query::picker("f:release");
        assert!(all_hits(&ctx, &notes_only).iter().all(|h| h.group != CHAT), "the prefix of notes does not list chat");
        assert!(search(&ctx, &notes_only).counts.unwrap().get(Kind::CHAT) >= 2, "but it is counted");
        let default_without = Query::picker("release").with_sources(Prefixes::default(), Selection::only(Kind::NOTES));
        assert!(all_hits(&ctx, &default_without).iter().all(|h| h.group != CHAT));
        // a field chat lacks: skipped with a notice, not counted
        let skipped = search(&ctx, &Query::picker("status:doing release"));
        assert!(skipped.skipped.iter().any(|s| s.message() == "Chat: not searched for `status:`"), "{:?}", skipped.skipped.iter().map(Skipped::message).collect::<Vec<_>>());
        assert_eq!(skipped.counts.unwrap().get(Kind::CHAT), 0);
        // no chat state or no account: no chat source at all, and nothing to skip
        let none = Ctx { vault: &v, mail: None, posts: &posts, chat: None };
        let found = search(&none, &Query::picker("status:doing release"));
        assert!(!none.chat_open() && found.skipped.iter().all(|s| s.kind != Kind::CHAT) && found.counts.unwrap().get(Kind::CHAT) == 0);
        let empty = crate::chat::state::ChatState::new();
        assert!(!Ctx { chat: Some(&empty), ..none }.chat_open() && Ctx { chat: Some(&empty), ..none }.chat_snapshot().is_none());
    }

    // spec: NAV-050, NAV-052
    #[test]
    fn a_prefix_and_the_buttons_choose_the_listed_sources_and_every_source_is_counted() {
        let (v, _dir) = fixture();
        let db = mail_db_with(&[("Banana order".into(), 10), ("Banana again".into(), 20)]);
        let mut posts = PostIndex::in_memory();
        let mut p = post("p1", "ada", crate::time::now() - 3600, None);
        p.text_markdown = "banana republic".into();
        posts.add("acct", "home", &[p]);
        let ctx = Ctx { vault: &v, mail: Some(&db), posts: &posts, chat: None };
        let sel = |kinds: &[Kind]| kinds.iter().fold(None, |acc: Option<Selection>, k| Some(acc.map_or(Selection::only(*k), |a| a.toggled(*k).unwrap_or(a)))).unwrap();
        let groups = |text: &str, shown: Selection| {
            let q = Query::picker(text).with_sources(Prefixes::default(), shown);
            let mut g: Vec<&str> = all_hits(&ctx, &q).iter().map(|h| h.group).collect();
            g.dedup();
            g
        };
        assert_eq!(groups("banana", Selection::all()), [NOTES, MAIL, POSTS]);
        assert_eq!(groups("banana", Selection::only(Kind::MAIL)), [MAIL], "a solo lists one source");
        assert_eq!(groups("banana", sel(&[Kind::NOTES, Kind::POSTS])), [NOTES, POSTS], "the default selection lists its sources");
        // a prefix wins over the buttons, and the prefix is not searched for
        assert_eq!(groups("s:banana", Selection::only(Kind::MAIL)), [POSTS]);
        assert_eq!(groups("f: banana", Selection::all()), [NOTES]);
        assert_eq!(groups("fm:banana", Selection::only(Kind::POSTS)), [NOTES, MAIL]);
        assert_eq!(groups("m:", Selection::all()), Vec::<&str>::new(), "a prefix alone: nothing to look for");
        assert_eq!(groups("from:ann banana", Selection::only(Kind::POSTS)), [] as [&str; 0], "a field prefix is text: no post of ann here");
        // every source is counted, whatever is listed
        let q = Query::picker("s:banana");
        let found = search(&ctx, &q);
        let counts = found.counts.unwrap();
        assert_eq!((counts.get(Kind::NOTES), counts.get(Kind::MAIL), counts.get(Kind::POSTS)), (3 + 1, 2, 1), "notes: three lines of Fruit and the name; mail 2; posts 1");
        assert_eq!(all_hits(&ctx, &q).len(), 1, "but only posts are listed");
        let none = search(&ctx, &Query::picker("zzzz")).counts.unwrap();
        assert_eq!((none.get(Kind::NOTES), none.get(Kind::MAIL), none.get(Kind::POSTS)), (0, 0, 0), "a source with no hit is counted: 0");
        assert!(search(&ctx, &Query::picker("  ")).counts.is_none(), "nothing typed: no counts");
        // no mail store: no mail count, and a mail prefix lists nothing
        let ctx2 = Ctx { vault: &v, mail: None, posts: &posts, chat: None };
        assert_eq!(search(&ctx2, &Query::picker("banana")).counts.unwrap().get(Kind::MAIL), 0);
        assert!(all_hits(&ctx2, &Query::picker("m:banana")).is_empty());
    }

    /// What a view asks in one frame, for a test.
    fn ask(text: &str, stamp: (u64, u64), debounced: bool, now: bool, listed: Selection) -> Ask<'_> {
        Ask { slot: Slot::PICKER, text, stamp, debounced, now, listed, blank: false, invalid: false }
    }

    /// A list that is made on the spot (the names of files).
    fn here(f: impl FnOnce() -> Found) -> impl FnOnce(&mut SearchWorker) -> Start {
        move |_| Start::Done(f())
    }

    // spec: NAV-052
    #[test]
    fn another_selection_lists_the_kept_hits_without_a_new_search() {
        let mut r = Results::default();
        let mut w = SearchWorker::default();
        let hits = || Found { hits: vec![hit(NOTES, "a"), hit(NOTES, "b"), hit(MAIL, ""), hit(POSTS, "")], counts: Some(Counts::of(&[2, 1, 1, 0])), ..Default::default() };
        let groups = |r: &Results| r.hits().iter().map(|h| h.group).collect::<Vec<_>>();
        assert_eq!(r.refresh(&mut w, &ask("x", (1, 1), false, false, Selection::only(Kind::MAIL)), here(hits)), Refreshed::Made);
        assert_eq!(groups(&r), [MAIL]);
        assert_eq!(r.counts(), Some(&Counts::of(&[2, 1, 1, 0])), "the others are counted");
        assert_eq!(r.refresh(&mut w, &ask("x", (1, 1), false, false, Selection::all()), |_| panic!("no new search")), Refreshed::Relisted);
        assert_eq!(groups(&r), [NOTES, NOTES, MAIL, POSTS], "back in the order of the sources");
        let two = Selection::only(Kind::POSTS).toggled(Kind::NOTES).unwrap();
        assert_eq!(r.refresh(&mut w, &ask("x", (1, 1), false, false, two), |_| panic!("no new search")), Refreshed::Relisted);
        assert_eq!(groups(&r), [NOTES, NOTES, POSTS]);
        assert_eq!(r.refresh(&mut w, &ask("x", (1, 1), false, false, two), |_| panic!("no new search")), Refreshed::Unchanged);
        // a list without sources is always listed
        let mut names = Results::default();
        names.refresh(&mut w, &ask("", (1, 1), false, false, Selection::only(Kind::POSTS)), here(|| Found { hits: vec![hit("", "")], ..Default::default() }));
        assert_eq!(names.hits().len(), 1);
    }

    // spec: DEV-031
    #[test]
    fn dataflow_vault_search() {
        let (v, _dir) = fixture();
        let db = mail_db_with(&[("Banana order".into(), 10)]);
        let mut posts = PostIndex::in_memory();
        let mut p = post("p1", "ada", crate::time::now() - 3600, None);
        p.text_markdown = "banana republic".into();
        posts.add("acct", "home", &[p]);
        let ctx = Ctx { vault: &v, mail: Some(&db), posts: &posts, chat: None };
        let flow = crate::dataflow::record(|| {
            assert!(!all_hits(&ctx, &Query::picker("banana")).is_empty());
        });
        crate::dataflow::verify(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/vault-search.md"), "vault_search", &crate::dataflow::render_mermaid(&flow));
    }

    fn hit(group: &'static str, rel: &str) -> Hit {
        let action = if group == NOTES { Action::GotoMatch { rel: rel.into(), line: 0, col: 0 } } else { Action::FocusEditor };
        Hit::new(group, String::new(), String::new(), action)
    }

    fn found(hits: Vec<Hit>) -> Found {
        Found { hits, ..Default::default() }
    }

    // spec: NAV-022, NAV-007
    #[test]
    fn groups_have_a_heading_with_their_count() {
        let hits = [hit("Notes", "a"), hit("Notes", "b"), hit("Posts", "")];
        assert_eq!(group_headers(&hits, GROUP_LIMIT), [("Notes", "Notes  2".to_string()), ("Posts", "Posts  1".to_string())]);
        let full: Vec<Hit> = (0..GROUP_LIMIT).map(|_| hit("Mail", "")).collect();
        assert_eq!(group_headers(&full, GROUP_LIMIT)[0].1, "Mail  20+", "a group at its limit may have more");
        assert_eq!(group_headers(&full, SIDEBAR_GROUP_LIMIT)[0].1, "Mail  20", "the limit is the view's");
        let cut: Vec<Hit> = (0..SIDEBAR_GROUP_LIMIT).map(|_| hit("Mail", "")).collect();
        assert_eq!(group_headers(&cut, SIDEBAR_GROUP_LIMIT)[0].1, format!("Mail  {SIDEBAR_GROUP_LIMIT}+"), "a group cut at the sidebar's limit says so");
        assert_eq!(SIDEBAR_GROUP_LIMIT, 200);
        assert!(group_headers(&[hit("", "")], GROUP_LIMIT).is_empty(), "no groups, no headings");
    }

    // spec: NAV-008
    #[test]
    fn blocks_are_the_notes_and_the_other_groups_as_a_whole() {
        // A A B | mail mail | post post
        let hits = [hit(NOTES, "A"), hit(NOTES, "A"), hit(NOTES, "B"), hit(MAIL, ""), hit(MAIL, ""), hit(POSTS, ""), hit(POSTS, "")];
        let next: Vec<usize> = (0..hits.len()).map(|i| next_block(&hits, i)).collect();
        assert_eq!(next, [2, 2, 3, 5, 5, 5, 6], "the first hit of the next file or group; none after the last: stay");
        let prev: Vec<usize> = (0..hits.len()).map(|i| prev_block(&hits, i)).collect();
        assert_eq!(prev, [0, 1, 0, 2, 2, 3, 3], "the first hit of the previous file or group; none before the first: stay");
        assert_eq!((next_block(&[], 0), prev_block(&[], 0)), (0, 0));
    }

    // spec: NAV-022, NAV-023, NAV-007, NAV-024
    #[test]
    fn the_views_ask_with_their_own_size_of_the_answer() {
        let (v, dir) = fixture();
        let many = "banana\n".repeat(30);
        std::fs::write(dir.join("Many.md"), &many).unwrap();
        let v2 = Vault::open(&dir).unwrap();
        let lines = |q: Query| note_hits(&v2, &q).into_iter().filter(|h| h.detail.starts_with("Many")).count();
        assert_eq!((lines(Query::picker("banana")), lines(Query::sidebar("banana"))), (PICKER_NOTE_LINES, SIDEBAR_NOTE_LINES));
        assert_eq!(note_hits(&v, &Query::sidebar("banana")).iter().filter(|h| h.detail.starts_with("Fruit")).count(), 4, "all four lines of a short note");
        // the same hits otherwise: one engine
        let db = mail_db_with(&[("Banana order".into(), 10)]);
        let posts = PostIndex::in_memory();
        let ctx = Ctx { vault: &v, mail: Some(&db), posts: &posts, chat: None };
        let groups = |q: Query| all_hits(&ctx, &q).iter().map(|h| h.group).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(groups(Query::picker("ban*")), groups(Query::sidebar("ban*")));
    }

    // spec: NAV-024
    #[test]
    fn a_wildcard_pattern_reads_a_line_only_up_to_2000_characters_and_a_plain_word_all_of_it() {
        let (_, dir) = fixture();
        let line = format!("{}needle", "x".repeat(MAX_LINE_CHARS + 500));
        std::fs::write(dir.join("Minified.md"), format!("{line}\nplain needle\n")).unwrap();
        let v = Vault::open(&dir).unwrap();
        let lines = |q: &str| note_hits(&v, &Query::sidebar(q)).into_iter().filter(|h| h.detail.starts_with("Minified")).count();
        assert_eq!(lines("nee*"), 1, "the needle past the 2000th character of the first line is not read: only the short line is found");
        assert_eq!(lines("needle"), 2, "a plain word is looked up in the whole line");
        let early = format!("needle{}", "x".repeat(MAX_LINE_CHARS + 500));
        std::fs::write(dir.join("Minified.md"), early).unwrap();
        let v = Vault::open(&dir).unwrap();
        assert_eq!(note_hits(&v, &Query::sidebar("nee*")).into_iter().filter(|h| h.detail.starts_with("Minified")).count(), 1, "inside the first 2000 characters it is found");
    }

    // spec: NAV-024
    #[test]
    fn a_list_is_made_again_for_another_query_or_state_and_not_more_often_than_the_debounce() {
        let mut r = Results::default();
        let mut w = SearchWorker::default();
        let clock = HeldDebounce::new();
        let make = || here(|| found(vec![hit(NOTES, "a")]));
        let all = Selection::all();
        assert_eq!(r.refresh(&mut w, &ask("", (1, 1), false, false, all), make()), Refreshed::Made);
        assert!(r.is_made());
        assert_eq!(r.refresh(&mut w, &ask("", (1, 1), false, false, all), |_| panic!("the same query and state")), Refreshed::Unchanged);
        assert_eq!(r.refresh(&mut w, &ask("a", (1, 1), true, false, all), make()), Refreshed::Waits, "right after the last list");
        assert!(r.hits().len() == 1);
        assert_eq!(r.refresh(&mut w, &ask("a", (1, 1), true, true, all), here(Found::default)), Refreshed::Made, "Enter asks for the list now");
        assert!(r.hits().is_empty());
        assert_eq!(r.refresh(&mut w, &ask("a", (1, 2), true, false, all), make()), Refreshed::Waits, "another state of the data waits like another query");
        clock.pause();
        assert_eq!(r.refresh(&mut w, &ask("a", (1, 2), true, false, all), make()), Refreshed::Made);
        assert_eq!(r.refresh(&mut w, &ask("b", (1, 2), false, false, all), make()), Refreshed::Made, "not debounced: at once");
        assert_eq!(r.take(0).group, NOTES);
    }

    /// A formula SVG of `tex` written at `rel` of the vault folder.
    fn write_formula(dir: &std::path::Path, rel: &str, tex: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, crate::math::svg::write(tex, false, "Uses.md").unwrap()).unwrap();
    }

    /// A vault with a formula SVG that two notes embed, one that none embeds, an SVG that is no
    /// formula SVG (its text says "alpha" and "zebra") and a note that only names the first.
    fn formula_fixture() -> (Vault, test_dir::TestDir) {
        let (_, dir) = fixture();
        write_formula(&dir, "Formulas/a.svg", "\\alpha + x^2");
        write_formula(&dir, "Formulas/unused.svg", "\\beta^2");
        std::fs::write(dir.join("Formulas/pic.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><text>alpha zebra</text></svg>").unwrap();
        std::fs::write(dir.join("Uses.md"), "# Uses\nSee ![[a.svg]] here\n").unwrap();
        std::fs::write(dir.join("Also.md"), "intro\n\n![[Formulas/a.svg]]\n").unwrap();
        std::fs::write(dir.join("Names.md"), "[[a.svg]] is only linked\n").unwrap();
        (Vault::open(&dir).unwrap(), dir)
    }

    fn rows(v: &Vault, q: &str) -> Vec<(String, String)> {
        note_hits(v, &Query::picker(q)).into_iter().map(|h| (h.title, h.detail)).collect()
    }

    // spec: NAV-075
    #[test]
    fn nav_075_the_tex_of_a_formula_svg_is_found_together_with_the_notes_that_embed_it() {
        let (v, dir) = formula_fixture();
        let hits = note_hits(&v, &Query::picker("\\alpha"));
        let got: Vec<(String, String)> = hits.iter().map(|h| (h.title.clone(), h.detail.clone())).collect();
        let row = |t: &str, d: &str| (t.to_string(), d.to_string());
        assert_eq!(
            got,
            [row("\\alpha + x^2", "formula  ·  a.svg  ·  in 2 notes"), row("![[Formulas/a.svg]]", "Also  ·  line 3"), row("See ![[a.svg]] here", "Uses  ·  line 2")],
            "the file, then the notes that embed it; a link that is no embed is not one"
        );
        assert_eq!(hits[0].marks, std::iter::once(0..6).collect::<Vec<_>>(), "the found text is marked");
        assert!(matches!(&hits[0].action, Action::OpenFormula { rel } if rel == std::path::Path::new("Formulas/a.svg")), "a click on the file");
        assert!(matches!(&hits[1].action, Action::GotoMatch { rel, line: 2, col: 0 } if rel == std::path::Path::new("Also.md")), "a click on a note: at the embed");
        assert!(matches!(&hits[2].action, Action::GotoMatch { rel, line: 1, col: 4 } if rel == std::path::Path::new("Uses.md")));
        assert!(hits.iter().all(|h| h.group == NOTES), "the group of the notes");
        // matching as for notes: case ignored, wildcards, the found text marked
        let found = note_hits(&v, &Query::picker("X^2"));
        assert_eq!((found[0].title.as_str(), found[0].marks.clone()), ("\\alpha + x^2", std::iter::once(9..12).collect::<Vec<_>>()));
        assert_eq!(rows(&v, "\\ALPHA").len(), 3);
        assert_eq!(rows(&v, "\\al*a +").len(), 3, "a wildcard");
        // an SVG that no note embeds is a hit too
        assert_eq!(rows(&v, "beta"), [row("\\beta^2", "formula  ·  unused.svg  ·  not in a note")]);
        // fields and NOT work on them as on notes
        assert_eq!(rows(&v, "alpha -x^2"), Vec::<(String, String)>::new());
        assert_eq!(rows(&v, "path:formulas/ beta").len(), 1);
        // a limit of one note line per hit
        let one = note_hits(&v, &Query { note_lines: 1, ..Query::picker("alpha") });
        assert_eq!(one.len(), 2);
        // an SVG without <shale:math> is not indexed: its text is not found
        assert!(rows(&v, "zebra").is_empty());
        assert_eq!(rows(&v, "pic"), [row("pic.svg", "name")], "it is a file like another: found by its name");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // spec: NAV-075, NAV-052
    #[test]
    fn nav_075_the_count_of_the_notes_counts_the_formula_hits() {
        let (v, dir) = formula_fixture();
        let posts = PostIndex::in_memory();
        let ctx = Ctx { vault: &v, mail: None, posts: &posts, chat: None };
        let found = search(&ctx, &Query::picker("alpha"));
        assert_eq!(found.counts.map(|c| c.get(Kind::NOTES)), Some(3));
        assert_eq!(group_headers(&found.hits, GROUP_LIMIT), [(NOTES, "Notes  3".to_string())]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // spec: NAV-075
    #[test]
    fn nav_075_the_index_follows_a_file_that_is_added_changed_moved_or_removed() {
        let (mut v, dir) = formula_fixture();
        let row = |t: &str, d: &str| (t.to_string(), d.to_string());
        // added
        assert!(rows(&v, "gamma").is_empty());
        write_formula(&dir, "Formulas/g.svg", "\\gamma_1");
        v.rescan();
        assert_eq!(rows(&v, "gamma"), [row("\\gamma_1", "formula  ·  g.svg  ·  not in a note")]);
        // a file is read once for each change: a rescan of an unchanged file keeps what it read
        let first = v.formulas[std::path::Path::new("Formulas/g.svg")].svg.clone().unwrap();
        v.rescan();
        assert!(std::sync::Arc::ptr_eq(&first, v.formulas[std::path::Path::new("Formulas/g.svg")].svg.as_ref().unwrap()));
        // changed (by another program): the old TeX is gone
        let before = v.generation;
        write_formula(&dir, "Formulas/g.svg", "\\delta_12");
        v.rescan();
        assert!(v.generation > before, "a change of an SVG is a change of the vault");
        assert!(rows(&v, "gamma").is_empty());
        assert_eq!(rows(&v, "delta"), [row("\\delta_12", "formula  ·  g.svg  ·  not in a note")]);
        // a note that embeds it later
        std::fs::write(dir.join("Uses.md"), "# Uses\n![[g.svg]]\n").unwrap();
        v.rescan();
        assert_eq!(rows(&v, "delta")[1], row("![[g.svg]]", "Uses  ·  line 2"));
        // moved
        v.rename(crate::git::TreeGuard::shared_test(), std::path::Path::new("Formulas/g.svg"), std::path::Path::new("Moved/g2.svg"), true).unwrap();
        let moved = rows(&v, "delta");
        assert_eq!(moved[0], row("\\delta_12", "formula  ·  g2.svg  ·  in 1 note"));
        // an SVG that stops being a formula SVG
        std::fs::write(dir.join("Moved/g2.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\"><text>delta</text></svg>").unwrap();
        v.rescan();
        assert!(rows(&v, "delta").is_empty(), "no formula, no TeX, and the name has no delta");
        // removed
        std::fs::remove_file(dir.join("Formulas/unused.svg")).unwrap();
        v.rescan();
        assert!(rows(&v, "beta").is_empty() && !v.formulas.contains_key(std::path::Path::new("Formulas/unused.svg")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // spec: NAV-075, QUERY-015
    #[test]
    fn nav_075_the_snapshot_holds_the_formula_and_the_embeds_and_reads_no_file() {
        let (v, dir) = formula_fixture();
        let snap = v.search_snapshot();
        let a = snap.notes.iter().find(|n| n.file.rel == std::path::Path::new("Formulas/a.svg")).unwrap();
        assert_eq!(a.formula.as_ref().map(|f| f.tex.as_str()), Some("\\alpha + x^2"));
        assert_eq!(a.embedded_by.iter().map(|e| (e.rel.to_string_lossy().into_owned(), e.line, e.col)).collect::<Vec<_>>(), [("Also.md".to_string(), 2, 0), ("Uses.md".to_string(), 1, 4)]);
        let pic = snap.notes.iter().find(|n| n.file.rel == std::path::Path::new("Formulas/pic.svg")).unwrap();
        assert!(pic.formula.is_none() && pic.embedded_by.is_empty());
        // the files are gone: the snapshot (and a search of it) needs none
        std::fs::remove_dir_all(dir.join("Formulas")).unwrap();
        assert_eq!(note_hits(&v, &Query::picker("alpha")).len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
