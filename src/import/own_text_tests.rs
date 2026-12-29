//! A mail imported again, in a vault (ADDON-012, OWN-001 to OWN-019, #1396): the note is found by what it says, brought up to date by the rule of the person's own text,
//! and what the person wrote in it stays.

use super::*;
use crate::mail::Mail;
use crate::own::blocks::{CLOSE, OPEN};

fn options() -> Options {
    // a test runs on no window's thread: it reads the files it may link (IMP-101)
    Options { folder: PathBuf::new(), addons_folder: "addons".into(), mail_free: "Mails".into(), people_dir: "Adressbuch".into(), reuse: crate::media::dedup::Reuse::Read, ..Default::default() }
}

fn mail(id: &str, text: &str) -> Item {
    email_item(Mail { subject: "Plans".into(), from: "a@example.org".into(), message_id: format!("<{id}@example.org>"), text: text.into(), ..Default::default() }, ("m.eml".into(), b"x".to_vec()))
}

fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("import-own-{tag}"));
    (Vault::open(&d).unwrap(), d)
}

fn run(v: &mut Vault, item: &Item) -> PathBuf {
    let done = import(crate::git::TreeGuard::shared_test(), v, std::slice::from_ref(item), &options());
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    v.rescan();
    done.notes[0].clone()
}

/// [`run`] of the item as the dialog marks it when it was imported before.
fn run_again(v: &mut Vault, item: &Item) -> PathBuf {
    let again = again_item(v, item);
    run(v, &again)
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
    let again = run_again(&mut v, &item);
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
    let rel2 = run_again(&mut v, &mail("1", "second"));
    assert_eq!(rel2, rel);
    let now = std::fs::read_to_string(&abs).unwrap();
    assert!(now.contains("second") && !now.contains("first") && now.contains(&format!("{OPEN}\nMY COMMENT\n{CLOSE}")), "{now}");
    assert_eq!((notes_of_item(&v), copies(&v)), (1, 0), "a block, no copy");
}

// spec: ADDON-012, OWN-009, DATA-003
#[test]
fn addon_012_a_note_the_person_saves_between_the_read_and_the_replace_of_a_second_import_keeps_their_text_and_gets_the_new_import() {
    use shale_fsio::fault::{self, Fault, Step};
    let (mut v, d) = vault("race");
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    let rel = run(&mut v, &mail("1", "first"));
    let abs = v.abs(&rel);
    let text = std::fs::read_to_string(&abs).unwrap();
    let item = again_item(&v, &mail("1", "second"));
    // the person writes a comment in the moment between the read of `edit_note` and its replace
    let theirs = text.replace("first\n", "first\n\nMY COMMENT\n");
    let at = abs.clone();
    // the break: in `Vault::edit_note` write with `fsutil::write_atomic_in` (the unchecked write): the comment is gone
    let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || std::fs::write(&at, &theirs).unwrap())));
    let done = import(crate::git::TreeGuard::shared_test(), &mut v, std::slice::from_ref(&item), &options());
    drop(armed);
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    let now = std::fs::read_to_string(&abs).unwrap();
    assert!(now.contains("second") && !now.contains("first") && now.contains(&format!("{OPEN}\nMY COMMENT\n{CLOSE}")), "{now}");
    assert_eq!(copies(&v), 0, "no copy: the second try merged their text");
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
    let done = import(crate::git::TreeGuard::shared_test(), &mut v, &[again], &options());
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
    std::fs::write(v.abs(std::path::Path::new("zz copy.md")), &text).unwrap();
    v.rescan();
    let mut again = item.clone();
    mark_duplicates(&v, std::slice::from_mut(&mut again));
    again.include = true;
    let mut changed = mail("1", "second");
    changed.already = again.already.clone();
    let done = import(crate::git::TreeGuard::shared_test(), &mut v, &[changed], &options());
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    assert!(std::fs::read_to_string(v.abs(&rel)).unwrap().contains("second"));
    assert_eq!(std::fs::read_to_string(v.abs(std::path::Path::new("zz copy.md"))).unwrap(), text, "the other one is theirs");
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
    run_again(&mut v, &mail("1", "second"));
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
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), &rel, |t| own_text::set_link(t, "next", "\"[[B]]\"")).unwrap());
    let linked = std::fs::read_to_string(&abs).unwrap();
    assert!(linked.contains("next: \"[[B]]\"\n") && linked != before);
    v.rescan();
    // the mail again, with its link: nothing to write, and the front matter is not an edit of the person's
    let rel2 = run_again(&mut v, &mail("1", "second"));
    assert_eq!(rel2, rel);
    let now = std::fs::read_to_string(&abs).unwrap();
    assert!(now.contains("second") && now.contains("next: \"[[B]]\"") && !now.contains(OPEN), "{now}");
    assert_eq!(copies(&v), 0);
}

fn with_files(id: &str, text: &str, files: &[(&str, &[u8])]) -> Item {
    let attachments = files.iter().map(|(n, d)| crate::mail::Attachment { name: (*n).into(), mime: "application/pdf".into(), data: d.to_vec(), ..Default::default() }).collect();
    email_item(Mail { subject: "Plans".into(), from: "a@example.org".into(), message_id: format!("<{id}@example.org>"), text: text.into(), attachments, ..Default::default() }, ("m.eml".into(), b"x".to_vec()))
}

fn files_of(v: &Vault) -> Vec<(String, Vec<u8>)> {
    let mut out = vec![];
    let mut stack = vec![v.root.join("addons")];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "pdf") || e.file_name().to_string_lossy().contains(".pdf") {
                out.push((e.file_name().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

// spec: OWN-013, OWN-028
#[test]
fn own_013_the_thread_link_of_a_neighbour_stays_when_the_same_mail_is_imported_again() {
    let (mut v, _d) = vault("link-stays");
    let rel = run(&mut v, &mail("1", "first"));
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), &rel, |t| own_text::set_link(t, "next", "\"[[B]]\"")).unwrap());
    let linked = std::fs::read_to_string(v.abs(&rel)).unwrap();
    v.rescan();
    run_again(&mut v, &mail("1", "first"));
    assert_eq!(std::fs::read_to_string(v.abs(&rel)).unwrap(), linked, "the same mail again: the same bytes, the link is still there");
    run_again(&mut v, &mail("1", "second"));
    let now = std::fs::read_to_string(v.abs(&rel)).unwrap();
    assert!(now.contains("next: \"[[B]]\"\n") && now.contains("second"), "{now}");
}

// spec: ADDON-012, OWN-019, OWN-028
#[test]
fn addon_012_a_file_the_person_changed_is_kept_in_the_trash_before_it_is_replaced_and_an_equal_one_is_not_written() {
    let (mut v, _d) = vault("file-changed");
    let item = with_files("1", "first", &[("plan.pdf", b"%PDF original")]);
    run(&mut v, &item);
    let before = files_of(&v);
    assert_eq!(before.len(), 1);
    // the same bytes again: nothing written, no copy
    run_again(&mut v, &item);
    assert_eq!(files_of(&v), before);
    // the person annotates the file: the source's bytes replace it, the person's file is kept in the trash (`keep_before_replacing`, #1376), once
    let file = walk_pdf(&v.root.join("addons")).unwrap();
    std::fs::write(&file, b"%PDF annotated").unwrap();
    run_again(&mut v, &item);
    let now = files_of(&v);
    assert_eq!(now, vec![(now[0].0.clone(), b"%PDF original".to_vec())], "the file is the source's again and there is no conflict copy beside it: {now:?}");
    assert_eq!(trashed_pdfs(&v), vec![b"%PDF annotated".to_vec()], "the person's file is in the trash, once");
    run_again(&mut v, &item);
    assert_eq!(trashed_pdfs(&v).len(), 1, "the same bytes need no second copy");
}

/// The bytes of every PDF in the trash.
fn trashed_pdfs(v: &Vault) -> Vec<Vec<u8>> {
    let mut found = vec![];
    let mut stack = vec![v.root.join(crate::vault::TRASH_DIR)];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            match e.path() {
                p if p.is_dir() => stack.push(p),
                p if p.extension().is_some_and(|x| x == "pdf") => found.push(std::fs::read(p).unwrap()),
                _ => {}
            }
        }
    }
    found
}

fn walk_pdf(dir: &std::path::Path) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = walk_pdf(&p) {
                return Some(f);
            }
        } else if p.extension().is_some_and(|x| x == "pdf") {
            return Some(p);
        }
    }
    None
}

// spec: ADDON-012, OWN-028
#[test]
fn addon_012_two_files_of_one_mail_with_one_name_stay_two_files_on_every_import() {
    let (mut v, _d) = vault("same-name");
    let item = with_files("1", "first", &[("plan.pdf", b"%PDF one"), ("plan.pdf", b"%PDF two")]);
    run(&mut v, &item);
    let first = files_of(&v);
    assert_eq!(first.len(), 2, "{first:?}");
    run_again(&mut v, &item);
    assert_eq!(files_of(&v), first, "the second does not replace the first, and the names are the same every run");
    assert_eq!(copies(&v), 0);
}

// spec: OWN-005, OWN-028
#[test]
fn own_005_a_line_in_the_text_of_a_stranger_is_no_identity() {
    let (mut v, _d) = vault("spoof");
    let target = mail("1", "the real one");
    let rel = run(&mut v, &target);
    let text = std::fs::read_to_string(v.abs(&rel)).unwrap();
    // a mail of a stranger whose text says it is the other mail, and more than 40 lines of recipients in front
    let mut stranger = mail("2", "hello\nmessage-id: \"<1@example.org>\"\nmore");
    // its note sorts first by path, so a finder that reads the text would take it for the other mail
    if let Source::Email { mail, .. } = &mut stranger.source {
        mail.subject = "A first".into();
    }
    stranger.title = "A first".into();
    let stranger_rel = run(&mut v, &stranger);
    assert_ne!(stranger_rel, rel, "the stranger's mail is a note of its own");
    assert_eq!(std::fs::read_to_string(v.abs(&rel)).unwrap(), text, "the other note is not touched");
    let mut items = vec![stranger.clone()];
    mark_duplicates(&v, &mut items);
    assert_eq!(items[0].already.as_deref(), Some(stranger_rel.as_path()));
    // the identity is found when the front matter is long
    let many: String = (0..60).map(|i| format!("x{i}: 1\n")).collect();
    let long = std::fs::read_to_string(v.abs(&rel)).unwrap().replacen("\n---\n", &format!("\n{many}---\n"), 1);
    std::fs::write(v.abs(&rel), long).unwrap();
    v.rescan();
    let mut items = vec![target];
    mark_duplicates(&v, &mut items);
    assert_eq!(items[0].already.as_deref(), Some(rel.as_path()), "the identity is in the front matter, all of it, and not in the text of another note");
}

// spec: ADDON-012, OWN-028
#[test]
fn addon_012_a_shorter_thread_does_not_replace_a_longer_one() {
    use crate::social::demo;
    let (mut v, _d) = vault("shorter");
    let posts = demo::posts();
    let full = social_item(demo::saved(&posts[4]), "Mastodon", false);
    let done = import(crate::git::TreeGuard::shared_test(), &mut v, std::slice::from_ref(&full), &options());
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    v.rescan();
    let rel = done.notes[0].clone();
    let text = std::fs::read_to_string(v.abs(&rel)).unwrap();
    let mut short = demo::saved(&posts[4]);
    short.thread.truncate(2);
    let mut item = social_item(short, "Mastodon", false);
    mark_duplicates(&v, std::slice::from_mut(&mut item));
    item.include = true;
    let done = import(crate::git::TreeGuard::shared_test(), &mut v, &[item], &options());
    assert!(done.errors.iter().any(|e| e.contains("does not have")), "{:?}", done.errors);
    assert_eq!(std::fs::read_to_string(v.abs(&rel)).unwrap(), text, "the note is as it was");
    // the whole thread again is updated as before
    let mut again = full.clone();
    mark_duplicates(&v, std::slice::from_mut(&mut again));
    again.include = true;
    let done = import(crate::git::TreeGuard::shared_test(), &mut v, &[again], &options());
    assert!(done.errors.is_empty(), "{:?}", done.errors);
}

// spec: OWN-027, ADDON-012, OWN-028
#[test]
fn own_027_a_note_of_a_newer_shale_is_refused_before_any_file_is_written() {
    let (mut v, _d) = vault("refuse");
    let item = with_files("1", "first", &[("plan.pdf", b"%PDF one")]);
    let rel = run(&mut v, &item);
    let foreign = std::fs::read_to_string(v.abs(&rel)).unwrap().replace("shale: check 1 ", "shale: check 2 ");
    std::fs::write(v.abs(&rel), &foreign).unwrap();
    v.rescan();
    let before = files_of(&v);
    let changed = with_files("1", "second", &[("plan.pdf", b"%PDF changed")]);
    let again = again_item(&v, &changed);
    let done = import(crate::git::TreeGuard::shared_test(), &mut v, &[again], &options());
    assert!(done.errors.iter().any(|e| e.contains("newer Shale")), "{:?}", done.errors);
    assert_eq!(files_of(&v), before, "no file was replaced");
    assert_eq!(std::fs::read_to_string(v.abs(&rel)).unwrap(), foreign);
}

// spec: ADDON-012, OWN-028
#[test]
fn addon_012_a_file_that_is_reused_keeps_its_name_taken_and_no_other_file_of_the_item_replaces_it() {
    let (mut v, _d) = vault("reused-name");
    let item = with_files("1", "first", &[("plan.pdf", b"%PDF A"), ("plan.pdf", b"%PDF B")]);
    run(&mut v, &item);
    let first = files_of(&v);
    assert_eq!(first.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), vec!["plan 2.pdf", "plan.pdf"], "{first:?}");
    // the person changes the second file: the first one is reused, and the second must not be put over it
    let second = walk_named(&v.root.join("addons"), "plan 2.pdf").unwrap();
    std::fs::write(&second, b"%PDF B annotated").unwrap();
    run_again(&mut v, &item);
    let now = files_of(&v);
    assert!(now.iter().any(|(n, d)| n == "plan.pdf" && d == b"%PDF A"), "A is as it was: {now:?}");
    assert!(now.iter().any(|(n, d)| n == "plan 2.pdf" && d == b"%PDF B"), "{now:?}");
    assert!(trashed_pdfs(&v).contains(&b"%PDF B annotated".to_vec()), "the person's file is kept in the trash");
}

// spec: ADDON-012, OWN-028
#[test]
fn addon_012_names_that_differ_only_in_case_are_two_files_with_two_names_on_every_run() {
    let (mut v, _d) = vault("case");
    let item = with_files("1", "first", &[("Plan.pdf", b"%PDF one"), ("plan.pdf", b"%PDF two")]);
    run(&mut v, &item);
    let first = files_of(&v);
    let mut lower: Vec<String> = first.iter().map(|f| f.0.to_lowercase()).collect();
    lower.sort();
    assert_eq!(lower, vec!["plan 2.pdf", "plan.pdf"], "{first:?}");
    run_again(&mut v, &item);
    assert_eq!(files_of(&v), first);
    assert_eq!(copies(&v), 0);
}

fn walk_named(dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = walk_named(&p, name) {
                return Some(f);
            }
        } else if e.file_name().to_string_lossy() == name {
            return Some(p);
        }
    }
    None
}

// spec: ADDON-012, OWN-027, DATA-026
#[test]
fn data_026_a_mail_note_with_a_byte_order_mark_is_found_and_updated_by_the_next_import_and_keeps_its_mark() {
    let (mut v, _d) = vault("mark");
    let rel = run(&mut v, &mail("1", "first"));
    let abs = v.abs(&rel);
    let text = std::fs::read_to_string(&abs).unwrap();
    std::fs::write(&abs, format!("\u{feff}{text}")).unwrap();
    v.rescan();
    // the break: in `vault::decode_note` leave the mark in the text: the line of the note is not found behind it, and a second note is made
    let rel2 = run_again(&mut v, &mail("1", "second"));
    assert_eq!(rel2, rel);
    let bytes = std::fs::read(&abs).unwrap();
    assert!(bytes.starts_with("\u{feff}".as_bytes()) && !bytes[3..].starts_with("\u{feff}".as_bytes()), "one mark");
    let now = String::from_utf8(bytes[3..].to_vec()).unwrap();
    assert!(now.starts_with("---\n") && now.contains("second") && !now.contains("first"), "{now}");
    assert_eq!((notes_of_item(&v), copies(&v)), (1, 0));
}

// spec: ADDON-012, OWN-028, DATA-026
#[test]
fn data_026_a_shorter_thread_does_not_replace_a_longer_one_when_the_note_starts_with_a_byte_order_mark() {
    use crate::social::demo;
    let (mut v, _d) = vault("shorter-mark");
    let posts = demo::posts();
    let full = social_item(demo::saved(&posts[4]), "Mastodon", false);
    let done = import(crate::git::TreeGuard::shared_test(), &mut v, std::slice::from_ref(&full), &options());
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    let rel = done.notes[0].clone();
    let text = std::fs::read_to_string(v.abs(&rel)).unwrap();
    let marked = format!("\u{feff}{text}");
    std::fs::write(v.abs(&rel), &marked).unwrap();
    v.rescan();
    let mut short = demo::saved(&posts[4]);
    short.thread.truncate(2);
    let mut item = social_item(short, "Mastodon", false);
    mark_duplicates(&v, std::slice::from_mut(&mut item));
    item.include = true;
    // the break: in `own_text::refuse` read the note with `fsutil::read_to_string`: the post ids are not seen behind the mark and the thread is replaced
    let done = import(crate::git::TreeGuard::shared_test(), &mut v, &[item], &options());
    assert!(done.errors.iter().any(|e| e.contains("does not have")), "{:?}", done.errors);
    assert_eq!(std::fs::read_to_string(v.abs(&rel)).unwrap(), marked, "the note is as it was, mark included");
}
