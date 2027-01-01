//! The filters of EXT-124 through the whole window: the Filter menu, the chips, Clear all, "Only this group", the words box beside the chips,
//! the saved state, the open ticket and the layout of the row above the tree. A made-up source with the tree view of the tests of EXT-122
//! and two declared filters.

#![cfg(test)]

use crate::addon_ui::tests::{tree_path, TAIL, W};
use crate::addon_ui::view::ViewRef;
use crate::app::View;
use eframe::egui::{Event, Key as KeyCode, Modifiers, PointerButton, Pos2, Vec2};
use serde_json::json;
use std::path::PathBuf;

fn pin() -> impl Sized {
    crate::time::pin_now(crate::time::parse_fake_now("2026-12-07T12:00:00").unwrap())
}

/// The made-up source: the tree view of EXT-122 and a person filter (`who`) and a choice filter (`org`).
fn filter_tail() -> String {
    format!(
        "{TAIL}\n[note_layout]\nidentity_keys = [\"acc\", \"tid\"]\nowned_keys = [\"acc\", \"tid\", \"grp\", \"made\", \"st\", \"ty\", \"who\", \"org\"]\n\
         [note_layout.view]\ngroup_key = \"grp\"\ngroup_separator = \"::\"\ndate_key = \"made\"\nstate_key = \"st\"\nstate_type_key = \"ty\"\n\
         [[note_layout.view.filters]]\nkeys = [\"who\"]\nlabel = \"Person\"\nkind = \"person\"\n\
         [[note_layout.view.filters]]\nkeys = [\"org\"]\nlabel = \"Organisation\"\nkind = \"choice\"\n"
    )
}

/// A ticket note: the number, the group, the date, the state and its type, the title, the person and the organisation.
fn note(tid: u32, grp: &str, made: &str, state: (&str, &str), title: &str, who: &str, org: &str) -> String {
    let (st, ty) = state;
    format!("---\nacc: Work\ntid: {tid}\ngrp: {grp}\nmade: {made}\nst: {st}\nty: {ty}\nwho: \"{who}\"\norg: {org}\n---\n# {title}\n")
}

/// Five tickets: three in Hardware::Printers (two years), one in Facilities, one without group, date and state.
fn filter_window(tag: &str, id: &'static str) -> W {
    let notes = [
        (tree_path("jam.md"), note(1, "Hardware::Printers", "2026-11-12T12:00:00Z", ("open", "open"), "Paper jam", "[[People/Ann Lee|Ann Lee]]", "Kunde")),
        (tree_path("toner.md"), note(2, "Hardware::Printers", "2026-11-03T12:00:00Z", ("waiting", "pending"), "Toner", "[[People/Bob Ray|Bob Ray]]", "Kunde")),
        (tree_path("scanner.md"), note(3, "Hardware::Printers", "2025-06-10T12:00:00Z", ("done", "closed"), "Old scanner", "[[People/Ann Lee|Ann Lee]]", "Other")),
        (tree_path("lunch.md"), note(4, "Facilities", "2026-10-10T12:00:00Z", ("open", "open"), "Lunch menu", "[[People/Bob Ray|Bob Ray]]", "")),
        (tree_path("odd.md"), note(5, "", "soon", ("?", ""), "Odd one", "", "")),
    ];
    let mut w = W::with_notes(tag, id, &filter_tail(), &notes.iter().map(|(p, t)| (p.to_str().unwrap(), t.as_str())).collect::<Vec<_>>());
    w.app.cfg.addons.insert(id.into(), json!({"accounts": [{"id": "Work", "name": "Support", "folder": "Tickets"}]}));
    w.open_view("ticket");
    w
}

fn key(w: &W) -> String {
    w.key("ticket").to_string()
}

fn saved(w: &W) -> Vec<String> {
    w.app.vdata.state.tree_filters.get(&key(w)).cloned().unwrap_or_default()
}

fn rows(w: &W) -> usize {
    w.app.addon_ui.trees.get(&key(w)).map_or(0, |t| t.row_count())
}

fn shown_note(w: &W) -> Option<PathBuf> {
    match w.active() {
        View::Source(s) => s.state.get::<ViewRef>().and_then(|r| r.note.clone()),
        _ => None,
    }
}

/// Closes the menu (it hides the chips under it).
fn close(w: &mut W) {
    w.press(KeyCode::Escape);
}

/// Opens the menu from the start and goes to a page.
fn page(w: &mut W, name: &str) {
    close(w);
    let label = if saved(w).is_empty() { "Filter".to_string() } else { format!("Filter ({})", saved(w).len()) };
    w.click(&label);
    // a filter that has chips shows their number
    let shown = (0..=4).map(|n| if n == 0 { name.to_string() } else { format!("{name} ({n})") }).find(|l| w.hl.try_label(&mut w.app, l).is_some()).unwrap_or_else(|| panic!("no {name} in the menu: {:?}", w.hl.text));
    w.click(&shown);
}

// spec: EXT-124
#[test]
fn ext_124_a_value_of_the_menu_becomes_a_chip_the_tree_shows_what_is_left_and_a_chip_is_removed_alone() {
    let _now = pin();
    let mut w = filter_window("fchip", "uifilterone");
    assert!(w.shows("2/5") && w.shows("No group") && w.shows("Search titles"), "{:?}", w.hl.text);
    assert!(w.app.vdata.state.tree_filters.is_empty());
    page(&mut w, "State");
    w.click("Open");
    assert!(w.shows("State: open") && w.shows("Filter (1)"), "{:?}", w.hl.text);
    assert!(w.shows("2/2") && !w.shows("No group"), "the branches with nothing left are gone and the counts are those of what is left: {:?}", w.hl.text);
    assert_eq!(saved(&w).len(), 1, "kept in the vault's state");
    // a second value of the same filter adds to it, another filter narrows it
    w.click("Pending");
    assert!(w.shows("State: pending") && w.shows("2/3"), "OR: {:?}", w.hl.text);
    w.click("‹ Back");
    w.click("Group");
    w.click("Hardware / Printers");
    assert!(w.shows("Group: Hardware / Printers") && w.shows("1/2"), "AND: {:?}", w.hl.text);
    close(&mut w);
    assert!(!w.shows("Facilities"), "{:?}", w.hl.text);
    // a chip is removed alone
    w.click("State: pending");
    assert!(!w.shows("State: pending") && w.shows("State: open") && w.shows("Group: Hardware / Printers"));
    assert_eq!(saved(&w).len(), 2);
    w.click("State: open");
    w.click("Group: Hardware / Printers");
    assert!(w.app.vdata.state.tree_filters.is_empty(), "no chip, no entry");
    assert!(w.shows("2/5") && w.shows("No group"));
}

// spec: EXT-124
#[test]
fn ext_124_clear_all_removes_every_chip() {
    let _now = pin();
    let mut w = filter_window("fclear", "uifiltertwo");
    page(&mut w, "State");
    w.click("Closed");
    w.click("‹ Back");
    w.click("Group");
    w.click("Hardware / Printers");
    assert_eq!(saved(&w).len(), 2);
    close(&mut w);
    w.click("Clear all");
    assert!(saved(&w).is_empty() && !w.shows("State: closed") && !w.shows("Group: Hardware / Printers"), "{:?}", w.hl.text);
    assert!(w.shows("2/5"));
}

// spec: EXT-124
#[test]
fn ext_124_a_group_branch_has_only_this_group_in_its_menu_and_it_sets_the_group_filter() {
    let _now = pin();
    let mut w = filter_window("fgroup", "uifilterthree");
    let p = w.hl.find_label(&mut w.app, "Hardware").center();
    w.hl.click(&mut w.app, p, PointerButton::Secondary);
    w.hl.frames(&mut w.app, 3);
    w.click("Only this group");
    assert_eq!(saved(&w), ["group\u{1f}Hardware"]);
    assert!(w.shows("Group: Hardware") && w.shows("1/3"), "{:?}", w.hl.text);
    assert!(!w.shows("Facilities") && !w.shows("No group"), "{:?}", w.hl.text);
    // it replaces another group: the filter is set to that group
    page(&mut w, "Group");
    w.click("Hardware / Printers");
    close(&mut w);
    assert!(w.shows("Group: Hardware") && w.shows("Group: Hardware / Printers"), "values of one filter add up");
    // only this group: the group filter is that group alone
    let p = w.hl.find_label(&mut w.app, "Hardware").center();
    w.hl.click(&mut w.app, p, PointerButton::Secondary);
    w.hl.frames(&mut w.app, 3);
    w.click("Only this group");
    assert_eq!(saved(&w), ["group\u{1f}Hardware"]);
    // the right click of the account or a year has no such item
    let account = w.hl.find_label(&mut w.app, "Support").center();
    w.hl.click(&mut w.app, account, PointerButton::Secondary);
    w.hl.frames(&mut w.app, 3);
    assert!(w.hl.try_label(&mut w.app, "Only this group").is_none());
}

// spec: EXT-124
#[test]
fn ext_124_the_words_box_adds_to_the_chips_the_folds_work_and_are_saved_with_chips_only_and_not_while_words_filter() {
    let _now = pin();
    let mut w = filter_window("fwords", "uifilterfour");
    page(&mut w, "State");
    w.click("Closed");
    // chips only: the normal folds, saved; what has no match is not there
    assert!(w.shows("Hardware") && !w.shows("Facilities") && w.shows("0/1"), "{:?}", w.hl.text);
    assert!(!w.shows("Old scanner"), "a group is closed until it is opened");
    w.click("Hardware");
    assert!(w.shows("Printers"));
    let folds = w.app.vdata.state.tree_folds.clone();
    assert!(!folds.is_empty(), "the fold was saved while chips filter");
    // the words box adds to the chips: open along the matches, nothing changed or saved
    let k = key(&w);
    w.app.addon_ui.filters.insert(k.clone(), "scanner".into());
    assert!(w.shows("Old scanner") && w.shows("2025") && w.shows("June"), "{:?}", w.hl.text);
    w.app.addon_ui.filters.insert(k.clone(), "paper".into());
    assert!(!w.shows("Old scanner") && w.shows("No tickets match these filters."), "the words and the chips: {:?}", w.hl.text);
    assert_eq!(w.app.vdata.state.tree_folds, folds, "folds are not changed while words filter");
    assert_eq!(saved(&w).len(), 1, "the words are not saved");
    w.app.addon_ui.filters.insert(k, String::new());
    assert!(w.shows("Printers") && !w.shows("Old scanner"), "the folds are as they were: {:?}", w.hl.text);
}

// spec: EXT-124
#[test]
fn ext_124_chips_are_read_again_from_the_state_a_value_no_note_has_stays_and_an_undeclared_filter_is_dropped() {
    let _now = pin();
    let mut w = filter_window("fload", "uifilterfive");
    let k = key(&w);
    let person = |name: &str| format!("filter\u{1f}person\u{1f}who\u{1f}\u{1f}v\u{1f}{name}");
    w.app
        .vdata
        .state
        .tree_filters
        .insert(k, vec!["state\u{1f}open".to_string(), person("Ann Lee"), person("Nobody Yet"), "filter\u{1f}person\u{1f}customer\u{1f}\u{1f}v\u{1f}Old".to_string(), "time\u{1f}younger\u{1f}x\u{1f}days".to_string(), "garbage".to_string()]);
    w.app.addon_ui.chips.clear();
    assert!(w.shows("State: open") && w.shows("Person: Ann Lee") && w.shows("Person: Nobody Yet"), "{:?}", w.hl.text);
    assert!(!w.shows("Person: Old") && !w.shows("garbage"), "{:?}", w.hl.text);
    assert_eq!(w.app.addon_ui.chips[&key(&w)].chips.list().len(), 3);
    // open and Ann or Nobody: the paper jam only
    assert!(w.shows("1/1"), "{:?}", w.hl.text);
    // a chip that is removed rewrites the saved list without the entries that were dropped
    w.click("Person: Nobody Yet");
    assert_eq!(saved(&w).len(), 2);
}

// spec: EXT-124
#[test]
fn ext_124_the_ticket_in_the_pane_stays_open_when_a_filter_hides_it_in_the_tree() {
    let _now = pin();
    let mut w = filter_window("fpane", "uifiltersix");
    w.click("Hardware");
    w.click("Printers");
    w.click("Paper jam");
    assert_eq!(shown_note(&w), Some(tree_path("jam.md")));
    page(&mut w, "State");
    w.click("Closed");
    assert!(rows(&w) > 0 && !w.shows("Facilities"));
    assert_eq!(shown_note(&w), Some(tree_path("jam.md")), "the tab still shows the note");
    assert!(w.shows("Paper jam"), "the pane shows it: {:?}", w.hl.text);
    assert!(!w.app.addon_ui.trees[&key(&w)].has_item(&tree_path("jam.md")), "the tree has no row for it");
    w.click("Clear all");
    assert_eq!(shown_note(&w), Some(tree_path("jam.md")));
}

// spec: EXT-124
#[test]
fn ext_124_when_nothing_matches_a_sentence_and_clear_all_say_so() {
    let _now = pin();
    let mut w = filter_window("fnone", "uifilterseven");
    page(&mut w, "State");
    w.click("Closed");
    w.click("‹ Back");
    w.click("Group");
    w.click("Facilities");
    assert!(w.shows("No tickets match these filters."), "{:?}", w.hl.text);
    // the button of the empty state (the one under the sentence, the header has one too)
    let all: Vec<_> = w.hl.text.iter().filter(|(t, _)| t == "Clear all").collect();
    assert!(!all.is_empty());
    w.click("Clear all");
    assert!(!w.shows("No tickets match these filters.") && w.shows("2/5"), "{:?}", w.hl.text);
}

// spec: EXT-124
#[test]
fn ext_124_the_value_list_of_a_person_filter_has_a_search_field_and_a_value_becomes_a_chip() {
    let _now = pin();
    let mut w = filter_window("fperson", "uifiltereight");
    page(&mut w, "Person");
    assert!(w.shows("Ann Lee") && w.shows("Bob Ray"), "{:?}", w.hl.text);
    assert!(w.hl.text_boxes(&mut w.app).len() >= 2, "the words box and the search field of the list");
    let field = w.hl.text_boxes(&mut w.app)[1];
    w.hl.click(&mut w.app, field.center(), PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![eframe::egui::Event::Text("bob".into())]);
    w.hl.frames(&mut w.app, 3);
    assert!(w.shows("Bob Ray") && !w.shows("Ann Lee"), "{:?}", w.hl.text);
    w.click("Bob Ray");
    close(&mut w);
    assert!(w.shows("Person: Bob Ray") && w.shows("1/2"), "{:?}", w.hl.text);
    assert_eq!(saved(&w), ["filter\u{1f}person\u{1f}who\u{1f}\u{1f}v\u{1f}Bob Ray".to_string()]);
}

// spec: EXT-124
#[test]
fn ext_124_a_time_rule_from_the_menu_filters_by_the_date_and_an_item_without_one_matches_none() {
    let _now = pin();
    let mut w = filter_window("ftime", "uifilternine");
    page(&mut w, "Time");
    w.click("This year");
    close(&mut w);
    assert!(w.shows("Time: this year") && w.shows("2/3"), "{:?}", w.hl.text);
    assert!(!w.shows("No group"), "the ticket without a date is not there: {:?}", w.hl.text);
    assert_eq!(saved(&w), ["time\u{1f}year"]);
    w.click("Time: this year");
    // younger than 3 months: Enter in the field adds it (on the 7th of December the paper jam and the toner are 25 and 34 days old, the lunch menu 1 month)
    page(&mut w, "Time");
    let boxes = w.hl.text_boxes(&mut w.app);
    w.hl.click(&mut w.app, boxes[1].center(), PointerButton::Primary);
    w.press(KeyCode::Enter);
    close(&mut w);
    assert!(w.shows("Time: younger than 3 months") && w.shows("2/3"), "{:?}", w.hl.text);
    assert_eq!(saved(&w), ["time\u{1f}younger\u{1f}3\u{1f}months"]);
    w.click("Time: younger than 3 months");
    // a range of two days, both included
    page(&mut w, "Time");
    let boxes = w.hl.text_boxes(&mut w.app);
    w.hl.click(&mut w.app, boxes[3].center(), PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![Event::Text("2026-10-10".into())]);
    w.hl.click(&mut w.app, boxes[4].center(), PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![Event::Text("2026-11-03".into())]);
    w.press(KeyCode::Enter);
    close(&mut w);
    assert!(w.shows("Time: 2026-10-10 to 2026-11-03") && w.shows("1/2"), "the lunch menu of the first day and the toner of the last: {:?}", w.hl.text);
    // a day that is not one is told
    w.click("Time: 2026-10-10 to 2026-11-03");
    page(&mut w, "Time");
    let boxes = w.hl.text_boxes(&mut w.app);
    w.hl.click(&mut w.app, boxes[3].center(), PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![Event::Text("2026-13-45".into())]);
    w.press(KeyCode::Enter);
    assert!(w.shows("Enter both days as year-month-day, for example 2026-01-31.") && saved(&w).is_empty(), "{:?}", w.hl.text);
}

// spec: EXT-124
#[test]
fn ext_124_the_row_above_the_tree_has_a_margin_one_baseline_and_chips_that_wrap_in_a_narrow_view() {
    let _now = pin();
    let mut w = filter_window("flayout", "uifilterten");
    let name = format!("{} Tickets", crate::extension::app::page::name_of("uifilterten"));
    let at = |w: &W, text: &str| w.hl.text.iter().rev().find(|(t, _)| t == text).map(|(_, p)| *p).unwrap_or_else(|| panic!("{text} is not drawn: {:?}", w.hl.text));
    let (title, hint) = (at(&w, &name), at(&w, "Search titles"));
    let tree = w.hl.find_label(&mut w.app, "Support");
    assert!(title.x - tree.min.x >= 9.0, "the row has the margin of the pane: title at {title:?}, tree at {tree:?}");
    assert!(hint.x > title.x, "the words box is beside the title");
    assert!((hint.y - title.y).abs() < 1.0, "the title and the text of the box are on one line: {title:?} {hint:?}");
    let button = w.hl.find_label(&mut w.app, "Filter");
    assert!((button.center().y - w.hl.text_boxes(&mut w.app)[0].center().y).abs() < 1.0, "the button and the box are on one line");
    // four chips in a narrow window wrap and stay inside it
    page(&mut w, "State");
    for s in ["Open", "Pending", "Closed", "Unknown"] {
        w.click(s);
    }
    close(&mut w);
    for width in [1000.0, 860.0, 700.0] {
        w.hl.set_size(Vec2::new(width, 700.0));
        w.hl.frames(&mut w.app, 3);
        let mut rects = Vec::new();
        for name in ["State: open", "State: pending", "State: closed", "State: unknown"] {
            let r = w.hl.find_label(&mut w.app, name);
            assert!(r.min.x >= 0.0 && r.max.x <= width, "{name} inside a window of {width}: {r:?}");
            rects.push(r);
        }
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(!a.intersects(*b), "chips do not overlap at {width}: {a:?} {b:?}");
            }
        }
    }
    w.hl.set_size(Vec2::new(1500.0, 900.0));
}

/// Sixty tickets, each of its own person.
fn people_window(tag: &str, id: &'static str) -> W {
    people_n(tag, id, 60)
}

/// `n` tickets, each of its own person.
fn people_n(tag: &str, id: &'static str, n: u32) -> W {
    let notes: Vec<(PathBuf, String)> =
        (0..n).map(|i| (tree_path(&format!("t{i}.md")), note(i + 1, "Hardware", "2026-11-12T12:00:00Z", ("open", "open"), &format!("Ticket {i}"), &format!("[[People/Person {i:02}|Person {i:02}]]"), "Kunde"))).collect();
    let mut w = W::with_notes(tag, id, &filter_tail(), &notes.iter().map(|(p, t)| (p.to_str().unwrap(), t.as_str())).collect::<Vec<_>>());
    w.app.cfg.addons.insert(id.into(), json!({"accounts": [{"id": "Work", "name": "Support", "folder": "Tickets"}]}));
    w.open_view("ticket");
    w
}

// spec: EXT-124
#[test]
fn ext_124_a_long_value_list_is_about_eleven_rows_high_also_after_the_menu_page_and_names_its_filter() {
    let _now = pin();
    let mut w = people_window("flong", "uifilterlong");
    page(&mut w, "Person");
    let drawn = |w: &W| w.app.addon_ui.chips[&key(w)].drawn;
    assert!((10..=13).contains(&drawn(&w)), "about eleven rows of sixty: {}", drawn(&w));
    assert!(w.shows("Person 00") && w.shows("Search values"), "{:?}", w.hl.text);
    assert!(w.hl.text.iter().any(|(t, _)| t == "Person") && w.hl.text.iter().any(|(t, _)| t == "‹ Back"), "the page says which filter it is: {:?}", w.hl.text);
    // back to the menu and into the list again, and into the other list
    w.click("‹ Back");
    w.click("Person");
    assert!((10..=13).contains(&drawn(&w)), "after the menu page: {}", drawn(&w));
    // a search leaves fewer, and the rows that are left are all drawn
    let field = w.hl.text_boxes(&mut w.app)[1];
    w.hl.click(&mut w.app, field.center(), PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![Event::Text("person 0".into())]);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(drawn(&w), 10, "Person 00 to Person 09");
}

// spec: EXT-124
#[test]
fn ext_124_the_unit_of_a_rule_is_chosen_with_clicks_inside_the_menu_and_the_menu_stays_open() {
    let _now = pin();
    let mut w = filter_window("funit", "uifilterunit");
    page(&mut w, "Time");
    w.click("Younger than days");
    assert!(w.hl.try_label(&mut w.app, "Older than days").is_some(), "the menu is still open: {:?}", w.hl.text);
    let boxes = w.hl.text_boxes(&mut w.app);
    w.hl.click(&mut w.app, boxes[1].center(), PointerButton::Primary);
    w.press(KeyCode::Enter);
    close(&mut w);
    assert!(w.shows("Time: younger than 3 days"), "{:?}", w.hl.text);
    assert_eq!(saved(&w), ["time\u{1f}younger\u{1f}3\u{1f}days"]);
    // the other rule keeps its own unit
    page(&mut w, "Time");
    w.click("Older than months");
    let boxes = w.hl.text_boxes(&mut w.app);
    w.hl.click(&mut w.app, boxes[2].center(), PointerButton::Primary);
    w.press(KeyCode::Enter);
    close(&mut w);
    assert!(w.shows("Time: older than 1 month"), "{:?}", w.hl.text);
}

/// A turn of the mouse wheel over `at`, as far down as it goes (a negative step scrolls down).
fn wheel_down(w: &mut W, at: Pos2) {
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(at)]);
    for _ in 0..4 {
        w.hl.frame(
            &mut w.app,
            vec![Event::MouseWheel { unit: eframe::egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -3000.0), modifiers: Modifiers::NONE, phase: eframe::egui::TouchPhase::Move, source: eframe::egui::MouseWheelSource::Wheel }],
        );
    }
    w.hl.frames(&mut w.app, 6);
}

/// The place of the text of a value of a list, exactly this text.
fn value_at(w: &W, text: &str) -> Option<Pos2> {
    w.hl.text.iter().rev().find(|(t, _)| t == text).map(|(_, p)| *p)
}

// spec: EXT-124
#[test]
fn ext_124_eight_values_need_no_scroll_bar_and_the_wheel_moves_nothing() {
    let _now = pin();
    let mut w = people_n("feight", "uifiltereight", 8);
    page(&mut w, "Person");
    let first: Vec<Pos2> = (0..8).map(|i| value_at(&w, &format!("Person {i:02}")).unwrap_or_else(|| panic!("Person {i:02} is drawn: {:?}", w.hl.text))).collect();
    assert!(first.windows(2).all(|p| (p[1].y - p[0].y - 24.0).abs() < 0.5), "the rows lie one under the other without a gap: {first:?}");
    // the list is as high as its rows, so nothing can be scrolled: the wheel over it changes no place
    wheel_down(&mut w, first[3]);
    let after: Vec<Option<Pos2>> = (0..8).map(|i| value_at(&w, &format!("Person {i:02}"))).collect();
    assert_eq!(after, first.iter().map(|p| Some(*p)).collect::<Vec<_>>(), "the eight values stay where they were");
}

// spec: EXT-124
#[test]
fn ext_124_after_scrolling_to_the_end_the_last_value_is_the_last_row_in_view() {
    let _now = pin();
    let mut w = people_window("fend", "uifilterend");
    page(&mut w, "Person");
    let top = value_at(&w, "Person 03").expect("a row of the top of the list");
    assert!(value_at(&w, "Person 59").is_none(), "only the rows in view are drawn");
    wheel_down(&mut w, top);
    let last = value_at(&w, "Person 59").unwrap_or_else(|| panic!("the end of the list shows its last value: {:?}", w.hl.text));
    let before = value_at(&w, "Person 58").expect("and the one before it");
    assert!((last.y - before.y - 24.0).abs() < 0.5, "the last value is the next row: {before:?} {last:?}");
    let lowest = w.hl.text.iter().filter(|(t, _)| t.starts_with("Person ") && t.len() == 9).map(|(_, p)| p.y).fold(f32::MIN, f32::max);
    assert!((lowest - last.y).abs() < 0.5, "no value is drawn below the last one: {lowest} {}", last.y);
    assert!(w.hl.text.iter().filter(|(t, _)| t.starts_with("Person ") && t.len() == 9).count() >= 9, "the list is full of rows at its end, not a gap: {:?}", w.hl.text);
}

// spec: EXT-124
#[test]
fn ext_124_the_labels_of_the_time_page_are_level_with_their_fields() {
    let _now = pin();
    let mut w = filter_window("flevel", "uifilterlevel");
    page(&mut w, "Time");
    // each row ends with the button Add, the tallest widget of the row, and the text of a button is centred in it: the label of the row is
    // level with it when the row centres its widgets (the label was about two points higher than the fields)
    let mut adds: Vec<f32> = w.hl.text.iter().filter(|(t, _)| t == "Add").map(|(_, p)| p.y).collect();
    adds.sort_by(f32::total_cmp);
    assert_eq!(adds.len(), 3, "an Add button for each of the three rows: {:?}", w.hl.text);
    for (label, add_y) in ["Younger than", "Older than", "From"].into_iter().zip(adds) {
        let at = value_at(&w, label).unwrap_or_else(|| panic!("{label} is drawn: {:?}", w.hl.text));
        assert!((at.y - add_y).abs() < 0.6, "{label} is level with its row: label at {} button text at {add_y}", at.y);
    }
}

// spec: UX-003, EXT-124
#[test]
fn ux_002_only_this_group_is_chosen_from_the_menu_of_a_branch_by_keyboard() {
    let _now = pin();
    let mut w = filter_window("fkey", "uifilterkey");
    assert!(w.hl.menu_by_tab(&mut w.app, "Only this group"), "a branch reached with Tab has its menu");
    w.hl.choose_entry(&mut w.app, "Only this group");
    w.hl.frames(&mut w.app, 3);
    assert_eq!(saved(&w).len(), 1, "the group filter is set");
    assert!(saved(&w)[0].starts_with("group\u{1f}"), "{:?}", saved(&w));
}
