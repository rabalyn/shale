//! The files of the box, drawn headless (CHAT-524 to CHAT-529, #847): the chips, one dialog per file, the check of a note, the
//! upload as a task and the order of text and file. The source is a script; the vault is a folder.

use super::*;
use crate::chat::composer::attach::{self, CheckEnv};

/// A scripted room "!a" with 5 members and this encryption, an account that syncs, a vault folder with these files, and a
/// box with this text typed, whose links are resolved against the vault as the window does it every frame.
pub(super) fn attaching(tag: &str, encryption: Encryption, files: &[(&str, &[u8])], text: &str) -> (H, Script) {
    let (mut h, s) = scripted_room(tag);
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { encryption, members: 5, ..super::super::rooms::room("!a", "Room A", RoomKind::Room, 5) })]));
    s.push(ChatUpdate::Account(AccountInfo { sync: SyncState::Syncing, trust: TrustState::Verified, ..Default::default() }));
    std::fs::create_dir_all(h.dir.path().join("vault")).unwrap();
    for (rel, bytes) in files {
        let p = h.dir.path().join("vault").join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    h.st.files.env =
        super::super::state::files::Env { busy: crate::busy::Busy::default(), root: Some(h.dir.path().join("vault")), check: CheckEnv { private_folders: vec!["Contacts".into()], archive_folder: "Chat".into() }, unsaved: vec![] };
    // (the check waits for the server's limit, which is the cap of the read: this one says it does not know)
    let account = h.entries[0].id.clone();
    h.st.files.limits.insert(account, None);
    let chat = h.chat.clone().unwrap();
    h.st.composer.draft(&chat).text = text.into();
    resolve_links(&mut h);
    h.settle_box();
    (h, s)
}

/// What the window does every frame the text changed: resolve the links against the vault.
pub(super) fn resolve_links(h: &mut H) {
    // (the box resolves the text it changed with this vault, too, as the window gives it, CHAT-546)
    h.vault = Some(crate::vault::Vault::open(&h.dir.path().join("vault")).unwrap());
    let vault = h.vault.as_ref().unwrap();
    h.st.composer.refresh_links(&|t| attach::resolve(vault, t));
    // (the chips move the buttons: a click must not miss while the box finds its height)
    h.settle_box();
}

/// The files that the scripted source was given, in order: name, type and bytes.
fn sent_files(s: &Script) -> Vec<(String, String, Vec<u8>)> {
    s.commands().into_iter().filter_map(|c| if let ChatCommand::SendFile { file, .. } = c { Some((file.name, file.mime, file.bytes.to_vec())) } else { None }).collect()
}

/// Frames until the buttons of the dialog stand still (the window finds its place and height in a few frames: a click must
/// not miss a button while it moves).
fn still(h: &mut H) {
    let mut last = None;
    for _ in 0..30 {
        h.frame(vec![]);
        let now = (h.rect("file-confirm"), h.rect("file-cancel"));
        if now.0.is_some() && last == Some(now) {
            return;
        }
        last = Some(now);
    }
    panic!("the dialog never stood still");
}

/// Frames until the dialog of a file is ready to be answered (its check is over).
fn dialog_ready(h: &mut H, path: &str) {
    h.settle("the dialog of the file", |h| h.has(&format!("File: {path}")) && !h.has_part("Checking ") && h.rect("file-confirm").is_some());
    still(h);
}

/// The commands of the source that write a message or a file, in order: "text:…" and "file:…".
pub(super) fn writes(s: &Script) -> Vec<String> {
    s.commands()
        .into_iter()
        .filter_map(|c| match c {
            ChatCommand::Send { message, .. } => Some(format!("text:{}", message.body)),
            ChatCommand::SendFile { file, .. } => Some(format!("file:{}", file.name)),
            _ => None,
        })
        .collect()
}

/// The tasks of the busy registry that the chat started: label and whether Cancel can stop them.
fn tasks(h: &H) -> Vec<(String, bool)> {
    h.st.files.env.busy.list().into_iter().map(|t| (t.label, t.cancellable)).collect()
}

// spec: CHAT-525
#[test]
fn chat_525_the_dialog_names_room_encryption_members_file_and_size_and_cancel_has_the_focus() {
    let (mut h, s) = attaching("chat-525-dialog", Encryption::Encrypted, &[("docs/Report.pdf", b"%PDF-1.4 a report")], "see [[Report.pdf]] now");
    let chat = h.chat.clone().unwrap();
    h.click("composer-send");
    dialog_ready(&mut h, "docs/Report.pdf");
    // it names the room, who receives the file, that the room is encrypted, the file and its size
    assert!(h.has_part("To ‹Room A›"), "{:?}", h.text);
    assert!(h.has("5 members will receive it."), "{:?}", h.text);
    assert!(h.has("Encrypted: only the room's devices can read it"));
    assert!(h.has("Size: 17 bytes"), "{:?}", h.text);
    assert!(h.has("Not checked for personal data (a file)"), "a file that is not text is not scanned: {:?}", h.text);
    assert!(h.rect("file-confirm").is_some() && h.rect("file-cancel").is_some() && h.rect("file-open").is_none());
    // the dialog is the gate: nothing was taken from the box and nothing left
    assert_eq!(h.st.composer.text(&chat), "see [[Report.pdf]] now");
    assert!(writes(&s).is_empty());
    // the box's own sending key does not answer it
    tap(&mut h, egui::Key::Enter, ctrl());
    assert!(writes(&s).is_empty(), "{:?}", writes(&s));
    // Cancel has the focus: Enter answers no, and the box keeps its text and its chip
    if h.st.files.front().is_some() {
        tap(&mut h, egui::Key::Enter, Modifiers::NONE);
    }
    h.frame(vec![]);
    assert!(h.st.files.front().is_none() && !h.has("Send a file?"), "cancelled: {:?}", h.text);
    assert_eq!(h.st.composer.text(&chat), "see [[Report.pdf]] now", "Cancel leaves the text as it was");
    assert!(h.rect("attach-chip:0").is_some(), "and its chip");
    assert!(writes(&s).is_empty());
}

// spec: CHAT-525, CHAT-514
#[test]
fn chat_525_an_unencrypted_room_says_the_server_can_read_it() {
    let (mut h, _s) = attaching("chat-525-plain", Encryption::Plain, &[("a.txt", b"words")], "[[a.txt]]");
    h.click("composer-send");
    dialog_ready(&mut h, "a.txt");
    assert!(h.has("NOT encrypted: the server and its administrators can read it"), "{:?}", h.text);
    assert!(!h.has("Encrypted: only the room's devices can read it"));
}

// spec: CHAT-525, CHAT-528
#[test]
fn chat_525_each_attachment_asks_again_and_nothing_is_remembered() {
    let (mut h, s) = attaching("chat-525-each", Encryption::Encrypted, &[("A.txt", b"alpha"), ("B.txt", b"beta")], "first [[A.txt]] and [[B.txt]] hello");
    let chat = h.chat.clone().unwrap();
    h.click("composer-send");
    // one dialog at a time, in the order of the links
    dialog_ready(&mut h, "A.txt");
    assert!(!h.has("File: B.txt"), "{:?}", h.text);
    h.click("file-confirm");
    dialog_ready(&mut h, "B.txt");
    assert!(writes(&s).is_empty(), "nothing leaves before the last answer");
    assert!(h.st.composer.text(&chat).contains("[["), "the box still has its text");
    h.click("file-confirm");
    // the text goes first (through the hold, 0 s here) without the links, the files after it, each as it is on disk
    h.settle("both files", |_| sent_files(&s).len() == 2);
    let w = writes(&s);
    assert!(w[0].starts_with("text:") && w[0].contains("first") && w[0].contains("hello") && !w[0].contains("[["), "{w:?}");
    assert_eq!(w[1..], ["file:A.txt", "file:B.txt"]);
    assert_eq!(sent_files(&s), [("A.txt".to_string(), "text/plain".to_string(), b"alpha".to_vec()), ("B.txt".to_string(), "text/plain".to_string(), b"beta".to_vec())]);
    assert_eq!(h.st.composer.text(&chat), "", "the text left the box with them");
    // the same file again asks again: nothing was remembered
    h.st.composer.draft(&chat).text = "[[A.txt]]".into();
    resolve_links(&mut h);
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    h.click("file-cancel");
    assert_eq!(sent_files(&s).len(), 2, "the second time it was cancelled");
    assert!(h.st.files.front().is_none());
}

// spec: CHAT-528, CHAT-525
#[test]
fn chat_528_the_files_of_a_message_go_in_the_order_of_their_links_whichever_read_ends_first() {
    let (mut h, s) = attaching("chat-528-order", Encryption::Encrypted, &[("A.txt", b"alpha"), ("B.txt", b"beta")], "first [[A.txt]] and [[B.txt]] hello");
    // the read of A is held back until the test lets it go, so B is read first
    let (release, gate) = std::sync::mpsc::channel();
    h.st.files.read_gates.insert("A.txt".into(), gate);
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    h.click("file-confirm");
    dialog_ready(&mut h, "B.txt");
    h.click("file-confirm");
    // B is read and waits; it must not overtake A (a bug sends it as soon as it is read)
    h.settle("B read, or sent too early", |h| h.st.files.waiting() == 1 || writes(&s).iter().any(|w| w == "file:B.txt"));
    for _ in 0..5 {
        h.frame(vec![]);
    }
    assert_eq!(h.st.files.waiting(), 1, "B waits for A: {:?}", writes(&s));
    assert!(sent_files(&s).is_empty(), "no file left before A was read: {:?}", writes(&s));
    release.send(()).unwrap();
    h.settle("both files", |_| sent_files(&s).len() == 2);
    assert_eq!(writes(&s)[1..], ["file:A.txt", "file:B.txt"]);
}

// spec: CHAT-524
#[test]
fn chat_524_chips_show_the_file_and_the_reason_and_the_cross_takes_the_link_out() {
    let (mut h, s) = attaching("chat-524-chips", Encryption::Encrypted, &[("A.txt", b"alpha"), ("Plan.md", b"[[A]] [[B]]")], "x [[A.txt]] y [[Nothing.pdf]] z [[Plan]]");
    assert!(h.has_part("📎 A.txt · file · 5 bytes"), "{:?}", h.text);
    assert!(h.has_part("📎 Plan.md · note · 11 bytes") && h.has("It links to 2 other files; they are not sent."), "{:?}", h.text);
    assert!(h.has_part("[[Nothing.pdf]]: “Nothing.pdf” is no file of this vault. It goes as text."), "{:?}", h.text);
    assert!(h.rect("attach-chip:0").is_some() && h.rect("attach-chip-refused:1").is_some() && h.rect("attach-chip:2").is_some());
    // the cross takes the link out of the text and nothing else
    let chat = h.chat.clone().unwrap();
    h.click("attach-chip-remove:0");
    resolve_links(&mut h);
    assert_eq!(h.st.composer.text(&chat), "x  y [[Nothing.pdf]] z [[Plan]]");
    assert!(h.rect("attach-chip-refused:0").is_some() && h.rect("attach-chip:1").is_some() && h.rect("attach-chip:0").is_none(), "{:?}", h.text);
    // a link that is no file goes as the text of its name (CHAT-505), never as a file
    h.st.composer.draft(&chat).text = "see [[Nothing.pdf]]".into();
    resolve_links(&mut h);
    h.click("composer-send");
    h.settle("the message", |_| !writes(&s).is_empty());
    assert_eq!(writes(&s), ["text:see Nothing.pdf"]);
    assert!(h.st.files.front().is_none() && sent_files(&s).is_empty());
}

// spec: CHAT-524
#[test]
fn chat_524_a_file_that_changed_after_the_confirmation_asks_again() {
    let (mut h, s) = attaching("chat-524-changed", Encryption::Encrypted, &[("A.txt", b"first version")], "[[A.txt]]");
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    // it changes between the dialog and the answer
    std::fs::write(h.dir.path().join("vault/A.txt"), b"other version").unwrap();
    h.click("file-confirm");
    h.settle("the question again", |h| h.has_part("changed after you confirmed it") && h.rect("file-confirm").is_some());
    still(&mut h);
    assert!(sent_files(&s).is_empty(), "the bytes that were confirmed are not the bytes on disk: nothing was sent");
    dialog_ready(&mut h, "A.txt");
    h.click("file-confirm");
    h.settle("the file", |_| sent_files(&s).len() == 1);
    assert_eq!(sent_files(&s)[0].2, b"other version");
}

// spec: CHAT-524, CHAT-525, #1061
#[test]
fn chat_524_an_embedded_pdf_gets_a_chip_leaves_the_text_and_is_uploaded_after_the_confirmation() {
    let name = "261202_Post-quantum readiness – status report.pdf";
    let (mut h, s) = attaching("chat-524-embed", Encryption::Encrypted, &[(name, b"%PDF-1.7 report")], &format!("hello ![[{name}]]"));
    assert!(h.has_part(&format!("📎 {name} · file · 15 bytes")), "{:?}", h.text);
    h.click("composer-send");
    dialog_ready(&mut h, name);
    h.click("file-confirm");
    h.settle("the message and the file", |_| writes(&s).len() == 2);
    assert_eq!(writes(&s), ["text:hello", format!("file:{name}").as_str()]);
    assert_eq!(sent_files(&s)[0], (name.to_string(), "application/pdf".to_string(), b"%PDF-1.7 report".to_vec()));
}

// spec: DATA-041
// Drop the `typed` return in `start_uploads` and the text on disk is sent while newer text is typed; drop the `unsaved` check of `check_tick` and the dialog is ready while
// the text is only in memory.
#[test]
fn data_041_a_file_with_typed_text_that_is_not_saved_is_not_sent_and_asks_again_once_it_is() {
    let (mut h, s) = attaching("data-041-typed", Encryption::Encrypted, &[("A.txt", b"saved text")], "[[A.txt]]");
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    // typed after the dialog looked at the file
    h.st.files.env.unsaved = vec!["A.txt".into()];
    h.click("file-confirm");
    h.settle("the question again", |h| h.has_part("Checking ") && h.st.files.front().is_some());
    for _ in 0..5 {
        h.frame(vec![]);
    }
    assert!(sent_files(&s).is_empty() && h.has_part("Checking "), "{:?}", h.text);
    // the autosave has written it
    std::fs::write(h.dir.path().join("vault/A.txt"), b"typed text").unwrap();
    h.st.files.env.unsaved.clear();
    dialog_ready(&mut h, "A.txt");
    h.click("file-confirm");
    h.settle("the file", |_| sent_files(&s).len() == 1);
    assert_eq!(sent_files(&s)[0].2, b"typed text");
}

/// The note with a finding and the planted e-mail address in it.
const DIRTY: &[u8] = b"# Contact\nwrite to anna.beispiel@example.org\n";

// spec: CHAT-526
#[test]
fn chat_526_a_note_with_a_finding_needs_open_the_note_then_send_anyway() {
    let (mut h, s) = attaching("chat-526-finding", Encryption::Encrypted, &[("Notes/Dirty.md", DIRTY)], "[[Dirty]]");
    h.click("composer-send");
    dialog_ready(&mut h, "Notes/Dirty.md");
    assert!(h.has_part("e-mail address") && h.has_part("anna.beispiel@example.org"), "the finding, where and a preview: {:?}", h.text);
    assert!(h.has("Send anyway (I checked)") && h.rect("file-open").is_some() && !h.has("Send file"), "{:?}", h.text);
    // it is not possible before the note was opened from here
    h.click("file-confirm");
    assert!(h.st.files.front().is_some() && h.st.files.uploads.is_empty() && sent_files(&s).is_empty());
    // Open the note: it opens in a tab, the dialog waits and asks again
    h.click("file-open");
    assert_eq!(h.opened, ["Notes/Dirty.md"]);
    h.settle("the question again", |h| h.has_part("You opened it") && h.rect("file-confirm").is_some() && !h.has_part("Checking "));
    still(&mut h);
    h.click("file-confirm");
    h.settle("the note", |_| sent_files(&s).len() == 1);
    let (name, mime, bytes) = sent_files(&s).remove(0);
    assert_eq!((name.as_str(), mime.as_str(), bytes.as_slice()), ("Dirty.md", "text/markdown", DIRTY), "the note as it is on disk, with its own name and no path");
}

// spec: CHAT-526
#[test]
fn chat_526_an_archive_note_and_a_guarded_note_need_the_check_even_without_a_finding() {
    let (mut h, s) = attaching("chat-526-guarded", Encryption::Encrypted, &[("Chat/ada/Room/2026-11-28.md", b"---\ntype: chat-messages\n---\nhello\n"), ("Contacts/Anna.md", b"# Anna\nplain\n")], "[[2026-11-28]]");
    h.click("composer-send");
    dialog_ready(&mut h, "Chat/ada/Room/2026-11-28.md");
    assert!(h.has_part("Check it yourself first") && h.has("Send anyway (I checked)") && h.rect("file-open").is_some(), "{:?}", h.text);
    h.click("file-cancel");
    // guarded vault data: an address book
    let chat = h.chat.clone().unwrap();
    h.st.composer.draft(&chat).text = "[[Anna]]".into();
    resolve_links(&mut h);
    h.click("composer-send");
    dialog_ready(&mut h, "Contacts/Anna.md");
    assert!(h.has("Send anyway (I checked)") && h.rect("file-open").is_some(), "{:?}", h.text);
    h.click("file-confirm");
    assert!(sent_files(&s).is_empty(), "not before it was opened");
}

// spec: CHAT-526
#[test]
fn chat_526_without_the_check_a_note_is_not_sendable() {
    // a note that is not text cannot be checked
    let (mut h, s) = attaching("chat-526-closed", Encryption::Encrypted, &[("Binary.md", &[0xff, 0xfe, 0x00, 0x80])], "[[Binary]]");
    h.click("composer-send");
    h.settle("the reason", |h| h.has_part("cannot be checked for personal data"));
    still(&mut h);
    assert!(h.rect("file-confirm").is_some());
    h.click("file-confirm");
    assert!(h.st.files.uploads.is_empty() && sent_files(&s).is_empty(), "an error is not sendable");
    h.click("file-cancel");
    // no vault to read it from: the same
    let (mut h, s) = attaching("chat-526-novault", Encryption::Encrypted, &[("A.md", b"fine")], "[[A]]");
    h.st.files.env.root = None;
    h.click("composer-send");
    h.settle("the reason", |h| h.has_part("No vault is open"));
    still(&mut h);
    h.click("file-confirm");
    assert!(h.st.files.uploads.is_empty() && sent_files(&s).is_empty());
}

// spec: CHAT-526
#[test]
fn chat_526_a_remembered_decision_does_not_skip_the_confirmation() {
    let (mut h, s) = attaching("chat-526-remembered", Encryption::Encrypted, &[("Dirty.md", DIRTY)], "[[Dirty]]");
    // #835 remembers that this finding was allowed for publishing
    let root = h.dir.path().join("vault");
    let found = crate::personal_data::scan_vault(&root, &[std::path::Path::new("Dirty.md")], &[], &crate::personal_data::Known::default(), true, &mut |_, _| true).unwrap();
    assert!(!found.is_empty());
    let mut memory = crate::personal_data::Memory::load(&root);
    memory.allow(crate::publish_rules::PERSONAL_SCOPE, &found);
    memory.save(crate::git::TreeGuard::shared_test(), &root).unwrap();
    assert!(memory.open(crate::publish_rules::PERSONAL_SCOPE, found).is_empty(), "publishing would not ask again");
    // sending does: the dialog lists the finding and the step is needed, and the dialog itself comes
    h.click("composer-send");
    dialog_ready(&mut h, "Dirty.md");
    assert!(h.has_part("e-mail address") && h.has("Send anyway (I checked)") && h.rect("file-open").is_some(), "{:?}", h.text);
    h.click("file-confirm");
    assert!(sent_files(&s).is_empty(), "the remembered decision did not skip the step");
}

// spec: CHAT-524, CHAT-525
#[test]
fn chat_525_a_file_larger_than_the_server_takes_is_refused_naming_both_sizes() {
    let (mut h, s) = attaching("chat-525-limit", Encryption::Encrypted, &[("Big.bin", &[7u8; 2048])], "[[Big.bin]]");
    h.click("composer-send");
    // the server says how much it takes
    let account = h.entries[0].id.clone();
    s.push(ChatUpdate::UploadLimit(Some(1024)));
    h.settle("the limit", |h| h.st.files.limits.get(&account) == Some(&Some(1024)));
    dialog_ready(&mut h, "Big.bin");
    assert!(h.has_part("The file is 2.0 KB and the server takes 1.0 KB at most."), "{:?}", h.text);
    h.click("file-confirm");
    assert!(h.st.files.uploads.is_empty() && sent_files(&s).is_empty());
    assert!(s.commands().iter().any(|c| matches!(c, ChatCommand::UploadLimit)), "the dialog asked the server's limit once");
}

// spec: CHAT-528
#[test]
fn chat_528_the_file_goes_through_the_send_queue_after_the_text_and_one_failing_does_not_drop_the_other() {
    let (mut h, s) = attaching("chat-528-order", Encryption::Encrypted, &[("A.txt", b"alpha")], "hello [[A.txt]]");
    h.st.composer.settings.undo_seconds = 5;
    let chat = h.chat.clone().unwrap();
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    h.click("file-confirm");
    // the text is held (5 s), and the file waits behind it: the text reads first
    h.settle("the file is read", |h| h.st.files.uploads.len() == 1);
    for _ in 0..5 {
        h.frame(vec![]);
    }
    assert!(writes(&s).is_empty() && h.st.hold.len() == 1, "{:?}", writes(&s));
    h.t += 10.0;
    h.settle("both", |_| writes(&s).len() == 2);
    assert_eq!(writes(&s), ["text:hello", "file:A.txt"]);
    // the source refuses the text: it is back in the box, and the file is not dropped with it
    s.push(ChatUpdate::NotSent { room: "!a".into(), message: Outgoing { body: "hello".into(), html: None }, why: "The room is gone.".into() });
    s.push(ChatUpdate::FileQueued { room: "!a".into(), name: "A.txt".into() });
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), "hello");
    assert_eq!(sent_files(&s).len(), 1);
    // and the other way: the file is refused, the text went
    s.push(ChatUpdate::FileNotSent { room: "!a".into(), name: "A.txt".into(), why: "The file is 60 MB, and the server takes 50 MB at most.".into() });
    h.frame(vec![]);
    assert!(h.st.messages.iter().any(|m| m.contains("A.txt was not sent: The file is 60 MB, and the server takes 50 MB at most.")), "{:?}", h.st.messages);
}

// spec: EXT-414, CHAT-528
#[test]
fn ext_414_an_earlier_connections_unanswered_file_does_not_end_the_upload_of_the_same_name() {
    // To fail: call `files.not_sent` for an `earlier` one in `outcome_by_id`.
    let (mut h, s) = attaching("ext-414-upload", Encryption::Encrypted, &[("A.txt", b"alpha")], "[[A.txt]]");
    let chat = h.chat.clone().unwrap();
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    h.click("file-confirm");
    h.settle("the file is given", |h| sent_files(&s).len() == 1 && h.st.files.uploads.len() == 1);
    let id = "a".repeat(32);
    h.st.unconfirmed.gave_file(&id, &chat, "A.txt");
    let lost = ChatUpdate::FileNotSent { room: "!a".into(), name: "A.txt".into(), why: "the add-on stopped".into() };
    s.push(ChatUpdate::Earlier(Box::new(ChatUpdate::Unanswered(Box::new(ChatUpdate::Identified { send_id: id, update: Box::new(lost) })))));
    h.frame(vec![]);
    assert_eq!(h.st.files.uploads.len(), 1, "the upload of this connection goes on");
}

// spec: CHAT-509, CHAT-528
#[test]
fn chat_509_a_file_that_was_handed_over_is_waited_for_with_its_account_only() {
    let (mut h, s) = attaching("chat-509-file-count", Encryption::Encrypted, &[("A.txt", b"alpha")], "[[A.txt]]");
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    h.click("file-confirm");
    h.settle("the file", |_| sent_files(&s).len() == 1);
    // everything that was handed over (the text, when there is one, and the file) is waited for, at this account
    assert_eq!(h.st.in_flight(), writes(&s).len());
    assert!(h.st.in_flight() >= 1);
    let id = h.entries[0].id.clone();
    assert_eq!(h.st.account(&id).map(|a| a.in_flight), Some(h.st.in_flight()));
    // (count the file in no account, or in the state again: the account is gone and its confirmation can never come)
    h.st.sync_accounts(&[]);
    assert_eq!(h.st.in_flight(), 0, "an account that is gone takes its part away");
}

/// The local echo of a file that is uploading, as the source delivers it.
fn echo_of_file(name: &str, percent: u8) -> TimelineItem {
    let TimelineItem::Event(base) = super::super::timeline::text_event("txn-1", 70, name) else { unreachable!("an event") };
    let attachment = Attachment { name: name.into(), mime: "text/plain".into(), size: 5, source: MediaKey("mxc://send-queue.localhost/1".into()), thumbnail: None, width: 0, height: 0 };
    TimelineItem::Event(Box::new(EventItem {
        own: true,
        send: Some(SendState::Uploading { percent }),
        content: Content::Message(Message { kind: MsgKind::File, body: name.into(), formatted: None, edited: false, attachment: Some(attachment) }),
        ..*base
    }))
}

// spec: CHAT-529, CHAT-528
#[test]
fn chat_529_an_upload_is_a_task_with_cancel_and_the_notify_change_is_a_task() {
    let (mut h, s) = attaching("chat-529-task", Encryption::Encrypted, &[("A.txt", b"alpha")], "hello [[A.txt]]");
    h.st.composer.settings.undo_seconds = 30;
    let id = TimelineId::room("!a");
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    h.click("file-confirm");
    h.settle("the task", |h| tasks(h).iter().any(|t| t.0.starts_with("Sending A.txt")));
    assert_eq!(tasks(&h), [("Sending A.txt…".to_string(), true)], "listed, and Cancel can stop it");
    // closing the window now asks: the file would be lost
    assert!(!h.st.close_requested());
    h.st.answer_quit(super::super::state::QuitAnswer::Cancel);
    // the text goes, then the file, and the echo's progress is the task's
    h.t += 60.0;
    h.settle("the file given", |_| sent_files(&s).len() == 1);
    s.push(ChatUpdate::FileQueued { room: "!a".into(), name: "A.txt".into() });
    s.push(ChatUpdate::Timeline { id: id.clone(), diffs: vec![TimelineDiff::Append(vec![echo_of_file("A.txt", 40)])] });
    h.settle("the progress", |h| tasks(h).iter().any(|t| t.0 == "Sending A.txt (40 %)…"));
    h.frame(vec![]);
    assert!(h.has("Uploading A.txt 40 %"), "the timeline's echo says it too: {:?}", h.text);
    // Cancel (the indicator's, here the registry's) takes the echo back, like a message
    let task = h.st.files.env.busy.list().remove(0);
    assert!(h.st.files.env.busy.cancel(task.id));
    h.frame(vec![]);
    assert!(s.commands().iter().any(|c| matches!(c, ChatCommand::Cancel { room, item } if room == "!a" && item == "txn-1")), "{:?}", s.commands());
    s.push(ChatUpdate::Timeline { id, diffs: vec![TimelineDiff::Remove { index: 2 }] });
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(tasks(&h).is_empty(), "the task ended with the echo: {:?}", tasks(&h));
    assert!(h.st.messages.iter().any(|m| m == "Sending A.txt was cancelled. Nothing was sent."), "{:?}", h.st.messages);
    // a room's notification mode that is being saved is a task too, with no Cancel, until the room list reports the mode
    use super::super::notify::NotifyMode;
    let account = h.entries[0].id.clone();
    h.st.set_notify_mode(&account, "!a", NotifyMode::Mute);
    h.frame(vec![]);
    assert_eq!(tasks(&h), [("Saving the setting…".to_string(), false)]);
    s.push(ChatUpdate::Rooms(vec![RoomDiff::Upsert(RoomSummary { notify: NotifyMode::Mute, encryption: Encryption::Encrypted, members: 5, ..super::super::rooms::room("!a", "Room A", RoomKind::Room, 5) })]));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(tasks(&h).is_empty(), "the list reported the mode: {:?}", tasks(&h));
    // the client that is built again after `chat_exclude_insecure_devices` changed is one, until it says it is done
    h.st.policy_applied(SendPolicy::default());
    h.st.policy_applied(SendPolicy { exclude_insecure: true, ..Default::default() });
    h.frame(vec![]);
    assert_eq!(tasks(&h), [("Applying the setting…".to_string(), false)]);
    s.push(ChatUpdate::Account(AccountInfo { sync: SyncState::Syncing, ..AccountInfo::default() }));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(tasks(&h).is_empty(), "{:?}", tasks(&h));
}

// spec: CHAT-529
#[test]
fn chat_529_cancel_before_the_file_left_sends_nothing() {
    let (mut h, s) = attaching("chat-529-cancel", Encryption::Encrypted, &[("A.txt", b"alpha")], "[[A.txt]]");
    h.st.composer.settings.undo_seconds = 30;
    let chat = h.chat.clone().unwrap();
    // a text held behind it keeps the file waiting
    h.st.hold.push(super::super::composer::hold::Held { chat, message: Outgoing { body: "earlier".into(), html: None }, text: "earlier".into(), edit: None, reply: None, thread: None, encrypted: true, due: h.t + 30.0 });
    h.settle_box();
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    h.click("file-confirm");
    h.settle("the task", |h| !tasks(h).is_empty());
    let task = h.st.files.env.busy.list().remove(0);
    assert!(h.st.files.env.busy.cancel(task.id));
    h.frame(vec![]);
    assert!(tasks(&h).is_empty() && h.st.files.uploads.is_empty());
    h.t += 100.0;
    h.frame(vec![]);
    assert_eq!(writes(&s), ["text:earlier"], "the file never left");
    assert!(h.st.messages.iter().any(|m| m.contains("A.txt was cancelled")), "{:?}", h.st.messages);
}

// spec: CHAT-528, CHAT-509, #1532
#[test]
fn chat_528_a_late_file_notice_of_an_earlier_connection_neither_ends_the_upload_of_the_same_name_nor_lowers_the_count() {
    let (mut h, s) = attaching("chat-528-late-file", Encryption::Encrypted, &[("A.txt", b"alpha")], "[[A.txt]]");
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    h.click("file-confirm");
    h.settle("the file given", |_| sent_files(&s).len() == 1);
    let (uploads, counted) = (h.st.files.uploads.len(), h.st.in_flight());
    assert!(uploads == 1 && counted >= 1, "{uploads} uploads, {counted} counted");
    s.push(ChatUpdate::Earlier(Box::new(ChatUpdate::FileNotSent { room: "!a".into(), name: "A.txt".into(), why: "The file is 60 MB.".into() })));
    s.push(ChatUpdate::Earlier(Box::new(ChatUpdate::FileQueued { room: "!a".into(), name: "A.txt".into() })));
    h.frame(vec![]);
    // (call `self.files.not_sent` for an earlier connection's refusal, or lower the count for its confirmation: the new upload is ended, or the count is short)
    assert_eq!((h.st.files.uploads.len(), h.st.in_flight()), (uploads, counted));
    assert!(h.st.messages.iter().any(|m| m.contains("A.txt was not sent: The file is 60 MB.")), "the person hears of it: {:?}", h.st.messages);
    // its own refusal ends it
    s.push(ChatUpdate::FileNotSent { room: "!a".into(), name: "A.txt".into(), why: "The store is full.".into() });
    h.frame(vec![]);
    assert!(h.st.files.uploads.is_empty());
    assert_eq!(h.st.in_flight(), counted - 1);
}

// spec: CHAT-528, EXT-325, #1541
#[test]
fn chat_528_a_file_the_add_on_did_not_answer_for_ends_its_row_counts_down_and_says_it_may_have_been_sent() {
    let (mut h, s) = attaching("chat-528-unanswered", Encryption::Encrypted, &[("A.txt", b"alpha")], "[[A.txt]]");
    h.click("composer-send");
    dialog_ready(&mut h, "A.txt");
    h.click("file-confirm");
    h.settle("the file given", |_| sent_files(&s).len() == 1);
    let counted = h.st.in_flight();
    s.push(ChatUpdate::Unanswered(Box::new(ChatUpdate::FileNotSent { room: "!a".into(), name: "A.txt".into(), why: "the add-on stopped before it answered".into() })));
    h.frame(vec![]);
    // To fail: drop the `Fate::Unanswered` arm of `file_failed` (it says "was not sent"), or unwrap `Unanswered` without lowering the count.
    assert!(h.st.files.uploads.is_empty() && h.st.in_flight() == counted - 1);
    assert!(h.st.messages.iter().any(|m| m.contains("A.txt") && m.contains("may have been sent") && !m.contains("was not sent")), "{:?}", h.st.messages);
}

// spec: CHAT-529
#[test]
fn chat_529_an_error_has_words_and_names_no_text_or_content() {
    let (mut h, s) = attaching("chat-529-error", Encryption::Encrypted, &[("secret folder/Salary.txt", b"my password is hunter2")], "pay [[Salary.txt]]");
    h.click("composer-send");
    dialog_ready(&mut h, "secret folder/Salary.txt");
    h.click("file-confirm");
    h.settle("the file given", |_| sent_files(&s).len() == 1);
    s.push(ChatUpdate::FileNotSent { room: "!a".into(), name: "Salary.txt".into(), why: "The file could not be handed to the send queue: the store is full.".into() });
    h.frame(vec![]);
    let said = h.st.messages.join(" | ");
    assert!(said.contains("Salary.txt was not sent: The file could not be handed to the send queue: the store is full."), "{said}");
    assert!(!said.contains("hunter2") && !said.contains("secret folder"), "an error names neither the content nor the path: {said}");
    // a command never prints a file's bytes
    let shown = format!("{:?}", ChatCommand::SendFile { room: "!a".into(), file: FileOut { name: "Salary.txt".into(), mime: "text/plain".into(), bytes: std::sync::Arc::new(b"my password is hunter2".to_vec()) } });
    assert!(!shown.contains("hunter2") && shown.contains("22 bytes"), "{shown}");
}

/// A contact (`type: person`) and a note that names her, for the tests of the contacts in the check (CHAT-526, SITE-100).
const ANNA: &[u8] = b"---\ntype: person\nname: Anna Schmidt\n---\n";

// spec: CHAT-526, SITE-100
#[test]
fn chat_526_a_note_that_names_a_contact_shows_the_finding_and_needs_open_the_note_first() {
    let (mut h, s) = attaching("chat-526-contact", Encryption::Encrypted, &[("Team/Anna.md", ANNA), ("Notes/Plan.md", b"lunch with Anna Schmidt tomorrow\n")], "[[Plan]]");
    h.click("composer-send");
    dialog_ready(&mut h, "Notes/Plan.md");
    assert!(h.has_part("name or address of a known contact") && h.has_part("Anna Schmidt"), "the finding: {:?}", h.text);
    assert!(!h.has_part("nothing found") && h.has("Send anyway (I checked)") && h.rect("file-open").is_some(), "{:?}", h.text);
    h.click("file-confirm");
    assert!(h.st.files.front().is_some() && sent_files(&s).is_empty(), "the button is off until the note was opened");
    h.click("file-open");
    assert_eq!(h.opened, ["Notes/Plan.md"]);
    h.settle("the question again", |h| h.has_part("You opened it") && h.rect("file-confirm").is_some() && !h.has_part("Checking "));
    still(&mut h);
    h.click("file-confirm");
    h.settle("the note", |_| sent_files(&s).len() == 1);
    assert_eq!(sent_files(&s).remove(0).2, b"lunch with Anna Schmidt tomorrow\n", "the bytes are the note as it is on disk");
}

// spec: CHAT-526, SITE-100
#[test]
fn chat_526_a_list_of_contacts_that_was_cut_is_said_in_words_and_the_note_is_not_checked() {
    let (mut h, _s) = attaching("chat-526-cut", Encryption::Encrypted, &[("Team/Anna.md", ANNA), ("Team/Bernd.md", b"---\ntype: person\nname: Bernd Vogel\n---\n"), ("Notes/Clean.md", b"nothing about anybody\n")], "[[Clean]]");
    h.contact_limit = Some(1);
    h.click("composer-send");
    dialog_ready(&mut h, "Notes/Clean.md");
    assert!(h.has_part("The list of your contacts is too long to be checked to the end"), "{:?}", h.text);
    assert!(!h.has_part("nothing found") && !h.has_part("(address books)"), "{:?}", h.text);
    assert!(h.has("Send anyway (I checked)") && h.rect("file-open").is_some());
}

// spec: CHAT-526, SITE-100, #1544
#[test]
fn chat_526_a_contact_note_that_cannot_be_read_is_said_in_words_naming_the_note() {
    let (mut h, _s) = attaching("chat-526-unread", Encryption::Encrypted, &[("People/Anna.md", b"---\nname: Anna Schmidt\n---\nGr\xc3\xbc\xc3\x9fe \xff Byte\n"), ("Notes/Clean.md", b"nothing about anybody\n")], "[[Clean]]");
    h.settings.address_books = vec![crate::vault_state::AddressBook { name: "Book".into(), folder: "People".into(), kind: crate::vault_state::BookKind::Own, ..Default::default() }];
    h.click("composer-send");
    dialog_ready(&mut h, "Notes/Clean.md");
    // the break: let `finding_words` give every finding about the whole check the words of the cut list: the note is not named, and "too long" is said of a list that is whole
    assert!(h.has_part("1 contact note cannot be read (People/Anna.md): its names and addresses were not looked for."), "{:?}", h.text);
    assert!(!h.has_part("too long to be checked") && !h.has_part("nothing found") && !h.has_part("(address books)"), "{:?}", h.text);
    assert!(h.has("Send anyway (I checked)") && h.rect("file-open").is_some());
}

// spec: CHAT-526
#[test]
fn chat_526_the_notes_of_the_vault_are_taken_once_per_check_and_on_no_other_frame() {
    let (mut h, _s) = attaching("chat-526-snapshots", Encryption::Encrypted, &[("Team/Anna.md", ANNA), ("Notes/Plan.md", b"nothing\n")], "[[Plan]]");
    for _ in 0..10 {
        h.frame(vec![]);
    }
    assert_eq!(h.snapshots, 0, "no file waits for its check");
    h.click("composer-send");
    dialog_ready(&mut h, "Notes/Plan.md");
    for _ in 0..10 {
        h.frame(vec![]);
    }
    assert_eq!(h.snapshots, 1, "one for the check, none while the dialog is shown");
    h.click("file-cancel");
    for _ in 0..10 {
        h.frame(vec![]);
    }
    assert_eq!(h.snapshots, 1, "and none after it");
    h.click("composer-send");
    dialog_ready(&mut h, "Notes/Plan.md");
    assert_eq!(h.snapshots, 2, "the next check takes its own");
}

/// A note whose comments and own version hold SECRET.
const PRIVATE_NOTE: &[u8] = b"# Plan\nhello %%SECRET%% and <!-- SECRET -->\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\n";

// spec: CHAT-525, #1482
#[test]
fn chat_525_the_dialog_of_a_note_says_how_many_comments_and_versions_go_along_and_the_bytes_are_the_disk() {
    let (mut h, s) = attaching("chat-525-private", Encryption::Encrypted, &[("Plan.md", PRIVATE_NOTE)], "[[Plan]]");
    h.click("composer-send");
    dialog_ready(&mut h, "Plan.md");
    assert!(h.has("This note holds 2 comments and 1 version of your own. They are sent with the file."), "{:?}", h.text);
    assert!(h.rect("file-private").is_some());
    // the text of the note is never painted
    assert!(!h.has_part("SECRET"), "{:?}", h.text);
    // it is a warning only: Send file is there and answers
    assert!(h.has("Send file") && h.rect("file-confirm").is_some() && h.st.files.front().is_some_and(|p| p.blocked(None).is_none()));
    h.click("file-confirm");
    h.settle("the note", |_| sent_files(&s).len() == 1);
    let (name, _, bytes) = sent_files(&s).remove(0);
    assert_eq!(name, "Plan.md");
    assert_eq!(bytes, PRIVATE_NOTE, "the bytes of the disk, nothing taken out");
    assert!(String::from_utf8(bytes).unwrap().contains("SECRET"));
}

// spec: CHAT-525, #1482
#[test]
fn chat_525_each_note_has_its_own_count_and_a_note_without_comments_shows_no_line() {
    let (mut h, s) = attaching(
        "chat-525-private-each",
        Encryption::Encrypted,
        &[("A.md", b"one %%SECRET%%\n"), ("B.md", b"%%SECRET%% two <!-- SECRET -->\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\n"), ("C.md", b"nothing private here\n")],
        "[[A]] [[B]] [[C]]",
    );
    h.click("composer-send");
    dialog_ready(&mut h, "A.md");
    assert!(h.has("This note holds 1 comment. It is sent with the file.") && !h.has_part("of your own"), "{:?}", h.text);
    h.click("file-confirm");
    dialog_ready(&mut h, "B.md");
    assert!(h.has("This note holds 2 comments and 1 version of your own. They are sent with the file."), "{:?}", h.text);
    assert!(!h.has("This note holds 1 comment. It is sent with the file."));
    h.click("file-confirm");
    dialog_ready(&mut h, "C.md");
    assert!(h.rect("file-private").is_none() && !h.has_part("This note holds"), "{:?}", h.text);
    assert!(h.has("Send file") && !h.has_part("SECRET"));
    h.click("file-confirm");
    h.settle("the notes", |_| sent_files(&s).len() == 3);
    assert_eq!(sent_files(&s)[0].2, b"one %%SECRET%%\n");
}

// spec: CHAT-525, #1482
#[test]
fn chat_525_a_note_that_changed_on_disk_is_counted_again_when_the_dialog_asks_again() {
    let (mut h, s) = attaching("chat-525-private-changed", Encryption::Encrypted, &[("A.md", b"one %%SECRET%%\n")], "[[A]]");
    h.click("composer-send");
    dialog_ready(&mut h, "A.md");
    assert!(h.has("This note holds 1 comment. It is sent with the file."), "{:?}", h.text);
    std::fs::write(h.dir.path().join("vault/A.md"), b"%%SECRET%% %%SECRET%% and more\n").unwrap();
    h.click("file-confirm");
    h.settle("the question again", |h| h.has_part("changed after you confirmed it") && h.rect("file-confirm").is_some() && !h.has_part("Checking "));
    still(&mut h);
    assert!(sent_files(&s).is_empty());
    assert!(h.has("This note holds 2 comments. They are sent with the file."), "{:?}", h.text);
}

// spec: MEDIA-033
#[test]
fn media_033_text_naming_a_file_stays_text_in_a_chat_box() {
    let (mut h, s) = attaching("pastetext", Encryption::Plain, &[], "");
    let out = test_dir::TestDir::new("chat-pastetext-out");
    let f = out.join("x.png");
    std::fs::write(&f, b"x").unwrap();
    let pasted = format!("x-special/nautilus-clipboard\ncopy\n{}\n", crate::media::intake::file_uri(&f));
    h.click("composer");
    let mut raw = eframe::egui::RawInput { events: vec![eframe::egui::Event::Paste(pasted.clone())], ..Default::default() };
    assert_eq!(crate::media::clipboard::Watch::default().arrive(&h.ctx, &mut raw, &crate::media::clipboard::Reader::none()), None);
    h.frame(raw.events);
    h.frame(vec![]);
    let chat = h.chat.clone().unwrap();
    assert_eq!(h.st.composer.text(&chat), pasted);
    assert!(crate::media::clipboard::take_requests(&h.ctx).is_empty() && sent_files(&s).is_empty());
}
