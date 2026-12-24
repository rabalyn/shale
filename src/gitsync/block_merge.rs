//! A line of a group block that two devices marked differently (SYNC-129, #1442): git takes it for a conflict, though only Shale's own marker differs. Such a note is one
//! note here: the line takes the later day, on one day removed beats added beats changed, else the server's line. Everything else is left to the conflict copy of SYNC-008:
//! a line that differs in anything but the marker, another line in the region, front matter that both sides changed. Pure: bytes in, bytes out.

use crate::people::groups::block;
use crate::people::groups::markers::{self, Around, Mark, Words};
use std::collections::HashMap;
use std::ops::Range;

/// A group-block line of one side: the group of its block and the bytes of the person's link in the line.
struct Line {
    group: String,
    link: Range<usize>,
}

/// The group-block lines of `text`, by line number (the lines of `split('\n')`).
fn block_lines(text: &str) -> HashMap<usize, Line> {
    let mut out = HashMap::new();
    for b in block::find(text) {
        for item in &b.items {
            let number = text[..item.line.start].matches('\n').count();
            out.insert(number, Line { group: b.group.clone(), link: item.link.start - item.line.start..item.link.end - item.line.start });
        }
    }
    out
}

/// What a marked line is apart from its marker, and what the marker says.
struct Marked<'a> {
    before: &'a str,
    link: &'a str,
    kept: String,
    after: &'a str,
    mark: Mark,
    date: String,
}

/// `line` (without its `\r`) as a line with Shale's exact marker around the link at `link`; None for any other line.
fn marked<'a>(line: &'a str, link: &Range<usize>, words: &Words) -> Option<Marked<'a>> {
    let Around::Marker { range, kept, mark, date } = markers::around(line, link.clone(), words) else { return None };
    Some(Marked { before: &line[..range.start], link: &line[link.clone()], kept, after: &line[range.end..], mark, date })
}

/// How strong a state of one day is: removed beats added beats changed.
fn strength(mark: Mark) -> u8 {
    match mark {
        Mark::Removed => 2,
        Mark::Added => 1,
        Mark::Changed => 0,
    }
}

/// The line that stays of `ours` and `theirs`, two group-block lines that differ only in Shale's marker; None when they differ in anything else.
fn winner<'a>(ours: (&'a str, &Line), theirs: (&'a str, &Line), words: &Words) -> Option<&'a str> {
    let ((o, lo), (t, lt)) = (ours, theirs);
    let (os, ts) = (o.strip_suffix('\r'), t.strip_suffix('\r'));
    if lo.group != lt.group || os.is_some() != ts.is_some() {
        return None;
    }
    let (a, b) = (marked(os.unwrap_or(o), &lo.link, words)?, marked(ts.unwrap_or(t), &lt.link, words)?);
    if a.before != b.before || a.link != b.link || a.kept != b.kept || a.after != b.after {
        return None;
    }
    // the dates are `YYYY-MM-DD`, so the order of the texts is the order of the days
    let ours_wins = (&a.date, strength(a.mark)) > (&b.date, strength(b.mark));
    Some(if ours_wins { o } else { t })
}

/// The merged note, or None when it is not settled (the sync then writes the copy as before). `base` is the common version at this very path.
pub(super) fn resolved(path: &str, base: &[u8], ours: &[u8], theirs: &[u8]) -> Option<Vec<u8>> {
    if !path.to_ascii_lowercase().ends_with(".md") {
        return None;
    }
    let base = crate::vault::split_mark(base)?.1;
    let (marked_file, ours) = crate::vault::split_mark(ours)?;
    let theirs = crate::vault::split_mark(theirs)?.1;
    // properties that both sides changed are never merged by lines here: that is SYNC-130's work, or the copy
    let front = crate::markdown::front_matter_head;
    if front(ours) != front(base) && front(theirs) != front(base) && front(ours) != front(theirs) {
        return None;
    }
    let (in_ours, in_theirs) = (block_lines(ours), block_lines(theirs));
    if in_ours.is_empty() || in_theirs.is_empty() {
        return None;
    }
    let words = Words::current();
    let mut settled = 0usize;
    let mut settle = |at_ours: usize, mine: &[&str], at_theirs: usize, other: &[&str]| -> Option<Vec<String>> {
        if mine.len() != other.len() {
            return None;
        }
        let mut out = vec![];
        for (i, (o, t)) in mine.iter().zip(other).enumerate() {
            if o == t {
                out.push((*o).to_string());
                continue;
            }
            let line = winner((o, in_ours.get(&(at_ours + i))?), (t, in_theirs.get(&(at_theirs + i))?), &words)?;
            settled += 1;
            out.push(line.to_string());
        }
        Some(out)
    };
    let [lb, lo, lt] = [base, ours, theirs].map(|s| s.split('\n').collect::<Vec<_>>());
    let merged = crate::own::merge::merge3_with(&lb, &lo, &lt, &mut settle)?.join("\n");
    // a conflict of git that this merge sees no marker in is not this merge's to settle
    if settled == 0 {
        return None;
    }
    crate::vault::encode_note(&merged, marked_file.then_some(crate::vault::NoteForm::Utf8Mark)).ok().map(std::borrow::Cow::into_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::people::groups::markers::content;

    fn words(removed: &str) -> Words {
        Words { removed: removed.into(), added: "added".into(), changed: "changed".into() }
    }

    fn line(mark: Mark, date: &str) -> String {
        format!("> - {}", content(mark, "[[Anna]]", date, &words("removed")))
    }

    fn note(line: &str) -> String {
        format!("# Meeting\n\n> [!group] [[Team]]\n{line}\n> - [[Ben]]\n\nText.\n")
    }

    fn base() -> String {
        note("> - [[Anna]]")
    }

    fn merged(ours: &str, theirs: &str) -> Option<String> {
        resolved("m.md", base().as_bytes(), ours.as_bytes(), theirs.as_bytes()).map(|b| String::from_utf8(b).unwrap())
    }

    // spec: SYNC-129
    #[test]
    fn sync_129_the_later_day_wins_on_either_side() {
        let (early, late) = (note(&line(Mark::Changed, "2026-12-14")), note(&line(Mark::Changed, "2026-12-15")));
        assert_eq!(merged(&early, &late), Some(late.clone()));
        assert_eq!(merged(&late, &early), Some(late.clone()));
        // the later day beats a stronger meaning
        let removed = note(&line(Mark::Removed, "2026-12-14"));
        assert_eq!(merged(&removed, &late), Some(late.clone()));
        assert_eq!(merged(&late, &removed), Some(late));
    }

    // spec: SYNC-129
    #[test]
    fn sync_129_on_one_day_removed_beats_added_beats_changed_whichever_side_is_the_servers() {
        let at = |m| note(&line(m, "2026-12-14"));
        for (strong, weak) in [(Mark::Removed, Mark::Added), (Mark::Removed, Mark::Changed), (Mark::Added, Mark::Changed)] {
            assert_eq!(merged(&at(strong), &at(weak)), Some(at(strong)), "{strong:?} {weak:?}");
            assert_eq!(merged(&at(weak), &at(strong)), Some(at(strong)), "{weak:?} {strong:?}");
        }
    }

    // spec: SYNC-129
    #[test]
    fn sync_129_the_same_day_and_meaning_with_other_words_takes_the_servers_line() {
        let en = note(&line(Mark::Removed, "2026-12-14"));
        let de = note(&format!("> - {}", content(Mark::Removed, "[[Anna]]", "2026-12-14", &words("entfernt"))));
        assert_eq!(merged(&en, &de), Some(de.clone()));
        assert_eq!(merged(&de, &en), Some(en));
    }

    // spec: SYNC-129
    #[test]
    fn sync_129_line_ends_and_the_byte_order_mark_are_kept_byte_for_byte() {
        let crlf = |s: &str| s.replace('\n', "\r\n");
        let (b, o, t) = (crlf(&base()), format!("\u{feff}{}", crlf(&note(&line(Mark::Changed, "2026-12-14")))), crlf(&note(&line(Mark::Removed, "2026-12-14"))));
        let out = resolved("m.md", b.as_bytes(), o.as_bytes(), t.as_bytes()).unwrap();
        assert_eq!(out, format!("\u{feff}{t}").into_bytes());
        // one side changed its line ends: every line differs, so nothing is settled
        assert_eq!(resolved("m.md", base().as_bytes(), o.as_bytes(), note(&line(Mark::Removed, "2026-12-14")).as_bytes()), None);
    }

    // spec: SYNC-129
    #[test]
    fn sync_129_a_line_that_differs_in_more_than_the_marker_is_not_settled() {
        let theirs = note(&line(Mark::Removed, "2026-12-14"));
        let changed = line(Mark::Changed, "2026-12-14");
        for (why, ours) in [
            ("text after the marker", format!("{changed} brings cake")),
            ("text before the marker", changed.replace("> - ", "> - Ask ")),
            ("another person's link", changed.replace("[[Anna]]", "[[Anna|A.]]")),
            ("no date", "> - <mark style=\"background: #ffeb9c;\">[[Anna]] (changed)</mark>".to_string()),
            ("no marker", "> - [[Anna]] brings cake".to_string()),
            ("a marker that is not Shale's exact one", "> - ~~[[Anna]]~~ (gone 2026-12-14)".to_string()),
            ("text typed inside the mark", changed.replace("[[Anna]]", "[[Anna]] (lead)")),
        ] {
            assert_eq!(merged(&note(&ours), &theirs), None, "{why}");
            assert_eq!(merged(&theirs, &note(&ours)), None, "{why}, the other way round");
        }
    }

    // spec: SYNC-129
    #[test]
    fn sync_129_another_line_in_the_region_a_new_line_or_no_block_is_not_settled() {
        let ours = note(&line(Mark::Changed, "2026-12-14"));
        let theirs = note(&line(Mark::Removed, "2026-12-14"));
        assert!(merged(&ours, &theirs).is_some(), "the control");
        // another line of the note differs in the same region, or a line was added beside it
        assert_eq!(merged(&ours.replace("> - [[Ben]]", "> - [[Ben]] x"), &theirs), None);
        assert_eq!(merged(&ours.replace("> - [[Ben]]", "> - [[Cara]]\n> - [[Ben]]"), &theirs), None);
        // a text elsewhere that both changed differently
        assert_eq!(merged(&ours.replace("Text.", "Mine."), &theirs.replace("Text.", "Theirs.")), None);
        // a text elsewhere that one side changed is merged, and the line is settled
        let both = merged(&ours.replace("Text.", "Mine."), &theirs).unwrap();
        assert!(both.contains("Mine.") && both.contains("~~[[Anna]]~~"), "{both}");
        // the same lines in a note with no group block
        let plain = |s: &str| s.replace("> [!group] [[Team]]", "> [!note] x");
        assert_eq!(resolved("m.md", plain(&base()).as_bytes(), plain(&ours).as_bytes(), plain(&theirs).as_bytes()), None);
        // both changed the properties differently
        let props = |s: &str, v: &str| format!("---\nk: {v}\n---\n{s}");
        assert_eq!(resolved("m.md", props(&base(), "0").as_bytes(), props(&ours, "1").as_bytes(), props(&theirs, "2").as_bytes()), None);
        assert!(resolved("m.md", props(&base(), "0").as_bytes(), props(&ours, "1").as_bytes(), props(&theirs, "0").as_bytes()).is_some());
        // no note, no UTF-8, a NUL in the text
        assert_eq!(resolved("m.txt", base().as_bytes(), ours.as_bytes(), theirs.as_bytes()), None);
        assert_eq!(resolved("m.md", base().as_bytes(), &[0xff], theirs.as_bytes()), None);
        assert_eq!(merged(&ours.replace("Text.", "Te\0xt."), &theirs), None);
    }
}
