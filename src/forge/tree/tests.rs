//! The forge tree (FRG-295, #1568).

use super::*;
use crate::forge::testkit::Silent;
use crate::forge::{AccountEntry, Failed, ForgeUpdate, Kind};
use crate::tree_kit::flat::{flatten, Vis};
use crate::tree_kit::folds::Folds;
use std::sync::{Arc, Mutex};

fn entry(id: &str, name: &str, repos: &[&str]) -> AccountEntry {
    AccountEntry { id: id.into(), name: name.into(), kind: Kind::Gitlab, repos: repos.iter().map(|r| (*r).to_string()).collect(), ..AccountEntry::default() }
}

fn repo(name: &str) -> Repo {
    Repo { full_name: name.into(), description: String::new(), open_issues: None, open_pulls: None }
}

fn state(entries: &[AccountEntry]) -> (ForgeState, Arc<Mutex<Vec<ForgeUpdate>>>) {
    let log: Arc<Mutex<Vec<ForgeCommand>>> = Default::default();
    let extra: Arc<Mutex<Vec<ForgeUpdate>>> = Default::default();
    let mut st = ForgeState::new();
    st.sync_accounts(entries);
    st.set_source(Box::new(Silent { log, extra: extra.clone() }));
    (st, extra)
}

fn arrive(st: &mut ForgeState, extra: &Mutex<Vec<ForgeUpdate>>, u: ForgeUpdate) {
    extra.lock().unwrap().push(u);
    st.tick();
}

/// A row in words, indented by its depth.
fn words(t: &Tree, row: &Vis) -> String {
    let text = match row.node {
        Child::Branch(b) => match &t.branches[b].kind {
            BranchKind::Favourites => "*".to_string(),
            BranchKind::Account { load, .. } => format!("{} {load:?}", t.branches[b].label),
            BranchKind::Owner { .. } => format!("{}/", t.branches[b].label),
            BranchKind::Repo { favourite, .. } => format!("{}{}", t.branches[b].label, if *favourite { " *" } else { "" }),
        },
        Child::Item(i) => match &t.leaves[i] {
            Leaf::Kind { kind, .. } => format!("{kind:?}"),
            Leaf::Missing { repo, why, .. } => format!("{repo}: {why}"),
            Leaf::Loading { .. } => "loading".to_string(),
            Leaf::Failed { why, .. } => format!("failed: {why}"),
            Leaf::More { .. } => "more".to_string(),
        },
    };
    format!("{}{text}", "  ".repeat(usize::from(row.depth)))
}

fn rows(t: &Tree, folds: &Folds) -> Vec<String> {
    flatten(t, &|b| folds.is_open(&t.branches[b])).iter().map(|r| words(t, r)).collect()
}

fn open(folds: &mut Folds, t: &Tree, label: &str) {
    let b = t.branches.iter().find(|b| b.label == label).unwrap();
    assert!(folds.set(b, true, t));
}

// spec: FRG-295
#[test]
fn frg_295_accounts_hold_nested_groups_and_repositories_with_their_leaves_by_name() {
    let (mut st, extra) = state(&[entry("a1", "Home", &[])]);
    st.want_favourites("a1");
    st.want_more_repos("a1");
    arrive(&mut st, &extra, ForgeUpdate::Repos { account: "a1".into(), page: 1, repos: ["zed/a", "Grp/sub/deep", "grp/top", "Grp/b"].map(repo).to_vec(), next_page: Some(2) });
    let t = st.tree().clone();
    let mut folds = Folds::default();
    assert_eq!(rows(&t, &folds), ["Home Loaded"], "an account starts closed, and without a favourite there is no group of them");
    open(&mut folds, &t, "Home");
    assert_eq!(rows(&t, &folds), ["Home Loaded", "  Grp/", "    sub/", "      deep", "    b", "  grp/", "    top", "  zed/", "    a", "  more"], "owners and groups start open, before the repositories of their level");
    open(&mut folds, &t, "a");
    assert_eq!(rows(&t, &folds)[9..], ["      Issue", "      Pull", "      Run", "      Commit", "  more"]);
}

// spec: FRG-295
#[test]
fn frg_295_favourites_come_first_by_full_name_and_a_gone_one_says_why() {
    let (mut st, extra) = state(&[entry("a1", "Home", &["o/z", "o/gone"]), entry("a2", "Work", &["b/b"])]);
    st.want_favourites("a1");
    st.want_favourites("a2");
    arrive(&mut st, &extra, ForgeUpdate::Favourites { account: "a1".into(), names: vec!["o/z".into(), "o/gone".into()], repos: vec![repo("o/z")], missing: vec![("o/gone".into(), "Not Found".into())] });
    let t = st.tree().clone();
    let got = rows(&t, &Folds::default());
    assert_eq!(got, ["*", "  b/b *", "  o/gone: Not Found", "  o/z *", "Home NotOpened", "Work NotOpened"], "a favourite is there before anything answered, and no page was read");
}

// spec: FRG-295
#[test]
fn frg_295_an_account_says_when_it_is_loading_failed_or_has_more() {
    let (mut st, extra) = state(&[entry("a1", "Home", &[])]);
    let last = |st: &mut ForgeState| {
        let t = st.tree().clone();
        let mut folds = Folds::default();
        open(&mut folds, &t, "Home");
        rows(&t, &folds)
    };
    assert_eq!(last(&mut st), ["Home NotOpened"]);
    st.want_more_repos("a1");
    assert_eq!(last(&mut st), ["Home Loading", "  loading"]);
    arrive(&mut st, &extra, ForgeUpdate::Failed { what: Failed::Repos { account: "a1".into(), page: 1 }, why: "unreachable".into() });
    assert_eq!(last(&mut st), ["Home Failed(\"unreachable\")", "  failed: unreachable"]);
    st.retry(ForgeCommand::Repos { account: "a1".into(), page: 1 });
    arrive(&mut st, &extra, ForgeUpdate::Repos { account: "a1".into(), page: 1, repos: vec![repo("o/a")], next_page: Some(2) });
    st.want_more_repos("a1");
    assert_eq!(last(&mut st).last().map(String::as_str), Some("  loading"), "the next page is on its way");
}

// spec: FRG-295
#[test]
fn frg_295_the_tree_is_made_once_until_what_it_is_made_of_changes() {
    let (mut st, extra) = state(&[entry("a1", "Home", &["o/a"])]);
    for _ in 0..5 {
        st.tree();
    }
    assert_eq!(st.tree_builds(), 1);
    st.sync_accounts(&[entry("a1", "Home", &["o/a"])]);
    st.tree();
    assert_eq!(st.tree_builds(), 1, "the same settings");
    st.want_favourites("a1");
    st.want_more_repos("a1");
    st.tree();
    arrive(&mut st, &extra, ForgeUpdate::Repos { account: "a1".into(), page: 1, repos: vec![repo("o/a")], next_page: None });
    st.tree();
    st.tree();
    assert_eq!(st.tree_builds(), 3, "asked, and answered");
}
