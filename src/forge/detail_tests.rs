//! The detail pane drawn headless over the fake source: the item, its CI chips, its body and comments, and the buttons (FRG-135, FRG-136, FRG-013, FRG-014).

use super::fake::*;
use super::testkit::H;
use super::view::Ask;
use super::*;
use eframe::egui;

/// The tab with the detail of `id` open, in a window tall enough to paint what is far down the pane.
fn open(kind: ItemKind, id: &str) -> H {
    let mut h = H::demo(kind);
    h.height = 4000.0;
    let r = h.r.clone().unwrap();
    h.st.ui_of(&r).sel = Some(id.into());
    h.settle("the detail", |h| h.rect("forge:open-browser").is_some());
    h.frame(vec![]);
    h
}

const URL_1: &str = "https://git.home.example.test/ada/shale/issues/1";

// spec: FRG-135
#[test]
fn frg_135_the_detail_shows_title_state_labels_people_milestone_and_the_body_in_markdown() {
    let h = open(ItemKind::Issue, "1");
    for shown in ["Milestone 0.9.0", "opened by bo 1 day ago", "The body of 1.", "a list item", "Steps", "open the list", "press j", "Comment 1 on 1.", "2 comments", "Open in browser", "Copy link", "Copy as Markdown link"] {
        assert!(h.has(shown), "{shown} is painted: {:?}", h.text);
    }
    assert!(h.has("addons") && h.has("search"), "the labels are chips");
    let h = open(ItemKind::Issue, "4");
    assert!(h.has("Assigned to ada"), "{:?}", h.text);
}

// spec: FRG-135
#[test]
fn frg_135_a_pull_request_has_one_ci_chip_per_check_in_words_and_its_branch() {
    let h = open(ItemKind::Pull, "103");
    for chip in ["build · ✓ passed", "lint · × failed", "env-tests · ● running"] {
        assert!(h.has(chip), "{chip}: {:?}", h.text);
    }
    assert!(h.has("Branch fix/topic-3") && h.has("● open"), "{:?}", h.text);
}

// spec: FRG-135, FRG-203
#[test]
fn frg_135_the_buttons_open_in_the_browser_copy_the_link_and_copy_a_markdown_link_and_follow_asks_for_the_note_only_after_a_click() {
    let mut h = open(ItemKind::Issue, "1");
    assert_eq!(h.click("forge:open-browser"), [Ask::OpenUrl(URL_1.into())], "the address passed check_url");
    h.click("forge:copy-link");
    assert_eq!(h.copied.as_deref(), Some(URL_1));
    h.click("forge:copy-md-link");
    // the fake's title of item 1 is TITLES[1 % 6]; the link is that of the open item (the address is URL_1 too)
    assert_eq!(h.copied.as_deref(), Some(format!("[ada/shale#1 Held writes survive a restart (1)]({URL_1})").as_str()));
    // FRG-203 reverses the decision that Follow stays hidden until the note is there: the button is drawn, it is off while no vault is open, and nothing is asked before a click
    assert!(h.rect("forge:follow").is_some() && h.has("Follow"), "{:?}", h.text);
    let follows = |h: &H| h.commands().iter().filter(|c| matches!(c, ForgeCommand::Follow { .. })).count();
    assert!(h.click("forge:follow").is_empty() && follows(&h) == 0, "no vault: the button is off and nothing is asked");
    h.st.follow.vault_open = true;
    h.frame(vec![]);
    assert_eq!(follows(&h), 0, "nothing is asked until the person clicks");
    h.click("forge:follow");
    let asked: Vec<ForgeCommand> = h.commands().into_iter().filter(|c| matches!(c, ForgeCommand::Follow { .. })).collect();
    assert!(matches!(asked.as_slice(), [ForgeCommand::Follow { key, update: false, .. }] if key.id == "1"), "{asked:?}");
    h.settle("the note on its way", |h| h.has("Note on its way"));
    h.click("forge:follow");
    assert_eq!(follows(&h), 1, "a button that waits for the note asks nothing more");
    assert!(h.st.messages.iter().any(|m| m.contains("is on its way into your vault")), "{:?}", h.st.messages);
}

// spec: FRG-135, FRG-203
#[test]
fn frg_203_an_item_that_has_its_note_in_the_vault_says_open_the_note_and_opens_it() {
    let mut h = open(ItemKind::Issue, "1");
    h.st.follow.vault_open = true;
    let r = h.r.clone().unwrap();
    h.st.follow.set_notes(std::collections::HashMap::from([((r.account.clone(), format!("{}#1", r.repo)), crate::forge::follow::FoundNote { path: std::path::PathBuf::from("Forges/1.md"), updated: None })]));
    h.frame(vec![]);
    assert!(h.has("Open the note") && !h.has("Follow"), "{:?}", h.text);
    assert_eq!(h.click("forge:follow"), [Ask::OpenNote(std::path::PathBuf::from("Forges/1.md"))]);
    assert!(h.commands().iter().all(|c| !matches!(c, ForgeCommand::Follow { .. })), "opening a note asks the forge for nothing");
}

// spec: FRG-136
#[test]
fn frg_136_comments_come_in_pages_and_more_comments_asks_for_the_next_one() {
    let mut h = open(ItemKind::Issue, TALKY);
    h.settle("the first page of comments", |h| h.has("Comment 30 on 7.") && h.rect("forge:more-comments").is_some());
    assert!(!h.has("Comment 31 on 7."), "35 comments: the first page has 30");
    assert!(h.has("35 comments"));
    h.click("forge:more-comments");
    h.settle("the second page", |h| h.has("Comment 35 on 7.") && h.rect("forge:more-comments").is_none());
    assert!(h.has("Comment 31 on 7.") && h.has("Comment 1 on 7."), "all 35 are shown after the second page: {:?}", h.text.len());
    let pages: Vec<u32> = h.commands().iter().filter_map(|c| if let ForgeCommand::Comments { page, .. } = c { Some(*page) } else { None }).collect();
    assert_eq!(pages, [2], "one request for the second page, not one per frame");
}

// spec: FRG-013, FRG-014
#[test]
fn frg_013_a_hostile_body_is_shown_as_text_and_nothing_in_it_reorders_the_pane_or_loads() {
    let h = open(ItemKind::Issue, HOSTILE);
    assert!(h.has_part("<script>alert(1)</script>"), "raw HTML is text: {:?}", h.text);
    assert!(h.has_part("<b>code stays text</b>"));
    assert!(h.has_part("Private note") && h.has_part("picture: tracking"), "a vault link is text and a picture is a link");
    assert!(h.has_part("Evilgnp.exe second line"), "the title lost its control and direction characters");
    let bad = |c: char| (c.is_control() && c != '\n') || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200B}'..='\u{200F}');
    assert!(h.text.iter().all(|t| !t.chars().any(bad)), "no painted text can reorder the pane: {:?}", h.text);
    assert_eq!(h.st.messages.len(), 0, "drawing opens nothing");
}

// spec: FRG-135
#[test]
fn frg_135_on_a_narrow_window_the_detail_takes_the_place_of_the_list_and_back_brings_it_again() {
    let mut h = H::demo(ItemKind::Issue);
    h.width = 600.0;
    h.loaded();
    let r = h.r.clone().unwrap();
    h.st.ui_of(&r).sel = Some("1".into());
    h.settle("the detail alone", |h| h.rect("forge:back").is_some() && h.rect("forge:open-browser").is_some());
    assert!(h.rect("forge:refresh").is_none() && h.rect_starting("forge:row:").is_none(), "no list beside the detail");
    h.click("forge:back");
    h.settle("the list", |h| h.rect("forge:refresh").is_some());
    assert_eq!(h.ui().sel, None);
}

// spec: FRG-135
#[test]
fn frg_135_the_close_button_of_the_split_closes_the_detail_and_a_missing_item_says_why() {
    let mut h = open(ItemKind::Issue, "1");
    h.click("forge:close");
    h.frame(vec![]);
    assert_eq!(h.ui().sel, None);
    assert!(h.rect("forge:open-browser").is_none());
    let r = h.r.clone().unwrap();
    h.st.ui_of(&r).sel = Some("9999".into());
    h.settle("the reason", |h| h.has("The forge did not answer: There is no such item."));
    let items = |h: &H| h.commands().iter().filter(|c| matches!(c, ForgeCommand::Item(_))).count();
    let sent = items(&h);
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(items(&h), sent, "a request that failed is not repeated by every frame");
    h.click("forge:retry");
    assert_eq!(items(&h), sent + 1, "Try again asks once more");
}

/// The tab with the detail of `id` open at the default width of the pane.
fn split(id: &str) -> H {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    let r = h.r.clone().unwrap();
    h.st.ui_of(&r).sel = Some(id.into());
    h.settle("the detail", |h| h.rect("forge:open-browser").is_some());
    h.frame(vec![]);
    h.frame(vec![]);
    h
}

/// How far inside the pane's edge the handle is grabbed: the pane edge then follows the pointer, so the width changes by the drag less this when the pane widens and plus this when it narrows.when widened and more when narrowed.
const GRAB: f32 = 2.0;

/// Drags the handle on the left edge of the pane by `dx`, in single frames as a hand does.
fn drag_handle(h: &mut H, dx: f32) {
    let pane = h.rect("forge:detail-pane").unwrap();
    let from = egui::pos2(pane.min.x + GRAB, pane.center().y);
    let b = |pressed| egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.frame(vec![egui::Event::PointerMoved(from)]);
    h.frame(vec![b(true)]);
    for step in 1..=4 {
        h.frame(vec![egui::Event::PointerMoved(from + egui::vec2(dx * step as f32 / 4.0, 0.0))]);
    }
    let end = egui::Event::PointerButton { pos: from + egui::vec2(dx, 0.0), button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE };
    h.frame(vec![end]);
    h.frame(vec![]);
}

// spec: FRG-135, FRG-013
#[test]
fn frg_135_a_body_with_long_bullets_quotes_paths_and_code_wraps_inside_the_pane_that_keeps_its_width_and_leaves_the_rest_to_the_list() {
    let plain = split("1");
    let plain_width = plain.rect("forge:detail-pane").unwrap().width();
    let h = split(WIDE);
    let (pane, content) = (h.rect("forge:detail-pane").unwrap(), h.rect("forge:detail-content").unwrap());
    assert!((pane.width() - plain_width).abs() < 1.0, "the pane keeps the width of every item: {} against {plain_width}", pane.width());
    assert!(pane.width() < h.width * 0.5, "not the range maximum: {}", pane.width());
    assert!(content.min.x >= pane.min.x - 0.5 && content.max.x <= pane.max.x + 0.5, "the content {content:?} stays inside the pane {pane:?}");
    for (name, rect) in h.st.rects.iter().filter(|r| r.0.starts_with("forge:row:")) {
        assert!(rect.max.x <= pane.min.x + 0.5, "{name} {rect:?} does not reach into the pane {pane:?}");
    }
    assert!(h.has_part("one long line of words"), "the body is drawn: {:?}", h.text);
}

// spec: FRG-135
#[test]
fn frg_135_the_handle_of_the_pane_moves_it_for_an_item_with_a_wide_body_like_for_one_with_a_plain_body() {
    for id in ["1", WIDE] {
        let mut h = split(id);
        let before = h.rect("forge:detail-pane").unwrap().width();
        drag_handle(&mut h, -120.0);
        let after = h.rect("forge:detail-pane").unwrap().width();
        assert!((after - (before + 120.0 - GRAB)).abs() < 1.0, "item {id}: dragging 120 px left widens the pane from {before} to {after}");
        let (pane, content) = (h.rect("forge:detail-pane").unwrap(), h.rect("forge:detail-content").unwrap());
        assert!(content.max.x <= pane.max.x + 0.5 && content.min.x >= pane.min.x - 0.5, "item {id}: {content:?} in {pane:?}");
        drag_handle(&mut h, 200.0);
        let narrower = h.rect("forge:detail-pane").unwrap().width();
        assert!((narrower - (after - 200.0 - GRAB)).abs() < 1.0, "item {id}: dragging right narrows it from {after} to {narrower}");
    }
}
