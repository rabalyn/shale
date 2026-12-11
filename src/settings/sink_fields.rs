//! The sinks of the add-ons in the Settings search (CFG-071, CFG-072, EXT-140): the section of each sink on Settings → Publishing is found by its name and its
//! button, and each field of its `settings_schema` by its title and description, like a row of the table. A secret field is found too (it is drawn, the keyring
//! holds its value). The anchors are `sinks.<add-on id>.<sink>` and `sinks.<add-on id>.<sink>.<field>`, which `app/sinks_ui.rs` names in its drawing.

use super::registry::Extra;
use super::SettingsTab;
use crate::extension::app::AddonsApp;
use serde_json::Value;

/// The anchor of the section of a sink.
pub fn section_anchor(addon: &str, sink: &str) -> String {
    format!("sinks.{addon}.{sink}")
}

/// The anchor of a field of the section of a sink.
pub fn field_anchor(addon: &str, sink: &str, field: &str) -> String {
    format!("sinks.{addon}.{sink}.{field}")
}

/// The sections and fields of the sinks of the add-ons that are switched on, as rows of the search.
pub fn extras(app: &AddonsApp, enabled: &[String]) -> Vec<Extra> {
    let mut out = Vec::new();
    for (addon, decl) in app.sink_list(enabled) {
        out.push(Extra { id: section_anchor(&addon, &decl.id), tab: SettingsTab::Publishing, label: decl.name.clone(), help: format!("{} push dry run check the connection", decl.push_label) });
        let Some(props) = decl.settings_schema.as_ref().and_then(|s| s.get("properties")).and_then(Value::as_object) else { continue };
        for (name, prop) in props {
            let title = prop.get("title").and_then(Value::as_str).unwrap_or(name);
            let help = prop.get("description").and_then(Value::as_str).unwrap_or_default();
            out.push(Extra { id: field_anchor(&addon, &decl.id, name), tab: SettingsTab::Publishing, label: format!("{}: {title}", decl.name), help: help.to_string() });
        }
    }
    out
}
