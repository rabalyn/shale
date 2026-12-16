// spec: FRG-003
//! The tests of the account settings and the address of the API (FRG-003, FRG-004, FRG-006, FRG-020).

use super::*;
use crate::testkit::{record, rig, ACCOUNT};
use serde_json::json;

fn account(url: &str, kind: &str) -> Result<AccountConfig, ForgeError> {
    AccountConfig::from_record("acct", &record(url, kind))
}

#[test]
fn frg_003_the_settings_come_from_the_hosts_record_with_defaults_and_one_wrong_value_costs_no_other() {
    let a = account("https://github.com", "github").unwrap();
    assert_eq!((a.id.as_str(), a.kind, a.url.as_str(), a.write, a.poll_minutes), ("acct", ForgeKind::Github, "https://github.com", false, 10));
    assert!(a.repos.is_empty(), "none followed: the repositories the token sees");
    let rec: AccountRecord = serde_json::from_value(json!({
        "name": "Work", "url": "https://git.example.org/", "folder": "", "kind": "Forgejo", "write": true, "poll_minutes": 0,
        "repos": [{"name": "o/a"}, {"name": " o/b "}, {"name": "o/a"}, {"name": "no-slash"}, {"name": "o/../x"}, {"name": "o/a b"}, "p/q", 7],
        "token": {"stored": true}
    }))
    .unwrap();
    let a = AccountConfig::from_record("f1", &rec).unwrap();
    assert_eq!((a.kind, a.write, a.poll_minutes), (ForgeKind::Forgejo, true, 0));
    assert_eq!(a.repos, ["o/a", "o/b", "p/q"], "a name that is no repository, a duplicate and a non-text are left out");
    // the repositories as one text, separated by white space or commas
    let rec: AccountRecord = serde_json::from_value(json!({"url": "https://github.com", "repos": "o/a, o/b\np/q"})).unwrap();
    assert_eq!(AccountConfig::from_record("x", &rec).unwrap().repos, ["o/a", "o/b", "p/q"]);
    // a wrong kind of value takes the default: the write permission is off unless it is the boolean true
    let rec: AccountRecord = serde_json::from_value(json!({"url": "https://github.com", "write": "yes", "poll_minutes": "soon"})).unwrap();
    let a = AccountConfig::from_record("x", &rec).unwrap();
    assert_eq!((a.write, a.poll_minutes), (false, 10));
    // several accounts of one kind and one instance are several settings with their own ids
    assert_ne!(account("https://github.com", "github").unwrap().id, AccountConfig::from_record("other", &record("https://github.com", "github")).unwrap().id);
}

// spec: FRG-003, FRG-020
#[test]
fn frg_003_the_kind_is_named_or_taken_from_a_well_known_address_and_otherwise_asked_for_in_words() {
    for (url, kind, want) in [
        ("https://github.com", "", ForgeKind::Github),
        ("https://gitlab.com", "", ForgeKind::Gitlab),
        ("https://codeberg.org", "", ForgeKind::Forgejo),
        ("https://x.example", "gitea", ForgeKind::Gitea),
        ("https://x.example", " GitLab ", ForgeKind::Gitlab),
        ("https://x.example", "codeberg", ForgeKind::Forgejo),
    ] {
        assert_eq!(account(url, kind).unwrap().kind, want, "{url} {kind:?}");
    }
    let unsure = account("https://git.example.org", "").unwrap_err();
    assert!(unsure.to_string().contains("which kind of forge"), "{unsure}");
    let odd = account("https://git.example.org", "bitbucket\u{202E}").unwrap_err();
    assert!(odd.to_string().contains("not a kind of forge") && !odd.to_string().contains('\u{202E}'), "{odd}");
}

// spec: FRG-176
#[test]
fn frg_004_the_api_base_derives_from_the_address_and_a_path_or_a_slash_does_not_change_it() {
    for (kind, url, api) in [
        (ForgeKind::Github, "https://github.com", "https://api.github.com"),
        (ForgeKind::Github, "https://github.com/", "https://api.github.com"),
        (ForgeKind::Github, "https://GitHub.com/rabalyn/shale?tab=x#y", "https://api.github.com"),
        (ForgeKind::Github, "https://api.github.com", "https://api.github.com"),
        (ForgeKind::Github, "https://ghe.example.org/", "https://ghe.example.org/api/v3"),
        (ForgeKind::Gitea, "https://gitea.example.org", "https://gitea.example.org/api/v1"),
        (ForgeKind::Forgejo, "https://codeberg.org/", "https://codeberg.org/api/v1"),
        (ForgeKind::Forgejo, "https://git.home.example:8443/some/path/", "https://git.home.example:8443/api/v1"),
        (ForgeKind::Gitlab, "https://gitlab.com", "https://gitlab.com/api/v4"),
        (ForgeKind::Gitlab, "https://gitlab.example.org/gitlab/", "https://gitlab.example.org/gitlab/api/v4"),
        (ForgeKind::Gitlab, "https://gitlab.example.org/?x=1#y", "https://gitlab.example.org/api/v4"),
        (ForgeKind::Gitlab, "https://gitlab.example.org/a/../x/", "https://gitlab.example.org/api/v4"),
        (ForgeKind::Gitlab, "https://gitlab.example.org/x%2F/", "https://gitlab.example.org/api/v4"),
        (ForgeKind::Forgejo, "http://localhost:3000", "http://localhost:3000/api/v1"),
    ] {
        assert_eq!(api_base(kind, url).as_deref(), Ok(api), "{kind:?} {url}");
    }
    // the settings hold the same base, and the host's grant covers exactly this host (FRG-112 maps github.com to api.github.com)
    assert_eq!(account("https://github.com", "github").unwrap().api, "https://api.github.com");
    assert_eq!(api_base(ForgeKind::Unknown, "https://x.example").unwrap_err().to_string(), "Say which kind of forge this is: github, gitea, forgejo or gitlab.");
}

#[test]
fn frg_004_an_address_a_token_must_not_go_to_is_refused_in_words() {
    for (url, why) in [
        ("http://git.example.org", "must be https"),
        ("ftp://git.example.org", "must start with https"),
        ("git.example.org", "must start with https"),
        ("https://user:pw@git.example.org", "user name"),
        ("https://", "no server name"),
        ("https://git .example.org", "space"),
    ] {
        let e = account(url, "gitea").unwrap_err();
        assert!(matches!(e, ForgeError::Setup(_)) && e.to_string().contains(why), "{url}: {e}");
        assert!(!e.to_string().contains("pw"), "no password is repeated: {e}");
    }
}

#[test]
fn frg_003_a_repository_path_is_encoded_per_part_and_a_name_is_plain_or_none() {
    let a = account("https://github.com", "github").unwrap();
    assert_eq!(a.repo_path("labowner/forge-lab"), "labowner/forge-lab");
    assert_eq!(a.repo_path("a b/c"), "a%20b/c");
    for ok in ["o/n", "group/sub/project", "a.b_c~d-e/f"] {
        assert!(repo_name_ok(ok), "{ok}");
    }
    let long = format!("o/{}", "n".repeat(300));
    for bad in ["", "o", "o/", "/n", "o//n", "o/.", "o/..", "o/n m", "o/n\n", "o/n?x", long.as_str()] {
        assert!(!repo_name_ok(bad), "{bad:?}");
    }
}

#[test]
fn frg_006_the_check_names_the_user_and_says_what_the_account_may_do_and_a_refused_token_is_told_in_words() {
    let r = rig();
    let checked = r.engine.check(&*r.net, ACCOUNT).unwrap();
    assert_eq!((checked.login.as_str(), checked.name.as_str()), ("labowner", "Lab Owner"));
    assert_eq!(checked.lines[0], "Signed in to GitHub as Lab Owner (labowner).");
    assert!(checked.lines.iter().any(|l| l.contains("2022-11-28")) && checked.lines.iter().any(|l| l.contains("only reads")), "{:?}", checked.lines);
    assert_eq!(r.fake.requests(), ["GET /user"]);
    // a refused token: the fake answers 404 for what it does not know, a real GitHub 401; both are in words and name no secret
    let e = ForgeError::Unauthorized("Bad credentials".into());
    assert!(e.to_string().contains("refused the token") && e.to_string().contains("Bad credentials"));
    // an address that is not reachable
    r.fake.server(|s| s.unreachable = true);
    let e = r.engine.check(&*r.net, ACCOUNT).unwrap_err();
    assert!(matches!(e, ForgeError::Network(_)) && e.to_string().contains("could not reach"), "{e}");
}

#[test]
fn frg_020_every_github_request_names_the_api_version_and_the_json_media_type() {
    let r = rig();
    r.engine.check(&*r.net, ACCOUNT).unwrap();
    let seen = r.fake.server(|s| s.headers_seen.clone());
    let header = |name: &str| seen[0].iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone());
    assert_eq!(header("X-GitHub-Api-Version").as_deref(), Some("2022-11-28"));
    assert_eq!(header("Accept").as_deref(), Some("application/vnd.github+json"));
    assert_eq!(header("User-Agent").as_deref(), Some("Shale"));
}
