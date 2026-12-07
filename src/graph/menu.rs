//! The menus of the graph: the right-click menu of a node and the list of the notes left out (LINK-030).

use super::{left_out, GraphClick};
use crate::vault::GraphNode;
use eframe::egui::{self, Ui};

/// The items of the right-click menu: for a node, **Open** (**Create note** for a missing one) and **Leave out of the graph** (not
/// for the open note of a local graph, which always stays); then the notes left out when `list` has some.
pub(super) fn items(ui: &mut Ui, node: Option<&GraphNode>, focus_key: Option<&str>, list: &[String]) -> Option<GraphClick> {
    let mut out = None;
    if let Some(n) = node {
        let open = match &n.rel {
            Some(r) => ("Open", GraphClick::Open(r.clone())),
            None => ("Create note", GraphClick::Create(n.label.clone())),
        };
        if ui.button(open.0).clicked() {
            out = Some(open.1);
        }
        if focus_key != Some(n.key.as_str()) && ui.button("Leave out of the graph").clicked() {
            out = Some(GraphClick::LeaveOut(n.key.clone()));
        }
    }
    if !list.is_empty() {
        if node.is_some() {
            ui.separator();
        }
        out = entries(ui, list).or(out);
    }
    out
}

/// One row for every note left out, each with **Bring back**, and **Show all again**.
pub(super) fn entries(ui: &mut Ui, list: &[String]) -> Option<GraphClick> {
    let mut out = None;
    ui.label(egui::RichText::new("Left out of the graph").color(crate::theme::palette().muted));
    for key in list {
        if ui.button(format!("Bring back “{}”", left_out::label(key))).clicked() {
            out = Some(GraphClick::BringBack(key.clone()));
        }
    }
    if list.len() > 1 {
        ui.separator();
    }
    if ui.button("Show all again").clicked() {
        out = Some(GraphClick::BringAllBack);
    }
    out
}
