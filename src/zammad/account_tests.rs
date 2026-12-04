//! The tests of the account settings and the check (ZAM-001, ZAM-002, ZAM-003).

use super::*;
use crate::zammad::fake_server::{FakeZammad, TOKEN};

fn client(fake: &FakeZammad, token: &str) -> Client {
    Client::new(&fake.address(), Secret::new(token)).unwrap().with_pause(|_| {})
}

// spec: ZAM-001, ZAM-045
#[test]
fn zam_001_an_account_has_the_defaults_of_the_adr_and_is_saved_without_its_token_when_the_keyring_has_it() {
    let a = ZammadAccount { name: "Work".into(), url: "https://zammad.example/".into(), ..ZammadAccount::default() };
    assert_eq!((a.folder.as_str(), a.sync_on_start, a.sync_hours, a.margin_days, a.ask_above, a.max_file_mb), ("Zammad-Tickets", true, 1, 1, 2000, 25));
    assert_eq!(a.base(), "https://zammad.example");
    assert_eq!((a.margin_secs(), a.max_file_bytes()), (86_400, 25_000_000));
    let in_keyring = ZammadAccountEntry { account: a.clone(), secret: Secret::default() };
    let kept = ZammadAccountEntry { account: a, secret: Secret::new("tok-file") };
    let json = serde_json::to_string(&in_keyring).unwrap();
    assert!(!json.contains("secret") && json.contains("\"name\":\"Work\""), "{json}");
    assert!(serde_json::to_string(&kept).unwrap().contains("tok-file"), "no keyring: the owner-only file keeps it");
    assert!(!format!("{kept:?}").contains("tok-file"), "never in debug output");
    let old: ZammadAccountEntry = serde_json::from_str(r#"{"name": "Old", "url": "https://z.example"}"#).unwrap();
    assert_eq!((old.account.sync_hours, old.account.folder.as_str()), (1, "Zammad-Tickets"), "a file with fewer keys uses the defaults");
}

// spec: ZAM-001, ZAM-045
#[test]
fn zam_001_the_settings_are_refused_in_words_for_a_name_an_address_or_a_folder_that_will_not_work() {
    let ok = ZammadAccount { name: "Work".into(), url: "https://zammad.example".into(), ..ZammadAccount::default() };
    assert_eq!(ok.problem(&["Home"]), None);
    assert!(ZammadAccount { name: " ".into(), ..ok.clone() }.problem(&[]).unwrap().contains("name"));
    assert!(ok.problem(&["work"]).unwrap().contains("Another"), "names differ by more than their case");
    assert!(ZammadAccount { url: "http://zammad.example".into(), ..ok.clone() }.problem(&[]).unwrap().contains("https"));
    assert_eq!(ZammadAccount { url: "http://127.0.0.1:3000".into(), ..ok.clone() }.problem(&[]), None, "http only on this computer");
    assert!(ZammadAccount { folder: "../out".into(), ..ok.clone() }.problem(&[]).unwrap().contains("folder"), "a folder that leaves the vault (VAULT-018)");
    assert_eq!(ZammadAccount { folder: " ".into(), ..ok }.folder_or_default(), "Zammad-Tickets");
}

// spec: ZAM-002
#[test]
fn zam_002_the_check_says_who_the_token_is_and_that_it_may_read_tickets_and_the_search_has_an_index() {
    let fake = FakeZammad::start();
    let got = check(&client(&fake, TOKEN)).unwrap();
    assert_eq!((got.name.as_str(), got.login.as_str(), got.roles.as_slice()), ("Julia Agent", "julia", ["Agent".to_string()].as_slice()));
    assert!(got.can_read_tickets);
    assert_eq!(got.search_index, Some(true));
    let lines = got.lines();
    assert_eq!(lines[0], "Signed in as Julia Agent (julia), roles: Agent.");
    assert!(lines[1].contains("may read tickets") && lines.len() == 2, "{lines:?}");
    // the probe is another user, not users/me (findings §8)
    assert!(fake.requests().iter().any(|r| r == "GET /api/v1/users/1?expand=true"), "{:?}", fake.requests());
}

// spec: ZAM-002
#[test]
fn zam_002_a_token_without_ticket_agent_is_found_by_the_other_user_and_a_missing_index_is_a_warning() {
    let fake = FakeZammad::start();
    fake.state.lock().unwrap().forbid_users = true;
    let got = check(&client(&fake, TOKEN)).unwrap();
    assert!(!got.can_read_tickets && got.search_index.is_none(), "users/me works, the other user is 403: {got:?}");
    assert!(got.lines()[1].contains("may not read tickets") && got.lines()[1].contains("ticket.agent"));
    fake.state.lock().unwrap().forbid_users = false;
    fake.state.lock().unwrap().no_index = true;
    let got = check(&client(&fake, TOKEN)).unwrap();
    assert_eq!(got.search_index, Some(false));
    assert!(got.lines().last().unwrap().contains("without an index"));
}

// spec: ZAM-002
#[test]
fn zam_002_a_refused_token_an_address_that_is_not_zammad_and_one_that_is_not_reachable_each_say_so() {
    let fake = FakeZammad::start();
    let refused = check(&client(&fake, "wrong")).unwrap_err();
    assert_eq!(refused, Error::Unauthorized);
    assert!(failure_text(&refused).contains("refused the token") && failure_text(&refused).contains("ticket.agent"));
    assert!(failure_text(&Error::Network("certificate verify failed".into())).starts_with("The certificate of the server is not trusted"));
    assert!(failure_text(&Error::Network("connection refused".into())).starts_with("Zammad cannot be reached at this address"));
    assert!(failure_text(&Error::Parse("not JSON".into())).contains("not like a Zammad server"));
    assert!(failure_text(&Error::Setup("only https".into())).contains("only https"));
    let gone = Client::new(&format!("http://127.0.0.1:{}", crate::http_curl::tests::closed_port().port), Secret::new(TOKEN)).unwrap().with_pause(|_| {});
    assert!(matches!(check(&gone), Err(Error::Network(_))), "nobody listens there");
}
