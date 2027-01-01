use super::*;
use crate::fake_server::{account, FakeKitchenOwl, Fault};

fn asked(version: u64, client: u64) -> Result<Standing, Failure> {
    let mut net = FakeKitchenOwl::new();
    (net.version, net.client) = (version, client);
    ask(&net, &account())
}

// spec: KOW-016
#[test]
fn kow_016_old_servers_and_servers_asking_for_a_newer_client_are_not_read() {
    assert_eq!(asked(124, 71), Err(Failure::TooOld(124)));
    assert_eq!(asked(130, 72), Err(Failure::TooNew));
    assert_eq!(asked(125, 1), Ok(Standing { version: 125, newer: false }));
    assert_eq!(asked(128, 71), Ok(Standing { version: 128, newer: false }));
    assert_eq!(asked(129, 71), Ok(Standing { version: 129, newer: true }));
}

// spec: KOW-016
#[test]
fn kow_016_a_health_answer_of_something_else_is_no_kitchenowl() {
    for fault in [Fault::Body("{}"), Fault::Body(r#"{"msg": "OK", "version": "128"}"#), Fault::Status(404, "")] {
        let mut net = FakeKitchenOwl::new();
        net.faults.insert(HEALTH.to_string(), fault);
        assert_eq!(ask(&net, &account()), Err(Failure::NotKitchenOwl));
    }
}

// spec: KOW-016
#[test]
fn kow_016_a_server_that_is_read_is_asked_once_until_the_next_overview() {
    let (net, account) = (FakeKitchenOwl::new(), account());
    for _ in 0..3 {
        known(&net, &account).unwrap();
    }
    assert_eq!(net.asked(), [HEALTH]);
    ask(&net, &account).unwrap();
    assert_eq!(net.asked().len(), 2);
}
