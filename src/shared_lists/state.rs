//! What the views keep between frames: the accounts as last taken, for the tab and the side bar each
//! their own place (chosen list, keyboard, filter), the folds, and what is on the screen (EXT-570).
//!
//! A row does not move under a person who chose it: the data a place shows is `held`, and newer data
//! waits until the choice moves on. Before the first choice after opening, it is taken at once.

use super::conflict;
use super::edit::Edit;
use super::rows::*;
use crate::list_model::*;
use eframe::egui;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Where the view is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Tab,
    Side,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Pane {
    Tree,
    #[default]
    Entries,
    Detail,
}

/// Where the keyboard is in the entries: the row, and its place for when the row is gone.
#[derive(Debug, Default)]
pub struct Cursor {
    pub id: Option<RowId>,
    pub at: usize,
    /// the person went to this row, it is not only the first one
    pub chosen: bool,
}

/// One view's place.
#[derive(Debug, Default)]
pub struct Place {
    pub list: Option<ListRef>,
    pub pane: Pane,
    pub filter: String,
    pub cursor: Cursor,
    pub tree: Option<TreeId>,
    /// the account whose content is shown
    pub held: Option<Arc<Account>>,
    /// newer data with other content was seen and waits
    pub waiting: bool,
    compared: Option<Arc<Account>>,
    /// a refresh by hand: take the next data whatever the keyboard is on
    pub accept: bool,
    pub rows: Vec<Row>,
    rows_of: Option<(u64, String, String, u64, u64, u64)>,
    data_no: u64,
    pub reveal: bool,
    pub tree_reveal: bool,
    pub offset: f32,
    pub viewport: f32,
    pub tree_offset: f32,
    pub tree_viewport: f32,
    pub detail_offset: f32,
    pub detail_to: Option<f32>,
    pub focus_filter: bool,
    /// the filter box had the keyboard at the end of the last frame
    pub filter_focused: bool,
    pub edit: Edit,
}

impl Place {
    /// Keeps the chosen list while it is there or may still come; else takes the first one.
    pub fn choose(&mut self, accounts: &[Arc<Account>]) {
        if let Some(r) = &self.list {
            if account(accounts, &r.key).is_some_and(|a| a.groups.is_empty() || list_in(a, &r.list).is_some()) {
                return;
            }
        }
        let first = accounts.iter().find_map(|a| a.groups.iter().find_map(|g| g.lists.first()).map(|l| ListRef { key: a.key.clone(), list: l.id.clone() }));
        if first.is_some() {
            self.list = first;
            self.cursor = Cursor::default();
            self.edit = Edit::default();
        }
    }

    /// Did the person bring the keyboard to an entry, which must not move under it.
    pub fn holds(&self) -> bool {
        self.pane != Pane::Tree && self.cursor.chosen && matches!(self.cursor.id, Some(RowId::Entry(_) | RowId::Extra(..)))
    }

    /// Takes the newest data of the chosen list's account, unless `hold` and its content differs.
    pub fn sync(&mut self, accounts: &[Arc<Account>], hold: bool) {
        let Some(list) = &self.list else { return };
        let latest = account(accounts, &list.key);
        let (Some(latest), Some(held)) = (latest, &self.held) else {
            self.take_in(latest.cloned());
            return;
        };
        if held.key != latest.key || !hold || self.accept {
            if !Arc::ptr_eq(held, latest) {
                // a refresh by hand waits for what the reading brings
                self.accept &= latest.reading;
                self.take_in(Some(latest.clone()));
            }
            return;
        }
        if Arc::ptr_eq(held, latest) || self.compared.as_ref().is_some_and(|c| Arc::ptr_eq(c, latest)) {
            return;
        }
        let alike = match (content_of(held, &list.list), content_of(latest, &list.list)) {
            (Some(a), Some(b)) => looks_like(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if alike {
            self.take_in(Some(latest.clone()));
        } else {
            self.waiting = true;
            self.compared = Some(latest.clone());
        }
    }

    fn take_in(&mut self, latest: Option<Arc<Account>>) {
        let same = match (&self.held, &latest) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        self.waiting = false;
        self.compared = None;
        if !same {
            self.held = latest;
            self.data_no += 1;
        }
    }

    /// The content of the chosen list as it is shown.
    pub fn content(&self) -> Option<&Content> {
        content_of(self.held.as_deref()?, &self.list.as_ref()?.list)
    }

    /// Makes the rows again when the data, the list, the filter or a fold changed.
    pub fn build(&mut self, folded: &BTreeSet<Fold>, folds_no: u64) {
        let Some(list) = self.list.clone() else {
            self.rows.clear();
            return;
        };
        let of = (self.data_no, list.list.clone(), self.filter.clone(), folds_no, self.edit.no, crate::i18n::language_generation());
        if self.rows_of.as_ref() == Some(&of) {
            return;
        }
        let shut = |key: &SectionKey| folded.contains(&Fold::Section(list.clone(), key.clone()));
        let waiting = self.held.as_ref().map(|a| &a.waiting);
        let refused = self.edit.amount.as_ref().and_then(|b| b.failed.as_ref().map(|why| (b.entry.as_str(), why)));
        let below = |e: &Entry| {
            let mut lines: Vec<Extra> = refused.filter(|(id, _)| *id == e.id).map(|(_, why)| Extra::Words(super::text::refusal(why))).into_iter().collect();
            lines.extend(waiting.map(|w| conflict::question(e, w)).unwrap_or_default());
            lines
        };
        self.rows = self.content().map(|c| with_extras(entry_rows(c, &self.filter, shut), c, below)).unwrap_or_default();
        self.rows_of = Some(of);
    }

    /// Finds the row of the keyboard again; when it is gone, the one now in its place.
    pub fn resolve(&mut self) {
        if self.rows.is_empty() {
            return;
        }
        // the row at the old place first: ids from outside may repeat
        let found = self.cursor.id.as_ref().and_then(|id| {
            let kept = self.rows.get(self.cursor.at).is_some_and(|r| r.id() == *id);
            if kept {
                Some(self.cursor.at)
            } else {
                self.rows.iter().position(|r| r.id() == *id)
            }
        });
        let at = match found {
            Some(at) => at,
            None => {
                let mut at = self.cursor.at.min(self.rows.len() - 1);
                // an entry's place may now hold a heading: go on to the next entry
                let entry = !matches!(self.cursor.id, Some(RowId::Section(_)));
                if entry && matches!(self.rows[at], Row::Section { .. }) && at + 1 < self.rows.len() {
                    at += 1;
                }
                at
            }
        };
        self.cursor = Cursor { id: Some(self.rows[at].id()), at, ..self.cursor };
    }

    /// The entry the keyboard is on.
    pub fn entry(&self) -> Option<&Entry> {
        match self.rows.get(self.cursor.at)? {
            Row::Entry { at, .. } => self.content()?.entries.get(*at),
            Row::Section { .. } | Row::Extra { .. } => None,
        }
    }
}

fn content_of<'a>(account: &'a Account, list: &str) -> Option<&'a Content> {
    list_in(account, list)?.1.content.as_ref()
}

/// The state of the shared lists of one add-on.
pub struct ListsState {
    pub addon: String,
    pub accounts: Vec<Arc<Account>>,
    generation: Option<u64>,
    pub tab: Place,
    pub side: Place,
    pub folded: BTreeSet<Fold>,
    pub folds_no: u64,
    /// the lists drawn in this frame
    pub wanted: Vec<ListRef>,
    /// a view was drawn in this frame
    pub drawn: bool,
    /// where each control was drawn
    #[cfg(test)]
    pub rects: Vec<(String, egui::Rect)>,
}

impl ListsState {
    pub fn new(addon: &str) -> ListsState {
        ListsState {
            addon: addon.to_string(),
            accounts: Vec::new(),
            generation: None,
            tab: Place::default(),
            side: Place::default(),
            folded: BTreeSet::new(),
            folds_no: 0,
            wanted: Vec::new(),
            drawn: false,
            #[cfg(test)]
            rects: Vec::new(),
        }
    }

    /// Takes the accounts anew when the source says that something changed.
    pub fn update(&mut self, source: &dyn Source) {
        let generation = source.generation();
        if self.generation != Some(generation) {
            self.generation = Some(generation);
            self.accounts = source.accounts(&self.addon);
        }
    }

    /// The list the side bar shows, for the window to keep.
    pub fn side_list(&self) -> Option<&ListRef> {
        self.side.list.as_ref()
    }

    /// The list the side bar showed before.
    pub fn set_side_list(&mut self, list: ListRef) {
        self.side.list = Some(list);
    }

    /// Brings the place of `form` up to date; `active`: it has the keyboard.
    pub fn prepare(&mut self, form: Form, active: bool) {
        let place = match form {
            Form::Tab => &mut self.tab,
            Form::Side => &mut self.side,
        };
        place.choose(&self.accounts);
        let hold = active && place.holds();
        place.sync(&self.accounts, hold);
        place.build(&self.folded, self.folds_no);
        place.resolve();
    }

    pub fn place(&self, form: Form) -> &Place {
        match form {
            Form::Tab => &self.tab,
            Form::Side => &self.side,
        }
    }

    pub fn place_mut(&mut self, form: Form) -> &mut Place {
        match form {
            Form::Tab => &mut self.tab,
            Form::Side => &mut self.side,
        }
    }

    /// Notes where a control was drawn (tests).
    pub fn note(&mut self, name: impl FnOnce() -> String, rect: egui::Rect) {
        #[cfg(test)]
        self.rects.push((name(), rect));
        #[cfg(not(test))]
        let _ = (name, rect);
    }

    /// Called once in every frame, after the views, also when none is drawn: tells the source what is
    /// on the screen, and nothing at all when no view is or the window is minimised (EXT-566). The source
    /// asks by itself when something comes into view.
    pub fn end_frame(&mut self, ctx: &egui::Context, source: &mut dyn Source) {
        let minimised = ctx.input(|i| i.viewport().minimized == Some(true));
        let drawn = std::mem::take(&mut self.drawn) && !minimised;
        let wanted = std::mem::take(&mut self.wanted);
        if !drawn {
            (self.tab.cursor.chosen, self.side.cursor.chosen) = (false, false);
            self.tab.edit.later.clear();
            self.side.edit.later.clear();
            return;
        }
        for account in &self.accounts {
            let mut lists: Vec<String> = wanted.iter().filter(|r| r.key == account.key).map(|r| r.list.clone()).collect();
            lists.sort();
            lists.dedup();
            source.in_view(&account.key, &lists);
        }
    }
}
