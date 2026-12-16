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
    assert!(compose.contains("\"127.0.0.1:${SHALE_XWIKI_ENV_PORT:-18190}:8080\""), "XWiki on loopback, port 18190 unless a copy says another");
    assert_eq!(compose.matches("ports:").count(), 1, "only XWiki publishes a port");
    // the commands of the helper
    for command in ["up)", "down)", "reset)", "status)", "logs)"] {
        assert!(script.contains(command), "the helper has {command}");
    }
    // the machine-wide lock of the podman stacks (DEV-034) and the time limit of the start (DEV-095)
    assert!(script.contains("up|down|reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock"), "up, down and reset take the lock");
    assert!(script.contains("shale_env_limited \"${COMPOSE%% *}\" \"$PROJECT\""), "the start of the containers has its time limit and names the containers of the project (shale-xwiki-env unless a copy)");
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

// spec: DEV-100, XWIKI-101
#[test]
fn dev_100_the_stack_installs_the_pinned_default_flavor_without_a_wizard_and_has_the_office_macro_list() {
    let script = read("tests/xwiki-env/xwiki-env.sh");
    let compose = read("tests/xwiki-env/compose.yaml");
    // the flavor is pinned to the version of the image, and the wizard is switched off by the two properties that name it
    assert!(script.contains("FLAVOR_ID=org.xwiki.platform:xwiki-platform-distribution-flavor-mainwiki") && script.contains("FLAVOR_VERSION=18.4.8"), "the flavor is pinned");
    assert!(script.contains("distribution.job.interactive=false") && script.contains("distribution.defaultUI=$FLAVOR_ID/$FLAVOR_VERSION"), "no wizard, the pinned flavor");
    assert!(compose.contains("${SHALE_XWIKI_ENV_WORK:-./.work}/xwiki.properties:/usr/local/xwiki/data/xwiki.properties"), "the properties file is mounted");
    // a reset keeps the snapshot, so the flavor is not downloaded again; `forget` drops it
    for command in ["forget)", "snapshot_restore", "snapshot_save", "installed-extensions.txt"] {
        assert!(script.contains(command), "the helper has {command}");
    }
    // the office's macro list: one id per line, `children` in, `figure` out
    let list = read("tests/xwiki-env/office-macros.txt");
    let ids: Vec<&str> = list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    assert!(ids.contains(&"children") && ids.contains(&"documentTree") && !ids.contains(&"figure"), "{ids:?}");
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "no id twice");
}

// spec: XWIKI-170
#[test]
fn xwiki_170_the_stack_has_a_second_account_and_a_browser_check_that_reuses_the_pinned_playwright_image() {
    let script = read("tests/xwiki-env/xwiki-env.sh");
    assert!(script.contains("COLLEAGUE_NAME=colleague") && script.contains("COLLEAGUE_PASSWORD=shale-xwiki-env-colleague-1"), "the second made-up account is seeded");
    assert!(script.contains("seed_colleague_late"), "a server seeded before gets it on the next up");
    // the browser check takes the image and the package of the extension tests, shares the network of the computer only to reach loopback, sees nothing else
    let browser = read("tests/xwiki-env/browser.sh");
    assert!(browser.contains("ext-env.sh") && browser.contains("node_modules") && browser.contains("--network host"), "it reuses tests/ext-env");
    assert!(browser.contains(":ro,Z") && !browser.contains("$HOME"), "the package and the script are read-only and nothing of the user's is mounted");
    let check = read("tests/xwiki-env/browser/editor-check.mjs");
    assert!(check.contains("127.0.0.1") || check.contains("spec.base"), "it only talks to the address it is given");
    let readme = read("tests/xwiki-env/README.md");
    assert!(readme.contains("colleague") && readme.contains("browser.sh") && readme.contains("ext-env.sh setup"), "the README documents the account and the browser check");
    // the CI suite sets the image and the package up for the xwiki suite too
    let ci = read(".forgejo/scripts/env-tests.sh");
    assert!(ci.contains("[ \"$need_ext\" = yes ] || [ \"$need_xwiki\" = yes ]"), "env-tests.sh runs ext-env.sh setup for xwiki_env");
}

// spec: DEV-213
#[test]
fn dev_213_a_copy_has_its_own_project_port_and_folder_and_only_restores_the_snapshot() {
    let compose = read("tests/xwiki-env/compose.yaml");
    let script = read("tests/xwiki-env/xwiki-env.sh");
    for var in ["SHALE_XWIKI_ENV_PROJECT", "SHALE_XWIKI_ENV_PORT", "SHALE_XWIKI_ENV_WORK"] {
        assert!(compose.contains(var), "compose.yaml takes {var}");
    }
    assert!(compose.contains("name: ${SHALE_XWIKI_ENV_PROJECT:-shale-xwiki-env}-db") && compose.contains("name: ${SHALE_XWIKI_ENV_PROJECT:-shale-xwiki-env}-data"), "the volumes belong to the project");
    assert!(script.contains("shale-xwiki-mem-[a-z0-9]*)") && script.contains("must be shale-xwiki-env or begin with shale-xwiki-mem-"), "only our prefix is a copy");
    assert!(script.contains("[ \"$COPY\" = 0 ] && [ \"$use_snapshot\" = 1 ]") || script.contains("if [ \"$COPY\" = 0 ] && [ \"$use_snapshot\" = 1 ]"), "a copy never takes a snapshot");
    assert!(script.contains("a copy never forgets the snapshot") && script.contains("a copy never installs the flavor from the network") && script.contains("--pull=never"), "a copy never downloads, forgets or pulls");
    assert!(script.contains("not a folder of this script (no .shale-xwiki-env)"), "reset of a copy needs its marker");
}
