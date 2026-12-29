//! Keeping the text that the person typed (DATA-011, DATA-033, DATA-037): the one function ([`ShaleApp::keep_texts`]) that saves what can be saved, puts what
//! could not be saved into the recovery folder, and returns what is kept in no place at all.
//!
//! The end of the program (`program_end::end_saves`) and the check of a close (`close_hold`) both call it, so there is no second list of texts: the chat saves that wait, the open notes,
//! drawings and text files, the text of the settings tab, the text of the open dialog, the mail draft, the unsent post and the unsent forge texts. It knows nothing of a close request,
//! the window or the chat; how long it waits for the lock of the vault's files is a parameter. One step differs between the two callers: a chat save that still waits for a sync is
//! only listed by the check, and finished or put into the recovery folder by the end (`archive_keep`, CHAT-581).
//!
//! **No second copy.** [`Placed`] remembers, for each text (by a stable id), the file it was put in. A text counts as kept when that file can be read now and holds
//! exactly these bytes (the file is read and compared, never a flag or a hash). Otherwise it is put in a new file: an old one is never overwritten or removed. So a
//! second call after a call that worked writes nothing, and a text that changed since is written again.

use super::ShaleApp;
use crate::i18n::{tr, tr_args};
use crate::vault::rel_to_string;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A text of the person that is kept in no file now.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Unkept {
    /// Stable between two checks: the kind of the text and its path (`file:Notes/A.md`, `settings`, `dialog`, `mail-draft`, `post`, `forge:…`, `chat-save:…`, `step:…`).
    pub(crate) id: String,
    /// What the person knows it as: the path in the vault, "Settings file", the name of the dialog.
    pub(crate) name: String,
    /// One short reason.
    pub(crate) why: String,
    /// Where a copy of it goes below a folder (the safe relative path of the recovery folder).
    pub(crate) rel: PathBuf,
    /// The bytes of now. None: there is nothing to copy (a drawing that cannot be turned into bytes, a step that failed).
    pub(crate) bytes: Option<Vec<u8>>,
    /// It is not lost yet: it waits (a chat save that waits for the sync, CHAT-581), and the window can close by itself when it is done.
    pub(crate) waits: bool,
}

/// Never the text, and not the name either (a mail's subject is typed text): the id and the reason.
impl std::fmt::Debug for Unkept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unkept").field("id", &self.id).field("why", &self.why).finish_non_exhaustive()
    }
}

impl Unkept {
    pub(crate) fn new(id: &str, name: String, why: String, rel: PathBuf, bytes: Option<Vec<u8>>) -> Unkept {
        Unkept { id: id.to_string(), name, why, rel, bytes, waits: false }
    }

    /// A step that failed (panicked): what it was to keep is not known to be kept.
    fn failed(what: &str, name: String) -> Unkept {
        Unkept::new(&format!("step:{what}"), name, tr("keep-why-failed"), PathBuf::new(), None)
    }
}

/// Where the text of each id was put (the newest last), for the next call: the recovery file or the copy that the person made.
#[derive(Default)]
pub(crate) struct Placed {
    /// per text, the newest last; `true`: a copy that the person made, which Shale never removes
    files: HashMap<String, Vec<(PathBuf, bool)>>,
}

impl Placed {
    /// The text of `id` was put in `file` of the recovery folder.
    pub(crate) fn remember(&mut self, id: &str, file: PathBuf) {
        self.files.entry(id.to_string()).or_default().push((file, false));
    }

    /// The text of `id` was put in `file` by the person ("Save a copy elsewhere…").
    pub(crate) fn remember_copy(&mut self, id: &str, file: PathBuf) {
        self.files.entry(id.to_string()).or_default().push((file, true));
    }

    /// The recovery files the text `id` was put in, for a text that has a file of its own now. All its places are forgotten, the person's copies among them.
    pub(crate) fn take_rescued(&mut self, id: &str) -> Vec<PathBuf> {
        self.files.remove(id).unwrap_or_default().into_iter().filter(|(_, by_person)| !by_person).map(|(file, _)| file).collect()
    }

    /// The file that holds exactly `bytes` for the text `id`, read now; none when it was never put anywhere, or the file is gone, unreadable or different.
    pub(crate) fn holds(&self, id: &str, bytes: &[u8]) -> Option<PathBuf> {
        let (file, _) = self.files.get(id)?.last()?;
        (crate::fsutil::read(file).ok()? == bytes).then(|| file.clone())
    }
}

/// The id of an open buffer (a note, a drawing or a text file) at `rel`.
pub(super) fn buffer_id(rel: &Path) -> String {
    format!("file:{}", rel_to_string(rel))
}

/// The reason of a failed write, short: a full disk is said so.
pub(crate) fn why_of(e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::StorageFull {
        tr("keep-why-full")
    } else {
        e.to_string()
    }
}

/// A text to keep.
struct Text {
    id: String,
    name: String,
    rel: PathBuf,
    bytes: Vec<u8>,
}

impl Text {
    fn unkept(self, why: String) -> Unkept {
        Unkept::new(&self.id, self.name, why, self.rel, Some(self.bytes))
    }
}

impl ShaleApp {
    /// Save what can be saved and put the rest into the recovery folder; what is kept in no place is returned, so that the caller can ask. Each step stands apart: one that
    /// panics is a text of its own that is not known to be kept. `wait` is the longest a wait for the lock of the vault's files takes (what the window's own
    /// waits are, and the settings of the vault, are restored afterwards). It does not run the updates of the group lists in closed notes: nothing typed is lost there (PPL-057).
    pub(crate) fn keep_texts(&mut self, wait: Duration) -> Vec<Unkept> {
        let before = (self.tree_wait, self.sync.tree_wait);
        let wait = self.sync.tree_wait.unwrap_or(self.tree_wait).min(wait);
        self.tree_wait = self.tree_wait.min(wait);
        self.sync.tree_wait = Some(wait);
        let mut out = Vec::new();
        // the chat saves that wait, before the open files: one may land in an open note (CHAT-581)
        self.keep_step(&mut out, "the chat saves that wait", tr("keep-name-chat-step"), ShaleApp::archive_keep);
        self.keep_step(&mut out, "the open files", tr("keep-name-files"), |a| {
            // (with nothing unsaved there is nothing to wait for: no lock is asked for, and no message that a sync is in the way)
            if !a.dirty_buffers().is_empty() {
                // (what stays unsaved goes to the recovery folder in the next steps, DATA-011)
                if !wait.is_zero() {
                    a.settle_diagrams(wait.min(super::diagram_save::LEAVE_LIMIT));
                }
                let _ = a.flush_all();
            }
            Vec::new()
        });
        // a valid text of the settings tab is saved now; what is left is rescued (CFG-015)
        self.keep_step(&mut out, "the text of the settings tab", tr("keep-name-settings"), |a| {
            a.settings_tab_keep();
            Vec::new()
        });
        // what is still unsaved (the lock was not free, a save failed) goes to the recovery folder: it takes no lock (DATA-011)
        self.keep_step(&mut out, "the rescue of unsaved text", tr("keep-name-rescue"), |a| a.rescue_unsaved().1);
        // the text typed in a dialog that is open goes there too; what is typed in an account dialog never does (DATA-033)
        self.keep_step(&mut out, "the text of the open dialog", tr("keep-name-dialog-step"), ShaleApp::keep_dialog_text_at_exit);
        self.keep_step(&mut out, "the mail draft", tr("keep-name-mail-plain"), ShaleApp::keep_mail_draft);
        self.keep_step(&mut out, "the unsent post", tr("keep-name-post"), ShaleApp::keep_post_at_exit);
        self.keep_step(&mut out, "the unsent forge texts", tr("keep-name-forge"), ShaleApp::keep_forge_drafts);
        (self.tree_wait, self.sync.tree_wait) = before;
        out
    }

    /// One step of [`ShaleApp::keep_texts`]: what it could not keep is added to `out`; when it panics, the step itself is.
    fn keep_step(&mut self, out: &mut Vec<Unkept>, what: &str, name: String, f: impl FnOnce(&mut ShaleApp) -> Vec<Unkept>) {
        match self.catch_step(what, f) {
            Ok(mut found) => out.append(&mut found),
            Err(e) => {
                eprintln!("shale: the end of the program could not finish {what}: {e}");
                out.push(Unkept::failed(what, name));
            }
        }
    }

    /// Put the bytes of the text `id` into the recovery folder under `rel`, unless the file it was put in earlier still holds exactly these bytes. The path of the
    /// file, or why it could not be written.
    pub(crate) fn place_text(&mut self, id: &str, rel: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
        if let Some(file) = self.close_hold.placed.holds(id, bytes) {
            return Ok(file);
        }
        match crate::recovery::rescue(&self.recovery.root, &crate::today::today_string(), rel, bytes) {
            Ok(file) => {
                self.close_hold.placed.remember(id, file.clone());
                Ok(file)
            }
            Err(e) => Err(why_of(&e)),
        }
    }

    /// At exit: what still could not be saved goes to the recovery folder instead of being lost (DATA-011, and the text of the settings tab, CFG-015). The first value
    /// is where each text went (a file that an earlier call made is the same, DATA-037), the second what is kept in no place. Failures are told on stderr.
    pub(crate) fn rescue_unsaved(&mut self) -> (Vec<PathBuf>, Vec<Unkept>) {
        // every kind of buffer, from the one list (#1369)
        let (buffers, problems) = self.buffers_to_rescue();
        let mut unkept = Vec::new();
        for (rel, message) in problems {
            eprintln!("{message}");
            unkept.push(Unkept::new(&buffer_id(&rel), rel_to_string(&rel), tr("keep-why-no-bytes"), rel, None));
        }
        let mut texts: Vec<Text> = buffers.into_iter().map(|(rel, bytes)| Text { id: buffer_id(&rel), name: rel_to_string(&rel), rel, bytes }).collect();
        // the settings tab: text with an error, or kept while the file changed outside (CFG-015)
        if self.sf.dirty {
            texts.push(Text { id: "settings".into(), name: tr("keep-name-settings"), rel: PathBuf::from("settings/config.toml"), bytes: self.sf.text.clone().into_bytes() });
        }
        let mut paths = Vec::new();
        for text in texts {
            match self.place_text(&text.id, &text.rel, &text.bytes) {
                Ok(p) => paths.push(p),
                Err(why) => {
                    eprintln!("could not save “{}” and could not rescue it either: {why}", text.name);
                    unkept.push(text.unkept(why));
                }
            }
        }
        (paths, unkept)
    }

    /// How long [`ShaleApp::keep_texts`] waits for the lock of the vault's files; one rule for the check of a close and for the end of the program. None when the person gave
    /// the texts up (a close after "Close without them" never waits for a lock), and one try when every unsaved buffer is already in a file with its bytes of now (the
    /// chat sends `Close` every frame while it leaves: not a wait per frame). Else `normal`, the window's usual wait. Only the open files need the lock: the settings
    /// tab, the dialog, the mail draft, the post and the forge texts take none, so the zero wait holds also when no buffer is unsaved.
    pub(crate) fn keep_lock_wait(&self, given_up: bool, normal: Duration) -> Duration {
        if given_up || self.buffers_all_placed() {
            Duration::ZERO
        } else {
            normal
        }
    }

    /// Is every unsaved buffer in a file of the recovery folder or of a copy, with exactly its bytes of now? (Nothing unsaved is such a case too.)
    pub(crate) fn buffers_all_placed(&self) -> bool {
        let (buffers, problems) = self.buffers_to_rescue();
        problems.is_empty() && buffers.iter().all(|(rel, bytes)| self.close_hold.placed.holds(&buffer_id(rel), bytes).is_some())
    }

    /// The post that is being written (SOC-085): what the window has not written yet is written now, in the folder of the data (never in a vault, so no lock of the vault's
    /// files is taken, and no program is started). When that fails the text goes to the recovery folder, as the mail draft does; when that fails too the post is returned.
    pub(crate) fn keep_post_at_exit(&mut self) -> Vec<Unkept> {
        let accounts = self.cfg.social_accounts.clone();
        let Err(e) = self.social.keep_flush(&accounts) else { return Vec::new() };
        // the box, or the parked box when its account or tab was gone (#1511)
        let text = self.social.unsent_text();
        let rel = PathBuf::from("social-post.txt");
        match self.place_text("post", &rel, text.as_bytes()) {
            Ok(_) => {
                eprintln!("the post that was being written could not be kept ({e}); its text is in the recovery folder");
                Vec::new()
            }
            Err(why) => {
                eprintln!("the post that was being written could not be kept ({e}) and could not be rescued either: {why}");
                vec![Unkept::new("post", tr("keep-name-post"), why, rel, Some(text.into_bytes()))]
            }
        }
    }

    /// The comments, issues and pull requests that are being written in the forge views (FRG-187): what waits for its write is written now into the file of the drafts, in
    /// the folder of the data (never in a vault, no lock, no program). A text that cannot be kept there goes to the recovery folder, each in a file of its own, and one that
    /// cannot be kept there either is returned. The words on stderr never hold a text.
    fn keep_forge_drafts(&mut self) -> Vec<Unkept> {
        self.forge.flush_drafts();
        let mut unkept = Vec::new();
        for text in self.forge.composer.unsaved() {
            let (id, rel) = (format!("forge:{}", text.id), PathBuf::from(text.file));
            match self.place_text(&id, &rel, text.text.as_bytes()) {
                Ok(_) => eprintln!("a text for a forge that was not sent could not be kept; it is in the recovery folder"),
                Err(why) => {
                    eprintln!("a text for a forge that was not sent could not be kept and could not be rescued either: {why}");
                    unkept.push(Unkept::new(&id, tr_args("keep-name-forge-text", &[("target", text.target.as_str())]), why, rel, Some(text.text.into_bytes())));
                }
            }
        }
        unkept
    }

    /// The mail draft that is open is saved; when that fails its text goes to the recovery folder (MAIL-201), and when that fails too it is returned.
    fn keep_mail_draft(&mut self) -> Vec<Unkept> {
        let Err(e) = self.mail.flush_draft() else { return Vec::new() };
        // `flush_draft` fails only for a draft that has content (it returns Ok for one without), and `draft_rescue_text` is none only for one without: so none here means
        // that the draft was emptied between the two calls, and there is no text to lose
        let Some((rel, text)) = self.mail.draft_rescue_text() else {
            eprintln!("the mail draft could not be saved: {e}");
            return Vec::new();
        };
        match self.place_text("mail-draft", &rel, text.as_bytes()) {
            Ok(_) => {
                eprintln!("the mail draft could not be saved ({e}); its text is in the recovery folder");
                Vec::new()
            }
            Err(why) => {
                eprintln!("the mail draft could not be saved ({e}) and could not be rescued either: {why}");
                let name = match self.mail.draft_subject().filter(|s| !s.trim().is_empty()) {
                    Some(subject) => tr_args("keep-name-mail", &[("subject", subject.as_str())]),
                    None => tr("keep-name-mail-plain"),
                };
                vec![Unkept::new("mail-draft", name, why, rel, Some(text.into_bytes()))]
            }
        }
    }
}
