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
    assert!(r.pushed, "the rest is sent");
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
    assert!(r.pushed, "the rest is sent");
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
fn a_file_in_a_personal_folder_is_held_back_and_the_rest_is_pushed() {
    let env = Env::new("guard-folder");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Note.md", "a note\n");
    write(&v, "Adressbuch/Max Mustermann.md", "---\ntype: person\n---\nMax\n");
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.pushed, "a held file does not stop the rest (SYNC-236)");
    assert_eq!(r.blocked.len(), 1);
    assert_eq!(r.blocked[0].path, "Adressbuch/Max Mustermann.md");
    assert_eq!(r.blocked[0].why, guard::Why::Folder("Adressbuch".into()));
    assert!(!r.blocked[0].committed, "the file is held back from the commit");
    assert!(r.summary().contains("stay on this computer"), "{}", r.summary());
    // the rest is committed and sent, the held-back file is neither
    assert_eq!(env.git(&v, &["ls-files"]).lines().collect::<Vec<_>>(), vec!["Note.md"]);
    assert_eq!(remote_files(&env, &remote), vec!["Note.md"]);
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
    assert!(r.pushed, "the note is sent, the record is not");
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
    assert!(r.pushed);
    assert_eq!(remote_files(&env, &remote), vec!["Plain.md"]);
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
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &r.blocked).unwrap();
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
    assert!(r.pushed, "nothing new to send, and the new version stays here");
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
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
    let r = sync_with(&env, &v, &opts(&env));
    assert_eq!(r.blocked.len(), 1);
    assert!(r.blocked[0].committed, "an ignore rule cannot keep a committed file out of the push");
    assert!(!r.pushed);
    assert!(remote_files(&env, &remote).is_empty());
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &r.blocked).unwrap();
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
    ignore::write(crate::git::TreeGuard::shared_test(), &v, &doc).unwrap();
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
    guard::approve(crate::git::TreeGuard::shared_test(), &v, std::slice::from_ref(&f)).unwrap();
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
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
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
    assert!(r.pushed);
    assert_eq!(remote_files(&env, &remote), vec!["Plain.md"]);
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &r.blocked).unwrap();
    let r = sync_with(&env, &v, &o);
    assert!(r.blocked.is_empty() && r.pushed);
    assert!(remote_files(&env, &remote).contains(&"Garden/Pay.md".to_string()));
    write(&v, "Garden/Pay.md", "Pay the carpenter\nto DE89 3704 0044 0532 0130 00 now\n");
    let r = sync_with(&env, &v, &o);
    assert_eq!(r.blocked.len(), 1, "a changed note is asked about again");
    assert!(r.pushed);
    assert!(!env.git(&remote, &["show", "main:Garden/Pay.md"]).ends_with("now please"), "the changed version stays here");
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
    assert!(r.pushed);
    assert_eq!(remote_files(&env, &remote), vec!["Note.md", "z_media/public.pdf", "z_media/unlinked.pdf"]);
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
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &r.blocked).unwrap();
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
    assert!(r.pushed);
    assert_eq!(remote_files(&env, &remote), vec!["Clean.md"]);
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
    assert!(r.pushed);
    assert_eq!(env.git(&v, &["ls-files"]).lines().collect::<Vec<_>>(), vec!["Plain.md"]);
    // a marked note that is already committed: the blob is what is checked
    let env = Env::new("guard-mark-blob");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Mail/Offer.md", "\u{feff}---\ntype: email\n---\nHello\n");
    assert_eq!(sync_with(&env, &v, &opts(&env)).committed, 1);
    std::fs::remove_file(v.join("Mail/Offer.md")).unwrap();
    let remote = env.bare();
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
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
    assert!(remote_files(&env, &remote).iter().all(|f| f != "Brief.md" && f != "Docs/list.csv"));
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
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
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
    assert!(r.pushed);
    assert_eq!(remote_files(&env, &remote), vec!["Plain.md"]);
    let mut held: Vec<(String, guard::Why)> = r.blocked.iter().map(|f| (f.path.clone(), f.why.clone())).collect();
    held.sort_by(|a, b| a.0.cmp(&b.0));
    let mut want: Vec<String> = files.iter().map(|(n, _)| n.to_string()).collect();
    want.sort();
    assert_eq!(held.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), want);
    assert!(held.iter().all(|(_, w)| *w == guard::Why::Found(Kind::Unread, 0)), "{held:?}");
    let words = guard::Why::Found(Kind::Unread, 0).words();
    assert!(words.contains("cannot be read as text") && words.contains("UTF-16") && words.contains("damaged UTF-8"), "{words}");
    // the usual way out: "push anyway (I checked)" is for this version of each file (its blob) only
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &r.blocked).unwrap();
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
    assert!(r.pushed, "the changed version stays here");
    // the same, in a commit that is not pushed yet
    let env = Env::new("guard-unread-blob");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write_bytes(&v, "Le.md", &utf16(text, true, true));
    assert_eq!(sync_with(&env, &v, &opts(&env)).committed, 1);
    let remote = env.bare();
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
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
    write_bytes(&v, "Binary.md", b"valid\0utf8\n");
    let r = sync_with(&env, &v, &opts(&env));
    let why = |p: &str| r.blocked.iter().find(|f| f.path == p).map(|f| f.why.clone());
    assert_eq!(why("Mail/Long.md"), Some(guard::Why::Kind("email".into())));
    assert_eq!(why("Binary.md"), Some(guard::Why::Found(Kind::Unread, 0)));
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
    assert!(r.pushed);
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
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &one).unwrap();
    let r = sync_with(&env, &v, &o);
    assert!(!held(&r).iter().any(|(p, _)| p == "z_media/new.png"), "{:?}", held(&r));
    assert!(r.pushed && remote_files(&env, &remote).contains(&"z_media/new.png".to_string()), "the approved picture goes, the others still wait");
    assert!(!remote_files(&env, &remote).contains(&"z_media/private.png".to_string()));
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
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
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
    let files = guard::unpushed(&env.git, &v, None, "HEAD").unwrap();
    let pics: Vec<&guard::Changed> = files.iter().filter(|(p, _, _)| p == Path::new("z_media/new.png")).collect();
    assert_eq!(pics.len(), 2);
    assert!(pics.iter().all(|(_, _, new)| *new));
    let held = guard::findings(&env.git, &v, &o.private_folders, &files, true);
    assert_eq!(held.iter().filter(|f| f.path == "z_media/new.png" && matches!(f.why, guard::Why::LinkedUnknown(_))).count(), 2);
}

// A note that cannot be read and names files (#1823, #1832)

/// A damaged note (not UTF-8, so it cannot be read) with `body` after its damaged line.
fn damaged_with(body: &str) -> Vec<u8> {
    [DAMAGED, body.as_bytes()].concat()
}

/// Why a sync held `path`, if it did.
fn why_held(r: &Report, path: &str) -> Option<guard::Why> {
    r.blocked.iter().find(|f| f.path == path).map(|f| f.why.clone())
}

fn unknown(note: &str) -> Option<guard::Why> {
    Some(guard::Why::LinkedUnknown(note.into()))
}

// spec: SYNC-141, #1823, #1832
#[test]
fn sync_141_an_unreadable_note_in_any_folder_holds_the_new_picture_it_names_also_when_a_readable_note_links_it() {
    for (tag, bad) in [("guard-unread-outside", "Garden/Bad.md"), ("guard-unread-private", "addons/Zammad/Bad.md")] {
        let env = Env::new(tag);
        let remote = env.bare();
        let v = env.vault("vault", &remote);
        write_bytes(&v, bad, &damaged_with("![[z_media/new.png]] ![[z_media/shown.png]]\n"));
        write(&v, "Note.md", "![[z_media/shown.png]] ![[z_media/free.png]]\n");
        for f in ["z_media/new.png", "z_media/shown.png", "z_media/free.png"] {
            write(&v, f, &format!("picture {f}"));
        }
        let r = sync_with(&env, &v, &private_opts(&env));
        assert_eq!((why_held(&r, "z_media/new.png"), why_held(&r, "z_media/shown.png"), why_held(&r, "z_media/free.png")), (unknown(bad), unknown(bad), None), "{bad}");
        assert!(r.pushed && !remote_files(&env, &remote).iter().any(|f| f == "z_media/shown.png"), "{bad}");
    }
    let words = guard::Why::LinkedUnknown("Garden/Bad.md".into()).words();
    assert!(words.contains("the note “Garden/Bad.md”") && !words.contains("private"), "{words}");
}

// spec: SYNC-141, #1823
#[test]
fn sync_141_a_committed_picture_that_an_unreadable_note_names_is_held_also_after_it_was_deleted() {
    let env = Env::new("guard-unread-committed");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write_bytes(&v, "Garden/Bad.md", &damaged_with("![[z_media/new.png]] ![](z_media/gone%20too.png)\n"));
    write(&v, "z_media/new.png", "picture");
    write(&v, "z_media/gone too.png", "another picture");
    let o = private_opts(&env);
    assert!(sync_with(&env, &v, &o).committed >= 3, "no remote: everything is committed");
    std::fs::remove_file(v.join("z_media/gone too.png")).unwrap();
    let remote = env.bare();
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
    let r = sync_with(&env, &v, &o);
    for f in ["z_media/new.png", "z_media/gone too.png"] {
        assert_eq!(why_held(&r, f), unknown("Garden/Bad.md"), "{f}: {:?}", held(&r));
        assert!(r.blocked.iter().any(|b| b.path == f && b.committed), "{f}");
    }
    assert!(!r.pushed && remote_files(&env, &remote).is_empty());
}

// spec: SYNC-141, #1832
#[test]
fn sync_141_a_changed_picture_that_an_unreadable_note_names_is_held_staged_and_committed() {
    let env = Env::new("guard-unread-changed");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    let o = private_opts(&env);
    write(&v, "z_media/named.png", "picture");
    write(&v, "z_media/free.png", "picture");
    assert!(sync_with(&env, &v, &o).pushed);
    write_bytes(&v, "Garden/Bad.md", &damaged_with("![[z_media/named.png]]\n"));
    write(&v, "z_media/named.png", "picture changed");
    write(&v, "z_media/free.png", "picture changed");
    let r = sync_with(&env, &v, &o);
    assert_eq!((why_held(&r, "z_media/named.png"), why_held(&r, "z_media/free.png")), (unknown("Garden/Bad.md"), None), "{:?}", held(&r));
    assert!(r.blocked.iter().any(|f| f.path == "z_media/named.png" && !f.committed));
    // the same change in a commit that is not pushed yet
    env.git(&v, &["add", "z_media/named.png"]);
    env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", "by hand"]);
    let r = sync_with(&env, &v, &o);
    assert!(!r.pushed, "{:?}", held(&r));
    assert!(r.blocked.iter().any(|f| f.path == "z_media/named.png" && f.committed && Some(f.why.clone()) == unknown("Garden/Bad.md")), "{:?}", held(&r));
}

// spec: SYNC-141, #1823
#[test]
fn sync_141_utf16_and_damaged_notes_hold_the_pictures_they_name() {
    let env = Env::new("guard-unread-wide");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write_bytes(&v, "A/Marked.md", &utf16("![[z_media/WIDE.PNG]]\n", true, true));
    write_bytes(&v, "B/Unmarked.md", &utf16("![](z_media/big%20end.png)\n", false, false));
    // (a damaged byte inside the target: the name is not in the bytes)
    write_bytes(&v, "C/Damaged.md", &[DAMAGED, b"![[z_media/ha\xfflf.png]]\n"].concat());
    for f in ["z_media/wide.png", "z_media/big end.png", "z_media/half.png", "z_media/free.png"] {
        write(&v, f, &format!("picture {f}"));
    }
    let r = sync_with(&env, &v, &private_opts(&env));
    assert_eq!(why_held(&r, "z_media/wide.png"), unknown("A/Marked.md"), "{:?}", held(&r));
    assert_eq!(why_held(&r, "z_media/big end.png"), unknown("B/Unmarked.md"), "{:?}", held(&r));
    assert_eq!(why_held(&r, "z_media/half.png"), unknown("C/Damaged.md"), "{:?}", held(&r));
    assert_eq!(why_held(&r, "z_media/free.png"), None);
}

// spec: SYNC-141, #1823
#[test]
fn sync_141_an_unreadable_note_too_large_to_look_into_holds_every_picture_of_the_push() {
    let huge = [DAMAGED, &vec![b'a'; usize::try_from(crate::limits::MAX_PERSONAL_FILE_BYTES).unwrap()]].concat();
    let env = Env::new("guard-unread-huge");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    let o = private_opts(&env);
    write(&v, "z_media/old.png", "picture");
    assert!(sync_with(&env, &v, &o).pushed);
    write_bytes(&v, "Garden/Huge.md", &huge);
    write(&v, "Note.md", "a note\n");
    write(&v, "z_media/old.png", "picture changed");
    write(&v, "z_media/new.png", "picture");
    write(&v, ".hidden/pic.png", "picture");
    let r = sync_with(&env, &v, &o);
    for f in ["z_media/old.png", "z_media/new.png"] {
        assert_eq!(why_held(&r, f), unknown("Garden/Huge.md"), "{f}: {:?}", held(&r));
    }
    assert_eq!((why_held(&r, "Note.md"), why_held(&r, ".hidden/pic.png")), (None, None));
    assert!(r.pushed && remote_files(&env, &remote).iter().any(|f| f == "Note.md"), "notes still sync");
    // the same in commits that are not pushed yet
    let env = Env::new("guard-unread-huge-committed");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write_bytes(&v, "Garden/Huge.md", &huge);
    write(&v, "z_media/new.png", "picture");
    assert!(sync_with(&env, &v, &o).committed >= 2);
    let remote = env.bare();
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
    let r = sync_with(&env, &v, &o);
    assert!(!r.pushed && why_held(&r, "z_media/new.png") == unknown("Garden/Huge.md"), "{:?}", held(&r));
}

// spec: SYNC-141, SYNC-095, #1823
#[test]
fn sync_141_an_approved_picture_of_an_unreadable_note_is_not_asked_again_until_it_changes() {
    let env = Env::new("guard-unread-approve");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    let o = private_opts(&env);
    write_bytes(&v, "Garden/Bad.md", &damaged_with("![[z_media/new.png]]\n"));
    write(&v, "z_media/new.png", "picture");
    let r = sync_with(&env, &v, &o);
    let one: Vec<guard::Finding> = r.blocked.iter().filter(|f| f.path == "z_media/new.png").cloned().collect();
    assert!(one.len() == 1 && guard::excludable(&one[0]), "{:?}", held(&r));
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &one).unwrap();
    let r = sync_with(&env, &v, &o);
    assert!(r.pushed && why_held(&r, "z_media/new.png").is_none() && remote_files(&env, &remote).iter().any(|f| f == "z_media/new.png"), "{:?}", held(&r));
    let r = sync_with(&env, &v, &o);
    assert_eq!(why_held(&r, "z_media/new.png"), None, "not asked again");
    write(&v, "z_media/new.png", "picture changed");
    let r = sync_with(&env, &v, &o);
    assert_eq!(why_held(&r, "z_media/new.png"), unknown("Garden/Bad.md"), "another version is asked about");
}

// What the remote's tip already holds is not asked about again (#1476, SYNC-092, SYNC-120)

const TIP_SECRET: &str = "---\ntype: email\n---\nprivate offer\n";

fn commit_all(env: &Env, v: &Path, message: &str) {
    env.git(v, &["add", "-A"]);
    env.git(v, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", message]);
}

/// A vault whose remote already holds `Note.md` and the private `Secret.md` (put there by hand, so nothing was checked or approved on this device). Returns the environment,
/// the remote, the vault and the remote's tip.
fn with_private_tip(tag: &str) -> (Env, PathBuf, PathBuf, String) {
    let env = Env::new(tag);
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    write(&v, "Secret.md", TIP_SECRET);
    commit_all(&env, &v, "tip");
    env.git(&v, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let tip = env.git(&v, &["rev-parse", "HEAD"]);
    (env, remote, v, tip)
}

fn paths_of(r: &Report) -> Vec<String> {
    r.blocked.iter().map(|f| f.path.clone()).collect()
}

// spec: SYNC-092, SYNC-120, #1476
#[test]
fn sync_092_the_same_path_with_other_content_than_the_tip_is_held() {
    let (env, remote, v, tip) = with_private_tip("guard-tip-content");
    write(&v, "Secret.md", "---\ntype: email\n---\nanother private offer\n");
    commit_all(&env, &v, "changed");
    // the break: in `guard::unpushed` compare only the path of the tip's entry, not its blob id (`oid == blob`): the changed note is left out and goes to the remote
    let r = sync_with(&env, &v, &opts(&env));
    assert!(!r.pushed, "{r:?}");
    assert_eq!(paths_of(&r), vec!["Secret.md"]);
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), tip, "nothing was pushed");
}

// spec: SYNC-092, SYNC-120, #1476
#[test]
fn sync_092_the_same_content_at_another_path_than_the_tip_is_held() {
    let (env, remote, v, tip) = with_private_tip("guard-tip-path");
    write(&v, "Copy.md", TIP_SECRET);
    commit_all(&env, &v, "copied");
    // the break: in `guard::unpushed` look the blob id up among all the tip's blobs instead of the entry of the same path (`at_tip.get(p)`): the copy is left out
    let r = sync_with(&env, &v, &opts(&env));
    assert!(!r.pushed, "{r:?}");
    assert_eq!(paths_of(&r), vec!["Copy.md"]);
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), tip, "nothing was pushed");
}

// spec: SYNC-092, SYNC-120, #1476
#[test]
fn sync_092_a_version_in_an_earlier_commit_is_held_although_a_later_commit_has_the_tips_text_again() {
    let (env, remote, v, tip) = with_private_tip("guard-tip-versions");
    write(&v, "Secret.md", "---\ntype: email\n---\nthe middle version\n");
    commit_all(&env, &v, "first");
    write(&v, "Secret.md", TIP_SECRET);
    commit_all(&env, &v, "the tip's text again");
    // the break: in `guard::unpushed` judge the files by the last tree of `HEAD` (leave out every version of a path whose last version is the tip's): the first version is sent
    let files = guard::unpushed(&env.git, &v, Some(&tip), "HEAD").unwrap();
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(files[0].0, PathBuf::from("Secret.md"));
    assert_ne!(files[0].1, env.git(&v, &["rev-parse", &format!("{tip}:Secret.md")]), "the version that is listed is not the tip's");
    let r = sync_with(&env, &v, &opts(&env));
    assert!(!r.pushed, "{r:?}");
    assert_eq!(paths_of(&r), vec!["Secret.md"]);
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), tip, "nothing was pushed");
}

// spec: SYNC-092, SYNC-120, #1476
#[test]
fn sync_092_a_version_that_is_the_tips_is_left_out_and_the_new_flag_is_worked_out_before_that() {
    let (env, _remote, v, tip) = with_private_tip("guard-tip-same");
    // a commit deletes the note and the next one brings it back as the tip has it (status A: the remote's tree has it, but a list of the commits alone calls it new)
    std::fs::remove_file(v.join("Secret.md")).unwrap();
    commit_all(&env, &v, "deleted");
    write(&v, "Secret.md", TIP_SECRET);
    write(&v, "Other.md", "other\n");
    commit_all(&env, &v, "back");
    // the break: in `guard::unpushed` take the `retain` out: the note of the tip is listed again
    let files = guard::unpushed(&env.git, &v, Some(&tip), "HEAD").unwrap();
    assert_eq!(files.iter().map(|(p, _, _)| p.clone()).collect::<Vec<_>>(), vec![PathBuf::from("Other.md")]);
    // a later version of the note: it stays, and it is new in this push because an earlier commit of it (the one that brought it back) added it again (the flag comes from the full list)
    write(&v, "Secret.md", "---\ntype: email\n---\na later version\n");
    commit_all(&env, &v, "later");
    // the break: in `guard::unpushed` work the `added` set out after the `retain` (the later version is then marked as a change, not as new)
    let files = guard::unpushed(&env.git, &v, Some(&tip), "HEAD").unwrap();
    assert_eq!(files.iter().map(|(p, _, new)| (p.clone(), *new)).collect::<Vec<_>>(), vec![(PathBuf::from("Other.md"), true), (PathBuf::from("Secret.md"), true)]);
    // no tip (the remote has no branch): the whole history is listed, nothing is left out
    let all = guard::unpushed(&env.git, &v, None, "HEAD").unwrap();
    assert!(all.iter().any(|(p, _, _)| p == Path::new("Secret.md")), "{all:?}");
}

#[cfg(unix)]
// spec: SYNC-092, SYNC-120, #1476
#[test]
fn sync_092_a_tip_whose_tree_cannot_be_read_leaves_the_list_whole_and_gives_no_error() {
    let (env, _remote, v, tip) = with_private_tip("guard-tip-unreadable");
    std::fs::remove_file(v.join("Secret.md")).unwrap();
    commit_all(&env, &v, "deleted");
    write(&v, "Secret.md", TIP_SECRET);
    commit_all(&env, &v, "back");
    let blob = env.git(&v, &["rev-parse", "HEAD:Secret.md"]);
    // a git that works leaves the note out (it is the tip's own)
    assert!(guard::unpushed(&env.git, &v, Some(&tip), "HEAD").unwrap().is_empty());
    let refusing = super::no_loss_fault_tests::refusing_git(&env, &env.folder("refusing"), " ls-tree ");
    // the break: in `guard::unpushed` put a `?` behind `tree_entries(…)` in the place of the `if let Ok` (an error comes back), or clear the list when the tree cannot be read (the note is let through)
    let files = guard::unpushed(&refusing, &v, Some(&tip), "HEAD").unwrap();
    assert_eq!(files, vec![(PathBuf::from("Secret.md"), blob, true)]);
}

#[cfg(target_os = "linux")]
// spec: SYNC-092, SYNC-120, SYNC-140, #1476
#[test]
fn sync_092_two_names_that_are_shown_alike_are_told_apart_by_their_bytes() {
    let env = Env::new("guard-tip-names");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    let at_tip = names::path_of(b"caf\xe9.md").unwrap();
    let other = names::path_of(b"caf\xe8.md").unwrap();
    assert_eq!(names::show(&at_tip), names::show(&other), "both are shown the same");
    write(&v, "Plain.md", TIP_SECRET);
    std::fs::write(v.join(&at_tip), TIP_SECRET).unwrap();
    commit_all(&env, &v, "tip");
    env.git(&v, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let tip = env.git(&v, &["rev-parse", "HEAD"]);
    let blob = env.git(&v, &["rev-parse", "HEAD:Plain.md"]);
    std::fs::write(v.join(&other), TIP_SECRET).unwrap();
    commit_all(&env, &v, "the other name");
    // the break: in `guard::unpushed` compare the shown text of the paths (`names::show`) instead of the paths: the other name is taken for the tip's
    let files = guard::unpushed(&env.git, &v, Some(&tip), "HEAD").unwrap();
    assert_eq!(files, vec![(other, blob, true)]);
}

/// A contact note that the vault cannot read (damaged UTF-8), in the address book of the tests.
const DAMAGED_CONTACT: &[u8] = b"---\nname: Anna Schmidt\n---\nGr\xc3\xbc\xc3\x9fe \xff Byte\n";

// spec: SYNC-102, #1544
#[test]
fn sync_102_a_contact_note_that_cannot_be_read_holds_the_files_that_nothing_else_holds_but_not_the_files_of_the_sync() {
    use crate::personal_data::Kind;
    let env = Env::new("guard-contact-unread");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write_bytes(&v, "Adressbuch/Anna Schmidt.md", DAMAGED_CONTACT);
    write(&v, "Note.md", "a note about nothing\n");
    write(&v, "Docs/picture.png", "not really a picture");
    write(&v, "Docs/list.csv", "name,mail\nBob,bob@example.org\n");
    write(&v, ".gitattributes", "*.png binary\n");
    write(&v, ".shale/settings.json", "{}\n");
    // a hidden folder of the person is none of the sync's own files
    write(&v, ".hidden/pic.png", "picture");
    // the break: in `list_reason` take out the test `of_the_sync(p)` (or use `dotted(p)`: the picture in the hidden folder is let through), or in `findings` take out the `list_reason` step: the files of the sync are held, or the ordinary ones are let through
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.pushed, "the files of the sync are sent");
    let unread = || guard::Why::ContactUnread("Adressbuch/Anna Schmidt.md".into());
    assert_eq!(
        held(&r),
        vec![
            (".hidden/pic.png".to_string(), unread()),
            ("Adressbuch/Anna Schmidt.md".to_string(), guard::Why::Folder("Adressbuch".into())),
            ("Docs/list.csv".to_string(), guard::Why::Found(Kind::Email, 2)),
            // a new file that is no note, with a private note that cannot be read, may be linked by it: that reason (#1487) comes before the unread list of contacts
            ("Docs/picture.png".to_string(), guard::Why::LinkedUnknown("Adressbuch/Anna Schmidt.md".into())),
            ("Note.md".to_string(), unread()),
        ]
    );
    let words = unread().words();
    assert!(words.contains("“Adressbuch/Anna Schmidt.md”") && words.contains("cannot be read") && words.contains("name or address"), "{words}");
    // "push anyway" for all of them: the next sync pushes, and the file that this very approval writes (`.shale/push-checked.json`) is not held for ever
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &r.blocked).unwrap();
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.blocked.is_empty() && r.pushed, "{:?}", held(&r));
    assert!(remote_files(&env, &remote).iter().any(|f| f == "Note.md") && remote_files(&env, &remote).iter().any(|f| f == guard::CHECKED), "{:?}", remote_files(&env, &remote));
    // once the contact note can be read, nothing is held for it: a new ordinary note goes
    write(&v, "Adressbuch/Anna Schmidt.md", "---\nname: Anna Schmidt\n---\nFriend\n");
    write(&v, "Later.md", "another note about nothing\n");
    let r = sync_with(&env, &v, &opts(&env));
    assert!(!held(&r).iter().any(|(_, w)| matches!(w, guard::Why::ContactUnread(_))) && !r.blocked.iter().any(|f| f.path == "Later.md"), "{:?}", held(&r));
}

// spec: SYNC-102, #1544
#[test]
fn sync_102_a_list_of_contacts_that_was_cut_holds_an_ordinary_file_and_not_a_file_of_the_sync() {
    use crate::personal_data::{Kind, KnownSource};
    let env = Env::new("guard-contact-cut");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Adressbuch/Anna Schmidt.md", "---\nname: Anna Schmidt\n---\nFriend\n");
    write(&v, "Note.md", "a note about nothing\n");
    write(&v, "Docs/picture.png", "not really a picture");
    write(&v, ".gitattributes", "*.png binary\n");
    // (the list holds one phrase: the note of the contact has two)
    let _limit = KnownSource::limit_on_this_thread(1);
    // the break: in `list_reason` give the cut list no reason (the old `None` of `LazyKnown::get` is gone): the ordinary files go through
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.pushed, "the files of the sync are sent");
    let cut = guard::Why::Found(Kind::Unread, 0);
    assert_eq!(held(&r), vec![("Adressbuch/Anna Schmidt.md".to_string(), guard::Why::Folder("Adressbuch".into())), ("Docs/picture.png".to_string(), cut.clone()), ("Note.md".to_string(), cut)]);
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &r.blocked).unwrap();
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.blocked.is_empty() && r.pushed, "{:?}", held(&r));
}

// spec: PPL-061
#[test]
fn ppl_061_the_name_of_a_waiting_file_is_never_read_as_a_phone_number() {
    let env = Env::new("guard-waiting-name");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    // random digits that begin as a number with a country code does
    let random = "00123456789012ab0123456789abcdef";
    let name = format!("Adressbuch/.waiting/{}", crate::people::waiting::store::file_name(random));
    write(&v, &name, "{}\n");
    write(&v, &format!("Adressbuch/.waiting/{random}.json"), "{}\n");
    let r = env.sync(&v);
    // the digits alone are held, so the check did look at the names
    assert_eq!(r.blocked.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), [format!("Adressbuch/.waiting/{random}.json")]);
    assert!(r.pushed, "{r:?}");
    assert_eq!(remote_files(&env, &remote), [name]);
}

// spec: PPL-061, SYNC-092
#[test]
fn ppl_061_the_push_check_holds_a_waiting_file_of_a_private_book_as_the_book() {
    let env = Env::new("guard-waiting");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Note.md", "a note\n");
    write(&v, "Adressbuch/.waiting/0123.json", "{\"value\": \"Bonn\"}");
    let r = sync_with(&env, &v, &opts(&env));
    assert!(r.pushed);
    assert_eq!(remote_files(&env, &remote), vec!["Note.md"]);
    assert_eq!(r.blocked.iter().map(|f| (f.path.as_str(), f.why.clone())).collect::<Vec<_>>(), vec![("Adressbuch/.waiting/0123.json", guard::Why::Folder("Adressbuch".into()))]);
}
