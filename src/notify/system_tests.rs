//! System notifications (NOTIF-151 to NOTIF-160, #806): the bus with a recorder in place of the
//! operating system's service, the sender thread with a fake `send`, and on Linux a real session
//! bus (`dbus-daemon`) with a fake notification service.

use super::system::{note_of, spawn_sender, Failures, Once, Send1};
use super::tests::{bus, inc, window};
use super::*;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};

type Told = Arc<Mutex<Vec<SystemNote>>>;

/// A bus that tells a list instead of the system.
fn telling() -> (Notifier, Told) {
    let (mut n, _) = bus();
    let told: Told = Arc::default();
    let t = told.clone();
    n.set_system(move |note| t.lock().unwrap().push(note));
    (n, told)
}

fn count(t: &Told) -> usize {
    t.lock().unwrap().len()
}

const WAIT: Duration = Duration::from_secs(10);

// spec: NOTIF-151, NOTIF-137, NOTIF-159
#[test]
fn notif_151_the_setting_and_the_focus_of_the_window_decide_what_reaches_the_system() {
    // off / background / always, with the window focused and not
    for (mode, focused, goes) in
        [(SystemMode::Off, false, false), (SystemMode::Off, true, false), (SystemMode::Background, false, true), (SystemMode::Background, true, false), (SystemMode::Always, false, true), (SystemMode::Always, true, true)]
    {
        let (mut n, told) = telling();
        n.policy.system = mode;
        n.window_focused = focused;
        n.post(inc("Plan", "one", "k1"), false);
        assert_eq!(count(&told), usize::from(goes), "{mode:?}, focused {focused}");
        // the banner and the list do not depend on it
        assert_eq!((n.entries().count(), n.banners.len()), (1, 1), "{mode:?}, focused {focused}");
    }
    // the default is "when in the background", and the file spells the three values
    assert_eq!(NotifyConfig::default().system, SystemMode::Background);
    for (text, mode) in [("off", SystemMode::Off), ("background", SystemMode::Background), ("always", SystemMode::Always)] {
        let (c, _) = crate::config::Config::parse_text(&format!("[notifications]\nsystem = \"{text}\"\n")).unwrap();
        assert_eq!(c.notifications.system, mode);
    }
}

// spec: NOTIF-151, NOTIF-137
#[test]
fn notif_151_do_not_disturb_holds_the_system_notification_too_and_calendar_can_break_through() {
    let (mut n, told) = telling();
    n.policy.system = SystemMode::Always;
    n.policy.dnd.manual = true;
    n.post(inc("Plan", "quiet", "q1"), false);
    assert_eq!((count(&told), n.entries().count()), (0, 1), "listed, not told");
    let mut reminder = inc("Work", "Standup", "c1");
    reminder.source = Source::CALENDAR;
    reminder.target = Target::Calendar;
    n.post(reminder.clone(), false);
    assert_eq!(count(&told), 0);
    n.policy.dnd.calendar_breaks_through = true;
    reminder.keys = vec!["c2".into()];
    n.post(reminder, false);
    assert_eq!(count(&told), 1, "a reminder that breaks through reaches the system too");
}

// spec: NOTIF-151
#[test]
fn notif_151_a_dropped_or_held_item_is_never_told_and_a_bundle_is_told_once() {
    let (mut n, told) = telling();
    n.policy.system = SystemMode::Always;
    n.post(inc("Plan", "x", "k1"), false);
    n.post(inc("Plan", "x", "k1"), false);
    assert_eq!(count(&told), 1, "dedup drops the second");
    n.post(inc("Plan", "in view", "k2"), true);
    assert_eq!(count(&told), 1, "the focus rule drops what the person is looking at");
    n.policy.tasks.enabled = false;
    n.post(inc("Plan", "off", "k3"), false);
    assert_eq!(count(&told), 1, "a source that is off is not told");
}

// spec: NOTIF-152
#[test]
fn notif_152_the_system_notification_has_the_source_as_summary_and_only_the_fields_of_notif_011() {
    let mut item = inc("Work", "Quarterly numbers", "m1");
    item.source = Source::MAIL;
    item.place = Place { account: Some("me@example.org".into()), name: "INBOX".into() };
    item.who = Some("Ada Lovelace".into());
    item.target = Target::MailFolder { account: "a".into(), folder: "INBOX".into() };
    let (mut n, told) = telling();
    n.policy.system = SystemMode::Always;
    n.post(item, false);
    let note = told.lock().unwrap()[0].clone();
    assert_eq!(note.summary, "New mail");
    assert_eq!(note.body, "INBOX (me@example.org)\nAda Lovelace: Quarterly numbers");
    // the title alone, the sender alone, and neither
    let e = n.entries().next().unwrap().clone();
    assert_eq!(note_of(&Notification { who: None, ..e.clone() }).body, "INBOX (me@example.org)\nQuarterly numbers");
    assert_eq!(note_of(&Notification { title: None, ..e.clone() }).body, "INBOX (me@example.org)\nAda Lovelace");
    assert_eq!(note_of(&Notification { title: None, who: None, ..e.clone() }).body, "INBOX (me@example.org)");
    assert_eq!(note_of(&e).id, e.id);
}

// spec: NOTIF-153
#[cfg(any(target_os = "linux", target_os = "windows"))]
#[test]
fn notif_153_a_click_on_the_system_notification_opens_the_item_like_its_banner_and_reads_it() {
    let (mut app, mut hl, _d, _) = window("sys-click", &[("Ideas.md", "# Ideas\n\none\ntwo\nthree\n")]);
    let told: Told = Arc::default();
    let t = told.clone();
    app.notify.set_system(move |note| t.lock().unwrap().push(note));
    app.cfg.notifications.system = SystemMode::Always;
    hl.frames(&mut app, 1);
    app.notify_post(inc("Ideas", "Order the seeds", "g1"));
    hl.frames(&mut app, 1);
    let id = told.lock().unwrap()[0].id;
    assert_eq!(app.notify.unread(), 1);
    let tabs = app.tabbar.tabs.len();
    // what the service thread does when the person clicks
    app.notify.clicks().click(id);
    let out = hl.frame(&mut app, vec![]);
    hl.frames(&mut app, 3);
    assert_eq!((app.notify.unread(), app.notify.banners.len()), (0, 0), "read, its banner gone");
    assert_eq!(app.tabbar.tabs.len(), tabs + 1, "a new tab: no tab showed the note");
    assert!(matches!(app.tabbar.tabs[app.tabbar.active].view, View::Note(_)));
    // the window is asked to come forward
    let cmds: Vec<_> = out.viewport_output.values().flat_map(|v| v.commands.iter()).collect();
    assert!(cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Focus)), "{cmds:?}");
    // a click on one that is gone only brings the window forward
    app.notify.clicks().click(9_999);
    hl.frames(&mut app, 2);
    assert_eq!(app.tabbar.tabs.len(), tabs + 1);
}

// spec: NOTIF-154
#[test]
fn notif_154_sending_never_waits_for_the_service_and_a_failure_is_logged_once() {
    // the interface calls the sender while the service is stuck
    let (gate_tx, gate_rx) = channel::<()>();
    let (seen_tx, seen_rx) = channel::<u64>();
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let l = log.clone();
    let failures = Failures::new(move |m| l.lock().unwrap().push(m.to_string()));
    let send: Send1 = Box::new(move |note| {
        gate_rx.recv_timeout(WAIT).map_err(|_| "stuck".to_string())?;
        seen_tx.send(note.id).unwrap();
        if note.id < 3 {
            Err(format!("no service for {}", note.id))
        } else {
            Ok(())
        }
    });
    let mut tell = spawn_sender(send, failures);
    let note = |id| SystemNote { id, summary: "s".into(), body: "b".into() };
    for id in 1..=4 {
        tell(note(id)); // returns at once, although nothing was sent yet
    }
    assert!(seen_rx.try_recv().is_err(), "the sender thread waits at the gate, the caller did not");
    for _ in 0..4 {
        gate_tx.send(()).unwrap();
    }
    let seen: Vec<u64> = (0..4).map(|_| seen_rx.recv_timeout(WAIT).unwrap()).collect();
    assert_eq!(seen, [1, 2, 3, 4], "in order, and a failure does not stop the next one");
    // the marker has been sent; the first failure was said, the second was not
    let said = log.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("no service for 1") && said[0].contains("notifications show in Shale only"), "{said:?}");
    // a failure never reaches the person: the bus works as before
    let once = Once::default();
    assert!(once.first() && !once.first());
}

// spec: NOTIF-154
#[test]
fn notif_154_a_failing_system_leaves_the_banner_and_the_list_as_they_are() {
    let (mut n, _) = bus();
    n.policy.system = SystemMode::Always;
    let (tx, rx) = channel::<u64>();
    let send: Send1 = Box::new(move |note| {
        tx.send(note.id).unwrap();
        Err("daemon gone".into())
    });
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let l = log.clone();
    let tell = spawn_sender(send, Failures::new(move |m| l.lock().unwrap().push(m.to_string())));
    n.set_system(tell);
    n.post(inc("Plan", "a", "k1"), false);
    n.post(inc("Plan", "b", "k2"), false);
    assert_eq!((n.entries().count(), n.banners.len(), n.unread()), (2, 2, 2));
    for _ in 0..2 {
        assert_eq!(rx.recv_timeout(WAIT).map(|_| ()), Ok(()));
    }
    assert_eq!(rx.recv_timeout(Duration::from_millis(50)), Err(RecvTimeoutError::Timeout));
}

// spec: NOTIF-157
#[test]
fn notif_157_the_system_notification_asks_for_no_sound_of_its_own() {
    // the one sound is Shale's own `ring` (NOTIF-122): the system's note has no sound field, and on
    // Linux the Notify call carries the `suppress-sound` hint (checked against a real bus below)
    let (mut n, told) = telling();
    n.policy.system = SystemMode::Always;
    n.policy.sounds.tasks = SourceSound::new(crate::focus_timer::config::SoundChoice::Chime);
    let played: Arc<Mutex<u32>> = Arc::default();
    let p = played.clone();
    n.set_player(move |_, _| *p.lock().unwrap() += 1);
    n.post(inc("Plan", "ding", "s1"), false);
    assert_eq!((count(&told), *played.lock().unwrap()), (1, 1), "one system notification and one sound: Shale's");
}

// spec: NOTIF-159, NOTIF-160
#[test]
fn notif_159_the_setting_has_a_description_a_registry_entry_and_a_row_in_the_tab() {
    assert!(crate::config::text::described_keys().contains(&"notifications.system"));
    assert!(crate::settings::registry::ENTRIES.iter().any(|e| e.id == "notifications.system" && e.keys.contains(&"notifications.system")));
    let (mut app, mut hl, _d, _) = window("sys-tab", &[]);
    app.open_settings(crate::settings::SettingsTab::Notifications);
    hl.frames(&mut app, 3);
    let shown = |t: &str| hl.text.iter().any(|(s, _)| s.contains(t));
    assert!(shown("System notifications") && shown("When Shale is in the background"), "{:?}", hl.text);
    // a change applies at once
    app.cfg.notifications.system = SystemMode::Off;
    hl.frames(&mut app, 1);
    assert_eq!(app.notify.policy.system, SystemMode::Off);
}

/// The notification service on a real session bus (Linux, NOTIF-155): skipped without `dbus-daemon`.
#[cfg(target_os = "linux")]
mod bus_linux {
    use super::*;
    use crate::notify::system::Clicks;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use zbus::blocking::connection::Builder;
    use zbus::zvariant::OwnedValue;

    const SERVICE: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";

    /// What the fake service was asked: app, icon, summary, body, actions, the hint names with their text, timeout.
    type Asked = (String, String, String, String, Vec<String>, HashMap<String, String>, i32);

    /// Answers `Notify` on the bus like a notification service: it reports what it was asked and gives the id 42.
    fn serve(conn: &zbus::blocking::Connection, asked: std::sync::mpsc::Sender<Asked>) {
        let conn = conn.clone();
        let calls = zbus::blocking::MessageIterator::from(&conn);
        std::thread::spawn(move || {
            for msg in calls.flatten() {
                let header = msg.header();
                if header.member().map(|m| m.as_str()) != Some("Notify") {
                    continue;
                }
                let Ok((app, _replaces, icon, summary, body, actions, hints, timeout)) = msg.body().deserialize::<(String, u32, String, String, String, Vec<String>, HashMap<String, OwnedValue>, i32)>() else { continue };
                let hints = hints.into_iter().map(|(k, v)| (k, format!("{v:?}"))).collect();
                let _ = asked.send((app, icon, summary, body, actions, hints, timeout));
                let _ = conn.reply(&header, &42u32);
            }
        });
    }

    fn fake_service(address: &str, asked: std::sync::mpsc::Sender<Asked>) -> zbus::blocking::Connection {
        let conn = Builder::address(address).unwrap().name(SERVICE).unwrap().build().unwrap();
        serve(&conn, asked);
        conn
    }

    struct Daemon(Child, String);
    impl Drop for Daemon {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A private session bus, or None when `dbus-daemon` is not installed.
    fn daemon() -> Option<Daemon> {
        let mut child = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address=1"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let mut address = String::new();
        BufReader::new(child.stdout.take()?).read_line(&mut address).ok()?;
        let address = address.trim().to_string();
        if address.is_empty() {
            let _ = child.kill();
            return None;
        }
        Some(Daemon(child, address))
    }

    // spec: NOTIF-152, NOTIF-153, NOTIF-155, NOTIF-157
    #[test]
    fn notif_155_a_note_reaches_a_notification_service_on_a_real_bus_and_its_default_action_is_a_click() {
        let Some(bus) = daemon() else {
            eprintln!("skipped: no dbus-daemon");
            return;
        };
        let (asked_tx, asked) = channel::<Asked>();
        let server = fake_service(&bus.1, asked_tx);

        let (click_tx, clicked) = channel::<u64>();
        let address = bus.1.clone();
        let connect = move || Builder::address(address.as_str())?.build();
        let mut send = super::super::system_linux::sender_with(Clicks::new(click_tx, Arc::default()), connect);
        send(&SystemNote { id: 7, summary: "New mail".into(), body: "INBOX\nAda: Hello".into() }).unwrap();

        let (app, icon, summary, body, actions, hints, timeout) = asked.recv_timeout(WAIT).unwrap();
        assert_eq!((app.as_str(), icon.as_str(), summary.as_str(), body.as_str()), ("Shale", "shale", "New mail", "INBOX\nAda: Hello"));
        assert_eq!(actions, ["default", "Open"], "the default action is what a click invokes");
        assert!(hints.get("suppress-sound").is_some_and(|v| v.contains("true")), "{hints:?}");
        assert_eq!(timeout, -1);

        // an action of another notification, and another action of ours, are no click; the default one is
        server.emit_signal(None::<&str>, PATH, SERVICE, "ActionInvoked", &(41u32, "default")).unwrap();
        server.emit_signal(None::<&str>, PATH, SERVICE, "ActionInvoked", &(42u32, "other")).unwrap();
        server.emit_signal(None::<&str>, PATH, SERVICE, "ActionInvoked", &(42u32, "default")).unwrap();
        assert_eq!(clicked.recv_timeout(WAIT), Ok(7));
        assert_eq!(clicked.recv_timeout(Duration::from_millis(200)), Err(RecvTimeoutError::Timeout));
    }

    // spec: NOTIF-154
    #[test]
    fn notif_154_without_a_bus_the_send_fails_and_the_next_try_connects_again() {
        let Some(bus) = daemon() else {
            eprintln!("skipped: no dbus-daemon");
            return;
        };
        let (asked_tx, asked) = channel::<Asked>();
        let _server = fake_service(&bus.1, asked_tx);
        let address = bus.1.clone();
        let tries = Arc::new(Mutex::new(0));
        let t = tries.clone();
        // the first connection fails (no bus), the next one finds the bus
        let connect = move || {
            let mut n = t.lock().unwrap();
            *n += 1;
            Builder::address(if *n == 1 { "unix:path=/nonexistent/shale-test-bus" } else { address.as_str() })?.build()
        };
        let mut send = super::super::system_linux::sender_with(Clicks::new(channel().0, Arc::default()), connect);
        let note = SystemNote { id: 1, summary: "s".into(), body: "b".into() };
        assert!(send(&note).is_err());
        send(&note).unwrap();
        assert!(asked.recv_timeout(WAIT).is_ok());
        assert_eq!(*tries.lock().unwrap(), 2);
    }
}
