//! The importers and the sync code write the files of a vault only through the helpers that never
//! follow a link (SEC-056): `fsutil::write_atomic_in`, `create_new`, `copy_new`, `Vault::abs_checked`,
//! `vault::write_path`. A raw `fs::write`, `File::create` or `create_dir_all` in these modules is a
//! write that could leave the vault through a link, unless it is on a list below with its reason.

use std::fs;
use std::path::{Path, PathBuf};

#[path = "rs_scan/cut.rs"]
mod cut;

/// The modules that write vault files from outside data: a folder (below `src/`) or a file.
const MODULES: &[&str] = &["import", "import.rs", "git", "git.rs", "gitsync", "gitsync.rs", "chat/archive", "media", "social", "clip", "calendar", "board"];

const CALLS: &[&str] = &["fs::write(", "File::create(", "create_dir_all("];

/// `(file, trimmed text of the line, reason)`: single raw calls that are fine.
const ALLOWED_LINES: &[(&str, &str, &str)] = &[
    ("src/git.rs", "let _ = std::fs::create_dir_all(&dir);", "the folder of the hooks blocker, in Shale's own data folder"),
    ("src/import/addon.rs", "std::fs::create_dir_all(&abs)?;", "the files folder of an imported item, whose path went through `vault::write_path` just before"),
    ("src/media/in_folder.rs", "fs::create_dir_all(vault_root.join(dir))?;", "the files folder of a chat note, whose path went through `vault::write_path` just before; the file itself is made with `create_new_private`"),
    (
        "src/gitsync/foreign.rs",
        r#"std::fs::create_dir_all(parent).map_err(|e| Cant::other(format!("could not make {}: {e}", parent.display()), true))?;"#,
        "the folder of a file that comes back after a merge, whose path went through `vault::write_path` just before (a link in an existing part of it is refused there); the file itself is made with `create_new`",
    ),
    ("src/media/mod.rs", "fs::create_dir_all(p)?;", "the media folder, whose path went through `vault::write_path` just before"),
    (
        "src/calendar/store.rs",
        "std::fs::create_dir_all(file.parent().unwrap_or(std::path::Path::new(\"\"))).map_err(|e| e.to_string())?;",
        "the calendar's folder (below the vault root or its own folder), after `ensure_no_links`; the file itself is written with `write_atomic_in`",
    ),
    ("src/board/file_notice.rs", "let _ = std::fs::create_dir_all(dir);", "the local-state folder, after `ensure_no_links`; the file itself is written with `write_atomic_in`"),
    ("src/import/tagwords.rs", "std::fs::create_dir_all(d)?;", "the `.shale` folder; the file itself is written with `write_atomic_in`"),
    ("src/git/guard.rs", r#"std::fs::create_dir_all(d).map_err(|e| format!("The list of checked files could not be saved: {e}"))?;"#, "the `.shale` folder; the file itself is written with `write_atomic_in`"),
    ("src/media/dedup/index.rs", "fs::create_dir_all(dir)?;", "the `.shale` folder, after `ensure_no_links`; the file itself is written with `write_atomic_in`"),
    (
        "src/git/incoming.rs",
        r#"std::fs::create_dir_all(path).map_err(|e| format!("could not make {}: {e}", path.display()))"#,
        "the folder of a conflict copy (the path went through `vault::write_path` just before) or of the kept text in the git folder; the file itself is made with `create_new` or `write_atomic`",
    ),
    ("src/git/ignore.rs", r#"std::fs::create_dir_all(&dir).map_err(|e| format!("No place for the preview: {e}"))?;"#, "a scratch folder in a private temp folder, never the vault"),
];

/// Files whose raw calls all work outside the vault (Shale's own folders, the person's `~/.ssh`,
/// the history store, a private temp folder) or in a path that went through the vault's checks.
const ALLOWED_FILES: &[(&str, &str)] = &[
    ("src/git/host/hostkey.rs", "`~/.ssh` of the person, not the vault"),
    ("src/git/host/ssh.rs", "the folder of the generated ssh key, not the vault"),
    ("src/git/install.rs", "the download of git-lfs into Shale's own data folder"),
    ("src/gitsync/moveout.rs", "the folder the history store moves to, never the vault"),
    ("src/git/known.rs", "Shale's own list of trusted repositories"),
    ("src/git/purge.rs", "the pending purge, in the history store (outside the vault)"),
    ("src/git/history.rs", "the history store, and the id file, whose path went through `write_path`"),
    ("src/import/docx.rs", "`prepare` checks the month folder with `vault::write_path` before `create_dir_all`; the temp folder is below it"),
    ("src/import/docx_look.rs", "a private temp folder of the look conversion"),
    ("src/social/clips.rs", "Shale's own cache folder"),
    ("src/image_cache.rs", "Shale's own cache folder"),
    ("src/social/demo.rs", "a demo folder in the temp folder"),
    ("src/social/post_index.rs", "Shale's own cache folder"),
    ("src/clip/import.rs", "writes through the vault's own checks (`abs_checked`)"),
    ("src/clip/manifest.rs", "the browser's native-messaging folder, not the vault"),
    ("src/clip/spool.rs", "the spool folder in Shale's own data folder"),
];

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

fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.ends_with("tests.rs") || name.starts_with("ui_test") || rel.contains("/tests/")
}

/// The lines of production code, with their line numbers: every test-only item is cut where it ends
/// (`tests/rs_scan/cut.rs`; a file with `#![cfg(test)]` has none), so the code after a test helper, a
/// test-only import or a test module is looked at too (#1420). Comment lines are left out.
fn production_lines(text: &str) -> Vec<(usize, String)> {
    cut::cut_tests(text, false).lines().enumerate().filter(|(_, line)| !line.trim_start().starts_with("//")).map(|(i, line)| (i + 1, line.to_string())).collect()
}

/// `file:line: text` of every raw write call in the modules that is allowed neither by its line nor by its file.
fn raw_writes(files: &[(String, String)]) -> Vec<String> {
    let mut bad = Vec::new();
    for (rel, text) in files {
        let inside = MODULES.iter().any(|m| rel == &format!("src/{m}") || rel.starts_with(&format!("src/{m}/")));
        if !inside || is_test_file(rel) || ALLOWED_FILES.iter().any(|(f, _)| f == rel) {
            continue;
        }
        for (n, line) in production_lines(text) {
            if CALLS.iter().any(|c| line.contains(c)) && !ALLOWED_LINES.iter().any(|(f, l, _)| f == rel && *l == line.trim()) {
                bad.push(format!("{rel}:{n}: {}", line.trim()));
            }
        }
    }
    bad
}

fn read_sources() -> Vec<(String, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut paths = Vec::new();
    sources(&root.join("src"), &mut paths);
    paths.sort();
    paths.iter().map(|p| (p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"), fs::read_to_string(p).unwrap())).collect()
}

// spec: SEC-056, SEC-062
#[test]
fn sec_056_importers_and_sync_write_vault_files_only_through_the_helpers() {
    let files = read_sources();
    assert!(files.iter().filter(|(rel, _)| rel.starts_with("src/git/") || rel.starts_with("src/import/")).count() >= 10, "the modules are found");
    let bad = raw_writes(&files);
    assert!(bad.is_empty(), "write a vault file with `fsutil::write_atomic_in`, `create_new` or `copy_new`, or list the call with its reason (SEC-056):\n{}", bad.join("\n"));
    for (f, _) in ALLOWED_FILES {
        assert!(files.iter().any(|(rel, _)| rel == f), "{f} is listed but does not exist");
    }
}

// spec: SEC-056
#[test]
fn sec_056_the_scan_finds_a_raw_write_and_leaves_tests_alone() {
    let files = [
        ("src/import/a.rs".to_string(), "fn f() {\n    std::fs::write(p, b)?;\n    // fs::write(in a comment)\n}\n#[cfg(test)]\nmod tests {\n    fn t() { std::fs::write(p, b); }\n}\n".to_string()),
        ("src/other/b.rs".to_string(), "fn f() { std::fs::write(p, b); }\n".to_string()),
        ("src/import/c_tests.rs".to_string(), "fn f() { std::fs::write(p, b); }\n".to_string()),
    ];
    assert_eq!(raw_writes(&files), ["src/import/a.rs:2: std::fs::write(p, b)?;"]);
}

// spec: SEC-056
#[test]
fn sec_056_a_raw_write_after_a_test_only_item_is_found() {
    // #1420: the scan ended a file at its first `#[cfg(test)]`, so everything after a helper, an import or a field of the tests was never looked at;
    // without the fix the write on the line named in each case is not reported
    let after = |text: &str| raw_writes(&[("src/import/a.rs".to_string(), text.to_string())]);
    assert_eq!(after("#[cfg(test)]\nfn helper() {}\nfn f() { std::fs::write(p, b); }\n"), ["src/import/a.rs:3: fn f() { std::fs::write(p, b); }"], "after a test helper");
    assert_eq!(after("#[cfg(test)]\nuse std::fs::File;\nfn f() { File::create(p); }\n"), ["src/import/a.rs:3: fn f() { File::create(p); }"], "after a test-only import");
    assert_eq!(after("struct S {\n    #[cfg(test)]\n    a: u8,\n    b: u8,\n}\nfn f() { std::fs::create_dir_all(d); }\n"), ["src/import/a.rs:6: fn f() { std::fs::create_dir_all(d); }"], "after a test-only field");
    assert_eq!(after("#[cfg(test)]\nthread_local! {\n    static A: u8 = 1;\n}\nfn f() { std::fs::write(p, b); }\n"), ["src/import/a.rs:5: fn f() { std::fs::write(p, b); }"], "after a test-only macro block");
    assert_eq!(after("#[cfg(test)]\nmod tests {\n    fn t() { std::fs::write(p, b); }\n}\nfn f() { std::fs::write(p, b); }\n"), ["src/import/a.rs:5: fn f() { std::fs::write(p, b); }"], "after the test module, but not inside it");
    assert!(after("#![cfg(test)]\nfn f() { std::fs::write(p, b); }\n").is_empty(), "a file of tests as a whole");
}
