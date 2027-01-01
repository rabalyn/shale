//! The window's side of the link of a chat add-on (EXT-170, EXT-172, EXT-180): every frame [`AddonsApp::serve_chat`] does what the source and the backend asked of
//! the helper through their [`AddonLink`] (start it, stop it so that it starts again with a new grant of the broker, take its accounts), keeps the helper started while
//! there are accounts to serve, and tells the link what it sees. The helper is the add-on's host like any other here: it is stopped by [`AddonsApp::stop`] (a stop by the person, [`AddonsApp::stop_by_person`], sticks, EXT-283), and
//! [`AddonsApp::tick`] stops it for a new grant at a safe point, never while a flow is open (EXT-172); this makes it start again.

use super::AddonsApp;
use crate::chat::Waker;
use crate::extension::chat::link::{AddonLink, Seen};
use shale_source_protocol::ChatSupport;

impl AddonsApp {
    /// Whether add-on `id` and the host both listed `feature` in the last hello of its helper (EXT-430).
    pub(in crate::extension) fn negotiated_has(&self, id: &str, feature: &str) -> bool {
        self.hosts.get(id).and_then(|r| r.host.negotiated()).is_some_and(|n| n.has(feature))
    }

    /// Serves the link of chat add-on `link.addon()` once a frame, on the window's thread, without waiting.
    pub fn serve_chat(&mut self, link: &AddonLink, enabled: &[String], waker: &Waker) {
        let id = link.addon().to_string();
        if let Some(why) = self.take_failure(&id) {
            link.fail(&why, enabled.contains(&id));
        }
        let wants = link.take_wants();
        if wants.stop {
            // (the request that wait are held back by the link until the new helper is there)
            self.stop(&id);
        }
        if !self.hosts.contains_key(&id) {
            link.publish(None);
            let on = enabled.contains(&id);
            if self.is_stopped_by_person(&id) {
                // (a stop by the person, or by the watcher of its folder, sticks until they start it again, EXT-283, EXT-493: the requests that wait are answered, nothing is started)
                if wants.start {
                    link.refuse(&self.why_held(&id));
                }
            } else if wants.start || link.serving(on) {
                if let Err(why) = self.start(&id, enabled, waker) {
                    link.fail(&why, on);
                }
            }
        }
        let Some(running) = self.hosts.get(&id) else { return };
        // (the accounts of the person's chat are not accounts of Settings → Add-ons, so the host is told them one by one, again after a start)
        for account in &wants.accounts {
            running.host.allow_account(account);
        }
        let writes = running.host.negotiated().is_some_and(|n| n.has(shale_source_protocol::feature::SHARED_LISTS_WRITE));
        let writer = writes.then(|| running.net.clone());
        link.publish(Some(Seen { writer, requester: running.host.requester(), status: running.host.status(), starts: running.host.starts(), support: running.host.negotiated().map(|n| ChatSupport::of(&n)).unwrap_or_default() }));
    }
}
