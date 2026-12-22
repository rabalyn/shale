//! GitLab's JSON as the plain types of the protocol (FRG-170, FRG-174, FRG-175). GitLab names an issue or a merge request by its `iid` (the number inside the project), a user
//! by `username`, a comment `body` of a note (a note GitLab made itself has `system: true` and is no comment), and its labels as plain names or, with
//! `with_labels_details`, as objects with a colour. Every one-line field goes through `sanitize::line` and every body through `sanitize::body`, so what comes out passes the
//! checks of the protocol crate whatever the forge sent; a missing or mistyped field gives that item an "unreadable item" row and never stops the page (FRG-015).

use crate::parse::{count, text};
use crate::sanitize;
use serde_json::Value;
use shale_source_protocol::{
    ForgeCiState, ForgeComment, ForgeCommitInfo, ForgeCommitStatus, ForgeItem, ForgeItemDetail, ForgeItemKind, ForgeItemState, ForgeJob, ForgeLabel, ForgeReaction, ForgeRepo, ForgeRun, ForgeUser, FORGE_REACTIONS, MAX_FORGE_ASSIGNEES,
    MAX_FORGE_LABEL, MAX_FORGE_LABELS, MAX_FORGE_LINE, MAX_FORGE_REACTIONS, MAX_FORGE_TITLE,
};

/// The title of an item the helper could not read (FRG-015).
pub const UNREADABLE: &str = "(unreadable item)";

/// Where an item belongs: the account and the project (its `group/subgroup/project` path).
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub account: &'a str,
    pub repo: &'a str,
}

fn user(v: &Value) -> Option<ForgeUser> {
    let login = sanitize::line(text(v, "username"), MAX_FORGE_LINE);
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

/// The reaction an emoji of GitLab stands for, else the emoji's own (cleaned) name.
fn reaction_name(emoji: &str) -> String {
    let known = match emoji {
        "thumbsup" => "+1",
        "thumbsdown" => "-1",
        "smile" | "laughing" | "grinning" | "smiley" => "laugh",
        "tada" => "hooray",
        other => FORGE_REACTIONS.iter().copied().find(|r| *r == other).unwrap_or(""),
    };
    if known.is_empty() {
        sanitize::line(emoji, 40)
    } else {
        known.to_string()
    }
}

/// The reactions of an item from its award emoji (one entry per person and emoji), counted per reaction in the order they first appear.
pub fn reactions_of_awards(awards: &[Value]) -> Vec<ForgeReaction> {
    let mut out: Vec<ForgeReaction> = Vec::new();
    for name in awards.iter().map(|a| reaction_name(text(a, "name"))).filter(|n| !n.is_empty()) {
        match out.iter().position(|r| r.content == name) {
            Some(i) => out[i].count += 1,
            None if out.len() < MAX_FORGE_REACTIONS => out.push(ForgeReaction { content: name, count: 1, mine: false }),
            None => {}
        }
    }
    out
}

/// [`reactions_of_awards`] with `mine` set for the reactions that `login` gave (the awards of a write's target, which list who gave each).
pub fn reactions_with_mine(awards: &[Value], login: &str) -> Vec<ForgeReaction> {
    let mut out = reactions_of_awards(awards);
    for r in &mut out {
        r.mine = awards.iter().any(|a| reaction_name(text(a, "name")) == r.content && a.get("user").is_some_and(|u| text(u, "username").eq_ignore_ascii_case(login)));
    }
    out
}

/// What a list answer says of the reactions: the counts of thumbs up and down.
fn votes(v: &Value) -> Vec<ForgeReaction> {
    [("+1", "upvotes"), ("-1", "downvotes")].iter().filter_map(|(name, key)| Some(count(v, key)).filter(|n| *n > 0).map(|n| ForgeReaction { content: (*name).to_string(), count: n, mine: false })).collect()
}

fn present(v: &Value, key: &str) -> bool {
    v.get(key).is_some_and(|x| !x.is_null())
}

fn iid(v: &Value) -> Result<String, String> {
    v.get("iid").and_then(Value::as_u64).map(|n| n.to_string()).ok_or_else(|| "an item without an iid".to_string())
}

fn state_of(v: &Value, kind: ForgeItemKind) -> ForgeItemState {
    let state = text(v, "state");
    match kind {
        ForgeItemKind::Pull if state == "merged" || present(v, "merged_at") => ForgeItemState::Merged,
        ForgeItemKind::Pull if state == "opened" && (v.get("draft").and_then(Value::as_bool) == Some(true) || v.get("work_in_progress").and_then(Value::as_bool) == Some(true)) => ForgeItemState::Draft,
        _ if state == "closed" || state == "locked" => ForgeItemState::Closed,
        _ => ForgeItemState::Open,
    }
}

fn branch(v: &Value, key: &str) -> Option<String> {
    let name = sanitize::line(text(v, key), MAX_FORGE_LINE);
    (!name.is_empty()).then_some(name)
}

/// A row of an issue list, a merge request list or a search (`kind` says which; a merge request is a pull).
pub fn item(ctx: Ctx, v: &Value, kind: ForgeItemKind) -> Result<ForgeItem, String> {
    let id = iid(v)?;
    let assignees = v.get("assignees").and_then(Value::as_array).map(|a| a.iter().filter_map(user).take(MAX_FORGE_ASSIGNEES).collect()).unwrap_or_default();
    let pull = kind == ForgeItemKind::Pull;
    Ok(ForgeItem {
        account: ctx.account.to_string(),
        repo: ctx.repo.to_string(),
        kind,
        id,
        title: sanitize::line(text(v, "title"), MAX_FORGE_TITLE),
        state: state_of(v, kind),
        labels: labels(v),
        author: v.get("author").and_then(user),
        assignees,
        updated: sanitize::time(text(v, "updated_at")),
        comment_count: count(v, "user_notes_count"),
        ci: ForgeCiState::None,
        url: sanitize::url(text(v, "web_url")),
        draft: pull && state_of(v, kind) == ForgeItemState::Draft,
        head: if pull { branch(v, "source_branch") } else { None },
        base: if pull { branch(v, "target_branch") } else { None },
        head_sha: if pull { Some(sanitize::sha(text(v, "sha"))).filter(|s| !s.is_empty()) } else { None },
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

/// An issue or a merge request with its body (`description`; the list and the item answers of GitLab both hold it).
pub fn detail(ctx: Ctx, v: &Value, kind: ForgeItemKind) -> Result<ForgeItemDetail, String> {
    let (body_markdown, body_truncated) = sanitize::body(text(v, "description"));
    let closed = sanitize::time(text(v, "closed_at"));
    let item = item(ctx, v, kind)?;
    Ok(ForgeItemDetail {
        merged: item.state == ForgeItemState::Merged,
        item,
        body_markdown,
        body_truncated,
        created: sanitize::time(text(v, "created_at")),
        closed_at: (!closed.is_empty()).then_some(closed),
        reactions: votes(v),
        milestone: v.get("milestone").map(|m| sanitize::line(text(m, "title"), MAX_FORGE_TITLE)).filter(|m| !m.is_empty()),
        commit: None,
    })
}

/// A comment from a note of an issue or a merge request; `None` for a note GitLab wrote itself (a label change, "closed", a changed description: `system`, FRG-175), which is
/// no comment of a person.
pub fn note(v: &Value, web: &str) -> Option<Result<ForgeComment, String>> {
    if v.get("system").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    Some(note_of_person(v, web))
}

fn note_of_person(v: &Value, web: &str) -> Result<ForgeComment, String> {
    let id = v.get("id").and_then(Value::as_u64).map(|n| n.to_string()).ok_or_else(|| "a note without an id".to_string())?;
    let (body_markdown, body_truncated) = sanitize::body(text(v, "body"));
    Ok(ForgeComment {
        url: sanitize::url(&format!("{web}#note_{id}")),
        id,
        author: v.get("author").and_then(user),
        body_markdown,
        body_truncated,
        created: sanitize::time(text(v, "created_at")),
        updated: sanitize::time(text(v, "updated_at")),
        reactions: vec![],
    })
}

/// A comment of a commit (GitLab gives it no id: the page and the place in it name it).
pub fn commit_comment(v: &Value, page: u32, index: usize) -> ForgeComment {
    let (body_markdown, body_truncated) = sanitize::body(text(v, "note"));
    ForgeComment { id: format!("c{page}-{index}"), author: v.get("author").and_then(user), body_markdown, body_truncated, created: sanitize::time(text(v, "created_at")), updated: String::new(), reactions: vec![], url: String::new() }
}

fn first_line(message: &str) -> &str {
    message.lines().next().unwrap_or("")
}

/// A row of a commit list or a commit.
pub fn commit_item(ctx: Ctx, v: &Value) -> Result<ForgeItem, String> {
    let sha = sanitize::line(text(v, "id"), 64);
    if sha.is_empty() {
        return Err("a commit without an id".into());
    }
    let name = sanitize::line(text(v, "author_name"), MAX_FORGE_LINE);
    let title = if text(v, "title").is_empty() { first_line(text(v, "message")) } else { text(v, "title") };
    Ok(ForgeItem {
        account: ctx.account.to_string(),
        repo: ctx.repo.to_string(),
        kind: ForgeItemKind::Commit,
        id: sha,
        title: sanitize::line(title, MAX_FORGE_TITLE),
        state: ForgeItemState::Open,
        labels: vec![],
        author: (!name.is_empty()).then(|| ForgeUser { login: name, display_name: String::new(), avatar_url: String::new() }),
        assignees: vec![],
        updated: sanitize::time(text(v, "committed_date")),
        comment_count: 0,
        ci: ci_of_status(text(v, "status")),
        url: sanitize::url(text(v, "web_url")),
        draft: false,
        head: None,
        base: None,
        head_sha: None,
    })
}

/// A commit with its message and its size (`?stats=true`); GitLab's commit answer does not count the files.
pub fn commit_detail(ctx: Ctx, v: &Value) -> Result<ForgeItemDetail, String> {
    let item = commit_item(ctx, v)?;
    let message = text(v, "message");
    let (whole, _) = sanitize::body(message);
    let (rest, body_truncated) = sanitize::body(message.split_once('\n').map_or("", |(_, rest)| rest.trim_start_matches(['\r', '\n'])));
    let stats = v.get("stats").unwrap_or(&Value::Null);
    Ok(ForgeItemDetail {
        created: item.updated.clone(),
        item,
        body_markdown: rest,
        body_truncated,
        closed_at: None,
        merged: false,
        reactions: vec![],
        milestone: None,
        commit: Some(ForgeCommitInfo { message: whole, additions: count(stats, "additions"), deletions: count(stats, "deletions"), files_changed: None }),
    })
}

/// The state of a pipeline, a job or a commit status (GitLab words them alike).
pub fn ci_of_status(status: &str) -> ForgeCiState {
    match status {
        "success" => ForgeCiState::Success,
        "failed" => ForgeCiState::Failure,
        "running" => ForgeCiState::Running,
        "pending" | "created" | "waiting_for_resource" | "preparing" | "scheduled" | "manual" => ForgeCiState::Pending,
        "canceled" | "canceling" => ForgeCiState::Cancelled,
        "skipped" => ForgeCiState::Skipped,
        "" => ForgeCiState::None,
        _ => ForgeCiState::Unknown,
    }
}

/// One pipeline of a project (a commit status posted from outside makes one too). `duration` is what GitLab measured; without it a finished pipeline is the time from its start to
/// its last change.
pub fn run(v: &Value) -> Result<ForgeRun, String> {
    let id = v.get("id").and_then(Value::as_u64).map(|n| n.to_string()).ok_or_else(|| "a pipeline without an id".to_string())?;
    let name = sanitize::line(text(v, "name"), MAX_FORGE_TITLE);
    let status = ci_of_status(text(v, "status"));
    let started = sanitize::time(text(v, "created_at"));
    let measured = v.get("duration").and_then(Value::as_u64);
    let finished = !matches!(status, ForgeCiState::Pending | ForgeCiState::Running | ForgeCiState::Unknown);
    Ok(ForgeRun {
        name: if name.is_empty() { format!("Pipeline #{id}") } else { name },
        id,
        branch: sanitize::line(text(v, "ref"), MAX_FORGE_LINE),
        event: sanitize::line(text(v, "source"), MAX_FORGE_LINE),
        status,
        duration_s: if finished { measured.or_else(|| crate::clock::seconds_between(&started, text(v, "updated_at"))) } else { None },
        started,
        jobs: vec![],
        url: sanitize::url(text(v, "web_url")),
        sha: sanitize::sha(text(v, "sha")),
    })
}

/// A job of a pipeline.
pub fn job(v: &Value) -> Option<ForgeJob> {
    let name = sanitize::line(text(v, "name"), MAX_FORGE_TITLE);
    (!name.is_empty()).then(|| ForgeJob { id: crate::parse::job_id(v, "id"), name, ci: ci_of_status(text(v, "status")), url: sanitize::url(text(v, "web_url")) })
}

/// A pipeline as a row of a list.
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

/// One entry of the CI list of a commit: a status posted to it, by its `name`.
pub fn status(v: &Value) -> Option<ForgeCommitStatus> {
    let context = sanitize::line(text(v, "name"), MAX_FORGE_TITLE);
    (!context.is_empty()).then(|| ForgeCommitStatus { context, ci: ci_of_status(text(v, "status")), description: sanitize::line(text(v, "description"), MAX_FORGE_TITLE), url: sanitize::url(text(v, "target_url")) })
}

/// A project as a repository.
pub fn repo(account: &str, v: &Value) -> Result<ForgeRepo, String> {
    let full_name = text(v, "path_with_namespace");
    if !crate::account::repo_name_ok(full_name) {
        return Err("a project without a usable path".into());
    }
    Ok(ForgeRepo {
        account: account.to_string(),
        full_name: full_name.to_string(),
        description: sanitize::line(text(v, "description"), MAX_FORGE_TITLE),
        default_branch: sanitize::line(text(v, "default_branch"), MAX_FORGE_LINE),
        private: text(v, "visibility") != "public",
        archived: v.get("archived").and_then(Value::as_bool).unwrap_or(false),
        url: sanitize::url(text(v, "web_url")),
        open_issues: crate::parse::count_opt(v, "open_issues_count"),
        open_pulls: None,
        updated: sanitize::time(text(v, "last_activity_at")),
    })
}

/// The state of the commit as a whole from its entries: a failure is a failure, anything unfinished is pending, all passed is success, none is none.
pub fn combined(entries: &[ForgeCommitStatus]) -> ForgeCiState {
    let any = |s: ForgeCiState| entries.iter().any(|e| e.ci == s);
    if entries.iter().all(|e| e.ci == ForgeCiState::Skipped) {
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
