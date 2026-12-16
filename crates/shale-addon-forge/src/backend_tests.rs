// spec: FRG-001
//! The tests of the backend seam (FRG-001, FRG-027): one trait, chosen by the kind of account; GitHub and the Gitea family exist, GitLab says so.

use super::*;
use crate::testkit::{config, list_params, rig, ACCOUNT};
use shale_source_protocol::ForgeItemKind;

#[test]
fn frg_001_one_backend_trait_is_chosen_by_the_kind_of_account_and_every_known_kind_has_one() {
    for kind in [ForgeKind::Github, ForgeKind::Gitea, ForgeKind::Forgejo, ForgeKind::Gitlab] {
        assert!(backend_for(kind).is_ok(), "{kind:?}");
    }
    assert!(matches!(backend_for(ForgeKind::Unknown), Err(ForgeError::Setup(_))));
}

#[test]
fn frg_027_an_account_of_a_kind_without_a_backend_says_so_in_words_and_github_accounts_work_side_by_side() {
    let words = |kind| match backend_for(kind) {
        Err(e) => e.to_string(),
        Ok(_) => String::new(),
    };
    for kind in [ForgeKind::Github, ForgeKind::Gitea, ForgeKind::Forgejo, ForgeKind::Gitlab] {
        assert_eq!(words(kind), "", "{kind:?} has a backend");
    }
    assert!(words(ForgeKind::Unknown).contains("Say which kind of forge this is"));
    // two GitHub accounts, each with its own settings and its own entries, work before any other backend exists
    let r = rig();
    r.engine.set_account(config("work"));
    for account in [ACCOUNT, "work"] {
        let mut p = list_params(ForgeItemKind::Issue, 1);
        p.account = account.into();
        let answer = r.engine.list(&r.net, p).unwrap();
        assert!(answer.items.iter().all(|i| i.account == account) && answer.items.len() == 25, "{account}");
    }
    assert_eq!(r.fake.count(), 2);
}
