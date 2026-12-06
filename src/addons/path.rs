//! The checks of the addons folder and of every path an addon's setting holds (ADDON-003 to
//! ADDON-007, ADR-0058 §2). A name is checked **twice**: as text ([`check_relative`], what
//! [`VaultPath`] stands for, VAULT-018, plus the names a platform cannot hold, VAULT-026), and on
//! the **resolved** path ([`addons_dir`], [`addon_path`]: every component that exists is looked at,
//! and a symbolic link or Windows junction that leads out is refused). The resolved check runs when
//! a setting is saved and again each time the path is used (ADDON-006); a refusal names the setting
//! and nothing is written.

use crate::fsutil::{portable_problems, MADE_NAME_MAX};
use crate::vault_path::VaultPath;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// Why a name or a path was refused. The text is meant for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    /// Nothing is left of the name (`.`): it would be the folder it is below.
    IsRoot,
    /// `..` anywhere.
    Parent,
    /// `/x` or `\x`.
    Absolute,
    /// `C:` or `C:\x`.
    Drive,
    /// `\\server\share`.
    Unc,
    /// `\\?\C:\x` and `\\.\x`.
    Verbatim,
    /// A name a platform cannot hold (VAULT-026): the part and what is wrong with it.
    NotPortable {
        part: String,
        problems: Vec<String>,
    },
    /// A name that is Shale's or git's own (`.shale`, `.git`), or that the layout needs (`data`, `shared`).
    Reserved(&'static str),
    /// A symbolic link or junction at this part leads out, or leads nowhere.
    Link(String),
    /// The path resolves outside the folder it must stay in.
    Outside,
    /// The vault folder cannot be read.
    NoVault,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Empty => f.write_str("the name is empty"),
            Refusal::IsRoot => f.write_str("that is the folder itself, not a folder below it"),
            Refusal::Parent => f.write_str("“..” would leave the folder"),
            Refusal::Absolute => f.write_str("it must be a folder name, not a full path"),
            Refusal::Drive => f.write_str("a drive such as “C:” is not a folder name"),
            Refusal::Unc => f.write_str("a network path (“\\\\server\\share”) is not a folder name"),
            Refusal::Verbatim => f.write_str("a path starting with “\\\\?\\” is not a folder name"),
            Refusal::NotPortable { part, problems } => write!(f, "“{part}” does not work on every system: {}", problems.join("; ")),
            Refusal::Reserved(name) => write!(f, "“{name}” is not available for this"),
            Refusal::Link(part) => write!(f, "“{part}” is a link that leads out of the folder"),
            Refusal::Outside => f.write_str("it leads out of the folder"),
            Refusal::NoVault => f.write_str("the vault folder cannot be read"),
        }
    }
}

/// A refusal that names the setting it was for (ADDON-006): `Chat archive folder: “..” would leave the folder`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonPathError {
    pub what: String,
    pub why: Refusal,
}

impl fmt::Display for AddonPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.what, self.why)
    }
}

fn named(what: &str) -> impl Fn(Refusal) -> AddonPathError + '_ {
    move |why| AddonPathError { what: what.to_string(), why }
}

/// The name of the addons folder setting in a refusal.
pub const ADDONS_FOLDER_NAME: &str = "Addons folder";

/// A folder name typed or stored, as text (ADDON-003): relative, below what it is relative to,
/// every part a name all platforms can hold. `/` and `\` both separate parts; spaces around a part
/// and empty or `.` parts are dropped. Built on [`VaultPath`] (VAULT-018), whose constructor has
/// the last word.
pub fn check_relative(typed: &str) -> Result<VaultPath, Refusal> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(Refusal::Empty);
    }
    let norm = typed.replace('\\', "/");
    if norm.starts_with("//?/") || norm.starts_with("//./") {
        return Err(Refusal::Verbatim);
    }
    if norm.starts_with("//") {
        return Err(Refusal::Unc);
    }
    if norm.starts_with('/') {
        return Err(Refusal::Absolute);
    }
    let first = norm.split('/').next().unwrap_or("").trim().as_bytes();
    if first.len() >= 2 && first[0].is_ascii_alphabetic() && first[1] == b':' {
        return Err(Refusal::Drive);
    }
    let mut out = PathBuf::new();
    for part in norm.split('/').map(str::trim).filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." {
            return Err(Refusal::Parent);
        }
        let problems = portable_problems(part, MADE_NAME_MAX);
        if !problems.is_empty() {
            return Err(Refusal::NotPortable { part: part.to_string(), problems });
        }
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        return Err(Refusal::IsRoot);
    }
    VaultPath::new(&out).map_err(|_| Refusal::Absolute)
}

/// The addons folder as text: [`check_relative`], and not `.shale` or `.git` (ADDON-005).
pub fn check_addons_name(typed: &str) -> Result<VaultPath, Refusal> {
    let p = check_relative(typed)?;
    let first = p.as_path().components().next().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match first.as_str() {
        ".shale" => Err(Refusal::Reserved(".shale")),
        ".git" => Err(Refusal::Reserved(".git")),
        _ => Ok(p),
    }
}

/// Where `rel` below `root` leads when every component that exists is followed: the resolved
/// path, and the last part that was a link. A link that cannot be followed is a refusal.
fn resolve(root: &Path, rel: &Path) -> Result<(PathBuf, Option<String>), Refusal> {
    let mut cur = root.to_path_buf();
    let mut link = None;
    let mut parts = rel.components();
    while let Some(c) = parts.next() {
        let next = cur.join(c);
        match fs::symlink_metadata(&next) {
            Ok(m) if crate::fsutil::is_link(&m) => {
                let name = c.as_os_str().to_string_lossy().into_owned();
                cur = next.canonicalize().map_err(|_| Refusal::Link(name.clone()))?;
                link = Some(name);
            }
            Ok(_) => cur = next,
            Err(_) => {
                // nothing here yet: nothing below can be a link either
                cur = next;
                cur.extend(parts.by_ref());
                break;
            }
        }
    }
    Ok((cur, link))
}

fn left_the_folder(link: Option<String>) -> Refusal {
    link.map_or(Refusal::Outside, Refusal::Link)
}

/// The resolved addons folder `rel` of the vault at `root`: not the root itself, not `.shale/` or
/// `.git/` (also through a link), not outside the root.
fn resolved_addons_dir(root: &Path, rel: &VaultPath) -> Result<PathBuf, Refusal> {
    let rc = root.canonicalize().map_err(|_| Refusal::NoVault)?;
    let (res, link) = resolve(&rc, rel.as_path())?;
    if !res.starts_with(&rc) {
        return Err(left_the_folder(link));
    }
    if res == rc {
        return Err(Refusal::IsRoot);
    }
    for reserved in [".shale", ".git"] {
        if res.starts_with(rc.join(reserved)) {
            return Err(Refusal::Reserved(reserved));
        }
    }
    Ok(res)
}

/// The addons folder `typed` of the vault at `root`, checked as text and on the resolved path
/// (ADDON-003 to ADDON-006): it cannot be the vault root, `.shale/` or `.git/` and cannot resolve
/// outside the root. Returns the vault-relative path. Run it when the setting is saved and again
/// each time the folder is used.
pub fn addons_dir(root: &Path, typed: &str) -> Result<VaultPath, AddonPathError> {
    let rel = check_addons_name(typed).map_err(named(ADDONS_FOLDER_NAME))?;
    resolved_addons_dir(root, &rel).map_err(named(ADDONS_FOLDER_NAME))?;
    Ok(rel)
}

/// The path an addon's setting `value` (relative to the addons folder, ADDON-002) comes to, as a
/// vault-relative path below the addons folder `addons_typed`, checked as text and on the resolved
/// path (every component; a link that leads out of the addons folder is refused, ADDON-004).
/// `setting` names the setting in a refusal (ADDON-006). Nothing is made on disk.
pub fn addon_path(root: &Path, addons_typed: &str, setting: &str, value: &str) -> Result<VaultPath, AddonPathError> {
    let addons = addons_dir(root, addons_typed)?;
    let this = named(setting);
    let sub = check_relative(value).map_err(&this)?;
    // `<addons>/shared/` is Shale's own, where a cleanup keeps a file that notes still link to (ADDON-037)
    if sub.as_path().components().next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(super::shared::SHARED_DIR)) {
        return Err(this(Refusal::Reserved(super::shared::SHARED_DIR)));
    }
    let full = VaultPath::new(&addons.as_path().join(sub.as_path())).map_err(|_| this(Refusal::Absolute))?;
    let rc = root.canonicalize().map_err(|_| this(Refusal::NoVault))?;
    let base = resolved_addons_dir(root, &addons).map_err(named(ADDONS_FOLDER_NAME))?;
    let (res, link) = resolve(&rc, full.as_path()).map_err(&this)?;
    if !res.starts_with(&base) || res == base {
        return Err(this(left_the_folder(link)));
    }
    // a link below the addons folder that leads into `shared/` is no way round the reserved name
    if res.starts_with(base.join(super::shared::SHARED_DIR)) {
        return Err(this(Refusal::Reserved(super::shared::SHARED_DIR)));
    }
    Ok(full)
}
