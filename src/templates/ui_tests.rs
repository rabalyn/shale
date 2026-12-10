//! Note templates through the whole window with real pointer and key events (TPL-004, TPL-008, TPL-010 to
//! TPL-012, TPL-022 to TPL-024), headless: the menus of the file list and of the note, the questions, the
//! note that is made, the text that is inserted, and the copy of a shipped template. The shipped template
//! is the one the program has in test builds only (`source::TEST_KEY`).

use super::source::TEST_KEY;
use crate::app::{Modal, Options, SettingsTab, ShaleApp};
use crate::ui_test_support::Headless;
use eframe::egui::{vec2, Event, Key, Modifiers, PointerButton, Pos2};
use std::path::{Path, PathBuf};

/// The left edge of the main area (the file list is left of it).
const MAIN_LEFT: f32 = 305.0;
const HOST: &str = "First line\nSecond line\n";

const MEETING: &str =
    "---\ntemplate:\n  name: Meeting\n  folder: Meetings\n  filename: \"{{date:YYYY-MM-DD}} {{title}}\"\ntags: [meeting]\nattendee: {{prompt:Who}}\n---\n# {{title}}\n\nWith {{prompt:Who}} on {{prompt:Day|Monday|Friday}}.\n{{cursor}}\n";
const QUICK: &str = "---\ntemplate:\n  folder: Inbox\n  filename: \"Quick {{date:YYYY}}\"\n---\nquick\n";
const SNIP: &str = "---\ntemplate:\n  kind: insert\n---\n[[{{title}}]] {{cursor}}done\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, files: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("templates-ui-{tag}"));
        for (name, text) in files {
            let file = dir.join(Path::new(name));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        let mut w = W { app, hl: Headless::new(), dir };
        w.settle();
        w
    }

    fn settle(&mut self) {
        self.hl.settle(&mut self.app);
        self.hl.frames(&mut self.app, 3);
        self.hl.settle(&mut self.app);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.hl.frames(&mut self.app, 3);
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.into())]);
        self.hl.frames(&mut self.app, 2);
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == what)
    }

    fn at(&self, what: &str) -> Pos2 {
        let found = self.hl.text.iter().find(|(t, _)| t == what);
        found.map(|(_, p)| *p + vec2(6.0, 6.0)).unwrap_or_else(|| panic!("{what:?} is not painted: {:?}", self.hl.text.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>()))
    }

    fn click_text(&mut self, what: &str) {
        let p = self.at(what);
        self.hl.click(&mut self.app, p, PointerButton::Primary);
    }

    fn right_click_empty(&mut self) {
        let r = self.hl.find_label(&mut self.app, crate::panels::EMPTY_LIST_SPACE);
        self.hl.click(&mut self.app, r.center(), PointerButton::Secondary);
    }

    /// The row of the file list that says `text`.
    fn right_click_row(&mut self, text: &str) {
        let found = self.hl.text.iter().find(|(t, p)| t == text && p.x < MAIN_LEFT);
        let p = found.map(|(_, p)| *p + vec2(6.0, 6.0)).unwrap_or_else(|| panic!("no row {text:?}"));
        self.hl.click(&mut self.app, p, PointerButton::Secondary);
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.join(Path::new(rel))).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    fn host(&self) -> String {
        self.app.notes[Path::new("Host.md")].text.clone()
    }

    fn asking(&self) -> bool {
        matches!(self.app.modal, Some(Modal::TemplateAsk(_)))
    }
}

/// The date `{{date:YYYY-MM-DD}}` gives with the clock pinned at midday UTC of 2026-12-03, and the guard that pins it.
fn pinned() -> (crate::time::PinGuard, String) {
    let secs = crate::time::days_from_civil(2026, 12, 3) * 86_400 + 12 * 3600;
    let s = super::Stamp::from_utc(secs);
    (crate::time::pin_now(secs), format!("{:04}-{:02}-{:02}", s.year, s.month, s.day))
}

// spec: TPL-010, TPL-011, TEX-071
#[test]
fn tpl_010_the_menus_of_the_file_list_have_new_note_from_template_in_groups_and_the_latex_starters_inside() {
    let mut w = W::new("menus", &[("templates/notes/Meeting.md", MEETING), ("templates/notes/Work/Weekly.md", "w\n"), ("templates/notes/Snippet.md", SNIP), ("Folder/Inner.md", "i\n")]);
    w.right_click_empty();
    assert!(w.painted("New note from template"), "{:?}", w.hl.text);
    assert!(!w.painted("New document from a template…") && !w.painted("New document from a template here…"), "the entry moved into the new menu");
    w.click_text("New note from template");
    for want in ["Vault", "Meeting", "Work", "LaTeX", "New LaTeX document…", "Test set", "Hello"] {
        assert!(w.painted(want), "{want}: {:?}", w.hl.text);
    }
    assert!(!w.painted("Snippet"), "a template of kind insert only is not in this menu");
    // the sub-folder of the vault's templates is a sub-menu
    w.click_text("Work");
    assert!(w.painted("Weekly"), "{:?}", w.hl.text);
    // the LaTeX group opens the wizard of TEX-071 at the top of the vault
    w.click_text("New LaTeX document…");
    assert!(matches!(&w.app.modal, Some(Modal::NewTexDocument(wizard)) if wizard.folder.as_os_str().is_empty()), "the wizard is open");
    w.app.modal = None;
    // the folder's menu has it too, for that folder
    w.settle();
    w.right_click_row("Folder");
    w.click_text("New note from template");
    assert!(w.painted("Meeting") && w.painted("LaTeX"), "{:?}", w.hl.text);
    w.click_text("New LaTeX document…");
    assert!(matches!(&w.app.modal, Some(Modal::NewTexDocument(wizard)) if wizard.folder == Path::new("Folder")), "the wizard is open on the folder");
}

// spec: TPL-004, TPL-008, TPL-006
#[test]
fn tpl_008_a_note_is_made_from_the_template_after_its_questions_in_the_folder_it_names() {
    let (_clock, date) = pinned();
    let mut w = W::new("make", &[("templates/notes/Meeting.md", MEETING)]);
    w.app.new_from_template(Path::new(""), "Meeting");
    w.hl.frames(&mut w.app, 3);
    assert!(w.asking() && w.painted("Name"), "the name of the note is asked first: {:?}", w.hl.text);
    w.type_text("Standup");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.painted("Who"), "then the prompts in the order of their first use: {:?}", w.hl.text);
    w.type_text("Ada");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.painted("Day") && w.painted("Monday") && w.painted("Friday"), "a choice lists its choices: {:?}", w.hl.text);
    w.click_text("Friday");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(!w.asking(), "everything is answered");
    w.settle();
    let rel = format!("Meetings/{date} Standup.md");
    let text = w.read(&rel);
    assert_eq!(text, "---\ntags: [meeting]\nattendee: Ada\n---\n# Standup\n\nWith Ada on Friday.\n\n", "the template block is gone and the answers are in");
    // the note is open, with the cursor where {{cursor}} was
    let tab = &w.app.tabbar.tabs[w.app.tabbar.active];
    assert_eq!(tab.view.path(), Some(Path::new(&rel)));
    let doc = &w.app.notes[Path::new(&rel)];
    let at = tab.editor.selection_bytes(w.hl.ctx(), &doc.text);
    assert_eq!(at, doc.text.len() - 1..doc.text.len() - 1, "the cursor is on the line of {{cursor}}");
}

// spec: TPL-004
#[test]
fn tpl_004_escape_makes_no_note_and_no_folder() {
    let mut w = W::new("cancel", &[("templates/notes/Meeting.md", MEETING)]);
    w.app.new_from_template(Path::new(""), "Meeting");
    w.hl.frames(&mut w.app, 3);
    w.type_text("Standup");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.asking());
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none(), "the dialog is closed");
    assert!(!w.dir.join("Meetings").exists(), "nothing was made");
    // a template that is gone says so and asks nothing
    w.app.new_from_template(Path::new(""), "Nothing");
    assert!(w.app.modal.is_none() && w.app.toasts.iter().any(|(t, _)| t.contains("not there")), "{:?}", w.app.toasts);
}

// spec: TPL-008
#[test]
fn tpl_008_the_folder_is_where_it_was_chosen_else_the_templates_own_and_a_name_that_exists_gets_a_number() {
    let (_clock, _) = pinned();
    let mut w = W::new("folder", &[("templates/notes/Quick.md", QUICK), ("Folder/Inner.md", "i\n")]);
    w.app.new_from_template(Path::new(""), "Quick");
    w.app.new_from_template(Path::new("Folder"), "Quick");
    w.app.new_from_template(Path::new(""), "Quick");
    w.settle();
    for rel in ["Inbox/Quick 2026.md", "Folder/Quick 2026.md", "Inbox/Quick 2026 1.md"] {
        assert_eq!(w.read(rel), "quick\n", "{rel}");
    }
    assert!(!w.asking(), "a template with no question makes the note at once");
}

// spec: TPL-012, TPL-006
#[test]
fn tpl_012_insert_template_puts_the_text_at_the_cursor_as_one_undo_step() {
    let mut w = W::new("insert", &[("templates/notes/Snip.md", SNIP), ("Host.md", HOST)]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    let text = w.host();
    let tab = &w.app.tabbar.tabs[w.app.tabbar.active];
    let sel = tab.editor.selection_bytes(w.hl.ctx(), &text);
    // the ⋯ menu of the note, then its Insert template
    let more = w.hl.find_label(&mut w.app, "⋯");
    w.hl.click(&mut w.app, more.center(), PointerButton::Primary);
    assert!(w.painted("Insert template"), "{:?}", w.hl.text);
    w.click_text("Insert template");
    assert!(w.painted("Snip") && w.painted("Hello"), "the insert menu lists the templates of kind insert and new-note: {:?}", w.hl.text);
    w.click_text("Snip");
    w.settle();
    let want = format!("{}[[Host]] done\n{}", &text[..sel.start], &text[sel.end..]);
    assert_eq!(w.host(), want);
    let tab = &w.app.tabbar.tabs[w.app.tabbar.active];
    let cursor = tab.editor.selection_bytes(w.hl.ctx(), &want);
    assert_eq!(cursor, sel.start + "[[Host]] ".len()..sel.start + "[[Host]] ".len(), "the cursor is where {{cursor}} was");
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.host(), HOST, "one Ctrl+Z takes all of it out");
}

// spec: TPL-012
#[test]
fn tpl_012_insert_template_is_off_in_the_reading_view_and_a_template_with_questions_asks_them_first() {
    let ask = "---\ntemplate:\n  kind: insert\n---\n{{prompt:Who}} wrote {{selection}}\n";
    let mut w = W::new("insert-ask", &[("templates/notes/Ask.md", ask), ("Host.md", HOST)]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    w.app.insert_template(Path::new("Host.md"), "Ask");
    w.hl.frames(&mut w.app, 3);
    assert!(w.asking() && w.painted("Who"), "{:?}", w.hl.text);
    w.type_text("Ada");
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    assert!(w.host().contains("Ada wrote \n"), "{:?}", w.host());
    // in a note that is not open for editing nothing is inserted
    w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
    let before = w.host();
    w.app.insert_template(Path::new("Host.md"), "Ask");
    assert!(!w.asking() && w.host() == before && w.app.toasts.iter().any(|(t, _)| t.contains("open for editing")), "{:?}", w.app.toasts);
}

// spec: TPL-022, TPL-023
#[test]
fn tpl_023_editing_a_shipped_template_makes_the_copy_and_restore_original_puts_it_in_the_trash() {
    let mut w = W::new("restore", &[("Host.md", HOST)]);
    let copy = super::copy_rel(TEST_KEY);
    assert!(!w.dir.join(&copy).exists());
    // the shipped template is in the menu, with its edit button and no restore button
    w.right_click_empty();
    w.click_text("New note from template");
    assert!(w.painted("Hello") && w.painted("✎") && !w.painted("↺"), "{:?}", w.hl.text);
    w.click_text("✎");
    w.settle();
    let text = std::fs::read_to_string(w.dir.join(&copy)).unwrap();
    assert!(text.starts_with(&format!("---\ntemplate-origin: {TEST_KEY}\ntemplate-base: ")), "{text}");
    assert_eq!(w.app.tabbar.tabs[w.app.tabbar.active].view.path(), Some(copy.as_path()), "the copy is open");
    // the copy takes the place of the original, and can be restored
    assert_eq!(w.app.template_copy_key(&copy).as_deref(), Some(TEST_KEY));
    w.right_click_empty();
    w.click_text("New note from template");
    assert!(w.painted("Hello") && w.painted("↺"), "{:?}", w.hl.text);
    w.click_text("↺");
    w.settle();
    assert!(!w.dir.join(&copy).exists(), "the copy is gone from the templates");
    assert!(w.app.tabbar.tabs.iter().all(|t| t.view.path() != Some(copy.as_path())), "its tab is closed");
    assert_eq!(w.app.template_copy_key(&copy), None);
    assert!(!w.app.trashed.is_empty(), "it is in the trash and can be put back");
    w.right_click_empty();
    w.click_text("New note from template");
    assert!(w.painted("Hello") && !w.painted("↺"), "the original is offered again: {:?}", w.hl.text);
}

// spec: TPL-024
#[test]
fn tpl_024_a_copy_whose_original_changed_says_so_and_shows_the_changes_and_nothing_changes_without_the_person() {
    let mut w = W::new("newer", &[("Host.md", HOST)]);
    let root = w.dir.to_path_buf();
    let copy: PathBuf = super::edit_path(&root, &super::shipped(), TEST_KEY).unwrap();
    // the copy was made from an older original
    let text = std::fs::read_to_string(root.join(&copy)).unwrap();
    let base = crate::digest::sha256_hex(b"an older original");
    let old: String = text.lines().map(|l| if l.starts_with("template-base:") { format!("template-base: {base}") } else { l.to_string() }).collect::<Vec<_>>().join("\n") + "\n";
    std::fs::write(root.join(&copy), &old).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(&copy, false);
    w.settle();
    assert!(w.painted("A newer original of this template exists. This is your copy; nothing is changed until you choose."), "{:?}", w.hl.text);
    assert_eq!(std::fs::read_to_string(root.join(&copy)).unwrap(), old, "nothing was changed");
    // the changes
    w.click_text("Show changes");
    assert!(matches!(w.app.modal, Some(Modal::TemplateChanges(_))), "the comparison is open");
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none());
    // keep the copy: the line goes and the base is the newer original's
    w.click_text("Keep my copy");
    w.settle();
    assert!(!w.painted("Keep my copy"), "the line is gone: {:?}", w.hl.text);
    assert!(w.app.template_newer(&copy).is_none());
    assert!(w.app.notes[&copy].text.contains(&crate::digest::sha256_hex(super::shipped()[0].text(TEST_KEY).unwrap().as_bytes())), "the base is the original's hash now");
}

// spec: TPL-024, TPL-023
#[test]
fn tpl_024_taking_the_new_original_puts_the_copy_in_the_trash() {
    let mut w = W::new("take", &[("Host.md", HOST)]);
    let root = w.dir.to_path_buf();
    let copy = super::edit_path(&root, &super::shipped(), TEST_KEY).unwrap();
    let text = std::fs::read_to_string(root.join(&copy)).unwrap();
    let old = text.replace(&crate::digest::sha256_hex(super::shipped()[0].text(TEST_KEY).unwrap().as_bytes()), &crate::digest::sha256_hex(b"an older original"));
    std::fs::write(root.join(&copy), old).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(&copy, false);
    w.settle();
    w.click_text("Take the new original");
    w.settle();
    assert!(!root.join(&copy).exists(), "the copy is gone");
    assert!(w.app.template_newer(&copy).is_none());
}

/// The settings file of a vault whose XWiki export is on.
const XWIKI_ON: (&str, &str) = (".shale/settings.json", "{\"version\": 1, \"xwiki\": {\"enabled\": true}}");
const TECHDOC: &str = "xwiki/techdoc";

// spec: TPL-053, TPL-054
#[test]
fn tpl_054_with_the_export_off_the_menu_has_the_hint_that_opens_the_publishing_settings_and_with_it_on_the_five_templates() {
    let mut w = W::new("hint-off", &[("Host.md", HOST)]);
    w.right_click_empty();
    w.click_text("New note from template");
    assert!(w.painted("XWiki templates: set up the XWiki export…") && !w.painted("Enzyklopädie") && !w.painted("Technische Dokumentation"), "{:?}", w.hl.text);
    w.click_text("XWiki templates: set up the XWiki export…");
    w.settle();
    assert!(matches!(&w.app.modal, Some(Modal::Settings { tab: SettingsTab::Publishing, .. })), "Settings → Publishing is open");
    // the XWiki export on: the templates in their group, no hint
    let mut on = W::new("hint-on", &[("Host.md", HOST), XWIKI_ON]);
    on.right_click_empty();
    on.click_text("New note from template");
    for want in ["XWiki", "Enzyklopädie", "Besprechungsprotokoll", "Artikel", "Einfache Seite", "Technische Dokumentation"] {
        assert!(on.painted(want), "{want}: {:?}", on.hl.text);
    }
    assert!(!on.painted("XWiki templates: set up the XWiki export…"), "{:?}", on.hl.text);
}

// spec: TPL-054
#[test]
fn tpl_054_do_not_show_again_keeps_the_hint_away_on_this_computer() {
    let mut w = W::new("hint-dismiss", &[("Host.md", HOST)]);
    // the click on the × of the hint is the action that dismisses it
    assert!(matches!(crate::app::templates::pick_action(super::Pick::DismissHint("xwiki-templates".into()), Path::new("")), crate::app::Action::DismissTemplateHint { id } if id == "xwiki-templates"));
    assert!(matches!(crate::app::templates::pick_action(super::Pick::Hint(super::Opens::XwikiExport), Path::new("")), crate::app::Action::TemplateHint { opens: super::Opens::XwikiExport }));
    w.app.dismiss_template_hint("xwiki-templates");
    w.app.dismiss_template_hint("xwiki-templates");
    assert_eq!(w.app.cfg.dismissed_hints, ["xwiki-templates"], "kept once, in the settings of this computer");
    w.right_click_empty();
    w.click_text("New note from template");
    assert!(w.painted("Test set") && !w.painted("XWiki templates: set up the XWiki export…"), "{:?}", w.hl.text);
}

// spec: TPL-053, TPL-022
#[test]
fn tpl_022_editing_an_xwiki_template_makes_the_persons_copy_which_the_menu_offers_in_its_place_and_makes_the_notes() {
    let mut w = W::new("xwiki-copy", &[("Host.md", HOST), XWIKI_ON]);
    let copy = super::copy_rel(TECHDOC);
    assert!(!w.dir.join(&copy).exists());
    w.app.edit_template(TECHDOC);
    w.settle();
    let text = std::fs::read_to_string(w.dir.join(&copy)).unwrap();
    assert!(text.starts_with(&format!("---\ntemplate-origin: {TECHDOC}\ntemplate-base: ")) && text.contains("xwiki-layout: techdoc"), "{text}");
    assert_eq!(w.app.tabbar.tabs[w.app.tabbar.active].view.path(), Some(copy.as_path()), "the copy is open");
    assert_eq!(w.app.template_copy_key(&copy).as_deref(), Some(TECHDOC));
    // the person changes it and the notes follow the copy
    std::fs::write(
        w.dir.join(&copy),
        format!(
            "{text}
Eigene Zeile
"
        ),
    )
    .unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    let list = super::List::build(&w.dir.to_path_buf(), &super::shipped());
    let entries: Vec<_> = list.entries.iter().filter(|e| e.id == TECHDOC).collect();
    assert_eq!(entries.len(), 1, "the copy takes the place of the original");
    assert_eq!((entries[0].name.as_str(), entries[0].group.as_str(), entries[0].state), ("Technische Dokumentation", "XWiki", super::source::State::Copy { newer: false }));
    assert!(super::resolve(&w.dir.to_path_buf(), &super::shipped(), TECHDOC).unwrap().text.contains("Eigene Zeile"), "a note is made from the copy");
}

// spec: TPL-053, TPL-023
#[test]
fn tpl_023_restore_original_puts_the_copy_of_an_xwiki_template_in_the_trash_and_the_original_is_offered_again() {
    let mut w = W::new("xwiki-restore", &[("Host.md", HOST), XWIKI_ON]);
    let copy = super::copy_rel(TECHDOC);
    w.app.edit_template(TECHDOC);
    w.settle();
    assert!(w.dir.join(&copy).is_file());
    w.app.restore_template(TECHDOC);
    w.settle();
    assert!(!w.dir.join(&copy).exists(), "the copy is gone from the templates");
    assert!(w.app.tabbar.tabs.iter().all(|t| t.view.path() != Some(copy.as_path())), "its tab is closed");
    assert!(!w.app.trashed.is_empty(), "it is in the trash");
    let list = super::List::build(&w.dir.to_path_buf(), &super::shipped());
    assert_eq!(list.entries.iter().find(|e| e.id == TECHDOC).map(|e| e.state), Some(super::source::State::Original));
}

// spec: TPL-053, TPL-024, TPL-025
#[test]
fn tpl_024_a_copy_of_an_xwiki_template_says_a_newer_original_exists_and_is_the_persons_own_when_the_export_is_off() {
    let mut w = W::new("xwiki-newer", &[("Host.md", HOST), XWIKI_ON]);
    let root = w.dir.to_path_buf();
    let copy = super::edit_path(&root, &super::shipped(), TECHDOC).unwrap();
    let original = crate::digest::sha256_hex(super::shipped()[0].text(TECHDOC).unwrap().as_bytes());
    let text = std::fs::read_to_string(root.join(&copy)).unwrap();
    assert!(text.contains(&original));
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(&copy, false);
    w.settle();
    assert!(w.app.template_newer(&copy).is_none(), "made from this original");
    // the shipped original became newer than the copy's base
    let old = text.replace(&original, &crate::digest::sha256_hex(b"an older original"));
    std::fs::write(root.join(&copy), &old).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open(&copy, false);
    w.settle();
    let newer = w.app.template_newer(&copy).expect("a newer original exists");
    assert_eq!((newer.key.as_str(), newer.hash.as_str()), (TECHDOC, original.as_str()));
    assert!(w.painted("A newer original of this template exists. This is your copy; nothing is changed until you choose."), "{:?}", w.hl.text);
    // the export is switched off: the copy is the person's own, with no restore and no newer original (TPL-025)
    std::fs::write(root.join(".shale").join("settings.json"), "{\"version\": 1}").unwrap();
    assert!(w.app.template_newer(&copy).is_none());
    assert_eq!(w.app.template_copy_key(&copy), None);
}
