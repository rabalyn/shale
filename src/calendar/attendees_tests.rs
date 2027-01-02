//! Tests of the attendees row of the event dialog without a window (CAL-048 to CAL-050, CAL-052): what an entry is made of, which people the
//! list offers and in which order, what a chip becomes in the event, and the ICS lines of the written attendees read back as CAL-044 attendees.
//! The dialog with the keys and the notes made on Save is tested in `dialogs_ui_tests.rs`.

use super::attendees::{no_address_text, parse_entry, AttendeeRow, Chip, GroupOffer, Member, Origin, People};
use super::ics::{self, Event};
use super::meeting::{self, Reply};

fn c(name: &str, address: &str) -> (String, String) {
    (name.to_string(), address.to_string())
}

fn row_with(candidates: &[(&str, &str)]) -> AttendeeRow {
    AttendeeRow { people: Some(People { candidates: candidates.iter().map(|(n, a)| c(n, a)).collect(), has_book: true, ..People::default() }), ..AttendeeRow::default() }
}

fn shown(row: &AttendeeRow) -> Vec<(String, String, Origin)> {
    row.chips.iter().map(|c: &Chip| (c.name.clone(), c.address.clone(), c.origin)).collect()
}

fn chip(name: &str, address: &str, origin: Origin) -> (String, String, Origin) {
    (name.to_string(), address.to_string(), origin)
}

// spec: CAL-050
#[test]
fn cal_050_an_entry_is_a_name_and_address_a_bare_address_or_a_name() {
    assert_eq!(parse_entry("Jane Roe <jane@example.org>"), Some(c("Jane Roe", "jane@example.org")));
    assert_eq!(parse_entry("\"Roe, Jane\" <Jane@Example.org>"), Some(c("Roe, Jane", "jane@example.org")), "the address is lower case, the quotes go");
    assert_eq!(parse_entry("jane.roe@example.org"), Some(c("Jane Roe", "jane.roe@example.org")), "the name comes from the part before the @");
    assert_eq!(parse_entry("<jane@example.org>"), Some(c("Jane", "jane@example.org")));
    assert_eq!(parse_entry("1234@example.org"), Some(c("1234@example.org", "1234@example.org")), "no letters in it: the address is the name");
    assert_eq!(parse_entry("  Jane   Roe "), Some(c("Jane Roe", "")), "a name has no address");
    assert_eq!(parse_entry("Jane <jane>"), Some(c("Jane jane", "")), "an address with no domain is no address, the text is a name");
    assert_eq!(parse_entry("   "), None);
    assert_eq!(parse_entry("<>"), None);
}

// spec: CAL-050, SEC-057
#[test]
fn cal_050_an_entry_is_one_line_and_cut_to_a_size() {
    let (name, address) = parse_entry("Jane\r\nATTENDEE:mailto:evil@example.org <jane@example.org>").unwrap();
    assert!(!name.contains(['\r', '\n']) && address == "jane@example.org", "{name:?} {address:?}");
    let (name, _) = parse_entry(&"x".repeat(5000)).unwrap();
    assert_eq!(name.chars().count(), 200);
}

// spec: CAL-048
#[test]
fn cal_048_the_list_has_every_word_with_a_start_first_and_not_the_people_who_are_chips() {
    let mut row = row_with(&[("Anna Roe", "anna@x.org"), ("Jane Roe", "jane@x.org"), ("Roe Jim", "jim@y.org"), ("Bob", "")]);
    let names = |r: &AttendeeRow| r.suggestions().into_iter().map(|c| c.0).collect::<Vec<_>>();
    row.typed = "roe".into();
    assert_eq!(names(&row), ["Roe Jim", "Anna Roe", "Jane Roe"], "a start first, then the order of the books");
    row.typed = "x.org jane".into();
    assert_eq!(names(&row), ["Jane Roe"], "name and address together");
    row.typed = "r".into();
    assert!(names(&row).is_empty(), "one letter offers nobody");
    row.typed = "bob".into();
    assert_eq!(names(&row), ["Bob"], "a person with no address is offered");
    row.typed = "roe".into();
    row.pick(c("Anna Roe", "anna@x.org"));
    row.typed = "roe".into();
    assert_eq!(names(&row), ["Roe Jim", "Jane Roe"], "Anna is a chip already");
    assert_eq!(AttendeeRow { typed: "roe".into(), ..AttendeeRow::default() }.suggestions(), vec![], "no address book given, nobody offered");
}

// spec: CAL-048
#[test]
fn cal_048_enter_takes_the_highlighted_row_and_with_an_empty_list_what_is_typed() {
    let mut row = row_with(&[("Anna Roe", "anna@x.org"), ("Jane Roe", "jane@x.org")]);
    row.typed = "roe".into();
    row.cursor = 1;
    row.commit();
    assert_eq!(shown(&row), vec![chip("Jane Roe", "jane@x.org", Origin::Known)]);
    assert!(row.typed.is_empty() && row.cursor == 0);
    row.typed = "Max Muster <max@example.org>".into();
    row.commit();
    assert_eq!(shown(&row)[1], chip("Max Muster", "max@example.org", Origin::New), "nobody of the books: a new person");
    assert_eq!(row.new_people().len(), 1);
}

// spec: CAL-050
#[test]
fn cal_050_a_typed_address_or_name_of_the_books_is_not_new_and_nobody_is_listed_twice() {
    let mut row = row_with(&[("Jane Roe", "jane@x.org"), ("Bob", "")]);
    row.add_typed("JANE@x.org");
    row.add_typed("Jane Roe");
    row.add_typed("Jane Roe <jane@x.org>");
    assert_eq!(shown(&row), vec![chip("Jane Roe", "jane@x.org", Origin::Known)], "the address, then the name of the same person: one chip");
    row.add_typed("bob");
    assert_eq!(shown(&row)[1], chip("Bob", "", Origin::Known), "a name of the books, written however");
    assert!(row.new_people().is_empty());
    row.add_typed("Jane Roe <other@x.org>");
    assert_eq!(shown(&row)[2], chip("Jane Roe", "other@x.org", Origin::Known), "the name is a person of the books, the other address is theirs too: no new person");
    assert!(row.new_people().is_empty());
    // what Save does with what was typed and not entered
    row.typed = "late@example.org".into();
    row.take_typed();
    assert_eq!(shown(&row)[3], chip("Late", "late@example.org", Origin::New));
}

// spec: CAL-049, CAL-044, SEC-057
#[test]
fn cal_049_the_chips_are_written_as_attendees_with_no_answer_and_read_back() {
    let loaded = Event { uid: "u".into(), summary: "Plan".into(), start: 1_800_000_000, end: 1_800_003_600, attendees: vec!["Bob B <bob@example.com>".into()], ..Default::default() };
    let mut row = AttendeeRow::from_event(&loaded);
    assert_eq!(row.event_attendees(), loaded.attendees, "what the event had is written as it was");
    row.add_typed("Jane Roe <jane@example.org>");
    row.add_typed("Just A Name");
    let written = Event { attendees: row.event_attendees(), ..loaded.clone() };
    assert_eq!(written.attendees, ["Bob B <bob@example.com>", "Jane Roe <jane@example.org>"], "a name with no address is no attendee of the event");
    let text = ics::to_ics("x", std::slice::from_ref(&written));
    assert!(text.lines().any(|l| l == "ATTENDEE;CN=Jane Roe;PARTSTAT=NEEDS-ACTION:mailto:jane@example.org"), "{text}");
    let back = ics::parse_ics(&text);
    let people = meeting::attendees(&back[0]);
    assert_eq!(people.iter().map(|p| (p.name.as_str(), p.address.as_str(), p.reply)).collect::<Vec<_>>(), [("Bob B", "bob@example.com", Reply::NoAnswer), ("Jane Roe", "jane@example.org", Reply::NoAnswer)]);
    // a person with no address that the loaded event had is kept
    let odd = Event { attendees: vec!["Room 2.04".into()], ..loaded };
    assert_eq!(AttendeeRow::from_event(&odd).event_attendees(), ["Room 2.04"]);
}

// spec: CAL-049
#[test]
fn cal_049_an_attendee_who_answered_keeps_the_answer_when_another_is_added() {
    let file = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:u2\r\nDTSTART:20260302T090000Z\r\nDTEND:20260302T100000Z\r\nSUMMARY:Plan\r\nATTENDEE;CN=Bob;PARTSTAT=ACCEPTED:mailto:bob@example.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let loaded = ics::parse_ics(file).remove(0);
    let mut row = AttendeeRow::from_event(&loaded);
    row.add_typed("Jane Roe <jane@example.org>");
    let written = Event { attendees: row.event_attendees(), ..loaded };
    let people = meeting::attendees(&ics::parse_ics(&ics::to_ics("x", &[written])).remove(0));
    assert_eq!(people.iter().map(|p| (p.address.as_str(), p.reply)).collect::<Vec<_>>(), [("bob@example.org", Reply::Accepted), ("jane@example.org", Reply::NoAnswer)]);
}

// spec: CAL-049, CAL-049
#[test]
fn cal_049_the_attendees_of_the_demo_calendar_stay_when_its_event_is_changed_and_one_is_added() {
    let review = crate::calendar::store::sample_events(crate::time::today()).into_iter().find(|e| e.summary == "Design review").expect("the demo has a design review");
    assert_eq!(review.attendees.len(), 2);
    let mut d = super::dialog::EventDialog::edit("demo".into(), review.clone());
    assert_eq!(d.event().unwrap().attendees, review.attendees, "the row is as the demo has it");
    d.attendees.add_typed("Jane Roe <jane@example.org>");
    let saved = d.event().unwrap().attendees;
    assert_eq!((saved.len(), &saved[..2]), (3, &review.attendees[..]));
}

/// The contact `id` with these addresses, told apart by its id.
fn member(id: &str, name: &str, addresses: &[&str]) -> Member {
    Member { id: id.into(), name: name.into(), addresses: addresses.iter().filter(|a| !a.is_empty()).map(|a| a.to_string()).collect(), mentioned: vec![], apart: id.into() }
}

/// [`row_with`] the groups of `groups` offered too; a member is the contact of its name and address.
fn row_with_groups(candidates: &[(&str, &str)], groups: &[(&str, &[(&str, &str)])]) -> AttendeeRow {
    let mut row = row_with(candidates);
    let offers = groups.iter().map(|(name, members)| GroupOffer { name: name.to_string(), members: members.iter().map(|(n, a)| member(&format!("{n}{a}"), n, &[*a])).collect() });
    if let Some(people) = row.people.as_mut() {
        people.groups = offers.collect();
    }
    row
}

fn offered(row: &AttendeeRow) -> (usize, Vec<String>) {
    let (people, groups) = row.offered();
    (people.len(), groups.iter().map(|g| g.name.clone()).collect())
}

// spec: CAL-060
#[test]
fn cal_060_a_matching_group_has_a_place_even_with_six_matching_people() {
    // the break: in `offered` leave out `found.truncate(SUGGESTIONS - 1)`
    let people: Vec<(String, String)> = (0..8).map(|i| (format!("Team {i}"), format!("p{i}@x.org"))).collect();
    let refs: Vec<(&str, &str)> = people.iter().map(|(n, a)| (n.as_str(), a.as_str())).collect();
    let mut row = row_with_groups(&refs, &[("Team A", &[("Anna", "anna@x.org")]), ("Team B", &[("Ben", "")]), ("Others", &[("Carl", "")])]);
    row.typed = "team".into();
    assert_eq!(offered(&row), (5, vec!["Team A".to_string()]), "five people and one group");
    row.typed = "team b".into();
    assert_eq!(offered(&row), (0, vec!["Team B".to_string()]), "the name is matched as a person's is");
    row.typed = "t".into();
    assert_eq!(offered(&row), (0, vec![]), "one letter offers nobody");
}

// spec: CAL-060
#[test]
fn cal_060_a_picked_group_adds_its_members_and_nobody_twice() {
    // the break: in `pick_group` leave out the `holder` check
    let people = [("Anna", "anna@x.org"), ("Anna", "anna@home.org"), ("Ben", "ben@x.org"), ("Carl", "")];
    let mut row = row_with_groups(&people, &[]);
    if let Some(p) = row.people.as_mut() {
        let members = vec![member("A", "Anna", &["anna@x.org", "anna@home.org"]), member("B", "Ben", &["ben@x.org"]), member("C", "Carl", &[])];
        p.groups = vec![GroupOffer { name: "Team".into(), members }];
    }
    row.pick(c("Anna", "anna@home.org"));
    row.typed = "team".into();
    row.commit();
    assert_eq!(shown(&row), vec![chip("Anna", "anna@home.org", Origin::Known), chip("Ben", "ben@x.org", Origin::Known), chip("Carl", "", Origin::Known)]);
    assert!(row.typed.is_empty() && row.cursor == 0);
    assert_eq!(row.event_attendees(), ["Anna <anna@home.org>", "Ben <ben@x.org>"], "no address, no line");
    assert_eq!(row.not_written(), ["Carl"]);
    assert!(row.new_people().is_empty(), "a member is a person of the books");
    row.typed = "team".into();
    assert_eq!(offered(&row), (0, vec![]), "a group that would add nobody is not offered");
}

// spec: CAL-060
#[test]
fn cal_060_the_highlighted_row_after_the_people_is_the_group() {
    // the break: in `commit` take only `suggestions()`, as before the groups
    let mut row = row_with_groups(&[("Team Lead Dana", "dana@x.org")], &[("Team", &[("Anna", "anna@x.org")])]);
    row.typed = "team".into();
    row.cursor = 1;
    row.commit();
    assert_eq!(shown(&row), vec![chip("Anna", "anna@x.org", Origin::Known)]);
}

// spec: CAL-060
#[test]
fn cal_060_at_most_five_people_without_an_address_are_named_and_the_rest_counted() {
    // the break: in `no_address_text` take all the names
    let text = no_address_text(&["Anna", "Ben", "Carl", "Dana", "Anna B", "Ben B", "Carl B"]);
    let more = crate::i18n::tr_args("event-attendees-more", &[("n", "2")]);
    assert!(text.contains("Anna B") && !text.contains("Ben B") && text.contains(&more), "{text}");
}

/// [`row_with`] nobody, after the group of `members` was picked in a row that had `before`.
fn picked(before: &[&str], members: Vec<Member>) -> AttendeeRow {
    let mut row = row_with(&[]);
    for entry in before {
        row.add_typed(entry);
    }
    let group = GroupOffer { name: "Team".into(), members };
    row.pick_group(&group);
    row
}

fn two_annas(first: &[&str], second: &[&str]) -> Vec<Member> {
    vec![member("Home/Anna.md", "Anna", first), member("Work/Anna.md", "Anna", second)]
}

fn labels(row: &AttendeeRow) -> Vec<String> {
    row.chips.iter().map(|c| row.label(c)).collect()
}

// spec: CAL-060
#[test]
fn cal_060_two_members_of_one_name_are_two_chips_that_show_their_addresses() {
    // the break: in `holder` also match a chip by the member's name
    let row = picked(&[], two_annas(&["anna@home.org"], &["anna@x.org"]));
    assert_eq!(labels(&row), ["Anna (anna@home.org)", "Anna (anna@x.org)"]);
    assert_eq!(row.event_attendees(), ["Anna <anna@home.org>", "Anna <anna@x.org>"]);
}

// spec: CAL-060
#[test]
fn cal_060_a_member_is_added_beside_a_chip_of_the_same_name_with_another_address() {
    // the break: in `holder` also match a chip by the member's name
    let row = picked(&["Anna <anna@other.org>"], two_annas(&["anna@home.org"], &["anna@x.org"]));
    assert_eq!(row.event_attendees(), ["Anna <anna@other.org>", "Anna <anna@home.org>", "Anna <anna@x.org>"]);
}

// spec: CAL-060
#[test]
fn cal_060_two_members_of_one_name_without_an_address_are_two_entries_each_told_apart() {
    // the break: in `same_person` leave out `self.id.is_none()`
    let mut row = picked(&[], two_annas(&[], &[]));
    assert_eq!(row.not_written(), ["Anna (Home/Anna.md)", "Anna (Work/Anna.md)"]);
    // a name picked by hand is one more: it says nothing about who of them it is
    row.pick(c("Anna", ""));
    assert_eq!(row.chips.len(), 3);
}

// spec: CAL-060
#[test]
fn cal_060_a_contact_that_is_there_by_its_second_address_is_not_added_again() {
    // the break: in `holder` compare only the first address of the member
    let row = picked(&["Anna <anna@home.org>"], vec![member("A", "Anna", &["anna@x.org", "anna@home.org"])]);
    assert_eq!(row.event_attendees(), ["Anna <anna@home.org>"]);
    assert_eq!(row.same_address_text(), None, "the same name: nothing to say");
}

// spec: CAL-060
#[test]
fn cal_060_a_shared_address_is_written_once_and_nobody_is_left_out_silently() {
    // the break: in `event_attendees` let `again` be false; and in `pick_group` push nothing to `same_address`
    let shared = || vec![member("A", "Anna", &["all@x.org"]), member("B", "Ben", &["all@x.org"])];
    let row = picked(&[], shared());
    assert_eq!(row.chips.len(), 2, "both are chips");
    assert_eq!(row.event_attendees(), ["Anna <all@x.org>"]);
    // held by a chip typed before: the other name is said under the chips
    let row = picked(&["Anna <all@x.org>"], shared());
    let said = crate::i18n::tr_args("event-attendees-same-address", &[("names", "Ben (all@x.org)")]);
    assert_eq!((row.chips.len(), row.same_address_text()), (1, Some(said)));
}

// spec: CAL-060
#[test]
fn cal_060_an_address_that_a_note_only_mentions_is_never_written() {
    // the break: in `pick_group` also look for a free address in `mentioned`; and in `holder` compare only `addresses`
    let ben = Member { mentioned: vec!["carol@x.org".into()], ..member("B", "Ben", &["all@x.org"]) };
    let row = picked(&[], vec![member("A", "Anna", &["all@x.org"]), ben.clone()]);
    assert_eq!(row.event_attendees(), ["Anna <all@x.org>"], "they share an address");
    let row = picked(&["Ben <carol@x.org>"], vec![ben.clone()]);
    assert_eq!(row.event_attendees(), ["Ben <carol@x.org>"], "known by it, not added twice");
    let row = picked(&["Carol <carol@x.org>"], vec![ben]);
    assert_eq!(row.event_attendees(), ["Carol <carol@x.org>", "Ben <all@x.org>"], "she is not Ben");
}

// spec: CAL-060
#[test]
fn cal_060_a_chip_that_a_group_made_shows_its_address() {
    // the break: in `label` leave out `chip.id.is_some()`
    let row = picked(&["Eva <eva@x.org>"], vec![member("A", "Anna", &["anna@x.org"]), member("C", "Carl", &[])]);
    assert_eq!(labels(&row), ["Eva", "Anna (anna@x.org)", "Carl"]);
}
