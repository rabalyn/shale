//! The model of Settings → Add-ons (EXT-087, EXT-039): what the page lists for each add-on, in words, as plain values the
//! drawing (`settings/addons.rs`) only lays out. Every word the page says is here and says "add-on" (EXT-039).

use super::grant::GrantView;
use super::requires::{needs, Needs};
use super::AddonsApp;
use crate::extension::host::Status;
use crate::extension::package::installer::Kind;
use crate::extension::services::banner::{banner, Banner};
use crate::vault_state::VaultSettings;
use shale_source_protocol::{Capabilities, Manifest};

/// What the page says first while this system installs add-ons in the app: they come with Shale (EXT-083, EXT-027).
pub const SHIPS_WITH_SHALE: &str = "Add-ons ship with Shale for now: the ones listed here come with this version and update with it. Installing more from a signed list is not built yet.";
/// The reason an add-on that a vault needs cannot be installed where add-ons ship with the app.
pub const SHIPS_WITH_SHALE_WHY: &str = "Add-ons ship with Shale for now, so this version cannot get it.";
pub const NONE_LISTED: &str = "No add-on is installed or ships with this version of Shale.";
pub const CAPABILITIES_UNKNOWN: &str = "not known until it runs";
pub const START: &str = "Start";
pub const STOP: &str = "Stop";
pub const REVOKE: &str = "Revoke";
pub const ENABLE: &str = "Enable";
pub const RETRY: &str = "Retry";
pub const SHOW_PANEL: &str = "Show panel";

pub use crate::addon_settings::{name_of, title_of};

/// Where an add-on comes from (EXT-083).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A helper that ships next to the app and updates with it.
    Ships,
    Downloaded,
}

impl Source {
    pub fn text(self) -> &'static str {
        match self {
            Source::Ships => "ships with Shale",
            Source::Downloaded => "downloaded",
        }
    }
}

/// Where an add-on is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Switched off: it never starts.
    Off,
    /// Switched on and not running: it starts when something needs it.
    Ready,
    Starting,
    Running,
    Restarting(usize),
    CrashLoop,
    /// It was started and is not what was expected, or this system cannot confine it (the banner says why).
    Refused,
}

impl State {
    pub fn text(&self) -> String {
        match self {
            State::Off => "off".to_string(),
            State::Ready => "on, starts when something needs it".to_string(),
            State::Starting => "starting".to_string(),
            State::Running => "running".to_string(),
            State::Restarting(attempt) => format!("stopped, starting again (attempt {attempt})"),
            State::CrashLoop => "switched off after it kept stopping".to_string(),
            State::Refused => "not started".to_string(),
        }
    }
}

/// One add-on of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub version: String,
    pub source: Source,
    /// What it may do, in words (EXT-009), or [`CAPABILITIES_UNKNOWN`] for a shipped helper without a manifest.
    pub capabilities: String,
    pub grant: GrantView,
    pub enabled: bool,
    pub state: State,
    /// What the last Start found out: the add-on answered or why not.
    pub check: Option<String>,
    /// The banner of a crash loop or a refusal (EXT-002), drawn above the row.
    pub banner: Option<Banner>,
    /// The Start button is offered: switched on and not started.
    pub can_start: bool,
    /// The Stop button is offered: it was started.
    pub can_stop: bool,
    /// The main views the add-on draws, as (registry key, title): a button opens each (EXT-090).
    pub views: Vec<(String, String)>,
    /// The registry key of the add-on's panel, when it has one (EXT-090).
    pub panel: Option<String>,
}

/// What the page lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// How add-ons come to this system, in words.
    pub intro: String,
    pub rows: Vec<Row>,
    /// The add-ons the open vault needs and cannot use (EXT-088).
    pub needs: Vec<Needs>,
}

/// What the capabilities of a manifest let an add-on do, in words.
pub fn capability_words(caps: &Capabilities) -> String {
    let all = [(caps.network, "reach the network"), (caps.oauth, "sign in through the browser (OAuth)"), (caps.programs, "start programs"), (caps.notify, "notify you"), (caps.archive, "archive notes"), (caps.compose, "write messages")];
    let words: Vec<&str> = all.iter().filter(|(on, _)| *on).map(|(_, w)| *w).collect();
    if words.is_empty() {
        "none: it cannot reach the network or start programs".to_string()
    } else {
        format!("may {}", words.join(", "))
    }
}

/// What a manifest lets an add-on do, in words: [`capability_words`] and what its `[storage]` adds (EXT-490).
pub fn permission_words(manifest: &Manifest) -> String {
    let words = capability_words(&manifest.capabilities);
    match &manifest.storage {
        Some(s) => format!("{words}; keeps files of its own on this computer (up to {}): {}", crate::data_usage::human_bytes(s.max_size), s.why),
        None => words,
    }
}

/// Why an add-on that is not here cannot be installed on this system (EXT-036, EXT-037, EXT-027).
fn why_not(kind: Kind) -> String {
    kind.refusal().map(str::to_string).unwrap_or_else(|| SHIPS_WITH_SHALE_WHY.to_string())
}

impl Page {
    /// The page for the add-ons of `app`, with `enabled` the switched-on ids of the settings and `vault` the open vault's settings
    /// (none: no vault is open).
    pub fn build(app: &AddonsApp, enabled: &[String], vault: Option<&VaultSettings>) -> Page {
        let kind = app.kind();
        let installed = app.installed();
        let rows = installed
            .iter()
            .map(|s| {
                let name = crate::addon_settings::addon_name(app.manifest(&s.id).and_then(|m| m.name).as_deref(), &s.id);
                let on = enabled.iter().any(|e| e == &s.id);
                let status = app.status(&s.id);
                let (view_keys, panel) = app.drawn(&s.id);
                let (state, shown) = match (&status, on) {
                    (_, false) => (State::Off, None),
                    (None, true) | (Some(Status::Stopped), true) => (State::Ready, None),
                    (Some(Status::Starting), true) => (State::Starting, None),
                    (Some(Status::Running), true) => (State::Running, None),
                    (Some(Status::Restarting { attempt }), true) => (State::Restarting(*attempt), None),
                    (Some(st @ Status::CrashLoop), true) => (State::CrashLoop, Some(st)),
                    (Some(st @ Status::Refused(_)), true) => (State::Refused, Some(st)),
                };
                Row {
                    id: s.id.clone(),
                    banner: shown.and_then(|st| banner(&name, st)),
                    check: app.check_of(&s.id).map(|c| c.text()),
                    name,
                    version: s.version.clone(),
                    source: if app.ships(&s.id) { Source::Ships } else { Source::Downloaded },
                    capabilities: app.manifest(&s.id).map(|m| permission_words(&m)).unwrap_or_else(|| CAPABILITIES_UNKNOWN.to_string()),
                    grant: GrantView::of(vault.map(|v| &v.addon_grants), &s.id),
                    enabled: on,
                    can_start: on && matches!(status, None | Some(Status::Stopped)),
                    can_stop: status.is_some(),
                    views: view_keys.iter().map(|k| (k.to_string(), format!("{} {}", title_of(&s.id), crate::extension::services::panels::kind_named(k.name()).title()))).collect(),
                    panel: panel.map(|k| k.to_string()),
                    state,
                }
            })
            .collect();
        let ids: Vec<String> = installed.into_iter().map(|s| s.id).collect();
        let required = vault.into_iter().flat_map(|v| v.requires.iter().map(String::as_str)).chain(app.missing_views.iter().map(String::as_str));
        let needs = needs(required, &ids, enabled, &why_not(kind));
        let intro = match kind.refusal() {
            None => SHIPS_WITH_SHALE.to_string(),
            Some(why) => why.to_string(),
        };
        Page { intro, rows, needs }
    }

    /// Every sentence the page says for this content, for the test that they all say "add-on" (EXT-039).
    #[cfg(test)]
    pub fn words(&self) -> Vec<String> {
        let mut out = vec![self.intro.clone(), NONE_LISTED.to_string()];
        out.extend([CAPABILITIES_UNKNOWN, START, STOP, REVOKE, ENABLE, RETRY].map(String::from));
        out.extend(self.needs.iter().map(Needs::text));
        for r in &self.rows {
            out.extend([r.name.clone(), r.source.text().to_string(), r.capabilities.clone(), r.grant.text(), r.state.text()]);
            out.extend(r.banner.iter().map(|b| b.text.clone()));
            out.extend(r.check.clone());
        }
        out
    }
}
