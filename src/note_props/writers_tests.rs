//! The day of the notes the importers and the chat archive write (LINK-031): each one is made by its real writer, not by hand.

use super::*;
use crate::time::days_from_civil;

fn day(y: i32, m: u32, d: u32) -> Option<i64> {
    Some(days_from_civil(y, m, d))
}

/// The UTC second of local noon on a day, so that the local day of the writers is that day in every time zone.
fn noon(y: i32, m: u32, d: u32) -> i64 {
    crate::time::local_to_utc(days_from_civil(y, m, d), 12 * 3600)
}

// spec: LINK-031
#[test]
fn link_031_a_mail_an_event_a_clip_and_a_chat_note_are_on_the_day_their_own_writer_wrote() {
    let mail = crate::mail::Mail { subject: "Printer".into(), from: "ada@example.org".into(), date: Some(noon(2019, 3, 8)), date_raw: "Fri, 08 Mar 2019 12:00:00 +0000".into(), text: "Hello".into(), ..Default::default() };
    let note = crate::import::email_note(&mail, &[], &[], None, &[], &crate::import::EmailExtras::default());
    assert_eq!(created_day(Path::new("Printer.md"), &note), day(2019, 3, 8), "the day the mail was sent:\n{note}");

    // a mail whose date could not be read keeps the raw text in `date:`, which is no date
    let raw = crate::mail::Mail { subject: "Odd".into(), date_raw: "sometime last week".into(), text: "x".into(), ..Default::default() };
    let note = crate::import::email_note(&raw, &[], &[], None, &[], &crate::import::EmailExtras::default());
    assert_eq!(created_day(Path::new("Odd.md"), &note), None, "{note}");
    assert_eq!(created_day(Path::new("240115_Odd.md"), &note), day(2024, 1, 15), "the name prefix is the next one");

    let timed = crate::calendar::ics::Event { summary: "Meeting".into(), start: noon(2021, 6, 2), end: noon(2021, 6, 2) + 3600, ..Default::default() };
    let note = crate::import::event_note(&timed, "Work", &[], None, &[], false);
    assert_eq!(created_day(Path::new("Meeting.md"), &note), day(2021, 6, 2), "an event is on the day it starts:\n{note}");
    let all_day = crate::calendar::ics::Event { summary: "Holiday".into(), start: days_from_civil(2022, 8, 15) * 86_400, end: (days_from_civil(2022, 8, 15) + 1) * 86_400, all_day: true, ..Default::default() };
    let note = crate::import::event_note(&all_day, "Work", &[], None, &[], false);
    assert_eq!(created_day(Path::new("Holiday.md"), &note), day(2022, 8, 15), "{note}");

    let clip: crate::clip::Clip = serde_json::from_str(r#"{"version":1,"scope":"page","url":"https://example.org/a","title":"A page","html":"<p>x</p>"}"#).unwrap();
    let dir = test_dir::TestDir::new("clip-day");
    let now = noon(2023, 9, 20);
    let (note, _) = crate::clip::import::prepare(crate::git::TreeGuard::shared_test(), &dir, &clip, now, &[], Path::new("A page files"), &crate::media::dedup::Reuse::Never).unwrap();
    assert_eq!(created_day(Path::new("A page.md"), &note), day(2023, 9, 20), "a web clip is of the day it was clipped:\n{note}");

    let head = crate::chat::archive::notes::Head { kind: crate::chat::archive::notes::Kind::Archive, user_id: "@ada:x", room_id: "!r:x", room_name: "Room", thread_root: None, day: Some((2024, 2, 29)) };
    let first = crate::chat::EventItem {
        event_id: "$e".into(),
        room_id: "!r:x".into(),
        sender: crate::chat::Sender { user_id: "@ben:x".into(), name: "Ben".into(), avatar: None },
        ts: noon(2024, 2, 29),
        own: false,
        content: crate::chat::Content::State("Ben joined".into()),
        reactions: vec![],
        in_reply_to: None,
        thread_root: None,
        thread: None,
        shield: crate::chat::Shield::Sound,
        send: None,
        change: None,
    };
    let note = crate::chat::archive::notes::front_matter(&head, &first, &["$e"]);
    assert_eq!(created_day(Path::new("2024-02-29.md"), &note), day(2024, 2, 29), "a chat archive note is of its day:\n{note}");

    // the files and text notes of the import write the day (`ymd_text`) with the same `front` helper (their writers are inside bigger functions)
    let note = crate::import::front(&[("type", "text".into()), ("date", "2025-01-31".to_string())], &[]);
    assert_eq!(created_day(Path::new("Text.md"), &note), day(2025, 1, 31), "{note}");
}

// spec: LINK-031
#[test]
fn link_031_an_imported_mail_that_is_edited_and_saved_stays_on_the_day_it_was_sent_and_a_note_without_a_type_is_of_its_created() {
    let dir = test_dir::TestDir::new("mail-edit-day");
    let mail = crate::mail::Mail { subject: "Old".into(), date: Some(noon(2019, 3, 8)), text: "Hello".into(), ..Default::default() };
    let note = crate::import::email_note(&mail, &[], &[], None, &[], &crate::import::EmailExtras::default());
    let rel = Path::new("Old.md");
    std::fs::write(dir.join("Old.md"), &note).unwrap();
    let mut vault = crate::vault::Vault::open(&dir).unwrap();
    // edited today and saved: the save stamps `created:` with today (VAULT-045)
    let edited = format!("{note}An edit.\n");
    let saved = vault.save_checked(crate::git::TreeGuard::shared_test(), rel, &edited, crate::vault::Stamp::of(&note)).unwrap();
    assert!(matches!(saved, crate::vault::Saved::Written(_)));
    let on_disk = std::fs::read_to_string(dir.join("Old.md")).unwrap();
    assert!(on_disk.contains("created:"), "the save stamped it:\n{on_disk}");
    assert_eq!(created_day(rel, &on_disk), day(2019, 3, 8), "it stays on the ring of the day it was sent");
    // a note of the person's own has no `type:`: its `created:` is its day
    assert_eq!(created_day(Path::new("Mine.md"), "---\ncreated: 2024-05-06\ndate: 2020-01-01\n---\n"), day(2024, 5, 6));
    assert_eq!(created_day(Path::new("Mine.md"), "---\ntype: email\ncreated: 2024-05-06\ndate: 2020-01-01\n---\n"), day(2020, 1, 1), "an import: its date first");
    assert_eq!(created_day(Path::new("Mine.md"), "---\ntype: event\ncreated: 2024-05-06\n---\n"), day(2024, 5, 6), "no date: created");
}
