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
    assert_eq!(r.classify_text(FileKind::Note, false, Some(&text("email"))), "mail");
    assert_eq!(r.classify_text(FileKind::Note, false, Some("plain text")), "note");
    assert_eq!(r.classify_text(FileKind::Note, false, None), "note");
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
