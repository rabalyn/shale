//! The UI event log in the window (DEV-132 to DEV-137): what the app tells [`crate::events::EventLog`] each frame, the facts of the
//! header (DEV-131), and the two ways to switch the log on (`--events` of a script run, the setting `input_log`).

use super::{Modal, ShaleApp, View};
use crate::events::{observe::Snapshot, Event, EventLog, Input, Owner};
use crate::script::ScriptEvent;
use eframe::egui;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// The id of the kind of a view: a closed set of words (a source's own key).
pub(crate) fn view_kind(view: &View) -> String {
    let kind = match view {
        View::Empty => "empty",
        View::Note(_) => "note",
        View::Drawing(_) => "drawing",
        View::Base(_) => "base",
        View::Text(_) => "text",
        View::Diagram(_) => "diagram",
        View::Tasks => "tasks",
        View::Graph(_) => "graph",
        View::Boards => "boards",
        View::Keymap => "keymap",
        View::Unlinked => "unlinked",
        View::Trash => "trash",
        View::Source(s) => return s.source.key().to_string(),
        View::SettingsFile => "settings_file",
        View::ReleaseNotes => "release_notes",
    };
    kind.to_string()
}

/// The id of the kind of a dialog: a closed set of words (a source's own key).
pub(crate) fn modal_kind(modal: &Modal) -> String {
    let kind = match modal {
        Modal::Picker(_) => "picker",
        Modal::QuickSwitch { .. } => "quick_switch",
        Modal::Headings { .. } => "headings",
        Modal::Palette => "palette",
        Modal::Rename { .. } => "rename",
        Modal::NewFolder { .. } => "new_folder",
        Modal::NewNoteKept(_) => "new_note_kept",
        Modal::ConfirmTrash { .. } => "confirm_trash",
        Modal::OpenUnlisted { .. } => "open_unlisted",
        Modal::Settings { .. } => "settings",
        Modal::Source(m) => return m.source.key().to_string(),
        Modal::DataUsage => "data_usage",
        Modal::History => "history",
        Modal::Changes => "changes",
        Modal::Conflict(_) => "conflict",
        Modal::Vaults(_) => "vaults",
        Modal::SyncWizard => "sync_wizard",
        Modal::Export(_) => "export",
        Modal::ExportDocx(_) => "export_docx",
        Modal::UserGuide(_) => "user_guide",
        Modal::TexSetup => "tex_setup",
        Modal::NewTexDocument(_) => "new_tex_document",
        Modal::TemplateChanges(_) => "template_changes",
        Modal::CaptureMenu(_) => "capture_menu",
        Modal::Capture(_) => "capture",
        Modal::Import(_) => "import",
        Modal::ImportSummary(_) => "import_summary",
        Modal::PathPaste(_) => "path_paste",
        Modal::LiftPaste { .. } => "lift_paste",
        Modal::PaperlessConsent { .. } => "paperless_consent",
        Modal::LinkConsent { .. } => "link_consent",
        Modal::AddonConsent(_) => "addon_consent",
        Modal::AddonsMove => "addons_move",
        Modal::PaperlessUpload(_) => "paperless_upload",
        Modal::ConvertCanvas { .. } => "convert_canvas",
        Modal::Thesis(_) => "thesis",
        Modal::Formula(_) => "formula",
    };
    kind.to_string()
}

fn vim_mode_name(mode: crate::vim::Mode) -> &'static str {
    match mode {
        crate::vim::Mode::Normal => "normal",
        crate::vim::Mode::Insert => "insert",
        crate::vim::Mode::Visual => "visual",
        crate::vim::Mode::VisualLine => "visual_line",
    }
}

/// Something that tells one toast from another, never written.
fn toast_identity(text: &str, at: std::time::Instant) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (text, at).hash(&mut h);
    h.finish()
}

/// The recent actions of the setting `recent_actions` (DEV-155 to DEV-158): a second event log whose sink is a ring in memory.
#[derive(Default)]
pub(crate) struct Recent {
    pub(crate) log: EventLog,
    /// the vault the ring belongs to: another vault, or none, empties it
    vault: Option<PathBuf>,
    /// the window that shows the lines is open
    pub(crate) window: bool,
}

/// What the window keeps of the event logs: the log of this run (off unless `--events`, `--dev` or the setting `input_log` started
/// it, DEV-132), the recent actions (DEV-155) and the `--dev` run (DEV-150). It derefs to the log of the run.
#[derive(Default)]
pub(crate) struct EventState {
    log: EventLog,
    pub(crate) recent: Recent,
    pub(crate) dev: Option<Dev>,
    /// `--frame-log` (PERF-081): off unless asked for
    pub(crate) frame_log: crate::frame_log::FrameLog,
}

impl std::ops::Deref for EventState {
    type Target = EventLog;
    fn deref(&self) -> &EventLog {
        &self.log
    }
}

impl std::ops::DerefMut for EventState {
    fn deref_mut(&mut self) -> &mut EventLog {
        &mut self.log
    }
}

/// A `--dev` run (DEV-150 to DEV-154).
pub(crate) struct Dev {
    pub(crate) content: bool,
    /// the folder and the file of the log, as the banner names them
    pub(crate) place: String,
    /// the flow spans waiting to go into the log (DEV-152)
    spans: Option<std::sync::Arc<crate::events::spans::Queue>>,
}

impl ShaleApp {
    /// The facts of this run for the header of the event log and for a report (DEV-131).
    pub(crate) fn run_facts(&self, ctx: &egui::Context) -> crate::diag::Meta {
        let enabled = &self.cfg.enabled_addons;
        let addons = self.addons_app.installed().into_iter().filter(|s| enabled.contains(&s.id)).map(|s| (s.id, s.version)).collect();
        let view = self.tabbar.tabs.get(self.tabbar.active).map_or_else(|| "none".to_string(), |t| view_kind(&t.view));
        crate::diag::Meta::build(&crate::diag::Inputs { cfg: &self.cfg, view: &view, scale: ctx.pixels_per_point(), notes: self.vault.as_ref().map(|v| v.notes.len()), addons, session: std::env::var("XDG_SESSION_TYPE").ok() })
    }

    /// What the window shows now, for the event log (DEV-134); text of a person only in a run that keeps content.
    fn events_snapshot(&self, ctx: &egui::Context, content: bool) -> Snapshot {
        let tab = self.tabbar.tabs.get(self.tabbar.active);
        let mut dirty: Vec<String> = self.dirty_buffers().iter().map(|p| crate::vault::rel_to_string(p)).collect();
        dirty.sort();
        let mut drawn: Vec<String> = if content { self.script.texts.iter().map(|(t, _)| t.clone()).collect() } else { vec![] };
        drawn.sort();
        drawn.dedup();
        Snapshot {
            view: tab.map_or_else(|| "none".into(), |t| view_kind(&t.view)),
            tabs: self.tabbar.tabs.iter().map(|t| (t.id, view_kind(&t.view))).collect(),
            active_tab: tab.map(|t| t.id),
            modal: self.modal.as_ref().map(modal_kind),
            toasts: self.toasts.iter().map(|(text, at)| (toast_identity(text, *at), content.then(|| text.clone()))).collect(),
            menu_open: egui::Popup::is_any_open(ctx),
            vim: tab.filter(|t| t.editor.vim_enabled).map(|t| vim_mode_name(t.editor.vim.mode)),
            wants_keys: ctx.egui_wants_keyboard_input(),
            focus: ctx.memory(|m| m.focused()).map(|id| id.value()),
            note: self.current_path().map(|p| crate::vault::rel_to_string(&p)),
            dirty,
            jobs: self.busy.kinds(),
            drawn,
        }
    }

    /// One frame of the event logs, at the start of the frame: the file of a run (`--events`, `input_log`) and the ring of the
    /// recent actions (DEV-132 to DEV-136, DEV-155). A script's events are taken in every run so that they never pile up.
    pub(crate) fn events_frame(&mut self, ctx: &egui::Context, raw: &egui::RawInput) {
        let script = self.script.report.take_events();
        match (self.cfg.troubleshoot.input_log, self.events.owner()) {
            (false, Some(Owner::InputLog)) => self.events.stop(),
            (true, None) => self.start_input_log(),
            _ => {}
        }
        self.sync_recent();
        if !self.events.is_on() && !self.events.recent.log.is_on() {
            return;
        }
        let secret = self.input_is_secret();
        let mut file = std::mem::take(&mut self.events.log);
        self.feed_events(&mut file, ctx, raw, &script, secret);
        self.events.log = file;
        let mut ring = std::mem::take(&mut self.events.recent.log);
        self.feed_events(&mut ring, ctx, raw, &script, secret);
        self.events.recent.log = ring;
    }

    /// The ring follows the setting and the vault (DEV-156): started when the setting is on, ended when it is off, and emptied
    /// (started again) when the vault closes or another one opens.
    fn sync_recent(&mut self) {
        let vault = self.vault.as_ref().map(|v| v.root.clone());
        if !self.cfg.troubleshoot.recent_actions {
            if self.events.recent.log.is_on() {
                self.events.recent = Recent::default();
            }
        } else if !self.events.recent.log.is_on() || self.events.recent.vault != vault {
            self.events.recent.log.start_ring(false);
            self.events.recent.vault = vault;
        }
    }

    /// One frame of one log: its header, what the window shows, the steps of the script and the input of this frame.
    fn feed_events(&self, log: &mut EventLog, ctx: &egui::Context, raw: &egui::RawInput, script: &[ScriptEvent], secret: bool) {
        if !log.is_on() {
            return;
        }
        log.set_secret(secret);
        if log.needs_header() && !self.vault_load.is_loading() {
            log.write_header(&self.run_facts(ctx));
        }
        log.set_frame(self.frames);
        let content = log.content();
        log.observe(self.events_snapshot(ctx, content));
        if let Some(queue) = self.events.dev.as_ref().and_then(|d| d.spans.as_ref()).filter(|_| log.owner() == Some(Owner::Dev)) {
            for (name, phase) in queue.drain() {
                log.record(Event::Span { name: name.to_string(), phase });
            }
        }
        // what is taken in now is delivered to the frame that comes
        log.set_frame(self.frames + 1);
        for e in script {
            log.record(match e {
                ScriptEvent::Step { index, step } => Event::step(*index, step, content),
                ScriptEvent::Check { index, ok, message } => Event::check(*index, *ok, message.as_deref(), content),
            });
        }
        for input in Input::from_raw(&raw.events, content) {
            log.record(Event::Input(input));
        }
        // a frame with input while a secret is typed leaves its marker even when the input is no key (a click into the field)
        if secret && !raw.events.is_empty() {
            log.record(Event::Secret);
        }
    }

    /// The recent actions as they would be copied or attached to a report (header line, then one line per event), or `None` while
    /// the setting is off or nothing was kept. The feedback dialog of #1096 attaches this text, shown in full and switchable off.
    pub(crate) fn recent_actions_text(&self) -> Option<String> {
        self.events.recent.log.recent_text()
    }

    /// The window of "Copy recent actions": the lines exactly as they would be copied, with Copy and Close (DEV-158).
    pub(crate) fn recent_actions_window(&mut self, ctx: &egui::Context) {
        if !self.events.recent.window {
            return;
        }
        let Some(text) = self.recent_actions_text() else {
            self.events.recent.window = false;
            return;
        };
        let (mut open, mut close) = (true, false);
        egui::Window::new("Recent actions").open(&mut open).collapsible(false).default_width(560.0).show(ctx, |ui| {
            crate::theme::hint(ui, "Key names, clicks and which windows opened. No note text and no typed text. Shale does not send this anywhere.");
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut text.as_str()).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
            });
            ui.horizontal(|ui| {
                if ui.button("Copy").clicked() {
                    ctx.copy_text(text.clone());
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        self.events.recent.window = open && !close;
    }

    /// `--events <file>` of a script run (DEV-137): the event log goes to `path`, with typed text and note paths only if `content`.
    pub fn start_events_file(&mut self, path: &Path, content: bool) {
        if let Err(e) = self.events.start_file(path, Owner::Script, content, true) {
            eprintln!("shale: could not write the events {}: {e}", path.display());
            std::process::exit(1);
        }
    }

    /// Start the troubleshooting recording of the setting `input_log` (DEV-137): the event log without content, into
    /// [`crate::config::input_log_path`]. A run that has its own `--events` file keeps it.
    pub fn start_input_log(&mut self) {
        if matches!(self.events.owner(), Some(Owner::Script | Owner::Dev)) {
            return;
        }
        let path: PathBuf = crate::config::input_log_path();
        // the recording of the versions before the event log held typed text: that one file goes (owner decision 2026-12-13)
        if let Err(e) = std::fs::remove_file(path.with_file_name("input-debug.log")) {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!("shale: could not remove the old key recording: {e}");
            }
        }
        if let Err(e) = self.events.start_file(&path, Owner::InputLog, false, false) {
            eprintln!("shale: could not start the key recording {}: {e}", path.display());
        }
    }

    /// The start of a window with the setting `input_log` on: the recording, and a toast that says so, so that an old setting does not
    /// keep recording unnoticed. The start of the window is slow, so the toast gets a later start time to stay visible long enough (SEC-009).
    pub(super) fn start_input_log_at_launch(&mut self) {
        self.start_input_log();
        let text = format!(
            "Keyboard recording is on: the keys you press and where the mouse goes are written to {}, not the text you type. Nothing is written in password fields. Switch it off in Settings.",
            crate::config::input_log_path().display()
        );
        self.toasts.push((text, std::time::Instant::now() + std::time::Duration::from_secs(8)));
    }

    /// `--frame-log`: the frames of the window are written to this log (PERF-081).
    pub(crate) fn set_frame_log(&mut self, log: crate::frame_log::FrameLog) {
        self.events.frame_log = log;
    }

    /// `--dev` (DEV-150): the event log of this run, with every kind, into a new file of [`crate::events::dev::dir`]; the flow
    /// spans go into it too (DEV-152). A file that cannot be made ends the run with exit code 1, like `--events`.
    pub fn start_dev(&mut self, content: bool) {
        let spans = crate::events::spans::install();
        if let Err(e) = self.start_dev_in(&crate::events::dev::dir(), crate::scheduler::unix_now(), content, crate::events::dev::MAX_BYTES, spans) {
            eprintln!("shale: could not write the dev log: {e}");
            std::process::exit(1);
        }
    }

    /// The part of [`start_dev`](Self::start_dev) that needs no process-wide state: the folder, the time, the cap and the queue of
    /// spans are given. Makes the file, then keeps the newest [`crate::events::dev::KEEP`] logs of the folder (DEV-151).
    pub(crate) fn start_dev_in(&mut self, dir: &Path, secs: u64, content: bool, cap: u64, spans: Option<std::sync::Arc<crate::events::spans::Queue>>) -> std::io::Result<()> {
        let name = crate::events::dev::file_name(secs);
        self.events.start_dev_file(&dir.join(&name), content, cap)?;
        if let Err(e) = crate::events::dev::prune(dir, crate::events::dev::KEEP) {
            eprintln!("shale: could not remove old dev logs: {e}");
        }
        let folder = dir.file_name().map_or_else(String::new, |f| f.to_string_lossy().into_owned());
        self.events.dev = Some(Dev { content, place: format!("{folder}/{name}"), spans });
        Ok(())
    }

    /// The window closes: the blind-spot report (DEV-154) goes as the last line of the dev log and to stderr.
    pub(crate) fn finish_dev_log(&mut self) {
        if let Some(report) = self.events.finish_coverage() {
            eprintln!("{}", report.text());
        }
    }

    /// The start of the frame's drawing: the keys of the overlay are taken (KEY-082) and the banner of a `--dev` run is drawn (DEV-153).
    pub(super) fn observers_begin(&mut self, ui: &mut egui::Ui) {
        self.key_overlay_begin(ui.ctx());
        self.dev_banner(ui);
    }

    /// The end of the frame's drawing: the window of the recent actions (DEV-158) and the key overlay (KEY-082).
    pub(super) fn observers_end(&mut self, ctx: &egui::Context) {
        self.recent_actions_window(ctx);
        self.key_overlay_end(ctx);
    }

    /// The bar at the top of a `--dev` run (DEV-153); nothing in any other run.
    pub(crate) fn dev_banner(&self, ui: &mut egui::Ui) {
        let Some(dev) = &self.events.dev else { return };
        let text = format!("Dev logging on{} ({})", if dev.content { ", with content" } else { "" }, dev.place);
        let fill = crate::theme::palette().link_missing.gamma_multiply(0.25);
        egui::Panel::top("dev-banner").exact_size(22.0).resizable(false).frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(10, 2))).show(ui, |ui| {
            ui.label(egui::RichText::new(text).strong());
        });
    }
}
