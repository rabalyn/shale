//! The build side of the LaTeX engine add-on (EXT-279, ADR-0073, #1239; the guard of the LaTeX add-on, as `typst_feature.rs` and `matrix_feature.rs` are the ones of Typst and Matrix):
//! on Linux the engine is a helper program of its own in the sandbox of EXT-269, so the shipped `shale` links none of the add-on's crate; only Windows and macOS link it, to serve it in
//! process with the host's confined starter for the TeX programs, until their sandboxes are verified (#1046). The checks read `Cargo.toml` and the sources as text, so they need no
//! network and no build.

use std::fs;
use std::path::{Path, PathBuf};

const CRATE: &str = "shale-addon-latex";
/// The one table `shale` names the add-on's crate in (the in-process route of Windows and macOS).
const WINDOWS_MACOS: &str = "cfg(any(windows, target_os = \"macos\"))";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn manifest() -> toml::Value {
    toml::from_str(&read("Cargo.toml")).expect("Cargo.toml is TOML")
}

/// The names in a table (`dependencies`, `dev-dependencies`, `build-dependencies`) of `table`.
fn names(table: &toml::Value, kind: &str) -> Vec<String> {
    table.get(kind).and_then(toml::Value::as_table).map(|t| t.keys().cloned().collect()).unwrap_or_default()
}

/// The Rust files below `dir`.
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

// spec: EXT-279
#[test]
fn ext_279_the_shipped_linux_build_does_not_link_the_latex_add_on_and_only_windows_and_macos_do() {
    let manifest = manifest();
    assert!(!names(&manifest, "dependencies").iter().any(|n| n == CRATE), "`shale` names the add-on's crate among its dependencies on every system, Linux included");
    assert!(!names(&manifest, "build-dependencies").iter().any(|n| n == CRATE));
    let targets = manifest.get("target").and_then(toml::Value::as_table).expect("[target.*] tables");
    let mut linked = Vec::new();
    for (cfg, table) in targets {
        for kind in ["dependencies", "build-dependencies"] {
            if names(table, kind).iter().any(|n| n == CRATE) {
                linked.push(format!("{cfg} {kind}"));
            }
        }
    }
    assert_eq!(linked, [format!("{WINDOWS_MACOS} dependencies")], "the crate is linked for Windows and macOS only, and for no other system");
    // the tests run the add-on in process (the import of the template sets): it is in the test build and not in `shale`
    assert!(names(&manifest, "dev-dependencies").iter().any(|n| n == CRATE));
    // the add-on is still a workspace member whose helper the packages ship (a member is no dependency of `shale`)
    let members = manifest.get("workspace").and_then(|w| w.get("members")).and_then(toml::Value::as_array).expect("workspace members");
    assert!(members.iter().any(|m| m.as_str() == Some("crates/shale-addon-latex")));
}

// spec: EXT-279
#[test]
fn ext_279_only_the_launcher_names_the_add_on_s_crate_outside_the_tests_and_only_behind_the_cfg_of_windows_and_macos() {
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    let name = concat!("shale_addon", "_latex");
    let mut naming = Vec::new();
    for file in files {
        let rel = file.strip_prefix(root().join("src")).unwrap().to_string_lossy().replace('\\', "/");
        // a file of tests may name it: the test build has the crate as a dev-dependency
        if rel.ends_with("_tests.rs") || rel.contains("/testkit") || rel.contains("/test_") || rel.ends_with("tests.rs") {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap();
        // what comes after the `mod tests` of a file is test code
        let code = text.split("#[cfg(test)]\nmod tests").next().unwrap_or_default();
        if code.contains(name) {
            naming.push(rel);
        }
    }
    naming.sort();
    assert_eq!(naming, ["extension/app/launchers.rs"], "only the launcher names the crate");
    let text = read("src/extension/app/launchers.rs");
    let code = text.split("#[cfg(test)]\nmod tests").next().unwrap_or_default();
    assert!(code.contains(name));
    for (at, _) in code.match_indices(name) {
        let before = &code[..at];
        let gated = before.rfind("#[cfg(").map(|c| &before[c..]).is_some_and(|c| c.starts_with("#[cfg(any(windows, target_os = \"macos\"))]"));
        assert!(gated, "launchers.rs: `{name}` outside a cfg for Windows and macOS");
    }
    // the add-on gets the host's confined starter, never its own plain one (EXT-271, EXT-279)
    assert!(code.contains("ConfinedPrograms::new"), "the in-process add-on starts LuaLaTeX through the host's confined starter");
    assert!(!code.contains("StdPrograms"), "not through the add-on's own plain starter, which runs outside every sandbox");
}

/// The code of a source file: what comes before its `mod tests`.
fn production_code(text: &str) -> &str {
    text.split("#[cfg(test)]\nmod tests").next().unwrap_or_default()
}

// spec: EXT-267, TEX-004
#[test]
fn ext_267_no_host_source_starts_lualatex_luahbtex_or_biber_outside_the_install_the_probes_and_the_tool_policy() {
    // the programs the host starts itself: the probes of the look for a TeX (`engine.rs`), the install and the update of the managed TeX Live and their test of the fonts (`install.rs`)
    // and the policy of those tools (`tool_policy.rs`); the compile is the LaTeX add-on's
    const ALLOWED: [&str; 3] = ["pdf/tex/install.rs", "pdf/tex/engine.rs", "pdf/tex/tool_policy.rs"];
    // the ways a program is started: a command made from its name, or the sandbox's start of it
    const STARTS: [&str; 5] = [".tool(", ".command(", "Command::new(", "confined(", "unconfined("];
    let mut files = Vec::new();
    rust_files(&root().join("src"), &mut files);
    let mut starting = Vec::new();
    for file in files {
        let rel = file.strip_prefix(root().join("src")).unwrap().to_string_lossy().replace('\\', "/");
        if rel.ends_with("_tests.rs") || rel.contains("/testkit") || rel.contains("/test_") || rel.ends_with("tests.rs") || ALLOWED.contains(&rel.as_str()) {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap();
        let code = production_code(&text);
        for program in ["lualatex", "luahbtex", "biber"] {
            if STARTS.iter().any(|start| code.contains(&format!("{start}\"{program}\""))) {
                starting.push(format!("{rel}: {program}"));
            }
        }
    }
    assert!(starting.is_empty(), "these sources start a TeX program: the compile is the LaTeX add-on's (ADR-0078): {starting:?}");
    // the probes and the install still do, so the scan sees what it looks for
    let engine = read("src/pdf/tex/engine.rs");
    assert!(production_code(&engine).contains(".tool(\"lualatex\""));
}
