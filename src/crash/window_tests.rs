//! The crash window (CRASH-004 to CRASH-006, CRASH-008): its content and its buttons, drawn in a plain egui context with real pointer events, and what a window that
//! cannot open does. The actions outside the window are a fake that notes what was asked.

use super::window::{fail, Action, CrashWindow, Outside};
use crate::crash_report::{self, Parts, Report};
use eframe::egui::{self, Event, PointerButton, Pos2, Rect, Vec2};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// What the buttons did, and whether the restart is to fail.
#[derive(Default)]
struct Fake {
    restarts: Vec<bool>,
    crashed_started: Vec<Option<u64>>,
    folders: Vec<PathBuf>,
    copied: Vec<String>,
    fail_restart: bool,
}

impl Outside for Fake {
    fn restart(&mut self, without_tabs: bool, crashed_started: Option<u64>) -> Result<(), String> {
        self.restarts.push(without_tabs);
        self.crashed_started.push(crashed_started);
        if self.fail_restart {
            Err("no program".to_string())
        } else {
            Ok(())
        }
    }

    fn open_folder(&mut self, folder: &Path) -> Result<(), String> {
        self.folders.push(folder.to_path_buf());
        Ok(())
    }

    fn copy(&mut self, text: String) {
        self.copied.push(text);
    }
}

/// A window of 640 x 700 points with a clock that moves on by itself.
struct Screen {
    ctx: egui::Context,
    t: f64,
}

fn collect(shape: &egui::Shape, out: &mut Vec<(String, Pos2)>) {
    match shape {
        egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.pos)),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
        _ => {}
    }
}

impl Screen {
    fn new() -> Screen {
        Screen { ctx: egui::Context::default(), t: 0.0 }
    }

    /// One frame with these events: what the window asked for and every text it drew with its place.
    fn frame(&mut self, window: &mut CrashWindow, events: Vec<Event>) -> (Option<Action>, Vec<(String, Pos2)>) {
        self.t += 0.05;
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 700.0))), time: Some(self.t), events, ..Default::default() };
        let mut action = None;
        let mut out = self.ctx.run_ui(raw, |ui| action = window.show(ui));
        // no painter takes the textures of the frame
        out.textures_delta.clear();
        let mut texts = vec![];
        out.shapes.iter().for_each(|c| collect(&c.shape, &mut texts));
        (action, texts)
    }

    fn texts(&mut self, window: &mut CrashWindow) -> Vec<String> {
        self.frame(window, vec![]);
        self.frame(window, vec![]).1.into_iter().map(|(t, _)| t).collect()
    }

    /// Click the drawn text `label` and say what the window asked for.
    fn click(&mut self, window: &mut CrashWindow, label: &str) -> Option<Action> {
        self.frame(window, vec![]);
        let (_, at) = self.frame(window, vec![]).1.into_iter().find(|(t, _)| t == label).unwrap_or_else(|| panic!("no text {label:?} is drawn"));
        let p = at + Vec2::new(4.0, 4.0);
        let button = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        self.frame(window, vec![Event::PointerMoved(p)]);
        self.frame(window, vec![button(true)]);
        self.frame(window, vec![button(false)]).0
    }
}

fn report(started: u64, crashed: u64, message: &str) -> Report {
    Report::new(&Parts { version: "0.9.0", build: "b123", started, crashed, place: "src/app.rs:10:5", view: "calendar", facts: "{}", message }, None)
}

/// A window on a report that was written to a folder of its own.
fn window_on(tag: &str, reports: &[Report]) -> (test_dir::TestDir, PathBuf, CrashWindow) {
    let tmp = test_dir::TestDir::new(tag);
    let dir = tmp.join("crashes");
    let files: Vec<PathBuf> = reports.iter().map(|r| crash_report::write(&dir, r).unwrap()).collect();
    let window = CrashWindow::open(&dir, files.last().unwrap());
    (tmp, dir, window)
}

// spec: CRASH-005
#[test]
fn crash_005_the_window_says_what_happened_what_was_open_the_version_the_report_and_how_much_can_be_missing() {
    let (_tmp, dir, mut window) = window_on("crash-window-content", &[report(100, 130, "index out of bounds")]);
    let texts = Screen::new().texts(&mut window);
    let has = |needle: &str| texts.iter().any(|t| t.contains(needle));
    assert!(has("Shale crashed"), "{texts:?}");
    assert!(has("What was open: calendar"), "{texts:?}");
    assert!(has("Where in the program: src/app.rs:10:5"), "{texts:?}");
    assert!(has("Shale 0.9.0 (build b123)"), "{texts:?}");
    assert!(has(&crash_report::list(&dir)[0].display().to_string()), "where the report is: {texts:?}");
    assert!(has("at the latest 5 seconds after the first change that is not saved yet"), "how much text can be missing: {texts:?}");
    assert!(has("The message of the program (it can hold text of your notes)"), "the message has a part of its own: {texts:?}");
    assert!(has("index out of bounds"), "{texts:?}");
    for button in ["Start again", "Copy report", "Open folder", "Close"] {
        assert!(texts.iter().any(|t| t == button), "the button {button}: {texts:?}");
    }
}

// spec: CRASH-005, CRASH-007
#[test]
fn crash_005_every_button_does_what_it_says() {
    let (_tmp, dir, mut window) = window_on("crash-window-buttons", &[report(100, 130, "boom")]);
    let mut screen = Screen::new();
    let mut fake = Fake::default();
    // Start again: starts Shale and closes the window
    let asked = screen.click(&mut window, "Start again");
    assert_eq!(asked, Some(Action::StartAgain));
    assert!(window.apply(asked.unwrap(), &mut fake));
    assert_eq!(fake.restarts, [false]);
    assert_eq!(fake.crashed_started, [Some(100)], "the restart is told which run crashed: the start of its report");
    // Copy report: puts the report on the clipboard and keeps the window; it says so
    let asked = screen.click(&mut window, "Copy report");
    assert_eq!(asked, Some(Action::Copy));
    assert!(!window.apply(asked.unwrap(), &mut fake));
    assert_eq!(fake.copied.len(), 1);
    assert!(fake.copied[0].contains("place: src/app.rs:10:5") && fake.copied[0].contains("version: 0.9.0"), "{}", fake.copied[0]);
    assert!(screen.texts(&mut window).contains(&"The report is copied.".to_string()));
    // Open folder: the folder of the reports
    let asked = screen.click(&mut window, "Open folder");
    assert_eq!(asked, Some(Action::OpenFolder));
    assert!(!window.apply(asked.unwrap(), &mut fake));
    assert_eq!(fake.folders, [dir]);
    // Close: closes, starts nothing
    let asked = screen.click(&mut window, "Close");
    assert_eq!(asked, Some(Action::Close));
    assert!(window.apply(asked.unwrap(), &mut fake));
    assert_eq!(fake.restarts, [false], "nothing was started by Close");
    // a start that fails keeps the window and says why
    fake.fail_restart = true;
    assert!(!window.apply(Action::StartAgain, &mut fake));
    assert!(screen.texts(&mut window).contains(&"Shale could not be started again: no program".to_string()));
}

// spec: CRASH-004
#[test]
fn crash_004_copy_report_leaves_out_the_program_s_message_until_it_is_ticked() {
    let (_tmp, _dir, mut window) = window_on("crash-window-copy", &[report(100, 130, "TEXT OF A NOTE: hunter2")]);
    let mut screen = Screen::new();
    let tick = "Also copy the program's message, it can contain text of your notes";
    assert!(screen.texts(&mut window).iter().any(|t| t == tick), "the tick is there");
    let plain = window.copy_text();
    assert!(!plain.contains("hunter2") && plain.contains("place: src/app.rs:10:5") && plain.contains(r#"facts: {}"#), "{plain}");
    // the window shows the message, the copy does not have it
    let mut fake = Fake::default();
    window.apply(Action::Copy, &mut fake);
    assert!(!fake.copied[0].contains("hunter2"));
    // ticked: the copy has it, in the part of its own
    screen.click(&mut window, tick);
    let full = window.copy_text();
    assert!(full.contains("TEXT OF A NOTE: hunter2") && full.contains("the program's own message (it can hold text of your notes)"), "{full}");
    // and unticked again
    screen.click(&mut window, tick);
    assert!(!window.copy_text().contains("hunter2"));
}

// spec: CRASH-008
#[test]
fn crash_008_the_button_without_tabs_is_offered_only_after_a_repeat() {
    let button = "Start without the open tabs";
    let mut screen = Screen::new();
    // one crash: no button
    let (_tmp, _dir, mut single) = window_on("crash-window-single", &[report(1_000, 1_060, "first")]);
    assert!(!single.offers_without_tabs() && !screen.texts(&mut single).iter().any(|t| t == button));
    // the restart came 20 s after it and crashed 90 s after its own start: the button, and the sentence that says why
    let (_tmp, _dir, mut repeat) = window_on("crash-window-repeat", &[report(1_000, 1_060, "first"), report(1_080, 1_170, "second")]);
    assert!(repeat.offers_without_tabs());
    let texts = screen.texts(&mut repeat);
    assert!(texts.iter().any(|t| t == button), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("Shale crashed again soon after it started")), "{texts:?}");
    // pressed, it asks for the start without tabs and not for the plain one
    let asked = screen.click(&mut repeat, button);
    assert_eq!(asked, Some(Action::StartWithoutTabs));
    let mut fake = Fake::default();
    assert!(repeat.apply(asked.unwrap(), &mut fake));
    assert_eq!(fake.restarts, [true]);
    // a second crash long after the first one is no repeat
    let (_tmp, _dir, late) = window_on("crash-window-late", &[report(1_000, 1_060, "first"), report(5_000, 5_030, "second")]);
    assert!(!late.offers_without_tabs());
}

// spec: CRASH-005
#[test]
fn crash_005_the_message_is_drawn_as_plain_text() {
    let markup = "<b>bold</b> **star** [link](http://example.com/x) `code` # heading";
    let (_tmp, _dir, mut window) = window_on("crash-window-plain", &[report(100, 130, markup)]);
    let texts = Screen::new().texts(&mut window);
    assert!(texts.iter().any(|t| t == markup), "the message is drawn exactly as it was written, not as markup: {texts:?}");
}

// spec: CRASH-005
#[test]
fn crash_005_a_report_that_cannot_be_read_still_gets_a_window() {
    let tmp = test_dir::TestDir::new("crash-window-unreadable");
    let dir = tmp.join("crashes");
    let name = format!("crash-{:012}-1.txt", 500);
    crate::fsutil::ensure_private_dir(&dir).unwrap();
    crate::fsutil::write_atomic(&dir.join(&name), b"this is not a report").unwrap();
    let mut window = CrashWindow::open(&dir, &dir.join(&name));
    let mut screen = Screen::new();
    let texts = screen.texts(&mut window);
    assert!(texts.iter().any(|t| t.starts_with("The report could not be read:")), "{texts:?}");
    for button in ["Start again", "Copy report", "Open folder", "Close"] {
        assert!(texts.iter().any(|t| t == button), "the button {button}: {texts:?}");
    }
    assert!(window.copy_text().contains("could not be read"));
    // a file that is not in the folder of reports is not read either
    let elsewhere = tmp.join(&name);
    crate::fsutil::write_atomic(&elsewhere, report(1, 2, "x").to_text().as_bytes()).unwrap();
    let mut window = CrashWindow::open(&dir, &elsewhere);
    assert!(screen.texts(&mut window).iter().any(|t| t.contains("not in the folder of crash reports")));
    // "Start again" of such a window names no run that crashed (the start then says `--after-crash unknown`, CRASH-007)
    let mut fake = Fake::default();
    assert!(window.apply(Action::StartAgain, &mut fake));
    assert_eq!(fake.crashed_started, [None]);
}

// spec: CRASH-006
#[test]
fn crash_006_a_window_that_cannot_open_only_tells_and_leaves_the_mark_of_the_report() {
    let secret = "TEXT OF A NOTE: hunter2";
    let tmp = test_dir::TestDir::new("crash-window-fail");
    let dir = tmp.join("crashes");
    let file = crash_report::write_unseen(&dir, &report(100, 130, secret)).unwrap();
    let told: RefCell<Vec<[String; 3]>> = RefCell::new(vec![]);
    let tell = |title: &str, body: &str, details: &str| told.borrow_mut().push([title.to_string(), body.to_string(), details.to_string()]);
    let code = fail(&file, "Failure { cause: Graphics }", &tell);
    assert_eq!(code, crate::window_error::EXIT_CODE, "the program ends with the exit code of a window that cannot open");
    assert_eq!(crash_report::unseen(&dir), vec![file.clone()], "the mark the crash wrote stays: the next start of the normal window shows the report");
    let told = told.into_inner();
    assert_eq!(told.len(), 1, "one text, to stderr and the desktop together");
    assert_eq!(told[0][0], "Shale crashed");
    assert!(told[0][1].contains(&file.display().to_string()), "it says where the report is: {}", told[0][1]);
    assert!(!told.iter().flatten().any(|t| t.contains("hunter2")), "the program's message is not told on the desktop");
}

// spec: CRASH-006
#[test]
fn crash_006_a_window_that_never_draws_leaves_the_mark_and_one_that_draws_removes_it() {
    let tmp = test_dir::TestDir::new("crash-window-mark");
    let dir = tmp.join("crashes");
    let file = crash_report::write_unseen(&dir, &report(100, 130, "boom")).unwrap();
    assert_eq!(crash_report::unseen(&dir), vec![file.clone()], "a crash writes the report as one that was not shown");
    // a window that is made and never draws (the driver killed it before the first frame): the mark stays
    let mut window = CrashWindow::open(&dir, &file);
    assert_eq!(crash_report::unseen(&dir), vec![file.clone()]);
    // the first frame is not proof that it was painted; the second one is
    let mut screen = Screen::new();
    screen.frame(&mut window, vec![]);
    assert_eq!(crash_report::unseen(&dir), vec![file.clone()], "after the first frame the mark is still there");
    screen.frame(&mut window, vec![]);
    assert!(crash_report::unseen(&dir).is_empty(), "a window that has drawn removes it");
    assert!(file.exists(), "the report stays");
    // only a report inside the folder loses its mark: a file that the start named from outside does not, and nothing is made or removed beside it
    let outside = tmp.join(file.file_name().unwrap());
    crate::fsutil::write_atomic(&outside, report(1, 2, "x").to_text().as_bytes()).unwrap();
    crash_report::mark_unseen(&outside).unwrap();
    let mut stranger = CrashWindow::open(&dir, &outside);
    for _ in 0..3 {
        screen.frame(&mut stranger, vec![]);
    }
    assert!(outside.with_extension("unseen").exists(), "a report outside the folder keeps the mark that is beside it");
}

// spec: CRASH-006
#[test]
fn crash_006_the_code_of_the_window_never_starts_a_crash_window() {
    let code: String = include_str!("window.rs").lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    for forbidden in ["start_window", "crash::install", "guard(", "guard_in(", "border(", "Reported", "set_hook", "Crashed"] {
        assert!(!code.contains(forbidden), "window.rs names `{forbidden}`: the crash window must have no way to start a crash window");
    }
    // the one start of a crash window: main.rs, after a panic of the normal window; the module of the hook gets the way to start it as an argument
    let main = include_str!("../main.rs").split("\nmod tests {").next().unwrap().to_string();
    assert_eq!(main.matches("start_window").count(), 2, "only `main` names the start of the crash window: to install the hook and to end a crash");
    let module: String = include_str!("mod.rs").lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    assert!(!module.contains("start_window"));
}

// spec: CRASH-006
#[test]
fn crash_006_a_discarded_pass_of_the_first_frame_does_not_count_as_a_frame_that_was_painted() {
    let tmp = test_dir::TestDir::new("crash-window-discard");
    let dir = tmp.join("crashes");
    let file = crash_report::write_unseen(&dir, &report(100, 130, "boom")).unwrap();
    let mut window = CrashWindow::open(&dir, &file);
    let ctx = egui::Context::default();
    let mut time = 0.0;
    // one frame; `discard` asks for a second pass in it: the ui runs twice in one `run_ui`. The number of times the ui ran.
    let mut frame = |window: &mut CrashWindow, discard: bool| {
        time += 0.05;
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 700.0))), time: Some(time), ..Default::default() };
        let mut runs = 0;
        // no painter takes the frame: the test counts the passes
        let mut out = ctx.run_ui(raw, |ui| {
            runs += 1;
            window.show(ui);
            if discard && runs == 1 {
                ui.ctx().request_discard("a test asks for a second pass");
            }
        });
        out.textures_delta.clear();
        runs
    };
    assert_eq!(frame(&mut window, true), 2, "the ui of the first frame ran twice");
    assert_eq!(crash_report::unseen(&dir), vec![file.clone()], "nothing was painted yet: the mark stays");
    assert_eq!(frame(&mut window, false), 1);
    assert!(crash_report::unseen(&dir).is_empty(), "the next frame proves it: the mark is removed");
}
