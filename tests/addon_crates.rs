//! The crate rules of the add-ons (BUILD-054, BUILD-056, EXT-072, EXT-074, ADR-0056): an add-on is the crate
//! `crates/shale-addon-<id>/` and depends only on `shale-source-protocol`, the pure domain helper crates (EXT-253) and external
//! crates, never on `shale` or on another add-on; `shale-source-protocol` depends on no Shale crate but the leaf `shale-tzrule`,
//! and a helper crate depends on no Shale crate but another helper. The checks read the manifests (the `toml` crate);
//! they run on fixture manifests first, then on the real workspace.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const PROTOCOL: &str = "shale-source-protocol";
const ADDON_PREFIX: &str = "shale-addon-";
/// The pure domain helper crates that left the protocol crate (EXT-253): no I/O, no state; an add-on may use them.
const HELPERS: [&str; 4] = ["shale-tzrule", "shale-ical", "shale-dav", "shale-people"];
/// The one Shale crate the protocol crate may depend on: a leaf without dependencies (EXT-253).
const PROTOCOL_MAY_USE: &str = "shale-tzrule";
/// The add-on SDK (EXT-250, ADR-0077): a library every add-on may depend on; it is no add-on itself.
const SDK: &str = "shale-addon-sdk";
/// The file crate (#1366, DATA-004, DATA-010): the one implementation of the safe file functions, which the program (through `fsutil`) and every
/// add-on use. It does I/O by its nature, so it is no helper crate (those are pure); it is a leaf: it depends on no Shale crate.
const FILES: &str = "shale-fsio";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A manifest as the checks need it: the package name, the names of the crates it depends on (the real package name when a
/// dependency is renamed, in every kind of dependency table, also under `[target.*]`), and its binary names.
struct Manifest {
    name: String,
    deps: Vec<String>,
    bins: Vec<String>,
}

fn parse(text: &str) -> Manifest {
    let doc: toml::Table = text.parse().expect("the manifest is TOML");
    let name = doc.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str()).expect("the manifest has a package name").to_string();
    let mut deps = Vec::new();
    let mut collect = |tables: &toml::Table| {
        for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
            if let Some(table) = tables.get(kind).and_then(|t| t.as_table()) {
                for (key, value) in table {
                    deps.push(value.get("package").and_then(|p| p.as_str()).unwrap_or(key).to_string());
                }
            }
        }
    };
    collect(&doc);
    if let Some(targets) = doc.get("target").and_then(|t| t.as_table()) {
        for target in targets.values().filter_map(|t| t.as_table()) {
            collect(target);
        }
    }
    let bins = doc.get("bin").and_then(|b| b.as_array()).map(|a| a.iter().filter_map(|b| b.get("name")?.as_str().map(String::from)).collect()).unwrap_or_default();
    Manifest { name, deps, bins }
}

/// A Shale crate: the core or any crate of the workspace named like one.
fn is_shale_crate(name: &str) -> bool {
    name == "shale" || name.starts_with("shale-")
}

/// The violations of BUILD-056 (and of the naming of BUILD-054) in the manifests of a workspace: `(folder name, manifest)`
/// of every crate below `crates/`, plus the root manifest's `members` and `default-members` (BUILD-054).
fn violations(crates: &[(String, Manifest)], members: &[String], default_members: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for (folder, m) in crates {
        if HELPERS.contains(&m.name.as_str()) {
            for dep in m.deps.iter().filter(|d| is_shale_crate(d) && !HELPERS.contains(&d.as_str())) {
                out.push(format!("{} depends on the Shale crate {dep}: a helper crate depends only on other helper crates (BUILD-056, EXT-253)", m.name));
            }
            continue;
        }
        if m.name == PROTOCOL {
            for dep in m.deps.iter().filter(|d| is_shale_crate(d) && *d != PROTOCOL_MAY_USE) {
                out.push(format!("{PROTOCOL} depends on the Shale crate {dep}: the protocol crate depends on no Shale crate but {PROTOCOL_MAY_USE} (BUILD-056)"));
            }
            continue;
        }
        if m.name == FILES {
            // a leaf library below crates/, a member and a default member, with no binary and no Shale crate under it
            if folder != &m.name {
                out.push(format!("the file crate {FILES} lives in crates/{folder}/, not crates/{FILES}/ (#1366)"));
            }
            if let Some(bin) = m.bins.first() {
                out.push(format!("the file crate {FILES} has a binary {bin}: it is a library (#1366)"));
            }
            let path = format!("crates/{folder}");
            if !members.contains(&path) || !default_members.contains(&path) {
                out.push(format!("the file crate {FILES} is no workspace member or no default member (#1366)"));
            }
            for dep in m.deps.iter().filter(|d| is_shale_crate(d)) {
                out.push(format!("the file crate {FILES} depends on the Shale crate {dep}: it is a leaf (#1366, BUILD-056)"));
            }
            continue;
        }
        if m.name == SDK {
            // the SDK is a library crate below crates/, a member and a default member, with no binary; it depends on the protocol crate and external crates only
            // (EXT-250; the guard test in the SDK checks its exact dependency list)
            if folder != &m.name {
                out.push(format!("the SDK {SDK} lives in crates/{folder}/, not crates/{SDK}/ (EXT-250)"));
            }
            if let Some(bin) = m.bins.first() {
                out.push(format!("the SDK {SDK} has a binary {bin}: it is a library (EXT-250)"));
            }
            let path = format!("crates/{folder}");
            if !members.contains(&path) || !default_members.contains(&path) {
                out.push(format!("the SDK {SDK} is no workspace member or no default member (EXT-250)"));
            }
            for dep in m.deps.iter().filter(|d| is_shale_crate(d) && *d != PROTOCOL) {
                out.push(format!("the SDK {SDK} depends on the Shale crate {dep}: only {PROTOCOL} is allowed (EXT-250)"));
            }
            continue;
        }
        let Some(id) = m.name.strip_prefix(ADDON_PREFIX) else { continue };
        if folder != &m.name {
            out.push(format!("the add-on {} lives in crates/{folder}/, not crates/{}/ (BUILD-054)", m.name, m.name));
        }
        for bin in m.bins.iter().filter(|b| **b != format!("shale-source-{id}")) {
            out.push(format!("the add-on {} has a binary {bin}: its helper is shale-source-{id} (BUILD-054)", m.name));
        }
        let path = format!("crates/{folder}");
        if !members.contains(&path) {
            out.push(format!("the add-on {} is no workspace member (BUILD-054)", m.name));
        }
        if !default_members.contains(&path) {
            out.push(format!("the add-on {} is no default member of the workspace (BUILD-054)", m.name));
        }
        for dep in &m.deps {
            if dep == SDK || dep == FILES {
                // an add-on may use the SDK (EXT-250) and the file crate (#1366)
                continue;
            }
            if dep == "shale" {
                out.push(format!("the add-on {} depends on the core crate shale: an add-on depends only on {PROTOCOL}, the helper crates and external crates (BUILD-056)", m.name));
            } else if dep.starts_with(ADDON_PREFIX) {
                out.push(format!("the add-on {} depends on the add-on {dep}: no add-on depends on another (BUILD-056, EXT-072)", m.name));
            } else if dep.starts_with("shale-") && dep != PROTOCOL && !HELPERS.contains(&dep.as_str()) {
                out.push(format!("the add-on {} depends on the Shale crate {dep}: only {PROTOCOL}, {SDK} and the helper crates are allowed (BUILD-056, EXT-250, EXT-253)", m.name));
            }
        }
    }
    out
}

fn string_list(doc: &toml::Table, key: &str) -> Vec<String> {
    doc.get("workspace").and_then(|w| w.get(key)).and_then(|m| m.as_array()).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// The real workspace: the root manifest's member lists and the manifest of every folder of `crates/`.
fn real_workspace(root: &Path) -> (Vec<(String, Manifest)>, Vec<String>, Vec<String>) {
    let doc: toml::Table = fs::read_to_string(root.join("Cargo.toml")).unwrap().parse().unwrap();
    let mut crates = BTreeMap::new();
    for entry in fs::read_dir(root.join("crates")).unwrap().flatten().filter(|e| e.path().join("Cargo.toml").is_file()) {
        let folder = entry.file_name().to_string_lossy().into_owned();
        crates.insert(folder, parse(&fs::read_to_string(entry.path().join("Cargo.toml")).unwrap()));
    }
    (crates.into_iter().collect(), string_list(&doc, "members"), string_list(&doc, "default-members"))
}

fn addon(id: &str, deps: &str) -> (String, Manifest) {
    let name = format!("{ADDON_PREFIX}{id}");
    (name.clone(), parse(&format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}")))
}

fn protocol(deps: &str) -> (String, Manifest) {
    (PROTOCOL.to_string(), parse(&format!("[package]\nname = \"{PROTOCOL}\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}")))
}

fn members(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| format!("crates/{ADDON_PREFIX}{id}")).chain(["crates/shale-source-protocol".to_string()]).collect()
}

// spec: BUILD-056
#[test]
fn build_056_an_addon_may_depend_on_the_protocol_and_external_crates() {
    let crates = [protocol("serde = \"1\"\n"), addon("a", "shale-source-protocol = { path = \"../shale-source-protocol\" }\nserde = \"1\"\nreqwest = \"0.12\"\n")];
    let m = members(&["a"]);
    assert_eq!(violations(&crates, &m, &m), Vec::<String>::new());
}

// spec: BUILD-056
#[test]
fn build_056_an_addon_that_depends_on_the_core_crate_is_a_violation() {
    let crates = [protocol(""), addon("a", "shale = { path = \"../..\" }\n")];
    let m = members(&["a"]);
    let found = violations(&crates, &m, &m);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("shale-addon-a depends on the core crate shale"), "{found:?}");
}

// spec: BUILD-056
#[test]
fn build_056_an_addon_that_depends_on_another_addon_is_a_violation() {
    let crates = [protocol(""), addon("a", "shale-addon-b = { path = \"../shale-addon-b\" }\n"), addon("b", "")];
    let m = members(&["a", "b"]);
    let found = violations(&crates, &m, &m);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("shale-addon-a depends on the add-on shale-addon-b"), "{found:?}");
}

// spec: BUILD-056
#[test]
fn build_056_a_dev_dependency_a_target_dependency_and_a_rename_do_not_hide_a_forbidden_dependency() {
    let mut dev = addon("a", "");
    dev.1 = parse("[package]\nname = \"shale-addon-a\"\nversion = \"0.1.0\"\n\n[dev-dependencies]\nshale = { path = \"../..\" }\n");
    let mut target = addon("b", "");
    target.1 = parse("[package]\nname = \"shale-addon-b\"\nversion = \"0.1.0\"\n\n[target.'cfg(unix)'.dependencies]\nshale-addon-a = { path = \"../shale-addon-a\" }\n");
    let renamed = addon("c", "core = { package = \"shale\", path = \"../..\" }\n");
    let crates = [protocol(""), dev, target, renamed];
    let m = members(&["a", "b", "c"]);
    assert_eq!(violations(&crates, &m, &m).len(), 3, "{:?}", violations(&crates, &m, &m));
}

// spec: BUILD-056
#[test]
fn build_056_an_addon_may_not_use_another_shale_crate_than_the_protocol() {
    let crates = [protocol(""), addon("a", "shale-other = \"0.1\"\n")];
    let m = members(&["a"]);
    let found = violations(&crates, &m, &m);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("only shale-source-protocol, shale-addon-sdk and the helper crates are allowed"), "{found:?}");
}

fn sdk(deps: &str) -> (String, Manifest) {
    (SDK.to_string(), parse(&format!("[package]\nname = \"{SDK}\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}")))
}

// spec: EXT-250, BUILD-056
#[test]
fn ext_250_an_addon_may_use_the_sdk_and_the_sdk_follows_the_boundary() {
    let m = members(&["a"]).into_iter().chain([format!("crates/{SDK}")]).collect::<Vec<_>>();
    let good = [protocol(""), sdk("shale-source-protocol = { path = \"../shale-source-protocol\" }\nserde = \"1\"\n"), addon("a", "shale-addon-sdk = { path = \"../shale-addon-sdk\" }\n")];
    assert_eq!(violations(&good, &m, &m), Vec::<String>::new());
    // the SDK depends on an add-on, on the core, or on another Shale crate
    for dep in ["shale-addon-a = { path = \"../shale-addon-a\" }\n", "shale = { path = \"../..\" }\n", "shale-other = \"0.1\"\n"] {
        let found = violations(&[protocol(""), sdk(dep), addon("a", "")], &m, &m);
        assert_eq!(found.len(), 1, "{dep}: {found:?}");
        assert!(found[0].contains("the SDK shale-addon-sdk depends on the Shale crate"), "{found:?}");
    }
    // the SDK is a member and a default member, in its own folder, and has no binary
    let only_addon = members(&["a"]);
    let found = violations(&good, &only_addon, &only_addon);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("no workspace member or no default member"), "{found:?}");
    let mut with_bin = sdk("");
    with_bin.1 = parse("[package]\nname = \"shale-addon-sdk\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"helper\"\npath = \"src/main.rs\"\n");
    let found = violations(&[protocol(""), with_bin, addon("a", "")], &m, &m);
    assert!(found.iter().any(|f| f.contains("it is a library")), "{found:?}");
    // the protocol crate may not depend on the SDK, as on no Shale crate
    let found = violations(&[protocol("shale-addon-sdk = { path = \"../shale-addon-sdk\" }\n"), sdk(""), addon("a", "")], &m, &m);
    assert_eq!(found.len(), 1, "{found:?}");
}

// spec: BUILD-056
#[test]
fn build_056_the_protocol_crate_depending_on_a_shale_crate_is_a_violation() {
    for dep in ["shale = { path = \"../..\" }\n", "shale-addon-a = { path = \"../shale-addon-a\" }\n", "shale-util = \"0.1\"\n"] {
        let crates = [protocol(dep), addon("a", "")];
        let m = members(&["a"]);
        let found = violations(&crates, &m, &m);
        assert_eq!(found.len(), 1, "{dep}: {found:?}");
        assert!(found[0].contains("the protocol crate depends on no Shale crate but shale-tzrule"), "{found:?}");
    }
}

// spec: BUILD-056, EXT-253
#[test]
fn build_056_ext_253_the_helper_crates_are_allowed_to_an_addon_and_the_leaf_to_the_protocol_crate() {
    let helper = |name: &str, deps: &str| (name.to_string(), parse(&format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}")));
    let crates = [
        protocol("shale-tzrule = { path = \"../shale-tzrule\" }\n"),
        helper("shale-tzrule", ""),
        helper("shale-ical", "shale-tzrule = { path = \"../shale-tzrule\" }\nroxmltree = \"0.20\"\n"),
        helper("shale-dav", "shale-ical = { path = \"../shale-ical\" }\n"),
        addon("a", "shale-source-protocol = { path = \"../shale-source-protocol\" }\nshale-ical = { path = \"../shale-ical\" }\nshale-dav = { path = \"../shale-dav\" }\n"),
    ];
    let m = members(&["a"]);
    assert_eq!(violations(&crates, &m, &m), Vec::<String>::new());
    // the protocol crate may not use a bigger helper, a helper may not use the protocol crate or the core
    let bad = [protocol("shale-ical = { path = \"../shale-ical\" }\n"), helper("shale-people", "shale-source-protocol = { path = \"../shale-source-protocol\" }\n"), helper("shale-ical", "shale = { path = \"../..\" }\n")];
    let found = violations(&bad, &[], &[]);
    assert_eq!(found.len(), 3, "{found:?}");
}

// spec: BUILD-056, DATA-010
#[test]
fn build_056_the_file_crate_is_a_leaf_an_addon_may_use_it_and_a_helper_crate_may_not() {
    let files = |deps: &str| (FILES.to_string(), parse(&format!("[package]\nname = \"{FILES}\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}")));
    let m = members(&["a"]).into_iter().chain([format!("crates/{FILES}")]).collect::<Vec<_>>();
    let good = [protocol(""), files("libc = \"0.2\"\n"), addon("a", "shale-fsio = { path = \"../shale-fsio\" }\n")];
    assert_eq!(violations(&good, &m, &m), Vec::<String>::new());
    // the file crate depends on a Shale crate, is no member, or has a binary
    for dep in ["shale = { path = \"../..\" }\n", "shale-tzrule = { path = \"../shale-tzrule\" }\n", "shale-addon-a = { path = \"../shale-addon-a\" }\n"] {
        let found = violations(&[protocol(""), files(dep), addon("a", "")], &m, &m);
        assert_eq!(found.len(), 1, "{dep}: {found:?}");
        assert!(found[0].contains("the file crate shale-fsio depends on the Shale crate"), "{found:?}");
    }
    let only_addon = members(&["a"]);
    let found = violations(&good, &only_addon, &only_addon);
    assert!(found.iter().any(|f| f.contains("the file crate shale-fsio is no workspace member")), "{found:?}");
    let mut with_bin = files("");
    with_bin.1 = parse("[package]\nname = \"shale-fsio\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"helper\"\npath = \"src/main.rs\"\n");
    let found = violations(&[protocol(""), with_bin, addon("a", "")], &m, &m);
    assert!(found.iter().any(|f| f.contains("it is a library")), "{found:?}");
    // a pure helper crate stays pure: it may not use the file crate; neither may the protocol crate
    let helper = ("shale-ical".to_string(), parse("[package]\nname = \"shale-ical\"\nversion = \"0.1.0\"\n\n[dependencies]\nshale-fsio = { path = \"../shale-fsio\" }\n"));
    let found = violations(&[protocol(""), files(""), helper, addon("a", "")], &m, &m);
    assert_eq!(found.len(), 1, "{found:?}");
    let found = violations(&[protocol("shale-fsio = { path = \"../shale-fsio\" }\n"), files(""), addon("a", "")], &m, &m);
    assert_eq!(found.len(), 1, "{found:?}");
}

// spec: EXT-074
// spec: BUILD-054
#[test]
fn build_054_an_addon_is_a_member_and_a_default_member_in_its_own_folder_with_its_helper_binary() {
    let good = [protocol(""), addon("a", "")];
    let m = members(&["a"]);
    assert_eq!(violations(&good, &m, &m), Vec::<String>::new());
    // not a member, and not a default member
    let only_protocol = vec!["crates/shale-source-protocol".to_string()];
    let found = violations(&good, &only_protocol, &only_protocol);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().any(|f| f.contains("no workspace member")) && found.iter().any(|f| f.contains("no default member")), "{found:?}");
    // a member that is not a default member
    let found = violations(&good, &m, &only_protocol);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("no default member"), "{found:?}");
    // a folder that does not carry the package name
    let moved = [protocol(""), ("zammad".to_string(), addon("a", "").1)];
    let found = violations(&moved, &m, &m);
    assert!(found.iter().any(|f| f.contains("lives in crates/zammad/")), "{found:?}");
    // a helper binary with another name than shale-source-<id>
    let mut odd = addon("a", "");
    odd.1 = parse("[package]\nname = \"shale-addon-a\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"helper\"\npath = \"src/main.rs\"\n");
    let found = violations(&[protocol(""), odd], &m, &m);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("its helper is shale-source-a"), "{found:?}");
    let mut named = addon("a", "");
    named.1 = parse("[package]\nname = \"shale-addon-a\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"shale-source-a\"\npath = \"src/main.rs\"\n");
    assert_eq!(violations(&[protocol(""), named], &m, &m), Vec::<String>::new());
}

// spec: EXT-074
// spec: BUILD-054, BUILD-056, EXT-106
#[test]
fn build_054_build_056_the_real_workspace_follows_the_addon_crate_rules() {
    let (crates, members, default_members) = real_workspace(&root());
    assert!(crates.iter().any(|(_, m)| m.name == PROTOCOL), "the protocol crate is found below crates/");
    let found = violations(&crates, &members, &default_members);
    assert!(found.is_empty(), "the add-on crate rules are broken:\n{}", found.join("\n"));
    // the map of env dirs (BUILD-054) names only add-on crates that exist and env dirs that exist
    let map = fs::read_to_string(root().join(".forgejo/scripts/addon-envs.map")).unwrap();
    for line in map.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        // (`<id> <env dir> <suite>` and, optionally, the rest of the line: the filterset of the host-side tests in `shale`)
        let [id, dir, suite, ..] = line.split_whitespace().collect::<Vec<_>>()[..] else { panic!("a map line is `<id> <env dir> <suite> [<filterset>]`: {line}") };
        assert!(crates.iter().any(|(_, m)| m.name == format!("{ADDON_PREFIX}{id}")), "the map names the add-on {id}, which has no crate");
        assert!(dir.ends_with('/') && root().join(dir).is_dir(), "the map names the env dir {dir} of {id}, which does not exist (or lacks its trailing slash)");
        assert!(!suite.is_empty());
    }
}

/// The text of every `.rs` file below `dir`, with the comment lines dropped (a comment that names the kit runs nothing).
fn rust_sources(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(rust_sources(&path));
        } else if path.extension().is_some_and(|x| x == "rs") {
            let text = fs::read_to_string(&path).unwrap_or_default();
            out.push(text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n"));
        }
    }
    out
}

/// Whether an add-on crate runs the conformance kit (EXT-252, EXT-254): one of its sources calls `assert_conforms` in a test.
fn runs_the_kit(sources: &[String]) -> bool {
    sources.iter().any(|text| text.contains("#[test]") && text.contains("conformance::") && text.contains("assert_conforms("))
}

// spec: EXT-252, EXT-254
#[test]
fn ext_254_the_decision_finds_a_test_that_calls_the_conformance_kit() {
    let kit = "use shale_addon_sdk::conformance::{assert_conforms, Helper};\n#[test]\nfn conforms() {\n    assert_conforms(&subject());\n}\n".to_string();
    assert!(runs_the_kit(&[String::new(), kit.clone()]));
    assert!(!runs_the_kit(&[]), "a crate without sources runs nothing");
    assert!(!runs_the_kit(&["fn main() {}\n".to_string()]));
    // the kit named but never called, or called outside a test
    assert!(!runs_the_kit(&["use shale_addon_sdk::conformance::Helper;\n#[test]\nfn t() {}\n".to_string()]));
    assert!(!runs_the_kit(&[kit.replace("#[test]\n", "")]));
    // a call that is a comment is dropped by the scan before this decision (`rust_sources`), so it never reaches it
    let dir = test_dir::TestDir::new("addon-crates-kit-scan");
    fs::create_dir_all(dir.path().join("sub")).unwrap();
    fs::write(dir.path().join("sub").join("a.rs"), "// conformance::assert_conforms( in a #[test]\nfn f() {}\n").unwrap();
    assert!(!runs_the_kit(&rust_sources(dir.path())));
    fs::write(dir.path().join("sub").join("b.rs"), kit).unwrap();
    assert!(runs_the_kit(&rust_sources(dir.path())));
}

// spec: EXT-252, EXT-254
#[test]
fn ext_254_every_addon_runs_the_conformance_kit() {
    let mut missing = Vec::new();
    let mut checked = 0;
    for entry in fs::read_dir(root().join("crates")).unwrap().flatten() {
        let folder = entry.file_name().to_string_lossy().into_owned();
        if !folder.starts_with(ADDON_PREFIX) || folder == SDK {
            continue;
        }
        checked += 1;
        if !runs_the_kit(&rust_sources(&entry.path().join("src"))) {
            missing.push(folder);
        }
    }
    assert!(checked > 0, "no add-on crate found below crates/");
    missing.sort();
    assert!(missing.is_empty(), "these add-ons have no test that calls `shale_addon_sdk::conformance::assert_conforms` (EXT-252, EXT-254): {}", missing.join(", "));
}
