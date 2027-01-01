//! The git that talks to a server never works in the vault (SEC-121, SYNC-251, ADR-0093, #1807). A fetch or a push has three parts:
//!
//! 1. **Prepare** ([`Transfer::new`]): a new repository in a private folder of this run. Shale writes it itself: the branch positions, and
//!    the vault's object folder as the one place more that git reads objects from. The settings that count are worked out by a local git
//!    in the vault ([`settings`]) and handed over in the environment, so the run reads no configuration of the person's.
//! 2. **Transfer**: git with the network of its connection broker works in that folder, and may write nowhere else.
//! 3. **Take over** ([`Transfer::take_over`]): no git runs in the folder any more. Shale reads its files as data; a local git in the vault
//!    checks each pack (`index-pack`), then that nothing is missing, and only then moves the positions, each from the value it had before.

use super::{confine, credentials, vet, Denial, Git, Out, Pins, REMOTE};
use crate::busy::Cancel;
use crate::sandbox::policies::git::Remote;
use std::ffi::OsStr;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Stdio;

mod desk;
mod folder;
mod keep;
mod positions;
mod settings;

use folder::Folder;
use keep::Kept;
use positions::{boundary, changes, offered, Change, Refs, Tracking};

/// The words when the vault's positions are not those the transfer began with.
pub(crate) const MOVED: &str = "another sync of this vault moved the branches meanwhile: nothing was taken over, sync again";

/// The words for a run that left another boundary of the history than the vault has.
const BOUNDARY: &str = "the transfer came back with another boundary of the history (a shallow clone's) than the vault has: nothing was taken over";

/// Why a vault that borrows objects is not synced (SYNC-252).
pub(crate) const BORROWS: &str =
    "this vault borrows its git data from another repository (.git/objects/info/alternates), and Shale does not sync such a vault. To give it its own copy, run \"git repack -a -d\" in the vault and then delete that file";

/// `git fetch --no-tags --prune origin` of `vault` through a transfer repository.
pub(crate) fn fetch(git: &Git, vault: &Path) -> Result<(), String> {
    let t = Transfer::to_remote(git, vault)?;
    let out = t.run(args!["fetch", "--quiet", "--no-tags", "--prune", "--no-write-fetch-head", REMOTE])?;
    if !out.ok {
        return Err(if out.stderr.is_empty() { "git fetch failed".into() } else { format!("git fetch --quiet --no-tags: {}", out.stderr) });
    }
    t.take_over("fetch", |name| t.tracking.takes(name))
}

/// `git push <options> origin <spec>` of `vault` through a transfer repository, to each push address in turn; it ends at the first that does
/// not take it. What the remote holds now is recorded in the vault when it said yes, as git does.
pub(crate) fn push(git: &Git, vault: &Path, options: &[&OsStr], spec: &OsStr) -> Result<Out, String> {
    let mut last = None;
    for address in addresses(git, vault, true)? {
        let t = Transfer::new(git, vault, &address)?;
        let mut args = args!["push", "--quiet"].to_vec();
        args.extend(options);
        args.extend(args![REMOTE, spec]);
        let out = t.run(&args)?;
        if !out.ok {
            return Ok(out);
        }
        let branch = spec.to_string_lossy();
        let branch = branch.rsplit(':').next().unwrap_or("");
        t.take_over("push", |name| t.tracking.records(branch, name))?;
        last = Some(out);
    }
    last.ok_or_else(|| "the vault has no remote".to_string())
}

/// `git ls-remote <args>` of `address` (an address as git would use it), or of the vault's remote; the words after the address are `patterns`.
pub(crate) fn ls_remote(git: &Git, vault: &Path, address: Option<&str>, options: &[&OsStr], patterns: &[&OsStr]) -> Result<Out, String> {
    let t = match address {
        Some(address) => Transfer::new(git, vault, address)?,
        None => Transfer::to_remote(git, vault)?,
    };
    let mut args = args!["ls-remote"].to_vec();
    args.extend(options);
    args.extend(args![REMOTE]);
    args.extend(patterns);
    t.run(&args)
}

/// The last commit of the branch `branch` of the remote of `dir`, a repository of Shale's own (the one of a publish, SITE-063), brought into it without
/// its files; `None`: it was stopped.
pub(crate) fn last_commit(git: &Git, dir: &Path, branch: &str, cancel: &Cancel) -> Result<Option<String>, String> {
    const TIP: &str = "refs/remotes/shale/tip";
    let t = Transfer::to_remote(git, dir)?;
    let spec = format!("+refs/heads/{branch}:{TIP}");
    let Some(out) = t.run_until(args!["fetch", "--quiet", "--no-tags", "--depth=1", "--filter=blob:none", "--no-write-fetch-head", REMOTE, spec], cancel)? else { return Ok(None) };
    if !out.ok {
        return Err(format!("git fetch --quiet --no-tags: {}", out.stderr));
    }
    let _kept = t.take_packs(&format!("the last commit of {branch}"))?;
    positions::read(&t.folder.repository())?.remove(TIP).map(Some).ok_or_else(|| "git fetch brought no commit".to_string())
}

/// [`ls_remote`] and [`push`] of a repository of Shale's own that a person can stop; nothing is recorded in it. `None`: it was stopped.
pub(crate) fn run_until(git: &Git, dir: &Path, args: &[&OsStr], cancel: &Cancel) -> Result<Option<Out>, String> {
    Transfer::to_remote(git, dir)?.run_until(args, cancel)
}

/// [`run_until`] for one address of the remote, such as an address that only pushes go to.
pub(crate) fn run_at(git: &Git, dir: &Path, address: &str, args: &[&OsStr], cancel: &Cancel) -> Result<Option<Out>, String> {
    Transfer::new(git, dir, address)?.run_until(args, cancel)
}

/// The addresses of the vault's remote as git uses them: `insteadOf` and `pushInsteadOf` are applied, by a git in the vault, so an
/// `includeIf "gitdir:"` of the person's counts as it does there.
pub(crate) fn addresses(git: &Git, vault: &Path, push: bool) -> Result<Vec<String>, String> {
    let mut args = args!["remote", "get-url", "--all"].to_vec();
    if push {
        args.push(OsStr::new("--push"));
    }
    args.push(OsStr::new(REMOTE));
    Ok(git.ok(vault, &args)?.text().lines().map(str::to_string).collect())
}

/// The refs that `for-each-ref` lists; a symbolic one (`origin/HEAD`) is no position of its own.
fn refs_of(git: &Git, vault: &Path) -> Result<Refs, String> {
    let text = git.ok(vault, args!["for-each-ref", "--format=%(objectname) %(refname) %(symref)"])?.text();
    let line = |l: &str| {
        // a third word is where a symbolic position points (`origin/HEAD`), which is left out; a name has no ASCII blank, but it may have another one
        let mut words = l.splitn(3, ' ');
        let (id, name) = (words.next()?, words.next()?);
        words.next().is_none_or(str::is_empty).then(|| (name.to_string(), id.to_string()))
    };
    Ok(text.lines().filter_map(line).collect())
}

/// One transfer: the vault, the private folder with the repository, and the positions at its start.
pub(crate) struct Transfer<'a> {
    git: &'a Git,
    vault: &'a Path,
    folder: Folder,
    /// the vault's object folder, which the run may read
    objects: PathBuf,
    /// the boundary of the vault's history, when it has one
    shallow: Option<Vec<u8>>,
    before: Refs,
    /// the vault is a partial clone: it leaves out what the server keeps for it
    partial: bool,
    /// where the branches of the remote are recorded
    tracking: Tracking,
    /// git as the run in the folder starts it: with the settings of the vault in its environment
    online: Git,
    pins: Pins,
    /// the certificate files that the settings name
    tls: Vec<PathBuf>,
    address: String,
}

/// A test ends the program here, at the step that it names in the environment.
#[cfg(test)]
fn reached(step: &str) {
    if std::env::var_os(tests::STOP_AT).is_some_and(|s| s == step) {
        std::process::abort();
    }
}

#[cfg(not(test))]
fn reached(_: &str) {}

impl<'a> Transfer<'a> {
    /// A transfer to the first address of the remote.
    fn to_remote(git: &'a Git, vault: &'a Path) -> Result<Transfer<'a>, String> {
        let address = addresses(git, vault, false)?.into_iter().next().ok_or("the vault has no remote")?;
        Transfer::new(git, vault, &address)
    }

    fn new(git: &'a Git, vault: &'a Path, address: &str) -> Result<Transfer<'a>, String> {
        let common = git.ok(vault, args!["rev-parse", "--path-format=absolute", "--git-common-dir", "--show-object-format"])?.text();
        let (common, format) = common.rsplit_once('\n').ok_or("git did not name the folder of the repository")?;
        let common = PathBuf::from(common.trim_end());
        let objects = common.join("objects");
        if crate::fsutil::read(objects.join("info").join("alternates")).is_ok_and(|b| b.iter().any(|c| !c.is_ascii_whitespace())) {
            return Err(BORROWS.to_string());
        }
        // the checks of every call in the vault (SEC-084, SEC-085), which also give the ssh command it was trusted with
        let vetted = vet(vault, args!["fetch"]).map_err(|d| match d {
            Denial::Reason(why) => why,
            Denial::Untrusted => "The vault's git repository is not trusted: nothing was synced".to_string(),
        })?;
        // no credential helper: git asks Shale, and Shale asks the helpers (SEC-122)
        let pins = Pins { helpers: Vec::new(), ..git.pins(&vetted) };
        keep::sweep(&objects.join("pack"), std::time::SystemTime::now());
        let shallow = crate::fsutil::read(common.join("shallow")).ok();
        let before = refs_of(git, vault)?;
        let folder = Folder::new()?;
        let settings = settings::of(git, vault)?;
        let partial = settings::is_partial(&settings);
        folder.fill(format.trim() == "sha256", partial, &objects, &before, shallow.as_deref())?;
        let remote = Remote::of_url(address, vault);
        let trusted = if matches!(remote, Remote::Local(_)) { settings::trusted_folders(git, vault)? } else { None };
        let own = trusted.map(|text| folder.configuration(&text)).transpose()?;
        // a relative folder is relative to the vault
        let address = match remote {
            Remote::Local(path) if !address.contains("://") && path.is_relative() => vault.join(path).to_string_lossy().into_owned(),
            Remote::Local(path) if !address.contains("://") => path.to_string_lossy().into_owned(),
            _ => address.to_string(),
        };
        let (tls, tracking) = (settings::tls_files(git, &settings), Tracking::of(&settings));
        let mut online = settings::hand_over(git, settings, &address, &folder.temp(), own.as_deref());
        // this git always asks Shale, also when the person's own calls don't
        if !online.env.iter().any(|(k, _)| k == credentials::ASKPASS_ENV) {
            let exe = std::env::current_exe().map_err(|e| format!("Shale's own program is not found ({e})"))?;
            credentials::attach(&mut online, &exe);
        }
        Ok(Transfer { git, vault, folder, objects, shallow, before, partial, tracking, online, pins, tls, address })
    }

    /// Git with the network, in the transfer repository.
    fn run(&self, args: &[&OsStr]) -> Result<Out, String> {
        self.with(args, |child| {
            let out = child.wait_with_output().map_err(|e| format!("git did not end well ({e})"))?;
            Ok(Some(Out { ok: out.status.success(), stdout: out.stdout, stderr: super::hide_passwords(String::from_utf8_lossy(&out.stderr).trim()) }))
        })?
        .ok_or_else(|| "git was stopped".to_string())
    }

    /// [`Transfer::run`] that a request to stop ends. `None`: it was stopped.
    fn run_until(&self, args: &[&OsStr], cancel: &Cancel) -> Result<Option<Out>, String> {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        self.with(args, |child| super::wait_until(child, cancel))
    }

    /// Start git in the transfer repository, `wait` for it, and tell the helpers what became of the login.
    fn with(&self, args: &[&OsStr], wait: impl FnOnce(std::process::Child) -> Result<Option<Out>, String>) -> Result<Option<Out>, String> {
        let repo = self.folder.repository();
        let place = confine::Place { vault: self.vault, repo: &repo, temp: &self.folder.temp(), objects: &self.objects };
        let desk = desk::Desk::new(self.git, self.vault, &self.address);
        let lease = desk.lease().map_err(|e| format!("the way for a login could not be made ({e})"))?;
        let plan = confine::transfer_plan(&self.online, &place, &self.address, &self.tls, lease.as_ref().map(|l| l.socket()));
        let mut command = self.online.start_transfer(&repo, args, &plan, self.pins.clone(), lease)?;
        let child = crate::program::spawn(&mut command).map_err(|e| format!("git could not be started ({}): {e}", self.git.program.display()))?;
        command.belongs_to(child.id());
        let mut out = wait(child)?;
        if let Some(out) = &mut out {
            if let Some(left) = desk.settle(out) {
                out.stderr = format!("{}\n{left}", out.stderr);
            }
        }
        Ok(out)
    }

    /// Bring what the run left into the vault, of the positions the ones that `may` move. Every file of the folder is only data here: a program
    /// with the network wrote it. The positions move last.
    fn take_over(&self, what: &str, may: impl Fn(&str) -> bool) -> Result<(), String> {
        let repo = self.folder.repository();
        // no call of Shale's asks for another boundary, and one more line would hide the history below it, also from the check
        if boundary(&positions::read_shallow(&repo)?) != boundary(self.shallow.as_deref().unwrap_or_default()) {
            return Err(BOUNDARY.to_string());
        }
        let moved = changes(&self.before, &positions::read(&repo)?, may);
        reached("transferred");
        if moved.is_empty() {
            return Ok(());
        }
        let _kept = self.take_packs(&offered(&moved))?;
        reached("indexed");
        // what a position of the vault is at already is whole
        let known: std::collections::HashSet<&String> = self.before.values().collect();
        let tips: String = moved.iter().filter_map(|m| m.new.as_ref()).filter(|id| !known.contains(id)).map(|id| format!("{id}\n")).collect();
        if !tips.is_empty() {
            let mut args = args!["rev-list", "--objects", "--quiet", "--stdin"].to_vec();
            // git's own rule for a partial clone: what the server promised may be missing
            args.extend(self.partial.then_some(OsStr::new("--exclude-promisor-objects")));
            args.extend(args!["--not", "--all"]);
            let said = self.local(&args, Input::Text(tips))?;
            if !said.ok {
                return Err(format!("what the server sent for {} is not complete, so the branches stay where they were (git rev-list: {})", offered(&moved), said.stderr));
            }
        }
        reached("checked");
        self.move_refs(what, moved)
    }

    /// Read each pack of the run into the vault: `index-pack` checks it whole; `what` they are for is said when one is damaged. A clean-up of the vault leaves them alone until the value is dropped.
    fn take_packs(&self, what: &str) -> Result<Kept, String> {
        let (mut kept, keep) = (Kept::default(), keep::option());
        for pack in packs(&self.folder.repository())? {
            let mut args = args!["index-pack", "--stdin"].to_vec();
            args.extend(self.partial.then_some(OsStr::new("--promisor")));
            args.push(keep.as_ref());
            let said = self.local(&args, Input::File(pack))?;
            if !said.ok {
                return Err(format!("what the server sent for {what} is damaged, so nothing of it was taken over (git index-pack: {})", said.stderr));
            }
            kept.add(&self.objects.join("pack"), &said.text());
        }
        Ok(kept)
    }

    /// The new positions, each from the value it had at the start. A position that another sync has moved to the same place already is done.
    fn move_refs(&self, what: &str, mut open: Vec<Change>) -> Result<(), String> {
        loop {
            let Some(why) = self.update(what, &open)? else { return Ok(()) };
            let now = refs_of(self.git, self.vault)?;
            let before = open.len();
            open.retain(|m| now.get(&m.name) != m.new.as_ref());
            if open.iter().any(|m| now.get(&m.name) != m.old.as_ref()) {
                return Err(MOVED.to_string());
            }
            if open.len() == before {
                return Err(format!("the branches could not be moved (git update-ref: {why})"));
            }
        }
    }

    /// Move `moved`, or say why git did not.
    fn update(&self, what: &str, moved: &[Change]) -> Result<Option<String>, String> {
        for text in positions::commands(moved).into_iter().filter(|t| !t.is_empty()) {
            let said = self.local(args!["update-ref", "-m", what, "-z", "--stdin"], Input::Text(text))?;
            if !said.ok {
                return Ok(Some(said.stderr));
            }
            reached("moved");
        }
        Ok(None)
    }

    /// A local git in the vault that reads `input`.
    fn local(&self, args: &[&OsStr], input: Input) -> Result<Out, String> {
        let (mut command, refused) = self.git.prepare(self.vault, args);
        if let Some(why) = refused {
            return Err(why);
        }
        let mut text = None;
        match input {
            Input::File(file) => command.stdin(Stdio::from(file)),
            Input::Text(t) => {
                text = Some(t);
                command.stdin(Stdio::piped())
            }
        };
        let mut child = crate::program::spawn(&mut command).map_err(|e| format!("git could not be started ({}): {e}", self.git.program.display()))?;
        // these programs answer after they have read everything, and the answer is short; a git that ended early says why by its exit code
        if let (Some(mut stdin), Some(text)) = (child.stdin.take(), text) {
            let _ = std::io::Write::write_all(&mut stdin, text.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| format!("git did not end well ({e})"))?;
        Ok(Out { ok: out.status.success(), stdout: out.stdout, stderr: super::hide_passwords(String::from_utf8_lossy(&out.stderr).trim()) })
    }
}

enum Input {
    File(File),
    Text(String),
}

/// The packs that the run got, opened; a link is not followed.
fn packs(repo: &Path) -> Result<Vec<File>, String> {
    let dir = repo.join("objects").join("pack");
    let unreadable = |e: std::io::Error| format!("what the server sent could not be read ({e})");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
        if name.ends_with(".pack") && entry.file_type().map_err(unreadable)?.is_file() {
            out.push(crate::fsutil::open_in_folder_no_follow(&dir, &name).map_err(unreadable)?);
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod tests;
