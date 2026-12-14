//! WebP pictures in the Word file (DOCX-025, #1123): older versions of Word cannot show WebP, so each embed of a
//! `.webp` file of the vault is written with a PNG made of it (`media::picture_file`, the conversion the LaTeX export
//! uses) in the work folder, which pandoc searches before the vault.

use crate::work_dir::WorkDir;
use std::collections::HashMap;
use std::path::{Component, Path};

/// Whether `target` names a WebP file.
fn is_webp(target: &str) -> bool {
    Path::new(target).extension().is_some_and(|e| e.eq_ignore_ascii_case("webp"))
}

/// The file `target` of the vault below `root`, when it is a path inside it (no root, no `..`, no link that leads out).
fn inside(root: &Path, target: &str) -> Option<std::path::PathBuf> {
    let rel = Path::new(target);
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let abs = root.join(rel);
    std::fs::canonicalize(&abs).ok()?.starts_with(std::fs::canonicalize(root).ok()?).then_some(abs)
}

/// The text with the target of each embed of a WebP picture of the vault written as the name of a PNG in `work`. A picture that
/// cannot be read stays as it is.
pub fn as_png(text: &str, root: &Path, work: &WorkDir) -> String {
    let mut out = text.to_string();
    let mut named: HashMap<String, Option<String>> = HashMap::new();
    // from the end, so that the ranges before stay right
    for link in crate::markdown::find_links(text).iter().rev().filter(|l| l.embed && is_webp(&l.target)) {
        if text.get(link.target_range.clone()) != Some(link.target.as_str()) {
            continue;
        }
        let n = named.len();
        let made = named.entry(link.target.clone()).or_insert_with_key(|target| {
            let (ext, bytes) = crate::media::picture_file::picture_file(&inside(root, target)?)?;
            let name = format!("shale-webp-{n}.{ext}");
            work.write(&name, &bytes).ok()?;
            Some(name)
        });
        if let Some(name) = made {
            out.replace_range(link.target_range.clone(), name.as_str());
        }
    }
    out
}

#[cfg(test)]
#[path = "webp_tests.rs"]
mod tests;
