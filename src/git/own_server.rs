//! "This server is mine: sync private notes too" (SYNC-240 to SYNC-243, #1681): the switch that turns the personal-data check of the
//! git sync off for one server. It lives in Shale's data folder on this device only, never in a synced file, and is tied to the vault,
//! to this very `.git` and to the addresses git really uses: another address switches it off again. Only digests of the addresses are
//! kept, so a password in an address is never written.

use super::*;

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Record {
    path: String,
    git: String,
    /// The digest of the addresses git used when the person switched it on.
    server: String,
    on: bool,
    /// The switch went off and `state.json` may still hold private things: the sync leaves it out until it was written again.
    #[serde(default)]
    resave: bool,
}

fn record_file(path: &str) -> Option<PathBuf> {
    Some(crate::userdirs::data_dir()?.join("shale").join("git-own-server").join(format!("{}.json", crate::digest::sha256_hex(path.as_bytes()))))
}

/// The record of this vault and this very `.git`.
fn read(vault: &Path) -> Option<Record> {
    let (path, git) = known::who(vault)?;
    let r: Record = serde_json::from_str(&crate::fsutil::read_to_string(record_file(&path)?).ok()?).ok()?;
    (r.path == path && r.git == git).then_some(r)
}

fn write(record: &Record) -> Result<(), String> {
    let file = record_file(&record.path).ok_or("there is no data folder")?;
    let failed = |e: std::io::Error| format!("could not keep the setting of this server: {e}");
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    let text = serde_json::to_string(record).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic_private(&file, text.as_bytes()).map_err(failed)
}

/// The digest of every address the sync may send to: the fetch and push addresses as git resolves them (`insteadOf`,
/// `pushInsteadOf`, `pushurl`) and the addresses Git LFS is told to use.
fn server(git: &Git, vault: &Path) -> Result<String, String> {
    let mut all = git.ok(vault, args!["remote", "get-url", "--all", REMOTE])?.text();
    all.push_str("\npush\n");
    all.push_str(&git.ok(vault, args!["remote", "get-url", "--push", "--all", REMOTE])?.text());
    // (exit 1: nothing is set)
    let lfs = r"^(lfs\.(.*\.)?(url|pushurl)|remote\..*\.lfs(push)?url)$";
    all.push_str("\nlfs\n");
    all.push_str(&git.run(vault, args!["config", "--get-regexp", lfs])?.text());
    if vault.join(".lfsconfig").is_file() {
        all.push_str("\nlfsconfig\n");
        all.push_str(&git.run(vault, args!["config", "-f", ".lfsconfig", "--get-regexp", lfs])?.text());
    }
    Ok(crate::digest::sha256_hex(all.as_bytes()))
}

/// What the record says, without running git: for the window, which decides how to write `state.json`.
pub fn is_on(vault: &Path) -> bool {
    read(vault).is_some_and(|r| r.on)
}

/// `state.json` must be written again before the sync takes it (SYNC-243).
pub fn needs_resave(vault: &Path) -> bool {
    read(vault).is_some_and(|r| r.resave)
}

/// `state.json` was written with the check on again.
pub fn resaved(vault: &Path) -> Result<(), String> {
    match read(vault) {
        Some(r) if r.resave => write(&Record { resave: false, ..r }),
        _ => Ok(()),
    }
}

/// The person switched it on, for the addresses git uses now.
pub fn turn_on(git: &Git, vault: &Path) -> Result<(), String> {
    let (path, id) = known::who(vault).ok_or("the repository cannot be told from another one on this system")?;
    let server = server(git, vault)?;
    write(&Record { path, git: id, server, on: true, resave: false })
}

/// The person switched it off.
pub fn turn_off(vault: &Path) -> Result<(), String> {
    match read(vault) {
        Some(r) if r.on => write(&Record { on: false, resave: true, ..r }),
        _ => Ok(()),
    }
}

/// What [`check`] found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Standing {
    /// The check runs.
    #[default]
    Off,
    /// The check does not run: the switch is on and the addresses are the ones it was switched on for.
    On,
    /// It was on, but an address changed: it was switched off just now.
    Changed,
}

/// [`check`] that changes nothing: the history asks without taking the notice of a changed address from the sync.
pub(crate) fn on_now(git: &Git, vault: &Path) -> bool {
    read(vault).filter(|r| r.on).is_some_and(|r| server(git, vault).is_ok_and(|now| now == r.server))
}

/// Right before the check is left out: is the switch on **for the addresses git uses now**? Any doubt is [`Standing::Off`].
pub fn check(git: &Git, vault: &Path) -> Standing {
    let Some(record) = read(vault).filter(|r| r.on) else { return Standing::Off };
    match server(git, vault) {
        Ok(now) if now == record.server => Standing::On,
        Ok(_) => {
            if let Err(e) = write(&Record { on: false, resave: true, ..record }) {
                tracing::warn!("{e}");
            }
            Standing::Changed
        }
        Err(e) => {
            tracing::warn!("the address of the server could not be read, so the check runs: {e}");
            Standing::Off
        }
    }
}
