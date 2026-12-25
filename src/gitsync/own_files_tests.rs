//! The files Shale itself writes into the vault's git folder (SEC-047, SYNC-124, SYNC-126): no link below that folder is written through,
//! and for a git folder outside the vault, which confined git does not reach (SYNC-203), nothing is written there.

use super::interrupted_tests::cut_off;
use crate::git::tests::{read, write, Env, STAMP};
use crate::git::{incoming, Git};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

const MARKED: &[u8] = b"<<<<<<< mine\ntyped\n=======\nx\n>>>>>>> theirs\n";

/// The names (relative) and sizes of everything below `dir`, links not followed.
fn listing(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut all = vec![];
    let mut open = vec![dir.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                open.push(path.clone());
            }
            all.push((path.strip_prefix(dir).unwrap().to_path_buf(), if meta.is_dir() { 0 } else { meta.len() }));
        }
    }
    all.sort();
    all
}

#[cfg(target_os = "linux")]
fn lock(git: &Git, vault: &Path) -> Result<(), String> {
    super::cycle::take_repo_lock(git, vault, &mut super::Report::default()).map(drop)
}

fn shelve(git: &Git, vault: &Path) -> Result<PathBuf, String> {
    incoming::shelve(git, vault, STAMP, Path::new("sub/Note.md"), MARKED)
}

// spec: SEC-047, SYNC-126
#[test]
fn sec_047_a_link_at_the_lock_of_the_git_folder_stops_the_sync_and_its_target_is_not_made() {
    let env = Env::new("own-files-lock");
    let remote = env.bare();
    let vault = env.vault("a", &remote);
    write(&vault, "Note.md", "one\n");
    env.sync(&vault);
    write(&vault, "Note.md", "two\n");
    let outside = env.folder("outside");
    let at = vault.join(".git").join("shale-sync.lock");
    fs::remove_file(&at).unwrap();
    symlink(outside.join("made"), &at).unwrap();
    let head = env.git(&vault, &["rev-parse", "HEAD"]);
    let why = env.try_sync(&vault).expect_err("the sync stops");
    assert!(why.contains("a link") && why.contains("shale-sync.lock"), "{why}");
    assert_eq!(listing(&outside), vec![], "nothing was made through the link");
    assert_eq!((env.git(&vault, &["rev-parse", "HEAD"]), read(&vault, "Note.md")), (head, "two\n".to_string()), "nothing was synced");
    // without the link the next sync does its work
    fs::remove_file(&at).unwrap();
    assert!(env.sync(&vault).pushed);
}

// spec: SEC-047, SYNC-124
#[test]
fn sec_047_a_text_with_markers_is_not_put_away_through_a_link() {
    let env = Env::new("own-files-shelve");
    let vault = env.folder("vault");
    env.git(&vault, &["init", "--quiet"]);
    let outside = env.folder("outside");
    let git_dir = vault.join(".git");
    let stamp = STAMP.replace(' ', "-");
    let (top, stamped) = (git_dir.join("shale-recovered"), git_dir.join("shale-recovered").join(&stamp));
    // the folder itself, a folder below it, the file itself (to a file that holds the same text: that is no copy) and a numbered name
    fs::write(outside.join("same"), MARKED).unwrap();
    let taken = stamped.join("sub").join("Note.md");
    for (at, to) in [(top.clone(), outside.clone()), (stamped.join("sub"), outside.clone()), (taken.clone(), outside.join("same")), (taken.clone(), outside.join("made"))] {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        symlink(&to, &at).unwrap();
        let before = listing(&outside);
        let why = shelve(&env.git, &vault).expect_err("a link is not written through");
        assert!(why.contains("a link") && why.contains("could not keep “sub/Note.md”"), "{why}");
        assert_eq!(listing(&outside), before, "{}: nothing was written", at.display());
        fs::remove_dir_all(&top).or_else(|_| fs::remove_file(&top)).unwrap();
    }
    fs::create_dir_all(taken.parent().unwrap()).unwrap();
    fs::write(&taken, "another text").unwrap();
    symlink(outside.join("made"), stamped.join("sub").join("Note.md 2")).unwrap();
    let before = listing(&outside);
    shelve(&env.git, &vault).expect_err("a link at the numbered name");
    assert_eq!(listing(&outside), before);
}

// spec: SEC-047, SYNC-124
#[test]
fn sec_047_an_undo_that_cannot_put_the_marked_text_away_leaves_it_in_its_file() {
    let (env, _remote, b) = cut_off("own-files-undo");
    let typed = std::str::from_utf8(MARKED).unwrap();
    write(&b, "Note.md", typed);
    let outside = env.folder("outside");
    let at = b.join(".git").join("shale-recovered");
    symlink(&outside, &at).unwrap();
    let head = env.git(&b, &["rev-parse", "HEAD"]);
    let why = env.try_sync(&b).expect_err("the undo stops");
    assert!(why.contains("a link") && why.contains("Note.md"), "{why}");
    assert_eq!(read(&b, "Note.md"), typed, "the person's text is where it was");
    assert_eq!(env.git(&b, &["rev-parse", "HEAD"]), head);
    assert!(b.join(".git").join("MERGE_HEAD").exists() && b.join(".git").join("shale-merge.json").exists(), "nothing was undone");
    assert_eq!(listing(&outside), vec![]);
    fs::remove_file(&at).unwrap();
    let r = env.sync(&b);
    assert!(r.shelved.iter().any(|p| fs::read(p).unwrap() == MARKED), "{r:?}");
}

/// git without its confinement, for what confined git does not set up: a git folder outside the vault.
#[cfg(target_os = "linux")]
fn set_up(env: &Env, dir: &Path, args: &[&str]) -> String {
    let o = crate::program::unconfined("git", crate::program::Why::TestOnly).arg("-C").arg(dir).args(args).envs(env.git.env.iter().cloned()).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap().trim().to_string()
}

/// A repository with one commit in `env`'s folder `name`.
#[cfg(target_os = "linux")]
fn committed(env: &Env, name: &str, init: &[&str]) -> PathBuf {
    let vault = env.folder(name);
    set_up(env, &vault, init);
    write(&vault, "a.md", "a\n");
    set_up(env, &vault, &["add", "-A"]);
    set_up(env, &vault, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "x"]);
    vault
}

/// Confined git refuses these vaults, so Shale's own writes into their git folder never happen: nothing outside the vault changes.
// spec: SYNC-203, SEC-047
#[cfg(target_os = "linux")]
#[test]
fn sync_203_shale_writes_none_of_its_own_files_into_a_git_folder_outside_the_vault() {
    if !crate::sandbox::available() || Git::default().version().is_none() {
        eprintln!("skipping: no Landlock or no git here");
        return;
    }
    let env = Env::new("own-files-outside");
    let main = committed(&env, "main", &["init", "--quiet"]);
    set_up(&env, &main, &["worktree", "add", "--quiet", "-b", "other", "../linked"]);
    let linked = main.parent().unwrap().join("linked");
    let separate = committed(&env, "separate", &["init", "--quiet", "--separate-git-dir", "../store.git"]);
    let symlinked = committed(&env, "symlinked", &["init", "--quiet"]);
    let moved = symlinked.parent().unwrap().join("moved.git");
    fs::rename(symlinked.join(".git"), &moved).unwrap();
    symlink(&moved, symlinked.join(".git")).unwrap();
    let shared = committed(&env, "shared", &["init", "--quiet"]);
    let common = env.folder("common-only");
    write(&common, ".git/HEAD", "ref: refs/heads/main\n");
    write(&common, ".git/commondir", &format!("{}\n", shared.join(".git").display()));
    let store = main.parent().unwrap().join("store.git");
    let cases = [(&linked, main.clone()), (&separate, store), (&symlinked, moved.clone()), (&common, shared.clone())];
    for (vault, outside) in cases {
        crate::git::known::trust(vault).unwrap();
        let head = set_up(&env, vault, &["rev-parse", "HEAD"]);
        let before = listing(&outside);
        let name = vault.display();
        assert!(lock(&env.git, vault).is_err(), "{name}: the lock");
        assert!(shelve(&env.git, vault).is_err(), "{name}: shelve");
        assert!(super::interrupted::begin(&env.git, vault, &head, &head, &[], &[]).is_err(), "{name}: the note of a merge");
        assert_eq!(listing(&outside), before, "{name}: nothing outside the vault changed");
    }
}

/// The git folders of the usual setups, made in `env`, as (name, vault).
#[cfg(target_os = "linux")]
fn setups(env: &Env) -> Vec<(&'static str, PathBuf)> {
    let mut made = vec![];
    let main = committed(env, "main", &["init", "--quiet"]);
    set_up(env, &main, &["worktree", "add", "--quiet", "-b", "other", "../linked"]);
    made.push(("linked worktree", main.parent().unwrap().join("linked")));
    let module = committed(env, "module", &["init", "--quiet"]);
    let top = committed(env, "top", &["init", "--quiet"]);
    set_up(env, &top, &["-c", "protocol.file.allow=always", "submodule", "add", "--quiet", module.to_str().unwrap(), "sub"]);
    made.push(("submodule", top.join("sub")));
    made.push(("separate git folder inside", committed(env, "inside", &["init", "--quiet", "--separate-git-dir", ".store"])));
    made.push(("separate git folder outside", committed(env, "separate", &["init", "--quiet", "--separate-git-dir", "../store.git"])));
    let source = committed(env, "source", &["init", "--quiet"]);
    made.push(("new-workdir of a repository outside", new_workdir(env, &source, env.folder("workdir"))));
    let around = env.folder("around");
    let held = committed(env, "around/.source", &["init", "--quiet"]);
    made.push(("new-workdir of a repository inside", new_workdir(env, &held, around)));
    let lender = committed(env, "lender", &["init", "--quiet"]);
    let shared = env.folder("shared");
    set_up(env, &shared, &["clone", "--quiet", "--shared", lender.to_str().unwrap(), "."]);
    assert!(shared.join(".git/objects/info/alternates").is_file());
    made.push(("shared objects", shared));
    made
}

/// What `git-new-workdir` makes: a git folder in `vault` whose parts are links to those of the repository `source`, with its own `HEAD`.
#[cfg(target_os = "linux")]
fn new_workdir(env: &Env, source: &Path, vault: PathBuf) -> PathBuf {
    set_up(env, source, &["pack-refs", "--all"]);
    let (from, git_dir) = (source.join(".git"), vault.join(".git"));
    fs::create_dir_all(from.join("remotes")).unwrap();
    fs::create_dir_all(git_dir.join("logs")).unwrap();
    for part in ["config", "refs", "logs/refs", "objects", "info", "hooks", "packed-refs", "remotes", "rr-cache"] {
        symlink(from.join(part), git_dir.join(part)).unwrap();
    }
    fs::copy(from.join("HEAD"), git_dir.join("HEAD")).unwrap();
    set_up(env, &vault, &["checkout", "--quiet", "-f"]);
    vault
}

/// The lock, the putting away and the place of the merge note on the git folder of each setup, without git's confinement: what a system
/// that does not confine git does. No link of git's own is in the way.
// spec: SEC-047, SYNC-126
#[cfg(target_os = "linux")]
#[test]
fn sec_047_shales_own_files_work_in_the_git_folders_of_the_usual_setups() {
    let env = Env::new("own-files-setups");
    for (name, vault) in setups(&env) {
        let lock_at = vault.join(set_up(&env, &vault, &["rev-parse", "--git-path", "shale-sync.lock"]));
        let held = super::cycle::open_repo_lock(&lock_at).unwrap_or_else(|e| panic!("{name}: {e}")).unwrap();
        assert!(held.is_some(), "{name}: the lock");
        let git_dir = PathBuf::from(set_up(&env, &vault, &["rev-parse", "--absolute-git-dir"]));
        for _ in 0..2 {
            let kept = incoming::shelve_in(&git_dir, STAMP, Path::new("sub/Note.md"), MARKED).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(fs::read(&kept).unwrap(), MARKED, "{name}");
        }
        let note = vault.join(set_up(&env, &vault, &["rev-parse", "--git-path", "shale-merge.json"]));
        crate::fsutil::write_atomic(&note, b"{}").unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

/// The same setups with git confined to the vault, as a sync runs it: which of the three work, and where git refuses.
// spec: SYNC-203, SEC-047
#[cfg(target_os = "linux")]
#[test]
fn sync_203_the_usual_setups_behave_as_git_confined_to_the_vault_lets_them() {
    if !crate::sandbox::available() || Git::default().version().is_none() {
        eprintln!("skipping: no Landlock or no git here");
        return;
    }
    let env = Env::new("own-files-confined");
    let mut seen = vec![];
    for (name, vault) in setups(&env) {
        crate::git::known::trust(&vault).unwrap();
        let head = set_up(&env, &vault, &["rev-parse", "HEAD"]);
        let results = [lock(&env.git, &vault), shelve(&env.git, &vault).map(drop), super::interrupted::begin(&env.git, &vault, &head, &head, &[], &[])];
        for why in results.iter().filter_map(|r| r.as_ref().err()) {
            eprintln!("{name}: {why}");
        }
        seen.push((name, results.map(|r| r.map_or_else(|why| if why.contains("outside the vault") { "outside" } else { "other" }, |()| "works"))));
    }
    // the lock, the putting away and the merge note, in that order: as before SEC-047 covered these files (SYNC-203 decides what works)
    let (works, outside) = (["works"; 3], ["outside"; 3]);
    let expected = [
        ("linked worktree", outside),
        ("submodule", outside),
        ("separate git folder inside", works),
        ("separate git folder outside", outside),
        // git itself cannot read the linked configuration there
        ("new-workdir of a repository outside", ["other"; 3]),
        ("new-workdir of a repository inside", works),
        // the merge note needs the history, whose objects are lent from outside the vault
        ("shared objects", ["works", "works", "other"]),
    ];
    assert_eq!(seen, expected);
}
