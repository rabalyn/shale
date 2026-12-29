use super::*;
use crate::media::clipboard::submit;
use crate::panels::ui_tests::P;
use eframe::egui::Context;
use std::ops::Range;
use std::path::Path;
use test_dir::TestDir;

const NOTES: &[(&str, &str)] = &[("a.md", "one two"), ("b.md", "other")];

/// A window with two notes, `a.md` shown, and a file outside its vault.
fn window(tag: &str) -> (P, TestDir, PathBuf) {
    let mut p = P::with_files(&format!("paste-{tag}"), NOTES);
    p.app.open(Path::new("a.md"), false);
    let out = TestDir::new(&format!("paste-{tag}-out"));
    let file = out.join("x.pdf");
    std::fs::write(&file, b"%PDF").unwrap();
    (p, out, file)
}

fn note(at: Range<usize>) -> To {
    To::Note { rel: "a.md".into(), text: "one two".into(), at, line: false }
}

/// Hand the paste over as a widget does; the copy starts.
fn paste(p: &mut P, file: &Path, to: To) {
    let ctx = Context::default();
    submit(&ctx, Request { item: Item::Files(vec![file.to_path_buf()]), to });
    p.app.start_pastes(&ctx);
}

/// Deliver every copy that runs.
fn finish(p: &mut P) {
    while !p.app.drag.paste.running.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(5));
        p.app.paste_tick();
    }
}

fn said(p: &P, part: &str) -> bool {
    p.app.toasts.iter().any(|(t, _)| t.contains(part))
}

fn text(p: &P, rel: &str) -> String {
    p.app.notes.get(Path::new(rel)).unwrap().text.to_string()
}

fn media_files(p: &P) -> usize {
    fn count(dir: &Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |d| d.flatten().map(|e| if e.path().is_dir() { count(&e.path()) } else { 1 }).sum())
    }
    count(&p.dir.join("z_media"))
}

// spec: MEDIA-033
#[test]
fn media_033_the_shown_note_gets_the_link_where_the_paste_was() {
    let (mut p, _out, file) = window("shown");
    paste(&mut p, &file, note(4..4));
    finish(&mut p);
    // the editor that shows the note puts them in, as one step of its undo
    let (rel, insert) = p.app.tabbar.tabs[p.app.tabbar.active].editor.pending_insert.pop().expect("handed to the editor");
    assert_eq!((rel.as_path(), insert.at), (Path::new("a.md"), 4..4));
    assert!(insert.links.len() == 1 && insert.links[0].ends_with("_x.pdf]]"), "{:?}", insert.links);
    assert_eq!((text(&p, "a.md"), media_files(&p)), ("one two".into(), 1));
}

// spec: MEDIA-033
#[test]
fn media_033_a_note_that_is_not_shown_gets_the_link_and_can_undo_it() {
    let (mut p, _out, file) = window("hidden");
    paste(&mut p, &file, note(4..4));
    p.app.open(Path::new("b.md"), true);
    finish(&mut p);
    assert!(text(&p, "a.md").contains("_x.pdf]]two"));
    assert_eq!(text(&p, "b.md"), "other");
    assert!(p.app.notes[Path::new("a.md")].dirty);
    let mut back = text(&p, "a.md");
    assert!(p.app.undo.of(Path::new("a.md")).undo(&mut back).is_some());
    assert_eq!(back, "one two");
}

// spec: MEDIA-033
#[test]
fn media_033_a_note_that_was_changed_where_pasted_gets_the_link_at_the_end_and_it_is_said() {
    let (mut p, _out, file) = window("moved");
    paste(&mut p, &file, To::Note { rel: "a.md".into(), text: "uno dos".into(), at: 0..3, line: false });
    p.app.open(Path::new("b.md"), true);
    finish(&mut p);
    assert!(text(&p, "a.md").starts_with("one two[[") && said(&p, paste_in::MOVED), "{}", text(&p, "a.md"));
}

// spec: MEDIA-033
#[test]
fn media_033_a_closed_note_gets_nothing_and_the_files_are_named() {
    let (mut p, _out, file) = window("closed");
    paste(&mut p, &file, To::Note { rel: "b.md".into(), text: "other".into(), at: 0..0, line: false });
    finish(&mut p);
    assert_eq!(std::fs::read_to_string(p.dir.join("b.md")).unwrap(), "other");
    assert!(said(&p, "was closed, so nothing was added") && said(&p, "x.pdf"), "{:?}", p.app.toasts);
    assert_eq!(media_files(&p), 1);
}

// spec: MEDIA-033
#[test]
fn media_033_another_vault_gets_nothing() {
    let (mut p, _out, file) = window("vault");
    paste(&mut p, &file, note(0..0));
    p.app.drag.paste.running[0].root = p.dir.join("elsewhere");
    finish(&mut p);
    assert_eq!(text(&p, "a.md"), "one two");
    assert!(said(&p, "Another vault is open now"), "{:?}", p.app.toasts);
}

// spec: MEDIA-033
#[test]
fn media_033_without_a_vault_nothing_happens_but_a_message() {
    let (mut p, _out, file) = window("none");
    *p.app.vault = None;
    paste(&mut p, &file, note(0..0));
    assert!(p.app.drag.paste.running.is_empty() && said(&p, "Open a vault first"));
}

// spec: MEDIA-033
#[test]
fn media_033_a_mail_gets_the_file_attached_and_a_closed_one_gets_nothing() {
    let (mut p, _out, file) = window("mail");
    let draft = crate::mail::compose::Draft { id: "d1".into(), ..Default::default() };
    p.app.mail.compose = Some(crate::mail::compose_ui::Compose::new(draft));
    // a frame tells the mail view which vault is open
    p.frame(crate::panels::ui_tests::Show::Files, vec![]);
    paste(&mut p, &file, To::Mail { draft: "d1".into() });
    finish(&mut p);
    let attached = &p.app.mail.compose.as_ref().unwrap().draft.attachments;
    assert_eq!(attached.len(), 1, "{:?}", p.app.toasts);
    assert_eq!(attached[0].data.as_slice(), b"%PDF");
    p.app.mail.compose = None;
    paste(&mut p, &file, To::Mail { draft: "d1".into() });
    finish(&mut p);
    assert!(said(&p, "The mail was closed"), "{:?}", p.app.toasts);
}

// spec: MEDIA-033, CHAT-524
#[test]
fn media_033_a_chat_box_gets_the_link_and_a_box_with_a_reply_gets_nothing() {
    let (mut p, _out, file) = window("chat");
    let chat = crate::chat::ChatRef { account: "a".into(), room: "!r".into() };
    let to = To::Chat { account: chat.account.clone(), room: chat.room.clone() };
    p.app.chat.composer.draft(&chat).text = "see".into();
    paste(&mut p, &file, to);
    finish(&mut p);
    let now = p.app.chat.composer.text(&chat);
    assert!(now.starts_with("[[z_media/") && now.ends_with("]] see"), "the cursor was at the start: {now}");
}

// spec: MEDIA-033, SOC-058
#[test]
fn media_033_a_post_that_is_gone_gets_nothing() {
    let (mut p, _out, file) = window("social");
    paste(&mut p, &file, To::Social { tab: 1, account: "a".into() });
    finish(&mut p);
    assert!(said(&p, "The post was closed"), "{:?}", p.app.toasts);
    assert!(p.app.social.intake.queued.is_empty());
}
