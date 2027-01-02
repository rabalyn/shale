//! Tests of the channel between git's askpass helper and the Shale that started git (SEC-054,
//! SEC-055). The helper itself is the real executable (`shale_binary`).

use super::askpass_channel::*;
#[cfg(target_os = "linux")]
use super::host::forgejo_fixture_tests::shale_binary;
use super::{credentials, Git};
use crate::secret::Secret;
#[cfg(target_os = "linux")]
use std::ffi::OsString;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use test_dir::TestDir;

/// The tests that take a lease of the process-wide channel (`lease()`, a `Git` with the helper attached) take this first: the
/// channel lives while any lease does, so in a release run (tests are threads of one process) another such test would keep
/// the channel alive past the `drop` that the test of its end looks at.
pub(crate) static GLOBAL_CHANNEL: std::sync::Mutex<()> = std::sync::Mutex::new(());

const PROMPT: &str = "Password for 'https://ada@git.test': ";

/// A broker that holds the token `tok-ada` for `ada` on `https://git.test` and nothing else.
fn broker(dir: &TestDir) -> Arc<Broker> {
    Broker::start(dir.join("channel"), |server: &str, user: &str| (server == "https://git.test" && user == "ada").then(|| Secret::new("tok-ada"))).unwrap()
}

fn token(s: Option<Secret>) -> Option<String> {
    s.map(|s| s.expose().to_string())
}

/// The executable started the way git starts its askpass program, with what the caller puts in.
#[cfg(target_os = "linux")]
fn helper(prompt: &str, env: &[(&str, OsString)]) -> Output {
    let mut c = Command::new(shale_binary());
    c.arg(prompt).env(credentials::ASKPASS_ENV, "1").env_remove(CHANNEL_ENV).env_remove(NONCE_ENV).stdin(Stdio::null());
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().unwrap()
}

#[cfg(target_os = "linux")]
fn env_of(lease: &Lease, b: &Broker) -> Vec<(&'static str, OsString)> {
    let [(_, dir), (_, nonce)] = lease.env();
    assert_eq!(Path::new(&dir), b.dir());
    vec![(CHANNEL_ENV, dir), (NONCE_ENV, nonce)]
}

// spec: SEC-054
#[cfg(target_os = "linux")]
#[test]
fn sec_054_the_helper_started_without_a_channel_or_a_nonce_prints_nothing_and_fails() {
    let o = helper(PROMPT, &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
    // a nonce without a channel, and a channel that nobody listens on
    let dir = TestDir::new("askpass-channel-none");
    let o = helper(PROMPT, &[(NONCE_ENV, "abc".into())]);
    assert!(o.status.code() == Some(1) && o.stdout.is_empty());
    let o = helper(PROMPT, &[(CHANNEL_ENV, dir.join("nobody").into_os_string()), (NONCE_ENV, "abc".into())]);
    assert!(o.status.code() == Some(1) && o.stdout.is_empty());
}

// spec: SEC-054
#[cfg(target_os = "linux")]
#[test]
fn sec_054_a_wrong_nonce_gets_nothing_and_the_right_one_the_token() {
    let dir = TestDir::new("askpass-channel-nonce");
    let b = broker(&dir);
    let lease = b.lease(None, 5).unwrap();
    let env = env_of(&lease, &b);
    let wrong = [(CHANNEL_ENV, env[0].1.clone()), (NONCE_ENV, "0".repeat(32).into())];
    let o = helper(PROMPT, &wrong);
    assert!(o.status.code() == Some(1) && o.stdout.is_empty(), "a wrong nonce");
    // the real executable gets the token with the right one
    let o = helper(PROMPT, &env);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "tok-ada\n");
    // another nonce of another run does not open this run, and a nonce made up from a longer one neither
    let other = b.lease(None, 5).unwrap();
    let [(_, _), (_, other_nonce)] = other.env();
    assert_ne!(other_nonce, env[1].1);
    assert_eq!(other_nonce.len(), 32);
    assert_eq!(token(ask(b.dir(), &other_nonce.to_string_lossy(), PROMPT)), Some("tok-ada".into()));
    assert!(ask(b.dir(), &format!("{}0", env[1].1.to_string_lossy()), PROMPT).is_none());
    assert!(ask(b.dir(), "", PROMPT).is_none());
}

// spec: SEC-054
#[test]
fn sec_054_a_nonce_answers_once_when_the_run_may_ask_once_and_a_second_use_fails() {
    let dir = TestDir::new("askpass-channel-once");
    let b = broker(&dir);
    let lease = b.lease(None, 1).unwrap();
    let [_, (_, nonce)] = lease.env();
    let nonce = nonce.to_string_lossy().into_owned();
    assert_eq!(token(ask(b.dir(), &nonce, PROMPT)), Some("tok-ada".into()));
    assert!(ask(b.dir(), &nonce, PROMPT).is_none(), "the second use");
}

// spec: SEC-054
#[test]
fn sec_054_a_request_for_another_host_user_or_kind_of_prompt_is_refused() {
    let dir = TestDir::new("askpass-channel-host");
    let b = broker(&dir);
    let lease = b.lease(Some("https://git.test"), 10).unwrap();
    let [_, (_, nonce)] = lease.env();
    let nonce = nonce.to_string_lossy().into_owned();
    // this run may ask for git.test only, even for a host that has a token
    let elsewhere = Broker::start(dir.join("elsewhere"), |_: &str, _: &str| Some(Secret::new("tok-any"))).unwrap();
    let lease2 = elsewhere.lease(Some("https://git.test"), 10).unwrap();
    let [_, (_, nonce2)] = lease2.env();
    let nonce2 = nonce2.to_string_lossy().into_owned();
    assert_eq!(token(ask(elsewhere.dir(), &nonce2, PROMPT)), Some("tok-any".into()));
    assert!(ask(elsewhere.dir(), &nonce2, "Password for 'https://ada@other.test': ").is_none(), "another host");
    // a user without a token, a user name prompt, a prompt that is not git's, a prompt with a line break in it
    for prompt in ["Password for 'https://bob@git.test': ", "Username for 'https://git.test': ", "Password: ", "Password for 'https://ada@git.test': \nx"] {
        assert!(ask(b.dir(), &nonce, prompt).is_none(), "{prompt:?}");
    }
    assert_eq!(token(ask(b.dir(), &nonce, PROMPT)), Some("tok-ada".into()), "refusals spend nothing");
}

// spec: SEC-055
#[test]
fn sec_055_a_nonce_is_valid_while_its_run_lives_and_for_a_limited_number_of_answers() {
    let dir = TestDir::new("askpass-channel-run");
    let b = broker(&dir);
    let lease = b.lease(None, RUN_ANSWERS).unwrap();
    let [_, (_, nonce)] = lease.env();
    let nonce = nonce.to_string_lossy().into_owned();
    for _ in 0..RUN_ANSWERS {
        assert!(ask(b.dir(), &nonce, PROMPT).is_some());
    }
    assert!(ask(b.dir(), &nonce, PROMPT).is_none(), "more than the run may ask");
    drop(lease);
    // the end of the run ends the nonce
    let lease = b.lease(None, 5).unwrap();
    let [_, (_, nonce)] = lease.env();
    let nonce = nonce.to_string_lossy().into_owned();
    assert!(ask(b.dir(), &nonce, PROMPT).is_some());
    drop(lease);
    assert!(ask(b.dir(), &nonce, PROMPT).is_none(), "the run is over");
    assert_eq!(b.live_runs(), 0);
}

// spec: SEC-055
#[test]
fn sec_055_the_channel_goes_when_the_last_run_ends() {
    let dir = TestDir::new("askpass-channel-gone");
    let b = broker(&dir);
    let place = b.dir().to_path_buf();
    drop(b);
    assert!(!place.exists());
    assert!(ask(&place, "x", PROMPT).is_none(), "nobody listens any more");
}

// spec: SEC-054
#[test]
fn sec_054_a_connection_that_sends_nothing_does_not_keep_others_from_being_answered() {
    let dir = TestDir::new("askpass-channel-slow");
    let b = broker(&dir);
    let lease = b.lease(None, 5).unwrap();
    let [_, (_, nonce)] = lease.env();
    let _idle = crate::git::askpass_socket::connect(b.dir(), std::time::Duration::from_secs(1)).unwrap();
    assert_eq!(token(ask(b.dir(), &nonce.to_string_lossy(), PROMPT)), Some("tok-ada".into()));
}

// spec: SEC-054
#[test]
fn sec_054_a_git_that_asks_shale_gets_a_nonce_per_command_and_one_that_does_not_gets_none() {
    let _only = GLOBAL_CHANNEL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = TestDir::new("askpass-channel-git");
    let vault = dir.join("v");
    std::fs::create_dir_all(&vault).unwrap();
    let env_value = |c: &std::process::Command, key: &str| c.get_envs().find(|(k, _)| k.to_str() == Some(key)).and_then(|(_, v)| v.map(|v| v.to_os_string()));
    let mut asks = Git::default();
    credentials::attach(&mut asks, Path::new("/opt/shale"));
    let (one, two) = (asks.command(&vault, args!["status"]), asks.command(&vault, args!["status"]));
    let (n1, n2) = (env_value(&one, NONCE_ENV).unwrap(), env_value(&two, NONCE_ENV).unwrap());
    assert_ne!(n1, n2, "a nonce per run");
    assert_eq!(env_value(&one, CHANNEL_ENV), env_value(&two, CHANNEL_ENV), "one channel while runs live");
    assert!(!asks.env.iter().any(|(k, _)| k == NONCE_ENV), "the nonce is not part of the Git value");
    let plain = Git::default().command(&vault, args!["status"]);
    assert!(env_value(&plain, NONCE_ENV).is_none() && env_value(&plain, CHANNEL_ENV).is_none());
    // a run that is over has no nonce any more: the channel of the last one goes with it
    let channel = env_value(&one, CHANNEL_ENV).unwrap();
    drop((one, two));
    assert!(!Path::new(&channel).exists() || cfg!(windows));
}

// spec: SYNC-054
#[cfg(target_os = "linux")]
#[test]
fn sync_054_git_gets_the_token_from_the_helper_through_the_channel_and_without_it_fails_at_once() {
    use std::io::Write;
    let dir = TestDir::new("askpass-channel-credential");
    let b = broker(&dir);
    let lease = b.lease(None, 5).unwrap();
    let env = env_of(&lease, &b);
    let credential_fill = |input: &str, with_channel: bool| {
        let mut c = Command::new("git");
        c.args(["credential", "fill"])
            .env("GIT_ASKPASS", shale_binary())
            .env(credentials::ASKPASS_ENV, "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if with_channel {
            c.envs(env.iter().map(|(k, v)| (k, v)));
        }
        let mut child = c.spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    };
    let o = credential_fill("protocol=https\nhost=git.test\nusername=ada\n\n", true);
    let text = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success() && text.contains("password=tok-ada"), "{text} {}", String::from_utf8_lossy(&o.stderr));
    let o = credential_fill("protocol=https\nhost=git.test\nusername=ada\n\n", false);
    assert!(!o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("password="), "no channel, no token");
    let o = credential_fill("protocol=https\nhost=git.test\nusername=bob\n\n", true);
    assert!(!o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("password="), "another user");
}

// spec: SEC-060
#[cfg(target_os = "linux")]
#[test]
fn sec_060_the_helper_gets_its_token_through_the_channel_when_started_under_the_policy_of_a_remote_operation_with_the_roots_hidden() {
    use crate::sandbox::policies::git::{self, Remote};
    if !crate::sandbox::available() || !crate::sandbox::hide::hiding_works() {
        eprintln!("skipping: no Landlock, or no user and mount namespace here");
        return;
    }
    // a channel in the folder that the policy names for it (the one `lease` uses), with a keyring of the test
    let root = root().unwrap();
    let work = TestDir::new("ap-hid");
    // a name like the one `lease` gives (16 characters): the socket path of `root()/<name>` stays where the policy shows it. The name of a
    // TestDir is longer, and under a TMPDIR such as `/var/tmp/<folder>` the socket would then move below `/tmp`, which the run hides (#1008)
    let dir = root.join(format!("{:016x}", crate::instance::socket::name_hash(&work.to_string_lossy())));
    assert!(crate::instance::socket::is_in(&dir), "the socket of {} stays in its folder", dir.display());
    let b = Broker::start(dir.clone(), |server: &str, user: &str| (server == "https://git.test" && user == "ada").then(|| Secret::new("tok-ada"))).unwrap();
    let lease = b.lease(None, 5).unwrap();
    let env = env_of(&lease, &b);
    let none = |_: &str| -> Option<OsString> { None };
    let run = git::GitRun { program: Path::new("/usr/bin/git"), dir: &work.join("vault"), git_dirs: &[], temp: &work.join("tmp"), env: &none };
    let mut policy = git::remote(&run, &Remote::Web(443));
    assert!(policy.unix_sockets.contains(&root), "the policy names the folder of the channel: {:?}", policy.unix_sockets);
    // the helper is Shale itself, as git starts it (GIT_ASKPASS)
    policy.read.push(shale_binary());
    let mut cmd = crate::program::confined(shale_binary(), &policy);
    cmd.arg(PROMPT).env(credentials::ASKPASS_ENV, "1").stdin(Stdio::null());
    for (k, v) in &env {
        cmd.env(k, v);
    }
    let o = cmd.output().unwrap();
    assert!(o.status.success(), "{}: {}", o.status, String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "tok-ada\n", "the token reaches the helper through the socket that the policy allows");
    drop((lease, b));
}

// spec: SEC-060
#[cfg(unix)]
#[test]
fn sec_060_the_folder_of_the_channel_is_one_where_the_socket_stays_even_when_the_temp_folder_is_long() {
    // the policy of a remote operation names this folder and nothing else; a socket that the system moved to another folder
    // (a path over the limit of a socket, as with a long `TMPDIR`) would be hidden from the helper
    let own = root().unwrap();
    assert!(crate::instance::socket::is_in(&own.join("0".repeat(16))), "{}", own.display());
    let private = crate::fsutil::private_temp_root(ROOT_PREFIX).unwrap();
    if crate::instance::socket::is_in(&private.join("0".repeat(16))) {
        assert_eq!(own, private, "a short private folder is the one");
    } else {
        assert_eq!(own, crate::fsutil::private_temp_root_in(Path::new("/tmp"), ROOT_PREFIX).unwrap(), "a long one goes below /tmp");
    }
    // a lease of this process is made below it, and its socket is in the folder it names
    let _only = GLOBAL_CHANNEL.lock().unwrap_or_else(|e| e.into_inner());
    let lease = lease().unwrap();
    let dir = std::path::PathBuf::from(&lease.env()[0].1);
    assert_eq!(dir.parent(), Some(own.as_path()));
    assert!(std::fs::read_dir(&dir).unwrap().next().is_some(), "the socket is in {}", dir.display());
}

/// A login for the user `ada` of `https://git.test`.
fn answers() -> Arc<Answers> {
    Arc::new(|p: &credentials::Prompt| Some(Secret::new(if p.password { "pw" } else { "ada" })))
}

fn asks(lease: &Lease, prompt: &str) -> Option<String> {
    let [(_, dir), (_, nonce)] = lease.env();
    token(ask(Path::new(&dir), nonce.to_str().unwrap(), prompt))
}

// spec: SEC-122
#[test]
fn sec_122_a_process_of_the_run_gets_the_login_of_the_one_server_only() {
    #[cfg(windows)]
    let job = Some(crate::broker::peer::own_test_job().to_string());
    #[cfg(not(windows))]
    let job = None;
    let lease = lease_with("https://git.test", answers()).unwrap();
    lease.belongs_to(std::process::id(), job);
    assert_eq!(asks(&lease, "Username for 'https://git.test': ").as_deref(), Some("ada"));
    assert_eq!(asks(&lease, "Password for 'https://ada@git.test': ").as_deref(), Some("pw"));
    for other in ["https://evil.test", "http://git.test", "https://git.test:8443", "https://git.test.evil.test"] {
        assert_eq!(asks(&lease, &format!("Password for '{other}': ")), None, "{other}");
    }
}

// spec: SEC-122
#[test]
fn sec_122_a_process_outside_the_run_gets_nothing_with_the_right_nonce() {
    // the run is another program: this one is not among its processes
    let mut other = crate::program::unconfined(std::env::current_exe().unwrap(), crate::program::Why::TestOnly);
    other.args(["--exact", "git::askpass_channel_tests::waits_for_its_end"]).env("SHALE_TEST_WAITS", "1").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null());
    let mut child = crate::program::spawn(&mut other).unwrap();
    let lease = lease_with("https://git.test", answers()).unwrap();
    lease.belongs_to(child.id(), Some("Local\\shale-run-of-another".to_string()));
    assert_eq!(asks(&lease, "Password for 'https://ada@git.test': "), None);
    let _ = child.kill();
    let _ = child.wait();
}

/// The other program of the test above: it lives until its input ends.
#[test]
fn waits_for_its_end() {
    if std::env::var_os("SHALE_TEST_WAITS").is_some() {
        let _ = std::io::stdin().read_line(&mut String::new());
    }
}

// spec: SEC-122
#[test]
fn sec_122_of_two_leases_only_the_one_that_was_answered_is_marked() {
    let dir = TestDir::new("askpass-channel-marked");
    let b = broker(&dir);
    let (asked, quiet) = (b.lease(None, 8).unwrap(), b.lease(None, 8).unwrap());
    assert!(!asked.answered() && !quiet.answered());
    // a question without an answer marks nothing
    assert_eq!(asks(&quiet, "Password for 'https://bob@git.test': "), None);
    assert_eq!(asks(&asked, PROMPT).as_deref(), Some("tok-ada"));
    assert!(asked.answered() && !quiet.answered());
}
