//! Where an imported mail, event or post goes (IMP-003, IMP-004, IMP-006, SOC-012, ADDON-006,
//! ADDON-009 to ADDON-013, ADDON-026): below its source folder in the addons folder, by its own
//! date, the files in `data/`; the Import dialog's folder box is a free subfolder of it.

use super::addon::{self, free_of, longest, of_items, target_within};
use super::*;
use crate::addons::layout;
use crate::source_folders::Source as Addon;

fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("import-addon-{tag}"));
    (Vault::open(&d).unwrap(), d)
}

fn options(free: &str) -> Options {
    // a test runs on no window's thread: it reads the files it may link (IMP-101)
    Options { addons_folder: "addons".into(), mail_free: free.into(), social_free: free.into(), keep_original: true, reuse: crate::media::dedup::Reuse::Read, ..Default::default() }
}

/// The sample mail of 2026-11-13 with its attachments ticked.
fn mail_item() -> Item {
    let raw = crate::mail::tests::sample_eml();
    let mut it = email_item(mail::parse(&raw), ("Neubau.eml".into(), raw));
    it.att_on = vec![true; it.att_on.len()];
    it
}

/// The same mail as the source says it now: its text was corrected.
fn corrected(mut items: Vec<Item>) -> Vec<Item> {
    for it in &mut items {
        if let Source::Email { mail, .. } = &mut it.source {
            mail.text.push_str("\n\nCorrected after the first import.");
        }
    }
    items
}

/// The files below `dir` (not the folders), relative to it with `/`, sorted.
fn files_below(dir: &Path) -> Vec<String> {
    let mut out = vec![];
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.push(rel_to_string(p.strip_prefix(dir).unwrap()));
            }
        }
    }
    out.sort();
    out
}

use crate::test_links::link_dir;

// spec: ADDON-009, ADDON-010, ADDON-011, IMP-003, IMP-004
#[test]
fn addon_009_a_mail_goes_to_its_dated_folder_and_its_files_to_data_not_to_z_media() {
    let (mut v, _d) = vault("mail");
    let items = vec![mail_item()];
    let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &options(""));
    assert!(errors.is_empty(), "{errors:?}");
    // the mail's own date (2026-11-13), not the day of the import
    let name = "2026-11-13 Neubau Hörsaal B – Pläne Stand 3";
    assert_eq!(notes, vec![PathBuf::from(format!("addons/Mail/2026/11/{name}.md"))]);
    let data = files_below(&v.root.join("addons/Mail/data"));
    assert!(data.iter().all(|f| f.starts_with(&format!("2026/11/{name} files/"))), "{data:?}");
    assert!(data.contains(&format!("2026/11/{name} files/Grundriß EG.pdf")) && data.contains(&format!("2026/11/{name} files/Neubau.eml")), "{data:?}");
    assert!(!v.root.join("z_media").exists(), "ADDON-011: nothing goes to z_media/");
    let text = std::fs::read_to_string(v.abs(&notes[0])).unwrap();
    assert!(text.contains(&format!("[[addons/Mail/data/2026/11/{name} files/Grundriß EG.pdf]]")), "{text}");
    assert!(text.contains(&format!("imported: {}\n", ymd_text(today_ymd()))), "the mark stays (IMP-076): {text}");
}

// spec: ADDON-010, IMP-003
#[test]
fn addon_010_an_event_goes_by_its_start_and_a_mail_without_a_date_by_the_month_of_now() {
    let (mut v, _d) = vault("event");
    let day = t::days_from_civil(2026, 3, 31);
    let e = Event { uid: "u1".into(), summary: "Late".into(), start: t::local_to_utc(day, 23 * 3600 + 30 * 60), end: t::local_to_utc(day, 23 * 3600 + 59 * 60), ..Default::default() };
    let mut dateless = mail::parse(&crate::mail::tests::sample_eml());
    dateless.date = None;
    let items = vec![event_item(e, "Work".into(), None), email_item(dateless, ("d.eml".into(), vec![]))];
    let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &options(""));
    assert!(errors.is_empty(), "{errors:?}");
    // 23:30 on the 31st is March in local time, whatever the zone is
    assert_eq!(notes[0], PathBuf::from("addons/Mail/2026/03/2026-03-31 Late.md"));
    let (y, m) = layout::current_month();
    assert!(notes[1].starts_with(format!("addons/Mail/{y:04}/{m:02}")), "{notes:?}");
}

// spec: ADDON-013, IMP-006
#[test]
fn addon_013_a_free_subfolder_comes_before_the_date_levels_and_a_taken_name_gets_a_number() {
    let (mut v, _d) = vault("free");
    let items = vec![mail_item()];
    let o = options("Projekte/Neubau B");
    let Imported { notes: first, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
    assert!(errors.is_empty(), "{errors:?}");
    let Imported { notes: second, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
    assert!(errors.is_empty(), "{errors:?}");
    let name = "2026-11-13 Neubau Hörsaal B – Pläne Stand 3";
    assert_eq!(first, vec![PathBuf::from(format!("addons/Mail/Projekte/Neubau B/2026/11/{name}.md"))]);
    // nothing is overwritten (DATA-013): the second note and its files folder have a number
    assert_eq!(second, vec![PathBuf::from(format!("addons/Mail/Projekte/Neubau B/2026/11/{name} 1.md"))]);
    // the files are in the source's data/, in one folder per note
    let files = files_below(&v.root.join("addons/Mail/data"));
    assert!(files.iter().any(|f| f.starts_with(&format!("2026/11/{name} files/"))) && files.iter().any(|f| f.starts_with(&format!("2026/11/{name} 1 files/"))), "{files:?}");
    // a free subfolder cannot be `data` (that is where the files go)
    let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &options("data"));
    assert!(notes.is_empty() && errors.len() == 1 && errors[0].contains("Mail import folder"), "{notes:?} {errors:?}");
}

// spec: ADDON-012, IMP-005
#[test]
fn addon_012_a_mail_imported_before_and_ticked_again_replaces_its_note_and_its_files() {
    let (mut v, _d) = vault("again");
    let items = vec![mail_item()];
    let Imported { notes: first, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &options("Alt"));
    assert!(errors.is_empty(), "{errors:?}");
    // the person moved the note within the source folder (same name) and wrote into it
    let name = first[0].file_name().unwrap().to_owned();
    let moved = PathBuf::from("addons/Mail/Neu/2026/11").join(&name);
    std::fs::create_dir_all(v.abs(&moved).parent().unwrap()).unwrap();
    v.rename(crate::git::TreeGuard::shared_test(), &first[0], &moved, true).unwrap();
    let edited = std::fs::read_to_string(v.abs(&moved)).unwrap()
        + "
my edit
";
    std::fs::write(v.abs(&moved), edited).unwrap();
    v.rescan();
    let mut again = items.clone();
    mark_duplicates(&v, &mut again);
    assert_eq!(again[0].already.as_deref(), Some(moved.as_path()), "found by its identity anywhere below the source folder");
    again[0].include = true;
    let Imported { notes, errors, touched, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &again, &options("Alt"));
    assert!(errors.is_empty(), "{errors:?}");
    // the same note, not a numbered one and not a new place; its text is the import's again
    assert_eq!(notes, vec![moved.clone()]);
    assert_eq!(touched, vec![moved.clone()], "the caller reloads an open buffer of it");
    let text = std::fs::read_to_string(v.abs(&moved)).unwrap();
    // the source says nothing new (the same mail again): the part stays as the person has it, in place and in no block (OWN-009: an edited part is updated only when the
    // source changed). The line that breaks it: `decide` answering Replace for `hn == s`
    assert!(text.starts_with("---\ntype: email\n") && text.contains("\nmy edit\n") && !text.contains(crate::own::blocks::OPEN), "{text}");
    let all = files_below(&v.root.join("addons/Mail"));
    assert_eq!(all.iter().filter(|f| f.ends_with(".md")).count(), 1, "no second note: {all:?}");
    // the files of the first import were replaced, not numbered
    assert!(all.iter().filter(|f| f.ends_with("Grundriß EG.pdf")).count() == 1, "{all:?}");
    assert!(all.iter().all(|f| !f.contains(" 1 files") && !f.contains("Grundriß EG 1")), "{all:?}");
}

// spec: ADDON-012, OWN-009
#[test]
fn addon_012_a_mail_whose_text_changed_at_the_source_replaces_the_part_and_the_persons_line_goes_into_a_block() {
    let (mut v, _d, again, note, _attachment, edited) = imported_and_edited("again-changed", false);
    let again = corrected(again);
    let Imported { errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &again, &options("Alt"));
    assert!(errors.is_empty(), "{errors:?}");
    let now = std::fs::read_to_string(v.abs(&note)).unwrap();
    let (outside, blocks) = crate::own::blocks::extract(&now, &own_text::is_start);
    assert!(now.contains("Corrected after the first import.") && !outside.contains("my edit"), "{now}");
    assert!(blocks.iter().any(|b| b.inner.contains("my edit")), "the person's line is in a block: {now}");
    let day = Path::new(crate::vault::TRASH_DIR).join(crate::today::today_string());
    assert_eq!(std::fs::read_to_string(v.abs(&day.join(&note))).unwrap(), edited, "the edited note is in the trash");
}

/// Import the sample mail, then change its note and its first attachment as a person would (a line of text, an annotated PDF), and ticked it again: the paths of
/// the note and of the attachment, the edited text and the annotated bytes.
fn imported_and_edited(tag: &str, annotate: bool) -> (Vault, test_dir::TestDir, Vec<Item>, PathBuf, PathBuf, String) {
    let (mut v, d) = vault(tag);
    let items = vec![mail_item()];
    let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &options("Alt"));
    assert!(errors.is_empty(), "{errors:?}");
    let note = notes[0].clone();
    let edited = std::fs::read_to_string(v.abs(&note)).unwrap() + "\nmy edit\n";
    std::fs::write(v.abs(&note), &edited).unwrap();
    let attachment = files_below(&v.root.join("addons/Mail/data")).into_iter().find(|f| f.ends_with("Grundriß EG.pdf")).map(|f| PathBuf::from("addons/Mail/data").join(f)).expect("the attachment is saved");
    if annotate {
        std::fs::write(v.abs(&attachment), b"annotated by the person").unwrap();
    }
    v.rescan();
    let mut again = items;
    mark_duplicates(&v, &mut again);
    again[0].include = true;
    (v, d, again, note, attachment, edited)
}

// spec: ADDON-012, DATA-017
#[test]
fn data_017_a_re_import_keeps_the_edited_note_and_attachment_in_the_trash_before_it_replaces_them() {
    let (mut v, _d, again, note, attachment, edited) = imported_and_edited("again-trash", true);
    let Imported { errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &again, &options("Alt"));
    assert!(errors.is_empty(), "{errors:?}");
    let day = Path::new(crate::vault::TRASH_DIR).join(crate::today::today_string());
    // the line that undoes the fix: remove the `keep_replaced_note` call of `import` and the copy of `addon::save`
    assert_eq!(std::fs::read_to_string(v.abs(&day.join(&note))).unwrap(), edited, "the edited note is in the trash");
    assert_eq!(std::fs::read(v.abs(&day.join(&attachment))).unwrap(), b"annotated by the person", "the annotated file is in the trash");
    // (the source did not change: the note keeps the person's line in place, OWN-009; the copy in the trash is a safeguard all the same, the file is replaced)
    let now = std::fs::read_to_string(v.abs(&note)).unwrap();
    assert!(now.contains("\nmy edit\n") && !now.contains(crate::own::blocks::OPEN), "{now}");
    assert_ne!(std::fs::read(v.abs(&attachment)).unwrap(), b"annotated by the person");
    // an import that writes the same files again keeps no second copy of them: nothing of them was edited since
    let copies = |v: &Vault| files_below(&v.root.join(crate::vault::TRASH_DIR)).into_iter().filter(|f| f.ends_with("Grundriß EG.pdf")).count();
    let before = copies(&v);
    let mut third = again.clone();
    mark_duplicates(&v, &mut third);
    third[0].include = true;
    let Imported { errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &third, &options("Alt"));
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(copies(&v), before, "the same bytes need no copy");
}

// spec: ADDON-012, DATA-017
#[test]
fn data_017_every_copy_is_made_before_anything_is_replaced_so_a_copy_that_fails_late_replaces_no_attachment() {
    let (mut v, _d, again, note, attachment, edited) = imported_and_edited("again-late-fail", true);
    // the copies of the attachments can be made, the copy of the note cannot: a file is where its trash folder should be
    let blocked = v.root.join(crate::vault::TRASH_DIR).join(crate::today::today_string()).join("addons/Mail");
    std::fs::create_dir_all(&blocked).unwrap();
    std::fs::write(blocked.join("Alt"), b"not a folder").unwrap();
    // the line that undoes the fix: save each file as it comes (the first version copied inside `addon::save`)
    let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &again, &options("Alt"));
    assert!(notes.is_empty(), "{notes:?}");
    assert!(errors.iter().any(|e| e.contains("a copy of the note could not be kept in the trash")), "{errors:?}");
    assert_eq!(std::fs::read(v.abs(&attachment)).unwrap(), b"annotated by the person", "no attachment was replaced");
    assert_eq!(std::fs::read_to_string(v.abs(&note)).unwrap(), edited);
}

// spec: ADDON-012, DATA-017
#[test]
fn data_017_the_files_an_item_saves_are_named_for_every_source_and_only_a_note_that_is_not_there_goes_without_a_copy() {
    // a mail names its ticked attachments and its original; the sources without a place below a source folder replace nothing
    let names: Vec<String> = files_to_put(&mail_item(), &options("")).into_iter().map(|(n, _)| n).collect();
    assert!(names.iter().any(|n| n == "Grundriß EG.pdf") && names.iter().any(|n| n == "Neubau.eml"), "{names:?}");
    for source in [Source::Files(vec![]), Source::Markdown { name: "a".into(), text: "x".into(), lift: false }] {
        assert!(addon::of_source(&source).is_none() && files_to_put(&Item { source, ..mail_item() }, &options("")).is_empty());
    }
    // a note that is not there needs no copy
    let d = test_dir::TestDir::new("import-addon-keep-none");
    addon::keep_before_replacing(crate::git::TreeGuard::shared_test(), &d, Path::new("addons/Mail/gone.md"), Path::new("addons/Mail/data"), &[]).unwrap();
    // one that cannot be looked at stops the item (a file where its folder should be)
    #[cfg(unix)]
    {
        std::fs::write(d.join("addons"), b"a file").unwrap();
        let e = addon::keep_before_replacing(crate::git::TreeGuard::shared_test(), &d, Path::new("addons/Mail/gone.md"), Path::new("addons/Mail/data"), &[]).unwrap_err();
        assert!(e.contains("could not be looked at"), "{e}");
    }
}

// spec: ADDON-012, DATA-017
#[test]
fn data_017_when_the_copy_cannot_be_kept_nothing_is_replaced() {
    let (mut v, _d, again, note, attachment, edited) = imported_and_edited("again-no-trash", true);
    // the trash cannot be made: a file is where its folder should be
    std::fs::write(v.root.join(crate::vault::TRASH_DIR), b"not a folder").unwrap();
    let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &again, &options("Alt"));
    assert!(notes.is_empty(), "{notes:?}");
    assert!(errors.iter().any(|e| e.contains("could not be kept in the trash")), "{errors:?}");
    assert_eq!(std::fs::read_to_string(v.abs(&note)).unwrap(), edited, "the edited note is as it was");
    assert_eq!(std::fs::read(v.abs(&attachment)).unwrap(), b"annotated by the person", "the annotated file is as it was");
    // only the note was edited: its copy cannot be kept either, and it is not replaced
    let (mut v, _d, again, note, _attachment, edited) = imported_and_edited("again-no-trash-note", false);
    std::fs::write(v.root.join(crate::vault::TRASH_DIR), b"not a folder").unwrap();
    let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &again, &options("Alt"));
    assert!(notes.is_empty(), "{notes:?}");
    assert!(errors.iter().any(|e| e.contains("a copy of the note could not be kept in the trash")), "{errors:?}");
    assert_eq!(std::fs::read_to_string(v.abs(&note)).unwrap(), edited);
}

// spec: ADDON-006, IMP-006, IMP-003
#[test]
fn addon_006_a_path_that_fails_on_use_stops_that_item_names_the_setting_and_writes_nothing() {
    let (mut v, d) = vault("refuse");
    let items = vec![mail_item()];
    // a typed free subfolder that leaves the source folder
    for bad in ["..", "../x", "C:/x", "a/../../b"] {
        let Imported { notes, files, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &options(bad));
        assert!(notes.is_empty() && files.is_empty(), "{bad}: {notes:?}");
        assert!(errors.len() == 1 && errors[0].contains("Mail import folder"), "{bad}: {errors:?}");
    }
    // an addons folder that is no folder name
    let o = Options { addons_folder: "../out".into(), ..options("") };
    let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
    assert!(notes.is_empty() && errors.len() == 1 && errors[0].contains("Addons folder"), "{errors:?}");
    // a saved post names its own setting
    let post = social_item(crate::social::demo::saved(&crate::social::demo::thread()[0]), "Mastodon", false);
    let Imported { errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &[post], &Options { social_free: "..".into(), ..options("") });
    assert!(errors.len() == 1 && errors[0].contains("Social import folder"), "{errors:?}");
    // a link inside the source folder that leads out of the vault: nothing is written through it
    let outside = test_dir::TestDir::new("import-addon-outside");
    std::fs::create_dir_all(d.join("addons/Mail")).unwrap();
    if link_dir(&outside, &d.join("addons/Mail/Escape")) {
        let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &options("Escape"));
        assert!(notes.is_empty() && errors.len() == 1 && errors[0].contains("Mail import folder"), "{notes:?} {errors:?}");
        assert!(files_below(&outside).is_empty(), "nothing was written outside the vault");
    }
    assert!(!d.join("addons/Mail/2026").exists() && !d.join("addons/Mail/data").exists(), "a refusal makes no folder");
    assert!(!d.join("z_media").exists());
}

// spec: SOC-012, ADDON-009, ADDON-010, ADDON-011
#[test]
fn soc_012_a_saved_post_goes_below_the_social_folder_by_its_date_and_its_pictures_to_data() {
    let (mut v, _d) = vault("post");
    let posts = crate::social::demo::thread();
    let items = vec![social_item(crate::social::demo::saved(&posts[0]), "Mastodon", false)];
    let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &Options { social_free: "Feeds".into(), ..options("") });
    assert!(errors.is_empty(), "{errors:?}");
    let (y, m) = layout::month_of(posts[0].created_at);
    assert!(notes[0].starts_with(format!("addons/Social/Feeds/{y:04}/{m:02}")), "{notes:?}");
    let text = std::fs::read_to_string(v.abs(&notes[0])).unwrap();
    assert!(!text.contains("z_media/"), "{text}");
    assert!(!v.root.join("z_media").exists());
}

// spec: ADDON-026, IMP-003
#[test]
fn addon_026_on_windows_only_the_title_part_of_the_note_name_is_shortened() {
    let (v, _d) = vault("limit");
    let o = options("");
    let utf16 = |p: &Path| p.to_string_lossy().encode_utf16().count();
    // Simulate the Windows limit with fixed room after the vault root, whose length varies with the temp directory.
    let limit = utf16(&v.root) + 100;
    let title = format!("2026-11-13 {}", "Lang ".repeat(20).trim());
    let longest_file = longest(["Grundriß EG.pdf"]);
    let limited = target_within(Some(limit), &v, &o, Addon::MailImport, (2026, 11), &title, longest_file).unwrap();
    let name = limited.note.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("2026-11-13 Lang") && name.ends_with(".md") && name.len() < title.len(), "the date part stays, the title is cut: {name}");
    assert!(utf16(&v.root.join(&limited.note)) < limit, "the note fits: {}", utf16(&v.root.join(&limited.note)));
    assert!(utf16(&v.root.join(&limited.files)) + 1 + longest_file < limit, "and so does its longest file");
    // where there is no limit, the name stays
    let free = target_within(None, &v, &o, Addon::MailImport, (2026, 11), &title, longest_file).unwrap();
    assert_eq!(free.note.file_name().unwrap().to_string_lossy(), format!("{title}.md").as_str());
}

// spec: IMP-006, ADDON-013
#[test]
fn imp_006_the_dialog_folder_is_the_part_below_the_source_folder_without_the_date_levels() {
    assert_eq!(free_of("addons/Mail", "addons/Mail/Projekte/2026/11"), "Projekte");
    assert_eq!(free_of("addons/Mail", "addons/Mail/Projekte/Neubau B"), "Projekte/Neubau B");
    assert_eq!(free_of("addons/Mail", "addons/Mail/2026/11"), "");
    assert_eq!(free_of("addons/Mail", "addons/Mail/2026"), "");
    assert_eq!(free_of("addons/Mail", "addons/Mail"), "");
    assert_eq!(free_of("addons/Mail", "addons/Mail/data/2026/11/x files"), "");
    // outside the source folder (a neighbour with the same start included): no free subfolder
    assert_eq!(free_of("addons/Mail", "Projekte"), "");
    assert_eq!(free_of("addons/Mail", "addons/Mailbox/x"), "");
    assert_eq!(free_of("", "x"), "");
    // the dialog box knows which addon it asks for: all ticked items of one addon, else the vault folder
    let mut items = vec![mail_item(), event_item(Event { uid: "u".into(), ..Default::default() }, "W".into(), None)];
    assert_eq!(of_items(&items), Some(Addon::MailImport));
    items.push(markdown_item("a.md".into(), "x".into()));
    assert_eq!(of_items(&items), None, "a note of the person's own is in the mix");
    items[2].include = false;
    assert_eq!(of_items(&items), Some(Addon::MailImport), "only the ticked ones count");
    let post = social_item(crate::social::demo::saved(&crate::social::demo::thread()[0]), "Mastodon", false);
    items.push(post);
    assert_eq!(of_items(&items), None, "a mail and a post go to different folders");
    assert_eq!(of_items(&[]), None);
}

// spec: ADDON-011, ADDON-013, IMP-004
#[test]
fn addon_011_a_saved_file_is_never_a_note_or_a_name_clash_and_stays_below_its_folder() {
    let d = test_dir::TestDir::new("import-addon-save");
    let dir = Path::new("addons/Mail/data/2026/11/x files");
    let a = addon::save(crate::git::TreeGuard::shared_test(), &d, dir, "../evil.md", b"1").unwrap();
    let b = addon::save(crate::git::TreeGuard::shared_test(), &d, dir, "../evil.md", b"2").unwrap();
    assert_eq!(rel_to_string(&a), "addons/Mail/data/2026/11/x files/_evil.md.txt");
    assert_eq!(rel_to_string(&b), "addons/Mail/data/2026/11/x files/_evil.md 2.txt");
    assert_eq!(std::fs::read(d.join(&a)).unwrap(), b"1");
    assert_eq!(std::fs::read(d.join(&b)).unwrap(), b"2");
}

// spec: SEC-091
#[test]
fn sec_091_a_file_of_a_mail_or_post_of_a_type_that_does_not_open_at_once_gets_the_download_suffix() {
    let d = test_dir::TestDir::new("import-addon-save-suffix");
    let dir = Path::new("addons/Mail/data/2026/11/x files");
    let a = addon::save(crate::git::TreeGuard::shared_test(), &d, dir, "setup.pyz", b"1").unwrap();
    assert_eq!(rel_to_string(&a), "addons/Mail/data/2026/11/x files/setup.pyz.download");
    let again = super::save_again::save(crate::git::TreeGuard::shared_test(), &d, dir, "setup.pyz", b"2", &mut Vec::new()).unwrap();
    assert_eq!(again, a, "a re-import replaces the same file");
    let pdf = addon::save(crate::git::TreeGuard::shared_test(), &d, dir, "report.pdf", b"3").unwrap();
    assert_eq!(rel_to_string(&pdf), "addons/Mail/data/2026/11/x files/report.pdf");
}

/// The bytes of a file of the vault above the 4 KiB limit of the index (IMP-106).
fn big_bytes(seed: u8) -> Vec<u8> {
    (0..6000u32).map(|i| (i as u8).wrapping_mul(seed.wrapping_mul(2).wrapping_add(1)).wrapping_add(seed)).collect()
}

// spec: IMP-102, IMP-103, ADDON-031
#[test]
fn imp_102_a_mail_attachment_whose_bytes_the_vault_holds_is_linked_with_its_own_name_and_not_stored_again() {
    let (mut v, _d) = vault("dedup-mail");
    let data = big_bytes(1);
    let old = PathBuf::from("z_media/2026/11/261101_old.pdf");
    std::fs::create_dir_all(v.root.join("z_media/2026/11")).unwrap();
    std::fs::write(v.root.join(&old), &data).unwrap();
    crate::media::dedup::record(&v.root, &old);
    let mut item = mail_item();
    if let Source::Email { mail, .. } = &mut item.source {
        mail.attachments = vec![crate::mail::Attachment { name: "Bericht Q4.pdf".into(), data: data.clone(), ..Default::default() }];
    }
    item.att_on = vec![true];
    let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &[item], &options(""));
    assert!(errors.is_empty(), "{errors:?}");
    let text = std::fs::read_to_string(v.root.join(&notes[0])).unwrap();
    assert!(text.contains("- [[z_media/2026/11/261101_old.pdf|Bericht Q4.pdf]]"), "{text}");
    let data_dir = files_below(&v.root.join("addons/Mail/data"));
    assert!(data_dir.iter().all(|f| !f.ends_with("Bericht Q4.pdf")), "no copy in the mail's own folder: {data_dir:?}");
    // another attachment of other bytes is stored as before (ADDON-011)
    let mut other = mail_item();
    if let Source::Email { mail, .. } = &mut other.source {
        mail.attachments = vec![crate::mail::Attachment { name: "Plan.pdf".into(), data: big_bytes(2), ..Default::default() }];
        mail.message_id = "<other@x>".into();
        mail.subject = "Other".into();
    }
    other.att_on = vec![true];
    let Imported { errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &[other], &options(""));
    assert!(errors.is_empty(), "{errors:?}");
    assert!(files_below(&v.root.join("addons/Mail/data")).iter().any(|f| f.ends_with("Plan.pdf")));
}

// spec: IMP-102, IMP-103, IMP-104
#[test]
fn imp_104_a_file_of_the_import_dialog_that_the_vault_holds_is_linked_with_its_name_and_a_new_one_keeps_the_naming() {
    let (mut v, _d) = vault("dedup-dialog");
    let src = test_dir::TestDir::new("import-dedup-dialog-src");
    let data = big_bytes(3);
    let pdf = src.join("Bericht Q4.pdf");
    std::fs::write(&pdf, &data).unwrap();
    let (items, _) = items_from_paths(std::slice::from_ref(&pdf));
    let Imported { files, reused, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &options(""));
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(files.len(), 1, "the first file is new: {files:?}");
    assert!(files[0].to_string_lossy().ends_with("_Bericht Q4.pdf") && files[0].starts_with("z_media"), "IMP-004's naming: {files:?}");
    assert!(reused.is_empty());
    let (items, _) = items_from_paths(std::slice::from_ref(&pdf));
    let Imported { files, reused, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &options(""));
    assert!(errors.is_empty(), "{errors:?}");
    assert!(files.is_empty(), "{files:?}");
    assert_eq!(reused.len(), 1);
    assert!(reused[0].link.ends_with("|Bericht Q4.pdf]]") && reused[0].link.starts_with("[[z_media/"), "{}", reused[0].link);
}

/// A vault that holds `data` below `z_media` (listed in the index) and a file with the same bytes outside it, the one to import.
fn vault_with_copy(tag: &str, data: &[u8]) -> (Vault, test_dir::TestDir, test_dir::TestDir, PathBuf) {
    let (v, d) = vault(tag);
    let src = test_dir::TestDir::new(&format!("import-held-{tag}-src"));
    let old = PathBuf::from("z_media/2026/11/261101_old.pdf");
    std::fs::create_dir_all(v.root.join("z_media/2026/11")).unwrap();
    std::fs::write(v.root.join(&old), data).unwrap();
    crate::media::dedup::record(&v.root, &old);
    let pdf = src.join("Bericht Q4.pdf");
    std::fs::write(&pdf, data).unwrap();
    (v, d, src, pdf)
}

/// Import `pdf` with `reuse` as the window does, and check that this thread read no candidate (IMP-101).
fn import_pdf_without_reading(v: &mut Vault, pdf: &Path, reuse: crate::media::dedup::Reuse) -> Imported {
    let (items, _) = items_from_paths(&[pdf.to_path_buf()]);
    crate::media::dedup::hooks::reset();
    let done = import(crate::git::TreeGuard::shared_test(), v, &items, &Options { reuse, ..options("") });
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    assert_eq!(crate::media::dedup::hooks::read_so_far(), (0, 0), "no candidate is read on this thread");
    done
}

// spec: IMP-101, IMP-102, IMP-104
#[test]
fn imp_101_an_import_with_no_proof_writes_its_own_file_and_one_with_a_proof_links_it_only_while_the_file_has_not_changed() {
    use crate::media::dedup::{check_held, Reuse, Wanted};
    let data = big_bytes(4);
    // no Held: nothing of the vault is read or linked, the file is the import's own
    let (mut v, _d, _src, pdf) = vault_with_copy("held-never", &data);
    // the break: in `dedup::find` look the candidate up with `index::lookup` also for `Reuse::Never` (as `Reuse::Read`): the old file is read here and linked
    let never = import_pdf_without_reading(&mut v, &pdf, Reuse::Never);
    assert!(never.reused.is_empty() && never.files.len() == 1, "{:?} {:?}", never.reused, never.files);
    // a proof of a worker: linked, still nothing read here
    let (mut v, _d, _src, pdf) = vault_with_copy("held-linked", &data);
    let held = check_held(&v.root, vec![Wanted::File(pdf.clone())], &crate::busy::Cancel::default(), &|_| {}).unwrap();
    let linked = import_pdf_without_reading(&mut v, &pdf, Reuse::Held(held));
    assert!(linked.files.is_empty() && linked.reused.len() == 1, "{:?} {:?}", linked.reused, linked.files);
    assert!(linked.reused[0].link.contains("261101_old.pdf|Bericht Q4.pdf]]"), "{}", linked.reused[0].link);
    // the file was changed since the proof (other bytes, same size, another time): the import writes its own file
    let (mut v, _d, _src, pdf) = vault_with_copy("held-changed", &data);
    let held = check_held(&v.root, vec![Wanted::File(pdf.clone())], &crate::busy::Cancel::default(), &|_| {}).unwrap();
    let old = v.root.join("z_media/2026/11/261101_old.pdf");
    std::fs::write(&old, big_bytes(5)).unwrap();
    std::fs::File::options().write(true).open(&old).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)).unwrap();
    // the break: in `Held::link` skip the comparison of the stamp: the changed file is linked
    let changed = import_pdf_without_reading(&mut v, &pdf, Reuse::Held(held));
    assert!(changed.reused.is_empty() && changed.files.len() == 1, "{:?} {:?}", changed.reused, changed.files);
    // the source changed since the proof: its bytes are not what was proved, so its own file is written
    let (mut v, _d, _src, pdf) = vault_with_copy("held-source", &data);
    let held = check_held(&v.root, vec![Wanted::File(pdf.clone())], &crate::busy::Cancel::default(), &|_| {}).unwrap();
    std::fs::write(&pdf, big_bytes(6)).unwrap();
    let other = import_pdf_without_reading(&mut v, &pdf, Reuse::Held(held));
    assert!(other.reused.is_empty() && other.files.len() == 1, "{:?} {:?}", other.reused, other.files);
}

// ----- a file of an item that is imported again, saved by another program meanwhile (DATA-032, ADDON-012, #1433) -----

/// The bytes of the files below `d`, sorted.
fn bytes_below(d: &Path) -> Vec<Vec<u8>> {
    fn walk(dir: &Path, out: &mut Vec<Vec<u8>>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                walk(&e.path(), out);
            } else {
                out.push(std::fs::read(e.path()).unwrap());
            }
        }
    }
    let mut out = vec![];
    walk(d, &mut out);
    out.sort();
    out
}

/// A vault with the item's folder, and `report.pdf` in it holding `old` when given.
fn item_folder(tag: &str, old: Option<&[u8]>) -> (test_dir::TestDir, PathBuf, PathBuf) {
    let d = test_dir::TestDir::new(tag);
    let dir = PathBuf::from("addons/Mail/data/2026/11/x files");
    std::fs::create_dir_all(d.join(&dir)).unwrap();
    if let Some(old) = old {
        std::fs::write(d.join(&dir).join("report.pdf"), old).unwrap();
    }
    let file = d.join(&dir).join("report.pdf");
    (d, dir, file)
}

// spec: DATA-032, ADDON-012
#[test]
fn data_032_a_file_that_another_program_saves_before_a_re_import_replaces_it_goes_to_the_trash_too() {
    use crate::vault::race_tests::{hidden_in, saves, their_moments};
    for plain in [false, true] {
        let (d, dir, file) = item_folder(&format!("import-again-race-{plain}"), Some(b"v1"));
        if !plain && !shale_fsio::exchange_supported(&d.join(&dir)) {
            continue;
        }
        // the break: in `save_again::save` replace the `write_file_bytes(...)` call by `crate::fsutil::write_atomic_in(root, &file, data)?` (the unchecked write): v2 is overwritten and is in no trash
        // `before` is 0: the copy of v1 to the trash (`copy_new`) reads nothing back, so the first read-back of the plain run is the one of the replace
        let armed = their_moments(&file, &[saves("v2")], plain, 0);
        let rel = super::save_again::save(crate::git::TreeGuard::shared_test(), &d, &dir, "report.pdf", b"new", &mut Vec::new()).unwrap();
        drop(armed);
        assert_eq!(std::fs::read(d.join(&rel)).unwrap(), b"new", "plain {plain}");
        let trashed = bytes_below(&d.join(crate::vault::TRASH_DIR));
        assert_eq!(trashed, [b"v1".to_vec(), b"v2".to_vec()], "both versions are kept, plain {plain}");
        assert!(hidden_in(&d.join(&dir)).is_empty());
    }
}

// spec: DATA-032, ADDON-012
#[test]
fn data_032_a_file_that_appears_meanwhile_is_kept_in_the_trash_and_a_file_that_is_deleted_meanwhile_is_made_again() {
    use crate::vault::race_tests::their_moments;
    use shale_fsio::fault::{self, Fault, Step};
    // not there when looked at; another program makes it before the replace
    let (d, dir, file) = item_folder("import-again-appears", None);
    if !shale_fsio::exchange_supported(&d.join(&dir)) {
        return;
    }
    let theirs = file.clone();
    // the break: in `save_again::save` replace the `write_file_bytes(...)` call by `crate::fsutil::write_atomic_in(root, &file, data)?`: their file is overwritten and is in no trash
    let armed = fault::arm(Step::ReadBack, 0, Fault::Run(Box::new(move || std::fs::write(&theirs, "theirs").unwrap())));
    super::save_again::save(crate::git::TreeGuard::shared_test(), &d, &dir, "report.pdf", b"new", &mut Vec::new()).unwrap();
    drop(armed);
    assert_eq!(std::fs::read(&file).unwrap(), b"new");
    assert_eq!(bytes_below(&d.join(crate::vault::TRASH_DIR)), [b"theirs".to_vec()]);
    // deleted between the read and the replace: the import brings the file
    let (d, dir, file) = item_folder("import-again-deleted", Some(b"v1"));
    // the break: in `save_again::save` answer the `NotFound` of the replace with `return Err(e)` (the file stays deleted and the import fails)
    let armed = their_moments(&file, &[None], false, 0);
    super::save_again::save(crate::git::TreeGuard::shared_test(), &d, &dir, "report.pdf", b"new", &mut Vec::new()).unwrap();
    drop(armed);
    assert_eq!(std::fs::read(&file).unwrap(), b"new");
}

// spec: DATA-032, ADDON-012
#[test]
fn data_032_a_file_that_is_saved_at_every_try_is_not_replaced_and_the_name_is_taken_once() {
    use crate::vault::race_tests::{saves, their_moments, Theirs};
    let (d, dir, file) = item_folder("import-again-tries", Some(b"v1"));
    if !shale_fsio::exchange_supported(&d.join(&dir)) {
        return;
    }
    let theirs: Vec<Theirs> = (0..crate::vault::NOTE_TRIES).map(|i| saves(&format!("saved {i}"))).collect();
    // the break: in `save_again::save` read `for _ in 0..1` (one try), or end the function with `Ok(rel)` after the loop; or push the name into `used` inside the loop
    let armed = their_moments(&file, &theirs, false, 0);
    let mut used = Vec::new();
    let e = super::save_again::save(crate::git::TreeGuard::shared_test(), &d, &dir, "report.pdf", b"new", &mut used).unwrap_err();
    drop(armed);
    assert!(e.to_string().contains("again and again"), "{e}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("saved {}", crate::vault::NOTE_TRIES - 1), "the file is as that program left it");
    assert_eq!(used, ["report.pdf"], "the name is taken once");
    // a file that already holds the new bytes is left alone
    std::fs::write(&file, b"new").unwrap();
    super::save_again::save(crate::git::TreeGuard::shared_test(), &d, &dir, "report.pdf", b"new", &mut Vec::new()).unwrap();
}
