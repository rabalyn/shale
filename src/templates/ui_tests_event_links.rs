//! Through the window: the details a meeting note takes from its event and their update (TPL-108 to TPL-110), the card of the
//! event (CAL-055, CAL-057) and the jump of a link to it (CAL-056).

use super::{standup_note, vevent, W};
use crate::app::{RightPanel, View};
use crate::calendar::ui::Mode;
use crate::sidebar::Item;
use eframe::egui::{Key, Modifiers, OutputCommand, PointerButton};
use std::path::{Path, PathBuf};

const TEAMS: &str = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_x/0";
const DETAILS: &str = "---\ntemplate:\n  name: Event note\n  folder: Meetings\n  filename: \"{{event:date}} {{event:title}}\"\n---\n# {{event:title}}\n\n> [!info] Meeting\n> {{event:details}}\n\nNotes\n";

fn standup(extra: &str) -> String {
    vevent("standup@x", "Standup", 9, extra)
}

/// A note made with the template `DETAILS` from the event `Standup`.
fn made(tag: &str, events: &str) -> (W, PathBuf) {
    let mut w = W::new(tag, &[("templates/notes/Event note.md", DETAILS)]);
    w.seed_calendar(events);
    w.app.new_from_template(Path::new(""), "Event note");
    w.hl.frames(&mut w.app, 3);
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    (w, standup_note())
}

/// A window with a note open and the calendar `events`.
fn window(tag: &str, events: &str) -> W {
    let mut w = W::new(tag, &[("Host.md", "First line\n")]);
    w.seed_calendar(events);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    w
}

fn address(uid: &str) -> String {
    crate::event_link::address(uid, None).unwrap()
}

// spec: TPL-108
#[test]
fn tpl_108_a_note_made_from_an_event_carries_its_details() {
    let (w, rel) = made("details-made", &standup(&format!("DESCRIPTION:Join {TEAMS}\r\nLOCATION:Room 4\r\n")));
    let text = w.app.notes[&rel].text.clone();
    assert!(text.contains("> **When:** [") && text.contains("](shale://event/standup@x)"), "{text}");
    for line in [format!("> **Join:** <{TEAMS}>"), "> **Location:** Room 4".into(), "> **Calendar:** Work".into()] {
        assert!(text.contains(&format!("{line}\n")), "{line} in {text}");
    }
    assert!(!text.contains("{{") && !text.contains("**Repeats:**"), "{text}");
}

// spec: TPL-110
#[test]
fn tpl_110_update_from_event_asks_per_detail_line_and_is_one_undo_step() {
    let (mut w, rel) = made("details-update", &standup("LOCATION:Room 4\r\nSEQUENCE:1\r\nLAST-MODIFIED:20261201T080000Z\r\n"));
    let before = w.app.notes[&rel].text.clone();
    w.seed_calendar(&standup(&format!("LOCATION:Room 5\r\nDESCRIPTION:{TEAMS}\r\nSEQUENCE:2\r\nLAST-MODIFIED:20261205T080000Z\r\n")));
    w.app.update_from_event(&rel);
    w.hl.frames(&mut w.app, 3);
    assert!(w.updating() && w.painted_part("**Location:** Room 4 is now **Location:** Room 5"), "{:?}", w.hl.text);
    w.click_text("Replace the line");
    w.settle();
    assert!(w.painted_part("New in the event: **Join:**"), "{:?}", w.hl.text);
    w.click_text("Add the line");
    w.settle();
    assert!(!w.updating(), "{:?}", w.hl.text);
    let text = w.app.notes[&rel].text.clone();
    assert!(text.contains("> **Location:** Room 5\n") && text.contains(&format!("> **Join:** <{TEAMS}>\n")) && text.ends_with("Notes\n"), "{text}");
    w.app.open(&rel, false);
    w.settle();
    w.key(Key::Z, Modifiers::COMMAND);
    w.settle();
    assert_eq!(w.app.notes[&rel].text, before, "one undo takes it all back");
}

// spec: CAL-056
#[test]
fn cal_056_a_link_goes_to_the_day_in_the_view_that_is_set_and_opens_the_card() {
    for mode in [Mode::Month, Mode::Week, Mode::Day] {
        let mut w = window("jump-mode", &standup(""));
        let today = crate::time::today();
        w.app.cal.side.mode = mode;
        w.app.cal.side.anchor = today - 70;
        w.app.cal.side.selected = today - 70;
        w.app.open_address(&address("standup@x"));
        w.settle();
        let side = &w.app.cal.side;
        assert!(side.mode == mode && side.anchor == today && side.selected == today, "the view stays and shows the day");
        assert!(side.popup.is_some(), "the card is open");
        assert!(w.app.tabbar.tabs[w.app.tabbar.active].view == View::Note("Host.md".into()), "the note stays in front");
    }
}

// spec: CAL-056
#[test]
fn cal_056_a_link_of_a_series_goes_to_its_occurrence() {
    let mut w = window("jump-series", &standup("RRULE:FREQ=DAILY;COUNT=20\r\n"));
    let day = crate::time::today() + 9;
    let link = crate::event_link::address("standup@x", Some(crate::time::civil_from_days(day))).unwrap();
    w.app.open_address(&link);
    w.settle();
    assert_eq!(w.app.cal.side.anchor, day);
    assert_eq!(w.app.cal.side.popup.as_ref().map(|p| p.occ.start_day()), Some(day));
}

// spec: CAL-056
#[test]
fn cal_056_a_hidden_sidebar_or_calendar_is_brought_to_the_front() {
    let mut w = window("jump-hidden", &standup(""));
    w.app.side.layout.show_panel(RightPanel::Outline);
    w.app.cfg.show_right = false;
    w.settle();
    w.app.open_address(&address("standup@x"));
    w.settle();
    assert!(w.app.cfg.show_right && w.app.cal.side.popup.is_some());
    assert!(w.app.side.layout.views.iter().any(|v| v.active == Item::Panel(RightPanel::CALENDAR)));
}

// spec: CAL-056
#[test]
fn cal_056_with_no_calendar_in_the_sidebar_the_calendar_tab_opens() {
    let mut w = window("jump-tab", &standup(""));
    for view in &mut w.app.side.layout.views {
        view.icons.retain(|i| *i != Item::Panel(RightPanel::CALENDAR));
    }
    w.app.open_address(&address("standup@x"));
    w.settle();
    assert!(w.app.tabbar.tabs[w.app.tabbar.active].view == View::calendar());
    assert!(w.app.cal.main.popup.is_some() && w.app.cal.side.popup.is_none());
}

// spec: CAL-056
#[test]
fn cal_056_a_link_of_a_loading_calendar_waits_unless_the_person_moved_on() {
    let link = address("standup@x");
    for moved in [false, true] {
        let mut w = window("jump-late", "");
        w.app.calendar.fake_loading = true;
        // (no `settle`: it would wait for the load to end)
        w.app.open_address(&link);
        w.hl.frames(&mut w.app, 3);
        assert!(w.app.cal.link.is_some() && w.app.toasts.is_empty(), "it waits");
        if moved {
            w.app.cal.side.anchor += 40;
            w.hl.frames(&mut w.app, 3);
        }
        w.seed_calendar(&standup(""));
        w.app.calendar.fake_loading = false;
        // the next frame ends the wait
        w.settle();
        assert_eq!(w.app.cal.side.popup.is_some(), !moved, "moved: {moved}");
        assert!(w.app.cal.link.is_none() && w.app.toasts.is_empty());
    }
}

// spec: CAL-056
#[test]
fn cal_056_a_gone_event_shows_its_day_and_says_so_once() {
    let mut w = window("jump-gone", "");
    let day = crate::time::today() + 50;
    w.app.open_address(&crate::event_link::address("gone@x", Some(crate::time::civil_from_days(day))).unwrap());
    w.settle();
    assert_eq!(w.app.cal.side.anchor, day);
    assert!(w.app.cal.side.popup.is_none());
    assert_eq!(w.app.toasts.len(), 1, "{:?}", w.app.toasts);
}

// spec: CAL-056
#[test]
fn cal_056_a_click_on_the_link_in_the_note_shows_the_event_and_hover_says_it() {
    let text = format!("[the meeting]({})\n\nmore\n", address("standup@x"));
    let mut w = W::new("jump-click", &[("Host.md", &text)]);
    w.seed_calendar(&standup(""));
    assert!(w.app.event_link_words(&address("standup@x")).is_some_and(|t| t.starts_with("Standup\n")));
    assert_eq!(w.app.event_link_words(&address("gone@x")), None);
    w.app.open(Path::new("Host.md"), false);
    w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
    w.settle();
    let at = w.at("the meeting");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.settle();
    assert!(w.app.cal.side.popup.is_some(), "{:?}", w.hl.text);
}

// spec: CAL-055, CAL-057
#[test]
fn cal_057_the_card_has_the_join_row_and_copies_a_link_to_the_event() {
    let mut w = window("card", &vevent("a b@x", "Plan [1]", 9, &format!("DESCRIPTION:{TEAMS}\r\nLOCATION:Room 4\r\n")));
    w.app.open_address(&address("a b@x"));
    w.settle();
    let rect = |w: &W, key: &str| w.app.cal.side.rects.iter().find(|(k, _)| k == key).map(|r| r.1);
    assert!(rect(&w, "popup-join").is_some(), "{:?}", w.hl.text);
    let at = rect(&w, "popup-copy-link").unwrap().center();
    let mut copied = None;
    for pressed in [true, false] {
        let out = w.hl.frame(&mut w.app, vec![crate::ui_test_support::Headless::button(at, PointerButton::Primary, pressed)]);
        copied = copied.or_else(|| out.platform_output.commands.into_iter().find_map(|c| if let OutputCommand::CopyText(t) = c { Some(t) } else { None }));
    }
    let copied = copied.expect("something is copied");
    assert!(copied.starts_with("[Plan (1) · ") && copied.ends_with("](shale://event/a%20b@x)"), "{copied}");
}
