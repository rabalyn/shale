//! What the keyboard connects in an Excalidraw drawing (DRAW-071): what it can start at, the shapes it can go to that are no
//! device, the two ends of a cable and the place of an end. A child module of `drawing`.

use super::*;
use crate::draw_editor::{CableEnd, Document, Plain, Snap, Start};
use crate::i18n::tr;
use crate::shapes::board::Handle;
use crate::shapes::words;
use std::collections::{HashMap, HashSet};

impl DrawingDoc {
    /// What `C` can start at among the elements `ids`; the error says why nothing.
    pub(super) fn connect_start(&self, ids: &[String]) -> Result<Start, String> {
        let chosen: HashSet<&str> = ids.iter().map(String::as_str).collect();
        // a label goes with its container
        let own: Vec<&Element> = self.scene.shown().filter(|e| chosen.contains(e.id.as_str()) && container_of(e).is_none()).collect();
        if own.is_empty() {
            return Err(tr("draw-connect-none"));
        }
        let known = self.reading();
        let devices = &known.board.pages[0].devices;
        if let [e] = own.as_slice() {
            if shape_update::locked(e) {
                return Err(tr("draw-connect-locked"));
            }
            if let Some(port) = devices.iter().flat_map(|d| &d.ports).find(|p| p.handle.raw() == e.id) {
                return Ok(Start::Port(port.handle.clone()));
            }
            if is_connector(e) {
                return if self.line_ends(&e.id).is_some() { Ok(Start::Cable(e.id.clone())) } else { Err(tr("draw-part-fixed")) };
            }
            if e.kind == "freedraw" {
                return Err(tr("draw-connect-freehand"));
            }
        }
        // the one device that everything chosen is a part of
        let groups: Vec<Vec<&str>> = own.iter().map(|e| board::groups(e)).collect();
        if let Some((device, _)) = devices.iter().zip(&known.parts).find(|(_, part)| groups.iter().all(|g| g.contains(&part.group.as_str()))) {
            let locked = self.scene.shown().any(|e| e.id == device.handle.raw() && shape_update::locked(e));
            return if locked { Err(tr("draw-connect-locked")) } else { Ok(Start::Thing(device.handle.clone())) };
        }
        match own.as_slice() {
            [e] if is_bindable(e) => Ok(Start::Thing(Handle::new(e.id.clone()))),
            [_] => Err(tr("draw-connect-none")),
            _ => Err(tr("draw-connect-one")),
        }
    }

    /// The shapes an arrow can go to that are neither a device nor a part of one, with their names.
    pub(super) fn connect_shapes(&self) -> Vec<Plain> {
        let parts = self.devices();
        let labels: HashMap<String, &str> = self.scene.shown().filter_map(|e| Some((container_of(e)?, e.text.as_deref()?))).collect();
        self.scene
            .shown()
            .filter(|e| is_bindable(e) && !parts.ports.contains_key(&e.id) && !board::groups(e).iter().any(|g| parts.groups.contains(*g)))
            .map(|e| {
                let text = if e.kind == "text" { e.text.as_deref() } else { labels.get(&e.id).copied() };
                let name = text.map(words).filter(|t| !t.is_empty()).unwrap_or_else(|| ring::kind_words(&e.kind));
                Plain { handle: Handle::new(e.id.clone()), area: board::area(e), name }
            })
            .collect()
    }

    /// What each end of the line `id` is on, its start first.
    pub(super) fn connect_ends(&self, id: &str) -> [CableEnd; 2] {
        [true, false].map(|start| {
            let to = self.attached_to(id, start);
            let name = to.as_deref().map_or_else(|| tr("draw-connect-free"), |t| self.end_name(t));
            CableEnd { on: to.map(Handle::new), name }
        })
    }

    /// Where an end on `target` sits as a drawn one would: a port has one place, a shape the anchor nearest to `toward`.
    pub(super) fn connect_point(&self, target: &Handle, toward: Pos2) -> Option<Snap> {
        let e = self.scene.shown().find(|e| e.id == target.raw()).filter(|e| is_bindable(e))?;
        if let Some((ratio, point)) = self.port_end(e) {
            return Some((e.id.clone(), ratio, point));
        }
        let bounds = e.bounds();
        let anchors = anchor_ratios(&e.kind).into_iter().map(|ratio| (ratio, anchor_point(bounds, ratio)));
        let (ratio, point) = anchors.min_by(|a, b| a.1.distance_sq(toward).total_cmp(&b.1.distance_sq(toward)))?;
        Some((e.id.clone(), ratio, point))
    }
}
