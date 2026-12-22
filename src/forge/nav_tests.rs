//! The tree of the forge view drawn headless over the fake source (FRG-296 to FRG-301).

use super::fake::*;
use super::state::ForgeState;
use super::testkit::H;
use super::view::Ask;
use super::*;
use eframe::egui::Key;

const FAVOURITE: &str = "forge:tree:f/fk-forgejo/ada/shale";
const ACCOUNT: &str = "forge:tree:a/fk-forgejo";
const LISTED: &str = "forge:tree:r/fk-forgejo/ada/website";

/// The view with the favourites and both accounts, the answers of the fake source arrived.
fn view() -> H {
    let mut h = H::demo(ItemKind::Issue);
    h.r = None;
    h.settle("the favourites and their counts", |h| h.rect(FAVOURITE).is_some() && h.has("ada/notes-app"));
    h.frame(vec![]);
    h
}

fn top(h: &H, key: &str) -> f32 {
    h.rect(key).unwrap_or_else(|| panic!("no {key}: {:?}", h.st.rects)).min.y
}

fn repo(name: &str) -> Repo {
    Repo { full_name: name.into(), description: String::new(), open_issues: None, open_pulls: None }
}

fn page(h: &mut H, page: u32, names: &[&str], next_page: Option<u32>) {
    h.extra.lock().unwrap().push(ForgeUpdate::Repos { account: FORGEJO.into(), page, repos: names.iter().map(|n| repo(n)).collect(), next_page });
    h.frame(vec![]);
    h.frame(vec![]);
}

fn pages_asked(h: &H) -> Vec<u32> {
    h.commands().iter().filter_map(|c| if let ForgeCommand::Repos { account, page } = c { (account == FORGEJO).then_some(*page) } else { None }).collect()
}

/// The tree over a source that only answers what the test says, the account of the Forgejo opened.
fn opened() -> H {
    let (mut h, _log) = H::silent();
    h.r = None;
    h.frame(vec![]);
    h.frame(vec![]);
    h.click(ACCOUNT);
    h
}

// spec: FRG-296, FRG-295
#[test]
fn frg_296_the_view_is_the_tree_with_the_favourites_first_then_the_accounts() {
    let h = view();
    for shown in ["Favourites", "git.home.example.test (Forgejo)", "github.com (ada) (GitHub)", "ada/shale", "ada/docs", "ada/notes-app", "Choose a list in the tree."] {
        assert!(h.has(shown), "{shown}: {:?}", h.text);
    }
    assert!(top(&h, FAVOURITE) < top(&h, ACCOUNT), "the favourites are above the accounts");
    let search = h.rect("forge:search").unwrap();
    assert!(search.max.y <= h.rect(FAVOURITE).unwrap().min.y && search.max.x < 750.0, "the search field is on top of the tree, at the left: {search:?}");
    assert!(h.rect(LISTED).is_none(), "an account is closed until it is opened");
    assert!(!h.has_part("Code"), "there is no Code leaf: {:?}", h.text);
}

// spec: FRG-296
#[test]
fn frg_296_a_repository_opens_to_its_four_lists_and_a_click_on_one_asks_for_it() {
    let mut h = view();
    h.click(FAVOURITE);
    for leaf in ["Issues", "Pull requests", "Commits", "Actions"] {
        assert!(h.has(leaf), "{leaf}: {:?}", h.text);
    }
    assert!(h.has("35") && h.has("2"), "the counts of open issues and pull requests: {:?}", h.text);
    let asks = h.click(&format!("{FAVOURITE}/Pull"));
    assert_eq!(asks, [Ask::Open { r: ForgeRef::new(FORGEJO, MAIN_REPO, ItemKind::Pull), new_tab: false }]);
}

// spec: FRG-297
#[test]
fn frg_297_the_keys_walk_the_tree_and_enter_opens_and_the_star_key_toggles_the_chosen_repository() {
    let mut h = view();
    h.click(FAVOURITE);
    h.click(FAVOURITE);
    assert!(!h.has("Issues"), "a second click closes the repository again");
    assert_eq!(h.key(Key::ArrowRight), []);
    assert!(h.has("Issues"), "Right opens it: {:?}", h.text);
    h.key(Key::ArrowDown);
    let asks = h.key(Key::Enter);
    assert_eq!(asks, [Ask::Open { r: ForgeRef::new(FORGEJO, MAIN_REPO, ItemKind::Issue), new_tab: false }]);
    h.st.nav.star_key = true;
    let asks = h.frame(vec![]);
    assert_eq!(asks, [Ask::Favourite { account: FORGEJO.into(), repo: MAIN_REPO.into(), on: false }], "the key works on the row of a list too");
    h.key(Key::Home);
    h.st.nav.star_key = true;
    assert_eq!(h.frame(vec![]), [], "the group of the favourites is no repository");
}

// spec: FRG-298
#[test]
fn frg_298_the_star_of_a_row_is_filled_for_a_favourite_and_a_click_asks_for_the_other_state() {
    let mut h = view();
    let asks = h.click("forge:star:f/fk-forgejo/ada/shale");
    assert_eq!(asks, [Ask::Favourite { account: FORGEJO.into(), repo: MAIN_REPO.into(), on: false }]);
    assert!(h.rect(&format!("{FAVOURITE}/Issue")).is_none(), "a click on the star does not open the row");
    h.click(ACCOUNT);
    h.settle("the list of the account", |h| h.rect("forge:tree:o/fk-forgejo/ada").is_some());
    let asks = h.click("forge:star:r/fk-forgejo/ada/website");
    assert_eq!(asks, [Ask::Favourite { account: FORGEJO.into(), repo: "ada/website".into(), on: true }]);
}

// spec: FRG-298
#[test]
fn frg_298_a_favourite_that_is_gone_says_so_and_its_star_takes_it_off() {
    let mut h = view();
    h.extra.lock().unwrap().push(ForgeUpdate::Favourites { account: FORGEJO.into(), names: vec!["ada/docs".into()], repos: vec![], missing: vec![("ada/docs".into(), "Not Found".into())] });
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("ada/docs (not found)"), "{:?}", h.text);
    let gone = h.st.rects.iter().find(|r| r.0.starts_with("forge:star:") && r.0.contains("missing")).expect("the gone favourite has a star").0.clone();
    assert_eq!(h.click(&gone), [Ask::Favourite { account: FORGEJO.into(), repo: "ada/docs".into(), on: false }]);
}

// spec: FRG-299
#[test]
fn frg_299_an_account_is_read_when_it_is_opened_and_more_reads_the_next_page() {
    let (mut h, _log) = H::silent();
    h.r = None;
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert_eq!(pages_asked(&h), [] as [u32; 0], "no list is read before the account is opened");
    h.click(ACCOUNT);
    assert_eq!(pages_asked(&h), [1]);
    h.frame(vec![]);
    assert!(h.has("Loading…"), "{:?}", h.text);
    page(&mut h, 1, &["ada/one"], Some(2));
    assert!(h.has("More repositories…"), "{:?}", h.text);
    h.click(&format!("{ACCOUNT}/more"));
    h.frame(vec![]);
    assert_eq!(pages_asked(&h), [1, 2]);
}

// spec: FRG-299
#[test]
fn frg_299_an_account_that_cannot_be_read_says_why_and_retries_and_the_others_stay_usable() {
    for later_page in [false, true] {
        let mut h = opened();
        let failed = if later_page {
            page(&mut h, 1, &["ada/one"], Some(2));
            h.click(&format!("{ACCOUNT}/more"));
            2
        } else {
            1
        };
        h.extra.lock().unwrap().push(ForgeUpdate::Failed { what: Failed::Repos { account: FORGEJO.into(), page: failed }, why: "the forge cannot be reached".into() });
        h.frame(vec![]);
        h.frame(vec![]);
        assert!(h.has("Not read: the forge cannot be reached"), "{:?}", h.text);
        assert!(h.has("github.com (ada) (GitHub)") && h.rect(FAVOURITE).is_some(), "the others stay");
        assert_eq!(pages_asked(&h).iter().filter(|p| **p == failed).count(), 1, "nothing is asked again by itself");
        h.click(&format!("{ACCOUNT}/failed"));
        h.frame(vec![]);
        assert_eq!(pages_asked(&h).iter().filter(|p| **p == failed).count(), 2, "retry asks for the page that failed: {:?}", pages_asked(&h));
    }
}

// spec: FRG-295
#[test]
fn frg_295_nested_groups_are_branches_of_their_own() {
    let mut h = opened();
    page(&mut h, 1, &["group/sub/tool"], None);
    // (groups are open until the person closes them)
    let tool = "forge:tree:r/fk-forgejo/group/sub/tool";
    assert!(h.rect("forge:tree:o/fk-forgejo/group/sub").is_some() && h.rect(tool).is_some(), "{:?}", h.st.rects);
    h.click("forge:tree:o/fk-forgejo/group");
    assert!(h.rect("forge:tree:o/fk-forgejo/group/sub").is_none() && h.rect(tool).is_none(), "{:?}", h.st.rects);
}

// spec: FRG-300, EXT-122
#[test]
fn frg_300_the_folds_are_kept_in_the_state_of_the_vault_and_a_new_window_has_them() {
    let mut h = view();
    h.click(FAVOURITE);
    let folds = h.folds.clone();
    assert!(folds.get(super::nav::FOLDS_VIEW).is_some_and(|f| !f.is_empty()), "{folds:?}");
    let mut again = H::demo(ItemKind::Issue);
    again.r = None;
    again.folds = folds;
    again.settle("the open repository", |h| h.rect(&format!("{FAVOURITE}/Issue")).is_some());
}

// spec: FRG-296
#[test]
fn frg_296_the_words_beside_the_tree_keep_their_gaps() {
    let mut h = H::demo(ItemKind::Issue);
    h.settle("the list", |h| h.rect("forge:heading-account").is_some());
    let (heading, whose) = (h.rect("forge:heading").unwrap(), h.rect("forge:heading-account").unwrap());
    assert!(whose.min.x >= heading.max.x + 4.0, "{heading:?} {whose:?}");
}

// spec: FRG-296, FRG-133
#[test]
fn frg_296_the_footer_of_a_list_beside_the_tree_and_an_item_is_not_cut_off() {
    let mut h = H::demo(ItemKind::Issue);
    h.width = 1240.0;
    let r = h.r.clone().unwrap();
    h.st.ui_of(&r).sel = Some("1".into());
    h.settle("the list beside the item", |h| h.rect("forge:detail-pane").is_some() && h.rect_starting("forge:new").is_some());
    h.frame(vec![]);
    // the item's pane is dragged wider, which leaves the list too narrow for its footer in one line
    let grab = h.rect("forge:detail-pane").unwrap();
    super::detail_tests::drag_split(&mut h, -120.0);
    let edge = h.rect("forge:detail-pane").unwrap().min.x;
    assert!(edge < grab.left() - 80.0, "the pane was dragged: {edge} {grab:?}");
    for button in [h.rect("forge:refresh").unwrap(), h.rect_starting("forge:new").unwrap()] {
        assert!(button.max.x <= edge, "{button:?} {edge}");
    }
}

// spec: FRG-296
#[test]
fn frg_296_the_words_filter_the_names_say_what_is_not_read_and_the_button_searches_everything() {
    let mut h = view();
    h.type_into("forge:search", "docs");
    assert!(h.has("ada/docs") && !h.has("ada/shale") && !h.has("ada/notes-app"), "{:?}", h.text);
    assert!(h.has_part("Only the repositories read so far"), "{:?}", h.text);
    assert_eq!(h.click("forge:search-all"), [Ask::Search("docs".into())]);
}

// spec: FRG-296, EXT-123
#[test]
fn frg_296_a_narrow_window_shows_the_tree_or_the_list_with_a_way_back() {
    let mut h = view();
    h.width = 500.0;
    h.frame(vec![]);
    assert!(h.rect(FAVOURITE).is_some() && h.rect("forge:filter").is_none(), "without a list the tree alone");
    h.r = Some(ForgeRef::new(FORGEJO, MAIN_REPO, ItemKind::Issue));
    h.loaded();
    h.frame(vec![]);
    assert!(h.rect(FAVOURITE).is_none() && h.rect("forge:back-tree").is_some(), "the list alone: {:?}", h.st.rects);
    h.click("forge:back-tree");
    assert!(h.rect(FAVOURITE).is_some() && h.rect("forge:filter").is_none());
}

// spec: FRG-295
#[test]
fn frg_295_a_frame_without_a_change_makes_no_rows_and_asks_for_nothing_and_only_rows_in_view_are_laid_out() {
    let mut h = opened();
    let names: Vec<String> = (0..500).map(|n| format!("g/r{n:03}")).collect();
    page(&mut h, 1, &names.iter().map(String::as_str).collect::<Vec<_>>(), None);
    h.click("forge:tree:o/fk-forgejo/g");
    h.frame(vec![]);
    let before = (h.st.nav.rows_built, h.st.tree_builds(), h.commands().len());
    for _ in 0..5 {
        h.frame(vec![]);
    }
    assert_eq!((h.st.nav.rows_built, h.st.tree_builds(), h.commands().len()), before);
    assert!(h.st.nav.drawn > 0 && h.st.nav.drawn < 40, "of more than 500 rows {} were laid out", h.st.nav.drawn);
}

fn counted(name: &str, issues: Option<u32>, pulls: Option<u32>) -> Repo {
    Repo { open_issues: issues, open_pulls: pulls, ..repo(name) }
}

/// The answer for the favourites of the Forgejo, two frames to draw it.
fn favourites_arrive(h: &mut H, issues: Option<u32>, pulls: Option<u32>) {
    let names = vec![MAIN_REPO.to_string(), "ada/docs".into()];
    h.extra.lock().unwrap().push(ForgeUpdate::Favourites { account: FORGEJO.into(), repos: vec![counted(MAIN_REPO, issues, pulls), repo("ada/docs")], names, missing: vec![] });
    h.frame(vec![]);
    h.frame(vec![]);
}

// spec: FRG-132
#[test]
fn frg_132_a_count_that_is_not_known_is_not_drawn_and_a_zero_is() {
    let (mut h, _log) = H::silent();
    h.r = None;
    h.frame(vec![]);
    favourites_arrive(&mut h, None, None);
    h.click(FAVOURITE);
    let numbers = |h: &H| h.text.iter().filter(|t| t.parse::<u32>().is_ok()).cloned().collect::<Vec<String>>();
    for (issues, pulls, drawn) in [(None, None, vec![]), (Some(0), None, vec!["0"]), (None, Some(7), vec!["7"]), (Some(35), Some(0), vec!["35", "0"])] {
        favourites_arrive(&mut h, issues, pulls);
        assert_eq!(numbers(&h), drawn, "{issues:?} and {pulls:?} open: {:?}", h.text);
    }
}

// spec: FRG-132
#[test]
fn frg_132_when_the_source_says_the_repositories_changed_the_tree_asks_again_once_and_never_per_notice() {
    let (mut h, log) = H::silent();
    h.r = None;
    let asked = || log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::Favourites { account, .. } if account == FORGEJO)).count();
    let notice = |h: &mut H| {
        h.extra.lock().unwrap().push(ForgeUpdate::Changed { account: FORGEJO.into(), keys: vec![format!("{FORGEJO}//repos")] });
        h.frame(vec![]);
        h.frame(vec![]);
    };
    h.frame(vec![]);
    favourites_arrive(&mut h, Some(3), None);
    assert_eq!(asked(), 1, "answered, so not asked again by itself");
    notice(&mut h);
    assert_eq!(asked(), 2);
    notice(&mut h);
    assert_eq!(asked(), 2, "a request is on its way: no second one for the second notice");
    favourites_arrive(&mut h, Some(3), Some(4));
    assert_eq!(asked(), 3, "the answer may be older than the second notice: exactly one more request");
    favourites_arrive(&mut h, Some(3), Some(5));
    assert_eq!(asked(), 3, "and then no more");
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
fn frg_233_the_tree_asks_for_the_runs_of_a_followed_repository_only_when_its_newest_commit_is_not_in_the_index() {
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
