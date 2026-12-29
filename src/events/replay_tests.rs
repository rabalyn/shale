use super::replay::{load, parse, Replay};
use super::{Event, Input};
use eframe::egui;

fn header(content: bool) -> String {
    format!(r#"{{"format":"shale-events","version":1,"build":"t","meta":{{}},"clock":"fake","content":{content}}}"#)
}

fn log(content: bool, lines: &[&str]) -> String {
    let mut all = vec![header(content)];
    all.extend(lines.iter().map(|l| l.to_string()));
    all.join("\n") + "\n"
}

fn read(content: bool, lines: &[&str]) -> Replay {
    parse(&log(content, lines), "t.jsonl", false).unwrap()
}

/// Everything the replay hands out, frame by frame from window frame 100 on, until it is done.
fn drain(mut r: Replay) -> Vec<(u32, Vec<egui::Event>)> {
    let mut out = Vec::new();
    for frame in 100..100 + 2000 {
        let events = r.due(frame);
        if !events.is_empty() {
            out.push((frame - 100, events));
        }
        if r.is_done() {
            break;
        }
    }
    out
}

fn key(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }
}

// spec: DEV-147
#[test]
fn dev_147_input_comes_back_in_its_frames_counted_from_the_first_and_in_the_order_of_the_log() {
    let r = read(
        false,
        &[
            r#"{"f":40,"ms":1333,"kind":"input","what":"key","key":"Tab","mods":"","pressed":true,"repeat":false}"#,
            r#"{"f":40,"ms":1333,"kind":"input","what":"key","key":"Tab","mods":"","pressed":false,"repeat":false}"#,
            r#"{"f":46,"ms":1533,"kind":"input","what":"move","x":120,"y":80}"#,
            r#"{"f":47,"ms":1566,"kind":"input","what":"button","button":"secondary","pressed":true,"x":120,"y":80}"#,
            r#"{"f":47,"ms":1566,"kind":"input","what":"scroll","dx":0,"dy":-3}"#,
            r#"{"f":50,"ms":1666,"kind":"input","what":"focus","focused":false}"#,
        ],
    );
    let none = egui::Modifiers::NONE;
    let got = drain(r);
    assert_eq!(got.iter().map(|(f, e)| (*f, e.len())).collect::<Vec<_>>(), [(0, 2), (6, 1), (7, 2), (10, 1)]);
    assert_eq!(got[0].1, [key(egui::Key::Tab, true, none), key(egui::Key::Tab, false, none)]);
    assert_eq!(got[1].1, [egui::Event::PointerMoved(egui::pos2(120.0, 80.0))]);
    assert!(matches!(&got[2].1[0], egui::Event::PointerButton { button: egui::PointerButton::Secondary, pressed: true, .. }));
    assert!(matches!(&got[2].1[1], egui::Event::MouseWheel { delta, .. } if *delta == egui::vec2(0.0, -3.0)));
    assert_eq!(got[3].1, [egui::Event::WindowFocused(false)]);
}

// spec: DEV-147
#[test]
fn dev_147_the_replay_waits_for_its_frame_and_a_skipped_frame_hands_out_what_it_missed() {
    let mut r = read(false, &[r#"{"f":5,"kind":"input","what":"move","x":1,"y":1}"#, r#"{"f":8,"kind":"input","what":"move","x":2,"y":2}"#]);
    assert!(!r.is_done());
    assert_eq!(r.due(200).len(), 1, "the first call is the first frame");
    assert!(r.due(201).is_empty() && r.due(202).is_empty());
    assert!(!r.is_done());
    assert_eq!(r.due(210).len(), 1, "a frame that came late brings the input of the frames before it");
    assert!(r.is_done() && r.due(211).is_empty());
}

// spec: DEV-147
#[test]
fn dev_147_key_names_modifiers_and_the_char_key_are_read_back() {
    let r = read(
        false,
        &[
            r#"{"f":1,"kind":"input","what":"key","key":"S","mods":"ctrl+shift","pressed":true,"repeat":false}"#,
            r#"{"f":1,"kind":"input","what":"key","key":"char","mods":"","pressed":true,"repeat":false}"#,
            r#"{"f":1,"kind":"input","what":"key","key":"NoSuchKey","mods":"","pressed":true,"repeat":false}"#,
            r#"{"f":2,"kind":"input","what":"key","key":"Enter","mods":"","pressed":true,"repeat":true}"#,
        ],
    );
    assert!(r.note.as_deref().is_some_and(|n| n.contains("2 input lines were skipped")), "{:?}", r.note);
    let got = drain(r);
    let ctrl_shift = egui::Modifiers { ctrl: true, shift: true, command: true, ..egui::Modifiers::NONE };
    assert_eq!(got[0].1, [key(egui::Key::S, true, ctrl_shift)], "a key called char and an unknown one are skipped");
    assert!(matches!(&got[1].1[0], egui::Event::Key { key: egui::Key::Enter, repeat: true, .. }));
    // on a Mac `cmd` is the Command key and `ctrl` stays a control key
    let mac = parse(&log(false, &[r#"{"f":1,"kind":"input","what":"key","key":"A","mods":"cmd","pressed":true,"repeat":false}"#]), "t", true).unwrap();
    let got = drain(mac);
    assert!(matches!(&got[0].1[0], egui::Event::Key { modifiers, .. } if modifiers.mac_cmd && modifiers.command && !modifiers.ctrl));
}

// spec: DEV-147
#[test]
fn dev_147_text_is_typed_only_when_the_log_has_content_else_it_is_x_of_the_same_length_with_a_note() {
    let lines = [r#"{"f":1,"kind":"input","what":"text","len":5,"text":"hello"}"#, r#"{"f":2,"kind":"input","what":"paste","len":3}"#];
    let with = read(true, &lines);
    assert!(with.note.as_deref().is_some_and(|n| n.contains("1 typed or pasted texts")), "paste has no text even in a content log: {:?}", with.note);
    let got = drain(with);
    assert_eq!(got[0].1, [egui::Event::Text("hello".into())]);
    assert_eq!(got[1].1, [egui::Event::Paste("xxx".into())]);
    // without content, the `text` field is not read even if it is there
    let without = read(false, &[r#"{"f":1,"kind":"input","what":"text","len":4,"text":"secret"}"#]);
    assert!(without.note.as_deref().is_some_and(|n| n.contains("replayed as the same number of x")));
    assert_eq!(drain(without)[0].1, [egui::Event::Text("xxxx".into())]);
    // no note when there is nothing to say
    assert_eq!(read(false, &[r#"{"f":1,"kind":"input","what":"move","x":1,"y":1}"#]).note, None);
}

// spec: DEV-147
#[test]
fn dev_147_only_input_acts_every_other_kind_and_unknown_things_are_ignored() {
    let r = read(
        false,
        &[
            r#"{"f":1,"kind":"ui","what":"modal","id":"settings","open":true}"#,
            r#"{"f":1,"kind":"step","index":1,"step":"click:@Sync"}"#,
            r##"{"f":1,"kind":"state","what":"note_saved","note":"#1"}"##,
            r#"{"f":1,"kind":"span","name":"flow.x.y","phase":"enter"}"#,
            r#"{"f":1,"kind":"secret"}"#,
            r#"{"f":1,"kind":"future","what":"anything"}"#,
            r#"{"f":1,"kind":"input","what":"future_input"}"#,
            "",
            r#"{"f":3,"kind":"input","what":"move","x":9,"y":9}"#,
        ],
    );
    let got = drain(r);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1, [egui::Event::PointerMoved(egui::pos2(9.0, 9.0))]);
    // a log without input is a replay that is done at once
    assert!(read(false, &[r#"{"f":1,"kind":"ui","what":"menu","open":true}"#]).is_done());
}

// spec: DEV-147
#[test]
fn dev_147_another_format_or_version_or_a_broken_line_is_refused_with_file_and_line() {
    let bad = |text: &str| parse(text, "e.jsonl", false).unwrap_err();
    assert!(bad("").contains("e.jsonl: the file is empty"));
    assert!(bad("not json\n").starts_with("e.jsonl:1: not a shale-events log"));
    assert!(bad("{\"format\":\"other\",\"version\":1}\n").starts_with("e.jsonl:1: not a shale-events log"));
    assert_eq!(bad("{\"format\":\"shale-events\",\"version\":2}\n"), "e.jsonl:1: shale-events version 2 is not supported (this Shale reads version 1)");
    assert!(bad("{\"format\":\"shale-events\"}\n").contains("version ? is not supported"));
    let text = log(false, &[r#"{"f":1,"kind":"input","what":"move","x":1,"y":1}"#, "{broken"]);
    assert_eq!(bad(&text), "e.jsonl:3: not JSON");
}

// spec: DEV-147
#[test]
fn dev_147_a_file_that_is_missing_is_an_error_naming_it_and_a_good_one_loads() {
    let dir = test_dir::TestDir::new("replay-load");
    let missing = dir.join("none.jsonl");
    assert!(load(&missing).unwrap_err().starts_with(&format!("--replay {}: ", missing.display())));
    let file = dir.join("e.jsonl");
    std::fs::write(&file, log(false, &[r#"{"f":1,"kind":"input","what":"move","x":1,"y":1}"#])).unwrap();
    assert!(!load(&file).unwrap().is_done());
}

// spec: DEV-147
#[test]
fn dev_147_a_log_from_outside_cannot_hold_a_run_or_fill_the_memory() {
    // a pause of a million frames is cut to 300
    let r = read(false, &[r#"{"f":1,"kind":"input","what":"move","x":1,"y":1}"#, r#"{"f":1000001,"kind":"input","what":"move","x":2,"y":2}"#, r#"{"f":4000000000,"kind":"input","what":"move","x":3,"y":3}"#]);
    assert_eq!(drain(r).iter().map(|(f, _)| *f).collect::<Vec<_>>(), [0, 300, 600]);
    // a text of a billion characters is cut
    let r = read(false, &[r#"{"f":1,"kind":"input","what":"text","len":1000000000}"#]);
    let got = drain(r);
    assert!(matches!(&got[0].1[0], egui::Event::Text(t) if t.len() == 100_000));
    // out of order frames are put in order
    let r = read(false, &[r#"{"f":9,"kind":"input","what":"move","x":9,"y":9}"#, r#"{"f":4,"kind":"input","what":"move","x":4,"y":4}"#]);
    assert_eq!(drain(r).iter().map(|(f, _)| *f).collect::<Vec<_>>(), [0, 5]);
}

// spec: DEV-147
#[test]
fn dev_147_what_the_log_writes_for_input_is_what_the_replay_reads() {
    let none = egui::Modifiers::NONE;
    let ctrl = egui::Modifiers { ctrl: true, command: true, ..none };
    let sent = vec![
        key(egui::Key::Escape, true, none),
        key(egui::Key::K, true, ctrl),
        egui::Event::Text("ab".into()),
        egui::Event::PointerMoved(egui::pos2(10.0, 20.0)),
        egui::Event::PointerButton { pos: egui::pos2(10.0, 20.0), button: egui::PointerButton::Primary, pressed: true, modifiers: none },
        egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -4.0), modifiers: none, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel },
        egui::Event::WindowFocused(true),
    ];
    let mut lines = vec![header(true)];
    for input in Input::from_raw(&sent, true) {
        let mut v = serde_json::to_value(Event::Input(input)).unwrap();
        v["f"] = 7.into();
        lines.push(v.to_string());
    }
    let got = drain(parse(&(lines.join("\n") + "\n"), "t", false).unwrap());
    assert_eq!(got.len(), 1);
    // the key events carry the physical key, as the script's do; a pointer button carries no modifiers
    assert_eq!(got[0].1, sent);
}
