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
        let mut w = W { app, hl: Headless::new(), log: Buf::default(), base };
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
    let (json, text) = (meta.to_json(), meta.to_text());
    let vault_root = w.base.join("vault").to_string_lossy().into_owned();
    for needle in PERSONAL.into_iter().chain(["Private Clients", "salary of Ada", "123456", "Ada", vault_root.as_str(), "Welcome"]) {
        assert!(!json.contains(needle) && !text.contains(needle), "{needle} in the facts: {json}");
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
    // the recording of older versions is left alone
    let old = dir.join("input-debug.log");
    std::fs::write(&old, "text \"old secret\"").unwrap();
    w.app.cfg.input_log = true;
    w.frame(vec![egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }, egui::Event::Text("typed words".into())]);
    assert_eq!(w.app.events.owner(), Some(Owner::InputLog));
    assert!(old.exists(), "an old recording is the person's file");
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("\"content\":false") && text.contains("\"key\":\"char\"") && !text.contains("\"key\":\"A\"") && text.contains("\"len\":11"), "{text}");
    assert!(!text.contains("typed words"), "{text}");
    // switched off: the log ends and nothing more is written
    w.app.cfg.input_log = false;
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
    w.app.cfg.input_log = true;
    w.frame(vec![]);
    assert_eq!(w.app.events.owner(), Some(Owner::Script));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.lines().next().is_some_and(|l| l.contains("\"clock\":\"fake\"") && l.contains("\"content\":true")), "{text}");
}

// spec: DEV-133, DEV-141
#[test]
fn dev_141_a_type_or_say_step_is_logged_as_its_verb_and_length_unless_the_run_has_content() {
    use super::events::pacing_step;
    use crate::events::Event;
    assert_eq!(pacing_step(3, "type:secret words", false), Event::Step { index: 3, step: "type:".into(), len: Some(12) });
    assert_eq!(pacing_step(4, "say:Open a link", false), Event::Step { index: 4, step: "say:".into(), len: Some(11) });
    assert_eq!(pacing_step(3, "type:secret words", true), Event::step(3, "type:secret words", true));
    assert_eq!(pacing_step(5, "pace:type=2", false), Event::step(5, "pace:type=2", false));
}
