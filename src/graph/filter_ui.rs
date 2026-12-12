//! The filter of the graphs (LINK-034 to LINK-036, LINK-049): one popup with a switch for each year, each month and each note type, the
//! notes with the most links, each with a tick box, and the limit on the links of a busy note; and the **Filter** submenu of the right-click
//! menu (LINK-048) with the years, months and types. It edits a copy of the vault's filter and gives back the
//! new one; ticking a note of the list is the list of notes left out (LINK-030), nothing of its own.

use super::build::Facts;
use super::{GraphClick, Layout};
use crate::vault_state::GraphFilter;
use eframe::egui::{
    self,
    containers::menu::{MenuButton, MenuConfig, SubMenuButton},
    DragValue, Ui,
};

/// The popup is this wide and a long list of years scrolls.
const WIDTH: f32 = 300.0;

/// A button that opens the filter and keeps it open while the person switches things: only a click outside closes it. What it gave
/// back, when something changed in it.
pub(super) fn button(ui: &mut Ui, filter: &GraphFilter, facts: &Facts, left_out: &[String], layout: Layout) -> Option<GraphClick> {
    button_titled(ui, button_text(filter, facts), filter, facts, left_out, layout)
}

/// [`button`] with another text: the right-click menu has a **Filter** submenu of its own (LINK-048), so its button for the popup reads **More filters**.
pub(super) fn button_titled(ui: &mut Ui, title: String, filter: &GraphFilter, facts: &Facts, left_out: &[String], layout: Layout) -> Option<GraphClick> {
    let config = MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    MenuButton::new(title).config(config).ui(ui, |ui| popup(ui, filter, facts, left_out, layout)).1.and_then(|r| r.inner)
}

/// The words of the popup button in the right-click menu: “More filters”, or “More filters (3 off)”.
pub(super) fn more_text(filter: &GraphFilter, facts: &Facts) -> String {
    match off_count(filter, facts) {
        0 => "More filters".to_string(),
        n => format!("More filters ({n} off)"),
    }
}

/// The **Filter** submenu of the right-click menu (LINK-048): **Time** with **Years** and **Months**, and **Type**, every entry a check box that
/// toggles one thing and leaves the menu open. An entry that would show nothing in this graph is greyed out but works all the same, so a filter
/// can be set up in advance. What it changed, if anything.
pub(super) fn submenu(ui: &mut Ui, filter: &GraphFilter, facts: &Facts) -> Option<GraphClick> {
    let stay = || MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let mut f = filter.clone();
    SubMenuButton::new(MENU_FILTER).config(stay()).ui(ui, |ui| {
        SubMenuButton::new(MENU_TIME).config(stay()).ui(ui, |ui| {
            SubMenuButton::new(MENU_YEARS).config(stay()).ui(ui, |ui| menu_years(ui, &mut f, facts));
            SubMenuButton::new(MENU_MONTHS).config(stay()).ui(ui, |ui| menu_months(ui, &mut f, facts));
        });
        SubMenuButton::new(MENU_TYPE).config(stay()).ui(ui, |ui| menu_types(ui, &mut f, facts));
    });
    let changed = f.clamped();
    (changed != *filter).then_some(GraphClick::Filter(changed))
}

/// The words of the submenu, in one place.
const MENU_FILTER: &str = "Filter";
const MENU_TIME: &str = "Time";
const MENU_YEARS: &str = "Years";
const MENU_MONTHS: &str = "Months";
const MENU_TYPE: &str = "Type";
const MENU_NONE_YET: &str = "No notes yet";

/// A check box of the menu: muted when `present` is false (nothing in this graph has it), but still a switch.
fn menu_switch(ui: &mut Ui, on: &mut bool, label: String, present: bool) -> bool {
    let text = if present { egui::RichText::new(label) } else { egui::RichText::new(label).color(crate::theme::palette().muted) };
    crate::clickable::pointer(ui.checkbox(on, text)).changed()
}

/// One entry for each year of the vault, the newest first (they scroll when there are many).
fn menu_years(ui: &mut Ui, f: &mut GraphFilter, facts: &Facts) {
    if facts.years.is_empty() {
        ui.label(egui::RichText::new(MENU_NONE_YET).color(crate::theme::palette().muted));
    }
    egui::ScrollArea::vertical().max_height(260.0).id_salt("filter-menu-years").show(ui, |ui| {
        for (year, count) in &facts.years {
            let mut on = !f.years_off.contains(year);
            if menu_switch(ui, &mut on, format!("{year} ({count})"), facts.present.years.contains(year)) {
                if on {
                    f.years_off.retain(|y| y != year);
                } else {
                    f.years_off.push(*year);
                }
            }
        }
    });
}

/// The twelve months, each greyed out while no note of this graph was made in it.
fn menu_months(ui: &mut Ui, f: &mut GraphFilter, facts: &Facts) {
    for (i, name) in crate::time::MONTHS.iter().enumerate() {
        let month = i as u32 + 1;
        let mut on = !f.months_off.contains(&month);
        if menu_switch(ui, &mut on, name.to_string(), facts.present.months.contains(&month)) {
            if on {
                f.months_off.retain(|m| *m != month);
            } else {
                f.months_off.push(month);
            }
        }
    }
}

/// One entry for each note type the vault has, with its number of notes.
fn menu_types(ui: &mut Ui, f: &mut GraphFilter, facts: &Facts) {
    if facts.types.is_empty() {
        ui.label(egui::RichText::new(MENU_NONE_YET).color(crate::theme::palette().muted));
    }
    for t in &facts.types {
        let mut on = !f.types_off.contains(&t.id);
        if menu_switch(ui, &mut on, format!("{} ({})", t.name, t.count), facts.present.types.contains(&t.id)) {
            if on {
                f.types_off.retain(|x| *x != t.id);
            } else {
                f.types_off.push(t.id.clone());
            }
        }
    }
}

/// How many years, months and kinds of note are off (the years that no note has do not count): what the button says.
pub(super) fn off_count(filter: &GraphFilter, facts: &Facts) -> usize {
    filter.years_off.iter().filter(|y| facts.years.iter().any(|(f, _)| f == *y)).count() + filter.months_off.len() + usize::from(filter.undated_off) + types_off_count(filter, facts)
}

/// How many note types are off (the types that no note has do not count; LINK-049).
pub(super) fn types_off_count(filter: &GraphFilter, facts: &Facts) -> usize {
    filter.types_off.iter().filter(|t| facts.types.iter().any(|f| f.id == **t)).count()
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
    if !facts.types.is_empty() {
        types(ui, &mut f, facts);
        ui.separator();
    }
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

/// One switch for each note type the vault has, with its number of notes (“Tickets (412)”), and **All** and **None** (LINK-049).
fn types(ui: &mut Ui, f: &mut GraphFilter, facts: &Facts) {
    let all = all_none(ui, "Types", "type");
    let ids: Vec<String> = facts.types.iter().map(|t| t.id.clone()).collect();
    match all {
        Some(true) => f.types_off.clear(),
        Some(false) => f.types_off = ids.clone(),
        None => {}
    }
    let labels: Vec<String> = facts.types.iter().map(|t| format!("{} ({})", t.name, t.count)).collect();
    let (mut off, was) = (f.types_off.clone(), f.types_off.clone());
    switches(ui, &labels, |i| !was.contains(&ids[i]), |i, on| if on { off.retain(|t| *t != ids[i]) } else { off.push(ids[i].clone()) });
    f.types_off = off;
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
