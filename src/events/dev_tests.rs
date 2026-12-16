//! The log of a `--dev` run: its file, cap, pruning, flow spans and blind-spot report (DEV-150 to DEV-154).

use super::coverage::{label, Coverage, ALL};
use super::event::{State, Ui};
use super::*;
use crate::diag::tests::inputs;
use eframe::egui;

fn text_event(text: &str, content: bool) -> Event {
    Event::Input(Input::from_raw(&[egui::Event::Text(text.into())], content).remove(0))
}

fn key_event() -> Event {
    Event::Input(Input::Key { key: "Tab".into(), mods: String::new(), pressed: true, repeat: false })
}

fn click_event() -> Event {
    Event::Input(Input::Button { button: "primary", pressed: true, x: 1, y: 2 })
}

fn view_event() -> Event {
    Event::Ui(Ui::View { view: "note".into() })
}

fn lines_of(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).unwrap().lines().map(str::to_string).collect()
}

fn dev_log(path: &Path, content: bool, cap: u64) -> EventLog {
    let mut log = EventLog::default();
    log.start_dev_file(path, content, cap).unwrap();
    log.write_header(&Meta::build(&inputs(&crate::config::Config::default(), vec![])));
    log
}

// spec: DEV-150
#[test]
fn dev_150_a_log_is_named_by_the_utc_time_of_its_start_and_only_such_names_are_logs() {
    assert_eq!(dev::file_name(0), "19700101-000000.jsonl");
    assert_eq!(dev::file_name(1_000_000_000), "20010909-014640.jsonl");
    assert_eq!(dev::file_name(1_709_164_800 + 86_399), "20240229-235959.jsonl");
    assert!(dev::is_log_name("20010909-014640.jsonl"));
    for not in ["20010909-014640.jsonl.bak", "2001090-0146400.jsonl", "20010909_014640.jsonl", "2001o909-014640.jsonl", "notes.md", ".jsonl", "20010909-014640.json", "input-events.jsonl"] {
        assert!(!dev::is_log_name(not), "{not}");
    }
    let dir = dev::dir();
    assert_eq!(dir.file_name().and_then(|n| n.to_str()), Some("dev-logs"));
    assert_eq!(dir.parent(), crate::config::input_log_path().parent(), "next to the key recording");
}

// spec: DEV-150
#[test]
fn dev_150_the_file_is_private_has_the_header_and_no_content_unless_the_run_asked() {
    let base = test_dir::TestDir::new("dev-file");
    let path = base.join("dev-logs").join("20261213-101500.jsonl");
    let mut log = dev_log(&path, false, dev::MAX_BYTES);
    assert_eq!(log.owner(), Some(Owner::Dev));
    log.set_frame(3);
    log.record(text_event("hunter2 salary", false));
    log.record(key_event());
    let lines = lines_of(&path);
    assert!(lines[0].contains("\"format\":\"shale-events\"") && lines[0].contains("\"clock\":\"real\"") && lines[0].contains("\"content\":false"), "{}", lines[0]);
    assert!(lines[1].contains("\"what\":\"text\",\"len\":14}") && lines[2].contains("\"what\":\"key\""), "{lines:?}");
    assert!(!lines.join("\n").contains("hunter2"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // =content: the run's own choice, in the header and in the events
    let with = base.join("dev-logs").join("20261213-101501.jsonl");
    let mut log = dev_log(&with, true, dev::MAX_BYTES);
    log.record(text_event("hunter2 salary", true));
    let text = lines_of(&with).join("\n");
    assert!(text.contains("\"content\":true") && text.contains("\"text\":\"hunter2 salary\""), "{text}");
}

// spec: DEV-150
#[test]
fn dev_150_a_secret_leaves_a_marker_in_a_dev_log_even_with_content() {
    let base = test_dir::TestDir::new("dev-secret");
    let path = base.join("20261213-101500.jsonl");
    let mut log = dev_log(&path, true, dev::MAX_BYTES);
    log.set_secret(true);
    log.set_frame(1);
    log.record(text_event("correct horse", true));
    log.record(key_event());
    let text = lines_of(&path).join("\n");
    assert!(text.contains("\"kind\":\"secret\"") && !text.contains("correct horse") && !text.contains("Tab"), "{text}");
}

// spec: DEV-151
#[test]
fn dev_151_a_file_that_reaches_its_cap_ends_with_one_truncated_line_and_stops_growing() {
    let base = test_dir::TestDir::new("dev-cap");
    let path = base.join("20261213-101500.jsonl");
    // room for the header and a few events
    let header = std::fs::metadata({
        let probe = base.join("probe.jsonl");
        drop(dev_log(&probe, false, dev::MAX_BYTES));
        probe
    })
    .unwrap()
    .len();
    let cap = header + 400;
    let mut log = dev_log(&path, false, cap);
    for i in 0..200 {
        log.set_frame(i);
        log.record(key_event());
    }
    let size = std::fs::metadata(&path).unwrap().len();
    assert!(size <= cap, "{size} bytes of a cap of {cap}");
    let lines = lines_of(&path);
    assert_eq!(lines.last().map(String::as_str), Some("{\"kind\":\"truncated\"}"));
    assert_eq!(lines.iter().filter(|l| l.contains("truncated")).count(), 1);
    assert!(lines.len() > 3, "some events came before the cap");
    for l in &lines {
        serde_json::from_str::<serde_json::Value>(l).unwrap_or_else(|e| panic!("{l}: {e}"));
    }
    log.record(key_event());
    assert_eq!(std::fs::metadata(&path).unwrap().len(), size, "nothing after the marker");
    assert_eq!(format!("{}\n", serde_json::to_string(&Event::Truncated).unwrap()).as_bytes(), dev::TRUNCATED_LINE);
}

// spec: DEV-151
#[test]
fn dev_151_the_cap_counts_bytes_of_lines_written_in_pieces() {
    let mut w = dev::CappedWriter::new(Vec::new(), 60);
    for piece in ["aaaa", "aaaa\nbb", "bb\n", "c"] {
        w.write_all(piece.as_bytes()).unwrap();
    }
    w.write_all(b"cccccccccccccccccccccccccccccccccc\nnever\n").unwrap();
    let out = String::from_utf8(w.into_inner()).unwrap();
    assert_eq!(out, "aaaaaaaa\nbbbb\n{\"kind\":\"truncated\"}\n");
}

// spec: DEV-151
#[test]
fn dev_151_pruning_keeps_the_ten_newest_logs_and_touches_nothing_else() {
    let base = test_dir::TestDir::new("dev-prune");
    let dir = base.join("dev-logs");
    std::fs::create_dir_all(dir.join("20200101-000000.jsonl.d")).unwrap();
    let logs: Vec<String> = (1..=13).map(|d| format!("202012{d:02}-101500.jsonl")).collect();
    for n in &logs {
        std::fs::write(dir.join(n), "x").unwrap();
    }
    let others = ["notes.md", "20201201-101500.jsonl.bak", "input-events.jsonl", "2020-12-01.jsonl"];
    for n in others {
        std::fs::write(dir.join(n), "keep").unwrap();
    }
    // a folder with the name of a log, and a log next to the folder
    std::fs::create_dir_all(dir.join("20190101-000000.jsonl")).unwrap();
    let outside = base.join("20190101-000000.jsonl");
    std::fs::write(&outside, "outside").unwrap();
    assert_eq!(dev::prune(&dir, dev::KEEP).unwrap(), 3);
    for (i, n) in logs.iter().enumerate() {
        assert_eq!(dir.join(n).exists(), i >= 3, "{n}");
    }
    for n in others {
        assert!(dir.join(n).exists(), "{n}");
    }
    assert!(dir.join("20190101-000000.jsonl").is_dir() && dir.join("20200101-000000.jsonl.d").is_dir() && outside.exists());
    assert_eq!(dev::prune(&dir, dev::KEEP).unwrap(), 0, "ten are left, nothing more goes");
    assert!(dev::prune(&base.join("no such folder"), 10).is_err());
}

// spec: DEV-152
#[test]
fn dev_152_only_flow_spans_become_events_and_only_by_name_and_phase() {
    let (subscriber, queue) = spans::FlowSpans::new();
    tracing::subscriber::with_default(subscriber, || {
        let outer = tracing::info_span!("flow.mail_sync.fetch", peer = "imap", folder = "Private Clients", user = "ada@example.org");
        tracing::info!("an event with a secret in it");
        tracing::info_span!("not_a_flow", secret = "x").in_scope(|| {
            tracing::info_span!("flow.mail_sync.store", peer = "store").in_scope(|| {});
        });
        outer.in_scope(|| {});
        let _held = outer.clone();
    });
    let seen = queue.drain();
    assert_eq!(seen, vec![("flow.mail_sync.store", "enter"), ("flow.mail_sync.store", "exit"), ("flow.mail_sync.fetch", "enter"), ("flow.mail_sync.fetch", "exit")]);
    assert!(queue.drain().is_empty(), "drained once");
    // outside the scope nothing is seen
    tracing::info_span!("flow.mail_sync.fetch", peer = "imap").in_scope(|| {});
    assert!(queue.drain().is_empty());
}

// spec: DEV-152
#[test]
fn dev_152_a_span_line_has_the_kind_the_name_and_the_phase_and_nothing_else() {
    let base = test_dir::TestDir::new("dev-span");
    let path = base.join("20261213-101500.jsonl");
    let mut log = dev_log(&path, true, dev::MAX_BYTES);
    log.set_frame(4);
    log.record(Event::Span { name: "flow.mail_sync.fetch".into(), phase: "enter" });
    let last = lines_of(&path).pop().unwrap();
    let v: serde_json::Value = serde_json::from_str(&last).unwrap();
    assert_eq!(v["kind"], "span");
    assert_eq!((v["name"].as_str(), v["phase"].as_str(), v["f"].as_u64()), (Some("flow.mail_sync.fetch"), Some("enter"), Some(4)));
    assert_eq!(v.as_object().unwrap().len(), 5, "f, ms, kind, name, phase: {last}");
}

fn samples() -> Vec<Event> {
    vec![
        key_event(),
        text_event("a", false),
        Event::Input(Input::Paste { len: 1, text: None }),
        Event::Input(Input::Ime { len: 1, text: None }),
        Event::Input(Input::Move { x: 1, y: 1 }),
        click_event(),
        Event::Input(Input::Scroll { dx: 0, dy: 1 }),
        Event::Input(Input::Focus { focused: true }),
        view_event(),
        Event::Ui(Ui::TabOpened { tab: 1, view: "note".into() }),
        Event::Ui(Ui::TabClosed { tab: 1 }),
        Event::Ui(Ui::TabActivated { tab: 1 }),
        Event::Ui(Ui::Modal { id: "settings".into(), open: true }),
        Event::toast("t", false),
        Event::Ui(Ui::Menu { open: true }),
        Event::Ui(Ui::Focus { wants_keys: true, widget: None }),
        Event::Vim { mode: "normal" },
        Event::State(State::NoteOpened { note: "#1".into() }),
        Event::State(State::NoteSaved { note: "#1".into() }),
        Event::State(State::JobBegin { job: "j".into() }),
        Event::State(State::JobEnd { job: "j".into() }),
        Event::Span { name: "flow.a.b".into(), phase: "enter" },
        Event::drawn(&["a".into()], &[]),
        Event::step(1, "key:Tab", false),
        Event::check(1, true, None, false),
        Event::Secret,
        Event::Truncated,
        Event::Coverage { never: vec![], silent_frames: 0, dead_clicks: 0 },
    ]
}

// spec: DEV-154
#[test]
fn dev_154_the_closed_set_of_names_is_every_kind_a_window_can_emit() {
    let names: Vec<&str> = samples().iter().map(label).collect();
    let mut unique = names.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), names.len(), "each sample has its own name: {names:?}");
    for a in ALL {
        assert!(names.contains(&a), "{a} has no event");
    }
    let rest: Vec<&str> = names.iter().copied().filter(|n| !ALL.contains(n)).collect();
    assert_eq!(rest, ["step", "check", "secret", "truncated", "coverage"], "what a window run need not emit");
    assert_eq!(super::coverage::expected(false).len() + 1, super::coverage::expected(true).len());
}

// spec: DEV-154
#[test]
fn dev_154_frames_with_input_and_no_answer_and_clicks_with_nothing_but_input_are_counted() {
    let mut c = Coverage::new(false);
    // frame 1: a key, answered by a view at frame 2
    c.note(1, &key_event());
    c.note(2, &view_event());
    // frame 5: a key and a pointer move, no answer: one silent frame (the move alone is no action)
    c.note(5, &key_event());
    c.note(5, &Event::Input(Input::Move { x: 1, y: 1 }));
    // frame 10: a click answered by a span (not a frame answer, but a click answer)
    c.note(10, &click_event());
    c.note(11, &Event::Span { name: "flow.a.b".into(), phase: "enter" });
    // frame 20: a click and a scroll, then only input: a dead click, and two silent frames (20 and 21)
    c.note(20, &click_event());
    c.note(21, &Event::Input(Input::Scroll { dx: 0, dy: 1 }));
    c.advance(30);
    let r = c.report();
    assert_eq!(r.dead_clicks, 1);
    assert_eq!(r.silent_frames, 1 + 1 + 2, "frame 5, frame 10 (a span is no ui, state or vim event), frames 20 and 21");
    assert!(r.never.contains(&"vim".to_string()) && r.never.contains(&"state.note_opened".to_string()));
    assert!(!r.never.contains(&"input.key".to_string()) && !r.never.contains(&"ui.view".to_string()) && !r.never.contains(&"span".to_string()));
    assert!(!r.never.contains(&"drawn".to_string()), "no content, no drawn labels");
    assert!(Coverage::new(true).report().never.contains(&"drawn".to_string()));
}

// spec: DEV-154
#[test]
fn dev_154_input_whose_window_has_not_passed_is_not_counted() {
    let mut c = Coverage::new(false);
    c.note(8, &click_event());
    c.advance(10);
    let r = c.report();
    assert_eq!((r.silent_frames, r.dead_clicks), (0, 0), "the answer may still come at frame 10");
}

// spec: DEV-154
#[test]
fn dev_154_the_report_is_the_last_line_of_the_file_and_a_text_with_counts_and_no_content() {
    let base = test_dir::TestDir::new("dev-coverage");
    let path = base.join("20261213-101500.jsonl");
    let mut log = dev_log(&path, false, dev::MAX_BYTES);
    log.set_frame(1);
    log.record(text_event("hunter2 salary", false));
    log.record(click_event());
    log.set_frame(9);
    let report = log.finish_coverage().expect("a dev log has a report");
    assert!(log.finish_coverage().is_none(), "once");
    let last = lines_of(&path).pop().unwrap();
    let v: serde_json::Value = serde_json::from_str(&last).unwrap();
    assert_eq!(v["kind"], "coverage");
    assert_eq!((v["silent_frames"].as_u64(), v["dead_clicks"].as_u64()), (Some(1), Some(1)));
    assert!(v["never"].as_array().unwrap().iter().any(|n| n == "vim"));
    let text = report.text();
    assert!(text.contains("never logged: ") && text.contains("vim") && text.contains("no ui, state or vim event after: 1") && text.contains("only input was logged: 1"), "{text}");
    assert!(!text.contains("hunter2") && !last.contains("hunter2"));
    // any other log has no report
    let mut other = EventLog::default();
    other.start(Box::new(Vec::new()), Owner::Script, false, true);
    assert!(other.finish_coverage().is_none());
}
