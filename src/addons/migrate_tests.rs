//! The one-time move of existing vaults (ADDON-020 to ADDON-024, ADDON-027 to ADDON-029): a vault with each
//! released source in its old layout, moved and checked, an interrupted run, a file that cannot be moved,
//! a second run (a second device), a Cancel, and the scan that no other code of a source moves a note.

use super::migrate::{self, journal, open_links, Inputs, Report};
use crate::busy::Cancel;
use crate::vault::Vault;
use crate::vault_state::VaultSettings;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

pub(super) fn read(root: &Path, rel: &str) -> String {
    fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

pub(super) fn there(root: &Path, rel: &str) -> bool {
    root.join(rel).exists()
}

pub(super) fn inputs() -> Inputs {
    // the two global settings are below the addons folder, whatever folder the old notes lie in (ADDON-039)
    Inputs { settings: VaultSettings::default(), chat: "Chat".into(), clips: Some("webclipper".into()), social: String::new() }
}

pub(super) fn go(root: &Path, inputs: &Inputs) -> Report {
    migrate::run(crate::git::TreeGuard::shared_test(), root, inputs, &HashSet::new(), &Cancel::default(), &|_, _| {}).unwrap()
}

const CHAT: &str = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:test\"\nroom: Dev\nroom-id: \"!r:test\"\ndate: 2026-11-27\n---\n\n# Dev\n\n![[z_media/2026/11/chat.png]]\n";
const MAIL: &str = "---\ntype: email\nsubject: \"Hello\"\ndate: 2026-11-30 10:00\nimported: 2026-12-01\n---\n\n# Hello\n\n![[z_media/2026/11/att.pdf]]\n";
const POST: &str = "---\ntype: social-post\nsource: social\ndate: 2026-10-05 12:00\n---\n\n# A post\n";
const CLIP: &str = "---\ntype: web-clip\nurl: \"https://example.org\"\ndate: 2026-09-01 08:00\n---\n\n# Page\n\n![[z_media/2026/09/h1.png]]\n![[z_media/2026/09/h2.png]]\n";

/// Every released source in its old layout, the person's own notes that link to them and that must stay.
pub(super) fn old_vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(tag);
    put(&d, "Archiv/Chat/ada.test/Dev/2026-11/Dev 2026-11-27.md", CHAT);
    put(&d, "Mail/2026-12-01 Hello.md", MAIL);
    put(&d, "Social/2026-10-05 A post.md", POST);
    put(&d, "Archiv/webclipper/2026-09-01 Page.md", CLIP);
    for (f, bytes) in [("z_media/2026/11/chat.png", "chat"), ("z_media/2026/11/att.pdf", "pdf"), ("z_media/2026/09/h1.png", "h1"), ("z_media/2026/09/h2.png", "h2")] {
        put(&d, f, bytes);
    }
    put(&d, "Home.md", "# Home\n\n[[Dev 2026-11-27]] and [[Archiv/Chat/ada.test/Dev/2026-11/Dev 2026-11-27]] and [mail](Mail/2026-12-01 Hello.md).\n\n![[z_media/2026/09/h2.png]]\n");
    // the person's own: a mail note without the mark, an imported-looking note in their own address book, Zammad as it ships
    put(&d, "Own mail.md", "---\ntype: email\nsubject: \"Mine\"\ndate: 2026-01-02\n---\n\n# Mine\n");
    put(&d, "Zammad-Tickets/Work/2026/11/10001 Ticket.md", "---\ntype: zammad-ticket\nzammad-id: 1\ndate: 2026-11-01\n---\n\n# T\n");
    d
}

// spec: ADDON-020, ADDON-021, ADDON-029
#[test]
fn addon_021_each_released_source_in_its_old_layout_goes_to_its_dated_folder_and_its_files_to_data() {
    let d = old_vault("addons-move-all");
    let r = go(&d, &inputs());
    assert_eq!((r.notes, r.unmoved.len(), r.cancelled, r.complete), (4, 0, false, true), "{r:?}");
    // the notes, by their own month; the chat keeps account and room
    assert_eq!(read(&d, "addons/Chat/ada-test/Dev/2026/11/Dev 2026-11-27.md"), CHAT.replace("z_media/2026/11/chat.png", "addons/Chat/data/2026/11/Dev 2026-11-27 files/chat.png"));
    assert!(there(&d, "addons/Mail/2026/11/2026-12-01 Hello.md") && there(&d, "addons/Social/2026/10/2026-10-05 A post.md") && there(&d, "addons/webclipper/2026/09/2026-09-01 Page.md"));
    // the files: a file only its note embeds is moved, to the data folder of the source
    assert_eq!(read(&d, "addons/Chat/data/2026/11/Dev 2026-11-27 files/chat.png"), "chat");
    assert!(there(&d, "addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf") && there(&d, "addons/webclipper/data/2026/09/2026-09-01 Page files/h1.png"));
    assert!(!there(&d, "z_media/2026/11/chat.png") && !there(&d, "z_media/2026/11/att.pdf") && !there(&d, "z_media/2026/09/h1.png"));
    // the old folders are gone (they were empty), the person's own notes and Zammad are where they were
    assert!(!there(&d, "Archiv/Chat") && !there(&d, "Archiv/webclipper") && !there(&d, "Social"));
    assert!(there(&d, "Own mail.md") && there(&d, "Zammad-Tickets/Work/2026/11/10001 Ticket.md"), "an unmarked mail is the person's own and Zammad is not moved (ADDON-029)");
    // the old folders were no setting's value: the notes were found by their type, and the emptied folders they left are gone
    assert!(r.forget_import_folders);
    assert!(r.line().starts_with("Moved 4 notes and 4 files into the addons folder"), "{}", r.line());
}

// spec: ADDON-021
#[test]
fn addon_021_every_link_to_a_moved_note_or_file_is_rewritten_and_a_file_another_note_embeds_is_copied() {
    let d = old_vault("addons-move-links");
    let r = go(&d, &inputs());
    // the note that links to the chat note: a link by name stays a name, a path and a Markdown link follow
    let home = read(&d, "Home.md");
    assert!(home.contains("[[Dev 2026-11-27]]"), "{home}");
    assert!(home.contains("[[addons/Chat/ada-test/Dev/2026/11/Dev 2026-11-27]]"), "{home}");
    assert!(home.contains("(addons/Mail/2026/11/2026-12-01%20Hello.md)"), "{home}");
    // h2.png is embedded by the person's own note too: copied for the clip, the original stays and Home keeps its embed
    assert_eq!(read(&d, "z_media/2026/09/h2.png"), "h2");
    assert_eq!(read(&d, "addons/webclipper/data/2026/09/2026-09-01 Page files/h2.png"), "h2");
    assert!(home.contains("![[z_media/2026/09/h2.png]]"), "{home}");
    let clip = read(&d, "addons/webclipper/2026/09/2026-09-01 Page.md");
    assert!(clip.contains("![[addons/webclipper/data/2026/09/2026-09-01 Page files/h1.png]]") && clip.contains("![[addons/webclipper/data/2026/09/2026-09-01 Page files/h2.png]]"), "{clip}");
    assert_eq!(r.copied, 1, "{r:?}");
    assert!(r.rewritten.iter().any(|p| p == Path::new("Home.md")), "{:?}", r.rewritten);
    // nothing is dangling in the vault afterwards
    let v = Vault::open(&d).unwrap();
    assert!(v.notes.values().all(|n| n.resolved.iter().all(Option::is_some)), "a link was left red");
}

// spec: ADDON-022
#[test]
fn addon_022_a_file_that_cannot_be_moved_stays_is_named_and_is_moved_by_the_next_run() {
    let d = old_vault("addons-move-stuck");
    // a plain file where the data folder of the mail source belongs: the attachment cannot be put there
    put(&d, "addons/Mail/data", "in the way");
    let r = go(&d, &inputs());
    assert_eq!(r.unmoved.len(), 1, "{r:?}");
    assert_eq!(r.unmoved[0].path, Path::new("z_media/2026/11/att.pdf"));
    assert!(!r.complete && r.line().contains("could not be moved") && r.line().contains("att.pdf"), "{}", r.line());
    assert!(there(&d, "addons/Mail/2026/11/2026-12-01 Hello.md") && there(&d, "z_media/2026/11/att.pdf"), "the note moved, the file stayed");
    assert!(read(&d, "addons/Mail/2026/11/2026-12-01 Hello.md").contains("![[z_media/2026/11/att.pdf]]"), "its link still finds the file");
    // the cause goes; the next start (or Move now) takes the file along
    fs::remove_file(d.join("addons/Mail/data")).unwrap();
    let again = go(&d, &inputs());
    assert_eq!((again.notes, again.files, again.unmoved.len()), (0, 1, 0), "the file is tried again at the next start: {again:?}");
    assert_eq!(read(&d, "addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf"), "pdf");
    assert!(!there(&d, "z_media/2026/11/att.pdf") && read(&d, "addons/Mail/2026/11/2026-12-01 Hello.md").contains("![[addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf]]"));
    assert!(migrate::retry::read(&d).is_empty() && go(&d, &Inputs { chat: "Chat".into(), clips: Some("webclipper".into()), ..inputs() }).is_idle(), "nothing is left to try");
}

// spec: ADDON-023, ADDON-040
#[test]
fn addon_023_the_old_lines_stay_in_the_journal_until_the_run_ended_and_a_journal_that_cannot_be_read_stops_the_run() {
    let d = old_vault("addons-move-journal-twice");
    let path = crate::device_local::local_dir(&d).join(journal::FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "done A.md\taddons/A.md\n").unwrap();
    let (opened, first) = journal::Journal::open(&d).unwrap();
    // (a second crash during the repair: the run is gone without `finish`)
    drop(opened);
    let (again, second) = journal::Journal::open(&d).unwrap();
    assert_eq!((first.done.len(), second.done), (1, first.done), "the next start repairs the same pair again");
    again.finish();
    assert!(!journal::interrupted(&d), "only the end of a run removes it");
    fs::write(&path, [0xff_u8, 0xfe]).unwrap();
    assert!(journal::Journal::open(&d).is_err(), "a journal that cannot be read stops the run");
    assert_eq!(fs::read(&path).unwrap(), [0xff_u8, 0xfe], "and is kept as it is");
}

// spec: ADDON-022, ADDON-023
#[test]
fn addon_023_an_interrupted_run_is_found_its_partial_copy_removed_and_the_move_goes_on() {
    let d = old_vault("addons-move-resume");
    // what a crash left: a journal of a run that did not end, a partial copy named in it, and a note moved already
    let partial = "addons/webclipper/data/2026/09/2026-09-01 Page files/h2.png.shale-move";
    put(&d, partial, "half");
    let done_from = "Social/2026-10-05 A post.md";
    let done_to = "addons/Social/2026/10/2026-10-05 A post.md";
    put(&d, done_to, POST);
    fs::remove_file(d.join(done_from)).unwrap();
    let dir = crate::device_local::local_dir(&d);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(journal::FILE), format!("tmp {partial}\ndone {done_from}\t{done_to}\n")).unwrap();
    assert!(journal::interrupted(&d));
    let r = go(&d, &inputs());
    assert!(r.resumed && r.complete, "{r:?}");
    assert!(!there(&d, partial), "the partial copy is removed");
    assert!(!journal::interrupted(&d), "a run that ended leaves no journal");
    assert!(there(&d, "addons/Chat/ada-test/Dev/2026/11/Dev 2026-11-27.md") && there(&d, "addons/Social/2026/10/2026-10-05 A post.md"));
    assert_eq!(read(&d, "addons/webclipper/data/2026/09/2026-09-01 Page files/h2.png"), "h2", "the copy is made whole");
}

// spec: ADDON-022, ADDON-029
#[test]
fn addon_029_a_second_run_finds_everything_moved_and_picks_up_what_an_older_device_wrote_into_an_old_folder() {
    let d = old_vault("addons-move-again");
    let first = go(&d, &inputs());
    assert!(first.notes > 0);
    // the second device (or the next start) finds the files moved: nothing to do, no journal, the same state
    let second = go(&d, &Inputs { chat: "Chat".into(), clips: Some("webclipper".into()), ..inputs() });
    assert!(second.is_idle(), "{second:?}");
    assert!(!journal::interrupted(&d));
    // an older Shale writes a chat day and a mail into the old folders again: the next run takes them
    put(&d, "Chat/ada.test/Dev/2026-12/Dev 2026-12-01.md", &CHAT.replace("2026-11-27", "2026-12-01").replace("![[z_media/2026/11/chat.png]]", ""));
    put(&d, "Mail/2026-12-02 Late.md", &MAIL.replace("2026-11-30 10:00", "2026-12-02 09:00").replace("![[z_media/2026/11/att.pdf]]", ""));
    let third = go(&d, &Inputs { chat: "Chat".into(), clips: Some("webclipper".into()), ..inputs() });
    assert_eq!(third.notes, 2, "{third:?}");
    assert!(there(&d, "addons/Chat/ada-test/Dev/2026/12/Dev 2026-12-01.md") && there(&d, "addons/Mail/2026/12/2026-12-02 Late.md"));
}

// spec: ADDON-022
#[test]
fn addon_022_a_taken_name_gets_a_number_and_nothing_is_overwritten() {
    let d = old_vault("addons-move-clash");
    put(&d, "addons/Mail/2026/11/2026-12-01 Hello.md", "the person's own file in the way");
    let r = go(&d, &inputs());
    assert_eq!(r.unmoved.len(), 0, "{r:?}");
    assert_eq!(read(&d, "addons/Mail/2026/11/2026-12-01 Hello.md"), "the person's own file in the way");
    assert!(read(&d, "addons/Mail/2026/11/2026-12-01 Hello 2.md").contains("type: email"));
}

// spec: ADDON-020
#[test]
fn addon_020_cancel_stops_between_two_notes_and_what_is_left_is_moved_by_the_next_run() {
    let d = old_vault("addons-move-cancel");
    let cancel = Cancel::default();
    cancel.cancel();
    let r = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &cancel, &|_, _| {}).unwrap();
    assert!(r.cancelled && r.notes == 0 && !r.complete, "{r:?}");
    assert!(r.line().contains("Cancelled"), "{}", r.line());
    assert!(there(&d, "Mail/2026-12-01 Hello.md") && !journal::interrupted(&d));
    assert_eq!(go(&d, &inputs()).notes, 4, "the next run moves it all");
    // progress is told before each note
    let d = old_vault("addons-move-progress");
    let seen = std::sync::Mutex::new(Vec::new());
    migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &Cancel::default(), &|done, total| seen.lock().unwrap().push((done, total))).unwrap();
    assert_eq!(*seen.lock().unwrap(), [(0, 4), (1, 4), (2, 4), (3, 4)]);
}

// spec: ADDON-022
#[test]
fn addon_022_a_note_with_unsaved_edits_stays_and_is_named() {
    let d = old_vault("addons-move-dirty");
    let skip: HashSet<PathBuf> = [PathBuf::from("Mail/2026-12-01 Hello.md")].into();
    let r = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &skip, &Cancel::default(), &|_, _| {}).unwrap();
    assert_eq!((r.notes, r.unmoved.len()), (3, 1), "{r:?}");
    assert!(r.unmoved[0].why.contains("unsaved") && there(&d, "Mail/2026-12-01 Hello.md"));
}

// spec: ADDON-006, ADDON-021
#[test]
fn addon_006_an_addons_folder_that_leaves_the_vault_stops_the_move_and_names_the_setting() {
    let d = old_vault("addons-move-escape");
    let out = test_dir::TestDir::new("addons-move-escape-out");
    let link = d.join("addons");
    let made = crate::test_links::link_dir(&out, &link);
    if !made {
        return;
    }
    let r = go(&d, &inputs());
    assert_eq!(r.notes, 0, "{r:?}");
    assert!(r.unmoved.len() >= 4 && r.unmoved.iter().all(|u| u.why.contains("folder")), "{r:?}");
    assert!(there(&d, "Mail/2026-12-01 Hello.md"), "nothing was written");
    assert!(fs::read_dir(&*out).unwrap().next().is_none(), "nothing went through the link");
}

// spec: ADDON-021
#[test]
fn addon_021_a_note_found_by_its_type_outside_every_folder_goes_to_the_source_and_the_own_folders_are_left() {
    let d = test_dir::TestDir::new("addons-move-type");
    put(&d, "Wherever/Some chat.md", CHAT.replace("![[z_media/2026/11/chat.png]]", "").as_str());
    // the person's own address book and z_media hold things that look like sources: they are not touched (ADDON-015)
    put(&d, "Adressbuch/Ann.md", MAIL);
    put(&d, "z_media/stray.md", POST);
    let r = go(&d, &Inputs { chat: "Chat".into(), clips: None, ..inputs() });
    assert_eq!(r.notes, 1, "{r:?}");
    assert!(there(&d, &format!("addons/Chat/{}/2026/11/Some chat.md", crate::vault::rel_to_string(&crate::chat::archive::room_dir(Path::new(""), "@ada:test", "Dev")))) && there(&d, "Adressbuch/Ann.md") && there(&d, "z_media/stray.md"));
    assert!(r.forget_import_folders);
}

// spec: ADDON-039, ADDON-019, SYNC-089
#[test]
fn addon_039_a_vault_not_moved_yet_with_a_folder_named_like_the_global_chat_folder_keeps_it_and_its_chat_notes_are_found_by_type() {
    let d = test_dir::TestDir::new("addons-037-vault-b");
    // the vault's own folder `Chat/` (another vault converted `Archive/Chat` to `Chat` already) and a chat note somewhere else
    put(&d, "Chat/Plain.md", "# Mine\n\nplain\n");
    put(&d, "Chat/Typed.md", "---\ntype: meeting\n---\n\n# Mine too\n");
    put(&d, "Elsewhere/Some chat.md", &CHAT.replace("![[z_media/2026/11/chat.png]]", ""));
    let cfg = crate::config::Config { chat_archive_folder: "Chat".into(), ..Default::default() };
    let vdata = crate::vault_state::VaultData::load(&d).0;
    let list = crate::source_folders::source_folders(&vdata, &cfg);
    assert!(list.iter().all(|f| f.folder != "Chat"), "not a source folder: {list:?}");
    assert!(list.iter().any(|f| f.folder == "addons/Chat"));
    assert!(!crate::source_folders::unlinked_folders(&vdata, &cfg).iter().any(|f| f == Path::new("Chat")), "its notes stay in the orphan checks and the Unlinked notes");
    let rules: Vec<String> = crate::git::ignore::Sources::of(&vdata, &cfg).rules().into_iter().map(|r| r.pattern).collect();
    assert!(!rules.iter().any(|r| r == "/Chat/"), "no ignore rule for it: {rules:?}");
    // the move leaves it alone and takes the chat note by its type
    let r = go(&d, &Inputs { chat: "Chat".into(), clips: None, ..inputs() });
    assert_eq!((r.notes, r.unmoved.len()), (1, 0), "{r:?}");
    assert!(there(&d, "Chat/Plain.md") && there(&d, "Chat/Typed.md"));
    assert!(!there(&d, "Elsewhere/Some chat.md") && there(&d, &format!("addons/Chat/{}/2026/11/Some chat.md", crate::vault::rel_to_string(&crate::chat::archive::room_dir(Path::new(""), "@ada:test", "Dev")))));
}

// spec: ADDON-039, ADDON-021
#[test]
fn addon_039_a_clip_note_is_found_by_its_type_and_url_wherever_it_lies_and_one_without_a_url_stays() {
    let d = test_dir::TestDir::new("addons-037-clips");
    let bare = CLIP.replace("![[z_media/2026/09/h1.png]]\n", "").replace("![[z_media/2026/09/h2.png]]\n", "");
    put(&d, "Web/2026-09-01 Page.md", &bare);
    put(&d, "Web/Mine.md", "---\ntype: web-clip\ntitle: \"no page\"\n---\n\n# Mine\n");
    let r = go(&d, &Inputs { clips: Some("Pages".into()), ..inputs() });
    assert_eq!((r.notes, r.unmoved.len()), (1, 0), "{r:?}");
    assert!(there(&d, "addons/Pages/2026/09/2026-09-01 Page.md") && there(&d, "Web/Mine.md"));
}

// spec: ADDON-027, ADDON-028
#[test]
fn addon_027_the_marker_is_a_version_and_a_newer_one_than_this_shale_knows_asks_for_an_update() {
    let mut s = VaultSettings::default();
    assert!(!migrate::is_moved(&s) && !migrate::needs_update(&s), "a vault not moved yet");
    s.addons_moved = migrate::MOVE_VERSION;
    assert!(migrate::is_moved(&s) && !migrate::needs_update(&s), "moved by this version");
    s.addons_moved = migrate::MOVE_VERSION + 1;
    assert!(migrate::is_moved(&s) && migrate::needs_update(&s), "moved by a newer Shale: update (ADDON-028)");
    // the marker is in the vault's settings file, so a second device of the synced vault reads it, and is left out while 0
    let d = test_dir::TestDir::new("addons-move-marker");
    assert!(!serde_json::to_string(&VaultSettings::default()).unwrap().contains("addons_moved"));
    let mut data = crate::vault_state::VaultData::load(&d).0;
    data.settings.addons_moved = migrate::MOVE_VERSION;
    data.save().unwrap();
    assert_eq!(crate::vault_state::VaultData::load(&d).0.settings.addons_moved, migrate::MOVE_VERSION);
}

// spec: ADDON-024, ZAM-036, ZAM-122, ADDON-034
#[test]
fn addon_024_no_other_code_of_a_source_moves_or_trashes_a_note() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut scanned = 0;
    let mut stack: Vec<PathBuf> = ["chat", "clip", "import", "social", "import.rs", "chat.rs", "clip.rs", "social.rs", "source_folders.rs", "addons/layout_note"].iter().map(|d| src.join(d)).filter(|p| p.exists()).collect();
    while let Some(p) = stack.pop() {
        if p.is_dir() {
            stack.extend(fs::read_dir(&p).unwrap().flatten().map(|e| e.path()));
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || name.ends_with("_tests.rs") || name == "fake_server.rs" {
            continue;
        }
        // (the cleanup the person switched on is the one other code that trashes or moves a file, and only for a file another note still
        // links to: `addons/retire.rs` with `addons/shared.rs`, outside the scanned folders; ZAM-122, ADDON-034)
        // two renames that are no move of a note of the vault: the clip spool quarantines a refused file (outside the vault, CLIP-010) and the
        // Word import puts a folder it made in a temporary folder into place (a new folder, never an existing note)
        if p.ends_with("clip/import.rs") || p.ends_with("import/docx.rs") {
            continue;
        }
        let text = fs::read_to_string(&p).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap();
        for bad in ["rename_noreplace", "rename_replace", "fs::rename", "move_into", "move_to_trash", ".trash(", "relocate"] {
            assert!(!code.contains(bad), "{} calls {bad}: moving a note belongs to addons/migrate.rs (ADDON-024)", p.display());
        }
        scanned += 1;
    }
    assert!(scanned > 40, "the scan looked at the sources: {scanned}");
}

// spec: ADDON-022
#[test]
fn addon_022_where_a_file_cannot_be_renamed_it_is_copied_checked_and_its_source_removed() {
    let d = old_vault("addons-move-fallback");
    migrate::FORCE_COPY_FALLBACK.with(|f| f.set(true));
    let r = go(&d, &inputs());
    migrate::FORCE_COPY_FALLBACK.with(|f| f.set(false));
    assert_eq!((r.notes, r.unmoved.len(), r.complete), (4, 0, true), "{r:?}");
    // the file is in its new place with its bytes, the source is gone, the note's link follows, nothing is left half done
    assert_eq!(read(&d, "addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf"), "pdf");
    assert!(!there(&d, "z_media/2026/11/att.pdf") && !there(&d, "z_media/2026/11/att.pdf.shale-move"));
    assert!(read(&d, "addons/Mail/2026/11/2026-12-01 Hello.md").contains("![[addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf]]"));
    assert!(!journal::interrupted(&d));
    let v = Vault::open(&d).unwrap();
    assert!(v.notes.values().all(|n| n.resolved.iter().all(Option::is_some)), "a link was left red");
}

// spec: ADDON-038, ADDON-021
#[test]
fn addon_038_the_vault_is_scanned_a_bounded_number_of_times_however_many_notes_move() {
    let d = test_dir::TestDir::new("addons-move-bounded");
    let mut home = String::from("# Home\n\n");
    for i in 0..60 {
        let day = format!("2026-{:02}-{:02}", 1 + i % 12, 1 + i % 28);
        put(&d, &format!("Mail/{day} Note {i}.md"), &format!("---\ntype: email\nsubject: \"Note {i}\"\ndate: {day} 10:00\nimported: 2026-12-01\n---\n\n# Note {i}\n\n![[z_media/att{i}.pdf]]\n"));
        put(&d, &format!("z_media/att{i}.pdf"), &format!("pdf {i}"));
        home.push_str(&format!("[mail {i}](Mail/{day} Note {i}.md)\n"));
    }
    put(&d, "Home.md", &home);
    crate::vault::RESCANS.with(|c| c.set(0));
    let r = go(&d, &inputs());
    let scans = crate::vault::RESCANS.with(std::cell::Cell::get);
    assert_eq!((r.notes, r.files, r.unmoved.len(), r.complete), (60, 60, 0, true), "{r:?}");
    // the open and the one pass at the end; never one per note or file (120 moves)
    assert!(scans <= 3, "the vault was scanned {scans} times for 120 moves");
    // every link of the person's own note and of each moved note follows (ADDON-021)
    let v = Vault::open(&d).unwrap();
    assert!(v.notes.values().all(|n| n.resolved.iter().all(Option::is_some)), "a link was left red");
    let home = read(&d, "Home.md");
    assert!(!home.contains("(Mail/") && home.contains("addons/Mail/"), "{home}");
    assert_eq!(r.rewritten.iter().filter(|p| p.starts_with("addons")).count(), 60, "each moved note had its embed rewritten");
    assert!(r.rewritten.iter().any(|p| p == Path::new("Home.md")));
}

// spec: ADDON-038, ADDON-023
#[test]
fn addon_038_a_crash_between_the_moves_and_the_link_pass_loses_nothing_and_the_next_run_finishes_the_links() {
    let d = old_vault("addons-move-crash-links");
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(true));
    let crashed = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &Cancel::default(), &|_, _| {});
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(false));
    assert!(crashed.is_err());
    // the files are in their new places, the journal says so, and the links of the person's own note still name the old ones
    assert!(journal::interrupted(&d));
    assert!(there(&d, "addons/Mail/2026/11/2026-12-01 Hello.md") && !there(&d, "Mail/2026-12-01 Hello.md") && there(&d, "addons/Chat/data/2026/11/Dev 2026-11-27 files/chat.png"));
    assert!(read(&d, "Home.md").contains("(Mail/2026-12-01 Hello.md)"));
    // the next run takes the journal up, repairs the links by the file names and ends the move
    let r = go(&d, &inputs());
    assert!(r.resumed && r.complete, "{r:?}");
    assert!(!journal::interrupted(&d));
    let v = Vault::open(&d).unwrap();
    assert!(v.notes.values().all(|n| n.resolved.iter().all(Option::is_some)), "a link was left red");
    assert!(!read(&d, "Home.md").contains("(Mail/2026-12-01 Hello.md)"));
    assert!(read(&d, "addons/Chat/ada-test/Dev/2026/11/Dev 2026-11-27.md").contains("![[addons/Chat/data/2026/11/Dev 2026-11-27 files/chat.png]]"));
}

// spec: ADDON-038, ADDON-023
#[test]
fn addon_038_after_a_crash_two_attachments_of_one_name_are_told_apart_by_the_journal() {
    let d = test_dir::TestDir::new("addons-move-crash-same-name");
    let mail = |n: &str, day: &str| format!("---\ntype: email\nsubject: \"{n}\"\ndate: {day} 10:00\nimported: 2026-12-01\n---\n\n# {n}\n\n![[z_media/{n}/image.png]]\n");
    put(&d, "Mail/2026-12-01 A.md", &mail("A", "2026-12-01"));
    put(&d, "Mail/2026-12-02 B.md", &mail("B", "2026-12-02"));
    put(&d, "z_media/A/image.png", "picture of A");
    put(&d, "z_media/B/image.png", "picture of B");
    put(&d, "Linker.md", "# Linker\n\n![[z_media/A/image.png]]\n![[z_media/B/image.png]]\n[a](Mail/2026-12-01 A.md)\n");
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(true));
    let crashed = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &Cancel::default(), &|_, _| {});
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(false));
    assert!(crashed.is_err());
    let r = go(&d, &inputs());
    assert!(r.resumed && r.complete, "{r:?}");
    let v = Vault::open(&d).unwrap();
    assert!(v.notes.values().all(|n| n.resolved.iter().all(Option::is_some)), "a link was left red");
    let target = |note: &str, i: usize| {
        let n = &v.notes[Path::new(note)];
        n.resolved[i].clone().unwrap()
    };
    // each link points at the picture of its own note, not at the other one of the same name
    let (a, b) = (target("addons/Mail/2026/12/2026-12-01 A.md", 0), target("addons/Mail/2026/12/2026-12-02 B.md", 0));
    assert_eq!((read(&d, &crate::vault::rel_to_string(&a)), read(&d, &crate::vault::rel_to_string(&b))), ("picture of A".to_string(), "picture of B".to_string()));
    // the person's own note embeds both: the files are copied for the notes and the originals stay where Linker finds them (ADDON-021)
    assert_eq!((target("Linker.md", 0), target("Linker.md", 1)), (PathBuf::from("z_media/A/image.png"), PathBuf::from("z_media/B/image.png")));
}

// spec: ADDON-038, ADDON-022
#[test]
fn addon_038_a_crash_after_a_file_crossed_a_mount_loses_nothing_and_the_next_run_removes_the_original() {
    let d = old_vault("addons-move-crash-fallback");
    migrate::FORCE_COPY_FALLBACK.with(|f| f.set(true));
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(true));
    let crashed = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &Cancel::default(), &|_, _| {});
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(false));
    migrate::FORCE_COPY_FALLBACK.with(|f| f.set(false));
    assert!(crashed.is_err());
    // both places hold the bytes: nothing is lost, the original is removed only later
    assert_eq!(read(&d, "z_media/2026/11/att.pdf"), "pdf");
    assert_eq!(read(&d, "addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf"), "pdf");
    let r = go(&d, &inputs());
    assert!(r.resumed && r.complete, "{r:?}");
    assert!(!there(&d, "z_media/2026/11/att.pdf"), "the original goes once the links point at the copy");
    assert!(read(&d, "addons/Mail/2026/11/2026-12-01 Hello.md").contains("![[addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf]]"));
    // a file another note embeds keeps its original for good; only the moved note it was copied for embeds the copy
    assert_eq!(read(&d, "z_media/2026/09/h2.png"), "h2");
    assert!(read(&d, "addons/webclipper/2026/09/2026-09-01 Page.md").contains("![[addons/webclipper/data/2026/09/2026-09-01 Page files/h2.png]]"));
    assert!(read(&d, "Home.md").contains("![[z_media/2026/09/h2.png]]"));
    let v = Vault::open(&d).unwrap();
    assert!(v.notes.values().all(|n| n.resolved.iter().all(Option::is_some)), "a link was left red");
}

// spec: ADDON-021, VAULT-053
#[test]
fn vault_053_the_old_attachments_of_a_source_are_found_in_the_chosen_media_folder_and_a_note_s_own_media_stays() {
    let d = test_dir::TestDir::new("addons-move-media-setting");
    put(&d, ".shale/settings.json", r#"{"media": {"folder": "Pics", "dated": false}}"#);
    put(&d, "Archiv/Chat/ada.test/Dev/2026-11/Dev 2026-11-27.md", &CHAT.replace("z_media/2026/11/chat.png", "Pics/chat.png"));
    put(&d, "Pics/chat.png", "chat");
    // the person's own file in the media folder, linked by their own note, and a note that lies in the media folder
    put(&d, "Own.md", "# Own\n\n![[Pics/own.png]]\n");
    put(&d, "Pics/own.png", "own");
    put(&d, "Pics/stray.md", MAIL);
    let settings = VaultSettings { media: crate::media::MediaFolder { dir: "Pics".into(), dated: false }, ..VaultSettings::default() };
    let r = go(&d, &Inputs { settings, clips: None, ..inputs() });
    assert_eq!((r.notes, r.unmoved.len(), r.complete), (1, 0, true), "{r:?}");
    assert_eq!(read(&d, "addons/Chat/ada-test/Dev/2026/11/Dev 2026-11-27.md"), CHAT.replace("z_media/2026/11/chat.png", "addons/Chat/data/2026/11/Dev 2026-11-27 files/chat.png"));
    assert!(!there(&d, "Pics/chat.png"), "the source's attachment left the media folder");
    assert_eq!(read(&d, "addons/Chat/data/2026/11/Dev 2026-11-27 files/chat.png"), "chat");
    assert!(there(&d, "Pics/own.png") && there(&d, "Pics/stray.md") && read(&d, "Own.md").contains("![[Pics/own.png]]"), "a note's own media is never moved");
}

// spec: SEC-047, SEC-056, SEC-079
#[test]
fn sec_056_the_retry_list_is_not_written_through_a_linked_local_folder() {
    let d = test_dir::TestDir::new("migrate-retry-link");
    let outside = test_dir::TestDir::new("migrate-retry-outside");
    if !crate::test_links::link_dir(&outside, &d.join(".shale")) {
        return;
    }
    let left = [migrate::retry::Retry { note: "a.md".into(), files_dir: "f".into(), from: "b.png".into(), copy: false }];
    assert!(migrate::retry::write(&d, &left).is_err());
    assert!(fs::read_dir(&*outside).unwrap().next().is_none(), "nothing reached the folder behind the link");
}

// spec: ADDON-023, ADDON-040
#[test]
fn addon_023_a_repair_that_fails_is_told_and_one_that_has_nothing_to_do_is_not_a_failure() {
    let d = old_vault("addons-move-repair-fails");
    put(&d, "Notes/A.md", "See [[Mail/B.md]]\n");
    // (the copy has another name: a link with the end of its path would still find it, and nothing had to be repaired)
    put(&d, "addons/Mail/C.md", "b\n");
    let mut vault = crate::vault::Vault::open(&d).unwrap();
    let done = vec![(PathBuf::from("Mail/B.md"), PathBuf::from("addons/Mail/C.md"))];
    // (the note is a folder now: it cannot be rewritten, the repair says so)
    fs::remove_file(d.join("Notes/A.md")).unwrap();
    fs::create_dir_all(d.join("Notes/A.md")).unwrap();
    // (it is an open link now, with the reason, not a stop: ADDON-042)
    let repaired = migrate::repair_links(crate::git::TreeGuard::shared_test(), &mut vault, &done, &[]);
    assert_eq!(repaired.open.len(), 1, "{:?}", repaired.open);
    assert_eq!((repaired.open[0].note.as_path(), repaired.open[0].old.as_path()), (Path::new("Notes/A.md"), Path::new("Mail/B.md")));
    // a note that is gone since is no failure
    let gone = vec![(PathBuf::from("Mail/Gone.md"), PathBuf::from("addons/Mail/Gone.md"), Some(PathBuf::from("Notes/Gone.md")))];
    assert!(migrate::repair_links(crate::git::TreeGuard::shared_test(), &mut vault, &[], &gone).open.is_empty());
}

// spec: ADDON-023, ADDON-038
#[test]
fn addon_038_after_an_interrupted_move_a_path_link_to_a_note_follows_it_also_when_another_note_has_its_name() {
    let d = test_dir::TestDir::new("addons-move-note-links");
    // two notes of one name moved; the links name the old paths, with and without `.md` (the repair by file name cannot tell the two apart)
    put(&d, "addons/Mail/2026/B.md", "mail\n");
    put(&d, "addons/Social/2026/B.md", "post\n");
    put(&d, "A.md", "[[Mail/B.md]] [[Social/B]] [m](Mail/B.md) [[Mail/Other]]\n");
    let mut vault = crate::vault::Vault::open(&d).unwrap();
    let done = [("Mail/B.md", "addons/Mail/2026/B.md"), ("Social/B.md", "addons/Social/2026/B.md")].map(|(f, t)| (PathBuf::from(f), PathBuf::from(t)));
    assert!(migrate::repair_links(crate::git::TreeGuard::shared_test(), &mut vault, &done, &[]).open.is_empty());
    let mail = PathBuf::from("addons/Mail/2026/B.md");
    let resolved = &vault.notes[Path::new("A.md")].resolved;
    assert_eq!(resolved[..], [Some(mail.clone()), Some(PathBuf::from("addons/Social/2026/B.md")), Some(mail), None], "{}", read(&d, "A.md"));
    assert!(read(&d, "A.md").ends_with("[[Mail/Other]]\n"), "a link that names no moved file stays as it was");
}

// spec: ADDON-038
#[test]
fn addon_038_a_link_to_a_file_without_an_extension_is_not_taken_for_one_to_the_moved_note_of_that_name() {
    let d = test_dir::TestDir::new("addons-move-no-extension");
    put(&d, "Mail/B", "a file of its own\n");
    put(&d, "addons/Mail/2026/B.md", "mail\n");
    put(&d, "A.md", "[[Mail/B]]\n");
    let mut vault = crate::vault::Vault::open(&d).unwrap();
    assert_eq!(vault.notes[Path::new("A.md")].resolved[..], [Some(PathBuf::from("Mail/B"))], "the link finds the file");
    let done = [(PathBuf::from("Mail/B.md"), PathBuf::from("addons/Mail/2026/B.md"))];
    let repaired = migrate::repair_links(crate::git::TreeGuard::shared_test(), &mut vault, &done, &[]);
    assert!(repaired.open.is_empty() && repaired.rewritten.is_empty());
    assert_eq!(read(&d, "A.md"), "[[Mail/B]]\n");
}

/// Every file and folder of `root` with its bytes (None: a folder).
pub(super) fn bytes_of(root: &Path) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in fs::read_dir(&dir).unwrap().flatten() {
            let path = e.path();
            let rel = path.strip_prefix(root).unwrap().to_path_buf();
            if e.file_type().unwrap().is_dir() {
                out.insert(rel, None);
                stack.push(path);
            } else {
                out.insert(rel, Some(fs::read(&path).unwrap()));
            }
        }
    }
    out
}

// spec: ADDON-041
#[test]
fn addon_041_the_count_for_the_question_reads_only_and_names_the_notes_the_files_and_the_notes_whose_links_change() {
    let d = old_vault("addons-move-preview");
    let dir = crate::device_local::local_dir(&d);
    // a journal of an interrupted move and a list of files left over: counted as there, never read for repair
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(journal::FILE), "tmp Mail/x.md.shale-move\n").unwrap();
    put(&d, "Mail/x.md.shale-move", "half");
    let before = bytes_of(&d);
    let vault = Vault::open(&d).unwrap();
    let p = migrate::preview::make(&vault, &inputs());
    assert_eq!(bytes_of(&d), before, "counting changes nothing: the journal and the partial copy stay");
    assert_eq!(p.groups.iter().map(|g| g.notes).sum::<usize>(), 4, "{p:?}");
    let mail = p.groups.iter().find(|g| g.from == "Mail").expect("the mail note");
    assert_eq!((mail.notes, mail.files, mail.to.as_str()), (1, 1, "addons/Mail"), "{p:?}");
    assert!(p.groups.iter().any(|g| g.from == "Social" && g.notes == 1 && g.files == 0));
    assert_eq!(p.rewritten, 4, "Home and the chat, mail and clip notes link to something that moves: {p:?}");
    assert!(p.interrupted, "the journal is noticed, not read");
    // a vault with nothing outside the addons folder has nothing to count
    let e = test_dir::TestDir::new("addons-move-preview-empty");
    put(&e, "Note.md", "# Note\n");
    let p = migrate::preview::make(&Vault::open(&e).unwrap(), &inputs());
    assert_eq!((p.groups.len(), p.rewritten, p.left_files, p.interrupted), (0, 0, 0, false));
}

// spec: ADDON-041, ADDON-024
#[test]
fn addon_041_only_the_window_runs_the_move_the_command_line_never_moves() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    let mut scanned = 0;
    while let Some(p) = stack.pop() {
        if p.is_dir() {
            stack.extend(fs::read_dir(&p).unwrap().flatten().map(|e| e.path()));
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        // the move itself and the one place that runs it; tests may call it
        let allowed = p.ends_with("addons/migrate.rs") || p.ends_with("app/addons_move.rs");
        if !name.ends_with(".rs") || name.ends_with("tests.rs") || allowed {
            continue;
        }
        let text = fs::read_to_string(&p).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap();
        scanned += 1;
        if !code.contains("addons::migrate") {
            continue;
        }
        assert!(!code.contains("addons::migrate::run") && !code.contains("migrate::run("), "{} runs the move: only app/addons_move.rs does (ADDON-041)", p.display());
        // `use crate::addons::migrate::{self, run}` brings it in as well
        for part in code.split("addons::migrate::{").skip(1) {
            let list = part.split('}').next().unwrap_or("");
            assert!(!list.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == "run"), "{} imports the run of the move: only app/addons_move.rs may (ADDON-041)", p.display());
        }
    }
    assert!(scanned > 200, "the scan looked at the whole source: {scanned}");
}

/// A run that changes `rel` on the first call of its progress, as a person editing the note while the move runs: the link pass finds the note
/// changed since it was noted and leaves it alone. Natural and portable: no permissions, no clock.
pub(super) fn go_while_editing(root: &Path, rel: &str, text: &str, inputs: &Inputs) -> Result<Report, String> {
    let done = std::cell::Cell::new(false);
    migrate::run(crate::git::TreeGuard::shared_test(), root, inputs, &HashSet::new(), &Cancel::default(), &|_, _| {
        if !done.replace(true) {
            fs::write(root.join(rel), text).unwrap();
        }
    })
}

fn open_of(d: &Path) -> Vec<open_links::Open> {
    open_links::peek(d).entries
}

// spec: ADDON-043
#[test]
fn addon_043_a_note_whose_journal_line_cannot_be_written_is_not_moved() {
    let d = old_vault("addons-move-journal-line-note");
    let mut vault = Vault::open(&d).unwrap();
    let plan = migrate::plan::make(&vault, &inputs());
    let item = plan.items.iter().find(|i| i.from == Path::new("Mail/2026-12-01 Hello.md")).unwrap();
    let mut journal = journal::Journal::unwritable(&d).unwrap();
    let (mut report, mut batch) = (Report::default(), migrate::Batch::default());
    migrate::move_item(crate::git::TreeGuard::shared_test(), &mut vault, &inputs(), item, &mut journal, &mut report, &mut batch);
    assert_eq!(report.unmoved.len(), 1, "{report:?}");
    assert!(report.unmoved[0].why.contains("journal"), "{report:?}");
    assert!(there(&d, "Mail/2026-12-01 Hello.md") && !there(&d, "addons") && batch.moves.is_empty() && report.notes == 0, "nothing moved");
}

// spec: ADDON-043
#[test]
fn addon_043_a_file_whose_journal_line_cannot_be_written_is_not_moved_and_the_next_run_moves_it() {
    let d = old_vault("addons-move-journal-line-file");
    let mut vault = Vault::open(&d).unwrap();
    let mut journal = journal::Journal::unwritable(&d).unwrap();
    let mut batch = migrate::Batch::default();
    let f = migrate::plan::FileMove { from: PathBuf::from("z_media/2026/11/att.pdf"), copy: false };
    let moved = migrate::move_file(crate::git::TreeGuard::shared_test(), &mut vault, &mut journal, Path::new("Mail/2026-12-01 Hello.md"), &f, Path::new("addons/Mail/data/x"), &mut batch);
    assert!(moved.is_err());
    assert_eq!(read(&d, "z_media/2026/11/att.pdf"), "pdf");
    assert!(!there(&d, "addons") && batch.moves.is_empty(), "not moved, so no link has to follow it");
    // the file that crosses a mount: its line is written first as well
    let mut batch = migrate::Batch::default();
    migrate::FORCE_COPY_FALLBACK.with(|c| c.set(true));
    let moved = migrate::move_file(crate::git::TreeGuard::shared_test(), &mut vault, &mut journal, Path::new("Mail/2026-12-01 Hello.md"), &f, Path::new("addons/Mail/data/x"), &mut batch);
    migrate::FORCE_COPY_FALLBACK.with(|c| c.set(false));
    assert!(moved.is_err());
    assert_eq!(read(&d, "z_media/2026/11/att.pdf"), "pdf");
    assert!(!there(&d, "addons/Mail/data/x/att.pdf") && !there(&d, "addons/Mail/data/x/att.pdf.shale-move") && batch.moves.is_empty());
    let r = go(&d, &inputs());
    assert!(r.complete && there(&d, "addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf"), "{r:?}");
}

// spec: ADDON-043, ADDON-038
#[test]
fn addon_043_the_line_comes_before_the_rename_and_a_stop_right_after_it_is_resumed_by_what_is_on_disk() {
    let d = old_vault("addons-move-write-ahead");
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(true));
    let crashed = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &Cancel::default(), &|_, _| {});
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(false));
    assert!(crashed.is_err());
    let text = fs::read_to_string(crate::device_local::local_dir(&d).join(journal::FILE)).unwrap();
    assert!(text.contains("move Mail/2026-12-01 Hello.md\taddons/Mail/2026/11/2026-12-01 Hello.md"), "{text}");
    // the line of a rename that never happened (the file is where it was, the name is free) claims nothing
    fs::write(crate::device_local::local_dir(&d).join(journal::FILE), "move Home.md\taddons/Home.md\n").unwrap();
    let (_j, left) = journal::Journal::open(&d).unwrap();
    assert!(left.done.is_empty(), "{left:?}");
    drop(_j);
    // a `to` that was there for another reason with its `from` still there is not taken for a move either
    fs::write(crate::device_local::local_dir(&d).join(journal::FILE), "move Home.md\taddons/Mail/2026/11/2026-12-01 Hello.md\n").unwrap();
    let (_j, left) = journal::Journal::open(&d).unwrap();
    assert!(left.done.is_empty(), "{left:?}");
}

// spec: ADDON-043
#[test]
fn addon_043_a_move_line_whose_from_is_still_there_claims_nothing_even_when_its_to_is_there() {
    let d = old_vault("addons-move-line-both-there");
    put(&d, "Both.md", "from");
    put(&d, "addons/Both.md", "something else, there for another reason");
    let path = crate::device_local::local_dir(&d).join(journal::FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "move Both.md\taddons/Both.md\n").unwrap();
    // (the line that makes it fail: `&& !root.join(&from).exists()` in `Journal::open`, `journal.rs`)
    let (_j, left) = journal::Journal::open(&d).unwrap();
    assert!(left.done.is_empty(), "a rename that did not happen (the file is where it was) is not claimed: {left:?}");
    drop(_j);
    // the same line, with the file gone from its place: the rename happened, and the disk says so
    fs::remove_file(d.join("Both.md")).unwrap();
    let (_j, left) = journal::Journal::open(&d).unwrap();
    assert_eq!(left.done, vec![(PathBuf::from("Both.md"), PathBuf::from("addons/Both.md"))]);
}

// spec: ADDON-043
#[test]
fn addon_043_a_journal_in_the_old_format_and_one_in_the_new_are_both_read() {
    let d = old_vault("addons-move-journal-formats");
    put(&d, "addons/B.md", "b");
    put(&d, "addons/D.md", "d");
    let path = crate::device_local::local_dir(&d).join(journal::FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "done A.md\taddons/B.md\nmove C.md\taddons/D.md\ncopy x.png\taddons/x.png\tN.md\n").unwrap();
    let (_j, left) = journal::Journal::open(&d).unwrap();
    assert_eq!(left.done, vec![(PathBuf::from("A.md"), PathBuf::from("addons/B.md")), (PathBuf::from("C.md"), PathBuf::from("addons/D.md"))]);
    assert_eq!(left.copies.len(), 1);
}

// spec: ADDON-043
#[test]
fn addon_043_the_files_of_a_note_that_moved_before_a_stop_are_taken_along_by_the_next_run_and_none_is_copied_twice() {
    let d = old_vault("addons-move-stop-before-files");
    let from = "Archiv/webclipper/2026-09-01 Page.md";
    let item = {
        let vault = Vault::open(&d).unwrap();
        migrate::plan::make(&vault, &inputs()).items.into_iter().find(|i| i.from == Path::new(from)).unwrap()
    };
    let (to, files) = ("addons/webclipper/2026/09/2026-09-01 Page.md", "addons/webclipper/data/2026/09/2026-09-01 Page files");
    let (mut j, _) = journal::Journal::open(&d).unwrap();
    // the record alone claims nothing: the note has not moved yet
    j.moving_note(Path::new(from), Path::new(to), Path::new(files), &item.files).unwrap();
    drop(j);
    assert!(journal::Journal::open(&d).unwrap().1.files.is_empty());
    // the note moved, then everything stopped: h1.png (its own) and h2.png (Home embeds it too) are where they were
    put(&d, to, CLIP);
    fs::remove_file(d.join(from)).unwrap();
    assert_eq!(journal::Journal::open(&d).unwrap().1.files.len(), 2);
    let r = go(&d, &inputs());
    assert!(r.resumed && r.complete, "{r:?}");
    assert_eq!((read(&d, &format!("{files}/h1.png")), read(&d, &format!("{files}/h2.png"))), ("h1".into(), "h2".into()));
    assert!(!there(&d, "z_media/2026/09/h1.png") && there(&d, "z_media/2026/09/h2.png"), "the file of its own moved, the shared one was copied");
    assert_eq!(read(&d, to), CLIP.replace("z_media/2026/09", files));
    // a stop after the copy took its name: the next run does not make a second one
    let (mut j, _) = journal::Journal::open(&d).unwrap();
    j.moving_note(Path::new(from), Path::new(to), Path::new(files), &item.files).unwrap();
    j.copied(Path::new("z_media/2026/09/h2.png"), &Path::new(files).join("h2.png"), Path::new(to)).unwrap();
    drop(j);
    let before = bytes_of(&d.join("addons"));
    go(&d, &inputs());
    assert_eq!(bytes_of(&d.join("addons")), before);
}

// spec: ADDON-043
#[test]
fn addon_043_a_line_that_was_cut_off_does_not_swallow_the_next_record() {
    let d = test_dir::TestDir::new("addons-move-journal-cut-off");
    put(&d, "addons/B.md", "b");
    let path = crate::device_local::local_dir(&d).join(journal::FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "move A.md\taddo").unwrap();
    let (mut j, _) = journal::Journal::open(&d).unwrap();
    j.moving(Path::new("B.md"), Path::new("addons/B.md")).unwrap();
    drop(j);
    assert_eq!(journal::Journal::open(&d).unwrap().1.done, [(PathBuf::from("B.md"), PathBuf::from("addons/B.md"))]);
}

// spec: ADDON-043, ADDON-023
#[test]
fn addon_043_the_pairs_that_really_moved_are_read_from_the_disk_and_nothing_is_changed() {
    let d = test_dir::TestDir::new("addons-move-journal-moved");
    put(&d, "addons/A.md", "a"); // a move that happened: `from` is gone
    put(&d, "B.md", "b"); // one that never happened
    put(&d, "C.md", "c");
    put(&d, "addons/C.md", "other"); // both there: a `move` line claims nothing
    put(&d, "E.png", "same");
    put(&d, "addons/E.png", "same"); // a `done` line of a file that crossed a mount, the same bytes
    put(&d, "F.png", "one");
    put(&d, "addons/F.png", "two"); // the same line, other bytes
    put(&d, "G.png", "g");
    put(&d, "addons/G.png", "g"); // a copy: its original stays for good
    put(&d, "addons/H.md.shale-move", "partial");
    let path = crate::device_local::local_dir(&d).join(journal::FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = "move A.md\taddons/A.md\nmove B.md\taddons/B.md\nmove C.md\taddons/C.md\ndone E.png\taddons/E.png\ndone F.png\taddons/F.png\ncopy G.png\taddons/G.png\tN.md\ntmp addons/H.md.shale-move\n";
    fs::write(&path, text).unwrap();
    let want = vec![(PathBuf::from("A.md"), PathBuf::from("addons/A.md")), (PathBuf::from("E.png"), PathBuf::from("addons/E.png"))];
    assert_eq!(journal::moved(&d).unwrap(), want);
    assert!(there(&d, "addons/H.md.shale-move"), "a partial copy is not removed by reading");
    assert_eq!(fs::read_to_string(&path).unwrap(), text, "the journal is not changed");
    // no journal: no pair; one that cannot be read: an error
    fs::remove_file(&path).unwrap();
    assert!(journal::moved(&d).unwrap().is_empty());
    fs::create_dir_all(&path).unwrap();
    assert!(journal::moved(&d).is_err());
}

// spec: ADDON-021, ADDON-023
#[test]
fn addon_021_the_report_names_the_originals_of_the_copies_so_that_nothing_follows_them() {
    let d = old_vault("addons-move-kept");
    let r = go(&d, &inputs());
    assert_eq!(r.kept, vec![PathBuf::from("z_media/2026/09/h2.png")], "{r:?}");
    assert!(r.moves.iter().any(|(from, _)| from == Path::new("z_media/2026/09/h2.png")), "the copy is in the moves, for the history");
}

// spec: ADDON-042
#[test]
fn addon_042_a_note_that_cannot_be_rewritten_is_listed_by_path_blocks_nothing_and_the_next_run_finishes_it() {
    let d = old_vault("addons-move-open-note");
    let r = go_while_editing(&d, "Home.md", "# Home\n\n[mail](Mail/2026-12-01 Hello.md)\n\nedited meanwhile\n", &inputs()).unwrap();
    // the note is left as the person wrote it, and the state on disk and the line name it
    assert_eq!(read(&d, "Home.md"), "# Home\n\n[mail](Mail/2026-12-01 Hello.md)\n\nedited meanwhile\n");
    assert!(r.open_links.iter().any(|o| o.note == Path::new("Home.md")), "{r:?}");
    let listed = open_of(&d);
    assert!(listed.iter().any(|o| o.note == Path::new("Home.md") && o.old == Path::new("Mail/2026-12-01 Hello.md") && o.new == Path::new("addons/Mail/2026/11/2026-12-01 Hello.md") && o.why.contains("another program")), "{listed:?}");
    assert!(r.line().contains("“Home.md”"), "{}", r.line());
    // it blocks nothing: the journal is gone (sources and sync wait for a journal only) and the move is complete
    assert!(!journal::interrupted(&d) && r.complete, "{r:?}");
    // the next run (the cause is gone) rewrites it and the list is gone
    let again = go(&d, &inputs());
    assert!(again.open_links.is_empty() && open_of(&d).is_empty() && !crate::device_local::local_dir(&d).join(open_links::FILE).exists(), "{again:?}");
    assert!(read(&d, "Home.md").contains("(addons/Mail/2026/11/2026-12-01%20Hello.md)") && read(&d, "Home.md").contains("edited meanwhile"));
    assert!(again.rewritten.iter().any(|p| p == Path::new("Home.md")));
    let v = Vault::open(&d).unwrap();
    assert!(v.notes.values().all(|n| n.resolved.iter().all(Option::is_some)), "a link was left red");
}

// spec: ADDON-042
#[test]
fn addon_042_the_original_of_a_file_that_crossed_a_mount_stays_while_a_link_is_open_and_goes_when_it_is_followed() {
    let d = old_vault("addons-move-open-cross");
    let mail = "Mail/2026-12-01 Hello.md";
    migrate::FORCE_COPY_FALLBACK.with(|f| f.set(true));
    let r = go_while_editing(&d, mail, &format!("{MAIL}edited meanwhile\n"), &inputs());
    migrate::FORCE_COPY_FALLBACK.with(|f| f.set(false));
    let r = r.unwrap();
    assert_eq!(read(&d, "z_media/2026/11/att.pdf"), "pdf", "the original stays while a note still points at it");
    assert_eq!(read(&d, "addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf"), "pdf");
    assert!(open_of(&d).iter().any(|o| o.cross && o.old == Path::new("z_media/2026/11/att.pdf")), "{:?}", open_of(&d));
    assert!(r.complete);
    let again = go(&d, &inputs());
    assert!(!there(&d, "z_media/2026/11/att.pdf"), "followed: the original goes");
    assert!(open_of(&d).is_empty() && again.open_links.is_empty());
    assert!(read(&d, "addons/Mail/2026/11/2026-12-01 Hello.md").contains("![[addons/Mail/data/2026/11/2026-12-01 Hello files/att.pdf]]"));
}

// spec: ADDON-042
#[test]
fn addon_042_a_list_that_cannot_be_written_keeps_the_journal_and_the_next_run_goes_on() {
    let d = old_vault("addons-move-open-unwritable");
    let dir = crate::device_local::local_dir(&d);
    fs::create_dir_all(&dir).unwrap();
    // a link that leads nowhere in the place of the list: reading finds no list, writing one is refused (a link is never written through)
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.join("nowhere"), dir.join(open_links::FILE)).unwrap();
        let r = go_while_editing(&d, "Home.md", "# Home\n\n[mail](Mail/2026-12-01 Hello.md)\n\nedited\n", &inputs());
        assert!(r.is_err_and(|e| e.contains("open links")));
        assert!(journal::interrupted(&d), "the journal stays while the list is not kept");
        fs::remove_file(dir.join(open_links::FILE)).unwrap();
        let again = go(&d, &inputs());
        assert!(again.resumed && !journal::interrupted(&d), "{again:?}");
        assert!(read(&d, "Home.md").contains("(addons/Mail/2026/11/2026-12-01%20Hello.md)"), "the resume found the links still to follow");
    }
}

// spec: ADDON-042
#[test]
fn addon_042_a_damaged_list_is_kept_and_said_and_one_that_cannot_be_read_stops_the_run_untouched() {
    let d = old_vault("addons-move-open-damaged");
    let dir = crate::device_local::local_dir(&d);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(open_links::FILE);
    // a line that names a path outside the vault is damage as well
    fs::write(&file, "not a list\nA.md\t../x\tB.md\tA.md\tplain\twhy\n").unwrap();
    let r = go(&d, &inputs());
    let kept = r.open_broken.clone().expect("the damaged list was kept");
    assert!(kept.to_string_lossy().contains(".broken-") && fs::read_to_string(&kept).unwrap().starts_with("not a list"), "{kept:?}");
    assert!(r.line().contains(".broken-") && !file.exists());
    // one that cannot be read (a folder where it belongs) stops the run before anything is touched or opened
    fs::create_dir_all(&file).unwrap();
    let before = bytes_of(&d);
    let e = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &Cancel::default(), &|_, _| {}).unwrap_err();
    assert!(e.contains("cannot be read"), "{e}");
    assert_eq!(bytes_of(&d), before, "not one byte changed, the list was not overwritten");
}

// spec: ADDON-042
#[test]
fn addon_042_a_note_that_was_edited_or_whose_file_moved_again_meanwhile_is_not_pointed_at_a_wrong_target() {
    let d = test_dir::TestDir::new("addons-move-open-meanwhile");
    put(&d, "addons/Mail/data/f.png", "f");
    put(&d, "Edited.md", "# Edited\n\n[[Other]]\n");
    put(&d, "Other.md", "# Other\n");
    put(&d, "Renamed.md", "# Renamed\n\n![[old/f.png]]\n");
    put(&d, "Fine.md", "# Fine\n\n![[old/f.png]]\n");
    let entry = |note: &str, new: &str| open_links::Open { note: note.into(), old: "old/f.png".into(), new: new.into(), was: note.into(), cross: false, why: "earlier".into() };
    let list = [entry("Edited.md", "addons/Mail/data/f.png"), entry("Renamed.md", "addons/Mail/data/g.png"), entry("Fine.md", "addons/Mail/data/f.png"), entry("Gone.md", "addons/Mail/data/f.png")];
    open_links::write(&d, &list).unwrap();
    let r = go(&d, &inputs());
    assert_eq!(read(&d, "Edited.md"), "# Edited\n\n[[Other]]\n", "the link was changed by the person: nothing is rewritten");
    assert_eq!(read(&d, "Renamed.md"), "# Renamed\n\n![[old/f.png]]\n", "the new place is not there: not rewritten");
    assert!(read(&d, "Fine.md").contains("![[addons/Mail/data/f.png]]"));
    let left = open_of(&d);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].note == Path::new("Renamed.md") && left[0].why.contains("not there any more"), "{left:?}");
    assert_eq!(r.open_links, left);
}

// spec: ADDON-042
#[test]
fn addon_042_a_note_with_an_entry_of_its_own_for_the_old_path_is_not_pointed_at_the_target_of_another_entry() {
    let d = test_dir::TestDir::new("addons-move-open-own-entry");
    put(&d, "addons/f.png", "f");
    put(&d, "addons/g.png", "g");
    put(&d, "Z-Mine.md", "# Mine\n\n![[old/f.png]]\n");
    // the note of the first entry is gone; the second note has its own entry for the same old path, with another target (a note that is gone comes first in the list)
    open_links::write(&d, &[open_entry("A-Gone.md", "old/f.png", "addons/f.png"), open_entry("Z-Mine.md", "old/f.png", "addons/g.png")]).unwrap();
    go(&d, &inputs());
    // (the line that makes it fail: ` && !own.contains(&((*p).clone(), e.old.clone()))` in `follow_open`, `migrate.rs`)
    let mine = read(&d, "Z-Mine.md");
    assert!(mine.contains("addons/g.png") && !mine.contains("addons/f.png"), "the note goes where its own entry says: {mine}");
    assert!(open_of(&d).is_empty(), "{:?}", open_of(&d));
}

fn open_entry(note: &str, old: &str, new: &str) -> open_links::Open {
    open_links::Open { note: note.into(), old: old.into(), new: new.into(), was: note.into(), cross: false, why: "earlier".into() }
}

pub(super) const CANVAS: &str = r#"{"nodes":[{"id":"a","type":"file","file":"Mail/2026-12-01 Hello.md","x":0,"y":0,"width":240,"height":70}],"edges":[]}"#;
const CANVAS_EDITED: &str = r#"{"nodes":[{"id":"a","type":"file","file":"Mail/2026-12-01 Hello.md","x":0,"y":0,"width":240,"height":70},{"id":"c","type":"file","file":"Home.md","x":0,"y":320,"width":240,"height":70}],"edges":[]}"#;

// spec: ADDON-042
#[test]
fn addon_042_the_readable_entries_of_a_damaged_list_are_written_back_at_once_so_a_stop_after_the_load_loses_none() {
    let d = old_vault("addons-move-open-damaged-stop");
    open_links::write(&d, &[open_entry("Home.md", "old/f.png", "addons/f.png")]).unwrap();
    let file = crate::device_local::local_dir(&d).join(open_links::FILE);
    let mut text = fs::read_to_string(&file).unwrap();
    text.push_str("garbage\n");
    fs::write(&file, text).unwrap();
    // the run stops right after the load: the journal cannot be read
    let journal_file = crate::device_local::local_dir(&d).join(journal::FILE);
    fs::write(&journal_file, [0xff_u8, 0xfe]).unwrap();
    let e = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &Cancel::default(), &|_, _| {}).unwrap_err();
    assert!(e.contains("journal"), "{e}");
    let seen = open_links::peek(&d);
    assert!(!seen.damaged && seen.entries.len() == 1, "{seen:?}");
    assert!(fs::read_dir(crate::device_local::local_dir(&d)).unwrap().flatten().any(|f| f.file_name().to_string_lossy().contains(".broken-")), "the damaged file is kept");
}

// spec: ADDON-042
#[test]
fn addon_042_an_open_note_that_is_moved_in_the_same_run_stays_listed_under_its_new_path_and_the_next_run_finishes_it() {
    let d = old_vault("addons-move-open-moved-note");
    let mail = "Mail/2026-12-01 Hello.md";
    put(&d, mail, &format!("{MAIL}\n![[old/f.png]]\n"));
    open_links::write(&d, &[open_entry(mail, "old/f.png", "gone/new.png")]).unwrap();
    let r = go(&d, &inputs());
    let now = "addons/Mail/2026/11/2026-12-01 Hello.md";
    assert!(there(&d, now), "{r:?}");
    let listed = open_of(&d);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].note, Path::new(now), "the entry follows the note that this run moved");
    // the file is where the entry says now: the next run finishes it
    put(&d, "gone/new.png", "n");
    go(&d, &inputs());
    assert!(open_of(&d).is_empty());
    assert!(read(&d, now).contains("![[gone/new.png]]") && !read(&d, now).contains("old/f.png"));
}

// spec: ADDON-042
#[test]
fn addon_042_a_note_renamed_since_is_found_by_the_link_that_still_names_the_old_place_and_fixed() {
    let d = test_dir::TestDir::new("addons-move-open-renamed");
    put(&d, "addons/Mail/data/f.png", "f");
    put(&d, "Renamed note.md", "# Was Home\n\n![[old/f.png]]\n");
    open_links::write(&d, &[open_entry("Home.md", "old/f.png", "addons/Mail/data/f.png")]).unwrap();
    go(&d, &inputs());
    assert!(read(&d, "Renamed note.md").contains("![[addons/Mail/data/f.png]]"), "{}", read(&d, "Renamed note.md"));
    assert!(open_of(&d).is_empty());
}

// spec: ADDON-042
#[test]
fn addon_042_the_original_that_a_renamed_note_still_embeds_after_a_move_across_a_mount_is_followed_and_goes() {
    let d = test_dir::TestDir::new("addons-move-open-renamed-cross");
    put(&d, "z/f.png", "f");
    put(&d, "addons/Mail/data/f.png", "f");
    put(&d, "Renamed note.md", "# Was Home\n\n![[z/f.png]]\n");
    let mut cross = open_entry("Home.md", "z/f.png", "addons/Mail/data/f.png");
    cross.cross = true;
    open_links::write(&d, &[cross]).unwrap();
    go(&d, &inputs());
    assert!(read(&d, "Renamed note.md").contains("![[addons/Mail/data/f.png]]"), "{}", read(&d, "Renamed note.md"));
    assert!(!there(&d, "z/f.png") && read(&d, "addons/Mail/data/f.png") == "f" && open_of(&d).is_empty());
}

// spec: ADDON-042, ADDON-043
#[test]
fn addon_042_an_open_note_that_a_crashed_run_moved_is_still_followed_by_its_link_relative_to_the_old_folder() {
    let d = old_vault("addons-move-open-crash-moved");
    let mail = "Mail/2026-12-01 Hello.md";
    put(&d, mail, &format!("{MAIL}\n![[../old/f.png]]\n"));
    open_links::write(&d, &[open_entry(mail, "old/f.png", "kept/new.png")]).unwrap();
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(true));
    let crashed = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &Cancel::default(), &|_, _| {});
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(false));
    assert!(crashed.is_err());
    assert_eq!(open_of(&d)[0].note, Path::new(mail), "the list on disk still has the old path");
    put(&d, "kept/new.png", "n");
    go(&d, &inputs());
    let now = read(&d, "addons/Mail/2026/11/2026-12-01 Hello.md");
    assert!(now.contains("kept/new.png") && !now.contains("old/f.png"), "{now}");
    assert!(open_of(&d).is_empty());
}

// spec: ADDON-042
#[test]
fn addon_042_something_else_at_the_old_place_or_an_edited_copy_is_not_rewritten_and_is_told_while_a_link_names_it() {
    let d = test_dir::TestDir::new("addons-move-open-differ");
    put(&d, "old/f.png", "somebody else's");
    put(&d, "addons/Mail/data/f.png", "f");
    put(&d, "A.md", "# A\n\n![[old/f.png]]\n");
    // a file that crossed a mount, whose copy was edited since; the original is ours and still linked
    put(&d, "z/att.pdf", "pdf");
    put(&d, "addons/Mail/data/att.pdf", "pdf edited");
    put(&d, "B.md", "# B\n\n![[z/att.pdf]]\n");
    let mut cross = open_entry("B.md", "z/att.pdf", "addons/Mail/data/att.pdf");
    cross.cross = true;
    open_links::write(&d, &[open_entry("A.md", "old/f.png", "addons/Mail/data/f.png"), cross]).unwrap();
    go(&d, &inputs());
    assert_eq!(read(&d, "A.md"), "# A\n\n![[old/f.png]]\n");
    assert_eq!(read(&d, "B.md"), "# B\n\n![[z/att.pdf]]\n");
    assert_eq!(read(&d, "z/att.pdf"), "pdf", "the original stays");
    let left = open_of(&d);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.iter().all(|o| o.why.contains("differ")), "{left:?}");
    // the person points the link at the one they mean: the entries go
    put(&d, "A.md", "# A\n\n![[addons/Mail/data/f.png]]\n");
    put(&d, "B.md", "# B\n");
    go(&d, &inputs());
    assert!(open_of(&d).is_empty());
}

// spec: ADDON-042
#[test]
fn addon_042_an_open_link_to_a_note_stays_listed_with_and_without_its_md_until_it_is_followed() {
    for link in ["[[Mail/B.md]]", "[[Mail/B]]", "[m](Mail/B.md)"] {
        let d = test_dir::TestDir::new("addons-move-open-note-link");
        put(&d, "addons/Social/2026/B.md", "another note of that name\n");
        put(&d, "A.md", &format!("# A\n\n{link}\n"));
        open_links::write(&d, &[open_entry("A.md", "Mail/B.md", "addons/Mail/2026/B.md")]).unwrap();
        // the note is not at its new place: the link still names the old one, so the entry is not forgotten
        go(&d, &inputs());
        assert_eq!(read(&d, "A.md"), format!("# A\n\n{link}\n"));
        assert_eq!(open_of(&d).len(), 1, "{link}");
        put(&d, "addons/Mail/2026/B.md", "mail\n");
        go(&d, &inputs());
        assert!(open_of(&d).is_empty(), "{link}: {:?}", open_of(&d));
        let v = crate::vault::Vault::open(&d).unwrap();
        assert_eq!(v.notes[Path::new("A.md")].resolved[..], [Some(PathBuf::from("addons/Mail/2026/B.md"))], "{link}");
    }
}

// spec: ADDON-042
#[test]
fn addon_042_an_unrelated_red_link_of_the_same_file_name_does_not_keep_an_entry_for_ever() {
    let d = test_dir::TestDir::new("addons-move-open-unrelated");
    put(&d, "addons/Mail/data/f.png", "f");
    put(&d, "A.md", "# A\n\n![[elsewhere/f.png]]\n");
    open_links::write(&d, &[open_entry("A.md", "old/f.png", "gone/f.png")]).unwrap();
    go(&d, &inputs());
    assert!(open_of(&d).is_empty(), "{:?}", open_of(&d));
    assert_eq!(read(&d, "A.md"), "# A\n\n![[elsewhere/f.png]]\n");
}

// spec: ADDON-042
#[test]
fn addon_042_a_canvas_and_a_drawing_that_cannot_be_rewritten_are_listed_and_the_next_run_finishes_them() {
    let d = old_vault("addons-move-open-drawings");
    put(&d, "Plan.canvas", CANVAS);
    let scene = |extra: &str| crate::drawing::Scene::parse(&crate::drawing::SAMPLE_SCENE.replace("\"Idea\"", &format!("\"see [[Mail/2026-12-01 Hello]]{extra}\""))).unwrap().to_json();
    put(&d, "Sketch.excalidraw", &scene(""));
    // both are changed while the run goes on (a link added), so the link pass leaves them as they are
    let once = std::cell::Cell::new(false);
    let r = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &Cancel::default(), &|_, _| {
        if !once.replace(true) {
            fs::write(d.join("Plan.canvas"), CANVAS_EDITED).unwrap();
            fs::write(d.join("Sketch.excalidraw"), scene(" and [[Home]]")).unwrap();
        }
    })
    .unwrap();
    let listed = open_of(&d);
    assert!(listed.iter().any(|o| o.note == Path::new("Plan.canvas")) && listed.iter().any(|o| o.note == Path::new("Sketch.excalidraw")), "{listed:?} {r:?}");
    assert_eq!(read(&d, "Plan.canvas"), CANVAS_EDITED);
    go(&d, &inputs());
    assert!(open_of(&d).is_empty());
    let canvas = read(&d, "Plan.canvas");
    assert!(canvas.contains("addons/Mail/2026/11/2026-12-01 Hello.md") && canvas.contains("Home.md"), "{canvas}");
    assert!(!read(&d, "Sketch.excalidraw").contains("[[Mail/2026-12-01 Hello]]"), "{}", read(&d, "Sketch.excalidraw"));
}

// spec: ADDON-042, ADDON-038
#[test]
fn addon_042_a_crash_before_the_link_pass_is_repaired_for_a_canvas_too() {
    let d = old_vault("addons-move-crash-canvas");
    put(&d, "Plan.canvas", CANVAS);
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(true));
    let crashed = migrate::run(crate::git::TreeGuard::shared_test(), &d, &inputs(), &HashSet::new(), &Cancel::default(), &|_, _| {});
    migrate::CRASH_BEFORE_LINKS.with(|f| f.set(false));
    assert!(crashed.is_err());
    assert_eq!(read(&d, "Plan.canvas"), CANVAS);
    go(&d, &inputs());
    let canvas = read(&d, "Plan.canvas");
    assert!(canvas.contains("addons/Mail/2026/11/2026-12-01 Hello.md"), "{canvas}");
    assert!(!canvas.contains("\"Mail/2026-12-01 Hello.md\""));
}
