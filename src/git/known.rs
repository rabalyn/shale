//! Which repositories Shale trusts (SYNC-076, SEC-029, rabalyn/shale#585): one it made itself
//! (SYNC-004) and one the person said to use when Shale asked.
//!
//! The answer lives in Shale's own data folder, in one small file per vault, keyed by the
//! canonical path of the vault and by the identity of its `.git` (device and inode, on Windows
//! the file index). Nothing inside the vault can say "known": a vault that is copied, unpacked
//! from an archive or synced from another computer arrives with a `.git` that has another
//! identity, so it asks again, and a mark that came with the folder is never read.
//!
//! A trust is tied to the risky settings of the repository (SEC-084): the record also holds the digest of the settings that
//! make git start a program ([`super::scan::risk_digest`]), and a repository whose digest is another is asked about
//! again. A record from before the digest counts as changed.
//!
//! A repository that is not trusted is not used: no git runs in its `.git` (history goes to the
//! separate store of SYNC-030) until the person says so.

use std::path::{Path, PathBuf};

/// The git directory of a vault: `<vault>/.git`, or the folder a `.git` file points to (a linked
/// worktree or a submodule). None: the vault has no `.git`.
pub fn git_dir(vault: &Path) -> Option<PathBuf> {
    let dot = vault.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = crate::fsutil::read_to_string(&dot).ok()?;
    let target = Path::new(text.trim().strip_prefix("gitdir:")?.trim());
    let dir = if target.is_absolute() { target.to_path_buf() } else { vault.join(target) };
    dir.is_dir().then_some(dir)
}

/// The folder outside the vault that the vault's `.git` leads to (a `.git` file or a link: a linked worktree, a submodule), its
/// common git directory counted too; None when all of the repository is inside the vault (SYNC-203). Only for words: nothing
/// is granted by it, the `.git` file comes with the vault.
pub(super) fn leads_outside(vault: &Path) -> Option<PathBuf> {
    let real = |p: &Path| std::fs::canonicalize(p).map(crate::fsutil::plain_path).ok();
    let root = real(vault)?;
    let git = real(&git_dir(vault)?)?;
    let common = crate::fsutil::read_to_string(git.join("commondir")).ok().and_then(|c| real(&git.join(c.trim())));
    [Some(git), common].into_iter().flatten().find(|f| !f.starts_with(&root))
}

/// The one of the files that git was `refused` which lies outside the vault and which the vault's own repository settings include
/// (SYNC-253). Only for words, as [`leads_outside`].
pub(super) fn included_outside(vault: &Path, refused: &[PathBuf]) -> Option<PathBuf> {
    let real = |p: &Path| std::fs::canonicalize(p).map(crate::fsutil::plain_path).ok();
    let root = real(vault)?;
    let included: Vec<PathBuf> = super::scan::included_files(&git_dir(vault)?).iter().filter_map(|p| real(p)).collect();
    refused.iter().filter_map(|p| real(p)).find(|p| !p.starts_with(&root) && included.contains(p))
}

/// What names this very `.git` (not only its path): see [`crate::fsutil::entry_identity`]. None
/// counts as not known.
fn identity_of(path: &Path) -> Option<String> {
    crate::fsutil::entry_identity(path)
}

/// The answer a person gave, as it is stored.
#[derive(serde::Serialize, serde::Deserialize)]
struct Entry {
    /// The canonical path of the vault.
    path: String,
    /// The identity of its `.git`.
    git: String,
    /// True: use this repository. False: the person said not to.
    trusted: bool,
    /// The digest of the risky settings when the answer was given (SEC-084). None: a record from before the digest.
    #[serde(default)]
    risk: Option<String>,
}

/// `<data folder>/shale/git-trust`.
fn store_dir() -> Option<PathBuf> {
    crate::userdirs::data_dir().map(|d| d.join("shale").join("git-trust"))
}

/// Who a vault is: its canonical path and the identity of its `.git`.
pub(super) fn who(vault: &Path) -> Option<(String, String)> {
    let path = crate::known_vaults::canonical(vault).to_string_lossy().into_owned();
    let dot = vault.join(".git");
    let mut id = identity_of(&dot)?;
    // a `.git` file can be changed in place to point somewhere else: the folder it names counts too
    if !dot.is_dir() {
        id = format!("{id}>{}", identity_of(&git_dir(vault)?)?);
    }
    Some((path, id))
}

pub(super) fn entry_file(path: &str) -> Option<PathBuf> {
    Some(store_dir()?.join(record_name(path)))
}

/// The name of the file that keeps what Shale knows of the vault at the canonical `path`.
pub(super) fn record_name(path: &str) -> String {
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, path.as_bytes());
    let name: String = digest.as_ref().iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("{name}.json")
}

/// The digest of the risky settings of the vault's repository as they are now.
fn risk_of(vault: &Path) -> String {
    git_dir(vault).map(|d| super::scan::risk_digest(&d)).unwrap_or_default()
}

/// The record of this very `.git`, whatever its settings are now.
fn raw_entry(vault: &Path) -> Option<Entry> {
    let (path, git) = who(vault)?;
    let e: Entry = serde_json::from_str(&crate::fsutil::read_to_string(entry_file(&path)?).ok()?).ok()?;
    (e.path == path && e.git == git).then_some(e)
}

/// The record, unless it trusts a repository whose risky settings are not the ones that were trusted: that is no
/// answer any more (SEC-084).
fn entry(vault: &Path) -> Option<Entry> {
    let e = raw_entry(vault)?;
    (!e.trusted || e.risk.as_deref() == Some(risk_of(vault).as_str())).then_some(e)
}

/// Where a repository stands for a run.
pub(super) enum Standing {
    /// Not trusted (no answer, or the answer was no).
    Untrusted,
    /// The person trusted it, but its risky settings are not what they were then, or the record has no digest (from
    /// before): git does not run in it until the person answers again (SEC-084).
    Changed,
    Trusted,
}

/// The standing of the vault's repository, judged by `settings` that a run has read already (so it checks the very
/// settings it then pins).
pub(super) fn standing(vault: &Path, settings: &[super::scan::Setting]) -> Standing {
    match raw_entry(vault) {
        Some(e) if e.trusted && e.risk.as_deref() == Some(super::scan::digest_of(settings).as_str()) => Standing::Trusted,
        Some(e) if e.trusted => Standing::Changed,
        _ => Standing::Untrusted,
    }
}

/// The person answered the question about this `.git` (or Shale made it): no question when the
/// vault opens.
pub fn is_known(vault: &Path) -> bool {
    entry(vault).is_some()
}

/// The person trusted this `.git`, but its risky settings are not what they were then (or the record has no digest): the
/// answer is void and the question comes again (SEC-084). False for a repository with no record at all.
pub fn answer_is_stale(vault: &Path) -> bool {
    raw_entry(vault).is_some_and(|e| e.trusted) && entry(vault).is_none()
}

/// The person said to use this repository (or Shale made it): git may run in it.
pub fn is_trusted(vault: &Path) -> bool {
    entry(vault).is_some_and(|e| e.trusted)
}

fn record(vault: &Path, trusted: bool) -> std::io::Result<()> {
    if !vault.join(".git").exists() {
        return Ok(());
    }
    let (path, git) = who(vault).ok_or_else(|| std::io::Error::other("the repository cannot be told from another one on this system"))?;
    let file = entry_file(&path).ok_or_else(|| std::io::Error::other("there is no data folder"))?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let risk = Some(risk_of(vault));
    let text = serde_json::to_string(&Entry { path, git, trusted, risk }).map_err(std::io::Error::other)?;
    crate::fsutil::write_atomic_private(&file, text.as_bytes())
}

/// Remember that the person (or Shale itself) says to use this repository. Without a `.git` it
/// writes nothing.
pub fn trust(vault: &Path) -> std::io::Result<()> {
    record(vault, true)
}

/// Remember the answer "don't use it": no question again, and no git in this `.git`.
pub fn distrust(vault: &Path) -> std::io::Result<()> {
    record(vault, false)
}
