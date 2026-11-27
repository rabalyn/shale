//! The source "new mail" (NOTIF-091 to NOTIF-097): the mail view finds the unseen messages that a
//! sync or a check of a watched folder stored in a chosen folder (`mail::notice`), also when its tab
//! is not open; this posts each of them.

use super::{Incoming, Place, Source, Target};
use crate::app::ShaleApp;
use crate::mail::notice::Notice;

/// The item for a new message (NOTIF-093): the folder and account as the place, the sender's name,
/// the subject (left out already for an encrypted mail), and the ids that open it.
pub fn incoming(n: &Notice) -> Incoming {
    Incoming {
        source: Source::Mail,
        place: Place { account: Some(n.account_name.clone()), name: n.label.clone() },
        who: n.who.clone(),
        title: n.subject.clone(),
        count: 1,
        target: Target::Mail { account: n.account.clone(), folder: n.folder.clone(), message: n.message },
        keys: vec![n.key.clone()],
    }
}

impl ShaleApp {
    /// Posts what the mail view found since the last frame (NOTIF-091, NOTIF-095).
    pub(crate) fn mail_notify_tick(&mut self) {
        for n in std::mem::take(&mut self.mail.fresh.found) {
            self.notify_post(incoming(&n));
        }
    }
}
