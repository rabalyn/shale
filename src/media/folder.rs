//! The media folder of a vault (VAULT-053, CFG-091, OPEN-004, #924): where Shale puts the files it saves
//! for a note (a pasted picture, a dropped or imported file, a mail attachment, a formula SVG, the files
//! of a saved chat, a clip's pictures), and whether it makes year and month folders below it.
//!
//! The setting is `media` in the vault's `.shale/settings.json`: `{"folder": "z_media", "dated": true}`,
//! which is also what a vault without the key has. Every writer asks [`MediaFolder::load`] for it; a value that
//! [`check`] refuses (a hand-made edit) is read as the default, so nothing is ever written outside the vault.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The folder of a vault that has not chosen another (VAULT-053).
pub const DEFAULT_DIR: &str = "z_media";

/// The most bytes of `.shale/settings.json` and `.obsidian/app.json` that are read for the media folder.
const READ_MAX: u64 = 1 << 20;
/// The longest media folder path, in bytes.
const PATH_MAX: usize = 200;

/// The media folder setting of a vault.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct MediaFolder {
    /// The vault-relative folder, `/` between its parts, no `/` at either end (see [`check`]).
    #[serde(rename = "folder")]
    pub dir: String,
    /// True: the files go to `<folder>/<YYYY>/<MM>/` of the month of the date (the default); false: to `<folder>/`.
    pub dated: bool,
}

impl Default for MediaFolder {
    fn default() -> Self {
        MediaFolder { dir: DEFAULT_DIR.into(), dated: true }
    }
}

impl MediaFolder {
    /// True while nothing differs from the default (the key is then left out of the file).
    pub fn is_default(&self) -> bool {
        *self == MediaFolder::default()
    }

    /// The setting as it is used: this one when [`check`] accepts its folder, else the default (a hand-edited file
    /// must not send a write out of the vault).
    pub fn effective(&self) -> MediaFolder {
        match check(&self.dir) {
            Ok(dir) => MediaFolder { dir, dated: self.dated },
            Err(_) => MediaFolder::default(),
        }
    }

    /// The media folder of the vault at `root`, read from its `.shale/settings.json` (bounded, parsed as JSON); the
    /// default when the file or the key is not there or is no good.
    pub fn load(root: &Path) -> MediaFolder {
        let Ok(bytes) = crate::limits::read_capped(&root.join(".shale").join("settings.json"), READ_MAX) else { return MediaFolder::default() };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return MediaFolder::default() };
        value.get("media").and_then(|m| serde_json::from_value::<MediaFolder>(m.clone()).ok()).map_or_else(MediaFolder::default, |m| m.effective())
    }

    /// The folder a file of `date` goes to: `z_media/2026/11` when dated, else `z_media` (VAULT-053).
    pub fn rel_dir(&self, date: (i32, u32, u32)) -> PathBuf {
        let folder = PathBuf::from(&self.dir);
        if self.dated {
            folder.join(format!("{:04}", date.0)).join(format!("{:02}", date.1))
        } else {
            folder
        }
    }

    /// True when `rel`, a vault path, is below the media folder or below the default folder: a file that Shale saved
    /// before the folder was changed is still a media file (VAULT-053: a change moves nothing).
    pub fn holds(&self, rel: &Path) -> bool {
        rel.starts_with(&self.dir) || rel.starts_with(DEFAULT_DIR)
    }

    /// [`MediaFolder::holds`] for something strictly below a media folder: not that folder itself.
    pub fn holds_below(&self, rel: &Path) -> bool {
        self.holds(rel) && rel != Path::new(&self.dir) && rel != Path::new(DEFAULT_DIR)
    }

    /// The vault path `target` (a link target, `/` between its parts) when it names a file below a media folder
    /// ([`MediaFolder::holds`]), with no `..` and no empty part.
    pub fn holds_link(&self, target: &str) -> bool {
        let ok = |dir: &str| target.len() > dir.len() + 1 && target.starts_with(dir) && target.as_bytes()[dir.len()] == b'/';
        (ok(&self.dir) || ok(DEFAULT_DIR)) && !target.split('/').any(|p| p == ".." || p.is_empty())
    }
}

/// A folder the person typed, made ready for the setting, or why it is refused (VAULT-053): a path inside the vault,
/// parts separated by `/` (a trailing `/` is dropped), no `..` or `.`, no empty part, no part that starts with a dot
/// (`.shale`, `.git`, `.obsidian`, `.trash`: hidden folders are not part of the vault), and every part a name that
/// works on Windows (DEV-049: no `< > : " | ? *`, no control character, no trailing space or dot, no device name such
/// as `CON`).
pub fn check(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let typed = typed.trim_end_matches('/');
    if typed.is_empty() {
        return Err("Name a folder of the vault".into());
    }
    if typed.contains('\\') {
        return Err("Use / between the parts of the folder, not \\".into());
    }
    if typed.starts_with('/') || Path::new(typed).is_absolute() {
        return Err("The folder is a path inside the vault, not an absolute one".into());
    }
    if typed.len() > PATH_MAX {
        return Err(format!("The path is longer than {PATH_MAX} bytes"));
    }
    for part in typed.split('/') {
        if part.is_empty() {
            return Err("The path has an empty part (two / in a row)".into());
        }
        if part == "." || part == ".." {
            return Err("The path may not have . or .. in it".into());
        }
        if part.starts_with('.') {
            return Err(format!("`{part}` starts with a dot: hidden folders (such as .shale) are not part of the vault"));
        }
        if part != part.trim() {
            return Err(format!("`{part}` starts or ends with a space"));
        }
        let problems = crate::fsutil::portable_problems(part, crate::fsutil::MADE_NAME_MAX);
        if let Some(first) = problems.first() {
            return Err(format!("`{part}`: {first}"));
        }
    }
    Ok(typed.to_string())
}

/// What Obsidian's own attachment folder maps to in Shale (VAULT-054).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObsidianSuggestion {
    /// The folder, ready for the setting.
    pub folder: String,
}

/// The attachment folder of the Obsidian vault at `root`, when `.obsidian/app.json` (read up to 1 MB and parsed as
/// JSON, nothing else is looked at) has an `attachmentFolderPath` that Shale's setting can say (VAULT-054):
/// - a plain vault folder (`Attachments`, `assets/img`, a trailing `/` dropped) is offered, undated (Obsidian has no
///   year and month folders);
/// - `/` (the vault root), `.` and `./` (the folder of the note) and `./sub` (a subfolder of the note's folder) are not:
///   Shale has one folder for the vault, not one per note, and the vault root as media folder would make every file
///   media; nothing is offered;
/// - a value that [`check`] refuses is not offered;
/// - no file, no JSON, no key or no string: nothing.
pub fn obsidian_suggestion(root: &Path) -> Option<ObsidianSuggestion> {
    let bytes = crate::limits::read_capped(&root.join(".obsidian").join("app.json"), READ_MAX).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let path = value.get("attachmentFolderPath")?.as_str()?.trim();
    if path == "/" || path == "." || path.starts_with("./") || path.starts_with("../") {
        return None;
    }
    check(path).ok().map(|folder| ObsidianSuggestion { folder })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault_with(tag: &str, files: &[(&str, &str)]) -> test_dir::TestDir {
        let d = test_dir::TestDir::new(tag);
        for (name, text) in files {
            let p = d.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        d
    }

    // spec: VAULT-053
    #[test]
    fn vault_050_the_default_is_z_media_dated() {
        let m = MediaFolder::default();
        assert_eq!((m.dir.as_str(), m.dated), ("z_media", true));
        assert_eq!(m.rel_dir((2026, 11, 5)), Path::new("z_media").join("2026").join("11"));
        let d = vault_with("media-folder-none", &[]);
        assert_eq!(MediaFolder::load(&d), MediaFolder::default(), "no settings file");
    }

    // spec: VAULT-053
    #[test]
    fn vault_050_a_chosen_folder_dated_or_not_is_read_from_the_settings() {
        let d = vault_with("media-folder-load", &[(".shale/settings.json", r#"{"version": 1, "media": {"folder": "Attachments/pics", "dated": false}}"#)]);
        let m = MediaFolder::load(&d);
        assert_eq!((m.dir.as_str(), m.dated), ("Attachments/pics", false));
        assert_eq!(m.rel_dir((2026, 11, 5)), Path::new("Attachments").join("pics"));
        let d = vault_with("media-folder-dated", &[(".shale/settings.json", r#"{"media": {"folder": "Files/"}}"#)]);
        let m = MediaFolder::load(&d);
        assert_eq!((m.dir.as_str(), m.dated), ("Files", true), "dated is the default, a trailing / is dropped");
        assert_eq!(m.rel_dir((2026, 1, 5)), Path::new("Files").join("2026").join("01"));
    }

    // spec: VAULT-053
    #[test]
    fn vault_050_a_bad_value_in_the_file_is_read_as_the_default() {
        for text in [r#"{"media": {"folder": "../out"}}"#, r#"{"media": {"folder": ".shale"}}"#, r#"{"media": "x"}"#, "not json", r#"{"media": {"folder": ""}}"#] {
            let d = vault_with("media-folder-bad", &[(".shale/settings.json", text)]);
            assert_eq!(MediaFolder::load(&d), MediaFolder::default(), "{text}");
        }
    }

    // spec: VAULT-053
    #[test]
    fn vault_050_a_settings_file_over_the_limit_is_not_read() {
        let big = format!(r#"{{"media": {{"folder": "Pics"}}, "pad": "{}"}}"#, "x".repeat(2 << 20));
        let d = vault_with("media-folder-big", &[(".shale/settings.json", &big)]);
        assert_eq!(MediaFolder::load(&d), MediaFolder::default());
    }

    // spec: VAULT-053
    #[test]
    fn vault_050_check_accepts_a_vault_folder() {
        assert_eq!(check("Attachments"), Ok("Attachments".into()));
        assert_eq!(check("  assets/img/ "), Ok("assets/img".into()));
        assert_eq!(check("Bilder und Töne"), Ok("Bilder und Töne".into()));
        assert_eq!(check("z_media"), Ok("z_media".into()));
    }

    // spec: VAULT-053, DEV-049
    #[test]
    fn vault_050_check_refuses_what_leaves_the_vault_or_hides_or_breaks_on_windows() {
        for bad in [
            "",
            "  ",
            "/",
            "/abs",
            "C:/x",
            "C:\\x",
            "a\\b",
            "..",
            "../x",
            "a/../b",
            "a/./b",
            "./a",
            "a//b",
            ".shale",
            ".shale/media",
            "a/.git",
            ".obsidian",
            ".trash",
            "a/ b",
            "a /b",
            "con",
            "a/NUL",
            "com1.txt",
            "a:b",
            "a*b",
            "a?b",
            "a\"b",
            "a<b",
            "a|b",
            "a.",
            "a/b.",
            "tab\tx",
        ] {
            assert!(check(bad).is_err(), "{bad:?} is refused");
        }
        assert!(check(&"a".repeat(201)).is_err(), "too long");
        assert!(check(&format!("a/{}", "b".repeat(128))).is_err(), "a part is longer than a made name");
    }

    // spec: VAULT-053
    #[test]
    fn vault_050_holds_the_chosen_and_the_old_default_folder() {
        let m = MediaFolder { dir: "Pics".into(), dated: false };
        assert!(m.holds(Path::new("Pics/a.png")) && m.holds(Path::new("z_media/2026/11/a.png")));
        assert!(m.holds(Path::new("Pics")) && !m.holds_below(Path::new("Pics")) && !m.holds_below(Path::new("z_media")) && m.holds_below(Path::new("Pics/a")));
        assert!(!m.holds(Path::new("Notes/a.png")) && !m.holds(Path::new("Pictures/a.png")), "a part is compared whole");
        assert!(m.holds_link("Pics/a.png") && m.holds_link("z_media/a.png"));
        assert!(!m.holds_link("Pics") && !m.holds_link("Pics/") && !m.holds_link("Pics/../x") && !m.holds_link("Pics//x") && !m.holds_link("Pictures/x"));
    }

    // spec: VAULT-054
    #[test]
    fn vault_051_a_plain_obsidian_attachment_folder_is_suggested_undated() {
        let d = vault_with("media-folder-obs", &[(".obsidian/app.json", r#"{"attachmentFolderPath": "Attachments/"}"#)]);
        assert_eq!(obsidian_suggestion(&d), Some(ObsidianSuggestion { folder: "Attachments".into() }));
        let d = vault_with("media-folder-obs2", &[(".obsidian/app.json", r#"{"alwaysUpdateLinks": true, "attachmentFolderPath": "assets/img"}"#)]);
        assert_eq!(obsidian_suggestion(&d).map(|s| s.folder), Some("assets/img".into()));
    }

    // spec: VAULT-054
    #[test]
    fn vault_051_the_special_values_of_obsidian_are_not_suggested() {
        for value in ["/", ".", "./", "./sub", "./sub/", "../x", "", "   "] {
            let d = vault_with("media-folder-obs-special", &[(".obsidian/app.json", &format!(r#"{{"attachmentFolderPath": "{value}"}}"#))]);
            assert_eq!(obsidian_suggestion(&d), None, "{value:?}");
        }
    }

    // spec: VAULT-054
    #[test]
    fn vault_051_nothing_is_suggested_without_a_usable_file() {
        let none = vault_with("media-folder-obs-none", &[]);
        assert_eq!(obsidian_suggestion(&none), None, "no .obsidian");
        for text in ["{}", "not json", r#"{"attachmentFolderPath": 5}"#, r#"{"attachmentFolderPath": ".shale"}"#, r#"{"attachmentFolderPath": "a:b"}"#, "[]"] {
            let d = vault_with("media-folder-obs-bad", &[(".obsidian/app.json", text)]);
            assert_eq!(obsidian_suggestion(&d), None, "{text}");
        }
        let big = format!(r#"{{"attachmentFolderPath": "Pics", "pad": "{}"}}"#, "x".repeat(2 << 20));
        let d = vault_with("media-folder-obs-big", &[(".obsidian/app.json", &big)]);
        assert_eq!(obsidian_suggestion(&d), None, "a file over the limit is not read");
    }
}
