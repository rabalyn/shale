//! Settings → Vault → Address books (PPL-001, EXT-115), driven through the whole window with real clicks and typing: a book of your own has the
//! property of its notes that holds the organisation's user ID, a book of an add-on has none, and the settings keep it.

use crate::app::{Options, SettingsTab, ShaleApp};
use crate::ui_test_support::Headless;
use crate::vault_state::{AddressBook, BookKind};
use eframe::egui::{Event, Key, Modifiers, PointerButton};
use std::path::Path;

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("vault-settings-{tag}"));
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.cursor_blink = false;
        app.open(Path::new("Welcome.md"), false);
        // the add-on has a page whether or not its program lies next to this test binary (a release build of the tests looks only there)
        app.addons_app.offer("zammad", "Zammad");
        app.vdata.settings.address_books = vec![
            AddressBook { name: "Mine".into(), folder: "Kontakte".into(), kind: BookKind::Own, ..Default::default() },
            AddressBook { name: "Zammad contacts".into(), folder: "Zammad-Kontakte".into(), kind: BookKind::Zammad, ..Default::default() },
            AddressBook { name: "Colleagues".into(), folder: "Kollegen".into(), kind: BookKind::Own, id_property: "badge".into() },
        ];
        let mut hl = Headless::new();
        hl.set_size(eframe::egui::Vec2::new(1500.0, 1800.0));
        hl.frames(&mut app, 4);
        app.open_settings(SettingsTab::Vault);
        hl.frames(&mut app, 4);
        W { app, hl, _dir: dir }
    }

    fn count(&mut self, text: &str) -> usize {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().filter(|(t, _)| t == text).count()
    }

    fn type_into(&mut self, old: &str, new: &str) {
        self.hl.frames(&mut self.app, 2);
        let at = self.hl.text.iter().find(|(t, _)| t == old).unwrap_or_else(|| panic!("no {old:?} painted: {:?}", self.hl.text)).1;
        self.hl.click(&mut self.app, at + eframe::egui::vec2(6.0, 6.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
        let all = Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
        self.hl.frame(&mut self.app, vec![all]);
        if new.is_empty() {
            let backspace = Event::Key { key: Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
            self.hl.frame(&mut self.app, vec![backspace]);
        } else {
            self.hl.frame(&mut self.app, vec![Event::Text(new.to_string())]);
        }
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: EXT-115, PPL-001
#[test]
fn ext_115_the_address_books_table_has_the_id_property_of_an_own_book() {
    let mut w = W::new("id-property");
    // one box per book of your own (the first has none yet, the third has one); the book of an add-on has none and says what it is
    assert_eq!(w.count("ID property"), 1, "the empty box of the first own book shows its hint: {:?}", w.hl.text);
    assert_eq!(w.count("badge"), 1, "the box of the third book holds its property");
    assert_eq!(w.count("Zammad"), 2, "the book names its add-on, and the tab of the add-on's page is in the list of tabs: {:?}", w.hl.text);
    // the property is typed into the first book: the settings of the vault hold it with that book, and the other books keep theirs
    w.type_into("ID property", "personalnummer");
    let books = &w.app.vdata.settings.address_books;
    assert_eq!(books.iter().map(|b| b.id_property.as_str()).collect::<Vec<_>>(), ["personalnummer", "", "badge"]);
    assert_eq!(w.count("ID property"), 0);
    // emptied again: the property is gone from the book
    w.type_into("personalnummer", "");
    assert_eq!(w.app.vdata.settings.address_books[0].id_property, "");
    assert_eq!(w.app.vdata.settings.address_books[2].id_property, "badge");
}
