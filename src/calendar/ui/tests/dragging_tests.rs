//! Moving and resizing events by dragging them in the views, and what a drag does not take away
//! from the import by dragging (CAL-036 to CAL-040, CAL-034, IMP-002).

use super::*;
use crate::calendar::store::tests::wait;

const H: i64 = 3600;
const DAY: i64 = 86_400;

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

fn key(k: egui::Key, modifiers: Modifiers) -> Event {
    Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers }
}

impl H {
    /// Press at `from` and move to `to` in two steps, the button still down.
    fn grab(&mut self, v: &mut CalendarView, store: &CalendarStore, large: bool, from: Pos2, to: Pos2) {
        self.frame(v, store, large, vec![Event::PointerMoved(from)]);
        self.frame(v, store, large, vec![button(from, true)]);
        self.frame(v, store, large, vec![Event::PointerMoved(from + (to - from) * 0.5)]);
        self.frame(v, store, large, vec![Event::PointerMoved(to)]);
        self.frame(v, store, large, vec![]);
    }

    fn let_go(&mut self, v: &mut CalendarView, store: &CalendarStore, large: bool, at: Pos2) {
        self.frame(v, store, large, vec![button(at, false)]);
        self.frame(v, store, large, vec![]);
    }

    /// Let go at `at` and say whether the event is still dragged for the import in that very frame (egui drops the payload at its end), and what the view asked for.
    fn let_go_and_look(&mut self, v: &mut CalendarView, store: &CalendarStore, at: Pos2) -> (bool, Option<CalAction>) {
        self.t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 900.0))), time: Some(self.t), events: vec![button(at, false)], ..Default::default() };
        let (mut seen, mut act) = (false, None);
        let mut out = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                act = v.show(ui, store, true, true);
                seen = egui::DragAndDrop::payload::<CalDrag>(ui.ctx()).is_some();
            });
        });
        out.textures_delta.clear();
        self.frame(v, store, true, vec![]);
        (seen, act)
    }

    fn drag(&mut self, v: &mut CalendarView, store: &CalendarStore, large: bool, from: Pos2, to: Pos2) {
        self.grab(v, store, large, from, to);
        self.let_go(v, store, large, to);
    }
}

/// The clock stands at noon of a Wednesday for the test: the sample events of "today" and the days around it are all in the week and the month the views show.
fn wednesday() -> t::PinGuard {
    t::pin_now(t::days_from_civil(2026, 11, 25) * DAY + 12 * H)
}

/// A week view of the sample calendar, drawn twice.
fn week() -> (CalendarStore, CalendarView, H, (test_dir::TestDir, t::PinGuard)) {
    let pin = wednesday();
    let (store, _, dir) = store_with_samples("drag-week");
    let mut v = CalendarView::new(Size::Medium);
    v.mode = Mode::Week;
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, true, vec![]);
    h.frame(&mut v, &store, true, vec![]);
    (store, v, h, (dir, pin))
}

fn hour_h(v: &CalendarView) -> f32 {
    H::rect(v, "hours").height() / 24.0
}

/// The start and end of the event called `summary` today.
fn times(store: &CalendarStore, summary: &str) -> (i64, i64) {
    let today = t::today();
    let o = store.occurrences(today, today).into_iter().find(|o| store.event(o).is_some_and(|e| e.summary == summary)).unwrap();
    (o.start, o.end)
}

// spec: CAL-036
#[test]
fn cal_036_a_block_dragged_in_the_week_view_goes_to_the_time_and_day_under_the_pointer() {
    let (store, mut v, mut h, _dir) = week();
    let hh = hour_h(&v);
    let today = t::today();
    let (start, end) = times(&store, "Gym");
    let block = H::rect(&v, &format!("event:Gym:{today}"));
    let next = H::rect(&v, &format!("day:{}", today + 1));
    // two hours down and one day on; 20 minutes less is 19:40, which snaps to 19:45 for the start
    let to = Pos2::new(next.center().x, block.center().y + 2.0 * hh - hh / 3.0);
    h.drag(&mut v, &store, true, block.center(), to);
    let new_start = t::local_to_utc(today + 1, 18 * H + 2 * H - 15 * 60);
    assert_eq!(h.actions, vec![format!("reschedule:Gym:{start}:{new_start}:{}:All", new_start + (end - start))]);
    assert!(v.popup.is_none(), "a drag is no click");
}

// spec: CAL-036
#[test]
fn cal_036_a_drag_that_ends_where_it_started_changes_nothing() {
    let (store, mut v, mut h, _dir) = week();
    let today = t::today();
    let block = H::rect(&v, &format!("event:Gym:{today}"));
    h.grab(&mut v, &store, true, block.center(), block.center() + Vec2::new(150.0, 90.0));
    assert!(v.drag.gesture.is_some(), "the drag is going on");
    h.let_go(&mut v, &store, true, block.center() + Vec2::new(150.0, 90.0));
    assert_eq!(h.actions.len(), 1);
    h.actions.clear();
    h.grab(&mut v, &store, true, block.center(), block.center() + Vec2::new(150.0, 90.0));
    h.frame(&mut v, &store, true, vec![Event::PointerMoved(block.center())]);
    h.let_go(&mut v, &store, true, block.center());
    assert!(h.actions.is_empty(), "{:?}", h.actions);
    assert!(v.drag.gesture.is_none() && v.drag.ask.is_none());
}

// spec: CAL-036, CAL-034
#[test]
fn cal_036_a_drag_that_ends_outside_the_grid_is_left_to_the_import_and_one_inside_is_not() {
    let (store, mut v, mut h, _dir) = week();
    let today = t::today();
    let block = H::rect(&v, &format!("event:Gym:{today}"));
    // let go above the hours: nothing is moved, and the event is still being dragged for the import
    let outside = Pos2::new(600.0, 2.0);
    h.grab(&mut v, &store, true, block.center(), outside);
    assert_eq!(egui::DragAndDrop::payload::<CalDrag>(&h.ctx).unwrap().event.summary, "Gym", "it is dragged for the import");
    let (kept, act) = h.let_go_and_look(&mut v, &store, outside);
    assert!(act.is_none() && kept, "nothing is moved and the import still has its event");
    // let go in the grid: moved, and the import has nothing to take
    let next = H::rect(&v, &format!("day:{}", today + 1));
    let inside = Pos2::new(next.center().x, block.center().y + 40.0);
    h.grab(&mut v, &store, true, block.center(), inside);
    let (kept, act) = h.let_go_and_look(&mut v, &store, inside);
    assert!(matches!(act, Some(CalAction::Reschedule { .. })), "{:?}", act.is_some());
    assert!(!kept, "an event moved in the calendar is not imported");
}

// spec: CAL-036
#[test]
fn cal_036_escape_ends_a_drag_without_moving_or_importing() {
    let (store, mut v, mut h, _dir) = week();
    let today = t::today();
    let block = H::rect(&v, &format!("event:Gym:{today}"));
    let to = block.center() + Vec2::new(0.0, 80.0);
    h.grab(&mut v, &store, true, block.center(), to);
    assert!(egui::DragAndDrop::payload::<CalDrag>(&h.ctx).is_some());
    h.frame(&mut v, &store, true, vec![key(egui::Key::Escape, Modifiers::NONE)]);
    assert!(v.drag.gesture.is_none() && egui::DragAndDrop::payload::<CalDrag>(&h.ctx).is_none());
    h.let_go(&mut v, &store, true, to);
    assert!(h.actions.is_empty(), "{:?}", h.actions);
}

// spec: CAL-037
#[test]
fn cal_037_the_bottom_edge_of_a_block_changes_its_length_in_quarter_hours() {
    let (store, mut v, mut h, _dir) = week();
    let hh = hour_h(&v);
    let today = t::today();
    let (start, end) = times(&store, "Gym");
    let edge = H::rect(&v, &format!("resize:Gym:{today}"));
    assert!(edge.height() <= 6.0 && (edge.max.y - H::rect(&v, &format!("event:Gym:{today}")).max.y).abs() < 1.0, "a strip at the bottom edge");
    // 20 minutes lower: 19:20 snaps to 19:15
    h.drag(&mut v, &store, true, edge.center(), edge.center() + Vec2::new(30.0, hh / 3.0));
    assert_eq!(h.actions, vec![format!("reschedule:Gym:{start}:{start}:{}:All", end + 15 * 60)]);
    // far above the start: 15 minutes long
    h.actions.clear();
    h.drag(&mut v, &store, true, edge.center(), edge.center() - Vec2::new(0.0, 3.0 * hh));
    assert_eq!(h.actions, vec![format!("reschedule:Gym:{start}:{start}:{}:All", start + 15 * 60)]);
    // a block of another day's end: an event that goes on after midnight has no edge on this day
    assert!(!v.rects.iter().any(|r| r.0.starts_with("resize:Conference")), "all-day events have no edge");
}

// spec: CAL-036
#[test]
fn cal_036_a_chip_dragged_in_the_month_goes_to_the_day_with_its_time_of_day() {
    let _pin = wednesday();
    let (store, _, _dir) = store_with_samples("drag-month");
    let mut v = CalendarView::new(Size::Large);
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, true, vec![]);
    h.frame(&mut v, &store, true, vec![]);
    let today = t::today();
    let (start, end) = times(&store, "Design review");
    let chip = H::rect(&v, &format!("event:Design review:{today}"));
    // eight days on, in the next row
    let target = H::rect(&v, &format!("day:{}", today + 8)).center();
    h.drag(&mut v, &store, true, chip.center(), target);
    let new_start = t::local_to_utc(today + 8, t::utc_to_local(start).1);
    assert_eq!(h.actions, vec![format!("reschedule:Design review:{start}:{new_start}:{}:All", new_start + (end - start))]);
    // an all-day event goes by whole days
    h.actions.clear();
    let tomorrow = today + 1;
    let deadline = H::rect(&v, &format!("event:Report deadline:{tomorrow}"));
    let dest = H::rect(&v, &format!("day:{}", today + 9)).center();
    h.drag(&mut v, &store, true, deadline.center(), dest);
    assert_eq!(h.actions, vec![format!("reschedule:Report deadline:{}:{}:{}:All", tomorrow * DAY, (today + 9) * DAY, (today + 10) * DAY)]);
}

// spec: CAL-036
#[test]
fn cal_036_an_all_day_event_dragged_in_the_lane_of_the_week_goes_to_another_day() {
    let (store, mut v, mut h, _dir) = week();
    let today = t::today();
    let tomorrow = today + 1;
    let lane = H::rect(&v, &format!("event:Report deadline:{tomorrow}"));
    let to = H::rect(&v, &format!("day:{}", tomorrow + 1)).center();
    h.drag(&mut v, &store, true, lane.center(), Pos2::new(to.x, lane.center().y));
    assert_eq!(h.actions, vec![format!("reschedule:Report deadline:{}:{}:{}:All", tomorrow * DAY, (tomorrow + 1) * DAY, (tomorrow + 2) * DAY)]);
    // nothing to resize on it
    assert!(!v.rects.iter().any(|r| r.0.starts_with("resize:Report")));
}

// spec: CAL-038
#[test]
fn cal_038_a_date_of_a_repeating_event_asks_this_date_or_all_repeats() {
    let (store, mut v, mut h, _dir) = week();
    let hh = hour_h(&v);
    let book = v.rects.iter().find(|r| r.0.starts_with("event:Book club:")).map(|r| (r.0.clone(), r.1)).expect("book club is in this week");
    let day: i64 = book.0.rsplit(':').next().unwrap().parse().unwrap();
    let at = |scope: &str| {
        let o = store.occurrences(day, day).into_iter().find(|o| store.event(o).is_some_and(|e| e.summary == "Book club")).unwrap();
        format!("reschedule:Book club:{}:{}:{}:{scope}", o.start, o.start + H, o.end + H)
    };
    for (button_key, scope) in [("move-this", "This"), ("move-all", "All")] {
        h.actions.clear();
        let from = H::rect(&v, &book.0).center();
        h.drag(&mut v, &store, true, from, from + Vec2::new(0.0, hh));
        assert!(h.actions.is_empty(), "the drop only asks: {:?}", h.actions);
        assert!(v.drag.ask.is_some() && ["move-this", "move-all", "move-cancel"].iter().all(|k| v.rects.iter().any(|r| r.0 == *k)), "{:?}", v.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
        h.click(&mut v, &store, true, button_key);
        assert_eq!(h.actions, vec![at(scope)]);
        assert!(v.drag.ask.is_none());
    }
    // Cancel and Esc leave everything as it is
    for cancel in ["move-cancel", "esc"] {
        h.actions.clear();
        let from = H::rect(&v, &book.0).center();
        h.drag(&mut v, &store, true, from, from + Vec2::new(0.0, hh));
        assert!(v.drag.ask.is_some());
        if cancel == "esc" {
            h.frame(&mut v, &store, true, vec![key(egui::Key::Escape, Modifiers::NONE)]);
        } else {
            h.click(&mut v, &store, true, cancel);
        }
        assert!(h.actions.is_empty() && v.drag.ask.is_none(), "{cancel}: {:?}", h.actions);
    }
    // an event that does not repeat is not asked
    h.actions.clear();
    let gym = H::rect(&v, &format!("event:Gym:{}", t::today())).center();
    h.drag(&mut v, &store, true, gym, gym + Vec2::new(0.0, hh));
    assert!(v.drag.ask.is_none() && h.actions.len() == 1);
}

// spec: CAL-039
#[test]
fn cal_039_an_event_of_a_read_only_calendar_is_not_moved_and_says_why() {
    let _pin = wednesday();
    let (mut store, id, _dir) = store_with_samples("drag-ro");
    store.read_only.insert(id);
    let mut v = CalendarView::new(Size::Medium);
    v.mode = Mode::Week;
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, true, vec![]);
    h.frame(&mut v, &store, true, vec![]);
    let today = t::today();
    let hh = hour_h(&v);
    let block = H::rect(&v, &format!("event:Gym:{today}"));
    let to = block.center() + Vec2::new(0.0, hh);
    h.grab(&mut v, &store, true, block.center(), to);
    h.let_go(&mut v, &store, true, to);
    assert_eq!(h.actions, vec!["notice:“Test” is read-only, so its events cannot be moved".to_string()]);
    // the edge too, and the repeating ones are not asked
    h.actions.clear();
    let edge = H::rect(&v, &format!("resize:Gym:{today}"));
    h.drag(&mut v, &store, true, edge.center(), edge.center() + Vec2::new(0.0, hh));
    assert_eq!(h.actions.len(), 1);
    assert!(h.actions[0].starts_with("notice:"), "{:?}", h.actions);
    h.actions.clear();
    let book = v.rects.iter().find(|r| r.0.starts_with("event:Book club:")).map(|r| r.1).unwrap();
    h.drag(&mut v, &store, true, book.center(), book.center() + Vec2::new(0.0, hh));
    assert!(v.drag.ask.is_none() && h.actions.len() == 1 && h.actions[0].starts_with("notice:"), "{:?}", h.actions);
    // dragging it out of the calendar to import it is not refused
    h.actions.clear();
    let outside = Pos2::new(600.0, 2.0);
    h.grab(&mut v, &store, true, block.center(), outside);
    let (kept, act) = h.let_go_and_look(&mut v, &store, outside);
    assert!(act.is_none() && kept, "the import has its event");
}

// spec: CAL-040
#[test]
fn cal_040_the_header_undo_button_and_ctrl_z_over_the_calendar_ask_for_an_undo() {
    let _pin = wednesday();
    let (mut store, id, _dir) = store_with_samples("drag-undo");
    let mut v = CalendarView::new(Size::Medium);
    v.mode = Mode::Week;
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, true, vec![]);
    assert!(!v.rects.iter().any(|r| r.0 == "undo"), "nothing to undo yet");
    h.frame(&mut v, &store, true, vec![key(egui::Key::Z, Modifiers::COMMAND)]);
    assert!(h.actions.is_empty());
    // a move that worked
    let today = t::today();
    let o = store.occurrences(today, today).into_iter().find(|o| store.event(o).is_some_and(|e| e.summary == "Gym")).unwrap();
    let job = store.reschedule(&id, &o, o.start + H, o.end + H, crate::calendar::store::Scope::All, None).unwrap();
    let r = wait(&job);
    store.job_done(&job, r.is_ok());
    store.after_write(std::slice::from_ref(&id));
    h.frame(&mut v, &store, true, vec![]);
    h.frame(&mut v, &store, true, vec![]);
    h.click(&mut v, &store, true, "undo");
    assert_eq!(h.actions, vec!["undo".to_string()]);
    // Ctrl+Z with the pointer over the calendar; elsewhere it is not the calendar's
    h.actions.clear();
    h.frame(&mut v, &store, true, vec![Event::PointerMoved(Pos2::new(5000.0, 5000.0))]);
    h.frame(&mut v, &store, true, vec![key(egui::Key::Z, Modifiers::COMMAND)]);
    assert!(h.actions.is_empty(), "{:?}", h.actions);
    h.frame(&mut v, &store, true, vec![Event::PointerMoved(Pos2::new(600.0, 400.0))]);
    h.frame(&mut v, &store, true, vec![key(egui::Key::Z, Modifiers::COMMAND)]);
    assert_eq!(h.actions, vec!["undo".to_string()]);
}

/// A week view with one timed event over three days: "Trip" from today 15:00 to the day after tomorrow 11:00 (the clock of this computer), beside the sample events.
fn week_with_trip() -> (CalendarStore, CalendarView, H, (test_dir::TestDir, t::PinGuard)) {
    let pin = wednesday();
    let (mut store, _, dir) = store_with_samples("drag-trip");
    let file = crate::calendar::store::file_of(&store.sources[0]).unwrap().to_path_buf();
    let trip = "BEGIN:VEVENT\r\nUID:trip\r\nDTSTART:20261125T150000\r\nDTEND:20261127T110000\r\nSUMMARY:Trip\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let ics = crate::fsutil::read_to_string(&file).unwrap().replace("END:VCALENDAR\r\n", trip).replace("END:VCALENDAR\n", trip);
    std::fs::write(&file, ics).unwrap();
    let src = store.sources[0].clone();
    store.set_sources(vec![src]);
    let mut v = CalendarView::new(Size::Medium);
    v.mode = Mode::Week;
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, true, vec![]);
    h.frame(&mut v, &store, true, vec![]);
    (store, v, h, (dir, pin))
}

/// The pointer position in the column of `day` at `hour` o'clock.
fn at_hour(v: &CalendarView, day: i64, hour: i64) -> Pos2 {
    let hours = H::rect(v, "hours");
    Pos2::new(H::rect(v, &format!("day:{day}")).center().x, hours.min.y + hours.height() / 24.0 * hour as f32)
}

// spec: CAL-042
#[test]
fn cal_042_the_end_of_an_event_over_several_days_goes_to_the_day_under_the_pointer() {
    let (store, mut v, mut h, _dir) = week_with_trip();
    let today = t::today();
    let (start, _) = times(&store, "Trip");
    let edge = H::rect(&v, &format!("resize:Trip:{}", today + 2));
    // the day before the end, at 18:00: the days follow the pointer, not only the time
    let to = at_hour(&v, today + 1, 18);
    h.drag(&mut v, &store, true, edge.center(), to);
    assert_eq!(h.actions, vec![format!("reschedule:Trip:{start}:{start}:{}:All", t::local_to_utc(today + 1, 18 * H))]);
    // and a day later than it was, at 10:00
    h.actions.clear();
    let to = at_hour(&v, today + 3, 10);
    h.drag(&mut v, &store, true, edge.center(), to);
    assert_eq!(h.actions, vec![format!("reschedule:Trip:{start}:{start}:{}:All", t::local_to_utc(today + 3, 10 * H))]);
}

// spec: CAL-042
#[test]
fn cal_042_the_start_of_an_event_over_several_days_has_an_edge_at_the_top_and_never_passes_the_end() {
    let (store, mut v, mut h, _dir) = week_with_trip();
    let today = t::today();
    let (start, end) = times(&store, "Trip");
    let first = H::rect(&v, &format!("event:Trip:{today}"));
    let edge = H::rect(&v, &format!("resize-start:Trip:{today}"));
    assert!(edge.height() <= 6.0 && (edge.min.y - first.min.y).abs() < 1.0, "a strip at the top edge of the first block");
    // the days in between and the last one have no top edge, a single-day event has none either
    assert!(!v.rects.iter().any(|r| r.0 == format!("resize-start:Trip:{}", today + 1) || r.0 == format!("resize-start:Trip:{}", today + 2) || r.0.starts_with("resize-start:Gym")));
    // tomorrow at 10:00: the end stays
    let to = at_hour(&v, today + 1, 10);
    h.drag(&mut v, &store, true, edge.center(), to);
    assert_eq!(h.actions, vec![format!("reschedule:Trip:{start}:{}:{end}:All", t::local_to_utc(today + 1, 10 * H))]);
    // far behind the end: 15 minutes before it
    h.actions.clear();
    let to = at_hour(&v, today + 3, 20);
    h.drag(&mut v, &store, true, edge.center(), to);
    assert_eq!(h.actions, vec![format!("reschedule:Trip:{start}:{}:{end}:All", end - 15 * 60)]);
}
