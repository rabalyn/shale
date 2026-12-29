//! WebP pictures in the Word file (DOCX-025, #1123): older versions of Word cannot show WebP, so each embed of a
//! `.webp` file of the vault is written with a PNG made of it (`media::picture_file`, the conversion the LaTeX export
//! uses) in the work folder, which pandoc searches before the vault. A WebP of the vault that cannot be converted is a warning (DOCX-026).

use crate::work_dir::WorkDir;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Component, Path};
use std::sync::{Arc, Mutex};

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

/// The range of the destination of `link` in `text`: for a Markdown picture the written destination (percent-encoded, in `<…>`
/// or not, without the blanks around it), for a wiki embed the target as written. None when it is not what the link's target says.
fn destination(text: &str, link: &crate::markdown::LinkSpan) -> Option<Range<usize>> {
    let raw = text.get(link.target_range.clone())?;
    if link.markdown_style {
        let start = link.target_range.start + (raw.len() - raw.trim_start().len());
        return Some(start..start + raw.trim().len());
    }
    (raw == link.target).then(|| link.target_range.clone())
}

/// The text with the target of each embed of a WebP picture of the vault written as the name of a PNG in `work`. A picture that
/// is not in the vault stays as it is; one that is there but cannot be converted stays too, and `told` (the warnings of the
/// export, after `note`'s name) says so.
pub fn as_png(text: &str, root: &Path, work: &WorkDir, note: &str, told: &Arc<Mutex<Vec<String>>>) -> String {
    let mut out = text.to_string();
    let mut named: HashMap<String, Option<String>> = HashMap::new();
    let mut warnings: Vec<String> = Vec::new();
    let at = if note.is_empty() { String::new() } else { format!("{note}: ") };
    // from the end, so that the ranges before stay right
    for link in crate::markdown::find_links(text).iter().rev().filter(|l| l.embed && is_webp(&l.target)) {
        let Some(range) = destination(text, link) else { continue };
        let n = named.len();
        let made = named.entry(link.target.clone()).or_insert_with_key(|target| {
            let abs = inside(root, target)?;
            let name = crate::media::picture_file::picture_file(&abs).and_then(|(ext, bytes)| {
                let name = format!("shale-webp-{n}.{ext}");
                work.write(&name, &bytes).ok()?;
                Some(name)
            });
            if name.is_none() {
                warnings.push(format!("{at}“{target}” could not be converted to PNG for Word; it may not show there"));
            }
            name
        });
        if let Some(name) = made {
            out.replace_range(range, name.as_str());
        }
    }
    warnings.reverse();
    let mut all = told.lock().unwrap_or_else(|e| e.into_inner());
    for w in warnings {
        if !all.contains(&w) {
            all.push(w);
        }
    }
    out
}

#[cfg(test)]
#[path = "webp_tests.rs"]
mod tests;
