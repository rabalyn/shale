//! CLI-039: `import dokuwiki <source> --folder <folder>`, which is the host's generic `import <importer> <source> --folder <folder>` with the
//! alias of the DokuWiki add-on (EXT-143, EXT-144).

use super::kit::system_in;
use crate::actions::lock::VaultLock;
use crate::actions::test_support::{cli, env};
use crate::actions::Env;
use test_dir::TestDir;

fn world(tag: &str) -> (TestDir, std::path::PathBuf) {
    let d = TestDir::new(tag);
    std::fs::create_dir_all(d.join("v/.shale")).unwrap();
    let v = d.join("v");
    (d, v)
}

/// The test environment with the DokuWiki add-on installed (the real helper, run in process).
fn with_addon(d: &TestDir) -> Env {
    let mut e = env(d);
    e.importers = system_in(d);
    // the add-on ships switched on: the settings of a computer that has never seen it switch it on (EXT-144)
    assert!(crate::addons::defaults::apply(&mut e.config, e.importers.installer.as_ref()));
    assert_eq!(e.config.enabled_addons, [shale_addon_dokuwiki::ID]);
    e
}

// spec: CLI-039, IMP-088, IMP-097, EXT-143
#[test]
fn cli_039_import_dokuwiki_makes_a_folder_of_notes_and_a_dry_run_makes_nothing() {
    let (d, v) = world("cli-dokuwiki");
    let at = v.to_str().unwrap();
    std::fs::create_dir_all(d.join("wiki/data/pages/ns")).unwrap();
    std::fs::write(d.join("wiki/data/pages/start.txt"), "====== Old ======\nSee [[ns:page]].\n").unwrap();
    std::fs::write(d.join("wiki/data/pages/ns/page.txt"), "====== Page ======\n<fancy>x</fancy>\n").unwrap();
    let src = d.join("wiki");
    let src = src.to_str().unwrap();
    // a dry run reads, converts and writes nothing
    let (code, out, err) = cli(&["import", "dokuwiki", src, "--folder", "Old wiki", "--dry-run", "--vault", at], with_addon(&d));
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("would import 2 pages (1 of them folder notes) and 0 media files into “Old wiki”."), "{out}");
    assert!(out.contains("kept as text: <fancy> markup") && out.contains("1 thing to look at, listed in “Old wiki/DokuWiki import report”"), "{out}");
    assert!(!v.join("Old wiki").exists());
    // the import
    let (code, out, err) = cli(&["import", "dokuwiki", src, "--folder", "Old wiki", "--vault", at], with_addon(&d));
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("Imported 2 pages"), "{out}");
    assert!(err.contains("converting 2 pages"), "{err}");
    let root = std::fs::read_to_string(v.join("Old wiki/Old wiki.md")).unwrap();
    assert!(root.contains("# Old") && root.contains("[[Old wiki/ns/page]]"), "{root}");
    assert!(std::fs::read_to_string(v.join("Old wiki/DokuWiki import report.md")).unwrap().contains("<fancy>"));
    // the same folder again is refused, and nothing changes
    let (code, out, err) = cli(&["import", "dokuwiki", src, "--folder", "Old wiki", "--json", "--vault", at], with_addon(&d));
    assert_eq!((code, out.contains("\"error\"")), (1, true), "{err}");
    assert!(err.contains("in the vault already"), "{err}");
    // a folder outside the vault and a missing --folder are usage errors, a missing source is a failure
    assert_eq!(cli(&["import", "dokuwiki", src, "--folder", "../x", "--vault", at], with_addon(&d)).0, 2);
    assert_eq!(cli(&["import", "dokuwiki", src, "--vault", at], with_addon(&d)).0, 2);
    assert_eq!(cli(&["import", "dokuwiki", d.join("none").to_str().unwrap(), "--folder", "Other", "--vault", at], with_addon(&d)).0, 1);
}

// spec: CLI-039, EXT-144
#[test]
fn cli_039_the_importer_is_named_by_its_alias_or_its_key_and_an_unknown_word_is_a_usage_error() {
    let (d, v) = world("cli-dokuwiki-names");
    let at = v.to_str().unwrap();
    std::fs::create_dir_all(d.join("wiki/data/pages")).unwrap();
    std::fs::write(d.join("wiki/data/pages/start.txt"), "====== Old ======\n").unwrap();
    let src = d.join("wiki");
    let src = src.to_str().unwrap();
    for (folder, words) in [("ByAlias", vec!["import", "dokuwiki"]), ("ByKey", vec!["import", "dokuwiki/import"]), ("Generic", vec!["import", "addon", "dokuwiki"])] {
        let mut args = words;
        args.extend([src, "--folder", folder, "--vault", at]);
        let (code, out, err) = cli(&args, with_addon(&d));
        assert_eq!(code, 0, "{folder}: {err}");
        assert!(out.starts_with("Imported 1 page (1 of them folder notes) and 0 media files"), "{out}");
        assert!(v.join(folder).join(format!("{folder}.md")).is_file());
    }
    // a word that names no importer says which there are (usage error, exit 2)
    let (code, out, err) = cli(&["import", "nothing", src, "--folder", "X", "--vault", at], with_addon(&d));
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(err.contains("nothing is not an importer") && err.contains("dokuwiki"), "{err}");
    // `import files` is still the command it was
    assert_eq!(cli(&["import", "files", "--vault", at], with_addon(&d)).0, 2);
}

// spec: CLI-039, CLI-013
#[test]
fn cli_039_a_vault_a_window_has_open_is_busy_for_the_dokuwiki_import() {
    let (d, v) = world("cli-dokuwiki-busy");
    let at = v.to_str().unwrap();
    std::fs::create_dir_all(d.join("wiki/data/pages")).unwrap();
    std::fs::write(d.join("wiki/data/pages/start.txt"), "x\n").unwrap();
    let window = VaultLock::acquire(&d.join("data"), &v, true, None).unwrap().unwrap();
    let (code, out, err) = cli(&["import", "dokuwiki", d.join("wiki").to_str().unwrap(), "--folder", "Old", "--vault", at], with_addon(&d));
    assert_eq!((code, out.as_str()), (6, ""));
    assert!(err.contains("is in use"), "{err}");
    drop(window);
    assert!(!v.join("Old").exists());
}

// spec: CLI-039, EXT-144
#[test]
fn cli_039_an_importer_of_a_switched_off_add_on_says_so_and_runs_nothing() {
    let (d, v) = world("cli-dokuwiki-off");
    let at = v.to_str().unwrap();
    std::fs::create_dir_all(d.join("wiki/data/pages")).unwrap();
    std::fs::write(d.join("wiki/data/pages/start.txt"), "====== Old ======\n").unwrap();
    let mut e = with_addon(&d);
    e.config.enabled_addons.clear();
    let (code, out, err) = cli(&["import", "dokuwiki", d.join("wiki").to_str().unwrap(), "--folder", "Old", "--vault", at], e);
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.contains("DokuWiki is switched off: turn it on in Settings → Add-ons") && err.contains("Settings → Add-ons"), "{err}");
    assert!(!v.join("Old").exists());
    assert!(crate::importers::testkit::Kit::tree(&d.join("addon-data")).iter().all(|p| !p.contains("run-")), "no run was started");
}
