//! Editing a property in the card of the reading view (EDIT-180, headless): the widget writes the property into the
//! note as one undo step of its own, stamps `modified:`, and a note that cannot be written says so.

use super::property_edit::{changed, NOT_SAVED};
use super::{Options, ShaleApp};
use crate::properties::{PropType, Value};
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2};
use std::path::Path;

const NOTE: &str = "Props.md";
const OLD: &str = "2026-01-01T10:00:00+00:00";

fn text_of(stamp: &str) -> String {
    format!("---\ncreated: {OLD}\nmodified: {stamp}\ndone: false\nn: 5\ntitle: Plan\ntags: [a]\n---\n\nBody\n")
}

struct W {
    app: ShaleApp,
    hl: Headless,
    root: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, extra: &[(&str, &str)]) -> W {
        W::with(tag, &text_of(OLD), extra)
    }

    fn with(tag: &str, note: &str, extra: &[(&str, &str)]) -> W {
        let root = test_dir::TestDir::new(&format!("prop-edit-{tag}"));
        std::fs::write(root.join(NOTE), note).unwrap();
        for (name, text) in extra {
            std::fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            std::fs::write(root.join(name), text).unwrap();
        }
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new_held(), root };
        w.hl.settle(&mut w.app);
        w.app.open(Path::new(NOTE), false);
        w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
        w.hl.frames(&mut w.app, 4);
        w
    }

    fn text(&self) -> String {
        self.app.notes.get(Path::new(NOTE)).unwrap().text.clone()
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.root.join(NOTE)).unwrap()
    }

    /// Click the widget with this accessibility label.
    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
    }

    /// Click the text painted as `shown`.
    fn click_text(&mut self, shown: &str) {
        self.hl.frames(&mut self.app, 2);
        let at = self.at(shown);
        self.hl.click(&mut self.app, at, PointerButton::Primary);
    }

    /// Where the text painted last starts (a field shows its value as text).
    fn at(&self, shown: &str) -> Pos2 {
        let (_, p) = self.hl.text.iter().find(|(t, _)| t == shown).unwrap_or_else(|| panic!("{shown:?} is painted: {:?}", self.hl.text));
        *p + eframe::egui::vec2(3.0, 6.0)
    }

    /// Like [`W::at`] for a text that the tab and the title line show too (VAULT-052): the lowest one, the field of the card.
    fn at_card(&self, shown: &str) -> Pos2 {
        let (_, p) = self.hl.text.iter().filter(|(t, _)| t == shown).max_by(|a, b| a.1.y.total_cmp(&b.1.y)).unwrap_or_else(|| panic!("{shown:?} is painted: {:?}", self.hl.text));
        *p + eframe::egui::vec2(3.0, 6.0)
    }

    fn key(&mut self, key: Key) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.hl.frame(&mut self.app, vec![ev(true)]);
        self.hl.frame(&mut self.app, vec![ev(false)]);
        self.hl.frames(&mut self.app, 3);
    }

    fn type_text(&mut self, s: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(s.to_string())]);
        self.hl.frames(&mut self.app, 2);
    }

    fn undo(&mut self) -> String {
        let mut text = self.text();
        assert!(self.app.undo.of(Path::new(NOTE)).undo(&mut text).is_some(), "a step to undo");
        text
    }

    fn toasted(&self) -> bool {
        self.app.toasts.iter().any(|(m, _)| m == NOT_SAVED)
    }

    /// The note's text with `modified:` back at its old value.
    fn unmoved(&self) -> String {
        let text = self.text();
        let line = text.lines().find(|l| l.starts_with("modified: ")).unwrap().to_string();
        text.replace(&line, &format!("modified: {OLD}"))
    }
}

// spec: EDIT-180
#[test]
fn edit_180_a_stamp_and_a_write_are_one_function_that_changes_nothing_when_the_value_is_the_same() {
    let old = text_of(OLD);
    let new = changed(&old, "done", &Value::Checkbox(true), 1_800_000_000).unwrap();
    assert_eq!(new.replace("done: true", "done: false").lines().filter(|l| !l.starts_with("modified")).collect::<Vec<_>>(), old.lines().filter(|l| !l.starts_with("modified")).collect::<Vec<_>>());
    assert_eq!(crate::note_props::modified(&new, None), Some(1_800_000_000), "modified is now");
    assert_eq!(changed(&old, "done", &Value::Checkbox(false), 1_800_000_000), None, "the same value: no write, no stamp");
    // a card that edits `modified:` itself keeps what was typed
    let typed = changed(&old, "modified", &Value::Text("yesterday".into()), 1_800_000_000).unwrap();
    assert!(typed.contains("modified: yesterday\n"), "{typed}");
    // a note without front matter gets one with the property and the stamp
    let fresh = changed("Body\n", "done", &Value::Checkbox(true), 1_800_000_000).unwrap();
    assert!(fresh.starts_with("---\ndone: true\nmodified: ") && fresh.ends_with("---\nBody\n"), "{fresh}");
}

// spec: EDIT-180
#[test]
fn edit_180_a_click_on_a_checkbox_writes_the_property_stamps_modified_and_is_one_undo_step() {
    let mut w = W::new("check", &[]);
    w.click_text("Edit");
    w.click("done");
    let now = w.text();
    assert_eq!(w.unmoved(), text_of(OLD).replace("done: false", "done: true"), "only the line of the property and the stamp");
    assert_ne!(crate::note_props::modified(&now, None), crate::note_props::parse_timestamp(OLD), "modified is the time of the edit");
    poll_until("the note is saved", || w.file() == w.text());
    assert!(!w.app.notes.get(Path::new(NOTE)).unwrap().dirty);
    // one step back is the note as it was, with its old stamp
    assert_eq!(w.undo(), text_of(OLD));
}

// spec: EDIT-180
#[test]
fn edit_180_a_number_and_a_text_are_written_when_the_field_loses_the_focus_and_escape_drops_the_typing() {
    let mut w = W::new("fields", &[]);
    w.click_text("Edit");
    // the number: replace 5 by 12 and leave with Enter
    let at = w.at("5");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.key(Key::End);
    w.key(Key::Backspace);
    w.type_text("12");
    assert_eq!(w.unmoved(), text_of(OLD), "nothing is written while the field is typed in");
    w.key(Key::Enter);
    assert_eq!(w.unmoved(), text_of(OLD).replace("n: 5", "n: 12"));
    // text that is no number is not written into a number
    let at = w.at("12");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.key(Key::End);
    w.type_text("x");
    w.key(Key::Enter);
    assert_eq!(w.unmoved(), text_of(OLD).replace("n: 5", "n: 12"));
    // the title: typing and Escape change nothing; typing and Enter write it, quoted where YAML needs it
    let at = w.at_card("Plan");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.key(Key::End);
    w.type_text(": two");
    w.key(Key::Escape);
    assert_eq!(w.unmoved(), text_of(OLD).replace("n: 5", "n: 12"));
    let at = w.at_card("Plan");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.key(Key::End);
    w.type_text(": two");
    w.key(Key::Enter);
    assert_eq!(w.unmoved(), text_of(OLD).replace("n: 5", "n: 12").replace("title: Plan", "title: \"Plan: two\""));
    // each write was a step of its own
    let mut text = w.text();
    let mut steps = 0;
    while w.app.undo.of(Path::new(NOTE)).undo(&mut text).is_some() {
        steps += 1;
    }
    assert!(steps >= 2, "{steps}");
    assert_eq!(text, text_of(OLD));
}

// spec: EDIT-180
#[test]
fn edit_180_a_list_adds_on_enter_and_on_comma_removes_with_the_cross_and_takes_the_last_back_on_backspace() {
    let mut w = W::new("list", &[]);
    w.click_text("Edit");
    let at = w.at("add");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.type_text("b, c");
    w.key(Key::Enter);
    assert_eq!(w.unmoved(), text_of(OLD).replace("tags: [a]", "tags: [a, b, c]"), "a flow list stays a flow list");
    // the field has the focus still: Backspace on an empty field takes the last chip back
    w.key(Key::Backspace);
    assert_eq!(w.unmoved(), text_of(OLD).replace("tags: [a]", "tags: [a, b]"));
    // the cross of the first chip
    let at = w.hl.text.iter().find(|(t, _)| t == "✕").map(|(_, p)| *p + eframe::egui::vec2(2.0, 4.0)).unwrap();
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    assert_eq!(w.unmoved(), text_of(OLD).replace("tags: [a]", "tags: [b]"));
}

// spec: EDIT-180
#[test]
fn edit_180_a_note_with_an_open_conflict_or_that_could_not_be_read_is_not_written_and_says_so() {
    let mut w = W::new("conflict", &[("Props (conflict 2026-11-21 1424).md", "# Other\n")]);
    w.click_text("Edit");
    w.click("done");
    assert!(w.toasted(), "the hint");
    w.hl.frames(&mut w.app, 10);
    assert_eq!(w.text(), text_of(OLD));
    assert_eq!(w.file(), text_of(OLD));
    assert!(w.app.undo.of(Path::new(NOTE)).undo(&mut text_of(OLD)).is_none(), "no step");
    // a note that was read wrongly is never written
    let mut w = W::new("unreadable", &[]);
    w.app.notes.get_mut(Path::new(NOTE)).unwrap().unreadable = Some("no access".into());
    w.app.set_property(Path::new(NOTE), "done", &Value::Checkbox(true));
    assert_eq!(w.text(), text_of(OLD));
    assert!(w.toasted());
    // and a note that changed since the card was drawn is changed by the new text only
    w.app.notes.get_mut(Path::new(NOTE)).unwrap().unreadable = None;
    w.app.set_property(Path::new(NOTE), "done", &Value::Checkbox(false));
    assert_eq!(w.text(), text_of(OLD), "the same value writes nothing");
}

fn settings_file(w: &W) -> String {
    std::fs::read_to_string(w.root.join(".shale/settings.json")).unwrap_or_default()
}

// spec: EDIT-182
#[test]
fn edit_182_a_name_typed_in_the_add_field_is_added_empty_at_the_end_and_the_menu_deletes_a_row() {
    let mut w = W::new("add", &[]);
    w.click_text("Edit");
    // the name completes from the names the notes of the vault use: `tags` is in this note, so it is not offered
    let at = w.at("Add property");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.type_text("due");
    w.key(Key::Enter);
    assert_eq!(w.unmoved(), text_of(OLD).replace("tags: [a]\n", "tags: [a]\ndue:\n"), "a text with no value is a bare key");
    assert!(!settings_file(&w).contains("property_types"), "text is what an empty value is: nothing is declared");
    assert_ne!(crate::note_props::modified(&w.text(), None), crate::note_props::parse_timestamp(OLD));
    // a name that is in the note already (case ignored) is not added again
    w.app.add_property(Path::new(NOTE), "DUE", crate::properties::PropType::Number);
    w.app.add_property(Path::new(NOTE), "bad: name", crate::properties::PropType::Number);
    assert_eq!(w.unmoved(), text_of(OLD).replace("tags: [a]\n", "tags: [a]\ndue:\n"));
    // a number is added empty and its type is declared in the vault's settings, which the card follows
    w.app.add_property(Path::new(NOTE), "Count", crate::properties::PropType::Number);
    w.hl.frames(&mut w.app, 4);
    assert!(w.text().contains("\nCount:\n"), "{}", w.text());
    assert!(settings_file(&w).contains("\"count\": \"number\""), "{}", settings_file(&w));
    assert!(w.hl.text.iter().any(|(t, _)| t == "Number"), "the row's type button: {:?}", w.hl.text);
    // delete: the menu of the row `done`
    let mut menus: Vec<_> = w.hl.text.iter().filter(|(s, _)| s == "⋯").map(|(_, p)| *p).collect();
    let done_y = w.at("done:").y;
    menus.sort_by(|a, b| (a.y - done_y).abs().total_cmp(&(b.y - done_y).abs()));
    let before = w.text();
    w.hl.click(&mut w.app, menus[0] + eframe::egui::vec2(3.0, 6.0), PointerButton::Primary);
    w.click_text("Delete property");
    assert_eq!(w.text().replace(w.text().lines().find(|l| l.starts_with("modified: ")).unwrap(), "M"), before.replace(before.lines().find(|l| l.starts_with("modified: ")).unwrap(), "M").replace("done: false\n", ""));
    // and it is one step of undo
    assert_eq!(w.undo(), before);
}

// spec: EDIT-183
#[test]
fn edit_183_a_type_chosen_for_a_name_is_kept_in_the_vault_settings_and_never_in_types_json() {
    use crate::properties::PropType;
    let types = r#"{"types": {"due": "date"}}"#;
    let mut w = W::new("declare", &[(".obsidian/types.json", types)]);
    w.app.declare_type("Flag", PropType::Checkbox);
    w.app.declare_type("due", PropType::Text);
    assert!(settings_file(&w).contains("\"flag\": \"checkbox\"") && !settings_file(&w).contains("\"due\""), "{}", settings_file(&w));
    assert_eq!(std::fs::read_to_string(w.root.join(".obsidian/types.json")).unwrap(), types, "Obsidian's file is never written");
    let prop_types = &w.app.vault.as_ref().unwrap().prop_types;
    assert_eq!((prop_types.get("flag"), prop_types.get("due")), (Some(PropType::Checkbox), Some(PropType::Date)), "types.json wins for a name both type");
    assert!(w.app.toasts.iter().any(|(m, _)| m.contains("types.json")), "{:?}", w.app.toasts);
    // the declaration is read again when the vault is opened
    let again = ShaleApp::build(Options { screenshot: None, vault: Some(w.root.to_path_buf()), view: None, keys: None }, false);
    assert_eq!(again.vdata.settings.property_types.get("flag").map(String::as_str), Some("checkbox"));
}

fn dates() -> String {
    format!("---\ncreated: {OLD}\nmodified: {OLD}\ndue: 2026-11-12\nat: 2026-11-12T14:30\nwhen: 12.11.2026\n---\n\nBody\n")
}

// spec: EDIT-181
#[test]
fn edit_181_a_date_is_typed_as_iso_or_picked_from_the_month_and_a_time_is_its_own_field() {
    let mut w = W::with("dates", &dates(), &[]);
    w.click_text("Edit");
    // a date written another way is text and is left alone; there is a picker for the two that are dates
    let t = w.hl.text.iter().filter(|(s, _)| s == "📅").count();
    assert_eq!(t, 4, "a picker each for created, modified, due and at (when is text): {:?}", w.hl.text);
    // typing a day that does not exist writes nothing; an ISO day does
    let at = w.at("2026-11-12");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.key(Key::End);
    w.key(Key::Backspace);
    w.key(Key::Backspace);
    w.type_text("9");
    w.key(Key::Enter);
    assert_eq!(w.unmoved(), dates(), "2026-11-9 is no ISO day");
    // the picker: a click on a day of the month writes that day, as ISO
    w.hl.frames(&mut w.app, 2);
    let at = w.hl.text.iter().filter(|(s, _)| s == "📅").nth(2).map(|(_, p)| *p + eframe::egui::vec2(3.0, 6.0)).unwrap();
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.click_text("20");
    assert_eq!(w.unmoved(), dates().replacen("due: 2026-11-12", "due: 2026-11-20", 1));
    // the time field of a date and time: the date part stays, and an hour that does not exist is not written
    let at = w.at("14:30");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.key(Key::End);
    w.key(Key::Backspace);
    w.type_text("5");
    w.key(Key::Enter);
    assert_eq!(w.unmoved(), dates().replacen("due: 2026-11-12", "due: 2026-11-20", 1).replacen("at: 2026-11-12T14:30", "at: 2026-11-12T14:35", 1));
    let at = w.at("14:35");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.key(Key::Home);
    w.type_text("9");
    w.key(Key::Enter);
    assert!(w.text().contains("at: 2026-11-12T14:35\n"), "914:35 is no time: {}", w.text());
    assert!(w.text().contains("when: 12.11.2026\n"), "a date written another way is left alone");
}

fn typed(rows: &str) -> String {
    format!("---\ncreated: {OLD}\nmodified: {OLD}\n{rows}---\n\nBody\n")
}

// spec: EDIT-182
#[test]
fn edit_182_a_type_chosen_for_a_row_converts_its_value_where_that_is_safe_in_one_undo_step() {
    use crate::properties::PropType;
    let note = typed("count: \"3\"\nyes: yes\nno: No\nsingle: one\nday: 2026-11-12\nstamp: 2026-11-12T14:30\nitems: [a, b]\n");
    let mut w = W::with("convert", &note, &[]);
    for (key, ty, want) in [
        ("count", PropType::Number, "count: 3\n"),
        ("yes", PropType::Checkbox, "yes: true\n"),
        ("no", PropType::Checkbox, "no: false\n"),
        ("single", PropType::List, "single:\n  - one\n"),
        ("day", PropType::Date, "day: 2026-11-12\n"),
        ("stamp", PropType::DateTime, "stamp: 2026-11-12T14:30\n"),
    ] {
        let before = w.text();
        w.app.set_property_type(Path::new(NOTE), key, ty);
        assert!(w.text().contains(want), "{key} as {ty:?}: {}", w.text());
        assert_eq!(w.app.vdata.settings.property_types.get(key).map(String::as_str), Some(ty.name()), "the type is declared too");
        if before != w.text() {
            // each conversion is one undo step of the note, and the stamp is part of it
            assert_eq!(w.undo(), before, "{key}");
        }
    }
    // a list of several items is not made text
    let before = w.text();
    w.app.set_property_type(Path::new(NOTE), "items", PropType::Text);
    assert_eq!(w.text(), before, "several items stay a list");
}

// spec: EDIT-182
#[test]
fn edit_182_a_value_that_does_not_read_as_the_chosen_type_is_left_and_the_row_says_why() {
    use crate::properties::PropType;
    let note = typed("word: hello\nday: 2026-11-12\nitems: [a, b]\n");
    let mut w = W::with("left", &note, &[]);
    for (key, ty) in [("word", PropType::Checkbox), ("word", PropType::Date), ("day", PropType::DateTime), ("items", PropType::Number)] {
        w.app.set_property_type(Path::new(NOTE), key, ty);
        assert_eq!(w.text(), note, "{key} as {ty:?} is left as written");
    }
    // the row of a declared type that the value does not fit says so
    w.app.set_property_type(Path::new(NOTE), "word", PropType::Number);
    w.click_text("Edit");
    w.hl.frames(&mut w.app, 3);
    assert!(w.hl.text.iter().any(|(t, _)| t.contains("it is not a number")), "{:?}", w.hl.text);
}

const OTTO: &str = "---\ntype: person\nsource: zammad\nzammad-account: Work\nname: Otto\ncreated: 2026-01-02T03:04:05+01:00\nown-contact-possible:\n  - \"[[Adressbuch/A/Otto|Otto]]\"\n  - \"[[Adressbuch/B/Otto|Otto]]\"\n---\n\n# Otto\n\n## My notes\nMeine Notiz.\n";
const POSSIBLE: &str = "own-contact-possible:\n  - \"[[Adressbuch/A/Otto|Otto]]\"\n  - \"[[Adressbuch/B/Otto|Otto]]\"\n";
const OWN_OTTO: &str = "---\ntype: person\n---\n\n# Otto\n";

fn otto(tag: &str) -> W {
    W::with(tag, OTTO, &[("Adressbuch/A/Otto.md", OWN_OTTO), ("Adressbuch/B/Otto.md", OWN_OTTO)])
}

fn painted(w: &W, shown: &str) -> bool {
    w.hl.text.iter().any(|(t, _)| t == shown)
}

// spec: ZAM-064, ZAM-066, ZAM-065
#[test]
fn zam_064_confirm_on_a_possible_match_makes_the_link_manual_in_the_zammad_note_only_and_the_view_follows() {
    let mut w = otto("zammad-confirm");
    assert!(painted(&w, "Possible own contact:") && painted(&w, "Reject"));
    w.click_text("Confirm");
    w.hl.frames(&mut w.app, 10);
    let want = OTTO.replace(POSSIBLE, "own-contact: \"[[Adressbuch/A/Otto|Otto]]\"\nown-contact-match: manual\n");
    assert_eq!(w.text(), want, "the keys of the matching only; the text and the other keys stay, and `modified:` is not added");
    poll_until("the note is saved", || w.file() == w.text());
    assert!(painted(&w, "Own contact:") && painted(&w, "(linked by you)") && !painted(&w, "Confirm"), "{:?}", w.hl.text);
    assert_eq!(std::fs::read_to_string(w.root.join("Adressbuch/A/Otto.md")).unwrap(), OWN_OTTO, "no own note was written (ZAM-067)");
    // one undo step: back to the possible match
    assert_eq!(w.undo(), OTTO);
}

// spec: ZAM-064, ZAM-066
#[test]
fn zam_064_reject_writes_own_contact_none_and_the_view_says_so() {
    let mut w = otto("zammad-reject");
    w.click_text("Reject");
    w.hl.frames(&mut w.app, 10);
    assert_eq!(w.text(), OTTO.replace(POSSIBLE, "own-contact: none\n"));
    poll_until("the note is saved", || w.file() == w.text());
    assert!(painted(&w, "Own contact: none (you rejected the match)") && !painted(&w, "Reject"), "{:?}", w.hl.text);
    // a note that cannot be written is left as it is
    let mut w = otto("zammad-unreadable");
    w.app.notes.get_mut(Path::new(NOTE)).unwrap().unreadable = Some("no access".into());
    w.app.match_contact(Path::new(NOTE), &crate::contacts::matching::Decision::Reject);
    assert_eq!(w.text(), OTTO);
    assert!(w.toasted());
}

// spec: EDIT-477, EDIT-478
#[test]
fn edit_478_changing_the_type_of_a_property_that_holds_one_link_keeps_its_brackets() {
    let note = format!("---\ncreated: {OLD}\nfriend: [[Anna]]\n---\n\nBody\n");
    let mut w = W::with("link-type", &note, &[]);
    w.app.set_property_type(Path::new(NOTE), "friend", PropType::Text);
    assert!(!w.text().contains("friend: Anna"), "{}", w.text());
    let read = crate::markdown::front_matter_values(&w.text());
    assert_eq!(read.iter().find(|(k, _)| k == "friend").unwrap().1, ["[[Anna]]"], "{}", w.text());
}

/// The note with another title, as a sync writes it while the card is open.
fn synced(w: &mut W) -> String {
    let now = w.text().replacen("title: Plan\n", "title: Synced\n", 1);
    w.app.notes.get_mut(Path::new(NOTE)).unwrap().text = now.clone().into();
    // (the tab and the title line show the title as the index knows it)
    w.app.vault.as_mut().unwrap().set_note_text(Path::new(NOTE), &now);
    w.hl.frames(&mut w.app, 2);
    now
}

// spec: EDIT-510
#[test]
fn edit_510_a_field_nobody_typed_in_takes_a_synced_value_and_writes_nothing_when_it_is_left() {
    for leave in [Key::Enter, Key::Tab, Key::Escape] {
        let mut w = W::new("synced-untouched", &[]);
        w.click_text("Edit");
        let at = w.at_card("Plan");
        w.hl.click(&mut w.app, at, PointerButton::Primary);
        // the break: in `field` leave out the filter of a text that is the one it began with
        let now = synced(&mut w);
        assert_eq!(w.hl.text.iter().filter(|(t, _)| t == "Plan").count(), 0, "the field shows the new value: {:?}", w.hl.text);
        w.key(leave);
        assert_eq!(w.text(), now, "{leave:?}");
    }
}

// spec: EDIT-510
#[test]
fn edit_510_typed_text_is_not_written_over_a_synced_value_and_stays_in_the_field_until_it_is_left_again() {
    let mut w = W::new("synced-typed", &[]);
    w.click_text("Edit");
    let at = w.at_card("Plan");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.key(Key::End);
    w.type_text("ned");
    let now = synced(&mut w);
    // the break: in `field` write also when the property is not what the typing began with
    w.key(Key::Enter);
    assert_eq!(w.text(), now, "the synced value stays");
    let said = crate::i18n::tr_args("property-changed-meanwhile", &[("value", "Synced")]);
    assert!(w.hl.text.iter().any(|(t, _)| *t == said), "both values are shown: {:?}", w.hl.text);
    // the person saw both: leaving the field once more writes the typed one
    let at = w.at_card("Planned");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.key(Key::Enter);
    assert!(w.text().contains("title: Planned\n"), "{}", w.text());
    assert!(!w.hl.text.iter().any(|(t, _)| *t == said), "nothing is left to say");
}

// spec: EDIT-510
#[test]
fn edit_510_an_entry_added_to_a_list_goes_to_the_entries_a_sync_wrote() {
    let mut w = W::new("synced-list", &[]);
    w.click_text("Edit");
    let at = w.at_card("add");
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.type_text("mine");
    // the break: in `list` keep the entries from when the field got the keyboard
    let now = w.text().replacen("tags: [a]\n", "tags: [a, synced]\n", 1);
    w.app.notes.get_mut(Path::new(NOTE)).unwrap().text = now.into();
    w.hl.frames(&mut w.app, 2);
    w.key(Key::Enter);
    let text = w.text();
    assert!(["a", "synced", "mine"].iter().all(|t| text.split("---").nth(1).unwrap().contains(t)), "{text}");
}
