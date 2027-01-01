//! **To approve** (NAV-083, NAV-084): the third entry of the switch of the view, the values that wait for the person's answer. The list is made
//! in the background by the window ([`crate::app::approve`]) and kept here; this draws it and says what was clicked.

use super::{Mode, Sort, Unlinked};
use crate::app::{muted, Action, ShaleApp};
use crate::clickable::ComboBoxPointer;
use crate::people::waiting::answer::{label, offered, Answer};
use crate::people::waiting::{title, Entry, Listing};
use crate::properties_ui::waiting::{buttons, describe, discard_question, origin, why_less};
use crate::theme;
use crate::vault::rel_to_string;
use eframe::egui::{self, Role, Ui, WidgetInfo};
use std::sync::Arc;

/// What the person did in the view or at a card.
#[derive(Clone, Debug)]
pub enum Act {
    Answer(Vec<Entry>, Answer),
    /// take back the answers given last
    Undo,
}

/// The state of the list.
#[derive(Default)]
pub struct Approve {
    /// what the files and notes say, as last read
    pub entries: Arc<Vec<Entry>>,
    pub problems: Vec<(std::path::PathBuf, String)>,
    /// the entries with a checked box
    pub checked: Vec<Entry>,
    /// show only the entries from this source
    pub source: Option<String>,
    /// why an entry was not answered
    pub reasons: Vec<(Entry, String)>,
    /// an answer that throws a value away and is asked about first
    pub confirm: Option<(Vec<Entry>, Answer)>,
    pub rows: crate::virtual_list::RowHeights,
}

impl Approve {
    /// Take a new reading: what is checked or explained stays only while its entry is unchanged. True when the list or its problems changed.
    pub fn take(&mut self, listing: Listing) -> bool {
        let problems: Vec<_> = listing.problems.iter().map(|(p, why)| (p.clone(), why.words())).collect();
        let changed = problems != self.problems || listing.entries != *self.entries;
        self.problems = problems;
        self.entries = Arc::new(listing.entries);
        let entries = self.entries.clone();
        self.checked.retain(|e| entries.contains(e));
        self.reasons.retain(|(e, _)| entries.contains(e));
        if self.confirm.as_ref().is_some_and(|(es, _)| !es.iter().all(|e| entries.contains(e))) {
            self.confirm = None;
        }
        changed
    }

    /// The entries of the list: of the chosen source, sorted by name or by day (the sort of the view).
    pub fn shown(&self, sort: Sort) -> Vec<Entry> {
        let mut list: Vec<Entry> = self.entries.iter().filter(|e| self.source.as_ref().is_none_or(|s| *s == e.source)).cloned().collect();
        match sort {
            // (the entries come sorted by name)
            Sort::NameAsc => {}
            Sort::NameDesc => list.reverse(),
            Sort::ChangedDesc => list.sort_by(|a, b| b.day.cmp(&a.day)),
            Sort::ChangedAsc => list.sort_by(|a, b| a.day.cmp(&b.day)),
        }
        list
    }

    /// NAV-084: the answers that every checked entry allows.
    pub fn common(&self) -> Vec<Answer> {
        let Some((first, rest)) = self.checked.split_first() else { return vec![] };
        offered(first).into_iter().filter(|a| rest.iter().all(|e| offered(e).contains(a))).collect()
    }

    /// Ask for the answer, or keep it for the question first when it throws a value away.
    pub fn choose(&mut self, entries: Vec<Entry>, answer: Answer, actions: &mut Vec<Action>) {
        if answer == Answer::Discard {
            self.confirm = Some((entries, answer));
        } else {
            actions.push(Action::Waiting(Box::new(Act::Answer(entries, answer))));
        }
    }
}

impl ShaleApp {
    pub(crate) fn approve_view(&mut self, ui: &mut Ui, col: f32) {
        let st = &mut self.unlinked;
        let sort = st.sort;
        let list = st.approve.shown(sort);
        let Unlinked { approve, rects, .. } = st;
        let actions = &mut self.actions;
        for (file, why) in &approve.problems {
            ui.label(egui::RichText::new(format!("{}: {why}", rel_to_string(file))).color(theme::palette().link_missing));
        }
        let mut sources: Vec<&String> = approve.entries.iter().map(|e| &e.source).collect();
        sources.sort();
        sources.dedup();
        if sources.len() > 1 {
            let mut chosen = approve.source.clone();
            ui.horizontal(|ui| {
                let name = ui.label("Source");
                let list = egui::ComboBox::from_id_salt("approve-source").selected_text(chosen.clone().unwrap_or_else(|| "All".into()));
                let shown = list.show_pointer(ui, |ui| {
                    ui.selectable_value(&mut chosen, None, "All");
                    for s in &sources {
                        ui.selectable_value(&mut chosen, Some((*s).clone()), s.as_str());
                    }
                });
                shown.response.labelled_by(name.id);
            });
            approve.source = chosen;
        }
        if list.is_empty() {
            ui.add_space(10.0);
            ui.label(muted(Mode::ToApprove.empty()));
        } else {
            let mut all = list.iter().all(|e| approve.checked.contains(e));
            if ui.checkbox(&mut all, "All shown").changed() {
                approve.checked = if all { list.clone() } else { vec![] };
            }
        }
        if !approve.checked.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} checked:", approve.checked.len()));
                let common = approve.common();
                if common.is_empty() {
                    ui.label(muted("no answer is allowed for all of them"));
                }
                for a in common {
                    let r = ui.button(label(&approve.checked[0], a));
                    rects.push((format!("bulk:{a:?}"), r.rect));
                    if r.clicked() {
                        let entries = approve.checked.clone();
                        approve.choose(entries, a, actions);
                    }
                }
            });
        }
        if let Some((entries, answer)) = approve.confirm.clone() {
            if let Some(yes) = discard_question(ui, entries.len()) {
                approve.confirm = None;
                if yes {
                    actions.push(Action::Waiting(Box::new(Act::Answer(entries, answer))));
                }
            }
        }
        ui.add_space(8.0);
        let mut rows = std::mem::take(&mut approve.rows);
        rows.show(ui, list.len(), 52.0, |ui, i| row(ui, col, &list[i], approve, rects, actions));
        approve.rows = rows;
    }
}

fn row(ui: &mut Ui, col: f32, e: &Entry, approve: &mut Approve, rects: &mut Vec<(String, egui::Rect)>, actions: &mut Vec<Action>) {
    let name = title(&e.note);
    let (field, change) = describe(e);
    ui.set_max_width(col - 16.0);
    ui.horizontal_wrapped(|ui| {
        let mut on = approve.checked.contains(e);
        let check = ui.checkbox(&mut on, "");
        check.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, format!("Select {name}, {field}")));
        if check.changed() {
            if on {
                approve.checked.push(e.clone());
            } else {
                approve.checked.retain(|c| c != e);
            }
        }
        if crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(&name).size(theme::subheading_size()).color(theme::palette().text_strong))).clicked() {
            actions.push(Action::Open { rel: e.note.clone(), new_tab: false });
        }
        ui.label(format!("{field}: {change}"));
        ui.label(muted(format!("from {}", origin(e))));
    });
    // the answers on a line of their own, however long the text is
    if let Some(a) = ui.horizontal_wrapped(|ui| buttons(ui, e)).inner {
        approve.choose(vec![e.clone()], a, actions);
    }
    rects.push((format!("row:{name}:{field}"), ui.min_rect()));
    let reason = approve.reasons.iter().find(|(r, _)| r == e).map(|(_, why)| why.as_str());
    for why in why_less(e).into_iter().chain(reason) {
        ui.label(muted(why));
    }
    ui.add_space(4.0);
}
