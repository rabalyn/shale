//! The rest of a folder that is listed on demand (Trash, Junk, All Mail), a page at a time (MAIL-258): a listing
//! fetches the newest [`crate::mail::ui::LISTING_LIMIT`] headers that are not in the index yet, and scrolling to the end
//! of the list asks for the next ones. A page is chosen by UID from a fresh search, never by a position; what the person
//! sees stays where it is when the rows of a page take their places.

use crate::config::Config;
use crate::link_pages::{rest_line, Rest};
use crate::mail::db::MessageSummary;
use crate::mail::imap_sync::{self, Listed, NO_PASSWORD};
use crate::mail::keys::MenuTarget;
use crate::mail::ui::{flatten, key_account, Event, ListingState, MailState, Retry};
use eframe::egui::{Rect, Ui};

/// What a listed folder has beyond the headers that are here.
#[derive(Default)]
pub struct Older {
    /// how many messages the server has in the window that are not in the index
    pub left: usize,
    pub loading: bool,
    failed: bool,
}

impl Older {
    fn rest(&self) -> Rest {
        if self.loading {
            Rest::Loading
        } else if self.left == 0 {
            Rest::Unknown
        } else if self.failed {
            Rest::Failed
        } else {
            Rest::More
        }
    }
}

/// A row that has to be found again after the list is read anew: its message and where it was.
struct Held {
    id: i64,
    date: Option<i64>,
    uid: u32,
    at: usize,
}

impl Held {
    fn of(row: Option<&MessageSummary>, at: usize) -> Option<Held> {
        row.map(|m| Held { id: m.id, date: m.date, uid: m.uid, at })
    }
}

/// The rows to find again: the first one in sight, and the one a menu is open on.
#[derive(Default)]
pub(crate) struct Pin {
    top: Option<Held>,
    menu: Option<Held>,
}

impl MailState {
    /// What the last line of the list of folder `id` says; `Unknown`: there is no line.
    pub(crate) fn older_rest(&self, id: i64) -> Rest {
        match (self.listings.get(&id), self.older.get(&id)) {
            (Some(ListingState::Done(_)), Some(o)) if self.results.is_none() => o.rest(),
            _ => Rest::Unknown,
        }
    }

    /// Fetch the next page of headers of folder `id`; nothing when there is none or one is on its way.
    pub(crate) fn load_older(&mut self, cfg: &Config, id: i64) {
        if !self.older_rest(id).can_ask() {
            return;
        }
        let Some(row) = self.folder_row(id).cloned() else { return };
        let (Some(store), Some(account)) = (self.ready_store(), cfg.mail_accounts.iter().find(|a| a.id == row.account).cloned()) else { return };
        if let Some(o) = self.older.get_mut(&id) {
            (o.loading, o.failed) = (true, false);
        }
        let connector = self.lazy_connector(&account, None);
        let (opts, limit) = (self.opts.clone(), self.listing_limit);
        self.spawn(move || imap_sync::fetch_folder_listing(&store, &connector, &row.account, &row.name, limit, &opts), move |r| Event::Listing { folder: id, older: true, result: flatten(r) });
    }

    /// A listing, or a further page of one, came.
    pub(crate) fn listing_arrived(&mut self, folder: i64, older: bool, result: Result<Listed, String>) {
        match result {
            Ok(l) => {
                if !older {
                    self.listings.insert(folder, ListingState::Done(l.added));
                }
                self.older.insert(folder, Older { left: l.left, ..Older::default() });
            }
            Err(e) => {
                if e.contains(NO_PASSWORD) {
                    self.ask_password(&key_account(&self.folders, folder), Retry::Listing(folder));
                }
                if older {
                    if let Some(o) = self.older.get_mut(&folder) {
                        (o.loading, o.failed) = (false, true);
                    }
                } else {
                    self.listings.insert(folder, ListingState::Failed(e));
                }
            }
        }
        self.dirty = true;
    }

    /// The line after the last row: there are older mails; it asks for them when it comes into sight.
    pub(crate) fn older_line(&mut self, ui: &mut Ui, cfg: &Config, rows: usize, rects: &mut Vec<(String, Rect)>) {
        let Some(id) = self.folder else { return };
        let rest = self.older_rest(id);
        let mut gesture = std::mem::take(&mut self.older_gesture);
        let (at, ask) = ui
            .horizontal(|ui| {
                ui.add_space(10.0);
                rest_line(ui, &mut gesture, rest, rows)
            })
            .inner;
        self.older_gesture = gesture;
        if let Some(at) = at {
            rects.push(("mail:older".into(), at));
        }
        if ask {
            self.load_older(cfg, id);
        }
    }

    /// Before the list is read anew: where the rows are that must be found again.
    pub(crate) fn pin_rows(&self) -> Pin {
        if self.results.is_some() || self.local_view.is_some() {
            return Pin::default();
        }
        // only a list that gets pages is held where it is; new mail in any other list comes in at the top as before
        let paged = self.folder.is_some_and(|f| self.older.contains_key(&f));
        let at = self.visible.start;
        let top = (paged && at > 0).then(|| Held::of(self.row(at), at)).flatten();
        let menu = match self.kbd.menu.as_ref().map(|m| m.target) {
            Some(MenuTarget::Message(i)) => Held::of(self.row(i), i),
            _ => None,
        };
        Pin { top, menu }
    }

    /// After the list was read anew: the view moves by the rows that came in above it, and an open menu stays with its
    /// message; it closes when that message is not there any more, so it never acts on another one (MAIL-259).
    pub(crate) fn unpin_rows(&mut self, pin: Pin) {
        if let Some(top) = pin.top {
            if let Some(now) = self.find_row(&top) {
                let by = now as isize - top.at as isize;
                if by != 0 {
                    self.visible = now..self.visible.end.saturating_add_signed(by);
                    self.list_offset = (self.list_offset + by as f32 * crate::mail::view::ROW_H).max(0.0);
                    self.list_shifted = true;
                }
            }
        }
        if let Some(held) = pin.menu {
            match self.find_row(&held) {
                Some(now) => {
                    if let Some(m) = self.kbd.menu.as_mut() {
                        m.target = MenuTarget::Message(now);
                    }
                }
                None => self.kbd.menu = None,
            }
        }
    }

    /// The row of the held message in the list as it is now.
    fn find_row(&mut self, held: &Held) -> Option<usize> {
        let folder = self.folder?;
        let at = usize::try_from(self.reader.as_ref()?.position_in_list(folder, held.date, held.uid).ok()?).ok()?;
        self.ensure_rows(at..at + 1);
        self.row(at).is_some_and(|m| m.id == held.id).then_some(at)
    }
}
