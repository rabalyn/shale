use super::*;
use crate::panels::ui_tests::{Show, P};
use eframe::egui::{Event, Key, Modifiers};
use std::path::{Path, PathBuf};
use test_dir::TestDir;

const NOTES: &[(&str, &str)] = &[("a.md", "one two"), ("b.md", "other")];

/// A window with `a.md` shown and these files outside its vault.
fn window(tag: &str, names: &[&str]) -> (P, TestDir, Vec<PathBuf>) {
    let mut p = P::with_files(&format!("path-paste-{tag}"), NOTES);
    p.app.open(Path::new("a.md"), false);
    let out = TestDir::new(&format!("path-paste-{tag}-out"));
    let files = names
        .iter()
        .map(|n| {
            let f = out.join(n);
            std::fs::write(&f, n).unwrap();
            f
        })
        .collect();
    (p, out, files)
}

/// The note editor handed over a paste of these paths after "one ".
fn ask(p: &mut P, files: &[PathBuf]) -> String {
    let pasted: String = files.iter().map(|f| format!("{}\n", f.display())).collect();
    let to = To::Note { rel: "a.md".into(), text: "one two".into(), at: 4..4, line: false };
    let text = crate::media::paste_in::Insert { before: "one two".into(), at: 4..4, line: false, links: vec![pasted.clone()] };
    let ctx = eframe::egui::Context::default();
    crate::media::clipboard::ask(&ctx, Question { files: files.to_vec(), to, text });
    p.app.start_pastes(&ctx);
    pasted
}

/// Whether the dialog is open and what its buttons are.
fn buttons(p: &mut P) -> Vec<String> {
    for _ in 0..3 {
        p.frame(Show::Modals, vec![]);
    }
    let seen = p.frame(Show::Modals, vec![]);
    let mut shown: Vec<_> = seen.into_iter().filter(|(r, l, _)| *r == eframe::egui::accesskit::Role::Button && l.ends_with(')')).collect();
    shown.sort_by(|a, b| a.2.min.x.total_cmp(&b.2.min.x));
    shown.into_iter().map(|x| x.1).collect()
}

fn key(p: &mut P, key: Key) {
    for _ in 0..3 {
        p.frame(Show::Modals, vec![]);
    }
    let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    p.frame(Show::Modals, vec![event(true)]);
    p.frame(Show::Modals, vec![event(false)]);
    p.frame(Show::Modals, vec![]);
}

fn finish(p: &mut P) {
    while !p.app.drag.paste.running.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(5));
        p.app.paste_tick();
    }
    p.app.deliver_left_inserts();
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

fn untouched(p: &P) {
    assert_eq!((text(p, "a.md"), media_files(p), p.app.drag.paste.running.len()), ("one two".into(), 0, 0));
    assert!(p.app.tabbar.tabs.iter().all(|t| t.editor.pending_insert.is_empty()));
}

// spec: EDIT-019
#[test]
fn edit_019_the_question_offers_three_choices_and_touches_nothing() {
    let (mut p, _out, files) = window("offers", &["x.pdf"]);
    ask(&mut p, &files);
    assert_eq!(buttons(&mut p), ["Copy into the vault (C)", "Link where it is (L)", "Paste as text (T)"]);
    assert!(p.painted_rect(&files[0].display().to_string()).width() > 0.0);
    untouched(&p);
}

// spec: EDIT-019
#[test]
fn edit_019_copy_brings_every_named_file_into_the_vault() {
    let (mut p, _out, files) = window("copy", &["x.pdf", "notes.txt"]);
    ask(&mut p, &files);
    // a file that cannot be linked: no link choice
    assert_eq!(buttons(&mut p), ["Copy into the vault (C)", "Paste as text (T)"]);
    key(&mut p, Key::L);
    assert!(p.app.modal.is_some(), "L does nothing");
    key(&mut p, Key::C);
    assert!(p.app.modal.is_none());
    finish(&mut p);
    let note = text(&p, "a.md");
    assert!(note.starts_with("one ![[z_media/") || note.starts_with("one [[z_media/"), "{note}");
    assert!(note.contains("_x.pdf]]\n[[z_media/") && note.ends_with("_notes.txt]]two"), "{note}");
    assert_eq!(media_files(&p), 2);
}

// spec: EDIT-019
#[test]
fn edit_019_link_copies_nothing() {
    let (mut p, _out, files) = window("link", &["x.pdf"]);
    ask(&mut p, &files);
    key(&mut p, Key::L);
    assert!(p.app.modal.is_none());
    finish(&mut p);
    let note = text(&p, "a.md");
    assert!(note.contains("x.pdf") && note.contains("file://") && note.ends_with("two"), "{note}");
    assert_eq!(media_files(&p), 0);
}

// spec: EDIT-019
#[test]
fn edit_019_paste_as_text_puts_the_text_where_the_paste_was() {
    let (mut p, _out, files) = window("text", &["x.pdf", "y.png"]);
    let pasted = ask(&mut p, &files);
    key(&mut p, Key::T);
    assert!(p.app.modal.is_none());
    finish(&mut p);
    assert_eq!(text(&p, "a.md"), format!("one {pasted}two"));
    assert_eq!(media_files(&p), 0);
    let mut back = text(&p, "a.md");
    assert!(p.app.undo.of(Path::new("a.md")).undo(&mut back).is_some());
    assert_eq!(back, "one two");
}

// spec: EDIT-019
#[test]
fn edit_019_a_click_answers_as_the_key_does() {
    let (mut p, _out, files) = window("click", &["x.pdf"]);
    let pasted = ask(&mut p, &files);
    buttons(&mut p);
    let at = p.painted_rect("Paste as text (T)").center();
    let click = |pressed| Event::PointerButton { pos: at, button: eframe::egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for event in [Event::PointerMoved(at), click(true), click(false)] {
        p.frame(Show::Modals, vec![event]);
    }
    finish(&mut p);
    assert_eq!(text(&p, "a.md"), format!("one {pasted}two"));
}

// spec: EDIT-019
#[test]
fn edit_019_escape_pastes_nothing() {
    let (mut p, _out, files) = window("esc", &["x.pdf"]);
    ask(&mut p, &files);
    key(&mut p, Key::Escape);
    assert!(p.app.modal.is_none());
    finish(&mut p);
    untouched(&p);
}

// spec: EDIT-019
#[test]
fn edit_019_the_answer_goes_to_the_note_of_the_paste_after_the_tab_changed() {
    for (tag, answer) in [("tab-text", Key::T), ("tab-copy", Key::C)] {
        let (mut p, _out, files) = window(tag, &["x.pdf"]);
        ask(&mut p, &files);
        p.app.open(Path::new("b.md"), true);
        key(&mut p, answer);
        finish(&mut p);
        assert!(text(&p, "a.md").starts_with("one ") && text(&p, "a.md").contains("x.pdf") && text(&p, "a.md").ends_with("two"), "{}", text(&p, "a.md"));
        assert_eq!(text(&p, "b.md"), "other");
    }
}

// spec: EDIT-019
#[test]
fn edit_019_a_note_changed_or_closed_meanwhile() {
    let (mut p, _out, files) = window("changed", &["x.pdf"]);
    let pasted = ask(&mut p, &files);
    p.app.notes.get_mut(Path::new("a.md")).unwrap().text = "uno dos".to_string().into();
    key(&mut p, Key::T);
    finish(&mut p);
    assert_eq!(text(&p, "a.md"), format!("uno dos{pasted}"), "the place is gone: at the end");
    assert!(p.app.toasts.iter().any(|(t, _)| t.contains("the text was put at the cursor")), "{:?}", p.app.toasts);
    let (mut p, _out, files) = window("closed", &["x.pdf"]);
    ask(&mut p, &files);
    p.app.open(Path::new("b.md"), false);
    key(&mut p, Key::T);
    finish(&mut p);
    assert_eq!(text(&p, "b.md"), "other");
    assert_eq!(std::fs::read_to_string(p.dir.join("a.md")).unwrap(), "one two");
    assert!(p.app.toasts.iter().any(|(t, _)| t.contains("was closed")), "{:?}", p.app.toasts);
}

// spec: EDIT-019
#[test]
fn edit_019_another_vault_gets_nothing() {
    let (mut p, _out, files) = window("vault", &["x.pdf"]);
    ask(&mut p, &files);
    p.app.vault.as_mut().unwrap().root = p.dir.join("elsewhere");
    key(&mut p, Key::C);
    finish(&mut p);
    assert_eq!((text(&p, "a.md"), media_files(&p)), ("one two".into(), 0));
    assert!(p.app.toasts.iter().any(|(t, _)| t.contains("Another vault is open now")), "{:?}", p.app.toasts);
}

// spec: MEDIA-033
#[test]
fn media_033_what_no_editor_took_goes_into_the_note_after_the_frame() {
    let (mut p, _out, _files) = window("left", &[]);
    let insert = |link: &str| crate::media::paste_in::Insert { before: "one two".into(), at: 4..4, line: false, links: vec![link.into()] };
    p.app.open(Path::new("b.md"), true);
    let tab = &mut p.app.tabbar.tabs[0];
    tab.editor.pending_insert.push(("a.md".into(), insert("X ")));
    tab.editor.pending_insert.push(("a.md".into(), insert("Y ")));
    p.app.deliver_left_inserts();
    let note = text(&p, "a.md");
    assert!(note.contains("X ") && note.contains("Y "), "{note}");
    assert!(p.app.tabbar.tabs[0].editor.pending_insert.is_empty());
}

// spec: EDIT-019
#[test]
fn edit_019_in_the_whole_window_the_keys_of_the_question_do_not_reach_the_note() {
    for vim in [false, true] {
        let (mut p, _out, files) = window(if vim { "whole-vim" } else { "whole" }, &["x.pdf"]);
        p.app.cfg.vim_mode = vim;
        let ctx = eframe::egui::Context::default();
        let mut t = 0.0;
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = eframe::egui::RawInput { screen_rect: Some(eframe::egui::Rect::from_min_size(Default::default(), eframe::egui::vec2(900.0, 900.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| app.run_frame(ui));
            out.textures_delta.clear();
        };
        p.app.focus_editor();
        for _ in 0..4 {
            frame(&mut p.app, vec![]);
        }
        // vim: `p` waits for the clipboard, which the window answers with the paste
        if vim {
            frame(&mut p.app, vec![Event::Text("p".into())]);
        }
        let pasted = files[0].display().to_string();
        frame(&mut p.app, vec![Event::Paste(pasted.clone())]);
        for _ in 0..4 {
            frame(&mut p.app, vec![]);
        }
        assert!(matches!(p.app.modal, Some(Modal::PathPaste(_))), "vim {vim}");
        assert_eq!(text(&p, "a.md"), "one two", "vim {vim}");
        let key = |pressed| Event::Key { key: Key::T, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        frame(&mut p.app, vec![key(true), Event::Text("t".into())]);
        frame(&mut p.app, vec![key(false)]);
        for _ in 0..4 {
            frame(&mut p.app, vec![]);
        }
        assert!(p.app.modal.is_none(), "vim {vim}");
        let note = text(&p, "a.md");
        assert_eq!(note.replacen(&pasted, "", 1), "one two", "vim {vim}: {note}");
        assert!(note.contains(&pasted), "vim {vim}: {note}");
    }
}
