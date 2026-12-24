//! Several words on Gitea (FRG-310), over the pretend forge: what is asked, what is compared, and that pages and counts stay honest.

use super::*;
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

// spec: FRG-310
#[test]
fn frg_310_forgejo_is_sent_the_text_as_typed() {
    let b = bench(Flavour::Forgejo17);
    serves(&b, &list_path(), vec![issue(1, "other", "")]);
    let listed = b.list_with(&filtered("tree view")).0;
    assert_eq!((listed.answer.items.len(), listed.answer.approximate), (1, false));
    assert!(b.fake.requests()[0].contains("&q=tree%20view&"), "{:?}", b.fake.requests());
}
