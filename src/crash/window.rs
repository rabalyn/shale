//! The crash window (CRASH-005, CRASH-006, CRASH-008): `shale --crash-window <report>`, a small program that only shows a report.
//!
//! It is started by the crashed program (`launch::start_window`) and is a program of its own. It opens no vault, reads no settings (it speaks the language of
//! the system, `i18n::SYSTEM`), takes no instance lock and installs no handler of a session end. The report file is input: [`crash_report::load`] checks it, and its
//! text is drawn as plain text (`egui::Label` of a `RichText`, never markup).
//!
//! **No loop of crash windows.** This file never installs the panic hook, never calls `crash::guard` and has no way to start the crash window: a panic here is
//! caught by [`run`] and ends the program with the text of [`fail`]. The only start of Shale in this file is the button "Start again", a normal start that the
//! person asked for with a click. A test reads this file and fails when it names what would start a crash window.

use crate::crash::launch;
use crate::crash_report::{self, Report};
use crate::i18n::{tr, tr_args};
use eframe::egui;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};

/// What a button asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    StartAgain,
    StartWithoutTabs,
    Copy,
    OpenFolder,
    Close,
}

/// What an action does outside the window: a test gives its own.
pub trait Outside {
    /// Start Shale again, without the open tabs when `without_tabs`.
    fn restart(&mut self, without_tabs: bool, crashed_started: Option<u64>) -> Result<(), String>;
    /// Show the folder of the reports in the file manager.
    fn open_folder(&mut self, folder: &Path) -> Result<(), String>;
    /// Put `text` on the clipboard.
    fn copy(&mut self, text: String);
}

/// What the window shows and the choices of its buttons.
pub struct CrashWindow {
    /// the report, or why it could not be read
    report: Result<Report, String>,
    file: PathBuf,
    dir: PathBuf,
    /// the crash repeats: "Start without the open tabs" is offered (CRASH-008)
    repeat: bool,
    /// "Also copy the program's message" is ticked; it is not at the start (CRASH-004)
    with_message: bool,
    /// the last thing a button did that the person should know
    status: Option<String>,
    /// the number of the frame of the first call of the ui: that frame is on the screen when a later frame starts
    first_frame: Option<u64>,
    /// the mark of the report was removed
    cleared: bool,
}

impl CrashWindow {
    /// The window for the report `file` in the folder `dir`: the report is read as input and the rule of a repeat looks at the report before it.
    pub fn open(dir: &Path, file: &Path) -> CrashWindow {
        let report = crash_report::load(dir, file);
        let repeat = report.as_ref().is_ok_and(|r| crash_report::repeats(crash_report::previous_times(dir, file), r.times()));
        CrashWindow { report, file: file.to_path_buf(), dir: dir.to_path_buf(), repeat, with_message: false, status: None, first_frame: None, cleared: false }
    }

    /// One more frame was drawn. The mark that the next start of the normal window shows the report (CRASH-006) is removed when the first frame has really been
    /// painted: a later frame proves it, so a graphics driver that kills the window at the first paint leaves the mark. Only a report that is a file of the
    /// folder of reports loses its mark, whatever the argument of the start named.
    fn count_frame(&mut self, ctx: &egui::Context) {
        // (egui may run the ui more than once in one frame, a discarded pass: only a higher number of the frame proves that the first was painted)
        let now = ctx.cumulative_frame_nr();
        match self.first_frame {
            None => {
                self.first_frame = Some(now);
                ctx.request_repaint();
            }
            Some(first) if now > first && !self.cleared => {
                self.cleared = true;
                if crash_report::is_report_in(&self.dir, &self.file) {
                    crash_report::dismiss(&self.file);
                }
            }
            _ => {}
        }
    }

    /// Is "Start without the open tabs" offered?
    pub fn offers_without_tabs(&self) -> bool {
        self.repeat
    }

    /// The text "Copy report" puts on the clipboard: the version, the place and the facts, and the program's message only when it is ticked (CRASH-004).
    pub fn copy_text(&self) -> String {
        match &self.report {
            Ok(report) => report.render(self.with_message),
            Err(why) => format!("Shale crash report\nthe report could not be read: {why}\n"),
        }
    }

    /// Draw the window; the action of the button that was pressed.
    pub fn show(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        ui.heading(tr("crash-title"));
        ui.add_space(4.0);
        match &self.report {
            Ok(report) => report_ui(ui, report, &self.file),
            Err(why) => {
                ui.label(tr_args("crash-unreadable", &[("why", why)]));
                ui.label(tr_args("crash-report-at", &[("path", &self.file.display().to_string())]));
                ui.label(tr("crash-missing"));
            }
        }
        if self.offers_without_tabs() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(tr("crash-repeat")).strong());
        }
        ui.add_space(8.0);
        let action = self.buttons(ui);
        ui.checkbox(&mut self.with_message, tr("crash-copy-message"));
        if let Some(status) = &self.status {
            ui.label(status);
        }
        self.count_frame(ui.ctx());
        action
    }

    /// The row of buttons.
    fn buttons(&self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            let mut button = |ui: &mut egui::Ui, label: String, what: Action| {
                if ui.button(label).clicked() {
                    action = Some(what);
                }
            };
            button(ui, tr("crash-start-again"), Action::StartAgain);
            if self.offers_without_tabs() {
                button(ui, tr("crash-start-without-tabs"), Action::StartWithoutTabs);
            }
            button(ui, tr("crash-copy"), Action::Copy);
            button(ui, tr("crash-open-folder"), Action::OpenFolder);
            button(ui, tr("crash-close"), Action::Close);
        });
        action
    }

    /// Do what `action` says. True when the window is to close.
    pub fn apply(&mut self, action: Action, outside: &mut dyn Outside) -> bool {
        match action {
            Action::Close => true,
            Action::StartAgain | Action::StartWithoutTabs => match outside.restart(action == Action::StartWithoutTabs, self.report.as_ref().ok().map(|r| r.started)) {
                Ok(()) => true,
                Err(why) => {
                    self.status = Some(tr_args("crash-restart-failed", &[("why", &why)]));
                    false
                }
            },
            Action::Copy => {
                outside.copy(self.copy_text());
                self.status = Some(tr("crash-copied"));
                false
            }
            Action::OpenFolder => {
                if let Err(why) = outside.open_folder(&self.dir) {
                    self.status = Some(tr_args("crash-folder-failed", &[("why", &why)]));
                }
                false
            }
        }
    }
}

/// What the report says, as plain text: when, what was open, where, the version, where the file is, how much text can be missing, and the program's message
/// in a part of its own.
fn report_ui(ui: &mut egui::Ui, report: &Report, file: &Path) {
    ui.label(tr("crash-intro"));
    ui.add_space(4.0);
    ui.label(tr_args("crash-when", &[("time", &crate::update::when(report.crashed as i64))]));
    ui.label(tr_args("crash-open-view", &[("view", &report.view)]));
    ui.label(tr_args("crash-place", &[("place", &report.place)]));
    ui.label(tr_args("crash-version", &[("version", &report.version), ("build", &report.build)]));
    ui.label(tr_args("crash-report-at", &[("path", &file.display().to_string())]));
    ui.add_space(4.0);
    ui.label(tr("crash-missing"));
    ui.add_space(6.0);
    ui.label(egui::RichText::new(tr("crash-message-title")).strong());
    if report.message_cut {
        ui.label(tr("crash-message-cut"));
    }
    egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
        ui.add(egui::Label::new(egui::RichText::new(&report.message).monospace()).selectable(true));
    });
}

/// The window as an eframe app.
struct App {
    window: CrashWindow,
}

/// The actions of the real window.
struct Real {
    ctx: egui::Context,
}

impl Outside for Real {
    fn restart(&mut self, without_tabs: bool, crashed_started: Option<u64>) -> Result<(), String> {
        launch::start_again(without_tabs, crashed_started)
    }

    fn open_folder(&mut self, folder: &Path) -> Result<(), String> {
        crate::opener::open_crash_folder(folder, &crash_report::default_dir())
    }

    fn copy(&mut self, text: String) {
        self.ctx.copy_text(text);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let mut asked = None;
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| asked = self.window.show(ui));
        });
        if let Some(action) = asked {
            let mut real = Real { ctx: ui.ctx().clone() };
            if self.window.apply(action, &mut real) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

/// Make the window and run it until it is closed; why it could not open, or had to close, when it did not (BUILD-079).
fn open_window(window: CrashWindow) -> Option<crate::window_error::Failure> {
    #[cfg(target_os = "linux")]
    {
        if let Some(failure) = crate::window_error::session::preflight() {
            return Some(failure);
        }
        crate::window_error::capture::install();
    }
    let viewport = egui::ViewportBuilder::default().with_title("Shale crashed").with_app_id("shale").with_icon(crate::icon()).with_inner_size([640.0, 520.0]).with_min_inner_size([420.0, 320.0]);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let ran = eframe::run_native(
        "Shale crashed",
        options,
        Box::new(move |cc| {
            crate::window_error::window_is_open();
            crate::theme::apply(&cc.egui_ctx);
            Ok(Box::new(App { window }))
        }),
    );
    #[cfg(target_os = "linux")]
    let recorded = crate::window_error::capture::recorded();
    #[cfg(not(target_os = "linux"))]
    let recorded = None;
    crate::window_error::outcome(ran.map_err(|e| e.to_string()), recorded)
}

/// The crash window could not be shown, or it panicked (CRASH-006): `tell` says it on stderr and on the desktop, and the exit code. The mark that makes the next
/// start of the normal window show the report is already there (the crash wrote it with the report) and stays, because this window never drew.
pub fn fail(file: &Path, details: &str, tell: &dyn Fn(&str, &str, &str)) -> i32 {
    tell(&tr("crash-desk-title"), &tr_args("crash-desk-body", &[("path", &file.display().to_string())]), details);
    crate::window_error::EXIT_CODE
}

/// `shale --crash-window <report>`: show the report. The exit code: 0 when the window was closed, else that of [`fail`].
pub fn run(file: &Path) -> i32 {
    crate::i18n::select(crate::i18n::SYSTEM);
    let dir = crash_report::default_dir();
    let window = CrashWindow::open(&dir, file);
    match std::panic::catch_unwind(AssertUnwindSafe(|| open_window(window))) {
        Ok(None) => 0,
        Ok(Some(failure)) => fail(file, &format!("{failure:?}"), &crate::window_error::tell),
        Err(payload) => fail(file, &crate::crash::payload_text(&*payload), &crate::window_error::tell),
    }
}
