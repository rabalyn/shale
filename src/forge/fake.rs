//! The made-up forge source (FRG-131): two accounts (a GitHub one and a self-hosted Forgejo one) with repositories, issues with labels and comments, pull requests
//! with CI states, commits and runs, and issues that carry hostile text. The tests, `--view forge` and the screenshots use it; no network and no helper. It answers
//! at once (in `command`), so a test never waits, and it keeps a log of the commands it was given. It plays every outcome of a write (FRG-183): the test puts them in
//! [`Plan`]; with nothing planned the text decides, so the demo can show them: a text with `[refused]` is refused, one with `[unsure]` is not known, and a look finds a
//! text with `[found]`.

use super::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// When the data was fetched, seconds since 1970 (2026-12-10).
pub const FETCHED: i64 = 1_797_000_000;
/// The "now" of the tests and the demo: twelve seconds after the fetch.
pub const NOW: i64 = FETCHED + 12;
/// The repository with the most to show: 43 issues (one of them hostile), pull requests, commits and runs.
pub const MAIN_REPO: &str = "ada/shale";
/// The number of issues of [`MAIN_REPO`] (the last one carries hostile text).
pub const ISSUES: u32 = 43;
/// The issue with 35 comments (two pages, FRG-136).
pub const TALKY: &str = "7";
/// The issue with hostile text: control and direction-changing characters, raw HTML, vault links, a picture, a `file:` address and a `javascript:` link.
pub const HOSTILE: &str = "43";
/// The issue whose body exercises wrapping in the detail pane (FRG-135).
pub const WIDE: &str = "42";
/// The account of the self-hosted Forgejo.
pub const FORGEJO: &str = "fk-forgejo";
/// The account of GitHub.
pub const GITHUB: &str = "fk-github";

/// The two accounts as the settings hold them.
pub fn accounts() -> Vec<AccountEntry> {
    vec![
        AccountEntry { id: FORGEJO.into(), name: "git.home.example.test".into(), url: "https://git.home.example.test".into(), kind: Kind::Forgejo, repos: vec![MAIN_REPO.into(), "ada/docs".into()], write: true },
        AccountEntry { id: GITHUB.into(), name: "github.com (ada)".into(), url: "https://github.com".into(), kind: Kind::Github, repos: vec!["ada/notes-app".into()], write: false },
    ]
}

fn user(i: u32) -> &'static str {
    ["ada", "bo", "cy"][(i % 3) as usize]
}

fn label(name: &str, colour: [u8; 3]) -> Label {
    Label { name: name.into(), colour: Some(colour) }
}

fn base_url(account: &str) -> &'static str {
    if account == GITHUB {
        "https://github.com"
    } else {
        "https://git.home.example.test"
    }
}

fn issue(account: &str, repo: &str, n: u32) -> Item {
    const TITLES: [&str; 6] = ["Add-on search finds note-backed items", "Held writes survive a restart", "Sandbox on macOS", "The list scrolls past the end", "Rename a tag everywhere", "Export keeps the front matter"];
    let hostile = n == ISSUES;
    let labels = match n % 3 {
        0 => vec![label("bug", [215, 58, 74])],
        1 => vec![label("addons", [0, 117, 202]), label("search", [112, 84, 210])],
        _ => vec![label("perf", [226, 164, 20])],
    };
    Item {
        id: n.to_string(),
        title: if hostile { "Evil\u{202E}gnp.exe\u{7}\u{200B}\nsecond line [[Private note]]".into() } else { format!("{} ({n})", TITLES[n as usize % TITLES.len()]) },
        state: if n.is_multiple_of(5) { ItemState::Closed } else { ItemState::Open },
        labels: if hostile { vec![label("urgent\u{202E}!", [255, 0, 0])] } else { labels },
        author: if hostile { "adm\u{200B}in\u{202E}x".into() } else { user(n).into() },
        assignees: if n.is_multiple_of(4) { vec!["ada".into()] } else { vec![] },
        updated: FETCHED - 3600 * i64::from(n),
        comments: if n.to_string() == TALKY { 35 } else { (n % 4) * 2 },
        ci: Ci::None,
        url: format!("{}/{repo}/issues/{n}", base_url(account)),
        head: String::new(),
        sha: String::new(),
        duration_s: None,
    }
}

fn pull(account: &str, repo: &str, n: u32) -> Item {
    let (state, ci) = [(ItemState::Open, Ci::Running), (ItemState::Merged, Ci::Passed), (ItemState::Draft, Ci::Pending), (ItemState::Open, Ci::Failed), (ItemState::Closed, Ci::Skipped)][(n % 5) as usize];
    Item {
        id: (100 + n).to_string(),
        title: format!("Pull request {n}: fix the {}", ["list", "sidebar", "parser", "cache", "export"][(n % 5) as usize]),
        state,
        labels: vec![label("review", [14, 138, 22])],
        author: user(n).into(),
        assignees: vec![],
        updated: FETCHED - 7200 * i64::from(n),
        comments: n % 3,
        ci,
        url: format!("{}/{repo}/pulls/{}", base_url(account), 100 + n),
        head: format!("fix/topic-{n}"),
        sha: pull_sha(n),
        duration_s: None,
    }
}

/// The sha of commit `n` of the made-up repositories.
pub fn commit_sha(n: u32) -> String {
    format!("{n:02x}{:038x}", u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

/// The sha of the head of pull request `n`.
pub fn pull_sha(n: u32) -> String {
    format!("{:040x}", 0x5eed_0000u64 + u64::from(n))
}

fn commit(account: &str, repo: &str, n: u32) -> Item {
    let sha = commit_sha(n);
    Item {
        url: format!("{}/{repo}/commit/{sha}", base_url(account)),
        id: sha,
        title: format!("Refs #{n}: change number {n}"),
        state: ItemState::Unknown,
        labels: vec![],
        author: user(n).into(),
        assignees: vec![],
        updated: FETCHED - 1800 * i64::from(n),
        comments: 0,
        ci: if n % 4 == 1 { Ci::Failed } else { Ci::Passed },
        head: String::new(),
        sha: String::new(),
        duration_s: None,
    }
}

fn run(account: &str, repo: &str, n: u32) -> Item {
    Item {
        id: (9000 + n).to_string(),
        title: ["build", "unused-deps", "coverage"][(n % 3) as usize].into(),
        state: ItemState::Unknown,
        labels: vec![],
        author: ["push", "pull_request", "schedule"][(n % 3) as usize].into(),
        assignees: vec![],
        updated: FETCHED - 900 * i64::from(n),
        comments: 0,
        ci: match (n, repo == MAIN_REPO) {
            (0, true) => Ci::Failed,
            (1, true) => Ci::Running,
            _ => Ci::Passed,
        },
        url: format!("{}/{repo}/actions/runs/{}", base_url(account), 9000 + n),
        head: "main".into(),
        sha: commit_sha(n + 1),
        duration_s: if n == 1 { None } else { Some(35 + 70 * u64::from(n)) },
    }
}

/// How many items of `kind` a repository has: the main one is big, the others are small.
fn count(repo: &str, kind: ItemKind) -> u32 {
    let big = repo == MAIN_REPO;
    match (kind, big) {
        (ItemKind::Issue, true) => ISSUES,
        (ItemKind::Issue, false) => 3,
        (ItemKind::Pull, true) => 5,
        (ItemKind::Pull, false) => 1,
        (ItemKind::Commit, true) => 12,
        (ItemKind::Commit, false) => 2,
        (ItemKind::Run, true) => 6,
        (ItemKind::Run, false) => 1,
    }
}

fn all_items(account: &str, repo: &str, kind: ItemKind) -> Vec<Item> {
    (1..=count(repo, kind))
        .map(|n| match kind {
            ItemKind::Issue => issue(account, repo, n),
            ItemKind::Pull => pull(account, repo, n),
            ItemKind::Commit => commit(account, repo, n),
            ItemKind::Run => run(account, repo, n - 1),
        })
        .collect()
}

fn matches(item: &Item, f: &Filter, kind: ItemKind) -> bool {
    let closed = matches!(item.state, ItemState::Closed | ItemState::Merged);
    let state_ok = kind == ItemKind::Commit
        || kind == ItemKind::Run
        || match f.state {
            StateFilter::Open => !closed,
            StateFilter::Closed => closed,
            StateFilter::All => true,
        };
    state_ok
        && (!f.mine || item.author == "ada")
        && (!f.assigned || item.assignees.iter().any(|a| a == "ada"))
        && (!f.review || (kind == ItemKind::Pull && item.author != "ada"))
        && (f.labels.is_empty()
            || match f.label_join {
                LabelJoin::Or => f.labels.iter().any(|l| item.labels.iter().any(|x| x.name == *l)),
                LabelJoin::And => f.labels.iter().all(|l| item.labels.iter().any(|x| x.name == *l)),
            })
        && (f.query.is_empty() || item.title.to_lowercase().contains(&f.query.to_lowercase()))
}

fn hostile_body() -> String {
    "Plain start.\n<script>alert(1)</script> and <details><summary>x</summary></details>\n\n[[Private note]] and ![[@Library/secret.png]]\n\n![tracking](https://tracker.example.test/pixel.png)\n\n[a file](file:///etc/passwd) and [run](javascript:alert(1)) and https://example.test/ok\n\ntext with \u{202E}reversed\u{202C} and \u{200B}zero width\u{7}bell\n\n```\n<b>code stays text</b>\n```".into()
}

fn wide_body() -> String {
    let words = "A long line of words that has to wrap inside the pane. ".repeat(8);
    let path = "/home/ada/workspace/projects/shale/crates/shale-addon-forge/src/github/very-long-module-name/another-long-directory-name/file-with-a-long-name.rs".repeat(2);
    format!("## Problem {words}\n\n- {words}\n- {path}\n\n> {words}\n\nA path {path} in a paragraph.\n\n```\n{path} {words}\n```")
}

fn detail_of(account: &str, repo: &str, kind: ItemKind, id: &str) -> Option<Detail> {
    let item = all_items(account, repo, kind).into_iter().find(|i| i.id == id)?;
    // (the checks of a pull request and of a commit are asked for with `Checks`; the jobs of a run are its detail's)
    let checks = if kind == ItemKind::Run {
        vec![
            Check { name: "compile".into(), ci: Ci::Passed, url: format!("{}/{repo}/actions/runs/{id}/jobs/0", base_url(account)), job: "9001".into() },
            Check { name: "test".into(), ci: item.ci, url: format!("{}/{repo}/actions/runs/{id}/jobs/1", base_url(account)), job: "9002".into() },
        ]
    } else {
        vec![]
    };
    Some(Detail {
        body: match (kind, id) {
            (ItemKind::Issue, HOSTILE) => hostile_body(),
            (ItemKind::Issue, WIDE) => wide_body(),
            _ => format!("The body of {id}.\n\n- a list item\n- another with `code` and a [link](https://example.test/a)\n\n## Steps\n\n1. open the list\n2. press **j**"),
        },
        body_truncated: false,
        created: item.updated - 86_400,
        milestone: if id == "1" { "0.9.0".into() } else { String::new() },
        message: if kind == ItemKind::Commit { format!("{}\n\nThe whole message of the commit, with a second paragraph.", item.title) } else { String::new() },
        files: (kind == ItemKind::Commit && item.id == commit_sha(1)).then_some(3),
        checks,
        reactions: if kind == ItemKind::Issue { base_reactions(id, None) } else { vec![] },
        item,
    })
}

/// The job whose log is long (a hundred thousand lines of a made-up build): the box shows the last 200 and says that it is only the end.
pub const LONG_JOB: &str = "9002";
/// The job whose log the forge does not have any more.
pub const GONE_JOB: &str = "9003";

/// The made-up answer to the request for the log of a job: a short log for any job, a long one for [`LONG_JOB`], a failure for [`GONE_JOB`].
fn job_log_of(key: &ItemKey, job: &str) -> ForgeUpdate {
    if job == GONE_JOB {
        return ForgeUpdate::Failed { what: Failed::JobLog { key: key.clone(), job: job.into() }, why: "The forge has no log of this job (any more).".into() };
    }
    let long = job == LONG_JOB;
    let all: Vec<String> = if long { (1..=100_000).map(|n| format!("step {n}: building crate {n} of 100000")).collect() } else { vec!["compiling shale".into(), "error[E0308]: mismatched types".into(), "test failed (made-up)".into()] };
    let from = all.len().saturating_sub(200);
    ForgeUpdate::JobLog { key: key.clone(), job: job.into(), log: JobLog { lines: all[from..].to_vec(), cut: long, bytes: all.iter().map(|l| l.len() as u64 + 1).sum() } }
}

/// The checks of a commit and its state as a whole, which is the state the list gives the pull request whose head it is (FRG-230): the head of pull request 3 has three
/// (one of them failed, one is running), the head of another pull request one in the state of its row, any other commit one that passed.
fn checks_of(account: &str, repo: &str, sha: &str) -> (Ci, Vec<Check>) {
    let url = |n: u32| format!("{}/{repo}/actions/runs/{n}", base_url(account));
    let checks = match (1..=5).find(|n| pull_sha(*n) == sha) {
        Some(3) => vec![
            Check { name: "build".into(), ci: Ci::Passed, url: url(1), job: String::new() },
            Check { name: "lint".into(), ci: Ci::Failed, url: url(2), job: String::new() },
            Check { name: "env-tests".into(), ci: Ci::Running, url: String::new(), job: String::new() },
        ],
        Some(n) => vec![Check { name: "build".into(), ci: pull(account, repo, n).ci, url: url(1), job: String::new() }],
        None => vec![Check { name: "build".into(), ci: Ci::Passed, url: url(1), job: String::new() }],
    };
    (super::ci::combine(checks.iter().map(|c| c.ci)), checks)
}

fn comments_of(item: &Item, page: u32) -> (Vec<Comment>, Option<u32>) {
    let all = item.comments as usize;
    let per = PER_PAGE as usize;
    let from = (page.max(1) as usize - 1) * per;
    let to = (from + per).min(all);
    let list = (from..to)
        .map(|i| Comment {
            id: format!("c{i}"),
            author: user(i as u32).into(),
            body: format!("Comment {} on {}.", i + 1, item.id),
            body_truncated: false,
            created: item.updated - 3000 + i as i64 * 60,
            reactions: base_reactions(&item.id, Some(&format!("c{i}"))),
        })
        .collect();
    (list, (to < all).then_some(page.max(1) + 1))
}

fn repos_of(account: &str) -> Vec<Repo> {
    let names: &[&str] = if account == GITHUB { &["ada/notes-app", "ada/dotfiles"] } else { &[MAIN_REPO, "ada/docs", "ada/website"] };
    names
        .iter()
        .map(|n| Repo {
            full_name: (*n).into(),
            description: format!("The repository {n}"),
            open_issues: Some(all_items(account, n, ItemKind::Issue).iter().filter(|i| i.state == ItemState::Open).count() as u32),
            open_pulls: Some(all_items(account, n, ItemKind::Pull).iter().filter(|i| i.state == ItemState::Open).count() as u32),
        })
        .collect()
}

/// What the made-up source answers to a write and to a look, in order, and the comments it was given (so that the item shows them when it is asked for again).
#[derive(Default)]
pub struct Plan {
    /// Nothing is answered to a write or a look: it stays in flight (the test hands out its outcome itself).
    pub hold: bool,
    pub acts: VecDeque<ActOutcome>,
    pub lookups: VecDeque<Lookup>,
    added: Vec<(ItemKey, Comment)>,
}

/// The reactions of issue 1 and of its first comment (the demo shows them; the other items have none).
fn base_reactions(item: &str, comment: Option<&str>) -> Vec<Reaction> {
    match (item, comment) {
        ("1", None) => vec![Reaction { content: "+1".into(), count: 2, mine: false }, Reaction { content: "heart".into(), count: 1, mine: true }],
        ("1", Some("c0")) => vec![Reaction { content: "rocket".into(), count: 1, mine: false }],
        _ => vec![],
    }
}

/// The reactions after one was added or taken back.
fn react(mut list: Vec<Reaction>, content: &str, remove: bool) -> Vec<Reaction> {
    match list.iter_mut().find(|r| r.content == content) {
        Some(r) if remove => (r.count, r.mine) = (r.count.saturating_sub(1), false),
        Some(r) => (r.count, r.mine) = (r.count + 1, true),
        None if !remove => list.push(Reaction { content: content.into(), count: 1, mine: true }),
        None => {}
    }
    list.retain(|r| r.count > 0);
    list
}

/// The text of a write that a person typed (what the markers of the demo are looked for in).
fn typed(act: &Act) -> String {
    match act {
        Act::Comment { body, .. } => body.clone(),
        Act::CreateIssue { title, body, .. } | Act::CreatePull { title, body, .. } => format!("{title}\n{body}"),
        _ => String::new(),
    }
}

/// What the forge would return for a write that was done.
fn done_of(act: &Act, account: &str, send: u64, plan: &mut Plan) -> Done {
    let new_item = |repo: &str, kind: ItemKind, title: &str, state: ItemState, labels: &[String], head: &str| Item {
        id: (u64::from(ISSUES) + 1 + send).to_string(),
        title: title.into(),
        state,
        labels: labels.iter().map(|l| label(l, [90, 90, 90])).collect(),
        author: "ada".into(),
        assignees: vec![],
        updated: NOW,
        comments: 0,
        ci: Ci::None,
        url: format!("{}/{repo}/{}/{}", base_url(account), if kind == ItemKind::Pull { "pulls" } else { "issues" }, u64::from(ISSUES) + 1 + send),
        head: head.into(),
        sha: String::new(),
        duration_s: None,
    };
    match act {
        Act::Comment { repo, kind, number, body } => {
            let c = Comment { id: format!("new{send}"), author: "ada".into(), body: body.clone(), body_truncated: false, created: NOW, reactions: vec![] };
            plan.added.push((ItemKey { r: ForgeRef::new(account, repo, *kind), id: number.to_string() }, c.clone()));
            Done::Comment(c)
        }
        Act::CreateIssue { repo, title, labels, .. } => Done::Item(new_item(repo, ItemKind::Issue, title, ItemState::Open, labels, "")),
        Act::CreatePull { repo, head, title, draft, .. } => Done::Item(new_item(repo, ItemKind::Pull, title, if *draft { ItemState::Draft } else { ItemState::Open }, &[], head)),
        Act::SetState { repo, kind, number, open } => {
            let mut item = all_items(account, repo, *kind).into_iter().find(|i| i.id == number.to_string()).unwrap_or_else(|| new_item(repo, *kind, "An item", ItemState::Open, &[], ""));
            item.state = if *open { ItemState::Open } else { ItemState::Closed };
            Done::Item(item)
        }
        Act::SetLabels { repo, kind, number, labels } => {
            let mut item = all_items(account, repo, *kind).into_iter().find(|i| i.id == number.to_string()).unwrap_or_else(|| new_item(repo, *kind, "An item", ItemState::Open, &[], ""));
            item.labels = labels.iter().map(|l| label(l, [90, 90, 90])).collect();
            Done::Item(item)
        }
        Act::React { number, comment, content, remove, .. } => Done::Reactions(react(base_reactions(&number.to_string(), comment.as_deref()), content, *remove)),
    }
}

/// The made-up source. It answers in `command`; `poll` hands the answers out.
pub struct FakeSource {
    out: Vec<ForgeUpdate>,
    wake: Waker,
    /// Every command it was given, in order.
    pub log: Arc<Mutex<Vec<ForgeCommand>>>,
    /// What it answers to the writes and looks it is given.
    pub plan: Arc<Mutex<Plan>>,
}

impl FakeSource {
    pub fn new(wake: Waker) -> FakeSource {
        FakeSource { out: Vec::new(), wake, log: Arc::default(), plan: Arc::default() }
    }

    fn act_outcome(&mut self, send: u64, account: &str, act: &Act) -> ActOutcome {
        let mut plan = self.plan.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(planned) = plan.acts.pop_front() {
            return planned;
        }
        let text = typed(act);
        if text.contains("[refused]") {
            ActOutcome::Refused("The forge refused this write (made-up).".into())
        } else if text.contains("[unsure]") {
            ActOutcome::Unsure("The connection broke after the request was sent (made-up).".into())
        } else {
            ActOutcome::Done(done_of(act, account, send, &mut plan))
        }
    }

    fn lookup_result(&mut self, send: u64, account: &str, act: &Act) -> Lookup {
        let mut plan = self.plan.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(planned) = plan.lookups.pop_front() {
            return planned;
        }
        if typed(act).contains("[found]") {
            Lookup::Found(done_of(act, account, send, &mut plan))
        } else {
            Lookup::NotFound
        }
    }

    fn answer(&mut self, cmd: &ForgeCommand) -> Vec<ForgeUpdate> {
        match cmd {
            ForgeCommand::Branches { account, repo, page } => vec![ForgeUpdate::Branches { account: account.clone(), repo: repo.clone(), page: *page, branches: vec!["main".into(), "feature/topic".into()], next_page: None }],
            ForgeCommand::Repos { account, page } => vec![ForgeUpdate::Repos { account: account.clone(), page: *page, repos: repos_of(account), next_page: None }],
            ForgeCommand::Favourites { account, names } => {
                let (repos, gone): (Vec<String>, Vec<String>) = names.iter().cloned().partition(|n| repos_of(account).iter().any(|r| &r.full_name == n));
                let repos = repos_of(account).into_iter().filter(|r| repos.contains(&r.full_name)).collect();
                vec![ForgeUpdate::Favourites { account: account.clone(), names: names.clone(), repos, missing: gone.into_iter().map(|n| (n, "Not Found".into())).collect() }]
            }
            ForgeCommand::List(key) => {
                let all: Vec<Item> = all_items(&key.r.account, &key.r.repo, key.r.kind).into_iter().filter(|i| matches(i, &key.filter, key.r.kind)).collect();
                let per = PER_PAGE as usize;
                let from = (key.page.max(1) as usize - 1) * per;
                let items: Vec<Item> = all.iter().skip(from).take(per).cloned().collect();
                let next = (from + per < all.len()).then_some(key.page.max(1) + 1);
                vec![ForgeUpdate::List { key: key.clone(), items, next_page: next, total: Some(all.len() as u64), approximate: false, stale: false, fetched: FETCHED }]
            }
            ForgeCommand::Item(key) => match detail_of(&key.r.account, &key.r.repo, key.r.kind, &key.id) {
                Some(mut d) => {
                    let (mut comments, next_page) = comments_of(&d.item, 1);
                    // (a new comment is the last one of the thread: on the first page only when there is no next one)
                    let plan = self.plan.lock().unwrap_or_else(|e| e.into_inner());
                    for (_, c) in plan.added.iter().filter(|(k, _)| k == key) {
                        d.item.comments += 1;
                        if next_page.is_none() {
                            comments.push(c.clone());
                        }
                    }
                    vec![ForgeUpdate::Item { key: key.clone(), detail: Box::new(d), comments, next_page, stale: false, fetched: FETCHED }]
                }
                None => vec![ForgeUpdate::Failed { what: Failed::Item(key.clone()), why: "There is no such item.".into() }],
            },
            ForgeCommand::Comments { key, page } => match detail_of(&key.r.account, &key.r.repo, key.r.kind, &key.id) {
                Some(d) => {
                    let (mut comments, next_page) = comments_of(&d.item, *page);
                    if next_page.is_none() {
                        comments.extend(self.plan.lock().unwrap_or_else(|e| e.into_inner()).added.iter().filter(|(k, _)| k == key).map(|(_, c)| c.clone()));
                    }
                    vec![ForgeUpdate::Comments { key: key.clone(), comments, next_page }]
                }
                None => vec![ForgeUpdate::Failed { what: Failed::Comments(key.clone()), why: "There is no such item.".into() }],
            },
            ForgeCommand::Runs { account, repo } => vec![ForgeUpdate::Runs { account: account.clone(), repo: repo.clone(), items: all_items(account, repo, ItemKind::Run) }],
            ForgeCommand::Checks { account, repo, sha } => {
                let (state, checks) = checks_of(account, repo, sha);
                vec![ForgeUpdate::Checks { account: account.clone(), repo: repo.clone(), sha: sha.clone(), state, checks, next_page: None }]
            }
            // (the demo forge has one page of everything)
            ForgeCommand::Jobs { .. } | ForgeCommand::MoreChecks { .. } => vec![],
            ForgeCommand::View { .. } => vec![],
            ForgeCommand::Act { .. } | ForgeCommand::ActLookup { .. } if self.plan.lock().unwrap_or_else(|e| e.into_inner()).hold => vec![],
            ForgeCommand::Act { send, account, act } => vec![ForgeUpdate::Acted { send: *send, outcome: self.act_outcome(*send, account, act) }],
            ForgeCommand::ActLookup { send, account, act, .. } => vec![ForgeUpdate::Looked { send: *send, found: self.lookup_result(*send, account, act) }],
            ForgeCommand::JobLog { key, job } => vec![job_log_of(key, job)],
            ForgeCommand::Follow { key, update, .. } => vec![ForgeUpdate::Followed { key: key.clone(), update: *update, result: Ok(format!("{}#{}", key.r.repo, key.id)) }],
        }
    }
}

impl ForgeSource for FakeSource {
    fn command(&mut self, cmd: ForgeCommand) {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).push(cmd.clone());
        let answers = self.answer(&cmd);
        if !answers.is_empty() {
            self.out.extend(answers);
            (self.wake)();
        }
    }

    fn poll(&mut self) -> Vec<ForgeUpdate> {
        std::mem::take(&mut self.out)
    }
}
