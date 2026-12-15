//! A mail imported again, in a vault (ADDON-012, OWN-001 to OWN-019, #1396): the note is found by what it says, brought up to date by the rule of the person's own text,
//! and what the person wrote in it stays.

use super::*;
use crate::mail::Mail;
use crate::own::blocks::{CLOSE, OPEN};

fn options() -> Options {
    Options { folder: PathBuf::new(), addons_folder: "addons".into(), mail_free: "Mails".into(), people_dir: "Adressbuch".into(), ..Default::default() }
}

fn mail(id: &str, text: &str) -> Item {
    email_item(Mail { subject: "Plans".into(), from: "a@example.org".into(), message_id: format!("<{id}@example.org>"), text: text.into(), ..Default::default() }, ("m.eml".into(), b"x".to_vec()))
}

fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("import-own-{tag}"));
    (Vault::open(&d).unwrap(), d)
}

fn run(v: &mut Vault, item: &Item) -> PathBuf {
    let done = import(v, std::slice::from_ref(item), &options());
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    v.rescan();
    done.notes[0].clone()
}

/// The item as the dialog shows it the second time: spotted, and ticked again.
fn again_item(v: &Vault, item: &Item) -> Item {
    let mut items = vec![item.clone()];
    mark_duplicates(v, &mut items);
    assert!(items[0].already.is_some(), "the note is spotted");
    items[0].include = true;
    items.remove(0)
}

fn copies(v: &Vault) -> usize {
    let mut n = 0;
    let mut stack = vec![v.root.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if e.file_name().to_string_lossy().contains("(conflict") {
                n += 1;
            }
        }
    }
    n
}

fn notes_of_item(v: &Vault) -> usize {
    v.notes.values().filter(|n| n.text.contains("message-id:")).count()
}

// spec: ADDON-012, OWN-003, OWN-009, OWN-028
#[test]
fn addon_012_a_mail_imported_twice_makes_no_second_note_and_no_copy_and_changes_not_a_byte() {
    let (mut v, _d) = vault("twice");
    let item = mail("1", "first");
    let rel = run(&mut v, &item);
    let text = std::fs::read_to_string(v.abs(&rel)).unwrap();
    assert!(text.trim_end().lines().last().unwrap().starts_with("<!-- shale: check 1 sha256-64 front="), "{text}");
    let again = run(&mut v, &again_item(&v, &item));
    assert_eq!(again, rel);
    assert_eq!(std::fs::read_to_string(v.abs(&rel)).unwrap(), text);
    assert_eq!((notes_of_item(&v), copies(&v)), (1, 0));
}

// spec: ADDON-012, OWN-009, OWN-026, OWN-028
#[test]
fn addon_012_what_the_person_wrote_in_the_note_stays_when_the_mail_is_imported_again() {
    let (mut v, _d) = vault("edit");
    let rel = run(&mut v, &mail("1", "first"));
    let abs = v.abs(&rel);
    let text = std::fs::read_to_string(&abs).unwrap();
    std::fs::write(&abs, text.replace("first\n", "first\n\nMY COMMENT\n")).unwrap();
    v.rescan();
    let rel2 = run(&mut v, &again_item(&v, &mail("1", "second")));
    assert_eq!(rel2, rel);
    let now = std::fs::read_to_string(&abs).unwrap();
    assert!(now.contains("second") && !now.contains("first") && now.contains(&format!("{OPEN}\nMY COMMENT\n{CLOSE}")), "{now}");
    assert_eq!((notes_of_item(&v), copies(&v)), (1, 0), "a block, no copy");
}

// spec: ADDON-012, OWN-028
#[test]
fn addon_012_a_note_the_person_moved_since_the_dialog_is_still_the_note_and_another_file_at_its_old_path_is_not_touched() {
    let (mut v, _d) = vault("moved");
    let item = mail("1", "first");
    let rel = run(&mut v, &item);
    let again = again_item(&v, &item);
    let moved = PathBuf::from("Moved.md");
    std::fs::rename(v.abs(&rel), v.abs(&moved)).unwrap();
    std::fs::write(v.abs(&rel), "somebody else's file\n").unwrap();
    v.rescan();
    let changed = mail("1", "second");
    let mut again = again;
    again.source = changed.source;
    let done = import(&mut v, &[again], &options());
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    assert_eq!(done.notes, vec![moved.clone()]);
    assert!(std::fs::read_to_string(v.abs(&moved)).unwrap().contains("second"));
    assert_eq!(std::fs::read_to_string(v.abs(&rel)).unwrap(), "somebody else's file\n");
}

// spec: ADDON-012, OWN-028
#[test]
fn addon_012_two_notes_that_say_they_are_the_mail_the_first_by_path_is_updated_and_the_other_is_the_persons() {
    let (mut v, _d) = vault("two");
    let item = mail("1", "first");
    let rel = run(&mut v, &item);
    let text = std::fs::read_to_string(v.abs(&rel)).unwrap();
    std::fs::write(v.abs("Zz copy.md"), &text).unwrap();
    v.rescan();
    let mut again = item.clone();
    mark_duplicates(&v, std::slice::from_mut(&mut again));
    again.include = true;
    let mut changed = mail("1", "second");
    changed.already = again.already.clone();
    let done = import(&mut v, &[changed], &options());
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    assert!(std::fs::read_to_string(v.abs(&rel)).unwrap().contains("second"));
    assert_eq!(std::fs::read_to_string(v.abs("Zz copy.md")).unwrap(), text, "the other one is theirs");
}

// spec: ADDON-012, OWN-017, OWN-019, OWN-028
#[test]
fn addon_012_a_note_of_an_older_shale_has_no_line_and_is_copied_once_before_its_text_is_replaced() {
    let (mut v, _d) = vault("old");
    let rel = run(&mut v, &mail("1", "first"));
    let abs = v.abs(&rel);
    let plain = crate::own::line::take(&std::fs::read_to_string(&abs).unwrap(), &own_text::is_start).text;
    std::fs::write(&abs, plain.replace("first", "first, mine")).unwrap();
    v.rescan();
    run(&mut v, &again_item(&v, &mail("1", "second")));
    let now = std::fs::read_to_string(&abs).unwrap();
    assert!(now.contains("second") && !now.contains("mine"), "{now}");
    assert_eq!(copies(&v), 1, "the person's version is in the copy");
}

// spec: OWN-013, IMP-070, OWN-028
#[test]
fn own_013_the_thread_link_of_a_neighbour_is_no_edit_of_it() {
    let (mut v, _d) = vault("thread");
    let first = mail("1", "first");
    let rel = run(&mut v, &first);
    let abs = v.abs(&rel);
    let before = std::fs::read_to_string(&abs).unwrap();
    assert!(v.edit_note(&rel, |t| own_text::set_link(t, "next", "\"[[B]]\"")).unwrap());
    let linked = std::fs::read_to_string(&abs).unwrap();
    assert!(linked.contains("next: \"[[B]]\"\n") && linked != before);
    v.rescan();
    // the mail again, with its link: nothing to write, and the front matter is not an edit of the person's
    let rel2 = run(&mut v, &again_item(&v, &mail("1", "second")));
    assert_eq!(rel2, rel);
    let now = std::fs::read_to_string(&abs).unwrap();
    assert!(now.contains("second") && now.contains("next: \"[[B]]\"") && !now.contains(OPEN), "{now}");
    assert_eq!(copies(&v), 0);
}
