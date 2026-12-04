//! The add-ons in the window (EXT-086 to EXT-088): the tick that stops what was switched off and tells a crash loop, what the
//! page of Settings → Add-ons asks for, the `requires` list written when an add-on is first started for a vault, and the
//! notice when a vault that needs an add-on opens.

use super::ShaleApp;
use crate::chat::Waker;
use crate::extension::app::page::Page;
use crate::extension::app::{grant, requires};
use crate::settings::addons::Action;
use eframe::egui::Context;
use std::sync::Arc;

/// A waker that repaints the window, for the hosts' threads.
fn waker_of(ctx: &Context) -> Waker {
    let ctx = ctx.clone();
    Arc::new(move || ctx.request_repaint())
}

impl ShaleApp {
    /// Every frame: an add-on that is switched off is stopped, and a crash loop is told once (EXT-002).
    pub(crate) fn addons_tick(&mut self) {
        for notice in self.addons_app.tick(&self.cfg.enabled_addons) {
            self.toast(notice);
        }
        // what the running add-ons reported goes to the search, the busy list, the notification bus and the data usage (EXT-091)
        for post in self.addons_app.pump(&self.cfg.enabled_addons) {
            self.notify_post_extension(post.incoming, post.immediate);
        }
    }

    /// Starts add-on `id` for the open vault: the add-on state checks that it is installed and switched on, and the vault
    /// records that it uses it (EXT-088). A start that is refused says why and records nothing.
    pub(crate) fn addon_start(&mut self, ctx: &Context, id: &str) -> Result<(), String> {
        self.addons_app.start(id, &self.cfg.enabled_addons, &waker_of(ctx))?;
        if self.vault.is_some() && requires::record(&mut self.vdata.settings, id) {
            self.save_config();
        }
        Ok(())
    }

    /// What the person did on the page of Settings → Add-ons; whether a setting changed (it is then saved).
    pub(crate) fn addons_apply(&mut self, ctx: &Context, action: Action) -> bool {
        match action {
            Action::Enable(id, on) => {
                let list = &mut self.cfg.enabled_addons;
                let was = list.iter().any(|e| *e == id);
                if on && !was {
                    list.push(id);
                    list.sort();
                } else if !on && was {
                    list.retain(|e| *e != id);
                    self.addons_app.stop(&id);
                } else {
                    return false;
                }
                true
            }
            Action::Start(id) => {
                // the button starts it and asks it to answer a ping, which shows that the helper runs and speaks the protocol
                match self.addon_start(ctx, &id) {
                    Ok(()) => self.addons_app.check(&id),
                    Err(why) => self.toast(why),
                }
                false
            }
            Action::Stop(id) => {
                self.addons_app.stop(&id);
                false
            }
            Action::Retry(id) => {
                self.addons_app.retry(&id);
                false
            }
            Action::Revoke(id) => grant::revoke(&mut self.vdata.settings.addon_grants, &id),
        }
    }

    /// A vault was opened: one notice when it needs an add-on that is missing or switched off (EXT-029).
    pub(crate) fn addons_needs_notice(&mut self) {
        self.addons_app.missing_views.clear();
        let page = Page::build(&self.addons_app, &self.cfg.enabled_addons, Some(&self.vdata.settings));
        if let Some(notice) = requires::notice(&page.needs) {
            self.toast(notice);
        }
    }
}
