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
