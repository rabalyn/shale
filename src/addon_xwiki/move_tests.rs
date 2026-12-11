//! EXT-141: the core keeps no XWiki name. The export left the binary: `src/xwiki_export.rs` and `src/xwiki_export/` are gone, `XwikiSettings` is no member of the vault's
//! settings, the keyring has no function of its own for the passwords and cookies of an XWiki, and the commands are the host's generic `publish <alias>` and
//! `export <alias> <out>` (the alias is the manifest's). No code of `src/` names the add-on but the places that must: its in-process launcher for the systems whose
//! sandbox is not verified yet, the move of an old vault (`addons/migrate_xwiki.rs`: the names of the old settings and keyring entries are what it moves), and the
//! response headers the connection service hands on to a sink's helper, which the helper of a form-token login reads (EXT-135).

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

// spec: EXT-141
#[test]
fn ext_141_no_xwiki_name_is_in_src_outside_the_move() {
    for gone in ["src/xwiki_export.rs", "src/xwiki_export", "src/actions/xwiki.rs", "src/settings/xwiki.rs"] {
        assert!(!root().join(gone).exists(), "{gone} left the binary");
    }
    let mut files = Vec::new();
    sources(&root().join("src"), &mut files);
    assert!(files.len() > 500, "the scan reads the whole of src/");
    // the places that may name the add-on: this module and the env suite, the launcher of the systems that run it in process, the move of an old vault, and the
    // places that hand on the response headers of the server a helper talks to
    let allowed = [
        "src/addon_xwiki/",
        "src/xwiki_env_tests",
        "src/addon_isolation_tests.rs",
        "src/extension/app/launchers.rs",
        "src/addons/migrate_xwiki",
        "src/connect/http.rs",
        "src/http_curl.rs",
        "src/http_redirect.rs",
        "src/main.rs",
    ];
    let mut found = Vec::new();
    for f in files {
        let rel = f.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/");
        let test_file = rel.ends_with("_tests.rs") || rel.ends_with("/testkit.rs");
        if test_file || allowed.iter().any(|a| rel.starts_with(a)) {
            continue;
        }
        // (a comment may tell where something came from; code and strings may not)
        let text = fs::read_to_string(&f).unwrap();
        // (the two places that start the move of an old vault name its module and nothing else)
        let starts_the_move = rel == "src/addons/mod.rs" || rel == "src/app.rs";
        for (n, line) in text.lines().enumerate() {
            if starts_the_move && line.contains("migrate_xwiki") {
                continue;
            }
            if !line.trim_start().starts_with("//") && line.to_lowercase().contains("xwiki") {
                found.push(format!("{rel}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "the core names XWiki: {found:#?}");
}
