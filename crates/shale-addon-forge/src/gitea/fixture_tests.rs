// spec: FRG-166
//! The tests of the recorded fixtures of the Gitea backend (FRG-166): files recorded once from the local lab containers (Forgejo 17.0.3, Forgejo 15.0.13 LTS and Gitea 1.27.3)
//! with read-only `GET` requests, trimmed to what the helper reads, with the server's address, the owner, the repository and the avatars replaced; no token, cookie, address
//! of a machine or person is in them, and a token-shaped string would fail these tests.

use crate::fixture_tests::{strings, token_shaped};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("gitea")
}

/// The folders of the recorded forges.
const FORGES: [&str; 3] = ["forgejo17", "forgejo15", "gitea127"];

/// What every forge's folder holds; Forgejo 17 and Gitea 1.27 hold the rest (`FULL`).
const BASIC: [&str; 7] = ["version.json", "user.json", "repos.json", "runs.json", "status_head.json", "issues_p1.json", "meta.json"];
const FULL: [&str; 17] = [
    "issues_p2.json",
    "issue_20.json",
    "issue_3.json",
    "issue_4.json",
    "issue_5.json",
    "issue_6.json",
    "comments_20.json",
    "comments_3.json",
    "comments_5.json",
    "comments_6.json",
    "pulls_p1.json",
    "pull_155.json",
    "commits_p1.json",
    "commits_p2.json",
    "commit_head.json",
    "search.json",
    "repo.json",
];

/// A commit's sha under a key that says so is no token.
fn sha_under_key(key: &str, text: &str) -> bool {
    key.ends_with("sha") && text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

#[test]
fn frg_166_the_fixtures_are_recorded_json_with_no_token_cookie_machine_account_name_or_person() {
    for forge in FORGES {
        let mut files = Vec::new();
        for entry in fs::read_dir(dir().join(forge)).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let text = fs::read_to_string(entry.path()).unwrap();
            let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{forge}/{name} is not JSON: {e}"));
            let mut found = Vec::new();
            strings(&v, "", &mut found);
            for (key, s) in found {
                assert!(sha_under_key(key, s) || !token_shaped(key, s), "{forge}/{name}: {key} = {s:.60}");
            }
            for forbidden in ["127.0.0.1", "localhost", "13017", "13015", "13027", "rabalyn", "shale-forge-api-lab", "Shale Lab", "example.invalid", "noreply", "@gmail", "X-Oauth", "\"login\": \"lab\""] {
                assert!(!text.contains(forbidden), "{forge}/{name} names {forbidden}");
            }
            // every address is the neutral one, and https
            for (at, _) in text.match_indices("http") {
                assert!(text[at..].starts_with("https://forge.example"), "{forge}/{name}: {:.60}", &text[at..]);
            }
            files.push(name);
        }
        files.sort();
        let needed: Vec<&str> = if forge == "forgejo15" { BASIC.to_vec() } else { BASIC.iter().chain(FULL.iter()).copied().collect() };
        for file in &needed {
            assert!(files.iter().any(|f| f == file), "{forge}/{file} is missing: {files:?}");
        }
        assert_eq!(files.len(), needed.len(), "{forge} holds a file the pretend server does not use: {files:?}");
    }
}

#[test]
fn frg_166_the_fixtures_record_what_differs_between_forgejo_15_forgejo_17_and_gitea() {
    let load = |forge: &str, name: &str| -> Value { serde_json::from_str(&fs::read_to_string(dir().join(forge).join(name)).unwrap()).unwrap() };
    assert_eq!(load("forgejo17", "version.json")["version"], "17.0.3+gitea-1.22.0");
    assert_eq!(load("forgejo15", "version.json")["version"], "15.0.13+gitea-1.22.0");
    assert_eq!(load("gitea127", "version.json")["version"], "1.27.3");
    let first_run = |forge: &str| load(forge, "runs.json")["workflow_runs"][0].clone();
    // Forgejo words a run with `title`, `commit_sha` and `status`; Gitea 1.27 with `display_title`, `head_sha` and `path`
    assert!(first_run("forgejo17").get("title").is_some() && first_run("forgejo17").get("display_title").is_none());
    assert!(first_run("gitea127").get("display_title").is_some() && first_run("gitea127").get("title").is_none() && first_run("gitea127")["path"].as_str().is_some_and(|p| p.contains("@refs/")));
    // Forgejo 17 has no start time for a run that did not start, Forgejo 15 the zero time
    assert!(first_run("forgejo17")["started"].is_null());
    assert_eq!(first_run("forgejo15")["started"], "1970-01-01T00:00:00Z");
    // the status of a commit has its state under `status` (not `state`), and the address of a job as a path
    for forge in FORGES {
        let status = load(forge, "status_head.json");
        assert!(status["statuses"][0].get("status").is_some() && status["statuses"][0].get("state").is_none(), "{forge}");
        assert!(status["statuses"][0]["target_url"].as_str().is_some_and(|u| u.starts_with('/')), "{forge}");
    }
    // a plain issue says `"pull_request": null` where GitHub leaves the key out
    for forge in FORGES {
        assert!(load(forge, "issues_p1.json")[0]["pull_request"].is_null(), "{forge}");
    }
}

#[test]
fn frg_166_the_fixtures_hold_the_hostile_items_and_the_big_body_of_the_lab_repository_and_stay_small() {
    for forge in ["forgejo17", "gitea127"] {
        let load = |name: &str| -> Value { serde_json::from_str(&fs::read_to_string(dir().join(forge).join(name)).unwrap()).unwrap() };
        let titles: Vec<String> = load("issues_p2.json").as_array().unwrap().iter().map(|i| i["title"].as_str().unwrap().to_string()).collect();
        assert!(titles.iter().any(|t| t.contains('\u{202E}') && t.contains('\u{200B}')), "{forge} #5: bidi and zero-width characters");
        assert!(titles.iter().any(|t| t.contains("[[secret note]]") && t.contains("![[embed.png]]")), "{forge} #4: vault links");
        assert!(load("issue_3.json")["title"].as_str().unwrap().contains("<script>alert(1)</script>"), "{forge} #3: raw HTML");
        assert!(load("issue_6.json")["body"].as_str().unwrap().len() > 60_000, "{forge} #6: a 60 KB body");
        assert_eq!(load("issues_p1.json").as_array().unwrap().len(), 30);
        assert_eq!(load("pulls_p1.json").as_array().unwrap().len(), 5);
        assert_eq!(load("comments_20.json").as_array().unwrap().len(), 35, "{forge}: Gitea and Forgejo answer all the comments of an issue at once");
        assert_eq!(load("commits_p1.json").as_array().unwrap().len(), 30);
    }
    let total: u64 = FORGES.iter().flat_map(|f| fs::read_dir(dir().join(f)).unwrap().flatten()).map(|e| e.metadata().map_or(0, |m| m.len())).sum();
    assert!(total < 600_000, "{total} bytes of fixtures: trim them");
}
