//! A list of rows on the Settings pages (EXT-152, #1198): the fields of each row with the app's own widgets, "Remove" on every row and "Add a row"
//! below, up to the list's maximum. The same drawing serves the settings of an add-on (`addon_fields.rs`, Settings → Add-ons) and the settings of a
//! sink (`app/sinks_ui.rs`, Settings → Add-ons → Publishing). A row that the list refuses (the same value twice, folders that overlap) gets a message and
//! **nothing is saved** until it is put right: the edited rows are a draft in the window's memory, and only a draft the list accepts is handed
//! back.

use super::addon_fields::widget;
use super::anchor::anchor;
use super::registry::Extra;
use super::SettingsTab;
use crate::addon_settings::rows::Rows;
use crate::theme;
use eframe::egui::{self, Ui};
use serde_json::Value;

/// The anchor of the field `field` of row `row` (0-based) of the list drawn under `base`: the rows are counted from 1 as the page shows them.
pub fn row_anchor(base: &str, row: usize, field: &str) -> String {
    format!("{base}.{}.{field}", row + 1)
}

/// The fields of the rows that are stored now, as rows of the settings search: `<owner>: <list>, row N: <field>`.
pub fn extras(tab: SettingsTab, base: &str, owner: &str, list: &str, spec: &Rows, stored: &Value) -> Vec<Extra> {
    let rows = stored.as_array().map(Vec::as_slice).unwrap_or_default();
    (0..rows.len())
        .flat_map(|i| spec.items.iter().map(move |f| (i, f)))
        .map(|(i, f)| Extra { id: row_anchor(base, i, &f.name), tab, label: format!("{owner}: {list}, row {}: {}", i + 1, f.label), help: f.description.clone(), also: String::new() })
        .collect()
}

/// Draws the list `rows` (rows of objects that `spec.fix` made whole); whether it changed in a way the list accepts. `salt` tells this list from the
/// others of the page, `base` is the anchor the fields are found by.
pub fn show(ui: &mut Ui, salt: &str, base: &str, label: &str, description: &str, spec: &Rows, rows: &mut Vec<Value>) -> bool {
    let id = ui.make_persistent_id(("rows-draft", salt));
    let mut draft: Vec<Value> = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| rows.clone());
    let mut edited = false;
    ui.label(egui::RichText::new(label).strong());
    theme::hint(ui, description);
    let mut remove = None;
    for i in 0..draft.len() {
        ui.horizontal(|ui| {
            ui.label(format!("Row {}", i + 1));
            if crate::clickable::pointer(ui.add_enabled(draft.len() > spec.min, egui::Button::new("Remove"))).clicked() {
                remove = Some(i);
            }
        });
        for f in &spec.items {
            let current = f.fix(draft[i].get(&f.name));
            // a vault folder has a **Choose…** button; its key names the list, the row, the field and the folder it holds, so that a row that is
            // removed or moved while the dialog is open gets no answer meant for another (PICK-015)
            let key = spec.folders.contains(&f.name).then(|| format!("vault-folder|{salt}|{i}|{}|{}", f.name, current.as_str().unwrap_or("")));
            if let Some(v) = anchor(ui, &row_anchor(base, i, &f.name), |ui| widget(ui, &format!("{salt}#{i}"), f, &current, key.as_deref())) {
                draft[i][f.name.as_str()] = v;
                edited = true;
            }
        }
        ui.add_space(theme::ITEM_GAP);
    }
    if let Some(i) = remove {
        draft.remove(i);
        edited = true;
    }
    ui.horizontal(|ui| {
        if crate::clickable::pointer(ui.add_enabled(draft.len() < spec.max, egui::Button::new("Add a row"))).clicked() {
            draft.push(spec.new_row());
            edited = true;
        }
        theme::hint(ui, format!("{} of at most {} rows", draft.len(), spec.max));
    });
    let problems = spec.problems(&draft);
    for (_, message) in &problems {
        theme::problem(ui, message.clone());
    }
    if !edited {
        return false;
    }
    if problems.is_empty() {
        ui.data_mut(|d| d.remove::<Vec<Value>>(id));
        *rows = draft;
        return true;
    }
    ui.data_mut(|d| d.insert_temp(id, draft));
    false
}
