//! The settings sections of the installed add-ons (EXT-089, EXT-048): the app state turns the `settings_schema` of each
//! installed add-on's manifest into a section (`addon_settings::schema`), so that Settings → Add-ons draws its fields and the
//! settings file can be written whole for it. Loading publishes nothing: the window makes [`Settings::registry`] the
//! registry of the file (`addon_settings::publish`) and no test does, so tests never share a global. An add-on whose manifest is not known (a shipped helper has
//! none yet) or has no schema has no section, which is fine; one whose schema cannot be expressed has none either and the
//! reason is kept to be said on the page. Nothing of its `[addons.<id>]` table is lost in any case.

use crate::addon_settings::{self, schema, Section};
use crate::extension::package::installer::Installer;
use crate::registry::Registry;
use serde_json::Value;
use shale_source_protocol::Manifest;
use std::collections::BTreeMap;

/// The sections of the installed add-ons and the reasons of those that have none.
#[derive(Default)]
pub struct Settings {
    sections: BTreeMap<String, Section>,
    refused: BTreeMap<String, String>,
}

impl Settings {
    /// Reads the manifests of what `installer` lists and converts their schemas into sections.
    pub fn load(installer: &dyn Installer) -> Settings {
        let mut settings = Settings::default();
        for shipped in installer.installed() {
            let Some(manifest) = installer.manifest(&shipped.id) else { continue };
            let Some(section) = section_from(&shipped.id, manifest) else { continue };
            match section {
                Ok(section) => {
                    settings.sections.insert(shipped.id, section);
                }
                Err(why) => {
                    settings.refused.insert(shipped.id, why);
                }
            }
        }
        settings
    }

    /// The sections as a registry, in the order of the add-on ids: what the settings file is written with.
    pub fn registry(&self) -> Registry<Section> {
        let mut reg = Registry::new();
        for section in self.sections.values() {
            // (one section for each add-on id: a key is never there twice)
            if let Err(e) = addon_settings::register(&mut reg, section.clone()) {
                tracing::warn!("a settings section was not registered: {e}");
            }
        }
        reg
    }

    /// The section of add-on `id`, when it has one.
    pub fn section(&self, id: &str) -> Option<&Section> {
        self.sections.get(id)
    }

    /// Why the settings of add-on `id` are not available: its schema cannot be expressed.
    pub fn refusal(&self, id: &str) -> Option<&str> {
        self.refused.get(id).map(String::as_str)
    }
}

/// The section of the `settings_schema` of add-on `id`, or why it has none; none for a manifest without a schema.
pub fn section_from(id: &str, manifest: Manifest) -> Option<Result<Section, String>> {
    let mut schema = manifest.settings_schema?;
    describe(&mut schema, &addon_settings::addon_name(manifest.name.as_deref(), id));
    Some(schema::section_of(id, &schema))
}

/// A schema that says nothing about itself is described with the add-on's name (EXT-232), where the id would be written else.
fn describe(schema: &mut Value, name: &str) {
    let Some(root) = schema.as_object_mut() else { return };
    if root.get("description").and_then(Value::as_str).is_none_or(|d| d.trim().is_empty()) {
        root.insert("description".to_string(), Value::String(format!("The settings of the {name} add-on.")));
    }
}

#[cfg(test)]
mod tests;
