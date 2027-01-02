//! The contact groups (PPL-039 to PPL-046) without the window: the model, the block, the markers, the comparison of a save, the update of a
//! text and the run over many notes. The window's part is tested in `app/group_update_tests.rs`, the card in `ui_tests.rs`.

use super::block;
use super::change::{self, Change};
use super::insert::{self, How};
use super::markers::{self, Mark, Words};
use super::model::{self, is_group, member_targets};
use super::seen;
use super::update::{self, NotePlan};
use crate::import::people::Contacts;
use crate::vault::Vault;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const BOOK: &str = "Adressbuch";

fn books() -> Vec<String> {
    vec![BOOK.to_string()]
}

/// The note of a person or group of the address book.
fn p(name: &str) -> PathBuf {
    Path::new(BOOK).join(format!("{name}.md"))
}

fn english() -> Words {
    Words { removed: "removed".into(), added: "added".into(), changed: "changed".into() }
}

fn german() -> Words {
    Words { removed: "entfernt".into(), added: "hinzugefügt".into(), changed: "geändert".into() }
}

const DAY: &str = "2026-12-14";

const GROUP_A: &str = "---\ntype: group\nmembers:\n  - \"[[Ben]]\"\n  - \"[[Anna]]\"\n  - \"[[Nobody]]\"\n---\n\n# Team A\n";
const GROUP_B: &str = "---\nmembers: [\"[[Anna]]\"]\n---\n";
const PERSON: &str = "---\ntype: person\n---\n\n# Anna\n";

/// A vault with Anna, Ben and Cara, the groups Team A (Ben, Anna, and Nobody who has no note) and Team B (Anna) in the address book, and Team C,
/// which has the keys of a group but is in no address book.
fn vault(tag: &str, more: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("groups-{tag}"));
    let write = |rel: &str, text: &str| {
        let path = d.join(Path::new(rel));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("Adressbuch/Anna.md", PERSON);
    write("Adressbuch/Ben.md", "---\ntype: person\nemail: ben@example.org\n---\n\n# Ben\n");
    write("Adressbuch/Cara.md", PERSON);
    write("Adressbuch/Team A.md", GROUP_A);
    write("Adressbuch/Team B.md", GROUP_B);
    write("Notes/Team C.md", "---\ntype: group\nmembers: [\"[[Anna]]\"]\n---\n");
    for (rel, text) in more {
        write(rel, text);
    }
    (Vault::open(&d).unwrap(), d)
}

// spec: PPL-039
#[test]
fn ppl_039_a_type_group_or_a_members_key_makes_a_group_note() {
    assert!(is_group(GROUP_A), "type and members");
    assert!(is_group("---\ntype: Group\n---\n"), "type alone, in any case");
    assert!(is_group(GROUP_B), "members alone");
    assert!(!is_group(PERSON) && !is_group("# Plain\n") && !is_group("---\ntype: event\n---\n"));
}

// spec: PPL-039
#[test]
fn ppl_039_the_members_are_read_in_the_order_written_as_the_targets_of_their_links() {
    assert_eq!(member_targets(GROUP_A), ["Ben", "Anna", "Nobody"]);
    assert_eq!(member_targets("---\nmembers: [\"[[People/Dan|Daniel]]\", \"[[Eve]]\"]\n---\n"), ["People/Dan", "Eve"], "a flow list, a path, an alias");
    assert_eq!(member_targets("---\nmembers:\n  - Frank\n  - \"\"\n---\n"), ["Frank"], "an entry that is no link is the name it is, an empty one is nothing");
    assert!(member_targets("---\ntype: group\n---\n").is_empty() && member_targets(PERSON).is_empty());
}

// spec: PPL-039
#[test]
fn ppl_039_an_entry_that_resolves_to_no_person_note_is_kept_in_the_list_and_ignored() {
    let (v, _d) = vault("unresolved", &[]);
    let text = &v.notes[&p("Team A")].text;
    assert!(member_targets(text).contains(&"Nobody".to_string()), "kept in the list of the note");
    assert_eq!(model::person_notes(&v, &books(), &p("Team A"), text), [p("Ben"), p("Anna")], "ignored in the people, order written");
    // a group among the members is no person either
    let nested = "---\ntype: group\nmembers: [\"[[Team B]]\", \"[[Cara]]\"]\n---\n";
    assert_eq!(model::person_notes(&v, &books(), &p("Team A"), nested), [p("Cara")]);
}

// spec: PPL-039
#[test]
fn ppl_039_a_group_is_a_note_of_an_address_book_and_is_no_person() {
    let (v, _d) = vault("no-person", &[]);
    let books = books();
    assert!(model::is_group_note(&v, &books, &p("Team A")) && model::is_group_note(&v, &books, &p("Team B")));
    assert!(!model::is_group_note(&v, &books, Path::new("Notes/Team C.md")), "the keys of a group outside an address book make no group note");
    assert!(!model::is_group_note(&v, &books, &p("Anna")));
    assert!(model::is_person_note(&v, &books, &p("Anna")) && !model::is_person_note(&v, &books, &p("Team A")));
    // the matching and the lists of people leave the group out
    let contacts = Contacts::index(&v, &books);
    assert_eq!(contacts.find("Team A", ""), None);
    assert_eq!(contacts.find("Anna", ""), Some(p("Anna")));
    let names: Vec<String> = crate::import::people::people_list(&v, &books).into_iter().map(|(n, _)| n).collect();
    assert!(names.contains(&"Ben".to_string()) && !names.iter().any(|n| n.starts_with("Team")), "{names:?}");
}

// spec: PPL-040
#[test]
fn ppl_040_the_index_gives_the_groups_of_a_person_sorted_by_name() {
    let (v, _d) = vault("index", &[]);
    let index = model::Index::build(&v, &books());
    assert_eq!(index.groups_of(&p("Anna")), [p("Team A"), p("Team B")]);
    assert_eq!(index.groups_of(&p("Ben")), [p("Team A")]);
    assert!(index.groups_of(&p("Cara")).is_empty(), "no group, no row");
    assert!(index.groups_of(Path::new("Nobody.md")).is_empty());
    assert!(index.groups_of(Path::new("Notes/Team C.md")).is_empty() && index.groups_of(&p("Team A")).is_empty(), "the keys of a group outside an address book make no group, a group is in no group");
}

// spec: PPL-040
#[test]
fn ppl_040_the_index_of_the_vault_follows_its_notes() {
    let (mut v, d) = vault("cached", &[]);
    model::set_books(&books());
    assert!(model::of_vault(&v).groups_of(&p("Cara")).is_empty());
    std::fs::write(d.join(Path::new("Adressbuch/Team D.md")), "---\ntype: group\nmembers: [\"[[Cara]]\"]\n---\n").unwrap();
    v.rescan();
    assert_eq!(model::of_vault(&v).groups_of(&p("Cara")), [p("Team D")]);
}

// spec: PPL-041
#[test]
fn ppl_041_the_link_is_one_line_and_the_people_are_a_group_block_in_the_order_of_members() {
    assert_eq!(insert::text(How::Link, "[[Team A]]", &["[[Ben]]".into()]), "[[Team A]]");
    assert_eq!(insert::text(How::People, "[[Team A]]", &["[[Ben]]".into(), "[[Anna]]".into()]), "> [!group] [[Team A]]\n> - [[Ben]]\n> - [[Anna]]");
    let (v, _d) = vault("insert", &[]);
    let books = books();
    assert_eq!(insert::for_group(&v, &books, &p("Team A"), None, How::Link).as_deref(), Some("[[Team A]]"));
    assert_eq!(insert::for_group(&v, &books, &p("Team A"), None, How::People).as_deref(), Some("> [!group] [[Team A]]\n> - [[Ben]]\n> - [[Anna]]"), "Nobody has no note: no line, no marker");
    assert_eq!(insert::for_group(&v, &books, &p("Missing"), None, How::Link), None);
    // what is inserted is a block as PPL-042 finds it
    let found = block::find(&insert::for_group(&v, &books, &p("Team B"), None, How::People).unwrap());
    assert_eq!((found.len(), found[0].group.as_str(), found[0].items.len()), (1, "Team B", 1));
}

// spec: PPL-080
#[test]
fn ppl_080_the_block_with_tick_boxes_has_an_open_box_for_every_member_and_an_empty_group_only_its_head() {
    // the break: in `insert::text` pass `false` to `block::render` for `How::Boxes`
    let (v, _d) = vault("boxes", &[("Adressbuch/Empty.md", "---\ntype: group\nmembers: []\n---\n")]);
    let books = books();
    assert_eq!(insert::for_group(&v, &books, &p("Team A"), None, How::Boxes).as_deref(), Some("> [!group] [[Team A]]\n> - [ ] [[Ben]]\n> - [ ] [[Anna]]"));
    assert_eq!(insert::for_group(&v, &books, &p("Empty"), None, How::Boxes).as_deref(), Some("> [!group] [[Empty]]"));
}

const NOTE: &str = "# Meeting\n\n> [!group] [[Team A]]\n> - [[Anna]]\n> - [[Ben]]\n\nAfter the block.\n";

// spec: PPL-042
#[test]
fn ppl_042_a_block_is_found_by_its_group_link_and_ends_at_the_first_line_that_is_not_quoted() {
    let blocks = block::find(NOTE);
    assert_eq!(blocks.len(), 1);
    let b = &blocks[0];
    assert_eq!(b.group, "Team A");
    assert_eq!(&NOTE[b.lines.clone()], "> [!group] [[Team A]]\n> - [[Anna]]\n> - [[Ben]]", "the blank line ends it");
    assert_eq!(b.items.iter().map(|i| i.target.as_str()).collect::<Vec<_>>(), ["Anna", "Ben"]);
    assert_eq!(&NOTE[b.items[1].link.clone()], "[[Ben]]");
    assert_eq!(&NOTE[b.items[0].line.start..b.items[0].link.start], "> - ", "what stands before the link");
    // the end of the text ends it too, with or without a line break; CRLF is kept apart from the lines
    let b = &block::find("> [!group] [[Team A]]\n> - [[Anna]]")[0];
    assert_eq!(b.lines.end, "> [!group] [[Team A]]\n> - [[Anna]]".len());
    let b = &block::find("> [!GROUP]- [[Team A|the team]]\r\n> - [[Anna|A.]]\r\ntext\r\n")[0];
    assert_eq!((b.group.as_str(), b.items[0].target.as_str()), ("Team A", "Anna"), "any case, a fold mark, an alias");
}

// spec: PPL-042
#[test]
fn ppl_042_a_callout_of_another_type_or_without_a_group_link_is_no_block_and_the_front_matter_holds_none() {
    assert!(block::find("> [!note] [[Team A]]\n> - [[Anna]]\n").is_empty());
    assert!(block::find("> [!group] Team A\n> - [[Anna]]\n").is_empty(), "no link, no group");
    assert!(block::find("---\ntitle: x\nnote: |\n  > [!group] [[Team A]]\n---\ntext\n").is_empty());
    // a line of a block without a link, or no list item, is no item but stays inside the block
    let found = block::find("> [!group] [[Team A]]\n> some words\n> - no link here\n> - [[Anna]]\n");
    assert_eq!((found[0].items.len(), found[0].items[0].target.as_str()), (1, "Anna"));
}

/// The names of the vault of these tests as the note `Note.md` writes its links.
fn resolve_map() -> HashMap<String, PathBuf> {
    let mut map: HashMap<String, PathBuf> = ["Team A", "Team B", "Anna", "Ben", "Cara", "Dan"].iter().map(|n| (n.to_string(), p(n))).collect();
    // a Markdown link `[Anna](Anna.md)` names the note by its file name
    map.insert("Anna.md".to_string(), p("Anna"));
    map
}

/// `text` after `change`, as a note that writes these links and says the day is [`DAY`].
fn apply(text: &str, change: &Change, words: &Words) -> Option<String> {
    let links = change.added.iter().map(|a| (a.clone(), format!("[[{}]]", a.file_stem().unwrap().to_string_lossy()))).collect();
    NotePlan { rel: PathBuf::from("Note.md"), changes: vec![change.clone()], resolve: resolve_map(), links }.apply(text, DAY, words)
}

fn change(group: &str) -> Change {
    Change { group: p(group), ..Change::default() }
}

const REMOVED_ANNA: &str = "> - ~~[[Anna]]~~ (removed 2026-12-14)";
const ADDED_CARA: &str = "> - <mark style=\"background: #c6efce;\">[[Cara]] (added 2026-12-14)</mark>";
const CHANGED_BEN: &str = "> - <mark style=\"background: #ffeb9c;\">[[Ben]] (changed 2026-12-14)</mark>";

// spec: PPL-043
#[test]
fn ppl_043_each_marker_is_written_as_plain_markdown_with_the_word_and_the_date() {
    let w = english();
    assert_eq!(markers::content(Mark::Removed, "[[Anna]]", DAY, &w), "~~[[Anna]]~~ (removed 2026-12-14)");
    assert_eq!(markers::content(Mark::Added, "[[Ben]]", DAY, &w), "<mark style=\"background: #c6efce;\">[[Ben]] (added 2026-12-14)</mark>");
    assert_eq!(markers::content(Mark::Changed, "[[Cara]]", DAY, &w), "<mark style=\"background: #ffeb9c;\">[[Cara]] (changed 2026-12-14)</mark>");
    assert_eq!(markers::content(Mark::Removed, "[[Anna]]", DAY, &german()), "~~[[Anna]]~~ (entfernt 2026-12-14)", "the word is the language's");
    // a link with an alias is kept as it is written
    assert_eq!(markers::content(Mark::Added, "[[Ben|B.]]", DAY, &w), "<mark style=\"background: #c6efce;\">[[Ben|B.]] (added 2026-12-14)</mark>");
}

// spec: PPL-043
#[test]
fn ppl_043_the_words_come_from_the_language_files() {
    let en = markers::Words::current();
    assert_eq!((en.removed.as_str(), en.added.as_str(), en.changed.as_str()), ("removed", "added", "changed"));
}

// spec: PPL-045
#[test]
fn ppl_045_a_removed_person_is_marked_on_their_line_and_nothing_else_changes() {
    let c = Change { removed: vec![p("Anna")], ..change("Team A") };
    assert_eq!(apply(NOTE, &c, &english()).unwrap(), NOTE.replace("> - [[Anna]]", REMOVED_ANNA));
}

// spec: PPL-045
#[test]
fn ppl_045_an_added_person_of_a_block_of_tick_boxes_gets_an_open_box() {
    let c = Change { added: vec![p("Cara")], ..change("Team A") };
    let ticked = "> [!group] [[Team A]]\n> - [x] [[Anna]]\n> - [-] [[Ben]] sick\n";
    assert_eq!(apply(ticked, &c, &english()).unwrap(), format!("{ticked}{}\n", ADDED_CARA.replace("> - ", "> - [ ] ")));
}

// spec: PPL-042, PPL-045, TPL-106
#[test]
fn ppl_045_a_group_inside_an_attendee_list_is_updated_there_and_the_lines_of_the_list_stay() {
    let c = Change { added: vec![p("Cara")], ..change("Team A") };
    let text = "> [!attendees]\n> > [!group] [[Team A]]\n> > - [x] [[Anna]]\n> > - [ ] [[Ben]]\n> - [ ] Hand written\n> more\n";
    let want = text.replace("[[Ben]]\n", &format!("[[Ben]]\n> > - [ ] {}\n", ADDED_CARA.trim_start_matches("> - ")));
    assert_eq!(apply(text, &c, &english()).unwrap(), want);
    let empty = "> [!attendees]\n> > [!group] [[Team A]]\n> - [ ] Hand written\n";
    let want = empty.replace("[[Team A]]\n", &format!("[[Team A]]\n> > - [ ] {}\n", ADDED_CARA.trim_start_matches("> - ")));
    assert_eq!(apply(empty, &c, &english()).unwrap(), want, "a group with nobody in it gets an open box too");
}

// spec: PPL-045
#[test]
fn ppl_045_an_added_person_is_appended_at_the_end_of_the_block_marked_added() {
    let c = Change { added: vec![p("Cara")], ..change("Team A") };
    assert_eq!(apply(NOTE, &c, &english()).unwrap(), NOTE.replace("> - [[Ben]]\n", &format!("> - [[Ben]]\n{ADDED_CARA}\n")));
    // at the end of a text with no line break after the block
    let bare = "> [!group] [[Team A]]\n> - [[Anna]]";
    assert_eq!(apply(bare, &c, &english()).unwrap(), format!("{bare}\n{ADDED_CARA}"));
}

// spec: PPL-045
#[test]
fn ppl_045_a_changed_member_is_marked_changed_on_their_line() {
    let c = Change { changed: vec![p("Ben")], ..change("Team A") };
    assert_eq!(apply(NOTE, &c, &english()).unwrap(), NOTE.replace("> - [[Ben]]", CHANGED_BEN));
}

// spec: PPL-045
#[test]
fn ppl_045_a_person_without_a_line_is_not_written_again_unless_added_and_a_line_of_a_non_member_stays() {
    let by_hand = "> [!group] [[Team A]]\n> - [[Anna]]\n> - [[Dan]]\n";
    for c in [Change { removed: vec![p("Ben")], ..change("Team A") }, Change { changed: vec![p("Ben")], ..change("Team A") }] {
        assert_eq!(apply(by_hand, &c, &english()), None, "Ben was deleted by hand: no line, nothing written");
    }
    let added = Change { added: vec![p("Ben")], ..change("Team A") };
    let out = apply(by_hand, &added, &english()).unwrap();
    assert!(out.contains("[[Ben]] (added 2026-12-14)") && out.contains("> - [[Dan]]\n"), "an added person is written, Dan (no member) stays: {out}");
    // a note of another group, or without a block of this one, is left alone
    assert_eq!(apply(NOTE, &Change { removed: vec![p("Anna")], ..change("Team B") }, &english()), None);
    assert_eq!(apply("no block here [[Team A]]\n", &added, &english()), None);
}

// spec: PPL-042, PPL-045
#[test]
fn ppl_045_every_block_of_the_group_is_updated_and_the_blocks_of_other_groups_are_not() {
    let two = format!("{NOTE}\n> [!group] [[Team B]]\n> - [[Anna]]\n\nmiddle\n\n> [!group] [[Team A]]\n> - [[Anna]]\n");
    let c = Change { removed: vec![p("Anna")], ..change("Team A") };
    let out = apply(&two, &c, &english()).unwrap();
    assert_eq!(out.matches(REMOVED_ANNA).count(), 2, "both blocks of Team A");
    assert!(out.contains("> [!group] [[Team B]]\n> - [[Anna]]\n"), "Team B keeps its line");
    assert!(out.contains("\nmiddle\n\n") && out.contains("After the block.\n"), "the text around is as it was");
}

// spec: PPL-043
#[test]
fn ppl_043_a_line_keeps_only_its_latest_state_whatever_the_earlier_marker_or_language() {
    let c = |removed: &[&str], added: &[&str], changed: &[&str]| Change { removed: removed.iter().map(|n| p(n)).collect(), added: added.iter().map(|n| p(n)).collect(), changed: changed.iter().map(|n| p(n)).collect(), ..change("Team A") };
    // removed, then added again before anyone answered: the line is plain again, not a second one (PPL-074)
    let removed = apply(NOTE, &c(&["Anna"], &[], &[]), &german()).unwrap();
    assert!(removed.contains("(entfernt 2026-12-14)"));
    let again = apply(&removed, &c(&[], &["Anna"], &[]), &english()).unwrap();
    assert_eq!(again, NOTE);
    // added, then changed: changed
    let added = apply(NOTE, &c(&[], &["Cara"], &[]), &english()).unwrap();
    let changed = apply(&added, &c(&[], &[], &["Cara"]), &german()).unwrap();
    assert!(changed.contains("<mark style=\"background: #ffeb9c;\">[[Cara]] (geändert 2026-12-14)</mark>") && !changed.contains("added"), "{changed}");
    assert_eq!(changed.matches("[[Cara]]").count(), 1);
    // the same state again on the same day changes nothing
    assert_eq!(apply(&changed, &c(&[], &[], &["Cara"]), &german()), None);
}

const STAMPED: &str = "---\ntype: person\ncreated: 2026-01-01\nmodified: 2026-01-02T10:00:00Z\nsynced: 2026-01-03\nphone: 123\n---\n\nBody\n";

/// Do two states of a note differ in what counts (PPL-044)?
fn real_change(before: &str, after: &str) -> bool {
    change::comparable(before) != change::comparable(after)
}

// spec: PPL-044
#[test]
fn ppl_044_a_stamp_is_no_change_but_a_body_or_another_key_is() {
    assert!(!real_change(STAMPED, STAMPED), "saved without edits");
    let stamps = STAMPED.replace("2026-01-01", "2026-05-05").replace("2026-01-02T10:00:00Z", "2026-12-14T08:00:00Z").replace("2026-01-03", "2026-12-13");
    assert!(!real_change(STAMPED, &stamps), "created, modified and synced alone");
    assert!(!real_change(STAMPED, &STAMPED.replace("modified: 2026-01-02T10:00:00Z\n", "")), "a stamp that is gone");
    assert!(!real_change(&STAMPED.replace("created: 2026-01-01\n", ""), STAMPED), "a stamp that is new");
    assert!(!real_change(STAMPED, &STAMPED.replace("phone: 123", "phone: 123\nupdated: 2026-12-14")), "updated is a stamp too");
    assert!(real_change(STAMPED, &STAMPED.replace("Body", "Body changed")), "the body");
    assert!(real_change(STAMPED, &STAMPED.replace("phone: 123", "phone: 456")), "another key");
    assert!(real_change(STAMPED, &STAMPED.replace("phone: 123\n", "")), "a key that is gone");
    // the front matter's closing line and the text below stay as they are in the comparison
    assert_eq!(change::comparable(STAMPED), "---\ntype: person\nphone: 123\n---\n\nBody");
    assert_eq!(change::comparable("no front matter\n"), "no front matter");
}

const IDENTITIES: &str = "---\ntype: person\nidentities:\n  - source: carddav\n    id: abc\n    synced: 2026-01-01T00:00:00Z\n  - source: ldap\n    synced: 2026-01-01T00:00:00Z\n    dn: x\nname: Anna\n---\n";

// spec: PPL-044
#[test]
fn ppl_044_the_synced_stamps_inside_identities_are_no_change_but_the_rest_of_an_identity_is() {
    let later = IDENTITIES.replace("2026-01-01T00:00:00Z", "2026-12-14T09:00:00Z");
    assert!(!real_change(IDENTITIES, &later));
    assert!(real_change(IDENTITIES, &IDENTITIES.replace("id: abc", "id: abd")));
    assert!(real_change(IDENTITIES, &IDENTITIES.replace("name: Anna", "name: Anne")), "a key after identities");
}

/// What the window finds for a save, as these tests see it: every member resolves to its note, Anna is in Team A and Team B.
fn detect(rel: &str, before: &str, after: &str) -> Vec<Change> {
    if before == after {
        return vec![];
    }
    let note = |text: &str| {
        let state = seen::state_of(text);
        let people = state.members.iter().flatten().map(|n| Some(p(n))).collect();
        seen::Note { state, people }
    };
    let item = seen::Item { rel: p(rel), now: Some(note(after)), before: Some(note(before)) };
    let groups_of = |person: &Path| if person == p("Anna") { vec![p("Team A"), p("Team B")] } else { vec![] };
    let day_of = |_: &Path| DAY.to_string();
    let file = seen::File::default();
    let found = seen::look(&file, &[item], &day_of).changes(&file, &groups_of, &day_of);
    found.into_iter().map(|c| Change { day: None, ..c }).collect()
}

// spec: PPL-044
#[test]
fn ppl_044_a_save_without_edits_or_with_a_stamp_only_changes_no_note() {
    assert!(detect("Anna", PERSON, PERSON).is_empty(), "no edit");
    let stamped = "---\ntype: person\nmodified: 2026-12-14\n---\n\n# Anna\n";
    assert!(detect("Anna", PERSON, stamped).is_empty(), "a stamp added by the save");
    assert!(detect("Anna", stamped, &stamped.replace("12-14", "12-15")).is_empty(), "a stamp changed");
    let group = "---\ntype: group\nmodified: 2026-01-01\nmembers: [\"[[Ben]]\"]\n---\n";
    assert!(detect("Team A", group, &group.replace("2026-01-01", "2026-12-14")).is_empty());
}

// spec: PPL-044
#[test]
fn ppl_044_a_real_change_of_a_person_is_a_change_for_each_group_the_person_is_in() {
    let changes = detect("Anna", PERSON, &PERSON.replace("# Anna", "# Anna Lovelace"));
    assert_eq!(changes, [Change { group: p("Team A"), changed: vec![p("Anna")], ..Change::default() }, Change { group: p("Team B"), changed: vec![p("Anna")], ..Change::default() }]);
    assert!(detect("Ben", PERSON, &PERSON.replace("# Anna", "# B")).is_empty(), "a person in no group changes no block");
}

// spec: PPL-044
#[test]
fn ppl_044_the_members_of_a_group_are_compared_as_person_notes_not_as_written() {
    let before = "---\ntype: group\nmembers:\n  - \"[[Ben]]\"\n  - \"[[Anna]]\"\n---\n";
    let reordered = "---\ntype: group\nmembers: [\"[[Anna]]\", \"[[Ben]]\"]\n---\n";
    assert!(detect("Team A", before, reordered).is_empty(), "order and form do not count");
    let twice = "---\ntype: group\nmembers:\n  - \"[[Ben]]\"\n  - \"[[Ben]]\"\n  - \"[[Anna]]\"\n---\n";
    assert!(detect("Team A", before, twice).is_empty(), "a person twice is one person");
    let grown = "---\ntype: group\nmembers: [\"[[Anna]]\", \"[[Cara]]\"]\n---\n";
    assert_eq!(detect("Team A", before, grown), [Change { group: p("Team A"), added: vec![p("Cara")], removed: vec![p("Ben")], ..Change::default() }]);
    // a note made a group: all are added; a note that stops being one: all are removed
    assert_eq!(detect("Team A", "# plain\n", before)[0].added, [p("Ben"), p("Anna")]);
    assert_eq!(detect("Team A", before, "# plain\n")[0].removed, [p("Ben"), p("Anna")]);
    // another change of the group note changes no block
    assert!(detect("Team A", before, &format!("{before}\nA new text.\n")).is_empty());
}

// spec: PPL-045
#[test]
fn ppl_045_the_changes_of_one_group_are_joined_so_that_a_note_is_written_once() {
    let a = Change { added: vec![p("Cara")], ..change("Team A") };
    let b = Change { added: vec![p("Cara")], changed: vec![p("Ben")], ..change("Team A") };
    assert_eq!(change::merged(vec![a, b, change("Team B")]), [Change { added: vec![p("Cara")], changed: vec![p("Ben")], ..change("Team A") }, change("Team B")]);
}

/// The note `Meeting.md` with a block of Team A, for the plan.
const MEETING: &str = "# Meeting\n\n> [!group] [[Team A]]\n> - [[Ben]]\n> - [[Anna]]\n";

// spec: PPL-046
#[test]
fn ppl_046_the_notes_to_update_are_found_by_the_backlinks_of_the_group_and_hold_a_block_of_it() {
    let (v, _d) =
        vault("plan", &[("Meeting.md", MEETING), ("Folder/Other.md", "> [!group] [[Team A]]\n> - [[Ben]]\n"), ("Links only.md", "see [[Team A]]\n"), ("Unrelated.md", "> [!group] [[Team B]]\n> - [[Anna]]\n"), ("Mentions.md", "Team A\n")]);
    let c = Change { added: vec![p("Cara")], ..change("Team A") };
    let plans = update::plan(&v, &books(), std::slice::from_ref(&c));
    let names: Vec<PathBuf> = plans.iter().map(|n| n.rel.clone()).collect();
    assert_eq!(names, [PathBuf::from("Folder").join("Other.md"), PathBuf::from("Meeting.md")], "a note that links the group without a block, one of another group and one that only names it are not in the plan");
    assert_eq!(plans[1].links[&p("Cara")], "[[Cara]]", "the link of an added person as the note writes it");
    assert_eq!(plans[1].changes, [c]);
    // nothing changed, nothing to update
    assert!(update::plan(&v, &books(), &[change("Team A")]).is_empty());
}

// spec: PPL-046
#[test]
fn ppl_046_a_run_reads_each_note_once_and_writes_only_the_notes_that_change() {
    let c = Change { removed: vec![p("Anna")], ..change("Team A") };
    let plan = |rel: &str| NotePlan { rel: PathBuf::from(rel), changes: vec![c.clone()], resolve: resolve_map(), links: HashMap::new() };
    let disk: HashMap<PathBuf, String> = [("Meeting.md", MEETING), ("Done.md", "> [!group] [[Team A]]\n> - [[Ben]]\n"), ("Gone.md", "")].iter().map(|(r, t)| (PathBuf::from(r), t.to_string())).collect();
    let (mut reads, mut writes): (Vec<PathBuf>, Vec<PathBuf>) = (vec![], vec![]);
    let done = update::run(
        &[plan("Meeting.md"), plan("Done.md"), plan("Missing.md")],
        DAY,
        &english(),
        &mut |rel| {
            reads.push(rel.to_path_buf());
            disk.get(rel).cloned().ok_or_else(|| "no such note".to_string())
        },
        &mut |rel, _| {
            writes.push(rel.to_path_buf());
            Ok(update::Wrote::Done)
        },
    );
    assert_eq!(reads.len(), 3, "each note read once");
    assert_eq!(writes, [PathBuf::from("Meeting.md")], "Done.md has no line of Anna: not written");
    assert_eq!((done.read, done.written.len(), done.failed.len()), (2, 1, 1));
    assert!(done.written[0].1.contains(REMOVED_ANNA) && done.failed[0].0 == Path::new("Missing.md"));
}

// spec: PPL-046
#[test]
fn ppl_046_a_note_that_cannot_be_written_is_reported_and_the_others_go_on() {
    let c = Change { changed: vec![p("Anna")], ..change("Team A") };
    let plan = |rel: &str| NotePlan { rel: PathBuf::from(rel), changes: vec![c.clone()], resolve: resolve_map(), links: HashMap::new() };
    let done = update::run(&[plan("a.md"), plan("b.md")], DAY, &english(), &mut |_| Ok(MEETING.to_string()), &mut |rel, _| if rel == Path::new("a.md") { Err("read-only".to_string()) } else { Ok(update::Wrote::Done) });
    assert_eq!((done.written.len(), done.failed.len()), (1, 1));
    assert_eq!(done.failed[0], (PathBuf::from("a.md"), "read-only".to_string()));
}

// spec: PPL-045
#[test]
fn ppl_045_an_added_line_keeps_the_crlf_of_the_note() {
    let crlf = NOTE.replace('\n', "\r\n");
    let c = Change { added: vec![p("Cara")], ..change("Team A") };
    let out = apply(&crlf, &c, &english()).unwrap();
    assert!(out.contains(&format!("> - [[Ben]]\r\n{}\r\n\r\nAfter", ADDED_CARA)), "{out:?}");
    assert!(!out.replace("\r\n", "").contains('\n'), "no bare line break");
}

// spec: PPL-044
#[test]
fn ppl_044_a_change_inside_a_group_block_of_a_person_note_is_no_change() {
    let before = format!("{PERSON}\n{NOTE}");
    let after = before.replace("> - [[Ben]]", REMOVED_ANNA);
    assert!(!real_change(&before, &after));
    assert!(real_change(&before, &before.replace("After the block.", "After the blocks.")), "text outside a block still counts");
    assert!(detect("Anna", &before, &after).is_empty());
}

// ---- #1466: an update replaces only the link and Shale's own marker, never the text a person wrote on the line ----

const Y_OPEN: &str = "<mark style=\"background: #ffeb9c;\">";
const G_OPEN: &str = "<mark style=\"background: #c6efce;\">";

/// A note with a group block of Team A made of `lines` (each without its line break), and text after it.
fn block_of(lines: &[&str]) -> String {
    format!("# Meeting\n\n> [!group] [[Team A]]\n{}\n\nAfter the block.\n", lines.join("\n"))
}

/// `text` after `mark` was written for `names` (one person or more) in Team A, as an update of the day [`DAY`] in English.
fn mark_in(text: &str, mark: Mark, names: &[&str], words: &Words) -> Option<String> {
    let people: Vec<PathBuf> = names.iter().map(|n| p(n)).collect();
    let c = match mark {
        Mark::Removed => Change { removed: people, ..change("Team A") },
        Mark::Added => Change { added: people, ..change("Team A") },
        Mark::Changed => Change { changed: people, ..change("Team A") },
    };
    apply(text, &c, words)
}

fn anna(text: &str, mark: Mark) -> String {
    mark_in(text, mark, &["Anna"], &english()).expect("the line is written")
}

// spec: PPL-045
#[test]
fn ppl_045_text_after_the_link_stays_in_its_place() {
    // the break: in `update::edit_of` make the `Around::Plain` arm return `item.line.clone()` instead of `item.link.clone()`
    let out = anna(&block_of(&["> - [[Anna]] brings the projector"]), Mark::Changed);
    assert_eq!(out, block_of(&[&format!("> - {Y_OPEN}[[Anna]] (changed {DAY}){CLOSE_MARK} brings the projector")]));
}

const CLOSE_MARK: &str = "</mark>";

// spec: PPL-045
#[test]
fn ppl_045_text_before_the_link_and_a_tick_box_stay() {
    // the break: in `update::edit_of` replace `item.link.clone()` of the Plain arm with `item.line.start..item.link.end`
    assert_eq!(anna(&block_of(&["> - Chair: [[Anna]]"]), Mark::Removed), block_of(&[&format!("> - Chair: ~~[[Anna]]~~ (removed {DAY})")]));
    // the break: in `update::edit_of` make the `Plain` arm return `item.line.clone()` and write the link only
    assert_eq!(anna(&block_of(&["> - [ ] [[Anna]] x"]), Mark::Removed), block_of(&[&format!("> - [ ] ~~[[Anna]]~~ (removed {DAY}) x")]));
}

// spec: PPL-045
#[test]
fn ppl_045_a_second_link_on_the_line_stays_and_a_second_person_is_not_found() {
    // the break: in `update::edit_of` replace the whole `item.line` (the second link goes with it)
    let line = "> - [[Anna]] and [[Ben]] too";
    assert_eq!(anna(&block_of(&[line]), Mark::Removed), block_of(&[&format!("> - ~~[[Anna]]~~ (removed {DAY}) and [[Ben]] too")]));
    // `block::find` reports only the first link of a line: Ben has no line there, so nothing is written for him
    assert_eq!(mark_in(&block_of(&[line]), Mark::Removed, &["Ben"], &english()), None);
    // both in one change: the first link only, and the text is not damaged
    let both = mark_in(&block_of(&[line]), Mark::Removed, &["Anna", "Ben"], &english()).unwrap();
    assert_eq!(both, block_of(&[&format!("> - ~~[[Anna]]~~ (removed {DAY}) and [[Ben]] too")]));
}

// spec: PPL-045
#[test]
fn ppl_045_an_alias_link_and_a_markdown_link_are_replaced_as_written() {
    // the break: in `update::edit_of` write `[[{target}]]` instead of the link bytes of `item.link`
    assert_eq!(anna(&block_of(&["> - [[Anna|A.]] x"]), Mark::Changed), block_of(&[&format!("> - {Y_OPEN}[[Anna|A.]] (changed {DAY}){CLOSE_MARK} x")]));
    assert_eq!(anna(&block_of(&["> - [Anna](Anna.md) x"]), Mark::Added), block_of(&[&format!("> - {G_OPEN}[Anna](Anna.md) (added {DAY}){CLOSE_MARK} x")]));
}

// spec: PPL-045
#[test]
fn ppl_045_crlf_and_trailing_blanks_stay() {
    // To break this test, leave `\r` in each `block::lines_of` line. The appended item splits the last CRLF of the block.
    let crlf = block_of(&["> - [[Anna]] x", "> - [[Ben]]"]).replace('\n', "\r\n");
    let c = Change { removed: vec![p("Anna")], added: vec![p("Cara")], ..change("Team A") };
    let out = apply(&crlf, &c, &english()).unwrap();
    let want = crlf.replace("> - [[Anna]] x", &format!("{REMOVED_ANNA} x")).replace("> - [[Ben]]\r\n", &format!("> - [[Ben]]\r\n{ADDED_CARA}\r\n"));
    assert_eq!(out, want);
    assert_eq!(anna(&block_of(&["> - [[Anna]]   "]), Mark::Removed), block_of(&[&format!("> - ~~[[Anna]]~~ (removed {DAY})   ")]));
}

// spec: PPL-045
#[test]
fn ppl_045_text_with_other_letters_next_to_the_link_stays() {
    // the break: in `markers::around` return a range that is a byte too long or short (slicing inside `ü`), or replace `item.line`
    let out = anna(&block_of(&["> - Vorsitz: äöü [[Anna]]ß 日本語 😀"]), Mark::Changed);
    assert_eq!(out, block_of(&[&format!("> - Vorsitz: äöü {Y_OPEN}[[Anna]] (changed {DAY}){CLOSE_MARK}ß 日本語 😀")]));
}

// spec: PPL-043, PPL-045
#[test]
fn ppl_045_added_then_changed_then_removed_leaves_the_text_once_and_one_marker() {
    // the break: in `update::edit_of` use `Around::Plain` for an exact marker (drop the `Around::Marker` arm), so a second marker is wrapped around the first
    let first = block_of(&["> - Chair: [[Anna]] brings it"]);
    let added = anna(&first, Mark::Added);
    let changed = mark_in(&added, Mark::Changed, &["Anna"], &german()).unwrap();
    assert_eq!(mark_in(&changed, Mark::Changed, &["Anna"], &english()), None, "the same meaning of the same day, in another language (PPL-052)");
    let removed = anna(&changed, Mark::Removed);
    assert_eq!(changed, block_of(&[&format!("> - Chair: {Y_OPEN}[[Anna]] (geändert {DAY}){CLOSE_MARK} brings it")]));
    assert_eq!(removed, block_of(&[&format!("> - Chair: ~~[[Anna]]~~ (removed {DAY}) brings it")]));
    for text in [&added, &changed, &removed] {
        assert_eq!(text.matches("Chair: ").count(), 1);
        assert_eq!(text.matches(" brings it").count(), 1);
        assert_eq!(text.matches("[[Anna]]").count(), 1);
        assert_eq!(text.matches(" (").count(), 1, "one marker: {text}");
    }
    // removed, then added again before anyone answered, comes back to the line as it was (PPL-074)
    assert_eq!(anna(&removed, Mark::Added), first);
}

// spec: PPL-045
#[test]
fn ppl_045_text_typed_inside_a_mark_is_kept_in_its_order_after_the_new_marker() {
    // the break: in `markers::around` return `kept: String::new()` for the `<mark` form
    let line = format!("> - {Y_OPEN}[[Anna]] hi, [[Ben]] (geändert 2026-01-01){CLOSE_MARK} tail");
    let out = anna(&block_of(&[&line]), Mark::Removed);
    assert_eq!(out, block_of(&[&format!("> - ~~[[Anna]]~~ (removed {DAY}) hi, [[Ben]] tail")]));
    // the same day again changes nothing more: the typed text is already outside
    assert_eq!(mark_in(&out, Mark::Removed, &["Anna"], &english()), None);
}

// spec: PPL-043, PPL-045
#[test]
fn ppl_043_a_marker_with_a_word_of_a_language_file_is_replaced_whole_and_any_other_word_is_not_shales() {
    // the break: in `markers::is_word_of` return true for any word (the person's words are then replaced)
    for (stamp_removed, stamp_changed) in [("removed", "changed"), ("entfernt", "geändert")] {
        let line = format!("> - {Y_OPEN}[[Anna]] ({stamp_changed} 2026-01-01){CLOSE_MARK} t");
        assert_eq!(anna(&block_of(&[&line]), Mark::Removed), block_of(&[&format!("> - ~~[[Anna]]~~ (removed {DAY}) t")]));
        let line = format!("> - ~~[[Anna]]~~ ({stamp_removed} 2026-01-01) t");
        assert_eq!(anna(&block_of(&[&line]), Mark::Changed), block_of(&[&format!("> - {Y_OPEN}[[Anna]] (changed {DAY}){CLOSE_MARK} t")]));
    }
    // a word of another language, or a reworded one, is not Shale's: the line stays (the words in use are still Shale's)
    for stamp in ["modifié", "変更", "zuletzt geändert", "изменено", "changed, see mail"] {
        let line = format!("> - {Y_OPEN}[[Anna]] ({stamp} 2026-01-01){CLOSE_MARK} t");
        assert_eq!(mark_in(&block_of(&[&line]), Mark::Removed, &["Anna"], &english()), None, "{stamp}");
    }
    let own = Words { removed: "löschen".into(), added: "neu".into(), changed: "anders".into() };
    let line = format!("> - {Y_OPEN}[[Anna]] (anders 2026-01-01){CLOSE_MARK}");
    assert!(mark_in(&block_of(&[&line]), Mark::Removed, &["Anna"], &own).is_some(), "the words in use are recognised");
    assert_eq!(mark_in(&block_of(&[&line]), Mark::Removed, &["Anna"], &english()), None);
}

// spec: PPL-043, PPL-045
#[test]
fn ppl_043_a_person_s_own_words_in_a_strike_or_a_mark_leave_the_line_as_it_is() {
    // the break: in `markers::is_word_of` return true for any word, or in `around` drop the `mark` argument of `stamp_start`/`word_date`
    let lines = [
        "> - ~~[[Anna]]~~ (moved to Berlin 2026-01-01)".to_string(),
        format!("> - {Y_OPEN}[[Anna]] (changed, see mail 2026-01-01){CLOSE_MARK}"),
        // the word of another form: `~~` only with "removed", green only with "added", yellow only with "changed"
        "> - ~~[[Anna]]~~ (changed 2026-01-01)".to_string(),
        "> - ~~[[Anna]]~~ (added 2026-01-01) x".to_string(),
        format!("> - {Y_OPEN}[[Anna]] (added 2026-01-01){CLOSE_MARK}"),
        format!("> - {G_OPEN}[[Anna]] (changed 2026-01-01){CLOSE_MARK}"),
        format!("> - {G_OPEN}[[Anna]] (removed 2026-01-01){CLOSE_MARK}"),
        format!("> - {Y_OPEN}[[Anna]] (entfernt 2026-01-01){CLOSE_MARK}"),
    ];
    for line in lines {
        let text = block_of(&[&line]);
        for mark in [Mark::Removed, Mark::Changed, Mark::Added] {
            assert_eq!(mark_in(&text, mark, &["Anna"], &english()), None, "{line} / {mark:?}");
        }
    }
}

// spec: PPL-045
#[test]
fn ppl_045_a_mark_of_the_person_inside_shales_mark_leaves_the_line_as_it_is() {
    // the break: in `markers::around` drop the check of `kept` for `<mark` and `</mark`
    for typed in [" a <mark>b</mark> c", " </mark>", " <mark>", " </mark", " <mark x"] {
        let line = format!("> - {Y_OPEN}[[Anna]]{typed} (changed 2026-01-01){CLOSE_MARK} tail");
        assert_eq!(mark_in(&block_of(&[&line]), Mark::Removed, &["Anna"], &english()), None, "{typed}");
    }
}

/// The three words of a language file: the values of `group-marker-removed`, `-added` and `-changed`.
fn words_of_file(text: &str) -> [String; 3] {
    let value = |key: &str| text.lines().find_map(|l| l.strip_prefix(key).and_then(|r| r.trim_start().strip_prefix('='))).map(|v| v.trim().to_string()).unwrap_or_default();
    [value("group-marker-removed"), value("group-marker-added"), value("group-marker-changed")]
}

// spec: PPL-043
#[test]
fn ppl_043_the_known_words_hold_every_word_of_every_language_file() {
    // the break: change a word in `i18n/de.ftl` (`group-marker-changed`) without keeping the old one in `markers::CHANGED_WORDS` and adding the new
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("i18n");
    let mut files = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("ftl") {
            continue;
        }
        files += 1;
        let [removed, added, changed] = words_of_file(&std::fs::read_to_string(&path).unwrap());
        let in_file = Words { removed, added, changed };
        let none = Words { removed: String::new(), added: String::new(), changed: String::new() };
        for mark in [Mark::Removed, Mark::Added, Mark::Changed] {
            // the marker as this language writes it is Shale's own, with no `Words` in use that names its word
            let line = format!("> - {} t", markers::content(mark, "[[Anna]]", "2026-01-01", &in_file));
            let out = mark_in(&block_of(&[&line]), Mark::Changed, &["Anna"], &none);
            assert!(out.is_some(), "{}: the word of {mark:?} is not in the known words of markers.rs (keep the old word there and add the new one)", path.display());
        }
    }
    assert!(files >= 2, "the language files were not found in {}", dir.display());
}

// spec: PPL-043, PPL-045
#[test]
fn ppl_045_a_marker_that_is_not_shales_exact_form_leaves_the_line_as_it_is() {
    // the break: in `markers::around` return `Around::Plain` instead of `Around::Foreign` (the link would be wrapped again)
    let lines = [
        format!("> - {Y_OPEN}[[Anna]] (changed){CLOSE_MARK}"),
        format!("> - {Y_OPEN}[[Anna]] (changed 2026-1-1){CLOSE_MARK}"),
        format!("> - {Y_OPEN}[[Anna]] (changed 2026-01-01"),
        format!("> - {Y_OPEN}[[Anna]] (changed 2026-01-01) </mark>"),
        format!("> - {Y_OPEN}[[Anna]] (changed 2026-01-01) x{CLOSE_MARK}"),
        "> - <mark style=\"background: #ffffff;\">[[Anna]] (changed 2026-01-01)</mark>".to_string(),
        "> - <mark>[[Anna]]</mark>".to_string(),
        "> - <mark>mine [[Anna]] (changed 2026-01-01)</mark>".to_string(),
        "> - ~~[[Anna]]~~ done".to_string(),
        "> - ~~[[Anna]]~~ (removed)".to_string(),
        "> - ~~[[Anna]]".to_string(),
        "> - ~~ [[Anna]]~~ (removed 2026-01-01)".to_string(),
        "> - ~~[[Anna]]~~ (re(moved) 2026-01-01)".to_string(),
        "> - [[Anna]]~~ x".to_string(),
    ];
    for line in lines {
        let text = block_of(&[&line]);
        for mark in [Mark::Removed, Mark::Changed, Mark::Added] {
            assert_eq!(mark_in(&text, mark, &["Anna"], &english()), None, "{line} / {mark:?}: not Shale's own marker, every byte stays, an added person is not appended a second time");
        }
    }
}

// spec: PPL-045
#[test]
fn ppl_045_the_same_day_twice_gives_no_second_write() {
    // To break this test, return `Some(now)` from `NotePlan::apply` even when the final bytes are unchanged.
    for mark in [Mark::Removed, Mark::Changed, Mark::Added] {
        let once = anna(&block_of(&["> - [[Anna]] note"]), mark);
        assert_eq!(mark_in(&once, mark, &["Anna"], &english()), None, "{mark:?}");
    }
}

// spec: PPL-045
#[test]
fn ppl_045_one_person_in_two_lists_of_a_change_is_written_once_and_the_text_is_whole() {
    // the break: in `update::block_edits` push an edit for each list (drop the `chosen` map): two edits with the same range corrupt the line
    let text = block_of(&["> - a [[Anna]] b", "> - [[Ben]]"]);
    let c = Change { removed: vec![p("Anna")], changed: vec![p("Anna"), p("Ben")], added: vec![], ..change("Team A") };
    let out = apply(&text, &c, &english()).unwrap();
    assert_eq!(out, block_of(&[&format!("> - a ~~[[Anna]]~~ (removed {DAY}) b"), &format!("> - {Y_OPEN}[[Ben]] (changed {DAY}){CLOSE_MARK}")]));
    let c = Change { removed: vec![p("Anna")], changed: vec![p("Anna")], added: vec![p("Anna")], ..change("Team A") };
    assert_eq!(apply(&text, &c, &english()).unwrap(), block_of(&[&format!("> - a {G_OPEN}[[Anna]] (added {DAY}){CLOSE_MARK} b"), "> - [[Ben]]"]));
}

// spec: PPL-042, PPL-045
#[test]
fn ppl_045_the_same_person_on_two_lines_has_only_the_first_line_marked_and_a_nested_line_is_its_own_line() {
    // the break: in `update::line_of` take every matching item, or in `block::find` give nested lines no item
    let twice = block_of(&["> - [[Anna]] one", "> - [[Anna]] two"]);
    assert_eq!(anna(&twice, Mark::Removed), block_of(&[&format!("> - ~~[[Anna]]~~ (removed {DAY}) one"), "> - [[Anna]] two"]));
    // `block::find` reads a nested line `>   - …` as a line of the block (the quote marks and blanks stand before the link); a nested line without a link has no item
    let nested = block_of(&["> - [[Anna]] one", ">   - phone 123", ">   - [[Ben]] two"]);
    let items = block::find(&nested).remove(0).items;
    assert_eq!(items.len(), 2);
    assert_eq!(&nested[items[1].line.start..items[1].link.start], ">   - ", "the quote marks and blanks stand before the link");
    assert_eq!(anna(&nested, Mark::Removed), block_of(&[&format!("> - ~~[[Anna]]~~ (removed {DAY}) one"), ">   - phone 123", ">   - [[Ben]] two"]));
    assert_eq!(mark_in(&nested, Mark::Changed, &["Ben"], &english()).unwrap(), block_of(&["> - [[Anna]] one", ">   - phone 123", &format!(">   - {Y_OPEN}[[Ben]] (changed {DAY}){CLOSE_MARK} two")]));
}

// spec: PPL-045
#[test]
fn ppl_045_removing_the_markers_leaves_every_byte_outside_the_link_as_it_was() {
    // To break the last assertion, drop `kept` from the replacement in `update::edit_of`.
    let shapes = [
        ("> - [[Anna]]", "[[Anna]]"),
        ("> - [[Anna]] brings the projector", "[[Anna]]"),
        ("> - Chair: [[Anna]]", "[[Anna]]"),
        ("> - [ ] [[Anna]] x", "[[Anna]]"),
        ("> - [[Anna]] and [[Ben]]", "[[Anna]]"),
        ("> - [[Anna|A.]] ä", "[[Anna|A.]]"),
        ("> - [Anna](Anna.md) é", "[Anna](Anna.md)"),
        ("> - [[Anna]]   ", "[[Anna]]"),
        ("> * 日本 [[Anna]] 😀 x", "[[Anna]]"),
        (">   - [[Anna]]", "[[Anna]]"),
    ];
    for (line, link) in shapes {
        for mark in [Mark::Removed, Mark::Added, Mark::Changed] {
            for eol in ["\n", "\r\n"] {
                let text = block_of(&[line]).replace('\n', eol);
                let out = mark_in(&text, mark, &["Anna"], &english()).unwrap();
                let content = markers::content(mark, link, DAY, &english());
                assert_eq!(out.replacen(&content, "", 1), text.replacen(link, "", 1), "{line:?} {mark:?}");
                // and a second state on top keeps the same outside bytes
                let next = mark_in(&out, Mark::Changed, &["Anna"], &german()).unwrap_or(out.clone());
                let again = markers::content(Mark::Changed, link, DAY, &german());
                if next != out {
                    assert_eq!(next.replacen(&again, "", 1), text.replacen(link, "", 1), "{line:?} {mark:?} then changed");
                }
            }
        }
    }
    let prior = block_of(&[&format!("> - Chair: {Y_OPEN}[[Anna]] ä, [[Ben]] (changed 2026-01-01){CLOSE_MARK} tail")]);
    let out = anna(&prior, Mark::Removed);
    let removed = markers::content(Mark::Removed, "[[Anna]]", DAY, &english());
    assert_eq!(out.replacen(&removed, "", 1), block_of(&["> - Chair:  ä, [[Ben]] tail"]));
}

/// Anna's line after a change of `mark` that happened on `day`, with what this device knew of her before.
fn late(line: &str, mark: Mark, day: &str, looked: Option<change::Looked>) -> Option<String> {
    let anna = p("Anna");
    let seen = looked.map(|l| (anna.clone(), l)).into_iter().collect();
    let mut c = Change { day: Some(day.to_string()), seen, ..change("Team A") };
    match mark {
        Mark::Removed => c.removed = vec![anna],
        Mark::Added => c.added = vec![anna],
        Mark::Changed => c.changed = vec![anna],
    }
    apply(&block_of(&[line]), &c, &english())
}

// spec: PPL-052
#[test]
fn ppl_052_a_later_day_and_the_same_state_of_the_same_day_are_left_and_the_latest_state_of_a_day_wins() {
    // the break: drop the first `return None` of the marker arm of `update::edit_of`
    let marked = |day: &str| format!("> - {Y_OPEN}[[Anna]] (changed {day}){CLOSE_MARK}");
    assert_eq!(late(&marked("2026-12-20"), Mark::Removed, "2026-12-14", None), None, "a later day");
    assert_eq!(late(&marked("2026-12-14"), Mark::Changed, "2026-12-14", None), None, "the same day, the same meaning");
    let german = format!("> - {Y_OPEN}[[Anna]] (geändert 2026-12-14){CLOSE_MARK}");
    assert_eq!(late(&german, Mark::Changed, "2026-12-14", None), None, "a marker in the other language is the same meaning");
    assert_eq!(late(&marked("2026-12-14"), Mark::Removed, "2026-12-14", None), Some(block_of(&["> - ~~[[Anna]]~~ (removed 2026-12-14)"])), "the same day, another meaning");
    assert_eq!(late(&marked("2026-12-10"), Mark::Changed, "2026-12-14", None), Some(block_of(&[&marked("2026-12-14")])), "an earlier day");
}

// spec: PPL-053
#[test]
fn ppl_053_a_changed_marker_of_another_device_counts_as_the_same_change() {
    // the break: drop the second `return None` of the marker arm of `update::edit_of`
    let looked = |since: &str, marked: Option<&str>| Some(change::Looked { since: since.into(), marked: marked.map(Into::into) });
    let changed = format!("> - {Y_OPEN}[[Anna]] (changed 2026-12-12){CLOSE_MARK}");
    assert_eq!(late(&changed, Mark::Changed, "2026-12-14", looked("2026-12-10", None)), None, "marked since this device last looked: the first date stays");
    assert!(late(&changed, Mark::Changed, "2026-12-14", looked("2026-12-13", None)).is_some(), "older than the last look: a new change");
    assert!(late(&changed, Mark::Changed, "2026-12-14", looked("2026-12-10", Some("2026-12-12"))).is_some(), "a marker this device wrote itself");
    assert!(late(&changed, Mark::Changed, "2026-12-14", None).is_some(), "a save in this window");
    for (line, mark) in [("> - ~~[[Anna]]~~ (removed 2026-12-12)".to_string(), Mark::Changed), (changed.clone(), Mark::Removed)] {
        assert!(late(&line, mark, "2026-12-14", looked("2026-12-10", None)).is_some(), "{line}: removed or added is never taken as the same");
    }
}

// spec: PPL-053
#[test]
fn ppl_053_a_listed_name_that_resolves_to_no_note_here_is_no_removal() {
    let text = "---\ntype: group\nmembers:\n  - \"[[Anna]]\"\n  - \"[[Ben]]\"\n---\n\n# Team A\n";
    let note = |people: Vec<Option<PathBuf>>| seen::Note { state: seen::state_of(text), people };
    let day = |_: &Path| "2026-12-16".to_string();
    let look = |file: &seen::File, now: seen::Note| seen::look(file, &[seen::Item { rel: p("Team A"), now: Some(now), before: None }], &day);
    let mut file = seen::File::default();
    let first = look(&file, note(vec![Some(p("Anna")), Some(p("Ben"))]));
    file.apply(first.records);
    // Anna's note is not on this device: the list still names her
    let missing = look(&file, note(vec![None, Some(p("Ben"))]));
    assert!(missing.groups.is_empty(), "{:?}", missing.groups);
    file.apply(missing.records);
    // and her note arriving later is no addition
    let back = look(&file, note(vec![Some(p("Anna")), Some(p("Ben"))]));
    assert!(back.groups.is_empty(), "{:?}", back.groups);
}

// spec: SYNC-133
#[test]
fn sync_133_a_conflict_copy_of_a_person_or_group_is_no_second_one() {
    let copy = "Adressbuch/Anna (conflict 2026-11-14 1200).md";
    let text = "---\ntype: person\nemail: anna@example.org\n---\n";
    let more = [("Adressbuch/Anna.md", text), (copy, text), ("Adressbuch/Team B (conflict 2026-11-14 1200).md", GROUP_B), ("Adressbuch/Dora (conflict 2026-11-14 1200).md", "---\ntype: person\nemail: dora@example.org\n---\n")];
    let (vault, _d) = vault("copies", &more);
    let books = books();
    assert!(!model::is_person_note(&vault, &books, Path::new(copy)));
    assert!(!model::is_group_note(&vault, &books, &p("Team B (conflict 2026-11-14 1200)")));
    // a copy whose original is gone is a person like any other
    let orphan = p("Dora (conflict 2026-11-14 1200)");
    assert!(model::is_person_note(&vault, &books, &orphan));
    let index = model::Index::build(&vault, &books);
    assert_eq!(index.groups_of(&p("Anna")), [p("Team A"), p("Team B")]);
    let written = "---\nmembers:\n  - \"[[Anna (conflict 2026-11-14 1200)]]\"\n---\n";
    assert!(model::person_notes(&vault, &books, &p("Team A"), written).is_empty());
    // the lists of addresses and of the attendees of an event
    let people = crate::import::people::people_list(&vault, &books);
    assert_eq!(people.iter().filter(|(_, e)| e == "anna@example.org").count(), 1, "{people:?}");
    assert_eq!(people.iter().filter(|(n, _)| n == "Anna").count(), 1, "{people:?}");
    assert!(people.iter().any(|(_, e)| e == "dora@example.org"), "{people:?}");
}

const HAND: &str = "---\ntype: group\nmembers: [[261212_Anna|Anna]], [[261212_Ben|Ben]], [[Carl]], [[Dana|Dana]]\n---\n";

/// A vault whose group Hand is written by hand as one row of links, and whose people Anna and Ben have dated file names.
fn hand(tag: &str) -> (Vault, test_dir::TestDir) {
    vault(tag, &[("Adressbuch/261212_Anna.md", PERSON), ("Adressbuch/261212_Ben.md", PERSON), ("Adressbuch/Carl.md", PERSON), ("Adressbuch/Dana.md", PERSON), ("Adressbuch/Hand.md", HAND)])
}

// spec: PPL-070, PPL-072
#[test]
fn ppl_070_every_member_of_a_row_of_links_is_a_member_with_the_name_written_for_them() {
    let (v, _d) = hand("row");
    assert_eq!(member_targets(HAND), ["261212_Anna", "261212_Ben", "Carl", "Dana"]);
    let block = insert::for_group(&v, &books(), &p("Hand"), None, How::People).unwrap();
    assert_eq!(block, "> [!group] [[Hand]]\n> - [[261212_Anna|Anna]]\n> - [[261212_Ben|Ben]]\n> - [[Carl]]\n> - [[Dana|Dana]]");
    assert!(insert::not_found(&v, &books(), &p("Hand")).is_empty());
    assert_eq!(member_targets("---\nmembers: [[Anna]]\n---\n"), ["Anna"]);
    assert_eq!(member_targets("---\nmembers: [[Doe, Anna]]\n---\n"), ["Doe, Anna"]);
    assert_eq!(member_targets("---\nmembers: \"[[Anna]], [[Ben]]\"\n---\n"), ["Anna", "Ben"], "a row in quotes is each of them");
}

// spec: PPL-071
#[test]
fn ppl_071_the_members_that_no_person_note_answers_to_are_named() {
    let (v, _d) = vault("missing", &[("Adressbuch/Hand.md", "---\nmembers: [[Anna]], [[Carl]], [[x|Dana]], [[Carl]]\n---\n")]);
    assert_eq!(insert::not_found(&v, &books(), &p("Hand")), ["Carl", "Dana"]);
}

// spec: PPL-072
#[test]
fn ppl_072_an_added_line_keeps_the_name_the_group_writes() {
    let (v, _d) = vault("alias", &[("Adressbuch/261212_Anna.md", PERSON), ("Adressbuch/Hand.md", "---\nmembers: [[261212_Anna|Anna]]\n---\n"), ("Meet.md", "> [!group] [[Hand]]\n> - [[Ben]]\n")]);
    let c = Change { added: vec![p("261212_Anna")], ..change("Hand") };
    let plans = update::plan(&v, &books(), std::slice::from_ref(&c));
    assert_eq!(plans[0].links[&p("261212_Anna")], "[[261212_Anna|Anna]]");
}

// spec: PPL-041
#[test]
fn ppl_041_groups_of_one_name_are_told_apart_by_their_book_then_by_their_path() {
    // the break: in `labelled` let `shared` answer false
    let team = "---\ntype: group\n---\n";
    let (v, _d) = vault("same-name", &[("Work/Team A.md", team), ("Work/Sub/Team A.md", team)]);
    let books = vec![BOOK.to_string(), "Work".to_string()];
    let named = vec![(BOOK.to_string(), "Home".to_string()), ("Work".to_string(), "Office".to_string())];
    let labels: Vec<String> = model::labelled(&v, &books, &named).into_iter().map(|(_, label)| label).collect();
    assert_eq!(labels, ["Team A (Home)", "Team A (Work/Sub/Team A.md)", "Team A (Work/Team A.md)", "Team B"]);
}
