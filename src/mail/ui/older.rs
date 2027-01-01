//! The rest of a folder that is listed on demand (Trash, Junk, All Mail), a page at a time (MAIL-258): a listing
//! fetches the newest [`crate::mail::ui::LISTING_LIMIT`] headers that are not in the index yet, and scrolling to the end
//! of the list asks for the next ones. A page is chosen by UID from a fresh search, never by a position; what the person
//! sees stays where it is when the rows of a page take their places.
//!
//! The hits of a mail search are listed a page at a time too (MAIL-260): a further page asks the same question again for
//! more rows, so a page never skips or repeats a mail when others came or went in between.

use crate::config::Config;
use crate::link_pages::{rest_line, Gesture, Rest};
use crate::mail::db::MessageSummary;
use crate::mail::imap_sync::{self, Listed, Unread, NO_PASSWORD};
use crate::mail::keys::MenuTarget;
use crate::mail::ui::{flatten, key_account, Event, ListingState, MailView, Retry, LISTING_LIMIT, SEARCH_LIMIT};
use eframe::egui::{self, Rect, Ui};
use std::collections::HashMap;

/// What a listed folder has beyond the headers that are here.
#[derive(Default)]
pub struct Older {
    /// how many messages the server has in the window that are not in the index
    pub left: usize,
    pub loading: bool,
    failed: bool,
    /// asked for, and no headers came
    pub unread: Unread,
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

/// How far the lists of the mail view reach.
pub struct Paging {
    pub listings: HashMap<i64, ListingState>,
    /// what the listed folders have beyond the headers that are here (MAIL-258)
    pub older: HashMap<i64, Older>,
    pub(crate) gesture: Gesture,
    /// how far down the hits of a search the person went (MAIL-260)
    pub hits: SearchPages,
    /// headers one listing fetches: [`LISTING_LIMIT`]; a test sets fewer
    pub(crate) limit: usize,
    /// a key went to the last row: the next page is wanted
    pub(crate) wanted: bool,
    /// where the list is scrolled to, and whether rows that came in above moved it
    pub(crate) offset: f32,
    pub(crate) shifted: bool,
}

impl Default for Paging {
    fn default() -> Self {
        Paging { listings: HashMap::new(), older: HashMap::new(), gesture: Default::default(), hits: Default::default(), limit: LISTING_LIMIT, wanted: false, offset: 0.0, shifted: false }
    }
}

/// How far down the hits of a search the person went.
pub struct SearchPages {
    /// hits one page has: [`SEARCH_LIMIT`]; a test sets fewer
    pub page: usize,
    /// hits the question asks for
    pub shown: usize,
    /// there are hits beyond those
    pub more: bool,
    /// a further page is on its way
    asked: bool,
    failed: bool,
    /// the query and folder the pages are of
    of: (String, Option<i64>),
}

impl Default for SearchPages {
    fn default() -> Self {
        SearchPages { page: SEARCH_LIMIT, shown: 0, more: false, asked: false, failed: false, of: Default::default() }
    }
}

impl SearchPages {
    /// The question is about to be asked: another one starts at its first page. Returns how many hits to ask for.
    pub(crate) fn follow(&mut self, query: &str, folder: Option<i64>) -> usize {
        if self.shown == 0 || self.of.0 != query || self.of.1 != folder {
            *self = SearchPages { page: self.page, shown: self.page, of: (query.to_string(), folder), ..SearchPages::default() };
        }
        self.shown
    }

    /// The search is over: the next one starts at its first page.
    pub(crate) fn reset(&mut self) {
        *self = SearchPages { page: self.page, ..SearchPages::default() };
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

impl MailView {
    /// What the last line of the list of folder `id` says; `Unknown`: there is no line.
    pub(crate) fn older_rest(&self, id: i64) -> Rest {
        match (self.paging.listings.get(&id), self.paging.older.get(&id)) {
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
        let Some(o) = self.paging.older.get_mut(&id) else { return };
        (o.loading, o.failed) = (true, false);
        let skip = o.unread.clone();
        let connector = self.lazy_connector(&account, None);
        let (opts, limit) = (self.opts.clone(), self.paging.limit);
        self.spawn(move || imap_sync::fetch_folder_listing(&store, &connector, &row.account, &row.name, limit, &skip, &opts), move |r| Event::Listing { folder: id, older: true, result: flatten(r) });
    }

    /// A listing, or a further page of one, came.
    pub(crate) fn listing_arrived(&mut self, folder: i64, older: bool, result: Result<Listed, String>) {
        match result {
            Ok(l) => {
                if !older {
                    self.paging.listings.insert(folder, ListingState::Done(l.added));
                }
                self.paging.older.insert(folder, Older { left: l.left, unread: l.unread, ..Older::default() });
            }
            Err(e) => {
                if e.contains(NO_PASSWORD) {
                    self.ask_password(&key_account(&self.folders, folder), Retry::Listing(folder));
                }
                if older {
                    if let Some(o) = self.paging.older.get_mut(&folder) {
                        (o.loading, o.failed) = (false, true);
                    }
                } else {
                    self.paging.listings.insert(folder, ListingState::Failed(e));
                }
            }
        }
        self.dirty = true;
    }

    /// Messages of the shown folder that gave no headers.
    pub(crate) fn unread_count(&self) -> usize {
        match (self.folder.and_then(|id| self.paging.older.get(&id)), &self.results) {
            (Some(o), None) => o.unread.uids.len(),
            _ => 0,
        }
    }

    /// What the line after the last row of the list says; `Unknown`: there is no line.
    pub(crate) fn tail_rest(&self) -> Rest {
        if self.results.is_none() {
            return self.folder.map_or(Rest::Unknown, |id| self.older_rest(id));
        }
        match &self.paging.hits {
            h if h.asked && self.searching => Rest::Loading,
            h if h.failed => Rest::Failed,
            h if h.more => Rest::More,
            _ => Rest::Unknown,
        }
    }

    /// Fetch what comes after the last row: the next hits of a search, else older headers of the folder.
    pub(crate) fn load_tail(&mut self, cfg: &Config) {
        if self.results.is_some() {
            self.load_more_hits();
        } else if let Some(id) = self.folder {
            self.load_older(cfg, id);
        }
    }

    fn load_more_hits(&mut self) {
        if !self.tail_rest().can_ask() {
            return;
        }
        self.paging.hits.shown += self.paging.hits.page;
        (self.paging.hits.asked, self.paging.hits.failed) = (true, false);
        self.run_search();
    }

    /// The hits of a search came. A further page leaves the cursor on its mail; an open menu always stays with its
    /// mail or closes.
    pub(crate) fn search_arrived(&mut self, result: Result<Vec<MessageSummary>, String>) {
        self.searching = false;
        let asked = std::mem::take(&mut self.paging.hits.asked);
        let mut found = match result {
            Ok(v) => v,
            Err(_) if asked => {
                self.paging.hits.failed = true;
                self.paging.hits.shown = self.paging.hits.shown.saturating_sub(self.paging.hits.page);
                return;
            }
            Err(e) => {
                self.results = Some(vec![]);
                self.search_error = Some(e);
                return;
            }
        };
        self.paging.hits.more = found.len() > self.paging.hits.shown;
        found.truncate(self.paging.hits.shown);
        let id_at = |i: usize| self.row(i).map(|m| m.id);
        let cursor = self.cursor.filter(|_| asked).and_then(id_at);
        let menu = self.kbd.menu.as_ref().and_then(|m| match m.target {
            MenuTarget::Message(i) => Some(id_at(i)),
            _ => None,
        });
        let place = |id: i64| found.iter().position(|m| m.id == id);
        self.cursor = if std::mem::take(&mut self.to_results) && !found.is_empty() { Some(0) } else { cursor.and_then(place) };
        if let Some(held) = menu {
            match held.and_then(place) {
                Some(now) => {
                    if let Some(m) = self.kbd.menu.as_mut() {
                        m.target = MenuTarget::Message(now);
                    }
                }
                None => self.kbd.menu = None,
            }
        }
        self.results = Some(found);
        self.search_error = None;
    }

    /// The line after the last row: there are older mails; it asks for them when it comes into sight.
    pub(crate) fn older_line(&mut self, ui: &mut Ui, cfg: &Config, rows: usize, rects: &mut Vec<(String, Rect)>) {
        let (rest, unread) = (self.tail_rest(), self.unread_count());
        let mut gesture = std::mem::take(&mut self.paging.gesture);
        let (at, ask) = ui
            .horizontal(|ui| {
                ui.add_space(10.0);
                let line = rest_line(ui, &mut gesture, rest, rows);
                if unread > 0 {
                    let text = format!("{unread} message{} could not be read.", if unread == 1 { "" } else { "s" });
                    let r = ui.label(egui::RichText::new(text).weak());
                    rects.push(("mail:unread".into(), r.rect));
                }
                line
            })
            .inner;
        self.paging.gesture = gesture;
        if let Some(at) = at {
            rects.push(("mail:older".into(), at));
        }
        if ask {
            self.load_tail(cfg);
        }
    }

    /// Before the list is read anew: where the rows are that must be found again.
    pub(crate) fn pin_rows(&self) -> Pin {
        if self.results.is_some() || self.local_view.is_some() {
            return Pin::default();
        }
        // only a list that gets pages is held where it is; new mail in any other list comes in at the top as before
        let paged = self.folder.is_some_and(|f| self.paging.older.contains_key(&f));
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
                    self.paging.offset = (self.paging.offset + by as f32 * crate::mail::view::row_h()).max(0.0);
                    self.paging.shifted = true;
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
