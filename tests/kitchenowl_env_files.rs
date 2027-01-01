//! The files of the KitchenOwl test stack (`tests/kitchenowl-env/`, #1779): what can be checked without starting it.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn read(path: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// spec: DEV-242
#[test]
fn dev_242_the_stack_is_pinned_listens_on_loopback_only_and_has_names_of_its_own() {
    let compose = read("tests/kitchenowl-env/compose.yaml");
    assert!(compose.contains("docker.io/tombursch/kitchenowl:v0.9.1@sha256:"), "the image is pinned by tag and digest");
    assert_eq!(compose.matches("image:").count(), 1, "one service");
    // the one published port is on 127.0.0.1 only
    assert!(compose.contains("\"127.0.0.1:18145:8080\""), "the web port is bound to 127.0.0.1");
    assert_eq!(compose.matches("ports:").count(), 1, "one service publishes");
    assert_eq!(compose.matches("- \"").count(), 1, "exactly one published port");
    for name in ["name: shale-kitchenowl-env\n", "container_name: shale-kitchenowl-env-server", "name: shale-kitchenowl-env-data"] {
        assert!(compose.contains(name), "{name}");
    }
    assert!(compose.contains("mem_limit: 1g"), "the memory is limited");
}

// spec: DEV-242
#[test]
fn dev_242_the_helper_takes_the_lock_and_the_time_limit_and_the_seed_stays_on_the_address_it_gets() {
    // the helper: the commands, the machine-wide lock (DEV-034) and the time limit of `up` (DEV-095)
    let script = read("tests/kitchenowl-env/kitchenowl-env.sh");
    for command in ["up)", "seed)", "down)", "reset)", "status)", "logs)"] {
        assert!(script.contains(command), "the helper has {command}");
    }
    assert!(script.contains("up|seed|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock"), "up, seed, down and reset take the lock");
    assert!(script.contains("shale_env_limited \"${COMPOSE%% *}\" shale-kitchenowl-env"), "up starts the container under the time limit");
    assert!(script.contains("volume rm -f shale-kitchenowl-env-data"), "reset removes the data too");
    assert!(script.contains("URL=\"http://127.0.0.1:$PORT\""), "the seed gets the loopback address");
    // tokens stay out of git
    assert!(read(".gitignore").lines().any(|l| l == "/tests/kitchenowl-env/.work/"), ".work is ignored");
    let seed = read("tests/kitchenowl-env/seed_kitchenowl.py");
    for scheme in ["http://", "https://"] {
        assert!(!seed.contains(scheme), "the seed knows no address but the one passed in");
    }
}

// spec: DEV-243
#[test]
fn dev_243_the_suite_is_in_the_list_of_env_tests_and_named_for_its_files() {
    let runner = read(".forgejo/scripts/env-tests.sh");
    let list = runner.lines().find_map(|l| l.strip_prefix("all_suites=\"")).expect("the runner has an all_suites= line");
    assert!(list.trim_end_matches('"').split_whitespace().any(|s| s == "kitchenowl_env"), "the suite is in the one list of suites");
    assert!(runner.contains("cargo build --locked -p shale-addon-kitchenowl >"), "the real helper is built first");
    assert!(runner.contains("'^(crates/shale-addon-kitchenowl/|src/link_env_tests/|src/extension/lists/|tests/kitchenowl-env/)'"), "a change of the add-on or the stack names the suite");
}

// spec: KOW-011, DEV-243
#[test]
fn kow_011_the_side_by_side_run_stays_on_loopback_and_away_from_the_persons_profile() {
    let steps = read("tests/kitchenowl-env/side_by_side.py");
    assert_eq!(steps.matches("HTTPConnection(").count(), steps.matches("HTTPConnection(\"127.0.0.1\", ").count(), "it asks 127.0.0.1 only");
    assert!(steps.contains("ThreadingHTTPServer((\"127.0.0.1\", RELAY)"), "the relay listens on 127.0.0.1 only");
    let shale = read("tests/kitchenowl-env/side-by-side-shale.sh");
    for own in ["HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR", "FAKE_SECRET_DIR"] {
        assert!(shale.contains(&format!("\"{own}=$profile/")), "{own} is a folder of the run");
    }
    assert!(shale.contains("-u DBUS_SESSION_BUS_ADDRESS"), "no session bus, so no real keyring");
}

// spec: KOW-011, DEV-243
#[test]
fn kow_011_the_side_by_side_run_finds_what_is_wrong() {
    if !Command::new("python3").arg("--version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("skipped: python3 is not installed");
        return;
    }
    let test = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/kitchenowl-env/side_by_side_test.py");
    let out = Command::new("python3").arg("-I").arg(test).output().expect("python3 runs");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}
