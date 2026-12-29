//! The cargo settings of the repository (BUILD-077, #1422): `.cargo/config.toml` keeps `aws-lc-sys` from linking a crypto library of the machine, which the shipped
//! program and the fence of the UI tests do not have. It reads text and needs no build.

use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

// spec: BUILD-077
#[test]
fn build_077_cargo_builds_the_crypto_library_from_source_and_never_links_the_one_of_the_machine() {
    let text = fs::read_to_string(root().join(".cargo/config.toml")).expect(".cargo/config.toml is there");
    let config: toml::Value = toml::from_str(&text).expect("the file is TOML");
    let env = config.get("env").and_then(toml::Value::as_table).expect("an [env] table");
    let value = env.get("AWS_LC_SYS_USE_SYSTEM").expect("AWS_LC_SYS_USE_SYSTEM is set");
    // a plain string "0" (false for the builder), not a table with `force`/`relative` that could change what it means, and no variable that would name a system install
    assert_eq!(value.as_str(), Some("0"), "AWS_LC_SYS_USE_SYSTEM = \"0\": {value:?}");
    for name in env.keys() {
        assert!(!name.starts_with("AWS_LC_SYS_SYSTEM") && !name.contains("USE_SYSTEM_"), "{name} would name a system install or a target that wins over the setting");
    }
    // the file says why (a later reader must not take the line out as noise)
    assert!(text.contains("aws-lc-sys") && text.contains("BUILD-077"), "the comment names the crate and the rule");
    // the lock file still has the crate: the setting is not for nothing, and a crate that goes makes the file stale
    let lock = fs::read_to_string(root().join("Cargo.lock")).unwrap();
    assert!(lock.contains("name = \"aws-lc-sys\""), "aws-lc-sys is no longer in the lock file: take the setting out too");
}
