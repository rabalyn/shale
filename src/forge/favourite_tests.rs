//! The favourites in what the window holds (FRG-290, FRG-292, #1568), against a source that only records what it is asked.

use super::state::{Favourite, ForgeState};
use super::testkit::Silent;
use super::*;
use std::sync::{Arc, Mutex};

struct Rig {
    st: ForgeState,
    log: Arc<Mutex<Vec<ForgeCommand>>>,
    extra: Arc<Mutex<Vec<ForgeUpdate>>>,
}

fn entry(repos: &[&str]) -> AccountEntry {
    AccountEntry { id: "a1".into(), name: "Home".into(), kind: Kind::Forgejo, repos: repos.iter().map(|r| (*r).to_string()).collect(), ..AccountEntry::default() }
}

fn rig(repos: &[&str]) -> Rig {
    let log: Arc<Mutex<Vec<ForgeCommand>>> = Default::default();
    let extra: Arc<Mutex<Vec<ForgeUpdate>>> = Default::default();
    let mut st = ForgeState::new();
    st.sync_accounts(&[entry(repos)]);
    st.set_source(Box::new(Silent { log: log.clone(), extra: extra.clone() }));
    Rig { st, log, extra }
}

fn repo(name: &str) -> Repo {
    Repo { full_name: name.into(), description: String::new(), open_issues: None, open_pulls: None }
}

impl Rig {
    fn arrive(&mut self, u: ForgeUpdate) {
        self.extra.lock().unwrap().push(u);
        self.st.tick();
    }

    fn page(&mut self, page: u32, names: &[&str], next_page: Option<u32>) {
        self.arrive(ForgeUpdate::Repos { account: "a1".into(), page, repos: names.iter().map(|n| repo(n)).collect(), next_page });
    }

    fn held(&self) -> Vec<&str> {
        self.st.account("a1").unwrap().repos.iter().map(|r| r.full_name.as_str()).collect()
    }
}

// spec: FRG-290
#[test]
fn frg_290_the_favourites_are_the_stored_list_without_a_default_and_do_not_limit_the_list() {
    let mut none = rig(&[]);
    none.st.want_favourites("a1");
    none.st.want_more_repos("a1");
    assert_eq!(*none.log.lock().unwrap(), [ForgeCommand::Repos { account: "a1".into(), page: 1 }], "no name to ask for");
    none.page(1, &["o/a", "o/b", "o/c", "o/d", "o/e", "o/f", "o/g"], None);
    assert!(none.st.account("a1").unwrap().followed().is_empty(), "no first six are followed");

    let mut some = rig(&["o/B"]);
    some.page(1, &["o/a", "o/b"], None);
    let a = some.st.account("a1").unwrap();
    assert_eq!(a.followed(), ["o/B"]);
    assert!(a.is_favourite("o/b") && !a.is_favourite("o/a"), "without case");
    assert_eq!(some.held(), ["o/a", "o/b"], "the list is all of it");
}

// spec: FRG-292
#[test]
fn frg_292_the_favourites_are_asked_by_name_and_a_gone_one_is_missing_with_words() {
    let mut r = rig(&["o/a", "o/gone", "o/unlisted"]);
    r.st.want_favourites("a1");
    r.st.want_more_repos("a1");
    let asked = r.log.lock().unwrap().clone();
    let names: Vec<String> = vec!["o/a".into(), "o/gone".into(), "o/unlisted".into()];
    assert_eq!(asked, [ForgeCommand::Favourites { account: "a1".into(), names: names.clone() }, ForgeCommand::Repos { account: "a1".into(), page: 1 }]);
    r.arrive(ForgeUpdate::Favourites { account: "a1".into(), names, repos: vec![repo("o/A")], missing: vec![("o/gone".into(), "Not Found".into())] });
    let a = r.st.account("a1").unwrap();
    assert!(matches!(a.favourite("o/a"), Some(Favourite::Found(x)) if x.full_name == "o/A"));
    assert!(matches!(a.favourite("o/gone"), Some(Favourite::Missing(why)) if why == "Not Found"));
    assert!(matches!(a.favourite("o/unlisted"), Some(Favourite::Missing(why)) if !why.is_empty()), "an older add-on says nothing: it is said here");
    assert_eq!(a.repos.len(), 0, "they are apart from the pages");
}

// spec: FRG-292
#[test]
fn frg_292_more_favourites_than_one_request_takes_are_asked_in_several() {
    let names: Vec<String> = (0..31).map(|n| format!("o/r{n}")).collect();
    let mut r = rig(&names.iter().map(String::as_str).collect::<Vec<_>>());
    r.st.want_favourites("a1");
    let sizes: Vec<usize> = r.log.lock().unwrap().iter().filter_map(|c| if let ForgeCommand::Favourites { names, .. } = c { Some(names.len()) } else { None }).collect();
    assert_eq!(sizes, [30, 1]);
}

// spec: FRG-291
#[test]
fn frg_291_a_next_page_is_added_and_a_fresh_first_page_keeps_it() {
    let mut r = rig(&[]);
    r.st.want_favourites("a1");
    r.st.want_more_repos("a1");
    r.page(1, &["o/a", "o/b"], Some(2));
    r.st.want_more_repos("a1");
    assert_eq!(r.log.lock().unwrap().last(), Some(&ForgeCommand::Repos { account: "a1".into(), page: 2 }));
    r.page(2, &["o/b", "o/c"], None);
    assert_eq!(r.held(), ["o/a", "o/b", "o/c"], "one that both pages hold is there once");
    r.page(1, &["o/a", "o/b"], Some(2));
    assert_eq!(r.held(), ["o/a", "o/b", "o/c"], "a refresh of the first page keeps the later ones");
    r.page(1, &["o/0", "o/a"], Some(2));
    assert_eq!(r.held(), ["o/0", "o/a"], "unless the order changed: then they are read again");
}
