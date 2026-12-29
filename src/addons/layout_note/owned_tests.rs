//! The person's own text in a layout note (OWN-001 to OWN-019, ADR-0080, #1396): the merge through the check line, the blocks and the three ways, on a small
//! proposal of its own (the pure form: text in, text out), and the random test of OWN-024 on the real parse and merge.

use super::merge::{merge, plan, Merged, Options};
use super::owned::{field_part, heading_part, parts_of, section_part, TITLE};
use super::parse::Existing;
use super::section::Resolved;
use super::{contact_layout, zammad_layout};
use crate::own::blocks::{CLOSE, OPEN};
use crate::own::line::State;
use shale_source_protocol::{BodyKind, KeyValue, LayoutKey, LayoutProposal, LayoutSection, SectionBody};

fn text(k: &str, v: &str) -> LayoutKey {
    LayoutKey { key: k.into(), value: KeyValue::Text(v.into()) }
}

fn section(id: &str, body: &str) -> LayoutSection {
    LayoutSection { id: id.into(), heading: "Ann, 2026-11-02 10:00, mail".into(), block: vec![format!("id: {id}"), "from: Ann".into()], body: SectionBody { kind: BodyKind::Text, text: body.into() }, callout: None }
}

/// A ticket with these sections (id, body).
fn ticket(title: &str, sections: &[(&str, &str)]) -> LayoutProposal {
    LayoutProposal {
        keys: vec![
            text("type", "zammad-ticket"),
            text("zammad-account", "Work"),
            LayoutKey { key: "zammad-id".into(), value: KeyValue::Number(4711.into()) },
            LayoutKey { key: "number".into(), value: KeyValue::Quoted("20264711".into()) },
            text("title", title),
            text("state", "open"),
            LayoutKey { key: "articles".into(), value: KeyValue::Number(0.into()) },
        ],
        title: title.into(),
        sections: sections.iter().map(|(i, b)| section(i, b)).collect(),
        name: "20264711 Printer".into(),
        month: "2026-10".into(),
        ..LayoutProposal::default()
    }
}

fn go(p: &LayoutProposal, old: Option<&str>) -> Merged {
    let layout = zammad_layout();
    merge(&layout, p, old.and_then(|o| Existing::parse(&layout, o)).as_ref(), &Resolved::default(), &Options::default())
}

fn parse(t: &str) -> Existing {
    Existing::parse(&zammad_layout(), t).unwrap()
}

/// The note without its legacy hash line: the hash is the one thing a merge changes in a note whose person-edited part it leaves as it is (OWN-017).
fn unhash(t: &str) -> String {
    t.lines().filter(|l| !l.starts_with("zammad-hash:")).collect::<Vec<_>>().join("\n")
}

fn line_of(t: &str) -> State {
    parse(t).state
}

// spec: OWN-002, OWN-003
#[test]
fn own_002_a_note_has_its_parts_and_the_check_line_last() {
    let note = go(&ticket("Printer", &[("11", "first"), ("12", "second")]), None);
    let e = parse(&note.text);
    let ids: Vec<String> = parts_of(&zammad_layout(), &e).into_iter().map(|p| p.0).collect();
    for id in [field_part("title"), field_part("state"), TITLE.to_string(), section_part("11"), heading_part("11"), section_part("12")] {
        assert!(ids.contains(&id), "{id}: {ids:?}");
    }
    assert!(!ids.contains(&field_part("zammad-hash")) && !ids.contains(&field_part("articles")), "the hash and the counter are no parts: {ids:?}");
    assert!(note.text.trim_end().lines().last().unwrap().starts_with("<!-- shale: check 1 sha256-64 "), "{}", note.text);
    assert!(note.text.ends_with("-->\n") && !note.copy && note.blocks == 0);
    let State::Entries(entries) = line_of(&note.text) else { panic!("a line") };
    assert!(entries.iter().all(|x| ids.contains(&x.id)) && entries.len() == ids.len(), "{entries:?}");
    // a second run of the same proposal gives the same bytes and nothing to write (OWN-005)
    let again = go(&ticket("Printer", &[("11", "first"), ("12", "second")]), Some(&note.text));
    assert_eq!((again.text.as_str(), again.copy, again.blocks), (note.text.as_str(), false, 0));
}

// spec: OWN-009
#[test]
fn own_009_an_edited_section_gets_the_new_version_and_the_persons_below_it_and_a_second_run_adds_no_block() {
    let first = go(&ticket("Printer", &[("11", "The printer is broken."), ("12", "Second article.")]), None).text;
    let edited = first.replace("The printer is broken.", "The printer is broken. MY WORDS");
    // the source says nothing new: the person's edit stays and nothing is written
    let same = go(&ticket("Printer", &[("11", "The printer is broken."), ("12", "Second article.")]), Some(&edited));
    assert_eq!(unhash(&same.text), unhash(&edited));
    assert_ne!(same.text, edited, "the legacy hash says the note has an edit in it, so that no one takes it for unedited");
    assert_eq!(go(&ticket("Printer", &[("11", "The printer is broken."), ("12", "Second article.")]), Some(&same.text)).text, same.text);
    // the source changed the section: the new version, then the person's, between the markers
    let second = go(&ticket("Printer", &[("11", "The printer is fixed."), ("12", "Second article.")]), Some(&edited));
    assert!(!second.copy && second.blocks == 1, "{second:?}");
    let at = |needle: &str| second.text.find(needle).unwrap_or_else(|| panic!("{needle}: {}", second.text));
    assert!(at("The printer is fixed.") < at(OPEN) && at(OPEN) < at("MY WORDS") && at("MY WORDS") < at(CLOSE) && at(CLOSE) < at("## 2."), "{}", second.text);
    // the heading of the part is a bold line in the block and the part has its own heading once (OWN-009)
    assert_eq!(second.text.matches("## 1. Ann, 2026-11-02 10:00, mail").count(), 1, "{}", second.text);
    assert!(second.text.contains("**1. Ann, 2026-11-02 10:00, mail**"));
    // the block is not a section, and the part reads as Shale's again
    let e = parse(&second.text);
    assert_eq!((e.sections.len(), e.sections[0].blocks.len()), (2, 1));
    assert!(!e.sections[0].text.contains("MY WORDS"));
    let third = go(&ticket("Printer", &[("11", "The printer is fixed."), ("12", "Second article.")]), Some(&second.text));
    assert_eq!((third.text.as_str(), third.blocks, third.copy), (second.text.as_str(), 0, false), "no second block");
    // an update after that is plain, and the block stays byte for byte
    let fourth = go(&ticket("Printer", &[("11", "Fixed again."), ("12", "Second article.")]), Some(&second.text));
    assert!(fourth.blocks == 0 && fourth.text.contains(&format!("{OPEN}\n")) && fourth.text.contains("MY WORDS") && fourth.text.contains("Fixed again."));
}

// spec: OWN-026
#[test]
fn own_026_text_added_below_a_section_is_kept_alone_and_the_old_text_is_not_dragged_along() {
    let first = go(&ticket("Printer", &[("11", "The printer is broken.")]), None).text;
    let added = first.replacen("The printer is broken.", "The printer is broken.\n\nMY COMMENT", 1);
    let second = go(&ticket("Printer", &[("11", "Now it works.")]), Some(&added));
    let e = parse(&second.text);
    assert_eq!(e.sections[0].blocks, vec!["MY COMMENT".to_string()], "{}", second.text);
    assert!(!second.text.contains("broken") && second.text.contains("Now it works."));
}

// spec: OWN-010
#[test]
fn own_010_an_edited_field_keeps_the_persons_value_in_a_yaml_block_below_the_front_matter() {
    let first = go(&ticket("Printer", &[("11", "a")]), None).text;
    let edited = first.replace("\nstate: open\n", "\nstate: waiting for me\n");
    // nothing new from the source: the person's value stays
    assert_eq!(unhash(&go(&ticket("Printer", &[("11", "a")]), Some(&edited)).text), unhash(&edited));
    // the source changes it: the new value, the person's in a block right below the front matter
    let mut p = ticket("Printer", &[("11", "a")]);
    p.keys.iter_mut().find(|k| k.key == "state").unwrap().value = KeyValue::Text("closed".into());
    let m = go(&p, Some(&edited));
    assert!(m.text.contains("\nstate: closed\n") && m.blocks == 1 && !m.copy, "{}", m.text);
    let at = |n: &str| m.text.find(n).unwrap();
    assert!(at("\n---\n") < at(OPEN) && at(OPEN) < at("```yaml\nstate: waiting for me\n```") && at(CLOSE) < at("\n# Printer"), "{}", m.text);
    // the block is no front matter and a second run adds none
    assert_eq!(parse(&m.text).head_blocks.len(), 1);
    let again = go(&p, Some(&m.text));
    assert_eq!((again.text.as_str(), again.blocks), (m.text.as_str(), 0));
}

// spec: OWN-010
#[test]
fn own_010_a_key_the_source_names_with_nothing_to_say_keeps_the_persons_value_in_a_block() {
    let first = go(&ticket("Printer", &[("11", "a")]), None).text;
    let mut p = ticket("Printer", &[("11", "a")]);
    p.keys.iter_mut().find(|k| k.key == "state").unwrap().value = KeyValue::Text(String::new());
    let has_state = |t: &str| t.split("\n---\n").next().unwrap_or("").lines().any(|l| l.starts_with("state:"));
    // a value that Shale wrote is left out as before
    let plain = go(&p, Some(&first));
    assert!(!has_state(&plain.text) && plain.blocks == 0 && !plain.copy, "{}", plain.text);
    // one that the person edited is theirs: it goes into a block below the front matter
    let edited = first.replace("\nstate: open\n", "\nstate: MINE\n");
    let m = go(&p, Some(&edited));
    assert!(!has_state(&m.text) && m.blocks == 1 && m.text.contains("```yaml\nstate: MINE\n```"), "{}", m.text);
    // and a second run adds none
    assert_eq!(go(&p, Some(&m.text)).blocks, 0);
}

// spec: OWN-009, OWN-011
#[test]
fn own_011_a_block_stays_below_its_section_when_a_section_is_added_and_the_title_has_its_own_block() {
    let first = go(&ticket("Printer", &[("11", "one")]), None).text;
    let edited = first.replace("one", "one MINE");
    let with_block = go(&ticket("Printer", &[("11", "uno")]), Some(&edited)).text;
    let more = go(&ticket("Printer", &[("11", "uno"), ("12", "two")]), Some(&with_block));
    let e = parse(&more.text);
    assert_eq!((e.sections.len(), e.sections[0].blocks.len(), e.sections[1].blocks.len()), (2, 1, 0), "{}", more.text);
    // a person's edit of the title line
    let retitled = more.text.replace("\n# Printer\n", "\n# My own title\n");
    let m = go(&ticket("Printer 2", &[("11", "uno"), ("12", "two")]), Some(&retitled));
    let e = parse(&m.text);
    assert_eq!(e.title, "# Printer 2");
    assert_eq!(e.title_blocks.len(), 1);
    assert!(e.title_blocks[0].contains("My own title") && m.text.find("# Printer 2").unwrap() < m.text.find(OPEN).unwrap_or(0).max(m.text.find("**My own title**").unwrap()));
}

// spec: OWN-004
#[test]
fn own_004_an_edited_heading_counts_and_is_kept_in_the_block() {
    let first = go(&ticket("Printer", &[("11", "text")]), None).text;
    let edited = first.replace("## 1. Ann, 2026-11-02 10:00, mail", "## 1. Ann (my note), 2026-11-02 10:00, mail");
    assert_eq!(unhash(&go(&ticket("Printer", &[("11", "text")]), Some(&edited)).text), unhash(&edited), "nothing new at the source");
    let m = go(&ticket("Printer", &[("11", "newer")]), Some(&edited));
    assert!(m.blocks == 1 && m.text.contains("**1. Ann (my note), 2026-11-02 10:00, mail**") && m.text.contains("## 1. Ann, 2026-11-02 10:00, mail"), "{}", m.text);
    // a heading the source wrote differently (a time zone) is no edit
    let mut p = ticket("Printer", &[("11", "text")]);
    p.sections[0].heading = "Ann, 2026-11-02 11:00, mail".into();
    let z = go(&p, Some(&first));
    assert_eq!((z.blocks, z.copy), (0, false));
}

// spec: OWN-003
#[test]
fn own_003_text_typed_below_the_line_stays_in_the_tail_and_the_line_goes_last_again() {
    let first = go(&ticket("Printer", &[("11", "one")]), None).text;
    let typed = format!("{first}typed after the line\n");
    assert!(matches!(line_of(&typed), State::Entries(_)), "typing below the line is no doubt");
    let m = go(&ticket("Printer", &[("11", "uno")]), Some(&typed));
    assert!(!m.copy && m.blocks == 0, "{m:?}");
    let t = &m.text;
    assert!(t.contains("## My notes\n\ntyped after the line\n\n<!-- shale: check") && t.trim_end().lines().last().unwrap().starts_with("<!-- shale: check"), "{t}");
}

// spec: OWN-015
#[test]
fn own_015_the_legacy_hash_is_written_without_the_blocks_so_an_older_shale_sees_a_mismatch() {
    use super::hash::{fingerprint, owned_text};
    let layout = zammad_layout();
    let first = go(&ticket("Printer", &[("11", "one")]), None).text;
    let m = go(&ticket("Printer", &[("11", "uno")]), Some(&first.replace("one", "one MINE")));
    let e = parse(&m.text);
    assert_eq!(e.hash.as_deref(), Some(fingerprint(&owned_text(&layout, &e)).as_str()), "a newer Shale reads it as written");
    // an older Shale has the block inside the section: its owned text is another
    let mut old = e.clone();
    old.sections[0].text = format!("{}\n\n{OPEN}\n{}\n{CLOSE}", old.sections[0].text, old.sections[0].blocks[0]);
    assert_ne!(e.hash.as_deref(), Some(fingerprint(&owned_text(&layout, &old)).as_str()));
    // a note without blocks gives the same to both
    let plain = parse(&first);
    assert_eq!(plain.hash.as_deref(), Some(fingerprint(&owned_text(&layout, &plain)).as_str()));
}

// spec: OWN-005
#[test]
fn own_005_a_layout_note_with_crlf_is_not_taken_for_edited_and_keeps_its_line_ends() {
    let proposal = ticket("Printer", &[("11", "one"), ("12", "two")]);
    let lf = go(&proposal, None).text;
    let crlf = lf.replace('\n', "\r\n");
    // nobody edited it: the same proposal changes not a byte, and there is no block and no copy
    let same = go(&proposal, Some(&crlf));
    assert_eq!((same.text.as_str(), same.copy, same.blocks), (crlf.as_str(), false, 0));
    // an edit of a part and a change at the source: the new version and theirs in a block, all with `\r\n`
    let edited = crlf.replace("one", "one MINE");
    let m = go(&ticket("Printer", &[("11", "uno"), ("12", "two")]), Some(&edited));
    assert!(m.blocks == 1 && m.text.contains("MINE") && m.text.contains("uno"), "{:?}", m.text);
    assert!(!m.text.replace("\r\n", "").contains(['\n', '\r']), "no bare line end: {:?}", m.text);
}

// spec: OWN-017
#[test]
fn own_017_a_note_from_before_with_a_matching_hash_is_unedited_and_makes_no_copy() {
    let first = go(&ticket("Printer", &[("11", "one"), ("12", "two")]), None).text;
    // a note of before: no line, the hash of the front matter is there
    let old = parse(&first);
    let before = first.lines().take_while(|l| !l.starts_with("<!-- shale: check")).collect::<Vec<_>>().join("\n");
    let before = format!("{}\n", before.trim_end());
    assert!(matches!(parse(&before).state, State::Missing) && old.hash.is_some());
    let m = go(&ticket("Printer", &[("11", "uno"), ("12", "two")]), Some(&before));
    assert!(!m.copy && m.blocks == 0 && m.text.contains("uno"), "the hash proves it unedited: {m:?}");
    assert!(matches!(line_of(&m.text), State::Entries(_)));
    // the same note with a section edited: the hash does not match, the update changes it, so the note is copied whole first and no block is made
    let edited = before.replace("two", "two MINE");
    let c = go(&ticket("Printer", &[("11", "one"), ("12", "dos")]), Some(&edited));
    assert!(c.copy && c.blocks == 0 && !c.text.contains("MINE"), "{c:?}");
    // an edited note that the update does not change is not copied (OWN-017 c)
    let k = go(&ticket("Printer", &[("11", "one"), ("12", "two MINE")]), Some(&edited));
    assert!(!k.copy && k.text.contains("two MINE"));
}

// spec: OWN-017
#[test]
fn own_017_a_part_that_the_update_does_not_name_stays_unknown_unless_the_note_was_copied() {
    let first = go(&ticket("Printer", &[("11", "one"), ("12", "two")]), None).text;
    let edited = first.replace("two", "two MINE").replace("one", "ONE");
    let before = format!("{}\n", edited.lines().take_while(|l| !l.starts_with("<!-- shale: check")).collect::<Vec<_>>().join("\n").trim_end());
    // the proposal names only section 11, which is the same as the note's: the unnamed section 12 has an edit nobody looked at
    let m = go(&ticket("Printer", &[("11", "ONE")]), Some(&before));
    assert!(!m.copy);
    let State::Entries(e) = line_of(&m.text) else { panic!("a line: {}", m.text) };
    assert!(e.iter().any(|x| x.id == section_part("11")) && !e.iter().any(|x| x.id == section_part("12")), "{e:?}");
    // so the next update that does name it finds it of unknown state and copies the note before it replaces the edit
    let next = go(&ticket("Printer", &[("11", "ONE"), ("12", "dos")]), Some(&m.text));
    assert!(next.copy && next.blocks == 0);
}

// spec: OWN-012
#[test]
fn own_012_text_between_the_sections_and_the_tail_stay_and_a_proposal_that_changes_nothing_writes_nothing() {
    let first = go(&ticket("Printer", &[("11", "one"), ("12", "two")]), None).text;
    let mine = first.replacen("\n## My notes\n", "\n## My notes\nmy text\n\nmore\n", 1);
    let m = go(&ticket("Printer", &[("11", "one"), ("12", "two")]), Some(&mine));
    assert_eq!(m.text, mine);
    // text a person wrote under the first section: a change of that section keeps only what was added
    let between = first.replacen("one", "one\n\nin between", 1);
    let n = go(&ticket("Printer", &[("11", "uno"), ("12", "two")]), Some(&between));
    assert_eq!(parse(&n.text).sections[0].blocks, vec!["in between".to_string()]);
}

// spec: OWN-006, OWN-008
#[test]
fn own_008_a_block_is_not_read_as_a_section_and_what_a_person_wrote_in_a_block_is_never_changed() {
    let first = go(&ticket("Printer", &[("11", "one"), ("12", "two")]), None).text;
    let own = format!("{OPEN}\n```zammad-article\nid: 99\n```\n\n my block, with  odd   spaces <!--shale: mine -->\n{CLOSE}");
    let with = first.replacen("\n## 2.", &format!("\n\n{own}\n\n## 2."), 1);
    let e = parse(&with);
    assert_eq!(e.sections.len(), 2, "{with}");
    assert_eq!(e.sections[0].blocks.len(), 1);
    let m = go(&ticket("Printer", &[("11", "uno"), ("12", "two")]), Some(&with));
    assert!(m.text.contains(&own), "the block is written back as it was: {}", m.text);
    assert_eq!(parse(&m.text).sections.len(), 2);
    // a pair that would swallow the start of a section is no block: doubt is the person's, the text stays (OWN-006)
    let swallowing = first.replacen("\n## 2.", &format!("\n\n{OPEN}\nmine\n\n## 2."), 1).replacen("\n## My notes", &format!("\n{CLOSE}\n## My notes"), 1);
    let e = parse(&swallowing);
    assert_eq!((e.sections.len(), e.sections[0].blocks.len()), (2, 0), "{swallowing}");
    let kept = go(&ticket("Printer", &[("11", "one"), ("12", "two")]), Some(&swallowing)).text;
    assert!(kept.contains("mine") && kept.contains("## 2."), "{kept}");
}

// spec: OWN-019, OWN-022
#[test]
fn own_022_a_family_without_a_hash_key_has_the_rule_too_a_copy_once_then_blocks() {
    let layout = contact_layout();
    let contact = |name: &str, phone: &str| LayoutProposal {
        keys: vec![text("type", "zammad-contact"), text("zammad-account", "Work"), LayoutKey { key: "zammad-user-id".into(), value: KeyValue::Number(42.into()) }, text("name", name), text("phone", phone)],
        title: name.into(),
        name: name.into(),
        month: "2026-12".into(),
        ..LayoutProposal::default()
    };
    let go = |p: &LayoutProposal, old: Option<&str>| merge(&layout, p, old.and_then(|o| Existing::parse(&layout, o)).as_ref(), &Resolved::default(), &Options::default());
    let first = go(&contact("Julia Agent", "p1"), None);
    assert!(first.text.contains("<!-- shale: check") && !first.text.contains("zammad-hash"), "{}", first.text);
    // the person changed the name; the source changed the phone only: the name is theirs
    let edited = first.text.replace("name: Julia Agent", "name: Julia A.");
    let m = go(&contact("Julia Agent", "p2"), Some(&edited));
    assert!(m.text.contains("name: Julia A.") && m.text.contains("phone: p2") && !m.copy && m.blocks == 0, "{}", m.text);
    // the source changes the name too: the new name, the person's in a block
    let n = go(&contact("Julia Agent-Smith", "p2"), Some(&m.text));
    assert!(n.text.contains("name: Julia Agent-Smith") && n.blocks == 1 && n.text.contains("```yaml\nname: Julia A.\n```"), "{}", n.text);
    // a note from before has no line and no hash: it is of unknown state, copied whole before the first real change
    let before: String = first.text.lines().take_while(|l| !l.starts_with("<!-- shale")).collect::<Vec<_>>().join("\n");
    let c = go(&contact("Julia Agent", "p3"), Some(&format!("{}\n", before.trim_end())));
    assert!(c.copy && c.blocks == 0 && c.text.contains("phone: p3"));
    let unchanged = go(&contact("Julia Agent", "p1"), Some(&format!("{}\n", before.trim_end())));
    assert!(!unchanged.copy);
}

// spec: OWN-003
#[test]
fn own_003_a_foreign_line_is_left_alone_and_the_note_is_planned_as_frozen() {
    let first = go(&ticket("Printer", &[("11", "one")]), None).text;
    let foreign = first.replace("<!-- shale: check 1 ", "<!-- shale: check 2 ");
    let e = parse(&foreign);
    assert_eq!(e.state, State::Foreign);
    let p = plan(&zammad_layout(), &ticket("Printer", &[("11", "uno")]), Some(&e), &Options::default());
    assert!(p.frozen);
}

fn append(p: &LayoutProposal, old: &str) -> Merged {
    merge(&zammad_layout(), p, Some(&parse(old)), &Resolved::default(), &Options { append: true, ..Options::default() })
}
// spec: OWN-009, OWN-010
#[test]
fn own_009_a_part_after_the_first_keeps_a_field_the_person_edited_when_the_source_changes_it_into_a_block() {
    let a = go(&ticket("Printer", &[("11", "first")]), None).text;
    let edited = a.replacen("state: open", "state: MINE", 1);
    let mut p = ticket("Printer", &[("12", "second")]);
    p.keys = vec![text("state", "closed")];
    let m = append(&p, &edited);
    assert!(m.text.contains("MINE") && m.blocks == 1 && m.text.contains("state: closed"), "the new value, the person's in a block: {}", m.text);
}
// spec: OWN-009, OWN-010
#[test]
fn own_009_a_part_after_the_first_keeps_a_field_the_person_edited_when_the_source_says_nothing_new() {
    let a = go(&ticket("Printer", &[("11", "first")]), None).text;
    let edited = a.replacen("state: open", "state: MINE", 1);
    let m = append(&ticket("Printer", &[("12", "second")]), &edited);
    assert!(m.text.contains("MINE"), "the person's value is lost though the source did not change");
}
// spec: OWN-009, OWN-010
#[test]
fn own_009_a_part_after_the_first_gives_the_field_its_value_in_the_line_so_a_later_update_makes_no_false_block() {
    let a = go(&ticket("Printer", &[("11", "first")]), None).text;
    let mut p = ticket("Printer", &[("12", "second")]);
    p.keys = vec![text("state", "closed")];
    let b = append(&p, &a).text;
    let mut q = ticket("Printer", &[("11", "first"), ("12", "second")]);
    q.keys.iter_mut().filter(|k| k.key == "state").for_each(|k| k.value = KeyValue::Text("merged".into()));
    let c = go(&q, Some(&b));
    assert_eq!((c.blocks, c.copy), (0, false), "nobody edited anything");
}
// spec: OWN-009, OWN-010
#[test]
fn own_010_a_block_of_a_field_is_kept_as_it_is_by_the_next_update() {
    let a = go(&ticket("Printer", &[("11", "first")]), None).text.replacen("state: open", "state: MINE", 1);
    let mut q = ticket("Printer", &[("11", "first")]);
    q.keys.iter_mut().filter(|k| k.key == "state").for_each(|k| k.value = KeyValue::Text("closed".into()));
    let b = go(&q, Some(&a));
    assert_eq!(b.blocks, 1);
    let c = go(&q, Some(&b.text));
    assert_eq!((c.text.clone(), c.blocks), (b.text.clone(), 0));
}

// spec: OWN-009
#[test]
fn own_009_a_part_after_the_first_leaves_the_title_alone_and_the_next_full_update_finds_the_persons_title() {
    let a = go(&ticket("Printer", &[("11", "first")]), None).text;
    let edited = a.replacen("\n# Printer\n", "\n# MINE\n", 1);
    let mut p = ticket("Printer", &[("12", "second")]);
    p.title = String::new();
    let m = append(&p, &edited);
    assert!(m.text.contains("\n# MINE\n") && m.blocks == 0 && !m.copy, "{}", m.text);
    let full = go(&ticket("Printer 2", &[("11", "first"), ("12", "second")]), Some(&m.text));
    assert!(full.text.contains("\n# Printer 2\n") && full.blocks == 1 && full.text.contains("**MINE**"), "{}", full.text);
}

// spec: OWN-024
mod random {
    use super::*;

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            (x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1) as u64) as usize
        }
    }

    /// One run: the person edits the note as text, the source updates it, and no word of the person's is lost.
    fn run(seed: u64) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let ids = ["11", "12", "13"];
        let mut version = 0;
        let proposal = |rng: &mut Rng, version: &mut u32, subset: bool| {
            *version += 1;
            let mut named: Vec<(String, String)> = vec![];
            for i in ids {
                if !subset || rng.below(2) == 0 {
                    let v = *version / (1 + rng.below(3) as u32);
                    named.push((i.to_string(), format!("source {i} v{v}")));
                }
            }
            let named: Vec<(&str, &str)> = named.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            ticket("Printer", &named)
        };
        let mut text = go(&ticket("Printer", &[("11", "source 11 v0"), ("12", "source 12 v0"), ("13", "source 13 v0")]), None).text;
        let (mut copies, mut words): (Vec<String>, Vec<String>) = (vec![], vec![]);
        let mut log: Vec<String> = vec![];
        for step in 0..25 {
            let word = format!("W{seed}x{step}z");
            let op = rng.below(9);
            log.push(format!("{op}"));
            let pick = ids[rng.below(3)];
            let before = text.clone();
            match op {
                // added below a section
                0 => text = text.replacen(&format!("source {pick}"), &format!("source {pick} {word}"), 1),
                1 => {
                    let heading = format!("## {}. Ann, 2026-11-02 10:00, mail", ids.iter().position(|i| *i == pick).unwrap() + 1);
                    text = text.replacen(&heading, &format!("{heading} {word}"), 1)
                }
                2 => text.push_str(&format!("{word}\n")),
                3 => text = text.replacen("\nstate: open\n", &format!("\nstate: open {word}\n"), 1),
                4 => text = text.replacen("\n# Printer\n", &format!("\n# Printer {word}\n"), 1),
                5 => text = text.replacen("## My notes\n", &format!("## My notes\n{word}\n"), 1),
                _ => {
                    let mut p = proposal(&mut rng, &mut version, op == 8);
                    // a part after the first (EXT-096): it names no title and some keys, and the three ways run for them too
                    let part = op == 7;
                    if part {
                        p.title = String::new();
                        p.keys = vec![super::text("state", &format!("s{}", rng.below(3)))];
                    }
                    let run = |old: &str| merge(&zammad_layout(), &p, Existing::parse(&zammad_layout(), old).as_ref(), &Resolved::default(), &Options { append: part, ..Options::default() });
                    let m = run(&text);
                    let again = run(&m.text);
                    assert_eq!((again.text.as_str(), again.copy), (m.text.as_str(), false), "seed {seed}: a second run changes nothing {log:?}\n{}", m.text);
                    if m.copy {
                        copies.push(text.clone());
                    }
                    text = m.text;
                    continue;
                }
            }
            if text != before {
                words.push(word);
            }
            for w in &words {
                assert!(text.contains(w.as_str()), "seed {seed}: {w} lost {log:?}\n{text}");
            }
        }
        for w in &words {
            assert!(text.contains(w.as_str()) || copies.iter().any(|c| c.contains(w.as_str())), "seed {seed}: {w} is neither in the note nor in a copy {log:?}\n{text}");
        }
    }

    #[test]
    fn own_024_the_persons_words_are_never_lost_in_a_layout_note() {
        let seeds = std::env::var("OWN_SEEDS").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(400);
        (1..=seeds).for_each(run);
    }
}
