//! The update of one part, three ways (OWN-009), text the person added (OWN-026), a part of unknown state (OWN-017) and a deleted part
//! (OWN-016). `S` is the check value of the part, `C` the part as the note holds it, `N` what the source gives now.

use super::blocks::{bold, has, Rules};
use super::canon::{added_after, value};
use super::line::Entry;

/// The part as the note holds it now (`C`).
#[derive(Clone, Debug)]
pub struct Current<'a> {
    /// The text of the part that is hashed (without its heading): for a section of a layout note its compare form, which leaves out what the vault changes.
    pub body: &'a str,
    /// The text of the part as the person had it, for the block: the whole of it without its heading. None: the same as `body`.
    pub shown: Option<&'a str>,
    /// The heading line (`## 3. …`, `#### 09:12 · Ben`) as the note has it, when the part has one.
    pub heading: Option<&'a str>,
    /// The heading is not what Shale would write from the values it read (the time zone aside, decided by the caller): the person changed it (OWN-004).
    pub odd_heading: bool,
}

impl Current<'_> {
    /// The text that is hashed: the body; an odd heading comes first, so that no prefix of the text is what Shale wrote.
    pub fn hashed(&self) -> String {
        match (self.odd_heading, self.heading) {
            (true, Some(h)) => format!("\u{1}{h}\n{}", self.body),
            _ => self.body.to_string(),
        }
    }

    /// The person's version of the whole part as a block holds it: the heading as a bold line, the body with its block id cut and its lines of structure made safe.
    fn version(&self, rules: &Rules) -> String {
        let body = rules.lines(self.shown.unwrap_or(self.body));
        match self.heading {
            Some(h) => format!("{}\n\n{body}", bold(h)),
            None => body,
        }
    }
}

#[cfg(test)]
/// Whether the heading differs from the one Shale would write (both as the caller read them, with the time already left out).
pub fn heading_is_odd(actual: &str, expected: &str) -> bool {
    actual.trim_end() != expected.trim_end()
}

/// What to do with one part that the update names (OWN-009, OWN-017).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// `N` is what Shale wrote last time, or what the source gave last time and the host has corrected since (the source value of the entry, #1408), or the part is
    /// the person's alone: the part stays as it is, edited or not, and so does its entry.
    Keep,
    /// The part gets this value and **no source value**, nothing changes in the text: it had no value and holds `N` already, or the source now gives what the note
    /// holds (its older version is forgotten, so that a later return of the source to the old text is an update, OWN-009).
    Adopt { value: String },
    /// The part becomes `N` with this value. `block`: the text of a block to write directly below the part, after the blocks there (the part as
    /// the person had it, or what they added below it), None when there is nothing of the person's to keep or the block is there already.
    Replace { value: String, block: Option<String> },
    /// The part had no value and differs from `N`: the note is copied whole first (OWN-019), then the part becomes `N`, with no block.
    ReplaceAfterCopy { value: String },
}

impl Decision {
    /// The entry the part `id` has after the write, given the one it had: a kept part keeps its entry whole (value and source value), any other gets the new value and no
    /// source value (the source's text is what was written now).
    pub fn entry(&self, id: &str, stored: Option<&Entry>) -> Option<Entry> {
        match self {
            Decision::Keep => stored.cloned(),
            Decision::Adopt { value } | Decision::Replace { value, .. } | Decision::ReplaceAfterCopy { value } => Some(Entry::new(id, value.as_str())),
        }
    }
}

/// The three ways (OWN-009) and the unknown state (OWN-017). `stored`: the entry of the part in the note's line, None when it has none. `new`: the
/// text of `N` as it is hashed (no heading). `blocks`: the texts of the blocks the part has, for the check that none is made twice.
///
/// Only the entry's **value** says whether the part is untouched (`hc == s.value`): its source value never does, so a text of the person's is never taken for Shale's
/// because the source once gave it. The source value only says "nothing new" (`hn`): the part stays whatever it holds, which writes nothing and loses nothing.
pub fn decide(stored: Option<&Entry>, current: &Current, new: &str, blocks: &[String], rules: &Rules) -> Decision {
    let hn = value(new);
    let hashed = current.hashed();
    let hc = value(&hashed);
    let Some(s) = stored else {
        return if hc == hn { Decision::Adopt { value: hn } } else { Decision::ReplaceAfterCopy { value: hn } };
    };
    if hn == s.value {
        return if s.source.is_some() { Decision::Adopt { value: hn } } else { Decision::Keep };
    }
    if s.source.as_deref() == Some(hn.as_str()) {
        return Decision::Keep;
    }
    if hc == s.value || hc == hn {
        return Decision::Replace { value: hn, block: None };
    }
    // the text Shale wrote, and below it what the person added: the part is updated as if untouched and only the added lines are kept (OWN-026)
    let kept = match added_after(&hashed, &s.value).filter(|_| !current.odd_heading) {
        Some(added) => rules.lines(&added),
        None => current.version(rules),
    };
    Decision::Replace { value: hn, block: (!has(blocks, &kept)).then_some(kept) }
}

/// What a deletion of the part does to the person's text (OWN-016).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deleted {
    /// A block to write below the part: the text the person added, or, when the part was edited or its state is unknown, the part as it was (it may hold
    /// the text of the deleted message, so the question says so). None: nothing of the person's.
    pub block: Option<String>,
    /// The person is asked whether to delete their text below the deleted message too: there is a new block or an old one.
    pub ask: bool,
}

/// The deletion of a part whose deleted form is `tombstone` (`*Message deleted*`). A part that is the tombstone already, with nothing of the person's
/// around it, has no block and no question. The text of the message does not stay in the note anywhere but in such a block, which waits for an answer.
pub fn on_delete(stored: Option<&str>, current: &Current, tombstone: &str, blocks: &[String], rules: &Rules) -> Deleted {
    let hashed = current.hashed();
    let (ht, hc) = (value(tombstone), value(&hashed));
    let block = if hc == ht || Some(hc.as_str()) == stored {
        None
    } else {
        // the text that Shale wrote below which the person added, whether it was the message or the tombstone already
        let added = stored.and_then(|s| added_after(&hashed, s)).or_else(|| added_after(&hashed, &ht)).filter(|_| !current.odd_heading);
        Some(added.map_or_else(|| current.version(rules), |a| rules.lines(&a)))
    };
    let block = block.filter(|b| !has(blocks, b));
    Deleted { ask: block.is_some() || !blocks.is_empty(), block }
}

/// What the line gets for one part when a write is done (OWN-017): `known` is the entry the part has after the decision (or had, when it was not named),
/// `of_text` the value of its text now.
#[derive(Clone, Debug)]
pub struct Settle {
    pub id: String,
    pub known: Option<Entry>,
    pub of_text: String,
}

/// The entries of the new line. A part with a value keeps it. A part of unknown state **that this write did not name** gets no entry and stays unknown,
/// unless the note was copied whole in this same write: then its text is in the copy and it takes the value of its text. So the person's edit in a part that
/// nobody looked at is never taken for Shale's text.
pub fn settle(parts: &[Settle], copied: bool) -> Vec<Entry> {
    parts.iter().filter_map(|p| p.known.clone().map(|e| Entry { id: p.id.clone(), ..e }).or_else(|| copied.then(|| Entry::new(p.id.clone(), p.of_text.clone())))).collect()
}

/// Whether any decision needs the whole-note copy before the write.
pub fn needs_copy(decisions: &[Decision]) -> bool {
    decisions.iter().any(|d| matches!(d, Decision::ReplaceAfterCopy { .. }))
}

/// The entries of a note that a matching legacy hash proves unedited (OWN-017 a): every part has the value of its text as it is.
pub fn entries_of(parts: &[(String, String)]) -> Vec<Entry> {
    parts.iter().map(|(id, text)| Entry::new(id.clone(), value(text))).collect()
}

#[cfg(test)]
/// Whether two texts are the same part text for the update.
pub fn same(a: &str, b: &str) -> bool {
    super::canon::canonical(a) == super::canon::canonical(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules<'static> {
        Rules { is_structure: &|l| l.starts_with("#### "), cut_id: &|l| l.strip_suffix(" ^m-0123456789abcdef").unwrap_or(l).to_string() }
    }

    /// The entry of a part whose text Shale wrote last.
    fn ent(text: &str) -> Entry {
        Entry::new("p", value(text))
    }

    fn cur(body: &str) -> Current<'_> {
        Current { body, shown: None, heading: Some("## 3. Max, 2026-10-14 08:00"), odd_heading: false }
    }

    // spec: OWN-009
    #[test]
    fn own_009_the_three_cases() {
        let (wrote, newer) = ("Hello\n\nWorld", "Hello\n\nWorld 2");
        let s = ent(wrote);
        // (a) the source says nothing new: the part stays, edited or not
        assert_eq!(decide(Some(&s), &cur("something else entirely"), wrote, &[], &rules()), Decision::Keep);
        // (b) untouched: replaced, no block; and a part that already is the new version gets its value
        assert_eq!(decide(Some(&s), &cur(wrote), newer, &[], &rules()), Decision::Replace { value: value(newer), block: None });
        assert_eq!(decide(Some(&s), &cur(newer), newer, &[], &rules()), Decision::Replace { value: value(newer), block: None });
        // (c) edited: the new version and the person's, whole, below it; the heading is a bold line
        let d = decide(Some(&s), &cur("Hello, I changed this\n\nWorld ^m-0123456789abcdef"), newer, &[], &rules());
        assert_eq!(d, Decision::Replace { value: value(newer), block: Some("**3. Max, 2026-10-14 08:00**\n\nHello, I changed this\n\nWorld".into()) });
        assert_eq!(d.entry("p", Some(&s)), Some(ent(newer)));
        let with_source = Entry { source: Some("0123456789abcdef".into()), ..ent("x") };
        assert_eq!(Decision::Keep.entry("p", Some(&with_source)), Some(with_source), "a kept part keeps its entry whole");
    }

    // spec: OWN-009
    #[test]
    fn own_009_a_second_run_makes_no_second_block_and_the_same_version_is_not_added_twice() {
        let (wrote, newer) = ("a", "b");
        let edited = cur("a edited");
        let Decision::Replace { block: Some(b), .. } = decide(Some(&ent(wrote)), &edited, newer, &[], &rules()) else { panic!("a block") };
        // the second run: the part is `newer` with its value, `N` is the same: nothing
        assert_eq!(decide(Some(&ent(newer)), &cur(newer), newer, std::slice::from_ref(&b), &rules()), Decision::Keep);
        // the person edits the part again to the same text: no block twice
        let again = decide(Some(&ent(newer)), &cur("a edited"), "c", std::slice::from_ref(&b), &rules());
        assert_eq!(again, Decision::Replace { value: value("c"), block: None });
        // to another text: a further block
        assert!(matches!(decide(Some(&ent(newer)), &cur("other"), "c", &[b], &rules()), Decision::Replace { block: Some(_), .. }));
    }

    // spec: OWN-009, OWN-013
    #[test]
    fn own_013_the_source_value_means_nothing_new_and_never_means_untouched() {
        let (old, new) = ("see [[Old]]", "see [[New]]");
        let corrected = Entry { source: Some(value(old)), ..ent(new) };
        // the source sends the text it sent before the host corrected the link: nothing new, edited or not; nothing is written and the entry stays whole
        assert_eq!(decide(Some(&corrected), &cur(new), old, &[], &rules()), Decision::Keep);
        assert_eq!(decide(Some(&corrected), &cur("my words, see [[New]]"), old, &[], &rules()), Decision::Keep);
        assert_eq!(Decision::Keep.entry("p", Some(&corrected)), Some(corrected.clone()));
        // the source gives what the note holds: only its older value is forgotten
        let adopt = decide(Some(&corrected), &cur(new), new, &[], &rules());
        assert_eq!(adopt, Decision::Adopt { value: value(new) });
        let adopted = adopt.entry("p", Some(&corrected)).unwrap();
        assert_eq!(adopted, ent(new));
        // ... so that a later return of the source to the old text is a real update
        assert_eq!(decide(Some(&adopted), &cur(new), old, &[], &rules()), Decision::Replace { value: value(old), block: None });
        // another text of the source replaces an untouched part with no source value, and the person's version of an edited one goes into a block
        let replaced = decide(Some(&corrected), &cur(new), "something else", &[], &rules());
        assert_eq!(replaced.entry("p", Some(&corrected)), Some(ent("something else")));
        assert!(matches!(decide(Some(&corrected), &cur("my words, see [[New]]"), "something else", &[], &rules()), Decision::Replace { block: Some(_), .. }));
        // a text of the person that has the value of the source is no untouched part: it is their edit
        assert!(matches!(decide(Some(&corrected), &cur(old), "something else", &[], &rules()), Decision::Replace { block: Some(_), .. }));
    }

    // spec: OWN-026
    #[test]
    fn own_026_text_added_below_does_not_drag_the_old_message_along() {
        let wrote = "The message\n\nsecond paragraph";
        let s = ent(wrote);
        let c = cur("The message\n\nsecond paragraph\n\nmy comment ^m-0123456789abcdef\n#### 10:00 · Pasted");
        let d = decide(Some(&s), &c, "The message, edited at the source", &[], &rules());
        assert_eq!(d, Decision::Replace { value: value("The message, edited at the source"), block: Some("my comment\n\\#### 10:00 · Pasted".into()) });
        // text in front is an edit of the part
        let front = decide(Some(&s), &cur("my comment\nThe message\n\nsecond paragraph"), "x", &[], &rules());
        let Decision::Replace { block: Some(b), .. } = front else { panic!("a block") };
        assert!(b.contains("The message") && b.contains("my comment") && b.starts_with("**3."));
        // and an odd heading makes it an edit even when the body is as it was
        let odd = Current { body: wrote, shown: None, heading: Some("## 3. Someone else"), odd_heading: true };
        let Decision::Replace { block: Some(b), .. } = decide(Some(&s), &odd, "x", &[], &rules()) else { panic!("a block") };
        assert!(b.starts_with("**3. Someone else**"));
    }

    // spec: OWN-004
    #[test]
    fn own_004_an_edited_heading_counts_and_the_time_zone_does_not() {
        assert!(!heading_is_odd("## 3. Max, 08:00  ", "## 3. Max, 08:00"));
        assert!(heading_is_odd("## 3. Max (my note), 08:00", "## 3. Max, 08:00"));
        let s = ent("text");
        let odd = Current { body: "text", shown: None, heading: Some("## 3. Max (mine)"), odd_heading: true };
        assert_eq!(decide(Some(&s), &odd, "text", &[], &rules()), Decision::Keep, "nothing new at the source: the person's heading stays");
        assert!(matches!(decide(Some(&s), &odd, "new text", &[], &rules()), Decision::Replace { block: Some(_), .. }));
        let plain = Current { body: "text", shown: None, heading: Some("## 3. Max"), odd_heading: false };
        assert_eq!(decide(Some(&s), &plain, "new text", &[], &rules()), Decision::Replace { value: value("new text"), block: None });
    }

    // spec: OWN-017
    #[test]
    fn own_017_unknown_state_copies_once_and_only_when_a_part_would_change() {
        // no value: the text equals N: adopted, no copy
        let same_text = decide(None, &cur("same"), "same", &[], &rules());
        assert_eq!(same_text, Decision::Adopt { value: value("same") });
        // no value, a change: copy first, then replace with no block
        let changed = decide(None, &cur("old"), "new", &[], &rules());
        assert_eq!(changed, Decision::ReplaceAfterCopy { value: value("new") });
        assert!(needs_copy(&[same_text.clone(), changed]) && !needs_copy(&[same_text, Decision::Keep]));
        // a part of unknown state that the write did not name gets no entry, unless the note was copied in this write
        let parts = vec![Settle { id: "a".into(), known: Some(Entry::new("a", value("new"))), of_text: value("new") }, Settle { id: "b".into(), known: None, of_text: value("the person's edit") }];
        assert_eq!(settle(&parts, false).iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["a"]);
        assert_eq!(settle(&parts, true).iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        // the edit that was not looked at is later an edit, not Shale's text
        let b = parts[1].known.as_ref();
        assert!(matches!(decide(b, &cur("the person's edit"), "n", &[], &rules()), Decision::ReplaceAfterCopy { .. }));
        // a matching legacy hash proves every part unedited (OWN-017 a)
        let e = entries_of(&[("s:1".into(), "x".into()), ("s:2".into(), "y".into())]);
        assert_eq!(e.iter().map(|e| e.value.clone()).collect::<Vec<_>>(), [value("x"), value("y")]);
        assert!(same("a \n", "\na"));
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_deletion_keeps_what_the_person_wrote_in_a_block_and_asks() {
        let tomb = "*Message deleted*";
        let s = value("secret text");
        // untouched: nothing of the person's, no question
        assert_eq!(on_delete(Some(&s), &cur("secret text"), tomb, &[], &rules()), Deleted { block: None, ask: false });
        // text added below the message: only that is kept
        let d = on_delete(Some(&s), &cur("secret text\n\nmy comment"), tomb, &[], &rules());
        assert_eq!(d, Deleted { block: Some("my comment".into()), ask: true });
        // the message was edited, or its state is unknown: the whole part is the block, and the question says it may hold the text
        let edited = on_delete(Some(&s), &cur("secret text, mine"), tomb, &[], &rules());
        assert!(edited.ask && edited.block.as_deref().is_some_and(|b| b.contains("secret text, mine")));
        assert!(on_delete(None, &cur("whatever"), tomb, &[], &rules()).ask);
        // the tombstone already: nothing; the tombstone with something below it (a merge from another device): that is kept
        assert_eq!(on_delete(None, &cur(tomb), tomb, &[], &rules()), Deleted { block: None, ask: false });
        assert_eq!(on_delete(None, &cur("*Message deleted*\ncomment from the other device"), tomb, &[], &rules()), Deleted { block: Some("comment from the other device".into()), ask: true });
        // a block that is there asks again until it is answered, and the same text is not added twice
        let again = on_delete(Some(&value(tomb)), &cur(tomb), tomb, &["my comment".to_string()], &rules());
        assert_eq!(again, Deleted { block: None, ask: true });
    }
}
