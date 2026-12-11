//! EXT-143: the core keeps no DokuWiki name. The DokuWiki import left the binary: `src/dokuwiki_import.rs` and `src/dokuwiki_import/` are gone,
//! the command is the host's generic `import <importer> <source>`, and no code of `src/` names the add-on but this module, its in-process
//! launcher for the systems whose sandbox is not verified yet, and the test that installs its manifest.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

// spec: EXT-143
#[test]
fn ext_143_no_dokuwiki_name_is_in_src_outside_the_move() {
    assert!(!root().join("src/dokuwiki_import.rs").exists() && !root().join("src/dokuwiki_import").exists(), "the import left the binary");
    let mut files = Vec::new();
    sources(&root().join("src"), &mut files);
    assert!(files.len() > 500, "the scan reads the whole of src/");
    // the places that may name the add-on: this module, the launcher of the systems that run it in process, the test that installs its manifest
    let allowed = ["src/addon_dokuwiki/", "src/extension/app/launchers.rs", "src/extension/package/package_tests.rs", "src/addon_isolation_tests.rs", "src/main.rs"];
    let mut found = Vec::new();
    for f in files {
        let rel = f.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/");
        if allowed.iter().any(|a| rel.starts_with(a)) {
            continue;
        }
        // (a comment may tell where something came from; code and strings may not)
        let text = fs::read_to_string(&f).unwrap();
        for (n, line) in text.lines().enumerate() {
            if !line.trim_start().starts_with("//") && line.to_lowercase().contains("dokuwiki") {
                found.push(format!("{rel}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "the core names DokuWiki: {found:#?}");
}
