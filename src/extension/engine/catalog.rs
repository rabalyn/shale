//! The engines of the installed add-ons (EXT-220): what the manifests' `[[engines]]` declare, read from the manifests the installer keeps (EXT-155), checked again
//! and found by the kind of input they accept. Nothing here starts an add-on. An engine of an add-on that is switched off is listed, marked off, so that the caller can say
//! why it does not run (EXT-227); it is never used.

use crate::addon_settings::addon_name;
use crate::extension::app::AddonsApp;
use crate::extension::package::installer::Installer;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{check_engines, feature, Capabilities, EngineAccepts, EngineDecl, Negotiated};
use std::fmt;
use std::path::PathBuf;

/// One engine of an installed add-on.
#[derive(Clone, Debug, PartialEq)]
pub struct Engine {
    /// The id of the add-on.
    pub addon: String,
    /// The name of the add-on as its manifest gives it, else its id as written.
    pub addon_name: String,
    pub decl: EngineDecl,
    /// The helper program of the add-on.
    pub helper: PathBuf,
    /// What the manifest allows the helper (EXT-009): the sandbox of a run is made from it.
    pub capabilities: Capabilities,
    /// The add-on is switched on (Settings → Add-ons); an engine of one that is off is listed but does not run.
    pub on: bool,
}

impl Engine {
    /// `<addon-id>/<id>`: the key everywhere (EXT-043).
    pub fn key(&self) -> String {
        format!("{}/{}", self.addon, self.decl.id)
    }

    /// Why this engine does not run, plainly, when its add-on is switched off: none while it is on.
    pub fn off_reason(&self) -> Option<String> {
        (!self.on).then(|| format!("{} is switched off: turn it on in Settings → Add-ons.", self.addon_name))
    }
}

/// Why no engine can be used for an input (EXT-227): the caller shows the note with the install button for `NotInstalled` and the switch for `Off`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    /// No installed add-on declares an engine for the input.
    NotInstalled,
    /// An installed add-on does, and it is switched off.
    Off { addon: String, addon_name: String },
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Missing::NotInstalled => write!(f, "No add-on that is installed can do this: install the add-on first."),
            Missing::Off { addon_name, .. } => write!(f, "{addon_name} is switched off: turn it on in Settings → Add-ons."),
        }
    }
}

/// Every engine of the installed add-ons, in the order of the add-ons and then of their manifests, each marked on or off by `enabled` (the settings' list). An add-on
/// whose manifest is not valid, or that has no helper, has none.
pub fn list(installer: &dyn Installer, enabled: &[String]) -> Vec<Engine> {
    let mut out = Vec::new();
    for shipped in installer.installed() {
        let (Some(manifest), Some(helper)) = (installer.manifest(&shipped.id), installer.helper(&shipped.id)) else { continue };
        if manifest.validate().is_err() || check_engines(&manifest.engines).is_err() {
            continue;
        }
        let name = addon_name(manifest.name.as_deref(), &shipped.id);
        out.extend(manifest.engines.into_iter().map(|decl| Engine { addon: shipped.id.clone(), addon_name: name.clone(), decl, helper: helper.clone(), capabilities: manifest.capabilities.clone(), on: enabled.contains(&shipped.id) }));
    }
    out
}

/// The engine to use for `accepts` out of `engines`: the first one whose add-on is on; else why there is none.
pub fn pick(engines: &[Engine], accepts: &EngineAccepts) -> Result<Engine, Missing> {
    let fitting: Vec<&Engine> = engines.iter().filter(|e| &e.decl.accepts == accepts).collect();
    let first = fitting.first().ok_or(Missing::NotInstalled)?;
    fitting.iter().find(|e| e.on).map(|e| (*e).clone()).ok_or_else(|| Missing::Off { addon: first.addon.clone(), addon_name: first.addon_name.clone() })
}

/// The engine with the key `<addon-id>/<id>`, on or off.
pub fn find<'a>(engines: &'a [Engine], key: &str) -> Option<&'a Engine> {
    engines.iter().find(|e| e.key() == key)
}

/// Whether a started helper may be asked for engine work (EXT-221): both sides listed `engines` in their `hello`. The error says it in words (EXT-030).
pub fn require_feature(negotiated: Option<&Negotiated>) -> Result<(), String> {
    match negotiated {
        Some(n) if n.has(feature::ENGINES) => Ok(()),
        Some(_) => Err("this add-on and this Shale do not fit: update the add-on and Shale together".to_string()),
        None => Err("the add-on did not say hello".to_string()),
    }
}

impl AddonsApp {
    /// The engines of the installed add-ons (on and off) for the switched-on list `enabled`. The manifests come from what the installer keeps (EXT-155), so this reads no
    /// file while nothing was installed or removed.
    pub fn engines(&self, enabled: &[String]) -> Vec<Engine> {
        list(self.installer(), enabled)
    }

    /// The engine that does `accepts` (`EngineAccepts::Typst` for a Typst document), or why there is none (EXT-227).
    pub fn engine_for(&self, accepts: &EngineAccepts, enabled: &[String]) -> Result<Engine, Missing> {
        pick(&self.engines(enabled), accepts)
    }
}
