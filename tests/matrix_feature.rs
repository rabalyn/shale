//! The build side of the Matrix client (CHAT-001, CHAT-002, CHAT-008, EXT-180, ADR-0045, ADR-0072): `shale` has no cargo feature for it and links no Matrix crate (the
//! client is the add-on's crate, `crates/shale-addon-matrix`), the one crypto implementation, and the checks and release builds that cover the add-on with the workspace.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The text of one `[table]` of Cargo.toml (up to the next table).
fn table(cargo: &str, name: &str) -> String {
    let start = cargo.find(&format!("\n[{name}]\n")).unwrap_or_else(|| panic!("no [{name}]")) + name.len() + 3;
    let rest = &cargo[start..];
    rest[..rest.find("\n[").unwrap_or(rest.len())].to_string()
}

/// The line of Cargo.toml that declares a dependency.
fn declaration<'a>(section: &'a str, krate: &str) -> &'a str {
    section.lines().find(|l| l.starts_with(&format!("{krate} = "))).unwrap_or_else(|| panic!("{krate} is not declared"))
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

// spec: CHAT-001, CHAT-150, EXT-180
#[test]
fn chat_001_shale_has_no_matrix_feature_and_links_no_matrix_sdk_because_the_client_is_the_add_ons_crate() {
    let cargo = read("Cargo.toml");
    let features: Vec<String> = table(&cargo, "features").lines().filter(|l| !l.trim_start().starts_with('#')).map(str::to_string).collect();
    let features = features.join("\n");
    assert!(!features.contains("matrix") && !features.contains("default"), "no cargo feature `matrix` and no default feature that stands for it: {features}");
    // `shale` names no Matrix crate: not the add-on's, not the SDK's, and not the runtime that only the in-process route needed
    for krate in ["shale-addon-matrix", "matrix-sdk", "matrix-sdk-base", "matrix-sdk-ui", "tokio"] {
        assert!(!cargo.lines().any(|l| l.starts_with(&format!("{krate} = ")) || l.starts_with(&format!("{krate}."))), "{krate} is not a dependency of shale: the window talks to the add-on's helper through the protocol");
    }
    // the client is the add-on's crate (EXT-178): the SDK is its dependency, not the program's
    let addon = read("crates/shale-addon-matrix/Cargo.toml");
    let sdk = declaration(&addon, "matrix-sdk");
    for wanted in ["e2e-encryption", "sqlite", "rustls-aws-lc-rs"] {
        assert!(sdk.contains(&format!("\"{wanted}\"")), "matrix-sdk needs {wanted}: {sdk}");
    }
    // the timelines come from matrix-sdk-ui, with TLS from aws-lc-rs only (CHAT-150)
    let ui = declaration(&addon, "matrix-sdk-ui");
    assert!(ui.contains("\"rustls-aws-lc-rs\""), "{ui}");
    // TLS comes from rustls (aws-lc-rs), never from OpenSSL or the system's TLS crate
    for forbidden in ["native-tls", "openssl", "rustls-tls-native"] {
        assert!(!sdk.contains(forbidden), "{forbidden}");
    }
    // the sources: no `cfg` on the feature, no module of the old client, none of what only it needed (EXT-180)
    assert!(!root().join("src").join("matrix").exists(), "the old in-process client is gone");
    let main = read("src/main.rs");
    assert!(!main.contains("mod matrix;"), "main.rs declares no module `matrix`");
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    let gate = concat!("feature = \"", "matrix", "\"");
    let (secret, start, no_support, restarted, crate_name) = (concat!("Matrix", "Secret"), concat!("start", "_real"), concat!("NO", "_SUPPORT"), concat!("ChatUpdate::", "Restarted"), concat!("shale_addon", "_matrix"));
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        for forbidden in [gate, secret, start, no_support, restarted, crate_name] {
            assert!(!text.contains(forbidden), "{} names {forbidden}", file.display());
        }
    }
}

// spec: CHAT-002
#[test]
fn chat_002_aws_lc_rs_is_the_one_crypto_implementation_and_ring_is_gone() {
    let cargo = read("Cargo.toml");
    let deps = table(&cargo, "dependencies");
    assert!(deps.lines().any(|l| l.starts_with("aws-lc-rs = ")), "aws-lc-rs is a dependency");
    assert!(!cargo.lines().any(|l| l.starts_with("ring = ") || l.starts_with("ring.workspace")), "no `ring` dependency");
    let rustls = declaration(&deps, "rustls");
    assert!(rustls.contains("\"aws_lc_rs\"") && !rustls.contains("\"ring\""), "{rustls}");
    let dev = table(&cargo, "dev-dependencies");
    let rcgen = declaration(&dev, "rcgen");
    assert!(rcgen.contains("\"aws_lc_rs\"") && !rcgen.contains("\"ring\""), "{rcgen}");
    // no source names the crate or rustls' provider of it
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    rust_files(&root().join("examples"), &mut files);
    let (use_ring, ring_path, provider) = (concat!("use ", "ring"), concat!("ring", "::digest"), concat!("crypto::", "ring"));
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        for forbidden in [use_ring, ring_path, provider] {
            assert!(!text.contains(forbidden), "{} names {forbidden}", file.display());
        }
    }
}

// spec: CHAT-008, CHAT-242, EXT-180
#[test]
fn chat_008_every_check_and_every_release_build_covers_the_add_on_with_the_workspace_and_none_asks_for_a_feature() {
    let land = read("scripts/land.sh");
    assert!(land.contains("cargo clippy -q --all-targets --locked -- -D warnings"), "clippy of the whole workspace, the Matrix add-on's crate with it");
    assert!(!land.contains("--no-default-features"), "there is no build without the Matrix client to check any more");
    assert!(land.contains("cargo_test_locked --release --locked ||"), "a release landing tests the release build");
    assert!(!land.contains("--features matrix"), "there is no such feature");
    let cross = read("scripts/cross-check.sh");
    assert!(!cross.contains("--no-default-features") && !cross.contains("no matrix"), "one clippy per target");
    for target in ["x86_64-pc-windows-gnu", "aarch64-apple-darwin"] {
        assert!(cross.contains(&format!("cargo clippy --all-targets --locked --target {target} -- -D warnings")), "{target}");
    }
    let build = read(".github/workflows/build.yml");
    assert_eq!(build.matches("run: cargo build --profile dist --locked\n").count(), 3, "Linux, macOS and Windows");
    assert_eq!(build.matches("run: cargo test --release --locked\n").count(), 2, "macOS and Windows");
    let check = read(".github/workflows/main-check.yml");
    assert_eq!(check.matches("run: cargo build --release --locked\n").count(), 3);
    assert!(check.contains("run: cargo test --release --locked --no-run\n"));
    assert_eq!(check.matches("run: cargo test --release --locked\n").count(), 2);
    let ci = read(".forgejo/workflows/ci.yml");
    for step in ["cargo clippy --all-targets --locked -- -D warnings", "cargo build --release --locked", "cargo test --release --locked", "bash scripts/coverage-check.sh"] {
        assert!(ci.contains(step), "{step}");
    }
    assert!(!ci.contains("--no-default-features"), "no clippy without the Matrix client");
    assert!(read("scripts/coverage-check.sh").contains("cargo llvm-cov --locked --lcov"), "the coverage job measures through the script");
    for file in [&build, &check, &ci] {
        assert!(!file.contains("--features matrix"), "there is no such feature");
    }
    // the Matrix suite runs on its own where the job finds no container engine (spec: CHAT-242)
    let step = ci.split("- name: Matrix tests against the homelab stack\n").nth(1).expect("the Matrix step exists").split("\n      - ").next().unwrap();
    let condition = step.lines().find(|l| l.trim_start().starts_with("if:")).expect("the Matrix step has a condition");
    assert!(condition.contains("steps.engine.outputs.engine == 'none'"), "only where the job found no container engine");
    assert!(condition.contains("github.event_name != 'workflow_dispatch' || github.event.inputs.env_suites == ''"), "a manual run that names suites skips the fallback (#855)");
    assert!(ci.contains("SHALE_ENV_TESTS_SUITES: matrix_env"));
    // cargo-machete reads the optional dependencies against the sources, which hold the module whatever the feature
    assert!(ci.contains("run: cargo machete"));
}
