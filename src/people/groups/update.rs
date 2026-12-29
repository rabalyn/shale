//! The update of the group blocks after a change (PPL-045, PPL-046): [`apply`] changes the blocks of one text; a [`NotePlan`] is
//! what one note needs of the window to do it on a thread; [`plan`] finds the notes by the vault's backlinks of the group; [`run`]
//! reads, changes and writes the notes of a list, once each.

use super::block::{self, Block, Item};
use super::change::{Change, Looked};
use super::markers::{self, Mark, Words};
use super::model;
use crate::vault::{Vault, NOTE_TRIES};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// What `apply` asks of the note it changes.
pub struct Ctx<'a> {
    /// the note a link target as written in this note names
    pub resolve: &'a dyn Fn(&str) -> Option<PathBuf>,
    /// the link to a person note as this note writes it, for a person that is added
    pub link_for: &'a dyn Fn(&Path) -> Option<String>,
    /// the day of the change, `2026-12-14`
    pub date: &'a str,
    pub words: &'a Words,
}

/// The line of the block `b` that is the person's, found by the person's link whatever the marker on it (PPL-043).
fn line_of<'b>(b: &'b Block, person: &Path, ctx: &Ctx) -> Option<&'b Item> {
    b.items.iter().find(|i| (ctx.resolve)(&i.target).as_deref() == Some(person))
}

/// How strong a state is when one person is in two lists of one change: an added person stays added, a removed one is removed, and a
/// changed one is changed only when nothing else is said of them.
fn rank(mark: Mark) -> u8 {
    match mark {
        Mark::Added => 2,
        Mark::Removed => 1,
        Mark::Changed => 0,
    }
}

/// The edit of the line `item` for `mark` (#1466): the bytes of the person's link, or of the marker Shale wrote around it, are replaced by the
/// new marker followed by the text a person typed inside the old one; every other byte of the line stays. None when the link lies in a `~~`
/// or `<mark` that is not Shale's exact marker: that line is left as it is.
fn edit_of(text: &str, item: &Item, mark: Mark, date: &str, looked: Option<&Looked>, ctx: &Ctx) -> Option<(Range<usize>, String)> {
    let start = item.line.start;
    let rel = item.link.start - start..item.link.end - start;
    // (a person who was marked removed and is back before anyone answered: nothing changed, so the line is plain again, PPL-074)
    let mut back = false;
    let (range, kept) = match markers::around(&text[item.line.clone()], rel, ctx.words) {
        markers::Around::Plain => (item.link.clone(), String::new()),
        markers::Around::Marker { range, kept, mark: had, date: day } => {
            // a later day, or this very state of this very day: nothing to say (PPL-052)
            if day.as_str() > date || (day == date && had == mark) {
                return None;
            }
            // another device saw the same change in its own copy and marked it (PPL-053)
            if mark == Mark::Changed && had == Mark::Changed && looked.is_some_and(|l| day >= l.since && l.marked.as_ref() != Some(&day)) {
                return None;
            }
            back = mark == Mark::Added && had == Mark::Removed;
            (start + range.start..start + range.end, kept)
        }
        markers::Around::Foreign => return None,
    };
    let link = &text[item.link.clone()];
    let content = if back { link.to_string() } else { markers::content(mark, link, date, ctx.words) };
    Some((range, format!("{content}{kept}")))
}

/// The edits of one block: the marked lines (a person once, whatever the lists they are in) and the line that ends the block with the
/// added people who have none.
fn block_edits<'b>(text: &str, b: &'b Block, change: &Change, ctx: &Ctx, eol: &str) -> Vec<(Range<usize>, String)> {
    let date = change.day.as_deref().unwrap_or(ctx.date);
    let mut chosen: BTreeMap<usize, (&'b Item, Mark, Option<&Looked>)> = BTreeMap::new();
    let mut pick = |item: &'b Item, mark: Mark, person: &Path| {
        let new = (item, mark, change.seen.get(person));
        let entry = chosen.entry(item.link.start).or_insert(new);
        if rank(mark) > rank(entry.1) {
            *entry = new;
        }
    };
    for (people, mark) in [(&change.removed, Mark::Removed), (&change.changed, Mark::Changed)] {
        for p in people {
            if let Some(item) = line_of(b, p, ctx) {
                pick(item, mark, p);
            }
        }
    }
    let mut appended = String::new();
    // a block whose lines are tick boxes gets an open box on a new line, never a copied tick (#1683)
    let in_box = || crate::callout::attendees::box_at(text, b.lines.start).is_some();
    let boxed = b.items.iter().any(|i| crate::markdown::parse_task_line(text[i.line.clone()].trim_start_matches([' ', '>'])).is_some()) || in_box();
    let tick = if boxed { "[ ] " } else { "" };
    let marks = "> ".repeat(b.depth);
    for p in &change.added {
        match line_of(b, p, ctx) {
            Some(item) => pick(item, Mark::Added, p),
            None => {
                if let Some(link) = (ctx.link_for)(p) {
                    appended.push_str(&format!("{eol}{marks}- {tick}{}", markers::content(Mark::Added, &link, date, ctx.words)));
                }
            }
        }
    }
    let mut edits: Vec<_> = chosen.values().filter_map(|(item, mark, looked)| edit_of(text, item, *mark, date, *looked, ctx)).collect();
    if !appended.is_empty() {
        edits.push((b.lines.end..b.lines.end, appended));
    }
    edits
}

/// `text` with the blocks of `change.group` updated (PPL-045), or None when nothing changes. A removed or changed person is marked
/// on their line; an added person is marked on their line, or appended at the end of the block when they have none; a person who
/// has no line is not written again unless they are added. Only the person's link and the marker Shale wrote around it are replaced
/// (#1466); every other byte stays, and a line whose link lies in a marker that is not Shale's exact one is left as it is.
pub fn apply(text: &str, change: &Change, ctx: &Ctx) -> Option<String> {
    // an added line ends the block with the note's own line break
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut edits: Vec<(Range<usize>, String)> = block::find(text).iter().filter(|b| (ctx.resolve)(&b.group).as_deref() == Some(change.group.as_path())).flat_map(|b| block_edits(text, b, change, ctx, eol)).collect();
    // ranges never overlap: an edit that starts inside the one before is dropped, so a stale range cannot corrupt the text
    edits.sort_by_key(|(r, _)| (r.start, r.end));
    let mut end = 0;
    edits.retain(|(r, _)| {
        let keep = r.start >= end;
        if keep {
            end = r.end;
        }
        keep
    });
    let mut out = text.to_string();
    for (range, new) in edits.into_iter().rev() {
        out.replace_range(range, &new);
    }
    (out != text).then_some(out)
}

/// One note to update and what it tells of itself: what a thread needs to change its text without the vault.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotePlan {
    pub rel: PathBuf,
    /// the changes of the groups whose blocks the note holds
    pub changes: Vec<Change>,
    /// every link target of the note, as written, and the note it names
    pub resolve: HashMap<String, PathBuf>,
    /// the link to each person that an added line needs, as this note writes it
    pub links: HashMap<PathBuf, String>,
}

impl NotePlan {
    /// The text after all its changes (PPL-045), or None for no change.
    pub fn apply(&self, text: &str, date: &str, words: &Words) -> Option<String> {
        let resolve = |t: &str| self.resolve.get(t).cloned();
        let link_for = |p: &Path| self.links.get(p).cloned();
        let ctx = Ctx { resolve: &resolve, link_for: &link_for, date, words };
        let mut now = text.to_string();
        for c in &self.changes {
            if let Some(new) = apply(&now, c, &ctx) {
                now = new;
            }
        }
        (now != text).then_some(now)
    }
}

/// The notes to update for `changes` (PPL-046): the notes that link to a changed group (the vault's backlinks, never a scan of the
/// vault) and, by the text of the index, hold a block of it. One plan for each note, with the changes of all the groups it holds.
pub fn plan(vault: &Vault, books: &[String], changes: &[Change]) -> Vec<NotePlan> {
    let mut plans: BTreeMap<PathBuf, NotePlan> = BTreeMap::new();
    for change in changes.iter().filter(|c| !c.is_empty()) {
        for (src, _) in vault.backlinks(&change.group) {
            let Some(note) = vault.notes.get(&src) else { continue };
            let resolve: HashMap<String, PathBuf> = note.links.iter().zip(&note.resolved).filter_map(|(l, r)| r.clone().map(|r| (l.target.clone(), r))).collect();
            let holds = block::find(&note.text).iter().any(|b| resolve.get(&b.group) == Some(&change.group));
            if !holds {
                continue;
            }
            let entry = plans.entry(src.clone()).or_insert_with(|| NotePlan { rel: src.clone(), resolve, ..NotePlan::default() });
            for p in &change.added {
                let alias = model::alias_of(vault, books, &change.group, p);
                if let Some(link) = model::member_link(vault, p, alias.as_deref(), Some(&src)) {
                    entry.links.insert(p.clone(), link);
                }
            }
            entry.changes.push(change.clone());
        }
    }
    plans.into_values().collect()
}

/// What a run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// how many notes were read
    pub read: usize,
    /// the notes written, with the text written
    pub written: Vec<(PathBuf, String)>,
    /// the notes that could not be read or written, with the reason
    pub failed: Vec<(PathBuf, String)>,
}

/// What the write of one note answered ([`run`]).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Wrote {
    /// the note holds the new text now
    Done,
    /// another program saved the note after it was read: nothing was written and `run` reads it again
    Changed,
}

/// Read each note of `plans`, change it, and write it once when it changed (PPL-046). `read` and `write` are the vault's file access, so that a
/// test counts them. When `write` answers [`Wrote::Changed`] (another program saved the note between the read and the write, whose version
/// then stays untouched) the note is read again and the change is applied to the new text, at most [`NOTE_TRIES`] reads in all; then the note is
/// reported as failed, with that reason, like a note that cannot be read or written (#1430). A note that was deleted meanwhile fails in the read
/// or the write and is not made again.
pub fn run(plans: &[NotePlan], date: &str, words: &Words, read: &mut dyn FnMut(&Path) -> Result<String, String>, write: &mut dyn FnMut(&Path, &str) -> Result<Wrote, String>) -> Done {
    let mut done = Done::default();
    for p in plans {
        match update_note(p, date, words, read, write, &mut done.read) {
            Ok(Some(new)) => done.written.push((p.rel.clone(), new)),
            Ok(None) => {}
            Err(e) => done.failed.push((p.rel.clone(), e)),
        }
    }
    done
}

/// One note of [`run`]: the text written, or `None` when there is nothing to change. `reads` counts the reads that worked.
fn update_note(p: &NotePlan, date: &str, words: &Words, read: &mut dyn FnMut(&Path) -> Result<String, String>, write: &mut dyn FnMut(&Path, &str) -> Result<Wrote, String>, reads: &mut usize) -> Result<Option<String>, String> {
    for _ in 0..NOTE_TRIES {
        let text = read(&p.rel)?;
        *reads += 1;
        let Some(new) = p.apply(&text, date, words) else { return Ok(None) };
        if write(&p.rel, &new)? == Wrote::Done {
            return Ok(Some(new));
        }
    }
    Err("it was changed by another program meanwhile".to_string())
}
