//! A box that lost its place is parked (SOC-085, #1511, #1525): the account of the post being written dropped out of the settings (a settings file that was edited,
//! rolled back or synced), or is another network or server now, or the Feeds tab of the box was closed. The box is drawn only in a tab of its own account
//! (`compose_ui.rs`), so without this it would stay in memory, shown nowhere, and block every new post. Nothing is sent and nothing is dropped: the box becomes the
//! kept post that the notice of `draft_keep_ui.rs` offers (Continue writing, Copy the text, Discard), at once, in this run.

use super::compose::Stage;
use super::draft_keep::{worth, Kept, Parked, Saved, Why};
use super::state::SocialState;
use super::SocialAccountEntry;
use std::time::Instant;

impl SocialState {
    /// Every pass of the window, before the box is written: look at the box. `tabs` are the ids of all open tabs of all panes (a tab that only shows another feed or
    /// another account still is a tab: its box comes back with the feed of its account).
    ///
    /// * A box that is being sent is left alone until the answer is in (`sent` removes it, or puts it back to the first step; the next pass parks it).
    /// * A box that is not worth keeping (empty, or only the mention a reply starts with) is dropped, with its pasted files and its kept copy, as closing does.
    /// * Any other box is parked: its question ("Post this?") is taken back to the first step, the live box is kept in memory beside what the file holds, and the file is
    ///   written at once (retried like every write). `kept` and `compose` are never both set: a box is parked only when `kept` is empty (`open_compose` and
    ///   `continue_kept` refuse while the other one is set), and the box leaves `compose` in the same step, so two posts never compete for the one file.
    pub fn park_lost(&mut self, accounts: &[SocialAccountEntry], tabs: &[u64], now: Instant) {
        let Some(c) = self.compose.as_mut() else { return };
        let entry = accounts.iter().find(|e| e.account.id == c.account);
        let account_gone = entry.is_none_or(|e| c.identity.other_server(&e.account));
        if let Some(e) = entry.filter(|_| !account_gone) {
            // the handle may have changed in the settings: the box remembers the latest one
            if !c.identity.is(&e.account) {
                c.posts_as(&e.account);
            }
        }
        let tab_gone = !tabs.contains(&c.tab);
        if c.stage == Stage::Sending || !(account_gone || tab_gone) {
            return;
        }
        let Some(mut c) = self.compose.take() else { return };
        if !worth(&c) {
            c.forget_pasted();
            self.keep_forget();
            return;
        }
        c.stage = Stage::Edit;
        // a load that is not finished is dropped when its answer arrives (`answered`), so it is not waited for
        c.answer_loading = false;
        let saved = Saved::of(&c, &[]);
        let why = if account_gone { Why::Account } else { Why::Tab };
        self.kept = Some(Kept { saved: saved.clone(), blocked: None, parked: Some(Parked { why, live: Box::new(c) }) });
        let told = self.keep.park(saved, now);
        self.messages.extend(told);
    }
}
