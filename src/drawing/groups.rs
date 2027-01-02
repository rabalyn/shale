//! Groups in the drawing editor (DRAW-024): what a click takes, Group and Ungroup, and what a copy
//! of grouped elements belongs to. The groups are Excalidraw's `groupIds` (innermost first); the
//! rules that know no file format are in [`crate::diagram_canvas::groups`].

use super::*;
use crate::diagram_canvas::groups::{self, Member};
use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

/// The groups of an element, innermost first.
pub(crate) fn groups_of(e: &Element) -> Vec<String> {
    e.extra.get("groupIds").and_then(Value::as_array).map(|a| a.iter().filter_map(|g| g.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn set_groups(e: &mut Element, groups: Vec<String>) {
    e.extra.insert("groupIds".into(), json!(groups));
}

impl DrawingDoc {
    /// The elements a person can pick: every one but the labels, which go with their container.
    pub(super) fn members(&self) -> Vec<Member> {
        self.scene.shown().filter(|e| container_of(e).is_none()).map(|e| Member { id: e.id.clone(), groups: groups_of(e) }).collect()
    }

    /// The selection as what a person sees as one (DRAW-049; the menu of #1750 takes the same): each element alone, or the selected
    /// members of a group or device at the level one has gone into. In the order of the file; a label goes with its container.
    pub(super) fn selection_units(&self) -> Vec<Vec<String>> {
        let selected: HashSet<&str> = self.ed.selection.iter().map(String::as_str).collect();
        let mut units: Vec<Vec<String>> = Vec::new();
        let mut of_group: HashMap<String, usize> = HashMap::new();
        for m in self.members().into_iter().filter(|m| selected.contains(m.id.as_str())) {
            let entered = self.entered.as_deref().filter(|g| m.groups.iter().any(|x| x == *g));
            let next = units.len();
            let at = groups::level(&m.groups, entered).map_or(next, |g| *of_group.entry(g.to_string()).or_insert(next));
            match units.get_mut(at) {
                Some(unit) => unit.push(m.id),
                None => units.push(vec![m.id]),
            }
        }
        units
    }

    /// `ids` in two lists: what may be acted on by itself, and the fixed ones, the parts of a device that `ids` do not hold whole
    /// (DRAW-055). The one place that decides it; every action takes its ids through it.
    pub(super) fn split_fixed(&self, ids: &[String]) -> (Vec<String>, Vec<String>) {
        let devices = &self.devices().groups;
        if devices.is_empty() {
            return (ids.to_vec(), Vec::new());
        }
        let asked: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let members = self.members();
        let broken: HashSet<&String> = members.iter().filter(|m| !asked.contains(m.id.as_str())).flat_map(|m| m.groups.iter().filter(|g| devices.contains(*g))).collect();
        let mut fixed: HashSet<String> = members.iter().filter(|m| m.groups.iter().any(|g| broken.contains(g))).map(|m| m.id.clone()).collect();
        // a label goes with its container
        let labels: Vec<String> = self.scene.shown().filter(|e| container_of(e).is_some_and(|c| fixed.contains(&c))).map(|e| e.id.clone()).collect();
        fixed.extend(labels);
        ids.iter().cloned().partition(|id| !fixed.contains(id))
    }

    /// The short message that a device is one piece.
    pub(super) fn say_fixed(&mut self) {
        self.ed.said = Some(tr("draw-part-fixed"));
    }

    /// Of `ids`, what may be acted on; says so when something is left out.
    pub(super) fn free_or_say(&mut self, ids: &[String]) -> Vec<String> {
        let (free, fixed) = self.split_fixed(ids);
        if !fixed.is_empty() {
            self.say_fixed();
        }
        free
    }

    /// The selection as the gesture that goes on moves it: without what it left where it is.
    pub(super) fn moving(&self) -> Vec<String> {
        self.ed.selection.iter().filter(|id| !self.still.contains(id)).cloned().collect()
    }

    /// Why Group (`make`) or Ungroup is off, when a device is the reason. Ungroup: the selection holds a device, or a part of one.
    /// Group: all of the selection is of one device.
    pub(super) fn fixed_reason(&self, make: bool) -> Option<String> {
        let devices = &self.devices().groups;
        let selected: HashSet<&str> = self.ed.selection.iter().map(String::as_str).collect();
        let mut picked = self.scene.shown().filter(|e| selected.contains(e.id.as_str()));
        if !make {
            let held = picked.any(|e| groups_of(e).iter().any(|g| devices.contains(g)));
            return held.then(|| tr("draw-part-fixed"));
        }
        let first = picked.next()?;
        let rest: Vec<&Element> = picked.collect();
        let one = groups_of(first).iter().any(|g| devices.contains(g) && rest.iter().all(|e| groups_of(e).contains(g)));
        one.then(|| tr("draw-group-device"))
    }

    /// The group of `m` that Ungroup takes away: the one shown as a unit, unless it is a device's own.
    fn group_to_take<'a>(&self, m: &'a Member) -> Option<&'a str> {
        groups::level(&m.groups, self.entered.as_deref()).filter(|g| !self.devices().groups.contains(*g))
    }

    /// The ids of the labels of `ids`.
    fn labels_of(&self, ids: &[String]) -> Vec<String> {
        self.scene.shown().filter(|e| container_of(e).is_some_and(|c| ids.contains(&c))).map(|e| e.id.clone()).collect()
    }

    /// The ids that go with a click on `id` (the group, or the element alone). Leaves the entered
    /// group when the element is outside it.
    pub(super) fn unit_of(&mut self, id: &str) -> Vec<String> {
        let members = self.members();
        self.entered = groups::still_entered(&members, id, self.entered.as_deref()).map(str::to_string);
        groups::unit(&members, id, self.entered.as_deref())
    }

    /// `ids` grown to whole groups. What no group holds (a label, too) stays as it is.
    pub(super) fn whole_groups(&self, ids: &[String]) -> Vec<String> {
        let mut all = ids.to_vec();
        crate::diagram_canvas::add_to_selection(&mut all, groups::expand(&self.members(), ids, self.entered.as_deref()));
        all
    }

    /// A click (or the start of a drag) on `id`: with `toggle` (Shift or Ctrl) its unit is added to or
    /// taken from the selection, otherwise it becomes the selection.
    pub(super) fn pick(&mut self, id: &str, toggle: bool) {
        let unit = self.unit_of(id);
        crate::diagram_canvas::pick(&mut self.ed.selection, unit, toggle);
    }

    /// A double-click on a grouped element goes into its group and takes what is one level down.
    /// False when there is no group to go into.
    pub(super) fn enter_group(&mut self, id: &str) -> bool {
        let members = self.members();
        let Some(group) = groups::enter(&members, id, self.entered.as_deref()) else { return false };
        self.entered = Some(group);
        self.ed.selection = self.unit_of(id);
        true
    }

    /// A click on a member of a group that is selected alone goes one level in (DRAW-042), but never into a device: that takes a
    /// double-click, so that a click and a drag move the whole of it.
    pub(super) fn enter_selected_group(&mut self, id: &str) -> bool {
        let alone = matches!(self.selection_units().as_slice(), [unit] if unit.len() > 1 && unit.iter().any(|x| x == id));
        alone && !self.is_at_device(id) && self.enter_group(id)
    }

    /// Whether what a click on `id` takes now is a device: the group to go into next is a device's.
    pub(super) fn is_at_device(&self, id: &str) -> bool {
        groups::enter(&self.members(), id, self.entered.as_deref()).is_some_and(|g| self.devices().groups.contains(&g))
    }

    /// Whether "Select only this one" on `id` would change the selection: not when it is one device and nothing else.
    pub(super) fn select_only_changes(&self, id: &str) -> bool {
        let units = self.selection_units();
        !(matches!(units.as_slice(), [unit] if unit.iter().any(|x| x == id)) && self.is_at_device(id))
    }

    pub(super) fn keep_selection(&mut self) {
        self.kept = Some((self.ed.selection.clone(), self.entered.clone()));
    }

    pub(super) fn restore_selection(&mut self) {
        if let Some((selection, entered)) = self.kept.take() {
            self.ed.selection = selection;
            self.entered = entered;
        }
    }

    /// The box around the group that is gone into, while something of it is selected.
    pub(super) fn entered_bounds(&self) -> Option<Rect> {
        let group = self.entered.as_deref()?;
        let inside: Vec<&Element> = self.scene.shown().filter(|e| groups_of(e).iter().any(|g| g == group)).collect();
        inside.iter().any(|e| self.ed.selection.contains(&e.id)).then(|| inside.iter().map(|e| e.bounds()).reduce(Rect::union)).flatten()
    }

    /// Whether Group would make a new group of the selection.
    pub(super) fn can_group(&self) -> bool {
        let members = self.members();
        let picked = self.selection_members(&members);
        picked.len() >= 2 && !groups::is_one_group(&members, &picked, self.entered.as_deref())
    }

    /// Whether Ungroup has a group to take away.
    pub(super) fn can_ungroup(&self) -> bool {
        let members = self.members();
        members.iter().any(|m| self.ed.selection.contains(&m.id) && self.group_to_take(m).is_some())
    }

    fn selection_members(&self, members: &[Member]) -> Vec<String> {
        let free = self.split_fixed(&self.ed.selection).0;
        members.iter().filter(|m| free.contains(&m.id)).map(|m| m.id.clone()).collect()
    }

    /// Puts the selected elements (and their labels) into one new group.
    pub(super) fn group_selection(&mut self) {
        if !self.can_group() {
            return;
        }
        let mut ids = self.free_or_say(&self.ed.selection.clone());
        self.snapshot();
        let new = new_id(&mut self.rng);
        ids.extend(self.labels_of(&ids));
        let entered = self.entered.clone();
        for e in self.scene.elements.iter_mut().filter(|e| !e.is_deleted && ids.contains(&e.id)) {
            let mut g = groups_of(e);
            groups::add_group(&mut g, &new, entered.as_deref());
            set_groups(e, g);
        }
        self.touch_ids(&ids);
        self.changed();
    }

    /// Takes away the groups the selection shows as units.
    pub(super) fn ungroup_selection(&mut self) {
        if !self.can_ungroup() {
            return;
        }
        self.snapshot();
        let members = self.members();
        let gone: Vec<String> = members.iter().filter(|m| self.ed.selection.contains(&m.id)).filter_map(|m| self.group_to_take(m).map(str::to_string)).collect();
        let mut touched = Vec::new();
        for e in self.scene.elements.iter_mut().filter(|e| !e.is_deleted) {
            let mut g = groups_of(e);
            let before = g.len();
            g.retain(|g| !gone.contains(g));
            if g.len() != before {
                set_groups(e, g);
                touched.push(e.id.clone());
            }
        }
        self.touch_ids(&touched);
        self.changed();
    }
}
