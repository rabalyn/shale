//! The event log in the whole window (DEV-131 to DEV-137): the facts of a run, the log of a script run, the secret frames and
//! the setting `input_log`.

use super::{Options, ShaleApp};
use crate::diag::tests::{hostile_config, PERSONAL};
use crate::events::tests::Buf;
use crate::events::Owner;
use crate::script::{parse, ScriptRun};
use crate::ui_test_support::Headless;
use eframe::egui;

struct W {
    app: ShaleApp,
    hl: Headless,
    log: Buf,
    base: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, content: bool) -> W {
        let base = test_dir::TestDir::new(&format!("events-{tag}"));
        let dir = base.join("vault");
        std::fs::create_dir_all(dir.join("Private Clients")).unwrap();
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n\nHello\n").unwrap();
        std::fs::write(dir.join("Private Clients").join("Quarterly layoffs plan.md"), "# Plan\n\nsalary of Ada is 123456\n").unwrap();
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(dir), view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new_held(), log: Buf::default(), base };
        w.app.events.start(Box::new(w.log.clone()), Owner::Script, content, true);
        w.hl.frames(&mut w.app, 6);
        w.hl.settle(&mut w.app);
        w
    }

    /// One frame as the window runs it: the event log at its start, with `events` as the input.
    fn frame(&mut self, events: Vec<egui::Event>) {
        let ctx = self.hl.ctx().clone();
        self.hl.frame_with(&mut self.app, events, move |app, raw| app.events_frame(&ctx, raw));
    }

    fn run_script(&mut self, keys: &str) {
        self.app.script = ScriptRun::new(parse(keys).unwrap().into(), keys);
        let ctx = self.hl.ctx().clone();
        let mut frames = 30;
        while !self.app.script.steps.is_empty() {
            assert!(frames < 400, "the script did not end");
            self.app.frames = frames;
            let ctx = ctx.clone();
            self.hl.frame_with(&mut self.app, vec![], move |app, raw| {
                app.feed_script(raw);
                app.events_frame(&ctx, raw);
            });
            frames += 6;
        }
        self.frame(vec![]);
    }
}

// spec: DEV-131
#[test]
fn dev_131_the_facts_of_a_window_with_personal_data_hold_none_of_it() {
    let mut w = W::new("facts", false);
    w.app.open(std::path::Path::new("Private Clients/Quarterly layoffs plan.md"), false);
    w.app.toast("Saved the layoffs plan of Ada");
    w.frame(vec![]);
    w.app.cfg = hostile_config();
    let meta = w.app.run_facts(w.hl.ctx());
    let json = serde_json::to_string(&meta).unwrap();
    let vault_root = w.base.join("vault").to_string_lossy().into_owned();
    for needle in PERSONAL.into_iter().chain(["Private Clients", "salary of Ada", "123456", "Ada", vault_root.as_str(), "Welcome"]) {
        assert!(!json.contains(needle), "{needle} in the facts: {json}");
    }
    // the vault is a size class, the open view a kind, and the differing settings are named
    assert_eq!((meta.vault, meta.view.as_str()), ("under 100 notes", "note"));
    assert_eq!(meta.settings.get("mail_sync_minutes").and_then(serde_json::Value::as_u64), Some(7));
}

// spec: DEV-133, DEV-134
#[test]
fn dev_133_a_script_run_logs_its_steps_checks_input_and_what_the_window_did() {
    let mut w = W::new("script", false);
    w.run_script("key:Tab|text:Layoffs secret|key:Escape|expect:@Welcome|timeout:0|expect:@No such text anywhere");
    let lines = w.log.lines();
    let all = w.log.text();
    assert!(lines[0].contains("\"format\":\"shale-events\"") && lines[0].contains("\"clock\":\"fake\""), "{}", lines[0]);
    for line in &lines {
        serde_json::from_str::<serde_json::Value>(line).unwrap_or_else(|e| panic!("{line}: {e}"));
    }
    let has = |needle: &str| lines.iter().any(|l| l.contains(needle));
    assert!(has(r#""kind":"step","index":1,"step":"key:Tab""#) && has(r#""kind":"step","index":2,"step":"text:","len":14"#), "{all}");
    assert!(has(r#""kind":"input","what":"key","key":"Tab","mods":"","pressed":true"#) && has(r#""kind":"input","what":"text","len":14}"#), "{all}");
    assert!(has(r#""kind":"check","index":4,"ok":true"#) && has(r#""kind":"check","index":6,"ok":false}"#), "{all}");
    assert!(lines.iter().any(|l| l.contains(r#""kind":"ui""#)), "the window told what it showed: {all}");
    assert!(!all.contains("Layoffs secret") && !all.contains("\"message\""), "typed text and what a check says are content: {all}");
}

// spec: DEV-134, DEV-135
#[test]
fn dev_134_views_notes_toasts_and_dialogs_are_told_by_kind_and_a_note_by_its_hash() {
    let mut w = W::new("ui", false);
    w.app.open(std::path::Path::new("Private Clients/Quarterly layoffs plan.md"), false);
    w.app.toast("Saved the layoffs plan of Ada");
    w.app.open_settings(super::SettingsTab::Help);
    w.frame(vec![]);
    w.frame(vec![]);
    let all = w.log.text();
    for needle in ["\"kind\":\"ui\",\"what\":\"view\",\"view\":\"note\"", "\"what\":\"toast\"}", "\"what\":\"modal\",\"id\":\"settings\",\"open\":true", "\"kind\":\"state\",\"what\":\"note_opened\",\"note\":\"#"] {
        assert!(all.contains(needle), "{needle} in {all}");
    }
    for secret in ["Quarterly", "layoffs", "Ada", "Private"] {
        assert!(!all.contains(secret), "{secret} in a run without content: {all}");
    }
    // a run with content tells the path and the toast
    let mut c = W::new("ui-content", true);
    c.app.open(std::path::Path::new("Private Clients/Quarterly layoffs plan.md"), false);
    c.app.toast("Saved the layoffs plan of Ada");
    c.frame(vec![]);
    let all = c.log.text();
    assert!(all.contains("\"note\":\"Private Clients/Quarterly layoffs plan.md\"") && all.contains("\"text\":\"Saved the layoffs plan of Ada\""), "{all}");
}

// spec: SEC-009, DEV-136
#[test]
fn nothing_typed_or_pasted_into_a_password_field_is_recorded() {
    let mut w = W::new("secret", true);
    let typed = |s: &str| {
        vec![
            egui::Event::Key { key: egui::Key::H, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
            egui::Event::Text(s.into()),
            egui::Event::Paste(s.into()),
            egui::Event::Ime(egui::ImeEvent::Commit(s.into())),
        ]
    };
    // a normal field is recorded (so the checks below are not vacuous)
    w.frame(typed("visible-text"));
    assert!(w.log.text().contains("visible-text"));
    // while a password field is on screen, nothing of it is
    let ctx = egui::Context::default();
    let mut pw = crate::secret::Secret::default();
    let mut show = || {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                crate::secrets::password_edit(ui, &mut pw, "", 200.0);
            });
        });
        // no renderer here: drop the font texture upload on purpose (debug builds assert)
        out.textures_delta.clear();
    };
    show();
    w.frame(typed("hunter2-secret"));
    show();
    w.frame(typed("pasted-secret"));
    let all = w.log.text();
    assert_eq!(all.matches("\"key\":\"H\"").count(), 1, "not even key names while the field is shown: {all}");
    assert!(!all.contains("hunter2") && !all.contains("pasted-secret"), "{all}");
    assert_eq!(all.matches("\"kind\":\"secret\"").count(), 2, "one marker for each frame of secret input: {all}");
    // a few frames after the field is gone, recording goes on
    for _ in 0..4 {
        w.frame(vec![]);
    }
    w.frame(typed("visible-again"));
    assert!(w.log.text().contains("visible-again"));
}

// spec: DEV-137, USE-016
#[test]
fn dev_137_the_setting_input_log_writes_the_event_log_without_content_and_off_stops_it() {
    let mut w = W::new("input-log", true);
    w.app.events.stop();
    let dir = test_dir::TestDir::new("events-input-log-file");
    let log = dir.join("input-events.jsonl");
    crate::config::INPUT_LOG_TEST_PATH.with(|c| *c.borrow_mut() = Some(log.clone()));
    // the recording of older versions held typed text: it goes, a neighbour with a similar name stays
    let old = dir.join("input-debug.log");
    let near = dir.join("input-debug.log.1");
    std::fs::write(&near, "x").unwrap();
    std::fs::write(&old, "text \"old secret\"").unwrap();
    w.app.cfg.troubleshoot.input_log = true;
    w.frame(vec![egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }, egui::Event::Text("typed words".into())]);
    assert_eq!(w.app.events.owner(), Some(Owner::InputLog));
    assert!(!old.exists() && near.exists());
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("\"content\":false") && text.contains("\"key\":\"char\"") && !text.contains("\"key\":\"A\"") && text.contains("\"len\":11"), "{text}");
    assert!(!text.contains("typed words"), "{text}");
    // switched off: the log ends and nothing more is written
    w.app.cfg.troubleshoot.input_log = false;
    w.frame(vec![egui::Event::Text("later".into())]);
    assert!(!w.app.events.is_on() && !std::fs::read_to_string(&log).unwrap().contains("later"));
    crate::config::INPUT_LOG_TEST_PATH.with(|c| *c.borrow_mut() = None);
}

// spec: DEV-137
#[test]
fn dev_137_an_events_file_of_a_script_run_is_started_with_its_content_choice_and_keeps_its_owner() {
    let mut w = W::new("file", false);
    let dir = test_dir::TestDir::new("events-file");
    let file = dir.join("out").join("run.jsonl");
    w.app.start_events_file(&file, true);
    assert_eq!(w.app.events.owner(), Some(Owner::Script));
    assert!(w.app.events.content());
    // the setting must not take the log from the run
    w.app.cfg.troubleshoot.input_log = true;
    w.frame(vec![]);
    assert_eq!(w.app.events.owner(), Some(Owner::Script));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.lines().next().is_some_and(|l| l.contains("\"clock\":\"fake\"") && l.contains("\"content\":true")), "{text}");
}

fn files_under(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files_under(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn typed_len(n: usize) -> Vec<egui::Event> {
    vec![egui::Event::Text("x".repeat(n))]
}

// spec: DEV-155, DEV-157
#[test]
fn dev_155_the_setting_recent_actions_is_off_by_default_and_a_ring_runs_beside_the_file_of_a_run() {
    assert!(!crate::config::Config::default().troubleshoot.recent_actions);
    let mut w = W::new("recent-default", true);
    w.frame(typed_len(11));
    assert!(w.app.events.recent.log.recent_text().is_none() && !w.app.events.recent.log.is_on(), "off: nothing is kept");
    w.app.cfg.troubleshoot.recent_actions = true;
    w.frame(typed_len(12));
    assert_eq!(w.app.events.recent.log.owner(), Some(Owner::Recent));
    // the file of the run (with content) goes on, beside the ring
    assert_eq!(w.app.events.owner(), Some(Owner::Script));
    assert!(w.log.text().contains(&"x".repeat(12)));
}

// spec: DEV-135, DEV-136, DEV-156
#[test]
fn dev_156_the_ring_has_no_content_even_when_the_file_of_the_run_has() {
    let mut w = W::new("recent-content", true);
    w.app.cfg.troubleshoot.recent_actions = true;
    w.frame(vec![]);
    w.app.open(std::path::Path::new("Private Clients/Quarterly layoffs plan.md"), false);
    w.app.toast("Saved the layoffs plan of Ada");
    w.frame(vec![egui::Event::Text("typed words".into()), egui::Event::Key { key: egui::Key::H, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
    w.frame(vec![]);
    assert!(w.log.text().contains("typed words") && w.log.text().contains("Quarterly layoffs plan"), "the file has content, so the check below is not vacuous");
    let ring = w.app.recent_actions_text().expect("events are kept");
    assert!(ring.contains(r#""content":false"#) && ring.contains(r#""len":11"#) && ring.contains(r#""key":"char""#), "{ring}");
    for needle in ["typed words", "Quarterly", "layoffs", "Ada", "Private Clients", "Welcome.md"] {
        assert!(!ring.contains(needle), "{needle} in the recent actions: {ring}");
    }
    // a password field leaves markers only
    let ctx = egui::Context::default();
    let mut pw = crate::secret::Secret::default();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            crate::secrets::password_edit(ui, &mut pw, "", 200.0);
        });
    });
    out.textures_delta.clear();
    w.frame(typed_len(7777));
    assert!(w.log.text().contains("\"kind\":\"secret\""));
    let ring = w.app.recent_actions_text().unwrap();
    assert!(!ring.contains(r#""len":7777"#), "{ring}");
}

// spec: DEV-156, DEV-157
#[test]
fn dev_156_the_ring_is_cleared_when_the_vault_closes_and_when_the_setting_goes_off() {
    let mut w = W::new("recent-clear", false);
    w.app.cfg.troubleshoot.recent_actions = true;
    w.frame(typed_len(4711));
    // the same vault going on keeps the ring
    w.frame(typed_len(4710));
    let text = w.app.recent_actions_text().unwrap();
    assert!(text.contains(r#""len":4711"#) && text.contains(r#""len":4710"#), "{text}");
    // another vault, or none: what was kept is gone
    *w.app.vault = None;
    w.frame(typed_len(4712));
    let text = w.app.recent_actions_text().unwrap();
    assert!(!text.contains(r#""len":4711"#) && !text.contains(r#""len":4710"#) && text.contains(r#""len":4712"#), "{text}");
    w.frame(typed_len(4713));
    // switched off: nothing is kept any more
    w.app.cfg.troubleshoot.recent_actions = false;
    w.frame(typed_len(4714));
    assert!(!w.app.events.recent.log.is_on() && w.app.recent_actions_text().is_none());
    w.app.cfg.troubleshoot.recent_actions = true;
    w.frame(vec![]);
    assert!(!w.app.recent_actions_text().unwrap_or_default().contains(r#""len":4713"#), "switching on again starts empty");
}

// spec: DEV-156
#[test]
fn dev_156_nothing_of_the_ring_is_written_to_disk() {
    let mut w = W::new("recent-disk", false);
    let cache = test_dir::TestDir::new("events-recent-cache");
    crate::config::INPUT_LOG_TEST_PATH.with(|c| *c.borrow_mut() = Some(cache.join("input-events.jsonl")));
    w.app.cfg.troubleshoot.recent_actions = true;
    for n in [4801, 4802, 4803] {
        w.frame(typed_len(n));
    }
    w.hl.settle(&mut w.app);
    assert!(w.app.recent_actions_text().unwrap().contains(r#""len":4803"#));
    let mut files = vec![];
    files_under(&w.base, &mut files);
    files_under(&cache, &mut files);
    assert!(!files.is_empty());
    for f in files {
        let bytes = std::fs::read(&f).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("shale-events") && !text.contains(r#""len":4803"#), "the recent actions are in {}", f.display());
    }
    assert!(!cache.join("input-events.jsonl").exists());
    crate::config::INPUT_LOG_TEST_PATH.with(|c| *c.borrow_mut() = None);
}

// spec: DEV-157, DEV-158
#[test]
fn dev_158_the_window_shows_the_lines_as_they_are_copied_and_copy_and_close_work() {
    let mut w = W::new("recent-window", false);
    w.app.cfg.troubleshoot.recent_actions = true;
    // enough lines that the list in the window is as tall as it gets: the Copy button then stays where it is while the clicks add lines
    for n in 4901..4941 {
        w.frame(typed_len(n));
    }
    w.app.events.recent.window = true;
    for _ in 0..3 {
        w.frame(vec![]);
    }
    let text = w.app.recent_actions_text().unwrap();
    assert!(text.lines().next().unwrap().contains("shale-events"));
    assert!(!w.hl.labels(&mut w.app, &text).is_empty(), "the window shows the header and the lines in full");
    let copy = w.hl.find_label(&mut w.app, "Copy").center();
    let mut copied = vec![];
    for events in [vec![egui::Event::PointerMoved(copy)], vec![crate::ui_test_support::Headless::button(copy, egui::PointerButton::Primary, true)], vec![crate::ui_test_support::Headless::button(copy, egui::PointerButton::Primary, false)]] {
        let ctx = w.hl.ctx().clone();
        let out = w.hl.frame_with(&mut w.app, events, move |app, raw| app.events_frame(&ctx, raw));
        copied.extend(out.platform_output.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(s) = c { Some(s.clone()) } else { None }));
    }
    // what is copied is what the window shows after that frame, line for line
    assert_eq!(copied, vec![w.app.recent_actions_text().unwrap()]);
    let close = w.hl.find_label(&mut w.app, "Close").center();
    w.hl.click(&mut w.app, close, egui::PointerButton::Primary);
    assert!(!w.app.events.recent.window);
}

// spec: DEV-133, DEV-141
#[test]
fn dev_141_a_type_or_say_step_is_logged_as_its_verb_and_length_unless_the_run_has_content() {
    use crate::events::Event;
    assert_eq!(Event::step(3, "type:secret words", false), Event::Step { index: 3, step: "type:".into(), len: Some(12) });
    assert_eq!(Event::step(4, "say:Open a link", false), Event::Step { index: 4, step: "say:".into(), len: Some(11) });
    assert_eq!(Event::step(3, "type:secret words", true), Event::step(3, "type:secret words", true));
    assert_eq!(Event::step(5, "pace:type=2", false), Event::step(5, "pace:type=2", false));
}

/// A window whose own test log is replaced by the file of a `--dev` run in a folder of the test.
fn dev_window(tag: &str, content: bool, spans: Option<std::sync::Arc<crate::events::spans::Queue>>) -> (W, std::path::PathBuf) {
    let mut w = W::new(tag, false);
    w.app.events.stop();
    let dir = w.base.join("dev-logs");
    w.app.start_dev_in(&dir, 1_800_000_000, content, crate::events::dev::MAX_BYTES, spans).unwrap();
    let path = dir.join(crate::events::dev::file_name(1_800_000_000));
    (w, path)
}

fn drawn(w: &mut W, text: &str) -> bool {
    w.frame(vec![]);
    w.hl.text.iter().any(|(t, _)| t.contains(text))
}

// spec: DEV-150, DEV-151
#[test]
fn dev_150_a_dev_run_makes_its_file_in_its_folder_prunes_the_old_ones_and_keeps_the_input_log_out() {
    let mut w = W::new("dev-start", false);
    w.app.events.stop();
    let dir = w.base.join("dev-logs");
    std::fs::create_dir_all(&dir).unwrap();
    for d in 1..=12 {
        std::fs::write(dir.join(format!("202012{d:02}-101500.jsonl")), "old").unwrap();
    }
    std::fs::write(dir.join("keep.txt"), "x").unwrap();
    w.app.start_dev_in(&dir, 1_800_000_000, false, crate::events::dev::MAX_BYTES, None).unwrap();
    let path = dir.join("20270115-080000.jsonl");
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names.len(), 11, "ten logs and the file that is no log: {names:?}");
    assert!(path.exists() && !dir.join("20201201-101500.jsonl").exists() && !dir.join("20201203-101500.jsonl").exists() && dir.join("20201204-101500.jsonl").exists() && dir.join("keep.txt").exists());
    // the setting input_log does not take the log over, and a frame writes the header and what the window shows
    crate::config::INPUT_LOG_TEST_PATH.with(|c| *c.borrow_mut() = Some(w.base.join("cache").join("input-events.jsonl")));
    w.app.cfg.troubleshoot.input_log = true;
    w.app.open(std::path::Path::new("Welcome.md"), false);
    for _ in 0..3 {
        w.frame(vec![]);
    }
    assert_eq!(w.app.events.owner(), Some(Owner::Dev));
    assert!(!w.base.join("cache").join("input-events.jsonl").exists());
    crate::config::INPUT_LOG_TEST_PATH.with(|c| *c.borrow_mut() = None);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("{\"format\":\"shale-events\"") && text.contains("\"kind\":\"state\""), "{text}");
    assert!(!text.contains("Welcome"), "no content without =content: {text}");
}

// spec: DEV-150
#[test]
fn dev_150_dev_content_has_the_note_path_of_this_run_and_a_plain_dev_run_has_none() {
    let (mut with, path) = dev_window("dev-content", true, None);
    with.app.open(std::path::Path::new("Private Clients/Quarterly layoffs plan.md"), false);
    for _ in 0..3 {
        with.frame(vec![]);
    }
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("\"content\":true") && text.contains("Private Clients/Quarterly layoffs plan.md"), "{text}");
    let (mut plain, path) = dev_window("dev-plain", false, None);
    plain.app.open(std::path::Path::new("Private Clients/Quarterly layoffs plan.md"), false);
    for _ in 0..3 {
        plain.frame(vec![]);
    }
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("\"content\":false") && !text.contains("layoffs") && !text.contains("Private"), "{text}");
}

// spec: DEV-152
#[test]
fn dev_152_flow_spans_of_the_run_reach_the_file_as_names_and_phases() {
    let (subscriber, queue) = crate::events::spans::FlowSpans::new();
    let (mut w, path) = dev_window("dev-spans", false, Some(queue));
    tracing::subscriber::with_default(subscriber, || {
        tracing::info_span!("flow.mail_sync.fetch", peer = "imap", folder = "Private Clients").in_scope(|| {
            tracing::info_span!("flow.mail_sync.store", peer = "store").in_scope(|| {});
        });
    });
    for _ in 0..2 {
        w.frame(vec![]);
    }
    let spans: Vec<String> = std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| l.contains("\"kind\":\"span\""))
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .map(|v| format!("{} {}", v["name"].as_str().unwrap(), v["phase"].as_str().unwrap()))
        .collect();
    assert_eq!(spans, ["flow.mail_sync.fetch enter", "flow.mail_sync.store enter", "flow.mail_sync.store exit", "flow.mail_sync.fetch exit"]);
}

// spec: DEV-153
#[test]
fn dev_153_the_banner_is_drawn_in_a_dev_run_only_and_says_with_content_when_it_is() {
    let mut plain = W::new("banner-none", false);
    assert!(!drawn(&mut plain, "Dev logging"));
    let (mut dev, _) = dev_window("banner-dev", false, None);
    assert!(drawn(&mut dev, "Dev logging on"));
    let line = dev.hl.text.iter().find(|(t, _)| t.starts_with("Dev logging on")).unwrap().0.clone();
    assert!(line.contains("dev-logs/20270115-080000.jsonl") && !line.contains("content"), "{line}");
    let (mut with, _) = dev_window("banner-content", true, None);
    assert!(drawn(&mut with, "Dev logging on, with content"));
}

// spec: DEV-154
#[test]
fn dev_154_closing_the_window_writes_the_report_as_the_last_line() {
    let (mut w, path) = dev_window("dev-report", false, None);
    for _ in 0..3 {
        w.frame(vec![]);
    }
    w.app.finish_dev_log();
    let last = std::fs::read_to_string(path).unwrap().lines().last().unwrap().to_string();
    let v: serde_json::Value = serde_json::from_str(&last).unwrap();
    assert_eq!(v["kind"], "coverage");
    assert!(v["never"].as_array().unwrap().iter().any(|n| n == "span"), "{last}");
    // a run that is no dev run writes nothing
    let mut plain = W::new("dev-report-none", false);
    plain.app.finish_dev_log();
    assert!(!plain.log.text().contains("coverage"));
}

// spec: PERF-081
#[test]
fn perf_081_the_hooks_of_the_real_window_write_one_line_for_each_frame() {
    let mut w = W::new("frame-log", false);
    let path = w.base.join("frames.log");
    w.app.set_frame_log(crate::frame_log::FrameLog::open(&path).unwrap());
    let ctx = w.hl.ctx().clone();
    let mut frame = eframe::Frame::_new_kittest();
    let before = ctx.cumulative_frame_nr();
    for _ in 0..3 {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 900.0))), time: Some(w.hl.next_time()), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            eframe::App::logic(&mut w.app, ui.ctx(), &mut frame);
            eframe::App::ui(&mut w.app, ui, &mut frame);
        });
        out.textures_delta.clear();
    }
    let drawn = ctx.cumulative_frame_nr() - before;
    w.app.set_frame_log(Default::default());
    let log = std::fs::read_to_string(&path).unwrap();
    assert!(log.starts_with("# shale-frame-log 1 "), "{log}");
    assert_eq!(log.lines().count() as u64, drawn + 1, "{log}");
    assert!(log.lines().skip(1).all(|l| l.bytes().all(|b| b.is_ascii_digit() || b == b',')), "{log}");
}
