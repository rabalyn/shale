//! The token of a vault's Paperless server goes only after the vault's settings file holds the settings without the server, and only when no other vault uses it (DMS-011, CFG-096, #1549).
//!
//! The removal of the server, the change of its address and the move to a new address (`settings/paperless.rs`, `redirect_ask.rs`) only **note** the old server with the vault's root
//! (`Leaving::note_paperless`). The vault settings are saved from many places, so none of them is hooked: the window's settings tick, and the end of a vault's time in the window,
//! ask [`VaultData::settings_in_file`](crate::vault_state::VaultData::settings_in_file) and settle the notes of that vault here. The other known vaults are looked at on the job.

use super::ShaleApp;
use crate::i18n::tr_args;
use crate::secrets::leaving::{Judge, Kind, Other, Verdict};
use std::path::Path;
use std::sync::Arc;

impl ShaleApp {
    /// Settle the Paperless notes of the open vault when its settings file holds its settings. With no note waiting it does nothing at all: nothing is read, nothing is made.
    pub(crate) fn settle_paperless_tokens(&mut self) {
        if !self.leaving.has_vault_notes() || !self.vdata.settings_in_file() {
            return;
        }
        let root = self.vdata.root.clone();
        let named = self.vdata.settings.paperless.url.clone();
        let pending = self.settings_rescue_dir();
        let judge: Judge = Arc::new(move |other: &Path, server: &str| crate::vault_state::peek_paperless(other, &pending, server));
        let cfg = &self.cfg;
        let deletion = self.leaving.settle_vault(&root, |kind| matches!(kind, Kind::Paperless { server, .. } if *server == named), || other_vaults(cfg, &root), judge);
        if let Some(deletion) = deletion {
            crate::settings_file::start_deletion(deletion);
        }
    }

    /// The vault is being left (it was closed, or another one is opened) and its settings were saved as far as they could be: the notes are settled when the file holds the settings,
    /// else dropped (the settings wait in `pending-settings/`, the token stays: an unused entry may stay, never the other way round).
    pub(super) fn settle_paperless_tokens_at_leaving(&mut self) {
        if self.vdata.settings_in_file() {
            self.settle_paperless_tokens();
        }
        let root = self.vdata.root.clone();
        self.leaving.drop_vault(&root);
    }
}

/// The known vaults but `own`, each with the words for what is told when it keeps the token: made here, on the window's thread, because the language is this thread's.
fn other_vaults(cfg: &crate::config::Config, own: &Path) -> Vec<Other> {
    let own = crate::known_vaults::canonical(own);
    cfg.vaults
        .entries()
        .iter()
        .filter(|e| e.path != own)
        .map(|e| {
            let label = cfg.vaults.label_of(&e.path);
            let args = [("vault", label.as_str())];
            let told = vec![
                (Verdict::Uses, tr_args("paperless-token-kept-uses", &args)),
                (Verdict::Missing, tr_args("paperless-token-kept-missing", &args)),
                (Verdict::Unreadable, tr_args("paperless-token-kept-unreadable", &args)),
                (Verdict::Pending, tr_args("paperless-token-kept-pending", &args)),
            ];
            Other { root: e.path.clone(), told }
        })
        .collect()
}
