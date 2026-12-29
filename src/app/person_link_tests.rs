//! A person made from a missing link, and the person notes of the address books (#1204): LINK-042, LINK-043, PPL-022 to PPL-027.

use super::person_link::{on_attendee_line, repoint, use_option, Entry, LinkAsk, SOURCE};
use crate::app::{Action, Options, ShaleApp};
use crate::import::people::Match;
use crate::palette::{Answer, Context, Flow};
use crate::ui_test_support::Headless;
use crate::vault_state::{AddressBook, BookKind, FolderRule};
use eframe::egui::{Event, Key, Modifiers};
use std::path::{Path, PathBuf};

const MEETING: &str = "From [[Jane Roe]] and [[Doe, John]].\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, files: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("person-link-{tag}"));
        for (rel, text) in files {
            let path = dir.join(Path::new(rel));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        app.cfg.new_notes_next_to_current = false;
        app.open(Path::new("Meeting.md"), false);
        let mut hl = Headless::new();
        hl.frames(&mut app, 4);
        W { app, hl, dir }
    }

    fn press(&mut self, key: Key) {
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        self.hl.frames(&mut self.app, 3);
    }

    fn shows(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == text)
    }

    fn exists(&self, rel: &str) -> bool {
        self.dir.join(Path::new(rel)).exists()
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.join(Path::new(rel))).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    /// The question for the link `name` in the open note.
    fn ask(&self, name: &str) -> LinkAsk {
        self.ask_at(name, None)
    }

    /// The question for the link `name` that starts at byte `at` of the open note.
    fn ask_at(&self, name: &str, at: Option<usize>) -> LinkAsk {
        self.app.missing_link_ask(name, Some(Path::new("Meeting.md")), false, at).unwrap_or_else(|| panic!("{name} is a missing link"))
    }

    /// Answer the question with line `i` (and the folder `folder` of the folder step, when given).
    fn choose(&mut self, ask: &LinkAsk, i: usize, folder: Option<&str>) {
        let mut flow = Flow::new(SOURCE, "make", Context::default());
        flow.answers.push(Answer::Choice(i));
        if let Some(f) = folder {
            flow.answers.push(Answer::Folder(PathBuf::from(f)));
        }
        self.app.link_make_step(ask, &flow);
    }

    fn position(ask: &LinkAsk, entry: &Entry) -> usize {
        ask.entries.iter().position(|e| e == entry).unwrap_or_else(|| panic!("{entry:?} is not offered: {:?}", ask.entries))
    }
}

/// The byte where the first `[[A]]` of `text` starts.
fn at(text: &str) -> Option<usize> {
    text.find("[[A]]")
}

fn person() -> Entry {
    Entry::Person(PathBuf::from("Adressbuch"))
}

fn note_here() -> Entry {
    Entry::Note(PathBuf::new())
}

// spec: LINK-042
#[test]
fn link_042_a_click_on_a_missing_link_offers_the_choices_in_order() {
    let w = W::new("order", &[("Meeting.md", MEETING), ("Adressbuch/John Doe.md", "x\n")]);
    // no person matches: the usual place, then the address book, then another folder
    let ask = w.ask("Jane Roe");
    assert_eq!(ask.entries, [note_here(), person(), Entry::Another]);
    assert_eq!(ask.options, ["New note in the top of the vault", "New person in People (no date prefix)", "New note in another folder…"]);
    // a person matches: "Use" is the first line, with the reason
    let ask = w.ask("Doe, John");
    assert_eq!(ask.entries, [Entry::Use(PathBuf::from("Adressbuch").join("John Doe.md")), note_here(), person(), Entry::Another]);
    assert_eq!(ask.options[0], "Use John Doe (same name)");
    // a link that exists, a `./` path link and a link of no note are not asked
    assert!(w.app.missing_link_ask("John Doe", Some(Path::new("Meeting.md")), false, None).is_none());
    assert!(w.app.missing_link_ask("./Jane", Some(Path::new("Meeting.md")), false, None).is_none());
    assert!(w.app.missing_link_ask("Jane Roe", None, false, None).is_none());
}

// spec: LINK-042
#[test]
fn link_042_esc_makes_no_note() {
    let mut w = W::new("esc", &[("Meeting.md", MEETING)]);
    w.app.open_link_asking("Jane Roe", None, Some(PathBuf::from("Meeting.md")), false, None);
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.palette.is_open(), "the question is in the palette box");
    assert!(w.shows("Make “Jane Roe”"), "{:?}", w.hl.text);
    w.press(Key::Escape);
    assert!(!w.app.palette.is_open() && w.app.modal.is_none());
    assert!(!w.exists("Jane Roe.md") && !w.exists("Adressbuch/Jane Roe.md"), "Esc makes nothing");
    assert_eq!(w.read("Meeting.md"), MEETING);
    // Enter alone takes the first line: the note in the usual place
    w.app.open_link_asking("Jane Roe", None, Some(PathBuf::from("Meeting.md")), false, None);
    w.hl.frames(&mut w.app, 3);
    w.press(Key::Enter);
    assert!(w.exists("Jane Roe.md"), "the first line is the usual place");
}

// spec: LINK-042
#[test]
fn link_042_another_folder_asks_the_folder_step() {
    let mut w = W::new("another", &[("Meeting.md", MEETING), ("Notes/B.md", "b\n")]);
    let ask = w.ask("Jane Roe");
    let another = W::position(&ask, &Entry::Another);
    w.choose(&ask, another, None);
    assert!(!w.exists("Jane Roe.md") && !w.exists("Notes/Jane Roe.md"), "nothing is made before the folder is answered");
    w.choose(&ask, another, Some("Notes"));
    assert!(w.exists("Notes/Jane Roe.md"), "made in the folder that was answered");
    assert!(w.app.vault.as_ref().unwrap().resolve("Jane Roe", Some(Path::new("Meeting.md"))).is_some(), "the link resolves");
}

// spec: LINK-042, EDIT-023
#[test]
fn link_042_gt_asks_the_same_question() {
    let mut w = W::new("gt", &[("Meeting.md", MEETING)]);
    // `gt` and a click both reach the app as this action
    w.app.actions.push(Action::OpenLink { target: "Jane Roe".into(), heading: None, at: None, from: Some(PathBuf::from("Meeting.md")), new_tab: false });
    w.app.process_actions();
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.palette.is_open() && w.shows("Make “Jane Roe”"), "{:?}", w.hl.text);
    assert!(!w.exists("Jane Roe.md"), "nothing is made before an answer");
    w.press(Key::Escape);
}

// spec: LINK-042, PPL-027
#[test]
fn link_042_the_texts_are_in_the_i18n_tables() {
    ppl_027_the_flow_texts_have_english_and_german_and_no_spec_id();
}

// spec: PPL-027
#[test]
fn ppl_027_the_flow_texts_have_english_and_german_and_no_spec_id() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("i18n");
    let block = |file: &str| -> Vec<(String, String)> {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        let (_, mine) = text.split_once("# templates #1204\n").unwrap_or_else(|| panic!("{file} has the block of #1204"));
        let mut out: Vec<(String, String)> = vec![];
        for line in mine.lines().take_while(|l| !l.starts_with("# ")) {
            if let Some((id, value)) = line.split_once(" = ") {
                out.push((id.to_string(), value.to_string()));
            }
        }
        out
    };
    let (en, de) = (block("en.ftl"), block("de.ftl"));
    assert!(en.len() >= 10, "the messages are found: {en:?}");
    assert_eq!(en.iter().map(|(k, _)| k).collect::<Vec<_>>(), de.iter().map(|(k, _)| k).collect::<Vec<_>>(), "the same keys in both languages");
    for (key, value) in en.iter().chain(&de) {
        assert!(!value.trim().is_empty(), "{key}");
        // no spec ID in a text a person sees: LETTERS-DIGITS such as LINK-042
        let words: Vec<&str> = value.split(|c: char| !c.is_alphanumeric() && c != '-').collect();
        assert!(!words.iter().any(|w| w.split_once('-').is_some_and(|(a, b)| a.len() >= 3 && a.chars().all(|c| c.is_ascii_uppercase()) && b.len() == 3 && b.chars().all(|c| c.is_ascii_digit()))), "{key}: {value}");
    }
    assert_eq!(crate::i18n::tr_all("link-attendees-heading"), ["Attendees", "Teilnehmer"], "one message key, read in both languages");
    assert_ne!(en.iter().find(|(k, _)| k == "link-make-person"), de.iter().find(|(k, _)| k == "link-make-person"), "a German text of its own");
}

// spec: LINK-043
#[test]
fn link_043_a_link_on_an_attendee_line_offers_the_address_book_first() {
    // the same name in the list and in the body: each click has its own answer
    let attendees = "## Attendees\n\n- [[Jane Roe]]\n\n## Notes\n\nSee [[Jane Roe]] and [[Bob Roe]].\n";
    let w = W::new("attendee", &[("Meeting.md", attendees)]);
    let (first, second) = (attendees.find("[[Jane Roe]]").unwrap(), attendees.rfind("[[Jane Roe]]").unwrap());
    assert_eq!(w.ask_at("Jane Roe", Some(first)).entries, [person(), note_here(), Entry::Another], "under the heading Attendees");
    assert_eq!(w.ask_at("Jane Roe", Some(second)).entries, [note_here(), person(), Entry::Another], "the same name in the body: the usual place first");
    assert_eq!(w.ask_at("Bob Roe", Some(attendees.find("[[Bob Roe]]").unwrap())).entries, [note_here(), person(), Entry::Another], "under another heading");
    // any byte inside the link does: the reading view reports where its target text is
    assert_eq!(w.ask_at("Jane Roe", Some(first + 2)).entries, [person(), note_here(), Entry::Another]);
    assert_eq!(w.ask_at("Jane Roe", Some(second + 2)).entries, [note_here(), person(), Entry::Another]);
    assert_eq!(w.ask("Jane Roe").entries, [note_here(), person(), Entry::Another], "no position, no preselection");
    let names = vec!["Attendees".to_string(), "Teilnehmer".to_string()];
    // any level, any case, either language; the nearest heading above the line decides
    assert!(on_attendee_line("### attendees\n[[A]]\n", at("### attendees\n[[A]]\n"), &names));
    assert!(on_attendee_line("# Titel\n## Teilnehmer\n- [[A]]\n", at("# Titel\n## Teilnehmer\n- [[A]]\n"), &names));
    assert!(!on_attendee_line("## Teilnehmer\n## Agenda\n[[A]]\n", at("## Teilnehmer\n## Agenda\n[[A]]\n"), &names));
    assert!(!on_attendee_line("Attendees: [[A]]\n", at("Attendees: [[A]]\n"), &names), "a line of text is no heading");
    assert!(!on_attendee_line("[[A]]\n", at("[[A]]\n"), &names));
    // the list lines of the property `attendees`, nothing else of the front matter
    assert!(on_attendee_line("---\nattendees:\n  - \"[[A]]\"\n  - [[B]]\n---\ntext\n", at("---\nattendees:\n  - \"[[A]]\"\n  - [[B]]\n---\ntext\n"), &names));
    assert!(!on_attendee_line("---\nauthor:\n  - \"[[A]]\"\n---\ntext\n", at("---\nauthor:\n  - \"[[A]]\"\n---\ntext\n"), &names));
    assert!(!on_attendee_line("---\nattendees: x\n---\n[[A]]\n", at("---\nattendees: x\n---\n[[A]]\n"), &names), "a link in the body outside a heading");
}

// spec: LINK-044
#[test]
fn link_044_a_list_line_under_a_heading_inside_a_callout_is_an_attendee_line() {
    // the same name in the body and in the list of a callout: each click has its own answer
    let text = "## Notes\n\nSee [[Jane Roe]] today.\n\n> [!info] Meeting\n> ## Attendees\n> - [[Jane Roe]]\n> \n> Later [[Bob Roe]].\n";
    let w = W::new("callout-heading", &[("Meeting.md", text)]);
    let (body, listed) = (text.find("[[Jane Roe]]").unwrap(), text.rfind("[[Jane Roe]]").unwrap());
    assert_eq!(w.ask_at("Jane Roe", Some(body)).entries, [note_here(), person(), Entry::Another], "the body");
    assert_eq!(w.ask_at("Jane Roe", Some(listed)).entries, [person(), note_here(), Entry::Another], "the list of the callout");
    assert_eq!(w.ask_at("Jane Roe", Some(listed + 2)).entries, [person(), note_here(), Entry::Another], "any byte of the link");
    let names = vec!["Attendees".to_string(), "Teilnehmer".to_string()];
    // a heading outside the callout does not make its lines attendee lines, and the heading of a callout ends with it
    let outside = "## Attendees\n\n> [!info] Meeting\n> - [[A]]\n\n- [[B]]\n";
    assert!(!on_attendee_line(outside, at(outside), &names), "a callout under a heading of the note is no list of attendees by that");
    assert!(on_attendee_line(outside, outside.find("[[B]]"), &names), "outside a callout the rule is the same as before");
    let inside = "> [!info] Meeting\n> ## Teilnehmer\n> - [[A]]\n\n[[B]]\n";
    assert!(on_attendee_line(inside, at(inside), &names));
    assert!(!on_attendee_line(inside, inside.find("[[B]]"), &names), "after the callout the heading of its body does not count");
}

// spec: LINK-044
#[test]
fn link_044_a_list_line_of_a_callout_titled_attendees_is_an_attendee_line() {
    let names = vec!["Attendees".to_string(), "Teilnehmer".to_string()];
    let titled = "> [!info] Attendees\n> - [[A]]\n> text [[B]]\n> 1. [[C]]\n";
    assert!(on_attendee_line(titled, at(titled), &names), "a bullet");
    assert!(!on_attendee_line(titled, titled.find("[[B]]"), &names), "a line of text of the callout is not a list line");
    assert!(on_attendee_line(titled, titled.find("[[C]]"), &names), "a numbered item");
    let german = "> [!note]- Teilnehmer\n> * [[A]]\n";
    assert!(on_attendee_line(german, at(german), &names), "the German word and a folded callout");
    let other = "> [!info] Agenda\n> - [[A]]\n";
    assert!(!on_attendee_line(other, at(other), &names), "another title");
    // a link in the title line itself is not a list line
    let head = "> [!info] Attendees [[A]]\n> - x\n";
    assert!(!on_attendee_line(head, at(head), &names));
    // the same name outside and inside, as the flow sees it
    let text = "- [[Jane Roe]]\n\n> [!info] Attendees\n> - [[Jane Roe]]\n";
    let w = W::new("callout-title", &[("Meeting.md", text)]);
    assert_eq!(w.ask_at("Jane Roe", Some(text.find("[[Jane Roe]]").unwrap())).entries, [note_here(), person(), Entry::Another], "a list line of the body");
    assert_eq!(w.ask_at("Jane Roe", Some(text.rfind("[[Jane Roe]]").unwrap())).entries, [person(), note_here(), Entry::Another], "the callout titled Attendees");
}

// spec: LINK-044
#[test]
fn link_044_a_nested_callout_decides_by_its_own_body_and_title() {
    let names = vec!["Attendees".to_string(), "Teilnehmer".to_string()];
    let text = "> [!info] Outer\n> - [[A]]\n>\n> > [!tip] Attendees\n> > - [[B]]\n> > - [[C]]\n>\n> - [[D]]\n";
    let pos = |w: &str| text.find(w);
    assert!(!on_attendee_line(text, pos("[[A]]"), &names), "the outer callout has no such title");
    assert!(on_attendee_line(text, pos("[[B]]"), &names), "the inner callout is titled with the word");
    assert!(on_attendee_line(text, pos("[[C]]"), &names));
    assert!(!on_attendee_line(text, pos("[[D]]"), &names), "back in the outer body");
    let under = "> [!info] Outer\n> > [!tip] Plan\n> > ## Attendees\n> > - [[A]]\n";
    assert!(on_attendee_line(under, at(under), &names), "a heading inside the inner callout");
}

// spec: LINK-043
#[test]
fn link_043_a_link_in_an_ordinary_line_offers_the_usual_place_first() {
    let w = W::new("ordinary", &[("Meeting.md", "Talk to [[Jane Roe]] about it.\n")]);
    assert_eq!(w.ask("Jane Roe").entries, [note_here(), person(), Entry::Another]);
    let mut w = W::new("next-to", &[("Sub/Meeting.md", "x [[Jane Roe]]\n")]);
    w.app.cfg.new_notes_next_to_current = true;
    let ask = w.app.missing_link_ask("Jane Roe", Some(Path::new("Sub/Meeting.md")), false, None).unwrap();
    assert_eq!(ask.entries[0], Entry::Note(PathBuf::from("Sub")), "the usual place is the folder of the note when the setting says so");
}

// spec: PPL-022
#[test]
fn ppl_022_a_matching_name_or_last_first_form_offers_the_person_first() {
    let w = W::new("name", &[("Meeting.md", MEETING), ("Adressbuch/John Doe.md", "x\n"), ("Other/Jane Roe.md", "y\n")]);
    assert!(matches!(w.ask("Doe, John").entries.first(), Some(Entry::Use(p)) if p.ends_with("John Doe.md")), "the Last, First form");
    // a person of any address book, here the second one
    let mut w = W::new("any-book", &[("Meeting.md", MEETING), ("Kontakte/John Doe.md", "x\n")]);
    w.app.vdata.settings.address_books =
        vec![AddressBook { name: "Mine".into(), folder: "Adressbuch".into(), kind: BookKind::Own, ..Default::default() }, AddressBook { name: "Work".into(), folder: "Kontakte".into(), kind: BookKind::Own, ..Default::default() }];
    assert!(matches!(w.ask("Doe, John").entries.first(), Some(Entry::Use(p)) if p.starts_with("Kontakte")));
}

// spec: PPL-022
#[test]
fn ppl_022_a_matching_e_mail_offers_the_person_first_with_its_tag() {
    // a plain missing link knows no address: the tag of an address is for the flows that do (the e-mail matching is PPL-002)
    assert_eq!(use_option("John Doe", Match::Email), "Use John Doe (same e-mail)");
    assert_eq!(use_option("John Doe", Match::Name), "Use John Doe (same name)");
    let w = W::new("no-email", &[("Meeting.md", "[[Roe]]\n"), ("Adressbuch/John Doe.md", "- E-mail: roe@x.example\n")]);
    assert!(!matches!(w.ask("Roe").entries.first(), Some(Entry::Use(_))), "the name of a link is never taken for an address");
}

// spec: PPL-022
#[test]
fn ppl_022_use_makes_no_note() {
    let mut w = W::new("use", &[("Meeting.md", MEETING), ("Adressbuch/John Doe.md", "x\n")]);
    let ask = w.ask("Doe, John");
    w.choose(&ask, 0, None);
    assert!(!w.exists("Doe, John.md") && !w.exists("Adressbuch/Doe, John.md"), "no note is made");
    // the save of the changed note writes its `created:` and `modified:` (VAULT-045): the text after them is the one to check
    let text = w.app.notes[Path::new("Meeting.md")].text.to_string();
    let body = text[crate::markdown::front_matter_head(&text).len()..].trim_start_matches('\n');
    assert_eq!(body, "From [[Jane Roe]] and [[John Doe|Doe, John]].\n", "the alias keeps what was written");
    assert_eq!(w.app.current_path(), Some(PathBuf::from("Adressbuch").join("John Doe.md")), "the person's note opens");
    // the typed text is the name: no alias; an alias or a Markdown label that is there stays; an embed gets none
    assert_eq!(repoint("[[john]] [[john|kept]] ![[john]]", "john", "John Doe", "John Doe").unwrap(), "[[John Doe|john]] [[John Doe|kept]] ![[John Doe]]");
    assert_eq!(repoint("[[John Doe]]", "John Doe", "John Doe", "John Doe").unwrap(), "[[John Doe]]");
    assert_eq!(repoint("[t](john.md) [[other]]", "john", "People/John Doe", "John Doe").unwrap(), "[t](People/John%20Doe.md) [[other]]");
    assert!(repoint("[[other]]", "john", "John Doe", "John Doe").is_none());
}

// spec: PPL-023, VAULT-025
#[test]
fn ppl_023_a_note_in_an_address_book_is_named_without_the_date_prefix_and_has_created() {
    let mut w = W::new("book-name", &[("Meeting.md", "x\n")]);
    w.app.cfg.date_prefix_new_notes = true;
    let rel = w.app.create_note(Path::new("Adressbuch"), "John Doe", false).unwrap();
    assert_eq!(rel, PathBuf::from("Adressbuch").join("John Doe.md"));
    assert!(w.read("Adressbuch/John Doe.md").starts_with("---\ncreated: "), "the day it is made is in `created:`: {}", w.read("Adressbuch/John Doe.md"));
    // Ctrl+N (the untitled note, the typed name) and a template take the same way
    let made = w.app.make_single_note(Path::new("Adressbuch"), "Jane Roe").unwrap();
    assert_eq!(made, PathBuf::from("Adressbuch").join("Jane Roe.md"));
    assert!(w.read("Adressbuch/Jane Roe.md").starts_with("---\ncreated: "));
    let templated = w.app.create_note_with(Path::new("Adressbuch"), "Bob Roe", false, Some("# Bob Roe\n")).unwrap();
    assert_eq!(templated, PathBuf::from("Adressbuch").join("Bob Roe.md"));
    assert!(w.read("Adressbuch/Bob Roe.md").contains("created: ") && w.read("Adressbuch/Bob Roe.md").contains("# Bob Roe"));
    // a folder below a book too
    let below = w.app.create_note(&Path::new("Adressbuch").join("Team"), "Eve", false).unwrap();
    assert_eq!(below, Path::new("Adressbuch").join("Team").join("Eve.md"));
}

// spec: PPL-023
#[test]
fn ppl_023_a_name_clash_gets_the_number_suffix() {
    let mut w = W::new("book-clash", &[("Meeting.md", "x\n"), ("Adressbuch/John Doe.md", "old\n")]);
    w.app.cfg.date_prefix_new_notes = true;
    let rel = w.app.create_note(Path::new("Adressbuch"), "John Doe", false).unwrap();
    assert_ne!(rel, PathBuf::from("Adressbuch").join("John Doe.md"), "the note that is there is not replaced");
    assert!(rel.starts_with("Adressbuch") && rel.file_name().unwrap().to_string_lossy().starts_with("John Doe"), "{rel:?}");
    assert_eq!(w.read("Adressbuch/John Doe.md"), "old\n");
}

// spec: PPL-023
#[test]
fn ppl_023_a_note_outside_an_address_book_keeps_the_prefix_setting() {
    let mut w = W::new("book-outside", &[("Meeting.md", "x\n")]);
    w.app.cfg.date_prefix_new_notes = true;
    let today = crate::vault::date_prefix_today();
    let rel = w.app.create_note(Path::new("Notes"), "Plan", false).unwrap();
    assert_eq!(rel, PathBuf::from("Notes").join(format!("{today}Plan.md")));
    assert_eq!(w.read(&format!("Notes/{today}Plan.md")), "", "no `created:` is written into it");
    // a Zammad book is no address book of ours: its notes keep the prefix
    w.app.vdata.settings.address_books = vec![AddressBook { name: "Z".into(), folder: "Zammad-Kontakte".into(), kind: BookKind::Zammad, ..Default::default() }];
    let rel = w.app.create_note(Path::new("Zammad-Kontakte"), "Zed", false).unwrap();
    assert_eq!(rel, PathBuf::from("Zammad-Kontakte").join(format!("{today}Zed.md")));
}

// spec: PPL-024, VAULT-025
#[test]
fn ppl_024_moving_into_a_book_drops_the_prefix_keeps_the_date_and_adds_the_person_keys() {
    let mut w = W::new("move-in", &[("Meeting.md", "x\n"), ("261117_John Doe.md", "# John\nhello\n"), ("Adressbuch/Other.md", "o\n")]);
    let created = crate::note_props::prefix_created(Path::new("261117_John Doe.md")).unwrap();
    let to = w.app.move_into(Path::new("261117_John Doe.md"), Path::new("Adressbuch")).unwrap();
    assert_eq!(to, PathBuf::from("Adressbuch").join("John Doe.md"));
    assert!(!w.exists("261117_John Doe.md") && !w.exists("Adressbuch/261117_John Doe.md"));
    let text = w.read("Adressbuch/John Doe.md");
    let keys: Vec<String> = crate::markdown::front_matter_values(&text).into_iter().map(|(k, _)| k).collect();
    assert_eq!(keys, ["type", "created", "email", "phone", "organization", "role"], "{text}");
    assert!(text.contains(&format!("created: {created}")) && text.contains("type: person"), "{text}");
    assert!(text.ends_with("---\n# John\nhello\n"), "the body is as it was: {text}");
}

// spec: PPL-024
#[test]
fn ppl_024_links_are_updated_and_a_name_clash_asks() {
    let mut w = W::new("move-links", &[("Meeting.md", "see [[261117_John Doe]]\n"), ("261117_John Doe.md", "john\n"), ("Adressbuch/John Doe.md", "taken\n")]);
    // the name without its prefix is taken: the move refuses and nothing changes
    let err = w.app.move_into(Path::new("261117_John Doe.md"), Path::new("Adressbuch")).unwrap_err();
    assert!(err.contains("already has") && err.contains("John Doe.md"), "{err}");
    assert!(w.exists("261117_John Doe.md") && w.read("Adressbuch/John Doe.md") == "taken\n");
    // without the clash the links follow the file
    std::fs::remove_file(w.dir.join("Adressbuch").join("John Doe.md")).unwrap();
    w.app.rescan();
    w.app.move_into(Path::new("261117_John Doe.md"), Path::new("Adressbuch")).unwrap();
    let meeting = w.read("Meeting.md");
    assert!(meeting.contains("[[John Doe]]") && !meeting.contains("261117_"), "{meeting}");
}

// spec: PPL-024
#[test]
fn ppl_024_moving_out_changes_nothing_back() {
    let mut w = W::new("move-out", &[("Meeting.md", "x\n"), ("Notes/B.md", "b\n"), ("261117_Ann.md", "ann\n"), ("Adressbuch/Other.md", "o\n")]);
    w.app.move_into(Path::new("261117_Ann.md"), Path::new("Adressbuch")).unwrap();
    let before = w.read("Adressbuch/Ann.md");
    let to = w.app.move_into(Path::new("Adressbuch/Ann.md"), Path::new("Notes")).unwrap();
    assert_eq!(to, PathBuf::from("Notes").join("Ann.md"), "the name stays without its prefix");
    assert_eq!(w.read("Notes/Ann.md"), before, "the text stays as the book made it");
    // a move inside a book changes nothing either
    std::fs::create_dir_all(w.dir.join("Adressbuch").join("Team")).unwrap();
    w.app.rescan();
    w.app.move_into(Path::new("Notes/Ann.md"), Path::new("Adressbuch")).unwrap();
    let again = w.read("Adressbuch/Ann.md");
    w.app.move_into(Path::new("Adressbuch/Ann.md"), &Path::new("Adressbuch").join("Team")).unwrap();
    assert_eq!(w.read("Adressbuch/Team/Ann.md"), again);
}

// spec: PPL-024
#[test]
fn ppl_024_an_existing_key_is_not_touched() {
    let text = "---\ncreated: 2020-01-01\nemail: ann@x.example\ntype: contact\n---\nbody\n";
    let mut w = W::new("move-keys", &[("Meeting.md", "x\n"), ("261117_Ann.md", text)]);
    w.app.move_into(Path::new("261117_Ann.md"), Path::new("Adressbuch")).unwrap();
    let moved = w.read("Adressbuch/Ann.md");
    let values = crate::markdown::front_matter_values(&moved);
    let of = |k: &str| values.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    assert_eq!(of("created"), Some(vec!["2020-01-01".to_string()]), "{moved}");
    assert_eq!(of("email"), Some(vec!["ann@x.example".to_string()]));
    assert_eq!(of("type"), Some(vec!["contact".to_string()]));
    assert!(of("phone").is_some() && of("role").is_some(), "the missing keys come, empty: {moved}");
}

// spec: PPL-025
#[test]
fn ppl_025_the_new_person_flow_uses_the_folder_rule_of_the_book() {
    let template = "---\ntemplate:\n  filename: \"{{title}}\"\n---\n# {{title}}\n\nFrom the template.\n";
    let mut w = W::new("rule", &[("Meeting.md", MEETING), ("templates/notes/Person.md", template)]);
    w.app.vdata.settings.templates.folder_rules = vec![FolderRule { folder: "Adressbuch".into(), template: "Person".into() }];
    let ask = w.ask("Jane Roe");
    let at = W::position(&ask, &person());
    w.choose(&ask, at, None);
    let made = w.read("Adressbuch/Jane Roe.md");
    assert!(made.contains("# Jane Roe") && made.contains("From the template."), "{made}");
    assert!(!made.contains("type: person"), "the template decides the keys: {made}");
}

// spec: PPL-025, PPL-026
#[test]
fn ppl_025_without_a_rule_the_note_is_plain() {
    let mut w = W::new("plain", &[("Meeting.md", MEETING)]);
    let ask = w.ask("Jane Roe");
    let at = W::position(&ask, &person());
    w.choose(&ask, at, None);
    let made = w.read("Adressbuch/Jane Roe.md");
    let keys: Vec<String> = crate::markdown::front_matter_values(&made).into_iter().map(|(k, _)| k).collect();
    assert_eq!(keys, ["created", "type", "email", "phone", "organization", "role"], "{made}");
    assert!(made.contains("type: person"), "{made}");
}

// spec: PPL-026
#[test]
fn ppl_026_the_note_is_named_by_the_link_text_and_the_link_resolves() {
    let mut w = W::new("named", &[("Meeting.md", MEETING)]);
    w.app.cfg.date_prefix_new_notes = true;
    let ask = w.ask("Jane Roe");
    let at = W::position(&ask, &person());
    w.choose(&ask, at, None);
    assert!(w.exists("Adressbuch/Jane Roe.md"), "named by the link text, with no prefix");
    assert!(w.app.vault.as_ref().unwrap().resolve("Jane Roe", Some(Path::new("Meeting.md"))).is_some(), "the link resolves");
    assert_eq!(w.app.notes[Path::new("Meeting.md")].text, MEETING, "no prefix, so the link text stays as it was");
    assert_eq!(w.app.current_path(), Some(PathBuf::from("Adressbuch").join("Jane Roe.md")), "the note opens as a click on a link opens one");
}

// spec: PPL-026
#[test]
fn ppl_026_only_own_books_are_offered() {
    let mut w = W::new("own-only", &[("Meeting.md", MEETING)]);
    w.app.vdata.settings.address_books = vec![
        AddressBook { name: "Zammad contacts".into(), folder: "Zammad-Kontakte".into(), kind: BookKind::Zammad, ..Default::default() },
        AddressBook { name: "Mine".into(), folder: "Mine".into(), kind: BookKind::Own, ..Default::default() },
    ];
    let ask = w.ask("Jane Roe");
    assert_eq!(ask.entries, [note_here(), Entry::Person(PathBuf::from("Mine")), Entry::Another]);
    assert_eq!(ask.options[1], "New person in Mine (no date prefix)");
}

// spec: SYNC-161
#[test]
fn sync_161_a_person_is_not_made_while_the_files_are_busy_and_the_link_stays() {
    let mut w = W::new("busy", &[("Meeting.md", MEETING)]);
    let ask = w.ask("Jane Roe");
    let at = W::position(&ask, &person());
    let lock = w.app.sync.tree.try_hold().expect("the files are free");
    w.choose(&ask, at, None);
    assert!(!w.exists("Adressbuch/Jane Roe.md"), "nothing was made");
    assert_eq!(w.read("Meeting.md"), MEETING);
    drop(lock);
    w.choose(&ask, at, None);
    assert!(w.exists("Adressbuch/Jane Roe.md"));
    assert!(!w.exists("Adressbuch/Jane Roe 2.md"), "made once");
}
