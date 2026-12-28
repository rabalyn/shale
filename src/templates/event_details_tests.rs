//! The lines of `{{event:details}}` and their update (TPL-108 to TPL-110).

use super::*;
use crate::templates::event::{self, EventValues};

fn full() -> EventValues {
    EventValues {
        key: "u@x".into(),
        location: "Room 4".into(),
        organizer: "[[Ada]]".into(),
        calendar: "Work".into(),
        more: More {
            when: "Sat, 26 Dec 2026 · 16:00 – 17:00".into(),
            zone: "Pacific/Auckland: 04:00 – 05:00".into(),
            address: "shale://event/u%40x".into(),
            join: "https://zoom.us/j/1".into(),
            organizer_name: "Ada".into(),
            repeats: "weekly".into(),
            status: "tentative".into(),
            categories: vec!["a".into(), "b".into()],
            links: vec!["https://example.com/x".into()],
            attachments: vec!["<https://example.com/a.pdf>".into(), "plan.pdf".into()],
        },
        ..Default::default()
    }
}

fn text(ev: &EventValues) -> Vec<String> {
    lines(ev).into_iter().map(|l| l.1).collect()
}

// spec: TPL-108
#[test]
fn tpl_108_each_thing_of_the_event_has_its_line_in_order() {
    assert_eq!(
        text(&full()),
        [
            "**When:** [Sat, 26 Dec 2026 · 16:00 – 17:00](shale://event/u%40x) (Pacific/Auckland: 04:00 – 05:00)",
            "**Join:** <https://zoom.us/j/1>",
            "**Location:** Room 4",
            "**Organizer:** [[Ada]]",
            "**Calendar:** Work",
            "**Repeats:** weekly",
            "**Status:** tentative",
            "**Categories:** a, b",
            "**Links:** <https://example.com/x>",
            "**Attachments:** <https://example.com/a.pdf>, plan.pdf",
        ]
    );
}

// spec: TPL-108
#[test]
fn tpl_108_what_the_event_does_not_have_has_no_line() {
    assert!(lines(&EventValues::default()).is_empty());
    let mut ev = full();
    ev.location = ev.more.join.clone();
    ev.more.status = "confirmed".into();
    let out = text(&ev);
    assert!(!out.iter().any(|l| l.starts_with("**Location:**") || l.starts_with("**Status:**")), "{out:?}");
}

// spec: TPL-109
#[test]
fn tpl_109_a_crafted_event_writes_one_inert_line_for_each_thing() {
    let crafted = "x\n# h\n[[w]] {{date}} <b>";
    let mut ev = full();
    ev.location = crafted.into();
    ev.calendar = crafted.into();
    ev.organizer = "x".into();
    ev.more.organizer_name = crafted.into();
    for line in text(&ev) {
        assert!(!line.contains('\n') && !line.contains(" [[w") && !line.contains(" {{") && !line.contains(" <b>"), "{line}");
    }
}

fn note(ev: &EventValues, prefix: &str) -> (String, Vec<(Kind, String)>) {
    let old = lines(ev);
    let body: String = old.iter().map(|(_, l)| format!("{prefix}{l}\n")).collect();
    (event::with_keys(&format!("{body}mine\n"), ev, &[], &old), old)
}

// spec: TPL-110
#[test]
fn tpl_110_a_changed_line_is_replaced_only_while_it_reads_as_written() {
    let ev = full();
    let (note, old) = note(&ev, "> ");
    let mut now = ev.clone();
    now.location = "Room 9".into();
    now.more.repeats = "daily".into();
    let note = note.replace("> **Repeats:** weekly", "> **Repeats:** weekly, says me");
    let found = changes(&note, &old, &lines(&now));
    assert_eq!(found.iter().map(|c| c.kind).collect::<Vec<_>>(), [Kind::Location], "the line the person changed is not asked about");
    let out = apply(&note, &found, &[true], &old);
    assert!(out.contains("> **Location:** Room 9\n") && out.contains("weekly, says me") && out.contains("mine"), "{out}");
    assert_eq!(apply(&note, &found, &[false], &old), note);
}

// spec: TPL-110
#[test]
fn tpl_110_a_new_thing_goes_below_the_last_line_and_a_gone_one_can_go() {
    let mut ev = full();
    ev.more.join.clear();
    ev.more.attachments.clear();
    let (note, old) = note(&ev, "- ");
    let mut now = ev.clone();
    now.more.join = "https://zoom.us/j/2".into();
    now.location.clear();
    let found = changes(&note, &old, &lines(&now));
    assert_eq!(found.iter().map(|c| (c.kind, c.old.is_empty(), c.new.is_empty())).collect::<Vec<_>>(), [(Kind::Location, false, true), (Kind::Join, true, false)]);
    let out = apply(&note, &found, &[true, true], &old);
    assert!(!out.contains("- **Location:**"), "{out}");
    assert!(out.contains("- **Links:** <https://example.com/x>\n- **Join:** <https://zoom.us/j/2>\nmine"), "{out}");
}

// spec: TPL-110
#[test]
fn tpl_110_the_other_language_is_the_same_line_and_an_old_note_is_left_alone() {
    let ev = full();
    let old = vec![(Kind::Location, "**Ort:** Room 4".to_string()), (Kind::Status, "**Status:** vorläufig".to_string())];
    let note = "> **Ort:** Room 4\n> **Status:** vorläufig\n";
    let now: Vec<(Kind, String)> = lines(&ev).into_iter().filter(|(k, _)| matches!(k, Kind::Location | Kind::Status)).collect();
    assert!(changes(note, &old, &now).is_empty());
    assert_eq!(carried(&old, now), old);
    let before = event::with_keys("**Location:** Room 4\n", &ev, &[], &[]);
    let mut moved = ev;
    moved.location = "Room 9".into();
    assert!(event::detail_changes(&before, &moved).is_empty());
    assert!(!event::refreshed(&before, &moved).contains("details"));
}

// spec: TPL-110
#[test]
fn tpl_110_the_snapshot_keeps_the_lines_and_the_update_refreshes_them() {
    let ev = full();
    let (note, old) = note(&ev, "");
    assert_eq!(event::read_snapshot(&note).details, old);
    let mut now = ev;
    now.location = "Room 9".into();
    let after = event::refreshed(&note, &now);
    assert_eq!(event::read_snapshot(&after).details, lines(&now));
}
