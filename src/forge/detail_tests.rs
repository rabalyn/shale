//! The detail pane drawn headless over the fake source: the item, its CI chips, its body and comments, and the buttons (FRG-135, FRG-136, FRG-013, FRG-014).

use super::fake::*;
use super::testkit::{Silent, H};
use super::view::Ask;
use super::*;
use eframe::egui;
use std::sync::{Arc, Mutex};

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

fn open_split(id: &str) -> H {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    let r = h.r.clone().unwrap();
    h.st.ui_of(&r).sel = Some(id.into());
    h.settle("the detail", |h| h.rect("forge:detail-content").is_some());
    h.frame(vec![]);
    h
}

fn assert_split_layout(h: &H) -> egui::Rect {
    let pane = h.rect("forge:detail-pane").unwrap();
    let content = h.rect("forge:detail-content").unwrap();
    assert!(content.min.x >= pane.min.x - 0.5 && content.max.x <= pane.max.x + 0.5, "detail content {content:?} overflows {pane:?}");
    assert!(h.rect_starting("forge:row:").is_some());
    for (name, row) in h.st.rects.iter().filter(|(name, _)| name.starts_with("forge:row:")) {
        assert!(row.max.x <= pane.min.x + 0.5, "{name} {row:?} overlaps the detail pane {pane:?}");
    }
    pane
}

pub(super) fn drag_split(h: &mut H, dx: f32) {
    let pane = h.rect("forge:detail-pane").unwrap();
    let from = egui::pos2(pane.left() + 2.0, pane.center().y);
    let to = egui::pos2(pane.left() + dx, pane.center().y);
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    h.frame(vec![egui::Event::PointerMoved(from)]);
    h.frame(vec![button(from, true)]);
    for step in 1..=4 {
        h.frame(vec![egui::Event::PointerMoved(from.lerp(to, step as f32 / 4.0))]);
    }
    h.frame(vec![button(to, false)]);
    h.frame(vec![]);
}

// spec: FRG-013, FRG-135
#[test]
fn frg_135_a_wide_body_wraps_inside_the_split_pane() {
    let plain = open_split("1");
    let plain_width = assert_split_layout(&plain).width();
    let wide = open_split(WIDE);
    let wide_width = assert_split_layout(&wide).width();
    assert!((wide_width - plain_width).abs() <= 1.0, "wide body expanded the pane from {plain_width} to {wide_width}");
    assert!(wide_width < wide.width * 0.5, "expected the default width, got {wide_width}");
    assert!(wide.has_part("A long line of words"), "the wide body is drawn");
}

// spec: FRG-135
#[test]
fn frg_135_the_split_handle_resizes_plain_and_wide_bodies() {
    for id in ["1", WIDE] {
        let mut h = open_split(id);
        for dx in [-120.0, 200.0] {
            let before = assert_split_layout(&h);
            drag_split(&mut h, dx);
            let after = assert_split_layout(&h);
            assert!((after.left() - before.left() - dx).abs() <= 1.0, "item {id}: dragging by {dx} moved the divider from {} to {}", before.left(), after.left());
        }
    }
}

// spec: FRG-231, FRG-232
#[test]
fn frg_231_the_detail_of_a_run_says_what_started_it_the_branch_and_how_long_and_lists_its_jobs_and_one_that_is_going_on_is_asked_again_every_10_seconds() {
    let _held = crate::ui_test_support::HeldClock::new();
    let h = open(ItemKind::Run, "9002");
    assert!(h.has_part("schedule on main · 2m 55s"), "{:?}", h.text);
    for job in ["compile · ✓ passed", "test · ✓ passed"] {
        assert!(h.has(job), "{job}: {:?}", h.text);
    }
    let mut h = open(ItemKind::Run, "9001");
    assert!(h.has("test · ● running") && h.has_part("pull_request on main"), "{:?}", h.text);
    // (the line ends with the age after a ` · `: a duration would stand between the branch and the age)
    assert!(h.has("pull_request on main · 1 day ago"), "a run that is going on has no duration: {:?}", h.text);
    let items = |h: &H| h.commands().iter().filter(|c| matches!(c, ForgeCommand::Item(k) if k.id == "9001")).count();
    assert_eq!((items(&h), h.st.wake_in), (1, Some(crate::forge::ci::POLL_EVERY)), "asked once, and the window wakes when the next is due");
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(items(&h), 1, "frames in between ask nothing");
    crate::scheduler::advance(crate::forge::ci::POLL_EVERY);
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(items(&h), 2, "10 seconds after its answer it is asked again");
}

// spec: FRG-280
#[test]
fn frg_280_an_answer_that_is_too_big_is_said_so_with_the_browser_where_the_list_gave_the_address_and_no_try_again() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    let log: Arc<Mutex<Vec<ForgeCommand>>> = Arc::default();
    h.st.set_source(Box::new(Silent { log: log.clone(), extra: h.extra.clone() }));
    let r = h.r.clone().unwrap();
    for (id, url) in [("1", Some(URL_1)), ("9999", None)] {
        h.st.ui_of(&r).sel = Some(id.into());
        h.frame(vec![]);
        let key = ItemKey { r: r.clone(), id: id.into() };
        h.extra.lock().unwrap().push(ForgeUpdate::TooBig(Failed::Item(key)));
        h.frame(vec![]);
        h.frame(vec![]);
        assert!(h.has("The forge's answer is too big for Shale to show."), "{:?}", h.text);
        assert!(!h.has("The forge did not answer") && h.rect("forge:retry").is_none(), "{:?}", h.text);
        match url {
            Some(url) => assert_eq!(h.click("forge:open-browser"), [Ask::OpenUrl(url.into())]),
            None => assert!(h.rect("forge:open-browser").is_none(), "no address at hand"),
        }
    }
    assert_eq!(log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::Item(_))).count(), 2, "each item is asked once");
}

// spec: TXT-008
#[test]
fn txt_008_a_drag_in_the_forge_detail_selects_the_body_and_the_comments_and_ctrl_c_copies_them() {
    let mut h = open(ItemKind::Issue, "1");
    let at = |h: &H, shown: &str| h.painted.iter().find(|(t, _)| t.contains(shown)).unwrap_or_else(|| panic!("`{shown}`: {:?}", h.text)).1;
    let (from, to) = (at(&h, "The body of 1.").left_center() + egui::vec2(0.5, 0.0), at(&h, "Comment 1 on 1.").right_center() + egui::vec2(4.0, 0.0));
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    for events in [vec![egui::Event::PointerMoved(from)], vec![button(from, true)], vec![egui::Event::PointerMoved(from.lerp(to, 0.5))], vec![egui::Event::PointerMoved(to)], vec![button(to, false)], vec![], vec![egui::Event::Copy], vec![]]
    {
        h.frame(events);
    }
    let copied = h.copied.clone().expect("something is copied");
    for part in ["The body of 1.", "a list item", "Comment 1 on 1."] {
        assert!(copied.contains(part), "{part}: {copied:?}");
    }
    assert!(!copied.contains("**"), "no mark-up: {copied:?}");
}

// spec: TXT-005, TXT-008
#[test]
fn txt_008_select_all_takes_every_text_of_the_open_item_also_a_commits_message() {
    use crate::text_select::ui_tests::not_copied;
    let commit = commit_sha(1);
    for (kind, id, part) in [(ItemKind::Commit, commit.as_str(), "with a second paragraph."), (ItemKind::Issue, "1", "Comment 1 on 1."), (ItemKind::Pull, "103", "The body of 103.")] {
        let mut h = open(kind, id);
        let at = h.painted.iter().find(|(t, _)| t.contains("opened by") || t.contains(part)).expect("a text of the item").1.center();
        let button = |button, pressed| egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE };
        h.frame(vec![egui::Event::PointerMoved(at)]);
        h.frame(vec![button(egui::PointerButton::Secondary, true)]);
        h.frame(vec![button(egui::PointerButton::Secondary, false)]);
        h.frame(vec![]);
        let entry = h.painted.iter().find(|(t, _)| t == "Select all").expect("the menu").1.center();
        let press = |pressed| egui::Event::PointerButton { pos: entry, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(entry)], vec![press(true)], vec![press(false)], vec![], vec![], vec![egui::Event::Copy], vec![]] {
            h.frame(events);
        }
        let copied = h.copied.clone().expect("something is copied");
        assert!(copied.contains(part), "{part}: {copied:?}");
        let pane = h.rect("forge:detail-content").expect("the pane");
        // buttons and the badges of the item (state, labels, checks chips) are no text of it
        let drawn = ["Open in browser", "Copy link", "Copy as Markdown link", "addons", "search", "build · ✓ passed", "＋", "Follow", "Close", "Labels…", "👍 2", "❤ 1", "🚀 1", "review", "lint · × failed", "build · ✓ passed"];
        let missing = not_copied(&h.painted, pane, &copied, &drawn);
        assert!(missing.is_empty(), "{kind:?}: painted but not copied: {missing:?}\n{copied:?}");
    }
}

// spec: TXT-012
#[test]
fn txt_012_the_tab_key_does_not_stop_at_the_texts_of_the_forge_detail() {
    for (kind, id) in [(ItemKind::Issue, "1"), (ItemKind::Pull, "103")] {
        let mut h = open(kind, id);
        let ctx = h.ctx.clone();
        let stops = crate::text_select::ui_tests::tab_stops(&ctx, |events| {
            h.frame(events);
        });
        let pane = h.rect("forge:detail-content").expect("the pane");
        for shown in ["opened by", "updated"] {
            let text = h.painted.iter().find(|(t, r)| t.contains(shown) && pane.contains(r.center())).unwrap_or_else(|| panic!("`{shown}`: {:?}", h.text)).1;
            assert!(!stops.iter().any(|r| r.rect.contains(text.center())), "{kind:?}: the Tab key stops at the text `{shown}`");
        }
        let open_button = h.rect("forge:open-browser").expect("the button");
        assert!(stops.iter().any(|r| r.rect.intersects(open_button)), "{kind:?}: the buttons are stops");
    }
}

// spec: FRG-280
#[test]
fn frg_280_a_commit_says_how_many_files_it_changed_and_nothing_when_that_is_not_known() {
    // the break: in `detail::header` take out the `d.files` label
    let h = open(ItemKind::Commit, &commit_sha(1));
    assert!(h.has("3 files"), "{:?}", h.text);
    let h = open(ItemKind::Commit, &commit_sha(2));
    assert!(!h.text.iter().any(|t| t.ends_with(" files") || t.ends_with(" file")), "{:?}", h.text);
}
