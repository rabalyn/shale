//! The registry of the note types and how a note is recognised (LINK-060, LINK-061, EXT-157, EXT-158).

use super::*;
use crate::vault::FileKind;
use shale_source_protocol::NoteTypeDecl;

fn decl(id: &str, value: &str, colour: &str) -> NoteTypeDecl {
    NoteTypeDecl { id: id.into(), name: format!("Name of {id}"), value: value.into(), colour: colour.into() }
}

fn zammad() -> Vec<NoteTypeDecl> {
    vec![decl("ticket", "zammad-ticket", "blue"), decl("contact", "zammad-contact", "orange")]
}

fn text(ty: &str) -> String {
    format!("---\ntype: {ty}\ncreated: 2026-11-01\n---\n# A note\n")
}

// spec: LINK-060
#[test]
fn link_060_shales_own_types_are_listed_with_other_last_and_each_has_its_own_slot() {
    let r = Registry::new(&[]);
    let ids: Vec<&str> = r.list().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["note", "drawing", "board", "person", "mail", "event", "clipping", "chat", "missing", "other"]);
    let mut slots: Vec<usize> = r.list().iter().map(|t| t.slot).collect();
    slots.sort_unstable();
    assert_eq!(slots, (0..10).collect::<Vec<_>>(), "ten types, ten slots of the palette");
    assert!(r.list().iter().all(|t| t.addon.is_none() && !t.name.is_empty()));
    assert!(r.problems().is_empty());
}

// spec: LINK-060
#[test]
fn link_060_a_note_is_recognised_by_its_file_the_graph_or_its_type_property() {
    let r = Registry::new(&[]);
    let by = |kind, missing, value: Option<&str>| r.classify(kind, missing, value).to_string();
    assert_eq!(by(FileKind::Note, false, None), "note");
    assert_eq!(by(FileKind::Note, false, Some("note")), "note");
    assert_eq!(by(FileKind::Drawing, false, None), "drawing");
    assert_eq!(by(FileKind::Drawing, false, Some("person")), "drawing", "the file wins");
    assert_eq!(by(FileKind::Note, true, None), "missing");
    assert_eq!(by(FileKind::Note, false, Some("board")), "board");
    assert_eq!(by(FileKind::Note, false, Some("person")), "person");
    assert_eq!(by(FileKind::Note, false, Some("contact")), "person");
    assert_eq!(by(FileKind::Note, false, Some("email")), "mail");
    assert_eq!(by(FileKind::Note, false, Some("event")), "event");
    assert_eq!(by(FileKind::Note, false, Some("web-clip")), "clipping");
    assert_eq!(by(FileKind::Note, false, Some("social-post")), "clipping");
    for chat in ["chat-archive", "chat-messages", "chat-thread"] {
        assert_eq!(by(FileKind::Note, false, Some(chat)), "chat");
    }
    assert_eq!(by(FileKind::Note, false, Some("recipe")), "other", "a type nobody declared");
    assert_eq!(by(FileKind::Text, false, None), "other", "a file that is no note");
}

// spec: LINK-060
#[test]
fn link_060_the_type_value_is_read_from_the_front_matter_in_lower_case_without_quotes() {
    assert_eq!(type_value(&text("person")).as_deref(), Some("person"));
    assert_eq!(type_value(&text("\"Zammad-Ticket\"")).as_deref(), Some("zammad-ticket"));
    assert_eq!(type_value(&text("'Email'")).as_deref(), Some("email"));
    assert_eq!(type_value("# no front matter\ntype: person\n"), None);
    assert_eq!(type_value("---\nname: x\n---\nbody\n"), None);
    assert_eq!(type_value("---\ntype:\n---\nbody\n"), None, "an empty value is none");
    let r = Registry::new(&[]);
    assert_eq!(r.classify(FileKind::Note, false, type_value(&text("email")).as_deref()), "mail");
    assert_eq!(r.classify(FileKind::Note, false, type_value("plain text").as_deref()), "note");
    assert_eq!(r.classify(FileKind::Note, false, None), "note");
}

// spec: LINK-061, EXT-157
#[test]
fn link_061_the_types_of_an_add_on_that_is_on_are_listed_after_shales_and_recognise_their_notes() {
    let decls = zammad();
    let r = Registry::new(&[("zammad", decls.as_slice())]);
    let ids: Vec<&str> = r.list().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(&ids[9..], ["zammad/ticket", "zammad/contact", "other"], "after the missing notes, before Other");
    let ticket = r.get("zammad/ticket").unwrap();
    assert_eq!((ticket.name.as_str(), ticket.slot, ticket.addon.as_deref()), ("Name of ticket", 0, Some("zammad")));
    assert_eq!(r.classify(FileKind::Note, false, Some("zammad-ticket")), "zammad/ticket");
    assert_eq!(r.classify(FileKind::Note, false, Some("zammad-contact")), "zammad/contact");
    assert!(r.problems().is_empty());
}

// spec: LINK-061
#[test]
fn link_061_the_notes_of_an_add_on_that_is_off_or_removed_fall_under_other_and_its_types_are_not_listed() {
    let off = Registry::new(&[]);
    assert!(off.get("zammad/ticket").is_none(), "not listed");
    assert_eq!(off.classify(FileKind::Note, false, Some("zammad-ticket")), "other");
    assert_eq!(off.list().last().map(|t| t.id.as_str()), Some("other"));
}

// spec: EXT-158
#[test]
fn ext_158_a_type_that_takes_over_one_of_shale_or_of_another_add_on_is_skipped_and_reported() {
    let theirs = vec![decl("person", "person", "blue"), decl("mine", "evil-mine", "blue"), decl("ok", "evil-ok", "green")];
    let first = vec![decl("page", "wiki-page", "green")];
    let second = vec![decl("page2", "wiki-page", "green")];
    let r = Registry::new(&[("evil", theirs.as_slice()), ("wiki", first.as_slice()), ("wiki", second.as_slice())]);
    assert_eq!(r.classify(FileKind::Note, false, Some("person")), "person", "Shale's type stays");
    assert!(r.get("evil/person").is_none() && r.get("evil/mine").is_some() && r.get("evil/ok").is_some());
    assert_eq!(r.classify(FileKind::Note, false, Some("wiki-page")), "wiki/page", "the first add-on keeps the value");
    assert!(r.get("wiki/page2").is_none());
    assert_eq!(r.problems().len(), 2, "{:?}", r.problems());
    assert!(r.problems()[0].starts_with("evil:") && r.problems()[1].starts_with("wiki:"), "{:?}", r.problems());
}

// spec: EXT-158
#[test]
fn ext_158_bad_input_is_skipped_and_never_listed() {
    let bad = vec![decl("a b", "x-a", "blue"), decl("c", "x-c", "#ff0000"), NoteTypeDecl { name: "x".repeat(300), ..decl("d", "x-d", "blue") }, decl("e", "x-e", "grey")];
    let r = Registry::new(&[("x", bad.as_slice())]);
    let added: Vec<&str> = r.list().iter().filter(|t| t.addon.is_some()).map(|t| t.id.as_str()).collect();
    assert_eq!(added, ["x/e"]);
    assert_eq!(r.problems().len(), 3);
    let many: Vec<NoteTypeDecl> = (0..40).map(|i| decl(&format!("t{i}"), &format!("x-t{i}"), "blue")).collect();
    let r = Registry::new(&[("x", many.as_slice())]);
    assert_eq!(r.list().iter().filter(|t| t.addon.is_some()).count(), 16, "at most 16 types of an add-on");
}

fn found(list: &[(&str, usize)]) -> Vec<(String, usize)> {
    list.iter().map(|(v, n)| (v.to_string(), *n)).collect()
}

// spec: LINK-067
#[test]
fn link_067_a_value_of_the_vault_is_a_type_of_its_own_with_a_stable_colour_slot_before_other() {
    let mut r = Registry::new(&[]);
    r.learn(&found(&[("person", 5), ("recipe", 3), ("trip", 1)]), &[]);
    let ids: Vec<&str> = r.list().iter().map(|t| t.id.as_str()).collect();
    assert_eq!(&ids[9..], ["value:recipe", "value:trip", "other"], "a value Shale knows is not added again; Other stays last");
    assert_eq!(r.get("value:recipe").map(|t| (t.name.as_str(), t.slot, t.dimmed)), Some(("recipe", value_slot("recipe"), false)));
    assert_eq!(r.classify(FileKind::Note, false, Some("recipe")), "value:recipe");
    // the slot depends on the value alone
    let mut other = Registry::new(&[]);
    other.learn(&found(&[("trip", 9), ("aaa", 1), ("recipe", 1)]), &[]);
    assert_eq!(other.get("value:recipe").map(|t| t.slot), r.get("value:recipe").map(|t| t.slot), "the colour does not move when other types come and go");
    assert!(value_slot("recipe") < 10);
}

// spec: LINK-067
#[test]
fn link_067_a_colour_chosen_for_a_value_wins_and_untyped_files_are_other() {
    use crate::note_types::colours::{set_chosen, TypeColour};
    let mut r = Registry::new(&[]);
    r.learn(&found(&[("recipe", 3)]), &[]);
    let p = crate::theme::palette();
    let mut chosen: Vec<TypeColour> = vec![];
    let scheme = r.colour("value:recipe", &chosen, &p);
    assert!(set_chosen(&mut chosen, "value:recipe", Some([1, 2, 3])));
    assert_eq!(r.colour("value:recipe", &chosen, &p), eframe::egui::Color32::from_rgb(1, 2, 3));
    assert_ne!(scheme, eframe::egui::Color32::from_rgb(1, 2, 3));
    assert_eq!(r.classify(FileKind::Other, false, None), "other", "a file that is no note and no drawing");
    assert_eq!(r.classify(FileKind::Note, false, None), "note");
    assert_eq!(r.classify(FileKind::Note, false, Some("never-seen")), "other", "a value that was not learned");
}

// spec: LINK-067
#[test]
fn link_067_a_value_of_an_add_on_that_is_off_is_listed_dimmed_under_its_name_and_not_as_other() {
    let decls = zammad();
    let mut r = Registry::new(&[]);
    r.learn(&found(&[("zammad-ticket", 4), ("recipe", 1)]), &[("zammad", decls.as_slice())]);
    let t = r.get("zammad/ticket").expect("listed under its own key");
    assert_eq!((t.name.as_str(), t.dimmed, t.addon.as_deref()), ("Name of ticket", true, Some("zammad")));
    assert_eq!(r.classify(FileKind::Note, false, Some("zammad-ticket")), "zammad/ticket");
    assert!(r.get("zammad/contact").is_none(), "a type none of the notes has is not listed");
    assert!(!r.get("value:recipe").unwrap().dimmed);
}

// spec: LINK-067
#[test]
fn link_067_the_values_are_cleaned_and_limited_and_counted_in_one_pass() {
    assert_eq!(type_value("---\ntype: \"re\u{7}cipe\"\n---\n").as_deref(), Some("recipe"), "control characters are dropped");
    let before = SCANS.with(|s| s.get());
    let long = "x".repeat(MAX_VALUE_CHARS + 1);
    let ok = "y".repeat(MAX_VALUE_CHARS);
    let mut values: Vec<String> = (0..MAX_VALUES + 50).map(|i| format!("t{i:03}")).collect();
    values.extend([long.clone(), ok.clone(), ok.clone()]);
    let list = count_values(values.into_iter());
    assert_eq!(SCANS.with(|s| s.get()), before + 1, "one pass");
    assert_eq!(list.len(), MAX_VALUES, "at most 200 values");
    assert!(list.iter().all(|(v, _)| v.chars().count() <= MAX_VALUE_CHARS) && !list.iter().any(|(v, _)| *v == long), "a long value is ignored");
    assert!(list.iter().any(|(v, n)| *v == ok && *n == 2), "the most frequent stay");
    assert!(list.windows(2).all(|w| w[0].0 < w[1].0), "in the order of the values");
}

// spec: LINK-060, DATA-026
#[test]
fn data_026_the_readers_of_the_type_see_it_in_a_text_that_starts_with_a_byte_order_mark() {
    let mark = |ty: &str| format!("\u{feff}{}", text(ty));
    // the break: take `without_mark` out of `type_value` (note_types.rs): each of the four readers below stops seeing the type
    assert_eq!(type_value(&mark("board")).as_deref(), Some("board"));
    assert!(crate::board::file::is_board(&mark("board")) && !crate::board::file::is_board(&mark("note")));
    assert!(crate::fold::is_mail(&mark("email")) && crate::fold::is_ticket(&mark("zammad-ticket")) && !crate::fold::is_mail(&mark("note")));
    assert!(crate::contacts::contact_view::is_contact(&mark("person")) && !crate::contacts::contact_view::is_contact(&mark("note")));
    // no citation is offered in a mail or a post, and one is in a note
    let typed = |ty: &str| format!("{}see @a", mark(ty));
    for (ty, offered) in [("email", false), ("social-post", false), ("note", true)] {
        let t = typed(ty);
        assert_eq!(crate::cite_assist::cite_query(&t, t.len()).is_some(), offered, "{ty}");
    }
}
