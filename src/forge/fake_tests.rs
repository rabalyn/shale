//! The made-up source answers like the real one and carries the cases the views are tested with (FRG-131).

use super::fake::*;
use super::*;

fn source() -> FakeSource {
    FakeSource::new(std::sync::Arc::new(|| {}))
}

fn ask(cmd: ForgeCommand) -> Vec<ForgeUpdate> {
    let mut s = source();
    s.command(cmd);
    s.poll()
}

fn list_of(kind: ItemKind, filter: Filter, page: u32) -> (Vec<Item>, Option<u32>, Option<u64>) {
    let key = ListKey { r: ForgeRef::new(FORGEJO, MAIN_REPO, kind), filter, page };
    match ask(ForgeCommand::List(key)).remove(0) {
        ForgeUpdate::List { items, next_page, total, .. } => (items, next_page, total),
        other => panic!("not a list: {other:?}"),
    }
}

// spec: FRG-131
#[test]
fn frg_131_two_accounts_of_two_kinds_with_followed_repositories() {
    let accounts = accounts();
    assert_eq!(accounts.iter().map(|a| a.kind).collect::<Vec<_>>(), [Kind::Forgejo, Kind::Github]);
    assert!(accounts.iter().all(|a| !a.repos.is_empty() && a.url.starts_with("https://")));
    match ask(ForgeCommand::Repos { account: FORGEJO.into(), page: 1 }).remove(0) {
        ForgeUpdate::Repos { account, repos, .. } => {
            assert_eq!(account, FORGEJO);
            let main = repos.iter().find(|r| r.full_name == MAIN_REPO).unwrap();
            assert_eq!((main.open_issues, main.open_pulls), (Some(35), Some(2)), "the counts of the sidebar are the open ones");
        }
        other => panic!("not repos: {other:?}"),
    }
}

// spec: FRG-131
#[test]
fn frg_131_lists_have_pages_filters_and_the_open_closed_split() {
    let (page1, next, total) = list_of(ItemKind::Issue, Filter::default(), 1);
    assert_eq!((page1.len(), next, total), (30, Some(2), Some(35)), "35 open issues: a page of 30 and the next page");
    let (page2, next, _) = list_of(ItemKind::Issue, Filter::default(), 2);
    assert_eq!((page2.len(), next), (5, None));
    let (closed, _, total) = list_of(ItemKind::Issue, Filter { state: StateFilter::Closed, ..Filter::default() }, 1);
    assert_eq!((closed.len(), total), (8, Some(8)));
    let (found, _, _) = list_of(ItemKind::Issue, Filter { query: "sandbox".into(), ..Filter::default() }, 1);
    assert!(!found.is_empty() && found.iter().all(|i| i.title.to_lowercase().contains("sandbox")));
    let (labelled, _, _) = list_of(ItemKind::Issue, Filter { labels: vec!["perf".into()], ..Filter::default() }, 1);
    assert!(!labelled.is_empty() && labelled.iter().all(|i| i.labels.iter().any(|l| l.name == "perf")));
}

// spec: FRG-131
#[test]
fn frg_131_pull_requests_have_ci_states_commits_have_shas_and_runs_a_failed_latest() {
    let (pulls, _, _) = list_of(ItemKind::Pull, Filter { state: StateFilter::All, ..Filter::default() }, 1);
    let states: Vec<Ci> = pulls.iter().map(|p| p.ci).collect();
    for ci in [Ci::Failed, Ci::Passed, Ci::Pending, Ci::Running] {
        assert!(states.contains(&ci), "{ci:?} in {states:?}");
    }
    let (commits, _, _) = list_of(ItemKind::Commit, Filter::default(), 1);
    assert!(commits.iter().all(|c| c.id.len() == 40 && c.id.chars().all(|ch| ch.is_ascii_hexdigit())));
    let (runs, _, _) = list_of(ItemKind::Run, Filter::default(), 1);
    assert_eq!(runs[0].ci, Ci::Failed, "the latest run failed: the red marker of the sidebar");
}

// spec: FRG-131
#[test]
fn frg_131_an_item_has_comments_in_pages_and_one_has_hostile_text() {
    let key = ItemKey { r: ForgeRef::new(FORGEJO, MAIN_REPO, ItemKind::Issue), id: TALKY.into() };
    let ForgeUpdate::Item { comments, next_page, detail, .. } = ask(ForgeCommand::Item(key.clone())).remove(0) else { panic!("not an item") };
    assert_eq!((comments.len(), next_page, detail.item.comments), (30, Some(2), 35));
    let ForgeUpdate::Comments { comments, next_page, .. } = ask(ForgeCommand::Comments { key, page: 2 }).remove(0) else { panic!("not comments") };
    assert_eq!((comments.len(), next_page), (5, None));
    let hostile = ItemKey { r: ForgeRef::new(FORGEJO, MAIN_REPO, ItemKind::Issue), id: HOSTILE.into() };
    let ForgeUpdate::Item { detail, .. } = ask(ForgeCommand::Item(hostile)).remove(0) else { panic!("not an item") };
    assert!(detail.item.title.contains('\u{202E}') && detail.body.contains("<script>") && detail.body.contains("javascript:"), "the fake is hostile on purpose");
}

// spec: FRG-131
#[test]
fn frg_131_the_fake_logs_what_it_was_asked_answers_at_once_and_says_when_an_item_is_gone() {
    let mut s = source();
    let log = s.log.clone();
    s.command(ForgeCommand::View { visible: vec!["a/b/issue/1".into()] });
    assert!(s.poll().is_empty(), "the keys on screen need no answer");
    let gone = ItemKey { r: ForgeRef::new(FORGEJO, MAIN_REPO, ItemKind::Issue), id: "9999".into() };
    s.command(ForgeCommand::Item(gone.clone()));
    s.command(ForgeCommand::Comments { key: gone, page: 1 });
    s.command(ForgeCommand::Runs { account: GITHUB.into(), repo: "ada/notes-app".into() });
    let got = s.poll();
    assert!(matches!(&got[0], ForgeUpdate::Failed { what: Failed::Item(_), .. }) && matches!(&got[1], ForgeUpdate::Failed { what: Failed::Comments(_), .. }) && matches!(&got[2], ForgeUpdate::Runs { .. }));
    assert_eq!(log.lock().unwrap().len(), 4, "every command is logged");
    assert_eq!(ISSUES, 43);
}

// spec: FRG-131, FRG-236
#[test]
fn frg_131_the_fake_answers_the_checks_of_a_commit_and_has_a_run_that_is_going_on_with_jobs_and_runs_with_the_sha_of_their_commit() {
    let ForgeUpdate::Checks { state, checks, sha, .. } = ask(ForgeCommand::Checks { account: FORGEJO.into(), repo: MAIN_REPO.into(), sha: pull_sha(3) }).remove(0) else { panic!("not checks") };
    assert_eq!((state, checks.len(), sha.as_str()), (Ci::Failed, 3, pull_sha(3).as_str()), "a pull request's head has three checks, one failed");
    let ForgeUpdate::Checks { state, checks, .. } = ask(ForgeCommand::Checks { account: FORGEJO.into(), repo: MAIN_REPO.into(), sha: commit_sha(2) }).remove(0) else { panic!("not checks") };
    assert_eq!((state, checks.len()), (Ci::Passed, 1));
    let (runs, _, _) = list_of(ItemKind::Run, Filter::default(), 1);
    assert_eq!(runs[1].ci, Ci::Running, "one run is going on");
    assert!(runs.iter().all(|r| r.sha.len() == 40) && runs[1].duration_s.is_none() && runs[2].duration_s.is_some());
    let key = ItemKey { r: ForgeRef::new(FORGEJO, MAIN_REPO, ItemKind::Run), id: runs[1].id.clone() };
    let ForgeUpdate::Item { detail, .. } = ask(ForgeCommand::Item(key)).remove(0) else { panic!("not an item") };
    assert_eq!(detail.checks.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["compile", "test"]);
    let (pulls, _, _) = list_of(ItemKind::Pull, Filter::default(), 1);
    assert!(pulls.iter().all(|p| p.sha.len() == 40), "every pull request has the sha of its head");
}
