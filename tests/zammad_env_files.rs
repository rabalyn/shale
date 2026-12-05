//! The files of the Zammad test stack (`tests/zammad-env/`, ZAM-088, ZAM-090): what can be checked
//! without starting it. The stack itself and the suite against it are `src/addon_zammad/env_tests.rs` (EXT-109).

use std::fs;
use std::path::PathBuf;

fn read(path: &str) -> String {
    fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// spec: ZAM-088
#[test]
fn zam_088_the_stack_is_pinned_listens_on_loopback_only_and_takes_the_lock() {
    let script = read("tests/zammad-env/zammad-env.sh");
    // the commit of zammad-docker-compose that runs Zammad 7.2.2, and the commands of the helper
    assert!(script.contains("REF=b51cba16ab6d753efcb6676a30afaf97753b72cb"), "the compose commit is pinned");
    for command in ["up)", "down)", "reset)", "status)"] {
        assert!(script.contains(command), "the helper has {command}");
    }
    // the machine-wide lock of the podman stacks (DEV-034) for the commands that change the stack
    assert!(script.contains(". ../env-lock.sh") && script.contains("shale_env_lock"), "the helper takes the lock");
    assert!(script.contains("up|down|reset) . ../env-lock.sh"), "up, down and reset take it");
    // the web port is published on 127.0.0.1 only, the mail sink publishes nothing
    let patch = read("tests/zammad-env/podmanize_compose.py");
    assert!(patch.contains("\"127.0.0.1:\" + p"), "the patch binds the web port to 127.0.0.1");
    assert!(!patch.contains("\"ports\": [\"127.0.0.1:8026"), "the mail sink publishes no port");
    let readme = read("tests/zammad-env/README.md");
    assert!(readme.contains("7.2.2") && readme.contains("127.0.0.1"), "the README names the version and the address");
    // every ignored test of the suite names the helper, so the lock test of DEV-034 sees it
    // (the suite of the add-on, EXT-109: each case is made twice by the macro `both!`, with the reason in the macro; `Zammad::start` takes the lock)
    let cases = read("src/addon_zammad/env_tests/cases.rs");
    let rig = read("src/addon_zammad/env_tests.rs");
    // pattern-ok: the string names the attribute this test looks for in another file, it is no attribute here
    assert!(cases.matches("both!(").count() >= 11 && cases.matches("#[ignore = \"needs tests/zammad-env/zammad-env.sh up").count() == 3 && !cases.contains("#[ignore]"), "the env tests are ignored with a reason that names the helper");
    assert!(rig.contains("crate::env_lock::hold()"), "every case starts with the lock of the stacks");
}

// spec: ZAM-090
#[test]
fn zam_090_the_tokens_stay_in_the_stack_folder_and_out_of_git_and_the_settings() {
    let script = read("tests/zammad-env/zammad-env.sh");
    assert!(script.contains("umask 077") && script.contains("chmod 600 \"$WORK/tokens.env\""), "the token file is private");
    assert!(script.contains("WORK=\"$HERE/.work\""), "the tokens are made in the stack's own folder");
    let ignore = read(".gitignore");
    assert!(ignore.lines().any(|l| l == "/tests/zammad-env/.work/"), "the folder with the tokens is not committed");
    // nothing of the stack or its suite reads or writes the user's settings, keyring or config folder (DEV-047)
    for file in ["tests/zammad-env/zammad-env.sh", "tests/zammad-env/seed_zammad.py", "tests/zammad-env/finish_seed.rb", "tests/zammad-env/bootstrap.rb", "src/addon_zammad/env_tests.rs", "src/addon_zammad/env_tests/cases.rs"] {
        let text = read(file);
        for forbidden in ["secret-tool", "config.toml", "userdirs", "~/.config", "$HOME/.config", "zammad_secret"] {
            assert!(!text.contains(forbidden), "{file} must not touch the user's settings or secrets ({forbidden})");
        }
    }
    // the seed is fictional: example addresses and domains only
    let seed = read("tests/zammad-env/seed_zammad.py");
    assert!(seed.contains("@example.com") && seed.contains("@kunde.de") && seed.contains("Everything is fictional"));
}
