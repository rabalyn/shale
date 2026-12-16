//! The push check against real git and a real bare remote (#836, SYNC-092, SYNC-095, SYNC-096, ZAM-082).

use crate::git::tests::{write, Env};
use crate::git::*;
use crate::gitsync::{connect, sync, Report};
use std::path::{Path, PathBuf};

fn opts(env: &Env) -> Options {
    Options { private_folders: vec!["Adressbuch".into()], ..env.opts("test") }
}

fn sync_with(env: &Env, v: &Path, o: &Options) -> Report {
    sync(&env.git, v, o, &TreeLock::default()).unwrap()
}

/// The files of the remote's `main`, or none when the remote has no branch.
fn remote_files(env: &Env, remote: &Path) -> Vec<String> {
    if env.git(remote, &["for-each-ref", "refs/heads/main"]).is_empty() {
        return vec![];
    }
    env.git(remote, &["ls-tree", "-r", "--name-only", "main"]).lines().map(String::from).collect()
}

// spec: SYNC-092, ZAM-082, ADDON-019, ADDON-025
#[test]
fn addon_025_a_note_below_the_addons_folder_is_held_by_its_place_and_one_taken_out_by_its_type() {
    let env = Env::new("guard-addons");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Note.md", "a note\n");
    write(&v, "addons/Clips/2026/12/Clip.md", "A clip with no type\n");
    write(&v, "Dragged mail.md", "---\ntype: email\n---\nhi\n");
    write(&v, "Dragged ticket.md", "---\ntype: zammad-ticket\n---\nT\n");
    let o = Options { private_folders: vec!["addons".into()], ..env.opts("test") };
    let r = sync_with(&env, &v, &o);
    assert!(!r.pushed);
    let mut why: Vec<(String, guard::Why)> = r.blocked.iter().map(|f| (f.path.clone(), f.why.clone())).collect();
    why.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        why,
        vec![("Dragged mail.md".to_string(), guard::Why::Kind("email".into())), ("Dragged ticket.md".to_string(), guard::Why::Kind("zammad-ticket".into())), ("addons/Clips/2026/12/Clip.md".to_string(), guard::Why::Folder("addons".into())),]
    );
    assert_eq!(env.git(&v, &["ls-files"]).lines().collect::<Vec<_>>(), vec!["Note.md"]);
}

// spec: ADDON-039, SYNC-092
#[test]
fn addon_039_a_chat_note_outside_the_addons_folder_is_held_from_the_push_until_it_is_moved() {
    let env = Env::new("guard-chat-outside");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Note.md", "a note\n");
    // a vault not moved yet: the chats lie in the old folder, which no setting names any more
    write(&v, "Chat/ada.test/Dev/2026-11/Dev 2026-11-27.md", "---\ntype: chat-archive\n---\nprivate\n");
    let o = Options { private_folders: vec!["addons".into()], ..env.opts("test") };
    let r = sync_with(&env, &v, &o);
    assert!(!r.pushed);
    assert_eq!(r.blocked.iter().map(|f| (f.path.as_str(), f.why.clone())).collect::<Vec<_>>(), vec![("Chat/ada.test/Dev/2026-11/Dev 2026-11-27.md", guard::Why::Kind("chat-archive".into()))]);
    assert_eq!(env.git(&v, &["ls-files"]).lines().collect::<Vec<_>>(), vec!["Note.md"]);
    // after the move the note is below the addons folder, and the folder rule covers it
    std::fs::create_dir_all(v.join("addons/Chat/ada.test/Dev/2026/11")).unwrap();
    std::fs::rename(v.join("Chat/ada.test/Dev/2026-11/Dev 2026-11-27.md"), v.join("addons/Chat/ada.test/Dev/2026/11/Dev 2026-11-27.md")).unwrap();
    let r = sync_with(&env, &v, &o);
    assert_eq!(r.blocked.iter().map(|f| f.why.clone()).collect::<Vec<_>>(), vec![guard::Why::Folder("addons".into())]);
}

// spec: ADDON-039, CHAT-443, CHAT-448
#[test]
fn addon_039_a_chat_note_below_the_addons_folder_whose_rule_is_off_is_pushed_as_before() {
    let env = Env::new("guard-chat-rule-off");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Note.md", "a note\n");
    // the person turned the folder rule off to sync chats on purpose: the addons folder is no private folder
    write(&v, "addons/Chat/ada.test/Dev/2026/11/Dev 2026-11-27.md", "---\ntype: chat-archive\n---\nsynced on purpose\n");
    let r = sync_with(&env, &v, &env.opts("test"));
    assert!(r.blocked.is_empty(), "{:?}", r.blocked);
    assert!(remote_files(&env, &remote).contains(&"addons/Chat/ada.test/Dev/2026/11/Dev 2026-11-27.md".to_string()));
}

// spec: SYNC-092, ZAM-082
#[test]
fn a_file_in_a_personal_folder_is_held_back_and_the_push_does_not_happen() {
    let env = Env::new("guard-folder");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Note.md", "a note\n");
    write(&v, "Adressbuch/Max Mustermann.md", "---\ntype: person\n---\nMax\n");
    let r = sync_with(&env, &v, &opts(&env));
    assert!(!r.pushed, "nothing is pushed while a file waits for the check");
    assert_eq!(r.blocked.len(), 1);
    assert_eq!(r.blocked[0].path, "Adressbuch/Max Mustermann.md");
    assert_eq!(r.blocked[0].why, guard::Why::Folder("Adressbuch".into()));
    assert!(!r.blocked[0].committed, "the file is held back from the commit");
    assert!(r.summary().contains("push held back"), "{}", r.summary());
    // the rest is committed locally, the held-back file is not, and the remote has nothing
    assert_eq!(env.git(&v, &["ls-files"]).lines().collect::<Vec<_>>(), vec!["Note.md"]);
    assert!(remote_files(&env, &remote).is_empty());
    assert!(v.join("Adressbuch/Max Mustermann.md").exists(), "the file itself stays where it is");
}

// spec: DMS-063
#[test]
fn dms_063_the_record_of_downloaded_paperless_documents_is_held_back_like_a_personal_folder() {
    let env = Env::new("guard-paperless-record");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Note.md", "a note\n");
    write(&v, ".shale/paperless.json", "{\"version\": 1, \"files\": []}\n");
    let o = Options { private_folders: vec![crate::git::ignore::PAPERLESS_RECORD.into()], ..env.opts("test") };
    let r = sync_with(&env, &v, &o);
    assert!(!r.pushed, "nothing is pushed while the record waits for the check");
    assert_eq!(r.blocked.len(), 1);
    assert_eq!(r.blocked[0].path, ".shale/paperless.json");
    assert_eq!(r.blocked[0].why, guard::Why::Folder(".shale/paperless.json".into()));
    assert_eq!(env.git(&v, &["ls-files"]).lines().collect::<Vec<_>>(), vec!["Note.md"], "it is not committed");
}

// spec: SYNC-092
#[test]
fn a_note_of_a_private_type_outside_the_folders_is_held_back_too() {
    let env = Env::new("guard-type");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Mail/Re Offer.md", "---\ntype: email\n---\nHello\n");
    write(&v, "Plain.md", "---\ntype: note\n---\nHello\n");
    let r = sync_with(&env, &v, &opts(&env));
    assert_eq!(r.blocked.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["Mail/Re Offer.md"]);
    assert_eq!(r.blocked[0].why, guard::Why::Kind("email".into()));
    assert!(!r.pushed);
}

// spec: SYNC-092
#[test]
fn without_a_remote_nothing_is_held_back_and_the_local_history_keeps_everything() {
    let env = Env::new("guard-local");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Adressbuch/Max.md", "Max\n");
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.blocked.is_empty());
    assert_eq!(r.committed, 1);
}

// spec: SYNC-095, ZAM-082
#[test]
fn push_anyway_is_remembered_for_the_version_and_asked_again_after_the_file_changes() {
    let env = Env::new("guard-approve");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    let o = opts(&env);
    write(&v, "Adressbuch/Max.md", "Max, version one\n");
    let r = sync_with(&env, &v, &o);
    assert_eq!(r.blocked.len(), 1);

    // "push anyway (I checked)"
    guard::approve(&v, &r.blocked).unwrap();
    assert!(v.join(guard::CHECKED).exists());
    assert!(guard::Checked::load(&v).has("Adressbuch/Max.md", &r.blocked[0].blob));
    let r = sync_with(&env, &v, &o);
    assert!(r.blocked.is_empty(), "{:?}", r.blocked);
    assert!(r.pushed);
    assert!(remote_files(&env, &remote).contains(&"Adressbuch/Max.md".to_string()));

    // the file changes: it is another version, and the check is asked again
    write(&v, "Adressbuch/Max.md", "Max, version two\n");
    let r = sync_with(&env, &v, &o);
    assert_eq!(r.blocked.len(), 1, "a changed file is asked about again");
    assert!(!r.pushed);
    // the remote still has version one only
    assert_eq!(env.git(&remote, &["show", "main:Adressbuch/Max.md"]), "Max, version one");

    // the same text again (a change undone) is the version that was checked
    write(&v, "Adressbuch/Max.md", "Max, version one\n");
    let r = sync_with(&env, &v, &o);
    assert!(r.blocked.is_empty());
    assert!(r.pushed);
}

// spec: SYNC-092, SYNC-095
#[test]
fn a_file_that_is_committed_already_blocks_the_push_and_says_so() {
    let env = Env::new("guard-committed");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Adressbuch/Max.md", "Max\n");
    // a vault without a remote commits it into its own history (SYNC-006)
    assert_eq!(sync_with(&env, &v, &opts(&env)).committed, 1);
    // the remote comes later
    let remote = env.bare();
    connect(&env.git, &v, remote.to_str().unwrap()).unwrap();
    let r = sync_with(&env, &v, &opts(&env));
    assert_eq!(r.blocked.len(), 1);
    assert!(r.blocked[0].committed, "an ignore rule cannot keep a committed file out of the push");
    assert!(!r.pushed);
    assert!(remote_files(&env, &remote).is_empty());
    guard::approve(&v, &r.blocked).unwrap();
    assert!(sync_with(&env, &v, &opts(&env)).pushed);
}

// spec: SYNC-088, SYNC-092, ZAM-082
#[test]
fn excluding_a_held_back_file_with_an_ignore_rule_lets_the_rest_go() {
    let env = Env::new("guard-exclude");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    let o = opts(&env);
    write(&v, "Note.md", "a note\n");
    write(&v, "Adressbuch/Max.md", "Max\n");
    let r = sync_with(&env, &v, &o);
    assert_eq!(r.blocked.len(), 1);
    // "exclude": the rule of the folder
    let mut doc = ignore::read(&v).unwrap();
    doc.add_own(&ignore::folder_pattern("Adressbuch").unwrap()).unwrap();
    ignore::write(&v, &doc).unwrap();
    let r = sync_with(&env, &v, &o);
    assert!(r.blocked.is_empty());
    assert!(r.pushed);
    let files = remote_files(&env, &remote);
    assert!(files.contains(&"Note.md".to_string()) && !files.iter().any(|f| f.starts_with("Adressbuch/")), "{files:?}");
}

// spec: SYNC-092
#[test]
fn the_push_check_reads_only_the_front_matter_of_a_note() {
    let env = Env::new("guard-head");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    // `type: email` in the body is a line of text, not a type
    write(&v, "About.md", "---\ntype: note\n---\nThe line\ntype: email\n");
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.blocked.is_empty());
    assert!(r.pushed);
}

// spec: SYNC-095
#[test]
fn the_list_of_checked_files_is_read_back_and_a_broken_one_is_empty() {
    let env = Env::new("guard-list");
    let v = env.folder("vault");
    assert!(!guard::Checked::load(&v).has("A/b.md", "abc"));
    write(&v, guard::CHECKED, "not json");
    assert!(!guard::Checked::load(&v).has("A/b.md", "abc"));
    let f = guard::Finding { path: "A/b.md".into(), at: "A/b.md".into(), blob: "abc".into(), why: guard::Why::Folder("A".into()), committed: false };
    guard::approve(&v, std::slice::from_ref(&f)).unwrap();
    let c = guard::Checked::load(&v);
    assert!(c.has("A/b.md", "abc") && !c.has("A/b.md", "abd") && !c.has("A/c.md", "abc"));
}

// spec: SYNC-092
#[test]
fn a_committed_note_is_checked_as_pushed_not_as_the_file_is_now() {
    let env = Env::new("guard-blob");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Mail/Offer.md", "---\ntype: email\n---\nHello\n");
    assert_eq!(sync_with(&env, &v, &opts(&env)).committed, 1);
    // gone from the working tree, but still in the commit that the push would send
    std::fs::remove_file(v.join("Mail/Offer.md")).unwrap();
    let remote = env.bare();
    connect(&env.git, &v, remote.to_str().unwrap()).unwrap();
    let r = sync_with(&env, &v, &opts(&env));
    assert_eq!(r.blocked.len(), 1, "{r:?}");
    assert!(r.blocked[0].committed && r.blocked[0].why == guard::Why::Kind("email".into()));
    assert!(!r.pushed);
    assert!(remote_files(&env, &remote).is_empty());
}

// spec: SYNC-092, ZAM-082
#[test]
fn a_note_outside_every_private_folder_with_an_iban_is_held_push_anyway_lets_it_through_and_a_change_asks_again() {
    let env = Env::new("guard-text");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    let o = opts(&env);
    write(&v, "Plain.md", "nothing here\n");
    write(&v, "Garden/Pay.md", "Pay the carpenter\nto DE89 3704 0044 0532 0130 00 please\n");
    let r = sync_with(&env, &v, &o);
    assert_eq!(r.blocked.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["Garden/Pay.md"]);
    assert_eq!(r.blocked[0].why, guard::Why::Found(crate::personal_data::Kind::Iban, 2));
    assert!(!r.blocked[0].why.words().contains("DE89"), "the value is never in the words");
    assert!(!r.pushed);
    assert!(remote_files(&env, &remote).is_empty());
    guard::approve(&v, &r.blocked).unwrap();
    let r = sync_with(&env, &v, &o);
    assert!(r.blocked.is_empty() && r.pushed);
    assert!(remote_files(&env, &remote).contains(&"Garden/Pay.md".to_string()));
    write(&v, "Garden/Pay.md", "Pay the carpenter\nto DE89 3704 0044 0532 0130 00 now\n");
    let r = sync_with(&env, &v, &o);
    assert_eq!(r.blocked.len(), 1, "a changed note is asked about again");
    assert!(!r.pushed);
}

// spec: ADDON-036, SYNC-092, ZAM-082
#[test]
fn addon_036_a_media_file_that_any_private_note_links_is_held_wherever_it_lies() {
    let env = Env::new("guard-linked-media");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    // a public note and a private ticket share one PDF in z_media/; a mail outside the addons folder links another one
    write(&v, "Note.md", "see ![[z_media/spec.pdf]] and ![[z_media/public.pdf]] and [[addons/shared/a.pdf]]\n");
    write(&v, "addons/Zammad/Ticket 1.md", "---\ntype: zammad-ticket\n---\n![[z_media/spec.pdf]]\n");
    write(&v, "Mail.md", "---\ntype: email\n---\n[[z_media/mail.pdf]]\n");
    for f in ["z_media/spec.pdf", "z_media/public.pdf", "z_media/mail.pdf", "z_media/unlinked.pdf", "addons/shared/a.pdf"] {
        write(&v, f, &format!("pdf {f}"));
    }
    let o = Options { private_folders: vec!["addons".into()], ..env.opts("test") };
    let r = sync_with(&env, &v, &o);
    assert!(!r.pushed, "nothing is pushed while a file waits for the check");
    let mut why: Vec<(String, guard::Why)> = r.blocked.iter().map(|f| (f.path.clone(), f.why.clone())).collect();
    why.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        why,
        vec![
            ("Mail.md".to_string(), guard::Why::Kind("email".into())),
            ("addons/Zammad/Ticket 1.md".to_string(), guard::Why::Folder("addons".into())),
            ("addons/shared/a.pdf".to_string(), guard::Why::Folder("addons".into())),
            ("z_media/mail.pdf".to_string(), guard::Why::Linked),
            ("z_media/spec.pdf".to_string(), guard::Why::Linked),
        ]
    );
    // the files no private note links are committed like any other
    assert_eq!(env.git(&v, &["ls-files"]).lines().collect::<Vec<_>>(), vec!["Note.md", "z_media/public.pdf", "z_media/unlinked.pdf"]);
}

// spec: ADDON-036, SYNC-095
#[test]
fn addon_036_a_checked_linked_file_is_pushed_with_the_next_sync() {
    let env = Env::new("guard-linked-media-approved");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Note.md", "![[z_media/spec.pdf]]\n");
    write(&v, "addons/Zammad/Ticket 1.md", "ticket ![[z_media/spec.pdf]]\n");
    write(&v, "z_media/spec.pdf", "pdf");
    let o = Options { private_folders: vec!["addons".into()], ..env.opts("test") };
    let r = sync_with(&env, &v, &o);
    assert_eq!(r.blocked.iter().filter(|f| f.why == guard::Why::Linked).count(), 1);
    // "push anyway (I checked)" the PDF and the ticket: the next sync pushes
    guard::approve(&v, &r.blocked).unwrap();
    let r = sync_with(&env, &v, &o);
    assert!(r.blocked.is_empty() && r.pushed, "{:?}", r.blocked);
    assert!(remote_files(&env, &remote).contains(&"z_media/spec.pdf".to_string()));
}

// spec: SYNC-102, SITE-100, SITE-099
#[test]
fn sync_102_the_push_check_looks_for_known_contacts_in_notes_text_files_and_file_names() {
    use crate::personal_data::Kind;
    let env = Env::new("guard-known");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Clean.md", "a note about nothing\n");
    write(&v, "Ada Lovelace.md", "---\ntype: contact\nname: Ada Lovelace\n---\nFriend\n");
    write(&v, "Meeting.md", "Talked to Ada Lovelace today.\n");
    write(&v, "Docs/list.csv", "name,mail\nBob,bob@example.org\n");
    write(&v, "Docs/Ada Lovelace contract.png", "not really a picture");
    let r = sync_with(&env, &v, &opts(&env));
    assert!(!r.pushed);
    let why = |p: &str| r.blocked.iter().find(|f| f.path == p).map(|f| f.why.clone());
    assert_eq!(why("Meeting.md"), Some(guard::Why::Found(Kind::KnownContact, 1)));
    assert_eq!(why("Docs/list.csv"), Some(guard::Why::Found(Kind::Email, 2)));
    assert_eq!(why("Docs/Ada Lovelace contract.png"), Some(guard::Why::Found(Kind::KnownContact, 0)));
    assert_eq!(why("Clean.md"), None);
    assert!(guard::Why::Found(Kind::KnownContact, 0).words().contains("in its name"));
}

// spec: SYNC-102
#[test]
fn sync_102_a_vault_that_cannot_be_opened_holds_the_files_instead_of_letting_them_through() {
    use crate::personal_data::Kind;
    let env = Env::new("guard-closed");
    let dir = test_dir::TestDir::new("guard-closed-vault");
    // a file where the vault should be: it cannot be opened, so the contacts are not known
    let not_a_vault = dir.join("blocker");
    crate::fsutil::write_atomic(&not_a_vault, b"x").unwrap();
    let files = [(PathBuf::from("Note.md"), "0".repeat(40), false), (PathBuf::from("Docs/picture.png"), "1".repeat(40), false)];
    let held = guard::findings(&env.git, &not_a_vault, &[], &files, false);
    assert_eq!(held.iter().map(|f| (f.path.as_str(), f.why.clone())).collect::<Vec<_>>(), [("Note.md", guard::Why::Found(Kind::Unread, 0)), ("Docs/picture.png", guard::Why::Found(Kind::Unread, 0))]);
    assert!(guard::Why::Found(Kind::Unread, 0).words().contains("could not finish"));
}

// spec: SYNC-092, DATA-026
#[test]
fn data_026_a_marked_mail_and_a_marked_saved_chat_are_held_back_and_a_marked_committed_note_is_checked_as_pushed() {
    let env = Env::new("guard-mark");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Mail/Re Offer.md", "\u{feff}---\ntype: email\n---\nHello\n");
    write(&v, "Chat/ada.test/Dev/2026-11/Dev 2026-11-27.md", "\u{feff}---\ntype: chat-archive\n---\nprivate\n");
    write(&v, "Plain.md", "\u{feff}---\ntype: note\n---\nHello\n");
    let o = Options { private_folders: vec!["addons".into()], ..env.opts("test") };
    // the break: in `note_types::type_value` take out `crate::vault::without_mark`: `private_type` and `chat_type` see no type in the raw bytes and both notes pass (the fallback scan of `ScanFile::text` skips `ImportedNote`, so nothing else stops them)
    let r = sync_with(&env, &v, &o);
    let mut why: Vec<(String, guard::Why)> = r.blocked.iter().map(|f| (f.path.clone(), f.why.clone())).collect();
    why.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(why, vec![("Chat/ada.test/Dev/2026-11/Dev 2026-11-27.md".to_string(), guard::Why::Kind("chat-archive".into())), ("Mail/Re Offer.md".to_string(), guard::Why::Kind("email".into()))]);
    assert!(!r.pushed);
    assert_eq!(env.git(&v, &["ls-files"]).lines().collect::<Vec<_>>(), vec!["Plain.md"]);
    // a marked note that is already committed: the blob is what is checked
    let env = Env::new("guard-mark-blob");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Mail/Offer.md", "\u{feff}---\ntype: email\n---\nHello\n");
    assert_eq!(sync_with(&env, &v, &opts(&env)).committed, 1);
    std::fs::remove_file(v.join("Mail/Offer.md")).unwrap();
    let remote = env.bare();
    connect(&env.git, &v, remote.to_str().unwrap()).unwrap();
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.blocked.len() == 1 && r.blocked[0].committed && r.blocked[0].why == guard::Why::Kind("email".into()), "{r:?}");
    assert!(!r.pushed && remote_files(&env, &remote).is_empty());
}

/// A file with these bytes (the `write` of the helpers takes text, and these tests need bytes that are no text).
fn write_bytes(vault: &Path, rel: &str, bytes: &[u8]) {
    let p = vault.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    crate::fsutil::write_atomic(&p, bytes).unwrap();
}

fn utf16(text: &str, le: bool, bom: bool) -> Vec<u8> {
    crate::encoding::Charset::encode_utf16(text, le, bom)
}

/// A name with an umlaut is a known contact (a note of type `contact`, UTF-8): "Hans Müller".
fn known_hans(v: &Path) {
    write(v, "People/Hans Müller.md", "---\ntype: contact\nname: Hans Müller\n---\nFriend\n");
}

// spec: SYNC-092, SYNC-102, SYNC-141, #1487
#[test]
fn sync_141_a_known_name_with_an_umlaut_is_found_in_a_windows_1252_note_and_text_file_staged_and_committed() {
    use crate::personal_data::Kind;
    let env = Env::new("guard-1252");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    known_hans(&v);
    // the break: in `classify` read the text with `String::from_utf8_lossy` again: the 0xFC is U+FFFD, the name is not found and both files go through
    write_bytes(&v, "Brief.md", b"Hans M\xfcller called.\n");
    write_bytes(&v, "Docs/list.csv", b"name,mail\nHans M\xfcller,x\n");
    let r = sync_with(&env, &v, &opts(&env));
    assert!(!r.pushed);
    let why = |r: &Report, p: &str| r.blocked.iter().find(|f| f.path == p).map(|f| (f.why.clone(), f.committed));
    assert_eq!(why(&r, "Brief.md"), Some((guard::Why::Found(Kind::KnownContact, 1), false)));
    assert_eq!(why(&r, "Docs/list.csv"), Some((guard::Why::Found(Kind::KnownContact, 2), false)));
    assert!(!env.git(&v, &["ls-files"]).contains("Brief.md"), "held back, not committed");
    // the same files in a commit that is not pushed yet: the blob is read
    let env = Env::new("guard-1252-blob");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write_bytes(&v, "Brief.md", b"Hans M\xfcller called.\n");
    write_bytes(&v, "Docs/list.csv", b"name,mail\nHans M\xfcller,x\n");
    assert_eq!(sync_with(&env, &v, &opts(&env)).committed, 2);
    known_hans(&v);
    let remote = env.bare();
    connect(&env.git, &v, remote.to_str().unwrap()).unwrap();
    let r = sync_with(&env, &v, &opts(&env));
    assert!(!r.pushed);
    assert_eq!(why(&r, "Brief.md"), Some((guard::Why::Found(Kind::KnownContact, 1), true)));
    assert_eq!(why(&r, "Docs/list.csv"), Some((guard::Why::Found(Kind::KnownContact, 2), true)));
}

// spec: SYNC-092, SYNC-102, SYNC-141, #1487
#[test]
fn sync_141_a_file_that_cannot_be_read_as_text_is_held_named_allowed_for_that_blob_and_asked_again_when_it_changes() {
    use crate::personal_data::Kind;
    let env = Env::new("guard-unread");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    let text = "Beispielstra\u{df}e 12\n";
    let damaged = b"Gr\xc3\xbc\xc3\x9fe aus K\xc3\xb6ln, ein \xff Byte\n".to_vec();
    let files: [(&str, Vec<u8>); 6] = [
        ("Le.md", utf16(text, true, true)),
        ("LeNoMark.md", utf16(text, true, false)),
        ("Be.md", utf16(text, false, true)),
        ("BeNoMark.md", utf16(text, false, false)),
        ("Damaged.md", damaged.clone()),
        ("Docs/damaged.csv", damaged.clone()),
    ];
    for (name, bytes) in &files {
        write_bytes(&v, name, bytes);
    }
    write(&v, "Plain.md", "nothing here\n");
    // the break: in `classify` turn the `Err` of `personal_data::file_text` into "nothing found": the files go through unchecked
    let r = sync_with(&env, &v, &opts(&env));
    assert!(!r.pushed);
    let mut held: Vec<(String, guard::Why)> = r.blocked.iter().map(|f| (f.path.clone(), f.why.clone())).collect();
    held.sort_by(|a, b| a.0.cmp(&b.0));
    let mut want: Vec<String> = files.iter().map(|(n, _)| n.to_string()).collect();
    want.sort();
    assert_eq!(held.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), want);
    assert!(held.iter().all(|(_, w)| *w == guard::Why::Found(Kind::Unread, 0)), "{held:?}");
    let words = guard::Why::Found(Kind::Unread, 0).words();
    assert!(words.contains("cannot be read as text") && words.contains("UTF-16") && words.contains("damaged UTF-8"), "{words}");
    // the usual way out: "push anyway (I checked)" is for this version of each file (its blob) only
    guard::approve(&v, &r.blocked).unwrap();
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.blocked.is_empty() && r.pushed, "{:?}", r.blocked);
    assert!(remote_files(&env, &remote).contains(&"Damaged.md".to_string()));
    // a changed file (another blob, the same length) is asked again
    let mut other = damaged.clone();
    let at = other.iter().position(|b| *b == 0xff).unwrap();
    other[at] = 0xfe;
    write_bytes(&v, "Damaged.md", &other);
    let r = sync_with(&env, &v, &opts(&env));
    assert_eq!(r.blocked.iter().map(|f| (f.path.as_str(), f.why.clone())).collect::<Vec<_>>(), [("Damaged.md", guard::Why::Found(Kind::Unread, 0))]);
    assert!(!r.pushed);
    // the same, in a commit that is not pushed yet
    let env = Env::new("guard-unread-blob");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write_bytes(&v, "Le.md", &utf16(text, true, true));
    assert_eq!(sync_with(&env, &v, &opts(&env)).committed, 1);
    let remote = env.bare();
    connect(&env.git, &v, remote.to_str().unwrap()).unwrap();
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.blocked.len() == 1 && r.blocked[0].committed && r.blocked[0].why == guard::Why::Found(Kind::Unread, 0), "{r:?}");
    assert!(!r.pushed && remote_files(&env, &remote).is_empty());
}

// spec: SYNC-102, SYNC-141, #1487
#[test]
fn sync_141_a_file_or_a_blob_that_cannot_be_read_is_held_and_never_let_through() {
    use crate::personal_data::Kind;
    let env = Env::new("guard-readfail");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    // the break: in `classify` turn the failed `open_read` or `cat-file` back into `.ok()?` (nothing found): both are then let through
    let missing = [(PathBuf::from("Gone.md"), "0".repeat(40), false), (PathBuf::from("Gone.csv"), "1".repeat(40), false)];
    let held = guard::findings(&env.git, &v, &[], &missing, false);
    assert_eq!(held.iter().map(|f| (f.path.as_str(), f.why.clone())).collect::<Vec<_>>(), [("Gone.md", guard::Why::Found(Kind::Unread, 0)), ("Gone.csv", guard::Why::Found(Kind::Unread, 0))]);
    let held = guard::findings(&env.git, &v, &[], &missing, true);
    assert_eq!(held.iter().map(|f| (f.path.as_str(), f.why.clone())).collect::<Vec<_>>(), [("Gone.md", guard::Why::Found(Kind::Unread, 0)), ("Gone.csv", guard::Why::Found(Kind::Unread, 0))]);
}

// spec: SYNC-092, SYNC-141, #1487
#[test]
fn sync_141_a_note_bigger_than_4_kib_keeps_its_type_in_the_front_matter_and_a_nul_byte_holds_the_note() {
    use crate::personal_data::Kind;
    let env = Env::new("guard-big");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    // the type is read from the decoded text and not only from the first 4 KiB: a front matter with a long first key
    write(&v, "Mail/Long.md", &format!("---\nnote: {}\ntype: email\n---\nHello\n", "x".repeat(6000)));
    // needs `decode_note` to refuse every NUL (#1487)
    write_bytes(&v, "Nul.md", b"valid\0utf8\n");
    let r = sync_with(&env, &v, &opts(&env));
    let why = |p: &str| r.blocked.iter().find(|f| f.path == p).map(|f| f.why.clone());
    assert_eq!(why("Mail/Long.md"), Some(guard::Why::Kind("email".into())));
    assert_eq!(why("Nul.md"), Some(guard::Why::Found(Kind::Unread, 0)));
}

const DAMAGED: &[u8] = b"Gr\xc3\xbc\xc3\x9fe aus K\xc3\xb6ln, ein \xff Byte\n";

fn private_opts(env: &Env) -> Options {
    Options { private_folders: vec!["addons".into()], ..env.opts("test") }
}

/// (path, why) of what a sync held, sorted.
fn held(r: &Report) -> Vec<(String, guard::Why)> {
    let mut v: Vec<(String, guard::Why)> = r.blocked.iter().map(|f| (f.path.clone(), f.why.clone())).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

// spec: SYNC-141, #1487
#[test]
fn sync_141_a_new_unlinked_picture_is_held_while_a_private_note_cannot_be_read_and_approve_lets_exactly_that_blob_through() {
    let env = Env::new("guard-links-unknown");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    let o = private_opts(&env);
    write_bytes(&v, "addons/Zammad/Bad.md", DAMAGED);
    // a readable ordinary note links one picture; a readable private note links another (Linked wins)
    write(&v, "Note.md", "see ![[z_media/linked.png]]\n");
    write(&v, "addons/Zammad/Ticket.md", "![[z_media/private.png]]\n");
    for f in ["z_media/linked.png", "z_media/private.png", "z_media/new.png"] {
        write(&v, f, &format!("picture {f}"));
    }
    // a new file of the sync's own (a dot file, a file below a dot folder) is never held by this rule
    write(&v, ".gitattributes", "# attributes\n");
    write(&v, ".hidden/pic.png", "picture");
    // the break: in `findings` take out `.or_else(|| maybe_linked(p, *new))`: the new picture goes through
    let r = sync_with(&env, &v, &o);
    assert!(!r.pushed);
    let got = held(&r);
    let why = |p: &str| got.iter().find(|(f, _)| f == p).map(|(_, w)| w.clone());
    assert_eq!(why("z_media/new.png"), Some(guard::Why::LinkedUnknown("addons/Zammad/Bad.md".into())));
    assert_eq!(why("z_media/private.png"), Some(guard::Why::Linked));
    // the break: in `maybe_linked` take out the `dotted` test: the dot files are held too
    assert_eq!((why(".gitattributes"), why(".hidden/pic.png")), (None, None));
    // the break: in `maybe_linked` drop the `readable.contains` test: a picture that a readable ordinary note links is held too
    assert_eq!(why("z_media/linked.png"), None);
    assert_eq!(why("Note.md"), None);
    let words = guard::Why::LinkedUnknown("addons/Zammad/Bad.md".into()).words();
    assert!(words.contains("“addons/Zammad/Bad.md”") && words.contains("cannot be read") && words.contains("cannot tell whether it links this file"), "{words}");
    assert!(!env.git(&v, &["ls-files"]).contains("new.png"), "held back, not committed");
    // exclude works like for a linked file
    assert!(guard::excludable(r.blocked.iter().find(|f| f.path == "z_media/new.png").unwrap()));
    // push anyway for this blob only
    let one: Vec<guard::Finding> = r.blocked.iter().filter(|f| f.path == "z_media/new.png").cloned().collect();
    guard::approve(&v, &one).unwrap();
    let r = sync_with(&env, &v, &o);
    assert!(!held(&r).iter().any(|(p, _)| p == "z_media/new.png"), "{:?}", held(&r));
    assert!(!r.pushed, "the note and the private picture still wait");
    // another version of the picture is another blob: it is held again, now at the push (the addition is in an unpushed commit)
    write(&v, "z_media/new.png", "picture changed");
    let r = sync_with(&env, &v, &o);
    let f = r.blocked.iter().find(|f| f.path == "z_media/new.png").expect("held again");
    assert!(f.committed && f.why == guard::Why::LinkedUnknown("addons/Zammad/Bad.md".into()), "{f:?}");
}

// spec: SYNC-141, #1487
#[test]
fn sync_141_a_committed_new_picture_is_held_and_it_passes_once_the_note_is_readable_or_when_no_private_note_is_unreadable() {
    let env = Env::new("guard-links-committed");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write_bytes(&v, "addons/Zammad/Bad.md", DAMAGED);
    write(&v, "z_media/new.png", "picture");
    write(&v, "z_media/gone.png", "picture");
    let o = private_opts(&env);
    assert!(sync_with(&env, &v, &o).committed >= 3, "no remote: everything is committed");
    // a picture that was committed and then deleted is not in the index, and is still held (the test is not "in the index")
    std::fs::remove_file(v.join("z_media/gone.png")).unwrap();
    let remote = env.bare();
    connect(&env.git, &v, remote.to_str().unwrap()).unwrap();
    let r = sync_with(&env, &v, &o);
    assert!(r.blocked.iter().any(|f| f.path == "z_media/gone.png" && f.committed && matches!(f.why, guard::Why::LinkedUnknown(_))), "{:?}", held(&r));
    let f = r.blocked.iter().find(|f| f.path == "z_media/new.png").expect("held");
    assert!(f.committed && f.why == guard::Why::LinkedUnknown("addons/Zammad/Bad.md".into()), "{f:?}");
    // the note becomes readable and does not link the picture: the picture passes (the note itself is held by its folder)
    write(&v, "addons/Zammad/Bad.md", "readable now\n");
    let r = sync_with(&env, &v, &o);
    assert!(!r.blocked.iter().any(|f| f.path == "z_media/new.png"), "{:?}", held(&r));
}

// spec: SYNC-141, #1487
#[test]
fn sync_141_a_picture_the_remote_has_and_an_unreadable_note_outside_the_private_folders_hold_no_picture() {
    let env = Env::new("guard-links-pass");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    let o = private_opts(&env);
    write(&v, "z_media/old.png", "picture");
    assert!(sync_with(&env, &v, &o).pushed);
    // a private note that cannot be read, and a changed picture that the remote has: status M, not held by this rule
    write_bytes(&v, "addons/Bad.md", DAMAGED);
    write(&v, "z_media/old.png", "picture changed");
    // the break: in `maybe_linked` drop `!new`: the changed picture is held
    let r = sync_with(&env, &v, &o);
    assert!(!r.blocked.iter().any(|f| f.path == "z_media/old.png"), "{:?}", held(&r));
    // an unreadable note outside the private folders does not trigger the rule (the note itself is held)
    let env = Env::new("guard-links-outside");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write_bytes(&v, "Garden/Bad.md", DAMAGED);
    write(&v, "z_media/new.png", "picture");
    let r = sync_with(&env, &v, &private_opts(&env));
    assert_eq!(held(&r), vec![("Garden/Bad.md".to_string(), guard::Why::Found(crate::personal_data::Kind::Unread, 0))]);
}

// spec: SYNC-141, #1487
#[test]
fn sync_141_a_picture_added_in_one_unpushed_commit_and_changed_in_a_later_one_is_new_in_every_version() {
    let env = Env::new("guard-links-two");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    let o = private_opts(&env);
    write_bytes(&v, "addons/Zammad/Bad.md", DAMAGED);
    write(&v, "z_media/new.png", "first");
    sync_with(&env, &v, &o);
    write(&v, "z_media/new.png", "second");
    sync_with(&env, &v, &o);
    // the break: in `unpushed` take out the loop that sets `new` from `added`: the second version (status M) is not held
    let files = guard::unpushed(&env.git, &v, None).unwrap();
    let pics: Vec<&guard::Changed> = files.iter().filter(|(p, _, _)| p == Path::new("z_media/new.png")).collect();
    assert_eq!(pics.len(), 2);
    assert!(pics.iter().all(|(_, _, new)| *new));
    let held = guard::findings(&env.git, &v, &o.private_folders, &files, true);
    assert_eq!(held.iter().filter(|f| f.path == "z_media/new.png" && matches!(f.why, guard::Why::LinkedUnknown(_))).count(), 2);
}
