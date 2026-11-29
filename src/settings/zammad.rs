//! The Zammad tab (ZAM-012): the accounts with their last result, the form of an account, which
//! computer syncs the vault, and what the git sync does with the ticket folders.

use super::anchor::anchor;
use crate::app::ShaleApp;
use crate::theme;
use crate::zammad::account_ui::{self, View};
use crate::zammad::job::ZAMMAD_SYNC;
use eframe::egui::Ui;

impl ShaleApp {
    pub(super) fn zammad_tab(&mut self, ui: &mut Ui) -> bool {
        let ctx = ui.ctx().clone();
        let this = crate::gitsync::host_name();
        let busy = &self.busy;
        let running = move |name: &str| busy.info(&ZAMMAD_SYNC.with(name)).map(|t| t.label);
        let view = View {
            entries: &self.cfg.zammad_accounts,
            running: &running,
            results: &self.zammad.results,
            asks: &self.zammad.asks,
            vault: self.vault.is_some(),
            this_device: &this,
            sync_device: &self.vdata.settings.zammad.sync_device,
            last_sync: self.vdata.settings.zammad.last_sync,
        };
        let actions = anchor(ui, "zammad.accounts", |ui| account_ui::show(ui, &view, &mut self.zammad.form));
        let changed = self.zammad_apply(&ctx, actions);
        self.zammad_git_lines(ui);
        changed
    }

    /// What the git sync does with the folders of the tickets (ZAM-011, ZAM-012, ZAM-082): only for a vault that has a remote.
    fn zammad_git_lines(&mut self, ui: &mut Ui) {
        if self.sync.remote.is_none() || self.cfg.zammad_accounts.is_empty() {
            return;
        }
        theme::section(ui, "Git sync");
        let mut folders: Vec<String> = self.cfg.zammad_accounts.iter().map(|e| e.account.folder_or_default()).collect();
        folders.sort();
        folders.dedup();
        for f in folders {
            let line = match self.sync.ignore.rule_on(&f) {
                Some(true) => format!("{f}/ is one of Shale's ignore rules: git does not send the tickets and their attachments to the remote."),
                Some(false) => format!("{f}/ is NOT ignored by git sync: the tickets and their attachments go to the remote (the rule is off in Settings → Sync)."),
                None => format!("{f}/ is covered by Shale's ignore rules unless you turned the rule off or the .gitignore was written before this account existed: Settings → Sync shows them."),
            };
            if self.sync.ignore.rule_on(&f) == Some(false) {
                theme::problem(ui, line);
            } else {
                theme::hint(ui, line);
            }
        }
        theme::hint(ui, "A push that would send personal data is held back until you checked it (Settings → Sync lists what would go).");
    }
}
