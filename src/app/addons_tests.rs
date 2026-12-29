//! The window and the address-book families of an add-on (EXT-114, EXT-115, ZAM-060, ZAM-065): the first note of a family adds its book to the
//! vault once, the person's rename of the book is where the next note goes, and the contacts are matched with the own address book on the computer
//! that syncs and nowhere else. The add-on is the source of `extension::app::testkit` with the layouts of [`CONTACT_FAMILIES`]; its requests are
//! played through its services, which the window writes on the UI thread as for any add-on.

use super::{Options, ShaleApp};
use crate::addons::layout_note::zammad_fixture::contact_item;
use crate::config::testing::TestConfig;
use crate::extension::app::grant::WriteGrant;
use crate::extension::app::testkit::{waker, with_manifest, Fixture, CONTACT_FAMILIES};
use crate::extension::services::ServiceHandler;
use crate::ui_test_support::Headless;
use crate::vault_state::BookKind;
use serde_json::json;
use shale_source_protocol::framing::{Id, Request};
use shale_source_protocol::{feature, methods};
use std::collections::HashSet;
use test_dir::TestDir;

/// The add-on of the tests (its own id: what a wired add-on registers is kept by id for the whole run, and the tests of a process run side by side).
const ID: &str = "contactsrc";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: TestDir,
    _fixture_dir: TestDir,
    _cfg: TestConfig,
}

/// The window's jobs end before the fields go (DEV-055): a job still running made a folder again after `TestDir` removed it.
impl Drop for W {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.hl.settle(&mut self.app);
        }
    }
}

impl W {
    fn new(tag: &str) -> W {
        let cfg = TestConfig::new(tag);
        let dir = TestDir::new(&format!("addon-books-{tag}"));
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, dir: fixture_dir, .. } = with_manifest(&format!("books-{tag}"), ID, "", CONTACT_FAMILIES);
        app.addons_app = addons;
        app.persist_config = true;
        app.cfg.enabled_addons = vec![ID.to_string()];
        app.addons_app.start(ID, &app.cfg.enabled_addons, &waker()).unwrap();
        app.vdata.settings.addon_grants.insert(ID.to_string(), WriteGrant { folders: vec!["addons".into()] });
        // this computer syncs the add-on in the vault (EXT-105)
        app.addons_app.claim(dir.path(), ID, &crate::git::host_name()).unwrap();
        let mut hl = Headless::new_held();
        hl.frames(&mut app, 4);
        W { app, hl, dir, _fixture_dir: fixture_dir, _cfg: cfg }
    }

    /// The add-on proposes the contact note of user `id` (a `vault/propose` of the family `contact`), and the window writes it.
    fn propose(&mut self, id: u64, name: &str) {
        let services = self.app.addons_app.services_of(ID).expect("the add-on is started");
        let params = json!({"account": "Work", "id": id.to_string(), "family": "contact", "layout": contact_item(id, name, &["max@kunde.example"])});
        let request = Request { id: Id::Number(1), method: methods::VAULT_PROPOSE.into(), params };
        let features: Vec<String> = [feature::VAULT_LAYOUT, feature::VAULT_RETIRE, feature::VAULT_FAMILIES].iter().map(|f| f.to_string()).collect();
        services.handle(&request, &HashSet::from(["Work".to_string()]), &features).unwrap();
        self.hl.settle(&mut self.app);
    }

    fn kinds(&self) -> Vec<BookKind> {
        self.app.vdata.settings.books().iter().map(|b| b.kind).collect()
    }
}

// spec: EXT-114, ZAM-060
#[test]
fn ext_114_the_first_note_of_an_address_book_family_adds_the_book_and_the_window_saves_the_settings() {
    let mut w = W::new("book");
    let own = w.app.vdata.settings.books();
    assert!(own.iter().all(|b| b.kind == BookKind::Own));
    w.hl.settle(&mut w.app);
    assert_eq!(w.app.vdata.settings.books(), own, "no note of the family yet: no book");
    // the first note adds the book, with the family's default name and folder, after the books the vault has
    w.propose(5, "Max Mustermann");
    let books = w.app.vdata.settings.books();
    assert_eq!(books.len(), own.len() + 1, "{books:?}");
    assert_eq!(books[..own.len()], own[..], "the person's own books stay as they were, first");
    let book = books.last().unwrap();
    assert_eq!((book.kind, book.name.as_str(), book.folder.as_str()), (BookKind::Zammad, "Zammad contacts", "Zammad-Kontakte"));
    assert!(w.dir.join("addons/Zammad-Kontakte/2026/12/Max Mustermann.md").is_file(), "below the addons folder, in its month");
    let saved = std::fs::read_to_string(w.dir.join(".shale/settings.json")).unwrap();
    assert!(saved.contains("Zammad-Kontakte") && saved.contains("\"zammad\""), "the settings were saved: {saved}");
}

// spec: ZAM-060, EXT-114
#[test]
fn zam_060_the_sync_adds_the_zammad_contacts_book_to_the_vault_once() {
    let mut w = W::new("once");
    w.propose(5, "Max Mustermann");
    w.propose(6, "Eva Frei");
    w.propose(7, "Hans Meier");
    assert_eq!(w.kinds().iter().filter(|k| **k == BookKind::Zammad).count(), 1, "one book for three notes");
    // a book the person removed is added again, silently, with the next note of the family (owner decision 2026-12-04)
    let at = w.app.vdata.settings.address_books.iter().position(|b| b.kind == BookKind::Zammad).unwrap();
    w.app.vdata.settings.address_books.remove(at);
    assert!(!w.kinds().contains(&BookKind::Zammad));
    w.propose(9, "Lena Support");
    let again = w.app.vdata.settings.books();
    assert_eq!(again.iter().filter(|b| b.kind == BookKind::Zammad).map(|b| b.folder.as_str()).collect::<Vec<_>>(), ["Zammad-Kontakte"]);
    assert!(w.dir.join("addons/Zammad-Kontakte/2026/12/Lena Support.md").is_file());
}

// spec: EXT-114, ZAM-060, ADDON-006
#[test]
fn ext_114_the_folder_of_the_book_is_the_folder_of_the_family_and_a_folder_that_fails_the_check_on_use_writes_nothing() {
    let mut w = W::new("folder");
    w.propose(5, "Max Mustermann");
    let at = w.app.vdata.settings.address_books.iter().position(|b| b.kind == BookKind::Zammad).unwrap();
    // the person renames the folder of the book in Settings → Vault: the next note goes there
    w.app.vdata.settings.address_books[at].folder = "Kunden/Zammad".into();
    w.propose(7, "Hans Meier");
    assert!(w.dir.join("addons/Kunden/Zammad/2026/12/Hans Meier.md").is_file(), "the folder of the book is the folder of the family");
    // a folder that fails stops the writes of the family and names the setting (ADDON-006)
    w.app.vdata.settings.address_books[at].folder = "../outside".into();
    w.propose(8, "Otto Normal");
    assert!(!w.dir.join("outside").exists() && !w.dir.parent().unwrap().join("outside").exists());
    assert!(w.app.toasts.iter().any(|(m, _)| m.contains("was not written") && m.contains("Address book folder")), "{:?}", w.app.toasts);
    assert!(!w.dir.join("addons/Kunden/Zammad/2026/12/Otto Normal.md").exists());
}

// spec: ZAM-065, ZAM-044, EXT-115
#[test]
fn zam_065_a_change_of_an_own_contact_note_matches_again_on_the_computer_that_syncs_and_nowhere_else() {
    let mut w = W::new("rematch");
    w.propose(5, "Max Mustermann");
    let contact = w.dir.join("addons/Zammad-Kontakte/2026/12/Max Mustermann.md");
    let read = || std::fs::read_to_string(&contact).unwrap();
    assert!(!read().contains("own-contact"), "no own note fits the contact");
    // the person writes an own contact note with the address: the window matches again, without a run
    std::fs::create_dir_all(w.dir.join("Adressbuch")).unwrap();
    std::fs::write(w.dir.join("Adressbuch/Max M.md"), "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    // (the change must stay for a second before the window matches, REMATCH_AFTER)
    w.hl.settle_until(&mut w.app, "the contact is matched with the new own note", |_, _| read().contains("own-contact:"));
    assert!(read().contains("own-contact: \"[[Adressbuch/Max M|Max M]]\"\nown-contact-match: email\n"), "{}", read());
    assert_eq!(std::fs::read_to_string(w.dir.join("Adressbuch/Max M.md")).unwrap(), "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n", "the own note is not written");
    // another computer syncs this vault: this one never writes the contact notes
    w.app.addons_app.claim(w.dir.path(), ID, "some-other-computer").unwrap();
    let before = read();
    std::fs::write(w.dir.join("Adressbuch/Max Privat.md"), "max@kunde.example\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.hl.settle(&mut w.app);
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(400));
        w.hl.frames(&mut w.app, 1);
    }
    assert_eq!(read(), before);
}
