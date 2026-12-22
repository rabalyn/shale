//! The reading pane of EXT-123 through the whole window: a made-up source whose tickets are notes with owned sections like the Zammad layout
//! writes them (the thread model is tested against Zammad's own manifest and notes in `thread.rs`).

#![cfg(test)]

use crate::addon_ui::tests::{tree_path, TAIL, W};
use crate::addon_ui::view::ViewRef;
use crate::app::View;
use crate::registry::Payload;
use eframe::egui::{self, Event, Key as KeyCode, Modifiers, PointerButton, Pos2, Vec2};
use serde_json::json;
use std::path::{Path, PathBuf};

/// The made-up source: tickets with the owned sections and the header keys of Zammad's layout, in a tree view.
fn pane_tail() -> String {
    format!(
        "{TAIL}\n[note_layout]\nidentity_keys = [\"acc\", \"tid\"]\nowned_keys = [\"acc\", \"tid\", \"grp\", \"made\", \"st\", \"ty\", \"customer\", \"owner\"]\n\
         block_info = \"zammad-article\"\nperson_heading = \"## My notes\"\n\
         [note_layout.view]\ngroup_key = \"grp\"\ngroup_separator = \"::\"\ndate_key = \"made\"\nstate_key = \"st\"\nstate_type_key = \"ty\"\n\
         header_keys = [\"st\", \"customer\", \"owner\", \"made\"]\n"
    )
}

fn article(n: u32, who: &str, body: &str) -> String {
    format!("## {n}. {who}, 2026-11-10 10:00, mail\n\n```zammad-article\nid: {}\nsender: Customer\ntype: email\nfrom: {who} <x@example.org>\n```\n\n{body}\n\n", 100 + n)
}

fn pane_note(tid: u32, grp: &str, made: &str, state: (&str, &str), title: &str, articles: &str, mine: &str) -> String {
    format!("---\nacc: Work\ntid: {tid}\ngrp: {grp}\nmade: {made}\nst: {}\nty: {}\ncustomer: \"[[People/Max Mustermann|Max Mustermann]]\"\nowner: \"\"\n---\n\n# {title}\n\n{articles}## My notes\n{mine}", state.0, state.1)
}

const JAM_ARTICLES: &str = "The printer shows error code 17.\n\n- [ ] check the cable";

fn jam_note(first: &str) -> String {
    pane_note(1, "Hardware::Printers", "2026-11-12T12:00:00Z", ("open", "open"), "Paper jam", &format!("{}{}", article(1, "Ann Agent", first), article(2, "Max Customer", "Thanks, it works now.")), "call Max back\n")
}

/// A window with the made-up source: Paper jam (two articles, a task, the person's part), Toner, an old Scanner without articles, and the
/// note of a person. The groups are open.
fn pane_window(tag: &str, id: &'static str, more: &[(PathBuf, String)]) -> W {
    let mut notes: Vec<(PathBuf, String)> = vec![
        (tree_path("jam.md"), jam_note(JAM_ARTICLES)),
        (tree_path("toner.md"), pane_note(2, "Hardware::Printers", "2026-11-03T12:00:00Z", ("waiting", "pending"), "Toner", &article(1, "Bea Agent", "The toner is on its way."), "")),
        (tree_path("scanner.md"), pane_note(3, "Hardware::Printers", "2025-06-10T12:00:00Z", ("done", "closed"), "Old scanner", "", "")),
        (PathBuf::from("People").join("Max Mustermann.md"), "# Max Mustermann\n".to_string()),
    ];
    notes.extend(more.iter().cloned());
    let refs: Vec<(&str, &str)> = notes.iter().map(|(p, t)| (p.to_str().unwrap(), t.as_str())).collect();
    let mut w = W::with_notes(tag, id, &pane_tail(), &refs);
    w.app.cfg.addons.insert(id.into(), json!({"accounts": [{"id": "Work", "name": "Support", "folder": "Tickets"}]}));
    w.open_view("ticket");
    w.click("Hardware");
    w.click("Printers");
    w
}

fn pin() -> impl Sized {
    crate::time::pin_now(crate::time::parse_fake_now("2026-12-07T12:00:00").unwrap())
}

/// The view of the tab when `note` is shown in the pane.
fn showing(w: &W, note: &Path) -> View {
    View::source(w.source("ticket"), Payload::new(ViewRef { open: None, note: Some(note.to_path_buf()) }))
}

fn click_with(w: &mut W, label: &str, button: PointerButton, mods: Modifiers) {
    let p = w.hl.find_label(&mut w.app, label).center();
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(p), Event::ModifiersChanged(mods)]);
    for pressed in [true, false] {
        w.hl.frame(&mut w.app, vec![Event::PointerButton { pos: p, button, pressed, modifiers: mods }]);
    }
    w.hl.frame(&mut w.app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    w.hl.frames(&mut w.app, 3);
}

/// Where the text was painted, exactly this text.
fn text_at(w: &W, text: &str) -> Option<Pos2> {
    w.hl.text.iter().find(|(t, _)| t == text).map(|(_, p)| *p)
}

fn view_tab(w: &mut W) {
    let i = w.app.tabbar.tabs.iter().position(|t| matches!(t.view, View::Source(_))).expect("the view's tab");
    w.app.tabbar.active = i;
    w.hl.frames(&mut w.app, 3);
}

fn note_tabs(w: &W, rel: &Path) -> usize {
    w.app.tabbar.tabs.iter().filter(|t| t.view == View::Note(rel.to_path_buf())).count()
}

// spec: EXT-123
#[test]
fn ext_123_a_click_or_enter_shows_the_note_beside_the_tree_and_ctrl_click_middle_click_and_the_button_open_a_tab() {
    let _now = pin();
    let mut w = pane_window("paneclick", "uipaneone", &[]);
    let (jam, toner) = (tree_path("jam.md"), tree_path("toner.md"));
    assert!(w.shows("Choose a ticket to read it here."), "the hint while nothing is chosen: {:?}", w.hl.text);
    let tabs = w.app.tabbar.tabs.len();
    // a plain click shows the note in the pane, in the same tab
    w.click("Paper jam");
    assert_eq!(w.active(), showing(&w, &jam));
    assert_eq!(w.app.tabbar.tabs.len(), tabs, "no tab was opened");
    for text in ["error code 17", "Thanks, it works now.", "call Max back", "Customer", "Max Mustermann", "Open ticket as note"] {
        assert!(w.shows(text), "{text}: {:?}", w.hl.text);
    }
    assert!(w.shows("Hardware"), "the tree stays beside the pane");
    assert!(!w.shows("zammad-article") && !w.shows("sender:") && !w.shows("Choose a ticket"), "the block is not shown as code: {:?}", w.hl.text);
    // Up and Down only move the selection; Enter shows the item
    w.press(KeyCode::ArrowDown);
    assert_eq!(w.active(), showing(&w, &jam), "the pane does not follow the selection");
    w.press(KeyCode::Enter);
    assert_eq!(w.active(), showing(&w, &toner));
    assert!(w.shows("The toner is on its way."));
    // Ctrl+click and middle click open the note in a tab; the pane stays as it was
    click_with(&mut w, "Paper jam", PointerButton::Primary, Modifiers::COMMAND);
    assert_eq!(note_tabs(&w, &jam), 1);
    view_tab(&mut w);
    assert_eq!(w.active(), showing(&w, &toner), "the pane did not change");
    click_with(&mut w, "Toner", PointerButton::Middle, Modifiers::NONE);
    assert_eq!(note_tabs(&w, &toner), 1);
    view_tab(&mut w);
    // the button opens the note of the pane as a tab (the one that is open is shown again)
    w.click("Paper jam");
    assert_eq!(w.active(), showing(&w, &jam));
    w.click("Open ticket as note");
    assert_eq!(w.active(), View::Note(jam.clone()));
    assert!(note_tabs(&w, &jam) >= 1, "the note is open in a tab (a new tab opens as it does for any link opened in a new tab)");
}

// spec: EXT-123
#[test]
fn ext_123_a_person_in_the_header_is_a_link_that_opens_the_person() {
    let _now = pin();
    let mut w = pane_window("panelink", "uipanetwo", &[]);
    w.click("Paper jam");
    let person = PathBuf::from("People").join("Max Mustermann.md");
    // the header says "Customer" and the link, in the order of the declaration; the empty owner is left out
    assert!(text_at(&w, "Customer").is_some() && !w.shows("Owner"), "{:?}", w.hl.text);
    assert!(text_at(&w, "St").is_some() && text_at(&w, "open").is_some(), "the state is first: {:?}", w.hl.text);
    let p = text_at(&w, "Max Mustermann").expect("the link is drawn");
    w.hl.click(&mut w.app, p + Vec2::new(8.0, 6.0), PointerButton::Primary);
    assert!(w.app.tabbar.tabs.iter().any(|t| t.view == View::Note(person.clone())), "a click on the person opens the note: {:?}", w.app.tabbar.tabs.iter().map(|t| t.view.clone()).collect::<Vec<_>>());
}

// spec: EXT-123
#[test]
fn ext_123_a_narrow_window_shows_the_tree_or_the_pane_with_a_back_button_and_a_wide_one_both() {
    let _now = pin();
    let mut w = pane_window("panenarrow", "uipanethree", &[]);
    w.hl.set_size(Vec2::new(340.0, 700.0));
    w.app.cfg.show_left = false;
    w.app.cfg.show_right = false;
    w.hl.frames(&mut w.app, 3);
    // nothing chosen: the tree alone
    assert!(w.shows("Support") && !w.shows("Choose a ticket"), "{:?}", w.hl.text);
    w.click("Paper jam");
    assert!(w.shows("error code 17") && w.shows("Back"), "the pane, with the way back: {:?}", w.hl.text);
    assert!(!w.shows("Hardware") && !w.shows("Support"), "not both: {:?}", w.hl.text);
    assert!(w.hl.text.iter().filter(|(_, p)| p.y > 70.0 && p.y < 640.0).all(|(_, p)| p.x < 340.0), "nothing starts outside a window of 300 points: {:?}", w.hl.text);
    let back = text_at(&w, "Back").expect("the button");
    w.hl.click(&mut w.app, back + Vec2::new(8.0, 6.0), PointerButton::Primary);
    assert!(w.shows("Support") && w.shows("Hardware") && !w.shows("error code 17"), "Back shows the tree: {:?}", w.hl.text);
    assert_eq!(w.active(), showing(&w, &tree_path("jam.md")), "the item stays open");
    // choosing it again shows the pane
    w.click("Paper jam");
    assert!(w.shows("error code 17") && !w.shows("Hardware"));
    // a wide window shows both, the tree on the left
    w.hl.set_size(Vec2::new(1500.0, 900.0));
    w.app.cfg.show_left = true;
    w.hl.frames(&mut w.app, 3);
    assert!(w.shows("Hardware") && w.shows("error code 17") && !w.shows("Back"));
    let (tree, pane) = (text_at(&w, "Hardware").unwrap(), text_at(&w, "Thanks, it works now.").unwrap());
    assert!(tree.x < pane.x, "the tree is left of the pane");
}

// spec: EXT-123
#[test]
fn ext_123_the_width_of_the_tree_is_dragged_kept_and_never_leaves_the_pane_less_than_its_least_width() {
    use crate::tree_kit::{MIN_PANE_W, MIN_TREE_W};
    let _now = pin();
    let mut w = pane_window("panedrag", "uipanefour", &[]);
    w.click("Paper jam");
    let key = w.key("ticket").to_string();
    let handle = |w: &W| w.app.addon_ui.panes[&key].handle.expect("a wide window has the border");
    let start = handle(&w);
    assert_eq!(w.app.cfg.widths.addon_tree_width, None, "nothing is stored before the border is dragged");
    let from = start.center();
    let to = from + Vec2::new(60.0, 0.0);
    w.hl.press_and_move(&mut w.app, from, &crate::ui_test_support::Headless::steps(from, to, 6));
    assert_eq!(w.app.cfg.widths.addon_tree_width, None, "not written while the border is dragged");
    w.hl.release(&mut w.app, to);
    let moved = handle(&w);
    assert!((moved.center().x - start.center().x - 60.0).abs() < 4.0, "{start:?} -> {moved:?}");
    let stored = w.app.cfg.widths.addon_tree_width.expect("written when the drag ends");
    assert!(stored as f32 >= MIN_TREE_W && crate::config::text::to_toml(&w.app.cfg).contains(&format!("addon_tree_width = {stored}")), "the file has it");
    // too far to the left: the tree keeps its least width; too far to the right: the pane keeps its
    let from = handle(&w).center();
    w.hl.press_and_move(&mut w.app, from, &crate::ui_test_support::Headless::steps(from, from - Vec2::new(3000.0, 0.0), 8));
    w.hl.release(&mut w.app, from - Vec2::new(3000.0, 0.0));
    assert_eq!(w.app.cfg.widths.addon_tree_width, Some(MIN_TREE_W as u32));
    let from = handle(&w).center();
    w.hl.press_and_move(&mut w.app, from, &crate::ui_test_support::Headless::steps(from, from + Vec2::new(3000.0, 0.0), 8));
    w.hl.release(&mut w.app, from + Vec2::new(3000.0, 0.0));
    let most = w.app.cfg.widths.addon_tree_width.unwrap() as f32;
    let h = handle(&w);
    assert!(h.max.x + MIN_PANE_W <= 1500.0 + 1.0 && most > MIN_TREE_W, "the pane keeps at least {MIN_PANE_W}: {h:?}");
}

// spec: EXT-123
#[test]
fn ext_123_a_changed_note_is_read_again_once_and_a_note_that_is_gone_closes_the_pane() {
    let _now = pin();
    let mut w = pane_window("panechange", "uipanefive", &[]);
    let jam = tree_path("jam.md");
    let key = w.key("ticket").to_string();
    let parsed = |w: &W| w.app.addon_ui.panes[&key].parsed;
    w.click("Paper jam");
    assert_eq!(parsed(&w), 1);
    w.hl.frames(&mut w.app, 5);
    assert_eq!(parsed(&w), 1, "a frame with the same note reads nothing");
    // a sync changes the text of the note in the index
    let text = w.app.vault.as_ref().unwrap().notes[&jam].text.replace("error code 17", "error code 99");
    w.app.vault.as_mut().unwrap().set_note_text(&jam, &text);
    assert!(w.shows("error code 99") && !w.shows("error code 17"), "{:?}", w.hl.text);
    assert_eq!(parsed(&w), 2);
    // the note is gone
    w.app.vault.as_mut().unwrap().notes.remove(&jam);
    assert!(w.shows("This ticket is not there any more.") && !w.shows("error code 99") && !w.shows("Open ticket as note"), "{:?}", w.hl.text);
}

// spec: EXT-123
#[test]
fn ext_123_a_note_the_vault_could_not_read_is_said_and_shows_nothing_of_it() {
    let _now = pin();
    let mut w = pane_window("paneunreadable", "uipanesix", &[]);
    let jam = tree_path("jam.md");
    w.click("Paper jam");
    let mut note = (**w.app.vault.as_ref().unwrap().notes.get(&jam).unwrap()).clone();
    note.unreadable = Some("not UTF-8".into());
    note.text.clear();
    w.app.vault.as_mut().unwrap().notes.insert(jam, std::sync::Arc::new(note));
    assert!(w.shows("could not be read (not UTF-8)"), "{:?}", w.hl.text);
}

// spec: EXT-123
#[test]
fn ext_123_nothing_in_the_pane_writes_to_the_note() {
    let _now = pin();
    let mut w = pane_window("panenowrite", "uipaneseven", &[]);
    let jam = tree_path("jam.md");
    let file = w.vault_dir().join(&jam);
    let (bytes, mtime) = (std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().modified().unwrap());
    w.click("Paper jam");
    // every thing in the pane: the heading, the text, the task and the box before it, the person's part, a header label, the link
    for label in ["1. Ann Agent, 2026-11-10 10:00, mail", "error code 17", "check the cable", "call Max back", "Customer"] {
        let at = w.hl.text.iter().find(|(t, _)| t.contains(label)).map(|(_, p)| *p).unwrap_or_else(|| panic!("{label} is not drawn: {:?}", w.hl.text));
        // (the box of a task is left of its text; the other places have the tree there)
        let probes: &[f32] = if label == "check the cable" { &[10.0, -14.0] } else { &[10.0] };
        for dx in probes {
            w.hl.click(&mut w.app, at + Vec2::new(*dx, 6.0), PointerButton::Primary);
        }
    }
    w.hl.frames(&mut w.app, 3);
    assert_eq!(std::fs::read(&file).unwrap(), bytes, "the bytes of the note");
    assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), mtime, "and its time");
    assert_eq!(w.app.vault.as_ref().unwrap().notes[&jam].text.as_bytes(), bytes.as_slice(), "and the index's text");
}

// spec: EXT-123
#[test]
fn ext_123_a_remote_picture_in_a_ticket_is_not_loaded_under_the_default_setting() {
    let _now = pin();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = format!("Look: ![remote](http://127.0.0.1:{port}/p.png) and <img src=\"http://127.0.0.1:{port}/q.png\"> and [site](http://127.0.0.1:{port}/x)");
    let note = pane_note(9, "Hardware::Printers", "2026-11-13T12:00:00Z", ("open", "open"), "Remote picture", &article(1, "Ann Agent", &body), "");
    let mut w = pane_window("paneremote", "uipaneeight", &[(tree_path("remote.md"), note)]);
    w.click("Remote picture");
    w.hl.frames(&mut w.app, 10);
    std::thread::sleep(std::time::Duration::from_millis(150));
    w.hl.frames(&mut w.app, 3);
    assert!(w.shows("Look:"), "the text is shown: {:?}", w.hl.text);
    match listener.accept() {
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
        other => panic!("something connected to the remote address: {other:?}"),
    }
}

// spec: EXT-123
#[test]
fn ext_123_a_ticket_with_several_hundred_articles_is_parsed_once_laid_out_in_part_and_scrolls_to_its_end() {
    let _now = pin();
    const N: u32 = 400;
    let articles: String = (1..=N).map(|n| article(n, &format!("Person {n}"), &format!("Reply number {n}\n\nsecond line of {n}\n\nthird line of {n}"))).collect();
    let note = pane_note(9, "Hardware::Printers", "2026-11-14T12:00:00Z", ("open", "open"), "Long ticket", &articles, "the end of my notes\n");
    let mut w = pane_window("panelong", "uipanenine", &[(tree_path("long.md"), note)]);
    let key = w.key("ticket").to_string();
    w.click("Long ticket");
    let (parsed, drawn, total) = {
        let p = &w.app.addon_ui.panes[&key];
        (p.parsed, p.drawn, p.total)
    };
    assert_eq!((parsed, total), (1, N as usize + 1));
    assert!(drawn < 40, "only the parts near the visible part are laid out: {drawn} of {total}");
    assert!(w.shows("Reply number 1") && !w.shows("Reply number 300"), "{:?}", w.hl.text.iter().take(20).collect::<Vec<_>>());
    // scroll to the end with the wheel over the pane
    let pane = text_at(&w, "Reply number 1").unwrap();
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(pane + Vec2::new(40.0, 20.0))]);
    for _ in 0..30 {
        w.hl.frame(&mut w.app, vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -100_000.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }]);
    }
    w.hl.frames(&mut w.app, 6);
    assert!(w.shows("the end of my notes") || w.shows("Reply number 400"), "the end of the thread is reached: {:?}", w.hl.text.iter().take(20).collect::<Vec<_>>());
    assert!(w.app.addon_ui.panes[&key].drawn < 40);
    assert_eq!(w.app.addon_ui.panes[&key].parsed, 1, "scrolling reads nothing again");
    // a sync that changes the note keeps the place
    let changed = w.app.vault.as_ref().unwrap().notes[&tree_path("long.md")].text.replace("third line of 400", "third line of 400, changed");
    w.app.vault.as_mut().unwrap().set_note_text(&tree_path("long.md"), &changed);
    w.hl.frames(&mut w.app, 4);
    assert!(w.shows("the end of my notes") || w.shows("Reply number 400"), "the scroll position is kept: {:?}", w.hl.text.iter().take(20).collect::<Vec<_>>());
    // another item starts at its top, and so does this one when it is shown again
    w.click("Toner");
    assert!(w.shows("The toner is on its way."));
    w.click("Long ticket");
    assert!(w.shows("Reply number 1") && !w.shows("Reply number 400"), "a new item starts at the top: {:?}", w.hl.text.iter().take(20).collect::<Vec<_>>());
}

// spec: EXT-123
#[test]
fn ext_123_switching_the_vault_leaves_no_open_item_in_the_tabs() {
    let _now = pin();
    let mut w = pane_window("paneswitch", "uipaneten", &[]);
    w.click("Paper jam");
    assert!(w.app.tabbar.tabs.iter().any(|t| matches!(&t.view, View::Source(s) if s.state.get::<ViewRef>().is_some_and(|r| r.note.is_some()))));
    let other = test_dir::TestDir::new("addon-ui-paneswitch-other");
    std::fs::write(other.join("B.md"), "# B\n").unwrap();
    w.app.open_vault(&other);
    w.hl.frames(&mut w.app, 4);
    assert!(!w.app.tabbar.tabs.iter().any(|t| matches!(&t.view, View::Source(s) if s.state.get::<ViewRef>().is_some_and(|r| r.note.is_some()))), "the new vault starts without an open item");
}

// spec: EXT-123
#[test]
fn ext_123_a_family_without_a_view_is_unchanged() {
    let tail = format!("{TAIL}\n[note_layout]\nidentity_keys = [\"acc\", \"tid\"]\nowned_keys = [\"acc\", \"tid\"]\n");
    let note = "---\nacc: Work\ntid: 1\n---\n# Plain ticket\n";
    let mut w = W::with_notes("panenoview", "uipaneeleven", &tail, &[(tree_path("plain.md").to_str().unwrap(), note)]);
    w.app.cfg.addons.insert("uipaneeleven".into(), json!({"accounts": [{"id": "Work", "name": "Support", "folder": "Tickets"}]}));
    w.open_view("ticket");
    assert!(w.shows("Plain ticket") && !w.shows("Choose a ticket"), "{:?}", w.hl.text);
    w.click("Plain ticket");
    assert_eq!(w.active(), View::Note(tree_path("plain.md")), "a row of the list still opens the note");
}

/// A window with one more ticket, "Odd body", whose only article has this body.
fn odd_window(tag: &str, id: &'static str, body: &str) -> W {
    let note = pane_note(8, "Hardware::Printers", "2026-11-13T12:00:00Z", ("open", "open"), "Odd body", &article(1, "Ann Agent", body), "");
    let mut w = pane_window(tag, id, &[(tree_path("odd-body.md"), note)]);
    w.click("Odd body");
    w
}

/// Whether this text is painted in the last frame (no frame is run).
fn shows_text(w: &W, text: &str) -> bool {
    w.hl.text.iter().any(|(t, _)| t.contains(text))
}

// spec: EXT-123
#[test]
fn ext_123_an_article_that_starts_with_three_dashes_is_text_and_not_front_matter() {
    let _now = pin();
    let w = odd_window("panedashes", "uipanetwelve", "---\nkey: value\n---\nafter the dashes");
    assert!(shows_text(&w, "key: value") && shows_text(&w, "after the dashes"), "{:?}", w.hl.text);
    // no properties card: it would show "Properties" or the key as a row
    assert!(!shows_text(&w, "Properties"), "{:?}", w.hl.text);
}

// spec: EXT-123
#[test]
fn ext_123_a_folded_callout_opens_in_the_window_and_the_note_is_not_written() {
    let _now = pin();
    let mut w = odd_window("panecallout", "uipanethirteen", "> [!note]- Hidden title\n> secret callout text");
    let file = w.vault_dir().join(tree_path("odd-body.md"));
    let before = (std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().modified().unwrap());
    assert!(shows_text(&w, "Hidden title") && !shows_text(&w, "secret callout text"), "{:?}", w.hl.text);
    let at = text_at(&w, "Hidden title").unwrap();
    w.hl.click(&mut w.app, at + Vec2::new(10.0, 6.0), PointerButton::Primary);
    assert!(shows_text(&w, "secret callout text"), "a click opens it in the window: {:?}", w.hl.text);
    assert_eq!((std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().modified().unwrap()), before, "and writes nothing");
}

// spec: EXT-123
#[test]
fn ext_123_a_closed_details_block_opens_in_the_window_and_the_note_is_not_written() {
    let _now = pin();
    let mut w = odd_window("panedetails", "uipanefourteen", "<details>\n<summary>More</summary>\n\nhidden detail text\n\n</details>");
    let file = w.vault_dir().join(tree_path("odd-body.md"));
    let before = (std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().modified().unwrap());
    assert!(shows_text(&w, "More") && !shows_text(&w, "hidden detail text"), "{:?}", w.hl.text);
    let at = text_at(&w, "More").unwrap();
    w.hl.click(&mut w.app, at + Vec2::new(6.0, 6.0), PointerButton::Primary);
    assert!(shows_text(&w, "hidden detail text"), "{:?}", w.hl.text);
    assert_eq!((std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().modified().unwrap()), before);
}

// spec: TXT-007
#[test]
fn txt_007_a_drag_in_a_ticket_pane_copies_across_its_articles_and_select_all_takes_the_whole_item() {
    let _now = pin();
    let mut w = pane_window("paneselect", "uipaneselect", &[]);
    w.click("Paper jam");
    assert!(w.shows("Thanks, it works now."), "{:?}", w.hl.text);
    let start = |w: &W, part: &str| w.hl.text.iter().find(|(t, _)| t.contains(part)).unwrap_or_else(|| panic!("{part}: {:?}", w.hl.text)).1;
    let (from, to) = (start(&w, "error code 17") + Vec2::new(0.5, 6.0), start(&w, "Thanks, it works now.") + Vec2::new(120.0, 6.0));
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(from)], vec![button(from, true)], vec![Event::PointerMoved(from.lerp(to, 0.5))], vec![Event::PointerMoved(to)], vec![button(to, false)], vec![]] {
        w.hl.frame(&mut w.app, events);
    }
    let copy = |w: &mut W| {
        let mut out = w.hl.frame(&mut w.app, vec![Event::Copy]);
        out.platform_output.commands.extend(w.hl.frame(&mut w.app, vec![]).platform_output.commands);
        out.platform_output.commands.into_iter().find_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t) } else { None }).expect("something is copied")
    };
    let copied = copy(&mut w);
    assert!(copied.contains("error code 17") && copied.contains("Thanks, it"), "{copied:?}");
    assert!(!copied.contains("call Max back"), "only what was dragged over: {copied:?}");
    let at = start(&w, "error code 17") + Vec2::new(20.0, 6.0);
    w.hl.click(&mut w.app, at, PointerButton::Secondary);
    w.hl.frames(&mut w.app, 3);
    w.click("Select all");
    let all = copy(&mut w);
    for part in ["Paper jam", "error code 17", "Thanks, it works now.", "call Max back"] {
        assert!(all.contains(part), "{part}: {all:?}");
    }
}
