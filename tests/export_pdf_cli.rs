//! `shale export pdf <note|folder> -o <file.pdf>` (BOOK-011, CLI-021): the real program, with no window.

use std::path::Path;
use std::process::Command;
use test_dir::TestDir;

fn shale(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_shale"));
    own_folders(&mut c, dir);
    c
}

/// No display (a run that tried to open a window would fail), and every folder the program writes into is the test's own,
/// not the person's (DEV-047, DEV-055): an export takes the vault lock in the data folder (CLI-013) and keeps the fonts of
/// the diagram helper in the cache (MERM-021). Nor is a running Shale asked: its socket is in the session's runtime folder
/// (CLI-015). On Windows these variables move no folder but `TMPDIR`'s.
fn own_folders(c: &mut Command, dir: &Path) {
    std::fs::create_dir_all(dir.join("tmp")).unwrap();
    c.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").env_remove("XDG_RUNTIME_DIR");
    c.env("XDG_CONFIG_HOME", dir.join("config")).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("XDG_STATE_HOME", dir.join("state"));
    c.env("HOME", dir.join("home")).env("TMPDIR", dir.join("tmp"));
}

// spec: BOOK-011, CLI-021
#[test]
fn export_pdf_writes_the_book_and_exits_with_0() {
    let dir = TestDir::new("export-cli");
    std::fs::create_dir_all(dir.join("Book")).unwrap();
    std::fs::write(dir.join("Book/index.md"), "---\ntitle: A book\n---\nHello. See [[One]].\n").unwrap();
    std::fs::write(dir.join("Book/One.md"), "# One\n\nFirst chapter.\n").unwrap();
    let out = dir.join("out").join("book.pdf");
    let run = shale(&dir).args(["export", "pdf"]).arg(dir.join("Book")).arg("-o").arg(&out).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stderr), "");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), format!("Wrote {}.", out.display()));
    assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF"));
    assert!(!dir.join("Book/.shale").exists(), "the folder is read, not changed");
    // the break: leave `XDG_DATA_HOME` out of `own_folders` (the lock then lands in the data folder of who runs the tests)
    if cfg!(target_os = "linux") {
        assert!(dir.join("data").join("shale").join("locks").is_dir(), "the vault lock is in the test's own data folder");
    }
}

// spec: CLI-021, PDF-001
#[test]
fn export_pdf_of_a_note_writes_that_note_and_a_folder_in_a_vault_is_found_by_its_marker() {
    let dir = TestDir::new("export-cli-note");
    std::fs::create_dir_all(dir.join("v/.shale")).unwrap();
    std::fs::create_dir_all(dir.join("v/Sub")).unwrap();
    std::fs::write(dir.join("v/Sub/Note.md"), "# A note\n\nText.\n").unwrap();
    std::fs::write(dir.join("v/Other.md"), "# Other\n").unwrap();
    let (note, book) = (dir.join("note.pdf"), dir.join("book.pdf"));
    let run = shale(&dir).args(["export", "pdf"]).arg(dir.join("v/Sub/Note.md")).arg("-o").arg(&note).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert!(std::fs::read(&note).unwrap().starts_with(b"%PDF"));
    // a sub folder of the vault is a book of its own, run from inside the vault with a relative path
    let run = shale(&dir).current_dir(dir.join("v")).args(["export", "pdf", "Sub", "--json", "-o"]).arg(&book).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let doc: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!((doc["result"]["action"].as_str(), doc["result"]["outcome"]["source"].as_str()), (Some("export.pdf"), Some("folder")));
    assert!(std::fs::read(&book).unwrap().starts_with(b"%PDF"));
    // something that is neither: exit 1
    std::fs::write(dir.join("v/pic.png"), "x").unwrap();
    let run = shale(&dir).args(["export", "pdf"]).arg(dir.join("v/pic.png")).arg("-o").arg(dir.join("c.pdf")).output().unwrap();
    assert_eq!(run.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&run.stderr).contains("is not a folder or a note"));
}

// spec: BOOK-011, CLI-021
#[test]
fn export_pdf_says_why_it_failed_and_exits_with_1() {
    let dir = TestDir::new("export-cli-bad");
    std::fs::create_dir_all(dir.join("Empty")).unwrap();
    let run = shale(&dir).args(["export", "pdf"]).arg(dir.join("Nothing")).arg("-o").arg(dir.join("a.pdf")).output().unwrap();
    assert_eq!(run.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&run.stderr).contains("is not a folder"), "{}", String::from_utf8_lossy(&run.stderr));
    let run = shale(&dir).args(["export", "pdf"]).arg(dir.join("Empty")).arg("-o").arg(dir.join("b.pdf")).output().unwrap();
    assert_eq!(run.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&run.stderr).contains("no notes to export"));
    assert!(!dir.join("a.pdf").exists() && !dir.join("b.pdf").exists());
    // a wrong command line is 2, as for every option
    for args in [&["export", "pdf", "only-a-folder"][..], &["export", "pdf", "f", "-o", "out.txt"], &["export", "pdf", "-o", "x.pdf"]] {
        let run = shale(&dir).args(args).output().unwrap();
        assert_eq!(run.status.code(), Some(2), "{args:?}");
    }
}

// spec: CLI-005, BOOK-011
#[test]
fn the_old_form_export_pdf_is_rewritten_with_a_note() {
    let dir = TestDir::new("export-cli-legacy");
    std::fs::create_dir_all(dir.join("Book")).unwrap();
    std::fs::write(dir.join("Book/One.md"), "# One\n\nFirst chapter.\n").unwrap();
    let out = dir.join("book.pdf");
    let run = shale(&dir).arg("--export-pdf").arg(dir.join("Book")).arg(&out).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert!(String::from_utf8_lossy(&run.stderr).contains("is now `shale export pdf <folder> -o <file.pdf>`"), "{}", String::from_utf8_lossy(&run.stderr));
    assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF"));
    assert_eq!(shale(&dir).args(["--export-pdf", "only-a-folder"]).output().unwrap().status.code(), Some(2));
}

// spec: BOOK-011, BUILD-023
#[cfg(unix)]
#[test]
fn userguide_pdf_script_writes_the_guide_as_a_pdf() {
    let dir = TestDir::new("guide-pdf");
    let out = dir.join("guide.pdf");
    let mut script = Command::new("sh");
    script.arg(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/userguide-pdf.sh")).arg(&out).env("SHALE", env!("CARGO_BIN_EXE_shale"));
    own_folders(&mut script, &dir);
    let run = script.output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), out.to_string_lossy(), "it says where the file is");
    assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF"));
}
