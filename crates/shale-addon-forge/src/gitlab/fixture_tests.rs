// spec: FRG-170
//! The tests of the recorded fixtures (FRG-170): files recorded once from the lab GitLab with read-only requests, trimmed to what the helper reads, with the address, the owner,
//! the project and the avatar addresses replaced; no token, cookie or address of a person is in them, and a token-shaped string would fail this test.

use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("gitlab")
}

/// Whether a text looks like a token of a forge: a known prefix, or a long run of token characters that is no sha.
fn token_shaped(key: &str, text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let prefixed =
        ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "glptt-", "gldt-", "glrt-", "bearer ", "authorization", "private-token", "cookie", "password", "begin private key", "eyj"].iter().any(|p| lower.contains(p));
    let long_run = !matches!(key, "sha" | "id" | "body" | "description" | "message") && text.len() >= 30 && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    prefixed || long_run
}

/// Every string of a JSON value with the key it sits under.
fn strings<'a>(v: &'a Value, key: &'a str, out: &mut Vec<(&'a str, &'a str)>) {
    match v {
        Value::String(s) => out.push((key, s)),
        Value::Array(a) => a.iter().for_each(|x| strings(x, key, out)),
        Value::Object(o) => o.iter().for_each(|(k, x)| strings(x, k, out)),
        _ => {}
    }
}

#[test]
fn frg_170_the_detector_finds_token_shaped_strings_and_lets_words_urls_and_shas_pass() {
    for bad in ["glpat-abcdefghijklmnopqrst", "ghp_0123456789abcdefghij0123456789abcdef", "Bearer abc", "PRIVATE-TOKEN: x", "a=b; Cookie: x", "0123456789abcdef0123456789abcdef0123"] {
        assert!(token_shaped("title", bad), "{bad}");
    }
    for ok in ["Feature 5: Folder sidebar sync token", "https://gitlab.example/labowner/forge-lab/-/issues/1", "labowner", "2026-12-14T15:40:17Z", "lab/build"] {
        assert!(!token_shaped("title", ok), "{ok}");
    }
    assert!(!token_shaped("id", "81c708a5b8cee4a123da89ccea5a3cd50c1a0071"), "a commit's id is no token");
}

// spec: FRG-179
#[test]
fn frg_170_the_fixtures_are_recorded_json_with_no_token_cookie_address_account_name_or_person() {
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
        for leak in ["127.0.0.1", "13019", "localhost", "gravatar", "Administrator", "shale-forge-api-lab", "root/", "\"root\"", "@gmail", "@users.noreply", "example.invalid", "lab-gitlab"] {
            assert!(!text.contains(leak), "{name} names {leak}");
        }
        files.push(name);
    }
    files.sort();
    for needed in [
        "issues_p1.json",
        "issues_p4.json",
        "issues_closed_p1.json",
        "issue_3.json",
        "issue_6.json",
        "issue_20.json",
        "notes_20_p1.json",
        "notes_20_p2.json",
        "mrs_p1.json",
        "mr_5.json",
        "commits_p1.json",
        "commit_head.json",
        "statuses_head.json",
        "pipelines.json",
        "pipeline_1.json",
        "project.json",
        "projects.json",
        "search_issues.json",
        "search_mrs.json",
        "version.json",
        "user.json",
    ] {
        assert!(files.iter().any(|f| f == needed), "{needed} is missing: {files:?}");
    }
}

// spec: FRG-179
#[test]
fn frg_170_the_fixtures_hold_the_hostile_items_and_the_big_body_of_the_lab_project() {
    let load = |name: &str| -> Vec<Value> { serde_json::from_str(&fs::read_to_string(dir().join(name)).unwrap()).unwrap() };
    let one = |name: &str| -> Value { serde_json::from_str(&fs::read_to_string(dir().join(name)).unwrap()).unwrap() };
    let titles = |items: &[Value]| items.iter().map(|i| i["title"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let last = titles(&load("issues_p4.json"));
    assert!(last.iter().any(|t| t.contains('\u{202E}') && t.contains('\u{200B}')), "#5: bidi and zero-width characters");
    assert!(last.iter().any(|t| t.contains("[[secret note]]") && t.contains("![[embed.png]]")), "#4: vault links");
    assert!(one("issue_3.json")["title"].as_str().unwrap().contains("<script>alert(1)</script>"), "#3: raw HTML");
    assert!(one("issue_6.json")["description"].as_str().unwrap().len() > 60_000, "#6: a 60 KB body");
    assert_eq!(load("issues_p1.json").len(), 30);
    assert_eq!(load("issues_p4.json").len(), 10, "100 open issues are four pages of 30");
    assert_eq!(load("mrs_p1.json").len(), 5);
    assert_eq!(load("commits_p1.json").len(), 30);
    assert!(load("issues_p1.json").iter().all(|i| i["iid"].is_u64() && i["labels"].is_array()), "the number of an issue is its iid; its labels have their colours");
    let total: u64 = fs::read_dir(dir()).unwrap().flatten().map(|e| e.metadata().map_or(0, |m| m.len())).sum();
    assert!(total < 400_000, "{total} bytes of fixtures: trim them");
}
