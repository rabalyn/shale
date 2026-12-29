//! Back and Forward for the filter of a graph view (LINK-054, LINK-055; the Tags switch is a step too, LINK-058): the steps a view remembers, what they are called, and the
//! buttons and menu entries that walk them.

use super::search::Term;
use super::{left_out, GraphClick};
use crate::i18n::{tr, tr_args, tr_count};
use crate::vault_state::GraphFilter;
use eframe::egui::{self, Ui};

/// How many steps a view keeps (LINK-054); the oldest is dropped.
pub const STEPS_MAX: usize = 50;

/// One step: a change of the filter of the view, or of the notes left out (LINK-054).
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// the own part of the filter (`views::own_part`) before and after
    Filter { before: GraphFilter, after: GraphFilter },
    /// these notes were left out (`out`), or brought back (not `out`)
    LeftOut { keys: Vec<String>, out: bool },
    /// the search term, with its kind and depth, before and after (LINK-077)
    Search { before: Term, after: Term },
}

impl Change {
    /// Undo (`undo`) or redo a change of the notes left out in `list`, which is the vault's. A note another view already brought back
    /// or left out is skipped: only these notes are touched. Whether `list` changed; a change of the filter touches no list.
    pub fn apply_list(&self, list: &mut Vec<String>, undo: bool) -> bool {
        let Change::LeftOut { keys, out } = self else { return false };
        let want_out = *out != undo;
        let mut changed = false;
        for key in keys {
            changed |= if want_out { left_out::leave_out(list, key) } else { left_out::bring_back(list, key) };
        }
        changed
    }

    /// What the step did, in words for a tooltip: “Year 2023 off”, “Focus on March 2024”, “Leave out “Plan””.
    pub fn what(&self) -> String {
        match self {
            Change::Filter { before, after } => filter_what(before, after),
            Change::Search { before, after } => search_what(before, after),
            Change::LeftOut { keys, out } => match (keys.as_slice(), *out) {
                ([key], true) => tr_args("graph-back-leave-out", &[("name", &left_out::label(key))]),
                ([key], false) => tr_args("graph-back-bring-back", &[("name", &left_out::label(key))]),
                (keys, true) => tr_count("graph-back-leave-out-n", keys.len()),
                (keys, false) => tr_count("graph-back-bring-back-n", keys.len()),
            },
        }
    }
}

/// What a change of the term did: “Search “plan””, “Clear the search”, or “Search change” when only its kind or depth changed.
fn search_what(before: &Term, after: &Term) -> String {
    match (before.text == after.text, after.typed()) {
        (true, _) => tr("graph-back-search-change"),
        (false, true) => tr_args("graph-back-search", &[("term", after.text.trim())]),
        (false, false) => tr("graph-back-search-clear"),
    }
}

fn month_name(month: u32) -> &'static str {
    crate::time::MONTHS.get((month as usize).wrapping_sub(1)).copied().unwrap_or("Month")
}

/// The items that are in one list and not in the other, each with whether it is off now.
fn flips<T: PartialEq + Clone>(before: &[T], after: &[T]) -> Vec<(T, bool)> {
    let on = before.iter().filter(|t| !after.contains(t)).map(|t| (t.clone(), false));
    let off = after.iter().filter(|t| !before.contains(t)).map(|t| (t.clone(), true));
    off.chain(on).collect()
}

/// The one thing a change of the filter did, or “Filter change” when it did several.
fn filter_what(before: &GraphFilter, after: &GraphFilter) -> String {
    let mut parts = vec![];
    parts.extend(flips(&before.years_off, &after.years_off).into_iter().map(|(y, off)| if off { tr_args("graph-back-year-off", &[("year", &y.to_string())]) } else { tr_args("graph-back-year-on", &[("year", &y.to_string())]) }));
    parts.extend(flips(&before.months_off, &after.months_off).into_iter().map(|(m, off)| if off { tr_args("graph-back-month-off", &[("month", month_name(m))]) } else { tr_args("graph-back-month-on", &[("month", month_name(m))]) }));
    parts.extend(flips(&before.types_off, &after.types_off).into_iter().map(|(t, off)| if off { tr_args("graph-back-type-off", &[("type", t.as_str())]) } else { tr_args("graph-back-type-on", &[("type", t.as_str())]) }));
    if before.undated_off != after.undated_off {
        parts.push(if after.undated_off { tr("graph-back-undated-off") } else { tr("graph-back-undated-on") });
    }
    if before.tags != after.tags {
        parts.push(if after.tags { tr("graph-back-tags-on") } else { tr("graph-back-tags-off") });
    }
    if before.tag_scope != after.tag_scope {
        parts.push(tr("graph-back-tag-scope"));
    }
    if before.focus != after.focus {
        parts.push(match after.focus {
            Some((year, month)) => tr_args("graph-back-focus", &[("month", month_name(month)), ("year", &year.to_string())]),
            None => tr("graph-month-all"),
        });
    }
    match parts.len() {
        1 => parts.remove(0),
        _ => tr("graph-back-filter-change"),
    }
}

/// The steps of one view, in memory only (LINK-054): what can be undone, and what was undone and can be done again.
#[derive(Clone, Debug, Default)]
pub struct History {
    done: Vec<Change>,
    undone: Vec<Change>,
}

impl History {
    /// A new change: it is the newest step, and what was undone is forgotten. The oldest step goes past [`STEPS_MAX`].
    pub fn record(&mut self, change: Change) {
        self.undone.clear();
        self.done.push(change);
        if self.done.len() > STEPS_MAX {
            self.done.remove(0);
        }
    }

    /// Take the newest step to undo it; it can be done again by [`History::forward`].
    pub fn back(&mut self) -> Option<Change> {
        let change = self.done.pop()?;
        self.undone.push(change.clone());
        Some(change)
    }

    /// Take the step that was undone last, to do it again.
    pub fn forward(&mut self) -> Option<Change> {
        let change = self.undone.pop()?;
        self.done.push(change.clone());
        Some(change)
    }

    pub fn can_back(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.undone.is_empty()
    }

    /// The text of the Back button's tooltip and menu entry.
    pub fn back_text(&self) -> String {
        match self.done.last() {
            Some(c) => tr_args("graph-back", &[("what", &c.what())]),
            None => tr("graph-back-none"),
        }
    }

    /// The text of the Forward button's tooltip and menu entry.
    pub fn forward_text(&self) -> String {
        match self.undone.last() {
            Some(c) => tr_args("graph-forward", &[("what", &c.what())]),
            None => tr("graph-forward-none"),
        }
    }

    /// Forget every step (a pull or a restore replaces the whole filter, so the steps no longer lead anywhere).
    pub fn clear(&mut self) {
        *self = History::default();
    }

    /// How many steps can be undone.
    #[cfg(test)]
    pub fn steps(&self) -> usize {
        self.done.len()
    }
}

/// The Back and Forward buttons at the start of the line above the graph; what a click asks for. Grey when there is nothing to do.
pub(super) fn buttons(ui: &mut Ui, history: &History) -> Option<GraphClick> {
    let back = button(ui, "←", history.back_text(), history.can_back(), GraphClick::Back);
    let forward = button(ui, "→", history.forward_text(), history.can_forward(), GraphClick::Forward);
    back.or(forward)
}

fn button(ui: &mut Ui, arrow: &str, tip: String, on: bool, click: GraphClick) -> Option<GraphClick> {
    let resp = ui.add_enabled(on, egui::Button::new(arrow)).on_hover_text(tip.clone()).on_disabled_hover_text(tip);
    let resp = if on { crate::clickable::pointer(resp) } else { resp };
    resp.clicked().then_some(click)
}

/// The Back and Forward entries of the right-click menu, grey when there is nothing to do.
pub(super) fn entries(ui: &mut Ui, history: &History) -> Option<GraphClick> {
    let mut out = None;
    if ui.add_enabled(history.can_back(), egui::Button::new(history.back_text())).clicked() {
        out = Some(GraphClick::Back);
    }
    if ui.add_enabled(history.can_forward(), egui::Button::new(history.forward_text())).clicked() {
        out = Some(GraphClick::Forward);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn years(off: &[i32]) -> GraphFilter {
        GraphFilter { years_off: off.to_vec(), ..Default::default() }
    }

    // spec: LINK-054
    #[test]
    fn link_054_a_step_is_named_by_the_one_thing_it_did() {
        let d = GraphFilter::default();
        let what = |before: &GraphFilter, after: GraphFilter| Change::Filter { before: before.clone(), after }.what();
        assert_eq!(what(&d, years(&[2023])), "Year 2023 off");
        assert_eq!(what(&years(&[2023]), d.clone()), "Year 2023 on");
        assert_eq!(what(&d, GraphFilter { months_off: vec![3], ..Default::default() }), "March off");
        assert_eq!(what(&d, GraphFilter { types_off: vec!["person".into()], ..Default::default() }), "Type person off");
        assert_eq!(what(&d, GraphFilter { undated_off: true, ..Default::default() }), "Undated notes off");
        assert_eq!(what(&d, GraphFilter { focus: Some((2024, 3)), ..Default::default() }), "Focus on March 2024");
        assert_eq!(what(&GraphFilter { focus: Some((2024, 3)), ..Default::default() }, d.clone()), "Show all months");
        assert_eq!(what(&d, GraphFilter { years_off: vec![2023], undated_off: true, ..Default::default() }), "Filter change", "two things at once");
        let out = |keys: &[&str], out| Change::LeftOut { keys: keys.iter().map(|k| k.to_string()).collect(), out }.what();
        assert_eq!(out(&["Projects/Plan.md"], true), "Leave out “Projects/Plan”");
        assert_eq!(out(&["Plan.md"], false), "Bring back “Plan”");
        assert_eq!(out(&["a.md", "b.md"], false), "Bring back 2 notes");
    }

    // spec: LINK-054
    #[test]
    fn link_054_the_history_keeps_fifty_steps_and_a_new_change_drops_what_was_undone() {
        let mut h = History::default();
        assert!(!h.can_back() && !h.can_forward());
        assert_eq!((h.back_text().as_str(), h.forward_text().as_str()), ("Back: nothing to undo", "Forward: nothing to do again"));
        for n in 0..STEPS_MAX as i32 + 7 {
            h.record(Change::Filter { before: years(&[]), after: years(&[n]) });
        }
        assert_eq!(h.steps(), STEPS_MAX, "the oldest steps are gone");
        let mut walked = 0;
        while h.back().is_some() {
            walked += 1;
        }
        assert_eq!(walked, STEPS_MAX);
        assert!(h.can_forward() && !h.can_back());
        assert_eq!(h.forward_text(), "Forward: Year 7 off", "the oldest step that was kept is the first to be done again");
        assert!(h.forward().is_some() && h.can_back());
        h.record(Change::LeftOut { keys: vec!["a.md".into()], out: true });
        assert!(!h.can_forward(), "a new change drops the steps that were undone");
        assert_eq!(h.back_text(), "Back: Leave out “a”");
    }

    // spec: LINK-054
    #[test]
    fn link_054_a_change_of_the_notes_left_out_touches_only_its_own_notes() {
        let change = Change::LeftOut { keys: vec!["a.md".into()], out: true };
        let mut list = vec!["a.md".to_string(), "b.md".to_string()];
        assert!(change.apply_list(&mut list, true) && list == ["b.md"], "undone: a is back, b stays out");
        assert!(!change.apply_list(&mut list, true), "already back: nothing changes");
        assert!(change.apply_list(&mut list, false) && list == ["a.md", "b.md"], "done again");
        let filter = Change::Filter { before: years(&[]), after: years(&[2020]) };
        assert!(!filter.apply_list(&mut list, true), "a change of the filter has no list");
    }
}
