//! Several words on Gitea (FRG-310), over the pretend forge: what is asked, what is compared, and that pages and counts stay honest.

use super::*;
use crate::client::encode;
use crate::engine::{Config, Engine};
use crate::exec::Exec;
use crate::net::Net;
use serde_json::json;

const SEARCH: &str = "/repos/issues/search";

fn issue(n: u64, title: &str, body: &str) -> Value {
    json!({"number": n, "title": title, "body": body, "state": "open", "pull_request": null, "user": {"login": "labowner"}, "labels": [], "repository": {"full_name": REPO}})
}

fn filtered(query: &str) -> ForgeListParams {
    let mut p = params(ForgeItemKind::Issue, 1);
    p.filter.query = query.into();
    p
}

fn serves(b: &Bench, target: &str, items: Vec<Value>) {
    b.fake.server(|s| s.overrides.insert(target.to_string(), Value::Array(items).to_string()));
}

fn numbers(l: &Listed) -> Vec<String> {
    l.answer.items.iter().map(|i| i.id.clone()).collect()
}

fn search(b: &Bench, query: &str, page: u32) -> Listed {
    match Gitea.search(&b.cx(), &ForgeSearchParams { account: ACCOUNT.into(), query: query.into(), kind: None, page }, None).unwrap() {
        Fetch::Fresh { value, .. } => value,
        Fetch::NotModified => panic!("fresh"),
    }
}

fn list_path() -> String {
    format!("/repos/{REPO}/issues")
}

// spec: FRG-310
#[test]
fn frg_310_gitea_is_asked_the_longest_word_and_the_others_are_compared_with_the_hit() {
    let b = bench(Flavour::Gitea127);
    let mut labelled = issue(3, "gamma sidebar", "");
    labelled["labels"] = json!([{"name": "urgent"}]);
    let items = vec![issue(1, "Sidebar", "the Stra\u{df}e is wide"), issue(2, "sidebar", "nothing else"), labelled, issue(4, "sidebar", "")];
    serves(&b, &list_path(), items.clone());
    for (query, found) in [("sidebar strasse", ["1"].as_slice()), ("sidebar urgent", &["3"]), ("sidebar #4", &["4"]), ("sidebar labowner", &["1", "2", "3", "4"])] {
        let listed = b.list_with(&filtered(query)).0;
        assert_eq!(numbers(&listed), found, "{query}");
        assert_eq!((listed.answer.total, listed.answer.approximate), (None, true), "{query}");
    }
    assert!(b.fake.requests().iter().all(|r| r.contains("&q=sidebar&") || r.contains("&q=labowner&")), "{:?}", b.fake.requests());
    assert_eq!(b.fake.count(), 4, "one request each");
    // the order of the words does not matter
    assert_eq!(numbers(&b.list_with(&filtered("urgent sidebar")).0), ["3"]);
    // the global search, and the pull requests of a list
    serves(&b, SEARCH, items);
    let found = search(&b, "\"sidebar\" strasse", 1);
    assert_eq!(numbers(&found), ["1"]);
    assert_eq!((found.answer.total, found.answer.approximate), (None, true));
    assert!(b.fake.requests().last().unwrap().contains("?q=sidebar&"), "without the quote marks: {:?}", b.fake.requests());
    let mut pull = issue(7, "sidebar", "strasse");
    pull["pull_request"] = json!({"merged": false});
    serves(&b, &list_path(), vec![pull, issue(8, "sidebar", "other")]);
    let mut p = filtered("sidebar strasse");
    p.kind = ForgeItemKind::Pull;
    assert_eq!(numbers(&b.list_with(&p).0), ["7"]);
}

// spec: FRG-310
#[test]
fn frg_310_one_word_is_the_request_of_before_and_keeps_the_forges_count() {
    let b = bench(Flavour::Gitea127);
    serves(&b, &list_path(), vec![issue(1, "other", "")]);
    let listed = b.list_with(&filtered(" sidebar ")).0;
    assert_eq!((numbers(&listed), listed.answer.approximate), (vec!["1".to_string()], false));
    b.list_with(&filtered("\"side bar\""));
    let sent = b.fake.requests();
    assert!(sent[0].contains("&q=sidebar&") && sent[1].contains("&q=side%20bar&"), "{sent:?}");
}

// spec: FRG-310
#[test]
fn frg_310_a_hit_whose_text_is_not_in_the_answer_is_kept() {
    let b = bench(Flavour::Gitea127);
    let mut bare = issue(1, "sidebar", "");
    bare.as_object_mut().unwrap().remove("body");
    serves(&b, &list_path(), vec![bare, issue(2, "sidebar", "")]);
    assert_eq!(numbers(&b.list_with(&filtered("sidebar absent")).0), ["1"]);
}

// spec: FRG-310
#[test]
fn frg_310_an_emptied_page_still_leads_to_the_next_and_every_hit_comes_once() {
    let b = bench(Flavour::Gitea127);
    let page = |first: u64, body: &str| (first..first + 30).map(|n| issue(n, "sidebar", body)).collect::<Vec<_>>();
    let target = |n: u32| format!("{SEARCH}?q=sidebar&state=all&limit=30&page={n}");
    serves(&b, &target(1), page(1, "nothing"));
    serves(&b, &target(2), page(31, "needle"));
    serves(&b, &target(3), vec![issue(61, "sidebar", "needle")]);
    let mut found = Vec::new();
    let mut next = Some(1);
    for _ in 0..5 {
        let Some(n) = next else { break };
        let listed = search(&b, "sidebar needle", n);
        found.extend(numbers(&listed));
        next = listed.answer.next_page;
    }
    assert_eq!(next, None);
    assert_eq!(found, (31..=61).map(|n| n.to_string()).collect::<Vec<_>>());
    assert_eq!(b.fake.count(), 3);
}

fn forgejo() -> Bench {
    bench(Flavour::Forgejo17)
}

/// What the probe answers: a request that no override names by its whole target.
fn probe_answers(b: &Bench, hit: bool) {
    let hits = if hit { vec![issue(99, "x", "")] } else { vec![] };
    b.fake.server(|s| s.overrides.insert(list_path(), Value::Array(hits).to_string()));
}

/// The target of the list request for the searched text `q`.
fn listed_at(q: &str, page: u32) -> String {
    format!("{}?state=open&type=issues&sort=recentupdate&q={}&limit=30&page={page}", list_path(), encode(q))
}

fn sent_text(request: &str) -> String {
    let q = request.split("q=").nth(1).unwrap_or("").split('&').next().unwrap_or("");
    q.replace("%20", " ").replace("%22", "\"")
}

// spec: FRG-311
#[test]
fn frg_311_forgejo_is_sent_every_piece_with_the_longest_word_last() {
    for (typed, sent) in [
        ("sidebar a tree", "a tree sidebar"),
        ("\"a very long phrase\" tree view", "\"a very long phrase\" tree view"),
        ("view \"a very long phrase\" of", "\"a very long phrase\" of view"),
        ("tree view a", "tree a view"),
        ("\"red fox\" \"the longer phrase\"", "\"red fox\" \"the longer phrase\""),
        ("\"the longer phrase\" \"red fox\"", "\"red fox\" \"the longer phrase\""),
        (" sidebar ", "sidebar"),
        ("\"side bar\"", "\"side bar\""),
        ("fox fox", "fox fox"),
    ] {
        let b = forgejo();
        probe_answers(&b, false);
        b.list_with(&filtered(typed));
        assert_eq!(sent_text(&b.fake.requests()[0]), sent, "{typed}");
    }
}

// spec: FRG-311
#[test]
fn frg_311_no_probe_when_every_hit_holds_all_words_or_cannot_be_told() {
    let b = forgejo();
    let mut bare = issue(2, "tree", "");
    bare.as_object_mut().unwrap().remove("body");
    serves(&b, &listed_at("view sidebar", 1), vec![issue(1, "sidebar", "view"), bare]);
    let l = b.list_with(&filtered("view sidebar")).0;
    assert_eq!((numbers(&l), l.answer.approximate), (vec!["1".to_string(), "2".to_string()], false));
    assert_eq!(b.fake.count(), 1);
}

// spec: FRG-311
#[test]
fn frg_311_a_server_that_counts_only_the_last_word_is_found_once_and_its_other_hits_are_dropped() {
    let b = forgejo();
    probe_answers(&b, true);
    let page = |first: u64, body: &str| (first..first + 30).map(|n| issue(n, "sidebar", body)).collect::<Vec<_>>();
    serves(&b, &listed_at("tree sidebar", 1), page(1, "tree"));
    serves(&b, &listed_at("tree sidebar", 2), page(31, "nothing"));
    serves(&b, &listed_at("tree sidebar", 3), vec![issue(61, "sidebar", "tree"), issue(62, "sidebar", "")]);
    let page_of = |n: u32| {
        let mut p = filtered("tree sidebar");
        p.page = n;
        b.list_with(&p).0.answer
    };
    let first = page_of(1);
    assert_eq!((first.items.len(), first.approximate, b.fake.count()), (30, false, 1), "no hit lacks a word yet");
    let second = page_of(2);
    assert_eq!((second.items.len(), second.approximate, second.total, second.next_page), (0, true, None, Some(3)), "emptied, and the next page is offered");
    let third = page_of(3);
    assert_eq!((third.items.len(), third.approximate, third.next_page), (1, true, None));
    assert_eq!(b.fake.count(), 4, "three pages and one probe");
    // the probe: the same list, a new word of 24 letters that no forge holds, then the last word sent
    let sent = b.fake.requests();
    let probe = sent_text(&sent[2]);
    let (random, last) = probe.split_once(' ').unwrap();
    assert!(sent[2].contains("state=open&type=issues&sort=recentupdate&q=") && last == "sidebar" && random.len() == 24 && random.bytes().all(|c| c.is_ascii_lowercase()), "{sent:?}");
}

// spec: FRG-311
#[test]
fn frg_311_a_server_that_counts_all_words_keeps_every_hit_and_is_asked_once() {
    let b = forgejo();
    probe_answers(&b, false);
    serves(&b, &listed_at("tree sidebar", 1), vec![issue(1, "sidebar", "a comment holds the other")]);
    for _ in 0..3 {
        let l = b.list_with(&filtered("tree sidebar")).0;
        assert_eq!((numbers(&l), l.answer.approximate), (vec!["1".to_string()], false));
    }
    assert_eq!(b.fake.count(), 4, "three lists and one probe");
    let first = sent_text(&b.fake.requests()[1]);
    // another account server or "Check the account" finds out again, with another word
    b.client.readings.forget(ACCOUNT);
    b.list_with(&filtered("tree sidebar"));
    let again = sent_text(b.fake.requests().last().unwrap());
    assert!(again.ends_with(" sidebar") && again != first, "{first} {again}");
}

// spec: FRG-311
#[test]
fn frg_311_a_probe_without_an_answer_keeps_every_hit_and_the_next_search_asks_again() {
    let b = forgejo();
    serves(&b, &listed_at("tree sidebar", 1), vec![issue(1, "sidebar", "")]);
    b.fake.server(|s| s.overrides.insert(list_path(), "not json".into()));
    for _ in 0..2 {
        assert_eq!(numbers(&b.list_with(&filtered("tree sidebar")).0), ["1"]);
    }
    assert_eq!(b.fake.count(), 4, "two lists, two probes");
    probe_answers(&b, true);
    assert_eq!(numbers(&b.list_with(&filtered("tree sidebar")).0), Vec::<String>::new());
}

// spec: FRG-311
#[test]
fn frg_311_the_search_over_all_repositories_probes_with_its_own_filters() {
    let b = forgejo();
    serves(&b, &format!("{SEARCH}?q=tree%20sidebar&state=all&limit=30&page=2&type=pulls"), vec![issue(1, "sidebar", "")]);
    b.fake.server(|s| s.overrides.insert(SEARCH.into(), json!([issue(99, "x", "")]).to_string()));
    let p = ForgeSearchParams { account: ACCOUNT.into(), query: "sidebar tree".into(), kind: Some(ForgeItemKind::Pull), page: 2 };
    Gitea.search(&b.cx(), &p, None).unwrap();
    let sent = b.fake.requests();
    assert!(sent[0].contains("?q=tree%20sidebar&") && sent[1].ends_with("%20sidebar&state=all&limit=30&page=1&type=pulls"), "{sent:?}");
}

// spec: FRG-311
#[test]
fn frg_311_searches_at_the_same_time_share_one_probe() {
    let b = forgejo();
    probe_answers(&b, true);
    serves(&b, &listed_at("tree sidebar", 1), vec![issue(1, "sidebar", "")]);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| assert!(b.list_with(&filtered("tree sidebar")).0.answer.items.is_empty()));
        }
    });
    assert_eq!(b.fake.count(), 9, "eight lists and one probe");
}

// spec: FRG-311
#[test]
fn frg_311_check_the_account_and_a_changed_account_find_out_again() {
    let b = forgejo();
    probe_answers(&b, false);
    let engine = Engine::new(Config { clock: Arc::new(ManualClock::new(START_MS)), exec: Exec::manual(), limits: Default::default() });
    engine.set_account(account("forgejo"));
    let net: Arc<dyn Net> = b.fake.clone();
    // the probes sent after a search for `words`, which finds one hit that lacks the other word
    let probes = |words: &str, sent: &str| {
        serves(&b, &format!("{SEARCH}?q={}&state=all&limit=30&page=1", encode(sent)), vec![issue(1, "sidebar", "")]);
        b.fake.server(|s| s.overrides.insert(SEARCH.into(), "[]".into()));
        engine.search(&net, ForgeSearchParams { account: ACCOUNT.into(), query: words.into(), kind: None, page: 1 }).unwrap();
        b.fake.requests().iter().filter(|r| r.contains("/issues/search") && sent_text(r).len() > 24).count()
    };
    assert_eq!(probes("tree sidebar", "tree sidebar"), 1);
    assert_eq!(probes("view sidebar", "view sidebar"), 1, "kept");
    // favourites alone change nothing of the forge
    engine.set_account(AccountConfig { repos: vec![REPO.into()], ..account("forgejo") });
    assert_eq!(probes("bark sidebar", "bark sidebar"), 1, "kept");
    engine.check(&*net, ACCOUNT).unwrap();
    assert_eq!(probes("leaf sidebar", "leaf sidebar"), 2, "asked again after the check");
    engine.set_account(AccountConfig { write: true, ..account("forgejo") });
    assert_eq!(probes("root sidebar", "root sidebar"), 3, "asked again after a change of the account");
    engine.forget_account(ACCOUNT);
    engine.set_account(account("forgejo"));
    assert_eq!(probes("twig sidebar", "twig sidebar"), 4, "asked again after the account was removed");
}

// spec: FRG-311
#[test]
fn frg_311_a_list_whose_probe_failed_is_asked_again_in_full_when_stale() {
    let b = forgejo();
    let clock = ManualClock::new(START_MS);
    let engine = Engine::new(Config { clock: Arc::new(clock.clone()), exec: Exec::manual(), limits: Default::default() });
    engine.set_account(account("forgejo"));
    let net: Arc<dyn Net> = b.fake.clone();
    let timed = |n: u64, title: &str| {
        let mut hit = issue(n, title, "");
        hit["updated_at"] = json!(format!("2026-01-0{n}T00:00:00Z"));
        hit
    };
    serves(&b, &format!("{}?state=open&type=issues&sort=recentupdate&q=tree%20sidebar&limit=30&page=1", list_path()), vec![timed(2, "sidebar"), timed(1, "tree sidebar")]);
    b.fake.server(|s| s.overrides.insert(list_path(), "no list".into()));
    let listed = || {
        let answer = engine.list(&net, filtered("tree sidebar")).unwrap();
        answer.items.iter().map(|i| i.id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(listed(), ["2", "1"], "the probe failed: every hit");
    // the forge's data stays as it is; the probe answers now
    probe_answers(&b, true);
    clock.advance(Duration::from_millis(crate::req::LIST_TTL_MS + 1));
    listed();
    engine.exec().run_pending();
    assert_eq!(listed(), ["1"]);
}
