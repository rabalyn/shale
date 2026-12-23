//! The files of the NetBox test stack (`tests/netbox-env/`, #1585): what can be checked without starting it. The stack itself and the real
//! helper against it are `src/link_env_tests/netbox_env.rs`.

use std::fs;
use std::path::PathBuf;

fn read(path: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// spec: DEV-223
#[test]
fn dev_223_the_stack_is_pinned_listens_on_loopback_only_and_takes_the_lock_and_the_time_limit() {
    let compose = read("tests/netbox-env/compose.yaml");
    for image in ["netboxcommunity/netbox:v4.7-5.1.2@sha256:", "postgres:18.6-alpine@sha256:", "valkey:9.1.2-alpine@sha256:"] {
        assert!(compose.contains(image), "{image} is pinned by tag and digest");
    }
    assert_eq!(compose.matches("image:").count(), compose.matches("@sha256:").count(), "every image has a digest");
    // the one published port is on 127.0.0.1 only
    assert!(compose.contains("\"127.0.0.1:18120:8080\""), "the web port is bound to 127.0.0.1");
    assert_eq!(compose.lines().filter(|l| l.trim() == "ports:").count(), 1, "only NetBox publishes a port");
    // the helper: the commands, the machine-wide lock (DEV-034) and the time limit of `up` (DEV-095)
    let script = read("tests/netbox-env/netbox-env.sh");
    for command in ["up)", "seed)", "down)", "reset)", "status)"] {
        assert!(script.contains(command), "the helper has {command}");
    }
    assert!(script.contains("up|seed|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock"), "up, seed, down and reset take the lock");
    assert!(script.contains("shale_env_limited \"${COMPOSE%% *}\" shale-netbox-env"), "up starts the containers under the time limit");
    // the ignored tests of the suite name the helper, so the lock test of DEV-034 sees them
    let tests = read("src/link_env_tests/netbox_env.rs");
    // pattern-ok: the string names the attribute this test looks for in another file, it is no attribute here
    assert!(tests.contains("#[ignore = \"needs tests/netbox-env/netbox-env.sh up\"]"));
}

// spec: DEV-223
#[test]
fn dev_223_the_suite_is_in_the_list_of_env_tests_and_named_for_its_files() {
    let runner = read(".forgejo/scripts/env-tests.sh");
    let list = runner.lines().find_map(|l| l.strip_prefix("all_suites=\"")).expect("the runner has an all_suites= line");
    assert!(list.trim_end_matches('"').split_whitespace().any(|s| s == "netbox_env"), "the suite is in the one list of suites");
    assert!(runner.contains("'^(crates/shale-addon-netbox/|src/link_env_tests/|tests/netbox-env/)'"), "a change of the add-on or the stack names the suite");
}
