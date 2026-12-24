//! Edits of a diagram that could not be saved (EXT-367): the form they have in the recovery folder, and finding them again when the diagram is opened. The recovery folder is
//! not Shale's alone, so what is read from it is held to limits and every op is checked before it is offered.

use super::edit::Step;
use crate::vault::Stamp;
use serde::{Deserialize, Serialize};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::EditOp;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Added to the diagram's file name: the edits, and the bytes they start from when the recovery copy under the name itself is not them.
pub(super) const EDITS: &str = ".unsaved-edits.json";
pub(super) const BASE: &str = ".unsaved-base";
/// Beside a file of edits that were applied and written: it is not offered again.
const DONE: &str = ".applied";
const MAX_TEXT: u64 = 4 << 20;
const MAX_STEPS: usize = 2000;

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    /// The diagram file, and the fingerprint of the bytes the edits start from.
    file: String,
    base: String,
    edits: Vec<SavedStep>,
}

#[derive(Serialize, Deserialize)]
struct SavedStep {
    page: String,
    ops: Vec<EditOp>,
}

/// Edits found in the recovery folder for the diagram that is open.
pub(crate) struct Offer {
    pub(super) json: PathBuf,
    pub(super) base: Arc<[u8]>,
    pub(super) steps: Vec<Step>,
}

/// The name a file has in the JSON.
fn file_name(abs: &Path) -> String {
    crate::known_vaults::canonical(abs).to_string_lossy().into_owned()
}

pub(super) fn text<'a>(abs: &Path, base: &[u8], steps: impl Iterator<Item = &'a Step>) -> Vec<u8> {
    let edits = steps.map(|s| SavedStep { page: s.page.clone(), ops: s.ops.clone() }).collect();
    let saved = Saved { version: 1, file: file_name(abs), base: Stamp::of_bytes(base).token(), edits };
    serde_json::to_vec(&saved).unwrap_or_default()
}

/// The `n` of `<name> (n).json`; a first file is 1.
fn number(found: &str) -> u32 {
    found.strip_suffix(".json").and_then(|s| s.strip_suffix(')')).and_then(|s| s.rsplit_once(" (")).and_then(|(_, n)| n.parse().ok()).unwrap_or(1)
}

/// The newest edits kept for the file `abs` (`rel` in the vault) that can still be applied: the bytes they start from are those on disk (`disk`) or a copy beside them.
pub(super) fn find(recovery: &Path, rel: &Path, abs: &Path, disk: &[u8]) -> Option<Offer> {
    let rel = crate::recovery::safe_rel(rel);
    let name = rel.file_name()?.to_string_lossy().into_owned();
    let prefix = format!("{name}{}", EDITS.trim_end_matches(".json"));
    let mut days: Vec<PathBuf> = std::fs::read_dir(recovery).ok()?.flatten().map(|e| e.path()).collect();
    days.sort();
    for day in days.into_iter().rev() {
        let folder = rel.parent().map_or_else(|| day.clone(), |p| day.join(p));
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        let mut found: Vec<String> = entries.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with(&prefix) && n.ends_with(".json")).collect();
        found.sort_by_key(|n| std::cmp::Reverse(number(n)));
        for json in found.into_iter().map(|n| folder.join(n)) {
            if done(&json).exists() {
                continue;
            }
            if let Some(offer) = read(&json, &folder, &name, abs, disk) {
                return Some(offer);
            }
        }
    }
    None
}

fn read(json: &Path, folder: &Path, name: &str, abs: &Path, disk: &[u8]) -> Option<Offer> {
    let saved: Saved = serde_json::from_slice(&crate::limits::read_capped(json, MAX_TEXT).ok()?).ok()?;
    let usable = saved.version == 1 && saved.file == file_name(abs) && !saved.edits.is_empty() && saved.edits.len() <= MAX_STEPS;
    if !usable || saved.edits.iter().any(|s| s.ops.is_empty() || s.ops.iter().any(|o| o.validate().is_err())) {
        return None;
    }
    let base: Arc<[u8]> = if Stamp::of_bytes(disk).token() == saved.base { disk.into() } else { base_beside(folder, name, &saved.base)?.into() };
    let steps = saved.edits.into_iter().map(|s| Step { page: s.page, ops: s.ops }).collect();
    Some(Offer { json: json.to_path_buf(), base, steps })
}

/// The copy of the bytes with the fingerprint `token` among the recovery files of the diagram `name`.
fn base_beside(folder: &Path, name: &str, token: &str) -> Option<Vec<u8>> {
    let len: u64 = token.split_once('-')?.0.parse().ok()?;
    let stem = Path::new(name).file_stem()?.to_string_lossy().into_owned();
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&stem) && e.metadata().is_ok_and(|m| m.is_file() && m.len() == len))
        .filter_map(|e| crate::limits::read_capped(&e.path(), len).ok())
        .find(|b| Stamp::of_bytes(b).token() == token)
}

fn done(json: &Path) -> PathBuf {
    let mut name = json.as_os_str().to_os_string();
    name.push(DONE);
    name.into()
}

/// The edits of `json` are in the vault: they are not offered again. The file itself stays.
pub(in crate::app) fn mark_done(json: &Path) {
    // (when it cannot be made the edits are only offered once more)
    let _ = crate::fsutil::create_new(&done(json), b"");
}
