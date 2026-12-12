//! The menus of the graph: the right-click menu of a node and the list of the notes left out (LINK-030).

use super::build::Facts;
use super::{back, dates, filter_ui, left_out, sync_ui, DateBy, GraphClick, Layout};
use crate::vault::GraphNode;
use crate::vault_state::GraphFilter;
use eframe::egui::{self, Ui};

/// The items of the right-click menu: for a node, **Open** (**Create note** for a missing one) and **Leave out of the graph** (not
/// for the open note of a local graph, which always stays); then the notes left out when `list` has some, then **Back** and **Forward** (LINK-054) and the **Filter** submenu with
/// the years, months and types, in every graph and on the empty area too (LINK-048), then, when `compact` is given (the compact graph has
/// no line above it), the layouts to choose from (LINK-031) and the popup of the filter (LINK-034).
pub(super) fn items(ui: &mut Ui, node: Option<&GraphNode>, focus_key: Option<&str>, list: &[String], filtering: &Filtering, compact: Option<&Compact>) -> Option<GraphClick> {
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
    if node.is_some() || !list.is_empty() {
        ui.separator();
    }
    out = back::entries(ui, filtering.history).or(out);
    out = filter_ui::submenu(ui, filtering.filter, filtering.facts).or(out);
    if let Some(c) = compact {
        ui.separator();
        out = layouts(ui, c.layout).or(out);
        // the date of the rings is only asked in the year rings (LINK-056)
        if c.layout == Layout::Rings {
            ui.separator();
            out = self::dates(ui, c.dates).or(out);
        }
        ui.separator();
        out = filter_ui::button_titled(ui, filter_ui::more_text(filtering.filter, filtering.facts), filtering.filter, filtering.facts, c.left_out, c.layout).or(out);
        // the other graph views and the saved ones (LINK-043, LINK-045)
        ui.separator();
        let (synced, opened) = (sync_ui::sync_menu(ui, &c.own), sync_ui::open_menu(ui, &c.own));
        out = synced.or(opened).or(out);
    }
    out
}

/// The filter of the graph and what it lists, for the **Filter** submenu (LINK-048).
pub(super) struct Filtering<'a> {
    pub filter: &'a GraphFilter,
    pub facts: &'a Facts,
    pub history: &'a back::History,
}

/// What the menu of the compact graph, which has no line above it, offers besides the notes: the layouts and the popup of the filter.
pub(super) struct Compact<'a> {
    pub layout: Layout,
    pub dates: DateBy,
    pub left_out: &'a [String],
    pub own: sync_ui::Own<'a>,
}

/// One row for each layout, the one in use marked (LINK-031).
pub(super) fn layouts(ui: &mut Ui, now: Layout) -> Option<GraphClick> {
    let mut out = None;
    ui.label(egui::RichText::new("Layout").color(crate::theme::palette().muted));
    for l in Layout::ALL {
        if ui.selectable_label(l == now, l.label()).clicked() {
            out = Some(GraphClick::Layout(l));
        }
    }
    out
}

/// One row for each date the year rings can go by, the one in use marked (LINK-056).
pub(super) fn dates(ui: &mut Ui, now: DateBy) -> Option<GraphClick> {
    let mut out = None;
    ui.label(egui::RichText::new(dates::RINGS_BY).color(crate::theme::palette().muted));
    for d in DateBy::ALL {
        if ui.selectable_label(d == now, d.label()).clicked() {
            out = Some(GraphClick::RingsBy(d));
        }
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
