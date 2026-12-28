//! The attendee list (EDIT-467 to EDIT-472): which callouts are boxes, which lines count, where a person or a group goes and
//! what "Turn into attendee list" writes, all without a window.

use super::attendees::{self, presence};
use super::{custom, model, Kind};
use serde_json::{json, Value};

fn boxes(text: &str) -> Vec<model::Callout> {
    model::find(text).into_iter().filter(|c| c.kind == Kind::Attendees).collect()
}

fn counts(text: &str) -> Vec<(usize, usize)> {
    boxes(text).iter().map(|c| attendees::count(text, c)).collect()
}

/// `text` with `link` added to the box whose head is line `head`.
fn added(text: &str, head: usize, link: &str) -> Option<String> {
    let (at, lead) = attendees::person_place(text, head)?;
    Some(format!("{}{lead}{link}{}", &text[..at], &text[at..]))
}

// spec: EDIT-467
#[test]
fn edit_467_a_presence_line_is_an_open_or_ticked_box_of_a_bullet_and_nothing_else() {
    for (line, want) in [("- [ ] a", Some(false)), ("* [x] a", Some(true)), ("  + [X]", Some(true)), ("- [-] a", None), ("1. [x] a", None), ("- a", None), ("[x] a", None), ("- [x]a", None)] {
        assert_eq!(presence(line).map(|p| p.1), want, "{line}");
    }
}

// spec: EDIT-467, EDIT-470
#[test]
fn edit_470_two_boxes_count_their_own_lines_and_a_box_in_a_code_block_is_none() {
    let text = "> [!attendees]\n> - [x] [[A]]\n> - [ ] [[B]]\n\n> [!attendees] Guests\n> - [x] [[C]]\n\n```\n> [!attendees]\n> - [x] no\n```\n";
    assert_eq!(counts(text), [(1, 2), (1, 1)]);
    assert_eq!(counts("> [!attendees] Only a title\n"), [(0, 0)]);
}

// spec: EDIT-470, EDIT-474
#[test]
fn edit_470_an_empty_tick_line_is_nobody_and_is_not_counted() {
    assert_eq!(counts("> [!attendees]\n> - [ ] \n"), [(0, 0)], "a new box says no count");
    assert_eq!(counts("> [!attendees]\r\n> - [x] [[A]]\r\n> - [ ] \r\n> - [x]\r\n> - [ ] A guest\r\n"), [(1, 2)]);
}

// spec: EDIT-470
#[test]
fn edit_470_a_quote_or_callout_inside_a_box_does_not_count_and_a_group_inside_does() {
    let text = "> [!attendees]\n> - [ ] [[A]]\n> > - [x] quoted\n> > [!note]\n> > - [x] in a note\n> > [!group] [[T]]\n> > - [x] [[B]]\n> - [x] [[C]]\n";
    assert_eq!(counts(text), [(2, 3)], "A, B of the group, C");
    let nested = "> [!note]\n> > [!attendees]\n> > - [x] [[A]]\n> - [x] a task of the note callout\n";
    assert_eq!(counts(nested), [(1, 1)]);
}

// spec: EDIT-468
#[test]
fn edit_468_a_person_goes_to_the_end_of_the_box_and_into_an_empty_line_of_it() {
    let at_end = "Text\n> [!attendees]\n> - [x] [[A]]";
    assert_eq!(added(at_end, 1, "[[B]]").unwrap(), format!("{at_end}\n> - [ ] [[B]]"), "no line break at the end");
    assert_eq!(added("> [!attendees]\r\n> - [ ] \r\n\r\nx\r\n", 0, "[[B]]").unwrap(), "> [!attendees]\r\n> - [ ] [[B]]\r\n\r\nx\r\n");
    assert_eq!(added("> [!attendees]\r\n> - [ ] [[A]]\r\n\r\nx\r\n", 0, "[[B]]").unwrap(), "> [!attendees]\r\n> - [ ] [[A]]\r\n> - [ ] [[B]]\r\n\r\nx\r\n", "a new line ends as the note's lines do");
    assert_eq!(added("> [!attendees]\n", 0, "[[B]]").unwrap(), "> [!attendees]\n> - [ ] [[B]]\n", "a title alone");
    assert_eq!(added("> [!note]\n> > [!attendees]\n> > - [ ] [[A]]\n", 1, "[[B]]").unwrap(), "> [!note]\n> > [!attendees]\n> > - [ ] [[A]]\n> > - [ ] [[B]]\n");
    assert_eq!(added("> [!note]\n> - [ ] [[A]]\n", 0, "[[B]]"), None, "not an attendee list");
    assert_eq!(added("> [!attendees]\n> ```\n> open\n", 0, "[[B]]"), None, "the line would be code");
}

// spec: EDIT-468
#[test]
fn edit_468_a_place_that_moved_takes_no_person() {
    let text = "> [!attendees]\n> - [ ] [[A]]\n";
    let (at, lead) = attendees::person_place(text, 0).unwrap();
    assert!(attendees::takes_person(text, at, &lead));
    assert!(!attendees::takes_person(&format!("new line\n{text}"), at, &lead));
    assert!(!attendees::takes_person("> [!note]\n> - [ ] [[A]]\n", at, &lead));
}

// spec: PPL-042, EDIT-469
#[test]
fn edit_469_a_group_goes_into_the_box_as_a_quote_with_open_ticks_and_leaves_the_lines_written_by_hand() {
    let block = "> [!group] [[T]]\n> - [[A]]\n> - [[B]]";
    let text = "> [!attendees]\n> - [x] [[Hand]]\n> - [ ] \n\nafter\n";
    let head = attendees::box_at(text, text.find("Hand").unwrap()).unwrap();
    let (range, new) = attendees::group_place(text, head, block).unwrap();
    let mut out = text.to_string();
    out.replace_range(range, &new);
    assert_eq!(out, "> [!attendees]\n> - [x] [[Hand]]\n> > [!group] [[T]]\n> > - [ ] [[A]]\n> > - [ ] [[B]]\n\nafter\n");
    assert_eq!(counts(&out), [(1, 3)]);
    assert_eq!(attendees::box_at("plain\n", 2), None);
}

// spec: EDIT-471
#[test]
fn edit_471_turning_a_list_into_a_box_keeps_every_byte_of_its_lines() {
    let names = vec!["attendees".to_string()];
    let text = "## Attendees\r\n\r\n- [x] [[A|Al]]  \r\n  - brings cake\r\n- [ ] Bo\r\n\r\nNotes\r\n";
    let (range, new) = attendees::wrap(text, 2, &names, "attendees").unwrap();
    let mut out = text.to_string();
    out.replace_range(range, &new);
    assert_eq!(out, "## Attendees\r\n\r\n> [!attendees]\r\n> - [x] [[A|Al]]  \r\n>   - brings cake\r\n> - [ ] Bo\r\n\r\nNotes\r\n");
    assert_eq!(attendees::wrap(&out, 3, &names, "attendees"), None, "it is in a box already");
    assert_eq!(attendees::wrap("## Tasks\n\n- [ ] [[A]]\n", 2, &names, "attendees"), None, "another heading");
    assert_eq!(attendees::wrap("## Attendees\n\n- [ ] no link\n", 2, &names, "attendees"), None);
}

// spec: CFG-097, EDIT-472
#[test]
fn cfg_097_the_words_are_checked_and_a_damaged_setting_gives_none() {
    let own = |v: Value| attendees::words_of(&v);
    for damaged in [json!("presence"), json!(3), json!({"a": "b"}), Value::Null] {
        assert!(own(damaged).is_empty());
    }
    let words = own(json!(["Presence", 7, " anwesend ", "note", "presence", "two words", "carousel", "attendees", "idea"]));
    let custom_types = [custom::CustomType { name: "idea".into(), colour: "#ff8800".into(), icon: "tip".into(), aliases: vec![] }];
    let checked = attendees::check(&words, &custom_types);
    assert_eq!(checked.words, ["presence", "anwesend"]);
    assert_eq!(checked.problems.len(), 6, "{:?}", checked.problems);
}

// spec: CFG-097, EDIT-472
#[test]
fn edit_472_an_own_word_makes_a_box_and_removing_it_makes_an_ordinary_callout() {
    let text = "> [!Presence]\n> - [x] [[A]]\n";
    assert!(boxes(text).is_empty());
    attendees::set(&json!(["presence"]), &json!("Presence"), &[]);
    assert_eq!(counts(text), [(1, 1)]);
    assert_eq!(attendees::write_word(), "presence");
    assert_eq!(attendees::words(), ["presence", "attendees"]);
    attendees::set(&json!(["presence"]), &json!("gone"), &[]);
    assert_eq!(attendees::write_word(), "attendees", "a word to write that is not there goes back");
    attendees::set(&Value::Null, &Value::Null, &[]);
    assert!(boxes(text).is_empty() && attendees::is_word("ATTENDEES"));
}

// spec: EDIT-467, CFG-097
#[test]
fn edit_467_the_command_writes_the_vaults_word_with_an_empty_line_for_the_person() {
    crate::callout::attendees::set(&serde_json::json!(["presence"]), &serde_json::json!("presence"), &[]);
    let (out, sel) = crate::format::apply(crate::format::Cmd::Attendees, "text\n", 4..4).unwrap();
    crate::callout::attendees::set(&serde_json::Value::Null, &serde_json::Value::Null, &[]);
    assert_eq!(out, "text\n\n> [!presence]\n> - [ ] \n");
    assert_eq!(&out[..sel.start], "text\n\n> [!presence]\n> - [ ] ");
    assert_eq!(crate::format::apply(crate::format::Cmd::Attendees, "", 0..0).unwrap().0, "> [!attendees]\n> - [ ] \n");
}

/// `enter` at the place of `|` in `marked`: the new text with `|` at the cursor.
fn entered(marked: &str) -> Option<String> {
    let at = marked.find('|').unwrap();
    let text = marked.replacen('|', "", 1);
    let (new, cursor) = attendees::enter(&text, at)?;
    Some(format!("{}|{}", &new[..cursor], &new[cursor..]))
}

// spec: EDIT-474, CFG-097
#[test]
fn edit_474_enter_at_the_end_of_a_title_with_no_line_writes_the_first_tick_line() {
    for (from, to) in [
        ("> [!attendees]|", "> [!attendees]\n> - [ ] |"),
        ("> [!attendees] Board|\n\ntext\n", "> [!attendees] Board\n> - [ ] |\n\ntext\n"),
        (">[!Attendees]|", ">[!Attendees]\n> - [ ] |"),
        ("> [!attendees]|\r\n\r\ntext\r\n", "> [!attendees]\r\n> - [ ] |\r\n\r\ntext\r\n"),
        ("> [!note]\n> > [!attendees]|\n> after\n", "> [!note]\n> > [!attendees]\n> > - [ ] |\n> after\n"),
    ] {
        assert_eq!(entered(from).as_deref(), Some(to), "{from:?}");
    }
    for plain in ["> [!attendees]|\n> - [ ] [[A]]\n", "> [!note]|", "> [!attendees] Bo|ard", "```\n> [!attendees]|\n```\n", "> [!presence]|", "text|"] {
        assert_eq!(entered(plain), None, "{plain:?}");
    }
    attendees::set(&json!(["presence"]), &json!("presence"), &[]);
    let own = entered("> [!presence]|");
    attendees::set(&Value::Null, &Value::Null, &[]);
    assert_eq!(own.as_deref(), Some("> [!presence]\n> - [ ] |"), "the vault's own word");
}

// spec: EDIT-474
#[test]
fn edit_474_enter_on_a_presence_line_writes_an_open_one_below() {
    for (from, to) in [
        ("> [!attendees]\n> - [ ] [[A]]|", "> [!attendees]\n> - [ ] [[A]]\n> - [ ] |"),
        ("> [!attendees]\n> - [x] [[A]]|\n> - [ ] [[B]]\n", "> [!attendees]\n> - [x] [[A]]\n> - [ ] |\n> - [ ] [[B]]\n"),
        ("> [!attendees]\r\n> - [x] [[A]]|\r\n\r\nafter\r\n", "> [!attendees]\r\n> - [x] [[A]]\r\n> - [ ] |\r\n\r\nafter\r\n"),
        ("> [!attendees]\n> * [ ] Ann| and Bo", "> [!attendees]\n> * [ ] Ann\n> * [ ] |and Bo"),
        ("> [!attendees]\n>   - [ ] deeper|", "> [!attendees]\n>   - [ ] deeper\n>   - [ ] |"),
        ("> [!attendees]\n> > [!group] [[T]]\n> > - [x] [[A]]|\n", "> [!attendees]\n> > [!group] [[T]]\n> > - [x] [[A]]\n> > - [ ] |\n"),
    ] {
        assert_eq!(entered(from).as_deref(), Some(to), "{from:?}");
    }
    for plain in ["> [!note]\n> - [ ] a|", "- [ ] a|", "> [!attendees]\n> - [| ] a", "> [!attendees]\n> a word|", "> [!attendees]\n> > - [ ] quoted|"] {
        assert_eq!(entered(plain), None, "{plain:?}");
    }
}

// spec: EDIT-474
#[test]
fn edit_474_enter_on_an_empty_tick_line_at_the_end_leaves_the_box() {
    for (from, to) in [
        ("> [!attendees]\n> - [ ] [[A]]\n> - [ ] |", "> [!attendees]\n> - [ ] [[A]]\n|"),
        ("> [!attendees]\r\n> - [ ] |\r\n\r\nafter\r\n", "> [!attendees]\r\n|\r\n\r\nafter\r\n"),
        ("> [!note]\n> > [!attendees]\n> > - [ ] |\n> after\n", "> [!note]\n> > [!attendees]\n> |\n> after\n"),
    ] {
        assert_eq!(entered(from).as_deref(), Some(to), "{from:?}");
    }
    assert_eq!(entered("> [!attendees]\n> - [ ] |\n> - [ ] [[B]]\n"), None, "in the middle of the box it is the plain break");
}

// spec: EDIT-475
#[test]
fn edit_475_only_plain_text_at_the_end_of_a_presence_line_is_typed_for_the_list() {
    let typed = |marked: &str| attendees::typed_at(&marked.replacen('|', "", 1), marked.find('|').unwrap()).map(|t| t.text);
    assert_eq!(typed("> [!attendees]\n> - [ ] |").as_deref(), Some(""));
    assert_eq!(typed("> [!attendees]\r\n> - [x] An Ro|\r\n").as_deref(), Some("An Ro"));
    for none in [
        "> [!attendees]\n> - [ ] [[A]] x|",
        "> [!attendees]\n> - [ ] [[A|",
        "> [!attendees]\n> - [ ] @ke|",
        "> [!attendees]\n> - [ ] #ta|",
        "> [!attendees]\n> - [ ] !|",
        "> [!attendees]\n> - [ ] An| Ro",
        "> [!note]\n> - [ ] An|",
        "- [ ] An|",
    ] {
        assert_eq!(typed(none), None, "{none:?}");
    }
}

// spec: EDIT-475
#[test]
fn edit_475_the_people_of_a_box_are_the_links_of_its_tick_lines() {
    let text = "> [!attendees]\r\n> - [x] [[A]] and [[B|Bee]]\r\n>   - [ ] [[Sub]]\r\n> - [ ] [[C#h]]\r\n> a [[Prose]]\r\n> > [!group] [[Team]]\r\n> > - [ ] [[G]]\r\n> > [!note]\r\n> > - [ ] [[Quoted]]\r\n\r\n> [!attendees]\r\n> - [ ] [[Other]]\r\n";
    assert_eq!(attendees::linked(text, 1, None), ["A", "B", "Sub", "C", "G"], "from a tick line: the group block counts, prose and other boxes not");
    assert_eq!(attendees::linked(text, 0, None), attendees::linked(text, 6, None), "the head and a line of the group are the same box");
    assert_eq!(attendees::linked(text, 3, Some(3)), ["A", "B", "Sub", "G"], "without the line the cursor is on");
    assert_eq!(attendees::linked(text, 11, None), ["Other"]);
    assert!(attendees::linked(text, 9, None).is_empty(), "no box there");
}
