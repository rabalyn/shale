//! The start of an add-on whose older files have to be dealt with first (EXT-489): the takeover, the removal of old places and the
//! clearing of an old spool run on a thread, so the window never waits for a lock or a disk. While it runs the add-on is *preparing*:
//! a start is remembered and not repeated, a stop drops it, syncs and retentions wait in the line (EXT-412), and a removed account
//! is noted and forgotten once the thread is done. One add-on has at most one such thread.

use super::page::name_of;
use super::queue::Work;
use super::AddonsApp;
use crate::chat::Waker;
use crate::extension::services::device_state::DeviceStore;
use crate::extension::services::spool::{put_aside, Spool};
use shale_source_protocol::Manifest;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Instant;

type Ready = Result<Arc<Spool>, String>;

/// The start that was asked for.
pub(super) struct Wish {
    /// The vault that was open then: a start for a vault that is gone starts nothing.
    vault: Option<PathBuf>,
    /// The Start button also asks for an answer (the check).
    pub(super) ping: bool,
}

pub(super) struct Preparing {
    done: Receiver<Ready>,
    waker: Waker,
    /// None: stopped or switched off since, the thread still finishes what it does.
    pub(super) wish: Option<Wish>,
    /// The accounts that were removed while the thread ran.
    removed: Vec<String>,
    /// An account was removed since the thread began: one more round, which forgets it after whatever the takeover brought.
    again: bool,
}

fn is_chat(id: &str, manifest: Option<&Manifest>) -> bool {
    !crate::extension::chat::services::features(id, manifest).is_empty()
}

/// The spool of the add-on's services. A chat add-on's is the exchange folder its source reads the files from (EXT-167, EXT-481):
/// one for the run, which a start again does not clean away.
pub(super) fn ready(data_root: &Path, id: &str, manifest: Option<&Manifest>) -> Ready {
    crate::extension::launch::retire_old_places(data_root, id);
    let spool =
        if is_chat(id, manifest) { crate::extension::chat::link::spool_for(id, &crate::extension::launch::exchange_dir(data_root, id)) } else { Spool::new(&crate::extension::launch::host_dir(data_root, id).join("spool")).map(Arc::new) };
    spool.map_err(|e| format!("{} could not be started: its spool folder: {e}", name_of(id)))
}

/// Whether the start has slow work to do first. In doubt it has.
fn has_work(data_root: &Path, id: &str, manifest: Option<&Manifest>) -> bool {
    if crate::extension::takeover::something_old(data_root, id) {
        return true;
    }
    if !is_chat(id, manifest) {
        // (renamed aside, the old spool is removed by a thread of its own)
        return !put_aside(&crate::extension::launch::host_dir(data_root, id).join("spool"));
    }
    // the exchange folders are emptied once, by the first start of the run
    let home = crate::extension::launch::exchange_dir(data_root, id);
    !crate::extension::chat::link::has_spool(id)
        && ["in", "out"].iter().any(|name| match std::fs::read_dir(home.join(name)) {
            Ok(mut entries) => entries.next().is_some(),
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        })
}

impl AddonsApp {
    /// Whether a thread is at work before add-on `id` can start.
    pub(super) fn is_preparing(&self, id: &str) -> bool {
        self.preparing.contains_key(id)
    }

    /// The start of an add-on that has no host yet: at once when there is nothing slow to do, else after the thread.
    pub(super) fn start_new(&mut self, id: &str, waker: &Waker) -> Result<(), String> {
        let vault = self.vault.as_ref().map(|(root, _)| root.clone());
        if let Some(p) = self.preparing.get_mut(id) {
            let ping = p.wish.as_ref().is_some_and(|w| w.ping);
            p.wish = Some(Wish { vault, ping });
            return Ok(());
        }
        let manifest = self.env.installer.manifest(id);
        if !has_work(&self.env.data_root, id, manifest.as_ref()) {
            crate::extension::takeover::refusal(&self.env.data_root, id, manifest.as_ref()).map_err(|e| format!("{} is not started: {e}", name_of(id)))?;
            let spool = ready(&self.env.data_root, id, manifest.as_ref())?;
            return self.launch(id, waker, spool);
        }
        let done = self.spawn_preparation(id, waker)?;
        self.preparing.insert(id.to_string(), Preparing { done, waker: waker.clone(), wish: Some(Wish { vault, ping: false }), removed: Vec::new(), again: false });
        Ok(())
    }

    fn spawn_preparation(&self, id: &str, waker: &Waker) -> Result<Receiver<Ready>, String> {
        let (send, done) = std::sync::mpsc::channel();
        let (root, addon, manifest, waker) = (self.env.data_root.clone(), id.to_string(), self.env.installer.manifest(id), waker.clone());
        #[cfg(test)]
        let gate = self.gate.clone();
        let work = move || {
            #[cfg(test)]
            if let Some(gate) = gate {
                let _ = gate.lock().unwrap_or_else(|e| e.into_inner()).recv();
            }
            // what an older version of the add-on wrote itself moves to the core's store before the new one starts (EXT-489)
            let result = crate::extension::takeover::before_start(&root, &addon, manifest.as_ref()).map_err(|e| format!("{} is not started: {e}", name_of(&addon))).and_then(|()| ready(&root, &addon, manifest.as_ref()));
            let _ = send.send(result);
            waker();
        };
        std::thread::Builder::new().name("extension-start".into()).spawn(work).map_err(|e| format!("{} could not be started: {e}", name_of(id)))?;
        Ok(done)
    }

    /// An account was removed while the add-on is preparing: the mark is written now, so it holds after a quit, and the account is
    /// forgotten after the takeover, which could bring it back.
    pub(super) fn remember_removed(&mut self, id: &str, account: &str) {
        if let Err(e) = DeviceStore::new(&self.env.data_root, id, &[]).note_removed(account) {
            tracing::warn!("a removed account could not be noted: {}", e.message);
        }
        if let Some(p) = self.preparing.get_mut(id) {
            p.removed.push(account.to_string());
            p.again = true;
        }
    }

    /// Every frame: what the threads finished. A host is started only for a wish that still holds. Returns what the person is told.
    pub(super) fn finish_preparing(&mut self, enabled: &[String]) -> Vec<String> {
        let mut notices = Vec::new();
        let done: Vec<(String, Ready)> = self
            .preparing
            .iter()
            .filter_map(|(id, p)| match p.done.try_recv() {
                Ok(result) => Some((id.clone(), result)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some((id.clone(), Err(format!("{} could not be started", name_of(id))))),
            })
            .collect();
        for (id, result) in done {
            let Some(mut p) = self.preparing.remove(&id) else { continue };
            (p.waker)();
            if p.again {
                p.again = false;
                match self.spawn_preparation(&id, &p.waker) {
                    Ok(done) => {
                        p.done = done;
                        self.preparing.insert(id, p);
                    }
                    Err(why) => self.preparation_failed(&id, why, &mut notices),
                }
                continue;
            }
            let store = DeviceStore::new(&self.env.data_root, &id, &[]);
            if p.removed.iter().any(|a| store.is_forgotten(a) || store.is_removed(a)) {
                notices.push(format!("{}: some files of the removed account are still on this computer; Shale tries again when the add-on starts", name_of(&id)));
            }
            let Some(wish) = p.wish else { continue };
            let root = self.vault.as_ref().map(|(root, _)| root);
            if wish.vault.as_ref().is_some_and(|v| Some(v) != root) || !enabled.contains(&id) || !self.is_installed(&id) {
                continue;
            }
            match result.and_then(|spool| self.launch(&id, &p.waker, spool)) {
                Ok(()) => {
                    self.told.remove(&id);
                    self.failed.remove(&id);
                    if wish.ping {
                        self.check(&id);
                    }
                    for account in &p.removed {
                        self.tell_removed(&id, account);
                    }
                }
                Err(why) => self.preparation_failed(&id, why, &mut notices),
            }
        }
        notices
    }

    /// The add-on did not start: what waited for it fails with the words, the chat link is told, and the person once.
    fn preparation_failed(&mut self, id: &str, why: String, notices: &mut Vec<String>) {
        let mut answered = false;
        for entry in self.queue.take_where(|e| e.addon == id) {
            match entry.work {
                Work::Sync { confirmed, manual } if !confirmed && !manual => self.scheduler.tried(id, &entry.account, &entry.vault, Instant::now()),
                Work::Sync { .. } => answered = true,
                Work::Retention { .. } => {}
            }
            self.fail_entry(entry, why.clone());
        }
        // (a sync by hand is told as a run that failed; the same words are not repeated by every try of the schedule)
        if !answered && self.told.get(id) != Some(&why) {
            notices.push(why.clone());
        }
        self.told.insert(id.to_string(), why.clone());
        self.failed.insert(id.to_string(), why);
    }

    /// Why the last start of `id` failed on its thread, taken once (the chat link is told).
    pub(super) fn take_failure(&mut self, id: &str) -> Option<String> {
        self.failed.remove(id)
    }

    /// A stop, or switching off, drops the start that waits.
    pub(super) fn drop_wish(&mut self, id: &str) {
        if let Some(p) = self.preparing.get_mut(id) {
            p.wish = None;
        }
    }

    /// Waits until no add-on is preparing, at most the guard against a hang.
    #[cfg(test)]
    pub(crate) fn settle(&mut self, enabled: &[String]) -> Vec<String> {
        let mut notices = Vec::new();
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            if self.preparing.is_empty() {
                return notices;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            notices.extend(self.finish_preparing(enabled));
        }
        panic!("the add-on stayed preparing");
    }
}
