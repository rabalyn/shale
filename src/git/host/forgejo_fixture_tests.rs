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

/// One running copy of the stack, as a test reaches it: the address that git and Git LFS use (the server's own `ROOT_URL`), the
/// plain port for what a fixture asks itself, and the authority of the server's certificate where it has one.
pub(crate) struct Instance {
    scheme: &'static str,
    port: u16,
    api_port: u16,
    pub(crate) ca: Option<PathBuf>,
}

impl Instance {
    /// The normal stack: plain HTTP.
    pub(crate) fn plain() -> Instance {
        Instance { scheme: "http", port: PORT, api_port: PORT, ca: None }
    }

    /// The second copy, whose `ROOT_URL` is its TLS front (`SHALE_FORGEJO_ENV_HTTPS=yes`, `.forgejo/scripts/env-tests.sh`).
    pub(crate) fn https() -> Instance {
        let ca = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/forgejo-env/certs/ca.crt");
        Instance { scheme: "https", port: 15443, api_port: 15000, ca: Some(ca) }
    }

    pub(crate) fn server(&self) -> Server {
        Server { kind: Kind::Forgejo, scheme: self.scheme.into(), host: format!("127.0.0.1:{}", self.port), ssh_port: None }
    }

    /// The same server over its plain port: a fixture's own calls need no certificate.
    fn api_server(&self) -> Server {
        Server { kind: Kind::Forgejo, scheme: "http".into(), host: format!("127.0.0.1:{}", self.api_port), ssh_port: None }
    }

    /// One `POST` to the plain port.
    fn post(&self, path: &str, headers: &[&str], body: &str, account: &Account) -> http_curl::Response {
        let url = format!("http://127.0.0.1:{}{path}", self.api_port);
        let start = if self.ca.is_some() { "SHALE_FORGEJO_ENV_PROJECT=shale-forgejo-https SHALE_FORGEJO_ENV_PORT=15000 SHALE_FORGEJO_ENV_HTTPS=yes " } else { "" };
        http_curl::request_with("POST", &url, headers, body, account).unwrap_or_else(|e| panic!("Forgejo is not up on 127.0.0.1:{} ({start}tests/forgejo-env/forgejo-env.sh up): {e}", self.api_port))
    }

    /// A new access token of the seeded administrator, made through the API with the password.
    pub(crate) fn make_token(&self) -> Secret {
        let account = Account { url: String::new(), username: "shale".into(), password: Secret::new(PASSWORD) };
        let body = serde_json::json!({ "name": unique("t"), "scopes": ["all"] }).to_string();
        let r = self.post("/api/v1/users/shale/tokens", &["Content-Type: application/json", "Accept: application/json"], &body, &account);
        assert_eq!(r.status, 201, "{}", r.body);
        let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
        Secret::new(v["sha1"].as_str().expect("the token"))
    }

    /// A new private repository of the administrator.
    pub(crate) fn new_repo(&self, prefix: &str) -> String {
        let name = unique(prefix);
        api::create(&self.api_server(), &self.make_token(), &name, "made by a test").unwrap();
        name
    }

    /// Does the LFS store of the repository hold the object? The batch API says it has a download for it.
    pub(crate) fn lfs_holds(&self, token: &Secret, repo: &str, oid: &str, size: usize) -> bool {
        let account = Account { url: String::new(), username: "shale".into(), password: token.clone() };
        let body = serde_json::json!({"operation": "download", "transfers": ["basic"], "objects": [{"oid": oid, "size": size}]}).to_string();
        let r = self.post(&format!("/shale/{repo}.git/info/lfs/objects/batch"), &["Content-Type: application/vnd.git-lfs+json", "Accept: application/vnd.git-lfs+json"], &body, &account);
        assert_eq!(r.status, 200, "{}", r.body);
        let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
        v["objects"][0]["actions"]["download"].is_object()
    }
}

pub(crate) fn server() -> Server {
    Instance::plain().server()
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

/// A new access token of the seeded administrator of the normal stack.
pub(crate) fn make_token() -> Secret {
    Instance::plain().make_token()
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

    /// Keep `token` for `user` of the normal stack the way the keyring would hold it for the helper.
    pub(crate) fn keep(&self, user: &str, token: &str) {
        self.keep_for(&server(), user, token);
    }

    /// [`Stack::keep`] for another server.
    pub(crate) fn keep_for(&self, server: &Server, user: &str, token: &str) {
        let key = credentials::server_key(&server.base()).unwrap();
        let mut c = Command::new(self.root.join("bin/secret-tool"));
        c.args(["store", "--label", "test", "application", "shale-git", "server", &key, "user", user]).env("FAKE_SECRET_DIR", self.root.join("secrets")).stdin(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child.stdin.take().unwrap().write_all(token.as_bytes()).unwrap();
        assert!(child.wait().unwrap().success());
    }

    /// From here on git's own settings of the test, in a global configuration file of its folder, are these lines of `[http]`.
    /// Nothing else is set: no variable and no switch of the tests, so that Shale reads them as it reads a person's.
    pub(crate) fn http_settings(&mut self, lines: &str) {
        let file = self.root.join("gitconfig");
        std::fs::write(&file, format!("[http]\n{lines}")).unwrap();
        self.git.env.push(("GIT_CONFIG_GLOBAL".into(), file.into_os_string()));
    }

    /// Trust the authority of `copy`'s certificate, by git's `http.sslCAInfo`.
    pub(crate) fn trust(&mut self, copy: &Instance) {
        let ca = copy.ca.as_ref().expect("a copy with a certificate").to_str().expect("a UTF-8 path");
        let quoted = ca.replace('\\', "\\\\").replace('"', "\\\"");
        self.http_settings(&format!("\tsslCAInfo = \"{quoted}\"\n"));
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

/// A new private repository of the administrator of the normal stack.
pub(crate) fn new_repo(prefix: &str) -> String {
    Instance::plain().new_repo(prefix)
}
