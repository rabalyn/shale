//! The detail pane drawn headless over the fake source: the item, its CI chips, its body and comments, and the buttons (FRG-135, FRG-136, FRG-013, FRG-014).

use super::fake::*;
use super::testkit::H;
use super::view::Ask;
use super::*;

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

// spec: FRG-135
#[test]
fn frg_135_the_buttons_open_in_the_browser_copy_the_link_and_copy_a_markdown_link_and_there_is_no_follow_yet() {
    let mut h = open(ItemKind::Issue, "1");
    assert_eq!(h.click("forge:open-browser"), [Ask::OpenUrl(URL_1.into())], "the address passed check_url");
    h.click("forge:copy-link");
    assert_eq!(h.copied.as_deref(), Some(URL_1));
    h.click("forge:copy-md-link");
    // the fake's title of item 1 is TITLES[1 % 6]; the link is that of the open item (the address is URL_1 too)
    assert_eq!(h.copied.as_deref(), Some(format!("[ada/shale#1 Held writes survive a restart (1)]({URL_1})").as_str()));
    // decision: Follow is hidden until #1336 delivers the note per item (FRG-203): no button, no toast
    assert!(h.rect("forge:follow").is_none() && !h.has("Follow"), "{:?}", h.text);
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
    assert!(h.has_part("Private note") && h.has_part("the image “tracking” from tracker.example.test"), "a vault link is text and a picture alone on its line is a box to click, as the setting for pictures from the web is off");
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
