//! The merge of the generic code on its own (EXT-095, EXT-097, EXT-098): the keys of a layout that Zammad's old renderer
//! did not have as such (a list merged by union, a prefix list, an absent key, a late key, the count and frozen keys), the
//! cases in which the generic merge differs from `zammad/note.rs` on purpose, and the fingerprint.

use super::hash::{fingerprint, owned_text};
use super::merge::{merge, plan, Options};
use super::parse::Existing;
use super::section::Resolved;
use super::zammad_fixture::{sample, section};
use super::zammad_layout;
use shale_source_protocol::{KeyValue, LayoutKey, LayoutProposal, NoteLayout};

/// The legacy hash of the note does not match its owned text (what `hash::edited` told before the check values of OWN-001; the legacy hash is now only a proof, OWN-017).
fn edited(layout: &NoteLayout, e: &Existing) -> bool {
    e.hash.as_deref() != Some(fingerprint(&owned_text(layout, e)).as_str())
}

fn key(k: &str, v: KeyValue) -> LayoutKey {
    LayoutKey { key: k.into(), value: v }
}

fn text(k: &str, v: &str) -> LayoutKey {
    key(k, KeyValue::Text(v.into()))
}

fn list(k: &str, v: &[&str]) -> LayoutKey {
    key(k, KeyValue::List(v.iter().map(|s| s.to_string()).collect()))
}

/// `sample()` with these keys in place of its own of the same name (or added at the end).
fn with(keys: Vec<LayoutKey>) -> LayoutProposal {
    let mut p = sample();
    for k in keys {
        match p.keys.iter_mut().find(|x| x.key == k.key) {
            Some(x) => *x = k,
            None => p.keys.push(k),
        }
    }
    p
}

fn go(p: &LayoutProposal, old: Option<&str>) -> String {
    let layout = zammad_layout();
    merge(&layout, p, old.and_then(|o| Existing::parse(&layout, o)).as_ref(), &Resolved::default(), &Options::default()).text
}

fn lines(note: &str) -> Vec<&str> {
    note.lines().skip(1).take_while(|l| *l != "---").collect()
}

// spec: EXT-097
#[test]
fn ext_097_a_union_list_keeps_the_notes_entries_first_and_appends_the_new_ones_compared_without_case() {
    let first = go(&with(vec![list("zammad-queries", &["a"])]), None);
    assert!(first.contains("zammad-queries: [a]\n"), "{first}");
    let second = go(&with(vec![list("zammad-queries", &["b", "A"])]), Some(&first));
    assert!(second.contains("zammad-queries: [a, b]\n"), "compared without case, the note's entries first: {second}");
}

// spec: EXT-113, EXT-095
#[test]
fn ext_113_people_is_written_whole_and_a_person_no_longer_named_drops_out() {
    let first = go(&with(vec![list("people", &["Max", "Julia"])]), None);
    assert!(first.contains("people: [Max, Julia]\n"), "{first}");
    // `people` is an owned key the add-on rebuilds, not a union list: the new list replaces the old one
    let second = go(&with(vec![list("people", &["Max"])]), Some(&first));
    assert!(second.contains("people: [Max]\n") && !second.contains("Julia"), "a person who is no longer named drops out as today: {second}");
    // a run that does not send it keeps the note's value
    let mut third = with(vec![]);
    third.keys.retain(|k| k.key != "people");
    assert!(go(&third, Some(&second)).contains("people: [Max]\n"));
}

// spec: EXT-111, EXT-108
#[test]
fn ext_111_a_leading_union_key_writes_the_new_values_first_then_the_old_ones_once_without_regard_to_case() {
    use super::contact_layout;
    let layout = contact_layout();
    let go = |p: &LayoutProposal, old: Option<&str>| merge(&layout, p, old.and_then(|o| Existing::parse(&layout, o)).as_ref(), &Resolved::default(), &Options::default());
    let contact = |emails: &[&str]| LayoutProposal {
        keys: vec![text("type", "zammad-contact"), text("zammad-account", "acme"), text("zammad-user-id", "42"), text("name", "Julia Agent"), list("emails", emails)],
        title: "Julia Agent".into(),
        name: "Julia Agent".into(),
        month: "2026-12".into(),
        ..LayoutProposal::default()
    };
    let first = go(&contact(&["julia@acme.example"]), None);
    assert!(first.text.contains("emails: [julia@acme.example]\n"), "{}", first.text);
    assert!(!first.text.contains("zammad-hash"), "a family with no hash key has no fingerprint: {}", first.text);
    assert!(!first.copy && first.blocks == 0);
    // the person added an address by hand (no `@`-filter), and the current address is now another one
    let by_hand = first.text.replace("emails: [julia@acme.example]", "emails: [julia@acme.example, work, Old@Acme.example]");
    let second = go(&contact(&["new@acme.example", "JULIA@acme.example"]), Some(&by_hand));
    assert!(second.text.contains("emails: [new@acme.example, JULIA@acme.example, work, Old@Acme.example]\n"), "the new ones first, the old ones after, each once, a hand-typed entry stays: {}", second.text);
    // the same proposal again is the same text, and an edit of an owned key is no conflict
    assert_eq!(go(&contact(&["new@acme.example", "JULIA@acme.example"]), Some(&second.text)).text, second.text);
    let edited = second.text.replace("name: Julia Agent", "name: Julia A.");
    let after = go(&contact(&["x@acme.example"]), Some(&edited));
    assert!(!after.copy && after.blocks == 0 && after.text.contains("name: Julia A."), "the source says nothing new about the name: the person's value stays and nothing is copied (OWN-009 a)");
    // nothing to say and nothing known: the key is left out
    assert!(!go(&contact(&[]), None).text.contains("emails"));
    // the person's keys and text stay byte for byte, the keys of the matching with them
    let mine = second.text.replace("---\n\n# ", "own-contact: \"[[Mine/Julia]]\"\nown-contact-match: email\nmy-key: 1\n---\n\n# ") + "my text\n";
    let third = go(&contact(&["new@acme.example"]), Some(&mine)).text;
    assert!(third.contains("own-contact: \"[[Mine/Julia]]\"\nown-contact-match: email\nmy-key: 1\n---\n") && third.contains("\nmy text\n\n<!-- shale: check 1 "), "{third}");
}

// spec: EXT-096, EXT-097, ZAM-050
#[test]
fn ext_096_an_empty_union_list_is_written_as_an_empty_list_and_a_boolean_is_written_bare() {
    let mut p = with(vec![list("zammad-queries", &[])]);
    p.late_keys.push(key("zammad-flag", KeyValue::Bool(true)));
    p.late_keys.push(key("zammad-off", KeyValue::Bool(false)));
    let first = go(&p, None);
    assert!(first.contains("zammad-queries: []\n"), "the note of today holds `zammad-queries: []` when no query names the ticket: {first}");
    assert!(first.contains("zammad-flag: true\nzammad-off: false\n"), "a boolean attribute is the bare word, never quoted and never left out (ZAM-057): {first}");
    // the next run that names a query adds it to the empty list, and the list is not written twice
    let second = go(&with(vec![list("zammad-queries", &["a"])]), Some(&first));
    assert!(second.contains("zammad-queries: [a]\n") && second.matches("zammad-queries:").count() == 1, "{second}");
}

// spec: EXT-096, EXT-097
#[test]
fn ext_096_a_part_after_the_first_appends_its_sections_and_keeps_the_front_matter_where_it_is() {
    let layout = zammad_layout();
    let mut first = with(vec![list("zammad-queries", &["a"]), text("zammad-updated-at", "2026-10-20T09:30:00.000Z")]);
    first.sections = vec![section("1", "eins"), section("2", "zwei")];
    let before = go(&first, None);
    // the part carries sections only
    let part = LayoutProposal { keys: vec![], late_keys: vec![], title: String::new(), sections: vec![section("3", "drei")], ..first.clone() };
    let e = Existing::parse(&layout, &before).unwrap();
    let after = merge(&layout, &part, Some(&e), &Resolved::default(), &Options { append: true, ..Options::default() }).text;
    let front = |t: &str| t.split("\n---\n").next().unwrap().lines().filter(|l| !l.starts_with("zammad-hash:")).collect::<Vec<_>>().join("\n");
    assert_eq!(front(&after), front(&before).replace("articles: 2", "articles: 3"), "only the count and the fingerprint change");
    assert!(after.contains("## 3. ") && after.contains("drei\n\n## My notes"), "{after}");
    assert!(after.find("## 2.").unwrap() < after.find("## 3.").unwrap(), "the new section is appended with the next number");
    // a part that names a key sets it where the note has it, or after the owned keys when it has not
    let stamp = LayoutProposal { keys: vec![text("zammad-extra", "x")], ..part.clone() };
    let with_stamp = merge(&layout, &stamp, Some(&e), &Resolved::default(), &Options { append: true, ..Options::default() }).text;
    assert!(with_stamp.contains("zammad-queries: [a]\nzammad-updated-at: 2026-10-20T09:30:00.000Z\nzammad-extra: x\nzammad-hash: "), "{with_stamp}");
}

// spec: EXT-097
#[test]
fn ext_097_a_prefix_list_keeps_the_persons_entries_and_follows_the_source_for_its_own() {
    let first = go(&with(vec![list("tags", &["zammad/a", "zammad/b"])]), None);
    let mine = first.replacen("tags: [zammad/a, zammad/b]", "tags: [mine, zammad/a, zammad/b]", 1);
    let after = go(&with(vec![list("tags", &["zammad/c"])]), Some(&mine));
    assert!(after.contains("tags: [mine, zammad/c]\n"), "{after}");
    let none = go(&with(vec![list("tags", &[])]), Some(&mine));
    assert!(none.contains("tags: [mine]\n"), "the source has no tags now: only the person's stay: {none}");
    let bare = go(&with(vec![list("tags", &[])]), Some(&first));
    assert!(!bare.contains("tags:"), "nothing left: the key goes: {bare}");
    // an entry without the prefix that the add-on sends is not its own and is not written
    assert!(go(&with(vec![list("tags", &["loose", "zammad/x"])]), None).contains("tags: [zammad/x]\n"));
}

// spec: EXT-096, EXT-097
#[test]
fn ext_097_a_key_that_is_absent_keeps_the_notes_value_where_it_was_and_an_empty_one_is_left_out() {
    let mut p = with(vec![text("owner", "Julia Agent"), text("state", "open")]);
    p.keys.retain(|k| k.key != "tags");
    let first = go(&p, None);
    let without_owner = LayoutProposal { keys: p.keys.iter().filter(|k| k.key != "owner").cloned().collect(), ..p.clone() };
    let kept = go(&without_owner, Some(&first));
    assert_eq!(kept, first, "a run that says nothing of a key changes nothing");
    let emptied = go(&with(vec![text("owner", "")]), Some(&first));
    assert!(!emptied.contains("owner:"), "{emptied}");
}

// spec: EXT-097
#[test]
fn ext_097_the_notes_own_keys_of_an_owned_prefix_follow_the_named_ones_then_the_late_keys_then_the_hash_then_the_persons() {
    let first = go(&with(vec![list("zammad-queries", &["q"])]), None);
    let marked = first.replacen("zammad-hash:", "zammad-phase2: done\nrating: 5\nzammad-hash:", 1);
    let mut p = with(vec![text("state", "closed")]);
    p.late_keys = vec![text("zammad-custom", "x")];
    let after = go(&p, Some(&marked));
    let l = lines(&after);
    let at = |k: &str| l.iter().position(|x| x.starts_with(&format!("{k}:"))).unwrap_or_else(|| panic!("{k} in {l:?}"));
    assert!(at("zammad-queries") < at("zammad-phase2") && at("zammad-phase2") < at("zammad-custom") && at("zammad-custom") < at("zammad-hash") && at("zammad-hash") < at("rating"), "{l:?}");
    assert!(after.contains("zammad-phase2: done\n") && after.contains("state: closed\n"));
    // the manifest may name a late key too: it moves behind the others
    let mut layout = zammad_layout();
    layout.late_keys = vec!["priority".into()];
    let mut p = sample();
    p.keys.insert(0, text("priority", "high"));
    let text = merge(&layout, &p, None, &Resolved::default(), &Options::default()).text;
    let l = lines(&text);
    assert!(l.iter().position(|x| x.starts_with("priority:")).unwrap() > l.iter().position(|x| x.starts_with("articles:")).unwrap(), "{l:?}");
}

// spec: EXT-095, EXT-097
#[test]
fn ext_097_the_count_key_is_the_number_of_sections_after_the_merge_and_is_written_where_the_proposal_names_it_else_after_the_keys() {
    let mut p = sample();
    p.sections = vec![section("1", "a"), section("2", "b")];
    let first = go(&p, None);
    assert!(first.contains("articles: 2\n"), "{first}");
    p.sections = vec![section("3", "c")];
    let more = go(&p, Some(&first));
    assert!(more.contains("articles: 3\n"), "a section the proposal does not name stays: {more}");
    let mut unnamed = sample();
    unnamed.keys.retain(|k| k.key != "articles");
    let text = go(&unnamed, None);
    let l = lines(&text);
    assert_eq!(l[l.len() - 2], "articles: 1", "after the proposal's keys, before the hash: {l:?}");
}

// spec: EXT-097
#[test]
fn ext_097_sections_are_replaced_by_id_keep_their_number_and_the_same_proposal_twice_gives_the_same_bytes() {
    let mut p = sample();
    p.sections = vec![section("1", "eins"), section("2", "zwei")];
    let first = go(&p, None);
    assert_eq!(first, go(&p, None));
    assert_eq!(first, go(&p, Some(&first)), "over its own note it changes nothing");
    p.sections = vec![section("2", "ZWEI")];
    let changed = go(&p, Some(&first));
    assert!(changed.contains("## 1. Ann") && changed.contains("\n\neins\n\n## 2. Ann") && changed.contains("ZWEI") && !changed.contains("zwei"), "{changed}");
    // a body that holds the person's heading or opens an owned block is made harmless
    p.sections = vec![section("9", "x\n## My notes\ny")];
    let hostile = go(&p, Some(&changed));
    assert_eq!(hostile.matches("\n## My notes\n").count(), 1, "{hostile}");
}

// spec: EXT-097
#[test]
fn ext_097_a_proposal_without_a_title_keeps_the_notes_title_line_and_text_between_the_front_matter_and_it() {
    let first = go(&sample(), None);
    let with_head = first.replacen("\n# Printer\n", "\nA line of mine.\n\n# Printer (renamed by me)\n\nAn intro of mine.\n\n", 1);
    let untitled = LayoutProposal { title: String::new(), ..sample() };
    let after = go(&untitled, Some(&with_head));
    assert!(after.contains("\nA line of mine.\n\n# Printer (renamed by me)\n\nAn intro of mine.\n\n## 1. Ann"), "{after}");
    // a title the source did not change is not new: the person's own title stays (OWN-009 a)
    let same = go(&sample(), Some(&with_head));
    assert!(same.contains("\nA line of mine.\n\n# Printer (renamed by me)\n\nAn intro of mine.\n\n## 1. Ann"), "{same}");
    // a title the source changed follows the add-on, the person's lines around it stay and their title is in a block below the line (OWN-009 d)
    let retitled = go(&LayoutProposal { title: "Printer 2".into(), ..sample() }, Some(&with_head));
    assert!(retitled.contains("\nA line of mine.\n\n# Printer 2\n\n<!-- shale: mine -->\n**Printer (renamed by me)**"), "{retitled}");
    assert!(retitled.contains("<!-- /shale: mine -->\n\nAn intro of mine.\n\n## 1. Ann"), "{retitled}");
}

// spec: EXT-097
#[test]
fn ext_097_a_note_with_the_frozen_key_is_planned_as_frozen_and_a_replace_ignores_that() {
    let layout = zammad_layout();
    let first = go(&sample(), None);
    let frozen = first.replacen("zammad-hash", "zammad-anonymized: 2026-12-01\nzammad-hash", 1);
    let e = Existing::parse(&layout, &frozen);
    assert!(plan(&layout, &sample(), e.as_ref(), &Options::default()).frozen);
    assert!(!plan(&layout, &sample(), e.as_ref(), &Options { replace: Some("2026-12-04".into()), ..Options::default() }).frozen);
    assert!(!plan(&layout, &sample(), Existing::parse(&layout, &first).as_ref(), &Options::default()).frozen);
}

// spec: EXT-098
#[test]
fn ext_098_the_hash_is_the_first_32_hex_digits_of_the_owned_text_and_only_an_owned_edit_changes_it() {
    let layout = zammad_layout();
    let note = go(&sample(), None);
    let e = Existing::parse(&layout, &note).unwrap();
    let hash = e.hash.clone().unwrap();
    assert_eq!(hash.len(), 32);
    assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(hash, fingerprint(&owned_text(&layout, &e)));
    assert_eq!(hash, crate::digest::sha256_hex(owned_text(&layout, &e).as_bytes())[..32]);
    // the owned text: the owned lines, the title line, the lines under it and the sections, each with a newline
    let owned = owned_text(&layout, &e);
    assert!(owned.starts_with("type: zammad-ticket\nzammad-account: Work\nzammad-id: 4711\n") && owned.contains("tags: zammad/hw\n") && owned.contains("\n# Printer\n") && owned.ends_with("The printer is broken.\n"), "{owned}");
    assert!(!owned.contains("zammad-hash"));
    // the person's own tag is not in it, their key and their text are not in it
    let mine = note.replacen("tags: [zammad/hw]", "tags: [mine, zammad/hw]", 1).replacen("zammad-hash", "x: 1\nzammad-hash", 1) + "mine\n";
    assert!(!edited(&layout, &Existing::parse(&layout, &mine).unwrap()));
    assert!(edited(&layout, &Existing::parse(&layout, &note.replace("is broken", "works")).unwrap()));
    assert!(edited(&layout, &Existing::parse(&layout, &note.replace("zammad/hw", "zammad/other")).unwrap()), "an owned tag counts");
}

// spec: EXT-097, EXT-101
#[test]
fn ext_097_the_links_of_the_files_are_written_below_the_body_only_for_a_section_that_is_new_or_changed() {
    use shale_source_protocol::{FileRequest, HttpRequest};
    let layout = zammad_layout();
    let file = |key: &str, section: &str| FileRequest {
        key: key.into(),
        section: section.into(),
        name: format!("{key}.png"),
        display: None,
        picture: true,
        content_id: None,
        url_tail: None,
        size: None,
        skip_repeat_below: None,
        request: HttpRequest { account: "a".into(), method: "GET".into(), url: "https://z.example/f".into(), headers: vec![], body: None, follow: true, to_blob: true, from_input: None, from_output: None, tail_bytes: None },
    };
    let mut p = sample();
    p.sections = vec![section("1", "eins"), section("2", "zwei")];
    p.files = vec![file("a", "1"), file("b", "2")];
    let all = Resolved { by_key: [("a".to_string(), Some("![[d/a.png]]".to_string())), ("b".to_string(), Some("[[d/b.pdf]]".to_string()))].into() };
    let first = merge(&layout, &p, None, &all, &Options::default()).text;
    assert!(first.contains("\n\neins\n\n- ![[d/a.png]]\n\n## 2.") && first.contains("zwei\n\n- [[d/b.pdf]]\n\n## My notes"), "{first}");
    let e = Existing::parse(&layout, &first).unwrap();
    assert!(plan(&layout, &p, Some(&e), &Options::default()).fetch.is_empty(), "nothing changed: no file is asked for");
    p.sections[1].body.text = "ZWEI".into();
    assert_eq!(plan(&layout, &p, Some(&e), &Options::default()).fetch, ["2"]);
    // section 1 is kept as it is whatever `resolved` holds: its link does not change
    let only_b = Resolved { by_key: [("b".to_string(), Some("[[d/b2.pdf]]".to_string()))].into() };
    let after = merge(&layout, &p, Some(&e), &only_b, &Options::default()).text;
    assert!(after.contains("eins\n\n- ![[d/a.png]]\n\n## 2.") && after.contains("ZWEI\n\n- [[d/b2.pdf]]\n"), "{after}");
}

/// The ids of the check line of `note`, in the order it has them.
fn check_ids(note: &str) -> Vec<String> {
    let line = note.lines().rev().find(|l| crate::own::line::is_shaped(l)).unwrap_or_else(|| panic!("no check line: {note}"));
    match crate::own::line::parse(line) {
        crate::own::line::State::Entries(e) => e.into_iter().map(|e| e.id).collect(),
        other => panic!("the check line reads as {other:?}: {line}"),
    }
}

// spec: OWN-003, OWN-025
#[test]
fn own_003_a_new_check_line_has_its_entries_sorted_by_id_not_in_the_order_the_parts_stand_in_the_note() {
    let mut p = sample();
    p.sections = vec![section("1", "one"), section("2", "two"), section("3", "three"), section("4", "four")];
    let note = go(&p, None);
    let ids = check_ids(&note);
    // (the parts stand in the note as fields, title, then a section and its heading each: more than a dozen, and their ids are no such order)
    assert!(ids.len() >= 12, "{ids:?}");
    let mut sorted = ids.clone();
    sorted.sort();
    // (the line that makes it fail: `entries.sort_by(|a, b| a.id.cmp(&b.id));` in `in_line_order`, `merge.rs`)
    assert_eq!(ids, sorted, "two devices that write the same note write the same line: {note}");
    // one more section: the line changes, so it is sorted by id again
    p.sections.push(section("5", "five"));
    let more = check_ids(&go(&p, Some(&note)));
    let mut more_sorted = more.clone();
    more_sorted.sort();
    assert_eq!(more, more_sorted, "a changed line is sorted by id");
}

// spec: EXT-097, EDIT-478
#[test]
fn edit_478_a_union_list_that_the_note_holds_as_a_row_of_links_keeps_each_link_whole() {
    let first = go(&with(vec![list("zammad-queries", &["a"])]), None);
    let by_hand = first.replace("zammad-queries: [a]\n", "zammad-queries: [[Anna]], [[Ben]]\n");
    assert_ne!(by_hand, first);
    let second = go(&with(vec![list("zammad-queries", &["c"])]), Some(&by_hand));
    assert!(second.contains("zammad-queries: [\"[[Anna]]\", \"[[Ben]]\", c]\n"), "{second}");
}
