//! Replies of the calendar written into the meeting notes by themselves (TPL-097, #1442): when a calendar has loaded and an event is later than
//! the note's stamps, the reply word of each person's line that still reads as Shale wrote it is changed: in the attendee lists and in the group
//! blocks of the note (PPL-042), in one write. Only the notes the calendar knows by their `event:` are looked at. A line a person edited stays.

use super::template_event::{code_word, code_words};
use super::template_event_people::{attendee_lines, heading_names, split_prefix, stamp_start};
use super::ShaleApp;
use crate::calendar::meeting;
use crate::git::TreeGuard;
use crate::people::groups::block;
use crate::people::groups::markers::{self, Around, Words};
use crate::templates::event;
use crate::vault::rel_to_string;
use eframe::egui;
use std::path::{Path, PathBuf};

/// How often a closed note that another program saved in between is read again (PPL-046).
const NOTE_TRIES: usize = 3;

/// One person whose reply changed: how the note writes them, the words the old reply may be written with and the two reply codes.
pub(super) struct Moved {
    pub key: String,
    pub who: String,
    pub old: String,
    pub new: String,
}

/// The target of the person's link in `who`; none for a plain name.
pub(super) fn target_of(who: &str) -> Option<String> {
    block::find(&format!("> [!group] [[g]]\n> - {who}\n")).first().and_then(|b| b.items.first()).map(|i| i.target.clone())
}

/// The new word for the reply code `new`, in the language the line wrote the old one in (`at` of the words of the old code), else in the window's.
fn word_for(at: usize, old: &str, new: &str) -> String {
    let (old_words, new_words) = (code_words(old), code_words(new));
    match new_words.get(at) {
        Some(w) if old_words.len() == new_words.len() => w.clone(),
        _ => code_word(new),
    }
}

/// What follows the person (from `rest`, without the line end): `rest` with the new reply, or none when it is not what Shale wrote. In a group
/// block a line with nothing after the person gets the reply.
fn new_rest(rest: &str, m: &Moved, in_block: bool) -> Option<String> {
    if let Some(at) = code_words(&m.old).iter().position(|w| rest == format!(" ({w})")) {
        return Some(format!(" ({})", word_for(at, &m.old, &m.new)));
    }
    (in_block && rest.is_empty() && m.new != "none").then(|| format!(" ({})", code_word(&m.new)))
}

/// `text` with the replies of `moved` on the lines, and the persons of `moved` whose line changed. `same` says whether two link targets are one
/// note.
pub(super) fn rewrite<'m>(text: &str, moved: &'m [Moved], same: &dyn Fn(&str, &str) -> bool) -> (String, Vec<&'m Moved>) {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let words = Words::current();
    let items: Vec<(usize, block::Item)> = block::find(text).into_iter().flat_map(|b| b.items).map(|i| (text[..i.line.start].matches('\n').count(), i)).collect();
    let attendees: Vec<usize> = attendee_lines(text, &heading_names()).into_iter().filter(|n| !items.iter().any(|(at, _)| at == n)).collect();
    let mut changed: Vec<&Moved> = vec![];
    for m in moved {
        let mut hit = false;
        let target = target_of(&m.who);
        for (n, item) in &items {
            if !target.as_deref().is_some_and(|t| same(&item.target, t)) {
                continue;
            }
            let line = lines[*n].trim_end_matches('\r').to_string();
            let link = item.link.start - item.line.start..item.link.end - item.line.start;
            let around = markers::around(&line, link.clone(), &words);
            let range = match around {
                Around::Plain => link,
                Around::Marker { range, kept, .. } if kept.is_empty() => range,
                _ => continue,
            };
            if split_prefix(&line).1 != range.start {
                continue;
            }
            let stamp = stamp_start(&line);
            if let Some(rest) = line.get(range.end..stamp).and_then(|r| new_rest(r, m, true)) {
                let cr = lines[*n][line.len()..].to_string();
                lines[*n] = format!("{}{rest}{}{cr}", &line[..range.end], &line[stamp..]);
                hit = true;
            }
        }
        for n in &attendees {
            let line = lines[*n].trim_end_matches('\r').to_string();
            let start = split_prefix(&line).1;
            let stamp = stamp_start(&line);
            let Some(rest) = line[start..stamp].strip_prefix(m.who.as_str()).and_then(|r| new_rest(r, m, false)) else { continue };
            let cr = lines[*n][line.len()..].to_string();
            lines[*n] = format!("{}{}{rest}{}{cr}", &line[..start], m.who, &line[stamp..]);
            hit = true;
        }
        if hit {
            changed.push(m);
        }
    }
    (lines.join("\n"), changed)
}

impl ShaleApp {
    /// Every frame: once after each load of a calendar, write the replies of the events that moved into their meeting notes (TPL-097). Waits for
    /// a frame on which no sync holds the files.
    pub(super) fn replies_tick(&mut self, ctx: &egui::Context) {
        let Some(vault) = &*self.vault else { return };
        let done = (vault.uid, self.calendar.generation);
        let root = vault.root.clone();
        if self.calendar.replies_done == done {
            return;
        }
        let repaint = ctx.clone();
        let tree = self.sync.tree.clone();
        let Some(held) = tree.try_hold_or_wake(move || repaint.request_repaint()) else { return };
        if !tree.is_for(&root) {
            return;
        }
        self.calendar.replies_done = done;
        self.sync_own_addresses();
        self.refresh_meeting_notes();
        let notes: Vec<(String, PathBuf)> = self.calendar.meeting_notes.iter().map(|(k, rel)| (k.clone(), rel.clone())).collect();
        for (key, rel) in notes {
            self.replies_note(&held, &root, &key, &rel);
        }
    }

    /// The replies of the event `key` into the note `rel`, when the event is later than the note's stamps.
    fn replies_note(&mut self, held: &TreeGuard, root: &Path, key: &str, rel: &Path) {
        let Some(vault) = &*self.vault else { return };
        if vault.read_failed(rel) || self.notes.get(rel).is_some_and(|d| d.unreadable.is_some()) {
            return;
        }
        let Some(text) = self.notes.get(rel).map(|d| d.text.to_string()).or_else(|| vault.notes.get(rel).map(|n| n.text.to_string())) else { return };
        let (uid, day) = meeting::split_key(key);
        let Some(m) = self.calendar.find_meeting(&uid, day) else { return };
        if !event::reply_stamp_is_later(&text, &meeting::stamp(&m.event)) {
            return;
        }
        #[cfg(test)]
        {
            self.calendar.replies_read += 1;
        }
        let current = self.event_values(&m);
        let moved: Vec<Moved> = event::people_changes(&text, &current).replied.into_iter().map(|(old, new)| Moved { key: old.key, who: old.who, old: old.reply, new: new.reply }).collect();
        if moved.is_empty() {
            return;
        }
        if self.notes.contains_key(rel) {
            self.replies_in_buffer(held, rel, &moved, &current.stamp);
        } else {
            self.replies_on_disk(held, root, rel, &moved, &current.stamp);
        }
    }

    /// The text of the note with the replies, the snapshot and the reply stamp; none when no line changes.
    fn replies_text(&self, rel: &Path, text: &str, moved: &[Moved], stamp: &str) -> Option<String> {
        let v = self.vault.as_ref()?;
        let resolve = |target: &str| v.resolve(target, Some(rel));
        let (new, changed) = rewrite(text, moved, &|a, b| resolve(a).is_some() && resolve(a) == resolve(b));
        if changed.is_empty() {
            return None;
        }
        let replies: Vec<(String, String)> = changed.iter().map(|m| (m.key.clone(), m.new.clone())).collect();
        Some(event::with_replies(&new, &replies, stamp))
    }

    /// The change in the buffer of an open note as one undo step, saved as usual (PPL-046).
    fn replies_in_buffer(&mut self, held: &TreeGuard, rel: &Path, moved: &[Moved], stamp: &str) {
        let Some(before) = self.notes.get(rel).map(|d| d.text.to_string()) else { return };
        let Some(new) = self.replies_text(rel, &before, moved, stamp) else { return };
        self.undo.of(rel).checkpoint(&before);
        if let Some(doc) = self.notes.get_mut(rel) {
            doc.text = new.clone().into();
            doc.dirty = true;
            doc.last_edit = crate::scheduler::now();
        }
        if let Some(v) = self.vault.as_mut() {
            v.set_note_text(rel, &new);
        }
        self.save_note(held, rel);
        if let Some(after) = self.notes.get(rel).map(|d| d.text.to_string()) {
            self.undo.of(rel).checkpoint(&after);
        }
    }

    /// The change of a closed note: read, changed and written once, replaced only while it still holds the bytes read (PPL-046).
    fn replies_on_disk(&mut self, held: &TreeGuard, root: &Path, rel: &Path, moved: &[Moved], stamp: &str) {
        let Some(failed) = self.vault.as_ref().map(|v| v.failed_texts()) else { return };
        let mut outcome = Err("another program kept changing it".to_string());
        for _ in 0..NOTE_TRIES {
            let note = match crate::vault::read_note_bytes(&root.join(rel)).map_err(|e| e.to_string()) {
                Ok(note) => note,
                Err(e) => {
                    outcome = Err(e);
                    break;
                }
            };
            if let Err(e) = failed.refuse(&rel_to_string(rel), &note.text) {
                outcome = Err(e);
                break;
            }
            let Some(new) = self.replies_text(rel, &note.text, moved, stamp) else { return };
            match crate::vault::replace_note_file(held, root, rel, &note.bytes, &new, note.form) {
                Ok(crate::vault::NoteWrite::Written) => {
                    outcome = Ok(new);
                    break;
                }
                Ok(crate::vault::NoteWrite::Changed) => {}
                Err(e) => {
                    outcome = Err(e.to_string());
                    break;
                }
            }
        }
        match outcome {
            Ok(text) => {
                if let Some(v) = self.vault.as_mut() {
                    v.index_written(rel, &text);
                }
                self.history.note_saved(rel);
            }
            Err(why) => self.toast_note(crate::i18n::tr_args("tpl-event-reply-failed", &[("name", rel_to_string(rel).as_str()), ("why", why.as_str())]), rel.to_path_buf()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(who: &str, old: &str, new: &str) -> Moved {
        Moved { key: who.to_string(), who: who.to_string(), old: old.into(), new: new.into() }
    }

    fn same(a: &str, b: &str) -> bool {
        a == b
    }

    fn run(text: &str, m: Moved) -> (String, usize) {
        let moved = [m];
        let (new, changed) = rewrite(text, &moved, &same);
        (new, changed.len())
    }

    // spec: TPL-097, PPL-042
    #[test]
    fn tpl_097_the_attendee_line_and_the_group_block_line_that_shale_wrote_are_changed_a_person_s_own_is_not() {
        let jane = || moved("[[Jane]]", "accepted", "declined");
        let text = "## Attendees\n\n- [[Jane]] (accepted)\n- [[Jane]] (accepted) brings cake\n- ~~[[Jane]] (accepted)~~\n- [[Jane]] (yes)\n\n> [!group] [[Team]]\n> - [[Jane]] (accepted)\n> - [[Jane]] sick\n> - Ask [[Jane]]\n> - ~~[[Jane]]~~ (removed 2026-12-14)\n> - <mark style=\"background: #ffeb9c;\">[[Jane]] (lead) (changed 2026-12-14)</mark>\n> - [[Janet]] (accepted)\n";
        let want = "## Attendees\n\n- [[Jane]] (declined)\n- [[Jane]] (accepted) brings cake\n- ~~[[Jane]] (accepted)~~\n- [[Jane]] (yes)\n\n> [!group] [[Team]]\n> - [[Jane]] (declined)\n> - [[Jane]] sick\n> - Ask [[Jane]]\n> - ~~[[Jane]]~~ (removed 2026-12-14) (declined)\n> - <mark style=\"background: #ffeb9c;\">[[Jane]] (lead) (changed 2026-12-14)</mark>\n> - [[Janet]] (accepted)\n";
        assert_eq!(run(text, jane()), (want.to_string(), 1));
        assert_eq!(run("## Attendees\n\n- [[Jane]] (yes)\n", jane()), ("## Attendees\n\n- [[Jane]] (yes)\n".to_string(), 0), "a status the person rewrote");
    }

    // spec: TPL-097
    #[test]
    fn tpl_097_the_word_stays_in_its_language_and_line_ends_stay() {
        let text = "## Attendees\r\n\r\n- Bob (zugesagt)\r\n";
        assert_eq!(run(text, moved("Bob", "accepted", "tentative")).0, "## Attendees\r\n\r\n- Bob (vorläufig)\r\n");
    }

    // spec: TPL-097, PPL-042
    #[test]
    fn tpl_097_a_reply_reaches_open_and_ticked_lines_and_the_box_stays() {
        let jane = || moved("[[Jane]]", "accepted", "declined");
        for mark in [" ", "x", "X", "/", "-", "?", "!", ">"] {
            for marker in ["- ", "* ", "+ ", "1. ", "12) ", "> - ", "> > 2. "] {
                let text = format!("## Attendees\n\n{marker}[{mark}] [[Jane]] (accepted)\n");
                assert_eq!(run(&text, jane()), (text.replace("(accepted)", "(declined)"), 1), "{text:?}");
            }
        }
        let block = "> [!group] [[Team]]\n> - [x] [[Jane]] (accepted)\n> - [ ] [[Jane]]\n";
        assert_eq!(run(block, jane()), ("> [!group] [[Team]]\n> - [x] [[Jane]] (declined)\n> - [ ] [[Jane]] (declined)\n".to_string(), 1));
        let stamped = "## Attendees\r\n\r\n- [-] [[Jane]] (accepted) ✅ 2026-12-14\r\n";
        assert_eq!(run(stamped, jane()), (stamped.replace("(accepted)", "(declined)"), 1), "the stamp of a tick stays");
        let own = "## Attendees\n\n- [x] [[Jane]] (accepted) brings cake\n- [x] [[Jane]] sick\n- [ ] Ask [[Jane]] (accepted)\n- [[Jane]] (accepted) ✅ 2026-12-14\n- [ ] ~~[[Jane]] (accepted)~~\n\n## Notes\n\n- [ ] [[Jane]] (accepted)\n";
        assert_eq!(run(own, jane()), (own.to_string(), 0), "the person's own lines");
    }

    // spec: TPL-097
    #[test]
    fn tpl_097_two_devices_write_the_same_bytes_and_a_ticked_line_another_device_answered_stays() {
        let jane = || moved("[[Jane]]", "accepted", "declined");
        let note = "## Attendees\n\n- [x] [[Jane]] (accepted)\n- [ ] Bob\n";
        let first = run(note, jane());
        assert_eq!(first, ("## Attendees\n\n- [x] [[Jane]] (declined)\n- [ ] Bob\n".to_string(), 1));
        assert_eq!(run(note, jane()), first, "the other device, from the same note and calendar: no conflict");
        assert_eq!(run(&first.0, jane()), (first.0.clone(), 0), "the note synced from the first device is left as it is");
    }

    // spec: TPL-097, PPL-042
    #[test]
    fn tpl_097_a_block_line_without_a_reply_gets_one_unless_there_is_none_and_a_plain_name_has_no_block_line() {
        let block = "> [!group] [[Team]]\n> - [[Jane]]\n> - Bob\n";
        assert_eq!(run(block, moved("[[Jane]]", "none", "accepted")), ("> [!group] [[Team]]\n> - [[Jane]] (accepted)\n> - Bob\n".to_string(), 1));
        assert_eq!(run(block, moved("[[Jane]]", "accepted", "none")), (block.to_string(), 0));
        assert_eq!(run(block, moved("Bob", "none", "accepted")), (block.to_string(), 0));
    }
}
