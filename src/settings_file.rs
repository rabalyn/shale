//! The settings file as a tab of the window (CFG-011 to CFG-014): the text of
//! `~/.config/shale/config.toml` is edited like a note, but the file is not part of any vault, so
//! it makes no note, is not in the file tree and is not in the lists of open or recent files.
//! Saving it applies the settings; a file changed by another program is picked up, from an event of
//! the system's file watching, not by looking every second (CFG-013, PERF-022).

use crate::app::{ShaleApp, View};
use crate::config::{self, Config};
use crate::i18n::{tr, tr_args};
use crate::secrets::leaving::{Kind, Leaving};
use crate::theme;
use crate::vault::FileStamp;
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
    /// The bytes the file had when Shale last read or wrote it, or when the tab last looked at it: other bytes are a change made by another program, and the save of
    /// the tab replaces the file only if it still holds exactly these (CFG-095). Bytes, not a stamp: a compare that decides about a write is exact.
    base: Option<Vec<u8>>,
    /// The file as the last look found it (cheap to compare, see `FileStamp`).
    seen: Option<FileStamp>,
    /// The file on disk was told as one with an error (`say_broken`), and the settings are read-only until it is valid.
    broken: bool,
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
            broken: false,
            error: None,
            disk_changed: false,
            said: None,
        }
    }

    /// Take the file as it is on disk now, `fallback` when there is none.
    fn load(&mut self, path: &std::path::Path, fallback: impl FnOnce() -> String) {
        // the next look reads the file: whether the settings in use stand on what is loaded here is for the look to say (CFG-095)
        self.seen = None;
        let bytes = crate::fsutil::read(path).ok();
        self.base = bytes.clone();
        self.text = bytes.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_else(fallback);
        self.dirty = false;
        self.disk_changed = false;
        self.error = Config::parse_text(&self.text).err();
    }
}

/// Does a setting of `cfg` still use the account whose secrets `kind` names (CFG-096, #1547)? An entry of an add-on's accounts that this version cannot read counts, by its id.
fn uses_secret(cfg: &Config, kind: &Kind) -> bool {
    match kind {
        Kind::Mail { id } => cfg.mail_accounts.iter().any(|a| a.id == *id),
        Kind::Social { server, handle } => cfg.social_accounts.iter().any(|e| e.account.server == *server && e.account.handle == *handle),
        Kind::Login { id } => cfg.logins.iter().any(|l| l.id == *id),
        // (the token of a vault's Paperless server is settled by the save of that vault's settings, `app/paperless_token.rs`: this save leaves its notes waiting)
        Kind::Paperless { .. } => false,
        Kind::Addon { addon, account, .. } => has_addon_account(cfg, addon, account),
    }
}

/// Do the settings have account `account` of add-on `addon`? An entry that this version cannot read counts, by its id.
pub(crate) fn has_addon_account(cfg: &Config, addon: &str, account: &str) -> bool {
    let list = cfg.addons.get(addon).and_then(|table| table.get(crate::extension::accounts::model::KEY)).and_then(serde_json::Value::as_array);
    list.is_some_and(|accounts| accounts.iter().any(|a| a.get("id").and_then(serde_json::Value::as_str) == Some(account)))
}

/// Saves `cfg` (`Config::save`) and, when the settings file holds the settings afterwards (`SaveOutcome::in_file`: they were written, or the file already held them), lets go of the
/// keyring entries of the removed accounts that the settings do not use: on one job (the keyring may ask for a password), and an account that `cfg` has again (taken in from the file,
/// or added again) drops its note and keeps its secrets. A save that failed, a file that does not parse, read-only settings and no settings path leave the notes for the next save
/// that goes through (CFG-096, #1547). The one function every save of the window passes (`save_settings_merged`).
pub(crate) fn save_settings(cfg: &mut Config, leaving: &mut Leaving, out: &mut config::SaveOutcome) -> Result<(), String> {
    let saved = cfg.save(out);
    if out.in_file {
        if let Some(deletion) = leaving.settle(|kind| uses_secret(cfg, kind)) {
            start_deletion(deletion);
        }
    }
    saved
}

/// Runs a deletion of keyring entries on one job (the keyring may ask for a password, and another vault may be on a slow drive): the window's thread never waits for it.
pub(crate) fn start_deletion(deletion: crate::secrets::leaving::Deletion) {
    #[cfg(test)]
    {
        DELETIONS.with(|n| n.set(n.get() + 1));
    }
    crate::jobs::run(move || deletion.run(), |_| {});
}

#[cfg(test)]
thread_local! {
    /// Tests: how many deletions of keyring entries this thread's saves have started (a deletion runs on a job; that none was started is told without waiting).
    static DELETIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Tests: the number of deletions of keyring entries that saves on this thread have started.
#[cfg(test)]
pub(crate) fn deletions_started() -> usize {
    DELETIONS.with(std::cell::Cell::get)
}

impl ShaleApp {
    /// The first look at the file at the start (CFG-013): what the settings were loaded from is the known state, **the bytes of `Config`, not a second read**, so a change made
    /// between the load and this look is a change (CFG-095). There is no stamp yet, so the first look reads the file.
    pub(crate) fn settings_file_baseline(&mut self) {
        if self.keeps_config_file() && config::config_path().is_some() {
            self.sf.base = self.cfg.base_bytes().map(<[u8]>::to_vec);
            self.sf.seen = None;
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

    /// Everything that follows from settings in use that changed: the caches, the keymap, the key recording (`log_was_on`: it was on before).
    fn config_changed(&mut self, log_was_on: bool) {
        crate::data_usage::dialog::sanitize(&mut self.cfg.caches);
        if self.keymap.overrides() != self.cfg.keybindings {
            self.keymap = crate::keys::Keymap::from_overrides(&self.cfg.keybindings);
        }
        if self.cfg.troubleshoot.input_log && !log_was_on {
            self.start_input_log();
        }
    }

    /// Save the settings in use (`Config::save`: a change of another program is taken in first, never overwritten) and follow what that changed
    /// (CFG-095, #1534): the keymap, the key recording and the caches, and the person is told which settings changed here and in the file to different values (the file's
    /// is used), where a version of the file is kept, and that a file that does not parse is left as it is (the same message as `check_settings_file`, said once).
    /// An error is a save that did not happen; the words are for the caller to show.
    pub(crate) fn save_settings_merged(&mut self) -> Result<(), String> {
        let log_was_on = self.cfg.troubleshoot.input_log;
        let mut out = config::SaveOutcome::default();
        let saved = save_settings(&mut self.cfg, &mut self.leaving, &mut out);
        if out.in_file {
            self.forge_settings_saved();
        }
        if out.took_in {
            self.config_changed(log_was_on);
        }
        if let (Some(why), Some(path)) = (&out.broken, config::config_path()) {
            self.say_broken(&path, why);
        }
        self.tell_file_won(&out.file_won, &out.kept);
        saved
    }

    /// The settings file does not parse: nothing is taken in, Shale does not write it until it is valid again (CFG-014), and the person is told once.
    fn say_broken(&mut self, path: &Path, why: &str) {
        self.cfg.read_only = true;
        self.sf.broken = true;
        // the next look reads the file whatever its stamp says: it may be put back as it was
        self.sf.seen = None;
        let m = tr_args("settings-file-broken", &[("path", path.display().to_string().as_str()), ("why", why)]);
        if self.sf.said.as_deref() != Some(m.as_str()) {
            self.toast(m.clone());
        }
        self.sf.said = Some(m);
    }

    /// Tell the settings that were changed here and by another program to different values (the file's is used), and the versions of the file that are kept (CFG-095).
    fn tell_file_won(&mut self, won: &[String], kept: &[PathBuf]) {
        if !won.is_empty() {
            self.toast(tr_args("settings-file-won", &[("names", won.join(", ").as_str())]));
        }
        for k in kept {
            self.toast(tr_args("settings-file-kept", &[("path", k.display().to_string().as_str())]));
        }
    }

    /// Save the text of the tab as the settings file and use it (CFG-011). Text that is not
    /// valid settings is not written: the file stays as it was, the settings in use stay, the
    /// text stays in the tab and the problem is said (CFG-014). `manual`: someone asked, so
    /// the problem is always shown as a message.
    ///
    /// The file is replaced only if it still holds **exactly the bytes the tab knows** (`sf.base`), by a checked replace (CFG-095, #1534). Another content, found before or at
    /// the replace, writes nothing: the text stays in the tab, the new version is taken in and the person is told (`check_settings_file`). A version that the person was told about
    /// (`disk_changed`), or a file that does not parse, is replaced only by a Save by hand, and is kept first as `config.toml.conflict-<date>` (`vault_state::keep_copy`, owner-only,
    /// never over a copy); the autosave and the end of the program write over neither.
    ///
    /// What was changed in the window and is not in the file yet is merged with the text as with any other version of the file (`Config::take_in`): it stays and is written with
    /// the next save, and where the text changes the same setting the text's value is used and the setting is named.
    pub fn save_settings_file(&mut self, manual: bool) -> bool {
        let Some(path) = config::config_path() else { return false };
        if let Err(e) = Config::parse_text(&self.sf.text) {
            let m = format!("The settings were not saved, the file has an error: {e}");
            if manual || self.sf.said.as_deref() != Some(m.as_str()) {
                self.toast(m.clone());
            }
            self.sf.said = Some(m);
            self.sf.error = Some(e);
            return false;
        }
        let disk = match crate::fsutil::read(&path) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                self.toast(format!("Could not save the settings file: {e}"));
                return false;
            }
        };
        // (a save that failed after the replace left the text in the file: that is no other program's version)
        let ours = disk.as_deref() == Some(self.sf.text.as_bytes());
        if (disk.is_some() && disk != self.sf.base && !ours) || (!manual && self.sf.disk_changed) {
            return self.stop_for_other_version();
        }
        let broken = disk.as_deref().and_then(|d| Config::parse_bytes(d).err());
        if let (Some(why), false) = (&broken, manual) {
            // a file that does not parse is replaced by the person's own Save only
            self.sf.disk_changed = true;
            self.say_broken(&path, why);
            return false;
        }
        let text = self.sf.text.clone().into_bytes();
        if manual && (self.sf.disk_changed || broken.is_some()) && !self.keep_version(&path, disk.as_deref(), &text) {
            return false;
        }
        if !self.replace_tab_text(&path, disk.as_deref(), &text) {
            return false;
        }
        self.sf.base = Some(text.clone());
        self.sf.seen = None;
        self.sf.dirty = false;
        self.sf.disk_changed = false;
        self.sf.error = None;
        self.sf.said = None;
        self.sf.broken = false;
        let log_was_on = self.cfg.troubleshoot.input_log;
        match self.cfg.take_in(&text) {
            Ok(won) => {
                self.config_changed(log_was_on);
                self.tell_file_won(&won, &[]);
            }
            Err(why) => self.say_broken(&path, &why),
        }
        true
    }

    /// The file holds another version than the tab knows: nothing is written. It is taken in (the look sets `disk_changed` for the tab's own text and says the message), so the
    /// person is told about the version that a Save by hand would replace.
    fn stop_for_other_version(&mut self) -> bool {
        self.sf.seen = None;
        self.check_settings_file();
        self.sf.disk_changed = true;
        false
    }

    /// Keep the version `disk` of the file, which a Save by hand is about to replace, as `config.toml.conflict-<date>` beside it (once for one version) and tell where.
    /// False when it could not be kept: then nothing is written.
    fn keep_version(&mut self, path: &Path, disk: Option<&[u8]>, text: &[u8]) -> bool {
        let Some(version) = disk.filter(|d| *d != text) else { return true };
        match crate::vault_state::keep_copy(path, version, true) {
            Ok(copy) => {
                self.tell_file_won(&[], &[copy]);
                true
            }
            Err(e) => {
                self.toast(format!("The settings file was not replaced, its version could not be kept as a copy: {e}"));
                false
            }
        }
    }

    /// The checked replace of the file by the text of the tab, expecting `disk`. False when nothing of the text was written (an error is said; a file that another program saved
    /// in this moment is taken in as in `stop_for_other_version`). A version that could not be put back is kept beside the file and told.
    fn replace_tab_text(&mut self, path: &Path, disk: Option<&[u8]>, text: &[u8]) -> bool {
        if let Some(dir) = path.parent() {
            if let Err(e) = crate::fsutil::ensure_private_dir(dir) {
                self.toast(format!("Could not save the settings file: {e}"));
                return false;
            }
        }
        match crate::fsutil::replace_if_unchanged_private(path, disk, text) {
            Ok(crate::fsutil::Replaced::Done) => true,
            Ok(crate::fsutil::Replaced::Swapped { theirs }) => {
                let kept = config::keep_aside(path, &theirs);
                self.tell_file_won(&[], &[kept]);
                true
            }
            Ok(crate::fsutil::Replaced::Changed { kept }) => {
                if let Some(k) = kept {
                    let kept = config::keep_aside(path, &k);
                    self.tell_file_won(&[], &[kept]);
                }
                self.stop_for_other_version()
            }
            Err(e) => {
                self.toast(format!("Could not save the settings file: {e}"));
                false
            }
        }
    }

    /// Shale has written the settings itself (`save_config`): that is no change by another
    /// program, and a tab without text of its own shows the new file. Settings that are read-only were not written: the look follows the file then.
    pub(crate) fn settings_file_written(&mut self) {
        if self.cfg.read_only {
            return;
        }
        let Some(path) = config::config_path() else { return };
        if self.sf.dirty {
            // what the settings stand on now is the file as Shale merged or wrote it; the next look reads the file and sees what came after
            let now = self.cfg.base_bytes().map(<[u8]>::to_vec);
            self.sf.disk_changed |= self.sf.base != now;
            self.sf.base = now;
            self.sf.seen = None;
        } else {
            self.sf.load(&path, String::new);
        }
    }

    /// Look for a change of the file made by another program (CFG-013). A change is taken into the settings in use (`Config::take_in`, CFG-095): what was changed here is kept,
    /// and what was changed both here and in the file is the file's, and told by name. A file that does not parse is not taken in.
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
        if now.is_none() && self.sf.broken {
            // the file with the error was deleted: nothing is left to protect, the next save makes the file anew (and only if there still is none)
            (self.cfg.read_only, self.sf.broken, self.sf.said) = (false, false, None);
            return;
        }
        if now == self.sf.seen {
            return;
        }
        self.sf.seen = now;
        let Ok(bytes) = crate::fsutil::read(&path) else { return };
        // known: the settings in use stand on these bytes, or it is the file with an error that was told. The tab alone may know bytes that the settings do not stand on yet
        // (it loaded them), and a file with an error may be put back as it was
        let settled = if self.sf.broken { Config::parse_bytes(&bytes).is_err() } else { self.cfg.base_bytes() == Some(bytes.as_slice()) };
        if settled && self.sf.base.as_deref() == Some(bytes.as_slice()) {
            return;
        }
        self.sf.base = Some(bytes.clone());
        let log_was_on = self.cfg.troubleshoot.input_log;
        let taken = self.cfg.take_in(&bytes);
        match &taken {
            Ok(won) => {
                self.sf.said = None;
                self.sf.broken = false;
                self.config_changed(log_was_on);
                self.tell_file_won(won, &[]);
            }
            // never written over by Shale until it is valid again (CFG-014)
            Err(e) => self.say_broken(&path, e),
        }
        if self.sf.dirty {
            self.sf.disk_changed = true;
            self.toast("The settings file was changed by another program; the open tab keeps its own text until you load the file or save the tab");
        } else {
            self.sf.text = String::from_utf8_lossy(&bytes).into_owned();
            self.sf.error = taken.err();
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

    /// The end of the program: a valid text of the tab is saved now, like the autosave would. It is not the person's own Save, so it replaces neither a file with an error nor a
    /// version that another program wrote (CFG-095); the text that is left is rescued (CFG-015).
    pub(crate) fn settings_file_at_exit(&mut self) {
        if self.sf.dirty && !self.sf.disk_changed {
            self.save_settings_file(false);
        }
    }

    /// The step of `keep_texts` (the check of a close and the end of the program, DATA-037): the tab is saved ([`Self::settings_file_at_exit`]). When that took in another version
    /// of the file, a setting that was changed in the window may have got the file's value: the settings are saved now and such a change is rescued, because what comes after
    /// sees only the merged settings (CFG-095).
    pub(crate) fn settings_tab_keep(&mut self) {
        if !self.sf.dirty {
            return;
        }
        let before = self.keeps_config_file().then(|| self.cfg.clone());
        self.settings_file_at_exit();
        if before.as_ref().is_some_and(|b| b.base_bytes() != self.cfg.base_bytes()) {
            self.save_config_at_exit(before.as_ref());
        }
    }

    /// The end of the program: the settings are saved like always (`save_config`: a change of another program is kept, nothing is asked). Nobody reads a message any more, so
    /// what was changed in the window (`before`: the settings before the saves of the end) and is not in the file now goes to the recovery folder as
    /// `settings/unsaved-settings.toml`, and the next start tells it (CFG-095, DATA-011): the file does not parse, the save failed, or the value of the other program was used.
    pub(crate) fn save_config_at_exit(&mut self, before: Option<&Config>) {
        self.save_config();
        let (Some(before), Some(path)) = (before, config::config_path()) else { return };
        let disk = crate::fsutil::read(&path).ok();
        let Some(text) = before.unsaved_text(disk.as_deref()) else { return };
        match self.place_text("settings-window", Path::new("settings/unsaved-settings.toml"), text.as_bytes()) {
            Ok(_) => eprintln!("some settings could not be saved; they are in the recovery folder"),
            Err(e) => eprintln!("some settings could not be saved and could not be rescued either: {e}"),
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
                ui.label(egui::RichText::new(tr("settings-file-tab-changed")).color(theme::palette().link_missing).size(12.0));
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
