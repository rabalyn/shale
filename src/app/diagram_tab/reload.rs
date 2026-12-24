//! A diagram whose file changed on disk (EXT-364, EXT-382): the tab looks at the file only when the **vault's own index** says its modification time is another one (the scan and the
//! system's file watcher of the vault already run; the tab polls nothing), takes the fingerprint on a job, and `reload::decide` says what to do: keep, open again, or the file is gone.
//! Opening again is `Session::reopen`: the page, the camera and the layers the person chose stay when the page still exists; a picture that is gone after it keeps what was on screen and the
//! tab says so; a failed reopen keeps the old diagram and says why. Nothing here writes the file.

use super::tab::{DiagramTab, DocFiles, Env, Stage, Why};
use crate::extension::diagram::{decide, Reload, Source};
use crate::vault::FileStamp;
use std::sync::mpsc::TryRecvError;

impl DiagramTab {
    /// Takes in the answers of the checks of the file and of a reopen, and starts a check when the index says the file changed.
    pub(super) fn poll_watch(&mut self, env: &Env) {
        self.poll_check(env);
        // (before the reopen: what it starts is taken in at the next tick)
        self.poll_reading();
        self.poll_reopen(env);
        // (with edits that are not written the file is not opened again: the write finds the change and keeps both)
        let idle = self.watch.check.is_none() && self.watch.reopen.is_none() && self.watch.reading.is_none() && !self.holds_edits();
        if matches!(self.stage, Stage::Open) && idle && env.indexed != self.watch.seen {
            self.watch.seen = env.indexed;
            self.look_at_file(env);
        }
    }

    /// The Reload button: the file is opened again whatever it looks like.
    pub(super) fn reload_now(&mut self, env: &Env) {
        if matches!(self.stage, Stage::Open) && !self.holds_edits() && self.watch.check.is_none() && self.watch.reopen.is_none() && self.watch.reading.is_none() {
            self.watch.force = true;
            self.look_at_file(env);
        }
    }

    /// The fingerprint of the file, taken on a job (a share can take seconds to answer).
    fn look_at_file(&mut self, env: &Env) {
        let (abs, ctx) = (env.abs.to_path_buf(), env.ctx.clone());
        self.watch.check = Some(crate::jobs::spawn(move || FileStamp::of(&abs), move || ctx.request_repaint()));
    }

    fn poll_check(&mut self, env: &Env) {
        let Some(rx) = &self.watch.check else { return };
        let now = match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Ok(now)) => now,
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                self.watch.check = None;
                self.watch.force = false;
                return;
            }
        };
        self.watch.check = None;
        let forced = std::mem::take(&mut self.watch.force);
        let verdict = if now.is_none() {
            Reload::Gone
        } else if forced {
            Reload::Reopen
        } else {
            decide(self.watch.opened.as_ref(), now.as_ref())
        };
        match verdict {
            Reload::Keep => self.notes.file_gone = false,
            Reload::Gone => self.notes.file_gone = true,
            // (an edit was made while the file was looked at: it is looked at again when the edits are written)
            Reload::Reopen if self.holds_edits() => self.watch.seen = None,
            Reload::Reopen => {
                self.notes.file_gone = false;
                if let Some(session) = &self.session {
                    self.watch.reopen = Some((session.reopen(Source::Path(env.abs.to_path_buf())), now));
                }
            }
        }
    }

    fn poll_reopen(&mut self, env: &Env) {
        let Some((reply, _)) = &mut self.watch.reopen else { return };
        let Some(result) = reply.poll() else { return };
        let Some((_, stamp)) = self.watch.reopen.take() else { return };
        match result {
            Ok(opened) => {
                self.watch.opened = stamp;
                self.notes.reload_error = None;
                if self.editable(&opened) && !self.holds_edits() {
                    self.watch.reading = Some(self.look_up(opened, env));
                } else {
                    self.reopened(opened, None);
                }
            }
            Err(e) => self.notes.reload_error = Some(e.to_string()),
        }
    }

    fn poll_reading(&mut self) {
        let Some(rx) = &self.watch.reading else { return };
        let looked = match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(looked) => looked.ok(),
            Err(TryRecvError::Disconnected) => None,
        };
        self.watch.reading = None;
        match looked {
            Some(looked) => self.reopened(looked.opened, Some(looked.files)),
            None => self.watch.seen = None,
        }
    }

    /// The file was opened again: the page shown stays when it still exists (else the first), the other pages are read again when they are shown, and the pictures of the page are
    /// asked for anew while the ones on screen stay until the new ones are there. A switch of the person to another page that is still on its way is not lost: that page is asked for
    /// (when it still exists, else the switch is dropped), and the page shown stays, marked old, until it arrives.
    pub(super) fn reopened(&mut self, opened: crate::extension::diagram::Opened, files: Option<DocFiles>) {
        let keep = self.current.clone().filter(|id| opened.pages.iter().any(|p| p.id == *id));
        let page = keep.clone().or_else(|| opened.pages.first().map(|p| p.id.clone()));
        let target = self.target.take().filter(|id| opened.pages.iter().any(|p| p.id == *id));
        if !self.holds_edits() {
            self.start_doc(&opened, files);
        }
        self.opened = Some(opened);
        self.notes.picture_gone = false;
        self.notes.page_error = None;
        self.cache.retain(|(k, _)| Some(k) == keep.as_ref());
        for (_, shown) in &mut self.cache {
            shown.stale = true;
        }
        if keep.is_none() {
            self.leave_page();
            self.current = None;
        }
        match (target, page) {
            (Some(id), _) => self.request_page(id, Why::Switch),
            (None, Some(id)) => {
                let why = if keep.is_some() { Why::Reload } else { Why::Switch };
                self.request_page(id, why);
            }
            (None, None) => self.stage = Stage::Error(crate::i18n::tr("diagram-no-pages")),
        }
    }
}
