//! The web clipper's clip, its spool and its native host (CLIP-001 to CLIP-008, CLIP-011, CLIP-032, CLIP-072,
//! ADR-0036): the format a browser extension sends, the checks on it (the native host and the importer make
//! the same ones), the cleaned source address, the spool folder where a clip waits until Shale imports it,
//! and `shale --native-host`, the program the browser starts. Nothing here opens a socket or reads a page.

use serde::Deserialize;

mod convert;
mod host;
mod image;
pub mod import;
pub mod manifest;
mod paste;
mod setting;
mod spool;
mod target;
mod url;

pub use host::{requested, run};
pub use paste::paste_markdown;
pub use setting::{check_folder, ClipperConfig, ClipperVault, DEFAULT_FOLDER};
pub use spool::check_spool_file;
pub use spool::{receive, spool_dir};
#[cfg(test)]
pub use spool::{SpoolError, MAX_PENDING};
pub use target::import_target;
#[cfg(test)]
pub use target::{read as read_target, vault_id};
pub use url::clean_source_url;

#[cfg(test)]
mod clip_tests;
#[cfg(test)]
mod convert_tests;
#[cfg(test)]
mod extension_tests;
#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod manifest_tests;
#[cfg(test)]
mod paste_tests;
#[cfg(test)]
mod setting_tests;

/// The clip format version this Shale reads (CLIP-003).
pub const VERSION: u64 = 1;

/// The most a message may hold: the limit of native messaging (CLIP-003).
pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;

/// What the person did in the browser (CLIP-072).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// **Save to vault**: the setting "Show the Import dialog" decides (CLIP-071). Also what a file without the
    /// field means.
    #[default]
    Save,
    /// **Save to Shale with Import dialog**: the dialog always opens.
    Dialog,
}

/// What was clipped.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Page,
    Selection,
}

/// One image of the clip, its bytes as base64 (CLIP-040).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Image {
    /// The address the image has on the page, which the note keeps when the image stays a link.
    pub src: String,
    /// The type the browser reported.
    pub mime: String,
    pub data: String,
}

/// A clip as the extension sends it: JSON with a known `version`, and no field this format does not have.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub version: u64,
    #[serde(default)]
    pub action: Action,
    pub scope: Scope,
    /// The page address; [`parse`] has already cleaned it (CLIP-032).
    pub url: String,
    pub title: String,
    /// The allowlisted HTML of the page or the selection (CLIP-024); Shale filters it again (CLIP-034).
    pub html: String,
    /// Content was left out: a cross-origin frame, a canvas or a closed shadow root (CLIP-031).
    #[serde(default)]
    pub skipped: bool,
    #[serde(default)]
    pub images: Vec<Image>,
}

/// Why a message is not one the clipper takes.
#[derive(Debug, PartialEq, Eq)]
pub enum Reject {
    TooLarge,
    NotJson,
    /// The `version` field is missing, not a number or not [`VERSION`].
    Version,
    /// Valid JSON, but not the clip format (a missing or unknown field, a wrong type, an unknown `action`).
    Shape(String),
}

impl std::fmt::Display for Reject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reject::TooLarge => write!(f, "message too large"),
            Reject::NotJson => write!(f, "not JSON"),
            Reject::Version => write!(f, "unknown clip version"),
            Reject::Shape(why) => write!(f, "not a message of the clipper: {why}"),
        }
    }
}

/// What a message of the browser is. A clip has no `type`; the two others have one (CLIP-060, CLIP-062).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Clip(Clip),
    /// The settings page or the popup asks for the clip target and the known vaults (CLIP-060). It is answered
    /// and never stored.
    Hello,
    /// A request to change the clip target (CLIP-062): `vault` (an id of `hello`), `folder` and the revision the
    /// extension saw last. Stored like a clip; Shale checks and applies it.
    SetTarget(SetTarget),
}

/// The request of the browser to change the clip target (CLIP-062), as the host stored it (CLIP-075).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetTarget {
    /// The id of a vault of the `hello` reply.
    pub vault: String,
    /// The folder as typed; Shale checks it (CLIP-063).
    pub folder: String,
    /// The revision the browser saw last.
    pub rev: u64,
}

/// The longest vault id and folder a `set_target` may carry; Shale checks the folder itself (VAULT-018).
const MAX_VAULT_ID: usize = 128;
const MAX_FOLDER: usize = 1024;

fn shape(why: impl Into<String>) -> Reject {
    Reject::Shape(why.into())
}

/// The fields of an object, and an error for one that is not in `allowed` (no field the format does not have).
fn only_fields<'a>(value: &'a serde_json::Value, allowed: &[&str]) -> Result<&'a serde_json::Map<String, serde_json::Value>, Reject> {
    let object = value.as_object().ok_or_else(|| shape("not an object"))?;
    match object.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(extra) => Err(shape(format!("unknown field `{extra}`"))),
        None => Ok(object),
    }
}

fn set_target_shape(value: &serde_json::Value) -> Result<SetTarget, Reject> {
    let object = only_fields(value, &["version", "type", "vault", "folder", "rev"])?;
    let text = |key: &str, max: usize, may_be_empty: bool| match object.get(key).and_then(serde_json::Value::as_str) {
        Some(s) if s.len() <= max && (may_be_empty || !s.is_empty()) => Ok(s.to_string()),
        Some(_) => Err(shape(format!("`{key}` is empty or too long"))),
        None => Err(shape(format!("`{key}` is missing or not text"))),
    };
    let vault = text("vault", MAX_VAULT_ID, false)?;
    let folder = text("folder", MAX_FOLDER, true)?;
    match object.get("rev").and_then(serde_json::Value::as_u64) {
        Some(rev) => Ok(SetTarget { vault, folder, rev }),
        None => Err(shape("`rev` is missing or not a number")),
    }
}

/// Check a message (CLIP-003): at most [`MAX_MESSAGE`] bytes, JSON, a known `version`, and the format of a clip
/// (the source address is cleaned, CLIP-032), of a `hello` or of a `set_target`. The host calls it on what the
/// browser sent, the importer on every spool file again (CLIP-011).
pub fn parse_message(bytes: &[u8]) -> Result<Message, Reject> {
    if bytes.len() > MAX_MESSAGE {
        return Err(Reject::TooLarge);
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Reject::NotJson)?;
    if value.get("version").and_then(serde_json::Value::as_u64) != Some(VERSION) {
        return Err(Reject::Version);
    }
    match value.get("type") {
        None => {
            let mut clip: Clip = serde_json::from_value(value).map_err(|e| shape(e.to_string()))?;
            clip.url = clean_source_url(&clip.url);
            Ok(Message::Clip(clip))
        }
        Some(serde_json::Value::String(kind)) if kind == "hello" => only_fields(&value, &["version", "type"]).map(|_| Message::Hello),
        Some(serde_json::Value::String(kind)) if kind == "set_target" => set_target_shape(&value).map(Message::SetTarget),
        Some(_) => Err(shape("unknown message type")),
    }
}
