//! The facts about this Shale that a bug report, a recording or the event log may carry (DEV-131, #1096 part 1).
//!
//! A list of what is allowed, not a filter of what is forbidden: [`Meta`] has a field for each fact that may leave the
//! computer and for nothing else, and each field has a type that cannot hold personal data (a closed set of words, a
//! number, a size class). There is no field for note text, a name, a path, a host, an address or a token, so none can
//! get in by a later change of what is collected; a string that comes from outside (an add-on's id and version) is
//! checked against a plain shape first. The settings that differ from the default are only the switches, the numbers
//! and a few choices of a closed set, never a string of the person's own.

use crate::config::Config;
use serde::Serialize;
use std::collections::BTreeMap;

/// The desktop session of the person, as a closed set.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Session {
    Wayland,
    X11,
    /// some other session type (tty, mir, a system without one)
    Other,
    Unknown,
}

impl Session {
    /// The session of `XDG_SESSION_TYPE`'s value (`None`: not set).
    pub fn of(xdg_session_type: Option<&str>) -> Session {
        match xdg_session_type {
            Some("wayland") => Session::Wayland,
            Some("x11") => Session::X11,
            Some(_) => Session::Other,
            None => Session::Unknown,
        }
    }
}

/// An add-on that is switched on.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Addon {
    pub id: String,
    pub version: String,
}

/// What [`Meta::build`] reads. Plain values the window gathers, so this module needs no window.
pub struct Inputs<'a> {
    pub cfg: &'a Config,
    /// the kind of the open view (a word the window names)
    pub view: &'a str,
    /// the points per pixel of the screen
    pub scale: f32,
    /// the notes of the open vault (`None`: none is open)
    pub notes: Option<usize>,
    /// the add-ons that are switched on: id and version
    pub addons: Vec<(String, String)>,
    /// `XDG_SESSION_TYPE`
    pub session: Option<String>,
}

/// The facts (DEV-131). The JSON of it is stable: a field may be added, none changes or goes.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Meta {
    pub shale: &'static str,
    pub build: String,
    /// how Shale was installed, when it says so (a Flatpak, an AppImage or a Snap)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install: Option<&'static str>,
    pub os: &'static str,
    pub arch: &'static str,
    pub session: Session,
    pub scale: f32,
    pub view: String,
    /// the cargo features this program was built with
    pub features: Vec<&'static str>,
    pub addons: Vec<Addon>,
    /// the size class of the open vault, e.g. "1 000 to 5 000 notes"
    pub vault: &'static str,
    /// the switches, numbers and choices that differ from the default
    pub settings: BTreeMap<String, serde_json::Value>,
}

/// The settings that are a choice of a closed set of words (the value is an enum of the program).
const CHOICES: [&str; 6] = ["file_sort", "properties_in_editor", "properties_in_reader", "cursor_shape", "normal_cursor_shape", "esc_cursor"];

/// The size class of a vault of `notes` notes.
pub fn size_class(notes: Option<usize>) -> &'static str {
    match notes {
        None => "no vault",
        Some(0) => "empty",
        Some(1..=99) => "under 100 notes",
        Some(100..=999) => "100 to 1 000 notes",
        Some(1_000..=4_999) => "1 000 to 5 000 notes",
        Some(5_000..=19_999) => "5 000 to 20 000 notes",
        Some(_) => "over 20 000 notes",
    }
}

/// `text` when it is a plain word of at most `max` characters (letters, digits, `.`, `-`, `_`, `+`, `/`), else `other`.
fn plain(text: &str, max: usize, other: &str) -> String {
    if !text.is_empty() && text.chars().count() <= max && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | '/')) {
        text.to_string()
    } else {
        other.to_string()
    }
}

/// How this program was installed, when the system says (Linux packaging formats that set a variable).
fn install_kind() -> Option<&'static str> {
    [("FLATPAK_ID", "flatpak"), ("APPIMAGE", "appimage"), ("SNAP", "snap")].into_iter().find(|(var, _)| std::env::var_os(var).is_some()).map(|(_, kind)| kind)
}

/// The settings that differ from the default: the top-level switches and numbers, and the [`CHOICES`]. A string of any
/// other setting, a list and a table (paths, names, hosts, accounts, add-on data) are never looked at, and only a setting
/// the program itself knows (one the default also has) is named.
pub fn settings_that_differ(cfg: &Config) -> BTreeMap<String, serde_json::Value> {
    use serde_json::Value;
    let (Ok(Value::Object(now)), Ok(Value::Object(default))) = (serde_json::to_value(cfg), serde_json::to_value(Config::default())) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (key, was) in &default {
        let Some(value) = now.get(key).filter(|v| *v != was) else { continue };
        let allowed = match value {
            Value::Bool(_) | Value::Number(_) => true,
            Value::String(s) => CHOICES.contains(&key.as_str()) && s.len() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            _ => false,
        };
        if allowed {
            out.insert(key.clone(), value.clone());
        }
    }
    out
}

impl Meta {
    /// The facts of this run.
    pub fn build(i: &Inputs<'_>) -> Meta {
        let mut features = Vec::new();
        if cfg!(feature = "matrix") {
            features.push("matrix");
        }
        if cfg!(feature = "bench") {
            features.push("bench");
        }
        Meta {
            shale: env!("CARGO_PKG_VERSION"),
            build: crate::config::build_stamp(),
            install: install_kind(),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            session: Session::of(i.session.as_deref()),
            scale: if i.scale.is_finite() { (i.scale * 4.0).round() / 4.0 } else { 1.0 },
            view: plain(i.view, 40, "other"),
            features,
            addons: i.addons.iter().map(|(id, version)| Addon { id: plain(id, 64, "other"), version: plain(version, 32, "?") }).collect(),
            vault: size_class(i.notes),
            settings: settings_that_differ(i.cfg),
        }
    }

    /// The JSON on one line.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// A short text block, one fact per line.
    pub fn to_text(&self) -> String {
        let addons = if self.addons.is_empty() { "none".to_string() } else { self.addons.iter().map(|a| format!("{} {}", a.id, a.version)).collect::<Vec<_>>().join(", ") };
        let settings = if self.settings.is_empty() { "all default".to_string() } else { self.settings.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ") };
        let mut out = format!("Shale {} (build {})\n", self.shale, self.build);
        if let Some(kind) = self.install {
            out.push_str(&format!("Installed as: {kind}\n"));
        }
        out.push_str(&format!(
            "System: {} {}, {} session, screen scale {}\nView: {}\nFeatures: {}\nAdd-ons: {addons}\nVault: {}\nSettings that differ: {settings}\n",
            self.os,
            self.arch,
            serde_json::to_value(self.session).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
            self.scale,
            self.view,
            self.features.join(", "),
            self.vault,
        ));
        out
    }
}

#[cfg(test)]
pub(crate) mod tests;
