//! The web clipper's clip and its spool (CLIP-003 to CLIP-006, CLIP-011, CLIP-032, CLIP-072, ADR-0036): the
//! format a browser extension sends, the checks on it (the native host and the importer make the same ones),
//! the cleaned source address, and the spool folder where a clip waits until Shale imports it. Nothing here
//! opens a socket or reads a page.
//!
//! This module is compiled for tests only until the native host (#613) and the importer (#615) call it: an
//! app build would flag all of it as dead code (DEV-002).

use serde::Deserialize;

mod spool;
mod url;

pub use spool::{check_clip_file, spool_dir, store, SpoolError, MAX_PENDING};
pub use url::clean_source_url;

#[cfg(test)]
mod clip_tests;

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

/// Why a message is not a clip.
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
            Reject::Shape(why) => write!(f, "not a clip: {why}"),
        }
    }
}

/// Check a message and read the clip in it (CLIP-003): at most [`MAX_MESSAGE`] bytes, JSON, a known `version`,
/// the clip format. The source address is cleaned (CLIP-032). The host calls it on what the browser sent, the
/// importer on every spool file again (CLIP-011).
pub fn parse(bytes: &[u8]) -> Result<Clip, Reject> {
    if bytes.len() > MAX_MESSAGE {
        return Err(Reject::TooLarge);
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Reject::NotJson)?;
    if value.get("version").and_then(serde_json::Value::as_u64) != Some(VERSION) {
        return Err(Reject::Version);
    }
    let mut clip: Clip = serde_json::from_value(value).map_err(|e| Reject::Shape(e.to_string()))?;
    clip.url = clean_source_url(&clip.url);
    Ok(clip)
}
