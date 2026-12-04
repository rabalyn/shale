//! Where an import may link an existing file (IMP-107) and how it writes the link (IMP-103).

use crate::media::MediaFolder;
use std::path::{Path, PathBuf};

/// The most bytes of `.shale/settings.json` and `.obsidian/app.json` that are read.
const READ_MAX: u64 = 1 << 20;

/// The folders an import may link into: the media folder of the vault (and the default `z_media/` that older
/// files lie in, VAULT-053) and the addons folder (ADDON-001). A file anywhere else is not linked (IMP-107).
pub(super) struct Reuse {
    media: MediaFolder,
    addons: PathBuf,
}

impl Reuse {
    pub(super) fn of(root: &Path) -> Reuse {
        let file = root.join(".shale").join(crate::vault_state::SETTINGS_FILE);
        let stored = crate::limits::read_capped(&file, READ_MAX).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(|v| v.get("addons_folder")?.as_str().map(str::to_string));
        let addons = stored.unwrap_or_else(|| crate::addons::DEFAULT_FOLDER.to_string());
        Reuse { media: MediaFolder::load(root), addons: addons.trim_matches('/').split('/').collect() }
    }

    /// Whether the vault-relative file `rel` lies below one of the folders.
    pub(super) fn allows(&self, rel: &Path) -> bool {
        let below = |dir: &Path| !dir.as_os_str().is_empty() && rel.starts_with(dir) && rel != dir;
        below(Path::new(&self.media.dir)) || below(Path::new(crate::media::folder::DEFAULT_DIR)) || below(&self.addons)
    }
}

/// How a link to a file is written: the form of the vault, which is Obsidian's setting "Use [[Wikilinks]]" when the
/// vault keeps one (`useMarkdownLinks` in `.obsidian/app.json`), else wikilinks, the form Shale writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkStyle {
    #[default]
    Wiki,
    Markdown,
}

impl LinkStyle {
    pub fn of(root: &Path) -> LinkStyle {
        let markdown = crate::limits::read_capped(&root.join(".obsidian").join("app.json"), READ_MAX).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(|v| v.get("useMarkdownLinks")?.as_bool());
        if markdown == Some(true) {
            LinkStyle::Markdown
        } else {
            LinkStyle::Wiki
        }
    }

    /// The link to the file `rel` with `display` as its text (IMP-103): `![[z_media/2026/11/report.pdf|Bericht Q4.pdf]]`
    /// or `![Bericht Q4.pdf](z_media/2026/11/report.pdf)`; an embed (`embed`) for a picture, sound or video and a
    /// plain link for any other file. `size` is the width of an embedded picture, in the wikilink's size syntax
    /// (EDIT-052); the Markdown form has none. The text is the file's own name as its source gave it, made harmless
    /// for a link; empty, the wikilink has no text and the Markdown link the file's name in the vault.
    pub fn link(self, rel: &Path, display: &str, embed: bool, size: Option<u32>) -> String {
        let path = crate::vault::rel_to_string(rel);
        let text = display_text(display);
        let bang = if embed { "!" } else { "" };
        match self {
            LinkStyle::Wiki => {
                let mut parts = vec![path];
                if !text.is_empty() {
                    parts.push(text);
                }
                if let (true, Some(width)) = (embed, size) {
                    parts.push(width.to_string());
                }
                format!("{bang}[[{}]]", parts.join("|"))
            }
            LinkStyle::Markdown => {
                let text = if text.is_empty() { rel.file_name().map(|n| display_text(&n.to_string_lossy())).unwrap_or_default() } else { text };
                // a path with a space or a bracket goes in angle brackets (VAULT-041)
                let target = path.replace('<', "%3C").replace('>', "%3E");
                if target.contains([' ', '(', ')']) {
                    format!("{bang}[{text}](<{target}>)")
                } else {
                    format!("{bang}[{text}]({target})")
                }
            }
        }
    }
}

/// A file name as the text of a link: no brackets, bars, `#` or `^` (they end or split a link), no control
/// character, one space between words.
pub(crate) fn display_text(name: &str) -> String {
    let words: String = name.chars().map(|c| if matches!(c, '[' | ']' | '|' | '#' | '^' | '\\') || c.is_control() { ' ' } else { c }).collect();
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}
