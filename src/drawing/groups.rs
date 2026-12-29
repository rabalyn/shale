//! Groups in the drawing editor (DRAW-024): what a click takes, Group and Ungroup, and what a copy
//! of grouped elements belongs to. The groups are Excalidraw's `groupIds` (innermost first); the
//! rules that know no file format are in [`crate::diagram_canvas::groups`].

use super::*;
use crate::diagram_canvas::groups::{self, Member};
use std::collections::HashMap;

/// The groups of an element, innermost first.
fn groups_of(e: &Element) -> Vec<String> {
    e.extra.get("groupIds").and_then(Value::as_array).map(|a| a.iter().filter_map(|g| g.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn set_groups(e: &mut Element, groups: Vec<String>) {
    e.extra.insert("groupIds".into(), json!(groups));
}

impl DrawingDoc {
    /// The elements a person can pick: every one but the labels, which go with their container.
    fn members(&self) -> Vec<Member> {
        self.scene.shown().filter(|e| container_of(e).is_none()).map(|e| Member { id: e.id.clone(), groups: groups_of(e) }).collect()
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

    /// A click (or the start of a drag) on `id`: with `toggle` (Shift) its unit is added to or
    /// taken from the selection, otherwise it becomes the selection.
    pub(super) fn pick(&mut self, id: &str, toggle: bool) {
        let unit = self.unit_of(id);
        crate::diagram_canvas::pick(&mut self.selection, unit, toggle);
    }

    /// A double-click on a grouped element goes into its group and takes what is one level down.
    /// False when there is no group to go into.
    pub(super) fn enter_group(&mut self, id: &str) -> bool {
        let members = self.members();
        let Some(group) = groups::enter(&members, id, self.entered.as_deref()) else { return false };
        self.entered = Some(group);
        self.selection = self.unit_of(id);
        true
    }

    /// Whether Group would make a new group of the selection.
    pub(super) fn can_group(&self) -> bool {
        let members = self.members();
        let picked = members.iter().filter(|m| self.selection.contains(&m.id)).count();
        picked >= 2 && !groups::is_one_group(&members, &self.selection_members(&members), self.entered.as_deref())
    }

    /// Whether Ungroup has a group to take away.
    pub(super) fn can_ungroup(&self) -> bool {
        let members = self.members();
        members.iter().any(|m| self.selection.contains(&m.id) && groups::level(&m.groups, self.entered.as_deref()).is_some())
    }

    fn selection_members(&self, members: &[Member]) -> Vec<String> {
        members.iter().filter(|m| self.selection.contains(&m.id)).map(|m| m.id.clone()).collect()
    }

    /// Puts the selected elements (and their labels) into one new group.
    pub(super) fn group_selection(&mut self) {
        if !self.can_group() {
            return;
        }
        self.snapshot();
        let new = new_id(&mut self.rng);
        let mut ids = self.selection.clone();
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
        let gone: Vec<String> = members.iter().filter(|m| self.selection.contains(&m.id)).filter_map(|m| groups::level(&m.groups, self.entered.as_deref()).map(str::to_string)).collect();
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

    /// Gives copies (and their labels) groups of their own, so they do not join the originals'.
    pub(super) fn regroup_copies(&mut self, copies: &[String]) {
        let mut ids = copies.to_vec();
        ids.extend(self.labels_of(copies));
        let mut renames = HashMap::new();
        let rng = &mut self.rng;
        for e in self.scene.elements.iter_mut().filter(|e| ids.contains(&e.id)) {
            let old = groups_of(e);
            if !old.is_empty() {
                set_groups(e, groups::renamed(&old, &mut renames, || new_id(rng)));
            }
        }
    }
}
