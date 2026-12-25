//! The checks of a `--keys` script in the headless whole window (DEV-080 to DEV-083): what a passing and a
//! failing `expect`, `absent` and `expect-file` do to the run, and the report of it.

use super::{Options, ShaleApp};
use crate::script::{parse, ScriptRun};
use crate::ui_test_support::Headless;
use std::time::Duration;

struct W {
    app: ShaleApp,
    hl: Headless,
    base: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let base = test_dir::TestDir::new(&format!("script-check-{tag}"));
        let dir = base.join("vault");
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n\nHello\n").unwrap();
        std::fs::write(dir.join("Sub").join("Inner.md"), "# Inner\n").unwrap();
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(dir), view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new(), base };
        w.hl.frames(&mut w.app, 6);
        w.hl.settle(&mut w.app);
        w
    }

    /// Make `keys` the script of this window.
    fn load(&mut self, keys: &str) {
        self.app.script = ScriptRun::new(parse(keys).unwrap().into(), keys);
    }

    /// One frame that takes a step, at frame number `frames` (a real run takes one every sixth frame).
    fn step(&mut self, frames: u32) {
        self.app.frames = frames;
        self.hl.frame_with(&mut self.app, vec![], |app, raw| app.feed_script(raw));
    }

    /// Run `keys` until the script has no step left.
    fn run(&mut self, keys: &str) {
        self.load(keys);
        let mut frames = 30;
        while !self.app.script.steps.is_empty() {
            assert!(frames < 400, "the script did not end: {:?}", self.app.script.steps);
            self.step(frames);
            frames += 6;
        }
    }
}

// spec: DEV-080
#[test]
fn dev_080_a_check_that_holds_passes_and_the_script_goes_on() {
    let mut w = W::new("pass");
    w.run("expect:@Welcome|absent:@No such text anywhere|timeout:3|waitfor:@Welcome|text:x");
    assert_eq!(w.app.script.report.failure(), None);
    assert_eq!(w.app.script.timeout, Duration::from_secs(3));
    let json: serde_json::Value = serde_json::from_str(&w.app.script.report.to_json()).unwrap();
    assert_eq!((json["ok"].as_bool(), json["total"].as_u64(), json["steps"].as_array().map(Vec::len)), (Some(true), Some(5), Some(5)), "{json}");
}

// spec: DEV-080
// spec: DEV-082
#[test]
fn dev_080_a_check_that_does_not_hold_ends_the_run_and_no_later_step_runs() {
    let mut w = W::new("fail");
    w.run("timeout:0|expect:@Welcome|expect:@No such text anywhere|text:never");
    let report = &w.app.script.report;
    let failed = report.failed_step().expect("a failed step");
    assert_eq!((failed.index, failed.step.as_str()), (3, "expect:@No such text anywhere"));
    assert!(report.failure().is_some_and(|m| m.contains("No such text anywhere") && m.contains("not")), "{:?}", report.failure());
    assert!(w.app.script.steps.is_empty(), "the rest of the script is dropped");
    let json: serde_json::Value = serde_json::from_str(&report.to_json()).unwrap();
    assert_eq!((json["ok"].as_bool(), json["steps"].as_array().map(Vec::len)), (Some(false), Some(3)), "the step after the failure never ran: {json}");
    // a wait that is never satisfied fails the same way, instead of waiting for ever
    let mut w = W::new("wait");
    w.run("timeout:0|waitfor:@No such text anywhere");
    assert_eq!(w.app.script.report.failed_step().map(|s| s.index), Some(2));
}

// spec: DEV-080
#[test]
fn dev_080_a_check_waits_for_its_text_within_the_timeout() {
    let mut w = W::new("wait-ok");
    // the text is not there and the timeout is long: the check is held, not failed
    w.load("timeout:30|expect:@No such text anywhere|text:x");
    for frames in [30, 36, 42, 48, 54, 60] {
        w.step(frames);
    }
    assert_eq!(w.app.script.report.failure(), None);
    assert_eq!(w.app.script.steps.len(), 2, "the check is still at the front, the next step has not run");
}

// spec: DEV-081
#[test]
fn dev_081_a_file_check_looks_into_the_vault() {
    let mut w = W::new("files");
    w.run("timeout:0|expect-file:Welcome.md|expect-file:Welcome.md~Hello|expect-file:Sub/Inner.md~# Inner|absent-file:Nope.md|absent-file:Sub/Nope.md");
    assert_eq!(w.app.script.report.failure(), None, "{:?}", w.app.script.report.failure());
    for keys in ["expect-file:Nope.md", "expect-file:Welcome.md~Goodbye", "absent-file:Welcome.md"] {
        let mut w = W::new("files-fail");
        w.run(&format!("timeout:0|{keys}|text:never"));
        assert_eq!(w.app.script.report.failed_step().map(|s| s.index), Some(2), "{keys}");
    }
    // a file that appears while the check waits
    let mut w = W::new("files-late");
    w.load("timeout:30|expect-file:Late.md~ready");
    for frames in [30, 36, 42] {
        w.step(frames);
    }
    assert_eq!(w.app.script.steps.len(), 1, "held while the file is missing");
    std::fs::write(w.base.join("vault").join("Late.md"), "it is ready").unwrap();
    for frames in [48, 54] {
        w.step(frames);
    }
    assert!(w.app.script.steps.is_empty() && w.app.script.report.failure().is_none());
}

// spec: DEV-116
#[test]
fn dev_116_a_pdf_check_looks_at_the_text_of_the_pages() {
    use crate::pdf::write::{Doc, FontKind, Rgba, TextStyle};
    let pdf = |base: &std::path::Path| {
        let mut doc = Doc::new("Test");
        let p = doc.add_page(300.0, 200.0);
        doc.page(p).text(TextStyle::plain(FontKind::Sans, 12.0, Rgba::BLACK), 10.0, 50.0, "Hello pages");
        std::fs::write(base.join("vault").join("Out.pdf"), doc.finish()).unwrap();
    };
    let mut w = W::new("pdf-pass");
    pdf(w.base.path());
    w.run("timeout:0|expect-pdf:Out.pdf~Hello pages|absent-pdf:Out.pdf~Goodbye");
    assert_eq!(w.app.script.report.failure(), None, "{:?}", w.app.script.report.failure());
    for keys in ["expect-pdf:Out.pdf~Goodbye", "absent-pdf:Out.pdf~Hello", "expect-pdf:Nope.pdf~Hello"] {
        let mut w = W::new("pdf-fail");
        pdf(w.base.path());
        w.run(&format!("timeout:0|{keys}|text:never"));
        assert_eq!(w.app.script.report.failed_step().map(|s| s.index), Some(2), "{keys}");
    }
}

// spec: DEV-102
#[test]
fn dev_102_write_config_is_refused_in_a_run_that_does_not_keep_its_file() {
    let t = crate::config::testing::TestConfig::new("script-write-config");
    // an ordinary script run keeps nothing: the step fails the run and the file is not written
    let mut w = W::new("write-config-refused");
    w.run("timeout:0|write-config:toolbar_size = 77|text:never");
    assert_eq!(w.app.script.report.failed_step().map(|s| s.index), Some(2));
    assert!(w.app.script.report.failure().is_some_and(|m| m.contains("SHALE_KEEP_CONFIG=1")), "{:?}", w.app.script.report.failure());
    assert!(!t.file().exists() && w.app.script.steps.is_empty());
    // a run that keeps its file writes it, and the check after it sees the text
    let mut w = W::new("write-config-kept");
    w.app.config_kept = true;
    w.run("timeout:0|write-config:toolbar_size = 77\\n|expect-config:toolbar_size = 77|absent-config:toolbar_size = 78");
    assert_eq!(w.app.script.report.failure(), None);
    assert_eq!(std::fs::read_to_string(t.file()).unwrap(), "toolbar_size = 77\n");
}

// spec: DEV-104
#[test]
fn dev_104_spawn_mcp_is_refused_in_a_run_that_does_not_listen() {
    // no hand-over socket in this window (it is the SHALE_SCRIPT_INSTANCE=1 run that has one): nothing is started
    let mut w = W::new("spawn-refused");
    assert!(w.app.handover.is_none());
    w.run("timeout:0|spawn-mcp:{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}|text:never");
    assert_eq!(w.app.script.report.failed_step().map(|s| s.index), Some(2));
    assert!(w.app.script.report.failure().is_some_and(|m| m.contains("SHALE_SCRIPT_INSTANCE=1")), "{:?}", w.app.script.report.failure());
}

// spec: DEV-105
#[test]
fn dev_105_a_server_step_asks_the_runner_and_holds_the_script_until_it_answers() {
    // a window that no runner serves: the step fails the run, naming the variable, and nothing after it runs
    let mut w = W::new("server-refused");
    w.run("timeout:0|server:go|text:never");
    assert_eq!(w.app.script.report.failed_step().map(|s| s.index), Some(2));
    assert!(w.app.script.report.failure().is_some_and(|m| m.contains("SHALE_UI_SERVER_DIR")), "{:?}", w.app.script.report.failure());
    // with a folder: the request is written, the script waits, and goes on when the runner has written its answer
    let mut w = W::new("server-answered");
    let dir = w.base.join("server");
    std::fs::create_dir_all(&dir).unwrap();
    w.load("timeout:30|server:go|text:after");
    w.app.script.server.dir = Some(dir.clone());
    let mut frames = 30;
    for _ in 0..4 {
        w.step(frames);
        frames += 6;
    }
    assert_eq!(std::fs::read_to_string(dir.join("1.req")).unwrap(), "go\n");
    assert_eq!(w.app.script.steps.len(), 2, "the wait is at the front, the text step behind it");
    std::fs::write(dir.join("1.done"), "ok\n").unwrap();
    while !w.app.script.steps.is_empty() {
        assert!(frames < 200, "the script did not go on: {:?}", w.app.script.steps);
        w.step(frames);
        frames += 6;
    }
    assert_eq!(w.app.script.report.failure(), None);
    // a failure of the command ends the run with the runner's text, and the next step does not run
    let mut w = W::new("server-failed");
    let dir = w.base.join("server");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("1.done"), "failed (exit 1)\nno event titled x\n").unwrap();
    w.load("timeout:30|server:go|text:never");
    w.app.script.server.dir = Some(dir);
    let mut frames = 30;
    while !w.app.script.steps.is_empty() {
        assert!(frames < 400, "the script did not end: {:?}", w.app.script.steps);
        w.step(frames);
        frames += 6;
    }
    assert!(w.app.script.report.failure().is_some_and(|m| m.contains("server command go failed") && m.contains("no event titled x")), "{:?}", w.app.script.report.failure());
    assert_eq!(w.app.script.report.failed_step().map(|s| s.index), Some(2));
}

// spec: DEV-083
#[test]
fn dev_083_the_report_is_written_to_the_result_file_also_after_a_failure() {
    let mut w = W::new("result");
    let result = w.base.join("out").join("result.json");
    w.app.shot.result = Some(result.clone());
    w.run("timeout:0|expect:@No such text anywhere");
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&result).unwrap()).unwrap();
    assert_eq!((json["version"].as_u64(), json["ok"].as_bool(), json["total"].as_u64()), (Some(1), Some(false), Some(2)), "{json}");
    assert!(json["failure"].as_str().is_some_and(|m| m.contains("No such text anywhere")), "{json}");
    assert_eq!(json["steps"][1]["step"], "expect:@No such text anywhere");
    assert_eq!(json["steps"][1]["ok"], false);
    assert_eq!(json["steps"][0]["index"], 1);
}

// spec: DEV-080
#[test]
fn dev_080_a_window_that_runs_a_script_asks_for_the_next_frame_until_no_step_is_left() {
    // a normal window with `--keys` (no picture) is drawn only when something asks for a frame: without the request it stays at the first frames, and a
    // script that starts at frame 30 never starts (the scenarios of the fence, DATA-029, CRASH-007)
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let mut w = W::new("repaint");
    // how often the hook of the window asks for a frame, counted by the context's own callback
    let asked = |w: &mut W| {
        let hits = Arc::new(AtomicUsize::new(0));
        let ctx = eframe::egui::Context::default();
        let seen = hits.clone();
        ctx.set_request_repaint_callback(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        eframe::App::raw_input_hook(&mut w.app, &ctx, &mut eframe::egui::RawInput::default());
        hits.load(Ordering::SeqCst)
    };
    w.load("key:Tab|text:x");
    let with_steps = asked(&mut w);
    w.app.script.steps.clear();
    let without = asked(&mut w);
    assert!(with_steps > without, "a step is left: the next frame is asked for ({with_steps} against {without} with no step left)");
}

// spec: DEV-082
#[test]
fn dev_082_a_label_that_is_not_drawn_fails_the_run_with_its_report_and_exit_code_3() {
    let mut w = W::new("label");
    let result = w.base.join("out").join("result.json");
    w.app.shot.result = Some(result.clone());
    w.run("expect:@Welcome|click:@No such button|text:x");
    assert_eq!(w.app.script.report.failed_step().map(|s| s.index), Some(2));
    assert_eq!(w.app.script.exit_code, 3);
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&result).unwrap()).unwrap();
    assert_eq!(json["failure"].as_str(), Some("no text \"No such button\" (number 1) in the window"), "{json}");
}

// spec: DEV-142
#[test]
fn dev_142_in_a_picture_run_the_window_has_the_part_above_the_strip() {
    use eframe::App as _;
    let mut w = W::new("strip");
    let full = eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(1920.0, 1080.0));
    let hook = |w: &mut W| {
        let ctx = eframe::egui::Context::default();
        let mut raw = eframe::egui::RawInput { screen_rect: Some(full), ..Default::default() };
        w.app.raw_input_hook(&ctx, &mut raw);
        raw.screen_rect.unwrap()
    };
    w.load("say:Hello");
    assert_eq!(hook(&mut w), full, "a window that makes no picture keeps all of itself");
    w.app.shot.path = Some(w.base.join("clip.webm"));
    w.load("text:x");
    assert_eq!(hook(&mut w), full, "no caption, no strip");
    w.load("say:Hello|say:");
    let above = hook(&mut w);
    assert_eq!((above.width(), above.height()), (1920.0, 1080.0 - crate::script::pace::strip_height(1080.0)));
    assert_eq!(hook(&mut w), above, "and it stays, also after the caption is gone");
}
