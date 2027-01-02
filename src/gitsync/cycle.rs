//! The remote sync cycle of the git sync add-on (ADR-0008 section 4, SYNC-001...SYNC-012, EXT-071): commit
//! everything, fetch, fast-forward or merge, turn conflicts into conflict copies (never conflict markers,
//! never a lost side) and push, never with force. It runs on the core git service (`crate::git`: the local
//! commit, the history, the ignore rules, LFS, the purge's rollback and adoption) and is the add-on's part:
//! the core never calls it.

use super::block_merge;
use super::conflict_file::{self, read_current, Failed, Made, Recheck, Wanted};
use super::copy_undo;
use super::foreign;
use super::own_merge;
use super::people_merge::{self, Outcome};
use super::people_step::{Change, People};
use crate::git::incoming::Saved;
use crate::git::{
    self, commit, ensure_idle, guard, held_moves, history, holding, identity, interrupted, known, lfs, literal_exclude, names, own_server, purge, rev, same_name, staged, taken_in, transfer, Git, Options, TreeGuard, TreeLock, REMOTE,
};
use crate::people::waiting::store;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Short way to build argument lists.
macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

/// Make the vault a repository if needed and point `origin` at `url` (SYNC-004).
pub fn connect(tree: &git::TreeGuard, git: &Git, vault: &Path, url: &str) -> Result<(), String> {
    git::check_url(url)?;
    let url = url.trim();
    if !git::is_repo(vault) {
        git.ok(vault, args!["init", "--quiet"])?;
        // (`Git::run` trusts a repository it made, before anything else runs in it)
        // media files go to LFS from the first commit on (SYNC-017)
        lfs::prepare_new(tree, git, vault, lfs::Routes::Vault)?;
    } else if !known::is_trusted(vault) {
        return Err("This folder's own git repository is not trusted yet. Answer the question about it first (Settings → Add-ons → Sync).".into());
    }
    let has_origin = git.run(vault, args!["remote", "get-url", REMOTE])?.ok;
    if has_origin {
        git.ok(vault, args!["remote", "set-url", REMOTE, url])?;
    } else {
        git.ok(vault, args!["remote", "add", REMOTE, url])?;
    }
    Ok(())
}

/// What a sync did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Files in the local commit.
    pub committed: usize,
    /// Vault-relative files the sync changed in the working tree (merged in from the remote,
    /// conflict copies included).
    pub changed: Vec<PathBuf>,
    /// The day of the newest incoming commit that changed each file, as the commit records it (PPL-051).
    pub days: std::collections::BTreeMap<PathBuf, String>,
    /// (file, conflict copy of the local version)
    pub conflicts: Vec<(PathBuf, PathBuf)>,
    /// Person and group notes with keys that two devices set differently (SYNC-133): the note has the server's value, this device's is in the conflict copy.
    pub differing: Vec<(PathBuf, Vec<String>)>,
    /// The same, where this device's values wait for an answer instead of lying in a copy (PPL-062).
    pub waiting: Vec<(PathBuf, Vec<String>)>,
    /// There is a remote.
    pub remote: bool,
    /// The local branch is now on the remote.
    pub pushed: bool,
    /// Files that may hold personal data and wait for the person's check (SYNC-092): those not committed stay on this computer and the rest is sent (SYNC-236);
    /// one that is committed already stops the push.
    pub blocked: Vec<guard::Finding>,
    /// Removals that wait because the file that stands for them stays here (SYNC-237).
    pub held_moves: Vec<held_moves::HeldRemoval>,
    /// The switch "this server is mine" at this sync: on (nothing was checked), or switched off just now because the address changed (SYNC-242).
    pub own_server: own_server::Standing,
    /// Stashes of the repository that still hold text a chat purge took out of the history (SYNC-125).
    pub stashes_with_deleted_text: usize,
    /// What a rewrite that this sync took in could not clean of a deleted chat message, and where it is told (CHAT-571); None: nothing.
    pub purge_left: Option<String>,
    /// Why this sync ran without the lock of the vault's git folder (the folder cannot hold one): two computers must not sync the
    /// vault at once then (SYNC-126). None: the lock was held.
    pub no_lock: Option<String>,
    /// Files in the git folder with conflict markers from a cut-off merge or rebase, which may hold what the person typed (absolute paths, SYNC-124).
    pub shelved: Vec<PathBuf>,
    /// Files of the other devices that a merge left over from before (an older Shale, a cut-off sync) had deleted, and that the sync wrote again from the remote's version
    /// before it pushed (vault-relative, SYNC-120).
    pub brought_back: Vec<String>,
    /// Files this sync sends for the first time whose names not every computer takes (vault-relative, SYNC-202). The sync
    /// sends them; the person is told.
    pub unportable: Vec<PathBuf>,
    /// Why the trail of private notes was not written; the sync went on (SYNC-226).
    pub trail_problem: Option<String>,
    /// This device's key of the trail is older than the newest one: it wrote nothing (SYNC-217).
    pub trail_stale: bool,
    /// Private notes the trail does not list because they are too big or too many (SYNC-220).
    pub trail_left_out: usize,
    /// Whether the sync wrote files of the vault: the app scans the vault after it unless this is [`Files::Untouched`] (PERF-086).
    pub files: Files,
    /// The commit `HEAD` named when the sync started (None: no commit yet). Another computer, a command or a snapshot moved it when it is not the one the sync before ended on.
    pub head_before: Option<String>,
    /// The commit `HEAD` names at the end of a sync that worked.
    pub head_after: Option<String>,
    /// The drives or shares inside the vault that are away, for which this sync did nothing (SYNC-264).
    pub away: Vec<PathBuf>,
    /// Why the drives of the vault were not noted; the sync itself went well (SYNC-264).
    pub drives_problem: Option<String>,
}

/// What a sync did to the files of the vault (PERF-086).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Files {
    /// Nothing is proven: a sync that failed, or a report made by hand.
    #[default]
    Unknown,
    /// A file was, or may have been, written.
    Written,
    /// The sync ran to its end and no step of it wrote a file of the vault.
    Untouched,
}

impl Report {
    /// A file of the vault was, or may have been, written by this sync.
    fn wrote(&mut self) {
        self.files = Files::Written;
    }

    /// What to tell about each note of [`Report::differing`].
    pub fn differing_notes(&self) -> impl Iterator<Item = String> + '_ {
        let copies = self.differing.iter().map(|(note, keys)| format!("“{}”: {} differ between your devices, compare it with its conflict copy", names::show(note), keys.join(", ")));
        let waiting = self.waiting.iter().map(|(note, keys)| format!("“{}”: {} differ between your devices, your values wait for your answer", names::show(note), keys.join(", ")));
        copies.chain(waiting)
    }

    /// One line for the user.
    pub fn summary(&self) -> String {
        let mut parts = vec![];
        if self.committed > 0 {
            parts.push(format!("{} file(s) committed", self.committed));
        }
        let incoming = self.changed.len().saturating_sub(self.conflicts.len());
        if incoming > 0 {
            parts.push(format!("{incoming} file(s) updated from the remote"));
        }
        if !self.conflicts.is_empty() {
            parts.push(format!("{} conflict copy/copies made", self.conflicts.len()));
        }
        parts.extend(self.differing_notes());
        if let Some(first) = self.brought_back.first() {
            parts.push(format!("a merge that was left over from before would have deleted {} file(s) of your other devices (for example “{first}”); they were brought back from the remote's version", self.brought_back.len()));
        }
        if !self.remote {
            parts.push("no remote (local history only)".into());
        } else if self.blocked.iter().any(|f| f.committed) {
            parts.push(guard::summary(&self.blocked));
        } else {
            if self.pushed {
                parts.push("up to date with the remote".into());
            }
            if !self.blocked.is_empty() {
                parts.push(guard::kept_here(self.blocked.len()));
            }
        }
        if let Some(first) = self.held_moves.first() {
            parts.push(format!("{} removal(s) were not sent because the file that replaces them stays here (for example “{}”, now “{}”)", self.held_moves.len(), names::show(&first.from), names::show(&first.to)));
        }
        if self.own_server == own_server::Standing::Changed {
            parts.push("the address of the server changed, so the check for personal data is on again".into());
        }
        if let Some(warning) = super::names::warning(&self.unportable) {
            parts.push(warning);
        }
        if let Some(first) = self.shelved.first() {
            parts.push(format!("{} file(s) with conflict markers from a merge that was cut off were kept in {} (they may hold what you typed)", self.shelved.len(), first.parent().unwrap_or(first).display()));
        }
        if let Some(why) = &self.no_lock {
            parts.push(format!("no lock in this folder ({why}): do not sync this vault from two computers at the same time"));
        }
        if self.stashes_with_deleted_text > 0 {
            parts.push(format!("{} git stash(es) still hold deleted chat text (stashes are not rewritten; drop them with git stash drop)", self.stashes_with_deleted_text));
        }
        if let Some(left) = &self.purge_left {
            parts.push(left.clone());
        }
        parts.extend(self.trail_words());
        if parts.is_empty() {
            "nothing to do".into()
        } else {
            parts.join(", ")
        }
    }
}

impl Report {
    /// What the summary says about the drives of the vault and the trail of private notes.
    fn trail_words(&self) -> Vec<String> {
        let mut said = vec![];
        said.extend(self.drives_problem.clone());
        if let Some(why) = &self.trail_problem {
            said.push(format!("the list of private notes was not written ({why})"));
        }
        if self.trail_stale {
            said.push("the list of private notes has a newer key: enter it to go on".into());
        }
        if self.trail_left_out > 0 {
            said.push(format!("{} private note(s) are too big or too many to be listed", self.trail_left_out));
        }
        said
    }
}

/// A sync that failed, with what it had done before it failed: files merged in and conflict copies made are real, and the
/// window must still show them, rescan, reload the settings and say so (SYNC-014, SYNC-123).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SyncFailure {
    /// What went wrong, in git's words.
    pub error: String,
    /// What was done until then (boxed: an error is returned often and stays small).
    pub report: Box<Report>,
}

impl From<&str> for SyncFailure {
    fn from(error: &str) -> Self {
        SyncFailure::from(error.to_string())
    }
}

impl From<String> for SyncFailure {
    fn from(error: String) -> Self {
        SyncFailure { error, report: Box::default() }
    }
}

/// Run one sync cycle (ADR-0008 §4). `tree` is held while files in the vault are changed,
/// so the app cannot save a note meanwhile.
pub fn sync(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock) -> Result<Report, String> {
    sync_report(git, vault, opts, tree).map_err(|f| f.error)
}

/// [`sync`] that hands back the report with the error when the cycle fails after it changed files (SYNC-123).
pub fn sync_report(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock) -> Result<Report, SyncFailure> {
    let mut report = Report::default();
    match cycle(git, vault, opts, tree, &mut report) {
        Ok(()) => {
            prove_untouched(git, vault, &mut report);
            note_drives(git, vault, &mut report);
            Ok(report)
        }
        Err(error) => Err(SyncFailure { error, report: Box::new(report) }),
    }
}

/// PERF-086: after a sync that worked, `Untouched` when no step marked a write, the report names no file, and the lock of the vault's git folder was held (without it
/// another computer may have synced at the same time). Anything else, a `HEAD` that cannot be read included, stays unproven or counts as written.
fn prove_untouched(git: &Git, vault: &Path, report: &mut Report) {
    let Ok(head) = rev(git, vault, "HEAD") else { return };
    report.head_after = head;
    let named = !report.changed.is_empty() || !report.conflicts.is_empty() || !report.differing.is_empty() || !report.waiting.is_empty() || !report.shelved.is_empty() || !report.brought_back.is_empty();
    if named || report.no_lock.is_some() {
        report.wrote();
    } else if report.files == Files::Unknown {
        report.files = Files::Untouched;
    }
}

fn cycle(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock, report: &mut Report) -> Result<(), String> {
    let _flow = tracing::info_span!("flow.git_sync", peer = "sync").entered();
    if !git::is_repo(vault) {
        return Err("The vault is not a git repository".into());
    }
    if !known::is_trusted(vault) {
        return Err("The vault's git repository is not trusted: nothing was synced (Settings → Add-ons → Sync asks about it)".into());
    }
    // SYNC-264: before anything is written or committed: a drive inside the vault that is away is no deletion
    report.away = git::drives::away(vault)?;
    if let Some(why) = git::drives::refusal(vault, &report.away) {
        return Err(why);
    }
    let inspect = tracing::info_span!("flow.git_sync.inspect", peer = "git").entered();
    // SYNC-126: the lock of the vault's git folder, so a second computer that syncs the same shared folder waits for this sync
    let _lock = take_repo_lock(git, vault, report)?;
    report.head_before = rev(git, vault, "HEAD")?;
    // PERF-086: a note that a cut-off call left means its recovery below may write files, whatever it reports
    let repo = history::Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: None };
    if interrupted::pending(git, vault)? || purge::left_over(&repo)? {
        report.wrote();
    }
    // SYNC-124: a merge of ours that was cut off is undone first, what changed meanwhile kept as copies
    absorb(report, interrupted::recover(git, vault, opts, tree)?);
    absorb(report, purge::recover_rebase(&repo, &opts.stamp, tree)?);
    let mut branch = ensure_idle(git, vault)?;
    let ident = identity(git, vault)?;
    // a purge of the synced history that was interrupted is rolled back first (CHAT-448)
    purge::recover(&repo, tree)?;
    drop(inspect);
    // SYNC-235: a vault that became a repository after the file of this device was written
    if vault.join(".shale").join(crate::vault_state::PRIVATE_STATE_FILE).is_file() {
        git::exclude::private_state(vault);
    }

    // 0. media in LFS: set up, or stop before a media file lands in the history (SYNC-019); a block of an older Shale gets the pictures and PDFs (SYNC-098)
    tracing::info_span!("flow.git_sync.lfs_guard", peer = "git").in_scope(|| lfs::guard(git, vault))?;
    if lfs::in_use(vault) {
        // the block of `.gitattributes` is a write in the vault: under the lock for this step only, not over the add, the merge or the network (SYNC-146)
        let held = tree.hold();
        if lfs::refresh_block(&held, vault)? {
            report.wrote();
        }
    }

    // 1. commit everything (SYNC-006)
    let (held, has_remote) = commit_local(git, vault, opts, tree, &ident, report)?;

    // 2. with a remote: fetch, merge, push (SYNC-007), a few times if the remote moves on
    if !has_remote {
        // SYNC-143: everything else is committed; a pair in `HEAD` is said, not left unsaid
        return same_name::refuse_result(git, vault, rev(git, vault, "HEAD")?.as_deref(), None);
    }
    report.remote = true;
    let current = rev(git, vault, &format!("refs/remotes/{REMOTE}/{branch}"))?;
    // CHAT-449, SEC-033: the tip this device last finished taking in, which a try that failed after its fetch must not lose (a note in the git folder)
    let mut before = taken_in::before(git, vault, &branch, current.as_deref())?;
    for attempt in 0..3 {
        tracing::info_span!("flow.git_sync.fetch", peer = "remote").in_scope(|| transfer::fetch(git, vault))?;
        if attempt == 0 {
            branch = align_branch(git, vault, &branch)?;
        }
        let remote_ref = format!("refs/remotes/{REMOTE}/{branch}");
        let remote_tip = rev(git, vault, &remote_ref)?;
        let tracked = remote_tip.clone();
        take_in_rewrite(&repo, opts, tree, &mut before, &branch, remote_tip.as_deref(), report)?;
        let local = rev(git, vault, "HEAD")?;
        // SYNC-143: before anything is touched (no fast-forward, merge, rebase or reset yet, and no push after it): two names of the result that this disk takes as one stop the sync, also
        // when the remote is level with `HEAD` or behind it and the pair is old
        same_name::refuse_result(git, vault, local.as_deref(), remote_tip.as_deref())?;
        if let Some(theirs) = remote_tip {
            if local.as_deref() != Some(theirs.as_str()) {
                // SYNC-238: before anything commits or writes a file
                stop_at_kept_files(git, vault, Heads { local: local.as_deref(), theirs: &theirs }, report)?;
                if commit_clashes(git, vault, opts, tree, &ident, &held, Heads { local: local.as_deref(), theirs: &theirs })? {
                    note_drives(git, vault, report);
                }
                let local = rev(git, vault, "HEAD")?;
                tracing::info_span!("flow.git_sync.integrate", peer = "git").in_scope(|| integrate(git, vault, opts, &ident, Heads { local: local.as_deref(), theirs: &theirs }, tree, report))?;
                // another machine may have set LFS up (SYNC-019)
                tracing::info_span!("flow.git_sync.lfs_guard", peer = "git").in_scope(|| lfs::guard(git, vault))?;
            }
        }
        if rev(git, vault, "HEAD")?.is_none() {
            // an empty repository and an empty remote: nothing to push yet
            return Ok(());
        }
        // SYNC-120, #1465: a bad merge that an older Shale or a crash left is repaired here, before anything is checked or sent
        foreign::before_push(git, vault, opts, &ident, tree, tracked.as_deref(), report)?;
        if push_checked(git, vault, opts, (&branch, tracked), attempt == 2, report)? {
            return Ok(());
        }
    }
    Ok(())
}

/// Check what a push would send and push it (SYNC-092, SYNC-236). False: the remote moved on, try again.
fn push_checked(git: &Git, vault: &Path, opts: &Options, (branch, tracked): (&str, Option<String>), last_try: bool, report: &mut Report) -> Result<bool, String> {
    // SYNC-236: what is checked is the very commit that is pushed: its name is taken here and the push sends that name
    let Some(tip) = rev(git, vault, "HEAD")? else { return Ok(true) };
    let push_base = known_to_the_push_address(git, vault, branch, tracked)?;
    let unpushed = guard::unpushed(git, vault, push_base.as_deref(), &tip)?;
    report.unportable = super::names::unportable(vault, &unpushed);
    // SYNC-241: with the switch on the check does not run; SYNC-242: the address is looked at again right before the push
    if report.own_server == own_server::Standing::On {
        if own_server::check(git, vault) != own_server::Standing::On {
            return Err("the address of the server changed while the sync ran: nothing was sent".into());
        }
    } else {
        // SYNC-092: what the push would send, checked for personal data; the files already committed are found here
        for f in guard::findings(git, vault, &opts.private_folders, &unpushed, true) {
            if !report.blocked.iter().any(|b| b.committed && b.at == f.at) {
                report.blocked.push(f);
            }
        }
        if report.blocked.iter().any(|f| f.committed) {
            return Ok(true);
        }
    }
    // SYNC-021: the files first, so the pointers never reach the remote without them
    if lfs::in_use(vault) {
        tracing::info_span!("flow.git_sync.lfs_push", peer = "remote").in_scope(|| lfs::push(git, vault, &tip, push_base.as_deref(), branch, &crate::busy::Cancel::default()))?;
    }
    let spec = format!("{tip}:refs/heads/{branch}");
    // SYNC-012: never forced
    let push = tracing::info_span!("flow.git_sync.push", peer = "remote").in_scope(|| transfer::push(git, vault, &[], spec.as_ref()))?;
    if push.ok {
        report.pushed = true;
        // (a push of a commit by its name does not set the branch to follow the remote's by itself)
        let follow = format!("--set-upstream-to={REMOTE}/{branch}");
        if let Err(e) = git.ok(vault, args!["branch", "--quiet", follow, branch]) {
            tracing::warn!("the branch could not be set to follow the remote: {e}");
        }
        // what is on the remote now is this device's: the note moves on to it (it would say "none" after a first push to an empty remote)
        // (the tip the push moved, not HEAD: a snapshot may have committed since)
        if let Some(tip) = rev(git, vault, &format!("refs/remotes/{REMOTE}/{branch}"))? {
            taken_in::moved_on(git, vault, branch, &tip, false)?;
        }
        return Ok(true);
    }
    let rejected = ["rejected", "fetch first", "non-fast-forward"].iter().any(|w| push.stderr.contains(w));
    if !rejected || last_try {
        return Err(format!("git push: {}", push.stderr));
    }
    Ok(false)
}

/// CHAT-449: the rewrite of another device, if there is one, is taken in; then the note of the tip taken in moves on to the remote's (SEC-033, SYNC-128), and so does
/// `before`, which the next attempt compares with. The note moves on after a rewrite was taken in, after none was found, and when the device is level with the
/// remote already (the person pulled by hand: nothing of its own that a marker could delete, nothing to merge back).
fn take_in_rewrite(repo: &history::Repo, opts: &Options, tree: &TreeLock, before: &mut Option<String>, branch: &str, remote_tip: Option<&str>, report: &mut Report) -> Result<(), String> {
    let (git, vault) = (&repo.git, repo.vault.as_path());
    let Some(theirs) = remote_tip else { return Ok(()) };
    let mut rewrote = false;
    if rev(git, vault, "HEAD")?.as_deref() != Some(theirs) {
        let mut adopted = purge::Adopted::default();
        rewrote = tracing::info_span!("flow.git_sync.adopt", peer = "git").in_scope(|| purge::adopt(repo, opts, tree, before.as_deref(), theirs, &mut adopted))?;
        if rewrote {
            report.wrote();
        }
        absorb(report, Saved { copies: std::mem::take(&mut adopted.kept), shelved: std::mem::take(&mut adopted.shelved) });
        report.stashes_with_deleted_text = report.stashes_with_deleted_text.max(adopted.stashes);
        if !adopted.remains.is_empty() || !adopted.refused.is_empty() {
            report.purge_left = Some(note_left(vault, &adopted));
        }
    }
    taken_in::moved_on(git, vault, branch, theirs, rewrote)?;
    *before = Some(theirs.to_string());
    Ok(())
}
/// Step 1 of a sync: everything is committed (SYNC-006); the files the holding window keeps back
/// and whether the vault has a remote, for the steps after it.
fn commit_local(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock, ident: &[String], report: &mut Report) -> Result<(Vec<PathBuf>, bool), String> {
    let commit_local = tracing::info_span!("flow.git_sync.commit_local", peer = "git").entered();
    let held = opts.holding.as_ref().map(|h| holding::held(vault, h)).unwrap_or_default();
    {
        // giving a note its name back is a write in the vault: the lock is held for this step only (SYNC-146)
        let held = tree.hold();
        if git::settle_hidden_names(&held, vault, &|rel| git::tracks_below(git, vault, rel))? {
            report.wrote();
        }
    }
    // SYNC-143: the names of a pair that this disk takes as one (a clone, an older Shale, a vault moved here) are in no commit: what was staged for them goes back to `HEAD`, and the add leaves them out
    let pair_names = same_name::head_pair_names(git, vault)?;
    // SYNC-153: before anything replaces what is staged
    {
        // held over the look, the keep and the reset of the index, not over the add (SYNC-146)
        let tree = tree.hold();
        staged::keep(&tree, git, vault, &[])?;
        same_name::unstage(git, vault, &pair_names)?;
    }
    let has_remote = git.run(vault, args!["remote", "get-url", REMOTE])?.ok;
    if has_remote {
        record_trail(git, vault, opts, tree, report);
        report.own_server = own_server::check(git, vault);
    }
    let mut add: Vec<OsString> = ["add", "-A", "--"].iter().chain(git::WHOLE_VAULT).map(OsString::from).collect();
    add.extend(git::temp_excludes().into_iter().map(OsString::from));
    add.extend(held.iter().map(|p| literal_exclude(p)));
    add.extend(pair_names.iter().map(|p| literal_exclude(p)));
    // SYNC-243: the switch went off and `state.json` was not written again yet: the file as it is does not go into a commit
    if own_server::needs_resave(vault) {
        add.push(literal_exclude(&Path::new(".shale").join(crate::vault_state::STATE_FILE)));
    }
    let add: Vec<&OsStr> = add.iter().map(OsString::as_os_str).collect();
    git.ok(vault, &add)?;
    git::drives::check_staged(git, vault)?;
    // SYNC-092: with a remote, a file that may hold personal data and was not checked is not committed
    if has_remote && report.own_server != own_server::Standing::On {
        let held_back = guard::findings(git, vault, &opts.private_folders, &guard::staged(git, vault)?, false);
        // SYNC-237: looked for while the held files are still staged
        let moves = held_moves::find(git, vault, &held_back, &opts.private_folders)?;
        guard::hold_back(git, vault, &held_back)?;
        held_moves::hold_back(git, vault, &moves)?;
        report.blocked = held_back;
        report.held_moves = moves;
    }
    let staged = git.ok(vault, args!["diff", "--cached", "--name-only", "-z"])?;
    report.committed = staged.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).count();
    if report.committed > 0 {
        let msg = opts.message(&format!("Sync from {}: {} file(s)", opts.host, report.committed), history::Reason::Sync);
        commit(git, vault, ident, &["commit", "--quiet", "-m", &msg])?;
    }
    // SYNC-264: noted as soon as it is committed, so that a sync that fails later (a push, a merge) leaves a new drive known
    if report.committed > 0 || !git::drives::noted(vault) {
        note_drives(git, vault, report);
    }
    drop(commit_local);
    Ok((held, has_remote))
}

/// SYNC-264: note which folders are drives of their own. A failure is said and never stops the sync.
fn note_drives(git: &Git, vault: &Path, report: &mut Report) {
    report.drives_problem = git::drives::note(git, vault).err();
}

/// SYNC-220: the trail of private notes, before the commit that takes it along. It never stops the
/// sync (SYNC-226).
fn record_trail(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock, report: &mut Report) {
    match super::trail::record(git, vault, &opts.host, tree) {
        Ok(done) => {
            if done.wrote {
                report.wrote();
            }
            report.trail_stale = done.stale;
            report.trail_left_out = done.left_out;
        }
        Err(e) => {
            tracing::warn!("the trail of private notes was not written: {e}");
            report.trail_problem = Some(e);
            // how far the write got is not known
            report.wrote();
        }
    }
}

/// What a rewrite taken in could not clean (CHAT-571): written into the report of the purge on this device (the settings show it until it is dismissed) and said in a line for the
/// sync's summary. It names notes and counts, never a text.
fn note_left(vault: &Path, adopted: &purge::Adopted) -> String {
    let versions: usize = adopted.remains.iter().map(|r| r.versions).sum();
    let wrote = purge::store_dir(vault).and_then(|dir| purge::write_report(&dir, &adopted.remains, &adopted.refused, crate::time::now()).map_err(|e| e.to_string()));
    let what = format!("{versions} version(s) of notes and {} path(s) of a rewrite of the history could not be cleaned of a deleted chat message", adopted.refused.len());
    match wrote {
        Ok(()) => format!("{what}; the report is in Settings → Add-ons → Matrix → Deleted messages"),
        Err(e) => format!("{what}; the report could not be kept ({e})"),
    }
}

/// A held file (CHAT-443) that the remote changed too is committed now: a merge never overwrites an uncommitted file,
/// and the file must not be lost or turned into a conflict copy later. Nothing else of the holding window ends. True: it committed.
pub(super) fn commit_clashes(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock, ident: &[String], held: &[PathBuf], heads: Heads) -> Result<bool, String> {
    let Heads { local, theirs } = heads;
    if held.is_empty() {
        return Ok(false);
    }
    let changed = match local {
        Some(l) => git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", l, theirs])?,
        None => git.ok(vault, args!["ls-tree", "-r", "--name-only", "-z", theirs])?,
    };
    let changed = names::paths(&changed.stdout)?;
    // (SYNC-143: never the name of a pair that this disk takes as one)
    let pair_names = same_name::head_pair_names(git, vault)?;
    let clash: Vec<&PathBuf> = held.iter().filter(|p| changed.contains(p) && !pair_names.contains(p)).collect();
    if clash.is_empty() {
        return Ok(false);
    }
    let specs: Vec<OsString> = clash.iter().map(|p| names::literal(p)).collect();
    // held over the keep and the add that replaces what is staged
    let held_tree = tree.hold();
    staged::keep(&held_tree, git, vault, &[&specs])?;
    let with = |first: &[&'static str]| -> Vec<OsString> { first.iter().map(OsString::from).chain(specs.iter().cloned()).collect() };
    let (add, reset) = (with(&["add", "-A", "--"]), with(&["reset", "--quiet", "--"]));
    git.ok(vault, &add.iter().map(OsString::as_os_str).collect::<Vec<_>>())?;
    // SYNC-264: a drive that went since the first look is no deletion here either, and nothing of the held files stays staged for the next commit
    if let Err(why) = git::drives::check_staged(git, vault) {
        git.ok(vault, &reset.iter().map(OsString::as_os_str).collect::<Vec<_>>())?;
        return Err(why);
    }
    drop(held_tree);
    let msg = opts.message(&format!("Sync from {}: {} held file(s) the remote changed too", opts.host, clash.len()), history::Reason::Sync);
    commit(git, vault, ident, &["commit", "--quiet", "-m", &msg])?;
    Ok(true)
}

/// A file that stays here (SYNC-236, SYNC-237) and that the other side changed too is never overwritten, never sent and never turned into a copy: the sync
/// stops before anything is touched and says which file (SYNC-238).
fn stop_at_kept_files(git: &Git, vault: &Path, heads: Heads, report: &Report) -> Result<(), String> {
    let kept: Vec<&PathBuf> = report.blocked.iter().filter(|f| !f.committed).map(|f| &f.at).chain(report.held_moves.iter().map(|m| &m.to)).collect();
    if kept.is_empty() {
        return Ok(());
    }
    let Heads { local, theirs } = heads;
    let changed = match local {
        // what the other side changed since the two parted; without a common commit: all that differs
        Some(l) => {
            let since = format!("{l}...{theirs}");
            git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", since]).or_else(|_| git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", l, theirs]))?
        }
        None => git.ok(vault, args!["ls-tree", "-r", "--name-only", "-z", theirs])?,
    };
    // (names compared without case, and a file against a folder of the same name)
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let changed: Vec<PathBuf> = names::paths(&changed.stdout)?.iter().map(|p| lower(p)).collect();
    let clash = kept.iter().find(|k| {
        let k = lower(k);
        changed.iter().any(|c| c.starts_with(&k) || k.starts_with(c))
    });
    match clash {
        Some(path) => Err(format!(
            "“{}” stays on this computer until you check it, and the other side changed it too: nothing was merged. Rename it (the server's version then comes in and yours stays beside it), or check it and choose “Push anyway” (Settings → Add-ons → Sync)",
            names::show(path)
        )),
        None => Ok(()),
    }
}

/// The commit the server that is pushed to is known to hold (SYNC-236): what git tracks of the remote, when it pushes where it fetches from. With another push address the
/// server there is asked; when that cannot tell (several addresses, a commit this device does not have) it is `None`, and everything that would be sent is checked.
fn known_to_the_push_address(git: &Git, vault: &Path, branch: &str, tracked: Option<String>) -> Result<Option<String>, String> {
    let fetched = git.ok(vault, args!["remote", "get-url", "--all", REMOTE])?.text();
    let pushed = git.ok(vault, args!["remote", "get-url", "--push", "--all", REMOTE])?.text();
    if fetched == pushed {
        return Ok(tracked);
    }
    let [address] = pushed.lines().collect::<Vec<_>>()[..] else { return Ok(None) };
    let listed = transfer::ls_remote(git, vault, Some(address), &[], args![format!("refs/heads/{branch}")])?;
    if !listed.ok {
        return Err(format!("git ls-remote: {}", listed.stderr));
    }
    match listed.text().split_whitespace().next() {
        Some(id) => rev(git, vault, &format!("{id}^{{commit}}")),
        None => Ok(None),
    }
}

/// A fresh repository connected to a remote whose branch has another name (`master` here,
/// `main` there): follow the remote's default branch instead of pushing a second branch.
fn align_branch(git: &Git, vault: &Path, branch: &str) -> Result<String, String> {
    if rev(git, vault, &format!("refs/remotes/{REMOTE}/{branch}"))?.is_some() {
        return Ok(branch.to_string());
    }
    let o = transfer::ls_remote(git, vault, None, args!["--symref"], args!["HEAD"])?;
    let theirs = o.text().lines().find_map(|l| l.strip_prefix("ref: refs/heads/").and_then(|r| r.split('\t').next()).map(str::to_string));
    let Some(theirs) = theirs.filter(|t| t != branch) else { return Ok(branch.to_string()) };
    if rev(git, vault, &format!("refs/remotes/{REMOTE}/{theirs}"))?.is_none() || rev(git, vault, &format!("refs/heads/{theirs}"))?.is_some() {
        return Ok(branch.to_string());
    }
    if rev(git, vault, "HEAD")?.is_none() {
        git.ok(vault, args!["symbolic-ref", "HEAD", format!("refs/heads/{theirs}")])?;
    } else {
        git.ok(vault, args!["branch", "-m", branch, &theirs])?;
    }
    Ok(theirs)
}

/// The two sides of an integration: our commit (None: no commits yet) and the remote's.
#[derive(Clone, Copy)]
pub(super) struct Heads<'a> {
    pub(super) local: Option<&'a str>,
    pub(super) theirs: &'a str,
}

/// Bring the remote commit `theirs` into HEAD: fast-forward or merge, conflicts as copies.
fn integrate(git: &Git, vault: &Path, opts: &Options, ident: &[String], heads: Heads, tree: &TreeLock, report: &mut Report) -> Result<(), String> {
    let Heads { local, theirs } = heads;
    if let Some(l) = local {
        if git.run(vault, args!["merge-base", "--is-ancestor", theirs, l])?.ok {
            return Ok(()); // the remote is behind: just push
        }
    }
    // from here on git writes the files of the remote's commit
    report.wrote();
    let held = tree.hold();
    let done = integrate_held(&held, git, vault, opts, ident, heads, report);
    // the files may have changed, also when it ended with an error: a path that a writer worked out before this hold is worked out again (SYNC-145)
    held.moved();
    done
}

/// [`integrate`] under the lock of the vault's files.
fn integrate_held(tree: &git::TreeGuard, git: &Git, vault: &Path, opts: &Options, ident: &[String], heads: Heads, report: &mut Report) -> Result<(), String> {
    let Heads { local, theirs } = heads;
    // SYNC-121: an ignored file of this device that the incoming commit has too is kept as a copy first
    let kept = git::incoming::keep_clashing(git, vault, &opts.stamp, theirs)?;
    // (in the report at once: an error later must not hide that a copy was made)
    let kept_pairs = git::incoming::all_pairs(&kept);
    absorb(report, Saved { copies: git::incoming::new_pairs(&kept), shelved: vec![] });
    let fast = match local {
        None => true,
        Some(l) => git.run(vault, args!["merge-base", "--is-ancestor", l, theirs])?.ok,
    };
    // SYNC-143: a `HEAD` that holds a pair is never fast-forwarded: the merge keeps the text of the one file first (a merge commit that was not needed is accepted)
    let fast = fast && same_name::head_pairs(git, vault)?.is_empty();
    if fast {
        // SYNC-200: a note first, so a fast-forward that fails or is ended in the middle is put right and nothing is committed before that
        if let Some(l) = local {
            interrupted::begin_ff(git, vault, l, theirs, &kept_pairs)?;
        }
        if let Err(e) = tracing::info_span!("flow.git_sync.fast_forward", peer = "git").in_scope(|| git.ok(vault, args!["merge", "--ff-only", "--quiet", theirs])) {
            if local.is_some() {
                let mut saved = Saved::default();
                let back = interrupted::put_right(tree, git, vault, &opts.stamp, &mut saved);
                absorb(report, saved);
                back.map_err(|back| format!("{e} ({back})"))?;
            }
            return Err(e);
        }
        interrupted::end(git, vault)?;
    } else {
        merge_in(tree, git, vault, (opts, ident), Heads { local, theirs }, &kept_pairs, report)?;
    }
    let new = rev(git, vault, "HEAD")?.ok_or("HEAD vanished after merging")?;
    let changed = match local {
        Some(l) => git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", l, &new])?,
        None => git.ok(vault, args!["ls-tree", "-r", "--name-only", "-z", &new])?,
    };
    for name in names::paths(&changed.stdout)? {
        if !report.changed.contains(&name) {
            report.changed.push(name);
        }
    }
    // the merge is done and its files are in the report: without the days the markers get today's (PPL-051), a sync never fails for them
    if let Some(l) = local {
        match crate::git::history::commit_days(git, vault, l, &new) {
            Ok(days) => report.days.extend(days),
            Err(e) => tracing::warn!("the days of the incoming changes could not be read: {e}"),
        }
    }
    Ok(())
}

/// The merge of `theirs` into `local` that the sync makes (SYNC-007): git merges with `--no-commit`, so that the result is looked at **before** it is committed (SYNC-120, #1465:
/// `foreign::check_merge`, for a clean merge here, for a conflict in `resolve` after its `git add`); the note of the merge (SYNC-124) is removed only after the commit or a
/// successful undo. A check or a commit that fails goes through the one undo, `undo_failed_merge`. A merge that stops before the commit (the program ends) is undone by
/// `interrupted::recover` at the next sync, a clean one too: `save_edits` knows the merged texts through git's own merge tree.
fn merge_in(tree: &git::TreeGuard, git: &Git, vault: &Path, (opts, ident): (&Options, &[String]), heads: Heads, kept: &[(PathBuf, PathBuf)], report: &mut Report) -> Result<(), String> {
    let Heads { local, theirs } = heads;
    let msg = opts.message(&format!("Sync from {}: merge", opts.host), history::Reason::Merge);
    let all: Vec<&OsStr> = ident.iter().map(OsStr::new).chain(["merge", "--no-ff", "--no-commit", "--no-edit", "--quiet", "--allow-unrelated-histories", "-X", "no-renames", "-m", msg.as_str(), theirs].into_iter().map(OsStr::new)).collect();
    // SYNC-143: `HEAD` holds a pair of names that this disk takes as one, the one file stands for both, and the other device has renamed one away: the file's names are written into the
    // note first (a cut-off puts the file back), then its text is kept as a copy unless `HEAD` has it, and only then is the file removed (git takes a missing file as no obstacle)
    let pairs = same_name::head_pairs(git, vault)?;
    let pair_names = same_name::members(&pairs);
    let released = same_name::present_files(vault, &pair_names)?;
    // SYNC-124: a note of our own, so a merge that is cut off (the window closed, a crash) is recognised and undone at the next sync
    if let Some(l) = local {
        interrupted::begin(git, vault, l, theirs, kept, &released)?;
    }
    if !released.is_empty() {
        release_pair_files(git, vault, opts, &pairs, &released, report)?;
    }
    let m = tracing::info_span!("flow.git_sync.merge", peer = "git").in_scope(|| git.run(vault, &all))?;
    if !merge_going(git, vault)? {
        // refused before touching anything (e.g. a changed file it would overwrite)
        let why = if m.ok { "git merge did not start a merge".to_string() } else { format!("git merge: {}", m.stderr) };
        // (the file that was removed for the merge is written again first; when that fails the note stays, and the next sync does it)
        if let Err(back) = same_name::write_missing(git, vault, &released) {
            return Err(format!("{why} (and {back}; the next sync puts the file back)"));
        }
        // SYNC-200: a merge that failed while it wrote the files leaves no `MERGE_HEAD` but files removed or replaced
        if local.is_some() {
            let mut saved = Saved::default();
            let back = interrupted::put_right(tree, git, vault, &opts.stamp, &mut saved);
            absorb(report, saved);
            back.map_err(|back| format!("{why} ({back})"))?;
        }
        return Err(why);
    }
    // SYNC-143: a name of the old pair that the merge left unchanged in the index is not written by it: it is written from the index now, before anything is counted or committed
    same_name::write_missing(git, vault, &pair_names).map_err(|e| undo_failed_merge(tree, git, vault, Failed::plain(vault, e), kept, &released))?;
    if m.ok {
        // (a clean merge stops before its commit: `--no-commit`)
        finish_clean(tree, git, vault, opts, ident, report, &msg).map_err(|e| undo_failed_merge(tree, git, vault, e, kept, &released))?;
    } else {
        let seen = merge_fingerprints(git, vault)?;
        tracing::info_span!("flow.git_sync.resolve", peer = "git").in_scope(|| resolve(tree, git, vault, opts, ident, report, &seen)).map_err(|e| undo_failed_merge(tree, git, vault, e, kept, &released))?;
    }
    interrupted::end(git, vault)
}

/// SYNC-143: the text of the one file of a pair that was removed for the merge is kept (`same_name::release`) and the file removed; the copies are in the report at once. When
/// anything fails nothing is merged: the files that were removed are written again, and the note goes.
fn release_pair_files(git: &Git, vault: &Path, opts: &Options, pairs: &[same_name::Pair], released: &[PathBuf], report: &mut Report) -> Result<(), String> {
    let mut copies = vec![];
    let done = same_name::release(git, vault, &opts.stamp, pairs, released, &mut copies);
    absorb(report, Saved { copies, shelved: vec![] });
    match done {
        Ok(()) => Ok(()),
        Err(e) => Err(match same_name::write_missing(git, vault, released).and_then(|()| interrupted::end(git, vault)) {
            Ok(()) => e,
            Err(why) => format!("{e} (and {why}; the next sync puts the file back)"),
        }),
    }
}

/// Is a merge going in the vault (`MERGE_HEAD` is there)?
fn merge_going(git: &Git, vault: &Path) -> Result<bool, String> {
    Ok(vault.join(git.ok(vault, args!["rev-parse", "--git-path", "MERGE_HEAD"])?.text()).exists())
}

/// The message of a merge that is left going, and not undone, for the next sync (`interrupted::recover`).
fn left_going(message: &str, why: &str) -> String {
    format!("{message} (the merge was NOT undone: {why}; the next sync keeps your texts as copies first and then undoes the merge)")
}

/// The merge went wrong while its conflicts were settled (`resolve` failed). SYNC-123: the undo is checked, and the message says what is true. #1432: when a
/// conflicted file holds a text that is kept nowhere else (`Failed::unkept`, found by `resolve` by looking at every file: tries used up, a copy that could not be
/// written, a file saved after it was settled or before its turn), `git merge --abort` would put the commit's text over it, so nothing is undone, and the note of
/// the merge stays: the next sync finds the merge going (`interrupted::recover`), keeps that text as a copy first (`incoming::save_edits`, SYNC-124) and then
/// resets the tree. **A text that was kept as a conflict copy is safe only if the copy survives the abort**, and `git merge --abort` deletes a file that is in the index
/// and not in `HEAD`, which `git add` made every copy of this run: so, while the merge is still going (`MERGE_HEAD`; if the commit went through, the index is not touched and the
/// abort says that there is nothing to undo), **(1)** every copy made in this run is taken out of the index, **(2)** it is shown that none is in the index or in `HEAD` and each is a
/// plain file (`copy_undo::keep_out_of_abort`), and **(3)** `first_unkept` looks at the files once more, as the last thing before the abort. If any of this cannot be shown, or a git
/// call fails, there is no abort, the note stays and the message says so, as for an edit kept nowhere else. After a successful undo the copies are untracked files (the report
/// names them, `Made::kept`); the next sync commits them.
fn undo_failed_merge(tree: &TreeGuard, git: &Git, vault: &Path, e: Failed, kept: &[(PathBuf, PathBuf)], released: &[PathBuf]) -> String {
    let Failed { message, unkept, copies, reused, recheck } = e;
    if let Some(path) = unkept {
        return left_going(&message, &format!("“{}” holds a text that is kept nowhere else and the undo would replace it", names::show(&path)));
    }
    match merge_going(git, vault) {
        Ok(false) => {}
        Ok(true) => {
            if let Err(why) = prepare_abort(git, vault, &copies, &reused, &recheck) {
                return left_going(&message, &why);
            }
        }
        Err(why) => return left_going(&message, &format!("git could not say whether a merge is going: {why}")),
    }
    match git.run(vault, args!["merge", "--abort"]) {
        Ok(o) if o.ok => {
            // PPL-062: an undone merge removes the waiting files it wrote, and only those; the note holds our values again
            for (file, bytes) in &recheck.waiting {
                if let Err(e) = store::remove(tree, vault, file, bytes) {
                    tracing::warn!("the waiting file {} of the undone merge stays: {e}", file.display());
                }
            }
            // an ignored file of this device that the merge had replaced is back under its own name (SYNC-121); when that fails the note stays, and the next sync does it
            // (SYNC-143: the one file that was removed for the merge is written again, from the index, which is `HEAD`'s after the abort)
            match git::incoming::restore_kept(vault, kept).and_then(|()| same_name::write_missing(git, vault, released)) {
                Ok(()) => {
                    let _ = interrupted::end(git, vault);
                    format!("{message} (the merge was undone; local changes are in the last commit)")
                }
                Err(why) => format!("{message} (the merge was undone, but {why}; the next sync puts the file back)"),
            }
        }
        Ok(o) => format!("{message} (the merge could NOT be undone: {}; the next sync tries again, or run `git merge --abort` in the vault folder)", o.stderr),
        Err(u) => format!("{message} (the merge could NOT be undone: {u}; the next sync tries again, or run `git merge --abort` in the vault folder)"),
    }
}

/// What must be true right before `git merge --abort`: the copies of this run are out of the index and shown safe (`copy_undo::keep_out_of_abort`), and then, as the last thing,
/// no conflicted file holds a text kept nowhere else (`Recheck::first_unkept`). The error is the reason, in words.
fn prepare_abort(git: &Git, vault: &Path, copies: &[PathBuf], reused: &[PathBuf], recheck: &Recheck) -> Result<(), String> {
    copy_undo::keep_out_of_abort(git, vault, copies, reused)?;
    match recheck.first_unkept() {
        Some(path) => Err(format!("“{}” holds a text that is kept nowhere else and the undo would replace it", names::show(&path))),
        None => Ok(()),
    }
}

/// Resolve every conflicted path without markers (SYNC-008…SYNC-010) and commit the merge. The files are settled one by one by `conflict_file::settle`
/// (#1432). When anything fails (a git call, a link, a write, the `git add`, the commit), every conflicted file is looked at once, right before the caller undoes the
/// merge (`conflict_file::first_unkept`): `Failed::unkept` names the first one that holds a text kept nowhere else, and then the caller must not undo the merge.
/// A copy that keeps an edit is `git add`ed, and `git merge --abort` deletes such a file: `Failed::copies` (every copy made in this run) and `Failed::reused` are what the
/// caller takes out of the index, and shows safe, before the abort (`undo_failed_merge`, `copy_undo`); `Failed::recheck` is the look it takes after that, as its last step.
/// If the commit itself went through and only a later step failed, `MERGE_HEAD` is gone: the undo then fails ("there is no merge to abort") and says so, and the
/// next sync finds the note stale and removes it; nothing is replaced. The few microseconds between the look and the undo stay open (see `first_unkept`).
pub(super) fn resolve(tree: &git::TreeGuard, git: &Git, vault: &Path, opts: &Options, ident: &[String], report: &mut Report, seen: &BTreeMap<PathBuf, Option<u64>>) -> Result<(), Failed> {
    let mut made = Made { tree, vault, opts, add: vec![], taken: vec![], reused: vec![], conflicted: seen, safe: BTreeMap::new(), waiting: vec![], report };
    let mut unmerged: Vec<PathBuf> = vec![];
    match settle_all(git, vault, ident, &mut made, seen, &mut unmerged) {
        Ok(()) => Ok(()),
        // (`unkept` is the first look; the undo looks again, as its last step, after the copies are out of the index: `Failed::recheck`)
        Err(message) => Err(Failed { message, unkept: conflict_file::first_unkept(&made, seen, &unmerged), copies: made.taken.clone(), reused: made.reused.clone(), recheck: Box::new(Recheck::of(&made, seen, &unmerged)) }),
    }
}

/// A clean merge before its commit: the person and group notes that both sides changed are checked and written again where git's text merge is not the merge of their
/// properties (SYNC-137), then `foreign::check_merge` looks at the result and the merge is committed. A failure is as one of [`resolve`].
fn finish_clean(tree: &git::TreeGuard, git: &Git, vault: &Path, opts: &Options, ident: &[String], report: &mut Report, msg: &str) -> Result<(), Failed> {
    let people = People::read(git, vault).map_err(|e| Failed::plain(vault, e))?;
    let mut changes = people.clean_merge(git, vault, &opts.host).map_err(|e| Failed::plain(vault, e))?;
    // what git wrote is what the index holds; a file that differs from it was saved by another program since (its text is then kept as a copy)
    let seen: BTreeMap<PathBuf, Option<u64>> = changes.iter().map(|c| (c.path.clone(), git.run(vault, args!["diff", "--quiet", "--", names::literal(&c.path)]).is_ok_and(|o| o.ok).then(|| digest(&vault.join(&c.path))).flatten())).collect();
    let unmerged: Vec<PathBuf> = seen.keys().cloned().collect();
    let mut made = Made { tree, vault, opts, add: vec![], taken: vec![], reused: vec![], conflicted: &seen, safe: BTreeMap::new(), waiting: vec![], report };
    let mut write = || -> Result<(), String> {
        for change in &mut changes {
            keep_waiting(git, &mut made, &people, change)?;
            conflict_file::settle(&mut made, &change.path, seen.get(&change.path).copied().flatten(), &change.wanted)?;
            made.add.push(change.path.clone());
            change.tell(made.report);
        }
        if !made.add.is_empty() {
            add_made(git, vault, &mut made)?;
        }
        foreign::check_merge(git, vault)?;
        commit(git, vault, ident, &["commit", "--quiet", "-m", msg]).map(|_| ())
    };
    write().map_err(|message| Failed { message, unkept: conflict_file::first_unkept(&made, &seen, &unmerged), copies: made.taken.clone(), reused: made.reused.clone(), recheck: Box::new(Recheck::of(&made, &seen, &unmerged)) })
}

/// PPL-062: this device's values of `change` are written as waiting files **before** the note is. When one cannot be written, or git would
/// not take it into the commit, none is kept that way and our side becomes the conflict copy of SYNC-133.
fn keep_waiting(git: &Git, made: &mut Made, people: &People, change: &mut Change) -> Result<(), String> {
    let Some(book) = people.book_of(&change.path).filter(|_| !change.waiting.is_empty()) else { return Ok(()) };
    let mut written = vec![];
    let all = change.waiting.iter().all(|record| match store::add(made.tree, made.vault, &book, record) {
        Ok(file) => {
            written.push(file);
            true
        }
        Err(e) => {
            tracing::warn!("a waiting value could not be written: {e}");
            false
        }
    });
    let paths: Vec<PathBuf> = written.iter().map(|(file, _)| file.clone()).collect();
    if all && git::ignore::ignored_among(git, made.vault, &paths)?.is_empty() {
        made.add.extend(paths);
        made.waiting.extend(written);
    } else {
        for (file, bytes) in &written {
            store::remove(made.tree, made.vault, file, bytes).map_err(|e| e.to_string())?;
        }
        change.waiting.clear();
        change.wanted.ours_copy = change.fallback.take();
    }
    Ok(())
}

/// Stage what was settled (the files and their copies).
fn add_made(git: &Git, vault: &Path, made: &mut Made) -> Result<(), String> {
    let add = std::mem::take(&mut made.add);
    // a conflict copy that lies in a folder git ignores (a tracked file there that both sides changed) stays a local file: `git add` would refuse it
    // (the names go to git as bytes on its standard input, so a name that is not UTF-8 or has a line break is recognised too)
    let ignored = git::ignore::ignored_among(git, vault, &add)?;
    let add: Vec<PathBuf> = add.into_iter().filter(|p| !ignored.contains(p)).collect();
    let specs: Vec<OsString> = add.iter().map(|p| names::literal(p)).collect();
    // (--force: a conflicted path that both sides track in a folder git ignores is no new file, but `git add` takes it for one)
    let mut a: Vec<&OsStr> = vec![OsStr::new("add"), OsStr::new("--force"), OsStr::new("--")];
    a.extend(specs.iter().map(OsString::as_os_str));
    git.ok(vault, &a).map(|_| ())
}

/// The work of [`resolve`]: settle the files, `git add`, commit. `unmerged` gets the paths git lists as unmerged.
fn settle_all(git: &Git, vault: &Path, ident: &[String], made: &mut Made, seen: &BTreeMap<PathBuf, Option<u64>>, listed: &mut Vec<PathBuf>) -> Result<(), String> {
    // path → stage → (mode, blob)
    let mut unmerged: BTreeMap<PathBuf, BTreeMap<u8, (String, String)>> = BTreeMap::new();
    let ls = git.ok(vault, args!["ls-files", "--unmerged", "-z"])?;
    for entry in ls.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let (meta, path) = names::ls_entry(entry)?;
        let mut it = meta.split(' ');
        let (mode, blob, stage) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next().unwrap_or(""));
        let stage: u8 = stage.parse().map_err(|_| "unexpected git ls-files output")?;
        unmerged.entry(path).or_default().insert(stage, (mode.to_string(), blob.to_string()));
    }
    listed.extend(unmerged.keys().cloned());
    if unmerged.is_empty() {
        return Err("git merge failed without conflicts".into());
    }
    let people = People::read(git, vault)?;
    for (path, stages) in &unmerged {
        if stages.values().any(|(mode, _)| !mode.starts_with("100")) {
            return Err(format!("“{}” is a link or submodule in conflict; resolve it with git", names::show(path)));
        }
        // everything git has to say first, then the file is touched (conflict_file)
        let mut change = wanted_for(git, vault, &people, path, stages, &made.opts.host)?;
        keep_waiting(git, made, &people, &mut change)?;
        let wanted = &change.wanted;
        conflict_file::settle(made, path, seen.get(path).copied().flatten(), wanted)?;
        change.tell(made.report);
        // both deleted (renamed apart): nothing to keep at this path
        if wanted.bytes.is_none() {
            // PPL-066: an answer beats a rename, so the file of the side that kept it goes from the folder too
            if people.is_waiting_file(path) {
                if let Some(left) = read_current(&vault.join(path))? {
                    store::remove(made.tree, vault, path, &left).map_err(|e| e.to_string())?;
                }
            }
            git.ok(vault, args!["rm", "--quiet", "--cached", "--ignore-unmatch", "--", names::literal(path)])?;
            continue;
        }
        made.add.push(path.clone());
    }
    add_made(git, vault, made)?;
    let n = made.report.conflicts.len();
    // SYNC-120, #1465: before the commit, never after it
    foreign::check_merge(git, vault)?;
    let msg = made.opts.message(&format!("Sync from {}: merge, {n} conflict copy/copies", made.opts.host), history::Reason::Merge);
    commit(git, vault, ident, &["commit", "--quiet", "-m", &msg])?;
    Ok(())
}

/// What git has to say about the conflicted `path` (its `stages` as `ls-files --unmerged` lists them): the bytes wanted at it and our side as a copy
/// (SYNC-008, SYNC-009, SYNC-022, OWN-025).
fn wanted_for(git: &Git, vault: &Path, people: &People, path: &Path, stages: &BTreeMap<u8, (String, String)>, device: &str) -> Result<Change, String> {
    let change = |wanted: Wanted| Change { path: path.to_path_buf(), wanted, differ: vec![], waiting: vec![], fallback: None };
    // the text of each side is the commit's own file, never git's stage: in a rename/rename conflict the stages hold the
    // merged text with conflict markers (#1380, SYNC-122)
    let side = |rev: &str| -> Result<Option<Vec<u8>>, String> {
        let o = git.run(vault, args!["rev-parse", "--verify", "--quiet", names::rev_path(rev, path)])?;
        if o.ok {
            Ok(Some(git.ok(vault, args!["cat-file", "blob", o.text()])?.stdout))
        } else {
            Ok(None)
        }
    };
    Ok(change(match (side("HEAD")?, side("MERGE_HEAD")?) {
        (Some(o), Some(t)) => {
            // two devices that changed different parts of a note with a check line make one note, no copy (OWN-025). The base is the file of the merge base at this very
            // path: all three stages must be here (in a rename/rename conflict stage 1 is of another path), else there is no merge and the copy is made as before.
            let merged = match (stages.get(&1), stages.get(&2), stages.get(&3)) {
                (Some((_, b)), Some(_), Some(_)) if path != Path::new(git::STATE_PATH) => own_merge::resolved(&names::show(path), Some(&git.ok(vault, args!["cat-file", "blob", b])?.stdout), &o, &t),
                _ => None,
            };
            // two devices that marked one line of a group block differently make one note too (SYNC-129)
            let merged = match (merged, stages.get(&1), stages.get(&2), stages.get(&3)) {
                (None, Some((_, b)), Some(_), Some(_)) if path != Path::new(git::STATE_PATH) && people.one_base() => block_merge::resolved(&names::show(path), &git.ok(vault, args!["cat-file", "blob", b])?.stdout, &o, &t),
                (m, ..) => m,
            };
            // a person or group note of an address book is merged by its properties (SYNC-130); `told`: the keys to tell about when it is not merged
            let mut told = vec![];
            if let (None, Some((_, b)), Some(_), Some(_)) = (&merged, stages.get(&1), stages.get(&2), stages.get(&3)) {
                if people.merges(path) {
                    match people_merge::merge(&git.ok(vault, args!["cat-file", "blob", b])?.stdout, &o, &t) {
                        Outcome::Merged { bytes, differ, values } => {
                            let waiting = people.waiting(path, &bytes, values, device);
                            let fallback = (!differ.is_empty()).then_some(o);
                            let ours_copy = fallback.clone().filter(|_| waiting.is_empty());
                            return Ok(Change { path: path.to_path_buf(), wanted: Wanted { bytes: Some(bytes), ours_copy }, differ, waiting, fallback });
                        }
                        Outcome::Refused { differ } => told = differ,
                        Outcome::Other => {}
                    }
                }
            }
            if path == Path::new(git::STATE_PATH) {
                Wanted { bytes: Some(o), ours_copy: None }
            } else if let Some(m) = merged {
                Wanted { bytes: Some(m), ours_copy: None }
            } else {
                // a pointer whose file this repository holds is written as the file, so a
                // copy of an LFS file is playable and goes back into LFS (SYNC-022)
                let differ = o != t;
                let bytes = Some(lfs::expand(git, vault, t));
                return Ok(Change { wanted: Wanted { bytes, ours_copy: differ.then(|| lfs::expand(git, vault, o)) }, differ: told, ..change(Wanted { bytes: None, ours_copy: None }) });
            }
        }
        // one side deleted it, the other changed it: keep the changed version (a changed version beats a deletion, SYNC-009, and so does a file that is deleted
        // meanwhile: `conflict_file::settle` makes it again)
        (Some(c), None) | (None, Some(c)) => {
            // PPL-066: one device answered (the file is gone), the other renamed the note (only the path in the file changed): the answer wins
            let was = match stages.get(&1) {
                Some((_, b)) if people.is_waiting_file(path) => Some(git.ok(vault, args!["cat-file", "blob", b])?.stdout),
                _ => None,
            };
            let renamed_only = was.is_some_and(|was| people.book_of(path).is_some_and(|book| only_the_note_differs(&was, &c, &book)));
            Wanted { bytes: (!renamed_only).then_some(c), ours_copy: None }
        }
        (None, None) => Wanted { bytes: None, ours_copy: None },
    }))
}

/// Whether two waiting files of the book `book` ask the same and differ in the note they name only.
fn only_the_note_differs(a: &[u8], b: &[u8], book: &Path) -> bool {
    match (store::parse(a, book), store::parse(b, book)) {
        (Ok(a), Ok(b)) => a == store::Record { note: a.note.clone(), ..b },
        _ => false,
    }
}

/// The lock in the vault's git folder (`shale-sync.lock`), held for the whole cycle (SYNC-126). The window's own lock lies in the
/// device's data folder, so two computers that open one vault on a network share do not meet it. `Ok(None)` and a note in the
/// report when this folder cannot hold a lock; an error when another sync holds it, or when a link lies at the lock's name (SEC-047).
pub(super) fn take_repo_lock(git: &Git, vault: &Path, report: &mut Report) -> Result<Option<crate::fsutil::FileLock>, String> {
    let path = vault.join(git.ok(vault, args!["rev-parse", "--git-path", "shale-sync.lock"])?.text());
    match open_repo_lock(&path)? {
        Ok(Some(lock)) => Ok(Some(lock)),
        Ok(None) => Err("Another computer or program is syncing this vault right now (the lock in the vault's .git folder is held); it is tried again at the next sync".into()),
        Err(e) => {
            report.no_lock = Some(e.to_string());
            Ok(None)
        }
    }
}

/// The lock file `path` of a git folder, never through a link: the outer error says that a link lies there, the inner result is the lock's.
pub(super) fn open_repo_lock(path: &Path) -> Result<std::io::Result<Option<crate::fsutil::FileLock>>, String> {
    crate::fsutil::refuse_link_at(path).map_err(|e| format!("could not lock the vault's git folder, so nothing was synced: {e}"))?;
    Ok(crate::fsutil::try_lock_file_in_place(path))
}

/// What the files that git left in conflict held when its merge ended, as a digest (None: not a plain file): `resolve` compares
/// before each write, so a text that another program or computer put there since is kept as a copy (SYNC-126).
pub(super) fn merge_fingerprints(git: &Git, vault: &Path) -> Result<BTreeMap<PathBuf, Option<u64>>, String> {
    let ls = git.ok(vault, args!["ls-files", "--unmerged", "-z"])?;
    let mut seen = BTreeMap::new();
    for entry in ls.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let (_, path) = names::ls_entry(entry)?;
        let at = digest(&vault.join(&path));
        seen.insert(path, at);
    }
    Ok(seen)
}

fn digest(path: &Path) -> Option<u64> {
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    crate::fsutil::read(path).ok().map(|bytes| digest_bytes(&bytes))
}

/// The digest of a text that `merge_fingerprints` and `conflict_file::settle` compare.
pub(super) fn digest_bytes(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// What an undo or a copy kept goes into the report at once: the copies as changed files and conflicts, the shelved files with their paths.
fn absorb(report: &mut Report, saved: Saved) {
    for (file, copy) in saved.copies {
        if !report.changed.contains(&copy) {
            report.changed.push(copy.clone());
        }
        report.conflicts.push((file, copy));
    }
    report.shelved.extend(saved.shelved);
}
