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

/// Why the site holds back the text of a file of the vault (SITE-106, SITE-003 to SITE-005, SITE-008, ADDON-036): it is hidden, debris, a conflict copy or a mail original, or a
/// private note that is not published links it (`private_files`). The one test that decides for a file that is copied and for one whose text is written into a page as a
/// code block; the extension is not part of it (`site_refusal` is about what a browser would run from the site's address, which a code block is not).
pub fn privacy_refusal(private_files: &std::collections::BTreeSet<std::path::PathBuf>, rel: &Path) -> Option<&'static str> {
    if !file_allowed(rel) {
        Some("it is a hidden file, a conflict copy, debris or a mail original")
    } else if private_files.contains(rel) {
        Some("a private note links it, or a note that cannot be read may link it")
    } else {
        None
    }
}

/// Why a web page or a picture is not copied to the site or pushed to a wiki although a note links it (SITE-096,
/// SEC-039): a web page or an SVG that carries script would run on the site's own address when it is opened there.
/// Every SVG is checked, a formula SVG that Shale itself drew too (`svg_check::refusal`).
pub fn active_content(abs: &Path) -> Option<&'static str> {
    let ext = abs.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" | "xhtml" | "xht" | "shtml" | "xml" | "xsl" | "xslt" | "svgz" | "js" | "mjs" | "cjs" | "wasm" | "swf" | "jar" => Some("a web page or a program is not copied to the site"),
        "svg" => match crate::fsutil::read(abs) {
            Ok(bytes) => super::svg_check::refusal(&bytes),
            Err(_) => Some("the picture cannot be read to check it"),
        },
        _ => None,
    }
}

/// A file named like a conflict copy (SYNC-008, NET-015), of any kind of file.
pub fn is_conflict_copy(rel: &Path) -> bool {
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
    crate::conflict::original_of(&name).is_some() || crate::conflict::original_of(&format!("{stem}.md")).is_some()
}
