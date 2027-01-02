//! Note templates through the whole window with real pointer and key events (TPL-004, TPL-008, TPL-010 to
//! TPL-012, TPL-022 to TPL-024), headless: the menus of the file list and of the note, the questions, the
//! note that is made, the text that is inserted, and the copy of a shipped template. The shipped template
//! is the one the program has in test builds only (`source::TEST_KEY`).

use super::source::TEST_KEY;
use crate::app::{Modal, Options, ShaleApp};
use crate::ui_test_support::Headless;
use eframe::egui::{vec2, Event, Key, Modifiers, PointerButton, Pos2};
use std::path::{Path, PathBuf};

/// The left edge of the main area (the file list is left of it).
const MAIN_LEFT: f32 = 305.0;
const HOST: &str = "First line\nSecond line\n";

const MEETING: &str =
    "---\ntemplate:\n  name: Meeting\n  folder: Meetings\n  filename: \"{{date:YYYY-MM-DD}} {{title}}\"\ntags: [meeting]\nattendee: {{prompt:Who}}\n---\n# {{title}}\n\nWith {{prompt:Who}} on {{prompt:Day|Monday|Friday}}.\n{{cursor}}\n";
const QUICK: &str = "---\ntemplate:\n  folder: Inbox\n  filename: \"Quick {{date:YYYY}}\"\n---\nquick\n";
const LINKED: &str = "---\ntemplate:\n  name: Linked\n  folder: Linked\n  filename: Linked\n---\nSee {{prompt:Ref}} today.\n";
const SNIP: &str = "---\ntemplate:\n  kind: insert\n---\n[[{{title}}]] {{cursor}}done\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
    /// The clock of a window with a calendar: six in the morning of the day it was seeded (DEV-130), so what is on now or next, the
    /// group "Today" and the dates of the made notes are the same whatever the time of the run
    _clock: Option<crate::time::PinGuard>,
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
        let mut w = W { app, hl: Headless::new_held(), dir, _clock: None };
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
        self.app.palette.flow.as_ref().is_some_and(|f| f.source == "templates")
    }
}

/// The front matter lines of a note made at the pinned time: its own `created:` and `modified:` (VAULT-070).
fn stamps() -> String {
    let at = crate::note_props::format_timestamp(crate::time::now());
    format!("created: {at}\nmodified: {at}\n")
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
    assert!(!w.asking(), "everything is answered");
    w.settle();
    let rel = format!("Meetings/{date} Standup.md");
    let text = w.read(&rel);
    assert_eq!(text, format!("---\ntags: [meeting]\nattendee: Ada\n{}---\n# Standup\n\nWith Ada on Friday.\n\n", stamps()), "the template block is gone and the answers are in");
    // the note is open, with the cursor where {{cursor}} was
    let tab = &w.app.tabbar.tabs[w.app.tabbar.active];
    assert_eq!(tab.view.path(), Some(Path::new(&rel)));
    let doc = &w.app.notes[Path::new(&rel)];
    let at = tab.editor.selection_bytes(w.hl.ctx(), &doc.text);
    assert_eq!(at, doc.text.len() - 1..doc.text.len() - 1, "the cursor is on the line of {{cursor}}");
}

// spec: TPL-090, TPL-008, CFG-043
#[test]
fn tpl_090_a_template_with_a_filename_makes_the_note_without_the_date_prefix() {
    let _clock = pinned();
    let fixed = "---\ntemplate:\n  folder: Inbox\n  filename: Fixed name\n---\nbody\n";
    let mut w = W::new("own-name", &[("templates/notes/Fixed.md", fixed)]);
    w.app.cfg.date_prefix_new_notes = true;
    w.app.new_from_template(Path::new(""), "Fixed");
    w.settle();
    assert!(!w.asking(), "a template that does not use the title asks nothing");
    assert_eq!(w.read("Inbox/Fixed name.md"), format!("---\n{}---\nbody\n", stamps()));
    let names: Vec<String> = std::fs::read_dir(w.dir.join(Path::new("Inbox"))).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["Fixed name.md"], "no note with the date prefix");
}

// spec: TPL-090, TPL-008, CFG-043
#[test]
fn tpl_090_a_template_without_a_filename_gets_the_date_prefix() {
    let _clock = pinned();
    let plain = "---\ntemplate:\n  folder: Inbox\n---\n# {{title}}\n";
    let mut w = W::new("no-own-name", &[("templates/notes/Plain.md", plain)]);
    w.app.cfg.date_prefix_new_notes = true;
    w.app.new_from_template(Path::new(""), "Plain");
    w.hl.frames(&mut w.app, 3);
    assert!(w.asking() && w.painted("Name"), "{:?}", w.hl.text);
    w.type_text("Idea");
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    let rel = PathBuf::from("Inbox").join(format!("{}Idea.md", crate::vault::date_prefix_today()));
    assert!(w.dir.join(&rel).exists(), "the vault's prefix rule applies: {:?}", std::fs::read_dir(w.dir.join(Path::new("Inbox"))).map(|d| d.map(|e| e.unwrap().file_name()).collect::<Vec<_>>()));
}

const SHORT: &str = "---\ntemplate:\n  name: Short\n  folder: Short\n  filename: Short\n---\n# Short\n\n{{cursor}}\n";
const LONG: &str = "---\ntemplate:\n  name: Long\n  folder: Long\n  filename: Long\ntags: [meeting, weekly]\nstatus: draft\nowner: somebody\n---\n# Long heading of the note\n\n## Agenda\n\n{{cursor}}\n\n## Notes\n";

// spec: TPL-091, TPL-001
#[test]
fn tpl_091_a_note_from_a_template_has_its_cursor_at_the_cursor_place_after_another_templated_note_was_edited() {
    let mut w = W::new("cursor-after", &[("templates/notes/Short.md", SHORT), ("templates/notes/Long.md", LONG)]);
    // 1. a note from a template, typed in: the editor of the tab remembers a selection (a few chars into the note)
    w.app.new_from_template(Path::new(""), "Short");
    w.settle();
    w.type_text("first\nsecond");
    assert!(w.app.notes[Path::new("Short/Short.md")].text.contains("first\nsecond"), "the first note was typed in");
    // 2. the tab shows another view; the editor is not shown, so it has no keyboard
    w.app.show_view(crate::app::View::graph(), false);
    w.settle();
    // 3. a note from a second template whose front matter is longer than the place the first note left: the old offset would be in it
    w.app.new_from_template(Path::new(""), "Long");
    w.settle();
    // 4. typing goes to the line of {{cursor}}, under Agenda
    w.type_text("XYZ");
    let text = w.app.notes[Path::new("Long/Long.md")].text.clone();
    assert!(text.contains("## Agenda\n\nXYZ\n"), "the text is at {{cursor}}: {text:?}");
    assert_eq!(text.matches("XYZ").count(), 1, "{text:?}");
}

// spec: VAULT-070, TPL-091
#[test]
fn vault_070_a_note_from_a_template_has_its_created_at_once_and_keeps_it_through_undo() {
    let (_clock, _) = pinned();
    let dated = "---\ntemplate:\n  folder: Dated\n  filename: Dated\ncreated: 2001-01-01 10:00\ntitle: {{cursor}}\n---\nbody\n";
    let empty = "---\ntemplate:\n  folder: Empty\n  filename: Empty\n---\n";
    let mut w = W::new("created", &[("templates/notes/Dated.md", dated), ("templates/notes/Empty.md", empty)]);
    w.app.new_from_template(Path::new(""), "Dated");
    w.settle();
    let made = format!("---\ntitle: \n{}---\nbody\n", stamps());
    assert_eq!(w.read("Dated/Dated.md"), made, "its own created:, not the one of the template");
    assert_eq!(w.read("templates/notes/Dated.md"), dated, "the template is as it was");
    w.type_text("Plan");
    let typed = w.app.notes[Path::new("Dated/Dated.md")].text.clone();
    assert!(typed.starts_with("---\ntitle: Plan\n"), "the cursor is where {{{{cursor}}}} was: {typed:?}");
    w.key(Key::Z, Modifiers::COMMAND);
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.app.notes[Path::new("Dated/Dated.md")].text, made, "Undo takes the typing back, not the date");
    // a note with no text has no block
    w.app.new_from_template(Path::new(""), "Empty");
    w.settle();
    assert_eq!(w.read("Empty/Empty.md"), "");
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
        assert_eq!(w.read(rel), format!("---\n{}---\nquick\n", stamps()), "{rel}");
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

// spec: TPL-023, DATA-026
#[test]
fn data_026_a_copy_of_a_shipped_template_that_another_program_saved_with_a_byte_order_mark_is_still_a_copy_of_it() {
    let w = W::new("restore-mark", &[("Host.md", HOST)]);
    let root = w.dir.to_path_buf();
    let copy: PathBuf = super::edit_path(Some(crate::git::TreeGuard::shared_test()), &root, &super::shipped(), TEST_KEY).unwrap();
    assert_eq!(w.app.template_copy_key(&copy).as_deref(), Some(TEST_KEY));
    let text = std::fs::read_to_string(root.join(&copy)).unwrap();
    std::fs::write(root.join(&copy), format!("\u{feff}{text}")).unwrap();
    // the break: in `template_copy_key` read the file with `fsutil::read_to_string` instead of `read_note_file`: the front matter is not at the start of the text and the copy is not known any more
    assert_eq!(w.app.template_copy_key(&copy).as_deref(), Some(TEST_KEY));
}

// spec: TPL-024
#[test]
fn tpl_024_a_copy_whose_original_changed_says_so_and_shows_the_changes_and_nothing_changes_without_the_person() {
    let mut w = W::new("newer", &[("Host.md", HOST)]);
    let root = w.dir.to_path_buf();
    let copy: PathBuf = super::edit_path(Some(crate::git::TreeGuard::shared_test()), &root, &super::shipped(), TEST_KEY).unwrap();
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
    let copy = super::edit_path(Some(crate::git::TreeGuard::shared_test()), &root, &super::shipped(), TEST_KEY).unwrap();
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

// spec: TPL-004, TPL-007, EDIT-001
#[test]
fn tpl_004_a_text_question_completes_double_brackets_and_the_answer_lands_as_typed() {
    let mut w = W::new("complete", &[("templates/notes/Linked.md", LINKED), ("People/John Doe.md", "j\n")]);
    w.app.new_from_template(Path::new(""), "Linked");
    w.hl.frames(&mut w.app, 3);
    assert!(w.asking() && w.painted("Ref"), "{:?}", w.hl.text);
    w.type_text("[[Joh");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.asking(), "Enter picked the suggestion and did not answer yet");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(!w.asking(), "the next Enter answers");
    w.settle();
    assert_eq!(crate::note_props::without_new_dates(&w.read("Linked/Linked.md")), "See [[John Doe]] today.\n", "the link is in the body as typed");
}

// spec: TPL-004
#[test]
fn tpl_004_esc_with_a_list_open_closes_only_the_list_and_the_next_esc_cancels_the_questions() {
    let mut w = W::new("complete-esc", &[("templates/notes/Linked.md", LINKED), ("People/John Doe.md", "j\n")]);
    w.app.new_from_template(Path::new(""), "Linked");
    w.hl.frames(&mut w.app, 3);
    w.type_text("[[Joh");
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.asking(), "the first Esc closes the list only");
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none() && !w.dir.join("Linked").exists(), "the next Esc cancels and makes nothing");
}

const ATTENDEES: &str = "---\ntemplate:\n  name: Attendees\n  folder: Meetings\n  filename: Meeting\n---\n## Attendees\n\n- {{people:Who}}\n\nEnd\n";
const ADA: &str = "Adressbuch/Ada Lovelace.md"; // the folder is `import::people::DEFAULT_DIR`
const BOB: &str = "Adressbuch/Bob Stone.md";

/// A window with the template `Attendees` and two people in the address book, the question for people asked.
fn asking_who(tag: &str) -> W {
    let mut w = W::new(tag, &[("templates/notes/Attendees.md", ATTENDEES), (ADA, "a\n"), (BOB, "b\n")]);
    w.app.new_from_template(Path::new(""), "Attendees");
    w.hl.frames(&mut w.app, 3);
    assert!(w.asking() && w.painted("Who") && w.painted("Ada Lovelace") && w.painted("Bob Stone"), "{:?}", w.hl.text);
    w
}

// spec: TPL-089
#[test]
fn tpl_089_esc_makes_no_note() {
    let mut w = asking_who("people-esc");
    w.type_text("ada");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.asking(), "it asks again");
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none() && !w.asking(), "the box is closed");
    assert!(!w.dir.join("Meetings").exists(), "nothing was made");
}

// spec: TPL-067
#[test]
fn tpl_067_a_picked_person_is_a_link_in_the_link_setting_and_a_typed_name_is_plain_text() {
    let mut w = asking_who("people-link");
    w.type_text("ada");
    w.key(Key::Enter, Modifiers::NONE);
    w.type_text("[[Zed]] Nobody");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.asking(), "it asks until the field is empty");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(!w.asking());
    w.settle();
    assert_eq!(crate::note_props::without_new_dates(&w.read("Meetings/Meeting.md")), "## Attendees\n\n- [[Ada Lovelace]]\n- \\[\\[Zed\\]\\] Nobody\n\nEnd\n", "a person note is a link, a name with none is text that makes no link");
}

// spec: TPL-067
#[test]
fn tpl_067_a_person_picked_once_is_not_offered_again() {
    let mut w = asking_who("people-once");
    w.type_text("ada");
    w.key(Key::Enter, Modifiers::NONE);
    // the sidebar, the tab and the title of the open person note say "Ada Lovelace" too: the box's own list is the one to ask
    let listed = w.app.palette.open.as_ref().and_then(|o| o.step.as_ref()).map(|s| s.lines_for_test(""));
    assert!(w.asking() && listed.as_deref() == Some(&["Bob Stone".to_string()][..]), "{listed:?}");
    // typing the name of the one picked does not pick it twice
    w.type_text("Ada Lovelace");
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    assert_eq!(crate::note_props::without_new_dates(&w.read("Meetings/Meeting.md")), "## Attendees\n\n- [[Ada Lovelace]]\n\nEnd\n");
}

// spec: TPL-068
#[test]
fn tpl_068_nobody_picked_leaves_the_prefix_line_out_of_the_made_note() {
    let mut w = asking_who("people-nobody");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(!w.asking());
    w.settle();
    assert_eq!(crate::note_props::without_new_dates(&w.read("Meetings/Meeting.md")), "## Attendees\n\n\nEnd\n");
}

// spec: TPL-069
#[test]
fn tpl_069_a_note_made_with_people_is_a_backlink_of_each_picked_person() {
    let mut w = asking_who("people-backlinks");
    for name in ["ada", "bob"] {
        w.type_text(name);
        w.key(Key::Enter, Modifiers::NONE);
    }
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    let vault = w.app.vault.as_ref().unwrap();
    for person in ["Ada Lovelace.md", "Bob Stone.md"] {
        let from: Vec<PathBuf> = vault.backlinks(&Path::new(crate::import::people::DEFAULT_DIR).join(person)).into_iter().map(|(p, _)| p).collect();
        assert_eq!(from, [PathBuf::from("Meetings").join("Meeting.md")], "{person}");
    }
}

const FRONT_HOST: &str = "---\nstatus: open\ntags: [a]\ncreated: 2026-01-01\n---\nFirst line\nSecond line\n";
const MERGE: &str = "---\ntemplate:\n  kind: insert\nstatus: done\ntags: [b]\nowner: Ada\ncreated: 2026-12-12\n---\n[[{{title}}]] done\n";

impl W {
    /// Open `Host.md` with `FRONT_HOST` and start the insert of the template `Merge` into it.
    fn merge_started(tag: &str) -> W {
        let mut w = W::new(tag, &[("templates/notes/Merge.md", MERGE), ("Host.md", FRONT_HOST)]);
        w.app.open(Path::new("Host.md"), false);
        w.settle();
        w.app.insert_template(Path::new("Host.md"), "Merge");
        w.hl.frames(&mut w.app, 3);
        w
    }

    fn merging(&self) -> bool {
        self.app.palette.flow.as_ref().is_some_and(|f| f.source == "template-merge")
    }

    /// Is a question of "Update from event" (TPL-086, TPL-088) asked?
    fn updating(&self) -> bool {
        self.app.palette.flow.as_ref().is_some_and(|f| f.source == "event-update")
    }

    /// Is `part` in a text on the screen?
    fn painted_part(&self, part: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(part))
    }
}

// spec: TPL-078
#[test]
fn tpl_078_each_differing_key_is_one_step_with_the_choices_in_order_and_keep_as_the_default() {
    let mut w = W::merge_started("merge-steps");
    assert!(w.merging(), "{:?}", w.hl.text);
    assert!(w.painted("status: keep open or use done?"), "{:?}", w.hl.text);
    assert!(w.painted_part("Insert \"Merge\" · key 1 of 2 that differ"), "{:?}", w.hl.text);
    assert!(w.painted_part("Added: owner · Kept: created (2026-01-01)"), "{:?}", w.hl.text);
    let ys: Vec<f32> = ["Keep open", "Overwrite with done", "Keep all the rest", "Overwrite all the rest"].iter().map(|t| w.hl.text.iter().find(|(x, _)| x == t).unwrap_or_else(|| panic!("{t}: {:?}", w.hl.text)).1.y).collect();
    assert!(ys.windows(2).all(|p| p[0] < p[1]), "the choices are listed in this order: {ys:?}");
    assert!(!w.painted("Add the new entries of done"), "Add is for a list");
    // Enter is the first choice, Keep; then the list key, which has Add
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.merging() && w.painted("tags: keep [a] or use [b]?") && w.painted_part("key 2 of 2 that differ"), "{:?}", w.hl.text);
    assert!(w.painted("Add the new entries of [b]"), "{:?}", w.hl.text);
    assert_eq!(w.host(), FRONT_HOST, "nothing is written before the last answer");
    w.click_text("Add the new entries of [b]");
    w.settle();
    assert!(!w.merging());
    let want = "---\nstatus: open\ntags: [a, b]\ncreated: 2026-01-01\nowner: Ada\n---\n";
    assert!(w.host().starts_with(want) && w.host().contains("[[Host]] done"), "{:?}", w.host());
}

// spec: TPL-114
#[test]
fn tpl_114_insert_template_does_not_ask_about_a_list_the_note_holds() {
    // the break: take `held_lists_are_same` out of `insert_expanded`
    let host = "---\nstatus: open\ntags: [B, c]\n---\nx\n";
    let mut w = W::new("merge-held", &[("templates/notes/Merge.md", MERGE), ("Host.md", host)]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    w.app.insert_template(Path::new("Host.md"), "Merge");
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("status: keep open or use done?") && w.painted_part("key 1 of 1 that differ"), "{:?}", w.hl.text);
    assert!(w.painted_part("Same: tags"), "{:?}", w.hl.text);
}

// spec: TPL-078
#[test]
fn tpl_078_keep_all_the_rest_and_overwrite_all_the_rest_finish_at_once() {
    let mut w = W::merge_started("merge-rest-overwrite");
    w.click_text("Overwrite all the rest");
    w.settle();
    assert!(!w.merging() && w.app.modal.is_none());
    assert!(w.host().starts_with("---\nstatus: done\ntags: [b]\ncreated: 2026-01-01\nowner: Ada\n---\n"), "the list is overwritten as a whole, created stays: {:?}", w.host());
    let mut w = W::merge_started("merge-rest-keep");
    w.click_text("Keep all the rest");
    w.settle();
    assert!(!w.merging());
    assert!(w.host().starts_with("---\nstatus: open\ntags: [a]\ncreated: 2026-01-01\nowner: Ada\n---\n"), "only the missing key is added: {:?}", w.host());
    assert!(w.host().contains("[[Host]] done"), "the body is inserted too");
}

// spec: TPL-080
#[test]
fn tpl_080_esc_writes_nothing() {
    let mut w = W::merge_started("merge-esc");
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.merging() && w.app.modal.is_none());
    assert_eq!(w.host(), FRONT_HOST, "no front matter and no body");
    // Esc in the second question drops the first answer too
    let mut w = W::merge_started("merge-esc-second");
    w.click_text("Overwrite with done");
    assert!(w.merging() && w.painted("tags: keep [a] or use [b]?"), "{:?}", w.hl.text);
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!w.merging());
    assert_eq!(w.host(), FRONT_HOST);
}

// spec: TPL-080
#[test]
fn tpl_080_one_undo_step_undoes_the_body_and_the_front_matter() {
    let mut w = W::merge_started("merge-undo");
    w.click_text("Overwrite all the rest");
    w.settle();
    assert_ne!(w.host(), FRONT_HOST);
    assert!(w.host().contains("status: done") && w.host().contains("owner: Ada") && w.host().contains("[[Host]] done"), "{:?}", w.host());
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.host(), FRONT_HOST, "one Ctrl+Z takes the front matter and the body out");
}

// ---- the calendar event of a template (TPL-081 to TPL-086, PAL-042, #1215)

const EVENT_NOTE: &str = "---\ntemplate:\n  name: Event note\n  folder: Meetings\n  filename: \"{{event:date}} {{event:title}}\"\nroom: {{event:location}}\n---\n# {{event:title}}\n\n## Attendees\n\n- {{event:attendees}}\n";
const JANE: &str = "Adressbuch/Jane Doe.md";
const TWO_PEOPLE: &str = "ATTENDEE;CN=\"Jane Doe\";PARTSTAT=ACCEPTED:mailto:Jane@Example.com\r\nATTENDEE;CN=Bob;PARTSTAT=DECLINED:mailto:bob@example.com\r\n";

/// The `.ics` time of `hour` o'clock local time today.
fn ics_at(hour: i64) -> String {
    let utc = crate::time::local_to_utc(crate::time::today(), hour * 3600);
    let (days, secs) = (utc.div_euclid(86_400), utc.rem_euclid(86_400));
    let (y, m, d) = crate::time::civil_from_days(days);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// The VEVENT of the event `uid` titled `title` at `hour`, with the lines `extra` before its end.
fn vevent(uid: &str, title: &str, hour: i64, extra: &str) -> String {
    format!("BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:{}\r\nDTEND:{}\r\nSUMMARY:{title}\r\n{extra}END:VEVENT\r\n", ics_at(hour), ics_at(hour + 1))
}

impl W {
    /// Give the window a CalDAV calendar (nothing is loaded from a server) that holds the events `text`.
    fn seed_calendar(&mut self, text: &str) {
        // no load of the calendar starts a job: the timer's first load is only counted, so nothing finishes in the middle of a test (DEV-130)
        self.app.calendar.fake_sync = true;
        if self._clock.is_none() {
            self._clock = Some(crate::time::pin_now(crate::time::local_to_utc(crate::time::today(), 6 * 3600)));
        }
        use crate::calendar::store::{CalendarSource, SourceKind};
        let kind = SourceKind::Caldav { url: "https://dav.example.com/cal/".into(), username: "me@example.com".into(), password: Default::default() };
        self.app.calendar.sources = vec![CalendarSource { id: "work".into(), name: "Work".into(), color: "#5c9cff".into(), enabled: true, sync_minutes: 15, kind }];
        self.app.calendar.events.insert("work".into(), crate::calendar::ics::parse_ics(&format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{text}END:VCALENDAR\r\n")));
        self.app.calendar.generation += 1;
    }

    /// A window with the template `Event note`, a person in the address book and the calendar `events`; the question for the event is asked.
    fn event_window(tag: &str, events: &str) -> W {
        let mut w = W::new(tag, &[("templates/notes/Event note.md", EVENT_NOTE), (JANE, "jane@example.com\n")]);
        w.seed_calendar(events);
        w.app.new_from_template(Path::new(""), "Event note");
        w.hl.frames(&mut w.app, 3);
        w
    }
}

/// The path of the note that the template makes from the event "Standup" today.
fn standup_note() -> PathBuf {
    PathBuf::from("Meetings").join(format!("{} Standup.md", crate::palette::event::date_text(crate::time::today())))
}

// spec: TPL-081, TPL-082
#[test]
fn tpl_081_the_event_step_asks_once_and_the_answer_fills_the_note() {
    // the step lists what is on now or next first (PAL-042): the window's clock is six in the morning (`seed_calendar`), so that is the
    // first of the two, whatever the time of the run
    let events = format!("{}{}", vevent("standup@x", "Standup", 9, &format!("LOCATION:Room 4\r\n{TWO_PEOPLE}")), vevent("late@x", "Late", 17, ""));
    let mut w = W::event_window("event-fill", &events);
    assert!(w.asking() && w.painted("Event") && w.painted("09:00 · Standup") && w.painted("17:00 · Late"), "{:?}", w.hl.text);
    assert!(w.painted("Planner…") && w.painted("No event"), "{:?}", w.hl.text);
    w.key(Key::Enter, Modifiers::NONE);
    assert!(!w.asking(), "one placeholder family asks one question");
    w.settle();
    let text = w.read(&standup_note().to_string_lossy());
    assert!(text.contains("room: Room 4\n") && text.contains("# Standup\n"), "{text}");
    assert!(text.contains("event: standup@x\n"), "TPL-083: the note knows its event: {text}");
    assert!(text.contains("- [[Jane Doe]] (accepted)\n- Bob (declined)\n"), "TPL-082: a known address is a link, the reply follows: {text}");
}

// spec: TPL-081
#[test]
fn tpl_081_no_event_makes_the_note_with_the_date_and_the_word_meeting_and_no_event_key() {
    let mut w = W::event_window("event-none", &vevent("standup@x", "Standup", 9, ""));
    w.click_text("No event");
    assert!(!w.asking());
    w.settle();
    let name = PathBuf::from("Meetings").join(format!("{} Meeting.md", crate::palette::event::date_text(crate::time::today())));
    let text = w.read(&name.to_string_lossy());
    assert!(!text.contains("event"), "TPL-083: no event key without an event: {text}");
}

// spec: PAL-042
#[test]
fn pal_042_a_declined_event_is_not_in_the_step_and_esc_cancels_the_whole_flow() {
    let events = format!("{}{}", vevent("no@x", "Skipped", 9, "ATTENDEE;PARTSTAT=DECLINED:mailto:me@example.com\r\n"), vevent("yes@x", "Kept", 10, ""));
    let mut w = W::event_window("event-declined", &events);
    assert!(w.painted("10:00 · Kept") && !w.painted("09:00 · Skipped"), "{:?}", w.hl.text);
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.asking() && !w.dir.join("Meetings").exists(), "Esc cancels the whole flow");
}

// spec: PAL-042, PAL-043
#[test]
fn pal_042_tab_opens_the_planner_and_esc_goes_back_to_the_step() {
    let mut w = W::event_window("event-planner", &vevent("standup@x", "Standup", 9, ""));
    w.key(Key::Tab, Modifiers::NONE);
    for want in ["Day", "Week", "Month"] {
        assert!(w.painted(want), "{want}: {:?}", w.hl.text);
    }
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.asking() && w.painted("09:00 · Standup") && !w.painted("Month"), "back in the step: {:?}", w.hl.text);
    w.key(Key::Tab, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    assert!(!w.asking(), "Enter in the planner picks the selected event");
    w.settle();
    assert!(w.dir.join(Path::new("Meetings")).exists());
}

/// A note made from the event "Standup" (room "Room 4") and open for editing, and the calendar after the event moved to "Room 5" with a new stamp.
fn updated_note(tag: &str) -> (W, PathBuf) {
    let mut w = W::event_window(tag, &vevent("standup@x", "Standup", 9, "LOCATION:Room 4\r\nSEQUENCE:1\r\nLAST-MODIFIED:20261201T080000Z\r\n"));
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    w.seed_calendar(&vevent("standup@x", "Standup", 9, "LOCATION:Room 5\r\nSEQUENCE:2\r\nLAST-MODIFIED:20261205T080000Z\r\n"));
    (w, standup_note())
}

// spec: TPL-086
#[test]
fn tpl_086_update_from_event_asks_per_changed_key_and_changes_nothing_by_itself() {
    let (mut w, rel) = updated_note("event-update");
    let before = w.app.notes[&rel].text.clone();
    w.app.update_from_event(&rel);
    w.hl.frames(&mut w.app, 3);
    assert!(w.updating() && w.painted("room: keep Room 4 or use Room 5?"), "{:?}", w.hl.text);
    assert_eq!(w.app.notes[&rel].text, before, "nothing is written before the answer");
    w.click_text("Overwrite with Room 5");
    w.settle();
    let text = w.app.notes[&rel].text.clone();
    assert!(text.contains("room: Room 5\n"), "{text}");
    assert!(text.contains("20261205T080000Z"), "the stamp is refreshed: {text}");
    // the same stamp again: there is nothing to ask
    w.app.update_from_event(&rel);
    w.hl.frames(&mut w.app, 3);
    assert!(!w.updating(), "no change, no question");
}

// spec: TPL-086
#[test]
fn tpl_086_the_entry_is_offered_only_for_a_note_with_an_event_key() {
    let (w, rel) = updated_note("event-entry");
    assert!(w.app.note_event_key(&rel).is_some());
    let mut w = W::new("event-entry-plain", &[("Host.md", HOST)]);
    assert!(w.app.note_event_key(Path::new("Host.md")).is_none());
    w.app.update_from_event(Path::new("Host.md"));
    assert!(!w.updating(), "a note without `event:` asks nothing");
}

// spec: TPL-086
#[test]
fn tpl_086_one_undo_step_removes_the_update() {
    let (mut w, rel) = updated_note("event-undo");
    let before = w.app.notes[&rel].text.clone();
    w.app.update_from_event(&rel);
    w.hl.frames(&mut w.app, 3);
    w.click_text("Overwrite with Room 5");
    w.settle();
    assert_ne!(w.app.notes[&rel].text, before);
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.app.notes[&rel].text, before, "one Ctrl+Z takes the whole update out");
}

/// An all-day VEVENT of today (its place among the lines does not depend on the time of day).
fn all_day(uid: &str, title: &str) -> String {
    let (y, m, d) = crate::time::civil_from_days(crate::time::today());
    format!("BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART;VALUE=DATE:{y:04}{m:02}{d:02}\r\nSUMMARY:{title}\r\nEND:VEVENT\r\n")
}

// spec: TPL-084, PAL-042
#[test]
fn tpl_084_a_finished_refresh_updates_the_open_step_and_keeps_the_selection_on_the_same_event() {
    let mut w = W::event_window("event-refresh", &format!("{}{}", all_day("a@x", "Alpha"), all_day("b@x", "Bravo")));
    // the calendar was loaded long ago: the step says so and offers Refresh
    w.app.calendar.loaded.insert("work".into(), crate::time::now() - 7200);
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted_part("as of") && w.painted("Refresh the calendars"), "{:?}", w.hl.text);
    // Refresh (the fifth line): the box stays open and the load starts
    for _ in 0..4 {
        w.key(Key::ArrowDown, Modifiers::NONE);
    }
    let before = w.app.calendar.sync_calls;
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.asking_event(), "the box stays open: {:?}", w.hl.text);
    assert_eq!(w.app.calendar.sync_calls, before + 1, "Refresh started the load of the calendar once; no job runs in the test");
    // while it loads the person moves to Bravo
    for _ in 0..3 {
        w.key(Key::ArrowUp, Modifiers::NONE);
    }
    // the load is done: a new event, a new time of loading
    w.seed_calendar(&format!("{}{}{}", all_day("0new@x", "Newcomer"), all_day("a@x", "Alpha"), all_day("b@x", "Bravo")));
    w.app.calendar.loaded.insert("work".into(), crate::time::now());
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("all day · Newcomer"), "the open list shows the new event: {:?}", w.hl.text);
    assert!(!w.painted_part("as of") && !w.painted("Refresh the calendars"), "the \"as of\" line is gone: {:?}", w.hl.text);
    w.key(Key::Enter, Modifiers::NONE);
    assert!(!w.asking());
    w.settle();
    let made = PathBuf::from("Meetings").join(format!("{} Bravo.md", crate::palette::event::date_text(crate::time::today())));
    let listed = |dir: &Path| std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>()).unwrap_or_default();
    assert!(w.dir.join(&made).exists(), "the selection stayed on Bravo while the new event came in before it: {made:?} not in {:?}", listed(&w.dir.join("Meetings")));
}

impl W {
    fn asking_event(&self) -> bool {
        self.asking() && self.painted_part("Event")
    }
}

// ---- the people of "Update from event" (TPL-088, #1215)

const PEOPLE_NOTE: &str = "---\ntemplate:\n  name: People note\n  folder: Meetings\n  filename: \"{{event:date}} {{event:title}}\"\n---\n## Attendees\n\n- {{event:attendees}}\n- Hand written\n\n## Notes\n";
const CARL: &str = "Adressbuch/Carl Jones.md";

/// The attendee lines of the event "Standup" when the note is made: Jane accepted, Bob declined.
const FIRST_PEOPLE: &str = "SEQUENCE:1\r\nLAST-MODIFIED:20261201T080000Z\r\nATTENDEE;CN=\"Jane Doe\";PARTSTAT=ACCEPTED:mailto:jane@example.com\r\nATTENDEE;CN=Bob;PARTSTAT=DECLINED:mailto:bob@example.com\r\n";
/// And later: Jane declined, Bob is not invited any more, Carl is.
const LATER_PEOPLE: &str = "SEQUENCE:2\r\nLAST-MODIFIED:20261205T080000Z\r\nATTENDEE;CN=\"Jane Doe\";PARTSTAT=DECLINED:mailto:jane@example.com\r\nATTENDEE;CN=\"Carl Jones\";PARTSTAT=ACCEPTED:mailto:carl@example.com\r\n";

/// A window with a note made from the event "Standup" (open for editing) and the calendar after the event changed to `LATER_PEOPLE`.
fn people_updated(tag: &str) -> (W, PathBuf) {
    let mut w = W::new(tag, &[("templates/notes/People note.md", PEOPLE_NOTE), (JANE, "jane@example.com\n"), (CARL, "carl@example.com\n")]);
    w.seed_calendar(&vevent("standup@x", "Standup", 9, FIRST_PEOPLE));
    w.app.new_from_template(Path::new(""), "People note");
    w.hl.frames(&mut w.app, 3);
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    w.seed_calendar(&vevent("standup@x", "Standup", 9, LATER_PEOPLE));
    // the load writes Jane's new reply at once (TPL-097); "Update from event" asks about the rest
    w.settle();
    (w, standup_note())
}

// spec: TPL-088
#[test]
fn tpl_088_a_person_added_is_a_link_with_the_status_and_a_person_dropped_is_struck_through_and_the_hand_written_line_stays() {
    let (mut w, rel) = people_updated("people-update");
    let first = w.app.notes[&rel].text.clone();
    assert!(first.contains("- [[Jane Doe]] (declined)\n- Bob (declined)\n- Hand written\n"), "{first}");
    w.app.update_from_event(&rel);
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("Carl Jones is invited now: add them to the attendees?") && w.painted_part("person 1 of 2"), "{:?}", w.hl.text);
    assert_eq!(w.app.notes[&rel].text, first, "nothing is written before the last answer");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.painted("Bob is not invited any more: what about their line?") && w.painted_part("person 2 of 2"), "{:?}", w.hl.text);
    assert_eq!(w.app.notes[&rel].text, first, "still nothing");
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    let text = w.app.notes[&rel].text.clone();
    assert!(
        text.contains("- [[Jane Doe]] (declined)\n- ~~Bob (declined)~~ (removed from the event)\n- Hand written\n- [[Carl Jones]] (accepted)\n"),
        "the reply of Jane is updated without a question, Bob is struck through, Carl is added at the end of the list: {text}"
    );
    assert!(text.contains("20261205T080000Z"), "the stamp is refreshed: {text}");
    let keys: Vec<String> = crate::templates::event::read_snapshot(&text).people.into_iter().map(|p| p.key).collect();
    assert_eq!(keys, ["jane@example.com", "carl@example.com"], "the snapshot is refreshed");
}

// spec: TPL-088
#[test]
fn tpl_088_skip_and_remove_the_line_are_choices() {
    let (mut w, rel) = people_updated("people-remove");
    w.app.update_from_event(&rel);
    w.hl.frames(&mut w.app, 3);
    w.click_text("Skip");
    w.click_text("Remove the line");
    w.settle();
    let text = w.app.notes[&rel].text.clone();
    // the snapshot in the front matter names everybody the event has now, the skipped Carl too (TPL-088): the lines are the body
    let body = &text[crate::markdown::front_matter_head(&text).len()..];
    assert!(body.contains("- [[Jane Doe]] (declined)\n- Hand written\n") && !body.contains("Bob") && !body.contains("Carl"), "{text}");
}

// spec: TPL-088
#[test]
fn tpl_088_esc_in_a_question_about_a_person_writes_nothing() {
    let (mut w, rel) = people_updated("people-esc");
    let before = w.app.notes[&rel].text.clone();
    w.app.update_from_event(&rel);
    w.hl.frames(&mut w.app, 3);
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!w.updating() && w.app.modal.is_none());
    assert_eq!(w.app.notes[&rel].text, before, "no line, no status, no stamp, no snapshot");
}

// spec: TPL-088
#[test]
fn tpl_088_one_undo_step_takes_back_the_lines_and_the_keys() {
    let (mut w, rel) = people_updated("people-undo");
    let before = w.app.notes[&rel].text.clone();
    w.app.update_from_event(&rel);
    w.hl.frames(&mut w.app, 3);
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    assert_ne!(w.app.notes[&rel].text, before);
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.app.notes[&rel].text, before, "one Ctrl+Z");
}

// spec: TPL-088
#[test]
fn tpl_088_the_own_addresses_of_the_person_count_as_one_invited_person() {
    let mut w = W::new("people-own", &[("Host.md", HOST)]);
    let invited = "ATTENDEE;PARTSTAT=ACCEPTED:mailto:me@example.com\r\nATTENDEE;PARTSTAT=DECLINED:mailto:team@example.com\r\nATTENDEE;CN=Jane:mailto:jane@example.com\r\n";
    w.seed_calendar(&vevent("u@x", "Standup", 9, invited));
    w.app.calendar.own_extra.insert(crate::calendar::store::account_key("https://dav.example.com/cal/", "me@example.com"), vec!["team@example.com".into()]);
    let m = w.app.calendar.find_meeting("u@x", None).expect("the event");
    let keys: Vec<String> = w.app.event_values(&m).people.into_iter().map(|p| p.key).collect();
    assert_eq!(keys, ["own", "jane@example.com"], "two own addresses are one person");
}

// spec: TPL-088
#[test]
fn tpl_088_a_dropped_person_whose_line_is_gone_is_named_under_the_questions_and_not_asked() {
    // the template keeps no attendee lines of the event: the snapshot has Jane and Bob, the note has none of their lines
    let note = PEOPLE_NOTE.replace("- {{event:attendees}}\n", "");
    let mut w = W::new("people-missing", &[("templates/notes/People note.md", note.as_str()), (JANE, "jane@example.com\n"), (CARL, "carl@example.com\n")]);
    w.seed_calendar(&vevent("standup@x", "Standup", 9, FIRST_PEOPLE));
    w.app.new_from_template(Path::new(""), "People note");
    w.hl.frames(&mut w.app, 3);
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    w.seed_calendar(&vevent("standup@x", "Standup", 9, LATER_PEOPLE));
    let rel = standup_note();
    w.app.update_from_event(&rel);
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("Carl Jones is invited now: add them to the attendees?") && w.painted_part("person 1 of 1"), "Bob is not asked about: {:?}", w.hl.text);
    assert!(w.painted_part("Not in the note any more: Bob"), "{:?}", w.hl.text);
}

const TEAM: &str = "---\ntype: group\nmembers:\n  - \"[[Ada Lovelace]]\"\n  - \"[[Bob Stone]]\"\n---\n";
const TEAM_NOTE: &str = "Adressbuch/Team A.md";
const TEAM_TEMPLATE: &str = "---\ntemplate:\n  name: Team\n  folder: Meetings\n  filename: Meeting\n---\n## Team\n\n{{people:Who}}\n\nEnd\n";

/// A window with the template `Team`, two people and a group of them in the address book, the question for people asked.
fn asking_team(tag: &str) -> W {
    let mut w = W::new(tag, &[("templates/notes/Team.md", TEAM_TEMPLATE), (ADA, "a\n"), (BOB, "b\n"), (TEAM_NOTE, TEAM)]);
    w.app.new_from_template(Path::new(""), "Team");
    w.hl.frames(&mut w.app, 3);
    assert!(w.asking() && w.painted("Who"), "{:?}", w.hl.text);
    w
}

/// The lines of the step that is asked now.
fn listed(w: &W) -> Vec<String> {
    w.app.palette.open.as_ref().and_then(|o| o.step.as_ref()).map(|s| s.lines_for_test("")).unwrap_or_default()
}

// spec: PPL-041
#[test]
fn ppl_041_the_question_for_people_lists_the_groups_marked_as_groups() {
    let w = asking_team("group-listed");
    assert_eq!(listed(&w), ["Ada Lovelace", "Bob Stone", "Team A (group)"], "the group is listed, as a group, and is no person");
}

// spec: PPL-041
#[test]
fn ppl_041_the_second_of_two_groups_of_one_name_picked_in_the_question_puts_its_own_people_in() {
    // the break: in `group_of_entry` compare `group_entry` of the file stem instead of the label
    let other = "---\ntype: group\nmembers:\n  - \"[[Dana]]\"\n---\n";
    let mut w = W::new("group-same", &[("templates/notes/Team.md", TEAM_TEMPLATE), (ADA, "a\n"), (BOB, "b\n"), (TEAM_NOTE, TEAM), ("Work/Dana.md", "d\n"), ("Work/Team A.md", other)]);
    let book = |name: &str, folder: &str| crate::vault_state::AddressBook { name: name.into(), folder: folder.into(), ..Default::default() };
    w.app.vdata.settings.address_books = vec![book("Home", "Adressbuch"), book("Work", "Work")];
    w.app.new_from_template(Path::new(""), "Team");
    w.hl.frames(&mut w.app, 3);
    assert!(listed(&w).ends_with(&["Team A (Home) (group)".to_string(), "Team A (Work) (group)".to_string()]), "{:?}", listed(&w));
    w.type_text("(Work)");
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::ArrowDown, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    let note = w.read("Meetings/Meeting.md");
    assert!(note.contains("> - [[Dana]]") && !note.contains("Ada Lovelace"), "{note}");
}

// spec: PPL-041
#[test]
fn ppl_041_a_picked_group_asks_for_the_link_or_the_people_and_the_link_answer_is_one_line() {
    let mut w = asking_team("group-link");
    w.type_text("team");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.asking(), "it asks on");
    assert_eq!(listed(&w), ["Insert the link to the group", "Insert all its people", "Insert all its people with tick boxes"]);
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(listed(&w), ["Ada Lovelace", "Bob Stone"], "back to the people, the group is picked once");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(!w.asking());
    w.settle();
    assert_eq!(crate::note_props::without_new_dates(&w.read("Meetings/Meeting.md")), "## Team\n\n[[Team A]]\n\nEnd\n");
}

// spec: PPL-041, PPL-042
#[test]
fn ppl_041_the_people_answer_is_a_group_block_with_one_line_per_member_in_the_order_of_members() {
    let mut w = asking_team("group-people");
    w.type_text("team");
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::ArrowDown, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    assert!(!w.asking());
    w.settle();
    assert_eq!(crate::note_props::without_new_dates(&w.read("Meetings/Meeting.md")), "## Team\n\n> [!group] [[Team A]]\n> - [[Ada Lovelace]]\n> - [[Bob Stone]]\n\nEnd\n");
}

const ASK_DROP: &str = "{{prompt:Who}} decided\n";

impl W {
    /// `Host.md` open with the text [`HOST`], and the question of the drop-in `Drop-in/Ask` asked.
    fn drop_in_asked(tag: &str) -> W {
        let mut w = W::new(tag, &[("templates/notes/Drop-in/Ask.md", ASK_DROP), ("Host.md", HOST), ("Other.md", "other\n")]);
        w.app.open(Path::new("Host.md"), false);
        w.settle();
        w.app.insert_template(Path::new("Host.md"), "Drop-in/Ask");
        w.hl.frames(&mut w.app, 3);
        assert!(w.asking(), "{:?}", w.hl.text);
        w
    }

    fn answer_who(&mut self) {
        self.type_text("Ada");
        self.key(Key::Enter, Modifiers::NONE);
        self.settle();
    }

    fn toasted(&self, part: &str) -> bool {
        self.app.toasts.iter().any(|(t, _)| t.contains(part))
    }

    fn unchanged(&self) {
        assert_eq!(self.host(), HOST, "the note keeps its text");
        assert_eq!(self.read("Host.md"), HOST, "and so does its file");
        assert_eq!(self.read("Other.md"), "other\n");
        assert_eq!(self.app.notes.get(Path::new("Other.md")).map(|d| (*d.text).clone()).unwrap_or_else(|| "other\n".into()), "other\n");
    }
}

// spec: TPL-099
#[test]
fn tpl_099_a_template_in_the_drop_in_folder_is_an_insert_one_unless_it_says_otherwise() {
    let kinds = |id: &str, text: &str| super::Template::parse(id, text).unwrap().kinds;
    assert_eq!(kinds("Drop-in/Ask", ASK_DROP), [super::Kind::Insert]);
    assert_eq!(kinds("mine/capture/Note", "x\n"), [super::Kind::Capture]);
    assert_eq!(kinds("New notes/Person", "x\n"), [super::Kind::NewNote]);
    assert_eq!(kinds("Drop-in", "x\n"), [super::Kind::NewNote], "the file name is no folder");
    assert_eq!(kinds("Drop-in/Ask", "---\ntemplate:\n  kind: new-note\n---\nx\n"), [super::Kind::NewNote]);
}

// spec: TPL-100
#[test]
fn tpl_100_a_cancelled_question_changes_nothing() {
    let mut w = W::drop_in_asked("drop-cancel");
    w.type_text("Ada");
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!w.asking());
    w.unchanged();
}

// spec: TPL-100
#[test]
fn tpl_100_a_note_switched_during_the_question_gets_nothing_and_neither_does_the_other() {
    let mut w = W::drop_in_asked("drop-switch");
    w.app.open(Path::new("Other.md"), false);
    w.hl.frames(&mut w.app, 3);
    w.answer_who();
    assert!(w.toasted("not open for editing"), "{:?}", w.app.toasts);
    // back to the note: nothing was kept back for it
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    w.unchanged();
}

// spec: TPL-100
#[test]
fn tpl_100_a_note_closed_during_the_question_gets_nothing() {
    let mut w = W::drop_in_asked("drop-closed");
    for t in w.app.tabbar.tabs.iter_mut() {
        t.view = crate::app::View::Empty;
    }
    w.hl.frames(&mut w.app, 3);
    w.answer_who();
    assert!(w.toasted("not open for editing"), "{:?}", w.app.toasts);
    assert_eq!(w.read("Host.md"), HOST);
}

// spec: TPL-100
#[test]
fn tpl_100_a_note_whose_text_changed_during_the_question_gets_nothing() {
    let mut w = W::drop_in_asked("drop-changed");
    w.app.notes.get_mut(Path::new("Host.md")).unwrap().text = "Somebody else's line\n".to_string().into();
    w.answer_who();
    assert!(w.toasted("changed while the template was asked"), "{:?}", w.app.toasts);
    assert_eq!(w.host(), "Somebody else's line\n");
}

// spec: TPL-100
#[test]
fn tpl_100_an_unreadable_note_and_one_with_a_conflict_copy_get_nothing() {
    let mut w = W::drop_in_asked("drop-unreadable");
    w.app.notes.get_mut(Path::new("Host.md")).unwrap().unreadable = Some("broken".into());
    w.answer_who();
    assert!(w.toasted("could not be read"), "{:?}", w.app.toasts);
    assert_eq!(w.host(), HOST);

    let copy = "Host (conflicted copy 2026-12-03).md";
    let mut w = W::new("drop-conflict", &[("templates/notes/Drop-in/Ask.md", ASK_DROP), ("Host.md", HOST), (copy, "mine\n")]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    assert!(!w.app.vault.as_ref().unwrap().copies_of(Path::new("Host.md")).is_empty(), "the copy is seen as one");
    w.app.insert_template(Path::new("Host.md"), "Drop-in/Ask");
    w.hl.frames(&mut w.app, 3);
    assert!(!w.asking() && w.toasted("conflict copy") && w.host() == HOST, "{:?}", w.app.toasts);
}

// spec: TPL-100
#[test]
fn tpl_100_a_drop_in_replaces_the_selection_and_one_undo_gives_the_exact_old_text_with_its_front_matter() {
    let drop = "---\nstatus: draft\n---\n## Decision of {{selection}}\n{{cursor}}\n";
    let old = "---\ntitle: Host\n---\n# Top\n\n## Part\n\nthe budget\n\ntail";
    let mut w = W::new("drop-undo", &[("templates/notes/Drop-in/Decision.md", drop), ("Host.md", old)]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    let at = old.find("the budget").unwrap();
    let mut state = eframe::egui::TextEdit::load_state(w.hl.ctx(), w.app.tabbar.tabs[w.app.tabbar.active].editor.id).unwrap_or_default();
    let (a, b) = (crate::markdown::byte_to_char(old, at), crate::markdown::byte_to_char(old, at + "the budget".len()));
    state.cursor.set_char_range(Some(eframe::egui::text::CCursorRange::two(eframe::egui::text::CCursor::new(a), eframe::egui::text::CCursor::new(b))));
    state.store(w.hl.ctx(), w.app.tabbar.tabs[w.app.tabbar.active].editor.id);
    w.app.insert_template(Path::new("Host.md"), "Drop-in/Decision");
    w.settle();
    assert_eq!(w.host(), "---\ntitle: Host\nstatus: draft\n---\n# Top\n\n## Part\n\n### Decision of the budget\n\n\n\ntail");
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.host(), old, "one Ctrl+Z gives the exact old text, front matter and all");
}

// spec: TPL-101
#[test]
fn tpl_101_the_headings_of_a_drop_in_follow_the_level_of_the_place_it_goes_to() {
    use super::merge::fit_at;
    let body = "## Meeting\n\n### Points\n```\n## in code\n```\n";
    let fit = |note: &str, at: usize| fit_at(note, at, body, body.len()).0;
    assert_eq!(fit("plain text\n", 11), body, "above the first heading it is kept as written");
    assert_eq!(fit("# Note\n\n", 8), body, "below level 1 it is level 2 already");
    assert_eq!(fit("# a\n## b\n### c\n", 15), "#### Meeting\n\n##### Points\n```\n## in code\n```\n");
    assert_eq!(fit("###### deep\n", 12), "###### Meeting\n\n###### Points\n```\n## in code\n```\n", "no level below 6");
    assert_eq!(fit("## b\n# a\n", 9), body, "the nearest heading above says the level");
    assert_eq!(fit("### c\n```\n\n```\n", 10), body, "inside a code block nothing moves");
    // a block starts a line of its own, and the cursor goes with the marks that are added
    assert_eq!(fit_at("# a\n## b\nword", 13, "## X y", 6), ("\n### X y".to_string(), 8));
    assert_eq!(fit_at("word", 4, "just words", 4), ("just words".to_string(), 4));
}

// spec: TPL-102
#[test]
fn tpl_102_insert_template_lists_the_drop_ins_first_and_the_new_note_templates_in_a_sub_menu() {
    let mut w = W::new("drop-menu", &[("templates/notes/Drop-in/Decision.md", "## D\n"), ("templates/notes/New notes/Person.md", "# P\n"), ("Host.md", HOST)]);
    w.app.open(Path::new("Host.md"), false);
    w.settle();
    let more = w.hl.find_label(&mut w.app, "⋯");
    w.hl.click(&mut w.app, more.center(), PointerButton::Primary);
    w.click_text("Insert template");
    assert!(w.painted("Decision") && w.painted("Hello"), "{:?}", w.hl.text);
    assert!(!w.painted("Drop-in") && !w.painted("Person"), "the drop-ins are listed at once, the others are in the sub-menu: {:?}", w.hl.text);
    assert!(w.at("Decision").y < w.at("New-note templates").y, "{:?}", w.hl.text);
    w.click_text("New-note templates");
    w.click_text("New notes");
    assert!(w.painted("Person"), "{:?}", w.hl.text);
}

// ---- replies that follow the calendar (TPL-097, #1442)

const REPLY_STAMP_MADE: &str = "1/20261201T080000Z";

/// The event `uid` with the reply `reply` of Jane and the stamp `1/modified`.
fn replying(uid: &str, reply: &str, modified: &str) -> String {
    let extra = format!("SEQUENCE:1\r\nLAST-MODIFIED:{modified}\r\nATTENDEE;CN=\"Jane Doe\";PARTSTAT={reply}:mailto:jane@example.com\r\n");
    vevent(uid, "Standup", 9, &extra)
}

/// A meeting note of the event `uid` as it was made while Jane had not answered, with `body`.
fn meeting_note(uid: &str, stamp: &str, body: &str) -> String {
    let jane = super::event::Invitee { key: "jane@example.com".into(), who: "[[Jane Doe]]".into(), name: "Jane Doe".into(), reply: "none".into() };
    let values = super::event::EventValues { key: uid.into(), stamp: stamp.into(), people: vec![jane], ..Default::default() };
    let title = super::event::Entry { key: "title".into(), field: "title".into(), value: "Standup".into() };
    super::event::with_keys(&format!("---\ntitle: Standup\n---\n{body}"), &values, &[title], &[])
}

const REPLY_BODY: &str = "## Attendees\n\n- [[Jane Doe]] (no answer)\n- [[Jane Doe]] (no answer) brings cake\n\n> [!group] [[Team]]\n> - [[Jane Doe]]\n";
const REPLIED_BODY: &str = "## Attendees\n\n- [[Jane Doe]] (accepted)\n- [[Jane Doe]] (no answer) brings cake\n\n> [!group] [[Team]]\n> - [[Jane Doe]] (accepted)\n";

impl W {
    fn with_meeting(tag: &str, note: &str) -> W {
        W::new(tag, &[("Meetings/Standup.md", note), (JANE, "jane@example.com\n")])
    }

    fn meeting(&self) -> String {
        self.read("Meetings/Standup.md")
    }

    fn replies_load(&mut self, events: &str) {
        self.seed_calendar(events);
        self.settle();
    }
}

// spec: TPL-097, PPL-042
#[test]
fn tpl_097_a_later_reply_is_written_into_the_attendee_line_and_the_group_block_in_one_write() {
    let note = meeting_note("u@x", REPLY_STAMP_MADE, REPLY_BODY);
    let mut w = W::with_meeting("reply-closed", &note);
    w.replies_load(&replying("u@x", "ACCEPTED", "20261202T080000Z"));
    let text = w.meeting();
    assert!(text.ends_with(REPLIED_BODY), "{text}");
    assert!(text.contains(&format!("event-stamp: {REPLY_STAMP_MADE}\n")), "{text}");
    assert!(text.contains("event-reply-stamp: 1/20261202T080000Z\n"), "{text}");
    assert_eq!(super::event::read_snapshot(&text).people[0].reply, "accepted");
    assert!(w.app.toasts.is_empty(), "{:?}", w.app.toasts);
}

// spec: TPL-097
#[test]
fn tpl_097_the_same_an_older_and_an_unreadable_stamp_write_nothing_and_an_old_calendar_turns_no_reply_back() {
    let note = meeting_note("u@x", REPLY_STAMP_MADE, REPLY_BODY);
    let mut w = W::with_meeting("reply-old", &note);
    for stamp in ["20261201T080000Z", "20261130T080000Z", "soon"] {
        w.replies_load(&replying("u@x", "ACCEPTED", stamp));
        assert_eq!(w.meeting(), note, "{stamp}");
    }
    w.replies_load(&replying("u@x", "ACCEPTED", "20261203T080000Z"));
    let answered = w.meeting();
    assert_ne!(answered, note);
    w.replies_load(&replying("u@x", "DECLINED", "20261202T080000Z"));
    assert_eq!(w.meeting(), answered, "an older reply of another device's calendar");
}

// spec: TPL-097, TPL-086
#[test]
fn tpl_097_an_edited_line_stays_and_update_from_event_still_asks_for_what_else_changed() {
    let body = "## Attendees\n\n- [[Jane Doe]] (maybe, asked her)\n";
    let note = meeting_note("u@x", REPLY_STAMP_MADE, body);
    let mut w = W::with_meeting("reply-edited", &note);
    w.replies_load(&replying("u@x", "ACCEPTED", "20261202T080000Z"));
    assert_eq!(w.meeting(), note, "nothing is written, the snapshot and the stamp included");
    let rel = PathBuf::from("Meetings").join("Standup.md");
    w.app.open(&rel, false);
    w.settle();
    w.seed_calendar(&vevent("u@x", "Retro", 9, "SEQUENCE:1\r\nLAST-MODIFIED:20261203T080000Z\r\nATTENDEE;CN=\"Jane Doe\";PARTSTAT=ACCEPTED:mailto:jane@example.com\r\n"));
    w.settle();
    w.app.update_from_event(&rel);
    w.hl.frames(&mut w.app, 3);
    assert!(w.updating() && w.painted("title: keep Standup or use Retro?"), "{:?}", w.hl.text);
}

// spec: TPL-097
#[test]
fn tpl_097_an_open_note_changes_as_one_undo_step() {
    let note = meeting_note("u@x", REPLY_STAMP_MADE, REPLY_BODY);
    let mut w = W::with_meeting("reply-open", &note);
    let rel = PathBuf::from("Meetings").join("Standup.md");
    w.app.open(&rel, false);
    w.settle();
    w.replies_load(&replying("u@x", "ACCEPTED", "20261202T080000Z"));
    assert!(w.app.notes[&rel].text.ends_with(REPLIED_BODY), "{}", w.app.notes[&rel].text);
    assert!(w.meeting().ends_with(REPLIED_BODY), "saved");
    let editor = w.hl.text.iter().find(|(t, _)| t.starts_with("---\ntitle")).map(|(_, p)| *p + vec2(6.0, 6.0)).expect("the editor");
    w.hl.click(&mut w.app, editor, PointerButton::Primary);
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.app.notes[&rel].text, note, "one Ctrl+Z takes it all out");
}

// spec: TPL-097, DATA-003
#[test]
fn tpl_097_a_closed_note_that_another_program_saved_meanwhile_keeps_their_text() {
    use crate::vault::race_tests::{saves, their_moments};
    let note = meeting_note("u@x", REPLY_STAMP_MADE, REPLY_BODY);
    let mut w = W::with_meeting("reply-race", &note);
    let theirs = format!("{note}\nTheir line\n");
    let armed = their_moments(&w.dir.join(Path::new("Meetings/Standup.md")), &[saves(&theirs)], true, 0);
    w.replies_load(&replying("u@x", "ACCEPTED", "20261202T080000Z"));
    drop(armed);
    let text = w.meeting();
    assert!(text.contains("Their line") && text.contains("- [[Jane Doe]] (accepted)\n"), "{text}");
}

// spec: TPL-097
#[test]
fn tpl_097_a_load_of_thirty_events_looks_at_the_two_notes_that_have_one() {
    let note = meeting_note("u3@x", REPLY_STAMP_MADE, REPLY_BODY);
    let other = meeting_note("u9@x", REPLY_STAMP_MADE, REPLY_BODY);
    let mut w = W::new("reply-count", &[("Meetings/Standup.md", &note), ("Meetings/Other.md", &other), (JANE, "jane@example.com\n"), ("Plain.md", "nothing\n")]);
    let events: String = (0..30).map(|i| replying(&format!("u{i}@x"), "ACCEPTED", "20261202T080000Z")).collect();
    w.replies_load(&events);
    assert_eq!(w.app.calendar.replies_read, 2);
    assert!(w.meeting().ends_with(REPLIED_BODY) && w.read("Meetings/Other.md").ends_with(REPLIED_BODY));
    w.settle();
    assert_eq!(w.app.calendar.replies_read, 2, "once for each load");
}

/// Meeting details and event links through the window (TPL-108, CAL-056).
#[path = "ui_tests_event_links.rs"]
mod event_links;
