//! The cards of links in the window (#1584, EXT-437 to EXT-440): the accounts that have cards are taken from the settings, an address of one
//! becomes a card target of the link preview, the add-on is asked and its answer taken in. No add-on is named here.

use super::ShaleApp;
use crate::extension::chat::link::link_for;
use crate::link_card::Key;
use crate::link_preview::{Content, Target};
use eframe::egui;
use std::sync::Arc;
use std::time::Duration;

impl ShaleApp {
    /// Takes the accounts as the settings have them now. What belongs to one that changed or is gone is forgotten.
    fn sync_link_sources(&mut self) {
        let sources = self.addons_app.link_sources(&self.cfg.addons, &self.cfg.logins, &self.cfg.enabled_addons);
        let changed = self.link_preview.cards.set_sources(sources);
        for (addon, account) in &changed {
            self.addons_app.link_asker.forget(addon, account);
        }
        let stale = self.link_preview.open.as_ref().is_some_and(|o| matches!(&o.target, Target::Card { key } if changed.contains(&(key.addon.clone(), key.account.clone()))));
        if stale {
            self.link_preview.open = None;
        }
    }

    /// A web link that has a card (EXT-437) is that card; any other target stays as it is. An address that an add-on already
    /// makes a chip of keeps its own card (FRG-206).
    pub(super) fn card_target(&mut self, target: Target) -> Target {
        let Target::Web { url } = &target else { return target };
        if !crate::link_chip::card(url).is_empty() {
            return target;
        }
        self.sync_link_sources();
        match self.link_preview.cards.key_for(url) {
            Some(key) => Target::Card { key },
            None => target,
        }
    }

    /// A preview with this content opens: the add-on of a card is asked when there is no fresh one (EXT-440).
    pub(super) fn ask_card(&mut self, ctx: &egui::Context, content: &Content) {
        let Content::Card(key) = content else { return };
        if self.link_preview.cards.open(key, crate::time::now()) {
            self.send_card_request(ctx, key);
        }
    }

    fn send_card_request(&mut self, ctx: &egui::Context, key: &Key) {
        let Some(source) = self.link_preview.cards.source(key) else { return };
        let link = link_for(&key.addon);
        let c = ctx.clone();
        link.set_waker(Arc::new(move || c.request_repaint()));
        self.addons_app.ask_link_card(link, key, &source.record, crate::time::now());
        // the window starts the helper at its next frame
        ctx.request_repaint();
    }

    /// The frame's work of the cards: the accounts are followed while something is kept, and the answers are taken in.
    pub(super) fn link_card_tick(&mut self, ctx: &egui::Context) {
        if !self.link_preview.cards.is_empty() {
            self.sync_link_sources();
        }
        let now = crate::time::now();
        for (key, answer) in self.addons_app.poll_links(now) {
            self.link_preview.cards.answered(&key, answer, now);
            ctx.request_repaint();
        }
        if self.addons_app.link_asker.waiting() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// Every card goes: the vault is another one (EXT-440).
    pub(super) fn forget_link_cards(&mut self) {
        self.link_preview.cards = Default::default();
        self.addons_app.link_asker = Default::default();
    }
}

#[cfg(test)]
#[path = "link_card_ui_tests.rs"]
mod tests;
