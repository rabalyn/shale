//! The front matter in the reading view (EDIT-063, EDIT-064, EDIT-086, CFG-052).

use crate::config::PropertiesView;
use crate::reader::{self, Caches, Extras, ReaderAction, SceneCache};
use crate::vault::Vault;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::path::Path;

const MAIL: &str = "---\ntype: email\nsubject: \"Plan\"\nfrom: \"Anna Müller <anna@x.de>\"\nto: \"Bob <bob@x.de>\"\ndate: 2026-11-12 14:30\nmessage-id: \"<abc@x.de>\"\ntags: [work]\n---\n\nBody text\n";

fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("props-{tag}"));
    crate::userguide::write_demo_vault(&d).unwrap();
    std::fs::write(d.join("Anna Müller.md"), "Contact\n").unwrap();
    (Vault::open(&d).unwrap(), d)
}

fn walk(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match s {
        egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.visual_bounding_rect())),
        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
        _ => {}
    }
}

/// Run frames of the reading view; `clicks` are texts to click (press and release) once they are
/// painted. Returns the last painted texts and the action taken.
fn run(v: &Vault, text: &str, view: PropertiesView, clicks: &[&str]) -> (Vec<(String, Rect)>, Option<ReaderAction>) {
    run_as(v, text, view, clicks, PointerButton::Primary, Modifiers::NONE)
}

/// [`run`] with the button and the keys held at the clicks.
fn run_as(v: &Vault, text: &str, view: PropertiesView, clicks: &[&str], button: PointerButton, modifiers: Modifiers) -> (Vec<(String, Rect)>, Option<ReaderAction>) {
    run_in(egui::Context::default(), v, text, view, clicks, button, modifiers)
}

/// [`run_as`] in the context `ctx`.
fn run_in(ctx: egui::Context, v: &Vault, text: &str, view: PropertiesView, clicks: &[&str], button: PointerButton, modifiers: Modifiers) -> (Vec<(String, Rect)>, Option<ReaderAction>) {
    let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
    let mut time = 0.0;
    let mut frame = |events: Vec<Event>| {
        time += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 500.0))), time: Some(time), events, ..Default::default() };
        let mut action = None;
        let mut painted: Vec<(String, Rect)> = vec![];
        let mut out = ctx.run_ui(raw, |ui| {
            action = reader::show(ui, text, v, Path::new("Start here.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras { properties: view, ..Default::default() });
        });
        out.textures_delta.clear();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut painted));
        (action, painted)
    };
    frame(vec![]);
    let (mut action, mut painted) = frame(vec![]);
    for c in clicks {
        let at = painted.iter().find(|(t, _)| t == c).unwrap_or_else(|| panic!("{c:?} is painted: {painted:?}")).1.center();
        let click = |pressed| vec![Event::ModifiersChanged(modifiers), Event::PointerMoved(at), Event::PointerButton { pos: at, button, pressed, modifiers }];
        frame(click(true));
        let (a, _) = frame(click(false));
        action = a.or(action);
        (_, painted) = frame(vec![]);
    }
    (painted, action)
}

fn texts(p: &[(String, Rect)]) -> Vec<&str> {
    p.iter().map(|(t, _)| t.as_str()).collect()
}

// spec: EDIT-063, EDIT-061
#[test]
fn a_mail_card_shows_the_header_and_no_raw_yaml_or_ids() {
    let (v, _d) = vault("mail");
    let (painted, _) = run(&v, MAIL, PropertiesView::Card, &[]);
    let t = texts(&painted);
    for want in ["Anna Müller", "to", "Bob", "2026-11-12 14:30", "#work", "Body text"] {
        assert!(t.contains(&want), "{want:?} in {t:?}");
    }
    assert!(!t.iter().any(|x| x.contains("message-id") || x.contains("abc@x.de") || x.contains("type: email")), "{t:?}");
    let date = painted.iter().find(|(x, _)| x == "2026-11-12 14:30").unwrap().1;
    let from = painted.iter().find(|(x, _)| x == "Anna Müller").unwrap().1;
    assert!(date.min.x > from.max.x + 100.0, "the date is right-aligned: {date:?} {from:?}");
}

// spec: EDIT-063, CFG-052
#[test]
fn the_toggle_shows_all_raw_properties_and_hides_them_again() {
    let (v, _d) = vault("toggle");
    let (closed, _) = run(&v, MAIL, PropertiesView::Card, &[]);
    assert!(!texts(&closed).iter().any(|x| x.contains("message-id")));
    let (open, _) = run(&v, MAIL, PropertiesView::Card, &["▸"]);
    assert!(texts(&open).iter().any(|x| x.contains("message-id")), "{:?}", texts(&open));
    assert!(texts(&open).contains(&"▾"));
}

// spec: EDIT-063, CFG-052, EDIT-060
#[test]
fn the_folded_view_is_one_line_and_the_raw_view_all_lines() {
    let (v, _d) = vault("modes");
    let (folded, _) = run(&v, MAIL, PropertiesView::Folded, &[]);
    let t = texts(&folded);
    assert!(t.contains(&"email · Anna Müller · 2026-11-12 · #work"), "{t:?}");
    assert!(!t.iter().any(|x| x.contains("message-id")));
    let (raw, _) = run(&v, MAIL, PropertiesView::Raw, &[]);
    assert!(texts(&raw).iter().any(|x| x.starts_with("message-id:")), "{:?}", texts(&raw));
}

// spec: EDIT-063
#[test]
fn an_event_card_has_the_time_place_and_a_word_card_the_page_chip() {
    let (v, _d) = vault("kinds");
    let event = "---\ntype: event\ntitle: Standup\nstart: 2026-11-12 14:30\nend: 2026-11-12 15:00\nlocation: Room 4\nrepeats: weekly\nevent-uid: \"u1\"\n---\n";
    let (painted, _) = run(&v, event, PropertiesView::Card, &[]);
    let t = texts(&painted);
    for want in ["2026-11-12 14:30 – 15:00", "repeats weekly", "Room 4"] {
        assert!(t.contains(&want), "{want:?} in {t:?}");
    }
    assert!(!t.iter().any(|x| x.contains("event-uid")));
    let (painted, _) = run(&v, "---\nprint-paper: A4\nprint-margins: 25 25 25 25\nprint-font-size: 11\n---\n", PropertiesView::Card, &[]);
    assert!(texts(&painted).contains(&"A4 · 2.5 cm margins · 11 pt"), "{:?}", texts(&painted));
    let (painted, _) = run(&v, "---\nstatus: open\n---\n", PropertiesView::Card, &[]);
    assert!(texts(&painted).contains(&"status:") && texts(&painted).contains(&"open"));
}

// spec: EDIT-064
#[test]
fn a_person_with_a_contact_note_is_a_link_and_one_without_is_text() {
    let (v, _d) = vault("people");
    let (_, action) = run(&v, MAIL, PropertiesView::Card, &["Anna Müller"]);
    match action {
        Some(ReaderAction::OpenLink { target, .. }) => assert_eq!(target, "Anna Müller"),
        _ => panic!("the contact is a link"),
    }
    let (_, action) = run(&v, MAIL, PropertiesView::Card, &["Bob"]);
    assert!(action.is_none(), "Bob has no note, so no link");
}

// spec: EDIT-108
#[test]
fn the_date_of_an_email_and_an_event_card_is_a_link_that_asks_for_that_day() {
    let (v, _d) = vault("dates");
    let day = crate::time::days_from_civil(2026, 11, 12);
    let (_, action) = run(&v, MAIL, PropertiesView::Card, &["2026-11-12 14:30"]);
    assert!(matches!(action, Some(ReaderAction::OpenDay(d)) if d == day), "the email date");
    let event = "---\ntype: event\ntitle: Standup\nstart: 2026-11-12 14:30\nend: 2026-11-12 15:00\n---\n";
    let (_, action) = run(&v, event, PropertiesView::Card, &["2026-11-12 14:30 – 15:00"]);
    assert!(matches!(action, Some(ReaderAction::OpenDay(d)) if d == day), "the event time");
    let odd = MAIL.replace("date: 2026-11-12 14:30", "date: yesterday");
    let (_, action) = run(&v, &odd, PropertiesView::Card, &[]);
    assert!(action.is_none(), "no click, no action");
}

// spec: EDIT-108
#[test]
fn the_open_day_action_selects_the_day_in_the_calendar_of_the_sidebar() {
    let (mut app, _) = crate::app::tests::test_app("open-day");
    let day = crate::time::days_from_civil(2031, 3, 9);
    let mut actions = vec![];
    crate::app::handle_reader_action(&mut actions, ReaderAction::OpenDay(day), Path::new("a.md"));
    assert!(matches!(actions.as_slice(), [a] if a.as_open_calendar_day() == Some(day)));
    app.cfg.show_right = false;
    app.actions = actions;
    app.process_actions();
    assert_eq!((app.cal.side.anchor, app.cal.side.selected, app.cfg.show_right), (day, day, true));
}

// spec: EDIT-086
#[test]
fn the_reading_view_draws_a_code_block_as_a_box_with_a_badge_at_its_top_right() {
    let (v, _d) = vault("code");
    let (painted, _) = run(&v, "```rust\nlet a = 1;\n```\n\n~~~\nplain\n~~~\n", PropertiesView::Raw, &[]);
    let at = |t: &str| painted.iter().find(|(p, _)| p == t).unwrap_or_else(|| panic!("{t:?} in {:?}", texts(&painted))).1;
    let (badge, code) = (at("rust"), at("let a = 1;"));
    assert!(badge.min.x > code.min.x + 100.0, "the badge is at the right, the code at the left: {badge:?} {code:?}");
    assert!(badge.max.y <= code.min.y + 1.0, "above the first line of code: {badge:?} {code:?}");
    assert!(texts(&painted).contains(&"code"), "a block without a language says code: {:?}", texts(&painted));
}

// spec: EDIT-189
#[test]
fn edit_189_the_reading_view_draws_a_long_fence_with_the_short_one_inside_as_one_box() {
    let (v, _d) = vault("longfence");
    let (painted, _) = run(&v, "````md\n```rust\nlet a = 1;\n```\n````\n\nafter text\n", PropertiesView::Raw, &[]);
    let t = texts(&painted);
    assert!(t.contains(&"md") && t.contains(&"```rust\nlet a = 1;\n```"), "the inner fence lines are code lines: {t:?}");
    assert_eq!(t.iter().filter(|s| **s == "md" || **s == "code").count(), 1, "one box: {t:?}");
    assert!(t.contains(&"after text"), "the text after the long fence is text: {t:?}");
}

// spec: EDIT-093
#[test]
fn the_reading_view_has_a_copy_button_left_of_the_badge_that_copies_the_code() {
    let (v, _d) = vault("copy");
    let text = "```rust\nlet a = 1;\nlet b = 2;\n```\n";
    let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut frame = |events: Vec<Event>| {
        time += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 500.0))), time: Some(time), events, ..Default::default() };
        let mut painted: Vec<(String, Rect)> = vec![];
        let mut out = ctx.run_ui(raw, |ui| {
            reader::show(ui, text, &v, Path::new("Start here.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras::default());
        });
        out.textures_delta.clear();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut painted));
        let copied: Vec<String> = out.platform_output.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(s) = c { Some(s.clone()) } else { None }).collect();
        (painted, copied)
    };
    frame(vec![]);
    let (painted, _) = frame(vec![]);
    let badge = painted.iter().find(|(t, _)| t == "rust").unwrap().1;
    let at = Pos2::new(badge.min.x - 6.0 - 8.0, badge.center().y);
    frame(vec![Event::PointerMoved(at)]);
    frame(vec![Event::PointerMoved(at)]);
    let click = |pressed| vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
    let mut copied = frame(click(true)).1;
    copied.extend(frame(click(false)).1);
    assert_eq!(copied, vec!["let a = 1;\nlet b = 2;".to_string()]);
    let (painted, _) = frame(vec![]);
    assert!(texts(&painted).contains(&"Copied"), "{:?}", texts(&painted));
}

// spec: CFG-052
#[test]
fn the_folded_view_has_the_toggle_for_the_raw_lines_and_the_raw_view_has_none() {
    let (v, _d) = vault("modes-toggle");
    let (folded, _) = run(&v, MAIL, PropertiesView::Folded, &[]);
    assert!(texts(&folded).contains(&"▸"), "{:?}", texts(&folded));
    let (open, _) = run(&v, MAIL, PropertiesView::Folded, &["▸"]);
    assert!(texts(&open).iter().any(|x| x.contains("message-id")), "{:?}", texts(&open));
    assert!(texts(&open).contains(&"▾"));
    let (raw, _) = run(&v, MAIL, PropertiesView::Raw, &[]);
    assert!(!texts(&raw).contains(&"▸") && !texts(&raw).contains(&"▾"), "{:?}", texts(&raw));
}

/// A note with many generic rows, the last one a long list.
fn tall_note() -> String {
    let rows: String = (1..=20).map(|i| format!("key{i}: value {i}\n")).collect();
    let list: Vec<String> = (1..=60).map(|i| format!("item{i}")).collect();
    format!("---\n{rows}list: [{}]\n---\nAfter\n", list.join(", "))
}

// spec: CFG-088
#[test]
fn cfg_088_the_card_of_the_reading_view_is_as_high_as_the_setting_and_scrolls_beyond() {
    let (v, _d) = vault("card-lines");
    let note = tall_note();
    let after = |lines: usize| {
        let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
        let ctx = egui::Context::default();
        let mut found = None;
        for t in 0..3 {
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 900.0))), time: Some(f64::from(t) * 0.05), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                reader::show(ui, &note, &v, Path::new("Start here.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras { properties: PropertiesView::Card, card_lines: lines, ..Default::default() });
            });
            out.textures_delta.clear();
            let mut painted = vec![];
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut painted));
            found = painted.iter().find(|(t, _)| t == "After").map(|(_, r)| r.min.y);
        }
        found.expect("the body is painted")
    };
    let (short, long) = (after(3), after(12));
    assert!(short < long - 60.0, "the body starts higher under a shorter card: {short} {long}");
    // 0 is the default; a card never takes the whole note
    assert!(after(0) < after(40), "{} {}", after(0), after(40));
}

// spec: EDIT-178, EDIT-183
#[test]
fn edit_178_a_checkbox_is_a_box_in_the_card_by_its_value_or_by_what_the_vault_declares() {
    let d = test_dir::TestDir::new("props-types");
    std::fs::create_dir_all(d.join(".obsidian")).unwrap();
    std::fs::write(d.join(".obsidian/types.json"), r#"{"types": {"flag": "checkbox", "label": "text"}}"#).unwrap();
    let v = Vault::open(&d).unwrap();
    assert_eq!(v.prop_types.get("flag"), Some(crate::properties::PropType::Checkbox));
    let note = "---\ndone: true\nopen: false\nflag: false\nlabel: true\nn: 5\nname: true story\n---\n";
    let (painted, _) = run(&v, note, PropertiesView::Card, &[]);
    let t = texts(&painted);
    let row = |key: &str| painted.iter().position(|(s, _)| s == &format!("{key}:")).and_then(|i| painted.get(i + 1)).map(|(s, _)| s.as_str());
    assert_eq!((row("done"), row("open"), row("flag")), (Some("☑"), Some("☐"), Some("☐")), "{t:?}");
    assert_eq!((row("label"), row("n"), row("name")), (Some("true"), Some("5"), Some("true story")), "declared text, a number and a text stay as written: {t:?}");
}

// spec: EDIT-180
#[test]
fn edit_180_the_edit_button_turns_the_rows_into_widgets_and_done_back() {
    let (v, _d) = vault("edit");
    let note = "---\ndone: true\nn: 5\ntitle: Plan\ntags: [a, b]\nd: |\n  block\n---\n";
    let (painted, _) = run(&v, note, PropertiesView::Card, &[]);
    let t = texts(&painted);
    assert!(t.contains(&"Edit") && t.contains(&"☑") && !t.contains(&"Done"), "{t:?}");
    let (painted, action) = run(&v, note, PropertiesView::Card, &["Edit"]);
    let t = texts(&painted);
    assert!(action.is_none(), "the toggle writes nothing");
    assert!(t.contains(&"Done") && !t.contains(&"Edit") && !t.contains(&"☑"), "a checkbox is a widget now, not a box glyph: {t:?}");
    for want in ["done:", "n:", "5", "title:", "Plan", "tags:", "a", "b", "d:"] {
        assert!(t.contains(&want), "{want:?} in {t:?}");
    }
    assert_eq!(t.iter().filter(|s| **s == "✕").count(), 2, "a cross on each chip of the list: {t:?}");
    // Done: back to the card
    let (painted, _) = run(&v, note, PropertiesView::Card, &["Edit", "Done"]);
    assert!(texts(&painted).contains(&"☑"), "{:?}", texts(&painted));
    // the folded view has the button too
    let (painted, _) = run(&v, note, PropertiesView::Folded, &["Edit"]);
    assert!(texts(&painted).contains(&"Done") && texts(&painted).contains(&"title:"), "{:?}", texts(&painted));
    // the raw view has none
    let (painted, _) = run(&v, note, PropertiesView::Raw, &[]);
    assert!(!texts(&painted).contains(&"Edit"));
}

fn vault_with(tag: &str, notes: &[&str]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("props-{tag}"));
    for n in notes {
        let path = d.join(n);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "Note\n").unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

const TICKET: &str = "---\ntype: zammad-ticket\nzammad-url: http://zammad.test/#ticket/zoom/2\ntitle: Ticket 2 about printers\nstate: closed\nowner: \"[[Contacts/Zammad/Julia Agent|Julia Agent]]\"\ncustomer: \"[[Contacts/Zammad/Max Mustermann|Max Mustermann]]\"\npeople: [\"[[Contacts/Zammad/Max Mustermann|Max Mustermann]]\", \"[[Contacts/Zammad/Julia Agent|Julia Agent]]\", Robot]\n---\n\nBody\n";

fn open_link(a: Option<ReaderAction>) -> (String, Option<String>, bool) {
    match a {
        Some(ReaderAction::OpenLink { target, heading, new_tab, .. }) => (target, heading, new_tab),
        other => panic!("a note link was clicked: {:?}", other.map(|_| "another action")),
    }
}

// spec: EDIT-218
#[test]
fn edit_218_a_ticket_card_draws_its_people_as_links_and_a_click_opens_the_note() {
    let (v, _d) = vault_with("ticket", &["Contacts/Zammad/Julia Agent.md", "Contacts/Zammad/Max Mustermann.md"]);
    let (painted, _) = run(&v, TICKET, PropertiesView::Card, &[]);
    let t = texts(&painted);
    for want in ["owner:", "customer:", "people:", "Julia Agent", "Max Mustermann", ", Robot", "state:", "closed", "http://zammad.test/#ticket/zoom/2"] {
        assert!(t.contains(&want), "{want:?} in {t:?}");
    }
    assert!(!t.iter().any(|x| x.contains("[[")), "no link syntax is drawn: {t:?}");
    let (_, action) = run(&v, TICKET, PropertiesView::Card, &["Julia Agent"]);
    assert_eq!(open_link(action), ("Contacts/Zammad/Julia Agent".into(), None, false));
    let (_, action) = run(&v, TICKET, PropertiesView::Card, &[", Robot"]);
    assert!(action.is_none(), "text is no link");
}

// spec: EDIT-218
#[test]
fn edit_218_ctrl_and_middle_click_open_a_new_tab_and_a_heading_goes_with_the_click() {
    let (v, _d) = vault_with("newtab", &["Plan.md"]);
    let note = "---\nrelated: \"[[Plan#Goals|the goals]]\"\n---\n";
    let (_, action) = run_as(&v, note, PropertiesView::Card, &["the goals"], PointerButton::Primary, Modifiers::COMMAND);
    assert_eq!(open_link(action), ("Plan".into(), Some("Goals".into()), true), "Ctrl+click");
    let (_, action) = run_as(&v, note, PropertiesView::Card, &["the goals"], PointerButton::Middle, Modifiers::NONE);
    assert_eq!(open_link(action), ("Plan".into(), Some("Goals".into()), true), "middle click");
    let (_, action) = run(&v, note, PropertiesView::Card, &["the goals"]);
    assert_eq!(open_link(action), ("Plan".into(), Some("Goals".into()), false), "a plain click");
}

// spec: EDIT-218
#[test]
fn edit_218_a_link_to_a_missing_note_is_drawn_and_acts_as_a_broken_link_of_the_body() {
    let (v, _d) = vault_with("broken", &["Plan.md"]);
    let note = "---\nowner: \"[[Nobody Here]]\"\nplan: \"[[Plan]]\"\n---\n\nSee [[Nobody Here]] and [[Plan]]\n";
    let (painted, action) = run(&v, note, PropertiesView::Card, &["Nobody Here"]);
    // the first "Nobody Here" is the card's: same click as the body's link makes
    assert_eq!(open_link(action), ("Nobody Here".into(), None, false));
    let colour = |lo: bool| {
        let ctx = egui::Context::default();
        let mut found = vec![];
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 500.0))), ..Default::default() };
        let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
        for _ in 0..2 {
            let mut out = ctx.run_ui(raw.clone(), |ui| {
                reader::show(ui, note, &v, Path::new("Start here.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras { properties: PropertiesView::Card, ..Default::default() });
            });
            out.textures_delta.clear();
            found.clear();
            for c in &out.shapes {
                collect_colours(&c.shape, &mut found);
            }
        }
        let want = if lo { "Nobody Here" } else { "Plan" };
        found.iter().find(|(t, _)| t == want).map(|(_, c)| *c).unwrap()
    };
    assert_eq!(colour(true), crate::theme::palette().link_missing, "a missing note");
    assert_eq!(colour(false), crate::theme::palette().link, "a note that is there");
    assert!(painted.iter().any(|(t, _)| t == "Nobody Here"));
}

fn collect_colours(s: &egui::Shape, out: &mut Vec<(String, egui::Color32)>) {
    match s {
        egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.galley.job.sections.first().map_or(t.fallback_color, |s| s.format.color))),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect_colours(s, out)),
        _ => {}
    }
}

// spec: EDIT-218
#[test]
fn edit_218_a_web_address_is_a_link_that_opens_in_the_browser_and_other_schemes_are_text() {
    let (v, _d) = vault_with("url", &[]);
    let note = "---\nurl: https://example.org/page?a=1\nsite: \"[Example](https://example.org/x)\"\nbad: javascript:alert(1)\nmail: mailto:a@x.org\n---\n";
    let (_, action) = run(&v, note, PropertiesView::Card, &["https://example.org/page?a=1"]);
    assert!(matches!(action, Some(ReaderAction::OpenUrl(u)) if u == "https://example.org/page?a=1"));
    let (_, action) = run(&v, note, PropertiesView::Card, &["Example"]);
    assert!(matches!(action, Some(ReaderAction::OpenUrl(u)) if u == "https://example.org/x"));
    for text in ["javascript:alert(1)", "mailto:a@x.org"] {
        let (_, action) = run(&v, note, PropertiesView::Card, &[text]);
        assert!(action.is_none(), "{text} is text");
    }
}

// spec: EDIT-218
#[test]
fn edit_218_a_markdown_link_in_a_value_and_a_link_inside_other_text_are_links() {
    let (v, _d) = vault_with("mixed", &["Mail/Mail #12.md", "Anna.md"]);
    let note = "---\nblocked-by: \"[Mail #12](<Mail/Mail%2312.md>)\"\nnote: with [[Anna]] and more\n---\n";
    let (painted, action) = run(&v, note, PropertiesView::Card, &["Mail #12"]);
    assert_eq!(open_link(action), ("Mail/Mail#12".into(), None, false));
    let t = texts(&painted);
    assert!(t.contains(&"with ") && t.contains(&"Anna") && t.contains(&" and more"), "{t:?}");
    let (_, action) = run(&v, note, PropertiesView::Card, &["Anna"]);
    assert_eq!(open_link(action).0, "Anna");
}

// spec: EDIT-218
#[test]
fn edit_218_the_folded_line_draws_a_link_of_the_title_as_a_link() {
    let (v, _d) = vault_with("folded", &["Anna.md"]);
    let note = "---\ntitle: Call [[Anna]] today\n---\n";
    let (painted, _) = run(&v, note, PropertiesView::Folded, &[]);
    let t = texts(&painted);
    assert!(t.contains(&"Anna") && t.contains(&"Call ") && t.contains(&" today"), "{t:?}");
    let (_, action) = run(&v, note, PropertiesView::Folded, &["Anna"]);
    assert_eq!(open_link(action).0, "Anna");
}

// spec: EDIT-218
#[test]
fn edit_218_a_link_in_the_subject_and_the_place_is_a_link_in_a_mail_and_an_event_card() {
    let (v, _d) = vault_with("kinds", &["Anna.md", "Room 4.md"]);
    let mail = "---\ntype: email\nsubject: \"Re: [[Anna]]\"\nfrom: \"Bob <b@x.de>\"\n---\n";
    let (_, action) = run(&v, mail, PropertiesView::Card, &["Anna"]);
    assert_eq!(open_link(action).0, "Anna");
    let event = "---\ntype: event\ntitle: Standup\nstart: 2026-11-12 14:30\nlocation: \"[[Room 4]]\"\n---\n";
    let (_, action) = run(&v, event, PropertiesView::Card, &["Room 4"]);
    assert_eq!(open_link(action).0, "Room 4");
}

// spec: EDIT-218
#[test]
fn edit_218_the_pieces_of_a_value_join_without_the_gap_between_widgets_but_the_key_keeps_its_own() {
    let (v, _d) = vault_with("gaps", &["Anna.md"]);
    let note = "---\nnote: see [[Anna]].\n---\n";
    let (painted, _) = run(&v, note, PropertiesView::Card, &[]);
    let at = |t: &str| painted.iter().find(|(p, _)| p == t).unwrap_or_else(|| panic!("{t:?} in {:?}", texts(&painted))).1;
    let (key, link, dot) = (at("note:"), at("Anna"), at("."));
    assert!(dot.min.x - link.max.x < 2.0, "no gap between the link and the full stop: {link:?} {dot:?}");
    assert!(at("see ").min.x - key.max.x > 2.0, "the key keeps its gap: {key:?}");
}

/// A context whose card has the lists of completions of the vault `v`.
fn with_offers(v: &Vault) -> egui::Context {
    let hub = crate::front_assist::Hub::new(crate::app::property_table::ALL);
    hub.offer(crate::search_form::vocab::Vocab::of(&v.search_snapshot(), &std::sync::atomic::AtomicBool::new(false)).map(std::sync::Arc::new));
    let ctx = egui::Context::default();
    crate::properties_ui::offers::install(&ctx, hub.offers());
    ctx
}

fn click_in(v: &Vault, text: &str, clicks: &[&str]) -> Option<ReaderAction> {
    run_in(with_offers(v), v, text, PropertiesView::Card, clicks, PointerButton::Primary, Modifiers::NONE).1
}

fn written(a: Option<ReaderAction>) -> Option<(String, crate::properties::Value)> {
    match a {
        Some(ReaderAction::SetProperty { key, value }) => Some((key, value)),
        _ => None,
    }
}

// spec: EDIT-491
#[test]
fn edit_491_the_card_offers_the_values_and_a_click_writes_the_chosen_one() {
    let d = test_dir::TestDir::new("props-offers");
    std::fs::write(d.join("a.md"), "---\nmood: finally\nflavour: [sweet]\n---\n").unwrap();
    let v = Vault::open(&d).unwrap();
    let note = "---\nmood: x\nflavour: [sour]\n---\n";
    let list = written(click_in(&v, note, &["Edit", "add", "sweet"]));
    assert_eq!(list, Some(("flavour".to_string(), crate::properties::Value::List(vec!["sour".to_string(), "sweet".to_string()]))));
    let text = written(click_in(&v, note, &["Edit", "x", "finally"]));
    assert_eq!(text, Some(("mood".to_string(), crate::properties::Value::Text("finally".to_string()))));
}

// spec: EDIT-491
#[test]
fn edit_491_the_card_offers_the_names_for_a_new_property() {
    let d = test_dir::TestDir::new("props-offer-names");
    std::fs::write(d.join("a.md"), "---\nmood: fine\n---\n").unwrap();
    let v = Vault::open(&d).unwrap();
    let (painted, action) = run_in(with_offers(&v), &v, "---\ntype: group\n---\n", PropertiesView::Card, &["Edit", "Add property", "members"], PointerButton::Primary, Modifiers::NONE);
    assert!(action.is_none(), "a name alone writes nothing");
    assert!(texts(&painted).contains(&"members"), "it is in the field: {:?}", texts(&painted));
}

// spec: EDIT-491, EDIT-488
#[test]
fn edit_491_a_person_picked_for_members_is_added_to_a_list_also_when_the_note_holds_none_or_one() {
    let d = test_dir::TestDir::new("props-offer-members");
    std::fs::write(d.join("Ben.md"), "---\ntype: person\n---\n").unwrap();
    let v = Vault::open(&d).unwrap();
    let list = |a: &[&str]| Some(("members".to_string(), crate::properties::Value::List(a.iter().map(|x| x.to_string()).collect())));
    assert_eq!(written(click_in(&v, "---\ntype: group\nmembers:\n---\n", &["Edit", "add", "Ben"])), list(&["[[Ben]]"]));
    assert_eq!(written(click_in(&v, "---\ntype: group\nmembers: \"[[Anna]]\"\n---\n", &["Edit", "add", "Ben"])), list(&["[[Anna]]", "[[Ben]]"]));
}
