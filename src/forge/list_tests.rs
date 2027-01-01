//! The list view drawn headless over the fake source: rows, chips, the filter box, the keys, the footer and the keys on screen (FRG-133, FRG-134, FRG-137).

use super::fake::*;
use super::testkit::H;
use super::*;
use eframe::egui::{self, Event, Key, Modifiers};

fn key_down(key: Key) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

fn main_ref(kind: ItemKind) -> ForgeRef {
    ForgeRef::new(FORGEJO, MAIN_REPO, kind)
}

// spec: FRG-133
#[test]
fn frg_133_a_row_shows_the_state_as_icon_and_word_the_number_title_labels_author_age_comments_and_the_ci_chip() {
    let mut h = H::demo(ItemKind::Pull);
    h.loaded();
    h.click("forge:chip:all");
    h.settle("all five pull requests", |h| h.rect("forge:row:105").is_some());
    for shown in ["✓ merged", "○ draft", "● open", "✓ closed", "#101", "#105", "Pull request 1: fix the sidebar", "review", "bo", "2 hours ago", "1 comment"] {
        assert!(h.has(shown), "{shown} is painted: {:?}", h.text);
    }
    for chip in ["✓ passed", "○ pending", "● running", "○ skipped", "× failed"] {
        assert!(h.has(chip), "the CI chip {chip} says it in words: {:?}", h.text);
    }
}

// spec: FRG-133
#[test]
fn frg_133_the_chips_change_the_filter_and_go_back_to_the_first_page() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    h.click("forge:chip:closed");
    h.settle("the closed issues", |h| h.rect("forge:row:5").is_some());
    assert!(h.lists().iter().any(|k| k.filter.state == StateFilter::Closed && k.page == 1), "the closed chip asks for closed items: {:?}", h.lists());
    h.click("forge:chip:mine");
    h.click("forge:chip:assigned");
    let last = h.lists().last().cloned().unwrap();
    assert!(last.filter.mine && last.filter.assigned && last.filter.state == StateFilter::Closed, "the chips add up: {last:?}");
    h.click("forge:chip:all");
    assert_eq!(h.lists().last().unwrap().filter.state, StateFilter::All);
    // the review chip belongs to pull requests only
    assert!(h.rect("forge:chip:review").is_none());
    let mut pulls = H::demo(ItemKind::Pull);
    pulls.loaded();
    pulls.click("forge:chip:review");
    assert!(pulls.lists().last().unwrap().filter.review);
}

// spec: FRG-133
#[test]
fn frg_133_the_filter_box_filters_the_page_at_once_and_enter_asks_the_server() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    assert!(h.rect("forge:row:1").is_some());
    let asked = h.lists().len();
    h.click("forge:filter");
    h.frame(vec![Event::Text("sandbox".into())]);
    h.frame(vec![]);
    assert!(h.rect("forge:row:2").is_some() && h.rect("forge:row:1").is_none(), "the fuzzy filter leaves the matching rows at once");
    assert_eq!(h.lists().len(), asked, "typing asks nobody");
    h.frame(vec![key_down(Key::Enter)]);
    h.frame(vec![]);
    assert_eq!(h.lists().last().unwrap().filter.query, "sandbox", "Enter asks the server for the text");
    assert_eq!(h.ui().sel, None, "the Enter of the filter box did not open a row");
}

// spec: FRG-134
#[test]
fn frg_134_j_and_k_move_n_and_p_turn_the_page_and_enter_opens() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    h.key(Key::J);
    h.key(Key::J);
    h.key(Key::K);
    assert_eq!(h.ui().cursor, 1, "two down and one up");
    assert!(h.has("30 of 35") && h.has("updated 12 seconds ago"), "the footer counts and gives the age of the answer: {:?}", h.text);
    h.key(Key::N);
    assert_eq!(h.ui().page(), 2);
    h.settle("the second page", |h| h.rect("forge:row:43").is_some());
    assert!(h.has("5 of 35") && h.rect("forge:row:1").is_none());
    h.key(Key::P);
    h.settle("the first page again", |h| h.rect("forge:row:1").is_some());
    assert_eq!(h.ui().page(), 1);
    h.key(Key::J);
    h.key(Key::Enter);
    assert_eq!(h.ui().sel.as_deref(), Some("2"), "Enter opens the row of the cursor in the detail pane");
    h.settle("the detail", |h| h.rect("forge:open-browser").is_some());
}

// spec: FRG-134
#[test]
fn frg_134_the_footer_buttons_turn_the_page_and_refresh_asks_again_and_a_stale_answer_says_so() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    h.click("forge:next");
    assert_eq!(h.ui().page(), 2, "the next button turns the page");
    h.settle("page two", |h| h.rect("forge:row:43").is_some());
    h.click("forge:prev");
    h.settle("page one", |h| h.rect("forge:row:1").is_some());
    let key = ListKey { r: main_ref(ItemKind::Issue), filter: Filter::default(), page: 1 };
    let asked = h.lists().iter().filter(|k| **k == key).count();
    h.click("forge:refresh");
    h.frame(vec![]);
    assert_eq!(h.lists().iter().filter(|k| **k == key).count(), asked + 1, "refresh asks again, once");
    assert!(!h.has("stale, refreshing"));
    let data = h.st.lists[&key].clone();
    h.extra.lock().unwrap().push(ForgeUpdate::List { key, items: data.items, next_page: data.next_page, total: data.total, approximate: data.approximate, stale: true, fetched: data.fetched });
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("stale, refreshing"), "the hint says that the answer was stale: {:?}", h.text);
    assert!(h.rect("forge:row:1").is_some(), "the rows stay while it refreshes");
}

// spec: FRG-130, FRG-133
#[test]
fn frg_130_the_keys_on_screen_are_sent_when_they_change_by_scrolling_a_page_or_a_tab_and_only_then() {
    let mut h = H::demo(ItemKind::Issue);
    h.height = 300.0;
    h.loaded();
    h.frame(vec![]);
    h.frame(vec![]);
    let first = h.last_view().expect("the keys on screen were sent");
    let item = |id: &str| main_ref(ItemKind::Issue).item_key(id);
    assert!(first.contains(&main_ref(ItemKind::Issue).list_key()) && first.contains(&item("1")) && !first.contains(&item("19")), "{first:?}");
    let steady = h.views();
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.views(), steady, "nothing changed: nothing is sent");
    for _ in 0..15 {
        h.key(Key::J);
    }
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.ui().offset > 0.0, "the list scrolled to keep the cursor in view");
    let scrolled = h.last_view().unwrap();
    assert!(scrolled.contains(&item("19")) && !scrolled.contains(&item("1")), "scrolling changed the keys on screen: {scrolled:?}");
    assert!(h.views() > steady);
    // another tab: another list, other keys
    let before = h.views();
    h.r = Some(main_ref(ItemKind::Pull));
    h.loaded();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.views() > before && h.last_view().unwrap().contains(&main_ref(ItemKind::Pull).list_key()));
    // no forge tab drawn: the source is told that nothing is shown
    h.st.tick();
    h.st.tick();
    assert_eq!(h.last_view(), Some(vec![]), "a window that shows no forge tab says so once");
    let sent = h.views();
    h.st.tick();
    assert_eq!(h.views(), sent);
}

// spec: FRG-133, FRG-012
#[test]
fn frg_133_a_hostile_title_label_and_author_are_shown_safely_in_a_row() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    h.key(Key::N);
    h.settle("the page of the hostile issue", |h| h.rect(&format!("forge:row:{HOSTILE}")).is_some());
    assert!(h.has("Evilgnp.exe second line [[Private note]]"), "the title is one line without the control and direction characters: {:?}", h.text);
    assert!(h.has("urgent!") && h.has("adminx"));
    let bad = |c: char| c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200B}'..='\u{200F}');
    assert!(h.text.iter().all(|t| !t.chars().any(bad)), "no painted text of the row can reorder it: {:?}", h.text);
}

// spec: FRG-137
#[test]
fn frg_137_the_commits_view_shows_the_short_sha_subject_author_date_and_ci_chip_and_the_whole_message_in_the_detail() {
    let mut h = H::demo(ItemKind::Commit);
    h.loaded();
    for shown in ["0100000", "Refs #1: change number 1", "bo", "30 minutes ago", "× failed", "✓ passed"] {
        assert!(h.has(shown), "{shown}: {:?}", h.text);
    }
    assert!(h.rect("forge:chip:open").is_none(), "commits have no open and closed chips");
    let id = h.st.lists.values().next().unwrap().items[0].id.clone();
    h.click(&format!("forge:row:{id}"));
    h.settle("the message of the commit", |h| h.has_part("The whole message of the commit"));
    assert!(h.has_part("Refs #1: change number 1"));
}

fn branch_test_commit(id: &str) -> Item {
    Item {
        id: id.into(),
        title: format!("Commit {id}"),
        state: ItemState::Unknown,
        labels: vec![],
        author: "tester".into(),
        assignees: vec![],
        updated: 0,
        comments: 0,
        ci: Ci::None,
        url: String::new(),
        head: String::new(),
        sha: String::new(),
        duration_s: None,
    }
}

fn branch_test_page(key: ListKey, id: &str, next_page: Option<u32>) -> ForgeUpdate {
    ForgeUpdate::List { key, items: vec![branch_test_commit(id)], next_page, total: None, approximate: false, stale: false, fetched: 0 }
}

// spec: FRG-245
#[test]
fn frg_245_switching_branches_uses_page_one_and_keeps_late_lists_and_details_off_the_screen() {
    let (mut h, _) = H::silent();
    let r = main_ref(ItemKind::Commit);
    h.r = Some(r.clone());
    h.frame(vec![]);
    h.frame(vec![]);
    let default_page = ListKey { r: r.clone(), filter: Filter::default(), page: 1 };
    assert_eq!(h.lists().as_slice(), std::slice::from_ref(&default_page));
    assert!(h.has("Default branch"));
    let default_second_page = ListKey { page: 2, ..default_page.clone() };
    h.extra.lock().unwrap().extend([branch_test_page(default_page.clone(), "default-first", Some(2)), branch_test_page(default_second_page, "default-second", None)]);
    h.key(Key::N);
    h.click("forge:row:default-second");
    assert_eq!(h.ui().page(), 2);
    assert_eq!(h.ui().sel.as_deref(), Some("default-second"));
    assert!(h.rect("forge:close").is_some());

    let branches = |page| ForgeCommand::Branches { account: r.account.clone(), repo: r.repo.clone(), page };
    h.click("forge:branch");
    assert!(h.commands().contains(&branches(1)));
    h.extra.lock().unwrap().push(ForgeUpdate::Branches { account: r.account.clone(), repo: r.repo.clone(), page: 1, branches: vec!["main".into()], next_page: Some(2) });
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("forge:branch:more");
    assert!(h.commands().contains(&branches(2)));
    h.extra.lock().unwrap().push(ForgeUpdate::Failed { what: Failed::Branches { account: r.account.clone(), repo: r.repo.clone(), page: 2 }, why: "Temporarily unavailable".into() });
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.rect("forge:branch:name:main").is_some(), "already discovered branches remain selectable");
    h.click("forge:branch:retry");
    assert_eq!(h.commands().iter().filter(|cmd| **cmd == branches(2)).count(), 2);
    h.extra.lock().unwrap().push(ForgeUpdate::Branches { account: r.account.clone(), repo: r.repo.clone(), page: 2, branches: vec!["topic/fix-list".into()], next_page: None });
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("forge:branch:name:topic/fix-list");
    assert_eq!(h.ui().page(), 1);
    assert_eq!(h.ui().cursor, 0);
    assert_eq!(h.ui().sel, None);
    assert!(h.rect("forge:close").is_none());
    let topic = ListKey { r: r.clone(), filter: Filter { branch: Some("topic/fix-list".into()), ..Filter::default() }, page: 1 };
    assert_eq!(h.lists().last(), Some(&topic));

    let old_detail =
        Detail { item: branch_test_commit("default-second"), body: String::new(), body_truncated: false, created: 0, milestone: String::new(), message: "Old commit detail".into(), files: None, checks: vec![], reactions: vec![] };
    h.extra.lock().unwrap().extend([
        branch_test_page(default_page, "default-late", None),
        ForgeUpdate::Item { key: ItemKey { r, id: "default-second".into() }, detail: Box::new(old_detail), comments: vec![], next_page: None, stale: false, fetched: 0 },
        branch_test_page(topic, "topic-first", None),
    ]);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.rect("forge:row:topic-first").is_some());
    assert!(h.rect("forge:row:default-late").is_none());
    assert!(!h.has_part("Old commit detail"));

    h.click("forge:branch");
    h.click("forge:branch:default");
    assert_eq!(h.ui().filter.branch, None);
    assert_eq!(h.ui().page(), 1);
    assert!(h.rect("forge:row:default-late").is_some());
    assert!(h.rect("forge:row:topic-first").is_none());
}

/// Tab until the control `key` of the tab has the keyboard.
fn tab_to(h: &mut H, key: &str) {
    for _ in 0..80 {
        let focused = h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id)).map(|r| r.rect);
        if focused.is_some() && focused == h.rect(key) {
            return;
        }
        h.key(Key::Tab);
    }
    panic!("Tab does not reach {key}");
}

// spec: UX-004
#[test]
fn ux_004_the_branch_list_stays_open_for_load_more_and_closes_for_a_branch() {
    // the break: in `branch_picker` use `show_pointer`, or show it with egui's `show_ui`
    let (mut h, _) = H::silent();
    let r = main_ref(ItemKind::Commit);
    h.r = Some(r.clone());
    h.frame(vec![]);
    h.frame(vec![]);
    h.click("forge:branch");
    h.extra.lock().unwrap().push(ForgeUpdate::Branches { account: r.account.clone(), repo: r.repo.clone(), page: 1, branches: vec!["main".into()], next_page: Some(2) });
    h.frame(vec![]);
    h.frame(vec![]);
    let picker = |h: &H| egui::Popup::is_any_open(&h.ctx);
    tab_to(&mut h, "forge:branch:more");
    h.key(Key::Enter);
    assert!(h.commands().iter().any(|c| matches!(c, ForgeCommand::Branches { page: 2, .. })));
    assert!(picker(&h), "load more leaves the list open");
    tab_to(&mut h, "forge:branch:name:main");
    h.key(Key::Enter);
    h.frame(vec![]);
    assert!(!picker(&h));
    assert_eq!(h.ui().filter.branch.as_deref(), Some("main"));
    let focused = h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id)).map(|r| r.rect);
    assert_eq!(focused, h.rect("forge:branch"), "the button has the keyboard");
}

// spec: FRG-245
#[test]
fn frg_245_only_commits_show_a_branch_picker() {
    for kind in [ItemKind::Issue, ItemKind::Pull, ItemKind::Run] {
        let mut h = H::demo(kind);
        h.frame(vec![]);
        assert!(h.rect("forge:branch").is_none(), "{kind:?}");
        assert!(!h.commands().iter().any(|cmd| matches!(cmd, ForgeCommand::Branches { .. })));
    }
}

// spec: FRG-133
#[test]
fn frg_133_a_page_that_has_not_come_says_loading_a_failed_one_says_why_and_try_again_asks_again() {
    let (mut h, log) = H::silent();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("Loading…"));
    assert_eq!(log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::List(_))).count(), 1, "one request, not one per frame");
    let key = ListKey { r: main_ref(ItemKind::Issue), filter: Filter::default(), page: 1 };
    h.extra.lock().unwrap().push(ForgeUpdate::Failed { what: Failed::List(key), why: "The forge said:\u{202E} no.".into() });
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("The forge did not answer: The forge said: no."), "the reason is shown in words, cleaned: {:?}", h.text);
    h.click("forge:retry");
    assert_eq!(log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::List(_))).count(), 2, "try again asks again");
}

// spec: FRG-280
#[test]
fn frg_280_a_list_that_is_too_big_says_so_and_not_that_the_forge_did_not_answer() {
    let (mut h, _log) = H::silent();
    h.frame(vec![]);
    let key = ListKey { r: main_ref(ItemKind::Issue), filter: Filter::default(), page: 1 };
    h.extra.lock().unwrap().push(ForgeUpdate::TooBig(Failed::List(key)));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("The forge's answer is too big for Shale to show.") && !h.has("The forge did not answer"), "{:?}", h.text);
}

// spec: FRG-231
#[test]
fn frg_231_a_run_row_has_the_workflow_the_branch_the_event_the_state_and_how_long_it_took_and_a_running_one_has_no_duration() {
    let mut h = H::demo(ItemKind::Run);
    h.loaded();
    for shown in ["build", "unused-deps", "main", "push", "pull_request", "schedule", "× failed", "● running", "✓ passed", "35s", "2m 55s", "4m 05s"] {
        assert!(h.has(shown), "{shown}: {:?}", h.text);
    }
    assert!(!h.has("1m 45s"), "the run that is going on has no duration yet: {:?}", h.text);
    // the filter box of a list of runs asks for a branch: Enter sends what was typed
    h.click("forge:filter");
    h.frame(vec![Event::Text("feature".into())]);
    h.frame(vec![]);
    h.frame(vec![key_down(Key::Enter)]);
    h.frame(vec![]);
    assert_eq!(h.lists().last().unwrap().filter.query, "feature", "the text is the branch asked for");
}

// spec: FRG-230
#[test]
fn frg_230_the_row_of_a_pull_request_takes_its_state_from_the_runs_or_its_checks_and_a_row_with_none_has_no_chip_and_says_it_is_not_loaded() {
    let mut h = H::demo(ItemKind::Pull);
    // a list that says nothing of CI, a head for each pull request, and the page of runs naming one of the heads
    let key = ListKey { r: main_ref(ItemKind::Pull), filter: Filter::default(), page: 1 };
    let row = |n: u32, ci: Ci| Item { id: (100 + n).to_string(), title: format!("Pull {n}"), state: ItemState::Open, ci, sha: format!("{n:07x}"), updated: FETCHED, ..Item::default() };
    h.extra.lock().unwrap().push(ForgeUpdate::List { key, items: vec![row(1, Ci::None), row(2, Ci::None)], next_page: None, total: None, approximate: false, stale: false, fetched: FETCHED });
    h.extra.lock().unwrap().push(ForgeUpdate::Runs { account: FORGEJO.into(), repo: MAIN_REPO.into(), items: vec![Item { id: "9".into(), sha: "0000001".into(), ci: Ci::Failed, ..Item::default() }] });
    h.settle("the rows", |h| h.rect("forge:row:101").is_some() && h.has("× failed"));
    assert_eq!(h.text.iter().filter(|t| *t == "× failed").count(), 1, "the row of the failed run's commit has the chip, the other none: {:?}", h.text);
    // the other row is asked for its checks (the fake answers at once) after the runs came
    h.settle("the checks", |h| h.commands().iter().any(|c| matches!(c, ForgeCommand::Checks { sha, .. } if sha == "0000002")));
    assert!(!h.commands().iter().any(|c| matches!(c, ForgeCommand::Checks { sha, .. } if sha == "0000001")), "the row the runs know is not asked");
}

// spec: FRG-133, FRG-140
#[test]
fn frg_133_the_label_menu_has_a_switch_between_any_and_all_of_the_checked_labels_and_the_chip_title_names_the_join() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    assert_eq!(h.ui().filter.label_join, LabelJoin::Or, "the join is OR until it is switched");
    h.click("forge:chip:label");
    h.settle("the label menu", |h| h.rect("forge:label-join:or").is_some());
    assert!(h.has("Any of these") && h.has("All of these"), "the switch is in the menu: {:?}", h.text);
    h.click("forge:label:bug");
    // a click closes the menu: open it again for each step
    h.click("forge:chip:label");
    h.settle("the second check", |h| h.rect("forge:label:perf").is_some());
    h.click("forge:label:perf");
    assert!(h.has("Label: bug or perf ▾"), "two labels are named with the join: {:?}", h.text);
    assert_eq!(h.lists().last().unwrap().filter.labels, ["bug", "perf"]);
    h.click("forge:chip:label");
    h.settle("the switch", |h| h.rect("forge:label-join:and").is_some());
    h.click("forge:label-join:and");
    assert!(h.has("Label: bug and perf ▾"), "{:?}", h.text);
    let last = h.lists().last().cloned().unwrap();
    assert_eq!((last.filter.label_join, last.page), (LabelJoin::And, 1), "the join is part of the filter and goes back to the first page");
    assert_eq!(h.ui().filter.label_join, LabelJoin::And, "and it is kept with the list's filter");
}

// spec: FRG-141, FRG-142
#[test]
fn frg_141_an_approximate_list_says_the_count_is_not_exact() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    assert!(h.has_part("30 of 35") && !h.has_part("not exact"), "an exact list has its count: {:?}", h.text);
    let key = ListKey { r: main_ref(ItemKind::Issue), filter: Filter::default(), page: 1 };
    let data = h.st.lists[&key].clone();
    h.extra.lock().unwrap().push(ForgeUpdate::List { key, items: data.items, next_page: data.next_page, total: None, approximate: true, stale: false, fetched: data.fetched });
    h.settle("the note", |h| h.has_part("not exact"));
    assert!(h.has_part("30 shown"), "{:?}", h.text);
}

// spec: FRG-310
#[test]
fn frg_310_an_empty_page_with_more_after_it_says_so_and_can_be_turned() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    let key = ListKey { r: main_ref(ItemKind::Issue), filter: Filter::default(), page: 1 };
    let fetched = h.st.lists[&key].fetched;
    h.extra.lock().unwrap().push(ForgeUpdate::List { key, items: vec![], next_page: Some(2), total: None, approximate: true, stale: false, fetched });
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("Nothing on this page. The next page may have more.") && !h.has("Nothing here."), "{:?}", h.text);
    h.click("forge:next");
    assert_eq!(h.ui().page(), 2);
}

/// Two panes with the same list and an open item, drawn until it is all there.
fn two_panes() -> (H, test_dir::TestDir) {
    let (mut h, dir) = H::with_drafts(ItemKind::Issue);
    h.ctx.options_mut(|o| o.warn_on_id_clash = true);
    h.width = 2600.0;
    h.open_item("1");
    for _ in 0..6 {
        h.frame_two(0, vec![]);
    }
    (h, dir)
}

fn centre(rects: &[(String, eframe::egui::Rect)], key: &str) -> eframe::egui::Pos2 {
    rects.iter().rev().find(|r| r.0 == key).unwrap_or_else(|| panic!("no {key}: {rects:?}")).1.center()
}

fn click_at(at: eframe::egui::Pos2) -> Vec<Vec<Event>> {
    let button = |pressed| Event::PointerButton { pos: at, button: eframe::egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    vec![vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)], vec![]]
}

// spec: FRG-315
#[test]
fn frg_315_the_same_view_in_two_panes_uses_no_id_twice() {
    // the break: in `nav::search_id` leave `pane` out of the id. (Not in the id of a panel, such as "forge-footer": egui
    // joins it with the id of the panel's parent, so two panes never have the same one)
    let (mut h, _dir) = two_panes();
    let kept = h.frame_two(0, vec![]);
    assert!(kept.iter().all(|k| k.iter().any(|r| r.0 == "forge:comment:body")), "both panes draw the comment box: {kept:?}");
    assert!(!h.text.iter().any(|t| t.contains("use of")), "egui reports an id used twice: {:?}", h.text);
}

// spec: FRG-315
#[test]
fn frg_315_the_focus_in_one_pane_and_the_keys_of_the_list_stay_in_it() {
    // the break: give `filter_id` one id for all panes (leave `pane` out of it)
    let (mut h, _dir) = two_panes();
    let kept = h.frame_two(0, vec![]);
    for events in click_at(centre(&kept[1], "forge:filter")) {
        h.frame_two(1, events);
    }
    let focus = h.ctx.memory(|m| m.focused());
    assert_eq!(focus, Some(super::list::filter_id(1)));
    assert_ne!(focus, Some(super::list::filter_id(0)));
    // the break: read the keys of the list in every pane (no `st.place.focused` in forge/list.rs): the first pane takes the slash
    h.ctx.memory_mut(|m| m.surrender_focus(super::list::filter_id(1)));
    h.frame_two(1, vec![]);
    h.frame_two(1, vec![key_down(Key::Slash)]);
    h.frame_two(1, vec![]);
    assert_eq!(h.ctx.memory(|m| m.focused()), Some(super::list::filter_id(1)));
}
