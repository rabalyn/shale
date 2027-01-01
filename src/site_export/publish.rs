//! Publishing a vault (SITE-062…SITE-078): the export of the chosen notes is written into a git
//! repository of its own (SITE-063), made one commit with no parent (SITE-068) and force-pushed to
//! the publish branch. Nothing of the vault but that tree ever leaves the device, and the vault's
//! own repository is never touched.
//!
//! The order is the one that keeps the remote safe (SITE-065): the site is worked out and written
//! to the local repository, committed, the remote's last commit is read (SITE-074), the media are
//! uploaded to the LFS store (SITE-069) and only then the branch is pushed, in one step. Whatever
//! stops before that (an error, Cancel) leaves the remote's branch as it was. git is the one of
//! git sync (`Git`, SYNC-024) with its askpass helper for tokens (SYNC-054), so credentials,
//! host keys and the words for a sign-in problem are those of git sync (SITE-064, SITE-075).

mod message;
mod own;
mod process;

#[cfg(test)]
mod env_tests;
#[cfg(test)]
pub(crate) mod publish_tests;
#[cfg(test)]
mod recipe_env_tests;
#[cfg(test)]
mod recipe_tests;

pub use message::{local, Meta};

use super::{personal, plan, write};
use crate::busy::Cancel;
use crate::git::{self, history, lfs, Git};
use crate::media::outside::Library;
use crate::one_state::{self, Side};
use crate::personal_data::Finding;
use crate::publish_rules::rules;
use crate::vault::Vault;
use crate::vault_state::{PublishSettings, VaultSettings};
use process::{ok, remote, run};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Short way to build git argument lists.
macro_rules! a {
    ($($x:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$x)),*] };
}

/// The branch of a publish when the settings name none.
pub const DEFAULT_BRANCH: &str = "main";

/// Why a publish did not end with a push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The person stopped it; the remote was not changed (SITE-065).
    Cancelled,
    /// The target's last commit is not this vault's: the publish waits for the person to confirm
    /// that this vault takes the target over (SITE-074).
    Takeover(Takeover),
    /// The notes to publish hold what looks like personal data and nobody has checked it yet
    /// (SITE-092): the publish waits for the person (the window's dialog, or a command line flag).
    Personal(Vec<Finding>),
    /// The site to publish has no note and the target holds an earlier one (SITE-109): the publish waits for the person.
    NoNotes(NoNotes),
    /// What went wrong, in git's words or Shale's.
    Error(String),
}

/// A site without a note that would replace what is published now (SITE-109).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoNotes {
    /// Why the site has no note, a sentence without its full stop.
    pub why: String,
    /// The person confirmed before that this vault takes the target over (SITE-074): the answer to this question keeps that.
    pub take_over: bool,
}

impl NoNotes {
    pub fn words(&self) -> String {
        format!("{}. Publishing replaces the site that is there now with a page that says no notes are chosen.", self.why)
    }
}

impl From<String> for Failure {
    fn from(e: String) -> Failure {
        Failure::Error(e)
    }
}

impl Failure {
    /// The message of an error; `Cancelled` and `Takeover` say it too, for a command line.
    pub fn words(&self) -> String {
        match self {
            Failure::Cancelled => "The publish was stopped; the target was not changed.".into(),
            Failure::Takeover(t) => format!("{} Publish again with --take-over to replace it.", t.words()),
            Failure::NoNotes(n) => format!("{} Nothing was published. Publish again with --without-notes if that is what you want.", n.words()),
            Failure::Personal(found) => {
                let list: Vec<String> = found.iter().map(|f| format!("  {}", f.words())).collect();
                format!(
                    "The notes to publish hold what looks like personal data:\n{}\nCheck them, then publish again with --personal-data-checked; or exclude the notes in Settings → Add-ons → Publishing (or add them to exclude_notes in .shale/settings.json).",
                    list.join("\n")
                )
            }
            Failure::Error(e) => e.clone(),
        }
    }
}

/// What the target's last commit says when it is not this vault's (SITE-074).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Takeover {
    pub meta: Meta,
}

impl Takeover {
    /// What is there and what publishing does to it, in plain words.
    pub fn words(&self) -> String {
        let m = &self.meta;
        let by = match (&m.vault_name, &m.vault_id) {
            (Some(name), _) => format!("The vault “{name}” published there"),
            (None, Some(_)) => "Another vault published there".to_string(),
            (None, None) => return "The branch of the target was not made by a publish of Shale; publishing replaces everything on it.".into(),
        };
        let from = match (&m.device, m.time) {
            (Some(d), Some(t)) => format!(" from {d} at {}", local(t)),
            (Some(d), None) => format!(" from {d}"),
            (None, Some(t)) => format!(" at {}", local(t)),
            (None, None) => String::new(),
        };
        format!("{by}{from}; publishing replaces everything on the branch with this vault.")
    }
}

/// What a publish says when it is done (SITE-067).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub notes: usize,
    pub media: usize,
    pub links: usize,
    pub plain: usize,
    /// Every warning, among them each off-vault file that did not resolve on this device (SITE-036).
    pub warnings: Vec<String>,
    /// Why the site has no note, when it has none (SITE-001).
    pub empty_because: Option<String>,
}

impl Summary {
    /// The line (SITE-015): how many notes and media files, links, and links that became plain text.
    pub fn line(&self) -> String {
        super::cli::counts("Published", self.notes, self.media, self.links, self.plain)
    }
}

/// What a publish did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub summary: Summary,
    /// The snapshot commit that the branch now points to.
    pub commit: String,
    /// What the commit says about this publish (SITE-072, SITE-073).
    pub meta: Meta,
}

/// What a publish needs to know.
pub struct Request<'a> {
    pub vault: &'a Path,
    /// The media libraries of this device (MEDIA-014).
    pub libraries: &'a [Library],
    /// Who made the shapes of a drawing that does not say it (SHAPE-113).
    pub makers: &'a crate::shapes::makers::Lookup,
    /// `<data folder>/shale/vaults` (SITE-063).
    pub base: &'a Path,
    /// This computer's name, for the commit message.
    pub device: &'a str,
    /// The person confirmed that this vault takes the target over (SITE-074).
    pub take_over: bool,
    /// The person wants the site without a note although an earlier one is published (SITE-109).
    pub without_notes: bool,
    /// The person checked the personal data in the notes (SITE-092): the check is not made.
    pub checked: bool,
    /// The drawings of the site have the line of the makers below them (SHAPE-113).
    pub notices: bool,
    /// Where the publish runs, for the reading of the vault (DATA-040).
    pub side: Side<'a>,
}

/// The publish repository of the vault with this ID (SITE-063).
pub fn repo_dir(base: &Path, id: &str) -> PathBuf {
    base.join(id).join("publish")
}

/// The lock of the publish repository of the vault with this ID (SITE-078): a file next to the
/// repository (its work tree is emptied by every publish), taken without waiting. A second
/// publish of the vault stops with a message and changes nothing.
fn lock(base: &Path, id: &str) -> Result<crate::fsutil::FileLock, Failure> {
    let path = base.join(id).join("publish.lock");
    match crate::fsutil::try_lock_file(&path) {
        Ok(Some(file)) => Ok(file),
        Ok(None) => Err(Failure::Error("Another publish of this vault is running (in this window, in another Shale or on the command line). Wait until it ends, then publish again.".into())),
        Err(e) => Err(Failure::Error(format!("could not lock the publish: {e}"))),
    }
}

/// A branch name: git's rules for the common cases, so that a typo is said at once.
pub fn check_branch(branch: &str) -> Result<(), String> {
    let bad = branch.is_empty()
        || branch.starts_with(['-', '/', '.'])
        || branch.ends_with(['/', '.'])
        || branch.ends_with(".lock")
        || branch.contains("..")
        || branch.contains("//")
        || branch.contains("@{")
        || branch.chars().any(|c| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c));
    if bad {
        return Err(format!("“{branch}” is not a branch name that git accepts"));
    }
    Ok(())
}

/// The publish remote and branch of the settings (SITE-064): the address by the rules of SYNC-004
/// (a password in it is refused, SEC-010), the branch `main` when none is set.
pub fn target(s: &PublishSettings) -> Result<(String, String), String> {
    let url = s.url.trim();
    if url.is_empty() {
        return Err("No address is set to publish to (Settings → Add-ons → Publishing).".into());
    }
    git::check_url(url)?;
    let branch = if s.branch.trim().is_empty() { DEFAULT_BRANCH } else { s.branch.trim() };
    check_branch(branch)?;
    Ok((url.to_string(), branch.to_string()))
}

/// The file that lists what this computer confirmed for the vault with this ID (SEC-030): one
/// line per publish address and branch. It lives with the publish repository, in the data folder,
/// never in the vault, so settings that come with the vault cannot confirm themselves.
fn confirmed_file(base: &Path, id: &str) -> PathBuf {
    base.join(id).join("publish-targets")
}

/// What the confirmation of an address and branch is stored as: a digest, one line.
fn target_line(url: &str, branch: &str) -> String {
    crate::digest::sha256_hex(format!("{}\n{branch}", url.trim()).as_bytes())
}

/// The address and branch of the vault's publish settings when this computer has not confirmed
/// them yet (SEC-030): the settings travel with the vault, so a vault from elsewhere can name an
/// address of its own. `Ok(None)`: confirmed, or nothing to publish to (the publish says why). A vault
/// whose ID cannot be read or made counts as not confirmed. `Err`: the ID would have to be written and
/// the vault's files are busy; nothing is known then, so the caller must not publish. Never waits.
pub fn unconfirmed_target(vault: &Path, base: &Path) -> Result<Option<(String, String)>, String> {
    let Ok(settings) = rules::read_settings(vault) else { return Ok(None) };
    if !settings.publish.enabled {
        return Ok(None);
    }
    let Ok((url, branch)) = target(&settings.publish) else { return Ok(None) };
    // no ID to look the confirmation up by: not confirmed (the confirmation then says why it fails)
    let id = match history::try_ensure_vault_id(vault) {
        Ok(id) => id,
        Err(e) if e == history::ID_BUSY => return Err(e),
        Err(_) => return Ok(Some((url, branch))),
    };
    let line = target_line(&url, &branch);
    let known = crate::fsutil::read_to_string(confirmed_file(base, &id)).is_ok_and(|t| t.lines().any(|l| l.trim() == line));
    Ok((!known).then_some((url, branch)))
}

/// The person confirmed that this vault publishes to this address and branch (SEC-030).
pub fn confirm_target(vault: &Path, base: &Path, url: &str, branch: &str) -> Result<(), String> {
    let id = history::try_ensure_vault_id(vault)?;
    let file = confirmed_file(base, &id);
    let mut text = crate::fsutil::read_to_string(&file).unwrap_or_default();
    let line = target_line(url, branch);
    if text.lines().any(|l| l.trim() == line) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    }
    text.push_str(&line);
    text.push('\n');
    crate::fsutil::write_atomic(&file, text.as_bytes()).map_err(|e| format!("could not write {}: {e}", file.display()))
}

/// The words of a publish that waits for the confirmation of its address (SEC-030).
pub fn unconfirmed_words(url: &str, branch: &str) -> String {
    format!("This computer has not confirmed yet that this vault publishes to {url} (branch {branch}). The address is part of the vault's settings, which can come from another computer.")
}

/// An address without what does not make it another one: letter case, a trailing slash, `.git`.
fn same_address(a: &str, b: &str) -> bool {
    plain(a) == plain(b)
}

fn plain(address: &str) -> String {
    address.trim().trim_end_matches('/').trim_end_matches(".git").trim_end_matches('/').to_ascii_lowercase()
}

/// The publish branch is never the branch the vault syncs with: a force-push there would replace
/// the history of the notes. The early look at the text as typed; [`own`] asks git before anything is sent.
fn refuse_the_sync_remote(git: &Git, vault: &Path, url: &str) -> Result<(), String> {
    match git::remote_url(git, vault) {
        Some(origin) if same_address(&origin, url) => Err(own::SAME_ADDRESS.into()),
        _ => Ok(()),
    }
}

/// The repository of the publish, made when it is not there, with the remote and the branch (SITE-063).
fn prepare_repo(git: &Git, dir: &Path, url: &str, branch: &str, cancel: &Cancel) -> Result<(), Failure> {
    std::fs::create_dir_all(dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    if !dir.join(".git").exists() {
        ok(git, dir, a!["init", "--quiet"], cancel)?;
    }
    // Shale's own repository in the data folder: trusted, whatever an older version left (SEC-029)
    git::known::trust(dir).map_err(|e| format!("could not remember the repository of the publish: {e}"))?;
    ok(git, dir, a!["symbolic-ref", "HEAD", format!("refs/heads/{branch}")], cancel)?;
    let has_origin = run(git, dir, a!["remote", "get-url", git::REMOTE], cancel)?.ok;
    ok(git, dir, a!["remote", if has_origin { "set-url" } else { "add" }, git::REMOTE, url], cancel)?;
    // the manifest of the export (SITE-014) is a file of the local tree, not of the site
    let exclude = dir.join(".git").join("info").join("exclude");
    if let Some(parent) = exclude.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
    }
    crate::fsutil::write_atomic(&exclude, format!("/{}\n", write::MANIFEST).as_bytes()).map_err(|e| format!("could not write {}: {e}", exclude.display()))?;
    Ok(())
}

/// The work tree holds exactly the site: what an earlier publish left is removed, then the export is written.
fn fill_tree(export: &plan::Export, dir: &Path) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("could not read {}: {e}", dir.display()))?;
    for e in entries.flatten() {
        if e.file_name() == ".git" {
            continue;
        }
        let path = e.path();
        let removed = if e.file_type().is_ok_and(|t| t.is_dir()) { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        removed.map_err(|e| format!("could not remove {}: {e}", path.display()))?;
    }
    write::write(export, dir)
}

/// Does a file of the tree go through LFS (the extensions of SYNC-017)?
fn routed_to_lfs(path: &str) -> bool {
    let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    crate::media::media_extensions().any(|m| m == ext)
}

/// What the branch of the target holds now.
struct Tip {
    /// The commit; none when the branch does not exist.
    sha: Option<String>,
    /// What its message says (empty for a commit that no publish made).
    meta: Meta,
}

/// Read the target's last commit (SITE-074, SITE-072): `ls-remote` for the branch, then the one
/// commit (no files) for its message.
fn remote_tip(git: &Git, dir: &Path, branch: &str, cancel: &Cancel) -> Result<Tip, Failure> {
    let spec = format!("refs/heads/{branch}");
    let listing = remote(git, dir, a!["ls-remote", "--heads", git::REMOTE, spec], cancel)?;
    let Some(sha) = listing.text().split_whitespace().next().map(str::to_string) else { return Ok(Tip { sha: None, meta: Meta::default() }) };
    let commit = git::transfer::last_commit(git, dir, branch, cancel).map_err(Failure::Error)?.ok_or(Failure::Cancelled)?;
    let message = ok(git, dir, a!["log", "--no-walk", "--format=%B", commit], cancel)?;
    Ok(Tip { sha: Some(sha), meta: message::parse(&String::from_utf8_lossy(&message.stdout)) })
}

/// What the target's branch was last published with (SITE-072): `None` when the branch does not exist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Last {
    pub meta: Meta,
    /// The commit is a publish of this vault.
    pub this_vault: bool,
}

/// Who published the target's branch last and when (SITE-072), for the settings. Reads the remote only.
pub fn last_published(git: &Git, vault: &Path, base: &Path, cancel: &Cancel) -> Result<Option<Last>, Failure> {
    let settings = rules::read_settings(vault)?;
    let (url, branch) = target(&settings.publish)?;
    let id = history::ensure_vault_id(vault)?;
    let dir = repo_dir(base, &id);
    prepare_repo(git, &dir, &url, &branch, cancel)?;
    let tip = remote_tip(git, &dir, &branch, cancel)?;
    Ok(tip.sha.map(|_| Last { this_vault: tip.meta.vault_id.as_deref() == Some(id.as_str()), meta: tip.meta }))
}

/// The check for personal data with its progress in words and its stop (SITE-099): "Looking for personal data… 40 %".
fn looked_for_personal_data(vault: &Vault, export: &plan::Export, settings: &VaultSettings, cancel: &Cancel, step: &dyn Fn(&str)) -> Result<Vec<Finding>, Failure> {
    let last = std::cell::Cell::new(usize::MAX);
    let mut progress = |done: usize, total: usize| {
        let percent = done * 100 / total.max(1);
        if last.replace(percent) != percent {
            step(&format!("Looking for personal data… {percent} %"));
        }
        !cancel.is_cancelled()
    };
    personal::check(vault, export, settings, &mut progress).ok_or(Failure::Cancelled)
}

/// What a publish would look at and find, without a target, without a write and without a push (SITE-101): the number of notes
/// that would be published and every finding with whether it was allowed before.
pub fn personal_dry_run(req: &Request, cancel: &Cancel, step: &dyn Fn(&str)) -> Result<(usize, Vec<(Finding, bool)>), Failure> {
    let settings = rules::read_settings(req.vault)?;
    if !settings.publish.enabled {
        return Err(Failure::Error("Publishing is off for this vault (Settings → Add-ons → Publishing).".into()));
    }
    step("Working out the site…");
    let mut vault = Vault::open_existing(req.vault).map_err(|e| format!("could not open {}: {e}", req.vault.display()))?;
    vault.set_libraries(req.libraries);
    let export = plan::build_with(&vault, false, req.makers, cancel).map_err(|e| if cancel.is_cancelled() { Failure::Cancelled } else { e.into() })?;
    let last = std::cell::Cell::new(usize::MAX);
    let mut progress = |done: usize, total: usize| {
        let percent = done * 100 / total.max(1);
        if last.replace(percent) != percent {
            step(&format!("Looking for personal data… {percent} %"));
        }
        !cancel.is_cancelled()
    };
    let checked = personal::check_all(&vault, &export, &settings, false, &mut progress).ok_or(Failure::Cancelled)?;
    // `open` is `all` without the allowed findings, in the same order
    let mut open = checked.open.iter().peekable();
    let mut all = Vec::with_capacity(checked.all.len());
    for f in &checked.all {
        let allowed = if open.peek().is_some_and(|o| *o == f) {
            open.next();
            false
        } else {
            true
        };
        all.push((f.clone(), allowed));
    }
    Ok((export.notes.len(), all))
}

/// Publish the vault (SITE-062): the export, one snapshot commit, the media to LFS, the force-push.
/// `step` is told what happens now (the progress, SITE-065); `cancel` stops it, and a stopped or
/// failed publish leaves the remote as it was.
pub fn publish(git: &Git, req: &Request, cancel: &Cancel, step: &dyn Fn(&str)) -> Result<Published, Failure> {
    let settings = rules::read_settings(req.vault)?;
    if !settings.publish.enabled {
        return Err(Failure::Error("Publishing is off for this vault (Settings → Add-ons → Publishing).".into()));
    }
    // before anything is written, the vault's ID included (DATA-040)
    one_state::refuse_pending_put_back(req.vault)?;
    let (url, branch) = target(&settings.publish)?;
    refuse_the_sync_remote(git, req.vault, &url)?;
    let id = history::ensure_vault_id(req.vault)?;
    // held until the publish ends; the system lets go of it when the process ends, so a crash leaves no lock behind (SITE-078)
    let _lock = lock(req.base, &id)?;

    let dir = repo_dir(req.base, &id);
    // the site is worked out and written into the publish repository from one state of the vault (DATA-040); nothing is sent before it is proven
    let stop = || cancel.is_cancelled();
    let waiting = || step("Waiting for the files of the vault, which are busy");
    let (export, name) = one_state::read(req.vault, req.side, &stop, &waiting, || {
        let settings = rules::read_settings(req.vault)?;
        // the address that was checked above is the only one a snapshot goes to (SEC-030)
        if target(&settings.publish).ok().as_ref() != Some(&(url.clone(), branch.clone())) {
            return Err(Failure::Error("The publish settings changed while the site was worked out: publish again.".into()));
        }
        step("Working out the site…");
        let mut vault = Vault::open_existing(req.vault).map_err(|e| format!("could not open {}: {e}", req.vault.display()))?;
        vault.set_libraries(req.libraries);
        let mut export = plan::build_with(&vault, false, req.makers, cancel)?;
        if !req.notices {
            export.leave_out_notices();
        }
        let name = crate::publish_rules::choice::vault_name(&vault);
        if cancel.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        if !req.checked {
            let found = looked_for_personal_data(&vault, &export, &settings, cancel, step)?;
            if !found.is_empty() {
                return Err(Failure::Personal(found));
            }
        }
        step("Writing the site…");
        prepare_repo(git, &dir, &url, &branch, cancel)?;
        fill_tree(&export, &dir)?;
        Ok((export, name))
    })
    .map_err(|e| if cancel.is_cancelled() { Failure::Cancelled } else { e })?;
    // before anything of the target is changed, the LFS store included (SITE-063)
    own::refuse_the_notes_repository(git, req.vault, &dir, cancel)?;
    let lfs_files = export.media.iter().filter(|m| routed_to_lfs(m)).count();
    let lfs_installed = git.lfs_version().is_some();
    if lfs_files > 0 && !lfs_installed {
        return Err(Failure::Error(format!("The site has media files that go to Git LFS, but Git LFS is not installed on this computer. {}", lfs::INSTALL_HINT)));
    }
    if lfs_installed {
        lfs::prepare_new(&crate::git::TreeLock::for_vault(&dir).hold(), git, &dir, lfs::Routes::Site)?;
    }

    step("Making the snapshot…");
    let meta = Meta { device: Some(req.device.to_string()), time: Some(crate::time::now()), vault_id: Some(id.clone()), vault_name: Some(name) };
    let commit = snapshot(git, &dir, &branch, &message::compose(export.notes.len(), &meta), cancel)?;

    step("Looking at the target…");
    let tip = remote_tip(git, &dir, &branch, cancel)?;
    let ours = tip.meta.vault_id.as_deref() == Some(id.as_str());
    if tip.sha.is_some() && !ours && !req.take_over {
        return Err(Failure::Takeover(Takeover { meta: tip.meta }));
    }
    // before the media and the push: an earlier site is not replaced by one without notes unasked (SITE-109)
    if let (Some(why), true, false) = (&export.empty_because, tip.sha.is_some(), req.without_notes) {
        return Err(Failure::NoNotes(NoNotes { why: why.clone(), take_over: req.take_over }));
    }

    if lfs_files > 0 {
        step("Uploading the media files…");
        // Shale's own transfer (SEC-105): git-lfs has no network. The snapshot has no parent, so no history is known.
        lfs::push(git, &dir, &commit, None, &branch, cancel).map_err(|e| if cancel.is_cancelled() { Failure::Cancelled } else { Failure::Error(e) })?;
    }

    step("Publishing…");
    // the lease: the branch is replaced only if it is still what was just read, so a publish of
    // another vault in between is not overwritten unseen (SITE-074)
    let lease = format!("--force-with-lease=refs/heads/{branch}:{}", tip.sha.as_deref().unwrap_or(""));
    let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
    remote(git, &dir, a!["push", "--quiet", lease, git::REMOTE, spec], cancel)?;

    let summary = Summary { notes: export.notes.len(), media: export.media.len(), links: export.links, plain: export.plain, warnings: export.warnings, empty_because: export.empty_because };
    Ok(Published { summary, commit, meta })
}

/// Everything of the work tree as one commit with no parent, the branch pointing to it (SITE-068).
fn snapshot(git: &Git, dir: &Path, branch: &str, message: &str, cancel: &Cancel) -> Result<String, Failure> {
    ok(git, dir, a!["add", "-A"], cancel)?;
    let tree = ok(git, dir, a!["write-tree"], cancel)?.text();
    let mut args: Vec<std::ffi::OsString> = ["-c", "commit.gpgsign=false"].map(Into::into).to_vec();
    args.extend(git::identity(git, dir)?.into_iter().map(Into::into));
    args.extend(["commit-tree", tree.as_str(), "-m", message].map(Into::into));
    let list: Vec<&OsStr> = args.iter().map(|s| s.as_os_str()).collect();
    let commit = ok(git, dir, &list, cancel)?.text();
    ok(git, dir, a!["update-ref", format!("refs/heads/{branch}"), commit], cancel)?;
    Ok(commit)
}
