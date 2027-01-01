//! A vault is not in the temporary folder, and the folders of the tests are: on Windows a sandbox that only takes temporary folders is
//! never seen by a test whose vault is one of those. The test program starts itself with a temporary folder of its own beside the vault.

use super::http_server_tests::HttpServer;
use super::tests::{write, Env};
use super::*;

const DIR: &str = "SHALE_TEST_OUTSIDE_TEMP";

/// The part that runs in the second test program: a vault beside its temporary folder fetches from a server of this computer and pushes to it.
#[test]
fn child() {
    let Some(dir) = std::env::var_os(DIR).map(PathBuf::from) else { return };
    let env = Env::new("outside-temp");
    let source = env.folder("source");
    env.git(&source, &["init", "--quiet"]);
    write(&source, "Note.md", "text\n");
    env.git(&source, &["add", "-A"]);
    env.git(&source, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "x"]);
    let server = HttpServer::start(&env.root, None);
    let address = format!("{}/source/.git", server.address);
    let vault = dir.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    env.git(&vault, &["init", "--quiet"]);
    env.git(&vault, &["remote", "add", REMOTE, &address]);
    if let Err(why) = transfer::fetch(&env.git, &vault) {
        // the broker's words come from another process, after git has ended
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while crate::connlog::read().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("git: {}\nthe broker: {:?}", why, crate::connlog::read());
    }
    assert_eq!(env.git(&vault, &["rev-parse", "refs/remotes/origin/main"]), env.git(&source, &["rev-parse", "HEAD"]));
    // and it sends: a new branch of the remote
    let out = transfer::push(&env.git, &vault, &[], OsStr::new("refs/remotes/origin/main:refs/heads/sent")).unwrap();
    assert!(out.ok, "{}", out.stderr);
    assert_eq!(env.git(&source, &["rev-parse", "sent"]), env.git(&source, &["rev-parse", "HEAD"]));
    println!("fetched");
}

/// Runs [`child`] in a program whose temporary folder is `tmp`, whose vault is below `dir` and whose home is `home`: whether it fetched, and what it said.
fn fetches(dir: &Path, home: &Path, tmp: &Path) -> (bool, String) {
    let mut cmd = crate::program::unconfined(std::env::current_exe().unwrap(), crate::program::Why::TestOnly);
    cmd.args(["--exact", "git::outside_temp_tests::child", "--nocapture"]).env(DIR, dir).env("HOME", home).env_remove("XDG_CONFIG_HOME");
    for name in ["TMPDIR", "TMP", "TEMP"] {
        cmd.env(name, tmp);
    }
    let out = cmd.output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success() && said.contains("fetched"), said)
}

// spec: SEC-071, SEC-121, SEC-060
#[test]
fn sec_071_a_vault_outside_the_temporary_folder_fetches_over_http_through_the_broker() {
    if Git::default().version().is_none() {
        eprintln!("skipping: git is not installed here");
        return;
    }
    // two folders side by side with short names: the endpoint of the broker is a socket below the second one, and its path has a limit
    let (out, tmp) = (test_dir::TestDir::new("v"), test_dir::TestDir::for_sockets("o"));
    let inside = tmp.join("h");
    std::fs::create_dir_all(&inside).unwrap();
    let runs = [
        ("the vault and the home inside", tmp.join("in"), inside.clone()),
        ("the vault outside", out.join("a"), inside),
        ("the home outside", tmp.join("in2"), out.to_path_buf()),
        ("both outside, as a person has them", out.join("b"), out.to_path_buf()),
    ];
    // (`HOME` is the home of git; `USERPROFILE` stays, because the ledger of the sandbox's permissions is below it and all runs share it)
    let failed: Vec<String> = runs.iter().map(|(what, dir, home)| (what, fetches(dir, home, &tmp))).filter(|(_, (fetched, _))| !fetched).map(|(what, (_, said))| format!("== {what}: {said}")).collect();
    assert!(failed.is_empty(), "{} of {} runs did not fetch\n{}", failed.len(), runs.len(), failed.join("\n"));
}
