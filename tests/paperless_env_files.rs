//! The files of the Paperless-ngx test stack (`tests/paperless-env/`, DMS-006 to DMS-009): what can be checked without starting it.
//! The stack itself and the smoke test against it are `src/dms/env_tests.rs`.

use std::fs;
use std::path::PathBuf;

fn read(path: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// spec: DMS-006
#[test]
fn dms_006_the_stack_is_pinned_listens_on_loopback_only_and_takes_the_lock_and_the_time_limit() {
    let compose = read("tests/paperless-env/compose.yaml");
    // paperless-ngx 3.x and the broker are pinned by tag and digest; SQLite (no database host), OCR off, the admin from the environment
    assert!(compose.contains("ghcr.io/paperless-ngx/paperless-ngx:3.5.1@sha256:"), "Paperless-ngx 3.x is pinned by tag and digest");
    assert!(compose.contains("valkey/valkey:") && compose.contains("-alpine@sha256:"), "Valkey is pinned by tag and digest");
    assert!(!compose.contains("PAPERLESS_DBHOST"), "the database is SQLite");
    for setting in ["PAPERLESS_OCR_MODE: \"off\"", "PAPERLESS_ADMIN_USER:", "PAPERLESS_ADMIN_PASSWORD:"] {
        assert!(compose.contains(setting), "compose.yaml sets {setting}");
    }
    // the one published port is on 127.0.0.1 only
    assert!(compose.contains("\"127.0.0.1:18100:8000\""), "the web port is bound to 127.0.0.1");
    assert_eq!(compose.matches("ports:").count(), 1, "only Paperless publishes a port");
    // the helper: the commands, the machine-wide lock (DEV-034) and the time limit of `up` (DEV-095)
    let script = read("tests/paperless-env/paperless-env.sh");
    for command in ["up)", "seed)", "down)", "reset)", "status)"] {
        assert!(script.contains(command), "the helper has {command}");
    }
    assert!(script.contains("up|seed|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock"), "up, seed, down and reset take the lock");
    assert!(script.contains("shale_env_limited \"${COMPOSE%% *}\" shale-paperless-env"), "up starts the containers under the time limit");
    // the ignored tests of the suite name the helper, so the lock test of DEV-034 sees them
    let tests = read("src/dms/env_tests.rs");
    // pattern-ok: the string names the attribute this test looks for in another file, it is no attribute here
    assert!(tests.contains("#[ignore = \"needs tests/paperless-env/paperless-env.sh up\"]"));
}

// spec: DMS-007
#[test]
fn dms_007_the_seed_is_fixed_keyed_by_serial_number_and_has_the_cases_the_spec_names() {
    let seed = read("tests/paperless-env/seed_paperless.py");
    // repeatable: a document is found by its archive serial number before it is uploaded
    assert!(seed.contains("archive_serial_number=") && seed.contains("continue"), "a second run uploads nothing that is there");
    // varied titles: accents, quotes, markup-like text, wiki brackets, a very long one
    for title in ["Café Zürich", "O'Brien's", "<script>", "**Fett**", "[[Wikilink]]", "LONG_TITLE"] {
        assert!(seed.contains(title), "the seed has a title with {title}");
    }
    // several types, correspondents and tags, and the one document uploaded twice
    assert!(seed.contains("DUPLICATE_OF = {14: 1}"), "document 14 is document 1 again");
    for list in ["CORRESPONDENTS = [", "DOCUMENT_TYPES = [", "TAGS = ["] {
        assert!(seed.contains(list), "the seed names {list}");
    }
}

// spec: DMS-008
#[test]
fn dms_008_tika_and_gotenberg_are_an_opt_in_profile_the_default_run_never_starts() {
    let compose = read("tests/paperless-env/compose.yaml");
    assert_eq!(compose.matches("profiles: [\"office\"]").count(), 2, "Gotenberg and Tika are in the profile office");
    assert!(compose.contains("PAPERLESS_TIKA_ENABLED: ${PAPERLESS_ENV_OFFICE:-0}"), "the conversion is off unless `up office` turns it on");
    let script = read("tests/paperless-env/paperless-env.sh");
    assert!(script.contains("--profile office -f compose.yaml up -d"), "only `up office` names the profile for up");
    // env-tests.sh starts a plain `up`
    let runner = read(".forgejo/scripts/env-tests.sh");
    assert!(runner.contains("start_job up-paperless sh \"$paperless_sh\" up;") && !runner.contains("paperless_sh\" up office"), "the env-test run starts no Office containers");
}

// spec: DMS-009
#[test]
fn dms_009_the_suite_is_in_the_list_of_env_tests_and_named_for_its_files() {
    let runner = read(".forgejo/scripts/env-tests.sh");
    let list = runner.lines().find_map(|l| l.strip_prefix("all_suites=\"")).expect("the runner has an all_suites= line");
    assert!(list.trim_end_matches('"').split_whitespace().any(|s| s == "dms::env_tests"), "the suite is in the one list of suites");
    assert!(runner.contains("'^(src/dms/|tests/paperless-env/)'"), "a change of the client or the stack names the suite");
}
