//! The wizard's server path against a real Forgejo in a container (SYNC-066, `tests/forgejo-env/`):
//! `cargo test -- --ignored forgejo_env` with the stack up. Git gets the token through the real
//! askpass helper (the Shale executable, SYNC-054) from a pretend `secret-tool` (tests/askpass/), as
//! it would from a desktop's keyring. The fixtures are the core's (`git::host::forgejo_fixture_tests`).

use super::api::{self, ApiError};
use super::connect_and_inspect;
use super::diagnose;
use super::provider::{Kind, Server};
use super::ssh;
use super::test_sync::{self, Problem, Remote};
use crate::git::host::diagnose_tests::{make_key, public_of, TestAgent};
use crate::git::host::forgejo_fixture_tests::*;
use crate::git::{Git, Options, TreeLock};
use crate::http_curl::tests::closed_port;
use crate::secret::Secret;
use std::path::{Path, PathBuf};

fn options(host: &str) -> Options {
    Options { host: host.into(), stamp: "2026-11-21 1200".into(), ..Default::default() }
}

impl Stack {
    /// A vault whose `origin` is `url`.
    fn connected(&self, git: &Git, name: &str, url: &str) -> PathBuf {
        let v = self.vault(name);
        crate::gitsync::connect_moving(git, &v, url, &self.root.join("history"), &TreeLock::default()).unwrap();
        v
    }
}

// spec: SYNC-054, SYNC-055, SYNC-057, SYNC-058, SYNC-066
#[test]
#[ignore = "needs the Forgejo test stack: tests/forgejo-env/forgejo-env.sh up"]
fn forgejo_env_a_token_creates_a_repository_and_git_syncs_with_it_through_the_askpass_helper() {
    let st = Stack::new("sync");
    let token = make_token();
    let s = server();
    // the API: who, create, list, and the clash of a second create
    assert_eq!(api::whoami(&s, &token).unwrap(), "shale");
    let name = unique("notes");
    let made = api::create(&s, &token, &name, "made by a test").unwrap();
    assert_eq!(made.full_name(), format!("shale/{name}"));
    assert!(made.private);
    assert_eq!(api::create(&s, &token, &name, ""), Err(ApiError::Exists));
    assert!(api::list(&s, &token).unwrap().iter().any(|r| r.name == name), "the new repository is listed");
    assert_eq!(api::whoami(&s, &Secret::new("not-a-token")), Err(ApiError::Auth));

    // git signs in through the helper: the address has the user name, the token is only in the keyring
    st.keep("shale", token.expose());
    let remote = s.https_remote("shale", "shale", &name);
    assert!(!remote.contains(token.expose()));
    let a = st.vault("a");
    crate::fsutil::write_atomic(&a.join("Note.md"), b"from a\n").unwrap();
    let (state, has_notes, _) = connect_and_inspect(&st.git, &a, &remote, super::Ssh::default(), &st.root.join("history"), &TreeLock::default(), &crate::busy::Cancel::default()).unwrap();
    assert_eq!((state, has_notes), (Remote::Empty, true));
    let rep = crate::gitsync::sync(&st.git, &a, &options("a"), &TreeLock::default()).unwrap();
    assert!(rep.pushed, "{rep:?}");
    // the notes are on the server: another computer's vault takes them
    let b = st.vault("b");
    let (state, has_notes, _) = connect_and_inspect(&st.git, &b, &remote, super::Ssh::default(), &st.root.join("history"), &TreeLock::default(), &crate::busy::Cancel::default()).unwrap();
    assert_eq!((state, has_notes), (Remote::HasNotes, false));
    crate::gitsync::sync(&st.git, &b, &options("b"), &TreeLock::default()).unwrap();
    assert_eq!(crate::fsutil::read_to_string(b.join("Note.md")).unwrap(), "from a\n");
    // and the token is in no file of either repository
    for v in [&a, &b] {
        let config = std::fs::read_to_string(v.join(".git/config")).unwrap();
        assert!(!config.contains(token.expose()), "{config}");
        assert!(config.contains(&format!("url = {remote}")), "{config}");
    }
}

// spec: SYNC-058, SYNC-066
#[test]
#[ignore = "needs the Forgejo test stack: tests/forgejo-env/forgejo-env.sh up"]
fn forgejo_env_a_wrong_token_a_missing_repository_and_no_server_are_told_in_plain_words() {
    let st = Stack::new("words");
    let token = make_token();
    let s = server();
    let name = unique("exists");
    api::create(&s, &token, &name, "").unwrap();
    let remote = s.https_remote("shale", "shale", &name);

    // a wrong token
    st.keep("shale", "this-is-not-the-token");
    let v = st.vault("wrong");
    let err = connect_and_inspect(&st.git, &v, &remote, super::Ssh::default(), &st.root.join("history"), &TreeLock::default(), &crate::busy::Cancel::default()).unwrap_err();
    assert_eq!(err, Problem::Sign.words(), "{err}");
    // no token at all (a user the keyring knows nothing about)
    let v2 = st.vault("none");
    let err = connect_and_inspect(&st.git, &v2, &s.https_remote("nobody", "shale", &name), super::Ssh::default(), &st.root.join("history"), &TreeLock::default(), &crate::busy::Cancel::default()).unwrap_err();
    assert_eq!(err, Problem::Sign.words(), "{err}");

    // the right token, a repository that is not there
    st.keep("shale", token.expose());
    let v3 = st.vault("missing");
    let err = connect_and_inspect(&st.git, &v3, &s.https_remote("shale", "shale", &unique("missing")), super::Ssh::default(), &st.root.join("history"), &TreeLock::default(), &crate::busy::Cancel::default()).unwrap_err();
    assert_eq!(err, Problem::NoRepository.words(), "{err}");
    // and with it the one that is there works
    let v4 = st.vault("ok");
    assert_eq!(connect_and_inspect(&st.git, &v4, &remote, super::Ssh::default(), &st.root.join("history"), &TreeLock::default(), &crate::busy::Cancel::default()).unwrap().0, Remote::Empty);

    // no server: a port nothing listens on
    let closed = closed_port();
    let dead = Server { kind: Kind::Forgejo, scheme: "http".into(), host: format!("127.0.0.1:{}", closed.port), ssh_port: None };
    let v5 = st.vault("dead");
    let err = connect_and_inspect(&st.git, &v5, &dead.https_remote("shale", "shale", "x"), super::Ssh::default(), &st.root.join("history"), &TreeLock::default(), &crate::busy::Cancel::default()).unwrap_err();
    assert_eq!(err, Problem::NoNetwork.words(), "{err}");
    // the plain-words function agrees with what git said
    let raw = test_sync::inspect(&st.git, &v5).unwrap_err();
    assert_eq!(test_sync::classify(&raw), Problem::NoNetwork, "{raw}");
}

// ---------------------------------------------------------------- SSH (SYNC-081, SYNC-083)

// spec: SYNC-081, SYNC-083
#[test]
#[ignore = "needs the Forgejo test stack: tests/forgejo-env/forgejo-env.sh up"]
fn forgejo_env_ssh_a_key_without_a_passphrase_creates_a_repository_and_git_syncs_with_it() {
    let st = Stack::new("ssh-plain");
    let key = make_key(&st.root, "plain", "");
    register_key(&public_of(&key));
    let git = st.ssh_git(&key, &st.root.join("no-agent.sock"));
    let url = ssh_remote(&new_repo("ssh"));
    let a = st.connected(&git, "a", &url);
    crate::fsutil::write_atomic(&a.join("Note.md"), b"over ssh\n").unwrap();
    assert_eq!(test_sync::inspect(&git, &a).unwrap(), Remote::Empty);
    assert!(crate::gitsync::sync(&git, &a, &options("a"), &TreeLock::default()).unwrap().pushed);
    // another computer's vault takes the note
    let b = st.connected(&git, "b", &url);
    assert_eq!(test_sync::inspect(&git, &b).unwrap(), Remote::HasNotes);
    crate::gitsync::sync(&git, &b, &options("b"), &TreeLock::default()).unwrap();
    assert_eq!(crate::fsutil::read_to_string(b.join("Note.md")).unwrap(), "over ssh\n");
    // a key the server does not know is "not accepted", and a key without a passphrase is never "locked"
    let stranger = make_key(&st.root, "stranger", "");
    let git2 = st.ssh_git(&stranger, &st.root.join("no-agent.sock"));
    let raw = test_sync::inspect(&git2, &b).unwrap_err();
    assert_eq!(diagnose::diagnose(&raw, &diagnose::gather(&git2, &b, &st.root, &raw)), Problem::SshKey, "{raw}");
}

// spec: SYNC-077, SYNC-083
#[test]
#[ignore = "needs the Forgejo test stack: tests/forgejo-env/forgejo-env.sh up"]
fn forgejo_env_ssh_a_key_with_a_passphrase_syncs_through_an_agent_that_holds_it() {
    let st = Stack::new("ssh-agent");
    let key = make_key(&st.root, "secret", PASSPHRASE);
    register_key(&public_of(&key));
    let agent = TestAgent::start(&st.root);
    agent.add(&key, PASSPHRASE);
    // Shale is given the agent's socket and nothing else: no passphrase anywhere
    let git = st.ssh_git(&key, &agent.sock);
    assert!(git.env.iter().all(|(_, v)| !v.to_string_lossy().contains(PASSPHRASE)));
    let url = ssh_remote(&new_repo("agent"));
    let a = st.connected(&git, "a", &url);
    crate::fsutil::write_atomic(&a.join("Note.md"), b"through the agent\n").unwrap();
    assert_eq!(test_sync::inspect(&git, &a).unwrap(), Remote::Empty);
    assert!(crate::gitsync::sync(&git, &a, &options("a"), &TreeLock::default()).unwrap().pushed);
    let b = st.connected(&git, "b", &url);
    crate::gitsync::sync(&git, &b, &options("b"), &TreeLock::default()).unwrap();
    assert_eq!(crate::fsutil::read_to_string(b.join("Note.md")).unwrap(), "through the agent\n");
}

// spec: SYNC-079, SYNC-080, SYNC-083
#[test]
#[ignore = "needs the Forgejo test stack: tests/forgejo-env/forgejo-env.sh up"]
fn forgejo_env_ssh_a_key_with_a_passphrase_that_the_agent_does_not_hold_is_told_as_locked() {
    let st = Stack::new("ssh-locked");
    let key = make_key(&st.root, "secret", PASSPHRASE);
    register_key(&public_of(&key));
    let url = ssh_remote(&new_repo("locked"));
    let agent = TestAgent::start(&st.root);
    let told = |git: &Git, v: &Path| {
        let raw = test_sync::inspect(git, v).unwrap_err();
        assert!(raw.contains("Permission denied (publickey"), "{raw}");
        diagnose::diagnose(&raw, &diagnose::gather(git, v, &st.root, &raw))
    };
    // an agent that runs and does not hold the key: locked, with the fix
    let git = st.ssh_git(&key, &agent.sock);
    let v = st.connected(&git, "v", &url);
    let p = told(&git, &v);
    assert_eq!(p, Problem::KeyLocked);
    assert!(p.words().contains("ssh-add") && p.guide() == Some("The key is locked: add it to the ssh-agent"), "{}", p.words());
    // the normal sync fails with the same text, and the facts the sync job gathers give the same diagnosis
    let raw = crate::gitsync::sync(&git, &v, &options("v"), &TreeLock::default()).unwrap_err();
    assert_eq!(diagnose::diagnose(&raw, &diagnose::gather(&git, &v, &st.root, &raw)), Problem::KeyLocked, "{raw}");
    // no agent at all
    let dead = st.ssh_git(&key, &st.root.join("nobody.sock"));
    assert_eq!(told(&dead, &v), Problem::NoAgent);
    // the agent holds a key with a passphrase that the server does not know: not accepted, not locked
    let stranger = make_key(&st.root, "stranger", PASSPHRASE);
    agent.add(&stranger, PASSPHRASE);
    assert_eq!(told(&st.ssh_git(&stranger, &agent.sock), &v), Problem::SshKey);
    // and once the agent holds the right key it works
    agent.add(&key, PASSPHRASE);
    assert_eq!(test_sync::inspect(&git, &v).unwrap(), Remote::Empty);
}

// spec: SYNC-085, SYNC-086
#[test]
#[ignore = "needs the Forgejo test stack: tests/forgejo-env/forgejo-env.sh up"]
fn forgejo_env_ssh_a_host_that_was_not_confirmed_and_a_host_with_a_changed_key_are_refused_by_the_real_ssh() {
    use super::hostkey::{self, Host};
    let st = Stack::new("ssh-hostkey");
    let key = make_key(&st.root, "plain", "");
    register_key(&public_of(&key));
    let url = ssh_remote(&new_repo("hostkey"));
    let home = st.root.join("home");
    let known_hosts = hostkey::known_hosts_file(&home);
    let mut git = st.git.clone();
    git.env.push(("GIT_SSH_COMMAND".into(), ssh::ssh_command(Some(&key), Some(&known_hosts)).unwrap().into()));
    let host = hostkey::host_of(&url).unwrap();
    assert_eq!(host, Host { name: "127.0.0.1".into(), port: Some(SSH_PORT) });
    // the wizard reads the address and builds the same remote again, with the port (#791)
    let parsed = super::provider::parse(&url, super::provider::Kind::Forgejo).unwrap();
    let name = url.rsplit('/').next().unwrap().trim_end_matches(".git");
    assert_eq!(parsed.server.ssh_remote("shale", name), url);
    let v = st.connected(&git, "v", &url);
    let told = |git: &Git| {
        let raw = test_sync::inspect(git, &v).unwrap_err();
        (diagnose::diagnose(&raw, &diagnose::gather(git, &v, &st.root, &raw)), raw)
    };
    // a host nobody confirmed is refused, and nothing is remembered by the refusal
    let (p, raw) = told(&git);
    assert_eq!(p, Problem::HostKey, "{raw}");
    assert!(!known_hosts.exists());
    // the scan shows the keys of the real server, and after the yes the same ssh works
    let keys = hostkey::scan(&git, &host).unwrap();
    assert!(!keys.is_empty() && keys.iter().all(|k| k.fingerprint.starts_with("SHA256:")));
    hostkey::trust(&known_hosts, &keys).unwrap();
    assert!(hostkey::is_known(&git, &known_hosts, &host));
    assert_eq!(test_sync::inspect(&git, &v).unwrap(), Remote::Empty);
    // the server shows another key than the one remembered: refused with ssh's warning, the file is untouched
    let other = make_key(&st.root, "impostor", "");
    let spec = host.spec();
    let wrong = format!("{spec} {}\n", public_of(&other).split_whitespace().take(2).collect::<Vec<_>>().join(" "));
    std::fs::write(&known_hosts, &wrong).unwrap();
    let (p, raw) = told(&git);
    assert!(raw.contains("REMOTE HOST IDENTIFICATION HAS CHANGED"), "{raw}");
    assert_eq!(p, Problem::HostKey);
    assert!(p.words().contains("do not go on"), "{}", p.words());
    assert_eq!(std::fs::read_to_string(&known_hosts).unwrap(), wrong, "a refusal changes nothing");
}

// ---------------------------------------------------------------- media in LFS (SYNC-250)

/// A picture, a PDF and twelve small pictures. Their bytes are new in every call: the server's store keeps an object once
/// for all repositories, and it asks nobody for one whose content the account can read already.
fn media_files() -> Vec<(String, Vec<u8>)> {
    let run = unique("media");
    let bytes = |seed: u8, len: usize| run.bytes().chain((0..len).map(|i| seed.wrapping_add((i % 251) as u8))).chain([0, seed]).collect();
    let mut files = vec![("Picture.png".to_string(), bytes(1, 300_000)), ("Paper.pdf".to_string(), bytes(2, 200_000))];
    files.extend((0..12u8).map(|i| (format!("small-{i}.png"), bytes(10 + i, 2_000))));
    files
}

/// Vault A syncs `files` to the empty repository at `url`, and the server asks for `asked` of them; vault B, another
/// computer, gets pointers, downloads one and then the rest; a second copy of a file the server holds is not sent again.
/// `tag` names the two vaults.
fn vault_media_round(st: &Stack, git: &Git, url: &str, files: &[(String, Vec<u8>)], asked: usize, tag: &str) {
    let tree = TreeLock::default();
    let sent = || crate::git::lfs::UPLOADS.with(std::cell::Cell::get);
    let a = st.connected(git, &format!("{tag}-a"), url);
    for (name, bytes) in files {
        crate::fsutil::write_atomic(&a.join(name), bytes).unwrap();
    }
    let before = sent();
    assert!(crate::gitsync::sync(git, &a, &options("a"), &tree).unwrap().pushed);
    assert_eq!(sent() - before, asked, "the files that went to the LFS store");

    let b = st.connected(git, &format!("{tag}-b"), url);
    crate::gitsync::sync(git, &b, &options("b"), &tree).unwrap();
    for (name, bytes) in files {
        let pointer = crate::git::lfs::parse_pointer(&crate::fsutil::read(b.join(name)).unwrap()).expect("a pointer");
        assert_eq!(pointer.size, bytes.len() as u64, "{name}");
    }
    let (first, content) = &files[0];
    crate::git::lfs::download(git, &b, Path::new(first), &tree).unwrap();
    assert!(crate::fsutil::read(b.join(first)).unwrap() == *content, "{first}");
    crate::git::lfs::pull_all(git, &b, &tree).unwrap();
    for (name, bytes) in files {
        assert!(crate::fsutil::read(b.join(name)).unwrap() == *bytes, "{name}");
    }

    crate::fsutil::write_atomic(&a.join("Copy.png"), &files[0].1).unwrap();
    let before = sent();
    assert!(crate::gitsync::sync(git, &a, &options("a"), &tree).unwrap().pushed);
    assert_eq!(sent(), before, "the server has it");
}

/// The stack with the real git-lfs, which its hermetic git hides; `None` (and a note) without git-lfs (BUILD-018).
fn media_stack(tag: &str) -> Option<Stack> {
    if crate::dataflow::skip_without("git-lfs", Git::default().lfs_version().is_some()) {
        return None;
    }
    let mut st = Stack::new(tag);
    crate::git::show_lfs(&mut st.git);
    Some(st)
}

// The stack's ROOT_URL is its plain http address on 127.0.0.1, so this is the address of the remote too: file addresses of
// another origin on this computer (the TLS front, port 13443) are refused by design (SEC-105).
// spec: SYNC-250, SEC-105
#[test]
#[ignore = "needs the Forgejo test stack: tests/forgejo-env/forgejo-env.sh up"]
fn forgejo_env_a_vaults_media_go_to_the_server_and_come_back_with_a_token() {
    let Some(st) = media_stack("media") else { return };
    let token = make_token();
    let name = new_repo("media");
    st.keep("shale", token.expose());
    let files = media_files();
    vault_media_round(&st, &st.git, &server().https_remote("shale", "shale", &name), &files, files.len(), "first");
    // the same files in another repository: the server has them and asks for none, and they still come back from there
    vault_media_round(&st, &st.git, &server().https_remote("shale", "shale", &new_repo("media-again")), &files, 0, "again");
}

// spec: SYNC-250, SEC-105, SYNC-081
#[test]
#[ignore = "needs the Forgejo test stack: tests/forgejo-env/forgejo-env.sh up"]
fn forgejo_env_ssh_a_vaults_media_go_to_the_server_and_come_back_with_a_key() {
    let Some(st) = media_stack("media-ssh") else { return };
    let key = make_key(&st.root, "plain", "");
    register_key(&public_of(&key));
    let git = st.ssh_git(&key, &st.root.join("no-agent.sock"));
    let files = media_files();
    vault_media_round(&st, &git, &ssh_remote(&new_repo("media-ssh")), &files, files.len(), "ssh");
}

// spec: DEV-109
#[test]
#[ignore = "needs the Forgejo test stack: tests/forgejo-env/forgejo-env.sh up"]
fn forgejo_env_dev_109_the_stack_has_the_seeded_repository_with_its_two_commits() {
    use crate::http_curl::{self, Account};
    let account = Account { url: String::new(), username: "shale".into(), password: Secret::new(PASSWORD) };
    let get = |path: &str| {
        http_curl::request_with("GET", &format!("http://127.0.0.1:{PORT}/api/v1{path}"), &["Accept: application/json"], "", &account)
            .unwrap_or_else(|e| panic!("Forgejo is not up on 127.0.0.1:{PORT} (tests/forgejo-env/forgejo-env.sh up): {e}"))
    };
    let repo = get("/repos/shale/ui-sync");
    assert_eq!(repo.status, 200, "{}", repo.body);
    let v: serde_json::Value = serde_json::from_str(&repo.body).unwrap();
    assert_eq!(v["private"], true);
    assert_eq!(v["default_branch"], "main");
    let commits = get("/repos/shale/ui-sync/commits?sha=main&limit=10");
    assert_eq!(commits.status, 200, "{}", commits.body);
    let list: serde_json::Value = serde_json::from_str(&commits.body).unwrap();
    let messages: Vec<String> = list.as_array().unwrap().iter().map(|c| c["commit"]["message"].as_str().unwrap().trim().to_string()).collect();
    assert_eq!(messages, ["A second note on the server", "A note on the server"], "newest first");
    for (file, text) in [("Alpha.md", "remote text"), ("Second.md", "the second commit")] {
        let raw = get(&format!("/repos/shale/ui-sync/raw/{file}?ref=main"));
        assert_eq!(raw.status, 200, "{file}: {}", raw.body);
        assert!(raw.body.contains(text), "{file}: {}", raw.body);
    }
}
