//! Paste as Markdown (CLIP-056): the `text/html` of the clipboard goes through the allowlist and the converter of a
//! clip (CLIP-034 to CLIP-038) and the result is the text to insert. Nothing is fetched; the only pictures that are
//! kept are `data:` pictures, by the rules of the clip's pictures (CLIP-040 to CLIP-048).

use super::convert::to_markdown;
use super::import::{render_body, Cannot};
use super::{Action, Clip, Image, Scope, VERSION};
use std::path::Path;

/// A `data:image/…;base64,…` address as the picture the importer takes: its type and its base64 data.
fn data_image(src: &str) -> Option<Image> {
    let rest = src.strip_prefix("data:")?;
    let (head, data) = rest.split_once(',')?;
    let mime = head.strip_suffix(";base64")?;
    mime.starts_with("image/").then(|| Image { src: src.to_string(), mime: mime.to_string(), data: data.to_string() })
}

/// The Markdown for the HTML of a clipboard, with the `data:` pictures of it written below `root` (the vault) and
/// linked as embeds; every other picture stays a link. `now` is the time, seconds since 1970 (the media folder's
/// month).
pub fn paste_markdown(html: &str, root: &Path, now: i64) -> Result<String, Cannot> {
    // the pictures first: which addresses of the page are data pictures
    let mut found: Vec<Image> = Vec::new();
    to_markdown(html, &mut |src, _alt, _title, _size| {
        if !found.iter().any(|i| i.src == src) {
            found.extend(data_image(src));
        }
        String::new()
    });
    let clip = Clip { version: VERSION, action: Action::Save, scope: Scope::Selection, url: String::new(), title: String::new(), html: html.to_string(), skipped: false, images: found };
    // the pasted pictures are the person's own files: the media folder of the vault (EDIT-003, VAULT-053), not an addon
    let date = crate::time::civil_from_days(crate::time::utc_to_local(now).0);
    let media_dir = crate::media::MediaFolder::load(root).rel_dir(date);
    let (body, _images) = render_body(root, &clip, &media_dir)?;
    // a NUL of the page becomes U+FFFD: the paste is a note's text (#1487)
    Ok(crate::remote_text::replace_nul(body.trim()).into_owned())
}
