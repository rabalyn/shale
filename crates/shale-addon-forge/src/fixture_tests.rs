// spec: FRG-109
//! The tests of the recorded fixtures (FRG-109): files recorded once from the private lab repository with read-only `gh api` calls, trimmed to what the helper reads, with the
//! owner, the repository and the avatar addresses replaced; no token, cookie or address of a person is in them, and a token-shaped string would fail this test.

use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("github")
}

/// Whether a text looks like a token of a forge: a known prefix, or a long run of token characters that is no sha.
pub(crate) fn token_shaped(key: &str, text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let prefixed = ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "glptt-", "bearer ", "authorization", "cookie", "password", "begin private key", "eyj"].iter().any(|p| lower.contains(p));
    let long_run = key != "sha" && key != "body" && text.len() >= 30 && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    prefixed || long_run
}

/// Every string of a JSON value with the key it sits under.
pub(crate) fn strings<'a>(v: &'a Value, key: &'a str, out: &mut Vec<(&'a str, &'a str)>) {
    match v {
        Value::String(s) => out.push((key, s)),
        Value::Array(a) => a.iter().for_each(|x| strings(x, key, out)),
        Value::Object(o) => o.iter().for_each(|(k, x)| strings(x, k, out)),
        _ => {}
    }
}

#[test]
fn frg_109_the_detector_finds_token_shaped_strings_and_lets_words_urls_and_shas_pass() {
    for bad in ["ghp_0123456789abcdefghij0123456789abcdef", "github_pat_11ABC", "glpat-abcdefghijklmnopqrst", "Bearer abc", "my Authorization header", "a=b; Cookie: x", "0123456789abcdef0123456789abcdef0123"] {
        assert!(token_shaped("title", bad), "{bad}");
    }
    for ok in ["Feature 5: Folder sidebar sync token", "https://api.github.com/repos/labowner/forge-lab/issues/1", "labowner", "2026-12-14T15:40:17Z", "lab/build"] {
        assert!(!token_shaped("title", ok), "{ok}");
    }
    assert!(!token_shaped("sha", "81c708a5b8cee4a123da89ccea5a3cd50c1a0071"), "a commit's sha is no token");
}

#[test]
fn frg_109_the_fixtures_are_recorded_json_with_no_token_cookie_account_name_or_person() {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir()).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let text = fs::read_to_string(entry.path()).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name} is not JSON: {e}"));
        let mut found = Vec::new();
        strings(&v, "", &mut found);
        for (key, s) in found {
            assert!(!token_shaped(key, s), "{name}: {key} = {s:.60}");
        }
        for person in ["rabalyn", "6109480", "@gmail", "@users.noreply", "shale-forge-api-lab", "avatars.githubusercontent.com", "X-Oauth"] {
            assert!(!text.contains(person), "{name} names {person}");
        }
        files.push(name);
    }
    files.sort();
    for needed in [
        "issues_p1.json",
        "issues_p2.json",
        "issues_p3.json",
        "issue_3.json",
        "issue_6.json",
        "issue_20.json",
        "pulls_p1.json",
        "pull_155.json",
        "commits_p1.json",
        "commit_head.json",
        "comments_20_p1.json",
        "comments_20_p2.json",
        "status_head.json",
        "checks_head.json",
        "runs.json",
        "search.json",
        "repos.json",
    ] {
        assert!(files.iter().any(|f| f == needed), "{needed} is missing: {files:?}");
    }
}

#[test]
fn frg_109_the_fixtures_hold_the_four_hostile_items_and_the_big_body_of_the_lab_repository() {
    let load = |name: &str| -> Vec<Value> { serde_json::from_str(&fs::read_to_string(dir().join(name)).unwrap()).unwrap() };
    let titles = |items: &[Value]| items.iter().map(|i| i["title"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let third = titles(&load("issues_p3.json"));
    assert!(third.iter().any(|t| t.contains('\u{202E}') && t.contains('\u{200B}')), "#5: bidi and zero-width characters");
    assert!(third.iter().any(|t| t.contains("[[secret note]]") && t.contains("![[embed.png]]")), "#4: vault links");
    assert!(third.iter().any(|t| t.contains("<script>alert(1)</script>")), "#3: raw HTML");
    let second = load("issues_p2.json");
    let six = second.iter().find(|i| i["number"] == 6).expect("#6");
    assert!(six["body"].as_str().unwrap().len() > 60_000, "#6: a 60 KB body");
    let first = load("issues_p1.json");
    assert_eq!(first.len(), 30);
    assert_eq!(first.iter().filter(|i| i.get("pull_request").is_some()).count(), 5, "GitHub lists the five pull requests among the issues");
    assert_eq!(load("pulls_p1.json").len(), 5);
    assert_eq!(load("commits_p1.json").len(), 30);
    let total: u64 = fs::read_dir(dir()).unwrap().flatten().map(|e| e.metadata().map_or(0, |m| m.len())).sum();
    assert!(total < 400_000, "{total} bytes of fixtures: trim them");
}
