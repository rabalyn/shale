//! The files of the XWiki test stack (`tests/xwiki-env/`, DEV-100, #867): what can be checked without
//! starting it. The stack itself and the suite against it are `src/xwiki_env_tests.rs`.

use std::fs;
use std::path::PathBuf;

fn read(path: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// spec: DEV-100, XWIKI-043
#[test]
fn dev_100_the_stack_is_the_pinned_office_version_listens_on_loopback_only_and_takes_the_lock() {
    let compose = read("tests/xwiki-env/compose.yaml");
    let script = read("tests/xwiki-env/xwiki-env.sh");
    // the stock image of the office's XWiki version and PostgreSQL, both with a full version and no `latest`
    assert!(compose.contains("image: docker.io/library/xwiki:18.4.8-postgres-tomcat"), "the office's XWiki version is pinned");
    assert!(script.contains("IMAGE=docker.io/library/xwiki:18.4.8-postgres-tomcat"), "the helper reads the stock xwiki.cfg of the same image");
    assert!(compose.contains("image: docker.io/library/postgres:17.12-alpine"), "PostgreSQL is pinned");
    assert!(!compose.contains(":latest") && !compose.contains("lts-"), "no moving tag");
    // the web port is published on 127.0.0.1 only and the database publishes nothing
    assert!(compose.contains("\"127.0.0.1:18190:8080\""), "XWiki on loopback");
    assert_eq!(compose.matches("ports:").count(), 1, "only XWiki publishes a port");
    // the commands of the helper
    for command in ["up)", "down)", "reset)", "status)", "logs)"] {
        assert!(script.contains(command), "the helper has {command}");
    }
    // the machine-wide lock of the podman stacks (DEV-034) and the time limit of the start (DEV-095)
    assert!(script.contains("up|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock"), "up, down and reset take the lock");
    assert!(script.contains("shale_env_limited \"${COMPOSE%% *}\" shale-xwiki-env"), "the start of the containers has its time limit");
    // the one extension-free switch that makes the login possible
    assert!(script.contains("xwiki.superadminpassword"), "superadmin is switched on in xwiki.cfg");
    let readme = read("tests/xwiki-env/README.md");
    assert!(readme.contains("18.4.8") && readme.contains("127.0.0.1") && readme.contains("2 GB"), "the README names the version, the address and the memory");
}

// spec: DEV-100
#[test]
fn dev_100_the_secrets_stay_in_the_stack_folder_and_out_of_git_and_the_settings() {
    let ignore = read(".gitignore");
    assert!(ignore.lines().any(|l| l == "/tests/xwiki-env/.work/"), "the folder with the xwiki.cfg is not committed");
    // nothing of the stack or its suite reads or writes the user's settings, keyring or config folder (DEV-047)
    for file in ["tests/xwiki-env/xwiki-env.sh", "tests/xwiki-env/compose.yaml", "src/xwiki_env_tests.rs"] {
        let text = read(file);
        for forbidden in ["secret-tool", "config.toml", "userdirs", "~/.config", "$HOME/.config"] {
            assert!(!text.contains(forbidden), "{file} must not touch the user's settings or secrets ({forbidden})");
        }
    }
    // the passwords are throw-away test values named as such, and the seed is made up
    let script = read("tests/xwiki-env/xwiki-env.sh");
    assert!(script.contains("ADMIN_PASSWORD=shale-xwiki-env-admin-1") && script.contains("USER_PASSWORD=shale-xwiki-env-user-1"));
    assert!(script.contains("Everything here is made up"), "the seed says that it is made up");
    // every ignored test of the suite names the helper, so the lock test of DEV-034 sees it
    let tests = read("src/xwiki_env_tests.rs");
    // pattern-ok: the string names the attribute this test looks for in another file, it is no attribute here
    assert!(tests.matches("#[ignore").count() >= 2 && !tests.contains("#[ignore]"), "the env tests are ignored with a reason that names the helper");
}
