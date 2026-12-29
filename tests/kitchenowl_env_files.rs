//! The files of the KitchenOwl test stack (`tests/kitchenowl-env/`, #1779): what can be checked without starting it.

use std::fs;
use std::path::PathBuf;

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
