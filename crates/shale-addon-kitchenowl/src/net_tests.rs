use super::*;
use crate::fake_server::{FakeKitchenOwl, Fault, ACCOUNT, URL};

fn ask(fault: Fault) -> Result<Value, Failure> {
    let mut net = FakeKitchenOwl::new();
    net.faults.insert("user".to_string(), fault);
    get(&net, ACCOUNT, format!("{URL}/api/user"))
}

// spec: KOW-014
#[test]
fn kow_014_a_refused_and_a_damaged_token_are_refused_key() {
    for status in [401, 422] {
        let failure = ask(Fault::Status(status, "{}")).unwrap_err();
        assert_eq!((failure.clone(), failure.reason()), (Failure::RefusedKey, ListsReason::RefusedKey), "{status}");
    }
}

// spec: KOW-023
#[test]
fn kow_023_statuses_and_host_errors_become_reasons_with_the_servers_words() {
    let cases = [
        (Fault::Status(403, r#"{"msg": "Not allowed"}"#), ListsReason::Forbidden, Some("Not allowed")),
        (Fault::Status(404, "<html>"), ListsReason::Gone, None),
        (Fault::Status(500, r#"{"message": "broken\u0007"}"#), ListsReason::Other("other".into()), Some("broken")),
        (Fault::Status(502, ""), ListsReason::Offline, None),
        (Fault::Status(302, ""), ListsReason::Other("other".into()), None),
        (Fault::Host("connection refused"), ListsReason::Offline, None),
        (Fault::Host("the certificate is not trusted"), ListsReason::Offline, None),
        (Fault::Host("the answer is bigger than allowed"), ListsReason::Other("other".into()), None),
        (Fault::Body("<html>welcome</html>"), ListsReason::Other("other".into()), None),
        (Fault::Body("7"), ListsReason::Other("other".into()), None),
    ];
    for (fault, reason, said) in cases {
        let failure = ask(fault).unwrap_err().failure();
        assert_eq!((failure.reason, failure.text.as_deref()), (reason, said));
    }
}

// spec: KOW-012
#[test]
fn kow_012_a_request_is_a_get_that_follows_nothing_and_sets_no_login() {
    let net = FakeKitchenOwl::new();
    get(&net, ACCOUNT, format!("{URL}/api/user")).unwrap();
    let log = net.log.lock().unwrap();
    let request = &log[0];
    assert_eq!((request.method.as_str(), request.account.as_str(), request.follow, request.to_blob), ("GET", ACCOUNT, false, false));
    assert!(request.body.is_none() && request.headers.iter().all(|h| h.name == "Accept"));
}
