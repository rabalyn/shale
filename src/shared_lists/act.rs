//! What a key or a click does (EXT-571). Every move of the choice first takes in data that waited.

use super::keys::Act;
use super::rows::*;
use super::state::{Form, ListsState, Pane, Place};
use crate::list_model::*;

/// What the view asks the window for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// open an address in the browser through the checked opener
    OpenUrl(String),
    /// Esc with nothing left to go back from: the keyboard goes where the window wants it
    Leave,
}

/// How far a page key moves when the height of the view is not known.
const PAGE: usize = 10;

impl ListsState {
    /// Does `act` in the view of `form`.
    pub fn apply(&mut self, form: Form, act: Act, source: &mut dyn Source, row_height: f32) -> Option<Ask> {
        if self.place(form).edit.waiting && self.waiting_keys(form, act, source) {
            return None;
        }
        match act {
            Act::Tick => self.tick(form, source),
            Act::SetAmount => self.start_amount(form),
            Act::AddLine => self.start_add(form),
            Act::Undo => self.undo(form, source),
            Act::Waiting => {
                let edit = &mut self.place_mut(form).edit;
                (edit.waiting, edit.pick) = (true, 0);
            }
            Act::Up | Act::Down | Act::First | Act::Last | Act::PageUp | Act::PageDown => self.step(form, act, row_height),
            Act::Fold => self.fold(form),
            Act::Unfold => self.unfold(form),
            Act::PrevSection => self.jump(form, false),
            Act::NextSection => self.jump(form, true),
            Act::Open => self.open_row(form, source),
            Act::Filter => {
                let place = self.place_mut(form);
                place.pane = Pane::Entries;
                place.focus_filter = true;
            }
            Act::NextPane => self.turn(form, true),
            Act::PrevPane => self.turn(form, false),
            Act::Back => return self.back(form),
            Act::Refresh => self.refresh(form, source),
            Act::OpenPage => return self.page(form),
            Act::Account => self.visit_account(form, source),
            Act::Lists => self.place_mut(form).pane = Pane::Tree,
        }
        None
    }

    /// The choice moved: what waited is taken in, and the row is found again.
    pub fn moved(&mut self, form: Form) {
        let place = match form {
            Form::Tab => &mut self.tab,
            Form::Side => &mut self.side,
        };
        place.sync(&self.accounts, false);
        place.build(&self.folded, self.folds_no);
        place.resolve();
        place.reveal = true;
    }

    /// The keyboard goes to the row `id` of the entries.
    pub fn choose_row(&mut self, form: Form, id: RowId) {
        if let Some(at) = self.place(form).rows.iter().position(|r| r.id() == id) {
            self.choose_at(form, at);
        }
    }

    /// The keyboard goes to the row at `at` of the entries.
    fn choose_at(&mut self, form: Form, at: usize) {
        let place = self.place_mut(form);
        if let Some(id) = place.rows.get(at).map(Row::id) {
            place.cursor.at = at;
            place.cursor.id = Some(id);
            place.cursor.chosen = true;
            self.moved(form);
        }
    }

    /// The keyboard goes to `id` of the tree; a list is shown at once.
    pub fn choose_tree(&mut self, form: Form, id: TreeId) {
        let place = self.place_mut(form);
        place.tree = Some(id.clone());
        place.tree_reveal = true;
        if let TreeId::List(list) = id {
            if place.list.as_ref() != Some(&list) {
                place.list = Some(list);
                place.cursor = Default::default();
                place.filter.clear();
                place.edit = Default::default();
                self.moved(form);
            }
        }
    }

    pub fn toggle(&mut self, form: Form, fold: Fold) {
        if !self.folded.remove(&fold) {
            self.folded.insert(fold);
        }
        self.folds_no += 1;
        self.moved(form);
    }

    /// Where the keyboard is in the tree: the row, or the shown list's.
    pub fn tree_at(&self, form: Form, rows: &[TreeRow]) -> usize {
        let place = self.place(form);
        let find = |id: &TreeId| rows.iter().position(|r| r.id == *id);
        let shown = place.list.clone().map(TreeId::List);
        place.tree.as_ref().and_then(find).or_else(|| shown.as_ref().and_then(find)).unwrap_or(0)
    }

    fn step(&mut self, form: Form, act: Act, row_height: f32) {
        let pane = self.place(form).pane;
        match pane {
            Pane::Tree => {
                let rows = tree_rows(&self.accounts, &self.folded);
                let page = page_of(self.place(form).tree_viewport, row_height);
                let at = target(act, self.tree_at(form, &rows), rows.len(), page);
                if let Some(row) = rows.get(at) {
                    self.choose_tree(form, row.id.clone());
                }
            }
            Pane::Entries => {
                let place = self.place(form);
                let at = target(act, place.cursor.at, place.rows.len(), page_of(place.viewport, row_height));
                self.choose_at(form, at);
            }
            Pane::Detail => {
                let place = self.place_mut(form);
                let to = match act {
                    Act::Up => place.detail_offset - row_height,
                    Act::Down => place.detail_offset + row_height,
                    Act::PageUp => place.detail_offset - row_height * PAGE as f32,
                    Act::PageDown => place.detail_offset + row_height * PAGE as f32,
                    Act::First => 0.0,
                    _ => f32::MAX / 4.0,
                };
                place.detail_to = Some(to.max(0.0));
            }
        }
    }

    fn tree_row(&self, form: Form) -> Option<TreeRow> {
        let rows = tree_rows(&self.accounts, &self.folded);
        rows.get(self.tree_at(form, &rows)).cloned()
    }

    fn section_fold(&self, form: Form, key: &SectionKey) -> Option<Fold> {
        Some(Fold::Section(self.place(form).list.clone()?, key.clone()))
    }

    fn fold(&mut self, form: Form) {
        match self.place(form).pane {
            Pane::Tree => {
                let Some(row) = self.tree_row(form) else { return };
                match (row.folded, row.id) {
                    (Some(false), TreeId::Account(key)) => self.toggle(form, Fold::Account(key)),
                    (Some(false), TreeId::Group(key, id)) => self.toggle(form, Fold::Group(key, id)),
                    (None, TreeId::List(list)) => {
                        let group = self.accounts.iter().find(|a| a.key == list.key).and_then(|a| list_in(a, &list.list)).map(|(g, _)| g.id.clone());
                        if let Some(id) = group {
                            self.place_mut(form).tree = Some(TreeId::Group(list.key, id));
                        }
                    }
                    _ => {}
                }
            }
            Pane::Entries => {
                let place = self.place(form);
                let key = match place.rows.get(place.cursor.at) {
                    Some(Row::Section { key, folded: false, .. }) => key.clone(),
                    Some(Row::Entry { section, .. } | Row::Extra { section, .. }) if place.filter.is_empty() => section.clone(),
                    _ => return,
                };
                let Some(fold) = self.section_fold(form, &key) else { return };
                self.place_mut(form).cursor.id = Some(RowId::Section(key));
                self.toggle(form, fold);
            }
            Pane::Detail => self.place_mut(form).pane = Pane::Entries,
        }
    }

    fn unfold(&mut self, form: Form) {
        match self.place(form).pane {
            Pane::Tree => match self.tree_row(form).map(|r| (r.folded, r.id)) {
                Some((Some(true), TreeId::Account(key))) => self.toggle(form, Fold::Account(key)),
                Some((Some(true), TreeId::Group(key, id))) => self.toggle(form, Fold::Group(key, id)),
                Some((None, _)) => self.place_mut(form).pane = Pane::Entries,
                _ => {}
            },
            Pane::Entries => match self.place(form).rows.get(self.place(form).cursor.at) {
                Some(Row::Section { key, folded: true, .. }) => {
                    if let Some(fold) = self.section_fold(form, &key.clone()) {
                        self.toggle(form, fold);
                    }
                }
                Some(Row::Entry { .. }) => self.place_mut(form).pane = Pane::Detail,
                _ => self.step(form, Act::Down, 0.0),
            },
            Pane::Detail => {}
        }
    }

    /// The heading after or before the keyboard.
    fn jump(&mut self, form: Form, forward: bool) {
        let place = self.place(form);
        let heading = |r: &&Row| matches!(r, Row::Section { .. });
        let at = place.cursor.at.min(place.rows.len());
        let found = if forward { place.rows.iter().skip(at + 1).find(heading) } else { place.rows[..at].iter().rev().find(heading) };
        if let Some(id) = found.map(Row::id) {
            self.place_mut(form).pane = Pane::Entries;
            self.choose_row(form, id);
        }
    }

    fn open_row(&mut self, form: Form, source: &mut dyn Source) {
        match self.place(form).pane {
            Pane::Tree => match self.tree_row(form).map(|r| r.id) {
                Some(TreeId::Account(key)) => self.toggle(form, Fold::Account(key)),
                Some(TreeId::Group(key, id)) => self.toggle(form, Fold::Group(key, id)),
                Some(id @ TreeId::List(_)) => {
                    self.choose_tree(form, id);
                    self.place_mut(form).pane = Pane::Entries;
                }
                None => {}
            },
            Pane::Entries => match self.place(form).rows.get(self.place(form).cursor.at) {
                Some(Row::Section { key, .. }) => {
                    if let Some(fold) = self.section_fold(form, &key.clone()) {
                        self.toggle(form, fold);
                    }
                }
                Some(Row::Entry { .. }) => self.place_mut(form).pane = Pane::Detail,
                Some(Row::Extra { line: Extra::Choice(_, ask), .. }) => {
                    let ask = ask.clone();
                    self.send_or_say(form, ask, source);
                }
                Some(Row::Extra { .. }) | None => {}
            },
            Pane::Detail => {}
        }
    }

    pub(super) fn turn(&mut self, form: Form, forward: bool) {
        let place = self.place_mut(form);
        place.pane = match (place.pane, forward) {
            (Pane::Tree, true) | (Pane::Detail, false) => Pane::Entries,
            (Pane::Entries, true) | (Pane::Tree, false) => Pane::Detail,
            (Pane::Detail, true) | (Pane::Entries, false) => Pane::Tree,
        };
        place.tree_reveal = true;
    }

    fn back(&mut self, form: Form) -> Option<Ask> {
        if self.place(form).edit.amount.is_some() {
            self.close_amount(form);
            return None;
        }
        let place = self.place_mut(form);
        if !place.filter.is_empty() {
            place.filter.clear();
            self.moved(form);
            return None;
        }
        match place.pane {
            Pane::Detail => place.pane = Pane::Entries,
            Pane::Entries => place.pane = Pane::Tree,
            Pane::Tree => return Some(Ask::Leave),
        }
        None
    }

    /// Asks the source anew, for the shown list's account or else for all.
    fn refresh(&mut self, form: Form, source: &mut dyn Source) {
        match self.place(form).list.as_ref().map(|l| l.key.clone()) {
            Some(key) => source.refresh(&key),
            None => self.accounts.iter().for_each(|a| source.refresh(&a.key)),
        }
        if self.place(form).waiting {
            self.moved(form);
        }
        self.place_mut(form).accept = true;
    }

    /// Why the shown list could not be read: the list's reason, its group's or its account's.
    pub fn failure(&self, form: Form) -> Option<Why> {
        let list = self.place(form).list.as_ref()?;
        let account = account(&self.accounts, &list.key)?;
        let found = list_in(account, &list.list);
        found.and_then(|(g, l)| l.failed.clone().or_else(|| g.failed.clone())).or_else(|| account.failed.clone())
    }

    /// The account whose key was refused: the shown list's, else any.
    pub fn refused(&self, form: Form) -> Option<Key> {
        if self.failure(form) == Some(Why::RefusedKey) {
            return self.place(form).list.as_ref().map(|l| l.key.clone());
        }
        let refused = |a: &&std::sync::Arc<Account>| a.failed == Some(Why::RefusedKey) || a.groups.iter().any(|g| g.failed == Some(Why::RefusedKey));
        self.accounts.iter().find(refused).map(|a| a.key.clone())
    }

    fn visit_account(&mut self, form: Form, source: &mut dyn Source) {
        if let Some(key) = self.refused(form) {
            source.open_account(&key);
        }
    }

    /// The web address of the shown list, only an `http` or `https` one that the opener accepts.
    pub fn address(&self, form: Form) -> Option<String> {
        let place: &Place = self.place(form);
        let list = place.list.as_ref()?;
        let url = list_in(account(&self.accounts, &list.key)?, &list.list)?.1.url.clone()?;
        let lower = url.to_ascii_lowercase();
        let web = lower.starts_with("https://") || lower.starts_with("http://");
        (web && crate::opener::check_url(&url).is_ok()).then_some(url)
    }

    fn page(&mut self, form: Form) -> Option<Ask> {
        self.address(form).map(Ask::OpenUrl)
    }
}

fn page_of(viewport: f32, row_height: f32) -> usize {
    if viewport > 0.0 && row_height > 0.0 {
        ((viewport / row_height) as usize).max(2) - 1
    } else {
        PAGE
    }
}

/// The row a movement leads to.
fn target(act: Act, at: usize, len: usize, page: usize) -> usize {
    let last = len.saturating_sub(1);
    match act {
        Act::Up => at.saturating_sub(1),
        Act::Down => (at + 1).min(last),
        Act::First => 0,
        Act::Last => last,
        Act::PageUp => at.saturating_sub(page),
        Act::PageDown => (at + page).min(last),
        _ => at,
    }
}
