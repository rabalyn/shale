//! The commands of the forge views in the palette (FRG-138, source `forge`) in the whole window.

use super::tests::W;
use crate::forge::{fake, ForgeCommand, ForgeRef, ItemKind};
use eframe::egui::{Key, Modifiers};
use std::sync::{Arc, Mutex};

const NONE: Modifiers = Modifiers::NONE;

type Log = Arc<Mutex<Vec<ForgeCommand>>>;

fn forge_ids(w: &W) -> Vec<String> {
    let context = w.app.palette_context(w.hl.ctx());
    w.app.palette.items(&w.app.keymap, &context).into_iter().map(|i| i.id).filter(|i| i.starts_with("forge:")).collect()
}

/// The window with the made-up accounts and the fake source, as `--view forge` has them, and the commands the source is given.
fn with_accounts(w: &mut W) -> Log {
    w.app.forge.demo = true;
    w.app.forge.sync_accounts(&fake::accounts());
    let source = fake::FakeSource::new(w.app.forge.waker());
    let log = source.log.clone();
    w.app.forge.set_source(Box::new(source));
    log
}

fn run(w: &mut W, command: &str) {
    w.open_palette();
    w.type_text(command);
    w.press(Key::Enter, NONE);
}

fn lists_of(log: &Log, r: &ForgeRef) -> usize {
    log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::List(k) if k.r == *r)).count()
}

fn shown_list(w: &W) -> Option<ForgeRef> {
    w.app.tabbar.tabs.get(w.app.tabbar.active).and_then(|t| t.view.forge_list()).cloned()
}

// spec: FRG-138
#[test]
fn frg_138_the_forge_commands_are_listed_once_there_is_an_account_and_not_before() {
    let mut w = W::new("forge-listed");
    w.open_palette();
    w.press(Key::Escape, NONE);
    assert!(forge_ids(&w).is_empty(), "no account, no forge command: {:?}", forge_ids(&w));
    with_accounts(&mut w);
    w.open_palette();
    w.press(Key::Escape, NONE);
    assert_eq!(forge_ids(&w), ["forge:open_issue", "forge:open_repo", "forge:refresh"]);
    let context = w.app.palette_context(w.hl.ctx());
    let labels: Vec<String> = w.app.palette.items(&w.app.keymap, &context).into_iter().filter(|i| i.id.starts_with("forge:")).map(|i| i.label).collect();
    assert_eq!(labels, ["Forge: open issue…", "Forge: open repo…", "Forge: refresh"]);
}

// spec: FRG-138
#[test]
fn frg_138_open_issue_asks_the_repository_then_the_number_and_opens_the_issue_with_its_detail() {
    let mut w = W::new("forge-open-issue");
    with_accounts(&mut w);
    run(&mut w, "Forge: open issue");
    assert!(w.shows("Choose a repository") && w.shows("ada/shale (git.home.example.test)") && w.shows("ada/notes-app (github.com (ada))"), "the followed repositories of both accounts, each with its account: {:?}", w.hl.text);
    w.type_text("ada/shale");
    w.press(Key::Enter, NONE);
    assert!(w.shows("Number of the issue"), "the second step");
    assert!(shown_list(&w).is_none(), "nothing opens before the last answer");
    w.type_text("#12");
    w.press(Key::Enter, NONE);
    let r = ForgeRef::new(fake::FORGEJO, fake::MAIN_REPO, ItemKind::Issue);
    assert_eq!(shown_list(&w), Some(r.clone()), "the issues of the repository open in this tab");
    assert_eq!(w.app.forge.ui_of(&r).sel.as_deref(), Some("12"), "and the issue is selected, so its detail is asked for");
    assert!(!w.app.palette.is_open() && w.app.modal.is_none());
}

// spec: FRG-138
#[test]
fn frg_138_a_number_that_is_no_issue_number_opens_nothing_and_a_cancelled_flow_changes_nothing() {
    let mut w = W::new("forge-bad-number");
    with_accounts(&mut w);
    for typed in ["abc", "0", "", "12x"] {
        run(&mut w, "Forge: open issue");
        w.type_text("ada/shale");
        w.press(Key::Enter, NONE);
        w.type_text(typed);
        w.press(Key::Enter, NONE);
        assert!(shown_list(&w).is_none(), "{typed:?} opens nothing");
    }
    run(&mut w, "Forge: open issue");
    w.press(Key::Escape, NONE);
    assert!(shown_list(&w).is_none() && w.app.modal.is_none(), "Esc drops the flow");
}

// spec: FRG-138
#[test]
fn frg_138_open_repo_offers_the_followed_repositories_and_the_others_of_the_account_and_opens_its_issues() {
    let mut w = W::new("forge-open-repo");
    let log = with_accounts(&mut w);
    run(&mut w, "Forge: open repo");
    assert!(log.lock().unwrap().iter().any(|c| matches!(c, ForgeCommand::Repos { account, .. } if account == fake::FORGEJO)), "the repositories of the accounts are asked for when the box opens");
    assert!(w.shows("ada/docs (git.home.example.test)"), "a followed repository: {:?}", w.hl.text);
    w.type_text("website");
    w.hl.frames(&mut w.app, 2);
    assert!(w.shows("ada/website (git.home.example.test)"), "one that is only in the account's list, which the answer of the source filled in: {:?}", w.hl.text);
    w.press(Key::Enter, NONE);
    assert_eq!(shown_list(&w), Some(ForgeRef::new(fake::FORGEJO, "ada/website", ItemKind::Issue)));
}

// spec: FRG-138
#[test]
fn frg_138_refresh_asks_for_the_list_of_the_tab_again_and_says_so_when_there_is_none() {
    let mut w = W::new("forge-refresh");
    let log = with_accounts(&mut w);
    let r = ForgeRef::new(fake::FORGEJO, fake::MAIN_REPO, ItemKind::Issue);
    run(&mut w, "Forge: refresh");
    assert_eq!(lists_of(&log, &r), 0, "a note is shown: no list to ask for again");
    w.app.open_forge(r.clone(), false);
    w.hl.frames(&mut w.app, 4);
    let before = lists_of(&log, &r);
    assert!(before >= 1, "the tab asked for its list");
    run(&mut w, "Forge: refresh");
    assert_eq!(lists_of(&log, &r), before + 1, "refresh asks once more");
    assert!(w.app.modal.is_none());
}

// spec: FRG-138
#[test]
fn frg_138_the_answer_names_the_repository_that_was_shown_even_when_the_list_changes_while_the_box_is_open() {
    let mut w = W::new("forge-offer-kept");
    with_accounts(&mut w);
    run(&mut w, "Forge: open issue");
    assert!(w.shows("ada/docs (git.home.example.test)"));
    // the account's followed repositories change meanwhile: every index of the new list names another repository
    w.app.forge.accounts[0].entry.repos.insert(0, "ada/first".into());
    w.hl.frames(&mut w.app, 2);
    w.type_text("ada/docs");
    w.press(Key::Enter, NONE);
    assert!(w.shows("Number of the issue"));
    w.type_text("5");
    w.press(Key::Enter, NONE);
    assert_eq!(shown_list(&w), Some(ForgeRef::new(fake::FORGEJO, "ada/docs", ItemKind::Issue)), "the repository that was shown opens, not the one at its place in the new list");
    assert!(w.app.forge.offered.is_empty(), "what was offered goes with the flow");
}
