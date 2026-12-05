//! Which test-values file and which seed folder the tool uses (#975): the flags, then `SHALE_MATRIX_TEST_ENV_FILE` and
//! `SHALE_MATRIX_TEST_CONFIG_DIR` (which `.forgejo/scripts/env-tests.sh` sets to the files it sourced), then `~/.config/shale-test`.
//! `seed-send` fails on the unreadable test-values file before it opens any connection, and says which path it tried.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_home() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("matrix-seed-paths-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `matrix-seed <args>` with HOME in `home` and the two variables as given (None: unset); returns stderr.
fn run(home: &Path, env_file: Option<&Path>, config_dir: Option<&Path>, args: &[&str]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_matrix-seed"));
    cmd.env("HOME", home).env_remove("SHALE_MATRIX_TEST_ENV_FILE").env_remove("SHALE_MATRIX_TEST_CONFIG_DIR");
    if let Some(p) = env_file {
        cmd.env("SHALE_MATRIX_TEST_ENV_FILE", p);
    }
    if let Some(p) = config_dir {
        cmd.env("SHALE_MATRIX_TEST_CONFIG_DIR", p);
    }
    let out = cmd.args(args).output().unwrap();
    assert!(!out.status.success());
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn without_the_variable_the_env_file_is_in_the_config_dir_under_home() {
    let home = temp_home();
    let err = run(&home, None, None, &["seed-send"]);
    let want = home.join(".config").join("shale-test").join("matrix-env.env");
    assert!(err.contains(&want.display().to_string()), "{err}");
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn the_variable_names_the_env_file() {
    let home = temp_home();
    let file = home.join("etc").join("matrix-env.env");
    let err = run(&home, Some(&file), None, &["seed-send"]);
    assert!(err.contains(&file.display().to_string()), "{err}");
    assert!(!err.contains(".config"), "{err}");
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn the_flag_beats_the_variable() {
    let home = temp_home();
    let from_var = home.join("var").join("matrix-env.env");
    let from_flag = home.join("flag").join("matrix-env.env");
    let err = run(&home, Some(&from_var), None, &["--env-file", &from_flag.display().to_string(), "seed-send"]);
    assert!(err.contains(&from_flag.display().to_string()), "{err}");
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn the_config_dir_variable_moves_the_default_env_file_and_the_manifest() {
    let home = temp_home();
    let dir = home.join("seed");
    let err = run(&home, None, Some(&dir), &["seed-send"]);
    assert!(err.contains(&dir.join("matrix-env.env").display().to_string()), "{err}");
    // `status` reads the manifest from the same folder
    let err = run(&home, None, Some(&dir), &["status"]);
    assert!(err.contains("not seeded"), "{err}");
    std::fs::remove_dir_all(&home).unwrap();
}
