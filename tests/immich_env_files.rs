//! The files of the Immich test stack (`tests/immich-env/`, #1586): what can be checked without starting it. The stack itself and the real
//! helper against it are `src/link_env_tests/immich_env.rs`.

use std::fs;
use std::path::PathBuf;

fn read(path: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// spec: DEV-224
#[test]
fn dev_224_the_stack_is_pinned_listens_on_loopback_only_and_takes_the_lock_and_the_time_limit() {
    let compose = read("tests/immich-env/compose.yaml");
    for image in ["immich-app/immich-server:v4.0.1@sha256:", "immich-app/postgres:19-vectorchord1.5.0@sha256:", "valkey:9.1.2-alpine@sha256:"] {
        assert!(compose.contains(image), "{image} is pinned by tag and digest");
    }
    assert_eq!(compose.matches("image:").count(), compose.matches("@sha256:").count(), "every image has a digest");
    // the one published port is on 127.0.0.1 only
    assert!(compose.contains("\"127.0.0.1:18130:2283\""), "the web port is bound to 127.0.0.1");
    assert_eq!(compose.matches("ports:").count(), 1, "only Immich publishes a port");
    assert!(!compose.contains("immich-machine-learning"), "no machine-learning image");
    let settings = read("tests/immich-env/immich.json");
    assert!(settings.contains("machineLearning") && settings.contains("newVersionCheck"), "the settings switch off what would leave the machine");
    // the helper: the commands, the machine-wide lock (DEV-034) and the time limit of `up` (DEV-095)
    let script = read("tests/immich-env/immich-env.sh");
    for command in ["up)", "seed)", "down)", "reset)", "status)"] {
        assert!(script.contains(command), "the helper has {command}");
    }
    assert!(script.contains("up|seed|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock"), "up, seed, down and reset take the lock");
    assert!(script.contains("shale_env_limited \"${COMPOSE%% *}\" shale-immich-env"), "up starts the containers under the time limit");
    // the ignored tests of the suite name the helper, so the lock test of DEV-034 sees them
    assert!(script.contains("volume rm -f shale-immich-env-data"), "reset removes the pictures too, which `down -v` of podman-compose leaves");
    let tests = read("src/link_env_tests/immich_env.rs");
    // pattern-ok: the string names the attribute this test looks for in another file, it is no attribute here
    assert!(tests.contains("#[ignore = \"needs tests/immich-env/immich-env.sh up\"]"));
}

// spec: DEV-224
#[test]
fn dev_224_the_suite_is_in_the_list_of_env_tests_and_named_for_its_files() {
    let runner = read(".forgejo/scripts/env-tests.sh");
    let list = runner.lines().find_map(|l| l.strip_prefix("all_suites=\"")).expect("the runner has an all_suites= line");
    assert!(list.trim_end_matches('"').split_whitespace().any(|s| s == "immich_env"), "the suite is in the one list of suites");
    assert!(runner.contains("'^(crates/shale-addon-immich/|src/link_env_tests/|tests/immich-env/)'"), "a change of the add-on or the stack names the suite");
}
