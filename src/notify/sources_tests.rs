//! The registry of notification sources (EXT-044): the built-in six under `shale/` keys, the
//! refusals of a registration, and the stored forms that must keep loading.

use super::sources::{builtin, register, sources, NotifySource};
use super::*;
use crate::registry::{Error, Key};

fn extra(addon: &str, name: &str, label: &'static str) -> NotifySource {
    NotifySource { key: Key::new(addon, name).unwrap(), label, plural: "things", policy: |c| c.tasks, sound: None, bundle_target: |_, _| Target::Tasks }
}

// spec: EXT-044
#[test]
fn ext_044_the_six_sources_are_registered_from_inside_the_binary_in_the_order_of_the_settings_tab() {
    let keys: Vec<String> = sources().iter().map(|(k, _)| k.to_string()).collect();
    assert_eq!(keys, ["shale/tasks", "shale/calendar", "shale/feeds", "shale/mail", "shale/chat", "shale/timer"]);
    let consts = [Source::TASKS, Source::CALENDAR, Source::FEEDS, Source::MAIL, Source::CHAT, Source::TIMER];
    assert_eq!(Source::all().collect::<Vec<_>>(), consts);
    assert_eq!(consts.map(|s| s.key().name()), ["tasks", "calendar", "feeds", "mail", "chat", "timer"]);
    assert_eq!(Source::of_key(&Key::core("mail").unwrap()), Some(Source::MAIL));
    assert_eq!(Source::of_key(&Key::new("other", "mail").unwrap()), None);
    assert_eq!(format!("{:?}", Source::TIMER), "Source(shale/timer)");
    assert_eq!((Source::TASKS.label(), Source::MAIL.plural()), ("Tasks due", "new mails"));
    let cfg = NotifyConfig::default();
    assert_eq!((Source::FEEDS.policy(&cfg), Source::CHAT.policy(&cfg)), (SourcePolicy::on(60), SourcePolicy::on(5)));
    assert!(Source::TIMER.sound(&cfg.sounds).is_none() && Source::CALENDAR.sound(&cfg.sounds).is_some());
}

// spec: EXT-044
#[test]
fn ext_044_a_notification_source_registers_without_a_core_enum_and_a_taken_key_or_label_is_refused() {
    let mut reg = builtin();
    assert_eq!(register(&mut reg, extra("zammad", "tickets", "Tickets")), Ok(()));
    assert_eq!(reg.len(), 7);
    assert_eq!(reg.iter().last().map(|(k, _)| k.to_string()), Some("zammad/tickets".to_string()));
    assert_eq!(register(&mut reg, extra("zammad", "tickets", "Other")), Err(Error::Duplicate(Key::new("zammad", "tickets").unwrap())));
    let label = register(&mut reg, extra("zammad", "more", "Tickets")).unwrap_err().to_string();
    assert!(label.contains("zammad/more") && label.contains("zammad/tickets"), "{label}");
    assert!(register(&mut reg, extra("zammad", "empty", "")).is_err());
    assert_eq!(reg.len(), 7, "nothing refused was added");
}

// spec: EXT-044, NOTIF-021
#[test]
fn ext_044_a_source_is_stored_as_its_bare_name_and_both_forms_are_read() {
    assert_eq!(serde_json::to_string(&Source::TASKS).unwrap(), "\"tasks\"", "the form of the list file before the registry");
    for (text, source) in [("\"tasks\"", Source::TASKS), ("\"timer\"", Source::TIMER), ("\"shale/chat\"", Source::CHAT)] {
        assert_eq!(serde_json::from_str::<Source>(text).unwrap(), source, "{text}");
    }
    for bad in ["\"nope\"", "\"other/mail\"", "\"Tasks\"", "\"shale/\"", "3"] {
        assert!(serde_json::from_str::<Source>(bad).is_err(), "{bad}");
    }
    let err = serde_json::from_str::<Source>("\"nope\"").unwrap_err().to_string();
    assert!(err.contains("unknown notification source `nope`"), "{err}");
}

// spec: EXT-044, NOTIF-061, NOTIF-062
#[test]
fn ext_044_the_settings_file_of_before_the_registry_still_loads_and_keeps_its_policies() {
    let text = "[notifications.tasks]\nenabled = false\n[notifications.mail]\nmin_minutes = 30\n[notifications.chat]\nenabled = false\nmin_minutes = 2\n[notifications.timer]\nmin_minutes = 7\n";
    let (c, _) = crate::config::Config::parse_text(text).unwrap();
    let n = &c.notifications;
    assert_eq!(Source::TASKS.policy(n), SourcePolicy { enabled: false, min_minutes: 0 });
    assert_eq!(Source::MAIL.policy(n), SourcePolicy { enabled: true, min_minutes: 30 });
    assert_eq!(Source::CHAT.policy(n), SourcePolicy { enabled: false, min_minutes: 2 });
    assert_eq!(Source::TIMER.policy(n).min_minutes, 7);
    assert_eq!(Source::FEEDS.policy(n), SourcePolicy::on(60), "a missing table takes its default");
    let written = c.file_text();
    for table in ["[notifications.tasks]", "[notifications.mail]", "[notifications.chat]", "[notifications.timer]"] {
        assert!(written.contains(table), "{table} in {written}");
    }
    let (again, _) = crate::config::Config::parse_text(&written).unwrap();
    assert_eq!(again.notifications, c.notifications, "written and read again");
}

const NOW: i64 = 1_800_000_000;

fn kept_entry(id: u64, time: i64) -> serde_json::Value {
    serde_json::json!({
        "id": id, "source": "mail-extra/inbox", "place": {"account": null, "name": "Inbox"}, "who": null, "title": "A mail",
        "count": 1, "target": {"kind": "extension", "source": "mail-extra/inbox", "data": {"uid": 7, "nested": [1, 2]}},
        "time": time, "read": false
    })
}

// spec: EXT-050
#[test]
fn ext_050_an_entry_of_a_source_that_is_not_installed_is_kept_and_written_back_unchanged() {
    let dir = test_dir::TestDir::new("notify-kept");
    let file = dir.join("shale").join("notifications.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let known = serde_json::json!({
        "id": 1, "source": "tasks", "place": {"account": null, "name": "Plan"}, "who": null, "title": "Known",
        "count": 1, "target": {"kind": "tasks"}, "time": NOW - 20, "read": true
    });
    let junk = serde_json::json!({"hello": [1, 2, 3], "time": NOW - 5});
    let before = serde_json::json!({"version": 1, "next_id": 5, "entries": [known, kept_entry(2, NOW - 10), junk], "seen": {"k": NOW - 1}});
    crate::fsutil::write_atomic(&file, serde_json::to_string(&before).unwrap().as_bytes()).unwrap();

    let (mut n, problem) = Notifier::new_silent(Some(file.clone()));
    n.set_clock(|| NOW);
    assert_eq!(problem, None, "an entry of an extension that is not installed does not fail the file");
    assert!(n.writable, "and the file is not locked");
    assert_eq!((n.entries().count(), n.recent.kept_len()), (1, 2), "the known entry is listed, the two others are kept");
    assert_eq!(n.entries().next().map(|e| e.source), Some(Source::TASKS));

    // a new notification is written next to them; the kept entries come back as they were
    n.post(Incoming { source: Source::CALENDAR, place: Place { account: None, name: "Work".into() }, who: None, title: Some("Meeting".into()), count: 1, target: Target::Calendar, keys: Vec::new() }, false);
    n.tick();
    let after: serde_json::Value = serde_json::from_slice(&crate::fsutil::read(&file).unwrap()).unwrap();
    let entries = after["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 4);
    assert!(entries.contains(&kept_entry(2, NOW - 10)) && entries.contains(&before["entries"][2]), "{entries:?}");
    assert_eq!(after["seen"], before["seen"]);
    assert_eq!(after["next_id"], 6);

    // read again: still two kept, and they age out like the others
    let (again, problem) = Notifier::new_silent(Some(file));
    assert_eq!((problem, again.entries().count(), again.recent.kept_len()), (None, 2, 2));
    let mut recent = again.recent.clone();
    recent.prune(NOW + KEEP_SECS - 7);
    assert_eq!(recent.kept_len(), 1, "the older entry is past its 30 days, the junk one is not yet");
    recent.prune(NOW + KEEP_SECS + 100);
    assert_eq!(recent.kept_len(), 0);
}

// spec: EXT-051
#[test]
fn ext_051_the_target_of_an_extension_source_is_stored_with_its_key_and_data_and_the_built_in_targets_keep_their_names() {
    let key = Key::new("mail-extra", "inbox").unwrap();
    let target = Target::Extension { source: key.clone(), data: serde_json::json!({"uid": 7}) };
    let text = serde_json::to_string(&target).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value, serde_json::json!({"kind": "extension", "source": "mail-extra/inbox", "data": {"uid": 7}}));
    assert_eq!(serde_json::from_str::<Target>(&text).unwrap(), target);
    for (target, stored) in [(Target::Tasks, r#"{"kind":"tasks"}"#), (Target::Timer, r#"{"kind":"timer"}"#), (Target::Calendar, r#"{"kind":"calendar"}"#)] {
        assert_eq!(serde_json::to_string(&target).unwrap(), stored, "the stored name of a built-in target is as before");
    }
    let bad = serde_json::from_str::<Target>(r#"{"kind":"extension","source":"No Key","data":null}"#);
    assert!(bad.is_err(), "the key of the source is checked when it is read");
    let notification = Notification { id: 1, source: Source::TASKS, place: Place { account: None, name: "x".into() }, who: None, title: None, count: 1, target: target.clone(), time: NOW, read: false };
    let back: Notification = serde_json::from_str(&serde_json::to_string(&notification).unwrap()).unwrap();
    assert_eq!(back, notification);
}

// spec: EXT-091, EXT-050, EXT-063
#[test]
fn ext_091_a_notification_source_registers_and_unregisters_while_the_app_runs_and_what_was_stored_for_it_is_kept() {
    use super::sources::{register_live, unregister_live};
    let before: Vec<Source> = Source::all().collect();
    let key = Key::new("liveone", "items").unwrap();
    let src = register_live(extra("liveone", "items", "Live one")).unwrap();
    assert_eq!(Source::all().collect::<Vec<_>>(), [before.clone(), vec![src]].concat(), "the built-ins keep their places");
    assert_eq!((Source::of_key(&key), src.label(), src.key()), (Some(src), "Live one", &key));
    assert_eq!(register_live(extra("liveone", "items", "Again")), Err(Error::Duplicate(key.clone())));
    assert!(register_live(extra("liveother", "x", "Live one")).is_err(), "a label is another's");
    // its policy is its entry of the settings; the stored forms are its key
    let mut cfg = NotifyConfig::default();
    assert_eq!(src.policy(&cfg), SourcePolicy::default());
    cfg.extensions.insert("liveone/items".into(), serde_json::json!({"enabled": false, "min_minutes": 7}));
    assert_eq!(src.policy(&cfg), SourcePolicy { enabled: false, min_minutes: 7 });
    assert_eq!(serde_json::to_string(&src).unwrap(), "\"liveone/items\"");
    assert_eq!(serde_json::from_str::<Source>("\"liveone/items\"").unwrap(), src);

    // a notification of it is on the recent list; the add-on is switched off: the list keeps the entry
    let dir = test_dir::TestDir::new("notify-live");
    let file = dir.join("shale").join("notifications.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let (mut n, _) = Notifier::new_silent(Some(file.clone()));
    n.set_clock(|| NOW);
    let item = Incoming {
        source: src,
        place: Place { account: None, name: "Queue".into() },
        who: None,
        title: Some("Printer".into()),
        count: 1,
        target: Target::Extension { source: key.clone(), data: serde_json::json!({"item": "t1"}) },
        keys: Vec::new(),
    };
    n.post(item, false);
    n.tick();
    drop(n);
    let written: serde_json::Value = serde_json::from_slice(&crate::fsutil::read(&file).unwrap()).unwrap();
    assert_eq!(written["entries"][0]["source"], "liveone/items");
    assert!(unregister_live(&key) && !unregister_live(&key));
    assert_eq!((Source::all().collect::<Vec<_>>(), Source::of_key(&key)), (before, None));
    assert!(serde_json::from_str::<Source>("\"liveone/items\"").is_err());
    assert_eq!(src.label(), "Live one", "a handle made earlier still gives its source");
    let (mut again, problem) = Notifier::new_silent(Some(file.clone()));
    again.set_clock(|| NOW);
    assert_eq!((problem, again.entries().count(), again.recent.kept_len()), (None, 0, 1), "kept, not listed");
    again.post(Incoming { source: Source::CALENDAR, place: Place { account: None, name: "Work".into() }, who: None, title: Some("Meeting".into()), count: 1, target: Target::Calendar, keys: Vec::new() }, false);
    again.tick();
    let after: serde_json::Value = serde_json::from_slice(&crate::fsutil::read(&file).unwrap()).unwrap();
    assert!(after["entries"].as_array().unwrap().contains(&written["entries"][0]), "written back as it was: {after}");
    // switched on again: the same place
    assert_eq!(register_live(extra("liveone", "items", "Live one")), Ok(src));
    assert!(unregister_live(&key));
}

// spec: EXT-014, EXT-091
#[test]
fn ext_014_an_urgent_notification_is_not_held_for_the_quiet_time_of_its_source() {
    use super::sources::{register_live, unregister_live};
    let key = Key::new("livetwo", "items").unwrap();
    let src = register_live(extra("livetwo", "items", "Live two")).unwrap();
    let (mut n, _) = Notifier::new_silent(None);
    n.set_clock(|| NOW);
    n.policy.extensions.insert("livetwo/items".into(), serde_json::json!({"min_minutes": 60}));
    let item = |title: &str| Incoming { source: src, place: Place { account: None, name: "Queue".into() }, who: None, title: Some(title.into()), count: 1, target: Target::Tasks, keys: Vec::new() };
    n.post_with(item("first"), false, false);
    n.post_with(item("second"), false, false);
    assert_eq!(n.entries().count(), 1, "the second waits for the quiet time");
    n.post_with(item("urgent"), false, true);
    assert_eq!(n.entries().map(|e| e.title.clone().unwrap()).collect::<Vec<_>>(), ["urgent", "first"], "an urgent one does not wait (the entries are newest first, NOTIF-026)");
    n.policy.extensions.insert("livetwo/items".into(), serde_json::json!({"enabled": false}));
    n.post_with(item("off"), false, true);
    assert_eq!(n.entries().count(), 2, "the policy's switch still decides");
    assert!(unregister_live(&key));
}
