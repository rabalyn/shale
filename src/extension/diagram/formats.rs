//! The file formats of the installed add-ons (EXT-340, EXT-341, EXT-343, EXT-365): what the manifests' `[[file_formats]]` declare, read from the manifests the
//! installer keeps (EXT-155), checked again, and the one format that opens a path. Nothing here starts an add-on and no add-on is named.
//!
//! **Who keeps a suffix (EXT-341).** The add-ons are taken in the order of their ids (byte order), each add-on's formats in the order of its manifest. The first format that
//! claims a suffix keeps it; a later claim of the same suffix by **another** add-on is refused, with a message that names both ([`Formats::refusals`]), and the refused format keeps its other
//! suffixes. Only formats that can be used take part (an add-on that is switched off, or whose helper did not negotiate the feature `diagrams`, claims nothing), so switching the
//! first add-on off gives the suffix to the second. **The longest suffix wins** among the claims that were kept, the case ignored.
//!
//! **Without the add-on (EXT-365).** [`Formats::unavailable_for`] says why no format opens a path: the add-on is switched off, or its helper does not speak `diagrams` (a refused claim
//! is never the reason a path is not opened, because the add-on that keeps the suffix opens it, see [`Formats::refusals`]). The signed index of the catalogue has no suffix information, so
//! "not installed" cannot be told from real data: a file of an add-on that is not installed is a file no format opens, and the tab offers the system's program.

use crate::addon_settings::addon_name;
use crate::extension::app::AddonsApp;
use crate::extension::package::installer::Installer;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{check_file_formats, Capabilities, FileFormatDecl};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// One file format of an installed add-on.
#[derive(Clone, Debug, PartialEq)]
pub struct Format {
    /// The id of the add-on.
    pub addon: String,
    /// The name of the add-on as its manifest gives it, else its id as written.
    pub addon_name: String,
    /// The version of the add-on (the cache of a picture of a page is by the digest of the file and this, EXT-362).
    pub version: String,
    pub decl: FileFormatDecl,
    /// The helper program of the add-on.
    pub helper: PathBuf,
    /// What the manifest asks for (EXT-009): a file format gets none of the network and the programs whatever it asks (EXT-359), and the host logs that it asked.
    pub capabilities: Capabilities,
    /// The add-on is switched on (Settings → Add-ons).
    pub on: bool,
    /// Why the format is disabled although the add-on is on: its helper did not negotiate the feature `diagrams` (EXT-343). None: it is usable if it is on.
    pub disabled: Option<String>,
}

impl Format {
    /// `<addon-id>/<id>`: the key everywhere (EXT-043).
    pub fn key(&self) -> String {
        format!("{}/{}", self.addon, self.decl.id)
    }

    /// Whether files of this format can be opened now.
    pub fn usable(&self) -> bool {
        self.on && self.disabled.is_none()
    }
}

/// The add-ons whose helper was started and did not negotiate the feature `diagrams`, with the reason; shared between the window and the workers, so that a format
/// stays disabled when the list is made again (EXT-343). An entry is for **one version** of the add-on: an add-on that is updated is asked again by itself.
#[derive(Clone, Default)]
pub struct Disabled(Arc<Mutex<BTreeMap<(String, String), String>>>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Disabled {
    /// The formats of `addon` at `version` are disabled: `why` is the message the person reads.
    pub fn set(&self, addon: &str, version: &str, why: String) {
        lock(&self.0).insert((addon.to_string(), version.to_string()), why);
    }

    /// The reason the formats of `addon` at `version` are disabled, when they are.
    pub fn get(&self, addon: &str, version: &str) -> Option<String> {
        lock(&self.0).get(&(addon.to_string(), version.to_string())).cloned()
    }
}

/// Why no format opens a path (EXT-365): the caller shows the note of EXT-187 with the button that fits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// An add-on that is installed claims the suffix and is switched off: the note says "enable".
    Off { addon: String, addon_name: String },
    /// An add-on that is on claims the suffix and its helper does not speak the feature `diagrams`: `why` names the feature.
    Disabled { addon: String, addon_name: String, why: String },
}

/// The format that opens a path, and by which suffix.
#[derive(Clone, Copy, Debug)]
pub struct Match<'a> {
    pub format: &'a Format,
    /// The longest suffix of the name that a kept claim names, in lower case.
    pub suffix: &'a str,
    /// The suffix is one of `read_only_suffixes`: the file opens read-only whatever the helper says (EXT-344).
    pub read_only: bool,
}

struct Claim {
    suffix: String,
    format: usize,
    /// The claim was refused: another add-on keeps the suffix.
    refused: bool,
}

/// The file formats of the installed add-ons, with the suffixes each keeps.
pub struct Formats {
    formats: Vec<Format>,
    claims: Vec<Claim>,
    /// The messages of the claims that were refused, each naming both add-ons.
    refusals: Vec<String>,
}

/// The file name of `path` in lower case, ASCII only (as [`FileFormatDecl::suffix_of`] does).
fn lower_name(path: &Path) -> Option<String> {
    path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase())
}

impl Formats {
    /// Every format of the installed add-ons (on and off), in the order of the add-on ids and then of their manifests, with the suffixes sorted out. An add-on whose manifest is not
    /// valid, or that has no helper, has none. `enabled` is the settings' list of add-ons that are on, `disabled` the add-ons whose helper lacks the feature.
    pub fn list(installer: &dyn Installer, enabled: &[String], disabled: &Disabled) -> Formats {
        let mut shipped = installer.installed();
        shipped.sort_by(|a, b| a.id.cmp(&b.id));
        let mut formats = Vec::new();
        for s in shipped {
            let (Some(manifest), Some(helper)) = (installer.manifest(&s.id), installer.helper(&s.id)) else { continue };
            if manifest.validate().is_err() || check_file_formats(&manifest.file_formats).is_err() {
                continue;
            }
            let name = addon_name(manifest.name.as_deref(), &s.id);
            let off = disabled.get(&s.id, &s.version);
            formats.extend(manifest.file_formats.into_iter().map(|decl| Format {
                addon: s.id.clone(),
                addon_name: name.clone(),
                version: s.version.clone(),
                decl,
                helper: helper.clone(),
                capabilities: manifest.capabilities.clone(),
                on: enabled.contains(&s.id),
                disabled: off.clone(),
            }));
        }
        Formats::from_formats(formats)
    }

    /// The registry of `formats` as they are listed (a test makes its own).
    pub fn from_formats(formats: Vec<Format>) -> Formats {
        let mut claims: Vec<Claim> = Vec::new();
        let mut refusals = Vec::new();
        for (i, f) in formats.iter().enumerate() {
            for suffix in &f.decl.suffixes {
                let kept = claims.iter().find(|c| !c.refused && &c.suffix == suffix && formats[c.format].usable());
                let refused = match kept {
                    Some(c) if f.usable() => {
                        let first = &formats[c.format];
                        refusals.push(format!("The suffix {suffix} is claimed by {} ({}) and by {} ({}): {} keeps it, and the claim of {} is refused.", first.addon_name, first.key(), f.addon_name, f.key(), first.addon_name, f.addon_name));
                        true
                    }
                    _ => false,
                };
                claims.push(Claim { suffix: suffix.clone(), format: i, refused });
            }
        }
        Formats { formats, claims, refusals }
    }

    /// Every format, usable or not, in the order they are kept.
    pub fn all(&self) -> &[Format] {
        &self.formats
    }

    /// The claims that were refused, each as the message that names both add-ons (EXT-341): the window tells the person once.
    pub fn refusals(&self) -> &[String] {
        &self.refusals
    }

    /// The formats of which a new, empty file can be made (EXT-513): usable, with `new_suffix` and `menu_label` declared, and keeping the claim of that suffix.
    pub fn creatable(&self) -> impl Iterator<Item = &Format> {
        self.formats.iter().enumerate().filter(|(i, f)| f.usable() && f.decl.menu_label.is_some() && f.decl.new_suffix.as_ref().is_some_and(|s| self.claims.iter().any(|c| !c.refused && c.format == *i && &c.suffix == s))).map(|(_, f)| f)
    }

    /// The first format that names `root` in its `xml_roots` and of which a new file can be made (EXT-518).
    pub fn for_xml_root(&self, root: &str) -> Option<&Format> {
        self.formats
            .iter()
            .enumerate()
            .find(|(i, f)| f.usable() && f.decl.xml_roots.iter().any(|r| r == root) && f.decl.new_suffix.as_ref().is_some_and(|s| self.claims.iter().any(|c| !c.refused && c.format == *i && &c.suffix == s)))
            .map(|(_, f)| f)
    }

    /// The format with the key `<addon-id>/<id>`, usable or not.
    pub fn find(&self, key: &str) -> Option<&Format> {
        self.formats.iter().find(|f| f.key() == key)
    }

    /// The format that opens `path`: the kept claim with the longest suffix of the file name, the case ignored (EXT-341). A format that cannot be used (its add-on is off or its helper lacks
    /// the feature) opens nothing; [`Formats::unavailable_for`] says why.
    pub fn format_for(&self, path: &Path) -> Option<Match<'_>> {
        let name = lower_name(path)?;
        let claim = self.claims.iter().filter(|c| !c.refused && self.formats[c.format].usable() && ends_with_suffix(&name, &c.suffix)).max_by_key(|c| c.suffix.len())?;
        let format = &self.formats[claim.format];
        Some(Match { format, suffix: &claim.suffix, read_only: format.decl.is_read_only(&claim.suffix) })
    }

    /// The suffixes the kept claims name, lower case, each once: what makes a file of the vault a diagram candidate for the link index (EXT-363), whether its add-on is on or off.
    pub fn suffixes(&self) -> Vec<String> {
        let mut out: Vec<String> = self.claims.iter().filter(|c| !c.refused).map(|c| c.suffix.clone()).collect();
        out.sort();
        out.dedup();
        out
    }

    /// The format that keeps the longest suffix of `path`, **usable or not**, with that suffix (EXT-363): who the file belongs to when its add-on is off, so that what was indexed
    /// of it stays known. [`Formats::format_for`] is the one that opens a file.
    pub fn owner_of(&self, path: &Path) -> Option<(&Format, &str)> {
        let name = lower_name(path)?;
        let claim = self.claims.iter().filter(|c| !c.refused && ends_with_suffix(&name, &c.suffix)).max_by_key(|c| c.suffix.len())?;
        Some((&self.formats[claim.format], claim.suffix.as_str()))
    }

    /// Why no format opens `path` (EXT-365), or none when one does or nobody claims the suffix.
    pub fn unavailable_for(&self, path: &Path) -> Option<Unavailable> {
        if self.format_for(path).is_some() {
            return None;
        }
        let name = lower_name(path)?;
        let claim = self.claims.iter().filter(|c| ends_with_suffix(&name, &c.suffix)).max_by_key(|c| c.suffix.len())?;
        let f = &self.formats[claim.format];
        let (addon, addon_name) = (f.addon.clone(), f.addon_name.clone());
        Some(match (&f.disabled, f.on) {
            (Some(why), true) => Unavailable::Disabled { addon, addon_name, why: why.clone() },
            _ => Unavailable::Off { addon, addon_name },
        })
    }
}

impl AddonsApp {
    /// The file formats of the installed add-ons (on and off) for the switched-on list `enabled`; `disabled` is [`Diagrams::disabled`](super::Diagrams::disabled). The manifests come from
    /// what the installer keeps (EXT-155), so this reads no file while nothing was installed or removed.
    pub fn file_formats(&self, enabled: &[String], disabled: &Disabled) -> Formats {
        Formats::list(self.installer(), enabled, disabled)
    }
}

/// The name of the root element of the XML that `head`, the start of a file, begins with: after a byte order mark, white space, the declaration, processing instructions,
/// comments and a document type without an internal subset. None when it is not such a start (EXT-518).
pub fn root_element(head: &str) -> Option<&str> {
    let mut rest = head.strip_prefix('\u{feff}').unwrap_or(head);
    loop {
        let after = rest.trim_start().strip_prefix('<')?;
        let end = if after.starts_with('?') {
            "?>"
        } else if after.starts_with("!--") {
            "-->"
        } else if after.starts_with('!') {
            ">"
        } else {
            let n = after.find(|c: char| !(c.is_ascii_alphanumeric() || "-_.:".contains(c)))?;
            let ends = after[n..].starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>');
            return (n > 0 && ends).then(|| &after[..n]);
        };
        rest = &after[after.find(end)? + end.len()..];
    }
}

/// A name has the suffix: it ends with it and is longer (a file that is only the suffix is a hidden file with no name).
fn ends_with_suffix(name: &str, suffix: &str) -> bool {
    name.len() > suffix.len() && name.ends_with(suffix)
}
