//! The neutral folder of the files that a cleanup keeps (ADDON-032 to ADDON-034, ADDON-037, ADR-0063 §6): a PDF that a ticket, a mail
//! and a person's note link, moved with every link rewritten, a crash between the steps, a file that is there already, and the scan
//! that only the cleanup moves or trashes a file of a source.

use super::shared::{self, SHARED_DIR};
use crate::vault::{rel_to_string, Vault};
use std::fs;
use std::path::{Path, PathBuf};

const PDF: &[u8] = b"%PDF-1.4 the same attachment, in a ticket, a mail and a person's note";
const FILE: &str = "addons/Zammad-Tickets/data/2026/11/100-files/plan.pdf";
const TICKET: &str = "addons/Zammad-Tickets/2026/11/100 Printer.md";
const MAIL: &str = "addons/Mail/2026/11/2026-11-30 Hello.md";
const PERSON: &str = "Max.md";

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

fn read(root: &Path, rel: &str) -> String {
    fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn addons() -> &'static Path {
    Path::new("addons")
}

/// Where the file lands in December 2026: `addons/shared/data/2026/12/<hash>.pdf`, built the way the code builds it.
fn landing(bytes: &[u8]) -> PathBuf {
    addons().join(SHARED_DIR).join("data").join("2026").join("12").join(format!("{}.pdf", crate::digest::sha256_hex(bytes)))
}

/// A ticket, a mail and a person's note that link the same PDF in the forms of VAULT-041: an embed, a Markdown link, a wikilink with
/// display text and a property.
fn fixture(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(tag);
    put(&d, FILE, PDF);
    put(&d, TICKET, format!("---\ntype: zammad-ticket\n---\n\n# Printer\n\n![[{FILE}]]\n").as_bytes());
    put(&d, MAIL, format!("---\ntype: email\n---\n\n# Hello\n\n[Bericht Q4.pdf]({FILE})\n").as_bytes());
    put(&d, PERSON, format!("---\nfile: \"[[{FILE}]]\"\n---\n\nSee [[{FILE}|Bericht Q4.pdf]]\n").as_bytes());
    d
}

fn move_it(d: &Path) -> Result<PathBuf, String> {
    let mut v = Vault::open(d).unwrap();
    shared::move_to_shared(crate::git::TreeGuard::shared_test(), &mut v, Path::new(FILE), addons(), (2026, 12))
}

/// Every note of the fixture links `to` now, no link is red, and the old path is in no note.
fn assert_all_linked_to(d: &Path, to: &Path) {
    let new = rel_to_string(to);
    for note in [TICKET, MAIL, PERSON] {
        let text = read(d, note);
        assert!(text.contains(&new) && !text.contains(FILE), "{note} was not rewritten:\n{text}");
    }
    let v = Vault::open(d).unwrap();
    assert!(v.notes.values().all(|n| n.resolved.iter().all(Option::is_some)), "a link was left red");
    let linkers: Vec<PathBuf> = v.backlinks(to).into_iter().map(|(src, _)| src).collect();
    assert_eq!(linkers.len(), 3, "{linkers:?}");
    for note in [TICKET, MAIL, PERSON] {
        assert!(linkers.contains(&PathBuf::from(note)), "{note} does not link the shared file: {linkers:?}");
    }
}

// spec: ADDON-032, ADDON-033
#[test]
fn addon_032_a_linked_file_moves_to_shared_by_its_hash_and_every_link_in_every_form_follows_with_its_display_text() {
    let d = fixture("addons-shared-move");
    let to = move_it(&d).unwrap();
    assert_eq!(to, landing(PDF));
    assert_eq!(fs::read(d.join(&to)).unwrap(), PDF);
    assert!(!d.join(FILE).exists(), "the original is removed last");
    assert!(!d.join(format!("{}.shale-copy", rel_to_string(&to))).exists());
    assert_all_linked_to(&d, &to);
    // the display text and the form of each link stay (VAULT-016)
    assert!(read(&d, PERSON).contains("|Bericht Q4.pdf]]"));
    assert!(read(&d, MAIL).contains("[Bericht Q4.pdf]("));
    assert!(read(&d, TICKET).contains("![["));
    // a link without display text shows the old file name, not the hash (ADDON-033)
    let name = "plan.pdf";
    assert!(read(&d, TICKET).contains(&format!("![[{}|{name}]]", rel_to_string(&to))), "{}", read(&d, TICKET));
    assert!(read(&d, PERSON).contains(&format!("\"[[{}|{name}]]\"", rel_to_string(&to))), "{}", read(&d, PERSON));
}

// spec: ADDON-032, IMP-100
#[test]
fn imp_100_the_file_moved_to_shared_is_in_the_hash_index_at_once() {
    let d = test_dir::TestDir::new("addons-shared-index");
    let big: Vec<u8> = b"%PDF-1.4 ".iter().copied().cycle().take(6000).collect();
    put(&d, FILE, &big);
    put(&d, PERSON, format!("[[{FILE}]]\n").as_bytes());
    let to = move_it(&d).unwrap();
    // an import of the same bytes finds the file in the shared folder and writes nothing
    let stored = crate::media::dedup::store(&d, &big, &crate::media::dedup::Reuse::Read, || panic!("the vault holds these bytes already")).unwrap();
    assert_eq!(stored, crate::media::dedup::Stored::Reused(to));
    assert!(crate::media::dedup::file_in(&d).is_file(), "the index was flushed");
}

// spec: ADDON-033
#[test]
fn addon_033_a_plain_link_gets_the_old_file_name_as_its_text_and_an_embed_keeps_its_size_last() {
    let d = test_dir::TestDir::new("addons-shared-names");
    put(&d, FILE, PDF);
    let text = format!("[[{FILE}]]\n![[{FILE}|300]]\n[]({FILE})\n![]({FILE})\n![|300]({FILE})\n[[{FILE}#page=2]]\n[[{FILE}|Mine]]\n[Mine]({FILE})\n");
    put(&d, PERSON, text.as_bytes());
    let to = move_it(&d).unwrap();
    let new = rel_to_string(&to);
    let want = format!("[[{new}|plan.pdf]]\n![[{new}|plan.pdf|300]]\n[plan.pdf]({new})\n![plan.pdf]({new})\n![plan.pdf|300]({new})\n[[{new}#page=2|plan.pdf]]\n[[{new}|Mine]]\n[Mine]({new})\n");
    assert_eq!(read(&d, PERSON), want);
    // a plain rename keeps the links as they are written: no text is added
    let r = test_dir::TestDir::new("addons-shared-rename");
    put(&r, "a/plan.pdf", PDF);
    put(&r, PERSON, b"[[a/plan.pdf]]\n");
    let mut v = Vault::open(&r).unwrap();
    v.rename(crate::git::TreeGuard::shared_test(), Path::new("a/plan.pdf"), Path::new("b/other.pdf"), true).unwrap();
    assert_eq!(read(&r, PERSON), "[[b/other.pdf]]\n");
}

// spec: ADDON-032
#[test]
fn addon_032_a_file_without_an_extension_is_named_by_its_hash_alone_and_one_in_shared_stays_where_it_is() {
    let d = test_dir::TestDir::new("addons-shared-noext");
    let file = "addons/Mail/data/2026/11/m-files/blob";
    put(&d, file, b"no extension");
    let mut v = Vault::open(&d).unwrap();
    let to = shared::move_to_shared(crate::git::TreeGuard::shared_test(), &mut v, Path::new(file), addons(), (2026, 1)).unwrap();
    assert_eq!(to, addons().join("shared").join("data").join("2026").join("01").join(crate::digest::sha256_hex(b"no extension")), "the month has two digits");
    assert_eq!(shared::move_to_shared(crate::git::TreeGuard::shared_test(), &mut v, &to, addons(), (2027, 5)).unwrap(), to, "a shared file is not moved again");
    assert!(d.join(&to).is_file() && !d.join(file).exists());
    // a folder or a missing file is no file to move
    assert!(shared::move_to_shared(crate::git::TreeGuard::shared_test(), &mut v, Path::new("addons/Mail"), addons(), (2026, 1)).is_err());
    assert!(shared::move_to_shared(crate::git::TreeGuard::shared_test(), &mut v, Path::new("addons/Mail/nothing.pdf"), addons(), (2026, 1)).is_err());
    assert!(shared::is_shared(addons(), &to) && !shared::is_shared(addons(), Path::new("addons/Mail/x.pdf")));
}

// spec: ADDON-033, ADDON-022
#[test]
fn addon_022_a_crash_after_the_copy_or_after_the_rewrite_leaves_everything_and_a_rerun_finishes_the_move() {
    let want = landing(PDF);
    // 1. crash after the copy was named: the copy and the original both exist, no link is rewritten yet
    let d = fixture("addons-shared-crash-copy");
    put(&d, &rel_to_string(&want), PDF);
    assert!(d.join(FILE).exists() && read(&d, PERSON).contains(FILE));
    assert_eq!(move_it(&d).unwrap(), want);
    assert!(!d.join(FILE).exists());
    assert_all_linked_to(&d, &want);
    // 2. crash while copying: a half copy under the temporary name is ours and is replaced
    let d = fixture("addons-shared-crash-tmp");
    let tmp = format!("{}.shale-copy", rel_to_string(&want));
    put(&d, &tmp, b"%PDF-1.4 half");
    assert_eq!(move_it(&d).unwrap(), want);
    assert_eq!(fs::read(d.join(&want)).unwrap(), PDF);
    assert!(!d.join(&tmp).exists());
    assert_all_linked_to(&d, &want);
    // 3. crash after the links were rewritten, before the original was removed
    let d = fixture("addons-shared-crash-links");
    put(&d, &rel_to_string(&want), PDF);
    let mut v = Vault::open(&d).unwrap();
    v.redirect_links(crate::git::TreeGuard::shared_test(), Path::new(FILE), &want).unwrap();
    assert!(d.join(FILE).exists() && !read(&d, PERSON).contains(FILE));
    assert_eq!(shared::move_to_shared(crate::git::TreeGuard::shared_test(), &mut v, Path::new(FILE), addons(), (2026, 12)).unwrap(), want);
    assert!(!d.join(FILE).exists());
    assert_all_linked_to(&d, &want);
}

// spec: ADDON-022, ADDON-033
#[test]
fn addon_022_a_different_file_under_the_name_of_the_hash_keeps_the_original_and_its_links() {
    let d = fixture("addons-shared-clash");
    let want = landing(PDF);
    put(&d, &rel_to_string(&want), b"not the same bytes");
    let why = move_it(&d).unwrap_err();
    assert!(why.contains("not the same file"), "{why}");
    assert_eq!(fs::read(d.join(FILE)).unwrap(), PDF);
    assert!(read(&d, TICKET).contains(FILE) && read(&d, PERSON).contains(FILE));
}

// spec: ADDON-033, DATA-009
#[test]
fn addon_033_a_note_changed_by_another_program_keeps_the_original_and_names_the_note() {
    let d = fixture("addons-shared-outside-edit");
    let mut v = Vault::open(&d).unwrap();
    // the note changes on disk after the index read it, as a sync client does
    put(&d, PERSON, format!("---\nfile: \"[[{FILE}]]\"\n---\n\nSee [[{FILE}|Bericht Q4.pdf]] and a new line\n").as_bytes());
    let why = shared::move_to_shared(crate::git::TreeGuard::shared_test(), &mut v, Path::new(FILE), addons(), (2026, 12)).unwrap_err();
    assert!(why.contains(PERSON) && why.contains("stays"), "{why}");
    assert!(d.join(FILE).exists(), "nothing is lost");
    // a rerun with a fresh index finishes it
    assert_eq!(move_it(&d).unwrap(), landing(PDF));
    assert_all_linked_to(&d, &landing(PDF));
}

/// The original goes through the trash, not away for good.
fn trashed() -> PathBuf {
    Path::new(".trash").join(crate::today::today_string()).join(FILE)
}

const NEWER: &[u8] = b"%PDF-1.4 the same attachment with the remarks of a person";

// spec: ADDON-033
#[test]
fn addon_033_the_original_of_a_shared_file_goes_to_the_trash() {
    let d = fixture("addons-shared-trash");
    // the break: `fs::remove_file` of the original
    assert_eq!(move_it(&d).unwrap(), landing(PDF));
    assert_eq!(fs::read(d.join(trashed())).unwrap(), PDF);
    assert!(!d.join(FILE).exists());
    assert_all_linked_to(&d, &landing(PDF));
}

// spec: ADDON-033, ADDON-022
#[test]
fn addon_033_where_there_is_no_way_into_the_trash_the_original_is_removed_once_it_is_the_copy() {
    let d = fixture("addons-shared-no-trash");
    put(&d, ".trash", b"a file where the trash should be");
    assert_eq!(move_it(&d).unwrap(), landing(PDF));
    assert!(!d.join(FILE).exists());
    assert_eq!(fs::read(d.join(landing(PDF))).unwrap(), PDF);
    assert_all_linked_to(&d, &landing(PDF));
}

// spec: ADDON-033, DATA-003
#[test]
fn addon_033_a_file_saved_while_it_is_copied_keeps_its_place_its_new_bytes_and_its_links() {
    use shale_fsio::fault::{arm, Fault, Step};
    let d = fixture("addons-shared-saved-early");
    let mut v = Vault::open(&d).unwrap();
    let file = d.join(FILE);
    let armed = arm(Step::Rename, 0, Fault::Run(Box::new(move || fs::write(file, NEWER).unwrap())));
    // the break: no look before the links are rewritten
    let why = shared::move_to_shared(crate::git::TreeGuard::shared_test(), &mut v, Path::new(FILE), addons(), (2026, 12)).unwrap_err();
    drop(armed);
    assert!(why.contains(FILE) && why.contains("stays"), "{why}");
    assert_eq!(fs::read(d.join(FILE)).unwrap(), NEWER);
    for note in [TICKET, MAIL, PERSON] {
        assert!(read(&d, note).contains(FILE), "{note} still links to the file with the new bytes");
    }
    // a rerun moves the new version
    assert_eq!(move_it(&d).unwrap(), landing(NEWER));
    assert_all_linked_to(&d, &landing(NEWER));
}

// spec: ADDON-033, DATA-003
#[test]
fn addon_033_a_file_saved_while_the_links_are_rewritten_stays_and_is_named() {
    use shale_fsio::fault::{arm, Fault, Step};
    let d = fixture("addons-shared-saved-late");
    if !shale_fsio::exchange_supported(&d) {
        return; // the moment of the save below is the exchange of the first note
    }
    let mut v = Vault::open(&d).unwrap();
    let file = d.join(FILE);
    let armed = arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::write(file, NEWER).unwrap())));
    // the break: no look right before the original goes
    let why = shared::move_to_shared(crate::git::TreeGuard::shared_test(), &mut v, Path::new(FILE), addons(), (2026, 12)).unwrap_err();
    drop(armed);
    assert!(why.contains(FILE) && why.contains("new content") && why.contains(&landing(PDF).display().to_string()), "{why}");
    assert_eq!(fs::read(d.join(FILE)).unwrap(), NEWER, "the save of the person is where they made it");
    assert_eq!(fs::read(d.join(landing(PDF))).unwrap(), PDF);
    assert!(!d.join(trashed()).exists());
}

// spec: ADDON-033, DATA-003
#[test]
fn addon_033_a_save_in_the_last_moment_before_the_original_goes_is_in_the_trash() {
    use shale_fsio::fault::{also, arm, Fault, Step};
    let d = fixture("addons-shared-saved-last");
    let mut v = Vault::open(&d).unwrap();
    let root = d.to_path_buf();
    // the first rename after every link was rewritten is the one that takes the original away
    let save = std::rc::Rc::new(move || {
        let rewritten = [TICKET, MAIL, PERSON].iter().all(|n| fs::read_to_string(root.join(n)).is_ok_and(|t| !t.contains(FILE)));
        if rewritten && root.join(FILE).exists() {
            fs::write(root.join(FILE), NEWER).unwrap();
        }
    });
    let armed = arm(Step::Rename, 0, Fault::Run(Box::new(|| {})));
    for k in 1..100 {
        let save = save.clone();
        also(Step::Rename, k, Fault::Run(Box::new(move || save())));
    }
    // the break: `fs::remove_file` of the original
    let to = shared::move_to_shared(crate::git::TreeGuard::shared_test(), &mut v, Path::new(FILE), addons(), (2026, 12)).unwrap();
    drop(armed);
    assert_eq!(fs::read(d.join(&to)).unwrap(), PDF);
    assert_eq!(fs::read(d.join(trashed())).unwrap(), NEWER, "nothing a person saved is gone");
}

// spec: ADDON-032, ZAM-119
#[test]
fn addon_032_only_a_note_other_than_the_one_named_counts_as_linking_the_file() {
    let d = fixture("addons-shared-others");
    let v = Vault::open(&d).unwrap();
    assert!(shared::linked_by_others(&v, Path::new(FILE), Path::new(TICKET)));
    let lonely = test_dir::TestDir::new("addons-shared-lonely");
    put(&lonely, FILE, PDF);
    put(&lonely, TICKET, format!("![[{FILE}]]").as_bytes());
    let v = Vault::open(&lonely).unwrap();
    assert!(!shared::linked_by_others(&v, Path::new(FILE), Path::new(TICKET)), "the ticket's own link does not count");
}

// spec: ADDON-037
#[test]
fn addon_037_the_shared_folder_is_listed_as_shales_own_and_is_no_source_folder() {
    let vdata = crate::vault_state::VaultData::default();
    let shared_folder = rel_to_string(&addons().join(SHARED_DIR));
    assert_eq!(crate::source_folders::shared_folder(&vdata), Some(shared_folder.clone()));
    let below = |folders: &[crate::source_folders::SourceFolder]| folders.iter().any(|f| f.folder == shared_folder || f.folder.starts_with(&format!("{shared_folder}/")));
    // the setting of a source says `shared` (in any letter case, with a subfolder too): `<addons>/shared` is not made its folder
    for value in [SHARED_DIR, "Shared", "shared/tickets"] {
        let config = crate::config::Config { chat_archive_folder: value.into(), ..Default::default() };
        let folders = crate::source_folders::source_folders(&vdata, &config);
        assert!(!below(&folders), "a source named {value} is left out: {folders:?}");
    }
    // the control: any other name is the source's folder below the addons folder, so only the reserved name keeps `shared` out
    let config = crate::config::Config { chat_archive_folder: "chats".into(), ..Default::default() };
    let folders = crate::source_folders::source_folders(&vdata, &config);
    assert!(folders.iter().any(|f| f.folder == rel_to_string(&addons().join("chats"))), "{folders:?}");
}

// spec: ADDON-034, ZAM-122, ZAM-036
#[test]
fn addon_034_only_the_retention_calls_the_move_to_shared() {
    let mut stack = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    let mut scanned = 0;
    while let Some(p) = stack.pop() {
        if p.is_dir() {
            stack.extend(fs::read_dir(&p).unwrap().flatten().map(|e| e.path()));
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || name.ends_with("_tests.rs") || p.ends_with("addons/shared.rs") || p.ends_with("addons/retire.rs") {
            continue;
        }
        let text = fs::read_to_string(&p).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap();
        assert!(!code.contains("move_to_shared"), "{} calls the move to addons/shared/: only addons/retire.rs may (ADDON-034, EXT-102)", p.display());
        scanned += 1;
    }
    assert!(scanned > 100, "the scan looked at the code: {scanned}");
}
