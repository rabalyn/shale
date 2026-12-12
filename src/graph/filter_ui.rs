//! The filter of the graphs (LINK-034 to LINK-036): one popup with a switch for each year and each month, the notes with the most
//! links, each with a tick box, and the limit on the links of a busy note. It edits a copy of the vault's filter and gives back the
//! new one; ticking a note of the list is the list of notes left out (LINK-030), nothing of its own.

use super::build::Facts;
use super::{GraphClick, Layout};
use crate::vault_state::GraphFilter;
use eframe::egui::{
    self,
    containers::menu::{MenuButton, MenuConfig},
    DragValue, Ui,
};

/// The popup is this wide and a long list of years scrolls.
const WIDTH: f32 = 300.0;

/// A button that opens the filter and keeps it open while the person switches things: only a click outside closes it. What it gave
/// back, when something changed in it.
pub(super) fn button(ui: &mut Ui, filter: &GraphFilter, facts: &Facts, left_out: &[String], layout: Layout) -> Option<GraphClick> {
    let config = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    MenuButton::new(button_text(filter, facts)).config(config).ui(ui, |ui| popup(ui, filter, facts, left_out, layout)).1.and_then(|r| r.inner)
}

/// How many years, months and kinds of note are off (the years that no note has do not count): what the button says.
pub(super) fn off_count(filter: &GraphFilter, facts: &Facts) -> usize {
    filter.years_off.iter().filter(|y| facts.years.iter().any(|(f, _)| f == *y)).count() + filter.months_off.len() + usize::from(filter.undated_off)
}

/// “March 2025”: the month the filter is focused on, when it is (LINK-039).
pub(super) fn focus_text(filter: &GraphFilter) -> Option<String> {
    let (year, month) = filter.focus?;
    Some(format!("{} {year}", crate::time::MONTHS.get(month.checked_sub(1)? as usize)?))
}

/// The words of the button: “Filter”, or “Filter (3 off)” while something is off, so a forgotten filter is not taken for missing
/// notes; “Filter: March 2025” while the graph is focused on a month, with “(3 off)” after it when something else is off too.
pub(super) fn button_text(filter: &GraphFilter, facts: &Facts) -> String {
    let focus = focus_text(filter).map(|f| format!(": {f}")).unwrap_or_default();
    match off_count(filter, facts) {
        0 => format!("Filter{focus}"),
        n => format!("Filter{focus} ({n} off)"),
    }
}

/// The content of the popup; the change the person made, if any.
pub(super) fn popup(ui: &mut Ui, filter: &GraphFilter, facts: &Facts, left_out: &[String], layout: Layout) -> Option<GraphClick> {
    ui.set_width(WIDTH);
    let mut f = filter.clone();
    focus(ui, &mut f);
    years(ui, &mut f, facts);
    ui.separator();
    months(ui, &mut f);
    undated(ui, &mut f, facts);
    ui.separator();
    let tick = most_linked(ui, &mut f, facts, left_out);
    ui.separator();
    limit(ui, &mut f, layout);
    let changed = f.clone().clamped();
    tick.or_else(|| (changed != *filter).then_some(GraphClick::Filter(changed)))
}

/// While the graph is focused on one month (LINK-039): which, and the way back to every month.
fn focus(ui: &mut Ui, f: &mut GraphFilter) {
    let Some(text) = focus_text(f) else { return };
    ui.horizontal(|ui| {
        ui.label(format!("Only {text}"));
        if ui.small_button("Show all months").on_hover_text("Show the notes of every month again (Esc in the graph does the same)").clicked() {
            f.focus = None;
        }
    });
    ui.separator();
}

/// The notes without a date have a switch of their own.
fn undated(ui: &mut Ui, f: &mut GraphFilter, facts: &Facts) {
    let mut shown = !f.undated_off;
    if crate::clickable::pointer(ui.checkbox(&mut shown, format!("Notes without a date ({})", facts.undated))).changed() {
        f.undated_off = !shown;
    }
}

/// A row of switches that wrap: `on` says whether each is on, `set` switches one.
fn switches(ui: &mut Ui, labels: &[String], on: impl Fn(usize) -> bool, mut set: impl FnMut(usize, bool)) {
    ui.horizontal_wrapped(|ui| {
        for (i, label) in labels.iter().enumerate() {
            let mut now = on(i);
            if crate::clickable::pointer(ui.checkbox(&mut now, label)).changed() {
                set(i, now);
            }
        }
    });
}

/// The two buttons that switch a whole group on or off.
fn all_none(ui: &mut Ui, title: &str, name: &str) -> Option<bool> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).color(crate::theme::palette().muted));
        if ui.small_button("All").on_hover_text(format!("Show every {name}")).clicked() {
            out = Some(true);
        }
        if ui.small_button("None").on_hover_text(format!("Hide every {name}")).clicked() {
            out = Some(false);
        }
    });
    out
}

fn years(ui: &mut Ui, f: &mut GraphFilter, facts: &Facts) {
    let all = all_none(ui, "Years", "year");
    let ys: Vec<i32> = facts.years.iter().map(|(y, _)| *y).collect();
    match all {
        Some(true) => f.years_off.clear(),
        Some(false) => f.years_off = ys.clone(),
        None => {}
    }
    let labels: Vec<String> = facts.years.iter().map(|(y, n)| format!("{y} ({n})")).collect();
    let (mut off, was) = (f.years_off.clone(), f.years_off.clone());
    egui::ScrollArea::vertical().max_height(120.0).id_salt("filter-years").show(ui, |ui| {
        switches(ui, &labels, |i| !was.contains(&ys[i]), |i, on| if on { off.retain(|y| *y != ys[i]) } else { off.push(ys[i]) });
    });
    f.years_off = off;
}

fn months(ui: &mut Ui, f: &mut GraphFilter) {
    match all_none(ui, "Months", "month") {
        Some(true) => f.months_off.clear(),
        Some(false) => f.months_off = (1..=12).collect(),
        None => {}
    }
    let labels: Vec<String> = crate::time::MONTHS_SHORT.iter().map(|m| m.to_string()).collect();
    let (mut off, was) = (f.months_off.clone(), f.months_off.clone());
    switches(ui, &labels, |i| !was.contains(&(i as u32 + 1)), |i, on| if on { off.retain(|m| *m != i as u32 + 1) } else { off.push(i as u32 + 1) });
    f.months_off = off;
}

/// The notes with the most links, each ticked while it is in the graph; a click leaves it out or brings it back (LINK-030).
fn most_linked(ui: &mut Ui, f: &mut GraphFilter, facts: &Facts, left_out: &[String]) -> Option<GraphClick> {
    let mut out = None;
    ui.horizontal(|ui| {
        let title = ui.label(egui::RichText::new("Most linked").color(crate::theme::palette().muted));
        ui.add(DragValue::new(&mut f.top).range(GraphFilter::TOP)).labelled_by(title.id);
    });
    for top in &facts.top {
        let mut shown = !left_out.contains(&top.key);
        if crate::clickable::pointer(ui.checkbox(&mut shown, format!("{} ({})", top.label, top.links))).changed() {
            out = Some(if shown { GraphClick::BringBack(top.key.clone()) } else { GraphClick::LeaveOut(top.key.clone()) });
        }
    }
    out
}

/// The limit on the links of a busy note, which the year rings draw (LINK-036).
fn limit(ui: &mut Ui, f: &mut GraphFilter, layout: Layout) {
    ui.add_enabled_ui(layout == Layout::Rings, |ui| {
        crate::clickable::pointer(ui.checkbox(&mut f.limit_links, "Limit the links of a busy note")).on_hover_text("In the year rings: a note with many links draws only its newest ones; point at it to see them all");
        ui.add_enabled_ui(f.limit_links, |ui| {
            ui.horizontal_wrapped(|ui| {
                let over = ui.label("more than");
                ui.add(DragValue::new(&mut f.limit_over).range(GraphFilter::OVER)).labelled_by(over.id);
                let keep = ui.label("links: only the newest");
                ui.add(DragValue::new(&mut f.limit_keep).range(GraphFilter::KEEP)).labelled_by(keep.id);
            });
        });
    });
    if layout != Layout::Rings {
        ui.label(egui::RichText::new("Used in the year rings.").color(crate::theme::palette().muted));
    }
}
