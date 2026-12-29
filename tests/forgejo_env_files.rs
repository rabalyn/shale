//! The TLS front and the `add-key` command of the Forgejo test stack (`tests/forgejo-env/`, DEV-170, #1034): the stack's own CA and
//! certificate, and the registration of the public key that a window of the UI tests made. The tests put a stand-in `curl` first on the
//! PATH, which logs its calls, so no server is needed; the real stack is the scenarios' (`tests/ui/sync.conf`).
//! Linux only: the stack scripts are POSIX shell for podman.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use test_dir::TestDir;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The stand-in for `curl`: every call is a line of `log` (the arguments) and the body of the request (`-d`) is in `body`; it answers
/// success unless the file `refuse` exists.
const FAKE_CURL: &str = r#"#!/bin/sh
echo "curl $*" >> "$FAKE/log"
while [ $# -gt 0 ]; do
  case $1 in
    -d) echo "$2" >> "$FAKE/body"; shift 2 ;;
    *) shift ;;
  esac
done
[ ! -f "$FAKE/refuse" ]
"#;

const KEY_WORDS: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOZ0ZXN0a2V5Zm9yc2hhbGV1aXRlc3RzMDAwMDAwMDAw";
const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOZ0ZXN0a2V5Zm9yc2hhbGV1aXRlc3RzMDAwMDAwMDAw Shale on shale-ui";

struct Rig {
    dir: TestDir,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let dir = TestDir::new(&format!("forgejo-env-files-{tag}"));
        for sub in ["bin", "fake", "server/home/.ssh"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let curl = dir.join("bin/curl");
        std::fs::write(&curl, FAKE_CURL).unwrap();
        std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
        Rig { dir }
    }

    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join("server/home/.ssh").join(name), text).unwrap();
    }

    fn add_key(&self, args: &[&str], server_dir: bool) -> Output {
        let path = format!("{}:{}", self.dir.join("bin").display(), std::env::var("PATH").unwrap_or_default());
        let mut c = Command::new("sh");
        c.arg(root().join("tests/forgejo-env/forgejo-env.sh"))
            .arg("add-key")
            .args(args)
            .env("PATH", path)
            .env("FAKE", self.dir.join("fake"))
            .env("SHALE_FORGEJO_ENV_URL", "http://stand-in.test:1")
            .env("SHALE_FORGEJO_ENV_COMPOSE", "true")
            .env("SHALE_ENV_LOCK_FILE", self.dir.join("lock"))
            .env_remove("SHALE_ENV_LOCK_TOKEN")
            .env_remove("SHALE_UI_SERVER_DIR");
        if server_dir {
            c.env("SHALE_UI_SERVER_DIR", self.dir.join("server"));
        }
        c.output().expect("sh runs")
    }

    fn fake(&self, file: &str) -> String {
        std::fs::read_to_string(self.dir.join("fake").join(file)).unwrap_or_default()
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

// spec: DEV-170
#[test]
fn dev_170_add_key_registers_the_public_key_of_the_window_without_its_comment() {
    let rig = Rig::new("ok");
    rig.put("shale_forgejo.pub", &format!("{KEY}\n"));
    rig.put("id_other.pub", "ssh-ed25519 AAAA not-one-of-ours\n");
    rig.put("shale_forgejo", "private part is never read\n");
    let out = rig.add_key(&[], true);
    assert!(out.status.success(), "{}", stderr(&out));
    let body = rig.fake("body");
    assert_eq!(body.lines().count(), 1, "one key, one call: {body}");
    assert!(body.contains(&format!("\"key\":\"{KEY_WORDS}\"")), "{body}");
    assert!(!body.contains("Shale on"), "the comment is not sent: {body}");
    let log = rig.fake("log");
    assert!(log.contains("-u shale:shale-forgejo-test-1") && log.contains("-X POST") && log.contains("http://stand-in.test:1/api/v1/user/keys"), "{log}");
}

// spec: DEV-170
#[test]
fn dev_170_add_key_fails_with_exit_1_without_a_key_or_when_the_server_refuses() {
    let rig = Rig::new("fail");
    assert_eq!(rig.add_key(&[], false).status.code(), Some(1), "no folder named");
    assert_eq!(rig.add_key(&[], true).status.code(), Some(1), "no key in the folder");
    rig.put("shale_forgejo.pub", &format!("{KEY}\n"));
    std::fs::write(rig.dir.join("fake/refuse"), "").unwrap();
    let out = rig.add_key(&[], true);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("did not take the key"), "{}", stderr(&out));
}

// spec: DEV-170
#[test]
fn dev_170_add_key_takes_only_one_plain_ed25519_line_and_nothing_from_the_command_line() {
    let rig = Rig::new("shape");
    for bad in ["ssh-rsa AAAAB3 x\n", "ssh-ed25519 AAAA\"},{\"x\":\" x\n", "ssh-ed25519 AA$(touch pwned)AA x\n", "garbage\n", &format!("ssh-ed25519 {}\n", "A".repeat(2000))] {
        rig.put("shale_forgejo.pub", bad);
        let out = rig.add_key(&[], true);
        assert_eq!(out.status.code(), Some(2), "{bad:?}: {}", stderr(&out));
    }
    assert_eq!(rig.fake("log"), "", "the server was asked nothing");
    // a link is not read
    std::fs::remove_file(rig.dir.join("server/home/.ssh/shale_forgejo.pub")).unwrap();
    std::fs::write(rig.dir.join("outside.pub"), format!("{KEY}\n")).unwrap();
    std::os::unix::fs::symlink(rig.dir.join("outside.pub"), rig.dir.join("server/home/.ssh/shale_link.pub")).unwrap();
    assert_eq!(rig.add_key(&[], true).status.code(), Some(1));
    // a word on the command line is refused
    rig.put("shale_forgejo.pub", &format!("{KEY}\n"));
    assert_eq!(rig.add_key(&["/etc/passwd"], true).status.code(), Some(2));
    assert_eq!(rig.fake("log"), "");
    assert!(!root().join("tests/forgejo-env/pwned").exists());
}

// spec: DEV-170
#[test]
fn dev_170_up_makes_the_certificates_and_waits_for_the_tls_front_and_the_lock_covers_add_key() {
    let script = std::fs::read_to_string(root().join("tests/forgejo-env/forgejo-env.sh")).unwrap();
    assert!(script.contains("up|down|reset|add-key) . ../env-lock.sh; . ../env-up.sh; shale_env_lock"), "the commands that use the stack take the lock (DEV-034)");
    let up = script.split("  up)").nth(1).and_then(|s| s.split("  down)").next()).expect("the up branch");
    assert!(up.find("./setup-certs.sh").unwrap() < up.find("up -d").unwrap(), "the certificate exists before the front starts");
    assert!(up.contains("--cacert certs/ca.crt") && !script.contains(" -k ") && !script.contains("--insecure"), "the front is checked against the stack's own CA");
    let compose = std::fs::read_to_string(root().join("tests/forgejo-env/compose.yaml")).unwrap();
    assert!(compose.contains("network_mode: \"service:forgejo\"") && compose.contains("127.0.0.1:${SHALE_FORGEJO_ENV_P_TLS:-13443}:3443") && compose.contains("@sha256:"), "{compose}");
    let conf = std::fs::read_to_string(root().join("tests/forgejo-env/httpd-tls.conf")).unwrap();
    assert!(conf.contains("Listen 3443") && conf.contains("ProxyPass / http://127.0.0.1:3000/"), "{conf}");
    assert!(std::fs::read_to_string(root().join(".gitignore")).unwrap().lines().any(|l| l == "/tests/forgejo-env/certs/"), "the CA and key are never committed");
}

// spec: DEV-196
#[test]
fn dev_196_the_https_switch_makes_the_tls_front_the_servers_own_address_and_takes_only_yes_or_no() {
    let rig = Rig::new("https");
    let compose = rig.dir.join("bin/fake-compose");
    std::fs::write(&compose, "#!/bin/sh\necho \"$SHALE_FORGEJO_ENV_ROOT_URL\" >> \"$FAKE/root-url\"\n").unwrap();
    std::fs::set_permissions(&compose, std::fs::Permissions::from_mode(0o755)).unwrap();
    let status = |https: Option<&str>, port: Option<&str>| {
        let path = format!("{}:{}", rig.dir.join("bin").display(), std::env::var("PATH").unwrap_or_default());
        let mut c = Command::new("sh");
        c.arg(root().join("tests/forgejo-env/forgejo-env.sh"))
            .arg("status")
            .env("PATH", path)
            .env("FAKE", rig.dir.join("fake"))
            .env("SHALE_FORGEJO_ENV_COMPOSE", "fake-compose")
            .env_remove("SHALE_FORGEJO_ENV_PROJECT")
            .env_remove("SHALE_FORGEJO_ENV_PORT")
            .env_remove("SHALE_FORGEJO_ENV_HTTPS");
        if let Some(v) = https {
            c.env("SHALE_FORGEJO_ENV_HTTPS", v);
        }
        if let Some(v) = port {
            c.env("SHALE_FORGEJO_ENV_PORT", v);
        }
        c.output().expect("sh runs")
    };
    for (https, port) in [(None, None), (Some("no"), None), (Some("yes"), Some("15000"))] {
        let out = status(https, port);
        assert!(out.status.success(), "{}", stderr(&out));
    }
    let bad = status(Some("maybe"), None);
    assert_eq!(bad.status.code(), Some(2), "{}", stderr(&bad));
    assert_eq!(rig.fake("root-url"), "http://127.0.0.1:13000/\nhttp://127.0.0.1:13000/\nhttps://127.0.0.1:15443/\n", "the refused value ran nothing");
    let file = std::fs::read_to_string(root().join("tests/forgejo-env/compose.yaml")).unwrap();
    assert!(file.contains("FORGEJO__server__ROOT_URL: ${SHALE_FORGEJO_ENV_ROOT_URL:-http://127.0.0.1:13000/}"), "{file}");
}
