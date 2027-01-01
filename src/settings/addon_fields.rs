//! The settings of an add-on, drawn on the add-on's own page below Settings → Add-ons (EXT-089, EXT-048, EXT-232): each field of the add-on's section with the
//! app's own widget for its kind (a switch, a number in its range, a text, a choice) and its description, and the Settings
//! search finding a field by its label and description. The values are the table `[addons.<id>]` of the settings file
//! (`Config::addons`); a change is written into it and the normal settings save writes the file (the section is made whole
//! there, EXT-048).

use super::anchor::anchor;
use super::registry::{with_english, Extra};
use super::rows_ui;
use crate::addon_settings::{Field, Kind, Section};
use crate::clickable::ComboBoxPointer;
use crate::extension::app::settings::section_from;
use crate::extension::app::AddonsApp;
use crate::theme;
use eframe::egui::{self, Ui};
use serde_json::{Map, Value};
use std::borrow::Cow;

/// The anchor of a field: `addons.<add-on id>.<field>`.
pub fn anchor_id(addon: &str, field: &str) -> String {
    format!("addons.{addon}.{field}")
}

/// The fields of every installed add-on that has a section (one that is switched off too, its fields are shown read-only, EXT-234), as rows of the search:
/// the add-on's name and the label of the field, and the field's description; a list of rows (EXT-152) also has a row for each field of each row it holds
/// now. A row names the add-on's own page (EXT-234).
pub fn extras(app: &AddonsApp, addons: &Map<String, Value>) -> Vec<Extra> {
    let mut out = Vec::new();
    for shipped in app.installed() {
        let Some(section) = app.settings.section(&shipped.id) else { continue };
        let section = with_prefix(section, app, addons, &shipped.id);
        let name = app.shown_name(&shipped.id);
        let tab = super::SettingsTab::Addon(super::addon_tabs::key_of(app, &shipped.id));
        let rows = section_extras(tab, &shipped.id, &name, &section, addons);
        match english_section(app, &shipped.id) {
            Some((name, english)) => {
                let english = with_prefix(&english, app, addons, &shipped.id);
                out.extend(with_english(rows, section_extras(tab, &shipped.id, &name, &english, addons)));
            }
            None => out.extend(rows),
        }
    }
    out
}

/// The rows of the search for the fields of `section`, the settings of add-on `id` under its name `name`.
fn section_extras(tab: super::SettingsTab, id: &str, name: &str, section: &Section, addons: &Map<String, Value>) -> Vec<Extra> {
    let mut out: Vec<Extra> = section.fields.iter().map(|f| Extra { id: anchor_id(id, &f.name), tab, label: format!("{name}: {}", f.label), help: f.description.clone(), also: String::new() }).collect();
    for f in &section.fields {
        if let Kind::Rows(spec) = &f.kind {
            out.extend(rows_ui::extras(tab, &anchor_id(id, &f.name), name, &f.label, spec, &current(addons, id, f)));
        }
    }
    out
}

/// The name and the section of add-on `id` in English, when its manifest has texts of its own (LANG-028).
fn english_section(app: &AddonsApp, id: &str) -> Option<(String, Section)> {
    let manifest = app.english_manifest(id)?;
    let name = crate::addon_settings::shown_name(manifest.name.as_deref(), id);
    let section = section_from(id, manifest)?.ok()?;
    Some((name, section))
}

/// What the file holds for a field of add-on `addon` now, or its default.
fn current(addons: &Map<String, Value>, addon: &str, f: &Field) -> Value {
    f.fix(addons.get(addon).and_then(Value::as_object).and_then(|t| t.get(&f.name)))
}

/// Writes `value` (made to fit the field: a number is moved into its range) as the setting `f` of add-on `addon`; whether
/// that changed what the file holds.
pub(super) fn store(addons: &mut Map<String, Value>, addon: &str, f: &Field, value: Value) -> bool {
    let value = f.fix(Some(&value));
    if current(addons, addon, f) == value && addons.get(addon).and_then(Value::as_object).is_some_and(|t| t.contains_key(&f.name)) {
        return false;
    }
    let table = addons.entry(addon.to_string()).or_insert_with(|| Value::Object(Map::new()));
    if !table.is_object() {
        *table = Value::Object(Map::new());
    }
    if let Value::Object(fields) = table {
        fields.insert(f.name.clone(), value);
    }
    true
}

/// One field with its widget and its description; the value the person made of it, when they changed it. `choose` is the key of the **Choose…**
/// button of a text that is a folder of the vault (PICK-015); the text stays editable.
pub(super) fn widget(ui: &mut Ui, addon: &str, f: &Field, value: &Value, choose: Option<&str>) -> Option<Value> {
    let mut out = None;
    match (&f.kind, value) {
        (Kind::Bool, Value::Bool(b)) => {
            let mut on = *b;
            if crate::clickable::pointer(ui.checkbox(&mut on, &f.label)).changed() {
                out = Some(Value::Bool(on));
            }
        }
        (Kind::Int { min, max }, Value::Number(n)) => {
            let mut v = n.as_i64().unwrap_or(*min);
            ui.horizontal(|ui| {
                ui.label(&f.label);
                if ui.add(egui::DragValue::new(&mut v).range(*min..=*max)).changed() {
                    out = Some(Value::from(v));
                }
            });
        }
        (Kind::Text, Value::String(s)) => {
            let mut text = s.clone();
            ui.horizontal(|ui| {
                ui.label(&f.label);
                if ui.add(egui::TextEdit::singleline(&mut text).id_salt(("addon-field", addon, &f.name))).changed() {
                    out = Some(Value::String(text.clone()));
                }
                if let Some(rel) = choose.and_then(|key| crate::file_picker::vault::choose_button(ui, key, &text, true)) {
                    out = Some(Value::String(rel));
                }
            });
        }
        (Kind::Choice(words), Value::String(s)) => {
            ui.horizontal(|ui| {
                ui.label(&f.label);
                egui::ComboBox::from_id_salt(("addon-field", addon, &f.name)).selected_text(s.as_str()).show_pointer(ui, |ui| {
                    for w in words {
                        if crate::clickable::pointer(ui.selectable_label(w == s, w)).clicked() && w != s {
                            out = Some(Value::String(w.clone()));
                        }
                    }
                });
            });
        }
        // (a value that does not fit its kind never comes out of `Field::fix`)
        _ => {}
    }
    theme::hint(ui, &f.description);
    out
}

/// Draws the fields of `section` for add-on `addon`; whether a setting changed.
pub fn show(ui: &mut Ui, addon: &str, section: &Section, addons: &mut Map<String, Value>) -> bool {
    let mut changed = false;
    theme::hint(ui, &section.description);
    for f in &section.fields {
        let value = current(addons, addon, f);
        let made = if let Kind::Rows(spec) = &f.kind {
            let (base, mut rows) = (anchor_id(addon, &f.name), value.as_array().cloned().unwrap_or_default());
            anchor(ui, &base, |ui| rows_ui::show(ui, &format!("addon-{addon}-{}", f.name), &base, &f.label, &f.description, spec, &mut rows)).then_some(Value::Array(rows))
        } else {
            anchor(ui, &anchor_id(addon, &f.name), |ui| widget(ui, addon, f, &value, None))
        };
        if let Some(v) = made {
            changed |= store(addons, addon, f, v);
        }
        ui.add_space(theme::ITEM_GAP);
    }
    changed
}

/// The part of the page of add-on `id` for its settings: a heading and its fields, or the reason when its settings are not available. Whether a setting
/// changed. Nothing is drawn for an add-on with no settings (the page says so, EXT-232).
pub fn of(ui: &mut Ui, app: &AddonsApp, addons: &mut Map<String, Value>, id: &str) -> bool {
    let mut changed = false;
    if let Some(section) = app.settings.section(id) {
        theme::section(ui, "Settings");
        changed |= show(ui, id, &with_prefix(section, app, addons, id), addons);
    } else if let Some(why) = app.settings.refusal(id) {
        let name = app.shown_name(id);
        theme::section(ui, "Settings");
        theme::problem(ui, format!("The settings of {name} are not available: {why}. What is written for it in the settings file is kept as it is."));
    }
    changed
}

/// `section` with `{prefix}` of its help texts filled in with the prefix in force for the add-on (EXT-446).
fn with_prefix<'a>(section: &'a Section, app: &AddonsApp, addons: &Map<String, Value>, id: &str) -> Cow<'a, Section> {
    if !section.fields.iter().any(|f| f.description.contains("{prefix}")) {
        return Cow::Borrowed(section);
    }
    let chosen = addons.get(id).and_then(|v| v.get("link_prefix")).and_then(Value::as_str);
    let declared = app.manifest(id).and_then(|m| m.link_assist);
    let mut section = section.clone();
    for f in &mut section.fields {
        f.description = crate::link_prefix::in_help(&f.description, id, chosen, declared.as_deref());
    }
    Cow::Owned(section)
}

/// Whether add-on `id` has settings, or a refused schema, to draw.
pub fn has_any(app: &AddonsApp, id: &str) -> bool {
    app.settings.section(id).is_some() || app.settings.refusal(id).is_some()
}
