//! Back and Forward for the filter of a graph view (LINK-054, LINK-055): the steps a view remembers, what they are called, and the
//! buttons and menu entries that walk them.

use super::{left_out, GraphClick};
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
            Change::LeftOut { keys, out } => match (keys.as_slice(), *out) {
                ([key], true) => format!("Leave out “{}”", left_out::label(key)),
                ([key], false) => format!("Bring back “{}”", left_out::label(key)),
                (keys, true) => format!("Leave out {} notes", keys.len()),
                (keys, false) => format!("Bring back {} notes", keys.len()),
            },
        }
    }
}

fn on_off(off: bool) -> &'static str {
    if off {
        "off"
    } else {
        "on"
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
    parts.extend(flips(&before.years_off, &after.years_off).into_iter().map(|(y, off)| format!("Year {y} {}", on_off(off))));
    parts.extend(flips(&before.months_off, &after.months_off).into_iter().map(|(m, off)| format!("{} {}", month_name(m), on_off(off))));
    parts.extend(flips(&before.types_off, &after.types_off).into_iter().map(|(t, off)| format!("Type {t} {}", on_off(off))));
    if before.undated_off != after.undated_off {
        parts.push(format!("Undated notes {}", on_off(after.undated_off)));
    }
    if before.tags != after.tags {
        parts.push(format!("Tags {}", on_off(!after.tags)));
    }
    if before.tag_scope != after.tag_scope {
        parts.push("Choice of tags".to_string());
    }
    if before.focus != after.focus {
        parts.push(match after.focus {
            Some((year, month)) => format!("Focus on {} {year}", month_name(month)),
            None => "Show all months".to_string(),
        });
    }
    match parts.len() {
        1 => parts.remove(0),
        _ => "Filter change".to_string(),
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
            Some(c) => format!("Back: {}", c.what()),
            None => "Back: nothing to undo".to_string(),
        }
    }

    /// The text of the Forward button's tooltip and menu entry.
    pub fn forward_text(&self) -> String {
        match self.undone.last() {
            Some(c) => format!("Forward: {}", c.what()),
            None => "Forward: nothing to do again".to_string(),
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
