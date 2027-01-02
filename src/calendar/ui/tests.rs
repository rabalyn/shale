use super::*;
use crate::calendar::store::{CalendarSource, SourceKind};
use eframe::egui::{Event, Modifiers, PointerButton, RawInput};

mod dragging_tests;

struct H {
    ctx: egui::Context,
    t: f64,
    actions: Vec<String>,
    /// The texts of the last frame and where they are, and what was put on the clipboard last.
    painted: Vec<(String, Rect)>,
    copied: Option<String>,
}

impl H {
    fn frame(&mut self, v: &mut CalendarView, store: &CalendarStore, large: bool, events: Vec<Event>) {
        self.t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 900.0))), time: Some(self.t), events, ..Default::default() };
        let mut act = None;
        let mut out = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                if let Some(a) = v.show(ui, store, true, large) {
                    act = Some(a);
                }
            });
        });
        out.textures_delta.clear();
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = Some(t.clone());
            }
        }
        self.painted = crate::reader::tests::shapes_text(&out.shapes);
        if let Some(a) = act {
            self.actions.push(match a {
                CalAction::Settings => "settings".into(),
                CalAction::OpenUrl(u) => format!("url:{u}"),
                CalAction::OpenLarge => "large".into(),
                CalAction::NewEventAt(s) => format!("new:{s}"),
                CalAction::Edit(o) => format!("edit:{}", store.event(&o).map(|e| e.summary.clone()).unwrap_or_default()),
                CalAction::EditOne(o) => format!("edit-one:{}:{}", store.event(&o).map(|e| e.summary.clone()).unwrap_or_default(), o.start),
                CalAction::DeleteOne(o) => format!("delete-one:{}:{}", store.event(&o).map(|e| e.uid.clone()).unwrap_or_default(), o.start),
                CalAction::Delete(o) => format!("delete:{}", store.event(&o).map(|e| e.uid.clone()).unwrap_or_default()),
                CalAction::Import(o) => format!("import:{}:{}", store.event(&o).map(|e| e.summary.clone()).unwrap_or_default(), o.start),
                CalAction::Reschedule { occ, start, end, scope } => format!("reschedule:{}:{}:{start}:{end}:{scope:?}", store.event(&occ).map(|e| e.summary.clone()).unwrap_or_default(), occ.start),
                CalAction::Undo => "undo".into(),
                CalAction::Notice(m) => format!("notice:{m}"),
                CalAction::OpenNote(p) => format!("note:{}", p.display()),
            });
        }
    }
    fn rect(v: &CalendarView, key: &str) -> Rect {
        v.rects.iter().find(|(k, _)| k == key || k.starts_with(&format!("{key}:"))).map(|r| r.1).unwrap_or_else(|| panic!("no {key}; have {:?}", v.rects.iter().map(|r| &r.0).take(80).collect::<Vec<_>>()))
    }
    fn click(&mut self, v: &mut CalendarView, store: &CalendarStore, large: bool, key: &str) {
        let p = Self::rect(v, key).center();
        self.click_at(v, store, large, p);
    }
    fn click_at(&mut self, v: &mut CalendarView, store: &CalendarStore, large: bool, p: Pos2) {
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(v, store, large, vec![Event::PointerMoved(p)]);
        self.frame(v, store, large, vec![b(true)]);
        self.frame(v, store, large, vec![b(false)]);
        self.frame(v, store, large, vec![]);
    }
    fn right_click_at(&mut self, v: &mut CalendarView, store: &CalendarStore, large: bool, p: Pos2) {
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
        self.frame(v, store, large, vec![Event::PointerMoved(p)]);
        self.frame(v, store, large, vec![b(true)]);
        self.frame(v, store, large, vec![b(false)]);
        self.frame(v, store, large, vec![]);
    }
    fn dblclick_at(&mut self, v: &mut CalendarView, store: &CalendarStore, large: bool, p: Pos2) {
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(v, store, large, vec![Event::PointerMoved(p)]);
        self.frame(v, store, large, vec![b(true)]);
        self.frame(v, store, large, vec![b(false)]);
        self.frame(v, store, large, vec![b(true)]);
        self.frame(v, store, large, vec![b(false)]);
        self.frame(v, store, large, vec![]);
    }
}

/// One directory per call: `cargo test` runs the tests as threads of one process, and many share a tag.
fn store_with_samples(tag: &str) -> (CalendarStore, String, test_dir::TestDir) {
    let dir = test_dir::TestDir::new(&format!("calui-{tag}"));
    let mut s = CalendarStore::new(vec![], dir.to_path_buf());
    let src = s.new_local_source("Test", &[]);
    let id = src.id.clone();
    s.set_sources(vec![src]);
    s.fill_sample(&id).unwrap();
    (s, id, dir)
}

#[test]
fn view_buttons_switch_modes_sizes_and_dates() {
    let (store, _, _dir) = store_with_samples("modes");
    let mut v = CalendarView::new(Size::Small);
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, false, vec![]);
    for (key, mode) in [("mode:Week", Mode::Week), ("mode:Day", Mode::Day), ("mode:Month", Mode::Month)] {
        h.click(&mut v, &store, false, key);
        assert_eq!(v.mode, mode, "{key}");
    }
    for (key, size) in [("size:M", Size::Medium), ("size:L", Size::Large), ("size:S", Size::Small)] {
        h.click(&mut v, &store, false, key);
        assert_eq!(v.size, size, "{key}");
    }
    let a = v.anchor;
    h.click(&mut v, &store, false, "next");
    assert!(v.anchor > a, "next month");
    h.click(&mut v, &store, false, "prev");
    h.click(&mut v, &store, false, "prev");
    assert!(v.anchor < a, "previous month");
    h.click(&mut v, &store, false, "today");
    assert_eq!(v.anchor, t::today());
    h.click(&mut v, &store, false, "settings");
    h.click(&mut v, &store, false, "large");
    let before = t::now();
    h.click(&mut v, &store, false, "new");
    assert_eq!(h.actions[..2], ["settings".to_string(), "large".into()]);
    let start: i64 = h.actions[2].strip_prefix("new:").unwrap().parse().unwrap();
    assert!(start >= before - 60 && start <= before + 1800, "the next half hour from now");
    assert_eq!(t::utc_to_local(start).1 % 1800, 0, "on :00 or :30");
    // week mode steps by 7 days, day mode by 1
    h.click(&mut v, &store, false, "mode:Week");
    let a = v.anchor;
    h.click(&mut v, &store, false, "next");
    assert_eq!(v.anchor, a + 7);
    h.click(&mut v, &store, false, "mode:Day");
    h.click(&mut v, &store, false, "next");
    assert_eq!(v.anchor, a + 8);
}

#[test]
fn small_month_lists_the_selected_day_and_opens_details() {
    let (store, _, _dir) = store_with_samples("small");
    let mut v = CalendarView::new(Size::Small);
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, false, vec![]);
    h.frame(&mut v, &store, false, vec![]);
    assert!(v.rects.iter().any(|r| r.0 == "agenda:Design review"), "today's events are listed under the grid");
    h.click(&mut v, &store, false, "agenda:Design review");
    let p = v.popup.as_ref().expect("clicking an event opens the details popup");
    assert_eq!(store.event(&p.occ).unwrap().summary, "Design review");
    assert!(v.rects.iter().any(|r| r.0 == "popup-close"));
    h.click(&mut v, &store, false, "popup-close");
    assert!(v.popup.is_none(), "Close button");
    // selecting the busy day lists its events
    let busy = t::today() + 2;
    h.click(&mut v, &store, false, &format!("day:{busy}"));
    assert_eq!(v.selected, busy);
    assert!(v.rects.iter().any(|r| r.0 == "agenda:Retro"));
    // Esc closes the popup, and so does a click elsewhere
    h.click(&mut v, &store, false, "agenda:Retro");
    assert!(v.popup.is_some());
    h.frame(&mut v, &store, false, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    assert!(v.popup.is_none(), "Esc");
    h.click(&mut v, &store, false, "agenda:Retro");
    h.click_at(&mut v, &store, false, Pos2::new(1150.0, 880.0));
    assert!(v.popup.is_none(), "click outside");
}

// spec: CAL-034
#[test]
fn cal_034_the_popup_of_a_clicked_event_has_an_import_button() {
    let (store, _, _dir) = store_with_samples("import-popup");
    let mut v = CalendarView::new(Size::Small);
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, false, vec![]);
    h.frame(&mut v, &store, false, vec![]);
    h.click(&mut v, &store, false, "agenda:Design review");
    assert!(v.popup.is_some());
    h.click(&mut v, &store, false, "popup-import");
    assert_eq!(h.actions.len(), 1, "{:?}", h.actions);
    assert!(h.actions[0].starts_with("import:Design review:"), "{:?}", h.actions);
    assert!(v.popup.is_none(), "the popup closes");
}

// spec: CAL-046
#[test]
fn cal_046_an_event_with_a_note_shows_meeting_note_and_opens_it() {
    let (mut store, _, _dir) = store_with_samples("meeting-note");
    let uid = store.events.values().flatten().find(|e| e.summary == "Design review").map(|e| e.uid.clone()).unwrap();
    let mut v = CalendarView::new(Size::Small);
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, false, vec![]);
    h.frame(&mut v, &store, false, vec![]);
    h.click(&mut v, &store, false, "agenda:Design review");
    assert!(v.popup.is_some() && !v.rects.iter().any(|r| r.0 == "popup-meeting-note"), "no note, no button");
    let note = std::path::Path::new("Meetings").join("Design review.md");
    store.meeting_notes.insert(uid, note.clone());
    h.frame(&mut v, &store, false, vec![]);
    h.click(&mut v, &store, false, "popup-meeting-note");
    assert_eq!(h.actions, [format!("note:{}", note.display())], "the button opens the note");
    assert!(v.popup.is_none(), "the popup closes");
}

// spec: CAL-034
#[test]
fn cal_034_the_right_click_menu_of_an_event_has_an_import_entry_in_every_view() {
    let (store, _, _dir) = store_with_samples("import-menu");
    let mut v = CalendarView::new(Size::Small);
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, false, vec![]);
    h.frame(&mut v, &store, false, vec![]);
    // the list under the small grid
    let p = H::rect(&v, "agenda:Design review").center();
    h.right_click_at(&mut v, &store, false, p);
    assert!(v.popup.is_none(), "a right click opens the menu, not the popup");
    h.click(&mut v, &store, false, "menu-import");
    assert_eq!(h.actions.len(), 1, "{:?}", h.actions);
    assert!(h.actions[0].starts_with("import:Design review:"), "{:?}", h.actions);
    // a chip of the month grid and a block of the week grid
    let today = t::today();
    for mode in [Mode::Month, Mode::Week, Mode::Day] {
        let mut v = CalendarView::new(Size::Large);
        v.mode = mode;
        h.actions.clear();
        h.frame(&mut v, &store, true, vec![]);
        h.frame(&mut v, &store, true, vec![]);
        let r = H::rect(&v, &format!("event:Design review:{today}"));
        h.right_click_at(&mut v, &store, true, r.center());
        h.click(&mut v, &store, true, "menu-import");
        assert_eq!(h.actions.len(), 1, "{mode:?}: {:?}", h.actions);
        assert!(h.actions[0].starts_with("import:Design review:"), "{:?}", h.actions);
    }
}

#[test]
fn bigger_month_shows_event_chips_and_more() {
    let (store, _, _dir) = store_with_samples("big");
    let mut v = CalendarView::new(Size::Medium);
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, true, vec![]);
    let busy = t::today() + 2;
    let busy_month = civil_from_days(busy).1 == civil_from_days(t::today()).1;
    if busy_month {
        assert!(v.rects.iter().any(|r| r.0 == format!("more:{busy}")), "a busy day doesn't fit and shows '+n more'");
        h.click(&mut v, &store, true, &format!("more:{busy}"));
        assert_eq!(v.mode, Mode::Day);
        assert_eq!(v.anchor, busy);
        assert!(v.rects.iter().filter(|r| r.0.starts_with("event:") && r.0.ends_with(&format!(":{busy}"))).count() >= 10, "the day view shows all of them");
    }
    h.click(&mut v, &store, true, "mode:Month");
    h.click(&mut v, &store, true, "size:L");
    let today = t::today();
    let chips = v.rects.iter().filter(|r| r.0.starts_with("event:") && r.0.ends_with(&format!(":{today}"))).count();
    assert!(chips >= 4, "large month cells hold several events, got {chips}");
    h.click(&mut v, &store, true, &format!("event:Lunch with Sam:{today}"));
    assert_eq!(store.event(&v.popup.as_ref().unwrap().occ).unwrap().summary, "Lunch with Sam");
}

// spec: CFG-100
#[test]
fn cfg_100_month_entries_take_the_small_step_and_follow_the_font_setting() {
    let (store, _, _dir) = store_with_samples("small-entries");
    let busy = t::today() + 2;
    let mut heights = Vec::new();
    for size in [14.0_f32, 20.0, 28.0] {
        let mut v = CalendarView::new(Size::Medium);
        v.anchor = busy;
        let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
        crate::theme::set_text_styles(&h.ctx, &crate::fonts::AreaFont::shale(size));
        h.frame(&mut v, &store, true, vec![]);
        h.frame(&mut v, &store, true, vec![]);
        let row = |font: egui::FontId| h.ctx.fonts_mut(|f| f.row_height(&font));
        let normal = row(theme::body_font());
        let cell = H::rect(&v, &format!("day:{busy}"));
        let chips: Vec<Rect> = v.rects.iter().filter(|r| r.0.starts_with("event:") && r.0.ends_with(&format!(":{busy}"))).map(|r| r.1).collect();
        assert_eq!(chips.len(), 2, "font {size}: two entries and '+n more' fit a medium cell");
        let more = H::rect(&v, &format!("more:{busy}"));
        assert!(chips.iter().chain([&more]).all(|c| cell.contains_rect(*c)), "font {size}: inside the cell");
        assert!(chips[0].bottom() <= chips[1].top() && chips[1].bottom() <= more.top(), "font {size}: no overlap");
        let (text, ink) = h.painted.iter().find(|(_, r)| chips[0].contains(r.center())).map(|p| (p.0.clone(), p.1.height())).expect("the entry has a text");
        // the painted rect is the ink of the letters: compare it with the same words in both fonts
        let laid = |font: egui::FontId| h.ctx.fonts_mut(|f| f.layout_no_wrap(text.clone(), font, egui::Color32::WHITE).mesh_bounds.height());
        let (small_ink, normal_ink) = (laid(theme::mark_font()), laid(theme::body_font()));
        assert!((ink - small_ink).abs() < 0.5 && ink < normal_ink - 0.5, "font {size}: entry {ink}, small {small_ink}, normal {normal_ink}");
        let entry = row(theme::mark_font());
        assert!(entry < normal - 1.0 && chips[0].height() >= entry - 0.5, "font {size}: the row holds its text: {entry} of {normal}");
        heights.push(entry);
    }
    assert!(heights[0] < heights[1] && heights[1] < heights[2], "the entries grow with the font: {heights:?}");
}

// spec: CAL-011
#[test]
fn week_view_blocks_and_delete_from_popup() {
    let (store, _, _dir) = store_with_samples("week");
    let mut v = CalendarView::new(Size::Medium);
    v.mode = Mode::Week;
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, true, vec![]);
    h.frame(&mut v, &store, true, vec![]);
    let today = t::today();
    let review = H::rect(&v, &format!("event:Design review:{today}"));
    let lunch = H::rect(&v, &format!("event:Lunch with Sam:{today}"));
    assert!(review.height() > lunch.height(), "90 minutes are taller than 60");
    assert!(review.min.y < lunch.min.y, "10:00 is above 12:30");
    // overlapping events sit side by side
    let focus = H::rect(&v, &format!("event:Focus time:{today}"));
    let call = H::rect(&v, &format!("event:Call with supplier:{today}"));
    assert!(focus.max.x <= call.min.x + 1.0 || call.max.x <= focus.min.x + 1.0, "overlapping events don't cover each other");
    h.click(&mut v, &store, true, &format!("event:Gym:{today}"));
    assert!(v.popup.is_some());
    h.click(&mut v, &store, true, "popup-delete");
    assert!(h.actions.is_empty(), "the first click only asks: {:?}", h.actions);
    assert!(v.popup.is_some());
    // "Keep" goes back to the buttons without deleting
    h.click(&mut v, &store, true, "popup-keep");
    assert!(h.actions.is_empty() && v.popup.is_some());
    h.click(&mut v, &store, true, "popup-delete");
    h.click(&mut v, &store, true, "popup-confirm");
    assert!(h.actions.iter().any(|a| a.starts_with("delete:sample-gym")), "{:?}", h.actions);
    assert!(v.popup.is_none());
    h.click(&mut v, &store, true, &format!("event:Gym:{today}"));
    h.click(&mut v, &store, true, "popup-edit");
    assert_eq!(h.actions.last().unwrap(), "edit:Gym");
    assert!(v.popup.is_none());
    // clicking a day header shows that day
    h.click(&mut v, &store, true, &format!("day:{}", today));
    assert_eq!(v.mode, Mode::Day);
}

// spec: CAL-007, CAL-011
#[test]
fn a_repeating_event_offers_this_date_or_all_repeats() {
    let (store, _, _dir) = store_with_samples("series");
    let mut v = CalendarView::new(Size::Medium);
    v.mode = Mode::Week;
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, true, vec![]);
    h.frame(&mut v, &store, true, vec![]);
    for (key, action) in [("popup-edit-one", "edit-one:Book club:"), ("popup-delete-one", "delete-one:sample-book"), ("popup-edit", "edit:Book club"), ("popup-delete", "delete:sample-book")] {
        h.click(&mut v, &store, true, "event:Book club");
        assert!(v.popup.is_some());
        h.click(&mut v, &store, true, key);
        if key.starts_with("popup-delete") {
            let n = h.actions.len();
            assert!(v.popup.is_some(), "{key}: the first click only asks");
            h.click(&mut v, &store, true, "popup-confirm");
            assert_eq!(h.actions.len(), n + 1, "{key}: only the confirmation sends the action");
        }
        assert!(h.actions.last().unwrap().starts_with(action), "{key}: {:?}", h.actions);
        assert!(v.popup.is_none());
    }
    // an event that does not repeat has the two plain buttons only
    h.click(&mut v, &store, true, "event:Gym");
    assert!(!v.rects.iter().any(|r| r.0 == "popup-edit-one" || r.0 == "popup-delete-one"));
    assert_eq!(reminder_text(&crate::calendar::ics::Alarm::before_start(900)), "15 minutes before");
    assert_eq!(reminder_text(&crate::calendar::ics::Alarm::before_start(86_400)), "1 day before");
    assert_eq!(reminder_text(&crate::calendar::ics::Alarm::before_start(0)), "at the start");
}

// spec: CAL-008
#[test]
fn next_half_hour_rounds_up() {
    let d = days_from_civil(2026, 11, 13);
    let at = |h: i64, m: i64| t::local_to_utc(d, h * 3600 + m * 60);
    assert_eq!(next_half_hour(at(10, 0)), at(10, 0));
    assert_eq!(next_half_hour(at(10, 1)), at(10, 30));
    assert_eq!(next_half_hour(at(10, 29)), at(10, 30));
    assert_eq!(next_half_hour(at(10, 31)), at(11, 0));
    assert_eq!(next_half_hour(at(23, 45)), t::local_to_utc(d + 1, 0));
}

// spec: CAL-008
#[test]
fn double_click_creates_events_in_every_view() {
    let (store, _, _dir) = store_with_samples("dbl");
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    let day = t::today() + 3;
    let local = |s: &str| -> (i64, i64) { t::utc_to_local(s.strip_prefix("new:").unwrap().parse().unwrap()) };
    // month, all sizes: that day, at the next half hour of the current time
    for size in [Size::Small, Size::Medium, Size::Large] {
        let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
        let mut v = CalendarView::new(size);
        v.anchor = day;
        h.actions.clear();
        h.frame(&mut v, &store, true, vec![]);
        let r = H::rect(&v, &format!("day:{day}"));
        h.dblclick_at(&mut v, &store, true, Pos2::new(r.center().x, r.min.y + 4.0));
        assert_eq!(h.actions.len(), 1, "{size:?}: {:?}", h.actions);
        let (d, secs) = local(&h.actions[0]);
        assert!(d == day || d == day + 1, "{size:?}");
        assert_eq!(secs % 1800, 0);
    }
    // day view: at the clicked time, rounded up to the next half hour
    let mut v = CalendarView::new(Size::Large);
    v.mode = Mode::Day;
    v.anchor = day;
    h.actions.clear();
    h.frame(&mut v, &store, true, vec![]);
    h.frame(&mut v, &store, true, vec![]);
    let g = H::rect(&v, "hours");
    let hour_h = g.height() / 24.0;
    let y = g.min.y + 9.25 * hour_h; // 09:15
    assert!(y < 880.0 && y > 0.0, "the 9 o'clock row is on screen: {y}");
    h.dblclick_at(&mut v, &store, true, Pos2::new(g.max.x - 20.0, y));
    assert_eq!(h.actions.len(), 1, "{:?}", h.actions);
    assert_eq!(local(&h.actions[0]), (day, 9 * 3600 + 30 * 60));
    // week view: the column decides the day
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    let mut v = CalendarView::new(Size::Medium);
    v.mode = Mode::Week;
    v.anchor = day;
    h.actions.clear();
    h.frame(&mut v, &store, true, vec![]);
    h.frame(&mut v, &store, true, vec![]);
    let g = H::rect(&v, "hours");
    let col = H::rect(&v, &format!("day:{day}"));
    let y = g.min.y + 11.6 * g.height() / 24.0; // 11:36
    h.dblclick_at(&mut v, &store, true, Pos2::new(col.center().x, y));
    assert_eq!(local(&h.actions[0]), (day, 12 * 3600));
    // a single click on an empty spot does nothing
    h.actions.clear();
    h.click_at(&mut v, &store, true, Pos2::new(col.center().x, y));
    assert!(h.actions.is_empty());
}

#[test]
fn empty_store_offers_to_add_a_calendar() {
    let dir = test_dir::TestDir::new("calui-empty");
    let store = CalendarStore::new(vec![], dir.to_path_buf());
    let mut v = CalendarView::new(Size::Small);
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, false, vec![]);
    h.click(&mut v, &store, false, "add-calendar");
    assert_eq!(h.actions, vec!["settings".to_string()]);
    let _ = CalendarSource { id: String::new(), name: String::new(), color: String::new(), enabled: true, sync_minutes: 15, kind: SourceKind::Local { file: Default::default() } };
}

#[test]
fn texts() {
    let d = days_from_civil(2026, 11, 20);
    let o = Occ { source: 0, event: 0, start: d * 86_400, end: (d + 3) * 86_400, all_day: true };
    assert_eq!(when_text(&o), "Fri, 20 Nov 2026 – Sun, 22 Nov 2026 (3 days)");
    assert_eq!(rrule_text("FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6"), "weekly on Mon, Wed, 6 times");
    assert_eq!(rrule_text("FREQ=MONTHLY;INTERVAL=2"), "every 2 months");
}

/// Lay the header out in a pane `w` points wide; the rects of its parts by key.
fn header_at(w: f32, large: bool) -> Vec<(String, Rect)> {
    let (store, _, _dir) = store_with_samples(&format!("hdr{}", w as i32));
    let mut v = CalendarView::new(Size::Small);
    let ctx = egui::Context::default();
    for k in 0..3 {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, 600.0))), time: Some(k as f64 * 0.05), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
                v.show(ui, &store, true, large);
            });
        });
        out.textures_delta.clear();
    }
    v.rects.into_iter().filter(|(k, _)| ["title", "prev", "today", "next", "settings", "large", "new"].contains(&k.as_str()) || k.starts_with("mode:") || k.starts_with("size:")).collect()
}

// spec: LAY-019
#[test]
fn lay_019_the_calendar_header_wraps_and_never_overlaps_at_any_width() {
    for w in [120.0, 150.0, 185.0, 200.0, 230.0, 260.0, 330.0, 560.0, 1200.0] {
        for large in [false, true] {
            let parts = header_at(w, large);
            assert!(parts.len() >= 10, "at {w}: {parts:?}");
            for (k, r) in &parts {
                assert!(r.min.x >= -0.5 && r.max.x <= w + 0.5, "{k} leaves the pane at width {w}: {r:?}");
            }
            for (i, (ka, a)) in parts.iter().enumerate() {
                for (kb, b) in &parts[i + 1..] {
                    assert!(!a.shrink(0.5).intersects(b.shrink(0.5)), "{ka} {a:?} overlaps {kb} {b:?} at width {w}");
                }
            }
        }
    }
}

// spec: LAY-019
#[test]
fn lay_019_the_header_is_one_line_when_wide_and_the_buttons_go_below_the_title_when_narrow() {
    let get = |parts: &[(String, Rect)], k: &str| parts.iter().find(|(n, _)| n == k).map(|p| p.1).unwrap();
    let wide = header_at(1200.0, false);
    let (title, prev, settings) = (get(&wide, "title"), get(&wide, "prev"), get(&wide, "settings"));
    assert!((title.center().y - prev.center().y).abs() < 6.0 && (settings.center().y - prev.center().y).abs() < 6.0, "one line when wide");
    assert!(title.min.x > prev.max.x && settings.min.x > title.max.x);
    for w in [150.0, 185.0, 230.0] {
        let narrow = header_at(w, false);
        let title = get(&narrow, "title");
        for k in ["prev", "today", "next", "settings", "large", "new"] {
            assert!(get(&narrow, k).min.y >= title.max.y - 0.5, "{k} is below the title at width {w}");
        }
    }
}

// spec: TXT-011
#[test]
fn txt_011_select_all_of_the_open_event_copies_it_and_the_popup_stays_open_under_the_menu() {
    let (store, _, _dir) = store_with_samples("select");
    let mut v = CalendarView::new(Size::Small);
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, false, vec![]);
    h.frame(&mut v, &store, false, vec![]);
    h.click(&mut v, &store, false, "agenda:Design review");
    h.frame(&mut v, &store, false, vec![]);
    let at = |h: &H, shown: &str| h.painted.iter().rev().find(|(t, _)| t == shown).unwrap_or_else(|| panic!("`{shown}`: {:?}", h.painted)).1.center();
    let title = at(&h, "Design review");
    h.right_click_at(&mut v, &store, false, title);
    h.frame(&mut v, &store, false, vec![]);
    let entry = at(&h, "Select all");
    h.click_at(&mut v, &store, false, entry);
    assert!(v.popup.is_some(), "the click on the menu does not close the event");
    h.frame(&mut v, &store, false, vec![Event::Copy]);
    h.frame(&mut v, &store, false, vec![]);
    let copied = h.copied.clone().expect("copied");
    assert!(copied.starts_with("Design review\n"), "{copied:?}");
    assert!(!copied.contains("Retro"), "nothing of the list beside it: {copied:?}");
}

// spec: UX-003, CAL-034
#[test]
fn ux_002_an_event_is_imported_from_its_menu_by_keyboard() {
    let (store, _, _dir) = store_with_samples("menu-key-import");
    let mut v = CalendarView::new(Size::Small);
    let mut h = H { ctx: egui::Context::default(), t: 0.0, actions: vec![], painted: vec![], copied: None };
    h.frame(&mut v, &store, false, vec![]);
    h.click(&mut v, &store, false, "mode:Week");
    let press = |h: &mut H, v: &mut CalendarView, key: egui::Key| {
        for pressed in [true, false] {
            h.frame(v, &store, false, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
        }
    };
    let mut open = false;
    for _ in 0..300 {
        press(&mut h, &mut v, egui::Key::Tab);
        // what the menu key sets in the app (UX-003)
        crate::clickable::menu_key::frame(&h.ctx, true);
        for _ in 0..4 {
            h.frame(&mut v, &store, false, vec![]);
        }
        if egui::Popup::is_any_open(&h.ctx) {
            open = h.painted.iter().any(|(t, _)| t == "Import");
            if open {
                break;
            }
            press(&mut h, &mut v, egui::Key::Escape);
        }
    }
    assert!(open, "an event reached with Tab has its menu: {:?}", h.painted);
    press(&mut h, &mut v, egui::Key::Enter);
    h.frame(&mut v, &store, false, vec![]);
    assert!(h.actions.iter().any(|a| a.starts_with("import:")), "{:?}", h.actions);
}
