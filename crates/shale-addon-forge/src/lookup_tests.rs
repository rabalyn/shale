// spec: FRG-189
//! The tests of the lookup of a write that was not answered (FRG-189, `forge/act_lookup`): a write the pretend forge stored while its answer was lost is found again for every
//! kind of action and every kind of forge, one that was not stored is not found, only the account's own comment with the same words after the time counts, white space at
//! the line ends does not matter, a search that cannot be finished is an error and never "not found", and the lookup sends `GET` requests only, past the cache.

use super::*;
use crate::fake_write::{Fault, Flavour, EARLY, NOW, OTHER, OWN};
use crate::testkit::{write_rig, WriteRig, ACCOUNT};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ForgeItemKind, ForgeOpenState, ForgeTarget};

const REPO: &str = crate::fake_server::REPO;
const FLAVOURS: [Flavour; 3] = [Flavour::Github, Flavour::Gitea, Flavour::Gitlab];
/// Between the time of what is there already (`EARLY`) and of what the pretend forge writes now (`NOW`).
const SINCE: &str = "2026-12-16T09:50:00Z";
const LOST: &str = "the connection broke while the answer was coming in";

fn seeded(flavour: Flavour, may_write: bool) -> WriteRig {
    let r = write_rig(flavour, may_write);
    r.fake.seed_issue("Seed issue", "Seed body", OTHER, EARLY);
    r.fake.seed_pull("seed-branch", "main", "Seed pull", OTHER, EARLY);
    r
}

fn lookup(r: &WriteRig, action: &ForgeAction) -> Result<Option<ForgeActResult>, ForgeError> {
    r.engine.act_lookup(&r.net, ACCOUNT, action, SINCE).map(|answer| answer.found)
}

fn comment_on(body: &str) -> ForgeAction {
    ForgeAction::Comment { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, body: body.into() }
}

fn react(remove: bool) -> ForgeAction {
    ForgeAction::React { repo: REPO.into(), target: ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 1 }, content: "+1".into(), remove }
}

/// One of every kind of write, named. (Gitea has no draft pull request, so that one is left to the others.)
fn cases(flavour: Flavour) -> Vec<(&'static str, ForgeAction)> {
    let pull = |title: &str, draft: bool| ForgeAction::CreatePull { repo: REPO.into(), head: "feature".into(), base: "main".into(), title: title.into(), body: "why".into(), draft };
    let mut all = vec![
        ("comment", comment_on("A comment that got lost")),
        ("issue", ForgeAction::CreateIssue { repo: REPO.into(), title: "Lost issue".into(), body: "lost body".into(), labels: vec![] }),
        ("pull", pull("Lost pull", false)),
        ("state", ForgeAction::SetState { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, state: ForgeOpenState::Closed }),
        ("state of a pull", ForgeAction::SetState { repo: REPO.into(), kind: ForgeItemKind::Pull, number: 2, state: ForgeOpenState::Closed }),
        ("labels", ForgeAction::SetLabels { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, labels: vec!["docs".into(), "bug".into()] }),
        ("react", react(false)),
        ("react taken back", react(true)),
    ];
    if flavour != Flavour::Gitea {
        all.push(("draft pull", pull("Lost draft", true)));
    }
    all
}

/// What the pretend forge has before the write of `name`: an own reaction that the write is to take back.
fn prepare(r: &WriteRig, name: &str) {
    if name == "react taken back" {
        r.fake.seed_reaction(1, "+1", OWN);
    }
}

// spec: FRG-189
#[test]
fn frg_189_a_write_that_was_stored_while_its_answer_was_lost_is_found_for_every_kind_of_action_and_forge() {
    for flavour in FLAVOURS {
        for (name, action) in cases(flavour) {
            let which = format!("{flavour:?} {name}");
            let r = seeded(flavour, true);
            prepare(&r, name);
            r.fake.fail_next_write(Fault::LostAnswer(LOST));
            let result = r.engine.act(&r.net, ACCOUNT, &action);
            assert!(matches!(result, ForgeActResult::Unsure { .. }), "{which}: {result:?}");
            let before = r.fake.log().len();
            let found = lookup(&r, &action).unwrap_or_else(|e| panic!("{which}: {e}")).unwrap_or_else(|| panic!("{which}: not found"));
            found.check().unwrap();
            match (&action, &found) {
                (ForgeAction::Comment { body, .. }, ForgeActResult::Comment { comment }) => assert_eq!((comment.body_markdown.as_str(), comment.author.as_ref().map(|a| a.login.as_str())), (body.as_str(), Some(OWN)), "{which}"),
                (ForgeAction::CreateIssue { title, .. } | ForgeAction::CreatePull { title, .. }, ForgeActResult::Item { item }) => {
                    assert!(item.title.ends_with(title.as_str()), "{which}: {item:?}");
                    assert_eq!(item.kind, if matches!(action, ForgeAction::CreatePull { .. }) { ForgeItemKind::Pull } else { ForgeItemKind::Issue }, "{which}");
                }
                (ForgeAction::SetState { .. }, ForgeActResult::Item { item }) => assert_eq!(item.state, shale_source_protocol::ForgeItemState::Closed, "{which}"),
                (ForgeAction::SetLabels { .. }, ForgeActResult::Item { item }) => assert_eq!(item.labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().len(), 2, "{which}"),
                (ForgeAction::React { remove, .. }, ForgeActResult::Reactions { reactions }) => assert_eq!(reactions.iter().any(|r| r.mine), !remove, "{which}: {reactions:?}"),
                other => panic!("{which}: {other:?}"),
            }
            let sent: Vec<_> = r.fake.log().into_iter().skip(before).collect();
            assert!(!sent.is_empty() && sent.iter().all(|l| l.method == "GET"), "{which}: the lookup reads only: {sent:?}");
        }
    }
}

#[test]
fn frg_189_a_write_that_was_not_stored_is_not_found_and_the_lookup_says_so_after_looking() {
    for flavour in FLAVOURS {
        for (name, action) in cases(flavour) {
            let which = format!("{flavour:?} {name}");
            let r = seeded(flavour, true);
            prepare(&r, name);
            r.fake.fail_next_write(Fault::Network("the server took too long to answer"));
            let result = r.engine.act(&r.net, ACCOUNT, &action);
            assert!(matches!(result, ForgeActResult::Unsure { .. }), "{which}: {result:?}");
            assert_eq!(r.fake.item_count() + r.fake.note_count(), 2, "{which}: nothing was stored");
            let before = r.fake.log().len();
            assert_eq!(lookup(&r, &action).unwrap_or_else(|e| panic!("{which}: {e}")), None, "{which}");
            assert!(r.fake.log().len() > before, "{which}: it did look");
        }
    }
}

#[test]
fn frg_189_only_the_accounts_own_comment_with_the_same_words_made_after_the_time_is_a_hit() {
    let wanted = "line one\nline two";
    for flavour in FLAVOURS {
        let which = format!("{flavour:?}");
        let r = seeded(flavour, true);
        let action = comment_on(wanted);
        // another person's comment with exactly these words
        r.fake.seed_note(1, wanted, OTHER, NOW);
        assert_eq!(lookup(&r, &action).unwrap(), None, "{which}: another person's identical comment is no hit");
        // the account's own comment with other words, and with the same words but older than the lookup, and with the words and a space in front
        r.fake.seed_note(1, "line one\nline three", OWN, NOW);
        r.fake.seed_note(1, wanted, OWN, EARLY);
        r.fake.seed_note(1, " line one\nline two", OWN, NOW);
        assert_eq!(lookup(&r, &action).unwrap(), None, "{which}: other words, an older comment and a different start are no hit");
        // the same words with CRLF and white space at the end of the lines and of the text
        r.fake.seed_note(1, "line one  \r\nline two\t\r\n\r\n", OWN, NOW);
        let found = lookup(&r, &action).unwrap();
        assert!(matches!(&found, Some(ForgeActResult::Comment { comment }) if comment.body_markdown.starts_with("line one") && comment.author.as_ref().is_some_and(|a| a.login == OWN)), "{which}: {found:?}");
        // and the text the person typed with CRLF finds the comment the forge keeps with LF
        let typed = comment_on("line one \r\nline two");
        assert!(lookup(&r, &typed).unwrap().is_some(), "{which}: CRLF and trailing white space of the typed text do not matter either");
    }
}

#[test]
fn frg_189_an_issue_or_pull_request_of_another_person_or_with_other_words_is_no_hit() {
    for flavour in FLAVOURS {
        let which = format!("{flavour:?}");
        let r = seeded(flavour, true);
        let issue = ForgeAction::CreateIssue { repo: REPO.into(), title: "Same title".into(), body: "Same body".into(), labels: vec![] };
        let pull = ForgeAction::CreatePull { repo: REPO.into(), head: "feature".into(), base: "main".into(), title: "Same pull".into(), body: String::new(), draft: false };
        r.fake.seed_issue("Same title", "Same body", OTHER, NOW);
        r.fake.seed_issue("Same title", "Other body", OWN, NOW);
        r.fake.seed_issue("Same title", "Same body", OWN, EARLY);
        r.fake.seed_pull("feature", "main", "Same pull", OTHER, NOW);
        r.fake.seed_pull("other-branch", "main", "Same pull", OWN, NOW);
        r.fake.seed_pull("feature", "develop", "Same pull", OWN, NOW);
        assert_eq!(lookup(&r, &issue).unwrap(), None, "{which}");
        assert_eq!(lookup(&r, &pull).unwrap(), None, "{which}");
        // the account's own, with the same title and body (and trailing white space), is found
        r.fake.seed_issue("Same title", "Same body \r\n", OWN, NOW);
        r.fake.seed_pull("feature", "main", "Same pull", OWN, NOW);
        assert!(matches!(lookup(&r, &issue).unwrap(), Some(ForgeActResult::Item { item }) if item.kind == ForgeItemKind::Issue && item.title == "Same title"), "{which}");
        assert!(matches!(lookup(&r, &pull).unwrap(), Some(ForgeActResult::Item { item }) if item.kind == ForgeItemKind::Pull && item.head.as_deref() == Some("feature")), "{which}");
    }
}

#[test]
fn frg_189_a_lookup_that_reaches_the_page_limit_is_an_error_and_a_hit_before_it_is_found() {
    for flavour in FLAVOURS {
        let which = format!("{flavour:?}");
        let page_requests = |r: &WriteRig| r.fake.log().iter().filter(|l| l.target.contains("/comments?") || l.target.contains("/notes?")).count();
        // eleven comments of someone else, one on each page: the search is not finished after ten pages
        let r = seeded(flavour, true);
        r.fake.set_page_cap(1);
        for n in 0..11 {
            r.fake.seed_note(1, &format!("other {n}"), OTHER, NOW);
        }
        let e = lookup(&r, &comment_on("never written")).unwrap_err();
        assert!(matches!(e, ForgeError::Lookup(_)), "{which}: {e}");
        assert_eq!(page_requests(&r), crate::write::LOOKUP_PAGES as usize, "{which}: the pages are counted");
        // the same pages with the hit on the third: found, and the search stops there
        let r = seeded(flavour, true);
        r.fake.set_page_cap(1);
        let own_first = flavour == Flavour::Gitlab;
        if own_first {
            r.fake.seed_note(1, "the one", OWN, NOW);
        }
        r.fake.seed_note(1, "other one", OTHER, NOW);
        r.fake.seed_note(1, "other two", OTHER, NOW);
        if !own_first {
            r.fake.seed_note(1, "the one", OWN, NOW);
        }
        assert!(matches!(lookup(&r, &comment_on("the one")).unwrap(), Some(ForgeActResult::Comment { .. })), "{which}");
        assert_eq!(page_requests(&r), 3, "{which}");
    }
}

#[test]
fn frg_189_a_request_that_fails_makes_the_lookup_an_error_and_never_not_found() {
    for flavour in FLAVOURS {
        let r = seeded(flavour, true);
        r.fake.fail_reads_after(0, 500);
        for (name, action) in cases(flavour) {
            let e = lookup(&r, &action).unwrap_err();
            assert!(matches!(e, ForgeError::Status { code: 500, .. }), "{flavour:?} {name}: {e}");
        }
        // a failure after the first page is an error too
        let r = seeded(flavour, true);
        r.fake.seed_note(1, "x", OTHER, NOW);
        r.fake.fail_reads_after(1, 502);
        assert!(lookup(&r, &comment_on("never written")).is_err(), "{flavour:?}");
    }
}

#[test]
fn frg_189_the_lookup_needs_no_write_permission_sends_get_only_and_goes_past_the_cache() {
    for flavour in FLAVOURS {
        let which = format!("{flavour:?}");
        let r = seeded(flavour, false);
        r.fake.seed_note(1, "found me", OWN, NOW);
        // warm the cache with the item and its comments: the lookup must not be answered from it
        r.engine.item(&r.net, crate::testkit::item_params(ForgeItemKind::Issue, "1")).unwrap();
        let before = r.fake.log().len();
        let found = lookup(&r, &comment_on("found me")).unwrap();
        assert!(matches!(found, Some(ForgeActResult::Comment { .. })), "{which}");
        let sent: Vec<_> = r.fake.log().into_iter().skip(before).collect();
        assert!(sent.iter().any(|l| l.target.contains("/comments?") || l.target.contains("/notes?")), "{which}: the comments were asked for again: {sent:?}");
        assert!(r.fake.writes().is_empty() && sent.iter().all(|l| l.method == "GET"), "{which}");
        // the answer says when it looked
        let answer = r.engine.act_lookup(&r.net, ACCOUNT, &comment_on("found me"), SINCE).unwrap();
        answer.validate().unwrap();
        assert!(!answer.checked_at.is_empty());
    }
}

#[test]
fn frg_189_a_lookup_for_a_bad_time_a_bad_action_or_an_unknown_account_is_an_error_in_words_before_any_request() {
    let r = seeded(Flavour::Github, true);
    let before = r.fake.count();
    for since in ["", "yesterday", "2026-12-16"] {
        let e = r.engine.act_lookup(&r.net, ACCOUNT, &comment_on("x"), since).unwrap_err();
        assert!(matches!(&e, ForgeError::Setup(m) if m.contains("RFC 3339")), "{since:?}: {e}");
    }
    for action in [comment_on("  "), ForgeAction::Unknown] {
        assert!(matches!(r.engine.act_lookup(&r.net, ACCOUNT, &action, SINCE), Err(ForgeError::Setup(_))), "{action:?}");
    }
    assert!(matches!(r.engine.act_lookup(&r.net, "nobody", &comment_on("x"), SINCE), Err(ForgeError::Setup(_))));
    assert_eq!(r.fake.count(), before, "nothing was sent");
}
