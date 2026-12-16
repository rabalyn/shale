//! The Data usage dialog in the window (USE): opening it, what its buttons do, the daily
//! cleanup and what a finished clear means for what the window holds in memory.

use super::{LeftPanel, Modal, ShaleApp};
use crate::data_usage::dialog::Ask;
use crate::data_usage::{finished_text, CacheId, Finished, Kind, Rebuild};
use crate::mail::ui::MAIL_REBUILD;
use std::path::Path;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

impl ShaleApp {
    /// A function that wakes the window (for the jobs).
    fn usage_wake(&self) -> impl Fn() + Send + Clone + 'static {
        let ctx = self.ctx.clone();
        move || {
            if let Some(c) = &ctx {
                c.request_repaint();
            }
        }
    }

    /// Open the dialog and count again (USE-001, USE-005).
    pub fn open_data_usage(&mut self) {
        if self.refuse_for_dialog() {
            return;
        }
        self.usage_count();
        self.open_modal(Modal::DataUsage);
    }

    /// Count again in the background, for the vault that is open now: its outside links come from
    /// its index, the files are looked up by the job (USE-005, USE-026).
    fn usage_count(&mut self) {
        self.usage.places.vault = self.vault.as_ref().map(|v| v.root.clone());
        self.usage.places.addons = crate::source_folders::source_folders(&self.vdata, &self.cfg).into_iter().map(|f| f.folder).chain(crate::source_folders::shared_folder(&self.vdata)).collect();
        self.usage.places.linked = self.vault.as_ref().map(|v| v.outside_links()).unwrap_or_default();
        // the running add-ons report their caches again (EXT-016)
        self.addons_app.refresh_usage();
        let wake = self.usage_wake();
        self.usage.refresh(wake);
    }

    /// What a button of the dialog asked for; true when the dialog closes.
    pub fn usage_ask(&mut self, a: Ask) -> bool {
        match a {
            Ask::Refresh => {
                self.usage_count();
                false
            }
            Ask::Clear(id) => {
                self.usage_start(id, Kind::Clear);
                false
            }
            Ask::ClearMatrixMedia(account) => {
                // the Matrix thread empties that account's media cache and answers (`usage_matrix_cleared`)
                if self.usage.matrix_clear_start(&account) {
                    self.chat.account_cmd(crate::chat::backend::AccountCmd::ClearMediaCache { account });
                }
                false
            }
            Ask::Changed(id) => {
                self.usage.setting_changed(id);
                self.save_config();
                false
            }
            Ask::Open(rel) => {
                self.open(&rel, false);
                true
            }
            Ask::ShowFolder(rel) => {
                self.show_folder(&rel);
                true
            }
        }
    }

    /// Show a folder of the vault in the Files panel, opened.
    fn show_folder(&mut self, rel: &Path) {
        self.side.left = LeftPanel::Files;
        self.cfg.show_left = true;
        let mut p = Some(rel);
        while let Some(d) = p.filter(|d| !d.as_os_str().is_empty()) {
            self.tree.expanded.insert(d.to_path_buf());
            p = d.parent();
        }
    }

    /// Start a clear or prune of one cache. The mail index is handed over by the mail view,
    /// which refuses while it syncs or sends (USE-012).
    pub fn usage_start(&mut self, id: CacheId, kind: Kind) {
        if self.usage.running(id) {
            return;
        }
        // the retention of an add-on's cache is carried out by the add-on through the host, not by a job of ours (USE-029, EXT-102)
        if id.has_retention() {
            self.usage_start_retention(id, kind);
            return;
        }
        let mail = if id == CacheId::MAIL_INDEX && kind == Kind::Clear {
            // a task of the registry that Cancel can stop (JOB-016); it ends with the job
            let Some(mut task) = self.busy.begin(MAIL_REBUILD, "Rebuilding the mail index…") else { return };
            let cancel = task.cancellable();
            match self.mail.begin_rebuild() {
                Ok(store) => Some(Rebuild { store, cancel, task }),
                Err(why) => {
                    let f = Finished { id, kind, result: Err(format!("not now: {why}")) };
                    self.usage.record.note(&f, crate::time::now());
                    self.toast(finished_text(&f));
                    return;
                }
            }
        } else {
            None
        };
        if id == CacheId::UNDO_HISTORIES {
            // the histories in memory lose their steps first; the job runs behind the gate of
            // the undo files, and `usage_finished` writes again what it may have deleted
            match kind {
                Kind::Clear => self.undo.clear_loaded(),
                Kind::Prune => self.undo.prune_loaded(),
            }
        }
        let wake = self.usage_wake();
        let retention = self.cfg.caches.clone();
        self.usage.start(id, kind, &retention, mail, wake);
    }

    /// A clear or prune of a cache of an add-on that reports a retention (USE-029, EXT-102, ZAM-046 to ZAM-049): nothing happens while the
    /// retention is off or the person has not said yes to it; otherwise each account of the add-on is sent `usage/prune` with the months
    /// and the action of the cache's table in `caches.addons`, and the job ends with the last answer. An account whose sync runs is told
    /// to wait (ZAM-049): the next cleanup tries again.
    fn usage_start_retention(&mut self, id: CacheId, kind: Kind) {
        let Some(key) = id.retention_key() else { return };
        let setting = self.cfg.caches.addons.get(key).cloned().unwrap_or_default();
        let (addon, cache) = key.split_once('/').map(|(a, c)| (a.to_string(), c.to_string())).unwrap_or_default();
        let accounts = crate::extension::accounts::model::read(&self.cfg.addons, &addon).len();
        let root = self.vault.as_ref().map(|v| v.root.clone());
        let (Some((months, action)), Some(root), true) = (setting.prune_job(), root, accounts > 0) else {
            // (nothing to do is a clean end, as a prune of a cache that is within its limits)
            let f = Finished { id, kind, result: Ok(crate::data_usage::Freed::default()) };
            self.usage.record.note(&f, crate::time::now());
            if kind == Kind::Clear {
                self.toast(finished_text(&f));
            }
            return;
        };
        if !self.usage.start_external(id, kind, accounts) {
            return;
        }
        let ctx = self.ctx.clone();
        let waker: crate::chat::Waker = std::sync::Arc::new(move || {
            if let Some(c) = &ctx {
                c.request_repaint();
            }
        });
        let job = crate::extension::app::Prune { addon: &addon, cache: &cache, months, action };
        for (_, started) in self.addons_app.prune(&self.cfg.addons, &job, &root, &self.cfg.enabled_addons, &waker) {
            if let Err(why) = started {
                self.usage.external_answer(id, Err(why));
            }
        }
    }

    /// The retentions of the add-ons that are on now (EXT-412): for each add-on and cache of `caches.addons` that is switched on and that the person said yes to,
    /// the months and the action the start of a retention uses (`AddonRetention::prune_job`). A retention that waits for its add-on reads this when its turn comes.
    pub(crate) fn addon_retentions(caches: &crate::config::CacheRetention) -> crate::extension::app::queue::Retentions {
        let on = caches.addons.iter().filter_map(|(key, r)| Some((key.split_once('/')?, r.prune_job()?)));
        on.map(|((addon, cache), job)| ((addon.to_string(), cache.to_string()), job)).collect()
    }

    /// Every frame: the retentions of the add-ons' accounts that ended are taken into the jobs of the data usage, and the add-ons are told
    /// the age limit of their fetch from the settings (ZAM-049).
    fn usage_addons(&mut self) {
        let ended = self.addons_app.poll_prunes();
        // a retention ended and another sync or retention of its add-on waits: the window comes back, and the next one starts at the top of that frame (EXT-412)
        if !ended.is_empty() && self.addons_app.has_waiting() {
            if let Some(c) = &self.ctx {
                c.request_repaint();
            }
        }
        for done in ended {
            let id = crate::registry::Key::new(&done.addon, &done.cache).ok().and_then(|k| CacheId::of_key(&k));
            if let Some(id) = id {
                self.usage.external_answer(id, done.result);
            }
        }
        for (key, r) in &self.cfg.caches.addons {
            if let Some((addon, _)) = key.split_once('/') {
                self.addons_app.set_horizon(addon, r.horizon());
            }
        }
    }

    /// The Matrix client answered a "Clear" of an account's media cache (CHAT-426): say what happened and count again.
    pub fn usage_matrix_cleared(&mut self, account: &str, result: Result<u64, String>) {
        let wake = self.usage_wake();
        let text = self.usage.matrix_cleared(account, result, wake);
        self.toast(text);
    }

    /// The live owners of the caches follow the retention settings (USE-020).
    fn apply_retention(&mut self) {
        let r = &self.cfg.caches;
        self.social.index.keep_days = r.post_days.map(i64::from);
        self.social.index.keep_posts = r.posts_per_account.map(|n| n as usize);
        self.undo.set_keep_days(r.undo_days);
        if let Some(s) = self.mail.ready_store() {
            s.set_backups_kept(r.mail_backups);
        }
    }

    /// Every frame: collect finished jobs, start the cleanup that is due (USE-023).
    pub fn usage_tick(&mut self) {
        self.usage.places.vault = self.vault.as_ref().map(|v| v.root.clone());
        self.usage_addons();
        self.apply_retention();
        let wake = self.usage_wake();
        for f in self.usage.poll(wake) {
            self.usage_finished(f);
        }
        if let Some(p) = self.usage.problem.take() {
            self.toast(p);
        }
        for id in self.usage.due(Instant::now(), crate::time::now()) {
            self.usage_start(id, Kind::Prune);
        }
        if self.usage.any_running() {
            if let Some(c) = &self.ctx {
                c.request_repaint_after(Duration::from_millis(250));
            }
        }
    }

    /// What a finished clear or prune means for what the window holds, and the message: always
    /// for a clear and a failure, for a prune only when it removed something.
    fn usage_finished(&mut self, f: Finished) {
        match (f.id, f.kind) {
            (CacheId::SOCIAL_PICTURES, _) => {
                if let Some(i) = &self.social.images {
                    i.forget_all();
                }
                if let Some(c) = &self.social.clips {
                    c.forget_all();
                }
            }
            (CacheId::WEB_PICTURES, _) => {
                if let Some(c) = &self.ctx {
                    crate::web_images::forget(c);
                }
            }
            (CacheId::TAG_WORDS, Kind::Clear) => {
                // learn again at once (USE-015)
                self.tag_learner.forget();
            }
            (CacheId::PERSON_COLOURS, Kind::Clear) => {
                // counted again at once (PPL-008): only the stickiness of the colours is lost
                self.person_colours.forget();
            }
            (CacheId::UNDO_HISTORIES, _) => self.undo.rewrite_loaded(),
            // notes were trashed or rewritten by the retention of an add-on: the window looks at the vault again
            (id, _) if id.has_retention() && f.result.as_ref().is_ok_and(|r| r.entries > 0) => self.rescan(),
            (CacheId::MAIL_INDEX, Kind::Clear) => {
                let cfg = self.cfg.clone();
                self.mail.end_rebuild(&cfg);
            }
            _ => {}
        }
        let say = f.kind == Kind::Clear || f.result.as_ref().map(|r| r.entries > 0).unwrap_or(true);
        if say {
            self.toast(finished_text(&f));
        }
    }
}
