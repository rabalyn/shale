//! The snapshot of the forge index: what it keeps of what a forge sent, which addresses it believes, and how an address of a note finds an entry (FRG-206, FRG-212).

use super::index::*;
use super::{AccountEntry, Ci, Item, ItemKind, ItemState, Kind, Label};
use std::sync::{Mutex, MutexGuard};

const HOST: &str = "https://git.example.test";

/// The tests that touch the window's one snapshot, the views list or the style of the labels hold this, so that they do not meet in a process of threads.
pub(crate) fn global() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn account(id: &str, url: &str, kind: Kind, repos: &[&str]) -> AccountEntry {
    AccountEntry { id: id.into(), name: id.into(), url: url.into(), kind, repos: repos.iter().map(|r| r.to_string()).collect(), write: false }
}

/// An open issue or pull request (or a commit) of `repo` with the address `url`.
pub(crate) fn raw(account: &str, repo: &str, thing: Thing, id: &str, title: &str, url: &str) -> Raw {
    let item = Item {
        id: id.into(),
        title: title.into(),
        state: ItemState::Open,
        labels: vec![],
        author: "ada".into(),
        assignees: vec![],
        updated: 100,
        comments: 0,
        ci: Ci::None,
        url: url.into(),
        head: String::new(),
        sha: String::new(),
        duration_s: None,
    };
    Raw { account: account.into(), repo: repo.into(), thing, item }
}

fn gitea() -> AccountEntry {
    account("home", HOST, Kind::Forgejo, &["ada/shale"])
}

fn snapshot(raws: &[Raw]) -> Snapshot {
    Snapshot::build(raws, &[gitea()], 1)
}

fn issue(id: &str, url: &str) -> Raw {
    raw("home", "ada/shale", Thing::Issue, id, &format!("Issue {id}"), url)
}

// spec: FRG-212
#[test]
fn frg_212_an_address_on_the_origin_of_the_account_that_names_the_item_is_kept_and_any_other_is_dropped_with_the_entry_kept() {
    let good = format!("{HOST}/ada/shale/issues/1");
    let raws = vec![
        issue("1", &good),
        // another host: a forge cannot make Shale write a link to somewhere else
        issue("2", "https://evil.example.test/ada/shale/issues/2"),
        // the same host on another scheme
        issue("3", "http://git.example.test/ada/shale/issues/3"),
        // a user name before the host reads like the first host and goes to the second
        issue("4", "https://git.example.test@evil.example.test/ada/shale/issues/4"),
        // another repository, another number, no address at all, a scheme that is not web
        issue("5", &format!("{HOST}/someone/else/issues/5")),
        issue("6", &format!("{HOST}/ada/shale/issues/99")),
        issue("7", ""),
        issue("8", "javascript:alert(1)"),
        issue("9", &format!("{HOST}/ada/shale/issues/9 and more")),
    ];
    let snap = snapshot(&raws);
    assert_eq!(snap.len(), 9, "every item is kept for the search");
    let addresses: Vec<Option<&str>> = snap.entries().iter().map(|e| e.address.as_deref()).collect();
    assert_eq!(addresses[0], Some(good.as_str()));
    assert!(addresses[1..].iter().all(Option::is_none), "{addresses:?}");
    assert!(snap.find_address("https://evil.example.test/ada/shale/issues/2").is_none(), "nothing is found for a host that has no address in the snapshot");
}

// spec: FRG-206
#[test]
fn frg_206_addresses_are_compared_normalised_and_an_issue_address_finds_a_pull_request_that_shares_its_number() {
    let raws = vec![
        issue("12", &format!("{HOST}/ada/shale/issues/12")),
        raw("home", "ada/shale", Thing::Pull, "7", "A pull", &format!("{HOST}/ada/shale/pulls/7")),
        raw("home", "ada/shale", Thing::Repo, "", "ada/shale", &format!("{HOST}/ada/shale")),
    ];
    let snap = snapshot(&raws);
    let id = |url: &str| snap.find_address(url).map(|e| (e.thing, e.id.clone()));
    let issue_12 = Some((Thing::Issue, "12".to_string()));
    for same in [
        format!("{HOST}/ada/shale/issues/12"),
        format!("{HOST}/ada/shale/issues/12/"),
        "HTTPS://GIT.EXAMPLE.TEST/ada/shale/issues/12".to_string(),
        "https://git.example.test:443/ada/shale/issues/12".to_string(),
        format!("{HOST}/ada/shale/issues/12?tab=comments#issuecomment-5"),
        format!("{HOST}/Ada/Shale/issues/012"),
        format!("  {HOST}/ada/shale/issues/12  "),
    ] {
        assert_eq!(id(&same), issue_12, "{same}");
    }
    // a pull request that is opened below /issues/ is the pull request
    assert_eq!(id(&format!("{HOST}/ada/shale/issues/7")), Some((Thing::Pull, "7".into())));
    assert_eq!(id(&format!("{HOST}/ada/shale/pull/7")), Some((Thing::Pull, "7".into())));
    assert_eq!(id(&format!("{HOST}/ada/shale")), Some((Thing::Repo, String::new())));
    // what is another page, another number, another repository or no address of an item at all
    for other in [
        format!("{HOST}/ada/shale/issues/12/edit"),
        format!("{HOST}/ada/shale/issues/13"),
        format!("{HOST}/ada/other/issues/12"),
        format!("{HOST}/ada/shale/issues/x"),
        "mailto:ada@example.test".to_string(),
        "not an address".to_string(),
        String::new(),
    ] {
        assert_eq!(id(&other), None, "{other}");
    }
}

// spec: FRG-206
#[test]
fn frg_206_on_a_gitlab_the_dash_segment_is_dropped_and_issues_and_merge_requests_do_not_share_numbers() {
    let accounts = [account("lab", "https://gitlab.example.test", Kind::Gitlab, &["grp/sub/proj"])];
    let raws = vec![
        raw("lab", "grp/sub/proj", Thing::Issue, "5", "An issue", "https://gitlab.example.test/grp/sub/proj/-/issues/5"),
        raw("lab", "grp/sub/proj", Thing::Pull, "6", "A merge request", "https://gitlab.example.test/grp/sub/proj/-/merge_requests/6"),
    ];
    let snap = Snapshot::build(&raws, &accounts, 1);
    let found = |url: &str| snap.find_address(url).map(|e| e.id.clone());
    assert_eq!(found("https://gitlab.example.test/grp/sub/proj/-/issues/5"), Some("5".into()));
    assert_eq!(found("https://gitlab.example.test/grp/sub/proj/issues/5"), Some("5".into()), "with or without the dash");
    assert_eq!(found("https://gitlab.example.test/grp/sub/proj/-/merge_requests/6"), Some("6".into()));
    assert_eq!(found("https://gitlab.example.test/grp/sub/proj/-/issues/6"), None, "an issue 6 is not the merge request 6");
    assert_eq!(found("https://gitlab.example.test/grp/sub/proj/-/merge_requests/5"), None);
    let tags: Vec<String> = snap.entries().iter().map(|e| e.tag()).collect();
    assert_eq!(tags, ["proj#5", "proj!6"], "a merge request of a GitLab is !N");
}

// spec: FRG-206
#[test]
fn frg_206_a_commit_is_named_by_its_full_sha_or_by_a_prefix_that_only_one_commit_has() {
    let full = "abc1234def5678abc1234def5678abc1234def56";
    let other = "abc1299000000000000000000000000000000000";
    let raws =
        vec![raw("home", "ada/shale", Thing::Commit, full, "Fix the thing", &format!("{HOST}/ada/shale/commit/{full}")), raw("home", "ada/shale", Thing::Commit, other, "Fix another thing", &format!("{HOST}/ada/shale/commit/{other}"))];
    let snap = snapshot(&raws);
    let found = |sha: &str| snap.find_address(&format!("{HOST}/ada/shale/commit/{sha}")).map(|e| e.title.clone());
    assert_eq!(found(full), Some("Fix the thing".into()));
    assert_eq!(found("abc1234"), Some("Fix the thing".into()), "seven characters of one commit");
    assert_eq!(found("abc12"), None, "too short to be an address of a commit");
    assert_eq!(found("abc1"), None);
    let both = format!("{HOST}/ada/shale/commit/abc12");
    assert!(snap.find_address(&both).is_none());
    assert_eq!(snap.entries()[0].tag(), "shale@abc1234");
}

// spec: FRG-212
#[test]
fn frg_212_the_one_line_fields_lose_control_and_direction_characters_and_what_is_not_of_an_account_of_the_window_is_left_out() {
    let mut hostile = issue("1", &format!("{HOST}/ada/shale/issues/1"));
    hostile.item.title = "Fix\u{202e}evil\u{7} \u{200b}title\nline two".into();
    hostile.item.author = "ad\u{202e}a".into();
    hostile.item.labels = vec![Label { name: "bug\u{202e}".into(), colour: None }];
    let stranger = raw("gone", "ada/shale", Thing::Issue, "2", "Of a removed account", &format!("{HOST}/ada/shale/issues/2"));
    let snap = snapshot(&[hostile, stranger]);
    assert_eq!(snap.len(), 1, "an account that is not among the accounts of the window has no items");
    let e = &snap.entries()[0];
    for text in [&e.title, &e.author, &e.labels[0]] {
        assert!(!text.chars().any(|c| c.is_control() || matches!(c, '\u{202e}' | '\u{200b}')), "{text:?}");
    }
    assert!(e.title.starts_with("Fixevil") && !e.title.contains('\n'));
    // the same raws for no accounts at all: nothing
    assert!(Snapshot::build(&[issue("1", "")], &[], 2).is_empty());
}

// spec: FRG-212
#[test]
fn frg_212_the_followed_repositories_are_marked_and_the_snapshot_never_holds_more_than_its_cap() {
    let raws = vec![issue("1", ""), raw("home", "ada/other", Thing::Issue, "1", "Elsewhere", "")];
    let snap = snapshot(&raws);
    assert_eq!(snap.entries().iter().map(|e| e.own).collect::<Vec<_>>(), [true, false]);
    let many: Vec<Raw> = (0..MAX_ENTRIES + 5).map(|i| raw("home", "ada/shale", Thing::Issue, &(i + 1).to_string(), "x", "")).collect();
    assert_eq!(snapshot(&many).len(), MAX_ENTRIES);
}

// spec: FRG-212
#[test]
fn frg_212_the_window_holds_one_snapshot_that_is_cloned_by_arc_and_dropped_with_none() {
    let _g = global();
    install(None);
    assert!(current().is_none());
    let (a, b) = (next_number(), next_number());
    assert!(b > a, "the numbers only go up");
    install(Some(std::sync::Arc::new(Snapshot::build(&[issue("1", "")], &[gitea()], a))));
    let held = current().expect("a snapshot");
    assert_eq!((held.number, held.len()), (a, 1));
    install(None);
    assert!(current().is_none());
    assert_eq!(held.len(), 1, "a snapshot that was handed out stays what it was");
}

// spec: FRG-204
#[test]
fn frg_204_the_items_the_window_showed_are_listed_last_first_once_each_and_a_run_is_not_among_them() {
    let _g = global();
    let r = super::ForgeRef::new("home", "ada/shale", ItemKind::Issue);
    let before = views();
    // (the window asks for the detail it shows in every frame: the same item again is no new view)
    viewed(&r, "4");
    viewed(&r, "4");
    viewed(&r, "5");
    viewed(&super::ForgeRef::new("home", "ada/shale", ItemKind::Run), "9");
    assert!(views() > before, "a view moves the number the list of `[[g ` is made again for");
    let place = |id: &str| recently_viewed().iter().position(|v| v.account == "home" && v.repo == "ada/shale" && v.id == id);
    assert!(place("5") < place("4") && place("4").is_some(), "the last view is first");
    assert_eq!(recently_viewed().iter().filter(|v| v.account == "home" && v.id == "4").count(), 1, "once each");
    assert_eq!(place("9"), None, "a CI run is not an item of the index");
    viewed(&r, "4");
    assert!(place("4") < place("5"), "a view moves the item to the front");
    let snap = snapshot(&[issue("4", ""), issue("5", "")]);
    let four = recently_viewed().into_iter().find(|v| v.account == "home" && v.id == "4").unwrap();
    assert!(snap.entries()[0].is_viewed(&four) && !snap.entries()[1].is_viewed(&four));
    assert_eq!(target_of(&snap.entries()[0]), (r, "4".to_string()));
}

// spec: FRG-204, FRG-207
#[test]
fn frg_204_two_tabs_side_by_side_asking_for_their_details_in_every_frame_count_a_view_only_when_the_item_of_a_tab_changes() {
    let mut st = super::state::ForgeState::new();
    let a = super::ForgeRef::new("home", "ada/alpha", ItemKind::Issue);
    let b = super::ForgeRef::new("home", "ada/beta", ItemKind::Issue);
    let mut counted = 0;
    for _ in 0..20 {
        counted += usize::from(st.ui_of(&a).counts_view("1")) + usize::from(st.ui_of(&b).counts_view("2"));
    }
    assert_eq!(counted, 2, "A, B, A, B is two views, not forty: the list of `[[g ` is made again twice");
    // the tab of `a` shows another item: one more view
    for _ in 0..5 {
        counted += usize::from(st.ui_of(&a).counts_view("3")) + usize::from(st.ui_of(&b).counts_view("2"));
    }
    assert_eq!(counted, 3);
    // and `want_detail` is what asks: the number of views of the list moves only for the first ask of an item
    let before = views();
    let key = super::ItemKey { r: super::ForgeRef::new("home", "ada/gamma-1304", ItemKind::Issue), id: "9".into() };
    st.want_detail(&key);
    assert!(views() > before, "the first ask is a view");
    assert!(!st.ui_of(&key.r).counts_view("9"), "and the ask was remembered by the tab");
}
