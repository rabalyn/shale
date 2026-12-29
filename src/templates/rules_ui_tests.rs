//! The folder rules through the whole window with real key and pointer events (TPL-040 to TPL-044, TPL-046), headless: a note made
//! with Ctrl+N or the file list's "New note" in a folder with a rule starts from its template after the template's questions, a
//! note from a chosen template or one that a link or an import makes does not, Esc makes nothing, and the Settings page edits the rules.

use crate::app::{Options, SettingsTab, ShaleApp};
use crate::ui_test_support::Headless;
use crate::vault_state::FolderRule;
use eframe::egui::{vec2, Event, Key, Modifiers, PointerButton};
use std::path::Path;

/// The left edge of the main area (the file list is left of it).
const MAIN_LEFT: f32 = 305.0;

const DAILY: &str = "---\ntemplate:\n  name: Daily\n---\n# {{title}}\n\nWith {{prompt:Who}}\n";
const FIXED: &str = "---\ntemplate:\n  filename: Fixed\n---\nfixed\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, rules: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("templates-rules-{tag}"));
        for (name, text) in [("templates/notes/Daily.md", DAILY), ("templates/notes/Fixed.md", FIXED), ("Work/Inner.md", "i\n"), ("Work/Deep/Down.md", "d\n"), ("Plain/Inner.md", "p\n")] {
            let file = dir.join(Path::new(name));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        app.vdata.settings.templates.folder_rules = rules.iter().map(|(f, t)| FolderRule { folder: f.to_string(), template: t.to_string() }).collect();
        let mut hl = Headless::new();
        hl.set_size(vec2(1400.0, 1200.0));
        let mut w = W { app, hl, dir };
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

    /// Is there painted text that holds `part` (a long line may be cut into rows, a short one is whole).
    fn shows(&self, part: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(part))
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == what)
    }

    fn click_text(&mut self, what: &str) {
        let found = self.hl.text.iter().find(|(t, _)| t == what);
        let p = found.map(|(_, p)| *p + vec2(6.0, 6.0)).unwrap_or_else(|| panic!("{what:?} is not painted: {:?}", self.hl.text));
        self.hl.click(&mut self.app, p, PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    /// The text that was painted last: the entry of an open list, not the folder row or the box behind it.
    fn click_last(&mut self, what: &str) {
        let found = self.hl.text.iter().rev().find(|(t, _)| t == what);
        let p = found.map(|(_, p)| *p + vec2(6.0, 6.0)).unwrap_or_else(|| panic!("{what:?} is not painted: {:?}", self.hl.text));
        self.hl.click(&mut self.app, p, PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    fn right_click_row(&mut self, text: &str) {
        let found = self.hl.text.iter().find(|(t, p)| t == text && p.x < MAIN_LEFT);
        let p = found.map(|(_, p)| *p + vec2(6.0, 6.0)).unwrap_or_else(|| panic!("no row {text:?}"));
        self.hl.click(&mut self.app, p, PointerButton::Secondary);
        self.hl.frames(&mut self.app, 3);
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.join(Path::new(rel))).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    fn exists(&self, rel: &str) -> bool {
        self.dir.join(Path::new(rel)).exists()
    }

    fn asking(&self) -> bool {
        self.app.palette.flow.as_ref().is_some_and(|f| f.source == "templates")
    }

    /// Ctrl+N with `note` open, so the new note is made in its folder: the palette asks the name and the folder (PAL-020), both
    /// left at their defaults.
    fn ctrl_n_in(&mut self, note: &str) {
        self.app.open(Path::new(note), false);
        self.settle();
        self.key(Key::N, Modifiers::COMMAND);
        self.key(Key::Enter, Modifiers::NONE);
        self.key(Key::Enter, Modifiers::NONE);
    }
}

// spec: TPL-042, TPL-041, TPL-043
#[test]
fn tpl_042_ctrl_n_in_a_folder_with_a_rule_asks_the_questions_then_makes_the_note_from_the_template() {
    let mut w = W::new("ctrl-n", &[("Work", "Daily")]);
    w.ctrl_n_in("Work/Deep/Down.md");
    assert!(w.asking() && w.painted("Name"), "the rule of Work covers Work/Deep; the questions come first: {:?}", w.hl.text);
    assert!(!w.exists("Work/Deep/Untitled.md"), "no note is made before the questions are answered");
    w.type_text("Monday");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.painted("Who"), "{:?}", w.hl.text);
    w.type_text("Ada");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(!w.asking());
    w.settle();
    let text = w.read("Work/Deep/Monday.md");
    assert!(text.contains("# Monday") && text.contains("With Ada") && !text.contains("template:"), "{text:?}");
    assert_eq!(w.app.current_path().as_deref(), Some(Path::new("Work/Deep/Monday.md")), "the note is open");
}

// spec: TPL-043, TPL-042, TPL-002
#[test]
fn tpl_043_ctrl_n_with_a_typed_name_in_a_folder_with_a_rule_makes_that_name_from_the_template() {
    let mut w = W::new("typed-name", &[("Work", "Daily")]);
    w.app.open(Path::new("Work/Inner.md"), false);
    w.settle();
    w.key(Key::N, Modifiers::COMMAND);
    w.type_text("Monday");
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.asking() && !w.painted("Name") && w.painted("Who"), "the name was typed already: only the template's own question is left: {:?}", w.hl.text);
    w.type_text("Ada");
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    let text = w.read("Work/Monday.md");
    assert!(text.contains("# Monday") && text.contains("With Ada"), "the typed name is the title: {text:?}");
    // a template with a file name pattern of its own keeps it, with the typed name as the title
    let mut w = W::new("typed-name-fixed", &[("Work", "Fixed")]);
    w.app.open(Path::new("Work/Inner.md"), false);
    w.settle();
    w.key(Key::N, Modifiers::COMMAND);
    w.type_text("Monday");
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    assert!(!w.asking());
    assert_eq!(crate::note_props::without_new_dates(&w.read("Work/Fixed.md")), "fixed\n");
    assert!(!w.exists("Work/Monday.md"), "the pattern of the template names the file");
}

// spec: TPL-090, TPL-043, CFG-043
#[test]
fn tpl_090_a_folder_rule_template_with_a_filename_gets_no_date_prefix_and_one_without_gets_it() {
    let mut w = W::new("rule-prefix-fixed", &[("Work", "Fixed")]);
    w.app.cfg.date_prefix_new_notes = true;
    w.app.open(Path::new("Work/Inner.md"), false);
    w.settle();
    w.key(Key::N, Modifiers::COMMAND);
    w.type_text("Monday");
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    assert_eq!(crate::note_props::without_new_dates(&w.read("Work/Fixed.md")), "fixed\n", "the filename of the template is the whole name");
    // a template without one keeps the prefix rule of the vault
    let mut w = W::new("rule-prefix-daily", &[("Work", "Daily")]);
    w.app.cfg.date_prefix_new_notes = true;
    w.app.open(Path::new("Work/Inner.md"), false);
    w.settle();
    w.key(Key::N, Modifiers::COMMAND);
    w.type_text("Monday");
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Enter, Modifiers::NONE);
    w.type_text("Ada");
    w.key(Key::Enter, Modifiers::NONE);
    w.settle();
    let name = format!("Work/{}Monday.md", crate::vault::date_prefix_today());
    assert!(w.exists(&name), "{name}");
}

// spec: TPL-042
#[test]
fn tpl_042_new_note_of_the_file_list_follows_the_rule_of_its_folder_and_a_folder_without_one_makes_an_empty_note() {
    let mut w = W::new("file-list", &[("Work", "Daily")]);
    w.right_click_row("Work");
    w.click_text("New note here");
    assert!(w.asking(), "the folder's menu asks the template's questions");
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    w.right_click_row("Plain");
    w.click_text("New note here");
    assert!(!w.asking(), "a folder with no rule asks nothing");
    w.settle();
    assert_eq!(w.read("Plain/Untitled.md"), "", "and the note is empty as before");
}

// spec: TPL-042, TPL-004, TPL-043
#[test]
fn tpl_042_escape_makes_no_note() {
    let mut w = W::new("escape", &[("Work", "Daily")]);
    w.ctrl_n_in("Work/Inner.md");
    assert!(w.asking());
    w.type_text("Monday");
    w.key(Key::Enter, Modifiers::NONE);
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!w.asking() && w.app.modal.is_none(), "the box is closed");
    let names: Vec<String> = std::fs::read_dir(w.dir.join(Path::new("Work"))).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(names.len() == 2 && names.contains(&"Inner.md".to_string()) && names.contains(&"Deep".to_string()), "nothing was made: {names:?}");
}

// spec: TPL-042, TPL-043
#[test]
fn tpl_042_a_note_from_a_chosen_template_keeps_its_own_and_a_note_made_by_a_link_or_an_import_gets_none() {
    let mut w = W::new("own", &[("Work", "Daily")]);
    // a template the person chose in the folder: that template, not the folder's, and no question of the folder's
    w.app.new_from_template(Path::new("Work"), "Fixed");
    w.settle();
    assert!(!w.asking());
    assert_eq!(crate::note_props::without_new_dates(&w.read("Work/Fixed.md")), "fixed\n");
    // a note that a link makes, and one that an import writes: nothing is applied
    let made = w.app.create_note(Path::new("Work"), "Linked", false).unwrap();
    assert_eq!(made, Path::new("Work").join("Linked.md"));
    w.app.vault.as_mut().unwrap().create_file(crate::git::TreeGuard::shared_test(), &Path::new("Work").join("Imported.md"), "imported\n").unwrap();
    w.settle();
    assert!(!w.asking());
    assert_eq!(w.read("Work/Linked.md"), "");
    assert_eq!(crate::note_props::without_new_dates(&w.read("Work/Imported.md")), "imported\n", "no template text; the dates are the host's (VAULT-070)");
}

// spec: TPL-044
#[test]
fn tpl_044_a_rule_naming_a_missing_template_makes_a_plain_note_and_the_settings_page_says_so() {
    let mut w = W::new("missing", &[("Work", "Gone")]);
    w.ctrl_n_in("Work/Inner.md");
    assert!(!w.asking(), "the template is not there: no questions");
    w.settle();
    assert_eq!(w.read("Work/Untitled.md"), "", "the note is made as if there were no rule");
    w.app.open_settings(SettingsTab::Templates);
    w.hl.frames(&mut w.app, 4);
    assert!(w.shows("Template not found: Gone"), "{:?}", w.hl.text);
    assert!(w.shows("The rule for Work: template not found: Gone"), "the problem list names the rule: {:?}", w.hl.text);
}

// spec: TPL-046
#[test]
fn tpl_046_the_settings_page_adds_changes_and_removes_a_rule_and_the_vault_file_has_it() {
    let mut w = W::new("settings", &[]);
    w.app.open_settings(SettingsTab::Templates);
    w.hl.frames(&mut w.app, 4);
    for want in ["Folder rules", "Template problems", "No rules yet.", "Add rule"] {
        assert!(w.shows(want), "{want}: {:?}", w.hl.text);
    }
    assert!(!w.painted("Dismissed hints"), "no hint was dismissed: the section is not there");
    w.click_text("Add rule");
    assert_eq!(w.app.vdata.settings.templates.folder_rules, vec![FolderRule::default()]);
    // the folder, then the template, from their lists
    w.click_text("(whole vault)");
    w.click_last("Work");
    assert_eq!(w.app.vdata.settings.templates.folder_rules[0].folder, "Work");
    w.click_text("(choose a template)");
    w.click_last("Daily");
    assert_eq!(w.app.vdata.settings.templates.folder_rules[0], FolderRule { folder: "Work".into(), template: "Daily".into() });
    // it is in the vault's file, which travels with the vault
    w.app.vdata.save().unwrap();
    let file: serde_json::Value = serde_json::from_str(&w.read(".shale/settings.json")).unwrap();
    assert_eq!(file["templates"]["folder_rules"][0]["folder"], "Work");
    assert_eq!(file["templates"]["folder_rules"][0]["template"], "Daily");
    // and it is used
    w.app.modal = None;
    w.ctrl_n_in("Work/Inner.md");
    assert!(w.asking());
    w.key(Key::Escape, Modifiers::NONE);
    // removed
    w.app.open_settings(SettingsTab::Templates);
    w.hl.frames(&mut w.app, 4);
    w.click_text("Remove");
    assert!(w.app.vdata.settings.templates.folder_rules.is_empty());
    assert!(w.shows("No rules yet."), "{:?}", w.hl.text);
}

// spec: TPL-046, TPL-001
#[test]
fn tpl_046_the_template_problems_are_listed_on_the_page() {
    let mut w = W::new("problems", &[]);
    std::fs::write(w.dir.join(Path::new("templates/notes/Broken.md")), "---\ntemplate:\n  name: Broken\n").unwrap();
    w.settle();
    w.app.open_settings(SettingsTab::Templates);
    w.hl.frames(&mut w.app, 4);
    assert!(w.hl.text.iter().any(|(t, _)| t.starts_with("Broken: ")), "the file is named with its reason: {:?}", w.hl.text);
    assert!(!w.painted("No problems: every template file can be used."));
}

// spec: TPL-046, TPL-026
#[test]
fn tpl_046_the_dismissed_hints_are_listed_only_when_there_is_one_and_show_again_takes_it_out() {
    let mut w = W::new("hints", &[]);
    w.app.open_settings(SettingsTab::Templates);
    w.hl.frames(&mut w.app, 4);
    assert!(!w.painted("Dismissed hints"));
    w.app.cfg.dismissed_hints = vec!["templates.sink-hint".into()];
    w.hl.frames(&mut w.app, 4);
    assert!(w.painted("Dismissed hints") && w.painted("templates.sink-hint"), "{:?}", w.hl.text);
    w.click_text("Show again");
    assert!(w.app.cfg.dismissed_hints.is_empty());
}

// spec: TPL-046, CFG-071
#[test]
fn tpl_046_the_templates_section_is_found_by_the_settings_search() {
    let hits = crate::settings::registry::ENTRIES.iter().filter(|e| e.tab == SettingsTab::Templates).map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(hits, ["templates.folder_rules", "templates.examples", "templates.problems", "templates.dismissed_hints"]);
    assert_eq!(SettingsTab::Templates.label(), "Templates");
}
