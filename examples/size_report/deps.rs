//! The dependency graph of the build and what each dependency costs as a whole (BUILD-068, #1118).
//!
//! The graph is the output of `cargo metadata --format-version 1 --locked --filter-platform
//! x86_64-unknown-linux-gnu` (the resolve graph for the default features, like the real build). Only
//! normal dependencies count: no dev and build dependencies, no proc-macro crates (they are not linked).
//! A package is named in the map by the name of its library (`-` is `_`). The bytes of a crate that is
//! in the build in several versions are one number for all of them (the map cannot tell them apart), so
//! such a crate counts as gone only when all of its versions are.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::Value;

use super::size_text;

/// A crate in several versions is listed from this size on.
const MIN_MULTI: u64 = 100 * 1024;
/// How many of the biggest crates that go are named in a row.
const BIGGEST: usize = 3;
/// The prefix of the helper programs of the add-ons (EXT-106): `shale-source-<id>`.
pub const HELPER_PREFIX: &str = "shale-source-";

/// One package of the build.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DepPkg {
    pub name: String,
    pub version: String,
    /// The name of the library as the map writes it; `None` for a package without one.
    pub lib: Option<String>,
    /// The packages it needs in the build (normal dependencies, no proc-macro crates).
    pub deps: Vec<String>,
    /// The names of its binaries.
    pub bins: Vec<String>,
    /// Is it a member of the workspace?
    pub member: bool,
    /// For a member: its cargo features that switch optional dependencies on, with the package names of
    /// those dependencies.
    pub features: Vec<(String, Vec<String>)>,
}

/// The packages of the build by their id, and the id of the root package (`shale`).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DepGraph {
    pub root: String,
    pub pkgs: BTreeMap<String, DepPkg>,
}

fn has_kind(target: &Value, kind: &str) -> bool {
    target["kind"].as_array().is_some_and(|a| a.iter().any(|k| k.as_str() == Some(kind)))
}

/// The cargo features of a package that switch optional dependencies on: `dep:x` and `x/feature`
/// (not `x?/feature`, which switches nothing on), as package names. A feature that only names other
/// features (`default`) has none and is left out.
fn member_features(info: &Value) -> Vec<(String, Vec<String>)> {
    let empty: Vec<Value> = Vec::new();
    let mut optional: BTreeMap<&str, &str> = BTreeMap::new();
    for d in info["dependencies"].as_array().unwrap_or(&empty) {
        if d["optional"].as_bool() == Some(true) && d["kind"].is_null() {
            if let Some(name) = d["name"].as_str() {
                optional.insert(d["rename"].as_str().unwrap_or(name), name);
            }
        }
    }
    let mut out = Vec::new();
    let Some(features) = info["features"].as_object() else { return out };
    for (feature, items) in features {
        let mut names: BTreeSet<String> = BTreeSet::new();
        for item in items.as_array().unwrap_or(&empty).iter().filter_map(Value::as_str) {
            let key = match item.strip_prefix("dep:") {
                Some(key) => key,
                None => match item.split_once('/') {
                    Some((key, _)) if !key.ends_with('?') => key,
                    _ => continue,
                },
            };
            if let Some(&package) = optional.get(key) {
                names.insert(package.to_string());
            }
        }
        if !names.is_empty() {
            out.push((feature.clone(), names.into_iter().collect()));
        }
    }
    out
}

/// Reads the output of `cargo metadata`.
pub fn parse_deps(text: &str) -> Result<DepGraph, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("the dependency graph is no JSON: {e}"))?;
    let empty: Vec<Value> = Vec::new();
    let root = v["resolve"]["root"].as_str().ok_or("the dependency graph has no root package: is it the `cargo metadata` of the checkout?")?.to_string();
    let members: BTreeSet<&str> = v["workspace_members"].as_array().unwrap_or(&empty).iter().filter_map(Value::as_str).collect();
    let mut infos: BTreeMap<&str, &Value> = BTreeMap::new();
    for p in v["packages"].as_array().unwrap_or(&empty) {
        if let Some(id) = p["id"].as_str() {
            infos.insert(id, p);
        }
    }
    let mut pkgs: BTreeMap<String, DepPkg> = BTreeMap::new();
    for node in v["resolve"]["nodes"].as_array().unwrap_or(&empty) {
        let Some(id) = node["id"].as_str() else { continue };
        let Some(info) = infos.get(id) else { continue };
        let targets = info["targets"].as_array().unwrap_or(&empty);
        if targets.iter().any(|t| has_kind(t, "proc-macro")) {
            continue;
        }
        let lib = targets.iter().find(|t| has_kind(t, "lib") || has_kind(t, "rlib")).and_then(|t| t["name"].as_str()).map(|s| s.replace('-', "_"));
        let bins: Vec<String> = targets.iter().filter(|t| has_kind(t, "bin")).filter_map(|t| t["name"].as_str()).map(str::to_string).collect();
        let deps: Vec<String> =
            node["deps"].as_array().unwrap_or(&empty).iter().filter(|d| d["dep_kinds"].as_array().is_some_and(|kinds| kinds.iter().any(|k| k["kind"].is_null()))).filter_map(|d| d["pkg"].as_str()).map(str::to_string).collect();
        let member = members.contains(id);
        let features = if member { member_features(info) } else { Vec::new() };
        pkgs.insert(id.to_string(), DepPkg { name: info["name"].as_str().unwrap_or("").to_string(), version: info["version"].as_str().unwrap_or("").to_string(), lib, deps, bins, member, features });
    }
    if !pkgs.contains_key(&root) {
        return Err("the root package of the dependency graph is not in its packages".into());
    }
    let ids: BTreeSet<String> = pkgs.keys().cloned().collect();
    for p in pkgs.values_mut() {
        p.deps.retain(|d| ids.contains(d));
    }
    Ok(DepGraph { root, pkgs })
}

/// A program of the add-ons: the helper `shale-source-<id>`, its binary and the package id that holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct HelperPkg {
    pub bin: String,
    pub package: String,
    pub id: String,
}

impl DepGraph {
    /// The helper programs of the workspace: every member with a binary named `shale-source-*`,
    /// found in the data, so a new add-on needs no change here. By binary name.
    pub fn helpers(&self) -> Vec<HelperPkg> {
        let mut out = Vec::new();
        for (id, p) in self.pkgs.iter().filter(|(_, p)| p.member) {
            for bin in p.bins.iter().filter(|b| b.starts_with(HELPER_PREFIX)) {
                out.push(HelperPkg { bin: bin.clone(), package: p.name.clone(), id: id.clone() });
            }
        }
        out.sort_by(|a, b| a.bin.cmp(&b.bin));
        out
    }
}

/// The packages reachable from `root` when the edges from `root` to the packages of `cut` are removed.
fn reachable<'a>(g: &'a DepGraph, root: &str, cut: &BTreeSet<String>) -> BTreeSet<&'a str> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut todo: Vec<&str> = Vec::new();
    if let Some((id, _)) = g.pkgs.get_key_value(root) {
        todo.push(id.as_str());
    }
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(p) = g.pkgs.get(id) else { continue };
        for d in &p.deps {
            if id == root && cut.contains(d) {
                continue;
            }
            todo.push(d.as_str());
        }
    }
    seen
}

/// The crates (by library name) that are gone when the packages of `set` are, with their bytes, the
/// biggest first. A crate in several versions is gone only when all its versions in `base` are.
fn gone_crates(g: &DepGraph, set: &BTreeSet<&str>, base: &BTreeSet<&str>, keys: &BTreeMap<String, u64>) -> Vec<(String, u64)> {
    let count = |of: &BTreeSet<&str>| -> BTreeMap<String, usize> {
        let mut n: BTreeMap<String, usize> = BTreeMap::new();
        for id in of {
            if let Some(lib) = g.pkgs.get(*id).and_then(|p| p.lib.as_ref()) {
                *n.entry(lib.clone()).or_default() += 1;
            }
        }
        n
    };
    let (all, gone) = (count(base), count(set));
    let mut out = Vec::new();
    for (lib, n) in &gone {
        if all.get(lib) == Some(n) {
            out.push((lib.clone(), keys.get(lib).copied().unwrap_or(0)));
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// One row of the table of heavy dependencies.
#[derive(Debug, Clone, PartialEq)]
pub struct HeavyRow {
    /// `` `tokio` `` or ``feature `matrix` ``.
    pub label: String,
    /// The features a dependency belongs to, as written in the table.
    pub part_of: String,
    pub own: u64,
    pub only: u64,
    pub count: usize,
    pub biggest: Vec<(String, u64)>,
}

fn heavy_row(g: &DepGraph, root: &str, base: &BTreeSet<&str>, keys: &BTreeMap<String, u64>, label: String, part_of: String, ids: &[String]) -> HeavyRow {
    let cut: BTreeSet<String> = ids.iter().cloned().collect();
    let after = reachable(g, root, &cut);
    let gone: BTreeSet<&str> = base.difference(&after).copied().collect();
    let own_set: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    let own: u64 = gone_crates(g, &own_set, base, keys).iter().map(|c| c.1).sum();
    let crates = gone_crates(g, &gone, base, keys);
    HeavyRow { label, part_of, own, only: crates.iter().map(|c| c.1).sum(), count: crates.len(), biggest: crates.into_iter().filter(|c| c.1 > 0).take(BIGGEST).collect() }
}

/// A row per direct dependency of `root` and per cargo feature of `root` that switches optional
/// dependencies on, sorted by what would go away (and then by their own size).
pub fn heavy_rows(g: &DepGraph, root: &str, keys: &BTreeMap<String, u64>) -> Vec<HeavyRow> {
    let Some(top) = g.pkgs.get(root) else { return Vec::new() };
    let base = reachable(g, root, &BTreeSet::new());
    let mut by_name: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for id in &top.deps {
        if let Some(p) = g.pkgs.get(id) {
            by_name.entry(p.name.as_str()).or_default().push(id.clone());
        }
    }
    // only the optional dependencies that are in this build
    let features: Vec<(&String, Vec<&String>)> = top.features.iter().map(|(f, names)| (f, names.iter().filter(|n| by_name.contains_key(n.as_str())).collect::<Vec<&String>>())).filter(|(_, names)| !names.is_empty()).collect();
    let mut rows = Vec::new();
    for (name, ids) in &by_name {
        let part_of = features.iter().filter(|(_, names)| names.iter().any(|n| n.as_str() == *name)).map(|(f, _)| format!("`{f}`")).collect::<Vec<String>>().join(", ");
        rows.push(heavy_row(g, root, &base, keys, format!("`{name}`"), part_of, ids));
    }
    for (feature, names) in &features {
        let mut ids: Vec<String> = Vec::new();
        for n in names {
            if let Some(v) = by_name.get(n.as_str()) {
                ids.extend(v.iter().cloned());
            }
        }
        rows.push(heavy_row(g, root, &base, keys, format!("feature `{feature}`"), String::new(), &ids));
    }
    rows.sort_by(|a, b| b.only.cmp(&a.only).then(b.own.cmp(&a.own)).then_with(|| a.label.cmp(&b.label)));
    rows
}

/// The crates that are in the build in several versions: name, the versions, the bytes of all of them
/// together (the map has one number per name); biggest first.
pub fn several_versions(g: &DepGraph, root: &str, keys: &BTreeMap<String, u64>) -> Vec<(String, Vec<String>, u64)> {
    let mut versions: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for id in reachable(g, root, &BTreeSet::new()) {
        if let Some(p) = g.pkgs.get(id) {
            if let Some(lib) = &p.lib {
                versions.entry(lib.as_str()).or_default().push(p.version.as_str());
            }
        }
    }
    let mut out: Vec<(String, Vec<String>, u64)> = Vec::new();
    for (lib, vs) in versions {
        let bytes = keys.get(lib).copied().unwrap_or(0);
        if vs.len() >= 2 && bytes >= MIN_MULTI {
            out.push((lib.to_string(), vs.iter().map(|v| v.to_string()).collect(), bytes));
        }
    }
    out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    out
}

/// The section "Heavy dependencies" (`heading` is `##` or `###`): the table of rows with an "only with
/// it" size of `min` and more, and for the main program (`full`) the explanation and the list of crates
/// in several versions. `graph` is the graph and the id of the root package of the program; `None` for
/// a run without `--deps`.
pub fn heavy_text(heading: &str, graph: Option<(&DepGraph, &str)>, keys: &BTreeMap<String, u64>, min: u64, full: bool) -> String {
    let mut out = format!("{heading} Heavy dependencies\n\n");
    let Some((g, root)) = graph.filter(|(g, root)| g.pkgs.contains_key(*root)) else {
        out += "Not measured: this run had no dependency graph (`--deps FILE`, the output of `cargo metadata`).\n";
        return out;
    };
    if full {
        out += "What a dependency costs as a whole, not crate by crate: Matrix, for one, is spread over `matrix_sdk`, `matrix_sdk_crypto`, `ruma_events` and many more. There is a row per direct dependency of `shale` and per cargo feature of `shale` that switches optional dependencies on (both read from `cargo metadata`, so a new dependency or feature shows up by itself), sorted by what would go away:\n\n\
- **Own** is the bytes of the crate itself in the map.\n\
- **Only with it** is its own size plus that of every crate that is in the build only because of it, that is, not reachable from `shale` any more when it is removed (for a feature: when all its optional dependencies are removed). It is what moving it out would save at least; a crate that another dependency needs too stays, and its bytes are not in this number.\n\
- **Crates that go** is how many that are, and the biggest of them are named.\n\n\
A dependency that belongs to a feature is marked in **Part of**: it is counted in the row of the feature too, so do not add the two. The sizes are those of the build without LTO: the unwind data and the merged strings are not split by crate, so the real saving is different. Generic code of a dependency that was monomorphised for Shale is counted as the first rule of [how it is made](#how-it-is-made-and-what-to-keep-in-mind) says. Rows from 0.5 MiB up are shown.\n\n";
    }
    let rows = heavy_rows(g, root, keys);
    let shown: Vec<&HeavyRow> = rows.iter().filter(|r| r.only >= min).collect();
    if shown.is_empty() {
        out += "No dependency would take this much with it.\n";
    } else {
        out += "| Dependency | Part of | Own | Only with it | Crates that go | The biggest of them |\n|---|---|---:|---:|---:|---|\n";
        for r in &shown {
            let big = r.biggest.iter().map(|(n, b)| format!("`{n}` {}", size_text(*b))).collect::<Vec<String>>().join(", ");
            let part = if r.part_of.is_empty() { "–" } else { r.part_of.as_str() };
            let _ = writeln!(out, "| {} | {part} | {} | {} | {} | {big} |", r.label, size_text(r.own), size_text(r.only), r.count);
        }
    }
    let left = rows.len() - shown.len();
    if left > 0 {
        let _ = writeln!(out, "\n{left} more dependencies and features take less than {} with them and are left out.", size_text(min));
    }
    if full {
        let _ = write!(
            out,
            "\n{heading}# In the build in several versions\n\nThe map names a crate by its library, so the versions of a crate share one number. A crate like that goes away only when all its versions do. From {} up:\n\n",
            size_text(MIN_MULTI)
        );
        let multi = several_versions(g, root, keys);
        if multi.is_empty() {
            out += "No crate of that size is in the build in several versions.\n";
        } else {
            out += "| Crate | Versions | Bytes together |\n|---|---|---:|\n";
            for (name, versions, bytes) in multi {
                let _ = writeln!(out, "| `{name}` | {} | {} |", versions.join(", "), size_text(bytes));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str, version: &str) -> String {
        format!("{name} {version}")
    }

    /// A graph from `(name, version, [ids of its dependencies])`; the first is the root.
    fn graph(list: &[(&str, &str, &[&str])], features: &[(&str, &[&str])]) -> DepGraph {
        let mut pkgs = BTreeMap::new();
        for (i, (name, version, deps)) in list.iter().enumerate() {
            let features = if i == 0 { features.iter().map(|(f, n)| (f.to_string(), n.iter().map(|s| s.to_string()).collect())).collect() } else { Vec::new() };
            pkgs.insert(id(name, version), DepPkg { name: name.to_string(), version: version.to_string(), lib: Some(name.to_string()), deps: deps.iter().map(|d| d.to_string()).collect(), bins: Vec::new(), member: i == 0, features });
        }
        DepGraph { root: id(list[0].0, list[0].1), pkgs }
    }

    /// The root `shale`, direct dependencies `a` and `b` that share `shared`, `a` has `a_ex` of its own,
    /// the optional `o1` and `o2` (feature `opt`) share `o_shared`, and `c` is in two versions.
    fn sample() -> (DepGraph, BTreeMap<String, u64>) {
        let g = graph(
            &[
                ("shale", "1", &["a 1", "b 1", "o1 1", "o2 1", "f 1"]),
                ("a", "1", &["shared 1", "a_ex 1", "c 2"]),
                ("b", "1", &["shared 1"]),
                ("o1", "1", &["o_shared 1", "o1_ex 1"]),
                ("o2", "1", &["o_shared 1"]),
                ("f", "1", &["c 1"]),
                ("shared", "1", &[]),
                ("a_ex", "1", &[]),
                ("o_shared", "1", &[]),
                ("o1_ex", "1", &[]),
                ("c", "1", &[]),
                ("c", "2", &[]),
            ],
            &[("opt", &["o1", "o2"]), ("both", &["a", "f"]), ("gone", &["not_in_the_build"])],
        );
        let sizes = [("a", 100), ("a_ex", 50), ("shared", 30), ("b", 20), ("o1", 10), ("o2", 11), ("o_shared", 7), ("o1_ex", 5), ("f", 3), ("c", 400_000), ("shale", 9999)];
        (g, sizes.iter().map(|(n, b)| (n.to_string(), *b)).collect())
    }

    fn row<'a>(rows: &'a [HeavyRow], label: &str) -> &'a HeavyRow {
        rows.iter().find(|r| r.label == label).unwrap_or_else(|| panic!("no row {label} in {rows:?}"))
    }

    // spec: BUILD-068
    #[test]
    fn build_068_a_shared_crate_stays_and_an_exclusive_one_goes_with_its_dependency() {
        let (g, keys) = sample();
        let rows = heavy_rows(&g, &g.root, &keys);
        // `a` takes `a_ex` with it, `shared` stays because `b` needs it, `c 2` stays because `f` has `c 1`
        let a = row(&rows, "`a`");
        assert_eq!((a.own, a.only, a.count), (100, 150, 2), "{a:?}");
        assert_eq!(a.biggest, [("a".to_string(), 100), ("a_ex".to_string(), 50)]);
        // `b` has only `shared`, which `a` needs too: only itself goes
        let b = row(&rows, "`b`");
        assert_eq!((b.own, b.only, b.count), (20, 20, 1));
        // sorted by what goes away
        assert_eq!(rows.iter().map(|r| r.only).collect::<Vec<_>>(), {
            let mut s = rows.iter().map(|r| r.only).collect::<Vec<_>>();
            s.sort_by(|x, y| y.cmp(x));
            s
        });
    }

    // spec: BUILD-068
    #[test]
    fn build_068_a_feature_takes_what_its_optional_dependencies_share() {
        let (g, keys) = sample();
        let rows = heavy_rows(&g, &g.root, &keys);
        // alone, `o1` leaves `o_shared` to `o2`; with the feature both and what they share go
        let o1 = row(&rows, "`o1`");
        assert_eq!((o1.own, o1.only, o1.count, o1.part_of.as_str()), (10, 15, 2, "`opt`"));
        let opt = row(&rows, "feature `opt`");
        assert_eq!((opt.own, opt.only, opt.count), (21, 33, 4), "{opt:?}");
        // a feature whose dependency is not in the build has no row, `default`-like features neither
        assert!(rows.iter().all(|r| r.label != "feature `gone`"));
        assert_eq!(rows.len(), 5 + 2);
    }

    // spec: BUILD-068
    #[test]
    fn build_068_a_crate_in_two_versions_goes_only_when_both_do() {
        let (g, keys) = sample();
        let rows = heavy_rows(&g, &g.root, &keys);
        // removing `a` alone leaves `c 1`: `c` does not go, its 400 000 bytes are not counted
        assert!(row(&rows, "`a`").biggest.iter().all(|(n, _)| n != "c"));
        // with `a` and `f` both versions go
        let both = row(&rows, "feature `both`");
        assert_eq!((both.only, both.count), (100 + 50 + 3 + 400_000, 4), "{both:?}");
        // `c` has no row of its own: it is no direct dependency; the list of versions has it
        let multi = several_versions(&g, &g.root, &keys);
        assert_eq!(multi, [("c".to_string(), vec!["1".to_string(), "2".to_string()], 400_000)]);
        // below the limit it is not listed
        let small: BTreeMap<String, u64> = BTreeMap::from([("c".to_string(), 99 * 1024)]);
        assert!(several_versions(&g, &g.root, &small).is_empty());
    }

    // spec: BUILD-068
    #[test]
    fn build_068_the_table_has_the_rows_from_the_limit_up_and_says_how_many_are_left_out() {
        let (g, mut keys) = sample();
        keys.insert("a".into(), 2 * 1024 * 1024);
        keys.insert("c".into(), 50 * 1024);
        let text = heavy_text("##", Some((&g, g.root.as_str())), &keys, 512 * 1024, true);
        assert!(text.starts_with("## Heavy dependencies\n"), "{text}");
        assert!(text.contains("| `a` | `both` | 2.00 MiB | 2.00 MiB | 2 | `a` 2.00 MiB, `a_ex` 50 B |"), "{text}");
        assert!(text.contains("| feature `both` | – |"), "{text}");
        assert!(text.contains("more dependencies and features take less than 512.0 KiB with them and are left out."), "{text}");
        assert!(text.contains("do not add the two") && text.contains("without LTO") && text.contains("monomorphised"), "{text}");
        assert!(text.contains("# In the build in several versions") && !text.contains("| `c` |"), "the bytes of `c` are below the limit\n{text}");
        // a part of a feature is marked
        let all = heavy_text("###", Some((&g, g.root.as_str())), &keys, 0, false);
        assert!(all.starts_with("### Heavy dependencies\n") && all.contains("| `o1` | `opt` |") && !all.contains("several versions"), "{all}");
        // nothing big enough
        assert!(heavy_text("##", Some((&g, g.root.as_str())), &keys, u64::MAX, false).contains("No dependency would take this much with it."));
    }

    // spec: BUILD-068
    #[test]
    fn build_068_without_a_dependency_graph_the_section_says_not_measured() {
        let (g, keys) = sample();
        let text = heavy_text("##", None, &keys, 0, true);
        assert!(text.contains("Not measured: this run had no dependency graph (`--deps FILE`"), "{text}");
        // a root that is not in the graph is the same
        assert!(heavy_text("##", Some((&g, "nobody 0")), &keys, 0, false).contains("Not measured"));
    }

    // spec: BUILD-068
    #[test]
    fn build_068_the_graph_is_read_from_cargo_metadata_without_dev_build_and_proc_macro_crates() {
        let json = r#"{
  "workspace_members": ["r 1", "h 1"],
  "packages": [
    {"id": "r 1", "name": "r", "version": "1", "targets": [{"name": "r", "kind": ["bin"]}],
     "dependencies": [{"name": "x-y", "optional": true, "kind": null, "rename": null}, {"name": "weak", "optional": true, "kind": null, "rename": null}, {"name": "dv", "optional": false, "kind": "dev"}],
     "features": {"opt": ["dep:x-y"], "default": ["opt"], "none": [], "w": ["weak?/std"]}},
    {"id": "h 1", "name": "h", "version": "1", "targets": [{"name": "h_lib", "kind": ["lib"]}, {"name": "shale-source-h", "kind": ["bin"]}, {"name": "t", "kind": ["test"]}], "dependencies": [], "features": {}},
    {"id": "x 1", "name": "x-y", "version": "1", "targets": [{"name": "x-y", "kind": ["lib"]}], "dependencies": [], "features": {}},
    {"id": "pm 1", "name": "pm", "version": "1", "targets": [{"name": "pm", "kind": ["proc-macro"]}], "dependencies": [], "features": {}},
    {"id": "bd 1", "name": "bd", "version": "1", "targets": [{"name": "bd", "kind": ["lib"]}], "dependencies": [], "features": {}},
    {"id": "dv 1", "name": "dv", "version": "1", "targets": [{"name": "dv", "kind": ["lib"]}], "dependencies": [], "features": {}}
  ],
  "resolve": {"root": "r 1", "nodes": [
    {"id": "r 1", "deps": [{"pkg": "x 1", "dep_kinds": [{"kind": null, "target": null}]}, {"pkg": "pm 1", "dep_kinds": [{"kind": null}]}, {"pkg": "bd 1", "dep_kinds": [{"kind": "build"}]}, {"pkg": "dv 1", "dep_kinds": [{"kind": "dev"}]}]},
    {"id": "h 1", "deps": []}, {"id": "x 1", "deps": []}, {"id": "pm 1", "deps": []}, {"id": "bd 1", "deps": []}, {"id": "dv 1", "deps": []}
  ]}
}"#;
        let g = parse_deps(json).unwrap();
        assert_eq!(g.root, "r 1");
        assert_eq!(g.pkgs.keys().map(String::as_str).collect::<Vec<_>>(), ["bd 1", "dv 1", "h 1", "r 1", "x 1"], "the proc-macro crate is not a package of the build");
        let r = &g.pkgs["r 1"];
        assert_eq!(r.deps, ["x 1"], "no proc-macro, build or dev dependency");
        assert_eq!(r.bins, ["r"]);
        assert_eq!(r.features, [("opt".to_string(), vec!["x-y".to_string()])], "only the features that switch optional dependencies on, `?/` switches nothing on");
        assert_eq!(g.pkgs["x 1"].lib.as_deref(), Some("x_y"), "the library is named with underscores");
        assert!(g.pkgs["r 1"].lib.is_none() && g.pkgs["r 1"].member && !g.pkgs["x 1"].member);
        // the helper programs are found by their binary's name
        assert_eq!(g.helpers(), [HelperPkg { bin: "shale-source-h".into(), package: "h".into(), id: "h 1".into() }]);
        // garbage, and metadata without a root
        assert!(parse_deps("nonsense").unwrap_err().contains("no JSON"));
        assert!(parse_deps("{\"resolve\": {\"root\": null, \"nodes\": []}}").unwrap_err().contains("no root package"));
        assert!(parse_deps("{\"resolve\": {\"root\": \"r 1\", \"nodes\": []}}").unwrap_err().contains("not in its packages"));
    }
}
