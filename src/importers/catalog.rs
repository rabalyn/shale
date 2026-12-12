//! The importers of the installed add-ons (EXT-144), offered only while the add-on is **switched on** too (like EXT-128): what the menu, the dialog and the command line list. An add-on's `[[importers]]` are
//! read from its manifest (a shipped helper's `shale-source-<id>.toml`, a downloaded package's `manifest.toml`), checked again, and
//! found by their key `<addon-id>/<id>` or by their `cli_alias`.

use crate::extension::package::installer::Installer;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{check_importers, ImporterDecl};
use std::path::PathBuf;

/// One importer of an installed add-on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Importer {
    pub addon: String,
    /// the name of the add-on as its manifest gives it, else its id as written
    pub addon_name: String,
    pub decl: ImporterDecl,
    /// the helper program of the add-on
    pub helper: PathBuf,
    /// the add-on is switched on (Settings → Add-ons); an importer of one that is off is listed but does not run
    pub on: bool,
}

impl Importer {
    /// `<addon-id>/<id>`: the key everywhere (EXT-043).
    pub fn key(&self) -> String {
        format!("{}/{}", self.addon, self.decl.id)
    }

    /// The section of this importer on its add-on's page (EXT-232, EXT-243): `importer.<id>`.
    pub fn section(&self) -> String {
        format!("importer.{}", self.decl.id)
    }

    /// Whether `word` names this importer: its key, or its `cli_alias`.
    pub fn is_named(&self, word: &str) -> bool {
        self.key() == word || self.decl.cli_alias.as_deref() == Some(word)
    }

    /// Why this importer does not run, plainly, when its add-on is switched off: none while it is on.
    pub fn off_reason(&self) -> Option<String> {
        (!self.on).then(|| format!("{} is switched off: turn it on in Settings → Add-ons, then import again.", self.addon_name))
    }

    /// The text of the menu entry and the palette entry (EXT-144).
    pub fn menu_label(&self) -> &str {
        &self.decl.menu_label
    }
}

/// Every importer of the installed add-ons, in the order of the add-ons, each marked on or off by the list of the add-ons that are switched
/// on. An add-on whose manifest is not valid, or has no helper, has none.
pub fn list(installer: &dyn Installer, enabled: &[String]) -> Vec<Importer> {
    let mut out = Vec::new();
    for shipped in installer.installed() {
        let (Some(manifest), Some(helper)) = (installer.manifest(&shipped.id), installer.helper(&shipped.id)) else { continue };
        if manifest.validate().is_err() || check_importers(&manifest.importers).is_err() {
            continue;
        }
        out.extend(manifest.importers.into_iter().map(|decl| Importer {
            addon: shipped.id.clone(),
            addon_name: crate::addon_settings::addon_name(manifest.name.as_deref(), &shipped.id),
            decl,
            helper: helper.clone(),
            on: enabled.contains(&shipped.id),
        }));
    }
    out
}

/// The importer that `word` names (a key or an alias), or why there is none.
pub fn find(list: &[Importer], word: &str) -> Result<Importer, String> {
    let mut named = list.iter().filter(|i| i.is_named(word));
    match (named.next(), named.next()) {
        (Some(one), None) => Ok(one.clone()),
        (Some(_), Some(_)) => Err(format!("more than one importer is called {word}: use its key, <add-on>/<importer>")),
        (None, _) => {
            let known: Vec<String> = list.iter().map(|i| i.decl.cli_alias.clone().unwrap_or_else(|| i.key())).collect();
            Err(format!("{word} is not an importer{}", if known.is_empty() { " (no add-on that is installed has one)".to_string() } else { format!(" (the importers are: {})", known.join(", ")) }))
        }
    }
}
