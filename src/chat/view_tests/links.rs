//! The `[[` list of the box, drawn headless (CHAT-540, #874): the editor's list of notes and files, what it leaves out, where it
//! opens, its keys, and the box that takes no file. The source is a script; the vault is a folder of a `TestDir`.

use super::files::{attaching, resolve_links, writes};
use super::*;
use crate::chat::composer::attach::{self, Link, Offer};
use crate::chat::composer::SendKey;
use crate::vault::Vault;

/// A box with this text typed in it (it has the keyboard), over a vault folder with these files that the box reads, as the
/// window gives it. Enter sends, so that a test can see that Enter was taken by the list.
fn typing(tag: &str, files: &[(&str, &[u8])], typed: &str) -> (H, Script) {
    let (mut h, s) = attaching(tag, Encryption::Encrypted, files, "");
    h.vault = Some(Vault::open(&h.dir.path().join("vault")).unwrap());
    h.st.composer.settings.send_key = SendKey::Enter;
    h.click("composer");
    h.frame(vec![Event::Text(typed.into())]);
    h.frame(vec![]);
    (h, s)
}

/// What the box's list shows now.
fn listed(h: &mut H) -> Vec<String> {
    let chat = h.chat.clone().unwrap();
    h.st.composer.draft(&chat).link_list.items.iter().map(|c| c.label.clone()).collect()
}

/// What the editor's `[[` list shows for this query, all of it.
fn editors(h: &H, q: &str) -> Vec<String> {
    crate::link_assist::note_items(h.vault.as_ref().unwrap(), q, false, &|_| true).into_iter().map(|(label, _)| label).collect()
}

fn open(h: &mut H) -> bool {
    let chat = h.chat.clone().unwrap();
    h.st.composer.draft(&chat).link_list.is_open()
}

const NOTES: &[(&str, &[u8])] = &[("Release plan.md", b"# Plan\n"), ("Release notes.md", b"# Notes\n"), ("Report.pdf", b"%PDF-1.4"), ("Budget.md", b"# Budget\n")];

// spec: CHAT-540
#[test]
fn chat_540_two_brackets_list_the_editors_notes_and_files_and_a_pick_writes_the_link_and_the_chip_appears() {
    let (mut h, _s) = typing("chat-540-list", NOTES, "see [[Rel");
    let chat = h.chat.clone().unwrap();
    // the editor's list of notes: the same entries in the same order (it is the same function), and no file until a `.` is typed
    assert!(open(&mut h) && listed(&mut h).len() == 2, "{:?}", listed(&mut h));
    assert_eq!(listed(&mut h), editors(&h, "Rel"));
    assert!(h.has_part("Release plan") && h.has_part("Release notes") && !h.has_part("Report.pdf"), "{:?}", h.text);
    // a file is listed once the name has its extension begun, as in the editor
    let (mut h, _s) = typing("chat-540-file", NOTES, "see [[Report.p");
    assert_eq!(listed(&mut h), editors(&h, "Report.p"));
    assert_eq!(listed(&mut h), ["Report.pdf  ·  PDF"], "a file of the vault is listed");
    // Tab takes the entry: the link is written and the cursor goes behind it
    tap(&mut h, egui::Key::Tab, Modifiers::NONE);
    h.frame(vec![Event::Text(" ok".into())]);
    assert_eq!(h.st.composer.text(&chat), "see [[Report.pdf]] ok");
    assert!(!open(&mut h));
    // the chip appears, as for a link typed by hand
    resolve_links(&mut h);
    assert!(h.has_part("📎 Report.pdf · file · 8 bytes"), "{:?}", h.text);
    // a note: the chip says so
    let (mut h, _s) = typing("chat-540-note", NOTES, "[[Budg");
    tap(&mut h, egui::Key::Tab, Modifiers::NONE);
    assert_eq!(h.st.composer.text(&h.chat.clone().unwrap()), "[[Budget]]");
    resolve_links(&mut h);
    assert!(h.has_part("📎 Budget.md · note · 9 bytes"), "{:?}", h.text);
}

// spec: CHAT-540
#[test]
fn chat_540_up_and_down_choose_tab_or_enter_accept_and_enter_then_does_not_send_and_esc_closes() {
    let (mut h, s) = typing("chat-540-keys", NOTES, "[[Rel");
    let chat = h.chat.clone().unwrap();
    let both = listed(&mut h);
    assert_eq!(both.len(), 2);
    // Down chooses the second, Up the first again
    tap(&mut h, egui::Key::ArrowDown, Modifiers::NONE);
    tap(&mut h, egui::Key::ArrowUp, Modifiers::NONE);
    tap(&mut h, egui::Key::ArrowDown, Modifiers::NONE);
    // Enter accepts it, and Enter is the sending key here: nothing is sent
    tap(&mut h, egui::Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    assert_eq!(h.st.composer.text(&chat), format!("[[{}]]", both[1]));
    assert!(writes(&s).is_empty() && h.st.files.front().is_none(), "the Enter that took an entry is no send: {:?}", writes(&s));
    assert!(!open(&mut h));
    // Esc closes the list and leaves the text, and the list stays closed while that link is typed
    let (mut h, s) = typing("chat-540-esc", NOTES, "[[Rel");
    let chat = h.chat.clone().unwrap();
    assert!(open(&mut h));
    tap(&mut h, egui::Key::Escape, Modifiers::NONE);
    h.frame(vec![]);
    assert!(!open(&mut h) && h.st.composer.text(&chat) == "[[Rel");
    // with no list open Enter sends as it does
    tap(&mut h, egui::Key::Enter, Modifiers::NONE);
    h.settle("the message", |_| !writes(&s).is_empty());
    assert_eq!(writes(&s), ["text:[[Rel"]);
}

// spec: CHAT-540
#[test]
fn chat_540_a_link_already_closed_is_not_closed_twice() {
    // the cursor goes between `[[` and `]]` of a link that was typed before: the pick takes the brackets that are there
    let (mut h, _s) = typing("chat-540-closed", NOTES, "[[]]");
    let chat = h.chat.clone().unwrap();
    for _ in 0..2 {
        tap(&mut h, egui::Key::ArrowLeft, Modifiers::NONE);
    }
    h.frame(vec![Event::Text("Budg".into())]);
    h.frame(vec![]);
    assert!(open(&mut h), "{:?}", h.st.composer.text(&chat));
    tap(&mut h, egui::Key::Tab, Modifiers::NONE);
    assert_eq!(h.st.composer.text(&chat), "[[Budget]]");
}

// spec: CHAT-540, CHAT-527
#[test]
fn chat_540_the_list_leaves_out_every_entry_the_chip_would_refuse() {
    let files: &[(&str, &[u8])] = &[("Real.md", b"# Real\n"), ("Twin.md", b"one"), ("Sub/Twin.md", b"two"), ("Gone.md", b"gone"), ("Swapped.md", b"swapped"), ("Fine too.md", b"fine")];
    let (mut h, _s) = typing("chat-540-refused", files, "");
    // the disk changes after the vault was read: a file is deleted, another is replaced by a link that leaves the vault
    let vault_dir = h.dir.path().join("vault");
    std::fs::remove_file(vault_dir.join("Gone.md")).unwrap();
    #[cfg(unix)]
    {
        let outside = h.dir.path().join("outside.md");
        std::fs::write(&outside, "secret").unwrap();
        std::fs::remove_file(vault_dir.join("Swapped.md")).unwrap();
        std::os::unix::fs::symlink(&outside, vault_dir.join("Swapped.md")).unwrap();
    }
    h.frame(vec![Event::Text("[[".into())]);
    h.frame(vec![]);
    let shown = listed(&mut h);
    // the editor lists them all (two notes of one name are one entry, the name)
    let all = editors(&h, "");
    for name in ["Real", "Twin", "Gone", "Swapped", "Fine too"] {
        assert!(all.iter().any(|l| l == name), "the editor lists {name}: {all:?}");
    }
    // the box lists what a chip takes: the name of two files, a file that is gone and a link that leaves the vault are not
    assert!(shown.iter().any(|l| l == "Real") && shown.iter().any(|l| l == "Fine too"), "{shown:?}");
    assert!(!shown.iter().any(|l| l == "Twin" || l == "Gone"), "{shown:?}");
    #[cfg(unix)]
    assert!(!shown.iter().any(|l| l == "Swapped"), "{shown:?}");
    // whatever is listed, for any query, is a link that resolves to a chip (the two cannot drift apart)
    let vault = h.vault.as_ref().unwrap();
    for q in ["", "R", "Tw", "S", "Fi", "Sub/Twin", "Real."] {
        let source = crate::chat::composer::links::Names { vault: Some(vault), offer: Offer::Files };
        for c in crate::tag_assist::Source::rank(&source, q, &[]) {
            let links = attach::resolve(vault, &format!("[[{}", c.insert));
            assert!(matches!(links.items.first().map(|r| &r.link), Some(Link::Attach(_))), "{q:?}: {c:?} is no chip: {links:?}");
        }
    }
}

// spec: CHAT-540, CHAT-520
#[test]
fn chat_540_nothing_completes_inside_code_a_link_address_or_a_people_or_heading_link_and_a_time_does_not_matter() {
    for (typed, opens) in [("`code [[Rel", false), ("[a](http://x [[Rel", false), ("[[p Rel", false), ("[[Release plan#", false), ("[[!Rel", false), ("at 10:30 [[Rel", true), ("`x` then [[Rel", true), ("[a](http://x) then [[Rel", true)] {
        let (mut h, _s) = typing("chat-540-places", NOTES, typed);
        assert_eq!(open(&mut h), opens, "{typed:?}");
        if !opens {
            assert!(listed(&mut h).is_empty(), "{typed:?}");
        }
    }
}

// spec: CHAT-540
#[test]
fn chat_540_without_a_vault_there_is_no_list() {
    let (mut h, _s) = typing("chat-540-novault", NOTES, "");
    h.vault = None;
    h.frame(vec![Event::Text("[[Rel".into())]);
    h.frame(vec![]);
    assert!(!open(&mut h));
}

// spec: CHAT-520
#[test]
fn chat_520_the_shortcode_list_stays_open_in_a_thread_box_beside_the_rooms_box_and_tab_takes_an_entry() {
    let (mut h, _s) = super::with_thread_open("chat-520-thread");
    let chat = h.chat.clone().unwrap();
    let thread = crate::chat::composer::BoxRef::thread(&chat, "$theirs:x");
    h.click("in-thread-composer");
    h.frame(vec![Event::Text(":smil".into())]);
    h.frame(vec![]);
    assert!(h.st.composer.draft(&thread).completion.is_open(), "the list is open while the room's box is drawn after the thread's");
    tap(&mut h, egui::Key::Tab, Modifiers::NONE);
    h.frame(vec![]);
    let text = h.st.composer.text(&thread).to_string();
    assert!(!text.contains(':') && !text.is_empty(), "Tab took an emoji: {text:?}");
}

// spec: CHAT-540, CHAT-523
#[test]
fn chat_540_a_thread_box_and_a_box_with_a_reply_strip_offer_notes_only_as_plain_links() {
    // the room's box with a reply strip
    let (mut h, _s) = typing("chat-540-reply", NOTES, "");
    let chat = h.chat.clone().unwrap();
    let reply = crate::chat::composer::reply::ReplyOf { event: "$theirs:x".into(), sender: "Ben".into(), preview: "their words".into() };
    h.st.composer.begin_reply(&chat, reply.clone());
    h.frame(vec![]);
    h.frame(vec![Event::Text("[[Report.".into())]);
    h.frame(vec![]);
    assert!(!open(&mut h) && listed(&mut h).is_empty(), "no file in a box that sends none: {:?}", listed(&mut h));
    let (mut h, _s) = typing("chat-540-reply-notes", NOTES, "");
    h.st.composer.begin_reply(&chat, reply);
    h.frame(vec![]);
    h.frame(vec![Event::Text("[[Rel".into())]);
    h.frame(vec![]);
    assert_eq!(listed(&mut h).len(), 2, "notes are listed");
    assert!(h.has_part("Release plan  plain link, no file"), "the row says what it will be: {:?}", h.text);
    tap(&mut h, egui::Key::Tab, Modifiers::NONE);
    assert!(h.st.composer.text(&chat).starts_with("[[Release ") && h.st.composer.text(&chat).ends_with("]]"));
    // the thread's box
    let (mut h, _s) = super::with_thread_open("chat-540-thread");
    let vault_dir = h.dir.path().join("vault");
    std::fs::create_dir_all(&vault_dir).unwrap();
    for (name, bytes) in NOTES {
        std::fs::write(vault_dir.join(name), bytes).unwrap();
    }
    h.vault = Some(Vault::open(&vault_dir).unwrap());
    h.click("in-thread-composer");
    h.frame(vec![Event::Text("[[Report.".into())]);
    h.frame(vec![]);
    let chat = h.chat.clone().unwrap();
    let thread = crate::chat::composer::BoxRef::thread(&chat, "$theirs:x");
    assert!(!h.st.composer.draft(&thread).link_list.is_open(), "no file in a thread");
    h.st.composer.draft(&thread).text.clear();
    h.click("in-thread-composer");
    h.frame(vec![Event::Text("[[Bud".into())]);
    h.frame(vec![]);
    let items: Vec<String> = h.st.composer.draft(&thread).link_list.items.iter().map(|c| format!("{} | {}", c.label, c.detail)).collect();
    assert_eq!(items, ["Budget | plain link, no file"]);
    tap(&mut h, egui::Key::Tab, Modifiers::NONE);
    assert_eq!(h.st.composer.text(&thread), "[[Budget]]");
    // the room's box has its own list: nothing of it is open
    assert!(!h.st.composer.draft(&chat).link_list.is_open());
}
