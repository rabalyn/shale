//! Edits of a diagram that could not be saved (EXT-367): the form they have in the recovery folder, and finding them again when the diagram is opened. The recovery folder is
//! not Shale's alone, so what is read from it is held to limits and every op is checked before it is offered.

use super::edit::{Step, Typing};
use crate::vault::Stamp;
use serde::{Deserialize, Serialize};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::EditOp;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Added to the diagram's file name: the edits, and the bytes they start from when the recovery copy under the name itself is not them.
pub(super) const EDITS: &str = ".unsaved-edits.json";
pub(super) const BASE: &str = ".unsaved-base";
/// Texts too long to be among the edits, as plain text.
pub(in crate::app) const LONG_TEXT: &str = ".unsaved-text.txt";
/// The longest text that is kept with the edits, and so shown again.
pub(super) const MAX_HELD_TEXT: usize = 256 << 10;
const MAX_HELD_TEXTS: usize = 64;
/// Beside a file of edits that were applied and written: it is not offered again.
const DONE: &str = ".applied";
const MAX_TEXT: u64 = 4 << 20;
const MAX_STEPS: usize = 2000;
/// How far the whole recovery folder is looked through for the edits of a file that has another name by now: entries seen, and files of edits read.
const MAX_ENTRIES: usize = 20_000;
const MAX_CANDIDATES: usize = 64;

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    /// The diagram file, and the fingerprint of the bytes the edits start from.
    file: String,
    base: String,
    edits: Vec<SavedStep>,
    /// Texts that are in no edit: they are shown in the field again, never applied by themselves when the add-on refused them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    texts: Vec<SavedText>,
    /// How many texts are in the file beside this one.
    #[serde(default)]
    long_texts: usize,
}

#[derive(Serialize, Deserialize)]
struct SavedText {
    page: String,
    id: String,
    text: String,
    refused: Option<String>,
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
    /// The steps from the first one that cannot be applied on, and why it cannot.
    pub(super) rest: Vec<Step>,
    pub(super) why: String,
    pub(super) texts: Vec<Typing>,
    pub(super) long_texts: usize,
    /// The file the edits were made in, when it is not the one that is open: that one is gone, and this one holds its bytes.
    pub(super) was: Option<PathBuf>,
    /// The folder of `was` is not there either: the file may be on a drive that is not connected.
    pub(super) away: bool,
}

/// The name a file has in the JSON.
fn file_name(abs: &Path) -> String {
    crate::known_vaults::canonical(abs).to_string_lossy().into_owned()
}

pub(super) fn text<'a>(abs: &Path, base: &[u8], steps: impl Iterator<Item = &'a Step>, texts: &[Typing], long_texts: usize) -> Vec<u8> {
    let edits = steps.map(|s| SavedStep { page: s.page.clone(), ops: s.ops.clone() }).collect();
    let texts = texts.iter().map(|t| SavedText { page: t.page.clone(), id: t.id.clone(), text: t.text.clone(), refused: t.refused.clone() }).collect();
    let saved = Saved { version: 1, file: file_name(abs), base: Stamp::of_bytes(base).token(), edits, texts, long_texts };
    serde_json::to_vec(&saved).unwrap_or_default()
}

/// The `n` of `<name> (n).json`; a first file is 1.
fn number(found: &str) -> u32 {
    found.strip_suffix(".json").and_then(|s| s.strip_suffix(')')).and_then(|s| s.rsplit_once(" (")).and_then(|(_, n)| n.parse().ok()).unwrap_or(1)
}

/// What the recovery folder has for the diagram that is open.
pub(crate) enum Found {
    Offer(Offer),
    /// Edits that are too large or too many to be offered: where they are.
    Kept(PathBuf),
}

/// The newest edits kept for the file `abs` (`rel` in the vault) that can still be applied: the bytes they start from are those on disk (`disk`) or a copy beside them. Edits that cannot
/// be offered are named. Without edits of this name, those of a file that is gone and started from these bytes are looked for (the file was renamed).
pub(super) fn find(recovery: &Path, rel: &Path, abs: &Path, disk: &[u8]) -> Option<Found> {
    let rel = crate::recovery::safe_rel(rel);
    let name = rel.file_name()?.to_string_lossy().into_owned();
    let prefix = format!("{name}{}", EDITS.trim_end_matches(".json"));
    let mut days: Vec<PathBuf> = std::fs::read_dir(recovery).ok()?.flatten().map(|e| e.path()).collect();
    days.sort();
    let mut kept = None;
    for day in days.into_iter().rev() {
        let folder = rel.parent().map_or_else(|| day.clone(), |p| day.join(p));
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        let mut found: Vec<String> = entries.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with(&prefix) && n.ends_with(".json")).collect();
        found.sort_by_key(|n| std::cmp::Reverse(number(n)));
        for json in found.into_iter().map(|n| folder.join(n)) {
            if done(&json).exists() {
                continue;
            }
            match read(&json) {
                Read::Saved(saved) if saved.file == file_name(abs) => match offer(saved, &json, &folder, &name, disk) {
                    Some(offer) => return Some(offer),
                    None => kept = kept.or(Some(json)),
                },
                Read::TooLarge => kept = kept.or(Some(json)),
                _ => {}
            }
        }
    }
    renamed(recovery, disk).or(kept.map(Found::Kept))
}

/// Edits, under any name, that start from the bytes `disk` and belong to a file that is not there any more.
fn renamed(recovery: &Path, disk: &[u8]) -> Option<Found> {
    let token = Stamp::of_bytes(disk).token();
    let marker = EDITS.trim_end_matches(".json");
    let (mut folders, mut seen, mut candidates) = (vec![recovery.to_path_buf()], 0, Vec::new());
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten().take(MAX_ENTRIES - seen) {
            seen += 1;
            let is_edits = entry.file_name().to_str().is_some_and(|n| n.contains(marker) && n.ends_with(".json"));
            match entry.file_type() {
                Ok(t) if t.is_dir() => folders.push(entry.path()),
                Ok(t) if t.is_file() && is_edits => candidates.push(entry.path()),
                _ => {}
            }
        }
    }
    // (the newest day first)
    candidates.sort();
    for json in candidates.iter().rev().take(MAX_CANDIDATES) {
        let Read::Saved(saved) = read(json) else { continue };
        let was = PathBuf::from(&saved.file);
        if saved.base == token && !was.exists() && !done(json).exists() {
            // (a folder that is not there says nothing about the file: its drive may only not be connected)
            let away = !was.parent().is_some_and(Path::is_dir);
            let (folder, name) = (json.parent()?, was.file_name()?.to_string_lossy().into_owned());
            return match offer(saved, json, folder, &name, disk) {
                Some(Found::Offer(found)) => Some(Found::Offer(Offer { was: Some(was), away, ..found })),
                other => other,
            };
        }
    }
    None
}

enum Read {
    Saved(Saved),
    /// More text than is read.
    TooLarge,
    Unusable,
}

fn read(json: &Path) -> Read {
    let Ok(text) = crate::limits::read_capped(json, MAX_TEXT) else {
        return if std::fs::metadata(json).is_ok_and(|m| m.len() > MAX_TEXT) { Read::TooLarge } else { Read::Unusable };
    };
    serde_json::from_slice::<Saved>(&text).ok().filter(|s| s.version == 1).map_or(Read::Unusable, Read::Saved)
}

/// The edits of `saved` when something of them can be applied or shown: the steps up to the first that cannot be, and the rest apart; `Kept` when there are too many of them.
fn offer(saved: Saved, json: &Path, folder: &Path, name: &str, disk: &[u8]) -> Option<Found> {
    if saved.edits.len() > MAX_STEPS || saved.texts.len() > MAX_HELD_TEXTS {
        return Some(Found::Kept(json.to_path_buf()));
    }
    if saved.edits.is_empty() && saved.texts.is_empty() && saved.long_texts == 0 {
        return None;
    }
    let base: Arc<[u8]> = if Stamp::of_bytes(disk).token() == saved.base { disk.into() } else { base_beside(folder, name, &saved.base)?.into() };
    let mut steps: Vec<Step> = saved.edits.into_iter().map(|s| Step { page: s.page, ops: s.ops }).collect();
    let bad = steps.iter().enumerate().find_map(|(at, s)| if s.ops.is_empty() { Some((at, String::new())) } else { s.ops.iter().find_map(|o| o.validate().err()).map(|e| (at, e.to_string())) });
    let (rest, why) = bad.map_or_else(|| (Vec::new(), String::new()), |(at, why)| (steps.split_off(at), why));
    let texts = saved.texts.into_iter().map(|t| Typing { page: t.page, id: t.id, original: None, text: t.text, refused: t.refused }).collect();
    Some(Found::Offer(Offer { json: json.to_path_buf(), base, steps, rest, why, texts, long_texts: saved.long_texts, was: None, away: false }))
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

#[cfg(test)]
mod tests {
    use super::*;
    use shale_source_protocol::EditOp;
    use test_dir::TestDir;

    // spec: EXT-367
    #[test]
    fn ext_367_the_offer_ends_before_the_first_step_that_is_not_valid_and_keeps_the_rest_apart() {
        let recovery = TestDir::new("diagram-recover-split");
        let disk = b"boxes\na 1 1\n";
        let step = |ops| Step { page: "p1".into(), ops };
        let good = || step(vec![EditOp::Move { ids: vec!["a".into()], dx: 1.0, dy: 0.0 }]);
        let steps = [good(), step(vec![]), good()];
        let folder = recovery.join("day");
        std::fs::create_dir_all(&folder).unwrap();
        let abs = recovery.join("Plan.boxes");
        std::fs::write(folder.join(format!("Plan.boxes{EDITS}")), text(&abs, disk, steps.iter(), &[], 0)).unwrap();
        let Some(Found::Offer(offer)) = find(&recovery, Path::new("Plan.boxes"), &abs, disk) else { panic!("offered") };
        // break: `steps.split_off(at)` in `offer`
        assert_eq!((offer.steps.len(), offer.rest.len()), (1, 2));
    }
}
