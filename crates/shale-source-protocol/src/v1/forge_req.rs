//! The requests of the forge of protocol 1.3 (#1329, EXT-301, EXT-302, EXT-303, ADR-0081): the method names, the params and answers of the reads, the typed
//! `forge/act` for the writes, and the notification `forge/changed`. The model is in `forge`. [`ForgeSupport`] says whether two sides agreed on the feature.
//!
//! A read is answered at once from the add-on's cache when it is warm; `stale` says the data is older than its time to live and a refresh is on its way
//! (the host hears of the result by `forge/changed`), and `fetched_at` says when the data came from the forge. `invoke` is not used for the forge.

use super::forge::*;
use super::hello::{feature, Negotiated, ProtocolVersion};
use crate::validate::{check_id, check_len, fail, Validate, ValidationError, MAX_ENTRIES};
use serde::{Deserialize, Serialize};

/// Host to add-on: the repositories of an account ([`ForgeReposParams`], answered with [`ForgeReposAnswer`]).
pub const FORGE_REPOS: &str = "forge/repos";
/// Host to add-on: a page of issues, pull requests, commits or runs ([`ForgeListParams`], answered with [`ForgeListAnswer`]).
pub const FORGE_LIST: &str = "forge/list";
/// Host to add-on: one item with its first page of comments ([`ForgeItemParams`], answered with [`ForgeItemAnswer`]).
pub const FORGE_ITEM: &str = "forge/item";
/// Host to add-on: another page of comments ([`ForgeCommentsParams`], answered with [`ForgeCommentsAnswer`]).
pub const FORGE_COMMENTS: &str = "forge/comments";
/// Host to add-on: CI runs ([`ForgeRunsParams`], answered with [`ForgeRunsAnswer`]).
pub const FORGE_RUNS: &str = "forge/runs";
/// Host to add-on: the CI statuses of a commit ([`ForgeStatusesParams`], answered with [`ForgeStatusesAnswer`]).
pub const FORGE_STATUSES: &str = "forge/statuses";
/// Host to add-on: a search on the forge's server ([`ForgeSearchParams`], answered with [`ForgeListAnswer`]).
pub const FORGE_SEARCH: &str = "forge/search";
/// Host to add-on: what is on screen now, so it prefetches that and drops the rest ([`ForgeViewParams`], answered with [`ForgeAck`]).
pub const FORGE_VIEW: &str = "forge/view";
/// Host to add-on: a write ([`ForgeActParams`], answered with [`ForgeActAnswer`]).
pub const FORGE_ACT: &str = "forge/act";
/// Add-on to host, notification: a background refresh changed data the host shows ([`ForgeChanged`]).
pub const FORGE_CHANGED: &str = "forge/changed";

/// The requests of the forge, host to add-on. Their own list: [`methods::ALL`](super::methods::ALL) is frozen. `forge/changed` is a notification and is not in it.
pub const FORGE_BRANCHES: &str = "forge/branches";
pub const FORGE_METHODS: [&str; 10] = [FORGE_BRANCHES, FORGE_REPOS, FORGE_LIST, FORGE_ITEM, FORGE_COMMENTS, FORGE_RUNS, FORGE_STATUSES, FORGE_SEARCH, FORGE_VIEW, FORGE_ACT];

/// The most keys of one `forge/view` or one `forge/changed`.
pub const MAX_FORGE_KEYS: usize = 1000;

/// Whether two sides agreed on the forge feature (EXT-300): it counts only when both list it **and** the negotiated version is 1.3 or higher, so a 1.2
/// peer that lists the name by mistake still gets none of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForgeSupport {
    pub forge: bool,
}

impl ForgeSupport {
    pub fn of(negotiated: &Negotiated) -> ForgeSupport {
        ForgeSupport { forge: negotiated.version >= ProtocolVersion::V1_3 && negotiated.has(feature::FORGE) }
    }
}

fn one() -> u32 {
    1
}

fn per_page() -> u32 {
    30
}

fn check_page(field: &str, page: u32) -> Result<(), ValidationError> {
    if page == 0 {
        return Err(fail(field, "is 0 (pages count from 1)"));
    }
    Ok(())
}

fn check_known_kind(field: &str, kind: ForgeItemKind) -> Result<(), ValidationError> {
    if kind == ForgeItemKind::Unknown {
        return Err(fail(field, "is a kind this side does not know"));
    }
    Ok(())
}

fn check_list<T>(field: &str, items: &[T], each: impl Fn(&T) -> Result<(), ValidationError>) -> Result<(), ValidationError> {
    check_len(field, items.len(), MAX_FORGE_PAGE)?;
    items.iter().try_for_each(each)
}

fn check_keys(field: &str, keys: &[String]) -> Result<(), ValidationError> {
    check_len(field, keys.len(), MAX_FORGE_KEYS)?;
    keys.iter().try_for_each(|k| check_forge_line(field, k, MAX_FORGE_LINE * 3, false))
}

/// The empty answer of a request the add-on took (`forge/view`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeAck {}

/// The params of `forge/repos`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeReposParams {
    pub account: String,
    #[serde(default = "one")]
    pub page: u32,
}

/// The answer of `forge/repos`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeReposAnswer {
    pub repos: Vec<ForgeRepo>,
    /// The next page, when there is one.
    #[serde(default)]
    pub next_page: Option<u32>,
}

/// A page of repository branch names for the commit picker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgeBranchesParams {
    pub account: String,
    pub repo: String,
    pub page: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgeBranchesAnswer {
    pub branches: Vec<String>,
    pub next_page: Option<u32>,
}

impl Validate for ForgeBranchesParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.branches.account", &self.account)?;
        check_forge_repo("forge.branches.repo", &self.repo)?;
        check_page("forge.branches.page", self.page)
    }
}

impl Validate for ForgeBranchesAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list("forge.branches", &self.branches, |name| check_forge_line("forge.branch", name, MAX_FORGE_TITLE, false))
    }
}

/// Which state a list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeStateFilter {
    #[default]
    Open,
    Closed,
    All,
    #[serde(other)]
    Unknown,
}

/// How several checked labels are joined: an item shows when it has at least one of them (`or`, the default) or all of them (`and`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeLabelJoin {
    #[default]
    Or,
    And,
    #[serde(other)]
    Unknown,
}

/// What narrows a list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeListFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default)]
    pub state: ForgeStateFilter,
    /// Created by the account's user.
    #[serde(default)]
    pub mine: bool,
    /// Assigned to the account's user.
    #[serde(default)]
    pub assigned: bool,
    /// The account's user is asked to review.
    #[serde(default)]
    pub review_requested: bool,
    #[serde(default)]
    pub labels: Vec<String>,
    /// How `labels` are joined; `or` when left out.
    #[serde(default)]
    pub label_join: ForgeLabelJoin,
    /// Free text, searched on the forge.
    #[serde(default)]
    pub query: String,
}

impl ForgeListFilter {
    pub fn check(&self) -> Result<(), ValidationError> {
        if let Some(branch) = &self.branch {
            check_forge_line("forge.filter.branch", branch, MAX_FORGE_TITLE, false)?;
        }
        if self.state == ForgeStateFilter::Unknown {
            return Err(fail("forge.filter.state", "is a state this side does not know"));
        }
        if self.label_join == ForgeLabelJoin::Unknown {
            return Err(fail("forge.filter.label_join", "is a join this side does not know"));
        }
        check_len("forge.filter.labels", self.labels.len(), MAX_FORGE_LABELS)?;
        self.labels.iter().try_for_each(|l| check_forge_line("forge.filter.labels", l, MAX_FORGE_LABEL, false))?;
        check_forge_line("forge.filter.query", &self.query, MAX_FORGE_TITLE, true)
    }
}

/// The params of `forge/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeListParams {
    pub account: String,
    pub repo: String,
    pub kind: ForgeItemKind,
    #[serde(default)]
    pub filter: ForgeListFilter,
    #[serde(default = "one")]
    pub page: u32,
    /// 1 to [`MAX_FORGE_PAGE`]; 30 when left out.
    #[serde(default = "per_page")]
    pub per_page: u32,
}

/// The answer of `forge/list` and `forge/search`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeListAnswer {
    /// At most [`MAX_FORGE_PAGE`].
    pub items: Vec<ForgeItem>,
    #[serde(default)]
    pub next_page: Option<u32>,
    /// The whole count, when the forge says it.
    #[serde(default)]
    pub total: Option<u64>,
    /// The data is older than its time to live; a refresh is on its way and `forge/changed` follows.
    #[serde(default)]
    pub stale: bool,
    /// RFC 3339: when the data came from the forge.
    #[serde(default)]
    pub fetched_at: String,
    /// The forge could not filter this list itself (a label join it lacks, FRG-141, FRG-142): the add-on did it, so a page may be short and `total` is not exact.
    #[serde(default)]
    pub approximate: bool,
}

/// The params of `forge/item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeItemParams {
    pub account: String,
    pub repo: String,
    pub kind: ForgeItemKind,
    /// The number, the sha or the run id.
    pub id: String,
}

/// The answer of `forge/item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeItemAnswer {
    pub detail: ForgeItemDetail,
    /// The first page of the comments.
    #[serde(default)]
    pub comments: Vec<ForgeComment>,
    #[serde(default)]
    pub comments_next_page: Option<u32>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub fetched_at: String,
}

/// The params of `forge/comments`: the same item as `forge/item`, another page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeCommentsParams {
    pub account: String,
    pub repo: String,
    pub kind: ForgeItemKind,
    pub id: String,
    #[serde(default = "one")]
    pub page: u32,
}

/// The answer of `forge/comments`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeCommentsAnswer {
    pub comments: Vec<ForgeComment>,
    #[serde(default)]
    pub next_page: Option<u32>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub fetched_at: String,
}

/// The params of `forge/runs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRunsParams {
    pub account: String,
    pub repo: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default = "one")]
    pub page: u32,
}

/// The answer of `forge/runs`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRunsAnswer {
    pub runs: Vec<ForgeRun>,
    #[serde(default)]
    pub next_page: Option<u32>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub fetched_at: String,
}

/// The params of `forge/statuses`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeStatusesParams {
    pub account: String,
    pub repo: String,
    pub sha: String,
}

/// The answer of `forge/statuses`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeStatusesAnswer {
    /// The state of the commit as a whole.
    #[serde(default)]
    pub state: ForgeCiState,
    pub statuses: Vec<ForgeCommitStatus>,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub fetched_at: String,
}

/// The params of `forge/search`: answered with a [`ForgeListAnswer`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeSearchParams {
    pub account: String,
    pub query: String,
    /// Only this kind, when given.
    #[serde(default)]
    pub kind: Option<ForgeItemKind>,
    #[serde(default = "one")]
    pub page: u32,
}

/// The params of `forge/view`: the keys ([`forge_key`]) of what the window shows now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeViewParams {
    pub visible: Vec<String>,
}

/// The notification `forge/changed`: these keys were refreshed in the background and the host should ask again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeChanged {
    pub account: String,
    pub keys: Vec<String>,
}

/// Which state an issue or a pull request is set to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeOpenState {
    Open,
    Closed,
    #[serde(other)]
    Unknown,
}

/// What a reaction is put on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ForgeTarget {
    /// The issue or pull request itself.
    Item { kind: ForgeItemKind, number: u64 },
    /// A comment of it (`number` is needed by GitLab).
    Comment { kind: ForgeItemKind, number: u64, id: String },
    #[serde(other)]
    Unknown,
}

/// A write (`forge/act`). The host shows what goes out and sends it only after the person confirmed (FRG rows of the host); an account without write
/// permission is refused by the add-on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ForgeAction {
    Comment {
        repo: String,
        kind: ForgeItemKind,
        number: u64,
        body: String,
    },
    React {
        repo: String,
        target: ForgeTarget,
        content: String,
        #[serde(default)]
        remove: bool,
    },
    CreateIssue {
        repo: String,
        title: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        labels: Vec<String>,
    },
    SetState {
        repo: String,
        kind: ForgeItemKind,
        number: u64,
        state: ForgeOpenState,
    },
    CreatePull {
        repo: String,
        head: String,
        base: String,
        title: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        draft: bool,
    },
    SetLabels {
        repo: String,
        kind: ForgeItemKind,
        number: u64,
        labels: Vec<String>,
    },
    #[serde(other)]
    Unknown,
}

/// The params of `forge/act`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeActParams {
    pub account: String,
    pub action: ForgeAction,
}

/// What a write gave back: the new or changed item or comment, or the reactions that are there now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ForgeActResult {
    Item {
        item: ForgeItem,
    },
    Comment {
        comment: ForgeComment,
    },
    Reactions {
        reactions: Vec<ForgeReaction>,
    },
    #[serde(other)]
    Unknown,
}

/// The answer of `forge/act`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeActAnswer {
    pub result: ForgeActResult,
}

fn check_issue_or_pull(field: &str, kind: ForgeItemKind) -> Result<(), ValidationError> {
    if !matches!(kind, ForgeItemKind::Issue | ForgeItemKind::Pull) {
        return Err(fail(field, "is not an issue or a pull request"));
    }
    Ok(())
}

fn check_label_names(field: &str, labels: &[String]) -> Result<(), ValidationError> {
    check_len(field, labels.len(), MAX_FORGE_LABELS)?;
    labels.iter().try_for_each(|l| check_forge_line(field, l, MAX_FORGE_LABEL, false))
}

fn check_target(target: &ForgeTarget) -> Result<(), ValidationError> {
    match target {
        ForgeTarget::Item { kind, .. } => check_issue_or_pull("forge.act.target.kind", *kind),
        ForgeTarget::Comment { kind, id, .. } => {
            check_issue_or_pull("forge.act.target.kind", *kind)?;
            check_id("forge.act.target.id", id)
        }
        ForgeTarget::Unknown => Err(fail("forge.act.target", "is a target this side does not know")),
    }
}

impl ForgeAction {
    pub fn check(&self) -> Result<(), ValidationError> {
        match self {
            ForgeAction::Comment { repo, kind, body, .. } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_issue_or_pull("forge.act.kind", *kind)?;
                check_nonempty_body("forge.act.body", body)
            }
            ForgeAction::React { repo, target, content, .. } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_target(target)?;
                if !FORGE_REACTIONS.contains(&content.as_str()) {
                    return Err(fail("forge.act.content", "is not one of the reactions of the forge feature"));
                }
                Ok(())
            }
            ForgeAction::CreateIssue { repo, title, body, labels } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_forge_line("forge.act.title", title, MAX_FORGE_TITLE, false)?;
                check_forge_body("forge.act.body", body, MAX_FORGE_BODY)?;
                check_label_names("forge.act.labels", labels)
            }
            ForgeAction::SetState { repo, kind, state, .. } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_issue_or_pull("forge.act.kind", *kind)?;
                if *state == ForgeOpenState::Unknown {
                    return Err(fail("forge.act.state", "is a state this side does not know"));
                }
                Ok(())
            }
            ForgeAction::CreatePull { repo, head, base, title, body, .. } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_forge_line("forge.act.head", head, MAX_FORGE_LINE, false)?;
                check_forge_line("forge.act.base", base, MAX_FORGE_LINE, false)?;
                check_forge_line("forge.act.title", title, MAX_FORGE_TITLE, false)?;
                check_forge_body("forge.act.body", body, MAX_FORGE_BODY)
            }
            ForgeAction::SetLabels { repo, kind, labels, .. } => {
                check_forge_repo("forge.act.repo", repo)?;
                check_issue_or_pull("forge.act.kind", *kind)?;
                check_label_names("forge.act.labels", labels)
            }
            ForgeAction::Unknown => Err(fail("forge.act.type", "is an action this side does not know")),
        }
    }
}

fn check_nonempty_body(field: &str, body: &str) -> Result<(), ValidationError> {
    if body.trim().is_empty() {
        return Err(fail(field, "is empty"));
    }
    check_forge_body(field, body, MAX_FORGE_BODY)
}

impl ForgeActResult {
    pub fn check(&self) -> Result<(), ValidationError> {
        match self {
            ForgeActResult::Item { item } => item.check(),
            ForgeActResult::Comment { comment } => comment.check(),
            ForgeActResult::Reactions { reactions } => {
                check_len("forge.act.reactions", reactions.len(), MAX_FORGE_REACTIONS)?;
                reactions.iter().try_for_each(ForgeReaction::check)
            }
            ForgeActResult::Unknown => Ok(()),
        }
    }
}

impl Validate for ForgeReposParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.repos.account", &self.account)?;
        check_page("forge.repos.page", self.page)
    }
}

impl Validate for ForgeReposAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list("forge.repos", &self.repos, ForgeRepo::check)
    }
}

impl Validate for ForgeListParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.list.account", &self.account)?;
        check_forge_repo("forge.list.repo", &self.repo)?;
        check_known_kind("forge.list.kind", self.kind)?;
        check_page("forge.list.page", self.page)?;
        if self.per_page == 0 || self.per_page as usize > MAX_FORGE_PAGE {
            return Err(fail("forge.list.per_page", format!("is not 1 to {MAX_FORGE_PAGE}")));
        }
        self.filter.check()
    }
}

impl Validate for ForgeListAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list("forge.list.items", &self.items, ForgeItem::check)?;
        check_forge_time("forge.list.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeItemParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.item.account", &self.account)?;
        check_forge_repo("forge.item.repo", &self.repo)?;
        check_known_kind("forge.item.kind", self.kind)?;
        check_id("forge.item.id", &self.id)
    }
}

impl Validate for ForgeItemAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        self.detail.check()?;
        check_list("forge.item.comments", &self.comments, ForgeComment::check)?;
        check_forge_time("forge.item.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeCommentsParams {
    fn validate(&self) -> Result<(), ValidationError> {
        ForgeItemParams { account: self.account.clone(), repo: self.repo.clone(), kind: self.kind, id: self.id.clone() }.validate()?;
        check_page("forge.comments.page", self.page)
    }
}

impl Validate for ForgeCommentsAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list("forge.comments", &self.comments, ForgeComment::check)?;
        check_forge_time("forge.comments.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeRunsParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.runs.account", &self.account)?;
        check_forge_repo("forge.runs.repo", &self.repo)?;
        check_forge_line("forge.runs.branch", self.branch.as_deref().unwrap_or(""), MAX_FORGE_LINE, true)?;
        check_page("forge.runs.page", self.page)
    }
}

impl Validate for ForgeRunsAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_list("forge.runs", &self.runs, ForgeRun::check)?;
        check_forge_time("forge.runs.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeStatusesParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.statuses.account", &self.account)?;
        check_forge_repo("forge.statuses.repo", &self.repo)?;
        check_id("forge.statuses.sha", &self.sha)
    }
}

impl Validate for ForgeStatusesAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        check_len("forge.statuses", self.statuses.len(), MAX_ENTRIES)?;
        self.statuses.iter().try_for_each(ForgeCommitStatus::check)?;
        check_forge_time("forge.statuses.fetched_at", &self.fetched_at)
    }
}

impl Validate for ForgeSearchParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.search.account", &self.account)?;
        check_forge_line("forge.search.query", &self.query, MAX_FORGE_TITLE, false)?;
        if let Some(k) = self.kind {
            check_known_kind("forge.search.kind", k)?;
        }
        check_page("forge.search.page", self.page)
    }
}

impl Validate for ForgeViewParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_keys("forge.view.visible", &self.visible)
    }
}

impl Validate for ForgeChanged {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.changed.account", &self.account)?;
        check_keys("forge.changed.keys", &self.keys)
    }
}

impl Validate for ForgeActParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("forge.act.account", &self.account)?;
        self.action.check()
    }
}

impl Validate for ForgeActAnswer {
    fn validate(&self) -> Result<(), ValidationError> {
        self.result.check()
    }
}

#[cfg(test)]
#[path = "forge_tests.rs"]
mod tests;
