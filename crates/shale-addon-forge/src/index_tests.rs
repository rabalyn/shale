//! The items and the token of the host's index (FRG-200, FRG-201): counted work and no clock; the pretend forge is in `sync_tests.rs`.

use super::*;
use crate::clock::parse_rfc3339;
use serde_json::json;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::Changes;

fn forge_item(v: Value) -> ForgeItem {
    serde_json::from_value(v).expect("a forge item")
}

fn issue() -> ForgeItem {
    forge_item(json!({
        "account": "gh", "repo": "o/n", "kind": "issue", "id": "1062", "title": "Add-on search", "state": "open",
        "labels": [{"name": "bug", "colour": "ff0000"}, {"name": "ui"}],
        "author": {"login": "ann"}, "assignees": [{"login": "bob"}],
        "updated": "2026-12-14T15:40:17Z", "url": "https://github.com/o/n/issues/1062"
    }))
}

// spec: FRG-200
#[test]
fn frg_200_an_issue_is_an_item_with_the_envelope_the_search_needs_and_its_forge_item_as_payload() {
    let i = item_of(ForgeKind::Github, &issue()).unwrap();
    assert_eq!((i.id.as_str(), i.collection.as_str(), &i.family), ("issue/1062", "o/n", &Family::Generic));
    let e = &i.envelope;
    assert_eq!(e.title, "o/n#1062 Add-on search");
    assert_eq!(e.authors, [Person { name: Some("ann".into()), address: None }]);
    assert_eq!(e.participants, [Person { name: Some("bob".into()), address: None }]);
    assert_eq!(e.tags, ["bug", "ui"]);
    assert_eq!(e.times.updated, Some(i64::try_from(parse_rfc3339("2026-12-14T15:40:17Z").unwrap()).unwrap()));
    assert!(e.snippet.is_empty() && i.body.is_none() && i.attachments.is_empty());
    let Some(Payload::Other(v)) = &i.payload else { panic!("a payload of the generic family") };
    assert_eq!((v["id"].as_str(), v["repo"].as_str(), v["kind"].as_str()), (Some("1062"), Some("o/n"), Some("issue")));
    assert!(v.get("body").is_none() && v.get("body_markdown").is_none() && v.get("comments").is_none(), "no body and no comment in the index: {v}");
    let back: ForgeItem = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(back, issue(), "a reader gets the item back, and runs its own check");
    // the batch that carries it passes the protocol's own check
    Changes { account: "gh".into(), collection: "o/n".into(), upserts: vec![i], ..Changes::default() }.validate().unwrap();
}

// spec: FRG-200
#[test]
fn frg_200_pulls_commits_and_the_repository_have_their_ids_and_titles_and_gitlab_calls_a_pull_a_merge_request() {
    let pull = forge_item(json!({"account": "gh", "repo": "o/n", "kind": "pull", "id": "7", "title": "Fix it"}));
    assert_eq!((item_id(&pull).as_deref(), title_of(ForgeKind::Github, &pull).as_str()), (Some("pull/7"), "o/n#7 Fix it"));
    assert_eq!(title_of(ForgeKind::Gitea, &pull), "o/n#7 Fix it");
    assert_eq!(title_of(ForgeKind::Gitlab, &pull), "o/n!7 Fix it");
    let issue = forge_item(json!({"account": "gh", "repo": "o/n", "kind": "issue", "id": "7", "title": "Bug"}));
    assert_eq!(title_of(ForgeKind::Gitlab, &issue), "o/n#7 Bug", "only a merge request has the !");
    let sha = "abcdef0123456789abcdef0123456789abcdef01";
    let commit = forge_item(json!({"account": "gh", "repo": "o/n", "kind": "commit", "id": sha, "title": "Subject", "ci": "success"}));
    let c = item_of(ForgeKind::Github, &commit).unwrap();
    assert_eq!((c.id.clone(), c.envelope.title.as_str()), (format!("commit/{sha}"), "o/n@abcdef0 Subject"));
    let Some(Payload::Other(v)) = &c.payload else { panic!("a payload") };
    assert_eq!(v["ci"], "success", "the CI of HEAD is the ci of the newest commit");
    let repo = ForgeRepo { account: "gh".into(), full_name: "o/n".into(), url: "https://github.com/o/n".into(), ..ForgeRepo::default() };
    let r = repo_item(&repo, Some(5)).unwrap();
    assert_eq!((r.id.as_str(), r.collection.as_str(), r.envelope.title.as_str(), r.envelope.times.updated), ("repo", "o/n", "o/n", Some(5)));
    let Some(Payload::Other(v)) = &r.payload else { panic!("a payload") };
    assert_eq!(serde_json::from_value::<ForgeRepo>(v.clone()).unwrap(), repo);
}

// spec: FRG-200, FRG-012
#[test]
fn frg_200_an_item_that_fails_the_protocol_check_or_is_no_indexed_kind_is_left_out_with_a_reason() {
    let hostile = forge_item(json!({"account": "gh", "repo": "o/n", "kind": "issue", "id": "1", "title": "a\u{7}b"}));
    assert!(item_of(ForgeKind::Github, &hostile).unwrap_err().to_string().contains("not taken"));
    let run = forge_item(json!({"account": "gh", "repo": "o/n", "kind": "run", "id": "1", "title": "ci"}));
    assert_eq!(item_id(&run), None);
    assert!(item_of(ForgeKind::Github, &run).is_err());
    let bad_repo = ForgeRepo { account: "gh".into(), full_name: "a b".into(), ..ForgeRepo::default() };
    assert!(repo_item(&bad_repo, None).is_err());
}

// spec: FRG-201, FRG-208
#[test]
fn frg_201_the_token_holds_the_cursors_and_a_token_that_is_too_long_unreadable_or_newer_is_no_token() {
    let mut c = Cursors::default();
    assert!(c.names().is_empty());
    c.set("o/n", RepoCursor { since_ms: 10, full_ms: 20, commits_ms: 30 });
    c.set("o/m", RepoCursor { since_ms: 1, full_ms: 2, commits_ms: 3 });
    let token = c.token().unwrap();
    assert_eq!(Cursors::read(Some(token.as_str())), c);
    assert_eq!(Cursors::read(Some(r#"{"v":1,"r":{}}"#)), Cursors::default(), "older tokens have no resume marker");
    c.set_resume_at(Some("o/pending"));
    assert_eq!(Cursors::read(c.token().as_deref()), c);
    assert_eq!(c.resume_at(), Some("o/pending"));
    assert_eq!(c.names(), ["o/m", "o/n"], "in a fixed order");
    assert_eq!(c.get("o/n"), Some(RepoCursor { since_ms: 10, full_ms: 20, commits_ms: 30 }));
    c.remove("o/n");
    assert_eq!(c.get("o/n"), None);
    for bad in [None, Some(""), Some("not json"), Some("{\"v\":2,\"r\":{}}"), Some("{\"v\":1}"), Some("[1,2]")] {
        assert_eq!(Cursors::read(bad), Cursors::default(), "{bad:?}");
    }
    let long = format!("{{\"v\":1,\"r\":{{}},\"pad\":\"{}\"}}", "x".repeat(MAX_TOKEN));
    assert_eq!(Cursors::read(Some(long.as_str())), Cursors::default(), "over the protocol's limit");
}

// spec: FRG-201, EXT-311
#[test]
fn frg_201_the_cursors_of_two_hundred_repositories_with_long_names_fit_in_one_token_of_the_protocol() {
    let mut c = Cursors::default();
    let name = |n: usize| format!("owner/{n:0194}");
    for n in 0..200 {
        c.set(&name(n), RepoCursor { since_ms: u64::MAX, full_ms: u64::MAX, commits_ms: u64::MAX });
    }
    c.set_resume_at(Some(&name(199)));
    let token = c.token().expect("it fits");
    assert!(token.len() <= MAX_TOKEN, "{} bytes", token.len());
    assert!(token.len() > 4 * 1024, "longer than a title may be: the limit of EXT-311 is needed ({} bytes)", token.len());
    Changes { account: "gh".into(), collection: ALL.into(), new_token: Some(token.clone()), ..Changes::default() }.validate().unwrap();
    assert_eq!(Cursors::read(Some(token.as_str())), c);
    // more than the protocol takes is no token (the next run reads in full) and never a message the host refuses
    for n in 200..400 {
        c.set(&name(n), RepoCursor { since_ms: 1, full_ms: 1, commits_ms: 1 });
    }
    assert!(c.token().is_none());
}
