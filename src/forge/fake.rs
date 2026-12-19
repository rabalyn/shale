//! The made-up forge source (FRG-131): two accounts (a GitHub one and a self-hosted Forgejo one) with repositories, issues with labels and comments, pull requests
//! with CI states, commits and runs, and issues that carry hostile text. The tests, `--view forge` and the screenshots use it; no network and no helper. It answers
//! at once (in `command`), so a test never waits, and it keeps a log of the commands it was given.

use super::*;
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
/// The issue whose body has a long bullet, a long quote, a long heading, a long code line and a long unbroken path (FRG-135).
pub const WIDE: &str = "42";
/// The account of the self-hosted Forgejo.
pub const FORGEJO: &str = "fk-forgejo";
/// The account of GitHub.
pub const GITHUB: &str = "fk-github";

/// The two accounts as the settings hold them.
pub fn accounts() -> Vec<AccountEntry> {
    vec![
        AccountEntry { id: FORGEJO.into(), name: "git.home.example.test".into(), url: "https://git.home.example.test".into(), kind: Kind::Forgejo, repos: vec![MAIN_REPO.into(), "ada/docs".into()] },
        AccountEntry { id: GITHUB.into(), name: "github.com (ada)".into(), url: "https://github.com".into(), kind: Kind::Github, repos: vec!["ada/notes-app".into()] },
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
    }
}

fn pull(account: &str, repo: &str, n: u32) -> Item {
    let (state, ci) = [(ItemState::Open, Ci::Failed), (ItemState::Merged, Ci::Passed), (ItemState::Draft, Ci::Pending), (ItemState::Open, Ci::Running), (ItemState::Closed, Ci::Skipped)][(n % 5) as usize];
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
    }
}

fn commit(account: &str, repo: &str, n: u32) -> Item {
    let sha = format!("{n:02x}{:038x}", u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15));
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
    }
}

fn run(account: &str, repo: &str, n: u32) -> Item {
    Item {
        id: (9000 + n).to_string(),
        title: ["build", "unused-deps", "coverage"][(n % 3) as usize].into(),
        state: ItemState::Unknown,
        labels: vec![],
        author: user(n).into(),
        assignees: vec![],
        updated: FETCHED - 900 * i64::from(n),
        comments: 0,
        ci: if n == 0 && repo == MAIN_REPO { Ci::Failed } else { Ci::Passed },
        url: format!("{}/{repo}/actions/runs/{}", base_url(account), 9000 + n),
        head: "main".into(),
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
        && f.labels.iter().all(|l| item.labels.iter().any(|x| x.name == *l))
        && (f.query.is_empty() || item.title.to_lowercase().contains(&f.query.to_lowercase()))
}

fn hostile_body() -> String {
    "Plain start.\n<script>alert(1)</script> and <details><summary>x</summary></details>\n\n[[Private note]] and ![[@Library/secret.png]]\n\n![tracking](https://tracker.example.test/pixel.png)\n\n[a file](file:///etc/passwd) and [run](javascript:alert(1)) and https://example.test/ok\n\ntext with \u{202E}reversed\u{202C} and \u{200B}zero width\u{7}bell\n\n```\n<b>code stays text</b>\n```".into()
}

fn wide_body() -> String {
    let words = "one long line of words that has to wrap inside the pane and never push it wider than the person made it ".repeat(4);
    let path = "/home/ada/workspace/projects/shale/crates/shale-addon-forge/src/github/very_long_module_name/another_long_directory_name/file_with_a_long_name.rs".repeat(2);
    format!("## Problem {words}\n\n- {words}\n- {path}\n\n> {words}\n\nA path {path} in a paragraph.\n\n```\n{path} {words}\n```")
}

fn detail_of(account: &str, repo: &str, kind: ItemKind, id: &str) -> Option<Detail> {
    let item = all_items(account, repo, kind).into_iter().find(|i| i.id == id)?;
    let checks = match kind {
        ItemKind::Pull => vec![
            Check { name: "build".into(), ci: Ci::Passed, url: format!("{}/{repo}/actions/runs/1", base_url(account)) },
            Check { name: "lint".into(), ci: Ci::Failed, url: format!("{}/{repo}/actions/runs/2", base_url(account)) },
            Check { name: "env-tests".into(), ci: Ci::Running, url: String::new() },
        ],
        ItemKind::Commit | ItemKind::Run => vec![Check { name: "build".into(), ci: item.ci, url: item.url.clone() }],
        ItemKind::Issue => vec![],
    };
    let hostile = kind == ItemKind::Issue && id == HOSTILE;
    Some(Detail {
        body: if hostile {
            hostile_body()
        } else if kind == ItemKind::Issue && id == WIDE {
            wide_body()
        } else {
            format!("The body of {id}.\n\n- a list item\n- another with `code` and a [link](https://example.test/a)\n\n## Steps\n\n1. open the list\n2. press **j**")
        },
        body_truncated: false,
        created: item.updated - 86_400,
        milestone: if id == "1" { "0.9.0".into() } else { String::new() },
        message: if kind == ItemKind::Commit { format!("{}\n\nThe whole message of the commit, with a second paragraph.", item.title) } else { String::new() },
        checks,
        item,
    })
}

fn comments_of(item: &Item, page: u32) -> (Vec<Comment>, Option<u32>) {
    let all = item.comments as usize;
    let per = PER_PAGE as usize;
    let from = (page.max(1) as usize - 1) * per;
    let to = (from + per).min(all);
    let list = (from..to).map(|i| Comment { id: format!("c{i}"), author: user(i as u32).into(), body: format!("Comment {} on {}.", i + 1, item.id), body_truncated: false, created: item.updated - 3000 + i as i64 * 60 }).collect();
    (list, (to < all).then_some(page.max(1) + 1))
}

fn repos_of(account: &str) -> Vec<Repo> {
    let names: &[&str] = if account == GITHUB { &["ada/notes-app", "ada/dotfiles"] } else { &[MAIN_REPO, "ada/docs", "ada/website"] };
    names
        .iter()
        .map(|n| Repo {
            full_name: (*n).into(),
            description: format!("The repository {n}"),
            open_issues: all_items(account, n, ItemKind::Issue).iter().filter(|i| i.state == ItemState::Open).count() as u32,
            open_pulls: all_items(account, n, ItemKind::Pull).iter().filter(|i| i.state == ItemState::Open).count() as u32,
        })
        .collect()
}

/// The made-up source. It answers in `command`; `poll` hands the answers out.
pub struct FakeSource {
    out: Vec<ForgeUpdate>,
    wake: Waker,
    /// Every command it was given, in order.
    pub log: Arc<Mutex<Vec<ForgeCommand>>>,
}

impl FakeSource {
    pub fn new(wake: Waker) -> FakeSource {
        FakeSource { out: Vec::new(), wake, log: Arc::default() }
    }

    fn answer(&mut self, cmd: &ForgeCommand) -> Vec<ForgeUpdate> {
        match cmd {
            ForgeCommand::Branches { account, repo, page } => vec![ForgeUpdate::Branches { account: account.clone(), repo: repo.clone(), page: *page, branches: vec!["main".into(), "feature/topic".into()], next_page: None }],
            ForgeCommand::Repos { account, .. } => vec![ForgeUpdate::Repos { account: account.clone(), repos: repos_of(account) }],
            ForgeCommand::List(key) => {
                let all: Vec<Item> = all_items(&key.r.account, &key.r.repo, key.r.kind).into_iter().filter(|i| matches(i, &key.filter, key.r.kind)).collect();
                let per = PER_PAGE as usize;
                let from = (key.page.max(1) as usize - 1) * per;
                let items: Vec<Item> = all.iter().skip(from).take(per).cloned().collect();
                let next = (from + per < all.len()).then_some(key.page.max(1) + 1);
                vec![ForgeUpdate::List { key: key.clone(), items, next_page: next, total: Some(all.len() as u64), stale: false, fetched: FETCHED }]
            }
            ForgeCommand::Item(key) => match detail_of(&key.r.account, &key.r.repo, key.r.kind, &key.id) {
                Some(d) => {
                    let (comments, next_page) = comments_of(&d.item, 1);
                    vec![ForgeUpdate::Item { key: key.clone(), detail: Box::new(d), comments, next_page, stale: false, fetched: FETCHED }]
                }
                None => vec![ForgeUpdate::Failed { what: Failed::Item(key.clone()), why: "There is no such item.".into() }],
            },
            ForgeCommand::Comments { key, page } => match detail_of(&key.r.account, &key.r.repo, key.r.kind, &key.id) {
                Some(d) => {
                    let (comments, next_page) = comments_of(&d.item, *page);
                    vec![ForgeUpdate::Comments { key: key.clone(), comments, next_page }]
                }
                None => vec![ForgeUpdate::Failed { what: Failed::Comments(key.clone()), why: "There is no such item.".into() }],
            },
            ForgeCommand::Runs { account, repo } => vec![ForgeUpdate::Runs { account: account.clone(), repo: repo.clone(), items: all_items(account, repo, ItemKind::Run) }],
            ForgeCommand::View { .. } => vec![],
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
