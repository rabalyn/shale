//! The filters of a tree view (EXT-124) as a model: how the chips are combined, the borders of the time rules, what the notes give the declared
//! filters (against the manifest of the Zammad add-on and the notes it writes, ZAM-123), the saved chips and the work a frame does.

#![cfg(test)]

use super::draw::{FilterUi, Request};
use super::model::{declared_of, group_label, parse_day, Catalog, Chip, Chips, Selection, Spec, TimeRule, Today, Unit, MAX_CHIPS, MAX_VALUE};
use super::storage::{self, decode, encode, load, to_saved, MAX_ENTRY, MAX_VIEWS};
use crate::addon_ui::family_notes::{items, Cache, Scope};
use crate::addon_ui::tree::item::{age, Date, Fields, Item, StateType};
use crate::addons::layout_note::Families;
use crate::extension::accounts::model::Account;
use crate::extension::services::folders::AccountFolders;
use crate::time::days_from_civil;
use crate::vault::Vault;
use serde_json::{json, Map};
use shale_source_protocol::{FilterKind, Manifest, NoteLayout, ViaDecl};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn manifest() -> Manifest {
    toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the Zammad add-on")
}

/// The filters of the Zammad add-on's own manifest: person (0), organisation (1), tag (2) and department through the customer (3).
fn zammad_spec() -> Spec {
    Spec::of(manifest().note_layout.as_ref().expect("the ticket layout")).expect("a view")
}

fn today() -> Today {
    Today::of_days(days_from_civil(2026, 12, 7))
}

fn on(y: i32, m: u32, d: u32) -> Date {
    Date { utc: days_from_civil(y, m, d) * 86_400 + 43_200, year: y, month: m, day: d }
}

fn item(title: &str, group: &[&str], date: Option<(i32, u32, u32)>, ty: StateType, declared: &[&[&str]]) -> Item {
    Item {
        rel: PathBuf::from(format!("t/{title}.md")),
        title: title.to_string(),
        account_id: "Work".into(),
        account: "Support".into(),
        fields: Fields {
            group: group.iter().map(|g| g.to_string()).collect(),
            date: date.map(|(y, m, d)| on(y, m, d)),
            state: "x".into(),
            state_type: ty,
            declared: declared.iter().map(|v| v.iter().map(|s| s.to_string()).collect()).collect(),
            source_url: None,
        },
        modified: None,
    }
}

fn passes(chips: &[Chip], it: &Item) -> bool {
    Selection::of(&Chips::from_list(chips.to_vec())).passes(it, today())
}

// spec: EXT-124
#[test]
fn ext_124_time_rules_have_exact_borders_and_agree_with_the_age_the_tree_shows() {
    use TimeRule::*;
    use Unit::*;
    let t = today(); // 2026-12-07
    let m = |r: TimeRule, y: i32, mo: u32, d: u32| r.matches(&on(y, mo, d), t);
    // days: 29 days old is younger than 30 days, 30 days old is older than 30 days (and not younger)
    assert!(m(Younger(30, Days), 2026, 11, 8) && !m(Older(30, Days), 2026, 11, 8));
    assert!(!m(Younger(30, Days), 2026, 11, 7) && m(Older(30, Days), 2026, 11, 7));
    assert!(m(Younger(1, Days), 2026, 12, 7) && !m(Older(1, Days), 2026, 12, 7), "today is 0 days old");
    // months: the same day three months ago is three whole months old
    assert!(m(Younger(3, Months), 2026, 9, 8) && !m(Older(3, Months), 2026, 9, 8));
    assert!(!m(Younger(3, Months), 2026, 9, 7) && m(Older(3, Months), 2026, 9, 7));
    // a month that is too short for the day counts at its end, as in the age: 31 January is one month old on 1 March
    let march = Today::of_days(days_from_civil(2026, 3, 1));
    assert!(!Younger(1, Months).matches(&on(2026, 1, 31), march) && Older(1, Months).matches(&on(2026, 1, 31), march));
    // years are twelve months
    assert!(m(Younger(1, Years), 2025, 12, 8) && !m(Older(1, Years), 2025, 12, 8));
    assert!(!m(Younger(1, Years), 2025, 12, 7) && m(Older(1, Years), 2025, 12, 7));
    // this year is the local calendar year of today
    assert!(m(ThisYear, 2026, 1, 1) && m(ThisYear, 2026, 12, 31) && !m(ThisYear, 2025, 12, 31) && !m(ThisYear, 2027, 1, 1));
    // a range has both days in it, in whichever order they were given
    let a = days_from_civil(2026, 5, 1);
    let b = days_from_civil(2026, 5, 31);
    for r in [TimeRule::between(a, b), TimeRule::between(b, a)] {
        assert!(m(r, 2026, 5, 1) && m(r, 2026, 5, 31) && m(r, 2026, 5, 15));
        assert!(!m(r, 2026, 4, 30) && !m(r, 2026, 6, 1));
    }
    assert!(m(TimeRule::between(a, a), 2026, 5, 1) && !m(TimeRule::between(a, a), 2026, 5, 2), "one day");
    // a date in the future has no age: it is younger than anything and older than nothing
    assert!(m(Younger(1, Days), 2027, 1, 1) && !m(Older(1, Days), 2027, 1, 1) && !m(Older(1, Years), 2030, 1, 1));
    // the rules say what the age says: "younger than N months" is the dates whose age shows less than N months
    let ymd = t.ymd;
    for day in -20..800 {
        let d = Date::from_utc(crate::time::local_to_utc(t.days - day, 43_200)).expect("a date");
        let shown = age(&d, ymd);
        // "N y" says at least 12 months, so only the borders up to a year are compared for it
        let (months, last) = match shown.as_deref() {
            None | Some("today") => (0, 14),
            Some(s) if s.ends_with(" d") => (0, 14),
            Some(s) if s.ends_with(" mo") => (s.trim_end_matches(" mo").parse::<u32>().expect("months"), 14),
            Some(s) => (s.trim_end_matches(" y").parse::<u32>().expect("years") * 12, 12),
        };
        for n in 1..=last {
            assert_eq!(Younger(n, Months).matches(&d, t), months < n, "{shown:?} younger than {n} months");
            assert_eq!(Older(n, Months).matches(&d, t), shown.is_some() && months >= n, "{shown:?} older than {n} months");
        }
    }
}

// spec: EXT-124
#[test]
fn ext_124_an_item_without_a_date_matches_no_time_filter_and_the_other_filters_still_see_it() {
    let undated = item("u", &["G"], None, StateType::Open, &[]);
    for rule in [TimeRule::ThisYear, TimeRule::Younger(99, Unit::Years), TimeRule::Older(1, Unit::Days), TimeRule::between(0, i64::MAX / 2)] {
        assert!(!passes(&[Chip::Time(rule)], &undated), "{rule:?}");
    }
    assert!(passes(&[Chip::State(StateType::Open), Chip::Group(vec!["G".into()])], &undated));
    assert!(passes(&[], &undated), "no chip, no filter");
}

// spec: EXT-124
#[test]
fn ext_124_state_and_group_filters_a_group_includes_the_groups_below_it_and_no_group_is_a_value() {
    let a = item("a", &["Support"], Some((2026, 1, 1)), StateType::Open, &[]);
    let b = item("b", &["Support", "Level 1"], Some((2026, 1, 1)), StateType::Pending, &[]);
    let c = item("c", &["Supportive"], Some((2026, 1, 1)), StateType::Closed, &[]);
    let d = item("d", &[], Some((2026, 1, 1)), StateType::Unknown, &[]);
    let group = |p: &[&str]| vec![Chip::Group(p.iter().map(|s| s.to_string()).collect())];
    let seen = |chips: &[Chip]| -> Vec<&str> { [&a, &b, &c, &d].into_iter().filter(|i| passes(chips, i)).map(|i| i.title.as_str()).collect() };
    assert_eq!(seen(&group(&["Support"])), ["a", "b"], "the group and the groups below it, not a group that only starts with the name");
    assert_eq!(seen(&group(&["Support", "Level 1"])), ["b"]);
    assert_eq!(seen(&group(&[])), ["d"], "No group is a value");
    assert_eq!(seen(&[group(&["Support"]), group(&[])].concat()), ["a", "b", "d"], "values of one filter are alternatives");
    assert_eq!(seen(&[Chip::State(StateType::Open), Chip::State(StateType::Unknown)]), ["a", "d"]);
    assert_eq!(seen(&[Chip::State(StateType::Pending), Chip::Group(vec!["Support".into()])]), ["b"], "different filters are combined");
    assert_eq!(group_label(&[]), "No group");
    assert_eq!(group_label(&["A".into(), "B".into()]), "A / B");
}

// spec: EXT-124
#[test]
fn ext_124_different_filters_are_and_values_of_one_filter_are_or_and_none_is_a_value() {
    // the person filter is 0, the department filter (through the customer) 3
    let ann = item("ann", &["G"], Some((2026, 11, 1)), StateType::Open, &[&["Ann"], &[], &[], &["Einkauf"]]);
    let bob = item("bob", &["G"], Some((2026, 2, 1)), StateType::Closed, &[&["Bob", "Ann"], &[], &[], &[]]);
    let cy = item("cy", &["H"], Some((2025, 2, 1)), StateType::Open, &[&["Cy"], &[], &[], &["Vertrieb"]]);
    let seen = |chips: &[Chip]| -> Vec<&str> { [&ann, &bob, &cy].into_iter().filter(|i| passes(chips, i)).map(|i| i.title.as_str()).collect() };
    let person = |n: &str| Chip::Declared(0, Some(n.to_string()));
    let dept = |n: Option<&str>| Chip::Declared(3, n.map(str::to_string));
    assert_eq!(seen(&[person("Ann")]), ["ann", "bob"], "one match of the values of an item is enough");
    assert_eq!(seen(&[person("Ann"), person("Cy")]), ["ann", "bob", "cy"], "OR");
    assert_eq!(seen(&[person("Ann"), dept(Some("Einkauf"))]), ["ann"], "AND");
    assert_eq!(seen(&[dept(None)]), ["bob"], "None: the items that have no value");
    assert_eq!(seen(&[dept(None), dept(Some("Vertrieb"))]), ["bob", "cy"]);
    assert_eq!(seen(&[person("Ann"), Chip::State(StateType::Closed), Chip::Time(TimeRule::ThisYear), dept(None)]), ["bob"]);
    assert_eq!(seen(&[person("Nobody")]), Vec::<&str>::new());
    // an item that has fewer lists than the declaration (an old cache) has no value
    let short = item("short", &[], Some((2026, 1, 1)), StateType::Open, &[]);
    assert!(passes(&[dept(None)], &short) && !passes(&[person("Ann")], &short));
}

fn values(pairs: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect())).collect()
}

// spec: EXT-124
#[test]
fn ext_124_the_values_of_a_note_for_choice_person_and_tag_filters_and_the_link_of_a_via_filter() {
    let spec = zammad_spec();
    let fm = values(&[
        ("customer", &["[[addons/Zammad-Kontakte/2026/10/Max Mustermann|Max Mustermann]]"]),
        ("owner", &["[[Julia Agent]]"]),
        ("people", &["[[addons/Zammad-Kontakte/2026/10/Max Mustermann|Max Mustermann]]", "[[addons/Zammad-Kontakte/2026/09/Julia Agent|Julia Agent]]", "Someone Plain"]),
        ("organization", &["Kunde GmbH"]),
        ("tags", &["zammad/vpn", "mine", "zammad/Zertifikat-Fehler", "zammad/vpn"]),
    ]);
    let (declared, links) = declared_of(&spec, &fm);
    assert_eq!(declared[0], ["Max Mustermann", "Julia Agent", "Someone Plain"], "the same person in customer, owner and people is one value, by the name shown; one without a display has the name of its note");
    assert_eq!(declared[1], ["Kunde GmbH"], "a choice is the value");
    assert_eq!(declared[2], ["vpn", "Zertifikat-Fehler"], "a tag shows its entry without the prefix of the layout; an entry of the person's own is not the add-on's");
    assert!(declared[3].is_empty(), "the value of a via filter is not the ticket's");
    assert_eq!(links, [None, None, None, Some("addons/Zammad-Kontakte/2026/10/Max Mustermann".to_string())], "the target of the link of the via key");
    // no key, no value
    let (empty, links) = declared_of(&spec, &[]);
    assert!(empty.iter().all(Vec::is_empty) && links.iter().all(Option::is_none));
    // a plain text where a link would be is no link
    let (_, links) = declared_of(&spec, &values(&[("customer", &["Max Mustermann"])]));
    assert_eq!(links[3], None);
}

// spec: EXT-124
#[test]
fn ext_124_values_from_outside_are_blanks_cut_and_bounded() {
    let spec = zammad_spec();
    let long = "x".repeat(5000);
    let many: Vec<String> = (0..500).map(|i| format!("org {i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let fm = values(&[("organization", &["A\u{7}B\nC\u{1f}D", "\u{0}\u{1}", "  ", &long]), ("people", &many)]);
    let (declared, _) = declared_of(&spec, &fm);
    assert_eq!(declared[1][0], "A B C D", "control characters are blanks");
    assert_eq!(declared[1].len(), 2, "an empty value is no value");
    assert_eq!(declared[1][1].chars().count(), MAX_VALUE);
    assert_eq!(declared[0].len(), 64, "a note gives a filter a bounded number of values");
    // nothing a value holds reaches the saved state as another entry
    let chip = Chip::Declared(1, Some(declared[1][0].clone()));
    assert!(!encode(&chip, &spec).unwrap().contains('\n'));
}

// spec: EXT-124
#[test]
fn ext_124_the_menu_lists_the_values_found_sorted_with_counts_and_none_first_for_a_via_filter() {
    let spec = zammad_spec();
    let items = vec![
        item("a", &["Support", "Level 1"], Some((2026, 1, 1)), StateType::Open, &[&["bob", "Ann"], &["Kunde"], &[], &["Einkauf"]]),
        item("b", &["Support"], Some((2026, 1, 1)), StateType::Closed, &[&["Ann"], &[], &[], &[]]),
        item("c", &[], None, StateType::Unknown, &[&["Cy"], &["Kunde"], &["vpn"], &["einkauf"]]),
        item("d", &["Zeta"], None, StateType::Pending, &[&[], &[], &[], &["Einkauf"]]),
    ];
    let c = Catalog::of(&items, &spec);
    let groups: Vec<(String, usize)> = c.groups.iter().map(|e| (e.label.clone(), e.count)).collect();
    assert_eq!(groups, [("Support".to_string(), 2), ("Support / Level 1".to_string(), 1), ("Zeta".to_string(), 1), ("No group".to_string(), 1)], "a group counts the groups below it; No group is last");
    assert_eq!(c.states, [1, 1, 1, 1]);
    let person: Vec<(&str, usize)> = c.declared[0].iter().map(|e| (e.label.as_str(), e.count)).collect();
    assert_eq!(person, [("Ann", 2), ("bob", 1), ("Cy", 1)], "sorted without regard to case");
    let dept: Vec<(Option<&str>, usize)> = c.declared[3].iter().map(|e| (e.key.as_deref(), e.count)).collect();
    assert_eq!(dept, [(None, 1), (Some("Einkauf"), 2), (Some("einkauf"), 1)], "None first, then the values");
    assert!(c.declared[1].iter().all(|e| e.key.is_some()), "only a via filter has None");
    assert_eq!(Catalog::of(&[], &spec), Catalog { groups: vec![], states: [0; 4], declared: vec![vec![]; 4] });
    assert!(c.declared[2][0].lower == "vpn");
}

// spec: EXT-124
#[test]
fn ext_124_chips_have_no_double_a_bound_and_toggle_remove_and_only_work_on_their_filter() {
    let mut chips = Chips::default();
    assert!(chips.add(Chip::State(StateType::Open)) && !chips.add(Chip::State(StateType::Open)), "no chip twice");
    chips.toggle(Chip::Group(vec!["A".into()]));
    chips.toggle(Chip::Group(vec!["B".into()]));
    chips.toggle(Chip::State(StateType::Pending));
    assert_eq!(chips.list().len(), 4);
    chips.toggle(Chip::Group(vec!["A".into()]));
    assert!(!chips.contains(&Chip::Group(vec!["A".into()])) && chips.contains(&Chip::Group(vec!["B".into()])), "a chip is removed alone");
    chips.set_only(Chip::Group(vec!["C".into()]));
    assert_eq!(chips.list(), [Chip::State(StateType::Open), Chip::State(StateType::Pending), Chip::Group(vec!["C".into()])], "only this group: the other groups go, the other filters stay");
    chips.clear();
    assert!(chips.is_empty());
    for i in 0..MAX_CHIPS + 10 {
        chips.add(Chip::Declared(0, Some(i.to_string())));
    }
    assert_eq!(chips.list().len(), MAX_CHIPS);
}

fn saved_roundtrip(chips: &[Chip], spec: &Spec) -> Vec<Chip> {
    load(&to_saved(&Chips::from_list(chips.to_vec()), spec), spec).list().to_vec()
}

// spec: EXT-124
#[test]
fn ext_124_every_kind_of_chip_survives_the_state_being_written_and_read() {
    let spec = zammad_spec();
    let chips = vec![
        Chip::Time(TimeRule::ThisYear),
        Chip::Time(TimeRule::Younger(3, Unit::Months)),
        Chip::Time(TimeRule::Older(2, Unit::Years)),
        Chip::Time(TimeRule::between(days_from_civil(2026, 1, 1), days_from_civil(2026, 2, 28))),
        Chip::State(StateType::Pending),
        Chip::Group(vec!["Support".into(), "Level 1".into()]),
        Chip::Group(vec![]),
        Chip::Declared(0, Some("Ann Lee".into())),
        Chip::Declared(2, Some("vpn".into())),
        Chip::Declared(3, None),
        Chip::Declared(3, Some("Einkauf".into())),
    ];
    assert_eq!(saved_roundtrip(&chips, &spec), chips);
    // through the real state file
    let state = crate::vault_state::VaultState { tree_filters: BTreeMap::from([("zammad/ticket".to_string(), to_saved(&Chips::from_list(chips.clone()), &spec))]), ..Default::default() };
    let (back, _) = crate::vault_state::parse::<crate::vault_state::VaultState>(&crate::vault_state::to_bytes(&state)).unwrap();
    assert_eq!(load(&back.tree_filters["zammad/ticket"], &spec).list(), chips);
}

// spec: EXT-124
#[test]
fn ext_124_a_damaged_or_oversized_entry_costs_only_itself_and_the_state_stays_readable() {
    let spec = zammad_spec();
    let good = encode(&Chip::State(StateType::Open), &spec).unwrap();
    let bad = [
        "",
        "time",
        "time\u{1f}younger",
        "time\u{1f}younger\u{1f}0\u{1f}days",
        "time\u{1f}younger\u{1f}x\u{1f}days",
        "time\u{1f}older\u{1f}10000\u{1f}days",
        "time\u{1f}younger\u{1f}3\u{1f}fortnights",
        "time\u{1f}between\u{1f}2026-02-30\u{1f}2026-03-01",
        "time\u{1f}between\u{1f}2026-01-01",
        "time\u{1f}year\u{1f}x",
        "state\u{1f}busy",
        "state",
        "filter",
        "filter\u{1f}person",
        "filter\u{1f}choice\u{1f}organization\u{1f}\u{1f}v\u{1f}",
        "filter\u{1f}choice\u{1f}organization\u{1f}\u{1f}x\u{1f}y",
        "nonsense",
        "group\u{1f}\u{1f}x",
    ];
    for b in bad {
        assert_eq!(decode(b, &spec), None, "{b:?}");
    }
    let mut saved: Vec<String> = bad.iter().map(|s| s.to_string()).collect();
    saved.push("x".repeat(MAX_ENTRY + 1));
    saved.push(good.clone());
    assert_eq!(load(&saved, &spec).list(), [Chip::State(StateType::Open)], "the good entry is kept between the damaged ones");
    // the file: entries that are no text go, a list is bounded, so is the number of views, a long name of a view goes
    let flood: serde_json::Map<String, serde_json::Value> = (0..100).map(|i| (format!("v{i}"), json!([good]))).collect();
    let text =
        json!({"version": 2, "tree_filters": {"zammad/ticket": [good, 5, null, {"a": 1}, "x".repeat(MAX_ENTRY + 1)], "long": vec![good.clone(); 500], "text": "x", "object": {"a": 1}, "y".repeat(600): [good]}, "future": 1}).to_string();
    let (s, _) = crate::vault_state::parse::<crate::vault_state::VaultState>(text.as_bytes()).unwrap();
    assert_eq!(s.tree_filters["zammad/ticket"], std::slice::from_ref(&good));
    assert_eq!(s.tree_filters["long"].len(), MAX_CHIPS);
    assert!(!s.tree_filters.contains_key("text") && !s.tree_filters.contains_key("object") && s.tree_filters.keys().all(|k| k.chars().count() <= crate::vault_state::TREE_MAX_KEY));
    let (f, _) = crate::vault_state::parse::<crate::vault_state::VaultState>(json!({"version": 2, "tree_filters": flood}).to_string().as_bytes()).unwrap();
    assert_eq!(f.tree_filters.len(), MAX_VIEWS);
    let (s, _) = crate::vault_state::parse::<crate::vault_state::VaultState>(br#"{"version": 2, "tree_filters": [1]}"#).unwrap();
    assert!(s.tree_filters.is_empty());
    assert!(!String::from_utf8(crate::vault_state::to_bytes(&s)).unwrap().contains("tree_filters"), "an empty field is not written");
    assert_eq!(crate::vault_state::bounded_lists(json!(null), MAX_ENTRY, MAX_CHIPS), BTreeMap::new());
    // saving: no chip removes the entry, and a new view is not kept when the views are full
    let mut store: BTreeMap<String, Vec<String>> = (0..MAX_VIEWS).map(|i| (format!("v{i}"), vec![good.clone()])).collect();
    let chips = Chips::from_list(vec![Chip::State(StateType::Closed)]);
    storage::save(&mut store, "new", &chips, &spec);
    assert!(!store.contains_key("new") && store.len() == MAX_VIEWS);
    storage::save(&mut store, "v3", &chips, &spec);
    assert_eq!(store["v3"], [encode(&Chip::State(StateType::Closed), &spec).unwrap()], "a view that is kept can change");
    storage::save(&mut store, "v3", &Chips::default(), &spec);
    assert!(!store.contains_key("v3"));
}

// spec: EXT-124
#[test]
fn ext_124_a_chip_whose_filter_the_manifest_no_longer_declares_is_dropped_but_a_value_no_note_has_stays() {
    let full = zammad_spec();
    let chips = vec![Chip::Time(TimeRule::ThisYear), Chip::State(StateType::Open), Chip::Declared(0, Some("Nobody Yet".into())), Chip::Declared(1, Some("Org".into())), Chip::Declared(3, None), Chip::Group(vec!["No Such Group".into()])];
    let saved = to_saved(&Chips::from_list(chips.clone()), &full);
    assert_eq!(load(&saved, &full).list(), chips, "the index may still be loading: a value that no note has stays");
    // the manifest drops the date key and the state type key
    let mut view = full.view.clone();
    view.date_key = None;
    view.state_type_key = None;
    let spec = Spec { view, prefixes: full.prefixes.clone(), source_url_key: None };
    assert_eq!(load(&saved, &spec).list(), [chips[2].clone(), chips[3].clone(), chips[4].clone(), chips[5].clone()], "no date key: no time chip; no state type key: no state chip");
    // another key, another kind or another via is another filter
    let mut view = full.view.clone();
    view.filters[0].keys = vec!["customer".into()];
    view.filters[1].kind = FilterKind::Person;
    view.filters[3].via = Some(ViaDecl { key: "owner".into(), family: "contact".into() });
    let spec = Spec { view, prefixes: full.prefixes.clone(), source_url_key: None };
    assert_eq!(load(&saved, &spec).list(), [chips[0].clone(), chips[1].clone(), chips[5].clone()]);
    // a filter that is gone altogether
    let mut view = full.view.clone();
    view.filters.truncate(1);
    let spec = Spec { view, prefixes: vec![], source_url_key: None };
    assert_eq!(load(&saved, &spec).list(), [chips[0].clone(), chips[1].clone(), chips[2].clone(), chips[5].clone()]);
}

// spec: EXT-124
#[test]
fn ext_124_the_days_of_a_range_are_real_days_of_the_years_1_to_9999() {
    assert_eq!(parse_day("2026-01-31"), Some(days_from_civil(2026, 1, 31)));
    for bad in ["", "2026-02-30", "2026-13-01", "0000-01-01", "10000-01-01", "-1-01-01", "soon", "2026-1"] {
        assert_eq!(parse_day(bad), None, "{bad:?}");
    }
}

fn account(id: &str, name: &str) -> Account {
    Account { id: id.into(), name: name.into(), url: String::new(), folder: String::new(), sync_on_start: true, sync_hours: 1, values: Map::new() }
}

/// The add-on `zammad` as its manifest declares it: the tickets of `Support` (the account `Work`) and the contacts below `addons`.
struct Rig {
    families: Families,
    folders: Arc<AccountFolders>,
    accounts: Vec<Account>,
}

impl Rig {
    fn new() -> Rig {
        Rig { families: Families::of(&manifest()).expect("the layouts of the manifest"), folders: AccountFolders::new("Zammad-Tickets"), accounts: vec![account("Work", "Support")] }
    }

    fn scope(&self) -> Scope<'_> {
        Scope { addon: "zammad", families: &self.families, folders: &self.folders, accounts: &self.accounts, addons_folder: "addons" }
    }

    fn layout(&self) -> &NoteLayout {
        self.families.main()
    }

    fn items(&self, cache: &mut Cache, vault: &Vault) -> (Arc<Vec<Item>>, u64) {
        items(cache, vault, &self.scope(), self.layout())
    }
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn ticket_note(id: u64, group: &str, created: &str, ty: &str, title: &str, extra: &str) -> String {
    format!("---\nzammad-account: Work\nzammad-id: {id}\ngroup: {group}\ncreated: {created}\nstate: {ty}\nzammad-state-type: {ty}\n{extra}---\n# {title}\n")
}

fn contact_note(id: u64, name: &str, department: Option<&str>) -> String {
    let dept = department.map(|d| format!("department: {d}\n")).unwrap_or_default();
    format!("---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: {id}\nname: {name}\n{dept}---\n# {name}\n")
}

fn by_title<'a>(list: &'a [Item], title: &str) -> &'a Item {
    list.iter().find(|i| i.title == title).unwrap_or_else(|| panic!("{title}"))
}

// spec: EXT-124
#[test]
fn ext_124_a_via_filter_reads_the_contact_note_of_the_family_that_the_customer_links_to_and_notices_a_change() {
    let d = test_dir::TestDir::new("ext-124-via");
    let link = |path: &str, name: &str| format!("customer: \"[[{path}|{name}]]\"\n");
    write(&d, "addons/Zammad-Kontakte/Ann.md", &contact_note(1, "Ann", Some("Einkauf")));
    write(&d, "addons/Zammad-Kontakte/Bob.md", &contact_note(2, "Bob", None));
    // a note of the folder that lacks the identity keys of the family, and a contact outside the folder of the family
    write(&d, "addons/Zammad-Kontakte/Cy.md", "---\nname: Cy\ndepartment: Vertrieb\n---\n# Cy\n");
    write(&d, "Elsewhere/Dan.md", &contact_note(4, "Dan", Some("Technik")));
    let tickets = [
        ("t1", link("addons/Zammad-Kontakte/Ann", "Ann")),
        ("t2", link("addons/Zammad-Kontakte/Bob", "Bob")),
        ("t3", link("addons/Zammad-Kontakte/Cy", "Cy")),
        ("t4", link("Elsewhere/Dan", "Dan")),
        ("t5", "customer: Plain Text\n".to_string()),
        ("t6", link("addons/Zammad-Kontakte/Nobody", "Nobody")),
        ("t7", String::new()),
        ("t8", link("Ann", "Ann")),
    ];
    for (i, (title, extra)) in tickets.iter().enumerate() {
        write(&d, &format!("addons/Zammad-Tickets/2026/11/{title}.md"), &ticket_note(i as u64 + 1, "Support", "2026-11-12T12:00:00Z", "open", title, extra));
    }
    let mut v = Vault::open(&d).unwrap();
    let rig = Rig::new();
    let mut cache = Cache::default();
    let (list, rev) = rig.items(&mut cache, &v);
    assert_eq!(list.len(), 8);
    let dept = |title: &str| by_title(&list, title).fields.declared[3].clone();
    assert_eq!(dept("t1"), ["Einkauf"], "the department of the contact note that the customer links to");
    assert_eq!(dept("t8"), ["Einkauf"], "a link by name is resolved the way the vault resolves it");
    for none in ["t2", "t3", "t4", "t5", "t6", "t7"] {
        assert!(dept(none).is_empty(), "{none}: no contact note of the family with a department: None");
    }
    assert_eq!(by_title(&list, "t1").fields.declared[0], ["Ann"], "the person filter reads the ticket's own keys, the department the contact's");
    let parsed = cache.via_parsed;
    assert!(parsed >= 2, "the contacts were read: {parsed}");
    // a second list parses nothing; a contact that changed is read again and the filter notices
    let (again, rev_again) = rig.items(&mut cache, &v);
    assert!(Arc::ptr_eq(&list, &again) && rev == rev_again && cache.via_parsed == parsed);
    write(&d, "addons/Zammad-Kontakte/Ann.md", &contact_note(1, "Ann", Some("Vertrieb")));
    write(&d, "addons/Zammad-Kontakte/Bob.md", &contact_note(2, "Bob", Some("Technik")));
    v.rescan();
    let (after, rev_after) = rig.items(&mut cache, &v);
    assert_ne!(rev, rev_after);
    let dept = |title: &str| by_title(&after, title).fields.declared[3].clone();
    assert_eq!((dept("t1"), dept("t2"), dept("t8")), (vec!["Vertrieb".to_string()], vec!["Technik".to_string()], vec!["Vertrieb".to_string()]), "a changed contact note changes the department of its tickets");
    assert_eq!(cache.via_parsed, parsed + 2, "only the two contacts that changed were read again");
    // a note that is not a contact any more
    write(&d, "addons/Zammad-Kontakte/Ann.md", "---\nname: Ann\ndepartment: Vertrieb\n---\n# Ann\n");
    v.rescan();
    let (gone, _) = rig.items(&mut cache, &v);
    assert!(by_title(&gone, "t1").fields.declared[3].is_empty());
    // the filter through a chip
    let sel = Selection::of(&Chips::from_list(vec![Chip::Declared(3, None)]));
    let mut none: Vec<&str> = gone.iter().filter(|i| sel.passes(i, today())).map(|i| i.title.as_str()).collect();
    none.sort_unstable();
    assert_eq!(none, ["t1", "t3", "t4", "t5", "t6", "t7", "t8"], "None is every ticket whose customer leads to no department");
}

// spec: EXT-124
#[test]
fn ext_124_twenty_thousand_tickets_are_tested_once_per_change_and_the_lists_are_made_once_per_revision() {
    const N: usize = 20_000;
    let d = test_dir::TestDir::new("ext-124-big");
    for c in 0..200u64 {
        write(&d, &format!("addons/Zammad-Kontakte/c{c}.md"), &contact_note(c, &format!("Person {c}"), Some(&format!("Dept {}", c % 7))));
    }
    for i in 0..N {
        let (month, day) = (1 + i % 12, 1 + i % 27);
        let ty = ["open", "pending", "closed"][i % 3];
        let extra = format!("customer: \"[[addons/Zammad-Kontakte/c{}|Person {}]]\"\norganization: Org {}\ntags: [zammad/t{}, own]\n", i % 200, i % 200, i % 30, i % 11);
        write(&d, &format!("addons/Zammad-Tickets/{}/t{i}.md", i % 50), &ticket_note(i as u64, &format!("Group {}::Sub {}", i % 40, i % 3), &format!("2026-{month:02}-{day:02}T12:00:00Z"), ty, &format!("Ticket {i}"), &extra));
    }
    let mut v = Vault::open(&d).unwrap();
    let rig = Rig::new();
    let mut cache = Cache::default();
    let (all, rev) = rig.items(&mut cache, &v);
    assert_eq!((all.len(), cache.parsed, cache.via_parsed), (N, N, 200), "every ticket note was parsed once, and every contact once however many tickets name it");
    assert_eq!(by_title(&all, "Ticket 5").fields.declared[3], ["Dept 5"]);
    let spec = cache.spec.clone().expect("the filters' declaration");
    // a second frame parses nothing, also not the contacts
    let (again, _) = rig.items(&mut cache, &v);
    assert!(Arc::ptr_eq(&all, &again) && cache.parsed == N && cache.via_parsed == 200);
    // with no chip nothing is tested and the items are the same
    let mut ui = FilterUi::default();
    let (out, out_rev) = ui.filtered(&all, rev, today());
    assert!(Arc::ptr_eq(&out, &all) && ui.tested == 0);
    // a chip: every item is tested once; a frame with nothing new tests nothing
    ui.chips.add(Chip::State(StateType::Open));
    ui.chips.add(Chip::Declared(3, Some("Dept 3".into())));
    ui.request(Request::OnlyGroup(vec!["Group 3".into()]), "v", &spec, &mut BTreeMap::new());
    assert_eq!(ui.chips.list().len(), 3);
    let (some, some_rev) = ui.filtered(&all, rev, today());
    assert_eq!(ui.tested, N);
    assert_ne!(out_rev, some_rev);
    assert!(!some.is_empty() && some.len() < N / 40);
    assert!(some.iter().all(|i| i.fields.state_type == StateType::Open && i.fields.declared[3] == ["Dept 3"] && i.fields.group[0] == "Group 3"));
    for _ in 0..5 {
        let (same, same_rev) = ui.filtered(&all, rev, today());
        assert!(Arc::ptr_eq(&same, &some) && same_rev == some_rev);
    }
    assert_eq!(ui.tested, N, "no frame with the same items and chips tests again");
    // the chips change, or the items: tested again, once
    ui.chips.clear();
    ui.chips.add(Chip::Declared(2, Some("t4".into())));
    ui.request(Request::OnlyGroup(vec!["Group 4".into()]), "v", &spec, &mut BTreeMap::new());
    ui.filtered(&all, rev, today());
    ui.filtered(&all, rev, today());
    assert_eq!(ui.tested, 2 * N);
    write(&d, "addons/Zammad-Kontakte/c7.md", &contact_note(7, "Person 7", Some("Dept 99")));
    v.rescan();
    let (changed, changed_rev) = rig.items(&mut cache, &v);
    assert_eq!((cache.parsed, cache.via_parsed), (N, 201), "one contact changed: one note read for it, and no ticket");
    assert!(changed.iter().any(|i| i.fields.declared[3] == ["Dept 99"]));
    ui.filtered(&changed, changed_rev, today());
    assert_eq!(ui.tested, 3 * N);
    // the lists of values are made once per revision
    let first = ui.catalog(&changed, changed_rev, &spec);
    let second = ui.catalog(&changed, changed_rev, &spec);
    assert!(Arc::ptr_eq(&first, &second) && ui.catalogs == 1);
    ui.catalog(&all, rev, &spec);
    assert_eq!(ui.catalogs, 2, "other items, another list");
    let c = &*first;
    assert_eq!(c.declared[0].len(), 200, "the people found");
    assert_eq!(c.declared[3].iter().map(|e| e.count).sum::<usize>(), N, "every ticket has one department here");
    assert_eq!(c.declared[2].len(), 11);
    assert!(c.declared[2].iter().all(|e| !e.label.starts_with("zammad/")), "the prefix of a tag is not shown");
    assert_eq!(c.groups.len(), 40 + 40 * 3);
}

/// Copies the folder `from` into the vault `to`, file by file.
fn copy_tree(from: &Path, to: &Path) {
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            std::fs::create_dir_all(&dst).unwrap();
            copy_tree(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

// spec: ZAM-123
#[test]
fn zam_123_the_view_of_zammads_manifest_reads_the_notes_the_add_on_writes_and_the_department_is_the_customers() {
    // the notes of the golden files: what the add-on writes for three tickets, their customer and their owner
    let d = test_dir::TestDir::new("zam-123-view");
    copy_tree(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/addon_zammad/golden/people/01"), &d);
    let v = Vault::open(&d).unwrap();
    let rig = Rig::new();
    let mut cache = Cache::default();
    let (list, _) = rig.items(&mut cache, &v);
    assert_eq!(list.len(), 3, "the tickets, not the contact notes of the other family");
    let spec = zammad_spec();
    let one = by_title(&list, "Ticket 1 about printers");
    assert_eq!(one.fields.group, ["1st Level"]);
    assert_eq!((one.fields.state.as_str(), one.fields.state_type), ("open", StateType::Open));
    assert_eq!(by_title(&list, "Ticket 2 about printers").fields.state_type, StateType::Closed);
    assert!(one.fields.date.is_some(), "the date the tree counts from is the creation");
    assert_eq!(one.fields.declared[0], ["Max Mustermann", "Julia Agent"], "customer, owner and people: each person once, by the name shown");
    assert!(one.fields.declared[1].is_empty() && one.fields.declared[2].is_empty(), "this ticket has no organisation and no tag");
    assert_eq!(by_title(&list, "Ticket 3 about printers").fields.declared[2], ["vpn"], "the tag without the prefix of the layout");
    for t in ["Ticket 1 about printers", "Ticket 2 about printers", "Ticket 3 about printers"] {
        assert_eq!(by_title(&list, t).fields.declared[3], ["Einkauf"], "the department of Max Mustermann, whom the customer links to; the owner's own is Support and not read: {t}");
    }
    // the menu offers what the notes have, and a chip finds them
    let c = Catalog::of(&list, &spec);
    assert_eq!(c.declared[0].iter().map(|e| (e.label.as_str(), e.count)).collect::<Vec<_>>(), [("Julia Agent", 3), ("Max Mustermann", 3)]);
    assert_eq!(c.declared[3].iter().map(|e| (e.label.as_str(), e.count)).collect::<Vec<_>>(), [("Einkauf", 3)]);
    assert_eq!(c.states, [2, 0, 1, 0]);
    let sel = Selection::of(&Chips::from_list(vec![Chip::Declared(3, Some("Einkauf".into())), Chip::State(StateType::Open), Chip::Declared(2, Some("vpn".into()))]));
    let found: Vec<&str> = list.iter().filter(|i| sel.passes(i, today())).map(|i| i.title.as_str()).collect();
    assert_eq!(found, ["Ticket 3 about printers"]);
}

// spec: EXT-124
#[test]
fn ext_124_the_longest_chips_that_can_be_made_are_kept_when_the_state_is_read_again() {
    let spec = zammad_spec();
    let level = "é".repeat(MAX_VALUE);
    let deepest = Chip::Group(vec![level; crate::addon_ui::tree::item::MAX_DEPTH]);
    let longest_value = Chip::Declared(1, Some("x".repeat(MAX_VALUE)));
    let longest_person = Chip::Declared(0, Some("ü".repeat(MAX_VALUE)));
    for chip in [deepest, longest_value, longest_person] {
        let text = encode(&chip, &spec).unwrap();
        assert!(text.chars().count() <= MAX_ENTRY, "{} characters", text.chars().count());
        assert_eq!(saved_roundtrip(std::slice::from_ref(&chip), &spec), std::slice::from_ref(&chip));
        let (back, _) = crate::vault_state::parse::<crate::vault_state::VaultState>(json!({"version": 2, "tree_filters": {"v": [text]}}).to_string().as_bytes()).unwrap();
        assert_eq!(back.tree_filters["v"].len(), 1, "the file keeps it");
    }
}

// spec: EXT-124
#[test]
fn ext_124_another_vault_or_declaration_drops_the_lists_made_for_the_old_one() {
    let spec = Arc::new(zammad_spec());
    let list = Arc::new(vec![item("a", &["G"], Some((2026, 1, 1)), StateType::Open, &[&["Ann"], &[], &[], &[]])]);
    let mut ui = FilterUi::default();
    ui.sync(1, &spec, None);
    ui.catalog(&list, 7, &spec);
    ui.catalog(&list, 7, &spec);
    assert_eq!(ui.catalogs, 1);
    ui.sync(1, &spec, None);
    ui.catalog(&list, 7, &spec);
    assert_eq!(ui.catalogs, 1, "the same vault and declaration keep their lists");
    ui.sync(2, &spec, None);
    ui.catalog(&list, 7, &spec);
    assert_eq!(ui.catalogs, 2, "another vault with the same revision number: made again");
    let mut other = (*spec).clone();
    other.view.filters.truncate(1);
    ui.sync(2, &Arc::new(other.clone()), None);
    ui.catalog(&list, 7, &other);
    assert_eq!(ui.catalogs, 3, "another declaration: made again");
}
