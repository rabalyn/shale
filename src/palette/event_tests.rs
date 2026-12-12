//! The event step and its planner without a window (PAL-042, PAL-043, CAL-045, CAL-046, #1215): what is listed, what the keys of the planner move.

use super::event::{self, EventList, EventPick, EventRow, PlanMode, Planner};

fn row(title: &str, day: i64, hour: i64, hours: i64) -> EventRow {
    EventRow {
        key: format!("{title}@{day}"),
        title: title.into(),
        location: String::new(),
        calendar: "Work".into(),
        color: "#5c9cff".into(),
        start: day * 86_400 + hour * 3600,
        end: day * 86_400 + (hour + hours) * 3600,
        all_day: false,
        day,
        recurring: false,
        declined: false,
        people: String::new(),
        own: String::new(),
    }
}

/// 2026-12-09 is a Wednesday.
const TODAY: i64 = 20_796;

fn list(rows: Vec<EventRow>) -> EventList {
    EventList { rows, today: TODAY, now: TODAY * 86_400 + 12 * 3600, week_monday: true, as_of: None, generation: 1 }
}

fn titles(l: &EventList, ids: &[usize]) -> Vec<String> {
    ids.iter().map(|i| l.rows[*i].title.clone()).collect()
}

// spec: PAL-042
#[test]
fn pal_042_the_event_step_lists_todays_events_now_and_next_first_and_filters() {
    let l = list(vec![row("Early", TODAY, 8, 1), row("Next", TODAY, 15, 1), row("Now", TODAY, 11, 3), row("Tomorrow", TODAY + 1, 9, 1)]);
    assert_eq!(titles(&l, &l.today_rows()), ["Now", "Next", "Early"], "what is on or next first, what is over after it");
    let lines = l.lines("");
    assert_eq!(lines.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["2", "1", "0", "planner", "none"], "the rows, then Planner and No event; no Refresh while the data is fresh");
    assert_eq!(lines[0].2, "Work", "the calendar is the tag");
    assert_eq!(titles(&l, &l.typed("morrow")), ["Tomorrow"], "typing filters over the next year, not only today");
    let stale = EventList { as_of: Some("10:00".into()), ..l.clone() };
    assert_eq!(stale.lines("").last().unwrap().0, "refresh");
}

// spec: PAL-042
#[test]
fn pal_042_a_recurring_event_is_one_occurrence_and_a_declined_one_is_left_out() {
    let mut weekly = row("Standup", TODAY, 9, 1);
    weekly.recurring = true;
    let mut gone = row("Declined", TODAY, 10, 1);
    gone.declined = true;
    let l = list(vec![weekly.clone(), gone, row("Other", TODAY + 7, 9, 1)]);
    assert_eq!(titles(&l, &l.today_rows()), ["Standup"], "one line for the occurrence of today, none for the declined one");
    assert!(weekly.label(TODAY).ends_with("🔁"), "the repeat icon");
    assert!(weekly.label(TODAY - 1).starts_with(&event::date_text(TODAY)), "the date of the occurrence when it is not today");
    assert!(titles(&l, &l.typed("Declined")).is_empty(), "a typed filter leaves the declined out too");
}

// spec: PAL-042
#[test]
fn pal_042_tab_opens_the_planner_and_no_event_answers_empty() {
    let l = list(vec![row("A", TODAY, 9, 1)]);
    assert_eq!(event::pick_of(&l, "none"), Some(EventPick::None));
    assert_eq!(event::pick_of(&l, "0"), Some(EventPick::Row(format!("A@{TODAY}"))), "a row is answered by its key");
    assert_eq!(event::pick_of(&l, "7"), None, "no such row");
    assert_eq!(event::pick_of(&l, "planner"), None, "the line of the planner is no answer");
    assert_eq!(event::pick_of(&l, "refresh"), None, "nor is the line that loads the calendars again");
    let p = Planner::new(&l);
    assert_eq!((p.mode, p.sel, p.searching), (PlanMode::Week, Some(0), false), "the planner opens on this week with today's first event selected");
}

// spec: PAL-043
#[test]
fn pal_043_day_week_and_month_move_by_their_range_and_the_week_starts_by_the_setting() {
    let l = list(vec![]);
    let mut p = Planner::new(&l);
    let monday = p.days(true);
    assert_eq!((monday.len(), monday[0]), (7, TODAY - 2), "Monday first: the Monday before Wednesday");
    assert_eq!(p.days(false)[0], TODAY - 3, "Sunday first by the setting");
    p.page(1);
    assert_eq!(p.anchor, TODAY + 7);
    p.set_mode(PlanMode::Day);
    p.page(-1);
    assert_eq!((p.days(true), p.range_text(true)), (vec![TODAY + 6], event::date_text(TODAY + 6)));
    p.set_mode(PlanMode::Month);
    let days = p.days(true);
    assert_eq!(days.len() % 7, 0, "whole weeks");
    assert_eq!(p.range_text(true), "2026-12");
    p.page(1);
    assert_eq!(p.range_text(true), "2027-01");
    p.page(-1);
    p.page(-1);
    assert_eq!(p.range_text(true), "2026-11");
    assert_eq!(event::week_start(TODAY, true), TODAY - 2);
}

// spec: PAL-043
#[test]
fn pal_043_the_arrows_move_between_days_and_events() {
    let l = list(vec![row("A", TODAY, 9, 1), row("B", TODAY, 11, 1), row("C", TODAY + 1, 9, 1)]);
    let mut p = Planner::new(&l);
    assert_eq!(p.sel, Some(0));
    p.event_step(1, &l);
    assert_eq!(p.sel, Some(1));
    p.event_step(1, &l);
    assert_eq!((p.sel, p.cursor), (Some(2), TODAY + 1), "Down goes on to the next day's event");
    p.event_step(1, &l);
    assert_eq!(p.sel, Some(2), "and stops at the last one");
    p.day_step(-1, &l);
    assert_eq!((p.cursor, p.sel), (TODAY, Some(0)), "Left is the day before with its first event");
    for _ in 0..7 {
        p.day_step(1, &l);
    }
    assert!(p.days(true).contains(&p.cursor), "the range follows the day out of it");
}

// spec: PAL-043
#[test]
fn pal_043_declined_events_are_greyed_and_the_search_finds_title_place_and_attendee() {
    let mut a = row("Budget", TODAY, 9, 1);
    a.declined = true;
    let mut b = row("Offsite", TODAY + 2, 9, 1);
    b.location = "Room Alpha".into();
    let mut c = row("Review", TODAY + 3, 9, 1);
    c.people = "Jane Doe <jane@example.com>".into();
    let l = list(vec![a, b, c]);
    assert_eq!(titles(&l, &l.search("budget")), ["Budget"], "a declined event is found, and shown greyed by the planner");
    assert_eq!(titles(&l, &l.search("alpha")), ["Offsite"], "the place");
    assert_eq!(titles(&l, &l.search("JANE@")), ["Review"], "an address of an attendee, case ignored");
    assert_eq!(titles(&l, &l.search("jane review")), ["Review"], "every word must match");
}

// spec: CAL-045
#[test]
fn cal_045_the_search_finds_title_place_and_attendee_within_a_year() {
    let mut r = row("Review", TODAY + 100, 9, 1);
    r.people = "Jane".into();
    let l = list(vec![r]);
    assert_eq!(l.search("jane"), [0]);
    assert_eq!(l.search("Review"), [0]);
}

// spec: CAL-045
#[test]
fn cal_045_an_event_outside_the_range_is_not_found() {
    let l = list(vec![row("Old", TODAY - event::SEARCH_DAYS - 1, 9, 1), row("Far", TODAY + event::SEARCH_DAYS + 1, 9, 1), row("Edge", TODAY + event::SEARCH_DAYS, 9, 1)]);
    assert_eq!(titles(&l, &l.search("")), ["Edge"], "one year before and after today, no more");
}

// spec: CAL-046
#[test]
fn cal_046_the_planner_week_starts_by_the_setting() {
    for (monday, first) in [(true, TODAY - 2), (false, TODAY - 3)] {
        let l = EventList { week_monday: monday, ..list(vec![]) };
        let p = Planner::new(&l);
        assert_eq!(p.days(l.week_monday)[0], first, "monday: {monday}");
    }
}

// spec: PAL-042
#[test]
fn pal_042_the_step_in_the_box_lists_the_same_lines_as_the_list() {
    let l = list(vec![row("A", TODAY, 9, 1)]);
    let active = super::ui::Active::new(super::Step::Event { label: "Event".into(), list: l.clone() }, None);
    assert_eq!(active.lines_for_test("").len(), l.lines("").len());
}

// spec: TPL-084
#[test]
fn tpl_084_new_rows_keep_the_selection_on_the_same_event_and_else_take_the_first_line() {
    let old = list(vec![row("Alpha", TODAY, 9, 1), row("Bravo", TODAY, 10, 1)]);
    let stale = EventList { as_of: Some("08:00".into()), ..old.clone() };
    let mut p = super::Palette::default();
    let ctx = eframe::egui::Context::default();
    p.ask(super::Step::Event { label: "Event".into(), list: stale.clone() });
    p.finish_call(&ctx);
    assert_eq!(p.event_state(), Some((1, Some("08:00".to_string()))));
    // the second line (Bravo) is selected; a new event comes in before it and the "as of" line goes
    p.open.as_mut().unwrap().sel = 1;
    let new = EventList { rows: vec![row("Alpha", TODAY, 9, 1), row("Aaa", TODAY, 8, 1), row("Bravo", TODAY, 10, 1)], as_of: None, generation: 2, ..old };
    assert!(p.replace_event_list(new.clone()));
    assert_eq!(p.event_state(), Some((2, None)));
    let sel = p.open.as_ref().unwrap().sel;
    let lines = new.lines("");
    assert_eq!(new.rows[lines[sel].0.parse::<usize>().unwrap()].title, "Bravo", "the selection stays on Bravo");
    // an event that is gone: the first line
    let gone = EventList { rows: vec![row("Alpha", TODAY, 9, 1)], ..new };
    p.replace_event_list(gone);
    assert_eq!(p.open.as_ref().unwrap().sel, 0);
}
