//! The build side of the Matrix client (CHAT-001, CHAT-002, CHAT-008, ADR-0045): the cargo feature, the one
//! crypto implementation, and the checks and release builds that turn the feature on.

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

// spec: CHAT-001, CHAT-150
#[test]
fn chat_001_the_matrix_client_is_a_default_cargo_feature_that_a_build_can_leave_out() {
    let cargo = read("Cargo.toml");
    let features = table(&cargo, "features");
    assert!(features.contains("matrix = [\"dep:shale-addon-matrix\", \"dep:tokio\"]"), "{features}");
    assert!(features.contains("default = [\"matrix\"]"), "the Matrix client is on by default (#843); the Typst feature is gone, the compiler is the Typst add-on (ADR-0073)");
    let deps = table(&cargo, "dependencies");
    for krate in ["shale-addon-matrix", "tokio"] {
        let line = declaration(&deps, krate);
        assert!(line.contains("optional = true"), "{line}");
    }
    // the client is the add-on's crate (EXT-178): the SDK is its dependency, not the program's
    for krate in ["matrix-sdk", "matrix-sdk-base", "matrix-sdk-ui"] {
        assert!(!deps.lines().any(|l| l.starts_with(&format!("{krate} = "))), "{krate} belongs to the add-on's crate");
    }
    let addon = read("crates/shale-addon-matrix/Cargo.toml");
    let sdk = declaration(&addon, "matrix-sdk");
    for wanted in ["e2e-encryption", "sqlite", "rustls-aws-lc-rs"] {
        assert!(sdk.contains(&format!("\"{wanted}\"")), "matrix-sdk needs {wanted}: {sdk}");
    }
    // the timelines come from matrix-sdk-ui, with TLS from aws-lc-rs only (CHAT-150)
    let ui = declaration(&addon, "matrix-sdk-ui");
    assert!(ui.contains("\"rustls-aws-lc-rs\""), "{ui}");
    // the module exists only with the feature
    let main = read("src/main.rs");
    assert!(main.contains("#[cfg(feature = \"matrix\")]\nmod matrix;"));
    // TLS comes from rustls (aws-lc-rs), never from OpenSSL or the system's TLS crate
    for forbidden in ["native-tls", "openssl", "rustls-tls-native"] {
        assert!(!sdk.contains(forbidden), "{forbidden}");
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

// spec: CHAT-008, CHAT-242
#[test]
fn chat_008_every_check_and_every_release_build_covers_the_feature_and_one_check_the_build_without_it() {
    let land = read("scripts/land.sh");
    assert!(land.contains("cargo clippy -q --all-targets --locked --no-default-features -- -D warnings"), "the build without the feature is checked");
    assert!(land.contains("cargo_test_locked --release --locked ||"), "a release landing tests the release build, which has the feature");
    assert!(!land.contains("--features matrix"), "the feature is on by default, so no step asks for it");
    let cross = read("scripts/cross-check.sh");
    for target in ["x86_64-pc-windows-gnu", "aarch64-apple-darwin"] {
        for features in ["", "--no-default-features "] {
            assert!(cross.contains(&format!("cargo clippy --all-targets --locked {features}--target {target} -- -D warnings")), "{target} {features}");
        }
    }
    // the builds that ship, and the tests of the release profile
    let build = read(".github/workflows/build.yml");
    assert_eq!(build.matches("run: cargo build --profile dist --locked\n").count(), 3, "Linux, macOS and Windows");
    assert_eq!(build.matches("run: cargo test --release --locked\n").count(), 2, "macOS and Windows");
    let check = read(".github/workflows/main-check.yml");
    assert_eq!(check.matches("run: cargo build --release --locked\n").count(), 3);
    assert!(check.contains("run: cargo test --release --locked --no-run\n"));
    assert_eq!(check.matches("run: cargo test --release --locked\n").count(), 2);
    let ci = read(".forgejo/workflows/ci.yml");
    for step in
        ["cargo clippy --all-targets --locked -- -D warnings", "cargo clippy --all-targets --locked --no-default-features -- -D warnings", "cargo build --release --locked", "cargo test --release --locked", "bash scripts/coverage-check.sh"]
    {
        assert!(ci.contains(step), "{step}");
    }
    assert!(read("scripts/coverage-check.sh").contains("cargo llvm-cov --locked --lcov"), "the coverage job measures through the script");
    for file in [&build, &check, &ci] {
        assert!(!file.contains("--features matrix"), "the feature is on by default, so no step asks for it");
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
