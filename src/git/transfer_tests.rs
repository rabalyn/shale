//! A transfer against real git and repositories in folders: what is taken over, what is refused, and what a stop at each step leaves.

use super::super::http_server_tests::{basic, HttpServer};
use super::super::tests::{shale_binary, write, Env};
use super::*;
use std::fs;

/// Names the step at which [`reached`] ends the program.
pub(super) const STOP_AT: &str = "SHALE_TEST_TRANSFER_STOP";
const STOP_DIR: &str = "SHALE_TEST_TRANSFER_DIR";

fn commit(env: &Env, dir: &Path, name: &str, text: &str) -> String {
    write(dir, name, text);
    env.git(dir, &["add", "-A"]);
    env.git(dir, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", name]);
    env.git(dir, &["rev-parse", "HEAD"])
}

/// A bare remote with one commit on `main`, the work tree that made it, and a vault whose `origin` it is.
fn pair(env: &Env, init: &[&str]) -> (PathBuf, PathBuf, PathBuf) {
    let (remote, source, vault) = (env.folder("remote.git"), env.folder("source"), env.folder("vault"));
    for (dir, bare) in [(&remote, true), (&source, false), (&vault, false)] {
        let mut args = vec!["init", "--quiet"];
        args.extend(init);
        args.extend(bare.then_some("--bare"));
        env.git(dir, &args);
    }
    for dir in [&source, &vault] {
        env.git(dir, &["remote", "add", REMOTE, &remote.to_string_lossy()]);
    }
    commit(env, &source, "A.md", "a\n");
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    (remote, source, vault)
}

fn position(env: &Env, dir: &Path, name: &str) -> Option<String> {
    refs_of(&env.git, dir).unwrap().get(name).cloned()
}

fn transfer<'a>(env: &'a Env, vault: &'a Path) -> Transfer<'a> {
    let address = addresses(&env.git, vault, false).unwrap().remove(0);
    Transfer::new(&env.git, vault, &address).unwrap()
}

/// A transfer that has fetched and has not taken over.
fn fetched<'a>(env: &'a Env, vault: &'a Path) -> Transfer<'a> {
    let t = transfer(env, vault);
    let out = t.run(args!["fetch", "--quiet", "--no-tags", "--prune", "--no-write-fetch-head", REMOTE]).unwrap();
    assert!(out.ok, "{}", out.stderr);
    t
}

const MAIN: &str = "refs/remotes/origin/main";

/// Whether `why` names the position `origin/main` with the commit the server has there, and what git said.
fn names_the_commit(env: &Env, source: &Path, why: &str) -> bool {
    let id = env.git(source, &["rev-parse", "HEAD"]);
    let git_said = why.split_once("(git ").and_then(|(_, rest)| rest.split_once(": ")).is_some_and(|(_, said)| said.len() > 1);
    why.contains(&format!("origin/main at {id}")) && git_said
}

/// The take-over of a fetch.
fn take(t: &Transfer) -> Result<(), String> {
    t.take_over("fetch", |name| t.tracking.takes(name))
}

/// The files of the vault's packs with this ending.
fn pack_files(vault: &Path, ending: &str) -> Vec<PathBuf> {
    fs::read_dir(vault.join(".git/objects/pack")).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == ending)).collect()
}

// spec: SYNC-251
#[test]
fn sync_251_a_fetch_brings_new_branches_and_removes_the_ones_that_are_gone() {
    for init in [&[][..], &["--object-format=sha256"][..]] {
        let env = Env::new("transfer-fetch");
        let (remote, source, vault) = pair(&env, init);
        env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/a"]);
        fetch(&env.git, &vault).unwrap();
        assert_eq!(position(&env, &vault, MAIN), Some(env.git(&source, &["rev-parse", "HEAD"])));
        assert!(position(&env, &vault, "refs/remotes/origin/a").is_some());
        // a branch `a/b` can only come when `a` is gone
        env.git(&remote, &["update-ref", "-d", "refs/heads/a"]);
        let second = commit(&env, &source, "B.md", "b\n");
        env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main", "HEAD:refs/heads/a/b"]);
        fetch(&env.git, &vault).unwrap();
        assert_eq!((position(&env, &vault, "refs/remotes/origin/a"), position(&env, &vault, "refs/remotes/origin/a/b")), (None, Some(second.clone())));
        assert_eq!(position(&env, &vault, MAIN), Some(second));
        env.git(&vault, &["fsck", "--full", "--strict"]);
        // nothing new: nothing moves
        fetch(&env.git, &vault).unwrap();
    }
}

// spec: SYNC-251
#[test]
fn sync_251_a_shallow_vault_gets_new_commits_and_stays_whole() {
    let env = Env::new("transfer-shallow");
    let (remote, source, _) = pair(&env, &[]);
    for n in 0..3 {
        commit(&env, &source, &format!("{n}.md"), "x\n");
    }
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    let vault = env.folder("shallow");
    env.git(&vault, &["init", "--quiet"]);
    env.git(&vault, &["remote", "add", REMOTE, &format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, remote.to_string_lossy().replace('\\', "/"))]);
    env.git(&vault, &["fetch", "--quiet", "--depth=1", REMOTE]);
    let new = commit(&env, &source, "new.md", "n\n");
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    fetch(&env.git, &vault).unwrap();
    assert_eq!(position(&env, &vault, MAIN), Some(new));
    assert_eq!(env.git(&vault, &["rev-list", "--count", MAIN]), "2");
    env.git(&vault, &["fsck", "--full"]);
}

/// The pack that a fetch left in the transfer repository.
fn pack_of(t: &Transfer) -> PathBuf {
    fs::read_dir(t.folder.repository().join("objects").join("pack")).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "pack")).unwrap()
}

// spec: SYNC-251
#[test]
fn sync_251_a_damaged_download_is_refused_and_no_position_moves() {
    let env = Env::new("transfer-damaged");
    let (_, source, vault) = pair(&env, &[]);
    let t = fetched(&env, &vault);
    let file = pack_of(&t);
    let mut bytes = fs::read(&file).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    fs::remove_file(&file).unwrap();
    fs::write(&file, bytes).unwrap();
    let why = take(&t).unwrap_err();
    assert!(why.contains("damaged") && names_the_commit(&env, &source, &why), "{why}");
    assert_eq!(position(&env, &vault, MAIN), None, "no position moved");
    fetch(&env.git, &vault).unwrap();
}

// spec: SYNC-251
#[test]
fn sync_251_a_download_with_something_missing_is_refused_and_no_position_moves() {
    let env = Env::new("transfer-missing");
    let (_, source, vault) = pair(&env, &[]);
    let t = fetched(&env, &vault);
    fs::remove_file(pack_of(&t)).unwrap();
    let why = take(&t).unwrap_err();
    assert!(why.contains("not complete") && names_the_commit(&env, &source, &why), "{why}");
    assert_eq!(position(&env, &vault, MAIN), None, "no position moved");
    fetch(&env.git, &vault).unwrap();
}

// spec: SEC-121
#[test]
fn sec_121_nothing_runs_in_the_transfer_folder_and_only_what_is_tracked_moves() {
    let env = Env::new("transfer-planted");
    let (_, source, vault) = pair(&env, &[]);
    let ours = commit(&env, &vault, "Own.md", "own\n");
    let t = fetched(&env, &vault);
    let repo = t.folder.repository();
    let id = env.git(&source, &["rev-parse", "HEAD"]);
    // a git that worked in this folder would end here
    fs::write(repo.join("config"), "this is no configuration\n").unwrap();
    fs::create_dir_all(repo.join("refs").join("heads")).unwrap();
    fs::write(repo.join("refs").join("heads").join("main"), format!("{id}\n")).unwrap();
    take(&t).unwrap();
    assert_eq!(position(&env, &vault, "refs/heads/main"), Some(ours), "a branch of the vault never moves");
    assert_eq!(position(&env, &vault, MAIN), Some(id));
}

// spec: SYNC-251
#[test]
fn sync_251_of_two_syncs_at_once_one_wins_and_the_other_says_so() {
    let env = Env::new("transfer-race");
    let (_, source, vault) = pair(&env, &[]);
    fetch(&env.git, &vault).unwrap();
    commit(&env, &source, "B.md", "b\n");
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    let (one, two) = (fetched(&env, &vault), fetched(&env, &vault));
    let old = position(&env, &vault, MAIN).unwrap();
    take(&one).unwrap();
    // both went to the same place: the second has nothing left to do
    take(&two).unwrap();
    commit(&env, &source, "C.md", "c\n");
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    let late = fetched(&env, &vault);
    env.git(&vault, &["update-ref", MAIN, &old]);
    assert_eq!(take(&late).unwrap_err(), MOVED);
    assert_eq!(position(&env, &vault, MAIN), Some(old));
}

// spec: SYNC-251
#[test]
fn sync_251_a_clean_up_of_the_vault_during_a_transfer_loses_nothing() {
    let env = Env::new("transfer-gc");
    let (_, source, vault) = pair(&env, &[]);
    fetch(&env.git, &vault).unwrap();
    let new = commit(&env, &source, "B.md", "b\n");
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    let t = fetched(&env, &vault);
    env.git(&vault, &["gc", "--quiet", "--prune=now"]);
    take(&t).unwrap();
    assert_eq!(position(&env, &vault, MAIN), Some(new));
    env.git(&vault, &["fsck", "--full"]);
}

// spec: SYNC-251, SYNC-012
#[test]
fn sync_251_a_push_is_recorded_when_the_remote_took_it_and_only_then() {
    let env = Env::new("transfer-push");
    let (remote, source, vault) = pair(&env, &[]);
    fetch(&env.git, &vault).unwrap();
    env.git(&vault, &["reset", "--quiet", "--hard", MAIN]);
    let first = position(&env, &vault, MAIN).unwrap();
    let ours = commit(&env, &vault, "Ours.md", "o\n");
    assert!(push(&env.git, &vault, &[], OsStr::new(&format!("{ours}:refs/heads/main"))).unwrap().ok);
    assert_eq!((position(&env, &remote, "refs/heads/main"), position(&env, &vault, MAIN)), (Some(ours.clone()), Some(ours.clone())));
    // another device was faster
    env.git(&source, &["fetch", "--quiet", REMOTE]);
    env.git(&source, &["reset", "--quiet", "--hard", MAIN]);
    let theirs = commit(&env, &source, "Theirs.md", "t\n");
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    let mine = commit(&env, &vault, "Mine.md", "m\n");
    let spec = format!("{mine}:refs/heads/main");
    let out = push(&env.git, &vault, &[], OsStr::new(&spec)).unwrap();
    assert!(!out.ok && ["rejected", "fetch first", "non-fast-forward"].iter().any(|w| out.stderr.contains(w)), "{}", out.stderr);
    // a lease on a position that the remote has left, then the right one
    let lease = |id: &str| format!("--force-with-lease=refs/heads/main:{id}");
    let out = push(&env.git, &vault, args![lease(&first)], OsStr::new(&spec)).unwrap();
    assert!(!out.ok && out.stderr.contains("stale info"), "{}", out.stderr);
    assert_eq!((position(&env, &remote, "refs/heads/main"), position(&env, &vault, MAIN)), (Some(theirs.clone()), Some(ours)));
    assert!(push(&env.git, &vault, args![lease(&theirs)], OsStr::new(&spec)).unwrap().ok);
    assert_eq!((position(&env, &remote, "refs/heads/main"), position(&env, &vault, MAIN)), (Some(mine.clone()), Some(mine)));
}

// spec: SYNC-252
#[test]
fn sync_252_a_vault_that_borrows_objects_is_not_synced_and_says_what_to_do() {
    let env = Env::new("transfer-borrows");
    let (remote, _, vault) = pair(&env, &[]);
    let info = vault.join(".git").join("objects").join("info");
    fs::create_dir_all(&info).unwrap();
    fs::write(info.join("alternates"), format!("{}\n", remote.join("objects").display())).unwrap();
    assert_eq!(fetch(&env.git, &vault).unwrap_err(), BORROWS);
    assert_eq!(position(&env, &vault, MAIN), None);
}

// spec: SYNC-251
#[test]
fn sync_251_the_folder_of_a_transfer_goes_and_one_that_was_left_behind_goes_later() {
    let env = Env::new("transfer-folder");
    let (_, _, vault) = pair(&env, &[]);
    let t = fetched(&env, &vault);
    let folder = t.folder.repository().parent().unwrap().to_path_buf();
    assert!(folder.is_dir());
    drop(t);
    assert!(!folder.exists());
    let (left, other) = (env.folder("transfer-0-ab"), env.folder("other"));
    folder::sweep(&env.root, std::time::SystemTime::now());
    assert!(left.is_dir(), "a transfer that may still run stays");
    folder::sweep(&env.root, std::time::SystemTime::now() + folder::LEFT_BEHIND * 2);
    assert!(!left.exists() && other.is_dir());
}

/// The part that is ended in the middle: a second test program fetches in the vault it is given.
#[test]
fn stopped_child() {
    let Some(vault) = std::env::var_os(STOP_DIR).map(PathBuf::from) else { return };
    let env = Env::new("transfer-child");
    super::super::known::trust(&vault).unwrap();
    fetch(&env.git, &vault).unwrap();
}

// spec: SYNC-251
#[test]
fn sync_251_a_fetch_that_is_stopped_at_any_step_leaves_a_whole_vault_and_the_next_one_works() {
    for step in ["transferred", "indexed", "checked", "moved"] {
        let env = Env::new("transfer-stop");
        let (_, source, vault) = pair(&env, &[]);
        fetch(&env.git, &vault).unwrap();
        let old = position(&env, &vault, MAIN).unwrap();
        let new = commit(&env, &source, "B.md", "b\n");
        env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
        let mut child = crate::program::unconfined(std::env::current_exe().unwrap(), crate::program::Why::TestOnly);
        child.args(["--exact", "git::transfer::tests::stopped_child"]).env(STOP_DIR, &vault).env(STOP_AT, step);
        // the child is ended hard and removes nothing: its temporary folders are below this test's, which does
        let child_temp = env.folder("child-temp");
        child.env("TMPDIR", &child_temp).env("TMP", &child_temp).env("TEMP", &child_temp);
        assert!(!child.output().unwrap().status.success(), "{step}: the program was ended");
        let expected = if step == "moved" { &new } else { &old };
        assert_eq!(position(&env, &vault, MAIN).as_ref(), Some(expected), "{step}");
        env.git(&vault, &["fsck", "--full"]);
        fetch(&env.git, &vault).unwrap();
        assert_eq!(position(&env, &vault, MAIN), Some(new), "{step}");
        // a `.keep` that the ended program left goes later, when no other sync can need it; a file of someone else's stays
        let packs = vault.join(".git/objects/pack");
        assert_eq!(pack_files(&vault, "keep").len(), usize::from(step != "transferred"), "{step}");
        fs::write(packs.join("pack-of-the-person.keep"), "mine\n").unwrap();
        keep::sweep(&packs, std::time::SystemTime::now() + folder::LEFT_BEHIND * 2);
        assert_eq!(pack_files(&vault, "keep"), [packs.join("pack-of-the-person.keep")], "{step}");
    }
}

/// A vault whose `origin` is a server that wants `user` / `pw`, at an address with `named` before the `@` when that is not empty; git's
/// home is a new folder with an empty configuration, and Shale's own program is git's askpass.
fn before_a_login(env: &mut Env, user: &str, named: &str) -> (HttpServer, PathBuf, PathBuf, PathBuf) {
    let (_, source, vault) = pair(env, &[]);
    let server = HttpServer::start(&env.root, Some(basic(user, "pw")));
    let at = if named.is_empty() { String::new() } else { format!("{named}@") };
    env.git(&vault, &["remote", "set-url", REMOTE, &format!("{}/remote.git", server.address.replace("http://", &format!("http://{at}")))]);
    let home = env.folder("home");
    fs::write(home.join("config"), "").unwrap();
    env.git.env.retain(|(k, _)| k != "GIT_CONFIG_GLOBAL");
    // `HOME` is git's home. `USERPROFILE` stays: on Windows the ledger of the sandbox's permissions is below it, and runs with different ledgers
    // take permissions off each other
    env.git.env.extend([("GIT_CONFIG_GLOBAL", home.join("config")), ("HOME", home.clone()), ("XDG_CONFIG_HOME", home.clone())].map(|(k, v)| (k.into(), v.into_os_string())));
    credentials::attach(&mut env.git, &shale_binary());
    (server, source, vault, home)
}

/// [`before_a_login`] for `ada`, whose login the person's `store` helper keeps with `password`.
fn behind_a_login(env: &mut Env, password: &str) -> (HttpServer, PathBuf, PathBuf, PathBuf) {
    let (server, source, vault, home) = before_a_login(env, "ada", "");
    let kept = home.join(".git-credentials");
    fs::write(&kept, format!("{}\n", server.address.replace("http://", &format!("http://ada:{password}@")))).unwrap();
    fs::write(home.join("config"), "[credential]\n\thelper = store\n").unwrap();
    (server, source, vault, kept)
}

/// The keyring of a test holds `token` for the user `named` of the server; without one it holds nothing.
fn keyring(env: &mut Env, server: &HttpServer, named: &str, token: Option<&str>) {
    let file = env.root.join("keyring");
    let line = token.map_or_else(String::new, |token| format!("{} {named} {token}\n", credentials::server_key(&server.address).unwrap()));
    fs::write(&file, line).unwrap();
    env.git.env.retain(|(k, _)| k != "SHALE_TEST_KEYRING");
    env.git.env.push(("SHALE_TEST_KEYRING".into(), file.into_os_string()));
}

/// A fetch, a push and a look at the branches work, and the server saw the login of `user`.
fn syncs(env: &Env, server: &HttpServer, source: &Path, vault: &Path, user: &str) {
    fetch(&env.git, vault).unwrap();
    assert_eq!(position(env, vault, MAIN), Some(env.git(source, &["rev-parse", "HEAD"])));
    let out = push(&env.git, vault, &[], OsStr::new("refs/remotes/origin/main:refs/heads/sent")).unwrap();
    assert!(out.ok, "{}", out.stderr);
    let out = ls_remote(&env.git, vault, None, &[], &[]).unwrap();
    assert!(out.ok, "{}", out.stderr);
    assert!(server.logins.lock().unwrap().iter().any(|l| l.ends_with(&basic(user, "pw"))));
}

// spec: SEC-122, SYNC-054
#[test]
fn sec_122_a_token_of_the_keyring_is_handed_over_for_an_address_that_names_the_user() {
    for (named, user) in [("ada", "ada"), ("ada%40example.org", "ada@example.org")] {
        let mut env = Env::new("transfer-named-user");
        let (server, source, vault, _) = before_a_login(&mut env, user, named);
        keyring(&mut env, &server, named, Some("pw"));
        syncs(&env, &server, &source, &vault, user);
    }
}

// spec: SEC-122
#[test]
fn sec_122_a_store_helper_signs_in_for_an_address_that_names_the_user() {
    for (named, user) in [("ada", "ada"), ("ada%40example.org", "ada@example.org")] {
        let mut env = Env::new("transfer-named-store");
        let (server, source, vault, home) = before_a_login(&mut env, user, named);
        fs::write(home.join(".git-credentials"), format!("{}\n", server.address.replace("http://", &format!("http://{named}:pw@")))).unwrap();
        fs::write(home.join("config"), "[credential]\n\thelper = store\n").unwrap();
        syncs(&env, &server, &source, &vault, user);
    }
}

// spec: SEC-122, SYNC-058
#[test]
fn sec_122_a_wrong_token_is_told_as_refused_and_no_token_as_nothing_to_hand_over() {
    use crate::git::host::test_sync::{classify, Problem};
    let mut env = Env::new("transfer-named-wrong");
    let (server, _, vault, _) = before_a_login(&mut env, "ada", "ada");
    keyring(&mut env, &server, "ada", Some("old"));
    let why = fetch(&env.git, &vault).unwrap_err();
    assert_eq!(classify(&why), Problem::Sign, "{why}");
    keyring(&mut env, &server, "ada", None);
    let why = fetch(&env.git, &vault).unwrap_err();
    assert!(why.contains("could not read Password"), "{why}");
    assert_eq!(classify(&why), Problem::NoLogin, "{why}");
}

// spec: SEC-122
#[test]
fn sec_122_a_sync_signs_in_with_the_login_of_the_persons_credential_helper() {
    let mut env = Env::new("transfer-login");
    let (server, source, vault, kept) = behind_a_login(&mut env, "pw");
    fetch(&env.git, &vault).unwrap();
    assert_eq!(position(&env, &vault, MAIN), Some(env.git(&source, &["rev-parse", "HEAD"])));
    let out = push(&env.git, &vault, &[], OsStr::new("refs/remotes/origin/main:refs/heads/sent")).unwrap();
    assert!(out.ok, "{}", out.stderr);
    assert!(server.logins.lock().unwrap().iter().any(|l| l.ends_with(&basic("ada", "pw"))));
    assert!(fs::read_to_string(kept).unwrap().contains("ada:pw@"), "the helper keeps a login that was taken");
}

// spec: SEC-122, SYNC-254
#[test]
fn sec_122_a_login_that_the_server_refuses_is_said_and_the_helper_forgets_it() {
    let mut env = Env::new("transfer-refused");
    let (_server, _, vault, kept) = behind_a_login(&mut env, "old");
    let why = fetch(&env.git, &vault).unwrap_err();
    assert!(why.contains("Authentication failed") && !why.contains("ada:old"), "{why}");
    assert!(!fs::read_to_string(kept).unwrap().contains("ada:old@"));
    // nothing is kept now: git's own words for that
    let why = fetch(&env.git, &vault).unwrap_err();
    assert!(why.contains("could not read Username"), "{why}");
}

/// A credential helper of a test: it writes down what it is told, as lines `<who>=<verb>` and what git writes to it, and answers a question for a
/// login with `answer`. The note is in the temporary folder of the run, which its sandbox lets it write.
#[cfg(unix)]
fn noting_helper(note: &str, who: &str, answer: &str) -> String {
    format!("\thelper = \"!f() {{ echo {who}=$1 >> \\\"$TMPDIR/{note}\\\"; cat >> \\\"$TMPDIR/{note}\\\"; test $1 != get || printf '{answer}'; }}; f\"\n")
}

/// What the helpers of a test wrote down; the note is removed.
#[cfg(unix)]
fn heard(note: &str) -> String {
    let file = confine::temp_dir().join(note);
    let text = fs::read_to_string(&file).unwrap();
    let _ = fs::remove_file(&file);
    text
}

/// A server that wants `ada` / `pw`, with `ada` in the address when `named`; the person's helpers are `helpers`, and Shale's keyring, a pretend
/// `secret-tool`, holds `kept` for `ada`.
#[cfg(unix)]
fn with_helpers(env: &mut Env, helpers: &str, named: bool) -> (HttpServer, PathBuf, impl Fn(&str)) {
    use std::io::Write;
    let (server, _, vault, file) = behind_a_login(env, "unused");
    let address = if named { server.address.replace("http://", "http://ada@") } else { server.address.clone() };
    env.git(&vault, &["remote", "set-url", REMOTE, &format!("{address}/remote.git")]);
    let home = file.parent().unwrap().to_path_buf();
    fs::write(home.join("config"), format!("[credential]\n{helpers}")).unwrap();
    let (tool, secrets) = (env.root.join("bin").join("secret-tool"), env.folder("secrets"));
    crate::test_exec::write_script(&tool, &fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/askpass/secret-tool")).unwrap());
    let path = std::env::join_paths(std::iter::once(env.root.join("bin")).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()))).unwrap();
    env.git.env.extend([("PATH", path), ("FAKE_SECRET_DIR", secrets.clone().into_os_string()), ("XDG_CONFIG_HOME", home.into_os_string())].map(|(k, v)| (k.into(), v)));
    let key = credentials::server_key(&server.address).unwrap();
    let keep = move |password: &str| {
        let mut c = std::process::Command::new(&tool);
        c.args(["store", "--label", "test", "application", "shale-git", "server", &key, "user", "ada"]).env("FAKE_SECRET_DIR", &secrets).stdin(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child.stdin.take().unwrap().write_all(password.as_bytes()).unwrap();
        assert!(child.wait().unwrap().success());
    };
    (server, vault, keep)
}

/// The name of the note of a test.
#[cfg(unix)]
fn note_of(env: &Env) -> String {
    format!("shale-test-{}", env.root.file_name().unwrap().to_string_lossy())
}

// spec: SEC-122
#[cfg(unix)]
#[test]
fn sec_122_a_login_of_shales_keyring_is_not_told_to_the_persons_helper() {
    let mut env = Env::new("transfer-own-login");
    let note = note_of(&env);
    let (_server, vault, keep) = with_helpers(&mut env, &noting_helper(&note, "verb", ""), true);
    keep("pw");
    fetch(&env.git, &vault).unwrap();
    keep("old");
    assert!(fetch(&env.git, &vault).unwrap_err().contains("Authentication failed"));
    let heard = heard(&note);
    assert_eq!(heard.matches("verb=get").count(), 2, "it is asked once per run: {heard}");
    assert!(!heard.contains("verb=store") && !heard.contains("verb=erase"), "{heard}");
}

// spec: SEC-122
#[cfg(unix)]
#[test]
fn sec_122_a_user_name_of_a_helper_with_a_password_of_shale_reaches_no_helper() {
    let mut env = Env::new("transfer-mixed-login");
    let note = note_of(&env);
    let (_server, vault, keep) = with_helpers(&mut env, &noting_helper(&note, "one", "username=ada\\\\n"), false);
    keep("pw");
    fetch(&env.git, &vault).unwrap();
    keep("old");
    assert!(fetch(&env.git, &vault).unwrap_err().contains("Authentication failed"));
    let heard = heard(&note);
    assert_eq!(heard.matches("one=get").count(), 2, "{heard}");
    assert!(!heard.contains("one=store") && !heard.contains("one=erase"), "{heard}");
}

// spec: SEC-122
#[cfg(unix)]
#[test]
fn sec_122_all_helpers_hear_what_became_of_a_login_that_they_gave() {
    for (first, second) in [("", "username=ada\\\\npassword=PW\\\\n"), ("username=ada\\\\n", "password=PW\\\\n")] {
        for (password, told) in [("pw", "store"), ("old", "erase")] {
            let mut env = Env::new("transfer-chain");
            let note = note_of(&env);
            let helpers = [noting_helper(&note, "one", first), noting_helper(&note, "two", &second.replace("PW", password))].concat();
            let (_server, vault, _) = with_helpers(&mut env, &helpers, false);
            assert_eq!(fetch(&env.git, &vault).is_ok(), password == "pw");
            let heard = heard(&note);
            for who in ["one", "two"] {
                assert!(heard.contains(&format!("{who}={told}")), "{who} {told}: {heard}");
            }
        }
    }
}

// spec: SEC-122
#[test]
fn sec_122_a_refused_login_that_stays_in_the_credential_file_is_said() {
    let mut env = Env::new("transfer-refused-locked");
    let (_server, _, vault, kept) = behind_a_login(&mut env, "old");
    let mut lock = kept.clone().into_os_string();
    lock.push(".lock");
    fs::write(&lock, "theirs").unwrap();
    let why = fetch(&env.git, &vault).unwrap_err();
    assert!(why.contains("Authentication failed") && why.contains("is still in") && !why.contains("ada:old"), "{why}");
    assert!(fs::read_to_string(&kept).unwrap().contains("ada:old@"));
    assert_eq!(fs::read_to_string(&lock).unwrap(), "theirs");
}

// spec: SYNC-253, SYNC-203
#[test]
fn sync_253_a_file_outside_that_the_vaults_own_settings_include_is_named() {
    let env = Env::new("transfer-include");
    let (_, _, vault) = pair(&env, &[]);
    let outside = env.root.join("outside.inc");
    fs::write(&outside, "[http]\n\tuserAgent = here\n").unwrap();
    env.git(&vault, &["config", "include.path", &outside.to_string_lossy().replace('\\', "/")]);
    let said = fetch(&env.git, &vault);
    // Windows' local git has no sandbox of its files, so the sync simply works there
    if cfg!(windows) {
        said.unwrap();
    } else {
        let why = said.unwrap_err();
        assert!(why.contains(".git/config includes") && why.contains("outside.inc"), "{why}");
    }
}

// spec: SEC-121, SYNC-253
#[test]
fn sec_121_a_header_with_a_token_is_in_the_environment_of_the_run_only_and_a_proxy_is_left_out() {
    let mut env = Env::new("transfer-header");
    let (_, _, vault) = pair(&env, &[]);
    env.git(&vault, &["remote", "set-url", REMOTE, "https://git.test/notes.git"]);
    let (conditional, other, home) = (env.root.join("only-here"), env.root.join("only-there"), env.folder("home"));
    for (key, value) in [("http.extraHeader", "X-Token: geheim"), ("http.https://git.test.proxy", "http://proxy.test"), ("http.proxy", "http://proxy.test"), ("remote.origin.proxy", "http://proxy.test")] {
        env.git(&vault, &["config", key, value]);
    }
    // the person's own configuration names files for single vaults
    fs::write(&conditional, "[http]\n\tuserAgent = here\n").unwrap();
    fs::write(&other, "[http]\n\tuserAgent = elsewhere\n").unwrap();
    let include = |repo: &str, file: &Path| format!("[includeIf \"gitdir:**/{repo}/.git\"]\n\tpath = {}\n", file.to_string_lossy().replace('\\', "/"));
    fs::write(home.join("config"), [include("vault", &conditional), include("other", &other)].concat()).unwrap();
    env.git.env.retain(|(k, _)| k != "GIT_CONFIG_GLOBAL");
    env.git.env.extend([("GIT_CONFIG_GLOBAL", home.join("config")), ("XDG_CONFIG_HOME", home.clone()), ("HOME", home)].map(|(k, v)| (k.into(), v.into_os_string())));
    let t = transfer(&env, &vault);
    let handed: Vec<String> = t.online.env.iter().filter(|(k, _)| k.to_string_lossy().starts_with("GIT_CONFIG_")).map(|(_, v)| v.to_string_lossy().into_owned()).collect();
    assert!(handed.iter().any(|v| v == "X-Token: geheim"), "{handed:?}");
    assert!(handed.iter().any(|v| v == "here"), "a file for this vault alone counts: {handed:?}");
    assert!(!handed.iter().any(|v| v == "elsewhere"), "a file for another vault does not: {handed:?}");
    assert!(!handed.iter().any(|v| v.contains("proxy")), "{handed:?}");
    for file in ["config", "HEAD", "packed-refs"] {
        assert!(!fs::read_to_string(t.folder.repository().join(file)).unwrap().contains("geheim"), "{file}");
    }
    // the command line, as a folder remote starts it (no broker is needed to look at it)
    let place = confine::Place { vault: &vault, repo: &t.folder.repository(), temp: &t.folder.temp(), objects: &t.objects };
    let plan = confine::transfer_plan(&t.online, &place, "/nowhere", &[], None);
    let command = t.online.start_transfer(&t.folder.repository(), args!["fetch", REMOTE], &plan, t.pins.clone(), None).unwrap();
    assert!(!command.get_args().any(|a| a.to_string_lossy().contains("geheim")));
}

// spec: SYNC-252, SEC-121
#[test]
fn sync_252_a_vault_that_shares_its_object_files_with_the_repository_it_was_cloned_from_syncs() {
    let env = Env::new("transfer-shared-files");
    let (_, source, _) = pair(&env, &[]);
    // over http, because only a git with a broker is in the container of Windows
    let server = HttpServer::start(&env.root, None);
    let vault = env.folder("clone");
    env.git(&env.root, &["clone", "--quiet", &source.to_string_lossy(), &vault.to_string_lossy()]);
    crate::git::known::trust(&vault).unwrap();
    env.git(&vault, &["remote", "set-url", REMOTE, &format!("{}/empty.git", server.address)]);
    // on one drive a local clone makes hard links, which the sandbox of Windows does not open for a run
    let shared = crate::sandbox::unreadable_below(&vault.join(".git").join("objects")).unwrap();
    assert_eq!(shared.is_empty(), !cfg!(windows), "{shared:?}");
    // every object that goes out is one of them
    let empty = env.folder("empty.git");
    env.git(&empty, &["init", "--quiet", "--bare"]);
    let head = env.git(&vault, &["rev-parse", "HEAD"]);
    let out = push(&env.git, &vault, &[], OsStr::new(&format!("{head}:refs/heads/main"))).unwrap();
    assert!(out.ok, "{}", out.stderr);
    env.git(&empty, &["fsck", "--full"]);
    env.git(&vault, &["remote", "set-url", REMOTE, &format!("{}/remote.git", server.address)]);
    let theirs = commit(&env, &source, "B.md", "b\n");
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    fetch(&env.git, &vault).unwrap();
    assert_eq!(position(&env, &vault, MAIN), Some(theirs));
    env.git(&vault, &["reset", "--quiet", "--hard", MAIN]);
    let ours = commit(&env, &vault, "C.md", "c\n");
    let out = push(&env.git, &vault, &[], OsStr::new(&format!("{ours}:refs/heads/main"))).unwrap();
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(env.git(&env.root.join("remote.git"), &["rev-parse", "refs/heads/main"]), ours);
}

// spec: SYNC-251
#[test]
fn sync_251_a_new_pack_survives_a_clean_up_until_its_position_has_moved() {
    for clean_up in [&["repack", "--quiet", "-a", "-d"][..], &["gc", "--quiet", "--prune=now"]] {
        let env = Env::new("transfer-keep");
        let (_, source, vault) = pair(&env, &[]);
        fetch(&env.git, &vault).unwrap();
        assert!(pack_files(&vault, "keep").is_empty(), "nothing is left after a transfer");
        let new = commit(&env, &source, "B.md", "b\n");
        env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
        let t = fetched(&env, &vault);
        let kept = t.take_packs("a test").unwrap();
        env.git(&vault, clean_up);
        env.git(&vault, &["cat-file", "-e", &new]);
        drop(kept);
        assert!(pack_files(&vault, "keep").is_empty());
        take(&t).unwrap();
        assert_eq!(position(&env, &vault, MAIN), Some(new));
        env.git(&vault, &["fsck", "--full"]);
    }
}

// spec: SEC-121, SYNC-251
#[test]
fn sec_121_another_boundary_of_the_history_is_refused() {
    let env = Env::new("transfer-boundary");
    let (_, source, vault) = pair(&env, &[]);
    commit(&env, &source, "B.md", "b\n");
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    let t = fetched(&env, &vault);
    let tip = env.git(&source, &["rev-parse", "HEAD"]);
    fs::write(t.folder.repository().join("shallow"), format!("{tip}\n")).unwrap();
    assert_eq!(take(&t).unwrap_err(), BOUNDARY);
    assert!(!vault.join(".git/shallow").exists());
    assert_eq!(position(&env, &vault, MAIN), None);
}

// spec: SEC-121
#[cfg(unix)]
#[test]
fn sec_121_a_crafted_name_of_a_position_moves_no_branch() {
    let env = Env::new("transfer-crafted");
    let (_, _, vault) = pair(&env, &[]);
    let ours = commit(&env, &vault, "Own.md", "own\n");
    let t = fetched(&env, &vault);
    let name = format!("refs/remotes/origin/q {ours}\ndelete refs/heads/main {ours}\ncreate refs/remotes/origin/z");
    let file = t.folder.repository().join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, format!("{ours}\n")).unwrap();
    assert!(take(&t).unwrap_err().contains("does not allow"));
    assert_eq!((position(&env, &vault, "refs/heads/main"), position(&env, &vault, MAIN)), (Some(ours), None));
}

// spec: SYNC-251
#[test]
fn sync_251_a_vault_with_sha256_ids_fetches_and_pushes() {
    let env = Env::new("transfer-sha256");
    let (remote, _, vault) = pair(&env, &["--object-format=sha256"]);
    fetch(&env.git, &vault).unwrap();
    assert_eq!(position(&env, &vault, MAIN).map(|id| id.len()), Some(64));
    env.git(&vault, &["reset", "--quiet", "--hard", MAIN]);
    let ours = commit(&env, &vault, "C.md", "c\n");
    let out = push(&env.git, &vault, &[], OsStr::new(&format!("{ours}:refs/heads/main"))).unwrap();
    assert!(out.ok, "{}", out.stderr);
    assert_eq!((position(&env, &remote, "refs/heads/main"), position(&env, &vault, MAIN)), (Some(ours.clone()), Some(ours)));
}

// spec: SYNC-251
#[test]
fn sync_251_a_push_to_two_addresses_says_that_the_second_one_failed() {
    let env = Env::new("transfer-two");
    let (remote, _, vault) = pair(&env, &[]);
    fetch(&env.git, &vault).unwrap();
    env.git(&vault, &["reset", "--quiet", "--hard", MAIN]);
    let gone = env.root.join("gone.git");
    for address in [&remote, &gone] {
        env.git(&vault, &["remote", "set-url", "--add", "--push", REMOTE, &address.to_string_lossy()]);
        crate::git::known::trust(&vault).unwrap();
    }
    let ours = commit(&env, &vault, "C.md", "c\n");
    let out = push(&env.git, &vault, &[], OsStr::new(&format!("{ours}:refs/heads/main"))).unwrap();
    assert!(!out.ok && out.stderr.contains("gone.git"), "{}", out.stderr);
    // the first one has it, and that is recorded, as git does
    assert_eq!((position(&env, &remote, "refs/heads/main"), position(&env, &vault, MAIN)), (Some(ours.clone()), Some(ours)));
}

// spec: SYNC-251
#[test]
fn sync_251_a_vault_that_is_a_partial_clone_goes_on_syncing() {
    let env = Env::new("transfer-partial");
    let (remote, source, vault) = pair(&env, &[]);
    for key in ["uploadpack.allowFilter", "uploadpack.allowAnySHA1InWant"] {
        env.git(&remote, &["config", key, "true"]);
    }
    for (key, value) in [("core.repositoryFormatVersion", "1"), ("extensions.partialClone", REMOTE), ("remote.origin.promisor", "true"), ("remote.origin.partialCloneFilter", "blob:none")] {
        env.git(&vault, &["config", key, value]);
        crate::git::known::trust(&vault).unwrap();
    }
    let long = |first: &str| -> String { std::iter::once(first.to_string()).chain((0..3000).map(|n| format!("line {n}"))).collect::<Vec<_>>().join("\n") };
    commit(&env, &source, "Long.md", &long("one"));
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    fetch(&env.git, &vault).unwrap();
    let missing = || env.git(&vault, &["rev-list", "--objects", "--all", "--missing=print"]).lines().filter(|l| l.starts_with('?')).count();
    assert_eq!(missing(), 2, "the contents of both notes stay on the server");
    // the next version can come as a difference to the one the vault does not have
    let new = commit(&env, &source, "Long.md", &long("two"));
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    fetch(&env.git, &vault).unwrap();
    assert_eq!(position(&env, &vault, MAIN), Some(new.clone()));
    // a commit on top of it goes out, made without a work tree
    let tree = env.git(&vault, &["rev-parse", &format!("{MAIN}^{{tree}}")]);
    let ours = env.git(&vault, &["-c", "user.name=t", "-c", "user.email=t@t", "commit-tree", &tree, "-p", &new, "-m", "ours"]);
    let out = push(&env.git, &vault, &[], OsStr::new(&format!("{ours}:refs/heads/main"))).unwrap();
    assert!(out.ok, "{}", out.stderr);
    assert_eq!((position(&env, &remote, "refs/heads/main"), position(&env, &vault, MAIN)), (Some(ours.clone()), Some(ours)));
}

// spec: SYNC-251
#[test]
fn sync_251_the_main_branch_that_the_remote_is_known_by_stays() {
    let env = Env::new("transfer-head");
    let (_, source, vault) = pair(&env, &[]);
    fetch(&env.git, &vault).unwrap();
    // `origin/HEAD` points to another position; it is no branch of the remote, and a fetch that removes what is gone leaves it
    env.git(&vault, &["symbolic-ref", "refs/remotes/origin/HEAD", MAIN]);
    let new = commit(&env, &source, "B.md", "b\n");
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    fetch(&env.git, &vault).unwrap();
    assert_eq!(env.git(&vault, &["symbolic-ref", "refs/remotes/origin/HEAD"]), MAIN);
    assert_eq!(position(&env, &vault, MAIN), Some(new));
}

// spec: SYNC-251
#[test]
fn sync_251_a_branch_name_with_a_wide_blank_does_not_stop_the_next_sync() {
    let env = Env::new("transfer-wide-blank");
    let (remote, source, vault) = pair(&env, &[]);
    let names = ["draft\u{a0}2", "draft\u{3000}3"];
    for name in names {
        env.git(&remote, &["update-ref", &format!("refs/heads/{name}"), "refs/heads/main"]);
    }
    fetch(&env.git, &vault).unwrap();
    let new = commit(&env, &source, "B.md", "b\n");
    env.git(&source, &["push", "--quiet", REMOTE, "HEAD:refs/heads/main"]);
    fetch(&env.git, &vault).unwrap();
    assert_eq!(position(&env, &vault, MAIN), Some(new));
    for name in names {
        assert!(position(&env, &vault, &format!("refs/remotes/origin/{name}")).is_some(), "{name:?}");
    }
}

/// The person's configuration of `env` is a file with `text`.
fn configured(env: &mut Env, text: &str) {
    let file = env.folder("person").join("config");
    fs::write(&file, text).unwrap();
    env.git.env.retain(|(k, _)| k != "GIT_CONFIG_GLOBAL");
    env.git.env.push(("GIT_CONFIG_GLOBAL".into(), file.into_os_string()));
}

// spec: SYNC-253
#[test]
fn sync_253_a_remote_folder_of_another_owner_takes_a_push_when_the_person_allows_it() {
    let mut env = Env::new("transfer-owner");
    let (remote, _, vault) = pair(&env, &[]);
    configured(&mut env, "[safe]\n\tdirectory = *\n");
    // git's own switch for its tests: every folder counts as another person's
    env.git.env.push(("GIT_TEST_ASSUME_DIFFERENT_OWNER".into(), "1".into()));
    fetch(&env.git, &vault).unwrap();
    let out = push(&env.git, &vault, &[], OsStr::new("refs/remotes/origin/main:refs/heads/sent")).unwrap();
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(position(&env, &remote, "refs/heads/sent"), position(&env, &vault, MAIN));
}

// spec: SYNC-253
#[test]
fn sync_253_a_trusted_folder_that_only_the_vault_names_does_not_count() {
    let mut env = Env::new("transfer-owner-vault");
    let (_, _, vault) = pair(&env, &[]);
    env.git(&vault, &["config", "safe.directory", "*"]);
    assert_eq!(settings::trusted_folders(&env.git, &vault).unwrap(), None);
    let named = "[safe]\n\tdirectory = \"\"\n\tdirectory = \"//nas/a \\\"b\\\" \\\\c\"\n";
    configured(&mut env, named);
    assert_eq!(settings::trusted_folders(&env.git, &vault).unwrap().as_deref(), Some(named));
}

// spec: SEC-122
#[test]
fn sec_122_what_a_server_prints_takes_no_login_away() {
    let mut env = Env::new("transfer-server-words");
    let (_server, _, vault, kept) = behind_a_login(&mut env, "pw");
    fetch(&env.git, &vault).unwrap();
    let words = "Authentication failed for ada in the ticket system";
    crate::test_exec::write_script(&env.root.join("remote.git").join("hooks").join("pre-receive"), &format!("#!/bin/sh\necho '{words}' >&2\necho 'fatal: {words}' >&2\nexit 1\n"));
    let out = push(&env.git, &vault, &[], OsStr::new("refs/remotes/origin/main:refs/heads/sent")).unwrap();
    assert!(!out.ok && out.stderr.contains(words), "{}", out.stderr);
    assert!(fs::read_to_string(kept).unwrap().contains("ada:pw@"));
}
