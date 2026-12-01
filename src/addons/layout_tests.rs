use super::layout::*;
use super::path::Refusal;
use std::path::{Path, PathBuf};

fn p(parts: &[&str]) -> PathBuf {
    parts.iter().collect()
}

// spec: ADDON-009
#[test]
fn addon_009_the_notes_and_the_files_of_a_month_have_their_own_folders() {
    let source = p(&["addons", "Mail"]);
    assert_eq!(notes_dir(&source, None, (2026, 12)).unwrap(), p(&["addons", "Mail", "2026", "12"]));
    assert_eq!(data_dir(&source, (2026, 12)), p(&["addons", "Mail", "data", "2026", "12"]));
    assert_eq!(item_files_dir(&source, (2026, 12), "2026-12-01 Hello.md"), p(&["addons", "Mail", "data", "2026", "12", "2026-12-01 Hello files"]));
    assert_eq!(files_dir_name("123 Ticket.md"), "123 Ticket files");
    assert_eq!(files_dir_name("no extension"), "no extension files");
    // the year has four digits and the month two
    assert_eq!(notes_dir(&source, None, (987, 3)).unwrap(), p(&["addons", "Mail", "0987", "03"]));
    // the chat archive keeps its inner levels: its source folder is `Chat/<account>/<room>` and the date levels follow
    let room = p(&["addons", "Chat", "alice", "general"]);
    assert_eq!(notes_dir(&room, None, (2026, 1)).unwrap(), p(&["addons", "Chat", "alice", "general", "2026", "01"]));
}

// spec: ADDON-013
#[test]
fn addon_013_a_free_subfolder_comes_before_the_date_levels_and_is_checked() {
    let source = p(&["addons", "Mail"]);
    assert_eq!(notes_dir(&source, Some("Projekt/Eingang"), (2026, 12)).unwrap(), p(&["addons", "Mail", "Projekt", "Eingang", "2026", "12"]));
    assert_eq!(notes_dir(&source, Some("  "), (2026, 12)).unwrap(), p(&["addons", "Mail", "2026", "12"]), "a blank box is no subfolder");
    assert_eq!(notes_dir(&source, Some("../x"), (2026, 12)), Err(Refusal::Parent));
    assert_eq!(notes_dir(&source, Some("/x"), (2026, 12)), Err(Refusal::Absolute));
    assert!(matches!(notes_dir(&source, Some("x/a:b"), (2026, 12)), Err(Refusal::NotPortable { .. })));
    // `data` is where the files go
    assert_eq!(notes_dir(&source, Some("Data/x"), (2026, 12)), Err(Refusal::Reserved("data")));
    assert_eq!(notes_dir(&source, Some("data"), (2026, 12)), Err(Refusal::Reserved("data")));
    assert!(notes_dir(&source, Some("x/data"), (2026, 12)).is_ok());
}

// spec: ADDON-013
#[test]
fn addon_013_a_taken_name_gets_a_number() {
    let dir = test_dir::TestDir::new("addons-layout-free");
    assert_eq!(free_name(&dir, "2026-12-01 Hello.md", false), "2026-12-01 Hello.md");
    std::fs::write(dir.join("2026-12-01 Hello.md"), "x").unwrap();
    assert_eq!(free_name(&dir, "2026-12-01 Hello.md", false), "2026-12-01 Hello 2.md");
    std::fs::write(dir.join("2026-12-01 Hello 2.md"), "x").unwrap();
    assert_eq!(free_name(&dir, "2026-12-01 Hello.md", false), "2026-12-01 Hello 3.md");
    std::fs::create_dir(dir.join("2026-12-01 Hello files")).unwrap();
    assert_eq!(free_name(&dir, "2026-12-01 Hello files", true), "2026-12-01 Hello files 2");
}

// spec: ADDON-010
#[test]
fn addon_010_the_month_is_the_items_own_in_local_time() {
    use crate::calendar::time::{days_from_civil, local_to_utc};
    // 00:30 on the 1st and 23:30 on the last day, local time, whatever the zone of this computer is
    let first = local_to_utc(days_from_civil(2026, 3, 1), 30 * 60);
    let last = local_to_utc(days_from_civil(2026, 2, 28), 23 * 3600 + 30 * 60);
    assert_eq!(month_of(first), (2026, 3));
    assert_eq!(month_of(last), (2026, 2));
    // the year turns too
    assert_eq!(month_of(local_to_utc(days_from_civil(2027, 1, 1), 60)), (2027, 1));
    assert_eq!(month_of(local_to_utc(days_from_civil(2026, 12, 31), 23 * 3600 + 59 * 60)), (2026, 12));
}

// spec: ADDON-010
#[test]
fn addon_010_an_item_without_a_date_keeps_the_month_it_was_first_written() {
    use crate::calendar::time::{days_from_civil, local_to_utc};
    let march = local_to_utc(days_from_civil(2026, 3, 15), 12 * 3600);
    let june = local_to_utc(days_from_civil(2026, 6, 15), 12 * 3600);
    // first time: the month of now, which the source stores
    let first = kept_month(None, march);
    assert_eq!(first, (2026, 3));
    // every later time: the stored month, however late it is
    assert_eq!(kept_month(Some(first), june), (2026, 3));
    // a stored month that is no month is not trusted
    assert_eq!(kept_month(Some((2026, 13)), june), (2026, 6));
    assert_eq!(kept_month(Some((2026, 0)), june), (2026, 6));
}

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

// spec: ADDON-026
#[test]
fn addon_026_a_name_that_fits_is_left_alone_and_a_system_without_a_limit_shortens_nothing() {
    let dir = Path::new("vault").join("addons");
    let long = "t".repeat(400);
    assert_eq!(fit_name(None, &dir, &dir, 0, "2026-12-01 ", &long, ".md"), format!("2026-12-01 {long}.md"));
    assert_eq!(fit_name(Some(260), &dir, &dir, 0, "2026-12-01 ", "Short", ".md"), "2026-12-01 Short.md");
    assert_eq!(platform_limit().is_some(), cfg!(windows));
}

// spec: ADDON-026
#[test]
fn addon_026_only_the_title_is_shortened_and_the_number_and_the_suffix_stay() {
    let note_dir = Path::new("C:").join("Users").join("someone").join("Vault").join("addons").join("Zammad-Tickets").join("2026").join("12");
    let files_dir = Path::new("C:").join("Users").join("someone").join("Vault").join("addons").join("Zammad-Tickets").join("data").join("2026").join("12");
    let title = "Anfrage zur Lieferung der Ersatzteile ".repeat(12);
    let name = fit_name(Some(260), &note_dir, &files_dir, 40, "20123 ", &title, ".md");
    assert!(name.starts_with("20123 Anfrage zur"), "{name}");
    assert!(name.ends_with(".md") && !name.ends_with(" .md"), "{name}");
    assert!(name.len() < title.len(), "shortened: {name}");
    // the note's path and the path of its longest file both stay below the limit (260 with the NUL)
    let note_path = units(&note_dir.to_string_lossy()) + 1 + units(&name);
    let stem = name.strip_suffix(".md").unwrap();
    let file_path = units(&files_dir.to_string_lossy()) + 1 + units(stem) + units(" files") + 1 + 40;
    assert!(note_path < 260 && file_path < 260, "{note_path} {file_path}");
    // and as many characters stay as fit: one more would pass the limit
    assert!(note_path.max(file_path) + 2 >= 259, "{note_path} {file_path}");
}

// spec: ADDON-026
#[test]
fn addon_026_the_limit_counts_utf16_units_and_never_cuts_a_character() {
    let dir = Path::new("D:").join("v");
    let name = fit_name(Some(60), &dir, &dir, 0, "1 ", &"😀".repeat(100), ".md");
    // every emoji is two units: the cut is whole emoji, and the path is below 60
    assert!(name.starts_with("1 😀") && name.ends_with("😀.md"), "{name}");
    assert!(units(&dir.to_string_lossy()) + 1 + units(&name) < 60);
    assert!(units(&name) > 40, "{name}");
    // a title is not left with a trailing dot or space
    let name = fit_name(Some(30), &dir, &dir, 0, "1 ", "abcdefgh. . . . . . . . . . . . . . .", ".md");
    let stem = name.strip_suffix(".md").unwrap();
    assert!(!stem.ends_with(' ') && !stem.ends_with('.'), "{name:?}");
}

// spec: ADDON-026
#[test]
fn addon_026_a_path_that_cannot_fit_keeps_one_character_of_the_title() {
    let dir = Path::new("C:").join("a".repeat(300));
    assert_eq!(fit_name(Some(260), &dir, &dir, 0, "9 ", "Title", ".md"), "9 T.md");
}
