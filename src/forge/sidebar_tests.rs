//! The section "Forges" of the sidebar drawn headless over the fake source (FRG-132).

use super::fake::*;
use super::testkit::H;
use super::*;
use eframe::egui::Event;

fn pane() -> H {
    let mut h = H::demo(ItemKind::Issue);
    h.settle_pane("the repositories and the runs", |h| h.has("35") && h.has("× failed"));
    h
}

impl H {
    fn settle_pane(&mut self, what: &str, done: impl Fn(&H) -> bool) {
        for _ in 0..40 {
            self.pane_frame(vec![]);
            if done(self) {
                return;
            }
        }
        panic!("never: {what}; painted: {:?}", self.text);
    }
}

// spec: FRG-132
#[test]
fn frg_132_the_section_lists_the_accounts_their_followed_repos_the_four_entries_and_the_counts() {
    let h = pane();
    for shown in ["▾ git.home.example.test (Forgejo)", "▾ github.com (ada) (GitHub)", "★ ada/shale", "★ ada/docs", "★ ada/notes-app", "Issues", "Pull requests", "Commits", "Actions"] {
        assert!(h.has(shown), "{shown}: {:?}", h.text);
    }
    assert!(h.has("35") && h.has("2"), "the counts of open issues and pull requests of ada/shale: {:?}", h.text);
}

// spec: FRG-132
#[test]
fn frg_132_a_failed_latest_run_shows_a_red_marker_with_words_and_a_dot_on_the_account() {
    let h = pane();
    assert_eq!(h.text.iter().filter(|t| *t == "× failed").count(), 1, "one repository's latest run failed, and it says so in words: {:?}", h.text);
    assert_eq!(h.text.iter().filter(|t| *t == "●").count(), 1, "the dot is on the account of that repository only");
}

// spec: FRG-132
#[test]
fn frg_132_a_click_on_an_entry_picks_its_list_and_the_account_header_opens_and_closes_it() {
    let mut h = pane();
    let out = h.pane_click(&format!("forgepane:pull:{MAIN_REPO}:{FORGEJO}"));
    let pick = out.pick.expect("a click on Pull requests picks the list");
    assert_eq!((pick.r, pick.new_tab), (ForgeRef::new(FORGEJO, MAIN_REPO, ItemKind::Pull), false));
    h.pane_click(&format!("forgepane:account:{FORGEJO}"));
    h.pane_frame(vec![]);
    assert!(!h.has("★ ada/shale") && h.has("★ ada/notes-app"), "the closed account hides its repositories: {:?}", h.text);
    h.pane_click(&format!("forgepane:account:{FORGEJO}"));
    h.pane_frame(vec![]);
    assert!(h.has("★ ada/shale"));
}

// spec: FRG-132
#[test]
fn frg_132_all_repos_opens_a_fuzzy_picker_over_the_account_and_a_click_shows_its_issues() {
    let mut h = pane();
    h.pane_click(&format!("forgepane:all-repos:{FORGEJO}"));
    h.pane_frame(vec![]);
    for repo in ["ada/shale", "ada/docs", "ada/website"] {
        assert!(h.pane_rect(&format!("forgepane:pick:{repo}")).is_some(), "{repo} is in the picker");
    }
    h.pane_click("forgepane:picker");
    h.pane_frame(vec![Event::Text("web".into())]);
    h.pane_frame(vec![]);
    assert!(h.pane_rect("forgepane:pick:ada/website").is_some() && h.pane_rect("forgepane:pick:ada/shale").is_none(), "the fuzzy filter leaves the repository that matches");
    let out = h.pane_click("forgepane:pick:ada/website");
    assert_eq!(out.pick.map(|p| p.r), Some(ForgeRef::new(FORGEJO, "ada/website", ItemKind::Issue)));
    h.pane_frame(vec![]);
    assert!(h.pane_rect("forgepane:picker").is_none(), "the picker closes after the pick");
}

fn repo_with(issues: Option<u32>, pulls: Option<u32>) -> Repo {
    Repo { full_name: MAIN_REPO.into(), description: String::new(), open_issues: issues, open_pulls: pulls }
}

// spec: FRG-132
#[test]
fn frg_132_a_count_that_is_not_known_is_not_drawn_and_a_zero_is() {
    let (mut h, _log) = H::silent();
    let numbers = |h: &H| h.text.iter().filter(|t| t.parse::<u32>().is_ok()).cloned().collect::<Vec<String>>();
    for (issues, pulls, drawn) in [(None, None, vec![]), (Some(0), None, vec!["0"]), (None, Some(7), vec!["7"]), (Some(35), Some(0), vec!["35", "0"])] {
        h.extra.lock().unwrap().push(ForgeUpdate::Repos { account: FORGEJO.into(), repos: vec![repo_with(issues, pulls)] });
        h.pane_frame(vec![]);
        h.pane_frame(vec![]);
        assert_eq!(numbers(&h), drawn, "{issues:?} and {pulls:?} open: {:?}", h.text);
    }
}

// spec: FRG-132
#[test]
fn frg_132_when_the_source_says_the_repositories_changed_the_sidebar_asks_for_them_again_and_for_that_account_only() {
    let (mut h, log) = H::silent();
    let asked = |account: &str| log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::Repos { account: a, .. } if a == account)).count();
    h.pane_frame(vec![]);
    assert_eq!((asked(FORGEJO), asked(GITHUB)), (1, 1), "each account's repositories are asked for once");
    h.extra.lock().unwrap().push(ForgeUpdate::Repos { account: FORGEJO.into(), repos: vec![repo_with(Some(3), None)] });
    h.pane_frame(vec![]);
    h.pane_frame(vec![]);
    assert_eq!(asked(FORGEJO), 1, "answered, so not asked again by itself");
    // the counts came to the helper later: it says so, for the list of repositories of one account
    h.extra.lock().unwrap().push(ForgeUpdate::Changed { account: FORGEJO.into(), keys: vec![format!("{GITHUB}//repos")] });
    h.pane_frame(vec![]);
    h.pane_frame(vec![]);
    assert_eq!((asked(FORGEJO), asked(GITHUB)), (1, 1), "a key of another account asks for nothing of this one");
    h.extra.lock().unwrap().push(ForgeUpdate::Changed { account: FORGEJO.into(), keys: vec![format!("{FORGEJO}//repos")] });
    h.pane_frame(vec![]);
    h.pane_frame(vec![]);
    assert_eq!(asked(FORGEJO), 2, "the repositories of the account are asked for again");
}

// spec: FRG-132
#[test]
fn frg_132_a_change_that_comes_while_the_repositories_are_on_their_way_asks_once_more_when_they_arrive_and_never_per_notice() {
    let own = format!("{FORGEJO}//repos");
    for second_notice in [true, false] {
        let (mut h, log) = H::silent();
        let asked = || log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::Repos { account, .. } if account == FORGEJO)).count();
        h.pane_frame(vec![]);
        h.extra.lock().unwrap().push(ForgeUpdate::Repos { account: FORGEJO.into(), repos: vec![repo_with(Some(3), None)] });
        h.pane_frame(vec![]);
        h.pane_frame(vec![]);
        assert_eq!(asked(), 1);
        // the first notice asks; the second comes before the answer and is only remembered
        h.extra.lock().unwrap().push(ForgeUpdate::Changed { account: FORGEJO.into(), keys: vec![own.clone()] });
        h.pane_frame(vec![]);
        h.pane_frame(vec![]);
        assert_eq!(asked(), 2);
        if second_notice {
            h.extra.lock().unwrap().push(ForgeUpdate::Changed { account: FORGEJO.into(), keys: vec![own.clone()] });
            h.pane_frame(vec![]);
            h.pane_frame(vec![]);
            assert_eq!(asked(), 2, "a request is on its way: no second one for the second notice");
        }
        // the answer arrives; it may be older than the second notice, so exactly one more request follows in that case
        h.extra.lock().unwrap().push(ForgeUpdate::Repos { account: FORGEJO.into(), repos: vec![repo_with(Some(3), Some(4))] });
        h.pane_frame(vec![]);
        h.pane_frame(vec![]);
        assert_eq!(asked(), if second_notice { 3 } else { 2 });
        h.extra.lock().unwrap().push(ForgeUpdate::Repos { account: FORGEJO.into(), repos: vec![repo_with(Some(3), Some(5))] });
        h.pane_frame(vec![]);
        h.pane_frame(vec![]);
        assert_eq!(asked(), if second_notice { 3 } else { 2 }, "and then no more");
        assert_eq!(h.st.account(FORGEJO).unwrap().repo(MAIN_REPO).and_then(|r| r.open_pulls), Some(5), "the last answer is what is shown");
    }
}
