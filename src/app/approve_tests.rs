//! The list, the answers and the hooks of the values that wait (#1499), in the window. The answers themselves are tested without it in
//! `people/waiting/answer_tests.rs`, the merge in `gitsync`.

use super::group_update_tests::W;
use crate::app::View;
use crate::git::TreeGuard;
use crate::people::waiting::answer::Answer;
use crate::people::waiting::{store, Entry};
use crate::unlinked::Mode;
use std::path::{Path, PathBuf};

const ANNA: &str = "Adressbuch/Anna.md";
const BEN: &str = "Adressbuch/Ben.md";

fn person(city: &str) -> String {
    format!("---\ntype: person\ncity: {city}\nphones: \"1\"\ncreated: 2026-01-01T10:00:00+01:00\n---\n\n# Anna\n")
}

/// A waiting value of `note`, as a merge writes it.
fn wait(w: &W, note: &str, field: &str, value: &str) -> PathBuf {
    let record = store::Record { note: PathBuf::from(note), identities: vec![], field: field.into(), source: "laptop".into(), day: "2026-12-01".into(), kind: store::Kind::Field { value: value.into(), against: "x".into() } };
    store::add(TreeGuard::shared_test(), &w.dir, Path::new("Adressbuch"), &record).unwrap().0
}

/// A window on Anna in Kiel, with a waiting city.
fn anna(tag: &str) -> (W, PathBuf) {
    let w = W::with(tag, &[(ANNA, &person("Kiel"))]);
    let file = wait(&w, ANNA, "city", "Bonn");
    (w, file)
}

fn entries(w: &mut W) -> Vec<Entry> {
    w.app.waiting_read();
    w.app.unlinked.approve.entries.to_vec()
}

/// Is a plain text shown (a button is found by its label)?
fn seen(w: &mut W, text: &str) -> bool {
    !w.hl.labels(&mut w.app, text).is_empty()
}

fn show(w: &mut W) {
    w.app.unlinked.mode = Mode::ToApprove;
    w.app.show_view(View::Unlinked, false);
    w.app.waiting_read();
    w.hl.frames(&mut w.app, 3);
}

fn there(w: &W, rel: &Path) -> bool {
    w.dir.join(rel).exists()
}

// spec: NAV-083, PPL-063
#[test]
fn nav_083_the_view_counts_the_open_entries_and_draws_both_values_with_their_answers() {
    let (mut w, _) = anna("approve-view");
    show(&mut w);
    for label in ["To approve (1)", "city: in the note: Kiel  →  waiting: Bonn", "Take new value", "Keep mine"] {
        assert!(seen(&mut w, label), "{label}");
    }
    let at = w.hl.find_label(&mut w.app, "Take new value").center();
    w.hl.click(&mut w.app, at, eframe::egui::PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(w.read(ANNA).contains("city: Bonn"), "{}", w.read(ANNA));
    w.app.waiting_read();
    w.hl.frames(&mut w.app, 2);
    assert!(seen(&mut w, "To approve (0)") && seen(&mut w, "Nothing waits for your answer."), "the count follows the answer");
}

// spec: NAV-083
#[test]
fn nav_083_five_hundred_entries_draw_only_the_rows_in_view() {
    let notes: Vec<(String, String)> = (0..500).map(|i| (format!("Adressbuch/P{i:03}.md"), person("Kiel"))).collect();
    let more: Vec<(&str, &str)> = notes.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let mut w = W::with("approve-many", &more);
    for (rel, _) in &more {
        wait(&w, rel, "city", "Bonn");
    }
    show(&mut w);
    assert_eq!(w.app.unlinked.approve.entries.len(), 500);
    let drawn = w.app.unlinked.rects.iter().filter(|(n, _)| n.starts_with("row:")).count();
    assert!(drawn > 0 && drawn < 60, "{drawn} rows drawn");
}

// spec: PPL-068, NAV-032
// the break: in `waiting_keys` take `self.pane_has_keys() &&` out
#[test]
fn ppl_068_ctrl_z_in_another_pane_takes_no_answer_back() {
    let (mut w, _) = anna("approve-pane-keys");
    show(&mut w);
    let list = entries(&mut w);
    w.app.waiting_answer(&list, Answer::Take);
    w.app.open_in_split_right(View::calendar());
    w.hl.frames(&mut w.app, 3);
    assert!(w.read(ANNA).contains("city: Bonn"), "{}", w.read(ANNA));
    let undo = || eframe::egui::Event::Key { key: eframe::egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: eframe::egui::Modifiers::COMMAND };
    w.hl.frame(&mut w.app, vec![undo()]);
    w.hl.frames(&mut w.app, 3);
    assert!(w.read(ANNA).contains("city: Bonn"), "the answer stays: {}", w.read(ANNA));
    w.app.focus_pane(0);
    w.hl.frames(&mut w.app, 3);
    w.hl.frame(&mut w.app, vec![undo()]);
    w.hl.frames(&mut w.app, 3);
    assert!(w.read(ANNA).contains("city: Kiel"), "with its pane focused it is taken back: {}", w.read(ANNA));
}

// spec: PPL-064, PPL-068
#[test]
fn ppl_064_an_answer_to_an_open_note_goes_through_its_buffer_and_the_undo_brings_every_byte_back() {
    let (mut w, file) = anna("approve-open");
    w.app.open(Path::new(ANNA), false);
    w.hl.frames(&mut w.app, 2);
    let (before, bytes) = (w.read(ANNA), std::fs::read(w.dir.join(&file)).unwrap());
    let list = entries(&mut w);
    w.app.waiting_answer(&list, Answer::Take);
    assert!(w.read(ANNA).contains("city: Bonn") && w.buffer(ANNA).contains("city: Bonn") && !there(&w, &file));
    assert!(entries(&mut w).is_empty());
    w.app.waiting_undo();
    assert_eq!(w.read(ANNA), before);
    assert_eq!(std::fs::read(w.dir.join(&file)).unwrap(), bytes);
    assert_eq!(entries(&mut w), list);
}

// spec: PPL-064
#[test]
fn ppl_064_a_note_another_program_changed_after_the_list_was_drawn_is_not_written() {
    for open in [false, true] {
        let (mut w, file) = anna("approve-elsewhere");
        if open {
            w.app.open(Path::new(ANNA), false);
            w.hl.frames(&mut w.app, 2);
        }
        let list = entries(&mut w);
        std::fs::write(w.dir.join(ANNA), person("Ulm")).unwrap();
        w.app.waiting_answer(&list, Answer::Take);
        assert_eq!(w.read(ANNA), person("Ulm"), "open: {open}");
        assert!(there(&w, &file), "open: {open}: the value still waits");
    }
}

// spec: PPL-068
#[test]
fn ppl_068_an_undo_after_a_later_edit_keeps_the_edit_and_the_value_waits_again() {
    let (mut w, file) = anna("approve-later");
    let list = entries(&mut w);
    w.app.waiting_answer(&list, Answer::Take);
    let later = format!("{}\nWritten later.\n", w.read(ANNA).replace("city: Bonn", "city: Ulm"));
    std::fs::write(w.dir.join(ANNA), &later).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.waiting_undo();
    assert_eq!(w.read(ANNA), later);
    assert!(there(&w, &file));
    assert_eq!(entries(&mut w).len(), 1, "it is a question again");
}

// spec: NAV-084, PPL-068
#[test]
fn nav_084_several_answers_write_each_note_once_and_one_failing_note_leaves_only_its_rows() {
    let mut w = W::with("approve-bulk", &[(ANNA, &person("Kiel")), (BEN, &person("Kiel"))]);
    let mut files = vec![];
    for (note, field) in [(ANNA, "city"), (ANNA, "title"), (BEN, "city")] {
        files.push(wait(&w, note, field, "Bonn"));
    }
    let list = entries(&mut w);
    assert_eq!(list.len(), 3);
    std::fs::write(w.dir.join(BEN), person("Ulm")).unwrap();
    w.app.waiting_answer(&list, Answer::Take);
    let anna = w.read(ANNA);
    assert!(anna.contains("city: Bonn") && anna.contains("title: Bonn"), "{anna}");
    assert_eq!(w.read(BEN), person("Ulm"));
    assert!(!there(&w, &files[0]) && !there(&w, &files[1]) && there(&w, &files[2]));
    assert_eq!(w.app.unlinked.approve.reasons.len(), 1);
    // several answers are one undo step
    w.app.waiting_undo();
    assert_eq!(w.read(ANNA), person("Kiel"));
    assert!(files.iter().all(|f| there(&w, f)));
}

// spec: PPL-064
#[test]
fn ppl_064_a_stop_between_the_note_and_the_waiting_file_leaves_no_question_and_one_value() {
    let (mut w, file) = anna("approve-stop");
    // the note was written and the program ended before the file was removed
    std::fs::write(w.dir.join(ANNA), person("Bonn")).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    assert!(entries(&mut w).is_empty());
    assert!(!there(&w, &file));
    assert_eq!(w.read(ANNA), person("Bonn"));
}

// spec: PPL-064
#[test]
fn ppl_064_a_value_only_in_the_open_buffer_does_not_remove_the_waiting_file() {
    let (mut w, file) = anna("approve-buffer");
    w.dirty_edit(Path::new(ANNA), |t| t.replace("city: Kiel", "city: Bonn"));
    assert!(entries(&mut w).is_empty(), "the buffer holds it");
    assert!(there(&w, &file), "the disk does not: the value stays");
}

// spec: PPL-067
#[test]
fn ppl_067_a_rename_and_a_move_in_shale_take_the_waiting_value_along() {
    let (mut w, file) = anna("approve-rename");
    w.app.rename_path(Path::new(ANNA), Path::new("Adressbuch/Anna B.md")).unwrap();
    assert_eq!(entries(&mut w).iter().map(|e| (e.note.clone(), e.missing)).collect::<Vec<_>>(), [(PathBuf::from("Adressbuch/Anna B.md"), false)]);
    std::fs::create_dir_all(w.dir.join("Adressbuch/Team")).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.move_into(Path::new("Adressbuch/Anna B.md"), Path::new("Adressbuch/Team")).unwrap();
    assert_eq!(entries(&mut w)[0].note, PathBuf::from("Adressbuch/Team/Anna B.md"));
    w.app.rename_path(Path::new("Adressbuch/Team"), Path::new("Adressbuch/Friends")).unwrap();
    assert_eq!(entries(&mut w)[0].note, PathBuf::from("Adressbuch/Friends/Anna B.md"));
    assert!(there(&w, &file));
}

// spec: PPL-067
#[test]
fn ppl_067_a_deletion_removes_the_values_it_named_and_only_once_the_note_is_gone() {
    let (mut w, file) = anna("approve-delete");
    entries(&mut w);
    let named = w.app.waiting_of(Path::new(ANNA));
    assert_eq!(named.len(), 1);
    // the note is still there (the trash refused): nothing goes
    w.app.waiting_deleted(&w.app.sync.tree.hold(), Path::new(ANNA), &named);
    assert!(there(&w, &file));
    w.app.start_trash(Path::new(ANNA), named);
    w.app.finish_move_job();
    assert!(!there(&w, &file));
}

// spec: PPL-067
#[test]
fn ppl_067_a_missing_note_is_shown_and_only_discarded_after_asking() {
    let (mut w, file) = anna("approve-missing");
    std::fs::remove_file(w.dir.join(ANNA)).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    show(&mut w);
    assert!(seen(&mut w, "The note is missing."));
    let at = w.hl.find_label(&mut w.app, "Discard").center();
    w.hl.click(&mut w.app, at, eframe::egui::PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(there(&w, &file), "asked first");
    let at = w.hl.find_label(&mut w.app, "Discard them").center();
    w.hl.click(&mut w.app, at, eframe::egui::PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(!there(&w, &file));
}

// spec: PPL-060, PPL-061
#[test]
fn ppl_061_the_view_names_a_waiting_file_it_cannot_read_and_leaves_it() {
    let (mut w, _) = anna("approve-damaged");
    let bad = w.dir.join("Adressbuch/.waiting/bad.json");
    std::fs::write(&bad, "not json").unwrap();
    show(&mut w);
    assert_eq!(w.app.unlinked.approve.problems.len(), 1);
    assert!(seen(&mut w, "Adressbuch/.waiting/bad.json: The waiting file cannot be read."));
    assert_eq!(std::fs::read_to_string(bad).unwrap(), "not json");
}

// spec: NAV-085
#[test]
fn nav_085_the_note_shows_the_waiting_value_without_writing_and_answers_it() {
    let (mut w, file) = anna("approve-card");
    let before = w.read(ANNA);
    w.app.open(Path::new(ANNA), false);
    w.app.waiting_read();
    w.hl.frames(&mut w.app, 4);
    assert!(seen(&mut w, "not accepted yet"));
    assert_eq!(w.read(ANNA), before, "showing writes nothing");
    let at = w.hl.find_label(&mut w.app, "Take new value").center();
    w.hl.click(&mut w.app, at, eframe::egui::PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(w.read(ANNA).contains("city: Bonn") && !there(&w, &file));
    assert!(entries(&mut w).is_empty(), "the list is empty too");
}

/// The titles of the hits of a search for `text`, with the values that wait.
fn found(w: &mut W, text: &str) -> Vec<(String, String)> {
    w.app.waiting_read();
    let v = w.app.vault.as_ref().unwrap();
    let query = crate::search_all::Query::picker(text);
    let never = std::sync::atomic::AtomicBool::new(false);
    let hits = crate::search_all::waiting_hits(&v.search_snapshot(), &w.app.search_worker.waiting, &query, &never);
    hits.into_iter().map(|h| (h.title, h.detail)).collect()
}

// spec: PPL-069
#[test]
fn ppl_069_a_waiting_value_is_found_with_the_words_not_accepted_yet_until_it_is_answered() {
    for answer in [Answer::Keep, Answer::Take] {
        let (mut w, _) = anna("approve-search");
        let hit = [("city: Bonn".to_string(), "Anna  ·  not accepted yet".to_string())];
        assert_eq!(found(&mut w, "bonn"), hit);
        assert_eq!(found(&mut w, "anna AND bonn"), hit);
        assert!(found(&mut w, "anna").is_empty(), "the value has none of it");
        let list = entries(&mut w);
        w.app.waiting_answer(&list, answer);
        assert!(found(&mut w, "bonn").is_empty(), "{answer:?}");
    }
}

// spec: PPL-061, PPL-063, ZAM-048
#[test]
fn zam_048_a_waiting_value_of_an_anonymized_note_is_neither_shown_nor_found() {
    let (mut w, file) = anna("approve-anonymized");
    let gone = "---\ntype: person\nzammad-anonymized: true\n---\n\n# Anna\n";
    std::fs::write(w.dir.join(ANNA), gone).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    show(&mut w);
    assert!(seen(&mut w, "city: The note was anonymized; the value is not shown."));
    assert!(w.hl.try_label(&mut w.app, "Take new value").is_none());
    assert!(found(&mut w, "bonn").is_empty());
    assert!(there(&w, &file) && w.read(ANNA) == gone);
}

// spec: PPL-061
#[test]
fn ppl_061_the_website_export_holds_no_waiting_value() {
    use crate::people::waiting::leak_fixture;
    use crate::site_export::test_support::{everything, Fixture};
    let f = Fixture::with("waiting-export", "\"all_notes\": true", &[(ANNA, "---\ntype: person\ncity: Kiel\n---\n# Anna\n")]);
    f.file("Home.md", &leak_fixture::linked(&f.dir));
    let all = everything(&f.export());
    // (the note's own links name the file: its path is text of the person's note, its content is not)
    assert!(all.contains("Anna") && !all.contains(leak_fixture::VALUE), "{all}");
}

// spec: PPL-068
#[test]
fn ppl_068_an_undo_that_ends_in_an_error_is_kept_for_another_try() {
    let (mut w, file) = anna("approve-undo-again");
    let entry = entries(&mut w);
    w.app.waiting_answer(&entry, Answer::Take);
    assert!(w.read(ANNA).contains("city: Bonn"));
    // a file where the folder of the waiting files was: it cannot be written back
    let folder = w.dir.join("Adressbuch/.waiting");
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "in the way").unwrap();
    w.app.waiting_undo();
    assert!(w.read(ANNA).contains("city: Bonn") && !there(&w, &file));
    std::fs::remove_file(&folder).unwrap();
    w.app.waiting_undo();
    assert!(w.read(ANNA).contains("city: Kiel") && there(&w, &file));
}

// spec: NAV-083
#[test]
fn nav_083_nothing_to_read_starts_no_job() {
    let mut w = W::with("approve-nothing", &[(ANNA, &person("Kiel"))]);
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.history.waiting.idle(), "no job was started");
    wait(&w, ANNA, "city", "Bonn");
    w.app.waiting_changed();
    w.hl.frames(&mut w.app, 3);
    assert!(!w.app.history.waiting.idle());
}

// spec: NAV-084, NAV-085
#[test]
fn nav_085_discard_at_the_card_asks_first() {
    let w_tag = "approve-card-discard";
    let note = "---\ntype: person\ncity: Anonym\ncontact-anonymized: 2026-01-01\n---\n# Anna\n";
    let mut w = W::with(w_tag, &[(ANNA, note)]);
    let file = wait(&w, ANNA, "city", "Bonn");
    w.app.open(Path::new(ANNA), false);
    w.app.waiting_read();
    w.hl.frames(&mut w.app, 4);
    for answer in ["Cancel", "Discard them"] {
        let at = w.hl.find_label(&mut w.app, "Discard").center();
        w.hl.click(&mut w.app, at, eframe::egui::PointerButton::Primary);
        w.hl.frames(&mut w.app, 3);
        assert!(there(&w, &file), "the click on Discard alone removes nothing");
        let at = w.hl.find_label(&mut w.app, answer).center();
        w.hl.click(&mut w.app, at, eframe::egui::PointerButton::Primary);
        w.hl.frames(&mut w.app, 3);
        assert_eq!(there(&w, &file), answer == "Cancel");
    }
}

// spec: PPL-061, BOOK-011
#[test]
fn ppl_061_the_book_of_the_whole_vault_holds_no_waiting_value_even_when_a_note_links_the_file() {
    use crate::people::waiting::leak_fixture;
    let w = W::with("approve-book", &[(ANNA, &person("Kiel"))]);
    std::fs::write(w.dir.join("Home.md"), leak_fixture::linked(&w.dir)).unwrap();
    let made = crate::pdf::book_export::export_folder_made(&w.dir, Path::new(""), crate::pdf::export::ExportOptions::for_note()).unwrap();
    let text = crate::script_pdf::page_text(&made.bytes);
    assert!(text.contains("Anna") && !text.contains(leak_fixture::VALUE), "{text}");
}

const TEAM: &str = "---\ntype: group\nmembers: []\n---\n\n> [!group] [[Team]]\n> - ~~[[Anna]]~~ (removed 2026-12-20)\n> - <mark style=\"background: #c6efce;\">[[Ben]] (added 2026-12-21)</mark>\n";

// spec: NAV-083, NAV-084, PPL-060
#[test]
fn nav_084_every_kind_of_row_has_its_buttons_and_mixed_kinds_offer_only_common_answers() {
    let source = "---\ntype: person\nsource: zammad\nphone: \"+49 30 2\"\nown-contact: \"[[Adressbuch/Anna]]\"\n---\n";
    let mut w = W::with("approve-kinds", &[(ANNA, &person("Kiel")), ("Adressbuch/Anna Z.md", source), ("Adressbuch/Team.md", TEAM)]);
    wait(&w, ANNA, "city", "Bonn");
    show(&mut w);
    for label in ["Take new value", "Keep mine", "Add as second number", "Update the list", "Keep as it is", "Remove here too", "Keep this person"] {
        assert!(w.hl.try_label(&mut w.app, label).is_some(), "{label}");
    }
    let all = w.app.unlinked.approve.entries.to_vec();
    let pick = |f: &dyn Fn(&crate::people::waiting::What) -> bool| all.iter().find(|e| f(&e.what)).unwrap().clone();
    use crate::people::waiting::What;
    let field = pick(&|w| matches!(w, What::Stored { .. }));
    let number = pick(&|w| matches!(w, What::New { .. }));
    let block = pick(&|w| matches!(w, What::Block { .. }));
    w.app.unlinked.approve.checked = vec![field.clone(), number.clone()];
    assert_eq!(w.app.unlinked.approve.common(), [Answer::Take, Answer::Keep]);
    w.app.unlinked.approve.checked = vec![field, block];
    assert!(w.app.unlinked.approve.common().is_empty());
}

// spec: NAV-083
#[test]
fn nav_083_the_message_after_a_sync_leads_to_the_view() {
    let (mut w, _) = anna("approve-sync");
    w.app.waiting_after_sync(1);
    w.hl.frames(&mut w.app, 3);
    let at = w.hl.find_label(&mut w.app, "Show").center();
    w.hl.click(&mut w.app, at, eframe::egui::PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.unlinked.mode == Mode::ToApprove);
}
