//! The settings file as a tab of the window (CFG-011 to CFG-014): the text of
//! `~/.config/shale/config.toml` is edited like a note, but the file is not part of any vault, so
//! it makes no note, is not in the file tree and is not in the lists of open or recent files.
//! Saving it applies the settings; a file changed by another program is picked up, from an event of
//! the system's file watching, not by looking every second (CFG-013, PERF-022).

use crate::app::{ShaleApp, View};
use crate::config::{self, Config};
use crate::theme;
use crate::vault::{FileStamp, Stamp};
use crate::vault_watch::{self, Signal, Sink};
use eframe::egui::{self, Ui};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the text of the tab rests before it is saved by itself.
const AUTOSAVE_AFTER: Duration = Duration::from_millis(800);

/// How often the thread that stands in for the file watching looks at the file's stamp (PERF-022).
/// It runs off the UI thread and wakes the window only when the stamp changed.
const STAMP_EVERY: Duration = Duration::from_secs(1);

/// Tests: how long the stamp thread waits before its first look, to show what a change in that gap does.
#[cfg(test)]
static START_DELAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Tests: the stamp thread of the next watching sleeps `by` before it looks at the file the first time.
#[cfg(test)]
pub(crate) fn delay_stamp_thread(by: Duration) {
    START_DELAY_MS.store(by.as_millis() as u64, Ordering::SeqCst);
}

/// What tells the window that the file may have changed (PERF-022): the system's watching of the
/// folder of the file (an editor replaces a file by a rename, so the folder, not the file), or, where
/// that cannot be had, a thread that compares the file's stamp once a second. Either one sets `changed`
/// and wakes the window; a window that nothing wakes does not look.
struct Watch {
    changed: Arc<AtomicBool>,
    /// The system's watching says it can no longer be trusted (it failed, or its folder was removed or replaced).
    lost: Arc<AtomicBool>,
    /// The system's watching, while it runs.
    _events: Option<vault_watch::Watcher>,
    /// Ends the thread of the stand-in when the watching is dropped.
    stop: Arc<AtomicBool>,
    file: PathBuf,
    ctx: egui::Context,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Watch {
    /// Watch the folder of `file`; the first look is due at once (what changed before the watching began).
    /// A file that is a symlink (dotfiles) is watched by its stamp, which follows the link: an event of
    /// the link's folder does not say that the target changed (PERF-022).
    fn start(file: &Path, ctx: &egui::Context) -> Watch {
        let changed = Arc::new(AtomicBool::new(true));
        let lost = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let is_link = std::fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_symlink());
        let dir = file.parent().filter(|_| !is_link).map(Path::to_path_buf);
        let events = dir.and_then(|dir| Self::watch_dir(&dir, file, &changed, &lost, ctx));
        let watch = Watch { changed, lost, _events: events, stop, file: file.to_path_buf(), ctx: ctx.clone() };
        if watch._events.is_none() {
            watch.poll_stamps();
        }
        watch
    }

    /// The system's watching of `dir`, which tells about the file `file` and about the folder itself.
    fn watch_dir(dir: &Path, file: &Path, changed: &Arc<AtomicBool>, lost: &Arc<AtomicBool>, ctx: &egui::Context) -> Option<vault_watch::Watcher> {
        let name = file.file_name().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
        let folder = dir.canonicalize().ok();
        let (flag, gone, wake) = (changed.clone(), lost.clone(), ctx.clone());
        let sink: Sink = Arc::new(move |signal| {
            let (ours, dead) = match &signal {
                Signal::Changed(paths) => (paths.iter().any(|p| p.file_name().is_some_and(|n| *n == name)), paths.iter().any(|p| Some(p) == folder.as_ref())),
                Signal::Rescan => (true, false),
                Signal::Failed(_) => (true, true),
            };
            if dead {
                gone.store(true, Ordering::SeqCst);
            }
            if ours || dead {
                flag.store(true, Ordering::SeqCst);
                wake.request_repaint();
            }
        });
        vault_watch::start_dir(dir, sink).ok()
    }

    /// The watching failed or its folder was removed or replaced: the stand-in takes over (PERF-022).
    fn fall_back(&mut self) {
        if self.lost.swap(false, Ordering::SeqCst) && self._events.take().is_some() {
            self.poll_stamps();
        }
    }

    /// Tests: the watching is the stand-in that compares stamps.
    #[cfg(test)]
    fn by_stamps(&self) -> bool {
        self._events.is_none()
    }

    /// The stand-in: a thread looks at the stamp of the file (which follows a symlink) and wakes the window when it changed.
    ///
    /// The first stamp is taken here, before the thread exists, and the window looks once itself when this is called (`changed`):
    /// a change made before a slow thread gets to run is neither taken for the known state nor missed (PERF-022).
    fn poll_stamps(&self) {
        let (file, changed, ctx, stop) = (self.file.clone(), self.changed.clone(), self.ctx.clone(), self.stop.clone());
        let mut seen = FileStamp::of(&file);
        changed.store(true, Ordering::SeqCst);
        std::thread::spawn(move || {
            #[cfg(test)]
            std::thread::sleep(Duration::from_millis(START_DELAY_MS.load(Ordering::SeqCst)));
            while !stop.load(Ordering::SeqCst) {
                std::thread::sleep(STAMP_EVERY);
                let now = FileStamp::of(&file);
                if now != seen && !stop.load(Ordering::SeqCst) {
                    seen = now;
                    changed.store(true, Ordering::SeqCst);
                    ctx.request_repaint();
                }
            }
        });
    }
}

/// The text of the settings file in the tab, and what is known about the file on disk.
pub struct SettingsFile {
    /// What the editor shows.
    pub text: String,
    /// The text has changes that are not in the file.
    pub dirty: bool,
    pub(crate) last_edit: Instant,
    /// The watching of the file, started with the first frame that keeps a settings file.
    watch: Option<Watch>,
    /// How often the file was looked at, for the tests.
    #[cfg(test)]
    pub(crate) looks: u64,
    /// The content the file had when Shale last read or wrote it: another content is a change
    /// made by another program.
    base: Option<Stamp>,
    /// The file as the last look found it (cheap to compare, see `FileStamp`).
    seen: Option<FileStamp>,
    /// Why `text` is not valid settings, or why the file on disk is not.
    pub error: Option<String>,
    /// The file changed on disk while the tab had text of its own that is not saved.
    pub disk_changed: bool,
    /// The last problem that was shown as a message, so it is said once.
    said: Option<String>,
}

impl SettingsFile {
    pub fn new() -> SettingsFile {
        SettingsFile {
            text: String::new(),
            dirty: false,
            last_edit: crate::scheduler::now(),
            watch: None,
            #[cfg(test)]
            looks: 0,
            base: None,
            seen: None,
            error: None,
            disk_changed: false,
            said: None,
        }
    }

    /// Take the file as it is on disk now, `fallback` when there is none.
    fn load(&mut self, path: &std::path::Path, fallback: impl FnOnce() -> String) {
        let bytes = crate::fsutil::read(path).ok();
        self.base = bytes.as_deref().map(Stamp::of_bytes);
        self.seen = FileStamp::of(path);
        self.text = bytes.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_else(fallback);
        self.dirty = false;
        self.disk_changed = false;
        self.error = Config::parse_text(&self.text).err();
    }

    /// Only note what is on disk (the tab does not exist yet, or shows something else).
    fn mark(&mut self, path: &std::path::Path) {
        self.base = crate::fsutil::read(path).ok().as_deref().map(Stamp::of_bytes);
        self.seen = FileStamp::of(path);
    }
}

impl ShaleApp {
    /// The first look at the file at the start: what is there now is not a change (CFG-013).
    pub(crate) fn settings_file_baseline(&mut self) {
        if let (true, Some(p)) = (self.keeps_config_file(), config::config_path()) {
            self.sf.mark(&p);
        }
    }

    /// Open the settings file in a tab (CFG-011). A text typed there and not saved yet stays.
    pub fn open_settings_file(&mut self) {
        let Some(path) = config::config_path().filter(|_| self.keeps_config_file()) else {
            self.toast("Settings are not kept in this mode, so there is no settings file");
            return;
        };
        self.save_config();
        if !self.sf.dirty {
            self.sf.load(&path, || self.cfg.file_text());
        }
        self.show_view(View::SettingsFile, false);
    }

    /// Put `new` in place of the settings in use, and everything that follows from them.
    fn apply_config(&mut self, mut new: Config) {
        new.load_secrets();
        crate::data_usage::dialog::sanitize(&mut new.caches);
        if self.keymap.overrides() != new.keybindings {
            self.keymap = crate::keys::Keymap::from_overrides(&new.keybindings);
        }
        let log_was_on = self.cfg.troubleshoot.input_log;
        self.cfg = new;
        if self.cfg.troubleshoot.input_log && !log_was_on {
            self.start_input_log();
        }
    }

    /// Save the text of the tab as the settings file and use it (CFG-011). Text that is not
    /// valid settings is not written: the file stays as it was, the settings in use stay, the
    /// text stays in the tab and the problem is said (CFG-014). `manual`: someone asked, so
    /// the problem is always shown as a message.
    pub fn save_settings_file(&mut self, manual: bool) -> bool {
        let Some(path) = config::config_path() else { return false };
        let (mut new, newer) = match Config::parse_text(&self.sf.text) {
            Ok(ok) => ok,
            Err(e) => {
                let m = format!("The settings were not saved, the file has an error: {e}");
                if manual || self.sf.said.as_deref() != Some(m.as_str()) {
                    self.toast(m.clone());
                }
                self.sf.said = Some(m);
                self.sf.error = Some(e);
                return false;
            }
        };
        if let Err(e) = config::write_private(&path, self.sf.text.as_bytes()) {
            self.toast(format!("Could not save the settings file: {e}"));
            return false;
        }
        self.sf.mark(&path);
        self.sf.dirty = false;
        self.sf.disk_changed = false;
        self.sf.error = None;
        self.sf.said = None;
        new.read_only = newer;
        self.apply_config(new);
        true
    }

    /// Shale has written the settings itself (`save_config`): that is no change by another
    /// program, and a tab without text of its own shows the new file.
    pub(crate) fn settings_file_written(&mut self) {
        let Some(path) = config::config_path() else { return };
        if self.sf.dirty {
            let was = self.sf.base;
            self.sf.mark(&path);
            self.sf.disk_changed |= was != self.sf.base;
        } else {
            self.sf.load(&path, String::new);
        }
    }

    /// Look for a change of the file made by another program (CFG-013).
    pub fn check_settings_file(&mut self) {
        if !self.keeps_config_file() {
            return;
        }
        #[cfg(test)]
        {
            self.sf.looks += 1;
        }
        let Some(path) = config::config_path() else { return };
        let now = FileStamp::of(&path);
        if now == self.sf.seen {
            return;
        }
        self.sf.seen = now;
        let Ok(bytes) = crate::fsutil::read(&path) else { return };
        let stamp = Stamp::of_bytes(&bytes);
        if self.sf.base == Some(stamp) {
            return;
        }
        self.sf.base = Some(stamp);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let parsed = Config::parse_text(&text);
        match &parsed {
            Ok(_) => self.sf.said = None,
            Err(e) => {
                // never written over by Shale until it is valid again (CFG-014)
                self.cfg.read_only = true;
                let m = format!("The settings file {} has an error and is not used until it is fixed: {e}", path.display());
                if self.sf.said.as_deref() != Some(m.as_str()) {
                    self.toast(m.clone());
                }
                self.sf.said = Some(m);
            }
        }
        if let Ok((mut new, newer)) = parsed.clone() {
            new.read_only = newer;
            self.apply_config(new);
        }
        if self.sf.dirty {
            self.sf.disk_changed = true;
            self.toast("The settings file was changed by another program; the open tab keeps its own text until you load the file or save the tab");
        } else {
            self.sf.text = text;
            self.sf.error = parsed.err();
        }
    }

    /// Every frame: the file is looked at when the watching said it may have changed, and a text
    /// that rests and is valid is saved. The frame is asked for by the watching and by the due time
    /// of the rest ([`ShaleApp::settings_file_due`]), not by a timer of its own (PERF-022).
    pub(crate) fn settings_file_tick(&mut self, ctx: &egui::Context) {
        if !self.keeps_config_file() {
            return;
        }
        if self.sf.watch.is_none() {
            self.sf.watch = config::config_path().map(|p| Watch::start(&p, ctx));
        }
        if let Some(w) = self.sf.watch.as_mut() {
            w.fall_back();
        }
        if self.sf.watch.as_ref().is_some_and(|w| w.changed.swap(false, Ordering::SeqCst)) {
            self.check_settings_file();
        }
        self.settings_file_flush(false);
    }

    /// Tests: the settings file is watched by comparing stamps, not by the system's events.
    #[cfg(test)]
    pub(crate) fn watched_by_stamps(&self) -> bool {
        self.sf.watch.as_ref().is_some_and(Watch::by_stamps)
    }

    /// Tests: the system's watching reported that it is lost (as `Signal::Failed` does).
    #[cfg(test)]
    pub(crate) fn lose_settings_watch(&self) {
        if let Some(w) = &self.sf.watch {
            w.lost.store(true, Ordering::SeqCst);
            w.ctx.request_repaint();
        }
    }

    /// When the text of the tab has rested long enough to be saved by itself (PERF-021).
    pub(crate) fn settings_file_due(&self) -> Option<Instant> {
        let waits = self.keeps_config_file() && self.sf.dirty && !self.sf.disk_changed && self.sf.error.is_none();
        waits.then(|| self.sf.last_edit + AUTOSAVE_AFTER)
    }

    /// Save the text of the tab when it has changes that are valid. `now`: do not wait for it to rest.
    pub(crate) fn settings_file_flush(&mut self, now: bool) {
        let ready = self.sf.dirty && !self.sf.disk_changed && (now || crate::scheduler::now().saturating_duration_since(self.sf.last_edit) >= AUTOSAVE_AFTER);
        if ready && (self.sf.error.is_none() || now) {
            self.save_settings_file(now);
        }
    }

    /// The tab of the settings file.
    pub(crate) fn settings_file_view(&mut self, ui: &mut Ui) {
        let path = config::config_path().map(|p| p.display().to_string()).unwrap_or_default();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(path).color(theme::palette().muted).size(12.0));
            if ui.add_enabled(self.sf.dirty, egui::Button::new("Save")).on_hover_text("Save the file and use the settings (Ctrl+S)").clicked() {
                self.save_settings_file(true);
            }
            ui.label(egui::RichText::new(if self.sf.dirty { "Not saved yet" } else { "Saved" }).color(theme::palette().muted).size(12.0));
        });
        if let Some(e) = &self.sf.error {
            ui.label(egui::RichText::new(format!("This text is not valid settings, so it is not used: {e}")).color(theme::palette().link_missing).size(12.0));
        }
        if self.sf.disk_changed {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("The file was changed by another program. Saving here replaces its text.").color(theme::palette().link_missing).size(12.0));
                if ui.button("Load the file from disk").clicked() {
                    if let Some(p) = config::config_path() {
                        self.sf.load(&p, || self.cfg.file_text());
                    }
                }
            });
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let edit = egui::TextEdit::multiline(&mut self.sf.text).id_salt("settings-file-text").font(egui::TextStyle::Monospace).code_editor().desired_width(f32::INFINITY).desired_rows(30).lock_focus(true);
            if ui.add(edit).changed() {
                self.sf.dirty = true;
                self.sf.last_edit = crate::scheduler::now();
                self.sf.error = Config::parse_text(&self.sf.text).err();
            }
        });
    }
}
