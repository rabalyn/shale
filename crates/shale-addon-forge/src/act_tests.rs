// spec: FRG-007
//! The tests of the write gate (FRG-007): the account's write permission decides before any request, and a backend that cannot write yet says so.

use super::*;
use crate::testkit::{config, rig, ACCOUNT};
use shale_source_protocol::{ForgeItemKind, ForgeOpenState, ForgeTarget};

const REPO: &str = crate::fake_server::REPO;

fn actions() -> Vec<ForgeAction> {
    vec![
        ForgeAction::Comment { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, body: "hi".into() },
        ForgeAction::React { repo: REPO.into(), target: ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 1 }, content: "+1".into(), remove: false },
        ForgeAction::CreateIssue { repo: REPO.into(), title: "t".into(), body: String::new(), labels: vec![] },
        ForgeAction::SetState { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, state: ForgeOpenState::Closed },
        ForgeAction::CreatePull { repo: REPO.into(), head: "a".into(), base: "b".into(), title: "t".into(), body: String::new(), draft: false },
        ForgeAction::SetLabels { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, labels: vec!["bug".into()] },
    ]
}

#[test]
fn frg_007_an_account_that_may_not_write_refuses_every_action_with_no_request_and_a_cache_that_stays() {
    let r = rig();
    r.engine.list(&r.net, crate::testkit::list_params(ForgeItemKind::Issue, 1)).unwrap();
    let before = r.fake.count();
    for action in actions() {
        let e = r.engine.act(&r.net, ACCOUNT, &action).unwrap_err();
        assert_eq!(e, ForgeError::Refused(NO_WRITE.into()), "{action:?}");
        assert!(e.to_string().contains("May write"));
    }
    assert_eq!(r.fake.count(), before, "no request, for any action");
    assert!(r.engine.cached(&crate::req::Req::List(crate::testkit::list_params(ForgeItemKind::Issue, 1)).key()), "nothing went through, so nothing is dropped");
    // an action the protocol does not know is refused too, and the permission is checked before the shape
    let e = r.engine.act(&r.net, ACCOUNT, &ForgeAction::Unknown).unwrap_err();
    assert_eq!(e, ForgeError::Refused(NO_WRITE.into()));
}

#[test]
fn frg_007_with_the_permission_a_malformed_action_is_a_setup_error_and_the_github_backend_says_it_cannot_write_yet() {
    let r = rig();
    let mut allowed = config(ACCOUNT);
    allowed.write = true;
    r.engine.set_account(allowed);
    for action in actions() {
        let e = r.engine.act(&r.net, ACCOUNT, &action).unwrap_err();
        assert!(matches!(&e, ForgeError::NotBuilt(m) if m.contains("Writing to GitHub is not built yet")), "{action:?}: {e}");
    }
    let empty = ForgeAction::Comment { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, body: "  ".into() };
    assert!(matches!(r.engine.act(&r.net, ACCOUNT, &empty), Err(ForgeError::Setup(_))));
    assert!(matches!(r.engine.act(&r.net, ACCOUNT, &ForgeAction::Unknown), Err(ForgeError::Setup(_))));
    assert_eq!(r.fake.count(), 0, "no write is ever sent");
}
