//! The pacing of a `--keys` script in the headless whole window (DEV-140 to DEV-143): which frame takes a step, how many
//! events typing and gliding give, counted in frames of the app and never in time (DEV-130).

use super::{Options, ShaleApp};
use crate::script::{parse, ScriptRun};
use crate::ui_test_support::Headless;
use eframe::egui;

struct W {
    app: ShaleApp,
    hl: Headless,
    _base: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, keys: &str) -> W {
        let base = test_dir::TestDir::new(&format!("script-pace-{tag}"));
        let dir = base.join("vault");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n\nHello\n").unwrap();
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(dir), view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new(), _base: base };
        w.hl.frames(&mut w.app, 6);
        w.hl.settle(&mut w.app);
        w.app.script = ScriptRun::new(parse(keys).unwrap().into(), keys);
        w
    }

    /// The events the script gave to each of the frames `from..to`, like a real run counts them.
    fn run(&mut self, from: u32, to: u32) -> Vec<(u32, Vec<egui::Event>)> {
        (from..to)
            .map(|f| {
                let mut given = vec![];
                self.app.frames = f;
                self.hl.frame_with(&mut self.app, vec![], |app, raw| {
                    app.feed_script(raw);
                    given = raw.events.clone();
                });
                (f, given)
            })
            .collect()
    }
}

fn texts(frames: &[(u32, Vec<egui::Event>)]) -> Vec<(u32, String)> {
    frames.iter().flat_map(|(f, evs)| evs.iter().filter_map(move |e| if let egui::Event::Text(t) = e { Some((*f, t.clone())) } else { None })).collect()
}

fn moves(frames: &[(u32, Vec<egui::Event>)]) -> Vec<(u32, egui::Pos2)> {
    frames.iter().flat_map(|(f, evs)| evs.iter().filter_map(move |e| if let egui::Event::PointerMoved(p) = e { Some((*f, *p)) } else { None })).collect()
}

// spec: DEV-140
#[test]
fn dev_140_a_script_without_pace_takes_a_step_every_sixth_frame_from_frame_30() {
    let mut w = W::new("default", "text:a|text:b|text:c");
    let got = texts(&w.run(0, 60));
    assert_eq!(got, vec![(30, "a".into()), (36, "b".into()), (42, "c".into())]);
}

// spec: DEV-140
#[test]
fn dev_140_pace_step_sets_the_frames_between_steps() {
    let mut w = W::new("step", "pace:step=15|text:a|text:b|pace:step=6|text:c");
    let got = texts(&w.run(0, 120));
    // `pace:step=15` is taken at 30; the next steps are due at the multiples of 15; `pace:step=6` is taken at 75 and `c` at the next sixth frame
    assert_eq!(got, vec![(45, "a".into()), (60, "b".into()), (78, "c".into())]);
}

// spec: DEV-141
#[test]
fn dev_141_a_type_step_gives_one_text_event_per_character_every_pace_type_frames_and_the_script_waits_for_it() {
    let mut w = W::new("type", "type:abc|text:Z|pace:type=7|type:de");
    let got = texts(&w.run(0, 120));
    // a at 30, b at 33, c at 36; the step after waits for the typing and is due at 42; then `pace:type=7` at 48, `type:de` at 54: d at 54, e at 61
    assert_eq!(got, vec![(30, "a".into()), (33, "b".into()), (36, "c".into()), (42, "Z".into()), (54, "d".into()), (61, "e".into())]);
    assert!(w.app.script.finished());
}

// spec: DEV-141
#[test]
fn dev_141_the_script_is_not_finished_while_it_still_types() {
    let mut w = W::new("typing", "type:abcdef");
    w.run(0, 34);
    assert!(w.app.script.steps.is_empty() && !w.app.script.finished(), "no step is left, but the typing goes on");
    w.run(34, 60);
    assert!(w.app.script.finished());
}

// spec: DEV-141
#[test]
fn dev_141_the_report_counts_a_type_step_once() {
    let mut w = W::new("report", "type:abc|text:Z");
    w.run(0, 80);
    let json: serde_json::Value = serde_json::from_str(&w.app.script.report.to_json()).unwrap();
    assert_eq!(json["steps"].as_array().map(Vec::len), Some(2), "{json}");
}

// spec: DEV-143
#[test]
fn dev_143_with_the_pointer_on_a_move_glides_one_event_per_frame_and_the_step_acts_after_it() {
    let mut w = W::new("glide", "pointer:on|move:100,100|click:300,100|pointer:off|move:500,100");
    let got = w.run(0, 120);
    let m = moves(&got);
    // the first place is jumped to (frame 36); the click at 42 glides during frames 42..=49 (pace:glide default 8) and acts at 54
    assert_eq!(m[0], (36, egui::pos2(100.0, 100.0)));
    let glide: Vec<&(u32, egui::Pos2)> = m.iter().filter(|(f, _)| (42..54).contains(f)).collect();
    assert_eq!(glide.iter().map(|(f, _)| *f).collect::<Vec<_>>(), (42..50).collect::<Vec<_>>());
    assert!(glide.windows(2).all(|w| w[0].1.x < w[1].1.x) && glide[0].1.x > 100.0 && glide[7].1 == egui::pos2(300.0, 100.0));
    let pressed_at: Vec<u32> = got.iter().filter(|(_, evs)| evs.iter().any(|e| matches!(e, egui::Event::PointerButton { pressed: true, .. }))).map(|(f, _)| *f).collect();
    assert_eq!(pressed_at, vec![54], "the click comes after the glide");
    // with the pointer off the pointer jumps again: one event at the step
    let last: Vec<u32> = m.iter().filter(|(_, p)| p.x == 500.0).map(|(f, _)| *f).collect();
    assert_eq!(last, vec![66]);
    // a glide is not a step of its own
    let json: serde_json::Value = serde_json::from_str(&w.app.script.report.to_json()).unwrap();
    assert_eq!(json["steps"].as_array().map(Vec::len), Some(5), "{json}");
}

// spec: DEV-143
#[test]
fn dev_143_pace_glide_sets_the_frames_of_a_glide_and_zero_jumps() {
    let mut w = W::new("glide-pace", "pointer:on|pace:glide=3|move:100,100|move:200,100|pace:glide=0|move:300,100");
    let m = moves(&w.run(0, 120));
    // `pace:glide=3` at 36, the jump to the first place at 42, a glide of 3 frames from 48 and the step at 54, `pace:glide=0` at 60, a jump at 66
    assert_eq!(m.iter().map(|(f, _)| *f).collect::<Vec<_>>(), vec![42, 48, 49, 50, 54, 66]);
}

// spec: DEV-142
#[test]
fn dev_142_say_shows_a_caption_until_the_next_say() {
    let mut w = W::new("say", "say:Open a link|wait:3|say:|text:x");
    w.run(0, 31);
    assert_eq!(w.app.script.pace.caption.as_deref(), Some("Open a link"));
    w.run(31, 120);
    assert_eq!(w.app.script.pace.caption, None);
}
