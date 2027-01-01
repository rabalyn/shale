//! The search of the history by block id (CHAT-571, #1483): a deleted message is found in every version of the history, not only in the note at the path it has now.
//!
//! Every commit's notes are walked ([`objects::walk_notes`]: every name that ends with `.md`, in any folder but `.git` and `.shale` at the top, the trash included), their blobs
//! are streamed ([`objects::stream_blobs`]: sizes first, chunks limited by count and bytes, nothing kept, a version above the limit not read) and the **raw bytes** are
//! tested for the block id (`m-` and 16 hex digits) first: a blob that does not hold it is never decoded or parsed. What may change of a version that does:
//!
//! - **at a path of the deletion** (its note and copies): as before, whatever the note is;
//! - **at any other path**: only when the text is a chat note that holds a saved message with exactly this block id and has the **identity** of the deletion's note (type,
//!   account, room, and the day or the month). The identity is the one of this device's own versions of the deletion's notes ([`scope`]): never taken from what a remote
//!   brings, and for a marker (`adopt`) only from the history before anything of the remote is merged;
//! - **the preview of a quote** (`> ↩ … [[note#^id|text]]`) of a link to the deletion's note goes in a chat note of any identity, in a search of this device's own queue only;
//! - **every other note keeps every byte**: a note of the person that mentions, links or embeds the block id is not changed.
//!
//! What holds the block id and is not cleaned is counted, by reason ([`Reason`]), and said: never passed over.

use super::objects::{self, NoteVersion, NoteWalk, Obj};
use super::report::{Reason, Remain};
use super::{fix_key, list_commits, redact_note, Fixed, NoteAt, Scan, Seen, Targets};
use crate::note_rules::{self, Held, Identity};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// A version above this many bytes is not read (the text of a note that Shale writes is far below it).
pub(super) const LIMIT: u64 = 64 << 20;

/// Two byte order marks in front of a text: no reader of the front matter sees it, so what the file is is not known.
pub(super) const TWO_MARKS: [u8; 6] = [0xEF, 0xBB, 0xBF, 0xEF, 0xBB, 0xBF];

// Tests: the limit of a version, in place of [`LIMIT`], on this thread.
#[cfg(test)]
thread_local!(static TEST_LIMIT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) });

// Tests: how many blobs were decoded for a look on this thread (work, not time).
#[cfg(test)]
thread_local!(pub(crate) static PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// Tests: the limit of the search on this thread (None: [`LIMIT`]).
#[cfg(all(test, unix))]
pub(crate) fn set_limit(limit: Option<u64>) {
    TEST_LIMIT.with(|l| l.set(limit));
}

fn limit() -> u64 {
    #[cfg(test)]
    if let Some(n) = TEST_LIMIT.with(|l| l.get()) {
        return n;
    }
    LIMIT
}

/// Whose search it is: this device's own queue, or a marker that another device wrote (CHAT-449).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Own,
    Adopt,
}

/// What the search knows of the notes of the deletions of `t`, from this device only: for each deletion (by its place in `Targets::deletions`) the identities of its notes.
pub(super) struct Scope {
    mode: Mode,
    ids: Vec<Vec<Identity>>,
}

impl Scope {
    /// What the search of another history of the same vault knows, for the same targets.
    pub(super) fn join(&mut self, other: Scope) {
        for (mine, theirs) in self.ids.iter_mut().zip(other.ids) {
            for i in theirs {
                push_identity(mine, i);
            }
        }
    }
}

/// A version that a deletion changes or reads, shown to the caller of [`scan`] while its text is at hand: its path, its blob, its text and the deletions (places in
/// `Targets::deletions`) that apply to it.
pub(super) struct Visit<'a> {
    pub path: &'a [u8],
    pub oid: &'a str,
    pub text: &'a str,
    pub deletions: &'a [usize],
}

/// Does `hay` hold `needle`?
pub(super) fn contains(hay: &[u8], needle: &[u8]) -> bool {
    let Some((&first, rest)) = needle.split_first() else { return true };
    let mut at = 0;
    while let Some(p) = hay[at..].iter().position(|b| *b == first) {
        let start = at + p;
        if hay[start + 1..].starts_with(rest) {
            return true;
        }
        at = start + 1;
    }
    false
}

/// The ASCII letters of `raw` read as UTF-16, one byte for each unit (a unit that is no ASCII letter becomes `?`), in both byte orders and at both offsets (a file with a mark, one
/// without, and one that is cut at the front): what `mentions` looks through, so that a block id in a UTF-16 note is found. Only for bytes that hold a NUL byte (a text has none); none
/// otherwise.
pub(crate) fn utf16_views(raw: &[u8]) -> Vec<Vec<u8>> {
    if !raw.contains(&0) {
        return vec![];
    }
    let mut views = vec![];
    for offset in [0, 1] {
        for le in [true, false] {
            let view = raw[offset..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|u| {
                    let (lo, hi) = if le { (u[0], u[1]) } else { (u[1], u[0]) };
                    if hi == 0 && lo < 0x80 {
                        lo
                    } else {
                        b'?'
                    }
                })
                .collect();
            views.push(view);
        }
    }
    views
}

fn push_identity(into: &mut Vec<Identity>, i: Identity) {
    if !into.contains(&i) {
        into.push(i);
    }
}

/// The commits that the local branches point at (this device's own history; what a fetch brought into the remote-tracking branches is not).
fn own_tips(repo: &super::Repo) -> Result<Vec<String>, String> {
    let heads: Vec<(String, String)> = super::commit_refs(repo)?.into_iter().filter(|(n, _)| n.starts_with("refs/heads/")).collect();
    Ok(super::tips(&heads))
}

/// Add the identities that the blob `raw` at one of the paths of the deletions gives (the message is held, live or deleted, by a chat note).
fn identities_of_blob(t: &Targets, path: &[u8], raw: &[u8], ids: &mut [Vec<Identity>]) {
    let Ok((text, _)) = crate::vault::decode_note(raw.to_vec()) else { return };
    for (d, del) in t.deletions.iter().enumerate().filter(|(_, del)| del.paths.iter().any(|p| p == path)) {
        for id in del.ids.iter().filter(|id| contains(raw, id.as_bytes())) {
            if let (held, Some(i)) = note_rules::held_in(&text, id) {
                if held != Held::No {
                    push_identity(&mut ids[d], i);
                }
            }
        }
    }
}

/// The identities from this device's own history: every version at a path of a deletion on the local branches that holds the message.
fn identities_in_history(repo: &super::Repo, t: &Targets, ids: &mut [Vec<Identity>]) -> Result<(), String> {
    let tips = own_tips(repo)?;
    if tips.is_empty() {
        return Ok(());
    }
    let commits: Vec<String> = list_commits(repo, &tips)?.into_iter().map(|(sha, _)| sha).collect();
    let paths: Vec<Vec<u8>> = t.notes.keys().cloned().collect();
    let mut at: HashMap<String, Vec<usize>> = HashMap::new();
    let mut order: Vec<String> = vec![];
    for found in objects::walk(repo, &commits, &paths)? {
        for f in found {
            let e = at.entry(f.oid.clone()).or_default();
            if e.is_empty() {
                order.push(f.oid.clone());
            }
            if !e.contains(&f.path) {
                e.push(f.path);
            }
        }
    }
    objects::stream_blobs(repo, &order, limit(), &mut |blob: &Obj| {
        for p in &at[&blob.oid] {
            identities_of_blob(t, &paths[*p], &blob.content, ids);
        }
        Ok(())
    })?;
    Ok(())
}

/// The identities from the notes on the disk at the paths of the deletions (this device's own queue only; a note that is gone or cannot be read gives none).
fn identities_on_disk(repo: &super::Repo, t: &Targets, ids: &mut [Vec<Identity>]) {
    for (d, del) in t.deletions.iter().enumerate() {
        for p in &del.paths {
            let Some(abs) = super::names::path_of(p).ok().and_then(|rel| super::confined(&repo.vault, &rel)) else { continue };
            let Ok(raw) = crate::fsutil::read(&abs) else { continue };
            let mut one = vec![vec![]; t.deletions.len()];
            identities_of_blob(t, p, &raw, &mut one);
            for i in std::mem::take(&mut one[d]) {
                push_identity(&mut ids[d], i);
            }
        }
    }
}

/// What the search knows of the deletions of `t` before it looks at anything else: who their notes are. For [`Mode::Adopt`] it must be made before anything of the remote is merged.
pub(super) fn scope(repo: &super::Repo, t: &Targets, mode: Mode) -> Result<Scope, String> {
    let mut ids: Vec<Vec<Identity>> = vec![vec![]; t.deletions.len()];
    if t.deletions.iter().all(|d| d.ids.is_empty()) {
        return Ok(Scope { mode, ids });
    }
    identities_in_history(repo, t, &mut ids)?;
    if mode == Mode::Own {
        identities_on_disk(repo, t, &mut ids);
    }
    Ok(Scope { mode, ids })
}

/// Which deletion the raw bytes of a blob mention: the block ids of it that are there (empty when only its event id is).
struct Hit {
    d: usize,
    ids: Vec<String>,
}

/// Which look at a blob it is: the first one over the history, or the second one at the versions that quote the message from a name that was not known then.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    First,
    Second,
}

/// What a search has found so far.
struct Run<'a> {
    t: &'a Targets<'a>,
    scope: &'a Scope,
    fixed: Fixed,
    /// where the cleaned text of a changed version is written at once (`hash-object -w`) so that none is kept in memory; None: only the key is kept
    store: Option<&'a super::Repo>,
    /// what is stored is on the disk for sure before the run goes on: the blob it was made from is removed without a commit that holds the new one (CHAT-590)
    durable: bool,
    /// the first error of the store
    err: Option<String>,
    /// the versions that were looked at and are of the deletions or change (indexes into the walk's versions)
    matched: HashSet<u32>,
    unclear: BTreeMap<Vec<u8>, BTreeSet<String>>,
    remains: BTreeMap<(Vec<u8>, Reason), BTreeSet<String>>,
    visit: &'a mut dyn FnMut(&Visit<'_>),
    pass: Pass,
    /// the names (as a link writes them) of the versions that were found to be the same note as the deletion's, by deletion: where a quote of the message may link to
    names: Vec<BTreeSet<String>>,
    /// the versions (indexes) that quote the message from a name that is not known yet: they are looked at again when every name is known
    later: BTreeSet<u32>,
    /// the changed versions that decide whether a rewrite of the remote is believed: at a path of the deletions, plain UTF-8 without a byte order mark
    decisive: HashSet<(Vec<u8>, String)>,
    /// block id → the deletions (places in `Targets::deletions`) that name it
    by_id: HashMap<String, Vec<usize>>,
    /// the paths of the notes in which only a quote of a message changes (no deletion applies to the note itself)
    quoting: BTreeSet<Vec<u8>>,
    /// (deletion, block id) of the messages whose text a version that changes shows: the message itself, or the preview of a quote (CHAT-576)
    touched: BTreeSet<(usize, String)>,
}

impl<'a> Run<'a> {
    fn new(t: &'a Targets<'a>, scope: &'a Scope, store: Option<&'a super::Repo>, visit: &'a mut dyn FnMut(&Visit<'_>)) -> Run<'a> {
        let names = vec![BTreeSet::new(); t.deletions.len()];
        let mut by_id: HashMap<String, Vec<usize>> = HashMap::new();
        for (d, del) in t.deletions.iter().enumerate() {
            for id in &del.ids {
                by_id.entry(id.clone()).or_default().push(d);
            }
        }
        Run {
            t,
            scope,
            fixed: HashMap::new(),
            store,
            durable: false,
            err: None,
            matched: HashSet::new(),
            unclear: BTreeMap::new(),
            remains: BTreeMap::new(),
            visit,
            pass: Pass::First,
            names,
            later: BTreeSet::new(),
            decisive: HashSet::new(),
            by_id,
            quoting: BTreeSet::new(),
            touched: BTreeSet::new(),
        }
    }

    fn remain(&mut self, v: &NoteVersion, reason: Reason) {
        self.remains.entry((v.path.clone(), reason)).or_default().insert(v.oid.clone());
    }

    fn mentions(&self, raw: &[u8]) -> Vec<Hit> {
        // a UTF-16 text (with a mark or without, in either byte order) is looked through as its ASCII letters too, so a block id in it is found and the version is counted (CHAT-571, CHAT-578)
        let wide = utf16_views(raw);
        let views: Vec<&[u8]> = std::iter::once(raw).chain(wide.iter().map(Vec::as_slice)).collect();
        // the block ids that the bytes hold are looked up once for the whole list of deletions (`m-` and the 16 characters after it), so the work does not grow with their number (CHAT-576)
        let mut found: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for view in &views {
            let mut from = 0;
            while let Some(p) = view[from..].windows(2).position(|w| w == b"m-") {
                let at = from + p;
                if let Some(id) = view.get(at..at + 18).and_then(|b| std::str::from_utf8(b).ok()) {
                    for d in self.by_id.get(id).into_iter().flatten() {
                        let ids = found.entry(*d).or_default();
                        if !ids.iter().any(|i| i == id) {
                            ids.push(id.to_string());
                        }
                    }
                }
                from = at + 1;
            }
        }
        let mut hits = vec![];
        for (d, del) in self.t.deletions.iter().enumerate() {
            let ids = found.remove(&d).unwrap_or_default();
            let event = !del.red.event_id.is_empty() && views.iter().any(|v| contains(v, del.red.event_id.as_bytes()));
            if !ids.is_empty() || event {
                hits.push(Hit { d, ids });
            }
        }
        hits
    }

    /// The deletions that change this version (at one of their paths, or a chat note of the same identity that holds the message), whether it holds a live message of
    /// a chat note that is not known to be the same, and the deletions it is the same note of by its identity (not by its path).
    fn applies(&self, v: &NoteVersion, text: &str, hits: &[Hit]) -> (Vec<usize>, bool, Vec<usize>) {
        let mut apply = vec![];
        let mut by_identity = vec![];
        let mut other = false;
        for h in hits {
            if self.t.deletions[h.d].paths.contains(&v.path) {
                apply.push(h.d);
                continue;
            }
            for id in &h.ids {
                let (held, ident) = note_rules::held_in(text, id);
                if held == Held::No {
                    continue;
                }
                if ident.as_ref().is_some_and(|i| self.scope.ids[h.d].iter().any(|k| k.same(i))) {
                    apply.push(h.d);
                    by_identity.push(h.d);
                    break;
                }
                other |= held == Held::Live;
            }
        }
        (apply, other, by_identity)
    }

    /// The names that a quote of the message of the deletion `d` may link to: the notes of the deletion and the names of the versions that were found to be the same note.
    fn known_names(&self, d: usize) -> Vec<String> {
        self.t.deletions[d].stems.iter().chain(&self.names[d]).cloned().collect()
    }

    /// What the quotes of the messages say of this text (the text as it is after the cleaning): whether one links to a name that is not known, and whether one links to a
    /// known name and still shows the text (what a rewrite taken in from another device leaves).
    fn quotes_left(&self, text: &str, hits: &[Hit]) -> (bool, bool) {
        let (mut unknown, mut kept) = (false, false);
        for h in hits {
            let known = self.known_names(h.d);
            for id in &h.ids {
                for target in note_rules::quote_targets(text, id) {
                    if known.contains(&target) {
                        kept = true;
                    } else {
                        unknown = true;
                    }
                }
            }
        }
        (unknown, kept)
    }

    /// The text with what the deletions of `apply` take out, and (in a search of this device's own queue) the previews of the message in the quotes that link to its note.
    fn cleaned(&self, text: &str, apply: &[usize], hits: &[Hit]) -> String {
        let mut now = text.to_string();
        for d in apply {
            if let Some(next) = redact_note(&now, self.t.deletions[*d].red) {
                now = next;
            }
        }
        if self.scope.mode == Mode::Own {
            for h in hits {
                for id in &h.ids {
                    if let Some(next) = note_rules::forget_previews(&now, id, &self.known_names(h.d)) {
                        now = next;
                    }
                }
            }
        }
        now
    }

    fn note_unclear(&mut self, v: &NoteVersion, text: &str, apply: &[usize]) {
        let unclear = apply.iter().any(|d| {
            let r = self.t.deletions[*d].red;
            r.blocks_of.as_deref().is_some_and(|anchor| note_rules::blocks_unclear(text, anchor, &r.blocks)) || r.block_ids.iter().any(|id| note_rules::block_id_unclear(text, id))
        });
        if unclear {
            self.unclear.entry(v.path.clone()).or_default().insert(v.oid.clone());
            self.remain(v, Reason::Unclear);
        }
        // no note was found that holds the message, so no older draft goes (CHAT-577): a version that keeps one for it is said, with a reason of its own
        let kept = apply.iter().any(|d| {
            let r = self.t.deletions[*d].red;
            r.blocks_of.as_deref().is_some_and(|anchor| self.t.unknown.contains(anchor) && note_rules::block_values(text, anchor).iter().any(|v| !r.blocks.contains(v)))
        });
        if kept {
            // (said as a version that could not be read for sure too, `Assessment::unclear` and `Outcome::Unclear`: CHAT-577 (4))
            self.unclear.entry(v.path.clone()).or_default().insert(v.oid.clone());
            self.remain(v, Reason::NoNoteFound);
        }
    }

    /// The messages whose text this version shows and that the cleaning takes out: live in a note that the deletion applies to, or the preview of a quote that is made `message`.
    fn note_touched(&mut self, text: &str, apply: &[usize], hits: &[Hit]) {
        for h in hits {
            for id in &h.ids {
                let here = apply.contains(&h.d);
                let live = here && note_rules::held_in(text, id).0 == Held::Live;
                let quoted = (here && !note_rules::quote_targets(text, id).is_empty()) || (self.scope.mode == Mode::Own && note_rules::forget_previews(text, id, &self.known_names(h.d)).is_some());
                if live || quoted {
                    self.touched.insert((h.d, id.clone()));
                }
            }
        }
    }

    /// One version whose blob mentions a deletion: decode it, clean it, and count what stays.
    fn judge(&mut self, vi: u32, v: &NoteVersion, raw: &[u8], hits: &[Hit]) {
        let at_path = hits.iter().any(|h| self.t.deletions[h.d].paths.contains(&v.path));
        let any_id = hits.iter().any(|h| !h.ids.is_empty());
        if !at_path && !any_id {
            return;
        }
        if raw.starts_with(&TWO_MARKS) {
            if any_id {
                self.remain(v, Reason::TwoMarks);
            }
            return;
        }
        #[cfg(test)]
        PARSED.with(|c| c.set(c.get() + 1));
        let Ok((text, form)) = crate::vault::decode_note(raw.to_vec()) else {
            if any_id {
                self.remain(v, Reason::Undecodable);
            }
            return;
        };
        let (apply, other, by_identity) = self.applies(v, &text, hits);
        for d in by_identity {
            if let Some(name) = super::stem_of(&v.path) {
                self.names[d].insert(name);
            }
        }
        let now = self.cleaned(&text, &apply, hits);
        if other {
            self.remain(v, Reason::OtherIdentity);
        }
        if !apply.is_empty() {
            self.note_unclear(v, &text, &apply);
            if self.pass == Pass::First {
                (self.visit)(&Visit { path: &v.path, oid: &v.oid, text: &text, deletions: &apply });
            }
        }
        let (unknown, kept) = self.quotes_left(&now, hits);
        if unknown && self.pass == Pass::First {
            self.later.insert(vi);
        } else if unknown {
            self.remain(v, Reason::UnknownQuote);
        }
        if kept {
            self.remain(v, Reason::QuoteKept);
        }
        if !apply.is_empty() || now != text {
            self.matched.insert(vi);
        }
        if now != text {
            self.note_touched(&text, &apply, hits);
            if apply.is_empty() {
                self.quoting.insert(v.path.clone());
            }
        }
        if now != text {
            match crate::vault::encode_note(&now, form) {
                Ok(bytes) => {
                    let plain = std::str::from_utf8(raw).is_ok() && !raw.starts_with(&[0xEF, 0xBB, 0xBF]);
                    if plain && self.t.notes.contains_key(&v.path) {
                        self.decisive.insert(fix_key(&v.path, &v.oid));
                    }
                    let id = self.store_text(bytes.into_owned());
                    self.fixed.insert(fix_key(&v.path, &v.oid), id);
                }
                Err(_) => self.remain(v, Reason::Unencodable),
            }
        }
        if hits.iter().flat_map(|h| &h.ids).any(|id| note_rules::copies(&now, id) > 0) {
            self.remain(v, Reason::Copy);
        }
    }

    /// The id of the blob that holds the cleaned text: written at once when the search has a place to write (the text is not kept), else empty.
    fn store_text(&mut self, bytes: Vec<u8>) -> String {
        #[cfg(test)]
        HELD.with(|h| h.set(h.get().max(bytes.len())));
        let Some(repo) = self.store else { return String::new() };
        // (git does not force a loose object to the disk unless it is told to)
        let args: &[&str] = if self.durable { &["-c", "core.fsync=loose-object", "hash-object", "-w", "--stdin"] } else { &["hash-object", "-w", "--stdin"] };
        match super::check_cancel().and_then(|()| super::exec_ok(repo, args, &[], Some(bytes))) {
            Ok(o) => super::text_of(&o),
            Err(e) => {
                self.err.get_or_insert(e);
                String::new()
            }
        }
    }

    /// A blob that was read: if its raw bytes mention a deletion, every version that has it is judged.
    fn look(&mut self, blob: &Obj, walk: &NoteWalk, by_oid: &HashMap<String, Vec<u32>>) -> Result<(), String> {
        let hits = self.mentions(&blob.content);
        if hits.is_empty() {
            return Ok(());
        }
        for vi in &by_oid[&blob.oid] {
            if self.pass == Pass::Second && !self.later.contains(vi) {
                continue;
            }
            self.judge(*vi, &walk.versions[*vi as usize], &blob.content, &hits);
        }
        self.err.take().map_or(Ok(()), Err)
    }

    /// The files of the vault that are still there under a path that is not one of the deletions, of which a version was matched (one that changes, or one that is the same note
    /// by its identity and has nothing to change any more, as in the search after a rewrite): when the same rules would still change them, or they cannot be judged and hold the
    /// block id, they are said (the working tree is not changed here, and the next save would commit the text again).
    fn still_in_vault(&mut self, vault: &std::path::Path, walk: &NoteWalk) {
        let paths: BTreeSet<Vec<u8>> = self.matched.iter().map(|vi| walk.versions[*vi as usize].path.clone()).filter(|p| !self.t.notes.contains_key(p)).collect();
        for path in paths {
            let Some(abs) = super::names::path_of(&path).ok().and_then(|rel| super::confined(vault, &rel)) else { continue };
            let Ok(raw) = crate::fsutil::read(&abs) else { continue };
            let hits = self.mentions(&raw);
            if hits.iter().all(|h| h.ids.is_empty()) {
                continue;
            }
            let v = NoteVersion { path, oid: String::new(), mode: "100644" };
            let still = match crate::vault::decode_note(raw.clone()) {
                Ok((text, _)) if !raw.starts_with(&TWO_MARKS) => {
                    let (apply, _, _) = self.applies(&v, &text, &hits);
                    self.cleaned(&text, &apply, &hits) != text
                }
                _ => true,
            };
            if still {
                self.remain(&v, Reason::InVault);
            }
        }
    }
}

/// Of the blobs `ids`, which no history holds (CHAT-590), those that hold something of the deletions: the blob, the note of the deletion as a person reads it (a blob has no name of its
/// own), and why it cannot be said for sure that it is the deleted message (None: it is, and everything of it is understood). The rules are those of a version in the history, only that
/// no path is known. What the person wrote beside the message is kept: the cleaned text is written into the repository first, as the rewrite of a history does. A blob above the limit
/// is not read, as no note is that large.
pub(super) fn judge_loose(repo: &super::Repo, t: &Targets, scope: &Scope, ids: &[String]) -> Result<Vec<(String, String, Option<Reason>)>, String> {
    let mut found = vec![];
    if t.deletions.iter().all(|d| d.ids.is_empty()) {
        return Ok(found);
    }
    let mut unseen = |_: &Visit<'_>| {};
    let mut run = Run::new(t, scope, Some(repo), &mut unseen);
    // (a blob without a name makes no name of a note known, so there is no later look)
    run.pass = Pass::Second;
    run.durable = true;
    objects::stream_blobs(repo, ids, limit(), &mut |blob: &Obj| {
        let hits = run.mentions(&blob.content);
        let Some(hit) = hits.iter().find(|h| !h.ids.is_empty()) else { return Ok(()) };
        run.judge(0, &NoteVersion { path: vec![], oid: blob.oid.clone(), mode: "100644" }, &blob.content, &hits);
        if let Some(e) = run.err.take() {
            return Err(e);
        }
        let note = t.deletions[hit.d].paths.first().map(|p| String::from_utf8_lossy(p).into_owned()).unwrap_or_default();
        let (unsure, cleaned) = (std::mem::take(&mut run.remains), std::mem::take(&mut run.fixed));
        if unsure.is_empty() && !cleaned.is_empty() {
            found.push((blob.oid.clone(), note.clone(), None));
        }
        found.extend(unsure.into_keys().map(|(_, why)| (blob.oid.clone(), note.clone(), Some(why))));
        Ok(())
    })?;
    Ok(found)
}

/// The remains as a person reads them: the name of the note, the number of versions, the reason.
fn remains_of(raw: BTreeMap<(Vec<u8>, Reason), BTreeSet<String>>) -> Vec<Remain> {
    raw.into_iter().map(|((path, reason), blobs)| Remain { note: String::from_utf8_lossy(&path).into_owned(), versions: blobs.len(), reason }).collect()
}

/// The files of the deletions in every commit (the notes are the search's own business), and the blobs they are (path, id).
fn fill_files(repo: &super::Repo, t: &Targets, shas: &[String], commits: &mut [Seen]) -> Result<BTreeSet<(Vec<u8>, String)>, String> {
    let mut blobs = BTreeSet::new();
    if t.files.is_empty() {
        return Ok(blobs);
    }
    let paths: Vec<Vec<u8>> = t.files.iter().cloned().collect();
    for (c, found) in commits.iter_mut().zip(objects::walk(repo, shas, &paths)?) {
        blobs.extend(found.iter().map(|f| (paths[f.path].clone(), f.oid.clone())));
        c.files.extend(found.into_iter().map(|f| paths[f.path].clone()));
    }
    Ok(blobs)
}

/// Every commit reachable from `tips` with the files it holds and the notes of interest (the versions of the deletions, and those that change), what the deletions make of them,
/// and what holds a block id and is not cleaned. `visit` is shown every version of the deletions while its text is at hand.
pub(super) fn scan(repo: &super::Repo, t: &Targets, tips: &[String], scope: &Scope, visit: &mut dyn FnMut(&Visit<'_>)) -> Result<Scan, String> {
    scan_with(repo, t, tips, scope, visit, false)
}

// Tests: the longest text of a changed version that was held at once on this thread (what is kept after the version is done is nothing: only its key and the id of its new blob).
#[cfg(test)]
thread_local!(pub(crate) static HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// [`scan`] that writes the cleaned text of every changed version into the repository as soon as it is made (`store`: the build of a rewrite) and keeps only (path, old blob) → the id
/// of the new blob. Without it nothing is written and the id is empty: the search only needs to know that the version changes.
pub(super) fn scan_with(repo: &super::Repo, t: &Targets, tips: &[String], scope: &Scope, visit: &mut dyn FnMut(&Visit<'_>), store: bool) -> Result<Scan, String> {
    if tips.is_empty() || (t.notes.is_empty() && t.files.is_empty()) {
        return Ok(Scan { commits: vec![], unclear: vec![], fixed: HashMap::new(), remains: vec![], decisive: HashSet::new(), file_blobs: BTreeSet::new(), touched: BTreeSet::new(), looked: 0, quoting: BTreeSet::new() });
    }
    let mut commits: Vec<Seen> = list_commits(repo, tips)?.into_iter().map(|(sha, parents)| Seen { sha, parents, notes: vec![], files: vec![] }).collect();
    let shas: Vec<String> = commits.iter().map(|c| c.sha.clone()).collect();
    let file_blobs = fill_files(repo, t, &shas, &mut commits)?;
    let mut run = Run::new(t, scope, store.then_some(repo), visit);
    let walk = if t.deletions.is_empty() { None } else { Some(objects::walk_notes(repo, &shas)?) };
    if let Some(walk) = &walk {
        let mut by_oid: HashMap<String, Vec<u32>> = HashMap::new();
        let mut order: Vec<String> = vec![];
        for (i, v) in walk.versions.iter().enumerate() {
            let e = by_oid.entry(v.oid.clone()).or_default();
            if e.is_empty() {
                order.push(v.oid.clone());
            }
            e.push(i as u32);
        }
        let big = objects::stream_blobs(repo, &order, limit(), &mut |blob: &Obj| run.look(blob, walk, &by_oid))?;
        for oid in &big {
            for vi in &by_oid[oid] {
                run.remain(&walk.versions[*vi as usize], Reason::TooLarge);
            }
        }
        // the versions that quote the message from a name that was not known then: now every name that is known is
        if !run.later.is_empty() {
            run.pass = Pass::Second;
            let again: Vec<String> = run.later.iter().map(|vi| walk.versions[*vi as usize].oid.clone()).collect::<BTreeSet<_>>().into_iter().collect();
            objects::stream_blobs(repo, &again, limit(), &mut |blob: &Obj| run.look(blob, walk, &by_oid))?;
        }
        run.still_in_vault(&repo.vault, walk);
        let mut has = HashMap::new();
        for (i, c) in commits.iter_mut().enumerate() {
            for vi in walk.held_by(i, &run.matched, &mut has) {
                let v = &walk.versions[vi as usize];
                c.notes.push(NoteAt { path: v.path.clone(), blob: v.oid.clone(), mode: v.mode.to_string() });
            }
        }
    }
    let unclear = run.unclear.into_iter().map(|(p, b)| (String::from_utf8_lossy(&p).into_owned(), b.len())).collect();
    let looked = walk.as_ref().map_or(0, |w| w.versions.len());
    Ok(Scan { commits, unclear, fixed: run.fixed, remains: remains_of(run.remains), decisive: run.decisive, file_blobs, touched: run.touched, looked, quoting: run.quoting })
}
