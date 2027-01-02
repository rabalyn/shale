//! The sinks of the add-ons in the Settings search (CFG-071, CFG-072, EXT-140, EXT-234): the section of each sink on the page of its add-on is found by its name and its
//! button, and each field of its `settings_schema` by its title and description, like a row of the table. A secret field is found too (it is drawn, the keyring
//! holds its value), and so is a field of an add-on that is switched off (its page shows it read-only). The anchors are `sinks.<add-on id>.<sink>` and
//! `sinks.<add-on id>.<sink>.<field>`, which `app/sinks_ui.rs` names in its drawing.

use super::addon_tabs;
use super::registry::{with_english, Extra};
use super::rows_ui;
use super::SettingsTab;
use crate::addon_settings::rows::Rows;
use crate::extension::app::AddonsApp;
use crate::sinks::settings;
use crate::vault_state::VaultSettings;
use serde_json::Value;
use shale_source_protocol::SinkDecl;

/// The anchor of the section of a sink.
pub fn section_anchor(addon: &str, sink: &str) -> String {
    format!("sinks.{addon}.{sink}")
}

/// The anchor of a field of the section of a sink.
pub fn field_anchor(addon: &str, sink: &str, field: &str) -> String {
    format!("sinks.{addon}.{sink}.{field}")
}

/// The rows of a list property of a sink (EXT-152) as the page draws them: the list the vault holds made whole, or the default.
pub fn rows_of(name: &str, prop: &Value, stored: Option<&Value>) -> Result<(Rows, Vec<Value>), String> {
    let spec = Rows::from_prop(name, prop.as_object().ok_or("not an object")?)?;
    let default = prop.get("default").cloned().unwrap_or_else(|| Value::Array(Vec::new()));
    let list = spec.fix(stored.unwrap_or(&default), &default);
    Ok((spec, list.as_array().cloned().unwrap_or_default()))
}

/// The sections and fields of the sinks of the installed add-ons, as rows of the search, each naming its add-on's page; a list of rows has a row for each
/// field of each row the vault holds (EXT-152).
pub fn extras(app: &AddonsApp, vault: &VaultSettings) -> Vec<Extra> {
    let mut out = Vec::new();
    for shipped in app.installed() {
        let addon = shipped.id;
        let tab = SettingsTab::Addon(addon_tabs::key_of(app, &addon));
        let english = app.english_manifest(&addon).map(|m| m.sinks).unwrap_or_default();
        for decl in app.sink_decls(&addon) {
            let rows = sink_extras(tab, &addon, &decl, vault);
            match english.iter().find(|en| en.id == decl.id) {
                Some(en) => out.extend(with_english(rows, sink_extras(tab, &addon, en, vault))),
                None => out.extend(rows),
            }
        }
    }
    out
}

/// The rows of the search for the section of sink `decl` of add-on `addon`.
fn sink_extras(tab: SettingsTab, addon: &str, decl: &SinkDecl, vault: &VaultSettings) -> Vec<Extra> {
    let mut out = vec![Extra { id: section_anchor(addon, &decl.id), tab, label: decl.name.clone(), help: format!("{} push dry run check the connection", decl.push_label), also: String::new() }];
    let Some(props) = decl.settings_schema.as_ref().and_then(|s| s.get("properties")).and_then(Value::as_object) else { return out };
    for (name, prop) in props {
        let title = prop.get("title").and_then(Value::as_str).unwrap_or(name);
        let help = prop.get("description").and_then(Value::as_str).unwrap_or_default();
        out.push(Extra { id: field_anchor(addon, &decl.id, name), tab, label: format!("{}: {title}", decl.name), help: help.to_string(), also: String::new() });
        if prop.get("type").and_then(Value::as_str) == Some("array") {
            let mine = settings::read(vault, addon, &decl.id);
            if let Ok((spec, list)) = rows_of(name, prop, mine.values.get(name)) {
                out.extend(rows_ui::extras(tab, &field_anchor(addon, &decl.id, name), &decl.name, title, &spec, &Value::Array(list)));
            }
        }
    }
    out
}
