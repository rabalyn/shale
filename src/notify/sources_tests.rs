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
