//! The section "Forges" of the sidebar drawn headless over the fake source (FRG-132).

use super::fake::*;
use super::state::ForgeState;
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
        h.extra.lock().unwrap().push(ForgeUpdate::Repos { page: 1, next_page: None, account: FORGEJO.into(), repos: vec![repo_with(issues, pulls)] });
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
    h.extra.lock().unwrap().push(ForgeUpdate::Repos { page: 1, next_page: None, account: FORGEJO.into(), repos: vec![repo_with(Some(3), None)] });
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
        h.extra.lock().unwrap().push(ForgeUpdate::Repos { page: 1, next_page: None, account: FORGEJO.into(), repos: vec![repo_with(Some(3), None)] });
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
        h.extra.lock().unwrap().push(ForgeUpdate::Repos { page: 1, next_page: None, account: FORGEJO.into(), repos: vec![repo_with(Some(3), Some(4))] });
        h.pane_frame(vec![]);
        h.pane_frame(vec![]);
        assert_eq!(asked(), if second_notice { 3 } else { 2 });
        h.extra.lock().unwrap().push(ForgeUpdate::Repos { page: 1, next_page: None, account: FORGEJO.into(), repos: vec![repo_with(Some(3), Some(5))] });
        h.pane_frame(vec![]);
        h.pane_frame(vec![]);
        assert_eq!(asked(), if second_notice { 3 } else { 2 }, "and then no more");
        assert_eq!(h.st.account(FORGEJO).unwrap().repo(MAIN_REPO).and_then(|r| r.open_pulls), Some(5), "the last answer is what is shown");
    }
}

fn commit_raw(ci: Ci, id: &str, updated: i64) -> super::index::Raw {
    let mut r = super::index_tests::raw(FORGEJO, MAIN_REPO, super::index::Thing::Commit, id, "A commit", "");
    r.item.ci = ci;
    r.item.updated = updated;
    r
}

fn snapshot_of(raws: &[super::index::Raw]) -> super::index::Snapshot {
    let account = super::index_tests::account(FORGEJO, "https://git.home.example.test", Kind::Forgejo, &[MAIN_REPO]);
    super::index::Snapshot::build(raws, &[account], 1)
}

// spec: FRG-233
#[test]
fn frg_233_the_red_dot_comes_from_the_newest_commit_of_the_index_and_clears_when_it_passed_again() {
    let failed = snapshot_of(&[commit_raw(Ci::Passed, "aaaaaaa", 100), commit_raw(Ci::Failed, "bbbbbbb", 200)]);
    let healed = snapshot_of(&[commit_raw(Ci::Passed, "aaaaaaa", 100), commit_raw(Ci::Passed, "bbbbbbb", 200)]);
    let old_failure = snapshot_of(&[commit_raw(Ci::Failed, "aaaaaaa", 100), commit_raw(Ci::Passed, "bbbbbbb", 200)]);
    let mut st = ForgeState::new();
    st.sync_accounts(&accounts());
    assert_eq!(st.ci_in(Some(&failed), FORGEJO, MAIN_REPO), Ci::Failed);
    assert_eq!(st.ci_in(Some(&healed), FORGEJO, MAIN_REPO), Ci::Passed, "the next sync says passed: the dot is gone");
    assert_eq!(st.ci_in(Some(&old_failure), FORGEJO, MAIN_REPO), Ci::Passed, "only the newest commit counts");
    // a repository the index has no commit of takes the state of its latest run, once asked
    st.ci.insert((FORGEJO.into(), "ada/docs".into()), Ci::Failed);
    assert_eq!((st.ci_in(Some(&failed), FORGEJO, "ada/docs"), st.ci_in(None, FORGEJO, "ada/docs")), (Ci::Failed, Ci::Failed));
    assert_eq!(st.ci_in(None, FORGEJO, MAIN_REPO), Ci::None);
    // a commit without a state (the sync could not read it, or the forge has none) is no failure: the runs say it, as for a repository that is not in the index
    let quiet = snapshot_of(&[commit_raw(Ci::None, "ccccccc", 300)]);
    assert_eq!((quiet.head_ci(FORGEJO, MAIN_REPO), st.ci_in(Some(&quiet), FORGEJO, MAIN_REPO)), (None, Ci::None));
    st.ci.insert((FORGEJO.into(), MAIN_REPO.into()), Ci::Failed);
    assert_eq!(st.ci_in(Some(&quiet), FORGEJO, MAIN_REPO), Ci::Failed);
    // of two commits of the same second the one with a state counts, in whatever order the index has them
    for raws in [[commit_raw(Ci::Failed, "aaaaaaa", 100), commit_raw(Ci::None, "bbbbbbb", 100)], [commit_raw(Ci::None, "bbbbbbb", 100), commit_raw(Ci::Failed, "aaaaaaa", 100)]] {
        assert_eq!(snapshot_of(&raws).head_ci(FORGEJO, &MAIN_REPO.to_uppercase()), Some(Ci::Failed));
    }
}

// spec: FRG-233
#[test]
fn frg_233_the_sidebar_asks_for_the_runs_of_a_followed_repository_only_when_its_newest_commit_is_not_in_the_index() {
    let mut st = ForgeState::new();
    let log: std::sync::Arc<std::sync::Mutex<Vec<ForgeCommand>>> = Default::default();
    st.set_source(Box::new(super::testkit::Silent { log: log.clone(), extra: Default::default() }));
    let indexed = snapshot_of(&[commit_raw(Ci::Passed, "aaaaaaa", 100)]);
    st.want_head_ci_in(Some(&indexed), FORGEJO, MAIN_REPO);
    assert!(log.lock().unwrap().is_empty(), "the index has its commit: no request");
    st.want_head_ci_in(Some(&indexed), FORGEJO, "ada/docs");
    st.want_head_ci_in(Some(&indexed), FORGEJO, "ada/docs");
    st.want_head_ci_in(None, FORGEJO, "ada/website");
    let asked: Vec<String> = log.lock().unwrap().iter().filter_map(|c| if let ForgeCommand::Runs { repo, .. } = c { Some(repo.clone()) } else { None }).collect();
    assert_eq!(asked, ["ada/docs", "ada/website"], "a repository the index has no commit of is asked once, as before");
}
