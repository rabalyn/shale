//! A download picked in the list of a link source (#1584, EXT-441, EXT-447 to EXT-452): the consent to write a fetched file into the vault, the
//! job that fetches and remakes the picture, and the placeholder link of the note that becomes the file's embed when it arrives. The web link is
//! in the note from the pick on, so a cancel or a failure leaves it there and nothing else. No add-on is named here.

use super::{Action, Modal, ShaleApp};
use crate::busy::{Job, Key};
use crate::extension::chat::link::link_for;
use crate::extension::link_fetch::{self, Failed, Fetched, FileJob, ServerWhy};
use crate::extension::services::spool::Spool;
use crate::i18n::{tr, tr_args};
use crate::link_file::{self, Request};
use crate::media::dedup::{Reuse, Stored};
use crate::media::remake::Told;
use eframe::egui::{self, Context};
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::Duration;

/// The fetch of one file as a task of the busy registry.
const LINK_DOWNLOAD: Key = Key::new("link-download");

/// A download that runs.
struct Running {
    /// the vault it was started in: a download that ends in another vault saves nothing
    vault: PathBuf,
    /// the note with the placeholder
    note: PathBuf,
    request: Request,
    /// the address of the account's server, which the saved file is marked with
    server: String,
}

/// The downloads of the window.
#[derive(Default)]
pub(crate) struct LinkDownloads {
    running: Vec<(Running, Job<Result<Fetched, Failed>>)>,
    /// fetched and not saved yet, because the lock on the vault's files was busy
    arrived: Vec<(Running, Fetched)>,
}

impl LinkDownloads {
    /// A download waits for a note: it follows the note to its new path.
    pub(crate) fn moved(&mut self, remap: &dyn Fn(&Path) -> Option<PathBuf>) {
        let waiting = self.running.iter_mut().map(|(r, _)| r).chain(self.arrived.iter_mut().map(|(r, _)| r));
        for r in waiting {
            if let Some(to) = remap(&r.note) {
                r.note = to;
            }
        }
    }

    /// Every download ends without a write: the vault is another one.
    pub(crate) fn cancel(&mut self) {
        for (_, job) in &self.running {
            job.cancel();
        }
        *self = LinkDownloads::default();
    }
}

/// Under what name the consent of this add-on is kept (EXT-441).
fn consent_name(owner: &str) -> String {
    format!("link-consent-{owner}")
}

impl LinkDownloads {
    /// Whether this file is on its way into this note: still fetched, or arrived and waiting for the lock on the vault's files.
    fn has(&self, request: &Request, vault: &Path, note: &Path) -> bool {
        let running = self.running.iter().map(|(r, _)| r);
        running.chain(self.arrived.iter().map(|(r, _)| r)).any(|r| r.vault == vault && r.note == note && r.request.owner == request.owner && r.request.file.account == request.file.account && r.request.file.url == request.file.url)
    }
}

/// The host of an address, for the question; the whole address when it has none.
fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    if host.is_empty() {
        url
    } else {
        host
    }
}

fn told_words(told: Told) -> String {
    match told {
        Told::Removed => tr("link-download-removed"),
        Told::Kept => tr("link-download-kept"),
        Told::NoneFound => tr("link-download-none"),
        Told::Unknown => tr("link-download-unknown"),
    }
}

fn failed_words(why: Failed) -> String {
    match why {
        Failed::Cancelled => tr("link-download-cancelled"),
        Failed::TimedOut => tr("link-download-timeout"),
        Failed::NotFetched => tr("link-download-not-fetched"),
        Failed::Forbidden => tr("link-download-forbidden"),
        Failed::BadAnswer => tr("link-download-bad-answer"),
        Failed::Incomplete => tr("link-download-arrived-incomplete"),
        Failed::Refused(refusal) => link_file::refusal_words(refusal),
    }
}

/// What the person is told after a file is in the vault: its name, its size in pixels and what became of the location.
fn saved_words(file: &str, fetched: &Fetched, reused: bool) -> String {
    let pixels = fetched.made.pixels.map_or_else(|| tr("link-download-size-unknown"), |(w, h)| format!("{w} x {h} px"));
    let location = told_words(fetched.made.location);
    let args = [("file", file), ("pixels", pixels.as_str()), ("location", location.as_str())];
    let mut words = if reused { tr_args("link-download-reused", &args) } else { tr_args("link-download-saved", &args) };
    let server = match fetched.server {
        None => None,
        Some(ServerWhy::CannotOpen) => Some(tr("link-download-server-cannot-open")),
        Some(ServerWhy::Forbidden) => Some(tr("link-download-server-forbidden")),
    };
    if let Some(server) = server {
        words.push(' ');
        words.push_str(&server);
    }
    if fetched.made.incomplete {
        words.push(' ');
        words.push_str(&tr("link-download-incomplete"));
    }
    words
}

impl ShaleApp {
    /// Starts the download of an [`Action::LinkDownload`]; any other action is handed back.
    pub(crate) fn link_download_action(&mut self, action: Action) -> Option<Action> {
        match action {
            Action::LinkDownload { request, note } => {
                if let Some(ctx) = self.ctx.clone() {
                    self.link_download(*request, &note, &ctx);
                }
            }
            other => return Some(other),
        }
        None
    }

    /// A file is picked for download into the note `note`, whose text has the placeholder link already (EXT-441). The first download of an
    /// add-on in a vault asks for consent first; a no leaves the link.
    pub(crate) fn link_download(&mut self, request: Request, note: &Path, ctx: &Context) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        // (made-up link sources of a screenshot run: there is no file to fetch, and nothing is asked or written, DEV-007)
        if self.addons_app.link_demo.is_some() {
            self.toast(tr("link-download-demo"));
            return;
        }
        if crate::vault_consent::given(&consent_name(&request.owner), &root) {
            self.start_link_download(request, note, ctx);
        } else {
            self.open_modal(Modal::LinkConsent { request: Box::new(request), note: note.to_path_buf(), vault: root });
        }
    }

    /// The question of [`ShaleApp::link_download`]; false once it is answered or closed.
    pub(crate) fn link_consent(&mut self, ctx: &Context, request: &Request, note: &Path, vault: &Path) -> bool {
        if self.vault.as_ref().is_none_or(|v| v.root != vault) {
            return false;
        }
        let owner = request.owner.as_str();
        let name = self.addons_app.manifest(owner).and_then(|m| m.link_source).map_or_else(|| owner.to_string(), |d| d.name);
        let server = self.link_server(request).unwrap_or_else(|| request.file.url.clone());
        let folder = self.vdata.settings.media.effective().dir;
        let mut keep = true;
        let title = tr_args("link-consent-title", &[("name", name.as_str())]);
        let resp = crate::dialog::Dialog::new("link-consent", title).width(460.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, tr_args("link-consent-text", &[("name", name.as_str()), ("host", host_of(&server)), ("folder", folder.as_str())]));
            crate::theme::hint(ui, tr("link-consent-hint"));
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new(tr("link-consent-allow")).strong()).clicked() {
                    match crate::vault_consent::give(&consent_name(owner), vault) {
                        Ok(()) => self.start_link_download(request.clone(), note, ctx),
                        Err(e) => self.toast(tr_args("link-consent-not-kept", &[("why", &e.to_string())])),
                    }
                    keep = false;
                }
                if ui.button(tr("link-consent-no")).clicked() {
                    keep = false;
                }
            });
        });
        let open = keep && !resp.should_close();
        if !open {
            // the question came from a pick in the note: the keyboard goes back there
            self.focus_editor_if_note();
        }
        open
    }

    /// The server's address of the account the request names, if the add-on is still on and has it.
    fn link_source_of(&self, request: &Request) -> Option<crate::link_card::Source> {
        let sources = self.addons_app.link_sources(&self.cfg.addons, &self.cfg.logins, &self.cfg.enabled_addons);
        sources.into_iter().find(|s| s.on && s.addon == request.owner && s.account == request.file.account)
    }

    fn link_server(&self, request: &Request) -> Option<String> {
        self.link_source_of(request).map(|s| s.record.url)
    }

    fn start_link_download(&mut self, request: Request, note: &Path, ctx: &Context) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let Some(source) = self.link_source_of(&request) else {
            self.toast(tr("link-download-no-account"));
            return;
        };
        if self.link_downloads.has(&request, &root, note) {
            self.toast(tr("link-download-already"));
            return;
        }
        let link = link_for(&request.owner);
        let waker = ctx.clone();
        link.set_waker(Arc::new(move || waker.request_repaint()));
        let spool = Arc::new(Spool::existing(&self.addons_app.spool_dir(&request.owner)));
        let server = source.record.url.clone();
        let job = FileJob { link, spool, record: source.record, request: request.clone(), vault: root.clone() };
        let key = LINK_DOWNLOAD.with(&format!("{}/{}/{}", request.owner, request.file.account, request.file.url));
        let waker = ctx.clone();
        let started = self.busy.spawn_cancellable(key, tr("link-download-running"), move |cancel| link_fetch::fetch(&job, cancel), move || waker.request_repaint());
        match started {
            Some(job) => self.link_downloads.running.push((Running { vault: root, note: note.to_path_buf(), request, server }, job)),
            None => self.toast(tr("link-download-already")),
        }
        ctx.request_repaint();
    }

    /// The frame's work of the downloads: what has arrived is saved and linked.
    pub(super) fn link_download_tick(&mut self, ctx: &Context) {
        if self.link_downloads.running.is_empty() && self.link_downloads.arrived.is_empty() {
            return;
        }
        for (r, fetched) in std::mem::take(&mut self.link_downloads.arrived) {
            self.link_arrived(r, fetched);
        }
        let mut waiting = Vec::new();
        for (r, job) in std::mem::take(&mut self.link_downloads.running) {
            match job.try_recv() {
                Err(TryRecvError::Empty) => waiting.push((r, job)),
                // (also when the picture had arrived by the time of the cancel)
                Ok(Ok(Ok(_))) if job.is_cancelled() => self.toast(tr_args("link-download-failed", &[("why", &failed_words(Failed::Cancelled))])),
                Ok(Ok(Ok(fetched))) => self.link_arrived(r, fetched),
                Ok(Ok(Err(why))) => self.toast(tr_args("link-download-failed", &[("why", &failed_words(why))])),
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => self.toast(tr_args("link-download-failed", &[("why", &tr("link-download-bad-answer"))])),
            }
        }
        self.link_downloads.running = waiting;
        if !self.link_downloads.running.is_empty() || !self.link_downloads.arrived.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// The picture goes into the media folder and the placeholder of the note becomes its embed. Nothing is written when the vault is another
    /// one. When the lock on the vault's files is busy it is tried again at a later frame.
    fn link_arrived(&mut self, r: Running, mut fetched: Fetched) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()).filter(|root| *root == r.vault) else { return };
        let Some(tree) = self.try_hold_sync_tree() else {
            self.link_downloads.arrived.push((r, fetched));
            return;
        };
        let name = link_file::file_name(&fetched.name, &r.request.file.title, fetched.ending);
        let reuse = fetched.held.take().map(Reuse::Held).unwrap_or_default();
        let stored = match crate::media::save_bytes_deduped(&tree, &root, &name, &fetched.made.bytes, crate::media::local_date(), &reuse) {
            Ok(stored) => stored,
            Err(e) => {
                self.toast(tr_args("link-download-failed", &[("why", &e.to_string())]));
                return;
            }
        };
        if let Stored::New(rel) = &stored {
            let _ = crate::opener::mark_downloaded(&root.join(rel), Some(&r.server));
        }
        let linked = self.embed_download(&tree, &r, &crate::media::link_for(stored.rel()));
        drop(tree);
        let file = crate::vault::rel_to_string(stored.rel());
        let mut words = saved_words(&file, &fetched, matches!(stored, Stored::Reused(_)));
        if let Err(why) = linked {
            words.push(' ');
            words.push_str(&why);
        }
        self.toast(words);
    }

    /// The placeholder becomes `embed`, as one undo step. It is only replaced where it is exactly once in a note; the error says why not.
    fn embed_download(&mut self, tree: &crate::git::TreeGuard, r: &Running, embed: &str) -> Result<(), String> {
        let not_linked = tr("link-download-not-linked");
        if crate::vault::kind_of(&r.note) != crate::vault::FileKind::Note {
            return Err(not_linked);
        }
        // (a note that was renamed or deleted meanwhile is not at this path any more: nothing is written there)
        let Some(seen) = self.notes.get(&r.note).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(&r.note)).map(|n| n.text.clone())) else {
            return Err(not_linked);
        };
        let mut replaced = false;
        let placeholder = r.request.placeholder.as_str();
        self.edit_note_text_held(tree, &r.note, &seen, |t| {
            replaced = t.matches(placeholder).count() == 1;
            replaced.then(|| t.replacen(placeholder, embed, 1))
        })?;
        if !replaced {
            return Err(not_linked);
        }
        // the save of an open note that another program changed keeps the edit in a copy, and the buffer takes the other version (DATA-003)
        if self.notes.get(&r.note).is_some_and(|d| !d.text.contains(embed)) {
            return Err(tr("link-download-in-copy"));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "link_download_tests.rs"]
mod tests;
