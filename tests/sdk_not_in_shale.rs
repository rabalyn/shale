//! The host never depends on the add-on SDK, through any chain of crates (EXT-250, owner decision of 2026-12-14, ADR-0078):
//! a malicious add-on or TeX plugin must have no power in Shale, so Shale links none of the code an add-on is built on. The
//! guard reads `cargo metadata` (the resolved graph, not only the direct entries of `Cargo.toml`) and walks the normal and
//! build dependencies of the package `shale` for one platform; dev-dependencies are the test build and never in the program.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::process::Command;

use serde_json::Value;

const SDK: &str = "shale-addon-sdk";
const HOST: &str = "shale";

/// The chain of crate names from `from` to `target` over normal and build dependencies (dev ones skipped), when there is one.
/// `metadata` is the output of `cargo metadata --format-version 1`.
fn chain(metadata: &Value, from: &str, target: &str) -> Option<Vec<String>> {
    let names: BTreeMap<&str, &str> = metadata["packages"].as_array()?.iter().filter_map(|p| Some((p["id"].as_str()?, p["name"].as_str()?))).collect();
    let mut edges: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for node in metadata["resolve"]["nodes"].as_array()? {
        let from_name = names.get(node["id"].as_str()?)?;
        for dep in node["deps"].as_array()? {
            let real = dep["dep_kinds"].as_array()?.iter().any(|k| k["kind"].as_str() != Some("dev"));
            if real {
                edges.entry(from_name).or_default().push(names.get(dep["pkg"].as_str()?)?);
            }
        }
    }
    let mut came_from: BTreeMap<&str, &str> = BTreeMap::new();
    let mut seen: BTreeSet<&str> = BTreeSet::from([from]);
    let mut queue = VecDeque::from([from]);
    while let Some(name) = queue.pop_front() {
        if name == target {
            let mut path = vec![name.to_string()];
            let mut at = name;
            while let Some(prev) = came_from.get(at) {
                path.push((*prev).to_string());
                at = prev;
            }
            path.reverse();
            return Some(path);
        }
        for next in edges.get(name).into_iter().flatten() {
            if seen.insert(next) {
                came_from.insert(next, name);
                queue.push_back(next);
            }
        }
    }
    None
}

/// `cargo metadata` of this workspace for one platform (`--filter-platform` keeps only the dependencies that platform builds).
fn metadata(platform: &str) -> Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let out = Command::new(cargo).args(["metadata", "--format-version", "1", "--locked", "--filter-platform", platform]).current_dir(env!("CARGO_MANIFEST_DIR")).output().expect("cargo metadata starts");
    assert!(out.status.success(), "cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).expect("cargo metadata prints JSON")
}

fn fixture() -> Value {
    // shale -> a -> b; shale -> c; c -> sdk as a dev-dependency only; addon -> sdk (the add-on is no dependency of shale)
    serde_json::json!({
        "packages": [{"id": "s", "name": "shale"}, {"id": "a", "name": "a"}, {"id": "b", "name": "b"}, {"id": "c", "name": "c"},
                     {"id": "k", "name": "shale-addon-sdk"}, {"id": "x", "name": "shale-addon-x"}],
        "resolve": {"nodes": [
            {"id": "s", "deps": [{"pkg": "a", "dep_kinds": [{"kind": null, "target": null}]}, {"pkg": "c", "dep_kinds": [{"kind": "build", "target": null}]}]},
            {"id": "a", "deps": [{"pkg": "b", "dep_kinds": [{"kind": null, "target": null}]}]},
            {"id": "b", "deps": []},
            {"id": "c", "deps": [{"pkg": "k", "dep_kinds": [{"kind": "dev", "target": null}]}]},
            {"id": "x", "deps": [{"pkg": "k", "dep_kinds": [{"kind": null, "target": null}]}]},
            {"id": "k", "deps": []}
        ]}
    })
}

#[test]
fn ext_250_the_walker_finds_a_chain_over_normal_and_build_dependencies_and_skips_dev_ones() {
    let mut meta = fixture();
    assert_eq!(chain(&meta, "shale", SDK), None, "a dev-dependency and an unrelated add-on are not a chain");
    assert_eq!(chain(&meta, "shale", "b"), Some(vec!["shale".to_string(), "a".to_string(), "b".to_string()]));
    // the build dependency `c` now uses the SDK as a normal dependency: shale -> c -> sdk
    meta["resolve"]["nodes"][3]["deps"][0]["dep_kinds"][0]["kind"] = Value::Null;
    assert_eq!(chain(&meta, "shale", SDK), Some(vec!["shale".to_string(), "c".to_string(), SDK.to_string()]));
}

/// The triple of the running build, which no build script hands to a test: the architecture, the system and, on Linux and Windows, the environment.
fn host_triple() -> String {
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
    let rest = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else if cfg!(windows) {
        if cfg!(target_env = "gnu") {
            "pc-windows-gnu"
        } else {
            "pc-windows-msvc"
        }
    } else if cfg!(target_env = "musl") {
        "unknown-linux-musl"
    } else {
        "unknown-linux-gnu"
    };
    format!("{arch}-{rest}")
}

/// The program of this system links no add-on SDK, directly or through any crate (the dependency graph of the triple this test is built for).
///
/// On **macOS and Windows this test fails on purpose** until #1046 moves the in-process add-ons out of Shale: there the add-on crates are dependencies of `shale` and are built on the
/// SDK, which is exactly what the owner rules out (decision of 2026-12-14: "let it fail. we are working on fixing this already."). Its passing there is a done-criterion of #1046.
/// On Linux the add-ons are helper programs, `shale` links none of them, and it passes.
#[test]
fn ext_250_the_shale_program_does_not_depend_on_the_add_on_sdk_directly_or_through_any_crate() {
    let triple = host_triple();
    let found = chain(&metadata(&triple), HOST, SDK);
    assert_eq!(found, None, "on {triple} the host links the add-on SDK through {found:?}; the owner rules this out (ADR-0078, 2026-12-14); on macOS and Windows it fails until #1046");
}
