//! What the keyboard ring of the editor stands on in an Excalidraw drawing (DRAW-069): each element, or a group or device as one,
//! at the level one has gone into, and what a person would call it.

use super::*;
use crate::diagram_canvas::groups;
use crate::draw_editor::RingItem;
use crate::i18n::tr;
use crate::shapes::{device_name, port_name, words};
use std::collections::{HashMap, HashSet};

pub(super) fn kind_words(kind: &str) -> String {
    match kind {
        "rectangle" => tr("draw-ring-rectangle"),
        "ellipse" => tr("draw-ring-ellipse"),
        "diamond" => tr("draw-ring-diamond"),
        "line" => tr("draw-ring-line"),
        "arrow" => tr("draw-ring-arrow"),
        "freedraw" => tr("draw-ring-freedraw"),
        "image" => tr("draw-ring-image"),
        "frame" => tr("draw-ring-frame"),
        "text" => tr("draw-ring-text"),
        _ => tr("draw-ring-other"),
    }
}

impl DrawingDoc {
    /// The items at the level gone into, in the order of the file; a label goes with its container.
    pub(super) fn ring_items(&self) -> Vec<RingItem> {
        let entered = self.entered.as_deref();
        let elements: HashMap<&str, &Element> = self.scene.shown().map(|e| (e.id.as_str(), e)).collect();
        let mut units: Vec<Vec<String>> = Vec::new();
        let mut of_group: HashMap<String, usize> = HashMap::new();
        for m in self.members() {
            if entered.is_some_and(|g| !m.groups.iter().any(|x| x == g)) {
                continue;
            }
            let next = units.len();
            let at = groups::level(&m.groups, entered).map_or(next, |g| *of_group.entry(g.to_string()).or_insert(next));
            match units.get_mut(at) {
                Some(unit) => unit.push(m.id),
                None => units.push(vec![m.id]),
            }
        }
        units
            .into_iter()
            .filter_map(|members| {
                let area = members.iter().filter_map(|id| elements.get(id.as_str()).map(|e| e.bounds())).reduce(Rect::union)?;
                let line = match members.as_slice() {
                    [one] => elements.get(one.as_str()).filter(|e| connect::is_connector(e)),
                    _ => None,
                };
                let ends: Vec<String> = line.map(|e| ["startBinding", "endBinding"].iter().filter_map(|k| binding_of(e, k)).map(|b| b.0).collect()).unwrap_or_default();
                Some(RingItem { id: members.first()?.clone(), members, area, ends })
            })
            .collect()
    }

    /// A device's name, else its shape's; a text's or a label's first words; what a cable joins; else the kind of thing.
    pub(super) fn ring_name(&self, item: &RingItem) -> String {
        let board = &self.reading().board;
        let members: HashSet<&str> = item.members.iter().map(String::as_str).collect();
        let mut devices = board.pages.iter().flat_map(|p| &p.devices).filter(|d| members.contains(d.handle.raw()));
        if let (Some(device), None) = (devices.next(), devices.next()) {
            return device_name(device);
        }
        if item.members.len() > 1 {
            return tr("draw-ring-group");
        }
        let Some(e) = self.scene.shown().find(|e| e.id == item.id) else { return tr("draw-ring-other") };
        if connect::is_connector(e) && !item.ends.is_empty() {
            let end = |key| binding_of(e, key).map_or_else(|| "…".to_string(), |b| self.end_name(&b.0));
            return format!("{} → {}", end("startBinding"), end("endBinding"));
        }
        self.element_name(&item.id)
    }

    /// What the end of a cable is on: a port with its device, else the thing itself.
    pub(super) fn end_name(&self, id: &str) -> String {
        for device in self.reading().board.pages.iter().flat_map(|p| &p.devices) {
            if let Some(port) = device.ports.iter().find(|p| p.handle.raw() == id) {
                return format!("{}, {}", device_name(device), port_name(port));
            }
            if device.handle.raw() == id {
                return device_name(device);
            }
        }
        self.element_name(id)
    }

    /// A port's name, else the first words of the element's text or label, else its kind.
    pub(super) fn element_name(&self, id: &str) -> String {
        let mut ports = self.reading().board.pages.iter().flat_map(|p| &p.devices).flat_map(|d| &d.ports);
        if let Some(port) = ports.find(|p| p.handle.raw() == id) {
            return port_name(port);
        }
        let Some(e) = self.scene.shown().find(|e| e.id == id) else { return tr("draw-ring-other") };
        let label = if e.kind == "text" { Some(e.id.clone()) } else { self.label_of(id) };
        let text = label.and_then(|l| self.scene.shown().find(|e| e.id == l)).and_then(|t| t.text.as_deref()).map(words);
        text.filter(|t| !t.is_empty()).unwrap_or_else(|| kind_words(&e.kind))
    }

    /// One level out of the group gone into, which is then selected.
    pub(super) fn leave_group(&mut self) {
        let Some(group) = self.entered.take() else { return };
        let members = self.members();
        let Some(inside) = members.iter().find(|m| m.groups.contains(&group)) else { return };
        let outer = inside.groups.iter().position(|g| *g == group).and_then(|at| inside.groups.get(at + 1));
        self.entered = outer.cloned();
        self.ed.selection = groups::unit(&members, &inside.id, self.entered.as_deref());
    }
}
