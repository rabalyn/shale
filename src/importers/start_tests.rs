//! EXT-144: the importers of the installed add-ons, found by key or by alias, and the one way every entry starts an import.

use super::catalog::{find, list};
use super::start::{start, Request};
use super::testkit::{note, read, Kit, Quiet};
use std::path::Path;

fn on() -> Vec<String> {
    vec!["wiki".to_string()]
}

// spec: EXT-144
#[test]
fn ext_144_the_menu_the_palette_and_the_command_start_the_same_import() {
    let kit = Kit::new("entries");
    let all = list(kit.system.installer.as_ref(), &on());
    assert_eq!(all.len(), 1);
    let importer = &all[0];
    // the menu and the palette draw the text of the manifest, and the command names the same importer by its key and its alias
    assert_eq!((importer.key().as_str(), importer.menu_label()), ("wiki/import", "Import a wiki…"));
    assert_eq!(find(&all, "wiki/import").unwrap(), find(&all, "wiki").unwrap());
    assert!(importer.helper.is_file());
    kit.script.proposes(vec![note("A.md", "text")]);
    let source = kit.dir.join("src");
    std::fs::create_dir_all(&source).unwrap();
    // one function starts the import, whoever asks: the same input gives the same notes
    for (folder, word) in [("ByKey", "wiki/import"), ("ByAlias", "wiki")] {
        let importer = find(&all, word).unwrap();
        let request = Request { importer: &importer, source: &source, vault_root: &kit.vault, folder: Path::new(folder), dry_run: false };
        let done = start(&kit.system.world(), &request, &mut Quiet::default()).unwrap();
        assert_eq!((done.notes, done.media, done.folder.as_str()), (1, 0, folder));
        assert_eq!(read(kit.vault.join(folder).join("A.md")), "text");
    }
}

// spec: EXT-144
#[test]
fn ext_144_a_dry_run_reads_and_converts_and_writes_nothing_and_an_unknown_word_says_what_there_is() {
    let kit = Kit::new("dry-run");
    kit.script.proposes(vec![note("A.md", "text")]);
    let importer = kit.importer();
    let source = kit.dir.join("src");
    std::fs::create_dir_all(&source).unwrap();
    let before = Kit::tree(&kit.vault);
    let request = Request { importer: &importer, source: &source, vault_root: &kit.vault, folder: Path::new("Wiki"), dry_run: true };
    let done = start(&kit.system.world(), &request, &mut Quiet::default()).unwrap();
    assert!(done.dry_run && done.notes == 1);
    assert_eq!(Kit::tree(&kit.vault), before);
    // an unknown word names what there is; a word that two importers have is not guessed
    let all = list(kit.system.installer.as_ref(), &on());
    let why = find(&all, "other").unwrap_err();
    assert!(why.contains("other is not an importer") && why.contains("wiki"), "{why}");
    let twice = [all[0].clone(), all[0].clone()];
    assert!(find(&twice, "wiki").unwrap_err().contains("more than one"));
    assert!(find(&[], "wiki").unwrap_err().contains("no add-on that is installed has one"));
}

// spec: EXT-144
#[test]
fn ext_144_an_add_on_with_a_bad_importer_or_no_helper_has_none() {
    let kit = Kit::new("bad-manifest");
    let shipped = kit.dir.join("shipped");
    // a manifest whose importer asks for the network is not listed (the package would not have been installed either)
    std::fs::write(shipped.join("shale-source-wiki.toml"), format!("{}network = true\n", crate::importers::testkit::MANIFEST)).unwrap();
    assert!(list(kit.system.installer.as_ref(), &on()).is_empty());
    // a manifest with no importers has none
    std::fs::write(shipped.join("shale-source-wiki.toml"), "id = \"wiki\"\nversion = \"0.9.0\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n").unwrap();
    assert!(list(kit.system.installer.as_ref(), &on()).is_empty());
    // no helper, no importer
    std::fs::write(shipped.join("shale-source-wiki.toml"), crate::importers::testkit::MANIFEST).unwrap();
    assert_eq!(list(kit.system.installer.as_ref(), &on()).len(), 1);
    std::fs::remove_file(shipped.join("shale-source-wiki")).unwrap();
    assert!(list(kit.system.installer.as_ref(), &on()).is_empty());
}

// spec: EXT-144
#[test]
fn ext_144_an_importer_of_an_add_on_that_is_switched_off_is_marked_off_says_so_and_runs_nothing() {
    let kit = Kit::new("off");
    kit.script.proposes(vec![note("A.md", "text")]);
    let all = list(kit.system.installer.as_ref(), &[]);
    assert_eq!(all.len(), 1);
    assert!(!all[0].on);
    let why = all[0].off_reason().expect("a reason");
    assert!(why.starts_with("wiki is switched off: ") && why.contains("Settings → Add-ons"), "{why}");
    assert_eq!(list(kit.system.installer.as_ref(), &on())[0].off_reason(), None);
    // started all the same, it is refused before anything is read, started or written
    let source = kit.dir.join("src");
    std::fs::create_dir_all(&source).unwrap();
    let before = Kit::tree(&kit.vault);
    let request = Request { importer: &all[0], source: &source, vault_root: &kit.vault, folder: Path::new("Wiki"), dry_run: false };
    let got = start(&kit.system.world(), &request, &mut Quiet::default());
    assert!(matches!(got, Err(super::run::Stop::Failed(w)) if w == why));
    assert!(kit.made.lock().unwrap().is_empty(), "the helper was not started");
    assert_eq!(Kit::tree(&kit.vault), before);
}
