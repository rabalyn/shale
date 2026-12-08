//! The links panels beside the reading pane of a ticket view (EXT-126, #1115): a made-up source whose tickets name a person in `customer`,
//! which the pane's header does not show, so the name is on screen only where the panel draws it.

#![cfg(test)]

use crate::addon_ui::tests::{tree_path, TAIL, W};
use crate::addon_ui::view::ViewRef;
use crate::app::{RightPanel, View};
use serde_json::json;
use std::path::PathBuf;

fn tail() -> String {
    format!(
        "{TAIL}\n[note_layout]\nidentity_keys = [\"acc\", \"tid\"]\nowned_keys = [\"acc\", \"tid\", \"grp\", \"made\", \"st\", \"ty\", \"customer\"]\n\
         block_info = \"zammad-article\"\nperson_heading = \"## My notes\"\n\
         [note_layout.view]\ngroup_key = \"grp\"\ngroup_separator = \"::\"\ndate_key = \"made\"\nstate_key = \"st\"\nstate_type_key = \"ty\"\nheader_keys = [\"st\"]\n"
    )
}

fn ticket(tid: u32, who: &str, title: &str) -> String {
    format!("---\nacc: Work\ntid: {tid}\ngrp: Hardware::Printers\nmade: 2026-11-12T12:00:00Z\nst: open\nty: open\ncustomer: \"[[People/{who}|{who}]]\"\n---\n# {title}\n\nText.\n\n## Alpha\n\nfirst\n\n## Beta\n\nsecond\n")
}

fn window(tag: &str, id: &'static str) -> W {
    let people = |n: &str| (PathBuf::from("People").join(format!("{n}.md")), format!("# {n}\n"));
    let notes = [(tree_path("jam.md"), ticket(1, "Max Mustermann", "Paper jam")), (tree_path("toner.md"), ticket(2, "Bea Agent", "Toner")), people("Max Mustermann"), people("Bea Agent")];
    let mut w = W::with_notes(tag, id, &tail(), &notes.iter().map(|(p, t)| (p.to_str().unwrap(), t.as_str())).collect::<Vec<_>>());
    w.app.cfg.addons.insert(id.into(), json!({"accounts": [{"id": "Work", "name": "Support", "folder": "Tickets"}]}));
    w.app.cfg.show_right = true;
    w.app.side.layout.show_panel(RightPanel::Outgoing);
    w.open_view("ticket");
    w.click("Hardware");
    w.click("Printers");
    w
}

fn right_has(w: &W, text: &str) -> bool {
    let x = w.app.side.right_rect.expect("the right sidebar is drawn").min.x;
    w.hl.text.iter().any(|(t, p)| p.x >= x && t.contains(text))
}

fn shown_note(w: &W) -> Option<PathBuf> {
    match w.active() {
        View::Source(s) => s.state.get::<ViewRef>().and_then(|r| r.note.clone()),
        _ => None,
    }
}

// spec: EXT-126
#[test]
fn ext_126_the_outgoing_links_of_the_ticket_in_the_pane_are_shown_and_follow_the_chosen_ticket() {
    let mut w = window("panellinks", "uipanelone");
    assert!(w.shows("Open a note to see its links.") && w.app.panel_path().is_none(), "nothing chosen: the text as before: {:?}", w.hl.text);
    w.click("Paper jam");
    assert!(w.shows("Max Mustermann") && right_has(&w, "Max Mustermann"), "the contact of the ticket is in Outgoing: {:?}", w.hl.text);
    assert!(!w.shows("Open a note to see its links."));
    assert_eq!(w.app.panel_path(), Some(tree_path("jam.md")));
    assert_eq!(w.app.current_path(), None, "what changes a note still sees no note");
    // another ticket, other links
    w.click("Toner");
    assert!(right_has(&w, "Bea Agent") && !right_has(&w, "Max Mustermann"), "{:?}", w.hl.text);
    assert_eq!(w.app.current_path(), None);
    // a ticket that is not in the index any more is no note to show
    w.app.vault.as_mut().unwrap().notes.remove(&tree_path("toner.md"));
    assert_eq!(w.app.panel_path(), None);
}

// spec: EXT-126
#[test]
fn ext_126_a_click_on_a_contact_opens_it_and_back_returns_to_the_view_with_the_ticket() {
    let mut w = window("panelclick", "uipaneltwo");
    w.click("Toner");
    let toner = tree_path("toner.md");
    let x = w.app.side.right_rect.expect("the right sidebar is drawn").min.x;
    let at = w.hl.text.iter().find(|(t, p)| t == "Bea Agent" && p.x >= x).map(|(_, p)| *p).expect("the link is drawn in the panel");
    w.hl.click(&mut w.app, at + eframe::egui::Vec2::new(8.0, 6.0), eframe::egui::PointerButton::Primary);
    assert_eq!(w.active(), View::Note(PathBuf::from("People").join("Bea Agent.md")));
    w.app.go_back();
    w.hl.frames(&mut w.app, 3);
    assert_eq!(shown_note(&w), Some(toner), "the view with the same ticket");
    assert!(right_has(&w, "Bea Agent"), "and its links again: {:?}", w.hl.text);
}

/// The line and the first character of the heading `## Beta` of a ticket made by [`ticket`].
fn beta(w: &W, rel: &std::path::Path) -> (usize, usize) {
    let text = std::fs::read_to_string(w.vault_dir().join(rel)).unwrap();
    let at = text.find("## Beta").expect("the heading");
    (text[..at].matches('\n').count(), text[..at].chars().count())
}

fn right_at(w: &W, text: &str) -> eframe::egui::Pos2 {
    let x = w.app.side.right_rect.expect("the right sidebar is drawn").min.x;
    w.hl.text.iter().find(|(t, p)| t.contains(text) && p.x >= x).map(|(_, p)| *p).unwrap_or_else(|| panic!("{text:?} is not in the panel: {:?}", w.hl.text))
}

fn view_tab(w: &W) -> usize {
    w.app.tabbar.tabs.iter().position(|t| matches!(t.view, View::Source(_))).expect("the view's tab")
}

// spec: EXT-126
#[test]
fn ext_126_the_outline_of_the_ticket_in_the_pane_highlights_nothing_from_a_follow_of_the_tab_that_is_about_another_note() {
    let mut w = window("paneoutline", "uipanelthree");
    w.app.side.layout.show_panel(RightPanel::Outline);
    w.click("Paper jam");
    let (line, _) = beta(&w, &tree_path("jam.md"));
    // what the view's tab knew of a note it showed before: the line at the top, and a click on an entry that was never resolved
    let i = view_tab(&w);
    w.app.tabbar.tabs[i].follow.seen(&tree_path("jam.md"), Some(line), 0.0, 0.0);
    w.app.tabbar.tabs[i].follow.clicked(line, 0.0);
    w.hl.frames(&mut w.app, 4);
    assert!(right_has(&w, "Alpha") && right_has(&w, "Beta"), "the headings of the ticket are listed: {:?}", w.hl.text);
    assert_eq!(w.app.tabbar.tabs[i].follow.shown, None, "no entry is highlighted for a note the tab does not show");
}

// spec: EXT-126
#[test]
fn ext_126_a_click_on_a_heading_of_the_pane_ticket_opens_the_note_at_it_records_no_pick_and_waits_for_no_repaint() {
    let mut w = window("paneoutclick", "uipanelfour");
    let jam = tree_path("jam.md");
    w.app.side.layout.show_panel(RightPanel::Outline);
    w.click("Paper jam");
    // the note is open in a tab of its own too, so the click does not turn the view's tab into the note
    w.click("Open ticket as note");
    let i = view_tab(&w);
    w.app.tabbar.active = i;
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.app.current_path(), None);
    let at = right_at(&w, "Beta");
    w.hl.click(&mut w.app, at + eframe::egui::Vec2::new(6.0, 6.0), eframe::egui::PointerButton::Primary);
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.active(), View::Note(jam.clone()), "the click opens the note");
    let (_, chars) = beta(&w, &jam);
    let active = w.app.tabbar.active;
    assert_eq!(w.app.tabbar.tabs[active].place.cursor, Some((chars, chars)), "at its heading");
    let follow = &w.app.tabbar.tabs[i].follow;
    assert!(follow.settling(0.0).is_none(), "the view's tab waits for no scroll to come to rest, so nothing asks for a repaint every 50 ms");
    assert_eq!(follow.shown, None);
}
