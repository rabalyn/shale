//! The example templates of a new vault (TPL-071 to TPL-075, #1206) without a window: the files and settings a new vault gets, what "Add
//! the example templates" adds to a vault that is there, and that every example expands cleanly in both languages.

use super::capture::{plan, target, Keys};
use super::examples::*;
use super::expand::{expand, expand_pattern, prompts, Context, Mode, Stamp};
use super::model::{read_vault, Kind, Template, NOTES_DIR};
use crate::vault_state::{self, AddressBook, BookKind, FolderRule, VaultData, VaultSettings};
use std::path::{Path, PathBuf};

/// The language of this test thread, put back to English when the test ends.
struct Lang;

impl Lang {
    fn set(tag: &str) -> Lang {
        crate::i18n::select(tag);
        Lang
    }
}

impl Drop for Lang {
    fn drop(&mut self) {
        crate::i18n::select(crate::i18n::ENGLISH);
    }
}

fn dir(tag: &str) -> test_dir::TestDir {
    test_dir::TestDir::new(&format!("templates-examples-{tag}"))
}

fn at(rel: &str) -> PathBuf {
    rel.split('/').fold(PathBuf::new(), |p, part| p.join(part))
}

/// Every file below `root`, vault-relative with `/`, sorted.
fn tree(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = format!("{prefix}{}", e.file_name().to_string_lossy());
            if e.path().is_dir() {
                walk(&e.path(), &format!("{name}/"), out);
            } else {
                out.push(name);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, "", &mut out);
    out.sort();
    out
}

fn settings(root: &Path) -> VaultSettings {
    vault_state::load::<VaultSettings>(&VaultData::settings_path(root)).value
}

fn templates_of(root: &Path) -> Vec<Template> {
    let found = read_vault(root);
    assert!(found.problems.is_empty(), "{:?}", found.problems);
    found.templates
}

const ENGLISH: [&str; 24] = [
    "New notes/Person",
    "New notes/Meeting",
    "New notes/Daily",
    "New notes/Weekly",
    "New notes/Project",
    "New notes/Follow-up",
    "New notes/Book or article",
    "New notes/Trip",
    "Drop-in/Meeting preparation",
    "Drop-in/Meeting notes",
    "Drop-in/Attendees",
    "Drop-in/Decision",
    "Drop-in/Action items",
    "Drop-in/Quote",
    "Drop-in/Highlight box",
    "Drop-in/Status",
    "Drop-in/Comparison table",
    "Drop-in/Open tasks",
    "Drop-in/Diagram",
    "Drop-in/Formula",
    "Capture/Quick note",
    "Capture/Journal entry",
    "Capture/Todo this week",
    "Capture/Save from clipboard",
];

// spec: TPL-071
#[test]
fn tpl_071_a_new_vault_has_exactly_these_folders_files_and_settings() {
    let _en = Lang::set("en");
    let d = dir("new");
    create(&d).unwrap();
    let mut want: Vec<String> = ENGLISH.iter().map(|n| format!("{NOTES_DIR}/{n}.md")).collect();
    want.push(".shale/settings.json".to_string());
    want.sort();
    assert_eq!(tree(&d), want, "the 24 template files and the settings file, nothing else");
    for folder in ["Addressbook", "Meetings", "Journal/Daily", "Journal/Weekly", "Inbox", "templates/notes/New notes", "templates/notes/Drop-in", "templates/notes/Capture"] {
        assert!(d.join(at(folder)).is_dir(), "{folder}");
    }
    let s = settings(&d);
    assert_eq!(s.address_books, vec![AddressBook { name: "Addressbook".into(), folder: "Addressbook".into(), kind: BookKind::Own, id_property: String::new() }]);
    assert_eq!(s.people_dir, "Addressbook", "an older Shale reads the same folder");
    let rule = |folder: &str, template: &str| FolderRule { folder: folder.into(), template: template.into() };
    assert_eq!(s.templates.folder_rules, vec![rule("Addressbook", "New notes/Person"), rule("Meetings", "New notes/Meeting"), rule("Journal/Daily", "New notes/Daily"), rule("Journal/Weekly", "New notes/Weekly")]);
    assert_eq!(templates_of(&d).len(), 24, "the vault's template list reads them all, with no problem");
}

// spec: TPL-071
#[test]
fn tpl_071_the_example_files_are_not_written_again_after_the_person_edits_them() {
    let _en = Lang::set("en");
    let d = dir("again");
    create(&d).unwrap();
    let person = d.join(at("templates/notes/New notes/Person.md"));
    std::fs::write(&person, "mine\n").unwrap();
    let daily = d.join(at("templates/notes/New notes/Daily.md"));
    std::fs::remove_file(&daily).unwrap();
    // reading the list of templates writes nothing
    assert_eq!(read_vault(&d).templates.len(), 23);
    assert_eq!(std::fs::read_to_string(&person).unwrap(), "mine\n");
    assert!(!daily.exists(), "a deleted example stays deleted: only the button of TPL-073 writes it again");
}

// spec: TPL-072, TPL-085, TPL-094
#[test]
fn tpl_072_each_example_expands_without_leftover_placeholders() {
    for tag in ["en", "de"] {
        let _lang = Lang::set(tag);
        let now = Stamp { year: 2026, month: 12, day: 12, hour: 9, minute: 5, second: 7 };
        let ctx = Context { title: "Ada Lovelace".into(), ..Context::new(now) };
        for f in files() {
            let t = Template::parse(&f.id, &f.text).unwrap();
            assert!(t.warnings.is_empty(), "{tag} {}: {:?}", f.id, t.warnings);
            let mode = if t.kinds.contains(&Kind::NewNote) {
                Mode::NewNote
            } else if t.kinds.contains(&Kind::Insert) {
                Mode::Insert
            } else {
                Mode::Capture
            };
            let answers: Vec<String> = prompts(&t, mode).iter().map(|p| if p.people { "[[Ada]]\nBob".to_string() } else { "x".to_string() }).collect();
            let made = expand(&t, mode, &answers, &ctx);
            let no_event_text = made.text.clone();
            assert!(!made.text.contains("{{") && !made.text.contains("}}"), "{tag} {}: {}", f.id, made.text);
            assert!(!made.file_name.contains("{{"), "{tag} {}: {}", f.id, made.file_name);
            // with a calendar event chosen as well (TPL-085)
            let event = super::event::EventValues { key: "u@x".into(), title: "Standup".into(), start: Some(now), end: Some(now), ..Default::default() };
            let with_event = Context { event: Some(event), ..ctx.clone() };
            let made = expand(&t, mode, &answers, &with_event);
            assert!(!made.text.contains("{{") && !made.file_name.contains("{{"), "{tag} {} with an event: {}", f.id, made.text);
            // spec: TPL-094 a note made from an example never shows the "no level 1 heading" bar at once, with an event or without
            for text in [&made.text, &no_event_text] {
                if mode == Mode::NewNote {
                    let headings = crate::markdown::find_headings(text);
                    assert!(headings.is_empty() || headings.iter().any(|h| h.1 == 1 && !h.2.trim().is_empty()), "{tag} {}: {text}", f.id);
                }
            }
            for pattern in t.capture.values() {
                assert!(!expand_pattern(&t, mode, &answers, &ctx, pattern).contains("{{"), "{tag} {}: {pattern}", f.id);
            }
            assert!(!f.text.is_empty() && f.text.starts_with("---\ntemplate:\n"), "{tag} {}", f.id);
        }
    }
}

// spec: TPL-072, TPL-085, TPL-094, TPL-105
#[test]
fn tpl_072_the_examples_name_their_keys_and_the_capture_help_lists_them() {
    let _en = Lang::set("en");
    let d = dir("keys");
    create(&d).unwrap();
    let keys = Keys::build(&templates_of(&d));
    assert!(keys.problems.is_empty(), "{:?}", keys.problems);
    let listing = [("c", "Save from clipboard"), ("ia", "Action items"), ("id", "Decision"), ("ip", "Meeting preparation"), ("j", "Journal entry"), ("m", "Meeting"), ("p", "Person"), ("q", "Quick note"), ("t", "Todo this week")];
    assert_eq!(keys.listing().iter().map(|(k, n)| (k.as_str(), n.as_str())).collect::<Vec<_>>(), listing, "the keys of the capture help (TPL-038)");
    let all = templates_of(&d);
    let find = |id: &str| all.iter().find(|t| t.id == id).unwrap();
    assert_eq!(find("New notes/Person").folder.as_deref(), Some("Addressbook"));
    assert_eq!(find("New notes/Person").filename, "{{title}}", "the file is named by the title, whatever the rule of the address book says");
    assert_eq!(find("New notes/Meeting").filename, "{{event:date}} {{event:title}}");
    assert_eq!(find("New notes/Weekly").filename, "{{date:GGGG}}-W{{date:WW}}");
    assert_eq!(find("Capture/Quick note").capture.get("target").map(String::as_str), Some("new-note"));
    assert_eq!(find("Capture/Quick note").folder.as_deref(), Some("Inbox"));
    let meeting = find("New notes/Meeting").text.clone();
    assert!(meeting.contains("\n> [!attendees]\n> - [ ] {{event:attendees}}\n") && !meeting.contains("{{people:"), "the attendees come from the event (TPL-082)");
    assert!(
        meeting.contains("title: {{event:title}}\nlocation: {{event:location}}\ndate: {{event:date}}\n") && meeting.contains("> [!info] {{event:start:HH:mm}} – {{event:end:HH:mm}}\n> {{event:details}}\n"),
        "TPL-085: properties and callout: {meeting}"
    );
    assert!(meeting.contains("\n---\n# {{event:title}}\n\n> [!info]"), "TPL-094: a level 1 heading from the title of the event: {meeting}");
    assert!(meeting.contains("\n## Notes\n\n{{event:description}}\n"), "the description under Notes: {meeting}");
    let person = find("New notes/Person").text.clone();
    let order: Vec<usize> = ["type: person", "created:", "email:", "phone:", "organization:", "role:"].iter().map(|k| person.find(k).unwrap()).collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "the keys of a person note, in the order of PERSON_KEYS: {person}");
}

// spec: TPL-072, TPL-070, TPL-087
#[test]
fn tpl_072_the_weekly_capture_appends_under_todos_of_this_weeks_note() {
    let _en = Lang::set("en");
    let d = dir("weekly");
    create(&d).unwrap();
    let all = templates_of(&d);
    let find = |id: &str| all.iter().find(|t| t.id == id).unwrap();
    // the 31st of December 2026 is in week 53, which started on Monday the 28th
    let now = Stamp { year: 2026, month: 12, day: 31, hour: 9, minute: 5, second: 7 };
    let ctx = Context { title: "x".into(), week_monday: true, ..Context::new(now) };
    let weekly = find("New notes/Weekly");
    let made = expand(weekly, Mode::NewNote, &[], &ctx);
    assert_eq!(made.file_name, "2026-W53");
    assert!(made.text.contains("# 2026-W53\n\n2026-12-28 – 2027-01-03\n"), "the range under the title: {}", made.text);
    let capture = find("Capture/Todo this week");
    let target::Target::Heading { file, heading, prepend } = target::parse(capture).unwrap() else { panic!("a heading target") };
    assert!(!prepend);
    let answers = vec!["Buy milk".to_string()];
    let name = target::note_name(&expand_pattern(capture, Mode::Capture, &answers, &ctx, &file));
    assert_eq!(name.link(), "Journal/Weekly/2026-W53", "this week's note, where the Weekly template makes it");
    assert_eq!(weekly.folder.as_deref(), Some("Journal/Weekly"));
    let path = target::path_parts(&heading).iter().map(|p| expand_pattern(capture, Mode::Capture, &answers, &ctx, p)).collect::<Vec<_>>();
    assert_eq!(path, ["Todos"]);
    let text = expand(capture, Mode::Capture, &answers, &ctx).text;
    let planned = plan::insert(Some(&made.text), &plan::Spot::Heading { path, prepend: false }, &text);
    let (todos, added, review) = (planned.text.find("## Todos").unwrap(), planned.text.find("- [ ] Buy milk").unwrap(), planned.text.find("## Review").unwrap());
    assert!(todos < added && added < review, "the task is in the section of Todos: {}", planned.text);
}

// spec: TPL-072
#[test]
fn tpl_072_the_example_texts_come_from_the_i18n_tables_in_english_and_german() {
    let ids = |tag: &str| {
        let _lang = Lang::set(tag);
        files().into_iter().map(|f| f.id).collect::<Vec<_>>()
    };
    let english: Vec<String> = ENGLISH.iter().map(|n| n.to_string()).collect();
    assert_eq!(ids("en"), english);
    assert_eq!(ids("de"), english, "the paths are English whatever the language is");
    let _de = Lang::set("de");
    let weekly = files().into_iter().find(|f| f.id == "New notes/Weekly").unwrap().text;
    assert!(weekly.contains("## Ziele") && weekly.contains("## To-dos") && weekly.contains("Journal/Weekly"), "{weekly}");
    assert_eq!(address_book().folder, "Addressbook", "the folder of the book is English too");
    assert_eq!(folders()[0], "Addressbook");
    for rule in folder_rules(&dir("rules-de")) {
        assert!(english.contains(&rule.template), "{rule:?}: a rule names a file that is written");
    }
}

// spec: TPL-073
#[test]
fn tpl_073_the_button_writes_what_is_missing_and_skips_existing_ones() {
    let _en = Lang::set("en");
    let d = dir("button");
    let person = d.join(at("templates/notes/New notes/Person.md"));
    std::fs::create_dir_all(person.parent().unwrap()).unwrap();
    std::fs::write(&person, "my own person template\n").unwrap();
    let mut s = VaultSettings::default();
    let added = add_to_vault(crate::git::TreeGuard::shared_test(), &d, &mut s, false, false).unwrap();
    assert_eq!(added, Added { files: 23, skipped: 1, rules: 0, book: false });
    assert_eq!(std::fs::read_to_string(&person).unwrap(), "my own person template\n", "nothing is overwritten");
    assert_eq!(s, VaultSettings::default(), "no tick, no setting");
    assert!(!d.join("Meetings").exists(), "and no folder of the rules");
    let again = add_to_vault(crate::git::TreeGuard::shared_test(), &d, &mut s, false, false).unwrap();
    assert_eq!((again.files, again.skipped), (0, 24));
}

// spec: TPL-073
#[test]
fn tpl_073_a_vault_with_the_older_examples_keeps_them_and_gets_only_what_is_missing() {
    let _en = Lang::set("en");
    let d = dir("older");
    let old = ["Person", "Meeting", "Daily", "Weekly", "Quick note", "Journal entry", "Todo this week"];
    for name in old {
        let file = d.join(at(&format!("templates/notes/Examples/{name}.md")));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, format!("old {name}\n")).unwrap();
    }
    let mut s = VaultSettings::default();
    let added = add_to_vault(crate::git::TreeGuard::shared_test(), &d, &mut s, true, false).unwrap();
    assert_eq!(added, Added { files: 17, skipped: 7, rules: 4, book: false });
    for name in old {
        assert_eq!(std::fs::read_to_string(d.join(at(&format!("templates/notes/Examples/{name}.md")))).unwrap(), format!("old {name}\n"), "nothing is changed");
        assert!(!d.join(at(&format!("templates/notes/New notes/{name}.md"))).exists() && !d.join(at(&format!("templates/notes/Capture/{name}.md"))).exists(), "{name} is not written twice");
    }
    assert!(s.templates.folder_rules.iter().all(|r| r.template.starts_with("Examples/")), "the rules name the templates that are there: {:?}", s.templates.folder_rules);
    let keys = Keys::build(&templates_of(&d));
    assert!(keys.problems.is_empty(), "no key is claimed twice: {:?}", keys.problems);
}

// spec: TPL-073
#[test]
fn tpl_073_the_ticks_add_the_rules_and_the_book_and_overwrite_nothing() {
    let _en = Lang::set("en");
    let d = dir("ticks");
    let mut s = VaultSettings { address_books: vec![AddressBook { name: "Kontakte".into(), folder: "Kontakte".into(), ..Default::default() }], ..VaultSettings::default() };
    s.templates.folder_rules.push(FolderRule { folder: "Meetings/".into(), template: "Mine".into() });
    s.sync_people_dir();
    let added = add_to_vault(crate::git::TreeGuard::shared_test(), &d, &mut s, true, true).unwrap();
    assert_eq!((added.files, added.rules, added.book), (24, 3, true));
    let rules = &s.templates.folder_rules;
    assert_eq!(rules[0], FolderRule { folder: "Meetings/".into(), template: "Mine".into() }, "a folder that has a rule keeps it");
    assert_eq!(rules.len(), 4);
    assert!(rules.iter().any(|r| r.folder == "Addressbook" && r.template == "New notes/Person"));
    assert_eq!(s.address_books.iter().map(|b| b.folder.as_str()).collect::<Vec<_>>(), ["Kontakte", "Addressbook"], "after the books that are there");
    assert_eq!(s.people_dir, "Kontakte", "new contacts are still made where they were");
    for folder in ["Addressbook", "Meetings", "Journal/Daily", "Journal/Weekly"] {
        assert!(d.join(at(folder)).is_dir(), "{folder}");
    }
    let again = add_to_vault(crate::git::TreeGuard::shared_test(), &d, &mut s, true, true).unwrap();
    assert_eq!((again.files, again.skipped, again.rules, again.book), (0, 24, 0, false), "a second click changes nothing");
    // a vault with no book setting reads its one implicit book first: it stays the first
    let mut old = VaultSettings::default();
    assert!(add_book(&mut old));
    assert_eq!((old.books()[0].folder.as_str(), old.new_contact_folder().as_str()), ("Adressbuch", "Adressbuch"));
}

// spec: TPL-074
#[test]
fn tpl_074_a_vault_without_a_setting_still_reads_adressbuch() {
    let s = VaultSettings::default();
    assert_eq!(s.new_contact_folder(), "Adressbuch");
    assert_eq!(s.books()[0].folder, "Adressbuch");
    assert!(s.address_books.is_empty(), "nothing is written for an old vault");
}

// spec: TPL-074
#[test]
fn tpl_074_a_new_vault_names_addressbook_in_its_settings() {
    let _en = Lang::set("en");
    let d = dir("book");
    create(&d).unwrap();
    let text = std::fs::read_to_string(VaultData::settings_path(&d)).unwrap();
    assert!(text.contains("\"name\": \"Addressbook\"") && text.contains("\"folder\": \"Addressbook\""), "written explicitly: {text}");
    assert_eq!(settings(&d).new_contact_folder(), "Addressbook");
}

// spec: TPL-075
#[test]
fn tpl_075_the_guide_notes_and_the_screenshot_exist_for_the_examples() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let note = std::fs::read_to_string(root.join(at("docs/userguide/Templates.md"))).unwrap();
    for needed in ["# The example templates", "Add the example templates", "{{week:start}}", "GGGG"] {
        assert!(note.contains(needed), "the Templates note has {needed}");
    }
    let reference = std::fs::read_to_string(root.join(at("docs/userguide/Settings reference.md"))).unwrap();
    assert!(reference.contains("Add the example templates"), "the settings reference names the button");
    let recipes = std::fs::read_to_string(root.join(at("docs/screenshots/recipes.conf"))).unwrap();
    assert!(recipes.contains("[new-note-examples]"), "a recipe makes the picture of the menu");
    assert!(root.join(at("docs/userguide/z_media/screenshots/new-note-examples.webp")).is_file(), "the picture is made");
    assert!(note.contains("![[new-note-examples.webp]]"), "the Templates note shows it");
    // the vault of that picture holds the files a new vault gets, in English
    let _en = Lang::set("en");
    for f in files() {
        let fixture = root.join(at("docs/screenshots/fixtures/examples-vault/templates/notes")).join(format!("{}.md", f.id));
        assert_eq!(std::fs::read_to_string(&fixture).unwrap(), f.text, "{}", fixture.display());
    }
}

// spec: TPL-072
#[test]
fn tpl_072_the_examples_together_use_every_placeholder_and_target() {
    let _en = Lang::set("en");
    let all: String = files().into_iter().map(|f| f.text).collect();
    for needed in [
        "{{title}}",
        "{{date}}",
        "{{date:",
        "{{time}}",
        "{{week:start}}",
        "{{week:end}}",
        "{{cursor}}",
        "{{selection}}",
        "{{clipboard}}",
        "{{link}}",
        "{{prompt:",
        "{{prompt:1}}",
        "{{people:",
        "{{event:title}}",
        "{{event:date}}",
        "{{event:start:",
        "{{event:attendees}}",
        "{{event:location}}",
        "{{event:description}}",
        "target: new-note",
        "target: heading",
        "target: journal",
        "position: prepend",
        "kind: insert",
        "kind: [new-note, capture]",
        "group:",
    ] {
        assert!(all.contains(needed), "{needed}");
    }
}

// spec: TPL-104, TPL-005
#[test]
fn tpl_104_every_line_of_the_selection_stays_in_the_quote_of_the_example() {
    let _en = Lang::set("en");
    let quote = files().into_iter().find(|f| f.id == "Drop-in/Quote").unwrap();
    let t = Template::parse(&quote.id, &quote.text).unwrap();
    let ctx = Context { selection: "one\n\ntwo\n".into(), ..Context::new(Stamp { year: 2026, month: 12, day: 12, hour: 9, minute: 5, second: 7 }) };
    let made = expand(&t, Mode::Insert, &["Ada".to_string()], &ctx);
    assert_eq!(made.text, "> [!quote] Ada\n> one\n>\n> two\n");
}

// spec: DATA-064
#[test]
fn data_064_the_examples_are_not_added_to_a_drive_that_is_away() {
    // the break: `write_files` without `write_path`
    let d = dir("drive");
    crate::git::drives::testing::away_drive(&d, "templates");
    let mut settings = VaultSettings::default();
    assert!(add_to_vault(crate::git::TreeGuard::shared_test(), &d, &mut settings, true, true).is_err());
    assert_eq!(std::fs::read_dir(d.join("templates")).unwrap().count(), 0);
}
