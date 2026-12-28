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

// spec: TPL-088, TPL-107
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

// spec: TPL-088
#[test]
fn tpl_088_a_person_added_to_a_list_of_tick_boxes_gets_an_open_box() {
    let new = &added(&["Carl (accepted)"]);
    for (note, want) in [
        ("## Attendees\n\n- [x] Jane (accepted)\n", "## Attendees\n\n- [x] Jane (accepted)\n- [ ] Carl (accepted)\n"),
        ("## Attendees\n\n- [ ] Jane (accepted)\n- Hand written\n", "## Attendees\n\n- [ ] Jane (accepted)\n- Hand written\n- [ ] Carl (accepted)\n"),
        ("> [!info] Attendees\n> - [/] Jane\n", "> [!info] Attendees\n> - [/] Jane\n> - [ ] Carl (accepted)\n"),
        ("## Attendees\r\n\r\n1. [x] Jane\r\n", "## Attendees\r\n\r\n1. [x] Jane\r\n- [ ] Carl (accepted)\r\n"),
    ] {
        assert_eq!(apply(note, new, WORD), want);
    }
    let nested = "## Attendees\n\n- Jane\n  - [ ] bring cake\n";
    assert_eq!(apply(nested, new, WORD), "## Attendees\n\n- Jane\n  - [ ] bring cake\n  - Carl (accepted)\n", "a task below a person makes no list of boxes");
}

// spec: TPL-088
#[test]
fn tpl_088_a_dropped_person_on_a_tick_box_line_is_marked_and_the_box_stays() {
    use super::template_event_people::line_exists;
    for before in ["- [ ] ", "- [x] ", "- [-] ", "3. [X] ", "> - [x] ", "> 1) [ ] "] {
        let note = format!("## Attendees\n\n{before}Bob (declined)\n- [x] Eve\n");
        assert!(line_exists(&note, "Bob"), "{note:?}");
        let want = format!("## Attendees\n\n{before}~~Bob (declined)~~ (removed from the event)\n- [x] Eve\n");
        assert_eq!(apply(&note, &dropped("Bob", Removal::Strike), WORD), want);
        assert_eq!(apply(&note, &dropped("Bob", Removal::Remove), WORD), "## Attendees\n\n- [x] Eve\n");
        assert_eq!(apply(&note, &dropped("Bob", Removal::Keep), WORD), note);
    }
    let stamped = "## Attendees\n\n- [-] Bob (declined) ✅ 2026-12-14\n";
    assert_eq!(apply(stamped, &dropped("Bob", Removal::Strike), WORD), "## Attendees\n\n- [-] ~~Bob (declined)~~ (removed from the event) ✅ 2026-12-14\n");
    let own = "## Attendees\n\n- [x] Bob likes tea\n- [ ] Bob (declined) and his dog\n";
    assert_eq!(apply(own, &dropped("Bob", Removal::Strike), WORD), own);
}

// spec: TPL-088
#[test]
fn tpl_088_a_changed_reply_of_update_from_event_reaches_a_ticked_line() {
    let note = "## Attendees\n\n- [x] [[Jane]] (accepted)\n- [-] [[Jane]] (accepted) ✅ 2026-12-14\n";
    let edits = Edits { replied: vec![("[[Jane]]".to_string(), vec!["accepted".to_string()], "declined".to_string())], ..Default::default() };
    // one line per person is changed, as for a plain list: the first
    assert_eq!(apply(note, &edits, WORD), note.replacen("(accepted)", "(declined)", 1));
    let stamped = "## Attendees\n\n- [-] [[Jane]] (accepted) ✅ 2026-12-14\n";
    assert_eq!(apply(stamped, &edits, WORD), stamped.replace("(accepted)", "(declined)"));
}

// spec: TPL-106, LINK-087
#[test]
fn tpl_106_a_person_added_goes_into_the_attendee_list_box() {
    let new = &added(&["Carl (accepted)"]);
    let note = "> [!attendees]\n> - [x] Jane (accepted)\n\n## Attendees\n\n- Old\n";
    let want = "> [!attendees]\n> - [x] Jane (accepted)\n> - [ ] Carl (accepted)\n\n## Attendees\n\n- Old\n";
    assert_eq!(apply(note, new, WORD), want);
    assert_eq!(apply("> [!attendees]\n> - [ ] \n", new, WORD), "> [!attendees]\n> - [ ] Carl (accepted)\n");
}

// spec: TPL-088, EDIT-478
#[test]
fn edit_478_a_person_added_to_a_property_that_is_a_row_of_links_keeps_the_others_whole() {
    let note = "---\nevent: u\nattendees: [[Anna]], [[Ben|B]]\n---\nText\n";
    let out = apply(note, &added(&["[[Carl]]"]), WORD);
    assert_eq!(out, "---\nevent: u\nattendees: [\"[[Anna]]\", \"[[Ben|B]]\", \"[[Carl]]\"]\n---\nText\n");
}
