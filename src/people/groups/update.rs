//! The update of the group blocks after a change (PPL-045, PPL-046): [`apply`] changes the blocks of one text; a [`NotePlan`] is
//! what one note needs of the window to do it on a thread; [`plan`] finds the notes by the vault's backlinks of the group; [`run`]
//! reads, changes and writes the notes of a list, once each.

use super::block::{self, Block, Item};
use super::change::Change;
use super::markers::{self, Mark, Words};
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

/// `text` with the blocks of `change.group` updated (PPL-045), or None when nothing changes. A removed or changed person is marked
/// on their line; an added person is marked on their line, or appended at the end of the block when they have none; a person who
/// has no line is not written again unless they are added; every other byte stays.
pub fn apply(text: &str, change: &Change, ctx: &Ctx) -> Option<String> {
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    // an added line ends the block with the note's own line break
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    for b in block::find(text).iter().filter(|b| (ctx.resolve)(&b.group).as_deref() == Some(change.group.as_path())) {
        let mut rewrite = |item: &Item, mark: Mark| {
            let content = markers::content(mark, &text[item.link.clone()], ctx.date, ctx.words);
            edits.push((item.line.clone(), format!("{}{content}", item.prefix)));
        };
        for (people, mark) in [(&change.removed, Mark::Removed), (&change.changed, Mark::Changed)] {
            for p in people {
                if let Some(item) = line_of(b, p, ctx) {
                    rewrite(item, mark);
                }
            }
        }
        let mut appended = String::new();
        for p in &change.added {
            match line_of(b, p, ctx) {
                Some(item) => rewrite(item, Mark::Added),
                None => {
                    if let Some(link) = (ctx.link_for)(p) {
                        appended.push_str(&format!("{eol}> - {}", markers::content(Mark::Added, &link, ctx.date, ctx.words)));
                    }
                }
            }
        }
        if !appended.is_empty() {
            edits.push((b.lines.end..b.lines.end, appended));
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = text.to_string();
    for (range, new) in edits {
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
pub fn plan(vault: &Vault, changes: &[Change]) -> Vec<NotePlan> {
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
                if let Some(link) = crate::file_drag::links::link_for(vault, p, Some(&src)) {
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
