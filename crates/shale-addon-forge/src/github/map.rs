//! GitHub's JSON as the plain types of the protocol (FRG-108, FRG-110). Every one-line field goes through `sanitize::line` and every body through `sanitize::body`, so what
//! comes out passes the checks of the protocol crate whatever the forge sent; a missing or mistyped field gives that item an "unreadable item" row and never stops the page
//! (FRG-015).

use crate::parse::{count, text};
use crate::sanitize;
use serde_json::Value;
use shale_source_protocol::{
    ForgeCiState, ForgeComment, ForgeCommitInfo, ForgeCommitStatus, ForgeItem, ForgeItemDetail, ForgeItemKind, ForgeItemState, ForgeJob, ForgeLabel, ForgeReaction, ForgeRepo, ForgeRun, ForgeUser, FORGE_REACTIONS, MAX_FORGE_ASSIGNEES,
    MAX_FORGE_JOBS, MAX_FORGE_LABEL, MAX_FORGE_LABELS, MAX_FORGE_LINE, MAX_FORGE_TITLE,
};

/// The title of an item the helper could not read (FRG-015).
pub const UNREADABLE: &str = "(unreadable item)";

/// Where an item belongs: the account and the repository.
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub account: &'a str,
    pub repo: &'a str,
}

fn user(v: &Value) -> Option<ForgeUser> {
    let login = sanitize::line(text(v, "login"), MAX_FORGE_LINE);
    (!login.is_empty()).then(|| ForgeUser { login, display_name: sanitize::line(text(v, "name"), MAX_FORGE_LINE), avatar_url: sanitize::url(text(v, "avatar_url")) })
}

fn labels(v: &Value) -> Vec<ForgeLabel> {
    let Some(list) = v.get("labels").and_then(Value::as_array) else { return vec![] };
    let named = |l: &Value| {
        let name = sanitize::line(if l.is_string() { l.as_str().unwrap_or("") } else { text(l, "name") }, MAX_FORGE_LABEL);
        (!name.is_empty()).then(|| ForgeLabel { name, colour: sanitize::colour(text(l, "color")) })
    };
    list.iter().filter_map(named).take(MAX_FORGE_LABELS).collect()
}

fn reactions(v: &Value) -> Vec<ForgeReaction> {
    FORGE_REACTIONS.iter().filter_map(|name| v.get("reactions").map(|r| count(r, name)).filter(|n| *n > 0).map(|n| ForgeReaction { content: (*name).to_string(), count: n, mine: false })).collect()
}

fn present(v: &Value, key: &str) -> bool {
    v.get(key).is_some_and(|x| !x.is_null())
}

fn number(v: &Value) -> Result<String, String> {
    v.get("number").and_then(Value::as_u64).map(|n| n.to_string()).ok_or_else(|| "an item without a number".to_string())
}

fn state_of(v: &Value, kind: ForgeItemKind) -> ForgeItemState {
    let closed = text(v, "state") == "closed";
    match kind {
        ForgeItemKind::Pull if present(v, "merged_at") => ForgeItemState::Merged,
        ForgeItemKind::Pull if v.get("draft").and_then(Value::as_bool) == Some(true) && !closed => ForgeItemState::Draft,
        _ if closed => ForgeItemState::Closed,
        _ => ForgeItemState::Open,
    }
}

fn branch(v: &Value, key: &str) -> Option<String> {
    let name = sanitize::line(text(v.get(key).unwrap_or(&Value::Null), "ref"), MAX_FORGE_LINE);
    (!name.is_empty()).then_some(name)
}

/// The commit a pull request is at: `head.sha`, when it is a commit id.
fn head_sha(v: &Value) -> Option<String> {
    let sha = sanitize::sha(text(v.get("head").unwrap_or(&Value::Null), "sha"));
    (!sha.is_empty()).then_some(sha)
}

/// A row of an issue list, a pull request list or a search (`kind` says which).
pub fn item(ctx: Ctx, v: &Value, kind: ForgeItemKind) -> Result<ForgeItem, String> {
    let id = number(v)?;
    let assignees = v.get("assignees").and_then(Value::as_array).map(|a| a.iter().filter_map(user).take(MAX_FORGE_ASSIGNEES).collect()).unwrap_or_default();
    Ok(ForgeItem {
        account: ctx.account.to_string(),
        repo: ctx.repo.to_string(),
        kind,
        id,
        title: sanitize::line(text(v, "title"), MAX_FORGE_TITLE),
        state: state_of(v, kind),
        labels: labels(v),
        author: v.get("user").and_then(user),
        assignees,
        updated: sanitize::time(text(v, "updated_at")),
        comment_count: count(v, "comments"),
        ci: ForgeCiState::None,
        url: sanitize::url(text(v, "html_url")),
        draft: kind == ForgeItemKind::Pull && v.get("draft").and_then(Value::as_bool) == Some(true),
        head: if kind == ForgeItemKind::Pull { branch(v, "head") } else { None },
        base: if kind == ForgeItemKind::Pull { branch(v, "base") } else { None },
        head_sha: if kind == ForgeItemKind::Pull { head_sha(v) } else { None },
    })
}

/// The row that stands for an item the helper could not read (FRG-015): it has an id, so the page keeps its place.
pub fn unreadable(ctx: Ctx, kind: ForgeItemKind, page: u32, index: usize) -> ForgeItem {
    ForgeItem {
        account: ctx.account.to_string(),
        repo: ctx.repo.to_string(),
        kind,
        id: format!("unreadable-{page}-{index}"),
        title: UNREADABLE.to_string(),
        state: ForgeItemState::Unknown,
        labels: vec![],
        author: None,
        assignees: vec![],
        updated: String::new(),
        comment_count: 0,
        ci: ForgeCiState::None,
        url: String::new(),
        draft: false,
        head: None,
        base: None,
        head_sha: None,
    }
}

/// An issue or a pull request with its body (the list and the item answers of GitHub both hold it).
pub fn detail(ctx: Ctx, v: &Value, kind: ForgeItemKind) -> Result<ForgeItemDetail, String> {
    let (body_markdown, body_truncated) = sanitize::body(text(v, "body"));
    let closed = sanitize::time(text(v, "closed_at"));
    Ok(ForgeItemDetail {
        item: item(ctx, v, kind)?,
        body_markdown,
        body_truncated,
        created: sanitize::time(text(v, "created_at")),
        closed_at: (!closed.is_empty()).then_some(closed),
        merged: present(v, "merged_at"),
        reactions: reactions(v),
        milestone: v.get("milestone").map(|m| sanitize::line(text(m, "title"), MAX_FORGE_TITLE)).filter(|m| !m.is_empty()),
        commit: None,
    })
}

/// A comment of an issue, a pull request or a commit.
pub fn comment(v: &Value) -> Result<ForgeComment, String> {
    let id = v.get("id").and_then(Value::as_u64).map(|n| n.to_string()).ok_or_else(|| "a comment without an id".to_string())?;
    let (body_markdown, body_truncated) = sanitize::body(text(v, "body"));
    Ok(ForgeComment {
        id,
        author: v.get("user").and_then(user),
        body_markdown,
        body_truncated,
        created: sanitize::time(text(v, "created_at")),
        updated: sanitize::time(text(v, "updated_at")),
        reactions: reactions(v),
        url: sanitize::url(text(v, "html_url")),
    })
}

fn first_line(message: &str) -> &str {
    message.lines().next().unwrap_or("")
}

/// A row of a commit list or a commit.
pub fn commit_item(ctx: Ctx, v: &Value) -> Result<ForgeItem, String> {
    let sha = sanitize::line(text(v, "sha"), 64);
    if sha.is_empty() {
        return Err("a commit without a sha".into());
    }
    let commit = v.get("commit").unwrap_or(&Value::Null);
    let by = commit.get("author").unwrap_or(&Value::Null);
    let author = v.get("author").and_then(user).or_else(|| {
        let name = sanitize::line(text(by, "name"), MAX_FORGE_LINE);
        (!name.is_empty()).then(|| ForgeUser { login: name, display_name: String::new(), avatar_url: String::new() })
    });
    Ok(ForgeItem {
        account: ctx.account.to_string(),
        repo: ctx.repo.to_string(),
        kind: ForgeItemKind::Commit,
        id: sha,
        title: sanitize::line(first_line(text(commit, "message")), MAX_FORGE_TITLE),
        state: ForgeItemState::Open,
        labels: vec![],
        author,
        assignees: vec![],
        updated: sanitize::time(text(by, "date")),
        comment_count: count(commit, "comment_count"),
        ci: ForgeCiState::None,
        url: sanitize::url(text(v, "html_url")),
        draft: false,
        head: None,
        base: None,
        head_sha: None,
    })
}

/// A commit with its message and what it changed.
pub fn commit_detail(ctx: Ctx, v: &Value) -> Result<ForgeItemDetail, String> {
    let item = commit_item(ctx, v)?;
    let message = text(v.get("commit").unwrap_or(&Value::Null), "message");
    let (whole, _) = sanitize::body(message);
    let (rest, body_truncated) = sanitize::body(message.split_once('\n').map_or("", |(_, rest)| rest.trim_start_matches(['\r', '\n'])));
    let stats = v.get("stats").unwrap_or(&Value::Null);
    let files = v.get("files").and_then(Value::as_array).map_or(0, Vec::len);
    Ok(ForgeItemDetail {
        created: item.updated.clone(),
        item,
        body_markdown: rest,
        body_truncated,
        closed_at: None,
        merged: false,
        reactions: vec![],
        milestone: None,
        commit: Some(ForgeCommitInfo { message: whole, additions: count(stats, "additions"), deletions: count(stats, "deletions"), files_changed: u32::try_from(files).unwrap_or(u32::MAX) }),
    })
}

/// The state of a CI run or check run from GitHub's `status` and `conclusion`.
pub fn ci_of_run(status: &str, conclusion: &str) -> ForgeCiState {
    match (status, conclusion) {
        ("completed", "success" | "neutral") => ForgeCiState::Success,
        ("completed", "failure" | "timed_out" | "startup_failure" | "action_required") => ForgeCiState::Failure,
        ("completed", "cancelled") => ForgeCiState::Cancelled,
        ("completed", "skipped") => ForgeCiState::Skipped,
        ("in_progress", _) => ForgeCiState::Running,
        ("queued" | "waiting" | "requested" | "pending", _) => ForgeCiState::Pending,
        _ => ForgeCiState::Unknown,
    }
}

/// The state of a commit status (`success`, `failure`, `error`, `pending`).
pub fn ci_of_status(state: &str) -> ForgeCiState {
    match state {
        "success" => ForgeCiState::Success,
        "failure" | "error" => ForgeCiState::Failure,
        "pending" => ForgeCiState::Pending,
        _ => ForgeCiState::Unknown,
    }
}

/// How long a run took, from its two times: none while it is pending or running (the second time is then only its last change) and none when the forge gives no usable pair.
pub fn ran_for(status: ForgeCiState, started: &str, ended: &str) -> Option<u64> {
    if matches!(status, ForgeCiState::Pending | ForgeCiState::Running | ForgeCiState::Unknown) {
        return None;
    }
    crate::clock::seconds_between(started, ended)
}

/// One CI run (a workflow run) of a repository.
pub fn run(v: &Value) -> Result<ForgeRun, String> {
    let id = v.get("id").and_then(Value::as_u64).map(|n| n.to_string()).ok_or_else(|| "a run without an id".to_string())?;
    let url = sanitize::url(text(v, "html_url"));
    let status = ci_of_run(text(v, "status"), text(v, "conclusion"));
    let started = sanitize::time(text(v, "run_started_at"));
    Ok(ForgeRun {
        id,
        name: sanitize::line(text(v, "name"), MAX_FORGE_TITLE),
        branch: sanitize::line(text(v, "head_branch"), MAX_FORGE_LINE),
        event: sanitize::line(text(v, "event"), MAX_FORGE_LINE),
        status,
        duration_s: ran_for(status, &started, text(v, "updated_at")),
        started,
        jobs: vec![],
        url,
        sha: sanitize::sha(text(v, "head_sha")),
    })
}

/// One job of a run (`/actions/runs/{id}/jobs`): GitHub and Gitea name it by `name`, `status` and `conclusion` and its page by `html_url`. A job with no name is left out.
pub fn job(v: &Value) -> Option<ForgeJob> {
    let name = sanitize::line(text(v, "name"), MAX_FORGE_TITLE);
    (!name.is_empty()).then(|| ForgeJob { id: crate::parse::job_id(v, "id"), name, ci: ci_of_run(text(v, "status"), text(v, "conclusion")), url: sanitize::url(text(v, "html_url")) })
}

/// The jobs of a run from the `jobs` of its answer: only the latest attempt of a job counts (the same name, the highest `run_attempt`; one without a number is attempt 1), in the
/// order the forge lists them, at most [`MAX_FORGE_JOBS`].
pub fn jobs(list: &[Value]) -> Vec<ForgeJob> {
    let attempt = |v: &Value| v.get("run_attempt").or_else(|| v.get("attempt")).and_then(Value::as_u64).unwrap_or(1);
    latest_attempts(list, |v| sanitize::line(text(v, "name"), MAX_FORGE_TITLE), attempt, job)
}

/// The latest attempt of each named element of `list`: the first place a name has keeps its place, an element of a higher attempt replaces it.
pub fn latest_attempts(list: &[Value], name_of: impl Fn(&Value) -> String, attempt_of: impl Fn(&Value) -> u64, make: impl Fn(&Value) -> Option<ForgeJob>) -> Vec<ForgeJob> {
    let mut best: Vec<(String, u64, Option<ForgeJob>)> = Vec::new();
    for v in list {
        let (name, attempt) = (name_of(v), attempt_of(v));
        match best.iter().position(|(n, _, _)| *n == name) {
            Some(at) if attempt > best[at].1 => best[at] = (name, attempt, make(v)),
            Some(_) => {}
            None => best.push((name, attempt, make(v))),
        }
    }
    best.into_iter().filter_map(|(_, _, job)| job).take(MAX_FORGE_JOBS).collect()
}

/// A run as a row of a list.
pub fn run_item(ctx: Ctx, run: &ForgeRun) -> ForgeItem {
    ForgeItem {
        account: ctx.account.to_string(),
        repo: ctx.repo.to_string(),
        kind: ForgeItemKind::Run,
        id: run.id.clone(),
        title: run.name.clone(),
        state: ForgeItemState::Open,
        labels: vec![],
        author: None,
        assignees: vec![],
        updated: run.started.clone(),
        comment_count: 0,
        ci: run.status,
        url: run.url.clone(),
        draft: false,
        head: None,
        base: (!run.branch.is_empty()).then(|| run.branch.clone()),
        head_sha: (!run.sha.is_empty()).then(|| run.sha.clone()),
    }
}

/// One entry of the CI list of a commit: a status or a check run, by the name `context`.
pub fn status(context: &str, ci: ForgeCiState, description: &str, url: &str) -> Option<ForgeCommitStatus> {
    let context = sanitize::line(context, MAX_FORGE_TITLE);
    (!context.is_empty()).then(|| ForgeCommitStatus { context, ci, description: sanitize::line(description, MAX_FORGE_TITLE), url: sanitize::url(url) })
}

/// A repository.
pub fn repo(account: &str, v: &Value) -> Result<ForgeRepo, String> {
    let full_name = text(v, "full_name");
    if !crate::account::repo_name_ok(full_name) {
        return Err("a repository without a usable name".into());
    }
    Ok(ForgeRepo {
        account: account.to_string(),
        full_name: full_name.to_string(),
        description: sanitize::line(text(v, "description"), MAX_FORGE_TITLE),
        default_branch: sanitize::line(text(v, "default_branch"), MAX_FORGE_LINE),
        private: v.get("private").and_then(Value::as_bool).unwrap_or(false),
        archived: v.get("archived").and_then(Value::as_bool).unwrap_or(false),
        url: sanitize::url(text(v, "html_url")),
        open_issues: None,
        open_pulls: None,
        updated: sanitize::time(text(v, "updated_at")),
    })
}

/// The repository an item of a search belongs to: the last two parts of its `repository_url` (`…/repos/owner/name`).
pub fn repo_of_url(v: &Value) -> Option<String> {
    let url = text(v, "repository_url");
    let name = url.split_once("/repos/").map(|(_, r)| r)?;
    crate::account::repo_name_ok(name).then(|| name.to_string())
}

/// The state of the commit as a whole from its entries: a failure is a failure, anything unfinished is pending, all passed is success, none is none.
pub fn combined(entries: &[ForgeCommitStatus]) -> ForgeCiState {
    let any = |s: ForgeCiState| entries.iter().any(|e| e.ci == s);
    let decided: Vec<&ForgeCommitStatus> = entries.iter().filter(|e| e.ci != ForgeCiState::Skipped).collect();
    if decided.is_empty() {
        ForgeCiState::None
    } else if any(ForgeCiState::Failure) {
        ForgeCiState::Failure
    } else if any(ForgeCiState::Running) || any(ForgeCiState::Pending) || any(ForgeCiState::Unknown) {
        ForgeCiState::Pending
    } else if any(ForgeCiState::Cancelled) {
        ForgeCiState::Cancelled
    } else {
        ForgeCiState::Success
    }
}
