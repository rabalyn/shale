//! The person's own text in a chat note (OWN-001 to OWN-019, OWN-026, ADR-0080, #1396): what a message of an archive note is for the rule, and what an update, a
//! deletion and a rewrite by the host do with it. The decisions are those of `crate::own::parts`; this file reads and writes the [`Doc`] of
//! [`transcript`](super::transcript) for them. Pure: text in, text out; the one thing that is not text, the copy of a note, is asked for by a flag.
//!
//! A part is a message, its id the block id `m-…`. What is hashed is the sender's name, the user id and the body (OWN-004): not the time (a time zone is no edit),
//! not the heading, not the block id. Reactions, the thread counter and `*(edited)*` are in the body and are hashed.

use super::render::{anchor_of_line, Msg, DELETED};
use super::transcript::{self, Doc};
use super::NoteIo;
use crate::own::blocks::{escape_markers, Rules};
use crate::own::canon::value;
use crate::own::line::Entry;
use crate::own::parts::{decide, on_delete, Current, Decision};
use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};

/// The text of a message that is hashed (OWN-004).
pub fn hashed(m: &Msg) -> String {
    format!("{}\n{}\n{}", m.name, m.user, m.body)
}

/// The parts of a chat note's text without its check line, as the rule hashes them: `(block id, text)` (OWN-013).
pub fn parts(text: &str) -> Vec<(String, String)> {
    transcript::parse(text).msgs.iter().map(|m| (m.anchor.clone(), hashed(m))).collect()
}

/// Whether a line starts a part of a chat note (a heading or a message).
pub fn is_part_start(l: &str) -> bool {
    transcript::is_structure(l) || anchor_of_line(l).is_some()
}

/// An earlier version of a note, without the blocks of the person's below the message `anchor` and without the message's value in the check line (OWN-016, the history
/// half): what the purge of the history makes of every version when the person answered Delete. **A version that is not understood is left as it is**: one with a foreign or a
/// damaged line (its blocks and values cannot be told for sure), one in which the blocks below the message are not the ones the reader of the note finds, and one that has no
/// such message. Nothing is written anew: the lines of the blocks go out of the text, so every other byte stays. The blocks of another message and the person's blocks outside the messages are never touched.
pub fn redact_history(text: &str, anchor: &str, blocks: &[String]) -> Option<String> {
    super::notes::behind_mark(text, |bare| redact_history_bare(bare, anchor, blocks))
}

fn redact_history_bare(text: &str, anchor: &str, blocks: &[String]) -> Option<String> {
    if !line_is_readable(text) {
        return None;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let cut = blocks_below(&lines, anchor, &transcript::parse(&crate::own::canon::unix(text)), front_is_first_version(text), blocks).unwrap_or_default();
    // a version that has no block of the list is not changed at all, its value of the message neither (the deletion of the message itself takes that out where it takes the
    // text out): a purge must find nothing left to do after it, and the newest version stays as the person wrote it
    if cut.is_empty() {
        return None;
    }
    // the lines of the blocks are cut out of the text itself, one blank line beside each with them, and every other byte stays as it is (line ends too)
    let now = lines.iter().enumerate().filter(|(i, _)| !cut.contains(i)).map(|(_, l)| *l).collect::<Vec<_>>().join("\n");
    let forgotten = crate::own::line::forget(&now, anchor, &is_part_start);
    (forgotten != text).then_some(forgotten)
}

/// Whether the check line of a version can be trusted: there is none (and no trace of one), or it reads. A line that was cut short is taken out as if it were none, so a version
/// with a trace of a line that is no line is not guessed at either.
pub(super) fn line_is_readable(text: &str) -> bool {
    let (taken, _) = crate::own::line::take_at(text, &is_part_start);
    match taken.state {
        crate::own::line::State::Entries(_) => true,
        crate::own::line::State::Missing => !text.contains("<!-- shale: check"),
        _ => false,
    }
}

/// Whether an earlier version holds the message `anchor` and cannot be cleaned of it for sure (a foreign, damaged or cut line): the purge counts and names such versions.
pub fn history_unclear(text: &str, anchor: &str, blocks: &[String]) -> bool {
    let text = crate::vault::without_mark(text);
    text.contains(&format!("^{anchor}")) && (!line_is_readable(text) || still_holds_blocks(&redact_history(text, anchor, blocks).unwrap_or_else(|| text.to_string()), anchor, blocks))
}

/// Whether the message `anchor` of `text` still has a block, or a marker-shaped line is left between its own line and the next message: what the purge does not understand is not
/// said to be clean (OWN-016).
fn still_holds_blocks(text: &str, anchor: &str, blocks: &[String]) -> bool {
    if transcript::parse(&crate::own::canon::unix(text)).msgs.iter().any(|m| m.anchor == anchor && m.blocks.iter().any(|b| blocks.contains(&value(b)))) {
        return true;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let plain: Vec<&str> = lines.iter().map(|l| l.trim_end_matches('\r')).collect();
    let Some(at) = plain.iter().position(|l| anchor_of_line(l) == Some(anchor)) else { return false };
    let next = (at + 1..plain.len()).find(|&i| is_part_start(plain[i]) && !crate::own::blocks::is_marker_shaped(plain[i])).unwrap_or(plain.len());
    let range = &plain[at + 1..next];
    // a marker without a partner, or a pair whose value is in the list: left over
    match crate::own::output::pairs(range) {
        Ok(spans) => spans.iter().any(|s| blocks.contains(&value(&range[s.0 + 1..s.1].join("\n")))),
        Err(_) => true,
    }
}

/// The check values of the blocks below the message `anchor` in a text (the person's versions, never read as text by anything else).
pub fn block_values(text: &str, anchor: &str) -> Vec<String> {
    transcript::parse(&crate::own::canon::unix(crate::vault::without_mark(text))).msgs.into_iter().find(|m| m.anchor == anchor).map(|m| m.blocks.iter().map(|b| value(b)).collect()).unwrap_or_default()
}

/// The check values of the blocks that the notes on disk hold below the message `anchor` now (OWN-016, CHAT-577): **every file that a block can be cut from has its blocks here**, so that
/// what the person wrote after the answer is never taken for an older draft. They are
/// - the note `rel`, and the copies `also` names (only a note path of the vault, SEC-032, and not through a link),
/// - **every note of the vault outside `.trash/` that holds the message** (the note moved or renamed, a second copy, its conflict copies); `.trash/` at the root of the vault is not walked.
///
/// A copy in `.trash/` that `rel` or `also` names is read and its values are held (`scrub_tree` can cut there), but **it is not the real note**: where the person's note is now is not known
/// (another device, behind a link, deleted), so a copy in `.trash/` alone does not make the answer `Some`.
///
/// A note is read as the vault reads it (`decode_note`: a single-byte encoding and a byte order mark are read as they are, so the values agree with those of the history). A note that cannot be
/// decoded and whose bytes hold the block id (also as UTF-16, with or without a mark) is an **error that names it**: its blocks cannot be told, so nothing is rewritten. One whose bytes do not hold the id holds
/// no block of this message and is passed over. A note or folder that cannot be read is an error, and so are more than 50,000 notes. Every run reads the bytes of every note of the vault once for
/// each deletion that takes blocks out. **`None` when no note outside the trash holds the message** (nothing is known of what the person holds); a note that holds it and no block is `Some` of an empty set.
pub fn held_values(root: &Path, rel: &Path, also: &[PathBuf], anchor: &str) -> Result<Option<std::collections::BTreeSet<String>>, String> {
    // (only a note path of the vault, SEC-032: the shape is checked as the queue and the marker check it, then no link is followed)
    let of = |p: &Path| crate::git::purge::note_path(&crate::git::names::key(p)).and_then(|rel| crate::git::purge::confined(root, &rel));
    let in_trash = |p: &Path| p.strip_prefix(root).is_ok_and(|r| r.starts_with(crate::vault::TRASH_DIR));
    let mut held = std::collections::BTreeSet::new();
    let note = of(rel);
    let mut any = false;
    // (a named copy is read wherever it is; only one outside the trash is the real note)
    for named in note.iter().cloned().chain(also.iter().filter_map(|c| of(c.as_path()))) {
        any |= values_in(&named, anchor, &mut held)? && !in_trash(&named);
    }
    let mut outside = vec![];
    md_files(root, &mut outside)?;
    for p in outside.iter().filter(|p| Some(*p) != note.as_ref()) {
        any |= values_in(p, anchor, &mut held)?;
    }
    Ok(any.then_some(held))
}

/// The values of the blocks below the message `anchor` in the note file `path`, added to `held`; true when the file holds the message. A file that is not there, or whose bytes do not hold the
/// block id, holds none; one that cannot be read, or cannot be decoded and may hold the id, is an error that names it.
fn values_in(path: &Path, anchor: &str, held: &mut std::collections::BTreeSet<String>) -> Result<bool, String> {
    let bytes = match crate::fsutil::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("{} cannot be read: {e}", path.display())),
    };
    if !crate::vault::bytes_may_hold(&bytes, anchor) {
        return Ok(false);
    }
    let (text, _form) = crate::vault::decode_note(bytes).map_err(|why| format!("{} cannot be read as text ({why}) and may hold the message; nothing was changed", path.display()))?;
    // the parsing runs under the catch of #1506 (DATA-034): a panic is an error that names the note, like a note that cannot be decoded; nothing is cut then
    let values = crate::vault::guarded(&text, || transcript::parse(&crate::own::canon::unix(&text)).msgs.iter().any(|m| m.anchor == anchor).then(|| block_values(&text, anchor)))
        .map_err(|_| format!("{} could not be read because of an error in Shale and may hold the message; nothing was changed", path.display()))?;
    let Some(values) = values else { return Ok(false) };
    held.extend(values);
    Ok(true)
}

/// The Markdown files of the vault below `root` (no link followed, not `.git` and `.shale`, not `.trash/` at the root). An error when a folder cannot be listed or there are too many.
fn md_files(root: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("the folder {} cannot be read: {e}", dir.display()))?;
        for e in entries {
            let e = e.map_err(|e| format!("the folder {} cannot be read: {e}", dir.display()))?;
            let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            let kind = e.file_type().map_err(|e| format!("{} cannot be read: {e}", path.display()))?;
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if name != ".git" && name != ".shale" && !(dir == root && name == crate::vault::TRASH_DIR) {
                    stack.push(path);
                }
            } else if name.to_lowercase().ends_with(".md") {
                if files.len() >= 50_000 {
                    return Err("too many notes to look for the moved note".into());
                }
                files.push(path);
            }
        }
    }
    Ok(())
}

/// The numbers of the lines to cut for the blocks below the message `anchor` of a note: the lines of each block (its two markers and what is between them) and one blank line
/// beside it. The blocks are those that follow the message's own last line (the one with its block id) with nothing but blank lines between; they are found by the spans of the
/// reader of blocks (in a note of the first version after the text of the message, up to the next header), and when they are not what the parser of the note says the message holds, nothing is cut (None).
fn blocks_below(lines: &[&str], anchor: &str, doc: &Doc, legacy: bool, blocks: &[String]) -> Option<std::collections::BTreeSet<usize>> {
    let plain: Vec<&str> = lines.iter().map(|l| l.trim_end_matches('\r')).collect();
    let spans = crate::own::blocks::spans(&plain, &is_part_start);
    let inside = |i: usize| spans.iter().any(|s| s.0 <= i && i <= s.1);
    let at = (0..plain.len()).find(|&i| !inside(i) && anchor_of_line(plain[i]) == Some(anchor))?;
    let mut mine: Vec<(usize, usize)> = vec![];
    let mut i = at + 1;
    while i < plain.len() {
        if let Some(s) = spans.iter().find(|s| s.0 == i) {
            mine.push(*s);
            i = s.1 + 1;
        } else if plain[i].trim().is_empty() || (legacy && !is_part_start(plain[i])) {
            // (a note of the first version has the text of the message below its header, so the blocks come after it)
            i += 1;
        } else {
            break;
        }
    }
    let inner = |s: &(usize, usize)| plain[s.0 + 1..s.1].join("\n");
    let held = &doc.msgs.iter().find(|m| m.anchor == anchor)?.blocks;
    if mine.is_empty() || mine.iter().map(inner).collect::<Vec<_>>() != *held {
        return None;
    }
    let blank = |i: usize| plain[i].trim().is_empty();
    let mut cut = std::collections::BTreeSet::new();
    // only a block whose check value is in the list goes; every other block stays
    for (o, c) in mine.iter().filter(|s| blocks.contains(&value(&inner(s)))) {
        cut.extend(*o..=*c);
        if *o > 0 && blank(*o - 1) && !cut.contains(&(*o - 1)) {
            cut.insert(*o - 1);
        } else if *c + 1 < plain.len() && blank(*c + 1) {
            cut.insert(*c + 1);
        }
    }
    Some(cut)
}

/// How the registry of the core splits a chat note into parts (OWN-013): the ids of its line are block ids.
pub fn parts_rule() -> crate::note_rules::Parts {
    crate::note_rules::Parts { fits: |entries| !entries.is_empty() && entries.iter().all(|e| e.id.starts_with("m-")), is_start: is_part_start, parts }
}

/// What the registry of the core asks of the blocks below a deleted message for the purge of the history (OWN-016).
pub fn blocks_rule() -> crate::note_rules::Blocks {
    crate::note_rules::Blocks { values: block_values, held: held_values, redact: redact_history, unclear: history_unclear }
}

/// The text a message has when it is deleted, as it is hashed.
fn tombstone(m: &Msg) -> String {
    hashed(&Msg { body: DELETED.into(), ..m.clone() })
}

/// The block id of a line cut off its end (`text ^m-…` is `text`, a line that is only the id is empty).
fn cut_id(line: &str) -> String {
    match anchor_of_line(line) {
        Some(id) => {
            let t = line.trim_end();
            t.strip_suffix(&format!(" ^{id}")).or_else(|| t.strip_suffix(&format!("^{id}"))).unwrap_or(t).to_string()
        }
        None => line.to_string(),
    }
}

fn with_rules<R>(f: impl FnOnce(&Rules) -> R) -> R {
    let structure = |l: &str| transcript::is_structure(l) || anchor_of_line(l).is_some();
    f(&Rules { is_structure: &structure, cut_id: &cut_id })
}

fn stored(doc: &Doc, anchor: &str) -> Option<Entry> {
    doc.line.iter().find(|e| e.id == anchor).cloned()
}

/// The entry of a message as it is now: the one there is replaced whole (value and source value), or it is added.
fn set_entry(doc: &mut Doc, entry: Entry) {
    match doc.line.iter_mut().find(|e| e.id == entry.id) {
        Some(e) => *e = entry,
        None => doc.line.push(entry),
    }
}

/// What an update did to a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Update {
    /// The message stays as it is (the source says nothing new, or it is the same).
    Same,
    /// The text stays and only the entry changed: the source gives what the note holds, so the source value the entry kept for a link the host corrected is dropped (OWN-009, #1408).
    Line,
    /// The message was replaced. `copy`: its state was unknown, so the note must be copied whole before it is written (OWN-017).
    Changed { copy: bool },
}

/// The message `i` of `doc` becomes `new`, the version the source gives, by the three ways of OWN-009: it stays when `new` is what Shale wrote last time, it is
/// replaced when the person did not touch it, and when they did the new version is written and theirs goes into a block below it (only what they added, when they
/// only added below, OWN-026).
pub fn update(doc: &mut Doc, i: usize, new: &Msg) -> Update {
    // a deletion has one way in, `follow::redact_block`: it asks the person about what they wrote, removes the saved file and the other copies of the text, and
    // queues the history. An update never deletes, never copies the note because of a deleted message and never stores a value for it (OWN-016).
    if new.body == DELETED {
        return Update::Same;
    }
    let (old, s) = (doc.msgs[i].clone(), stored(doc, &doc.msgs[i].anchor));
    let text = hashed(&old);
    let cur = Current { body: &text, shown: Some(&old.body), heading: None, odd_heading: false };
    let d = with_rules(|r| decide(s.as_ref(), &cur, &hashed(new), &old.blocks, r));
    match d {
        Decision::Keep => Update::Same,
        Decision::Adopt { value } => {
            // (an Adopt of a message with no value stays unwritten until a change writes the note, as before; one that had a value only drops its source value: the line is written)
            set_entry(doc, Entry::new(old.anchor.clone(), value));
            if s.is_some() {
                Update::Line
            } else {
                Update::Same
            }
        }
        Decision::Replace { value, block } => {
            replace(doc, i, new, block);
            set_entry(doc, Entry::new(old.anchor.clone(), value));
            Update::Changed { copy: false }
        }
        Decision::ReplaceAfterCopy { value } => {
            replace(doc, i, new, None);
            set_entry(doc, Entry::new(old.anchor.clone(), value));
            Update::Changed { copy: true }
        }
    }
}

fn replace(doc: &mut Doc, i: usize, new: &Msg, block: Option<String>) {
    let mut blocks = doc.msgs[i].blocks.clone();
    blocks.extend(block.map(|b| escape_markers(b.trim_matches('\n'))));
    doc.msgs[i] = Msg { blocks, ..new.clone() };
}

/// A message that the note does not have is added, with the value of what Shale wrote (a deleted one has none).
pub fn add(doc: &mut Doc, new: &Msg) {
    if new.body != DELETED {
        set_entry(doc, Entry::new(new.anchor.clone(), value(&hashed(new))));
    }
    doc.msgs.push(Msg { blocks: vec![], ..new.clone() });
}

/// What [`merge`] made.
#[derive(Debug, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    pub added: usize,
    pub changed: usize,
    /// The note is to be copied whole before `text` is written: a message of unknown state is replaced (OWN-017, OWN-019).
    pub copy: bool,
}

/// `text` with these messages in it, each at its place in time: one that is in the note is updated by the three ways of OWN-009, a new one is put in. The text is the
/// text itself when nothing was added or changed, and for a note of a newer Shale (OWN-003). `by_day`: the note has a heading per day.
pub fn merge(text: &str, msgs: &[Msg], by_day: bool) -> Merged {
    let mut doc = transcript::parse(text);
    let same = || Merged { text: text.to_string(), added: 0, changed: 0, copy: false };
    if doc.foreign.is_some() {
        return same();
    }
    let (mut added, mut changed) = (0, 0);
    let mut line_only = false;
    let mut updates = vec![];
    for m in msgs {
        match doc.msgs.iter().position(|o| o.anchor == m.anchor) {
            Some(i) => {
                let u = update(&mut doc, i, m);
                // (a message that only lost its source value is not touched: its time stays as the note has it)
                if u != Update::Line {
                    doc.msgs[i].sec = m.sec;
                }
                match u {
                    Update::Same => {}
                    Update::Line => line_only = true,
                    Update::Changed { .. } => {
                        updates.push(u);
                        changed += 1;
                    }
                }
            }
            None => {
                add(&mut doc, m);
                added += 1;
            }
        }
    }
    if added + changed == 0 {
        // (nothing but entries changed: the note is written as it is, with its new line)
        return if line_only { Merged { text: with_line(text, &doc), ..same() } } else { same() };
    }
    let copy = copy_of(&updates);
    if copy {
        after_copy(&mut doc);
    }
    transcript::sort(&mut doc.msgs);
    Merged { text: transcript::render(&doc, by_day), added, changed, copy }
}

/// `text` with the line of `doc` in place of its own and nothing else changed: the write of an update that only changed entries (`Update::Line`).
pub fn with_line(text: &str, doc: &Doc) -> String {
    use crate::own::canon::{unix, uses_crlf, with_ends};
    let taken = crate::own::line::take(&unix(text), &|l| anchor_of_line(l).is_some());
    let entries: Vec<Entry> = doc.msgs.iter().filter_map(|m| doc.line.iter().find(|e| e.id == m.anchor).cloned()).collect();
    let body = if entries.is_empty() { taken.text } else { crate::own::line::attach(&taken.text, &entries) };
    with_ends(&body, uses_crlf(text))
}

/// The note was copied whole in this write: a message of unknown state that was not named has its text in the copy, so it takes the value of its text (OWN-017).
pub fn after_copy(doc: &mut Doc) {
    let unknown: Vec<Entry> = doc.msgs.iter().filter(|m| m.body != DELETED && stored(doc, &m.anchor).is_none()).map(|m| Entry::new(m.anchor.clone(), value(&hashed(m)))).collect();
    unknown.into_iter().for_each(|e| set_entry(doc, e));
}

/// Whether any of these updates needs the copy.
pub fn copy_of(updates: &[Update]) -> bool {
    updates.iter().any(|u| matches!(u, Update::Changed { copy: true }))
}

/// A rewrite by the host that is no edit (the quote of a reply forgets a deleted message's text, OWN-013): the body becomes `body`, and a message that matched its value
/// keeps matching; one that did not stays an edit. **The source value of the entry is dropped either way**: it is the hash of a text that has the words of the deleted message,
/// and no value of those words stays in the note (OWN-016).
pub fn rewrite(doc: &mut Doc, i: usize, body: String) {
    let (old, s) = (doc.msgs[i].clone(), stored(doc, &doc.msgs[i].anchor));
    let matched = s.as_ref().map(|e| e.value.as_str()) == Some(value(&hashed(&old)).as_str());
    doc.msgs[i].body = body;
    if let Some(mut e) = s {
        e.source = None;
        if matched {
            e.value = value(&hashed(&doc.msgs[i]));
        }
        set_entry(doc, e);
    }
}

/// The message `i` is deleted (OWN-016): its body is the tombstone and its entry leaves the line. With `keep`, what the person wrote is first made a block (what they
/// added below the message, or, when they edited it or its state is unknown, the whole message, which may hold the text of the deleted one) and the person is to be asked;
/// without it (the history of the note, a copy of it) nothing is added. True when the person is to be asked about a block of this message.
pub fn delete(doc: &mut Doc, i: usize, keep: bool) -> bool {
    let (old, s) = (doc.msgs[i].clone(), stored(doc, &doc.msgs[i].anchor));
    let mut ask = !old.blocks.is_empty();
    // (a note of a newer Shale is a note of unknown state: its values cannot be read, so the whole message is the person's version, and they are asked, OWN-027)
    if keep && old.body != DELETED {
        let text = hashed(&old);
        let cur = Current { body: &text, shown: Some(&old.body), heading: None, odd_heading: false };
        let d = with_rules(|r| on_delete(s.as_ref().map(|e| e.value.as_str()), &cur, &tombstone(&old), &old.blocks, r));
        if let Some(b) = d.block {
            doc.msgs[i].blocks.push(escape_markers(b.trim_matches('\n')));
        }
        ask = d.ask;
    }
    doc.msgs[i].body = DELETED.into();
    doc.line.retain(|e| e.id != old.anchor);
    ask
}

/// `text` without the blocks `shown` of the message `anchor`, exactly those (a block that is not among them, or that changed, stays): the answer Delete of OWN-016. None
/// when nothing changes.
pub fn drop_blocks(text: &str, anchor: &str, shown: &[String]) -> Option<String> {
    let mut doc = transcript::parse(text);
    let i = doc.msgs.iter().position(|m| m.anchor == anchor)?;
    let before = doc.msgs[i].blocks.len();
    doc.msgs[i].blocks.retain(|b| !shown.contains(b));
    if doc.msgs[i].blocks.len() == before {
        return None;
    }
    if front_is_first_version(text) {
        return redact_legacy_blocks(text, &doc, anchor);
    }
    Some(transcript::render(&doc, !by_day_is_daily(text)))
}

fn by_day_is_daily(text: &str) -> bool {
    super::notes::is_daily(text)
}

fn front_is_first_version(text: &str) -> bool {
    super::notes::front_value(text, "month").is_some()
}

fn redact_legacy_blocks(text: &str, doc: &Doc, anchor: &str) -> Option<String> {
    Some(splice_legacy(&base_of(text), doc, &[anchor.to_string()]))
}

/// A message as the first version wrote it, for a note of that version (monthly): a header of its name, its time with the day and its user id, then the text,
/// then the blocks of the person's below it.
pub fn legacy_block(m: &Msg) -> String {
    let head = format!("**{}** · {} · {} ^{}", m.name, m.stamp, m.user, m.anchor);
    let mut out = if m.body.is_empty() { head } else { format!("{head}\n\n{}", m.body) };
    m.blocks.iter().for_each(|b| out.push_str(&format!("\n\n{}", crate::own::blocks::wrap(b))));
    out
}

/// Where the message `anchor` is in a note of the first version: the start of its header line and the end of what is its own (up to the next header, outside the blocks of
/// the person's). A line is a header when it starts a message (`transcript::starts_message`) and carries a block id; a line that only ends in one, in a block or not, is
/// text. Blocks are found the way the parser finds them, so what a reader sees as a block is never cut (OWN-006).
fn span_of(text: &str, anchor: &str) -> Option<(usize, usize)> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let plain: Vec<&str> = lines.iter().map(|l| l.trim_end_matches(['\n', '\r'])).collect();
    let spans = crate::own::blocks::spans(&plain, &|l| anchor_of_line(l).is_some());
    let inside = |i: usize| spans.iter().any(|s| s.0 <= i && i <= s.1);
    let header = |i: usize| !inside(i) && anchor_of_line(plain[i]).is_some() && transcript::starts_message(plain[i]);
    let first = (0..lines.len()).find(|&i| header(i) && anchor_of_line(plain[i]) == Some(anchor))?;
    let last = (first + 1..lines.len()).find(|&i| header(i)).unwrap_or(lines.len());
    let offset = |i: usize| lines[..i].iter().map(|l| l.len()).sum::<usize>();
    Some((offset(first), offset(last)))
}

/// A note of the first version without its check line: a line of a newer Shale is taken out too, which [`splice_legacy`] writes last again.
fn base_of(text: &str) -> String {
    let (taken, judged) = crate::own::line::take_at(text, &|l| anchor_of_line(l).is_some());
    match judged {
        Some(at) => taken.text.split('\n').enumerate().filter(|(i, _)| *i != at).map(|(_, l)| l).collect::<Vec<_>>().join("\n"),
        None => taken.text,
    }
}

/// `base` (a note of the first version without its check line) with the messages `anchors` written again from `doc`, each where it is and nothing else of the note
/// (the person's text, the other messages and their blocks stay as they are); the check line of `doc` last, or the line of a newer Shale, whole.
fn splice_legacy(base: &str, doc: &Doc, anchors: &[String]) -> String {
    let mut text = base.to_string();
    for a in anchors {
        let Some(m) = doc.msgs.iter().find(|m| &m.anchor == a) else { continue };
        let Some((s, e)) = span_of(&text, a) else { continue };
        let end = s + text[s..e].trim_end().len();
        text = format!("{}{}{}", &text[..s], legacy_block(m), &text[end..]);
    }
    if let Some(line) = &doc.foreign {
        return format!("{}\n\n{line}\n", text.trim_end_matches('\n'));
    }
    let entries: Vec<Entry> = doc.msgs.iter().filter_map(|m| doc.line.iter().find(|e| e.id == m.anchor).cloned()).collect();
    if entries.is_empty() {
        text
    } else {
        crate::own::line::attach(&text, &entries)
    }
}

/// [`update`] for a note of the first version (monthly): it is written where the message is and nothing else of it changes, but it has the check line too from the first
/// change on, with an entry for every message (OWN-017), so that the copy is made once and what the person writes after it is told by the three ways. None when nothing
/// changes; the flag is the copy.
pub fn replace_legacy(text: &str, new: &Msg) -> Option<(String, bool)> {
    let mut doc = transcript::parse(text);
    if doc.foreign.is_some() {
        return None;
    }
    let i = doc.msgs.iter().position(|m| m.anchor == new.anchor)?;
    let (copy, anchors) = match update(&mut doc, i, new) {
        Update::Same => return None,
        // (only the line is written: the message itself is not written again)
        Update::Line => (false, vec![]),
        Update::Changed { copy } => (copy, vec![new.anchor.clone()]),
    };
    if copy {
        after_copy(&mut doc);
    }
    Some((splice_legacy(&base_of(text), &doc, &anchors), copy))
}

/// A deletion in a note of the first version: the same steps as [`delete`] on a note of today, written where the messages are. `forget` takes the preview of the deleted
/// message out of the quote of a reply (the body of the reply, or None when it quotes nothing of it). None when nothing changes.
pub fn redact_legacy(text: &str, id: &str, keep: bool, forget: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let mut doc = transcript::parse(text);
    let mut changed: Vec<String> = vec![];
    if let Some(i) = doc.msgs.iter().position(|m| m.anchor == id) {
        delete(&mut doc, i, keep);
        changed.push(id.to_string());
    }
    for j in 0..doc.msgs.len() {
        if doc.msgs[j].anchor != id {
            if let Some(body) = forget(&doc.msgs[j].body) {
                rewrite(&mut doc, j, body);
                changed.push(doc.msgs[j].anchor.clone());
            }
        }
    }
    if changed.is_empty() {
        return None;
    }
    // (a note of the first version that had no line keeps none until a change needs one: the entries of what is not known are not made up)
    Some(splice_legacy(&base_of(text), &doc, &changed))
}

/// The anchors of the deleted messages of a note that have a block of the person's below them: the questions of OWN-016 that the note itself holds.
pub fn questions(text: &str) -> Vec<String> {
    transcript::parse(text).msgs.into_iter().filter(|m| m.body == DELETED && !m.blocks.is_empty()).map(|m| m.anchor).collect()
}

/// What [`edit`] did to the note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edited {
    Changed,
    Same,
    /// The note's check line is of a newer Shale: nothing was written (OWN-003, OWN-027).
    Foreign,
}

impl Edited {
    pub fn changed(self) -> bool {
        self == Edited::Changed
    }
}

/// Change a note through `io`, copying it whole first when `f` says so (OWN-017, OWN-018): `f` gets the text of the note as it is read now, under the one write of
/// `io.edit` (a note the window holds open is changed in its buffer), and returns the new text and whether the note is to be copied. The copy is written first, as
/// `Name (conflict …).md`, and the same one is not made twice; the note is then replaced in one write. A note of a newer Shale is not changed at all: `f` is not asked.
pub fn edit(io: &mut dyn NoteIo, rel: &Path, f: &dyn Fn(&str) -> Option<(String, bool)>) -> io::Result<Edited> {
    let root = io.vault().root.clone();
    let failed: Cell<Option<io::Error>> = Cell::new(None);
    let foreign = Cell::new(false);
    let changed = io.edit(rel, &|tree, text| {
        // the edit runs again when another program saved the note meanwhile (#1430): what an earlier run left is not this run's answer
        foreign.set(false);
        failed.set(None);
        if transcript::parse(text).foreign.is_some() {
            foreign.set(true);
            return None;
        }
        let (new, copy) = f(text)?;
        if copy {
            if let Err(e) = crate::addons::layout_note::write::keep_copy(tree, &root, &root.join(rel), text) {
                failed.set(Some(io::Error::other(e)));
                return None;
            }
        }
        Some(new)
    })?;
    if let Some(e) = failed.take() {
        return Err(e);
    }
    Ok(if foreign.get() {
        Edited::Foreign
    } else if changed {
        Edited::Changed
    } else {
        Edited::Same
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::own::blocks::{CLOSE, OPEN};
    use crate::own::line::State;

    fn msg(id: u64, stamp: &str, user: &str, body: &str) -> Msg {
        Msg { anchor: format!("m-{id:016x}"), stamp: stamp.into(), sec: 0, name: user.into(), user: format!("@{user}:x"), body: body.into(), blocks: vec![] }
    }

    /// A note of one day as the archive writes it: its messages, and the line with what was written.
    fn note(msgs: &[Msg]) -> String {
        let line = msgs.iter().filter(|m| m.body != DELETED).map(|m| Entry::new(m.anchor.clone(), value(&hashed(m)))).collect();
        transcript::render(&Doc { pre: "---\ndate: 2026-11-27\n---\n\n# Room".into(), msgs: msgs.to_vec(), own: vec![], nav: None, line, foreign: None }, false)
    }

    fn merge_day(text: &str, msgs: &[Msg]) -> Merged {
        merge(text, msgs, false)
    }

    fn three() -> Vec<Msg> {
        vec![msg(1, "2026-11-27 09:00", "ada", "hello"), msg(2, "2026-11-27 09:10", "ben", "world"), msg(3, "2026-11-27 09:20", "ada", "bye")]
    }

    // spec: OWN-002, OWN-003
    #[test]
    fn own_003_a_chat_note_ends_with_its_line_and_the_same_messages_again_write_nothing() {
        let t = note(&three());
        assert!(t.trim_end().lines().last().unwrap().starts_with("<!-- shale: check 1 sha256-64 m-0000000000000001="), "{t}");
        let State::Entries(e) = crate::own::line::take(&t, &|l| anchor_of_line(l).is_some()).state else { panic!("a line") };
        assert_eq!(e.len(), 3);
        let again = merge_day(&t, &three());
        assert_eq!((again.text.as_str(), again.added, again.changed, again.copy), (t.as_str(), 0, 0, false));
        // text typed below the line is no doubt about the state and stays below the last message (OWN-003)
        let typed = format!("{t}my own note\n");
        let m = merge_day(&typed, &[msg(3, "2026-11-27 09:20", "ada", "bye, edited at the source")]);
        assert!(!m.copy && m.changed == 1, "{m:?}");
        assert!(m.text.contains("my own note"), "{}", m.text);
        assert_eq!(parse_count(&m.text, "m-0000000000000003"), 1);
    }

    fn notes_anchors(text: &str) -> Vec<String> {
        super::super::notes::anchors(text)
    }

    fn parse_count(text: &str, anchor: &str) -> usize {
        transcript::parse(text).msgs.iter().filter(|m| m.anchor == anchor).count()
    }

    // spec: OWN-009, OWN-011
    #[test]
    fn own_009_an_edited_message_gets_the_new_version_and_the_persons_below_it_and_a_second_run_adds_no_block() {
        let t = note(&three());
        let edited = t.replace("world ^m-0000000000000002", "world, and my words ^m-0000000000000002");
        let new = msg(2, "2026-11-27 09:10", "ben", "world, corrected");
        // nothing new at the source: the person's words stay and nothing is written
        assert_eq!(merge_day(&edited, &three()).text, edited);
        let mut src = three();
        src[1] = new.clone();
        let m = merge_day(&edited, &src);
        assert!(!m.copy && m.changed == 1, "{m:?}");
        let at = |n: &str| m.text.find(n).unwrap_or_else(|| panic!("{n}: {}", m.text));
        assert!(at("world, corrected") < at(OPEN) && at(OPEN) < at("my words") && at("my words") < at(CLOSE) && at(CLOSE) < at("bye"), "{}", m.text);
        // the block id of the message is once in the note, and the block is not a message
        assert_eq!(m.text.matches("^m-0000000000000002").count(), 1, "{}", m.text);
        let doc = transcript::parse(&m.text);
        assert_eq!((doc.msgs.len(), doc.msgs[1].blocks.len()), (3, 1));
        let again = merge_day(&m.text, &src);
        assert_eq!((again.text.as_str(), again.changed), (m.text.as_str(), 0), "no second block");
        // the block stays with its message when a late message is put before it (OWN-011)
        let early = msg(9, "2026-11-27 08:00", "cy", "early");
        let later = merge_day(&m.text, &[early]);
        let doc = transcript::parse(&later.text);
        assert_eq!((doc.msgs[0].anchor.as_str(), doc.msgs[2].blocks.len()), ("m-0000000000000009", 1), "{}", later.text);
    }

    // spec: OWN-026
    #[test]
    fn own_026_text_added_below_a_message_is_kept_alone_and_the_old_text_is_not_dragged_along() {
        let t = note(&three());
        let added = t.replace("world ^m-0000000000000002", "world\n\nmy comment ^m-0000000000000002");
        let mut src = three();
        src[1] = msg(2, "2026-11-27 09:10", "ben", "world, newer");
        let m = merge_day(&added, &src);
        let doc = transcript::parse(&m.text);
        assert_eq!(doc.msgs[1].blocks, vec!["my comment".to_string()], "{}", m.text);
        assert!(!m.text.contains("world\n"), "{}", m.text);
    }

    // spec: OWN-017
    #[test]
    fn own_017_a_note_without_a_line_is_copied_whole_only_when_a_message_would_be_replaced() {
        let t = note(&three());
        let before = crate::own::line::take(&t, &|l| anchor_of_line(l).is_some()).text;
        assert!(matches!(crate::own::line::take(&before, &|l| anchor_of_line(l).is_some()).state, State::Missing));
        // a new message is put in, the others are as they were: no copy
        let m = merge_day(&before, &[msg(4, "2026-11-27 09:30", "ben", "new")]);
        assert!(!m.copy && m.added == 1, "{m:?}");
        // a message that the source changed is replaced after a copy, with no block, and the others take their values from the copy
        let c = merge_day(&before, &[msg(2, "2026-11-27 09:10", "ben", "changed")]);
        assert!(c.copy && c.changed == 1 && !c.text.contains(OPEN), "{c:?}");
        let State::Entries(e) = crate::own::line::take(&c.text, &|l| anchor_of_line(l).is_some()).state else { panic!("a line") };
        assert_eq!(e.len(), 3);
        // without the copy the unnamed messages stay unknown: only the one that was put in has a value
        let State::Entries(e) = crate::own::line::take(&m.text, &|l| anchor_of_line(l).is_some()).state else { panic!("a line") };
        assert_eq!(e.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["m-0000000000000004"]);
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_deletion_keeps_what_the_person_wrote_in_a_block_and_the_value_leaves() {
        let t = note(&three());
        let added = t.replace("world ^m-0000000000000002", "world\n\nmy comment ^m-0000000000000002");
        let mut doc = transcript::parse(&added);
        assert!(delete(&mut doc, 1, true));
        let text = transcript::render(&doc, false);
        let doc = transcript::parse(&text);
        assert_eq!((doc.msgs[1].body.as_str(), doc.msgs[1].blocks.clone()), (DELETED, vec!["my comment".to_string()]));
        assert!(!text.contains("world") && !text.contains("m-0000000000000002="), "{text}");
        assert_eq!(questions(&text), ["m-0000000000000002"]);
        // an edited message keeps the whole message in the block (it may hold the deleted text), and the question says so
        let edited = t.replace("world ^m-0000000000000002", "wor, mine, ld ^m-0000000000000002");
        let mut doc = transcript::parse(&edited);
        assert!(delete(&mut doc, 1, true));
        assert!(doc.msgs[1].blocks[0].contains("wor, mine, ld"));
        // the history of a note has no person's block made
        let mut doc = transcript::parse(&edited);
        delete(&mut doc, 1, false);
        assert!(doc.msgs[1].blocks.is_empty());
        // a message nobody touched: nothing is kept and nobody is asked
        let mut doc = transcript::parse(&t);
        assert!(!delete(&mut doc, 1, true) && doc.msgs[1].blocks.is_empty());
    }

    // spec: OWN-016, DATA-026
    #[test]
    fn data_026_an_earlier_version_with_a_byte_order_mark_loses_the_blocks_and_keeps_the_mark() {
        let mut msgs = three();
        msgs[1].blocks = vec!["secret below two".into()];
        let t = note(&msgs);
        let marked = format!("\u{feff}{t}");
        let list = vec![value("secret below two")];
        // traced: a version with a front matter keeps working behind the mark without `behind_mark` (the first line is no part header, `parse` ignores it), so the asserts on `t`
        // below are no proof of any line. A version that is cut so that the HEADER of the first message is byte 0 is one: behind the mark the heading is no group heading, the first
        // message is not parsed, `blocks_below` finds no `held` blocks and `redact_history` says None, and `block_values` finds none. Without `behind_mark` in `redact_history`
        // the `cut` asserts fail; without `without_mark` in `block_values` the `block_values` assert fails. `history_unclear`'s own `without_mark` is a guard that no test can show:
        // its `redact_history` strips by itself and its `line_is_readable`, `contains` and `still_holds_blocks` give the same answer with or without the mark.
        let mut first = three();
        first[0].blocks = vec!["secret below one".into()];
        let full = note(&first);
        let cut = &full[full.find("#### ").expect("a heading")..];
        let (list_one, marked_cut) = (vec![value("secret below one")], format!("\u{feff}{cut}"));
        let plain_cut = redact_history(cut, &first[0].anchor, &list_one).expect("a version that starts at its first message loses the block");
        assert!(!plain_cut.contains("secret below one"));
        assert_eq!(redact_history(&marked_cut, &first[0].anchor, &list_one), Some(format!("\u{feff}{plain_cut}")));
        assert_eq!(block_values(&marked_cut, &first[0].anchor), vec![value("secret below one")]);
        let plain = redact_history(&t, &msgs[1].anchor, &list).unwrap();
        assert_eq!(redact_history(&marked, &msgs[1].anchor, &list), Some(format!("\u{feff}{plain}")));
        assert_eq!(crate::note_rules::redact_blocks(&marked, &msgs[1].anchor, &list), Some(format!("\u{feff}{plain}")));
        assert_eq!(block_values(&marked, &msgs[1].anchor), block_values(&t, &msgs[1].anchor));
        assert_eq!(history_unclear(&marked, &msgs[1].anchor, &list), history_unclear(&t, &msgs[1].anchor, &list));
        assert_eq!(redact_history(&format!("\u{feff}{plain}"), &msgs[1].anchor, &list), None);
    }

    // spec: OWN-016
    #[test]
    fn own_016_an_earlier_version_loses_the_blocks_and_the_value_of_the_message_and_nothing_else() {
        let mut msgs = three();
        msgs[1].blocks = vec!["secret below two".into()];
        msgs[2].blocks = vec!["neighbour below three".into()];
        let t = note(&msgs);
        assert!(t.contains("secret below two") && t.contains(&format!("{}=", msgs[1].anchor)), "{t}");
        let list = vec![value("secret below two")];
        let h = redact_history(&t, &msgs[1].anchor, &list).unwrap();
        assert!(!h.contains("secret below two") && !h.contains(&format!("{}=", msgs[1].anchor)), "{h}");
        assert!(h.contains("neighbour below three") && h.contains(&format!("{}=", msgs[2].anchor)) && h.contains(&format!("{}=", msgs[0].anchor)), "{h}");
        // the rest is byte for byte what it was: the same note made without the blocks and the value
        let mut plain = msgs.clone();
        plain[1].blocks.clear();
        let expect = crate::own::line::forget(&note(&plain), &msgs[1].anchor, &is_part_start);
        assert_eq!(h, expect);
        // a second time, a message without blocks or value, another message: nothing
        assert_eq!(redact_history(&h, &msgs[1].anchor, &list), None);
        assert_eq!(redact_history(&t, "m-00000000000000ff", &list), None);
        // a block of the person's outside the messages stays
        let outside = t.replacen("# Room", &format!("# Room\n\n{OPEN}\nmine, above everything\n{CLOSE}"), 1);
        assert!(redact_history(&outside, &msgs[1].anchor, &list).unwrap().contains("mine, above everything"));
        // a foreign line and a damaged one: the version is not guessed at
        assert_eq!(redact_history(&t.replace("check 1", "check 2"), &msgs[1].anchor, &list), None);
        let damaged = format!("{}<!-- shale: check 1 sha256-64 {}=zz", crate::own::line::take(&t, &is_part_start).text, msgs[1].anchor);
        assert_eq!(redact_history(&damaged, &msgs[1].anchor, &list), None);
    }

    /// A rendered note with the block "SECRET below" under message 2 and a block under message 3, and the block id of message 2 (for the reviewers' tests).
    pub fn sample_for_review() -> (String, String) {
        let mut msgs = three();
        msgs[1].blocks = vec!["SECRET below".into()];
        msgs[2].blocks = vec!["neighbour below".into()];
        (note(&msgs), msgs[1].anchor.clone())
    }

    /// What `redact_history` must have done: the lines of the block and one blank beside it are gone, the value is gone from the check line, every other line is as it was.
    fn check_cut(name: &str, t: &str, anchor: &str) {
        let h = redact_history(t, anchor, &[value("SECRET below")]).unwrap_or_else(|| panic!("{name}: nothing was cut"));
        assert!(!h.contains("SECRET"), "{name}: the secret stays\n{h:?}");
        assert!(h.contains("neighbour below"), "{name}: the neighbour's block is gone");
        let (before, after): (Vec<&str>, Vec<&str>) = (t.split('\n').collect(), h.split('\n').collect());
        let check = |l: &&str| l.starts_with("<!-- shale: check");
        let mut rest = after.iter().filter(|l| !check(l)).copied().collect::<Vec<_>>();
        let mut gone: Vec<&str> = vec![];
        for l in before.iter().filter(|l| !check(l)) {
            match rest.iter().position(|r| r == l) {
                Some(i) => {
                    rest.remove(i);
                }
                None => gone.push(l),
            }
        }
        assert!(rest.is_empty(), "{name}: a line was added or changed: {rest:?}");
        let blanks = gone.iter().filter(|l| l.trim().is_empty()).count();
        let others: Vec<&str> = gone.iter().filter(|l| !l.trim().is_empty()).map(|l| l.trim_end_matches('\r')).collect();
        assert!(
            blanks <= 1 && {
                let mut o = others.clone();
                o.sort();
                let mut w = [OPEN, "SECRET below", CLOSE];
                w.sort();
                o == w
            },
            "{name}: exactly the block and one blank line: {gone:?}"
        );
        let line_of = |v: &[&str]| v.iter().find(|l| check(l)).map(|l| l.to_string());
        let (b, a) = (line_of(&before).unwrap(), line_of(&after).unwrap());
        assert_eq!(a.trim_end_matches('\r'), b.trim_end_matches('\r').split(' ').filter(|t| !t.starts_with(&format!("{anchor}="))).collect::<Vec<_>>().join(" "), "{name}: only the value leaves the line");
        assert_eq!(a.ends_with('\r'), b.ends_with('\r'), "{name}: the line end of the line");
    }

    // spec: OWN-016
    #[test]
    fn own_016_every_shape_of_a_version_loses_exactly_the_block_and_the_value() {
        let (t, a) = sample_for_review();
        check_cut("plain", &t, &a);
        check_cut("crlf", &t.replace('\n', "\r\n"), &a);
        check_cut("an extra blank line", &t.replacen("\n\n", "\n\n\n", 1), &a);
        check_cut("no newline at the end", t.trim_end(), &a);
        check_cut("text below the note", &format!("{t}\nmy remark\n"), &a);
        check_cut("two blank lines before the block", &t.replace(&format!("\n\n{OPEN}\nSECRET"), &format!("\n\n\n{OPEN}\nSECRET")), &a);
        check_cut("trailing space", &t.replacen("# ", "#  ", 1), &a);
        check_cut("own property", &t.replacen("---\n", "---\nproject: X\n", 1), &a);
        check_cut("mixed line ends", &t.replacen("\n", "\r\n", 3), &a);
    }

    // spec: OWN-016, OWN-024
    #[test]
    fn own_016_random_shapes_lose_exactly_the_block_and_the_value() {
        let seeds: u64 = std::env::var("OWN_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
        for seed in 1..=seeds {
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut rnd = move |n: u64| {
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1)
            };
            let (mut t, a) = sample_for_review();
            if rnd(2) == 0 {
                t = t.replacen("\n\n", &"\n".repeat(2 + rnd(3) as usize), 1 + rnd(3) as usize);
            }
            if rnd(2) == 0 {
                t = t.replace(&format!("\n\n{OPEN}\nSECRET"), &format!("{}{OPEN}\nSECRET", "\n".repeat(1 + rnd(4) as usize)));
            }
            if rnd(2) == 0 {
                t = format!("{t}\nmy remark {seed}\n");
            }
            if rnd(2) == 0 {
                t = t.trim_end().to_string();
            }
            if rnd(2) == 0 {
                t = t.replace('\n', "\r\n");
            }
            if t.contains(&format!("{OPEN}\r\nSECRET")) || t.contains(&format!("{OPEN}\nSECRET")) {
                // the block may now sit right below the message's line: still its block
                check_cut(&format!("seed {seed}"), &t, &a);
            }
        }
    }

    // spec: OWN-016
    #[test]
    fn own_016_only_a_block_whose_value_is_in_the_list_goes_and_every_other_block_of_the_message_stays() {
        let mut msgs = three();
        msgs[1].blocks = vec!["SECRET below".into(), "written after the answer".into()];
        let t = note(&msgs);
        let list = vec![value("SECRET below")];
        let h = redact_history(&t, &msgs[1].anchor, &list).unwrap();
        assert!(!h.contains("SECRET") && h.contains("written after the answer"), "{h}");
        assert!(!history_unclear(&t, &msgs[1].anchor, &list), "a block that is not in the list is no leftover");
        // the list is all that counts: with both values both go, with none nothing but the value of the message
        let both = vec![value("SECRET below"), value("written after the answer")];
        assert!(!redact_history(&t, &msgs[1].anchor, &both).unwrap().contains("written after"));
        assert_eq!(redact_history(&t, &msgs[1].anchor, &[]), None, "no block of the list: not a byte changes, the value of the message stays");
        // the values of the drafts of a version
        assert_eq!(block_values(&t, &msgs[1].anchor), both);
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_version_in_which_a_block_stays_after_the_redaction_is_counted_as_one_that_could_not_be_cleaned() {
        let (t, a) = sample_for_review();
        assert!(!history_unclear(&t, &a, &[value("SECRET below")]), "an ordinary version is cleaned");
        // text between the message and its block: the cut does not understand it, the block stays, and the version is said to be unclear
        let odd = t.replacen(&format!("\n\n{OPEN}\nSECRET"), &format!("\n\nextra line of the person\n\n{OPEN}\nSECRET"), 1);
        let cleaned = redact_history(&odd, &a, &[value("SECRET below")]);
        assert!(cleaned.as_deref().is_none_or(|c| c.contains("SECRET")) == history_unclear(&odd, &a, &[value("SECRET below")]), "unclear exactly when the secret stays");
        assert!(history_unclear(&odd, &a, &[value("SECRET below")]) || !redact_history(&odd, &a, &[value("SECRET below")]).unwrap_or_default().contains("SECRET"));
        // a version without the message is no concern
        assert!(!history_unclear(&t, "m-00000000000000ff", &[value("SECRET below")]));
    }

    // spec: OWN-006, OWN-008
    #[test]
    fn own_008_a_block_id_in_a_block_is_no_message_and_a_heading_without_an_id_is_text_of_the_message_above() {
        let t = note(&three());
        // a block of the person's that holds a line that is no id is read as a block, and a block id in what we make of the person's version is cut (OWN-009)
        let own = format!("{OPEN}\nsee the other one\n{CLOSE}");
        let with = t.replace("world ^m-0000000000000002", &format!("world ^m-0000000000000002\n\n{own}"));
        assert_eq!(notes_anchors(&with), ["m-0000000000000001", "m-0000000000000002", "m-0000000000000003"]);
        let doc = transcript::parse(&with);
        assert_eq!((doc.msgs.len(), doc.msgs[1].blocks.clone()), (3, vec!["see the other one".to_string()]));
        // a pasted heading with no id stays in the text of the message above, a second run changes nothing and the line survives
        let pasted = t.replace("world ^m-0000000000000002", "world ^m-0000000000000002\n\n#### 09:12 · Pasted\n\nmore");
        let m = merge_day(&pasted, &[msg(3, "2026-11-27 09:20", "ada", "bye, changed")]);
        assert!(m.text.contains("\\#### 09:12 · Pasted") && m.text.contains("more"), "{}", m.text);
        let again = merge_day(&m.text, &[msg(3, "2026-11-27 09:20", "ada", "bye, changed")]);
        assert_eq!(again.text, m.text);
    }

    // spec: OWN-016
    #[test]
    fn own_016_an_update_with_a_deleted_message_never_copies_never_deletes_and_stores_no_value() {
        let t = note(&three());
        let before = crate::own::line::take(&t, &|l| anchor_of_line(l).is_some()).text;
        let gone = msg(1, "2026-11-27 09:00", "ada", DELETED);
        // a note without a line: the sync of a room would copy the whole note, with the deleted text in it, and keep it in a block
        let m = merge_day(&before, std::slice::from_ref(&gone));
        assert_eq!((m.text.as_str(), m.copy, m.changed), (before.as_str(), false, 0));
        // a note with a line, the message edited: the deletion is not this function's, the note is as it was
        let edited = t.replace("hello", "hello, I added");
        let m = merge_day(&edited, std::slice::from_ref(&gone));
        assert_eq!((m.text.as_str(), m.copy), (edited.as_str(), false));
        // a deleted message that the note does not have is put in as it is, with no value
        let m = merge_day(&t, &[msg(7, "2026-11-27 09:40", "cy", DELETED)]);
        assert!(m.added == 1 && !m.text.contains("m-0000000000000007="), "{}", m.text);
    }

    // spec: OWN-027
    #[test]
    fn own_027_a_deletion_leaves_the_line_of_a_newer_shale_whole_and_last_whichever_message_it_is() {
        let words = ["hello", "world", "bye"];
        let n = note(&three()).replace("shale: check 1 ", "shale: check 2 ");
        let line = n.lines().find(|l| l.contains("shale: check")).unwrap().to_string();
        for i in 0..3 {
            let mut d = transcript::parse(&n);
            assert!(d.foreign.is_some() && d.msgs.len() == 3);
            // a line of the person's under the message
            d.msgs[i].body.push_str("\n\nMY LINE");
            assert!(delete(&mut d, i, true), "the person is asked");
            let t = transcript::render(&d, false);
            assert_eq!(t.trim_end().lines().last(), Some(line.as_str()), "{t}");
            assert!(t.matches("^m-").count() == 3, "{t}");
            // the whole message is the person's version, in a block; the part is the tombstone
            let back = transcript::parse(&t);
            assert_eq!(back.msgs[i].body, DELETED);
            assert!(back.msgs[i].blocks.len() == 1 && back.msgs[i].blocks[0].contains(words[i]) && back.msgs[i].blocks[0].contains("MY LINE"), "{t}");
            // and the note reads back the same
            assert_eq!(transcript::render(&back, false), t);
        }
        // a shaped line in a block of the person's, before and after the real one, is not taken for it (OWN-027)
        let shaped = "<!-- shale: check 2 sha256-64 m-0000000000000009=00000000000000ff -->";
        let block = format!("{OPEN}\n{shaped}\n{CLOSE}");
        let tricky = n.replacen("world ^m-0000000000000002", &format!("world ^m-0000000000000002\n\n{block}"), 1);
        let d = transcript::parse(&tricky);
        assert_eq!(d.foreign.as_deref(), Some(line.as_str()));
        assert_eq!(d.msgs[1].blocks, vec![shaped.to_string()]);
        let after = format!("{tricky}\n{block}\n");
        let d = transcript::parse(&after);
        assert_eq!(d.foreign.as_deref(), Some(line.as_str()), "the real line is the last shaped one outside the blocks");
        assert!(transcript::render(&d, false).contains(shaped));
        // the only message
        let one = note(&three()[..1]).replace("shale: check 1 ", "shale: check 2 ");
        let mut d = transcript::parse(&one);
        delete(&mut d, 0, true);
        let t = transcript::render(&d, false);
        assert!(t.trim_end().lines().last().is_some_and(|l| l.starts_with("<!-- shale: check 2 ")), "{t}");
        assert!(t.contains("^m-0000000000000001") && transcript::parse(&t).msgs[0].blocks.len() == 1, "{t}");
        // a foreign line that sits in the middle of the text is kept whole and goes last
        let mid = n.replace(&line, "").trim_end().to_string() + "\n\n" + line.as_str() + "\ntyped below\n";
        let d = transcript::parse(&mid);
        assert_eq!(d.foreign.as_deref(), Some(line.as_str()));
        assert!(transcript::render(&d, false).contains("typed below"));
    }

    fn first_version() -> String {
        "---\ntype: chat-archive\nmonth: 2026-11\n---\n\n# Development – 2026-11\n\nMy note.\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^m-0000000000000001\n\nfirst\n\n**Ben** · 2026-11-21 08:00 · @ben:x ^m-0000000000000002\n\nsecond\n"
            .to_string()
    }

    fn legacy_msg(id: u64, who: &str, body: &str) -> Msg {
        let (stamp, user) = if id == 1 { ("2026-11-20 14:05", "ada") } else { ("2026-11-21 08:00", "ben") };
        Msg { anchor: format!("m-{id:016x}"), stamp: stamp.into(), sec: 0, name: who.into(), user: format!("@{user}:x"), body: body.into(), blocks: vec![] }
    }

    // spec: OWN-017
    #[test]
    fn own_017_a_note_of_the_first_version_is_copied_once_and_known_after_that_and_what_is_written_after_the_copy_goes_into_a_block() {
        let old = first_version();
        let (t1, c1) = replace_legacy(&old, &legacy_msg(1, "Ada", "first, edited")).unwrap();
        assert!(c1, "its state is unknown: the note is copied whole first");
        assert!(t1.contains("**Ada** · 2026-11-20 14:05 · @ada:x ^m-0000000000000001\n\nfirst, edited\n") && t1.contains("My note.") && t1.contains("**Ben** · 2026-11-21 08:00"), "{t1}");
        let State::Entries(e) = crate::own::line::take(&t1, &|l| anchor_of_line(l).is_some()).state else { panic!("a line: {t1}") };
        assert_eq!(e.len(), 2, "every message has a value after the copy");
        // the next change of another message makes no copy
        let (t2, c2) = replace_legacy(&t1, &legacy_msg(2, "Ben", "second, edited")).unwrap();
        assert!(!c2, "{t2}");
        // what the person writes after the copy is told by the three ways: the new version, theirs in a block below it
        let mine = t2.replace("second, edited", "second, edited, MINE");
        let (t3, c3) = replace_legacy(&mine, &legacy_msg(2, "Ben", "second, again")).unwrap();
        assert!(!c3 && t3.contains(&format!("second, again\n\n{OPEN}\nsecond, edited, MINE\n{CLOSE}")), "{t3}");
        assert_eq!(replace_legacy(&t3, &legacy_msg(2, "Ben", "second, again")), None, "the same again is no change and no copy");
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_deletion_in_a_note_of_the_first_version_keeps_what_the_person_wrote_and_removes_the_value() {
        let (t1, _) = replace_legacy(&first_version(), &legacy_msg(1, "Ada", "first, edited")).unwrap();
        let with = t1.replace("first, edited", "first, edited\n\nMY LINE");
        let done = redact_legacy(&with, "m-0000000000000001", true, &|_| None).unwrap();
        assert!(done.contains("**Ada** · 2026-11-20 14:05 · @ada:x ^m-0000000000000001\n\n*Message deleted*") && !done.contains("m-0000000000000001="), "{done}");
        assert!(done.contains(&format!("{OPEN}\nMY LINE\n{CLOSE}")) && done.contains("**Ben**"), "{done}");
        assert_eq!(questions(&done), ["m-0000000000000001"]);
        assert_eq!(redact_legacy(&done, "m-0000000000000003", true, &|_| None), None);
    }

    // spec: OWN-016
    #[test]
    fn own_016_delete_takes_out_exactly_the_blocks_that_were_shown() {
        let t = note(&three());
        let added = t.replace("world ^m-0000000000000002", "world\n\nmy comment ^m-0000000000000002");
        let mut doc = transcript::parse(&added);
        delete(&mut doc, 1, true);
        let text = transcript::render(&doc, false);
        let shown = transcript::parse(&text).msgs[1].blocks.clone();
        assert_eq!(shown, ["my comment"]);
        // the person adds a block of their own after it was shown: it is not among the blocks shown, and stays
        let more = text.replacen("<!-- /shale: mine -->", &format!("<!-- /shale: mine -->\n\n{OPEN}\nanother\n{CLOSE}"), 1);
        let done = drop_blocks(&more, "m-0000000000000002", &shown).unwrap();
        let back = transcript::parse(&done);
        assert_eq!((back.msgs[1].body.as_str(), back.msgs[1].blocks.clone()), (DELETED, vec!["another".to_string()]));
        assert!(!done.contains("my comment") && done.contains("m-0000000000000001="), "{done}");
        // nothing that was shown: no change
        assert_eq!(drop_blocks(&done, "m-0000000000000002", &shown), None);
        assert_eq!(drop_blocks(&text, "m-00000000000000ff", &shown), None);
    }

    fn with_block_after_first(inner: &str) -> String {
        first_version().replacen("first\n", &format!("first\n\n{OPEN}\n{inner}\n{CLOSE}\n"), 1)
    }

    // spec: OWN-006
    #[test]
    fn own_006_a_span_of_a_message_of_the_first_version_is_found_outside_the_blocks_and_nothing_is_cut() {
        // a block of the person's that holds no block id: the other message is written where it is and the block stays as it was; the first message keeps its block
        let n = with_block_after_first("my words before\nmy words after");
        let (t, _) = replace_legacy(&n, &legacy_msg(2, "Ben", "second, new")).unwrap();
        assert!(t.contains(&format!("{OPEN}\nmy words before\nmy words after\n{CLOSE}")), "{t}");
        let (t, _) = replace_legacy(&n, &legacy_msg(1, "Ada", "first, new")).unwrap();
        assert_eq!(t.matches("my words after").count(), 1, "{t}");
        assert_eq!(transcript::parse(&t).msgs[0].blocks.len(), 1);
        // a pair around a line that ends in a block id is no block (OWN-006: it would swallow a start): it is text of the message above, and it is not cut in half
        let tricky = with_block_after_first("my words before\nsee ^m-0000000000000002\nmy words after");
        let (t, _) = replace_legacy(&tricky, &legacy_msg(2, "Ben", "second, new")).unwrap();
        assert!(t.starts_with(&tricky[..tricky.find("**Ben**").unwrap()]), "what is above the message is as it was: {t}");
        assert_eq!(t.matches("second").count(), 1, "{t}");
        let (t, copy) = replace_legacy(&tricky, &legacy_msg(1, "Ada", "first, new")).unwrap();
        assert!(copy && t.matches(OPEN).count() == t.matches(CLOSE).count() && t.matches("**Ben** ·").count() == 1, "{t}");
        // the same for a deletion and for the answer Delete
        let done = redact_legacy(&tricky, "m-0000000000000002", true, &|_| None).unwrap();
        assert!(done.contains("my words after") && done.matches("**Ben** ·").count() == 1, "{done}");
    }

    // spec: OWN-027
    #[test]
    fn own_027_the_line_of_a_newer_shale_survives_a_deletion_and_the_answer_delete_in_a_note_of_the_first_version() {
        let line = "<!-- shale: check 2 sha256-64 m-0000000000000001=00000000000000aa m-0000000000000002=00000000000000bb -->";
        let plain = format!("{}\n{line}\n", first_version());
        assert!(transcript::parse(&plain).foreign.is_some());
        // the last message is deleted
        let t = redact_legacy(&plain, "m-0000000000000002", true, &|_| None).unwrap();
        assert_eq!(t.trim_end().lines().last(), Some(line), "{t}");
        assert!(t.contains("*Message deleted*") && t.contains("second") && t.matches("shale: check").count() == 1, "the whole message is the person's version and is in a block: {t}");
        // the answer Delete of the block of the last message
        let blocks = transcript::parse(&t).msgs[1].blocks.clone();
        let done = drop_blocks(&t, "m-0000000000000002", &blocks).unwrap();
        assert_eq!(done.trim_end().lines().last(), Some(line), "{done}");
        assert!(!done.contains("second") && done.contains("*Message deleted*"), "{done}");
        // an update of the last message of such a note changes nothing
        assert_eq!(replace_legacy(&plain, &legacy_msg(2, "Ben", "second, new")), None);
    }

    /// The note after a rename made the host rewrite the link `[[Old]]` (`Vault::write_rewrite`).
    fn renamed(note: &str) -> String {
        crate::note_rules::rewritten(note, &note.replace("[[Old", "[[New"))
    }

    fn linked() -> Vec<Msg> {
        vec![msg(1, "2026-11-27 09:00", "ada", "hello"), msg(2, "2026-11-27 09:10", "ben", "see [[Old]]"), msg(3, "2026-11-27 09:20", "ada", "bye")]
    }

    fn state_of(text: &str) -> State {
        crate::own::line::take(text, &|l| anchor_of_line(l).is_some()).state
    }

    // spec: OWN-013
    #[test]
    fn own_013_a_link_the_host_corrected_in_a_message_stays_when_the_source_sends_the_same_text_again() {
        let t = note(&linked());
        let r = renamed(&t);
        assert!(r.contains("see [[New]]") && !r.contains("[[Old]]"), "{r}");
        // the same messages again: not a byte, and nothing counted
        let again = merge_day(&r, &linked());
        assert_eq!((again.text.as_str(), again.added, again.changed, again.copy), (r.as_str(), 0, 0, false));
        // a real update replaces the message with no block, and the source value is gone from the line
        let mut src = linked();
        src[1].body = "see [[Old]], more".into();
        let m = merge_day(&r, &src);
        assert!(m.changed == 1 && !m.copy && m.text.contains("see [[Old]], more") && !m.text.contains("[[New]]") && !m.text.contains(OPEN), "{}", m.text);
        let State::Entries(e) = state_of(&m.text) else { panic!("a line") };
        assert!(e.iter().all(|x| x.source.is_none()), "{e:?}");
        // the source gives the corrected text: only the line changes, so that the old text coming back later is an update
        let mut corrected = linked();
        corrected[1].body = "see [[New]]".into();
        let adopted = merge_day(&r, &corrected);
        assert_eq!((adopted.added, adopted.changed, adopted.copy), (0, 0, false));
        assert_ne!(adopted.text, r);
        assert_eq!(crate::own::line::without_line(&adopted.text), crate::own::line::without_line(&r), "nothing but the line");
        let State::Entries(e) = state_of(&adopted.text) else { panic!("a line") };
        assert!(e.iter().all(|x| x.source.is_none()), "{e:?}");
        let back = merge_day(&adopted.text, &linked());
        assert!(back.changed == 1 && back.text.contains("see [[Old]]") && !back.text.contains("[[New]]"), "{}", back.text);
        // the update that finds only the line to write goes through the single-message way too
        let one = super::super::notes::replace_message_owned(&r, &corrected[1]).expect("the line is written");
        assert_eq!(one, (adopted.text.clone(), false));
        assert_eq!(super::super::notes::replace_message_owned(&r, &linked()[1]), None, "the source value: nothing new");
    }

    // spec: OWN-013
    #[test]
    fn own_013_an_edit_of_a_message_and_a_rewrite_of_its_link_in_either_order_leave_the_edit_the_persons() {
        let t = note(&linked());
        let mut src = linked();
        src[1].body = "other".into();
        // edit, then rewrite
        let edited = t.replace("see [[Old]] ^m-0000000000000002", "my words, see [[Old]] ^m-0000000000000002");
        let r = renamed(&edited);
        assert_eq!(state_of(&r), state_of(&t), "an edited message keeps its entry");
        assert_eq!(merge_day(&r, &linked()).text, r);
        let m = merge_day(&r, &src);
        assert!(m.changed == 1 && m.text.contains(OPEN) && m.text.contains("my words, see [[New]]"), "{}", m.text);
        // rewrite, then edit
        let r = renamed(&t);
        let edited = r.replace("see [[New]] ^m-0000000000000002", "my words, see [[New]] ^m-0000000000000002");
        assert_eq!(merge_day(&edited, &linked()).text, edited);
        let m = merge_day(&edited, &src);
        assert!(m.changed == 1 && m.text.contains(OPEN) && m.text.contains("my words, see [[New]]"), "{}", m.text);
    }

    // spec: OWN-016, OWN-013
    #[test]
    fn own_016_no_value_of_a_deleted_text_is_left_in_the_line_after_a_link_was_rewritten() {
        let (event, a) = ("$secret", crate::chat::archive::render::anchor("$secret"));
        let mut secret = msg(1, "2026-11-27 09:00", "ada", "the secret plan, see [[Old]]");
        secret.anchor = a.clone();
        let reply = msg(2, "2026-11-27 09:10", "ben", &format!("> ↩ [[Old#^{a}|the secret plan]]\n\nok"));
        let r = renamed(&note(&[secret, reply]));
        let State::Entries(before) = state_of(&r) else { panic!("a line") };
        assert!(before.len() == 2 && before.iter().all(|e| e.source.is_some()), "both messages were corrected by the host: {before:?}");
        let out = super::super::follow::redact_text(&r, event).expect("the deletion changes the note");
        let State::Entries(after) = state_of(&out) else { panic!("a line: {out}") };
        // the reply is one entry, matching its new text, with no source value; no value of the old texts is anywhere in the note
        assert_eq!(after.len(), 1, "{after:?}");
        assert!(after[0].source.is_none() && after[0].id != a, "{after:?}");
        for e in &before {
            for v in [Some(&e.value), e.source.as_ref()].into_iter().flatten() {
                assert!(!out.contains(v.as_str()), "{v} is still in the note: {out}");
            }
        }
        assert!(out.contains("[[New#^") && out.contains("|message]]") && !out.contains("the secret plan"), "{out}");
    }

    // spec: OWN-024
    mod monthly {
        use super::*;

        struct Rng(u64);

        impl Rng {
            fn below(&mut self, n: usize) -> usize {
                let mut x = self.0;
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                self.0 = x;
                (x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1) as u64) as usize
            }
        }

        const HEADS: [&str; 3] = ["**Ada** · 2026-11-20 14:05 · @ada:x ^m-0000000000000001", "**Ben** · 2026-11-21 08:00 · @ben:x ^m-0000000000000002", "**Cy** · 2026-11-22 09:00 · @cy:x ^m-0000000000000003"];

        fn msg_of(k: usize, body: &str) -> Msg {
            let (stamp, who) = [("2026-11-20 14:05", "Ada"), ("2026-11-21 08:00", "Ben"), ("2026-11-22 09:00", "Cy")][k];
            Msg { anchor: format!("m-{:016x}", k + 1), stamp: stamp.into(), sec: 0, name: who.into(), user: format!("@{}:x", who.to_lowercase()), body: body.into(), blocks: vec![] }
        }

        fn run(seed: u64) {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut text = format!("---\ntype: chat-archive\nmonth: 2026-11\n---\n\n# Dev\n\nMy note.\n\n{}\n\none\n\n{}\n\ntwo\n\n{}\n\nthree\n", HEADS[0], HEADS[1], HEADS[2]);
            let (mut words, mut copies, mut log): (Vec<String>, Vec<String>, Vec<String>) = (vec![], vec![], vec![]);
            for step in 0..25 {
                let word = format!("W{seed}x{step}z");
                let k = rng.below(3);
                let op = rng.below(7);
                log.push(format!("{op}/{k}"));
                let before = text.clone();
                let head_at = before.find(HEADS[k]).unwrap_or(0);
                match op {
                    // text under a message, at the end of its text
                    0 => {
                        let next = HEADS.get(k + 1).and_then(|h| text.find(h)).unwrap_or(text.len());
                        let end = text[..next].trim_end().len();
                        text = format!("{}\n\n{word}{}", &text[..end], &text[end..]);
                    }
                    // a block of the person's below it: its lines may be a heading, a line of the shape of the check line, an id
                    1 => {
                        let inner = ["mine", "mine\n#### 09:12 · X", "mine\n<!-- shale: check 1 sha256-64 m-0000000000000009=00000000000000aa -->", "mine see ^m-0000000000000077"][rng.below(4)];
                        let next = HEADS.get(k + 1).and_then(|h| text.find(h)).unwrap_or(text.len());
                        let end = text[..next].trim_end().len();
                        text = format!("{}\n\n{OPEN}\n{inner} {word}\n{CLOSE}{}", &text[..end], &text[end..]);
                    }
                    2 => text.push_str(&format!("{word}\n")),
                    // the source gives the message again
                    3 | 4 => {
                        let Some((t, copy)) = replace_legacy(&text, &msg_of(k, &format!("src {step}"))) else { continue };
                        assert!(t.starts_with(&before[..head_at]), "seed {seed}: above the message is as it was {log:?}\n{t}");
                        for h in HEADS.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, h)| h) {
                            assert!(t.contains(h), "seed {seed}: {h} gone {log:?}\n{t}");
                        }
                        if copy {
                            copies.push(text.clone());
                        }
                        text = t;
                        continue;
                    }
                    // the message is deleted
                    5 => {
                        let Some(t) = redact_legacy(&text, &format!("m-{:016x}", k + 1), true, &|_| None) else { continue };
                        assert!(t.starts_with(&before[..head_at]), "seed {seed}: above the message is as it was {log:?}\n{t}");
                        text = t;
                        continue;
                    }
                    // the answer Delete
                    _ => {
                        let id = format!("m-{:016x}", k + 1);
                        let doc = transcript::parse(&text);
                        let Some(m) = doc.msgs.iter().find(|m| m.anchor == id).filter(|m| !m.blocks.is_empty()) else { continue };
                        let shown = m.blocks.clone();
                        let Some(t) = drop_blocks(&text, &id, &shown) else { continue };
                        // the words of the blocks that were shown are gone on purpose
                        words.retain(|w| !shown.iter().any(|b| b.contains(w.as_str())));
                        assert!(t.starts_with(&before[..head_at]), "seed {seed}: above the message is as it was {log:?}\n{t}");
                        text = t;
                        continue;
                    }
                }
                if text != before && text.contains(&word) {
                    words.push(word);
                }
                for w in &words {
                    assert!(text.matches(w.as_str()).count() <= 1, "seed {seed}: {w} twice {log:?}\n{text}");
                    assert!(text.contains(w.as_str()) || copies.iter().any(|c| c.contains(w.as_str())), "seed {seed}: {w} lost {log:?}\n{text}");
                }
            }
            for w in &words {
                assert!(text.contains(w.as_str()) || copies.iter().any(|c| c.contains(w.as_str())), "seed {seed}: {w} is neither in the note nor in a copy {log:?}\n{text}");
            }
        }

        #[test]
        fn own_024_the_persons_words_are_never_lost_in_a_note_of_the_first_version() {
            let seeds = std::env::var("OWN_SEEDS").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(400);
            (1..=seeds).for_each(run);
        }
    }

    // spec: OWN-024
    mod random {
        use super::*;

        struct Rng(u64);

        impl Rng {
            fn below(&mut self, n: usize) -> usize {
                let mut x = self.0;
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                self.0 = x;
                (x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1) as u64) as usize
            }
        }

        fn run(seed: u64) {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let ids = [1u64, 2, 3, 4];
            let mut version = 0;
            let mut text = note(&three());
            let (mut words, mut copies, mut log): (Vec<String>, Vec<String>, Vec<String>) = (vec![], vec![], vec![]);
            for step in 0..25 {
                let word = format!("W{seed}x{step}z");
                let pick = ids[rng.below(3)];
                let op = rng.below(7);
                log.push(format!("{op}/{pick}"));
                let before = text.clone();
                let tag = format!("^m-{pick:016x}");
                match op {
                    // added below a message, sometimes with a line that looks like a heading
                    0 if rng.below(3) == 0 => text = text.replacen(&tag, &format!("{tag}\n\n#### 09:12 · Pasted\n\n{word}"), 1),
                    0 => text = text.replacen(&format!(" {tag}"), &format!("\n\n{word} {tag}"), 1),
                    // a change inside a line of a message
                    1 => text = text.replacen(&format!(" {tag}"), &format!(" {word} {tag}"), 1),
                    2 => text.push_str(&format!("{word}\n")),
                    // the person's own block
                    3 => text = text.replacen(&format!(" {tag}"), &format!(" {tag}\n\n{OPEN}\nmine {word}\n{CLOSE}"), 1),
                    // the source gives some messages again, some of them changed
                    4 | 5 => {
                        version += 1;
                        let mut src: Vec<Msg> = vec![];
                        for i in ids {
                            if rng.below(2) == 0 {
                                let v = version / (1 + rng.below(3));
                                src.push(msg(i, &format!("2026-11-27 09:{:02}", i * 10), if i % 2 == 0 { "ben" } else { "ada" }, &format!("source {i} v{v}")));
                            }
                        }
                        let m = merge_day(&text, &src);
                        let again = merge_day(&m.text, &src);
                        assert_eq!((again.text.as_str(), again.copy), (m.text.as_str(), false), "seed {seed}: a second run changes nothing {log:?}\n{}", m.text);
                        if m.copy {
                            copies.push(text.clone());
                        }
                        text = m.text;
                        continue;
                    }
                    // a message is deleted at the source
                    _ => {
                        let mut doc = transcript::parse(&text);
                        if let Some(i) = doc.msgs.iter().position(|m| m.anchor == format!("m-{pick:016x}")) {
                            delete(&mut doc, i, true);
                            text = transcript::render(&doc, false);
                        }
                        continue;
                    }
                }
                if text != before && text.contains(&word) {
                    words.push(word);
                }
                for w in &words {
                    assert!(text.contains(w.as_str()) || copies.iter().any(|c| c.contains(w.as_str())), "seed {seed}: {w} lost {log:?}\n{text}");
                }
            }
            for w in &words {
                assert!(text.contains(w.as_str()) || copies.iter().any(|c| c.contains(w.as_str())), "seed {seed}: {w} is neither in the note nor in a copy {log:?}\n{text}");
            }
            let doc = transcript::parse(&text);
            for m in &doc.msgs {
                assert_eq!(doc.msgs.iter().filter(|o| o.anchor == m.anchor).count(), 1, "seed {seed}: {} twice\n{text}", m.anchor);
            }
        }

        #[test]
        fn own_024_the_persons_words_are_never_lost_in_a_chat_note() {
            let seeds = std::env::var("OWN_SEEDS").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(400);
            (1..=seeds).for_each(run);
        }
    }
}
