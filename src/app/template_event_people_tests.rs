//! The lines of the people in "Update from event" (TPL-088, #1215) as a pure function of the note: where a new person goes, what a dropped person's
//! line becomes, and what is never touched.

use super::template_event_people::{apply, Edits, Removal};

const WORD: &str = "removed from the event";

fn added(lines: &[&str]) -> Edits {
    Edits { added: lines.iter().map(|l| l.to_string()).collect(), ..Default::default() }
}

fn dropped(who: &str, how: Removal) -> Edits {
    Edits { removed: vec![(who.to_string(), how)], ..Default::default() }
}

// spec: TPL-088
#[test]
fn tpl_088_a_person_added_is_a_line_with_the_status_at_the_end_of_the_attendee_list() {
    let note = "---\nevent: u\n---\n## Attendees\n\n- [[Jane]] (accepted)\n- Hand written\n\n## Notes\n\n- Jane is not an attendee line here\n";
    let want = "---\nevent: u\n---\n## Attendees\n\n- [[Jane]] (accepted)\n- Hand written\n- [[Carl Jones]] (tentative)\n\n## Notes\n\n- Jane is not an attendee line here\n";
    assert_eq!(apply(note, &added(&["[[Carl Jones]] (tentative)"]), WORD), want);
    // two people, in the order given
    let two = apply("## Attendees\n\n- A (accepted)\n", &added(&["B (accepted)", "C (declined)"]), WORD);
    assert_eq!(two, "## Attendees\n\n- A (accepted)\n- B (accepted)\n- C (declined)\n");
}

// spec: TPL-088
#[test]
fn tpl_088_without_a_list_the_line_goes_under_the_heading_then_into_the_callout_then_the_property_then_a_new_heading() {
    let new = &added(&["Carl (accepted)"]);
    assert_eq!(apply("## Attendees\n\n## Notes\n", new, WORD), "## Attendees\n\n- Carl (accepted)\n\n## Notes\n", "an empty list under the heading");
    assert_eq!(apply("# T\n\n> [!info] Attendees\n\nText\n", new, WORD), "# T\n\n> [!info] Attendees\n> - Carl (accepted)\n\nText\n", "a callout titled so");
    assert_eq!(apply("---\nattendees:\n  - Jane\n---\nBody\n", new, WORD), "---\nattendees:\n  - Jane\n  - Carl (accepted)\n---\nBody\n", "an item of the property");
    assert_eq!(apply("Body\n", new, WORD), "Body\n\n## Attendees\n\n- Carl (accepted)\n", "a new heading at the end");
    assert_eq!(apply("> [!info] Teilnehmer\n> - Jane (accepted)\n", new, WORD), "> [!info] Teilnehmer\n> - Jane (accepted)\n> - Carl (accepted)\n", "the list of a callout keeps its quote marks");
}

// spec: TPL-088
#[test]
fn tpl_088_a_dropped_person_is_struck_through_or_removed_or_kept() {
    let note = "## Attendees\n\n- [[Jane]] (accepted)\n- Bob (declined)\n- Eve\n";
    assert_eq!(apply(note, &dropped("Bob", Removal::Strike), WORD), "## Attendees\n\n- [[Jane]] (accepted)\n- ~~Bob (declined)~~ (removed from the event)\n- Eve\n");
    assert_eq!(apply(note, &dropped("Bob", Removal::Remove), WORD), "## Attendees\n\n- [[Jane]] (accepted)\n- Eve\n");
    assert_eq!(apply(note, &dropped("Bob", Removal::Keep), WORD), note);
    assert_eq!(apply(note, &dropped("Eve", Removal::Strike), WORD), "## Attendees\n\n- [[Jane]] (accepted)\n- Bob (declined)\n- ~~Eve~~ (removed from the event)\n", "a name with no reply");
    let struck = apply(note, &dropped("Bob", Removal::Strike), WORD);
    assert_eq!(apply(&struck, &dropped("Bob", Removal::Strike), WORD), struck, "a line that is struck already is not found again");
}

// spec: TPL-088
#[test]
fn tpl_088_a_hand_written_line_is_never_touched() {
    let note = "## Attendees\n\n- Bob likes tea\n- Bob (declined) and his dog\n- Bob (declined)\n\n## Notes\n\n- Bob (declined)\n";
    let out = apply(note, &dropped("Bob", Removal::Strike), WORD);
    assert_eq!(
        out, "## Attendees\n\n- Bob likes tea\n- Bob (declined) and his dog\n- ~~Bob (declined)~~ (removed from the event)\n\n## Notes\n\n- Bob (declined)\n",
        "only the line that is the person and the reply, and only under the attendees"
    );
    let none = apply("## Attendees\n\n- Bob likes tea\n", &dropped("Bob", Removal::Remove), WORD);
    assert_eq!(none, "## Attendees\n\n- Bob likes tea\n");
}

// spec: TPL-088
#[test]
fn tpl_088_a_changed_reply_updates_the_status_of_the_line_without_a_question() {
    let note = "## Attendees\n\n- [[Jane]] (accepted)\n- [[Jane]] (my friend)\n";
    let edits = Edits { replied: vec![("[[Jane]]".to_string(), vec!["accepted".to_string()], "declined".to_string())], ..Default::default() };
    assert_eq!(apply(note, &edits, WORD), "## Attendees\n\n- [[Jane]] (declined)\n- [[Jane]] (my friend)\n");
    let other = Edits { replied: vec![("[[Jane]]".to_string(), vec!["zugesagt".to_string()], "declined".to_string())], ..Default::default() };
    assert_eq!(apply("## Attendees\n\n- [[Jane]] (my friend)\n", &other, WORD), "## Attendees\n\n- [[Jane]] (my friend)\n", "a status the person rewrote is left alone");
}

// spec: TPL-088
#[test]
fn tpl_088_a_dropped_person_with_no_line_of_the_event_in_the_note_is_not_found() {
    use super::template_event_people::line_exists;
    let note = "## Attendees\n\n- [[Jane]] (my friend)\n- Bob likes tea\n- ~~Eve (declined)~~ (removed from the event)\n\n## Notes\n\n- Cy (accepted)\n";
    assert!(line_exists(note, "[[Jane]]"), "a line with the person and something in parentheses is found, however it reads");
    assert!(!line_exists(note, "Bob"), "a line that says more is the person's own");
    assert!(!line_exists(note, "Eve"), "a struck line is not found again");
    assert!(!line_exists(note, "Cy"), "not under the attendees");
    assert!(!line_exists(note, "Dan"), "no line at all");
}
