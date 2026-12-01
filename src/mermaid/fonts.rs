//! The fonts of the layout helper (MERM-021, USE-035). The crate measures text with the system fonts and keeps a copy of
//! each font it used in `$XDG_CACHE_HOME/mmdr/font-cache/` (else `$HOME/.cache/mmdr/font-cache/`, a hidden folder of the
//! person's that Shale does not manage). Shale sets `XDG_CACHE_HOME` for the helper to `<cache folder>/shale/mermaid/`, the
//! same on Linux and macOS and below the temporary folder on Windows (MERM-021), so the crate's cache is a cache row of Shale's data usage and the one place the helper writes.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The variable that the crate reads to find its cache.
pub const CACHE_ENV: &str = "XDG_CACHE_HOME";

/// The folder Shale gives the crate as its cache home: `<cache folder>/shale/mermaid`, and on Windows
/// `<temp folder>/shale/mermaid`, because the confinement of ADR-0055 writes only below the temporary folder there, so
/// a cache anywhere else would run the helper unconfined; the system may clean it, and the fonts are measured again.
pub fn cache_home() -> PathBuf {
    cache_home_in(cfg!(windows), crate::userdirs::cache_dir(), crate::userdirs::temp_dir())
}

/// [`cache_home`] for a system (`windows`), with the cache folder (when it has one) and the temporary folder given.
pub fn cache_home_in(windows: bool, cache: Option<PathBuf>, temp: PathBuf) -> PathBuf {
    let base = if windows { temp } else { cache.unwrap_or_else(crate::userdirs::no_home_dir) };
    base.join("shale").join("mermaid")
}

/// Where the crate writes the fonts it measured with, below the cache home it was given.
pub fn font_cache(cache_home: &Path) -> PathBuf {
    cache_home.join("mmdr").join("font-cache")
}

/// Give `cmd` the cache home (and so no hidden `~/.cache/mmdr`).
pub fn set_cache_home(cmd: &mut Command, cache_home: &Path) {
    cmd.env(CACHE_ENV, cache_home);
}

/// The name stem of the crate's cache files for a font family (`<stem>.font` and `<stem>.meta`): the crate hashes
/// `"v2-font-family-case:<family>"` with the standard hasher. A test that puts a font there uses it; if a new crate
/// version changes the key, the test that checks the measured width fails.
#[cfg(test)]
pub fn cache_stem(family: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("v2-font-family-case:{}", family.trim()).hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

/// Put the font file `font` into the cache `home` as the font the crate finds for `family` (face 0).
#[cfg(test)]
pub fn seed(home: &Path, family: &str, font: &[u8]) -> std::io::Result<()> {
    let dir = font_cache(home);
    std::fs::create_dir_all(&dir)?;
    let stem = cache_stem(family);
    std::fs::write(dir.join(format!("{stem}.font")), font)?;
    std::fs::write(dir.join(format!("{stem}.meta")), "0")
}

#[cfg(test)]
#[path = "fonts_tests.rs"]
mod tests;
