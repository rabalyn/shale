use super::observe::{Observer, Snapshot};
use super::*;
use crate::diag::tests::{hostile_config, inputs, PERSONAL};
use eframe::egui;
use std::sync::{Arc, Mutex};

/// A sink that keeps what is written.
#[derive(Clone, Default)]
pub(crate) struct Buf(Arc<Mutex<Vec<u8>>>);

impl Write for Buf {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Buf {
    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
    pub(crate) fn lines(&self) -> Vec<String> {
        self.text().lines().map(str::to_string).collect()
    }
}

fn started(content: bool, fake: bool) -> (EventLog, Buf) {
    let buf = Buf::default();
    let mut log = EventLog::default();
    log.start(Box::new(buf.clone()), Owner::Script, content, fake);
    let cfg = crate::config::Config::default();
    log.write_header(&Meta::build(&inputs(&cfg, vec![])));
    (log, buf)
}

fn key(name: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key: name, physical_key: None, pressed, repeat: false, modifiers }
}

fn json(line: &str) -> serde_json::Value {
    serde_json::from_str(line).unwrap_or_else(|e| panic!("{line}: {e}"))
}

// spec: DEV-132
#[test]
fn dev_132_line_one_is_the_header_and_each_event_is_a_line_with_frame_and_time() {
    let buf = Buf::default();
    let mut log = EventLog::default();
    log.start(Box::new(buf.clone()), Owner::Script, false, true);
    // an event made before the header waits for it
    log.set_frame(3);
    log.record(Event::Vim { mode: "insert" });
    assert!(buf.text().is_empty() && log.needs_header());
    let cfg = crate::config::Config::default();
    log.write_header(&Meta::build(&inputs(&cfg, vec![])));
    log.set_frame(60);
    log.record(Event::Input(Input::Key { key: "H".into(), mods: "ctrl+shift".into(), pressed: true, repeat: false }));
    let lines = buf.lines();
    assert_eq!(lines.len(), 3);
    let header = json(&lines[0]);
    assert_eq!((header["format"].as_str(), header["version"].as_u64(), header["clock"].as_str(), header["content"].as_bool()), (Some("shale-events"), Some(1), Some("fake"), Some(false)));
    assert!(header["build"].is_string() && header["meta"]["shale"].is_string() && header["meta"]["vault"].is_string(), "{}", lines[0]);
    // the frame and the fake time (30 frames to the second), then the kind
    assert_eq!(lines[1], r#"{"f":3,"ms":100,"kind":"vim","mode":"insert"}"#);
    assert_eq!(lines[2], r#"{"f":60,"ms":2000,"kind":"input","what":"key","key":"H","mods":"ctrl+shift","pressed":true,"repeat":false}"#);
}

// spec: DEV-133
#[test]
fn dev_133_every_kind_has_its_fields_and_input_comes_from_the_window_events() {
    let (mut log, buf) = started(false, true);
    let events = [
        key(egui::Key::Escape, true, egui::Modifiers::NONE),
        egui::Event::Text("é!".into()),
        egui::Event::PointerMoved(egui::pos2(10.4, 20.6)),
        egui::Event::PointerButton { pos: egui::pos2(1.0, 2.0), button: egui::PointerButton::Secondary, pressed: true, modifiers: egui::Modifiers::NONE },
        egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -40.0), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel },
        egui::Event::WindowFocused(false),
        egui::Event::Zoom(1.0),
    ];
    for input in Input::from_raw(&events, false) {
        log.record(Event::Input(input));
    }
    log.record(Event::step(2, "click:@Sync", false));
    log.record(Event::check(2, false, Some("expected Sync"), false));
    log.record(Event::Ui(event::Ui::TabOpened { tab: 4, view: "note".into() }));
    log.record(Event::Ui(event::Ui::Modal { id: "settings".into(), open: true }));
    log.record(Event::toast("Saved Ada's note", false));
    log.record(Event::State(event::State::JobBegin { job: "sync".into() }));
    let lines = buf.lines();
    let kinds: Vec<(String, String)> = lines[1..].iter().map(|l| (json(l)["kind"].as_str().unwrap().to_string(), json(l)["what"].as_str().unwrap_or("").to_string())).collect();
    let expect =
        [("input", "key"), ("input", "text"), ("input", "move"), ("input", "button"), ("input", "scroll"), ("input", "focus"), ("step", ""), ("check", ""), ("ui", "tab_opened"), ("ui", "modal"), ("ui", "toast"), ("state", "job_begin")];
    assert_eq!(kinds, expect.map(|(a, b)| (a.to_string(), b.to_string())), "the unknown window event is no event");
    assert_eq!(lines[2], r#"{"f":0,"ms":0,"kind":"input","what":"text","len":2}"#);
    assert_eq!(lines[3], r#"{"f":0,"ms":0,"kind":"input","what":"move","x":10,"y":21}"#);
    assert_eq!(lines[4], r#"{"f":0,"ms":0,"kind":"input","what":"button","button":"secondary","pressed":true,"x":1,"y":2}"#);
    assert_eq!(lines[11], r#"{"f":0,"ms":0,"kind":"ui","what":"toast"}"#);
    assert_eq!(lines[8], r#"{"f":0,"ms":0,"kind":"check","index":2,"ok":false}"#);
}

// spec: DEV-134
#[test]
fn dev_134_the_observer_names_what_changed_between_two_frames() {
    let mut o = Observer::default();
    let base = Snapshot { view: "note".into(), tabs: vec![(1, "note".into())], active_tab: Some(1), note: Some("A/b.md".into()), vim: Some("normal"), ..Snapshot::default() };
    let first: Vec<String> = o.changes(base.clone(), false).iter().map(|e| serde_json::to_string(e).unwrap()).collect();
    assert_eq!(first.len(), 5, "{first:?}");
    assert!(first.iter().all(|l| !l.contains("A/b.md")), "the note is a hash: {first:?}");
    assert!(o.changes(base.clone(), false).is_empty(), "no change, no event");
    let next = Snapshot {
        view: "tasks".into(),
        tabs: vec![(2, "tasks".into())],
        active_tab: Some(2),
        modal: Some("palette".into()),
        menu_open: true,
        vim: Some("insert"),
        wants_keys: true,
        dirty: vec!["A/b.md".into()],
        jobs: vec![(7, "sync".into())],
        ..base.clone()
    };
    let lines: Vec<String> = o.changes(next.clone(), false).iter().map(|e| serde_json::to_string(e).unwrap()).collect();
    let whats = lines.iter().map(|l| format!("{}/{}", json(l)["kind"].as_str().unwrap(), json(l)["what"].as_str().unwrap_or("-"))).collect::<Vec<_>>();
    assert_eq!(whats, ["ui/view", "ui/tab_opened", "ui/tab_closed", "ui/tab_activated", "ui/modal", "ui/menu", "ui/focus", "vim/-", "state/job_begin"]);
    // the note is saved when it is no longer dirty, a job ends when it is gone
    let end = Snapshot { dirty: vec![], jobs: vec![], modal: None, ..next };
    let whats: Vec<String> = o.changes(end, false).iter().map(|e| json(&serde_json::to_string(e).unwrap())["what"].as_str().unwrap().to_string()).collect();
    assert_eq!(whats, ["modal", "note_saved", "job_end"]);
}

// spec: DEV-135
#[test]
fn dev_135_typed_text_paths_toasts_and_labels_are_only_in_a_run_with_content() {
    let typed = [egui::Event::Text("hunter two".into()), egui::Event::Paste("pasted words".into()), egui::Event::Ime(egui::ImeEvent::Commit("ime words".into()))];
    let snap = Snapshot { note: Some("Private/Layoffs plan.md".into()), toasts: vec![(1, Some("Saved Layoffs plan".into()))], focus: Some(99), drawn: vec!["Layoffs label".into()], ..Snapshot::default() };
    let run = |content: bool| {
        let (mut log, buf) = started(content, true);
        for input in Input::from_raw(&typed, content) {
            log.record(Event::Input(input));
        }
        log.record(Event::step(1, "text:Layoffs words", content));
        log.record(Event::step(2, "expect:@Sync", content));
        log.record(Event::check(2, false, Some("Layoffs label was not drawn"), content));
        log.observe(snap.clone());
        buf.text()
    };
    let hidden = run(false);
    for needle in ["hunter", "pasted", "ime words", "Layoffs", "Private"] {
        assert!(!hidden.contains(needle), "{needle} in a run without content: {hidden}");
    }
    assert!(hidden.contains(r#""what":"text","len":10}"#) && hidden.contains(r#""step":"text:","len":13"#) && hidden.contains(r#""step":"expect:@Sync""#), "{hidden}");
    assert!(hidden.contains("\"note\":\"#") && !hidden.contains("\"widget\"") && !hidden.contains("\"drawn\""), "{hidden}");
    let shown = run(true);
    for needle in ["hunter two", "pasted words", "ime words", "text:Layoffs words", "Layoffs label was not drawn", "Saved Layoffs plan", "Private/Layoffs plan.md", "\"widget\":99", "\"kind\":\"drawn\""] {
        assert!(shown.contains(needle), "{needle} in a run with content: {shown}");
    }
    assert!(shown.contains("\"content\":true"));
    // the name of a note is the same in every run and tells nothing of the path
    assert_eq!(event::note_name("Private/Layoffs plan.md"), event::note_name("Private/Layoffs plan.md"));
    assert_ne!(event::note_name("a.md"), event::note_name("b.md"));
}

// spec: DEV-135
#[test]
fn dev_135_the_header_holds_the_facts_without_personal_data() {
    let cfg = hostile_config();
    let buf = Buf::default();
    let mut log = EventLog::default();
    log.start(Box::new(buf.clone()), Owner::InputLog, false, false);
    log.write_header(&Meta::build(&inputs(&cfg, vec![("caldav".into(), "1.0".into())])));
    let text = buf.text();
    for needle in PERSONAL {
        assert!(!text.contains(needle), "{needle} in the header: {text}");
    }
    assert!(text.contains("\"clock\":\"real\"") && text.contains("\"mail_sync_minutes\":7"), "{text}");
}

// spec: DEV-136
#[test]
fn dev_136_while_a_secret_is_typed_a_frame_leaves_one_marker_and_nothing_else() {
    let (mut log, buf) = started(true, true);
    log.set_secret(true);
    log.set_frame(10);
    for input in Input::from_raw(&[key(egui::Key::H, true, egui::Modifiers::NONE), egui::Event::Text("hunter2-secret".into()), egui::Event::Paste("pasted-secret".into())], true) {
        log.record(Event::Input(input));
    }
    log.record(Event::step(1, "text:hunter2-secret", true));
    log.observe(Snapshot { note: Some("secret-note.md".into()), ..Snapshot::default() });
    log.set_frame(11);
    log.record(Event::Input(Input::Key { key: "Enter".into(), mods: String::new(), pressed: true, repeat: false }));
    log.set_secret(false);
    log.set_frame(12);
    log.record(Event::Input(Input::Key { key: "A".into(), mods: String::new(), pressed: true, repeat: false }));
    let lines = buf.lines();
    assert_eq!(lines[1..], [r#"{"f":10,"ms":333,"kind":"secret"}"#, r#"{"f":11,"ms":366,"kind":"secret"}"#, r#"{"f":12,"ms":400,"kind":"input","what":"key","key":"A","mods":"","pressed":true,"repeat":false}"#]);
    // what changed while it was typed is told when it is over
    log.observe(Snapshot { note: Some("secret-note.md".into()), ..Snapshot::default() });
    assert!(buf.text().contains("note_opened"));
}

// spec: DEV-132
#[test]
fn dev_132_a_log_that_is_off_or_whose_sink_fails_writes_nothing_and_does_not_panic() {
    let mut off = EventLog::default();
    off.record(Event::Secret);
    off.observe(Snapshot::default());
    assert!(!off.is_on() && !off.needs_header());
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("disk full"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut log = EventLog::default();
    log.start(Box::new(Broken), Owner::InputLog, false, false);
    let cfg = crate::config::Config::default();
    log.write_header(&Meta::build(&inputs(&cfg, vec![])));
    assert!(!log.is_on(), "a sink that fails ends the log");
    log.stop();
    assert_eq!(log.owner(), None);
}

// spec: DEV-132
#[test]
fn dev_132_the_same_events_with_the_fake_clock_give_the_same_bytes() {
    let run = || {
        let (mut log, buf) = started(false, true);
        for f in 1..40 {
            log.set_frame(f);
            log.record(Event::Input(Input::Move { x: f as i32, y: 2 }));
        }
        buf.text()
    };
    let (a, b) = (run(), run());
    assert_eq!(a, b);
    // the real clock is the time since the start, so it is not what a golden file may hold
    let (mut real, buf) = started(false, false);
    real.set_frame(900);
    real.record(Event::Vim { mode: "normal" });
    assert!(!buf.text().contains("\"ms\":30000"));
}

// spec: DEV-135
#[test]
fn dev_135_key_names_that_spell_typed_text_are_char_without_content() {
    let none = egui::Modifiers::NONE;
    let events = [
        key(egui::Key::S, true, none),
        key(egui::Key::E, true, egui::Modifiers { shift: true, ..none }),
        key(egui::Key::Num1, true, none),
        key(egui::Key::Space, true, none),
        key(egui::Key::S, true, egui::Modifiers::CTRL),
        key(egui::Key::Escape, true, none),
        key(egui::Key::ArrowDown, true, none),
        key(egui::Key::F5, true, none),
        key(egui::Key::Enter, true, none),
    ];
    let names = |content: bool| -> Vec<String> {
        Input::from_raw(&events, content)
            .into_iter()
            .map(|i| match i {
                Input::Key { key, .. } => key,
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let hidden = names(false);
    assert_eq!(hidden[..4], ["char", "char", "char", "char"], "{hidden:?}");
    assert_eq!(hidden[4..], ["S", "Escape", "Down", "F5", "Enter"].map(String::from));
    assert_eq!(names(true)[..4], ["S", "E", "Num1", "Space"].map(String::from));
}

fn ring_log() -> EventLog {
    let mut log = EventLog::default();
    log.start_ring(true);
    let cfg = crate::config::Config::default();
    log.write_header(&Meta::build(&inputs(&cfg, vec![])));
    log
}

// spec: DEV-155, DEV-156
#[test]
fn dev_156_the_ring_keeps_the_header_and_the_last_300_events() {
    let mut log = ring_log();
    assert_eq!((log.owner(), log.content(), log.recent_len(), log.recent_text()), (Some(Owner::Recent), false, 0, None));
    for frame in 0..400 {
        log.set_frame(frame);
        log.record(Event::Vim { mode: "insert" });
    }
    assert_eq!(log.recent_len(), 300);
    let text = log.recent_text().expect("events are kept");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 301, "the header and 300 events");
    assert!(json(lines[0])["format"] == "shale-events" && json(lines[0])["content"] == false);
    // the oldest 100 are gone: the first kept one is of frame 100
    assert_eq!(json(lines[1])["f"], 100);
    assert_eq!(json(lines[300])["f"], 399);
}

// spec: DEV-156
#[test]
fn dev_156_the_ring_keeps_only_the_last_two_minutes_of_app_time() {
    let mut log = ring_log();
    // the fake clock runs 30 frames to the second: 3 600 frames are two minutes
    for frame in [0, 1800, 3700] {
        log.set_frame(frame);
        log.record(Event::Vim { mode: "normal" });
    }
    let frames = |log: &EventLog| log.recent_text().unwrap().lines().skip(1).map(|l| json(l)["f"].as_u64().unwrap()).collect::<Vec<_>>();
    assert_eq!(frames(&log), vec![1800, 3700], "the event of 123 s before the newest is dropped");
    // time goes on without events: what is older than two minutes then goes too
    log.set_frame(3700 + 1800 + 100);
    assert_eq!(frames(&log), vec![3700]);
    log.set_frame(3700 + 3600 + 100);
    assert_eq!(log.recent_text(), None);
}

// spec: DEV-135, DEV-136, DEV-156
#[test]
fn dev_156_the_ring_has_no_content_and_a_secret_frame_leaves_one_marker() {
    let mut log = ring_log();
    log.record(Event::Input(Input::Text { len: 3, text: None }));
    log.set_secret(true);
    log.set_frame(1);
    log.record(Event::Input(Input::Key { key: "S".into(), mods: String::new(), pressed: true, repeat: false }));
    log.record(Event::Input(Input::Key { key: "E".into(), mods: String::new(), pressed: true, repeat: false }));
    let text = log.recent_text().unwrap();
    assert!(text.contains(r#""len":3"#) && !text.contains(r#""key":"S""#) && !text.contains(r#""key":"E""#), "{text}");
    assert_eq!(text.matches(r#""kind":"secret""#).count(), 1, "{text}");
    // stopping the log forgets all
    log.stop();
    assert_eq!((log.is_on(), log.recent_len(), log.recent_text()), (false, 0, None));
}

// spec: DEV-156
#[test]
fn dev_156_the_ring_writer_takes_lines_in_pieces() {
    let ring = super::ring::Ring::default();
    let mut w = ring.writer();
    w.write_all(b"{\"format\":\"shale-events\"}\n{\"f\":1,\"ms\":5,").unwrap();
    assert_eq!(ring.text(5), None, "a line that is not complete is not kept");
    w.write_all(b"\"kind\":\"secret\"}\n").unwrap();
    assert_eq!(ring.text(5).unwrap(), "{\"format\":\"shale-events\"}\n{\"f\":1,\"ms\":5,\"kind\":\"secret\"}");
    assert_eq!(ring.count(), 1);
}
