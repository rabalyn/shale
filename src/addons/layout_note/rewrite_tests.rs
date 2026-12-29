//! A layout note after a rewrite by the host (OWN-013, OWN-017, #1408, #1409): the check line and the legacy fingerprint follow a link that a rename pointed at another
//! file, so that the part keeps matching, the same text from the source changes nothing, and an edit stays an edit in whatever order the edit and the rewrite came.
//!
//! The registry of `note_rules` is one for the process and the tests run as threads, so every test has identity keys of its own (`zammad-<tag>-account`, `zammad-<tag>-id`) and
//! an id of its own for what it registers, and takes it out again.

use super::merge::{merge, Merged, Options};
use super::owned::{self, field_part, heading_part, section_part};
use super::parse::Existing;
use super::rewrite::{register, rewritten};
use super::section::Resolved;
use super::zammad_layout;
use crate::own::canon::value;
use crate::own::line::{self, Entry, State};
use shale_source_protocol::{BodyKind, KeyValue, LayoutKey, LayoutProposal, LayoutSection, NoteLayout, SectionBody};
use std::path::Path;

fn text(k: &str, v: &str) -> LayoutKey {
    LayoutKey { key: k.into(), value: KeyValue::Text(v.into()) }
}

/// The ticket layout with identity keys of the test's own.
fn layout(tag: &str) -> NoteLayout {
    NoteLayout { identity_keys: vec![format!("zammad-{tag}-account"), format!("zammad-{tag}-id")], ..zammad_layout() }
}

/// A ticket whose `customer` field is `customer` (a link, when the test wants one: a value of the front matter is quoted and keeps its brackets).
fn ticket(tag: &str, customer: &str) -> LayoutProposal {
    LayoutProposal {
        keys: vec![
            text("type", "zammad-ticket"),
            text(&format!("zammad-{tag}-account"), "Work"),
            LayoutKey { key: format!("zammad-{tag}-id"), value: KeyValue::Number(4711.into()) },
            LayoutKey { key: "number".into(), value: KeyValue::Quoted("20264711".into()) },
            text("title", "Printer"),
            text("state", "open"),
            text("customer", customer),
            LayoutKey { key: "articles".into(), value: KeyValue::Number(0.into()) },
        ],
        title: "Printer".into(),
        sections: vec![LayoutSection {
            id: "11".into(),
            heading: "Ann, 2026-11-02 10:00, mail".into(),
            block: vec!["id: 11".into(), "from: Ann".into()],
            body: SectionBody { kind: BodyKind::Text, text: "The printer is broken.".into() },
            callout: None,
        }],
        name: "20264711 Printer".into(),
        month: "2026-10".into(),
        ..LayoutProposal::default()
    }
}

fn go(l: &NoteLayout, p: &LayoutProposal, old: Option<&str>) -> Merged {
    merge(l, p, old.and_then(|o| Existing::parse(l, o)).as_ref(), &Resolved::default(), &Options::default())
}

fn parse(l: &NoteLayout, t: &str) -> Existing {
    Existing::parse(l, t).unwrap()
}

fn entry(l: &NoteLayout, t: &str, id: &str) -> Entry {
    match parse(l, t).state {
        State::Entries(e) => e.into_iter().find(|e| e.id == id).unwrap_or_else(|| panic!("no entry {id}: {t}")),
        other => panic!("{other:?}"),
    }
}

/// The note without its legacy hash line: the hash is the one thing a merge changes in a note whose person-edited part it leaves as it is (OWN-017).
fn unhash(t: &str) -> String {
    t.lines().filter(|l| !l.starts_with("zammad-hash:")).collect::<Vec<_>>().join("\n")
}

/// The note without its check line and its hash line.
fn bare(t: &str) -> String {
    unhash(&line::without_line(t))
}

/// The note after a rename of `Target` made the host rewrite the link in it.
fn renamed(note: &str) -> String {
    note.replace("[[Target]]", "[[Goal]]")
}

const LINKED: &str = "customer: \"[[Target]]\"";
const MOVED: &str = "customer: \"[[Goal]]\"";

// spec: OWN-013
#[test]
fn own_013_a_layout_note_follows_a_rewritten_link_and_the_same_source_text_again_changes_not_a_byte() {
    let tag = "own1409a";
    let (l, p) = (layout(tag), ticket(tag, "[[Target]]"));
    let t0 = go(&l, &p, None).text;
    assert!(t0.contains(&format!("{LINKED}\n")), "{t0}");
    let by_host = renamed(&t0);
    let fixed = rewritten(&l, &t0, &by_host).expect("a note of this layout is understood");
    assert_ne!(fixed, by_host);
    // the part follows its text and remembers what the source gave; the hash proves the note unedited again; nothing else changed
    let (before, now) = (entry(&l, &t0, &field_part("customer")), entry(&l, &fixed, &field_part("customer")));
    assert_eq!((now.value.as_str(), now.source.as_deref()), (value(MOVED).as_str(), Some(before.value.as_str())));
    assert!(owned::is_proven(&l, &parse(&l, &fixed)), "{fixed}");
    assert_eq!(bare(&fixed), bare(&by_host));
    // the source sends what it sent before: the note does not change (#1408, #1409)
    let again = go(&l, &p, Some(&fixed));
    assert_eq!((again.text.as_str(), again.copy, again.blocks), (fixed.as_str(), false, 0));
    // a real update replaces the part with no block and the line forgets the source value
    let real = go(&l, &ticket(tag, "[[Other]]"), Some(&fixed));
    assert!(real.text.contains("customer: \"[[Other]]\"") && !real.text.contains("[[Goal]]") && (real.blocks, real.copy) == (0, false), "{}", real.text);
    assert_eq!(entry(&l, &real.text, &field_part("customer")).source, None);
    // the source gives the corrected text: only the line changes, so that the old text coming back later is an update
    let adopted = go(&l, &ticket(tag, "[[Goal]]"), Some(&fixed));
    assert_eq!(bare(&adopted.text), bare(&fixed));
    assert_eq!(entry(&l, &adopted.text, &field_part("customer")).source, None);
    let back = go(&l, &p, Some(&adopted.text));
    assert!(back.text.contains(LINKED) && !back.text.contains("[[Goal]]") && (back.blocks, back.copy) == (0, false), "{}", back.text);
}

// spec: OWN-013
#[test]
fn own_013_an_edit_and_a_rewrite_of_a_link_in_either_order_leave_the_edit_the_persons() {
    let tag = "own1409b";
    let (l, p) = (layout(tag), ticket(tag, "[[Target]]"));
    let t0 = go(&l, &p, None).text;
    // edit, then rewrite: the part did not match and the hash did not, so the rewrite stays as the host made it, hash and all (an edit stays an edit for an older Shale too)
    let edited = t0.replace(LINKED, "customer: \"my [[Target]]\"");
    let by_host = renamed(&edited);
    assert_eq!(rewritten(&l, &edited, &by_host), None);
    let again = go(&l, &p, Some(&by_host));
    assert_eq!((unhash(&again.text), again.copy, again.blocks), (unhash(&by_host), false, 0), "the same source text again: the edit stays");
    let real = go(&l, &ticket(tag, "[[Other]]"), Some(&by_host));
    assert!(real.blocks == 1 && real.text.contains("my [[Goal]]") && real.text.contains("customer: \"[[Other]]\""), "a real update keeps the person's version: {}", real.text);
    // rewrite, then edit
    let fixed = rewritten(&l, &t0, &renamed(&t0)).unwrap();
    let edited = fixed.replace(MOVED, "customer: \"my [[Goal]]\"");
    let again = go(&l, &p, Some(&edited));
    assert_eq!((unhash(&again.text), again.copy, again.blocks), (unhash(&edited), false, 0));
    let real = go(&l, &ticket(tag, "[[Other]]"), Some(&edited));
    assert!(real.blocks == 1 && real.text.contains("my [[Goal]]") && real.text.contains("customer: \"[[Other]]\""), "{}", real.text);
}

// spec: OWN-009, OWN-013
#[test]
fn own_009_a_source_value_that_is_forgotten_never_overwrites_a_field_or_adopts_a_heading_the_person_changed() {
    let tag = "own1409i";
    let (l, p) = (layout(tag), ticket(tag, "[[Target]]"));
    let t0 = go(&l, &p, None).text;
    let fixed = rewritten(&l, &t0, &renamed(&t0)).unwrap();
    // the source gives what the entry says, and the person edited the field since: the entry only forgets its source value, their text stays where it is
    let mine = fixed.replace(MOVED, "customer: \"my [[Goal]]\"");
    let m = go(&l, &ticket(tag, "[[Goal]]"), Some(&mine));
    assert!(m.text.contains("customer: \"my [[Goal]]\"") && (m.blocks, m.copy) == (0, false), "{}", m.text);
    let e = entry(&l, &m.text, &field_part("customer"));
    assert_eq!((e.value, e.source), (entry(&l, &fixed, &field_part("customer")).value, None), "it is still an edit, and the source value is gone");
    // a section whose entry has a source value, with a heading the person changed: the heading is not adopted as what Shale wrote
    let (section, heading) = (section_part("11"), heading_part("11"));
    let value_of_section = entry(&l, &t0, &section).value;
    let with_source = t0.replace(&format!("{section}={value_of_section}"), &format!("{section}={value_of_section}/0123456789abcdef"));
    let changed = with_source.replace("## 1. Ann, 2026-11-02 10:00, mail", "## 1. Mine");
    assert_ne!(changed, with_source);
    let m = go(&l, &p, Some(&changed));
    assert!(m.text.contains("## 1. Mine\n") && (m.blocks, m.copy) == (0, false), "{}", m.text);
    assert_eq!(entry(&l, &m.text, &heading).value, entry(&l, &t0, &heading).value, "the heading stays an edit of the person");
    assert_eq!(entry(&l, &m.text, &section).source, None);
}

// spec: OWN-013
#[test]
fn own_013_two_renames_keep_the_first_source_value_and_renamed_back_drops_it() {
    let tag = "own1409c";
    let (l, p) = (layout(tag), ticket(tag, "[[Target]]"));
    let t0 = go(&l, &p, None).text;
    let first = rewritten(&l, &t0, &renamed(&t0)).unwrap();
    let second = rewritten(&l, &first, &first.replace("[[Goal]]", "[[Third]]")).unwrap();
    let (e0, e2) = (entry(&l, &t0, &field_part("customer")), entry(&l, &second, &field_part("customer")));
    assert_eq!(e2.source, Some(e0.value.clone()), "the source still gave the first text");
    assert_eq!(go(&l, &p, Some(&second)).text, second, "and sending it again changes nothing");
    let back = rewritten(&l, &second, &second.replace("[[Third]]", "[[Target]]")).unwrap();
    assert_eq!(back, t0, "renamed back: the note is what it was, no source value is left");
}

// spec: OWN-013, OWN-017
#[test]
fn own_017_a_proven_note_without_a_line_gets_its_line_on_a_rewrite_and_an_unproven_one_stays_unknown() {
    let tag = "own1409d";
    let (l, p) = (layout(tag), ticket(tag, "[[Target]]"));
    let t0 = go(&l, &p, None).text;
    let no_line = line::without_line(&t0);
    assert!(owned::is_proven(&l, &parse(&l, &no_line)) && parse(&l, &no_line).state == State::Missing);
    let by_host = renamed(&no_line);
    let done = rewritten(&l, &no_line, &by_host).expect("proven unedited: it gets its line");
    let e = parse(&l, &done);
    assert!(matches!(e.state, State::Entries(_)) && owned::is_proven(&l, &e), "{done}");
    assert_eq!(entry(&l, &done, &field_part("customer")).source, Some(value(LINKED)));
    assert_eq!(go(&l, &p, Some(&done)).text, done, "the source's text again: nothing is written");
    // as the host made it, the note would be of unknown state and its part replaced after a copy: the link back at the old name
    assert!(go(&l, &p, Some(&by_host)).copy);
    // no proof, no line: unknown stays unknown, the rewrite is left as it was made
    let hash = parse(&l, &no_line).hash.expect("a hash");
    let unproven = no_line.replace(&hash, &"0".repeat(32));
    assert!(!owned::is_proven(&l, &parse(&l, &unproven)));
    assert_eq!(rewritten(&l, &unproven, &renamed(&unproven)), None);
}

// spec: OWN-013, OWN-005
#[test]
fn own_013_line_ends_stay_and_a_line_that_is_foreign_or_damaged_or_not_of_this_layout_is_not_touched() {
    let tag = "own1409e";
    let (l, p) = (layout(tag), ticket(tag, "[[Target]]"));
    let t0 = go(&l, &p, None).text;
    let crlf = |t: &str| t.replace('\n', "\r\n");
    let lf = rewritten(&l, &t0, &renamed(&t0)).unwrap();
    assert_eq!(rewritten(&l, &crlf(&t0), &crlf(&renamed(&t0))), Some(crlf(&lf)));
    let last = t0.lines().rev().find(|x| line::is_shaped(x)).unwrap().to_string();
    for other in [t0.replace("check 1 ", "check 2 "), t0.replace(&last, "<!-- shale: check 1 sha256-64 f:customer=zz -->"), t0.replace("f:customer=", "x:customer=")] {
        assert_eq!(rewritten(&l, &other, &renamed(&other)), None, "{other}");
    }
    // a note of another item, a text with no front matter and one with no change
    assert_eq!(rewritten(&l, &t0, &renamed(&t0).replace("4711", "4712")), None);
    assert_eq!(rewritten(&l, "see [[Target]]\n", "see [[Goal]]\n"), None);
    assert_eq!(rewritten(&l, &t0, &t0), None);
}

// spec: OWN-013
#[test]
fn own_013_the_core_asks_the_registered_layout_and_a_layout_that_answers_otherwise_leaves_the_rewrite_as_the_host_made_it() {
    let (tag_a, tag_b) = ("own1409f", "own1409g");
    let (a, b) = (layout(tag_a), layout(tag_b));
    let t0 = go(&a, &ticket(tag_a, "[[Target]]"), None).text;
    let by_host = renamed(&t0);
    // nothing registered for the layout: as the host made it
    assert_eq!(crate::note_rules::rewritten(&t0, &by_host), by_host);
    register("own013-rewrite-a", &[&a]);
    register("own013-rewrite-b", &[&b]);
    let fixed = rewritten(&a, &t0, &by_host).unwrap();
    assert_eq!(crate::note_rules::rewritten(&t0, &by_host), fixed, "the layout of the note answers, the one of another item says nothing");
    // a second layout of the same items that answers with another text (it has no hash to write): two answers, so the rewrite as made
    let other = NoteLayout { hash_key: None, ..a.clone() };
    assert_ne!(rewritten(&other, &t0, &by_host), Some(fixed.clone()));
    register("own013-rewrite-c", &[&other]);
    assert_eq!(crate::note_rules::rewritten(&t0, &by_host), by_host);
    crate::note_rules::register_layouts("own013-rewrite-c", vec![]);
    assert_eq!(crate::note_rules::rewritten(&t0, &by_host), fixed);
    crate::note_rules::register_layouts("own013-rewrite-a", vec![]);
    crate::note_rules::register_layouts("own013-rewrite-b", vec![]);
    assert_eq!(crate::note_rules::rewritten(&t0, &by_host), by_host);
}

// spec: OWN-013, VAULT-016
#[test]
fn own_013_renaming_the_linked_note_keeps_a_layout_note_matching_and_the_same_source_text_changes_nothing() {
    let tag = "own1409h";
    let (l, p) = (layout(tag), ticket(tag, "[[Target]]"));
    let t0 = go(&l, &p, None).text;
    let d = test_dir::TestDir::new("own-1409-rename");
    std::fs::create_dir_all(d.join("Tickets")).unwrap();
    std::fs::write(d.join("Tickets/Ticket.md"), &t0).unwrap();
    std::fs::write(d.join("Target.md"), "t\n").unwrap();
    let mut v = crate::vault::Vault::open(&d).unwrap();
    register("own013-rewrite-vault", &[&l]);
    v.rename(crate::git::TreeGuard::shared_test(), Path::new("Target.md"), Path::new("Goal.md"), true).unwrap();
    let now = std::fs::read_to_string(d.join("Tickets/Ticket.md")).unwrap();
    crate::note_rules::register_layouts("own013-rewrite-vault", vec![]);
    assert!(now.contains(&format!("{MOVED}\n")), "{now}");
    assert_eq!(now, rewritten(&l, &t0, &renamed(&t0)).unwrap(), "the line and the hash followed the rewrite");
    let again = go(&l, &p, Some(&now));
    assert_eq!((again.text.as_str(), again.copy, again.blocks), (now.as_str(), false, 0));
}

// spec: OWN-013, VAULT-072
#[test]
fn own_013_a_link_rewritten_in_an_open_buffer_keeps_a_layout_note_matching() {
    let tag = "own1429a";
    let (l, p) = (layout(tag), ticket(tag, "[[Target]]"));
    let t0 = go(&l, &p, None).text;
    let d = test_dir::TestDir::new("own-1429-buffer");
    std::fs::create_dir_all(d.join("Tickets")).unwrap();
    std::fs::write(d.join("Tickets/Ticket.md"), &t0).unwrap();
    std::fs::write(d.join("Goal.md"), "t\n").unwrap();
    let v = crate::vault::Vault::open(&d).unwrap();
    register("own013-rewrite-buffer", &[&l]);
    let wanted = [("Target".to_string(), std::path::PathBuf::from("Goal.md"))].into();
    let now = v.rewritten_links(Path::new("Tickets/Ticket.md"), &t0, &wanted).unwrap();
    crate::note_rules::register_layouts("own013-rewrite-buffer", vec![]);
    assert_eq!(now, rewritten(&l, &t0, &renamed(&t0)).unwrap(), "the line and the hash followed the rewrite");
}
