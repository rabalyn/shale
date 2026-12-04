//! Which files of a vault may leave it (SITE-003 to SITE-005, SITE-008, SITE-096), shared by the
//! site export and the XWiki export (EXT-072, #1044): the core decides, so neither add-on uses the other.

use std::path::Path;

/// Whether a file of the vault may be written to the site (SITE-003…SITE-005, SITE-008): not a
/// hidden file or folder, not a conflict copy, not temp or sync debris, not a mail original.
pub fn file_allowed(rel: &Path) -> bool {
    let hidden = rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
    let name = rel.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let debris = [".part", ".tmp", ".eml", ".ics"].iter().any(|e| name.ends_with(e));
    !hidden && !debris && !is_conflict_copy(rel)
}

/// Why a file of the vault is not copied to the site although a note links it (SITE-096): a web page or a picture
/// that carries a script would run on the site's own address when it is opened there. A formula SVG that Shale
/// itself drew is not looked at.
pub fn active_content(abs: &Path, formula: bool) -> Option<&'static str> {
    let ext = abs.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" | "xhtml" | "xht" | "shtml" => Some("a web page is not copied to the site"),
        "svg" if !formula => {
            let bytes = crate::fsutil::read(abs).ok()?;
            let lower = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
            let scripted = ["<script", "javascript:", "<foreignobject", "<iframe", "<embed", "<object", "<animate", "<set "].iter().any(|p| lower.contains(p)) || has_event_attribute(&lower);
            scripted.then_some("the picture holds script or embedded pages")
        }
        _ => None,
    }
}

/// Whether a lower-cased markup has an attribute that starts with `on` (`onload=`, `onclick =`).
fn has_event_attribute(lower: &str) -> bool {
    let b = lower.as_bytes();
    lower.match_indices("on").any(|(i, _)| {
        let before = i > 0 && (b[i - 1].is_ascii_whitespace() || matches!(b[i - 1], b'"' | b'\''));
        let name_end = lower[i..].find(|c: char| !c.is_ascii_alphabetic()).map_or(lower.len(), |n| i + n);
        before && name_end > i + 2 && lower[name_end..].trim_start().starts_with('=')
    })
}

/// A file named like a conflict copy (SYNC-008, NET-015), of any kind of file.
pub fn is_conflict_copy(rel: &Path) -> bool {
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
    crate::conflict::original_of(&name).is_some() || crate::conflict::original_of(&format!("{stem}.md")).is_some()
}
