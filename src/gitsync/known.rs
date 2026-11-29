//! Which repositories Shale trusts (SYNC-076, SEC-029, rabalyn/shale#585): one it made itself
//! (SYNC-004) and one the person said to use when Shale asked.
//!
//! The answer lives in Shale's own data folder, in one small file per vault, keyed by the
//! canonical path of the vault and by the identity of its `.git` (device and inode, on Windows
//! the file index). Nothing inside the vault can say "known": a vault that is copied, unpacked
//! from an archive or synced from another computer arrives with a `.git` that has another
//! identity, so it asks again, and a mark that came with the folder is never read.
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
}

/// `<data folder>/shale/git-trust`.
fn store_dir() -> Option<PathBuf> {
    crate::userdirs::data_dir().map(|d| d.join("shale").join("git-trust"))
}

/// Who a vault is: its canonical path and the identity of its `.git`.
fn who(vault: &Path) -> Option<(String, String)> {
    let path = crate::known_vaults::canonical(vault).to_string_lossy().into_owned();
    let dot = vault.join(".git");
    let mut id = identity_of(&dot)?;
    // a `.git` file can be changed in place to point somewhere else: the folder it names counts too
    if !dot.is_dir() {
        id = format!("{id}>{}", identity_of(&git_dir(vault)?)?);
    }
    Some((path, id))
}

fn entry_file(path: &str) -> Option<PathBuf> {
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, path.as_bytes());
    let name: String = digest.as_ref().iter().take(16).map(|b| format!("{b:02x}")).collect();
    Some(store_dir()?.join(format!("{name}.json")))
}

fn entry(vault: &Path) -> Option<Entry> {
    let (path, git) = who(vault)?;
    let e: Entry = serde_json::from_str(&crate::fsutil::read_to_string(entry_file(&path)?).ok()?).ok()?;
    (e.path == path && e.git == git).then_some(e)
}

/// The person answered the question about this `.git` (or Shale made it): no question when the
/// vault opens.
pub fn is_known(vault: &Path) -> bool {
    entry(vault).is_some()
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
    let text = serde_json::to_string(&Entry { path, git, trusted }).map_err(std::io::Error::other)?;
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
