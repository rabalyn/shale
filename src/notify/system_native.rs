//! System notifications on Windows (NOTIF-158) through `notify-rust`: the toast. A click is the "default" response of
//! the notification, which the crate reports after `show`, on a thread of its own per notification
//! (the call waits for the answer).

use super::system::{Clicks, Failures, Send1, APP_NAME};
use notify_rust::{Notification, NotificationResponse};

/// The sender; each note is shown, then waited for on a thread of its own, which tells a failure to `failures`.
pub(super) fn sender(clicks: Clicks, failures: Failures) -> Send1 {
    Box::new(move |note| {
        let (clicks, failures, id) = (clicks.clone(), failures.clone(), note.id);
        let mut toast = Notification::new();
        // no `sound_name`: the system notification is silent, Shale's own sound is the one (NOTIF-157)
        toast.appname(APP_NAME).summary(&note.summary).body(&note.body);
        std::thread::Builder::new()
            .name("shale-system-notify-wait".into())
            .spawn(move || {
                let waited = toast.show().map_err(|e| e.to_string()).and_then(|handle| {
                    handle
                        .wait_for_response(|r: &NotificationResponse| {
                            if r.is_default_action() {
                                clicks.click(id);
                            }
                        })
                        .map_err(|e| e.to_string())
                });
                if let Err(why) = waited {
                    failures.report(&why);
                }
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
}
