//! The menus (TPL-010 to TPL-012, TPL-023): "New note from template ▸" in the file list's menus and
//! "Insert template ▸" in the note's ⋯ menu list the templates grouped by source; this draws the
//! list and says what was clicked. What a click does is `app/templates.rs`.

use super::model::{Kind, DROP_IN_DIR};
use super::muted;
use super::source::{groups, Entry, List, State, VAULT_GROUP};
use crate::i18n::tr;
use eframe::egui::{self, Ui};

/// What a click in a menu asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// a new note from the template with this id
    New(String),
    /// the template with this id, into the open note
    Insert(String),
    /// open the template for editing (a shipped one: its copy is made first)
    Edit(String),
    /// put the copy of this shipped template away: the original is offered again
    Restore(String),
    /// the LaTeX starters (TEX-071): the wizard of the kinds of the vault's sets
    Latex,
    /// the hint of a group that is not offered yet: open the page of the add-on with this id, where it is set up (TPL-065, EXT-235)
    SetUp(String),
    /// the × of a hint: hide the hint with this id on this computer (TPL-026)
    Dismiss(String),
    /// a link of an add-on below the templates (EXT-239, `dialog.new-note`): the window opens the add-on's page
    AddonLink(crate::link_row::Click),
}

/// The entries of "New note from template" and, as its own group after the vault's, the LaTeX starters (TPL-010, TPL-011).
pub fn new_note(ui: &mut Ui, list: &List, dismissed: &[String], links: &crate::link_row::Links) -> Option<Pick> {
    menu(ui, list, &list.for_new_note(), false, (dismissed, links))
}

/// The entries of "Insert template" (TPL-012).
pub fn insert(ui: &mut Ui, list: &List) -> Option<Pick> {
    menu(ui, list, &list.for_insert(), true, (&[], &Default::default()))
}

/// (`dismissed` are the hints hidden on this computer, `links` the links of the add-ons that make a note of a special kind.)
fn menu(ui: &mut Ui, list: &List, entries: &[&Entry], inserting: bool, (dismissed, links): (&[String], &crate::link_row::Links)) -> Option<Pick> {
    let mut picked = None;
    // "Insert template" lists the drop-ins first; the templates of new notes are below them, in their own sub-menu (TPL-102)
    let (drop_ins, new_notes): (Vec<&Entry>, Vec<&Entry>) = entries.iter().copied().partition(|e| !inserting || e.kinds.contains(&Kind::Insert));
    // the drop-ins of the folder `Drop-in` are listed at once, not one sub-menu further down
    let drop_ins: Vec<Entry> = drop_ins.into_iter().map(|e| flattened(e, inserting)).collect();
    let drop_ins: Vec<&Entry> = drop_ins.iter().collect();
    // the vault's group, then LaTeX, then the groups of the sources (TPL-011)
    let (vault, others): (Vec<_>, Vec<_>) = groups(&drop_ins).into_iter().partition(|(g, _)| g == VAULT_GROUP);
    let mut first = true;
    for (group, in_group) in &vault {
        group_head(ui, group, &mut first);
        picked = picked.or_else(|| level(ui, in_group, 0, inserting));
    }
    if !inserting {
        group_head(ui, "LaTeX", &mut first);
        picked = picked.or_else(|| latex(ui));
    }
    for (group, in_group) in &others {
        group_head(ui, group, &mut first);
        picked = picked.or_else(|| level(ui, in_group, 0, inserting));
    }
    if !inserting {
        // a group whose templates wait for the add-on's sink to be switched on (TPL-065)
        for hint in list.hints.iter().filter(|h| !dismissed.contains(&h.id)) {
            group_head(ui, "", &mut first);
            picked = picked.or_else(|| hint_row(ui, hint));
        }
        // the links of the add-ons whose notes are made on their own page (EXT-239, `dialog.new-note`), below the choice of templates
        if !links.is_empty() {
            group_head(ui, "", &mut first);
            if let Some(click) = crate::link_row::show(ui, links) {
                picked = picked.or(Some(Pick::AddonLink(click)));
                ui.close();
            }
        }
    }
    if !new_notes.is_empty() {
        group_head(ui, "", &mut first);
        let sub = ui.menu_button(tr("tpl-menu-new-notes"), |ui| {
            let mut picked = None;
            let mut first = true;
            for (group, in_group) in &groups(&new_notes) {
                group_head(ui, group, &mut first);
                picked = picked.or_else(|| level(ui, in_group, 0, inserting));
            }
            picked
        });
        picked = picked.or(sub.inner.flatten());
    }
    if entries.is_empty() && inserting {
        ui.label(muted("No templates for inserting yet"));
    }
    if !list.problems.is_empty() {
        ui.separator();
        let all: Vec<String> = list.problems.iter().map(|p| format!("{}: {}", p.id, p.reason)).collect();
        ui.label(muted(format!("{} template problem(s): see Settings, Templates", all.len()))).on_hover_text(all.join("\n"));
    }
    picked
}

/// `e` for the list of "Insert template": without the folder `Drop-in` that it is in.
fn flattened(e: &Entry, inserting: bool) -> Entry {
    let mut e = e.clone();
    if inserting && e.folders.first().is_some_and(|f| f.eq_ignore_ascii_case(DROP_IN_DIR)) {
        e.folders.remove(0);
    }
    e
}

fn group_head(ui: &mut Ui, group: &str, first: &mut bool) {
    if !*first {
        ui.separator();
    }
    *first = false;
    if !group.is_empty() {
        ui.label(muted(group).small());
    }
}

/// The line "<group> templates: set up <add-on>…": a click opens the setup, × hides it for good (TPL-026, TPL-065).
fn hint_row(ui: &mut Ui, hint: &super::source::Hint) -> Option<Pick> {
    let mut picked = None;
    ui.horizontal(|ui| {
        if ui.button(hint.text.as_str()).on_hover_text("Open the page of the add-on, where this is switched on").clicked() {
            picked = Some(Pick::SetUp(hint.addon.clone()));
        }
        if ui.add(egui::Button::new("×").small()).on_hover_text("Do not show this again on this computer").clicked() {
            picked = Some(Pick::Dismiss(hint.id.clone()));
        }
    });
    if picked.is_some() {
        ui.close();
    }
    picked
}

/// The LaTeX group: its starters are the wizard's (TEX-071), so one entry opens it.
fn latex(ui: &mut Ui) -> Option<Pick> {
    ui.button("New LaTeX document…").on_hover_text("A note with the fields and headings of a kind of your LaTeX template sets").clicked().then(|| {
        ui.close();
        Pick::Latex
    })
}

/// The entries of one group at the folder depth `depth`: the templates that sit here, then a sub-menu per folder.
fn level(ui: &mut Ui, entries: &[&Entry], depth: usize, inserting: bool) -> Option<Pick> {
    let mut picked = None;
    for e in entries.iter().filter(|e| e.folders.len() == depth) {
        picked = picked.or_else(|| row(ui, e, inserting));
    }
    let mut folders: Vec<&str> = entries.iter().filter_map(|e| e.folders.get(depth).map(String::as_str)).collect();
    folders.dedup();
    for folder in folders {
        let inner: Vec<&Entry> = entries.iter().filter(|e| e.folders.get(depth).map(String::as_str) == Some(folder)).copied().collect();
        let sub = ui.menu_button(folder, |ui| level(ui, &inner, depth + 1, inserting)).inner.flatten();
        picked = picked.or(sub);
    }
    picked
}

/// One template: its name makes the note or inserts it; ✎ edits it (a shipped one as a copy), ↺ restores a shipped original.
fn row(ui: &mut Ui, e: &Entry, inserting: bool) -> Option<Pick> {
    let mut picked = None;
    ui.horizontal(|ui| {
        let hint = match e.state {
            State::Own => "",
            State::Original => "Shipped with Shale",
            State::Copy { newer: false } => "Your copy of a shipped template",
            State::Copy { newer: true } => "Your copy of a shipped template; a newer original exists",
        };
        let name = ui.button(e.name.as_str());
        let name = if hint.is_empty() { name } else { name.on_hover_text(hint) };
        if name.clicked() {
            picked = Some(if inserting { Pick::Insert(e.id.clone()) } else { Pick::New(e.id.clone()) });
        }
        let edit = if e.state == State::Original { "Edit a copy of this template" } else { "Edit this template" };
        if ui.add(egui::Button::new("✎").small()).on_hover_text(edit).clicked() {
            picked = Some(Pick::Edit(e.id.clone()));
        }
        if let State::Copy { newer } = e.state {
            if ui.add(egui::Button::new("↺").small()).on_hover_text("Restore the original: your copy goes to the trash").clicked() {
                picked = Some(Pick::Restore(e.id.clone()));
            }
            if newer {
                ui.label(muted("newer original").small());
            }
        }
    });
    if picked.is_some() {
        ui.close();
    }
    picked
}
