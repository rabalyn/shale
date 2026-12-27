//! The list of changes to private notes in the window (SYNC-215 to SYNC-225): its settings, the key,
//! the part of the history panel and the list of differing notes. The work runs as tasks: the keyring
//! and the files are never read on a frame.

use super::ShaleApp;
use crate::busy::{self, Key};
use crate::gitsync::trail::{self, Differing, Kept, Reading, Refused, Status, Verdict, View};
use crate::theme;
use eframe::egui::{self, Ui};
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use zeroize::Zeroizing;

pub(crate) const TRAIL: Key = Key::new("private-trail");

/// What a finished task brings.
pub(crate) enum Done {
    Status(Result<Status, String>),
    Note(PathBuf, Result<Option<View>, String>),
    Differing(Result<Option<Differing>, String>),
    Created(Result<(Zeroizing<String>, Kept), String>),
    Entered(Result<Kept, Refused>),
    Shown(Result<Option<Zeroizing<String>>, String>),
    Stopped(Result<(), String>),
}

/// The open dialog.
pub(crate) enum Ask {
    /// Switch on, or take a newer key: make one or type one.
    Key {
        typed: Zeroizing<String>,
    },
    /// The question before a new key takes the place of one that is in use (SYNC-217).
    NewKey,
    Show {
        code: Zeroizing<String>,
        kept: Option<Kept>,
    },
    Stop {
        remove_list: bool,
    },
}

#[derive(Default)]
pub(crate) struct TrailState {
    /// The vault the state belongs to; another vault starts over.
    vault: PathBuf,
    status: Option<Result<Status, String>>,
    /// The note the panel shows, and what was found about it.
    note: Option<(PathBuf, Result<Option<View>, String>)>,
    differing: Option<Result<Option<Differing>, String>>,
    pub(crate) ask: Option<Ask>,
    message: Option<(String, bool)>,
    job: Option<busy::Job<Done>>,
    /// The differing notes were asked for while another task ran.
    want_differing: bool,
}

impl TrailState {
    /// Look again at the next frame (a sync ran, or a key changed).
    pub(crate) fn forget(&mut self) {
        self.status = None;
        self.note = None;
    }
}

/// What happened, as the panel says it.
fn what(line: &trail::Line) -> &'static str {
    match line {
        l if l.deleted => "deleted",
        l if l.renamed => "renamed",
        l if l.first => "first seen",
        _ => "changed",
    }
}

fn verdict(computer: &str, v: Verdict) -> String {
    match v {
        Verdict::Same => format!("{computer} has the same version"),
        Verdict::Theirs => format!("{computer} has a newer version"),
        Verdict::Mine => format!("this device has a newer version than {computer}"),
        Verdict::Differ => format!("the versions here and on {computer} differ"),
    }
}

fn day_words(day: u16) -> String {
    let (y, m, d) = crate::time::civil_from_days(i64::from(day));
    format!("{y:04}-{m:02}-{d:02}")
}

fn kept_words(kept: Kept) -> &'static str {
    match kept {
        Kept::Keyring => "The key is kept in the system keyring.",
        Kept::File => "There is no system keyring here: the key is kept in a file outside the vault that only you can read.",
        Kept::Memory => "The keyring refused: the key is only kept until Shale ends.",
    }
}

fn refused_words(r: Refused) -> String {
    match r {
        Refused::Code(trail::CodeError::Mistyped) => "The code is mistyped: a character is wrong.".to_string(),
        Refused::Code(trail::CodeError::Length) => "The code is not complete: it has 56 characters.".to_string(),
        Refused::Code(trail::CodeError::Character) => "The code has a character that no code has.".to_string(),
        Refused::WrongKey => "This key does not open the lists of your other devices.".to_string(),
        Refused::Failed(e) => e,
    }
}

impl ShaleApp {
    /// Run `work` for the open vault as a task; false: it was not started (one runs already).
    fn trail_job(&mut self, work: impl FnOnce(&Path, &crate::git::TreeLock) -> Done + Send + 'static) -> bool {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return false };
        if self.sync.trail.job.is_some() {
            return false;
        }
        let tree = self.sync.tree.clone();
        let ctx = self.ctx.clone();
        self.sync.trail.job = self.busy.spawn_quiet(
            TRAIL,
            "Looking at the list of private notes",
            move || work(&root, &tree),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.sync.trail.job.is_some()
    }

    /// Every frame: take a finished task, follow the vault, draw the dialog and the list.
    pub(crate) fn trail_tick(&mut self, ctx: &egui::Context) {
        let root = self.vault.as_ref().map(|v| v.root.clone()).unwrap_or_default();
        if self.sync.trail.vault != root {
            self.sync.trail = TrailState { vault: root, ..Default::default() };
        }
        self.trail_take(ctx);
        if self.sync.trail.want_differing && self.trail_job(|root, _| Done::Differing(trail::differing(root))) {
            self.sync.trail.want_differing = false;
        }
        self.trail_dialog(ctx);
        self.differing_window(ctx);
    }

    fn trail_take(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.sync.trail.job else { return };
        let done = match job.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => Err("the task stopped unexpectedly".into()),
        };
        self.sync.trail.job = None;
        match done {
            Ok(done) => self.trail_done(done),
            Err(e) => self.sync.trail.message = Some((e, false)),
        }
    }

    fn trail_done(&mut self, done: Done) {
        let state = &mut self.sync.trail;
        match done {
            Done::Status(s) => state.status = Some(s),
            Done::Note(rel, view) => state.note = Some((rel, view)),
            Done::Differing(d) => state.differing = Some(d),
            Done::Created(Ok((code, kept))) => {
                state.ask = Some(Ask::Show { code, kept: Some(kept) });
                state.forget();
                self.sync.last_start = None;
            }
            Done::Entered(Ok(kept)) => {
                state.ask = None;
                state.message = Some((kept_words(kept).to_string(), true));
                state.forget();
                self.sync.last_start = None;
            }
            Done::Created(Err(e)) | Done::Shown(Err(e)) => state.message = Some((e, false)),
            Done::Entered(Err(r)) => state.message = Some((refused_words(r), false)),
            Done::Shown(Ok(code)) => state.ask = code.map(|code| Ask::Show { code, kept: None }),
            Done::Stopped(r) => {
                state.message = r.err().map(|e| (e, false));
                state.forget();
            }
        }
    }

    /// Settings → Add-ons → Sync: "List of private notes".
    pub(crate) fn trail_settings_ui(&mut self, ui: &mut Ui) {
        theme::section(ui, "List of private notes");
        theme::paragraph(ui, "Which of your devices changed a note that is not synced, and on which day. It holds no text and no names of notes, is encrypted, and never changes a note.");
        if self.sync.trail.status.is_none() {
            self.trail_job(|root, _| Done::Status(trail::status(root)));
        }
        if let Some((m, ok)) = &self.sync.trail.message {
            if *ok {
                theme::paragraph(ui, m.clone());
            } else {
                theme::problem(ui, m.clone());
            }
        }
        let status = match &self.sync.trail.status {
            Some(Ok(s)) => (s.on, s.newer_key),
            Some(Err(e)) => {
                theme::problem(ui, e.clone());
                return;
            }
            None => return,
        };
        let idle = self.sync.trail.job.is_none();
        ui.horizontal_wrapped(|ui| match status {
            (false, _) => {
                if ui.add_enabled(idle, egui::Button::new("Switch on…")).clicked() {
                    self.sync.trail.ask = Some(Ask::Key { typed: Zeroizing::default() });
                }
            }
            (true, newer) => {
                if newer && ui.add_enabled(idle, egui::Button::new("Enter the newer key…")).clicked() {
                    self.sync.trail.ask = Some(Ask::Key { typed: Zeroizing::default() });
                }
                if ui.add_enabled(idle, egui::Button::new("Show the code")).clicked() {
                    self.trail_job(|root, _| Done::Shown(trail::shown_code(root)));
                }
                if ui.add_enabled(idle, egui::Button::new("Differing private notes")).clicked() {
                    self.open_differing_notes();
                }
                if ui.add_enabled(idle, egui::Button::new("New key…")).clicked() {
                    self.sync.trail.ask = Some(Ask::NewKey);
                }
                if ui.add_enabled(idle, egui::Button::new("Stop on this device…")).clicked() {
                    self.sync.trail.ask = Some(Ask::Stop { remove_list: false });
                }
            }
        });
    }

    fn trail_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut ask) = self.sync.trail.ask.take() else { return };
        let files = matches!(&self.sync.trail.status, Some(Ok(s)) if s.files);
        let mut keep = true;
        // (a modal dialog, so that it lies above Settings, where its buttons are)
        let resp = crate::dialog::Dialog::new("private-trail", "List of private notes").show(ctx, |ui| {
            keep = match &mut ask {
                Ask::Key { typed } => self.key_dialog(ui, typed, files),
                Ask::NewKey => self.new_key_dialog(ui),
                Ask::Show { code, kept } => show_code(ui, code, *kept),
                Ask::Stop { remove_list } => self.stop_dialog(ui, remove_list),
            };
        });
        // (a task that ended in this frame may have opened the next dialog)
        if keep && !resp.should_close() && self.sync.trail.ask.is_none() {
            self.sync.trail.ask = Some(ask);
        }
    }

    /// False: the dialog closes.
    fn key_dialog(&mut self, ui: &mut Ui, typed: &mut Zeroizing<String>, files: bool) -> bool {
        // SYNC-225: what can be seen without the key
        ui.label("Anyone who can read the repository sees how many devices take part, when a sync found a change, the rough size of each list and a key number. With a leaked key, guessed note paths and texts can also be tested.");
        if let Some((m, false)) = &self.sync.trail.message {
            theme::problem(ui, m.clone());
        }
        ui.add_space(6.0);
        ui.label("On your first device:");
        let idle = self.sync.trail.job.is_none();
        if ui.add_enabled(idle, egui::Button::new("Make a new key")).clicked() {
            // lists that are here would be left behind: ask first
            if files || matches!(&self.sync.trail.status, Some(Ok(s)) if s.on) {
                self.sync.trail.ask = Some(Ask::NewKey);
            } else {
                self.make_key();
            }
            return false;
        }
        ui.add_space(6.0);
        ui.label("On another device, type or paste the code of the first one:");
        ui.add(egui::TextEdit::singleline(&mut **typed).desired_width(f32::INFINITY));
        ui.horizontal(|ui| {
            if ui.add_enabled(idle && !typed.trim().is_empty(), egui::Button::new("Use this key")).clicked() {
                self.sync.trail.message = None;
                let code = typed.clone();
                self.trail_job(move |root, tree| Done::Entered(trail::adopt(root, &code, tree)));
            }
            !ui.button("Cancel").clicked()
        })
        .inner
    }

    fn make_key(&mut self) {
        self.sync.trail.message = None;
        self.trail_job(|root, tree| Done::Created(trail::create(root, tree)));
    }

    /// SYNC-217: what a new key means, asked before it is made. False: the dialog closes.
    fn new_key_dialog(&mut self, ui: &mut Ui) -> bool {
        ui.label(
            "This device's list is started anew under a new key: what it recorded before is not carried over. Your other devices write nothing more until you type the new code into each of them, and their lists cannot be read here until then.",
        );
        ui.label("A new key does not protect old lists in the repository's history from someone who has the old one.");
        let idle = self.sync.trail.job.is_none();
        ui.horizontal(|ui| {
            if ui.add_enabled(idle, egui::Button::new("Make a new key")).clicked() {
                self.make_key();
                return false;
            }
            !ui.button("Cancel").clicked()
        })
        .inner
    }

    fn stop_dialog(&mut self, ui: &mut Ui, remove_list: &mut bool) -> bool {
        ui.label("This device forgets the key and writes nothing more.");
        ui.checkbox(remove_list, "Remove this device's list too");
        if *remove_list {
            theme::hint(ui, "The file is deleted and the next sync commits that. Its old versions stay in the repository's history. The lists of other devices are not touched.");
        }
        ui.horizontal(|ui| {
            if ui.button("Stop on this device").clicked() {
                let remove = *remove_list;
                self.trail_job(move |root, tree| Done::Stopped(trail::stop(root, tree, remove)));
                return false;
            }
            !ui.button("Cancel").clicked()
        })
        .inner
    }

    /// The keys of the commands that open a report: what differs, and what was used.
    pub(crate) fn report_keys(&mut self, is: &impl Fn(crate::keys::Action) -> bool) {
        use crate::keys::Action as KeyAction;
        if is(KeyAction::DifferingPrivateNotes) {
            self.open_differing_notes();
        }
        if is(KeyAction::DataUsage) {
            self.open_data_usage();
        }
    }

    /// Settings → Add-ons → Sync: what stays on this device, and what is said about it.
    pub(crate) fn private_settings_ui(&mut self, ui: &mut Ui) {
        crate::settings::anchor::anchor(ui, "sync.own_server", |ui| self.own_server_ui(ui));
        crate::settings::anchor::anchor(ui, "sync.ignore", |ui| self.ignore_settings_ui(ui));
        crate::settings::anchor::anchor(ui, "sync.trail", |ui| self.trail_settings_ui(ui));
    }

    /// The command "Differing private notes" (SYNC-223).
    pub(crate) fn open_differing_notes(&mut self) {
        self.sync.trail.differing = None;
        self.sync.trail.want_differing = true;
    }

    fn differing_window(&mut self, ctx: &egui::Context) {
        let Some(found) = &self.sync.trail.differing else { return };
        let mut go = None;
        let resp = crate::dialog::Dialog::new("private-trail-differing", "Differing private notes").width(480.0).show(ctx, |ui| match found {
            Err(e) => {
                theme::problem(ui, e.clone());
            }
            Ok(None) => {
                ui.label("This device does not take part. Switch it on in Settings → Add-ons → Sync.");
            }
            Ok(Some(d)) => {
                if d.notes.is_empty() {
                    ui.label("No private note here is older than, or differs from, what another device has.");
                }
                for (path, computer, v) in &d.notes {
                    if ui.link(path.display().to_string()).clicked() {
                        go = Some(path.clone());
                    }
                    theme::hint(ui, verdict(computer, *v));
                }
                if d.elsewhere > 0 {
                    ui.label(format!("Other devices list {} note(s) that are not here; they cannot be named.", d.elsewhere));
                }
            }
        });
        if let Some(rel) = go {
            self.open(&rel, false);
        }
        if resp.should_close() {
            self.sync.trail.differing = None;
        }
    }

    /// The part **On your devices** of the history panel (SYNC-223); nothing for a note that is not listed.
    pub(crate) fn trail_panel(&mut self, ui: &mut Ui) {
        let Some(rel) = self.current_path() else { return };
        if self.sync.trail.note.as_ref().is_none_or(|(p, _)| *p != rel) {
            let wanted = rel.clone();
            self.trail_job(move |root, _| {
                let text = crate::fsutil::read(root.join(&wanted)).ok();
                let view = Reading::open(root).map(|r| r.map(|r| r.view(&wanted, text.as_deref())));
                Done::Note(wanted, view)
            });
        }
        let Some((shown, Ok(Some(view)))) = &self.sync.trail.note else { return };
        if *shown != rel || view.lines.is_empty() {
            return;
        }
        theme::section(ui, "On your devices");
        for (computer, v) in &view.others {
            ui.label(verdict(computer, *v));
        }
        egui::ScrollArea::vertical().id_salt("trail-lines").max_height(140.0).show(ui, |ui| {
            for line in &view.lines {
                theme::hint(ui, format!("{}: {} on {}", day_words(line.day), what(line), line.computer));
            }
        });
        ui.separator();
    }
}

/// False: the dialog closes.
fn show_code(ui: &mut Ui, code: &str, kept: Option<Kept>) -> bool {
    ui.label("Type this code once into each of your other devices. Keep it somewhere safe: without it the lists cannot be read.");
    ui.label(egui::RichText::new(code).monospace());
    if let Some(kept) = kept {
        theme::hint(ui, kept_words(kept));
    }
    ui.horizontal(|ui| {
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(code.to_string());
        }
        !ui.button("Done").clicked()
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Options;

    /// One frame of the dialog with `events`: the texts drawn and where.
    fn frame(app: &mut ShaleApp, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()).center())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            crate::dialog::Dialog::new("settings", "Settings").width(740.0).show(ui.ctx(), |ui| {
                ui.allocate_space(egui::vec2(700.0, 800.0));
            });
            app.trail_dialog(ui.ctx());
            app.differing_window(ui.ctx());
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| collect(&c.shape, &mut texts));
        texts
    }

    fn click(app: &mut ShaleApp, ctx: &egui::Context, label: &str) {
        for _ in 0..2 {
            frame(app, ctx, vec![]);
        }
        let at = frame(app, ctx, vec![]).into_iter().find(|(t, _)| t == label).expect("the button is drawn").1;
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(app, ctx, vec![egui::Event::PointerMoved(at), button(true)]);
        frame(app, ctx, vec![button(false)]);
    }

    // spec: SYNC-217
    #[test]
    fn sync_217_a_new_key_over_lists_that_are_there_is_asked_first() {
        let _keyring = crate::secrets::isolated_keyring();
        let dir = test_dir::TestDir::new("trail-ui-ask");
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.path().to_path_buf()), view: None, keys: None }, false);
        app.sync.trail.status = Some(Ok(Status { on: false, newer_key: false, files: true }));
        app.sync.trail.ask = Some(Ask::Key { typed: Zeroizing::default() });
        let ctx = egui::Context::default();
        click(&mut app, &ctx, "Make a new key");
        assert!(matches!(app.sync.trail.ask, Some(Ask::NewKey)));
        assert!(app.sync.trail.job.is_none(), "no key was made");
        let texts = frame(&mut app, &ctx, vec![]);
        assert!(texts.iter().any(|(t, _)| t.contains("type the new code into each of them")), "{texts:?}");
    }

    // spec: SYNC-225
    #[test]
    fn sync_225_switching_on_says_what_can_be_seen_without_the_key() {
        let mut app = ShaleApp::build(Options { screenshot: None, vault: None, view: None, keys: None }, false);
        app.sync.trail.ask = Some(Ask::Key { typed: Zeroizing::default() });
        let ctx = egui::Context::default();
        frame(&mut app, &ctx, vec![]);
        let texts = frame(&mut app, &ctx, vec![]);
        for said in ["how many devices take part", "when a sync found a change", "With a leaked key"] {
            assert!(texts.iter().any(|(t, _)| t.contains(said)), "{said}: {texts:?}");
        }
    }

    // spec: SYNC-223
    #[test]
    fn sync_223_the_list_of_differing_notes_lies_above_settings() {
        let mut app = ShaleApp::build(Options { screenshot: None, vault: None, view: None, keys: None }, false);
        app.sync.trail.differing = Some(Ok(None));
        let ctx = egui::Context::default();
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let (_, at) = frame(&mut app, &ctx, vec![]).into_iter().find(|(t, _)| t.starts_with("This device does not take part")).expect("the text is drawn");
        let layer = ctx.layer_id_at(at).expect("a layer is there");
        assert_eq!(layer.id, egui::Id::unique(("dialog", "private-trail-differing")));
    }
}
