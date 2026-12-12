//! EXT-243 with the shipped add-on: the form of its page (the host's `ImportDialog`, drawn from the manifest) runs the import the way `shale import
//! dokuwiki` does, and refuses a folder that exists before the helper is started. The page itself (its labels, buttons and sections) is tested in
//! `app/importer_tests.rs` with a made-up importer, because the page code names no add-on.

use super::kit::{wiki_files, Kit};
use crate::busy::Busy;
use crate::importers::dialog::ImportDialog;
use crate::importers::start::System;
use crate::ui_test_support::poll_until;
use crate::unpack_tests::{tar_entry, tar_gz};

/// The form of the page for the importer of the add-on, as the page makes it.
fn form(kit: &Kit) -> ImportDialog {
    let importer = crate::importers::catalog::find(&kit.system.importers(&[shale_addon_dokuwiki::ID.to_string()]), "dokuwiki").expect("the importer is installed");
    ImportDialog::new(importer, "“media”".into())
}

/// A system made on the thread of the run, as the app makes its own.
fn system_of(kit: &Kit) -> impl FnOnce() -> System + Send + 'static {
    let dir = kit.dir.to_path_buf();
    move || super::kit::system_in(&dir)
}

// spec: EXT-243, EXT-148
#[test]
fn ext_243_the_form_of_the_page_gives_the_same_folder_notes_and_report_as_the_command() {
    let kit = Kit::new("page-run");
    let tgz = tar_gz(&wiki_files("dokuwiki/").iter().map(|(p, b)| tar_entry(p, b'0', b)).collect::<Vec<_>>());
    std::fs::write(kit.dir.join("wiki.tar.gz"), tgz).unwrap();
    let mut d = form(&kit);
    assert_eq!(d.importer.menu_label(), "Import a DokuWiki…", "the button's text is the manifest's");
    d.source = kit.dir.join("wiki.tar.gz").to_string_lossy().into_owned();
    d.folder = "Office".into();
    d.start(kit.vault.clone(), &Busy::default(), system_of(&kit), || {}).unwrap();
    poll_until("the import ends", || d.poll());
    assert!(d.error.is_none(), "{:?}", d.error);
    let done = d.done.as_ref().expect("what was made");
    assert_eq!((done.notes, done.media, done.folder.as_str()), (5, 2, "Office"), "the counts of the command's import of the same tarball");
    assert_eq!(done.summary.report.as_deref(), Some("DokuWiki import report.md"), "the link of the page opens this note");
    assert!(kit.vault.join("Office/Office.md").is_file() && kit.vault.join("Office/DokuWiki import report.md").is_file());
}

// spec: EXT-243, EXT-147
#[test]
fn ext_243_a_folder_that_exists_is_refused_before_the_helper_starts() {
    let kit = Kit::new("page-exists");
    std::fs::create_dir_all(kit.vault.join("Office")).unwrap();
    std::fs::write(kit.vault.join("Office/Keep.md"), "kept").unwrap();
    let mut d = form(&kit);
    d.source = kit.dir.to_string_lossy().into_owned();
    d.folder = "Office".into();
    let why = d.start(kit.vault.clone(), &Busy::default(), system_of(&kit), || {}).unwrap_err();
    assert!(why.contains("in the vault already"), "{why}");
    assert!(!d.is_running() && std::fs::read_to_string(kit.vault.join("Office/Keep.md")).unwrap() == "kept");
}

// spec: EXT-244
#[test]
fn ext_244_the_manifest_asks_for_a_link_in_the_import_dialog_and_on_the_import_page_that_opens_the_import_section() {
    let manifest: shale_source_protocol::Manifest = toml::from_str(shale_addon_dokuwiki::MANIFEST).expect("the manifest of the DokuWiki add-on");
    let links = manifest.read_links();
    assert!(links.refused.is_empty(), "every link of the manifest is valid: {:?}", links.refused);
    let got: Vec<(&str, &str, Option<&str>)> = links.accepted.iter().map(|l| (l.place.as_str(), l.label.as_str(), l.section())).collect();
    assert_eq!(got, [("dialog.import", "DokuWiki import…", Some("importer.import")), ("settings.import", "DokuWiki import…", Some("importer.import"))]);
    assert_eq!(links.accepted[0].label_for("de"), "DokuWiki-Import…");
}
