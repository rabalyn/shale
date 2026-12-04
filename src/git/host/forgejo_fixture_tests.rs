//! The fixtures of the tests against a real Forgejo in a container (`tests/forgejo-env/`): the
//! stack's ports and administrator, a hermetic git whose askpass is the Shale executable, tokens,
//! keys and repositories. Shared by the sync wizard's tests (the git sync add-on) and the tests of
//! the site publish (EXT-093: both use the core git API).

use super::api;
use super::provider::{Kind, Server};
use super::ssh;
use crate::git::{credentials, Git};
use crate::http_curl::{self, Account};
use crate::secret::Secret;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) const PORT: u16 = 13000;
pub(crate) const PASSWORD: &str = "shale-forgejo-test-1";
pub(crate) const PASSPHRASE: &str = "correct horse battery staple";

pub(crate) fn server() -> Server {
    Server { kind: Kind::Forgejo, scheme: "http".into(), host: format!("127.0.0.1:{PORT}"), ssh_port: None }
}

/// The Shale executable that cargo built for the tests: a bin target is built in a folder above the
/// test binary (`target/debug/shale`); `SHALE_ENV_TESTS_BIN` names another.
pub(crate) fn shale_binary() -> PathBuf {
    if let Some(p) = std::env::var_os("SHALE_ENV_TESTS_BIN") {
        return PathBuf::from(p);
    }
    let exe = std::env::current_exe().unwrap();
    let name = if cfg!(windows) { "shale.exe" } else { "shale" };
    exe.ancestors().skip(1).map(|d| d.join(name)).find(|c| c.is_file() && *c != exe).unwrap_or_else(|| panic!("the shale executable is not built above {} (cargo test builds it)", exe.display()))
}

pub(crate) fn unique(prefix: &str) -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    format!("{prefix}-{}-{n}", std::process::id())
}

/// A new access token of the seeded administrator, made through the API with the password.
pub(crate) fn make_token() -> Secret {
    let account = Account { url: String::new(), username: "shale".into(), password: Secret::new(PASSWORD) };
    let body = serde_json::json!({ "name": unique("t"), "scopes": ["all"] }).to_string();
    let r = http_curl::request_with("POST", &format!("http://127.0.0.1:{PORT}/api/v1/users/shale/tokens"), &["Content-Type: application/json", "Accept: application/json"], &body, &account)
        .unwrap_or_else(|e| panic!("Forgejo is not up on 127.0.0.1:{PORT} (tests/forgejo-env/forgejo-env.sh up): {e}"));
    assert_eq!(r.status, 201, "{}", r.body);
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    Secret::new(v["sha1"].as_str().expect("the token"))
}

/// A hermetic git whose askpass is the Shale executable and whose keyring is a pretend `secret-tool`.
pub(crate) struct Stack {
    pub(crate) root: test_dir::TestDir,
    pub(crate) git: Git,
}

impl Stack {
    pub(crate) fn new(tag: &str) -> Stack {
        let root = test_dir::TestDir::new(&format!("forgejo-{tag}"));
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(root.join("secrets")).unwrap();
        let fake = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/askpass/secret-tool")).unwrap();
        crate::test_exec::write_script(&root.join("bin/secret-tool"), &fake);
        let mut git = super::ui_git(&root);
        let rest = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(std::iter::once(root.join("bin")).chain(std::env::split_paths(&rest))).unwrap();
        git.env.push(("PATH".into(), path));
        git.env.push(("FAKE_SECRET_DIR".into(), root.join("secrets").into_os_string()));
        credentials::attach(&mut git, &shale_binary());
        Stack { root, git }
    }

    /// Keep `token` for `user` the way the keyring would hold it for the helper.
    pub(crate) fn keep(&self, user: &str, token: &str) {
        let key = credentials::server_key(&server().base()).unwrap();
        let mut c = Command::new(self.root.join("bin/secret-tool"));
        c.args(["store", "--label", "test", "application", "shale-git", "server", &key, "user", user]).env("FAKE_SECRET_DIR", self.root.join("secrets")).stdin(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child.stdin.take().unwrap().write_all(token.as_bytes()).unwrap();
        assert!(child.wait().unwrap().success());
    }

    pub(crate) fn vault(&self, name: &str) -> PathBuf {
        let v = self.root.join(name);
        std::fs::create_dir_all(&v).unwrap();
        v
    }
}

pub(crate) const SSH_PORT: u16 = 13022;

/// Register a public key with the seeded administrator through the API (SYNC-081).
pub(crate) fn register_key(public: &str) {
    let account = Account { url: String::new(), username: "shale".into(), password: Secret::new(PASSWORD) };
    let body = serde_json::json!({ "title": unique("k"), "key": public }).to_string();
    let r = http_curl::request_with("POST", &format!("http://127.0.0.1:{PORT}/api/v1/user/keys"), &["Content-Type: application/json", "Accept: application/json"], &body, &account)
        .unwrap_or_else(|e| panic!("Forgejo is not up on 127.0.0.1:{PORT} (tests/forgejo-env/forgejo-env.sh up): {e}"));
    assert_eq!(r.status, 201, "{}", r.body);
}

pub(crate) fn ssh_remote(repo: &str) -> String {
    format!("ssh://git@127.0.0.1:{SSH_PORT}/shale/{repo}.git")
}

impl Stack {
    /// A git that signs in over SSH with `key` (the command of the wizard, SYNC-056) and this agent
    /// socket; a `known_hosts` file of the test keeps the real one of the person untouched.
    pub(crate) fn ssh_git(&self, key: &Path, sock: &Path) -> Git {
        let mut git = self.git.clone();
        let hosts = self.root.join("known_hosts");
        // the host is confirmed the way the wizard does (SYNC-085): scanned, then written to the file
        let host = super::hostkey::Host { name: "127.0.0.1".into(), port: Some(SSH_PORT) };
        super::hostkey::trust(&hosts, &super::hostkey::scan(&self.git, &host).unwrap()).unwrap();
        let cmd = ssh::ssh_command(Some(key), Some(&hosts)).unwrap();
        git.env.push(("GIT_SSH_COMMAND".into(), cmd.into()));
        git.env.push(("SSH_AUTH_SOCK".into(), sock.as_os_str().to_os_string()));
        git
    }
}

/// A new private repository of the administrator.
pub(crate) fn new_repo(prefix: &str) -> String {
    let name = unique(prefix);
    api::create(&server(), &make_token(), &name, "made by a test").unwrap();
    name
}
